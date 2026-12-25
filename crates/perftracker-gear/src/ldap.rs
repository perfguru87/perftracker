//! The login with a password from Active Directory, or another LDAP server. It works like `django-auth-ldap`: the password
//! of this server goes first, then the directory. The first login creates the user, the next ones update the name and the email.
use std::sync::LazyLock;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use ldap3::{LdapConnAsync, LdapConnSettings, Scope, SearchEntry, dn_escape, ldap_escape};
use regex::Regex;
use sea_orm::sea_query::{Expr, ExprTrait, Func};
use sea_orm::{ActiveValue::Set, ColumnTrait, Condition};
use serde::{Deserialize, Serialize};
use tokio::sync::OwnedSemaphorePermit;
use toolkit_db::secure::DBRunner;

use crate::app::App;
use crate::db::Q;
use crate::entity::user;
use crate::error::Res;
use crate::{auth, django, py};

const TIMEOUT: Duration = Duration::from_secs(10);
const USER: &str = "%(user)s";

/// The settings `AUTH_LDAP_...` of `django-auth-ldap`
#[derive(Clone, Deserialize, Serialize, toolkit_macros::ExpandVars)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// `ldaps://dc.example.com`. Empty: only the passwords of this server work
    #[expand_vars]
    pub server_uri: String,
    /// "true": a connection to `ldap://` is encrypted before the passwords are sent
    #[expand_vars]
    pub start_tls: String,
    /// The account that searches for the users. Empty: the search needs no account
    #[expand_vars]
    pub bind_dn: String,
    #[expand_vars]
    pub bind_password: String,
    /// Where the users are: `ou=users,dc=example,dc=com`
    #[expand_vars]
    pub user_search_base: String,
    /// `%(user)s` is what the user has typed. Empty: the one for Active Directory
    #[expand_vars]
    pub user_search_filter: String,
    /// The name of a user without a search: `uid=%(user)s,ou=users,dc=example,dc=com`
    #[expand_vars]
    pub user_dn_template: String,
    /// The attributes of a user in the directory
    pub first_name: String,
    pub last_name: String,
    pub email: String,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            server_uri: String::new(),
            start_tls: String::new(),
            bind_dn: String::new(),
            bind_password: String::new(),
            user_search_base: String::new(),
            user_search_filter: String::new(),
            user_dn_template: String::new(),
            first_name: "givenName".into(),
            last_name: "sn".into(),
            email: "mail".into(),
        }
    }
}

impl Config {
    pub fn is_on(&self) -> bool {
        !self.server_uri.is_empty()
    }
    fn filter(&self) -> &str {
        if self.user_search_filter.is_empty() { "(sAMAccountName=%(user)s)" } else { &self.user_search_filter }
    }
    fn is_start_tls(&self) -> bool {
        matches!(self.start_tls.to_lowercase().as_str(), "1" | "true" | "yes")
    }
    pub fn is_encrypted(&self) -> bool {
        self.server_uri.to_lowercase().starts_with("ldaps://") || self.is_start_tls()
    }
    /// What is wrong with the settings
    pub fn problem(&self) -> Option<String> {
        if !self.is_on() {
            return None;
        }
        let uri = self.server_uri.to_lowercase();
        if !uri.starts_with("ldap://") && !uri.starts_with("ldaps://") {
            return Some("AUTH_LDAP_SERVER_URI must begin with ldaps:// or ldap://".into());
        }
        if uri.starts_with("ldaps://") && self.is_start_tls() {
            return Some("AUTH_LDAP_START_TLS is for ldap://, a connection to ldaps:// is always encrypted".into());
        }
        if self.user_dn_template.is_empty() {
            if self.user_search_base.is_empty() {
                return Some("AUTH_LDAP_SERVER_URI also needs AUTH_LDAP_USER_SEARCH_BASE or AUTH_LDAP_USER_DN_TEMPLATE".into());
            }
            if !self.filter().contains(USER) {
                return Some(format!("AUTH_LDAP_USER_SEARCH_FILTER must have {USER}"));
            }
            if ldap3::parse_filter(self.filter().replace(USER, "x")).is_err() {
                return Some("AUTH_LDAP_USER_SEARCH_FILTER is not a valid filter".into());
            }
        } else if !self.user_dn_template.contains(USER) {
            return Some(format!("AUTH_LDAP_USER_DN_TEMPLATE must have {USER}"));
        }
        None
    }
    /// The attribute that has the name of the login: `uid` for `(uid=%(user)s)`
    fn name_attribute(&self) -> Option<&str> {
        static ATTRIBUTE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\(([A-Za-z][\w-]*)=%\(user\)s\)").expect("regex"));
        let found = ATTRIBUTE.captures(self.filter()).filter(|_| self.user_dn_template.is_empty())?;
        found.get(1).map(|m| m.as_str())
    }
}

/// What the directory knows about a user
#[derive(Debug, Default, PartialEq)]
struct Person {
    username: String,
    first_name: Option<String>,
    last_name: Option<String>,
    email: Option<String>,
}

/// The names of the attributes have no case
fn attribute(entry: &SearchEntry, name: &str) -> Option<String> {
    let found = entry.attrs.iter().find(|(key, _)| key.eq_ignore_ascii_case(name))?;
    found.1.first().filter(|v| py::is_storable(v)).cloned()
}

/// None: there is no such user, or the password is wrong. An error: the directory does not work
async fn find(config: &Config, name: &str, password: &str) -> Result<Option<Person>> {
    // The directory accepts an empty password as an anonymous login, for any user
    if name.is_empty() || password.is_empty() {
        return Ok(None);
    }
    let settings = LdapConnSettings::new().set_conn_timeout(TIMEOUT).set_starttls(config.is_start_tls());
    let (connection, mut ldap) = LdapConnAsync::with_settings(settings, &config.server_uri).await.context("can't connect")?;
    ldap3::drive!(connection);
    let wanted = [Some(config.first_name.as_str()), Some(&config.last_name), Some(&config.email), config.name_attribute()];
    let wanted: Vec<&str> = wanted.into_iter().flatten().filter(|a| !a.is_empty()).collect();
    let mut entry = None;
    let dn = if config.user_dn_template.is_empty() {
        if !config.bind_dn.is_empty() {
            let answer = ldap.with_timeout(TIMEOUT).simple_bind(&config.bind_dn, &config.bind_password).await?;
            answer.success().context("the login of AUTH_LDAP_BIND_DN")?;
        }
        let filter = config.filter().replace(USER, &ldap_escape(name));
        let found = ldap.with_timeout(TIMEOUT).search(&config.user_search_base, Scope::Subtree, &filter, &wanted).await?;
        let (found, _) = found.success().context("the search of a user")?;
        // Active Directory also returns the addresses of its other parts
        let mut found: Vec<_> = found.into_iter().filter(|e| !e.is_ref()).map(SearchEntry::construct).collect();
        if found.len() > 1 {
            bail!("the search has found {} users with one name", found.len());
        }
        let Some(one) = found.pop() else { return Ok(None) };
        let dn = one.dn.clone();
        entry = Some(one);
        dn
    } else {
        config.user_dn_template.replace(USER, &dn_escape(name))
    };
    if dn.is_empty() {
        return Ok(None); // it would be an anonymous login too
    }
    let answer = ldap.with_timeout(TIMEOUT).simple_bind(&dn, password).await?;
    if answer.rc != 0 {
        tracing::info!("the directory has refused a login, the code is {}", answer.rc);
        let _ = ldap.unbind().await;
        return Ok(None);
    }
    if entry.is_none() {
        let found = ldap.with_timeout(TIMEOUT).search(&dn, Scope::Base, "(objectClass=*)", &wanted).await?;
        entry = found.success().context("the attributes of a user")?.0.into_iter().find(|e| !e.is_ref()).map(SearchEntry::construct);
    }
    let _ = ldap.unbind().await;
    let entry = entry.context("the user can't read its own attributes")?;
    // The directory can ignore the accents and the spaces of a name, so its own form is used: a user must not get two accounts
    let username = config.name_attribute().and_then(|a| attribute(&entry, a)).unwrap_or_else(|| name.to_owned()).to_lowercase();
    if !auth::is_username(&username) {
        bail!("a name of a user has characters that are not allowed");
    }
    let field = |name: &str, max: usize| attribute(&entry, name).map(|v| py::cut(&v, max).to_owned());
    Ok(Some(Person {
        first_name: field(&config.first_name, 150),
        last_name: field(&config.last_name, 150),
        email: field(&config.email, 254),
        username,
    }))
}

async fn by_name<R: DBRunner>(q: Q<'_, R>, name: &str) -> Res<Option<user::Model>> {
    let same = Expr::expr(Func::lower(Expr::col(user::Column::Username))).eq(name);
    let found = q.all::<user::Entity>(Condition::all().add(same), &[(user::Column::Id, sea_orm::Order::Asc)]).await?;
    let exact = found.iter().position(|u| u.username == name).unwrap_or(0);
    Ok(found.into_iter().nth(exact))
}

/// Creates or updates the user of this server
async fn save<R: DBRunner>(q: Q<'_, R>, person: Person) -> Res<Option<user::Model>> {
    let mut found = by_name(q, &person.username).await?;
    if found.is_none() {
        let am = user::ActiveModel {
            username: Set(person.username.clone()),
            password: Set(auth::unusable_password()),
            first_name: Set(String::new()),
            last_name: Set(String::new()),
            email: Set(String::new()),
            is_superuser: Set(false),
            is_staff: Set(false),
            is_active: Set(true),
            date_joined: Set(py::now()),
            ..Default::default()
        };
        let created = q.insert::<user::Entity>(am).await;
        found = by_name(q, &person.username).await?;
        if found.is_none() {
            created?; // if another request has created it at the same time, that one is used
        }
    }
    let Some(mut user) = found.filter(|u| u.is_active) else { return Ok(None) };
    if (user.is_staff || user.is_superuser) && auth::has_password(&user) {
        // The same name does not mean the same person, and this one would get the admin site
        tracing::warn!(
            "a login via the directory is refused: '{0}' is an administrator with a local password. If it is the same person, \
             run 'perftracker-server changepassword --unusable {0}'",
            user.username
        );
        return Ok(None);
    }
    let mut am = user::ActiveModel::default();
    let mut is_changed = false;
    let fields = [
        (person.first_name, &mut user.first_name, &mut am.first_name),
        (person.last_name, &mut user.last_name, &mut am.last_name),
        (person.email, &mut user.email, &mut am.email),
    ];
    for (new, old, field) in fields {
        if let Some(new) = new.filter(|n| n != old) {
            *field = Set(new.clone());
            *old = new;
            is_changed = true;
        }
    }
    if is_changed {
        q.update::<user::Entity>(am, Condition::all().add(user::Column::Id.eq(user.id))).await?;
    }
    Ok(Some(user))
}

/// The active user with this name and password: of this server, or of the directory
pub async fn authenticate<R: DBRunner>(app: &App, q: Q<'_, R>, address: &str, name: String, password: String) -> Res<Option<user::Model>> {
    let login = app.logins.begin(&name, address)?;
    let turn = login.turn().await?;
    let found = check(app, q, name, password, turn).await?;
    login.end(found.is_some());
    Ok(found)
}

async fn check<R: DBRunner>(
    app: &App,
    q: Q<'_, R>,
    name: String,
    password: String,
    turn: OwnedSemaphorePermit,
) -> Res<Option<user::Model>> {
    if let Some(user) = django::authenticate(q, name.clone(), password.clone(), turn).await? {
        return Ok(Some(user));
    }
    if !app.config.ldap.is_on() || !py::is_storable(&name) {
        return Ok(None);
    }
    match find(&app.config.ldap, name.trim(), &password).await {
        Ok(Some(person)) => save(q, person).await,
        Ok(None) => Ok(None),
        Err(e) => {
            tracing::error!("can't check a password in the directory {}: {e:#}", app.config.ldap.server_uri);
            Ok(None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings() {
        let good = Config { server_uri: "ldaps://dc".into(), user_search_base: "dc=x".into(), ..Default::default() };
        assert_eq!((good.problem(), good.name_attribute(), good.is_encrypted()), (None, Some("sAMAccountName"), true));
        assert_eq!(Config::default().problem(), None);
        let both = Config { user_search_filter: "(&(objectClass=person)(|(uid=%(user)s)(mail=%(user)s)))".into(), ..good.clone() };
        assert_eq!((both.problem(), both.name_attribute()), (None, Some("uid")));
        let template = Config { user_dn_template: "uid=%(user)s,dc=x".into(), user_search_base: String::new(), ..good.clone() };
        assert_eq!((template.problem(), template.name_attribute()), (None, None));
        for bad in [
            Config { server_uri: "dc.example.com".into(), ..good.clone() },
            Config { user_search_base: String::new(), ..good.clone() },
            Config { user_search_filter: "(uid=bob)".into(), ..good.clone() },
            Config { user_search_filter: "(uid=%(user)s".into(), ..good.clone() },
            Config { user_dn_template: "uid=bob".into(), ..good.clone() },
            Config { start_tls: "true".into(), ..good.clone() },
        ] {
            assert!(bad.problem().is_some());
        }
    }

    #[tokio::test]
    async fn an_empty_password_never_gets_to_the_directory() {
        let config = Config { server_uri: "ldap://127.0.0.1:1".into(), user_search_base: "dc=x".into(), ..Default::default() };
        assert_eq!(find(&config, "bob", "").await.unwrap(), None);
        assert!(find(&config, "bob", "x").await.is_err());
    }
}
