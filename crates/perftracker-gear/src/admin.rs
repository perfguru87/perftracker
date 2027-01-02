//! The admin site. It has the addresses and the rules of the admin site of Django: who can enter it, the permissions,
//! the log of the actions. The forms are made from the descriptions of the models, see `schema.rs`
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::{Arc, LazyLock};

use http::{Method, header};
use sea_orm::sea_query::{Alias, Expr, ExprTrait, SimpleExpr};
use sea_orm::{ColumnTrait, Condition, Order, Value};
use toolkit_db::secure::{AccessScope, DBRunner};

use crate::db::{Q, Set, all_of, contains_in};
use crate::dbtypes::Time;
use crate::entity::{
    content_type, dashboard, group_permission, host, job, lock, log_entry, permission, session, user, user_group, user_permission,
};
use crate::error::{Error, Res};
use crate::py::{self, J};
use crate::routes::Args;
use crate::rows::{self, Page, Row, get, int};
use crate::schema::{self, Field, Many, Model};
use crate::templates::full_date;
use crate::upload::Form;
use crate::web::{Cx, ERROR, Flash, Resp, SUCCESS};
use crate::{auth, dashboards, django, ldap, locks, obj, regression, security, tx};

type Answer = Res<Resp>;

const ADDITION: i16 = 1;
const CHANGE: i16 = 2;
const DELETION: i16 = 3;
const PER_PAGE: u64 = 100;
/// A list with more objects would make the page too heavy, so then the form has a field for the id
const MAX_OPTIONS: u64 = 500;
const REQUIRED: &str = "This field is required.";
const HAS_ERRORS: &str = "Please correct the errors below.";
const NO_CHOICE: &str = "Select a valid choice. That choice is not one of the available choices.";

/// A model on the site, like `ModelAdmin`
struct Registered {
    label: &'static str,
    /// The columns of the table. Empty: the name of the object
    list: &'static [&'static str],
    filters: &'static [&'static str],
    search: &'static [&'static str],
    /// The default order
    order: &'static str,
    /// The fields of the form. Empty: all fields
    fields: &'static [&'static str],
    inline: Option<&'static Inline>,
    /// The objects can be only seen and deleted
    view_only: bool,
}

/// The rows of another table that are edited together with the object
struct Inline {
    label: &'static str,
    parent: &'static str,
    prefix: &'static str,
    fields: &'static [&'static str],
}

const PLAIN: Registered =
    Registered { label: "", list: &[], filters: &[], search: &[], order: "-id", fields: &[], inline: None, view_only: false };

static SITE: &[Registered] = &[
    Registered { label: "auth.group", search: &["name"], order: "name", ..PLAIN },
    Registered {
        label: "auth.user",
        list: &["username", "email", "first_name", "last_name", "is_staff"],
        filters: &["is_staff", "is_superuser", "is_active", "groups"],
        search: &["username", "first_name", "last_name", "email"],
        order: "username",
        fields: &[
            "username",
            "first_name",
            "last_name",
            "email",
            "is_active",
            "is_staff",
            "is_superuser",
            "groups",
            "user_permissions",
            "last_login",
            "date_joined",
        ],
        ..PLAIN
    },
    Registered { label: "perftracker.projectmodel", ..PLAIN },
    Registered { label: "perftracker.jobmodel", ..PLAIN },
    Registered { label: "perftracker.regressionmodel", ..PLAIN },
    Registered { label: "perftracker.comparisonmodel", ..PLAIN },
    // The test suites upload them. Grafana loses the deleted ones too
    Registered {
        label: "perftracker.dashboardmodel",
        list: &["uid", "title", "updated", "error"],
        search: &["uid", "title"],
        order: "uid",
        fields: &["uid", "title", "updated", "error", "hash", "pushed", "content"],
        view_only: true,
        ..PLAIN
    },
    Registered { label: "perftracker.testgroupmodel", ..PLAIN },
    Registered { label: "perftracker.envnodemodel", ..PLAIN },
    Registered { label: "perftracker.envnodetypemodel", ..PLAIN },
    Registered { label: "perftracker.hwfarmnodemodel", ..PLAIN },
    Registered {
        label: "perftracker.hwfarmnodelockmodel",
        fields: &["title", "owner", "hw_nodes", "begin", "end", "planned_dur_hrs", "manual", "deleted"],
        ..PLAIN
    },
    Registered { label: "perftracker.hwfarmnodelocktypemodel", fields: &["name", "bg_color", "fg_color"], ..PLAIN },
    Registered {
        label: "perftracker.notemodel",
        list: &["id", "suite", "job", "tag", "source", "author", "created"],
        filters: &["source", "project"],
        search: &["suite", "tag", "text"],
        ..PLAIN
    },
    Registered {
        label: "perftracker.problemmodel",
        list: &["id", "kind", "status", "title", "author", "created"],
        filters: &["status", "kind", "project"],
        search: &["title", "description"],
        inline: Some(&Inline {
            label: "perftracker.problemtestmodel",
            parent: "problem_id",
            prefix: "tests",
            fields: &["job", "group", "tag", "reason"],
        }),
        ..PLAIN
    },
];

/// The bookings of the hosts, they can be turned off
const BOOKING: [&str; 2] = ["perftracker.hwfarmnodelockmodel", "perftracker.hwfarmnodelocktypemodel"];

fn registered(app: &str, name: &str) -> Option<(&'static Registered, &'static Model)> {
    let label = format!("{app}.{name}");
    let site = SITE.iter().find(|r| r.label == label)?;
    Some((site, schema::model(&label)?))
}

pub fn exists(app: &str, model: &str) -> bool {
    registered(app, model).is_some()
}

fn capital(text: &str) -> String {
    let mut chars = text.trim().chars();
    chars.next().map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}

/// The address of a page of a model: '', 'add/' or '5/change/'
fn url(m: &Model, rest: impl std::fmt::Display) -> String {
    format!("/admin/{}/{}/{rest}", m.app, m.model)
}

/// The tables of the users have no tenant, the other ones are limited to the tenant of the user
fn at<'a, R: DBRunner>(q: Q<'a, R>, table: &str) -> Q<'a, R> {
    static ALL: LazyLock<AccessScope> = LazyLock::new(AccessScope::allow_all);
    if table.starts_with("perftracker_") { q } else { Q { scope: &ALL, ..q } }
}

fn users<'a, R: DBRunner>(q: Q<'a, R>) -> Q<'a, R> {
    at(q, "auth_user")
}

fn one(column: &str, value: impl Into<Value>) -> Condition {
    all_of().add(rows::eq(column, value))
}

async fn row_of<R: DBRunner>(q: Q<'_, R>, m: &Model, id: i32) -> Res<Option<Row>> {
    let page = Page { limit: Some(1), ..Page::default() };
    Ok(rows::select(at(q, &m.table), &m.table, one(&m.pk().column, id), &page).await?.pop())
}

// Who works with the site ###

#[derive(Clone)]
struct Me {
    id: i32,
    name: String,
    is_superuser: bool,
    /// `app.action_model`
    permissions: HashSet<String>,
}

impl Me {
    fn can(&self, action: &str, m: &Model) -> bool {
        if matches!(action, "add" | "change") && registered(&m.app, &m.model).is_some_and(|(site, _)| site.view_only) {
            return false;
        }
        self.is_superuser || self.permissions.contains(&format!("{}.{action}_{}", m.app, m.model))
    }
    fn sees(&self, m: &Model) -> bool {
        self.can("view", m) || self.can("change", m)
    }
    fn needs(&self, ok: bool) -> Res<()> {
        if ok { Ok(()) } else { Err(Error::Denied(format!("{} has no permission for this page of the admin site", self.name))) }
    }
}

async fn permissions<R: DBRunner>(q: Q<'_, R>, id: i32) -> Res<HashSet<String>> {
    let q = users(q);
    let mut ids: HashSet<i32> = HashSet::new();
    for p in q.all::<user_permission::Entity>(all_of().add(user_permission::Column::UserId.eq(id)), &[]).await? {
        ids.insert(p.permission_id);
    }
    let groups = q.all::<user_group::Entity>(all_of().add(user_group::Column::UserId.eq(id)), &[]).await?;
    let of_groups = all_of().add(group_permission::Column::GroupId.is_in(groups.iter().map(|g| g.group_id)));
    ids.extend(q.all::<group_permission::Entity>(of_groups, &[]).await?.iter().map(|p| p.permission_id));
    if ids.is_empty() {
        return Ok(HashSet::new());
    }
    let types: HashMap<i32, String> =
        q.all::<content_type::Entity>(all_of(), &[]).await?.into_iter().map(|t| (t.id, t.app_label)).collect();
    let all = q.all::<permission::Entity>(all_of(), &[]).await?;
    let own = all.iter().filter(|p| ids.contains(&p.id));
    Ok(own.filter_map(|p| Some(format!("{}.{}", types.get(&p.content_type_id)?, p.codename))).collect())
}

/// The id of the only user of a server without users. It has no row in the database
const LOCAL: i32 = 0;

/// Sends to the login page the ones who can't use the site
async fn enter(cx: &Cx) -> Res<Me> {
    if !cx.app.has_users() {
        let user = cx.user.as_ref().ok_or_else(|| Error::Denied("a page of another site can't use the admin site".into()))?;
        return Ok(Me { id: LOCAL, name: user.name.clone(), is_superuser: true, permissions: HashSet::new() });
    }
    if let Some(user) = &cx.user
        && let (Some(id), true) = (user.id, user.is_staff)
    {
        let conn = cx.conn()?;
        let permissions = if user.is_superuser { HashSet::new() } else { permissions(cx.q(&conn), id).await? };
        return Ok(Me { id, name: user.name.clone(), is_superuser: user.is_superuser, permissions });
    }
    let mut next = cx.req.path.clone();
    if !cx.req.raw_query.is_empty() {
        next = format!("{next}?{}", cx.req.raw_query);
    }
    let next: String = form_urlencoded::byte_serialize(next.as_bytes()).collect();
    Err(Error::Resp(Box::new(Resp::redirect(302, &format!("/admin/login/?next={}", next.replace("%2F", "/"))))))
}

// The pages ###

/// The parts that all pages have, and `params`
fn render(cx: &Cx, status: u16, template: &'static str, title: &str, crumbs: &[(String, String)], params: J) -> Answer {
    let (secret, is_new) = security::csrf_secret(&cx.req);
    if is_new {
        cx.set_cookie(security::csrf_cookie(&secret));
    }
    let messages = cx.take_flashes().into_iter().map(|Flash { level, text }| {
        let css = if level == ERROR {
            "error"
        } else if level == SUCCESS {
            "success"
        } else {
            "info"
        };
        obj! {"level" => css, "text" => text}
    });
    let messages = messages.collect::<Vec<_>>();
    let J::Dict(mut all) = params else { return Err(Error::Http404) };
    all.set("title", title);
    all.set("messages", messages);
    all.set("user", cx.user.as_ref().filter(|u| u.is_staff && cx.app.has_users()).map(|u| &u.name));
    all.set("csrf", security::csrf_token(&secret));
    all.set("crumbs", crumbs.iter().map(|(name, url)| J::List(vec![name.into(), url.into()])).collect::<Vec<_>>());
    let page = cx.app.templates.render(template, &J::Dict(all))?;
    let mut ret = Resp::text(status, page).never_cache().with(header::VARY, "Cookie");
    ret.template = Some(template);
    Ok(ret)
}

fn message(cx: &Cx, status: u16, title: &str, text: &str, link: (&str, &str)) -> Answer {
    render(cx, status, "admin/message.html", title, &[], obj! {"text" => text, "url" => link.0, "url_text" => link.1})
}

/// The pages of the site for the errors that a person can get
fn answer(cx: &Cx, ret: Answer) -> Answer {
    match ret {
        Err(Error::Denied(why)) => {
            tracing::warn!(path = py::cut(&cx.req.path, 200), "{why}");
            let mut ret = message(cx, 403, "403 Forbidden", "You don’t have permission to do it.", ("/admin/", "The start page"))?;
            ret.exception = Some("PermissionDenied");
            Ok(ret)
        }
        // Another user has already used the same unique value, or has deleted an object that the form refers to
        Err(Error::Data(e)) => {
            tracing::warn!(path = py::cut(&cx.req.path, 200), "{e}");
            message(cx, 400, "The database doesn’t accept it", &e, ("/admin/", "The start page"))
        }
        ret => ret,
    }
}

fn crumbs(m: Option<&Model>, rest: &[(&str, String)]) -> Vec<(String, String)> {
    let mut ret = vec![("Home".to_owned(), "/admin/".to_owned())];
    if let Some(m) = m {
        ret.push((m.app_verbose.clone(), format!("/admin/{}/", m.app)));
        ret.push((capital(&m.verbose_plural), url(m, "")));
    }
    ret.extend(rest.iter().map(|(name, url)| ((*name).to_owned(), url.clone())));
    if let Some(last) = ret.last_mut() {
        last.1.clear(); // this page
    }
    ret
}

fn method_not_allowed(allow: &str) -> Answer {
    Ok(Resp::text(405, "").with(header::ALLOW, allow))
}

/// Reads the form of a POST request, and checks that it is from a page of this site
async fn form(cx: &Cx) -> Res<Form> {
    let form = match cx.req.method {
        Method::POST => Form::read(&cx.req).await?,
        _ => Form::default(),
    };
    if let Err(why) = security::check_csrf(&cx.app, &cx.req, form.text(security::CSRF_FIELD)) {
        tracing::warn!(path = py::cut(&cx.req.path, 200), "Forbidden ({why})");
        let page = message(cx, 403, "403 Forbidden", why, (&cx.req.path, "Open the page again"))?;
        return Err(Error::Resp(Box::new(page)));
    }
    Ok(form)
}

fn time_text(time: Option<Time>) -> String {
    time.map_or_else(String::new, |t| full_date(&t))
}

/// What a record of the log says
fn action_text(flag: i16, message: &str) -> String {
    let parts = match py::loads(message.as_bytes()) {
        Ok(J::List(parts)) => parts,
        _ if !message.is_empty() => return message.into(),
        _ => vec![],
    };
    let mut ret = vec![];
    for part in &parts {
        for (word, name) in [("Added", "added"), ("Changed", "changed"), ("Deleted", "deleted")] {
            let Some(what) = part.as_dict().and_then(|d| d.get(name)).and_then(J::as_dict) else { continue };
            let mut text = word.to_owned();
            if let Some(name) = what.get("name") {
                text += &format!(" {} “{}”", name.to_text(), what.get("object").map(J::to_text).unwrap_or_default());
            }
            let fields = what.get("fields").and_then(J::as_list).unwrap_or_default();
            if !fields.is_empty() {
                text += &format!(" {}", fields.iter().map(J::to_text).collect::<Vec<_>>().join(", "));
            }
            ret.push(text + ".");
        }
    }
    if !ret.is_empty() {
        return ret.join(" ");
    }
    match flag {
        ADDITION => "Added.",
        DELETION => "Deleted.",
        _ => "No fields changed.",
    }
    .into()
}

struct Action<'a> {
    me: i32,
    model: &'a Model,
    id: i32,
    title: &'a str,
    flag: i16,
    message: String,
}

async fn write_log<R: DBRunner>(q: Q<'_, R>, action: Action<'_>) -> Res<()> {
    if action.me == LOCAL {
        return Ok(()); // a row of the log needs a user
    }
    let q = users(q);
    let cond = all_of().add(content_type::Column::AppLabel.eq(&action.model.app)).add(content_type::Column::Model.eq(&action.model.model));
    let kind = q.first::<content_type::Entity>(cond, content_type::Column::Id, Order::Asc).await?;
    let am = log_entry::ActiveModel {
        action_time: Set(py::now()),
        user_id: Set(action.me),
        content_type_id: Set(kind.map(|k| k.id)),
        object_id: Set(Some(action.id.to_string())),
        object_repr: Set(py::cut(action.title, 200).into()),
        action_flag: Set(action.flag),
        change_message: Set(action.message),
        ..Default::default()
    };
    q.insert::<log_entry::Entity>(am).await?;
    Ok(())
}

pub async fn index(cx: Arc<Cx>, _: Args) -> Answer {
    let me = enter(&cx).await?;
    apps_page(&cx, &me, None).await
}

pub async fn app_index(cx: Arc<Cx>, args: Args) -> Answer {
    let me = enter(&cx).await?;
    apps_page(&cx, &me, Some(args.text(0))).await
}

/// Some parts of PerfTracker can be turned off
fn is_on(cx: &Cx, site: &Registered) -> bool {
    (cx.app.has_booking() || !BOOKING.contains(&site.label)) && (cx.app.has_users() || !site.label.starts_with("auth."))
}

async fn apps_page(cx: &Cx, me: &Me, only: Option<&str>) -> Answer {
    let mut apps: BTreeMap<&str, (&str, Vec<J>)> = BTreeMap::new();
    let mut models: Vec<&Model> = SITE.iter().filter(|r| is_on(cx, r)).filter_map(|r| schema::model(r.label)).collect();
    models.sort_by_key(|m| m.verbose_plural.to_lowercase());
    for m in models {
        let (sees, adds) = (me.sees(m), me.can("add", m));
        if (sees || adds || me.can("delete", m)) && only.is_none_or(|app| app == m.app) {
            apps.entry(&m.app).or_insert((&m.app_verbose, vec![])).1.push(obj! {
                "name" => capital(&m.verbose_plural), "url" => sees.then(|| url(m, "")), "add" => adds.then(|| url(m, "add/")),
            });
        }
    }
    let title = match only {
        Some(_) => format!("{} administration", apps.values().next().ok_or(Error::Http404)?.0),
        None => "Site administration".into(),
    };
    let list = apps.into_iter().map(|(app, (name, models))| obj! {"name" => name, "url" => format!("/admin/{app}/"), "models" => models});
    let mut params = obj! {"apps" => list.collect::<Vec<_>>()};
    if only.is_none() && cx.app.has_users() {
        let conn = cx.conn()?;
        let q = users(cx.q(&conn));
        let kinds: HashMap<i32, content_type::Model> =
            q.all::<content_type::Entity>(all_of(), &[]).await?.into_iter().map(|t| (t.id, t)).collect();
        let query = q.find::<log_entry::Entity>(all_of().add(log_entry::Column::UserId.eq(me.id)));
        let log = query.order_by(log_entry::Column::ActionTime, Order::Desc).limit(10).all(q.run).await?;
        let log = log.iter().map(|e| {
            let m = e.content_type_id.and_then(|id| kinds.get(&id)).and_then(|t| registered(&t.app_label, &t.model)).map(|r| r.1);
            let id = e.object_id.as_deref().filter(|_| e.action_flag != DELETION);
            obj! {
                "title" => &e.object_repr, "action" => action_text(e.action_flag, &e.change_message),
                "model" => m.map(|m| capital(&m.verbose)), "url" => m.zip(id).map(|(m, id)| url(m, format!("{id}/change/"))),
            }
        });
        if let J::Dict(d) = &mut params {
            d.set("log", log.collect::<Vec<_>>());
        }
    }
    let here = title.clone();
    let crumbs = if only.is_some() { crumbs(None, &[(&here, String::new())]) } else { vec![] };
    render(cx, 200, "admin/index.html", &title, &crumbs, params)
}

/// An address on this site, or the start page
fn safe_next(next: &str) -> &str {
    let bad = |c: char| c == '\\' || c.is_control();
    if next.starts_with('/') && !next.starts_with("//") && !next.chars().any(bad) { next } else { "/admin/" }
}

pub async fn login(cx: Arc<Cx>, _: Args) -> Answer {
    let is_staff = cx.user.as_ref().is_some_and(|u| u.is_staff && u.id.is_some());
    let from_query = cx.req.get("next").unwrap_or("").to_owned();
    if cx.req.method == Method::GET {
        if is_staff {
            return Ok(Resp::redirect(302, safe_next(&from_query)).never_cache());
        }
        let error = cx.user.as_ref().map(|u| {
            format!(
                "You are authenticated as {}, but are not authorized to access this page. Would you like to login to a different account?",
                u.name
            )
        });
        return render(&cx, 200, "admin/login.html", "Log in", &[], obj! {"next" => from_query, "error" => error});
    }
    if cx.req.method != Method::POST {
        return method_not_allowed("GET, HEAD, POST");
    }
    let form = form(&cx).await?;
    let next = if form.has("next") { form.text("next").to_owned() } else { from_query };
    let name = form.text("username").trim().to_owned();
    let conn = cx.conn()?;
    let q = users(cx.q(&conn));
    let found = match ldap::authenticate(&cx.app, q, &cx.req.address, name.clone(), form.text("password").to_owned()).await {
        Err(Error::Resp(busy)) if busy.status == http::StatusCode::TOO_MANY_REQUESTS => {
            let page = obj! {"next" => next, "username" => name, "error" => busy.text};
            return render(&cx, 429, "admin/login.html", "Log in", &[], page);
        }
        found => found?,
    };
    let Some(user) = found.filter(|u| u.is_staff) else {
        tracing::warn!("a wrong login to the admin site");
        let error = "Please enter the correct username and password for a staff account. Note that both fields may be case-sensitive.";
        return render(&cx, 200, "admin/login.html", "Log in", &[], obj! {"next" => next, "username" => name, "error" => error});
    };
    sign_in(&cx, q, &user).await?;
    Ok(Resp::redirect(302, safe_next(&next)).never_cache())
}

/// A new session and a new secret of the forms
async fn sign_in<R: DBRunner>(cx: &Cx, q: Q<'_, R>, user: &user::Model) -> Res<()> {
    let secret = cx.app.config.secret_key.as_str();
    let old = match cx.req.cookie(django::SESSION_COOKIE) {
        Some(key) => django::load_session(q, secret, &key).await?,
        None => None,
    };
    cx.set_cookie(django::login(q, secret, user, old).await?);
    cx.set_cookie(security::csrf_cookie(&auth::random_text(32)));
    Ok(())
}

pub async fn logout(cx: Arc<Cx>, _: Args) -> Answer {
    if cx.req.method != Method::POST {
        return method_not_allowed("POST, OPTIONS");
    }
    form(&cx).await?;
    if let Some(key) = cx.req.cookie(django::SESSION_COOKIE) {
        let conn = cx.conn()?;
        users(cx.q(&conn)).delete::<session::Entity>(all_of().add(session::Column::SessionKey.eq(key))).await?;
    }
    cx.set_cookie(django::logout_cookie());
    let text = "Thanks for spending some quality time with the web site today.";
    let page = obj! {"text" => text, "url" => "/admin/", "url_text" => "Log in again"};
    let mut ret = render(&cx, 200, "admin/message.html", "Logged out", &[], page)?;
    ret.set(header::CACHE_CONTROL, "no-store");
    Ok(ret)
}

// Passwords ###

async fn make_password(password: String) -> Res<String> {
    Ok(tokio::task::spawn_blocking(move || auth::make_password(&password)).await.map_err(anyhow::Error::new)?)
}

fn input(name: &str, label: &str, kind: &str, value: &str, errors: Vec<String>, help: &[&str]) -> J {
    obj! {
        "name" => name, "label" => label, "type" => kind, "value" => value, "errors" => errors, "required" => true,
        "help" => help.iter().map(|h| J::from(*h)).collect::<Vec<_>>(),
    }
}

/// The errors of two fields with a new password
fn check_new_password(form: &Form, names: [&str; 2], about: &[(&str, &str)]) -> [Vec<String>; 2] {
    let (first, second) = (form.text(names[0]), form.text(names[1]));
    let required = |text: &str| if text.is_empty() { vec![REQUIRED.to_owned()] } else { vec![] };
    let mut errors = [required(first), required(second)];
    if !first.is_empty() && !second.is_empty() {
        errors[1] = if first == second { auth::validate(first, about) } else { vec!["The two password fields didn’t match.".into()] };
    }
    errors
}

async fn set_password<R: DBRunner>(q: Q<'_, R>, mut user: user::Model, password: &str) -> Res<user::Model> {
    user.password = make_password(password.to_owned()).await?;
    let am = user::ActiveModel { password: Set(user.password.clone()), ..Default::default() };
    users(q).update::<user::Entity>(am, all_of().add(user::Column::Id.eq(user.id))).await?;
    Ok(user)
}

pub async fn password_change(cx: Arc<Cx>, _: Args) -> Answer {
    let me = enter(&cx).await?;
    let form = form(&cx).await?;
    let conn = cx.conn()?;
    let q = users(cx.q(&conn));
    let Some(user) = q.get::<user::Entity>(me.id.into()).await? else { return Err(Error::Http404) };
    let mut errors = [vec![], vec![], vec![]];
    if cx.req.method == Method::POST {
        let (old, encoded) = (form.text("old_password").to_owned(), user.password.clone());
        let is_right = tokio::task::spawn_blocking(move || django::check_password(&old, &encoded)).await.map_err(anyhow::Error::new)?;
        let [first, second] = check_new_password(&form, ["new_password1", "new_password2"], &auth::about(&user));
        let old = if is_right { vec![] } else { vec!["Your old password was entered incorrectly. Please enter it again.".into()] };
        errors = [old, first, second];
        if errors.iter().all(Vec::is_empty) {
            let user = set_password(q, user, form.text("new_password1")).await?;
            // The other sessions of this user stop working, like in Django
            sign_in(&cx, q, &user).await?;
            return Ok(Resp::redirect(302, "/admin/password_change/done/"));
        }
    }
    let has_errors = errors.iter().any(|e| !e.is_empty());
    let [old, first, second] = errors;
    let fields = vec![
        input("old_password", "Old password", "password", "", old, &[]),
        input("new_password1", "New password", "password", "", first, &auth::HELP),
        input("new_password2", "New password confirmation", "password", "", second, &[]),
    ];
    let params = obj! {
        "fields" => fields, "save" => "Change my password", "errors" => has_errors.then(|| J::List(vec![HAS_ERRORS.into()])),
        "about" => "Please enter your old password, for security’s sake, and then enter your new password twice.",
    };
    render(&cx, 200, "admin/change_form.html", "Password change", &crumbs(None, &[("Password change", String::new())]), params)
}

pub async fn password_change_done(cx: Arc<Cx>, _: Args) -> Answer {
    enter(&cx).await?;
    message(&cx, 200, "Password change successful", "Your password was changed.", ("/admin/", "The start page"))
}

/// The password of any user
pub async fn user_password(cx: Arc<Cx>, args: Args) -> Answer {
    let ret = change_user_password(&cx, args.id(0)).await;
    answer(&cx, ret)
}

async fn change_user_password(cx: &Cx, id: i64) -> Answer {
    let me = enter(cx).await?;
    let m = schema::model("auth.user").ok_or(Error::Http404)?;
    me.needs(me.can("change", m))?;
    let form = form(cx).await?;
    let conn = cx.conn()?;
    let q = users(cx.q(&conn));
    let Some(user) = q.get::<user::Entity>(id).await? else { return gone(cx, m, id) };
    let name = user.username.clone();
    let back = url(m, format!("{id}/change/"));
    let mut errors = [vec![], vec![]];
    if cx.req.method == Method::POST {
        errors = check_new_password(&form, ["password1", "password2"], &auth::about(&user));
        if errors.iter().all(Vec::is_empty) {
            let user = set_password(q, user, form.text("password1")).await?;
            let message = r#"[{"changed": {"fields": ["Password"]}}]"#.into();
            write_log(q, Action { me: me.id, model: m, id: user.id, title: &name, flag: CHANGE, message }).await?;
            if user.id == me.id {
                sign_in(cx, q, &user).await?;
            }
            cx.flash(SUCCESS, "Password changed successfully.");
            return Ok(Resp::redirect(302, &back));
        }
    }
    let has_errors = errors.iter().any(|e| !e.is_empty());
    let [first, second] = errors;
    let params = obj! {
        "fields" => vec![
            input("password1", "Password", "password", "", first, &auth::HELP),
            input("password2", "Password (again)", "password", "", second, &["Enter the same password as before, for verification."]),
        ],
        "save" => "Change password", "errors" => has_errors.then(|| J::List(vec![HAS_ERRORS.into()])),
        "about" => format!("Enter a new password for the user {name}."),
    };
    let crumbs = crumbs(Some(m), &[(&name, back), ("Change password", String::new())]);
    render(cx, 200, "admin/change_form.html", &format!("Change password: {name}"), &crumbs, params)
}

// Names of objects ###

/// `__str__()` of the objects
async fn titles<R: DBRunner>(q: Q<'_, R>, m: &Model, list: &[Row]) -> Res<Vec<String>> {
    // Only these names have a name of another object in them
    let column = match m.model.as_str() {
        "envnodemodel" => "node_type_id",
        "permission" => "content_type_id",
        _ => return Ok(list.iter().map(|r| rows::title(m, r, &|_| String::new())).collect()),
    };
    let to = m.field(column).and_then(|f| schema::model(f.to.as_deref()?)).ok_or(Error::Http404)?;
    let ids: BTreeSet<i32> = list.iter().filter_map(|r| int(r, column)).collect();
    let names = names(q, to, &ids).await?;
    let name = |r: &Row| {
        let related = int(r, column).and_then(|id| names.get(&id).cloned());
        rows::title(m, r, &|_| related.clone().unwrap_or_else(|| "None".into()))
    };
    Ok(list.iter().map(name).collect())
}

/// The names by the ids, without the names of other objects in them
async fn names<R: DBRunner>(q: Q<'_, R>, m: &Model, ids: &BTreeSet<i32>) -> Res<HashMap<i32, String>> {
    let ids: Vec<i32> = ids.iter().copied().collect();
    let mut ret = HashMap::new();
    for part in ids.chunks(1000) {
        let cond = all_of().add(rows::is_in(&m.pk().column, part.iter().copied()));
        for row in rows::select(at(q, &m.table), &m.table, cond, &Page::default()).await? {
            ret.insert(int(&row, "id").unwrap_or(0), rows::title(m, &row, &|_| String::new()));
        }
    }
    Ok(ret)
}

/// All objects for a list, None if there are too many of them
async fn options<R: DBRunner>(q: Q<'_, R>, m: &Model, cond: Condition) -> Res<Option<Vec<(i32, String)>>> {
    if rows::count(at(q, &m.table), &m.table, cond.clone()).await? > MAX_OPTIONS {
        return Ok(None);
    }
    let order = match m.model.as_str() {
        "user" => "username",
        "group" => "name",
        "permission" => "content_type_id",
        _ => "id",
    };
    let page = Page { order: vec![(order.into(), false), ("id".into(), false)], ..Page::default() };
    let list = rows::select(at(q, &m.table), &m.table, cond, &page).await?;
    let names = titles(q, m, &list).await?;
    Ok(Some(list.iter().map(|r| int(r, "id").unwrap_or(0)).zip(names).collect()))
}

/// The hosts that a lock can have: the free ones and its own ones
fn free_hosts(lock: Option<i32>) -> Condition {
    let ret = Condition::any().add(host::Column::LockedById.is_null());
    match lock {
        Some(id) => ret.add(host::Column::LockedById.eq(id)),
        None => ret,
    }
}

// The table of objects ###

/// The address of the same page with other parameters. None removes a parameter
fn with_query(query: &[(String, String)], changes: &[(&str, Option<String>)]) -> String {
    let mut ret = form_urlencoded::Serializer::new(String::new());
    for (k, v) in query {
        if k != "p" && !changes.iter().any(|(name, _)| name == k) {
            ret.append_pair(k, v);
        }
    }
    for (name, value) in changes {
        if let Some(value) = value {
            ret.append_pair(name, value);
        }
    }
    format!("?{}", ret.finish())
}

struct Filter {
    /// The parameter of the address
    key: String,
    name: String,
    options: Vec<(String, String)>,
}

async fn filter_of<R: DBRunner>(q: Q<'_, R>, m: &Model, name: &str) -> Res<Option<Filter>> {
    let many = m.many.iter().find(|x| x.name == name);
    let field = m.field(name);
    let (verbose, to) = match (field, many) {
        (Some(f), _) => (&f.verbose, f.to.as_deref()),
        (None, Some(x)) => (&x.verbose, Some(x.to.as_str())),
        _ => return Ok(None),
    };
    if let Some(to) = to.and_then(schema::model) {
        let options = options(q, to, all_of()).await?.unwrap_or_default();
        let options = options.into_iter().map(|(id, name)| (id.to_string(), name)).collect();
        return Ok(Some(Filter { key: format!("{name}__id__exact"), name: verbose.clone(), options }));
    }
    let options = match field {
        Some(f) if f.kind == "BooleanField" => vec![("1".into(), "Yes".into()), ("0".into(), "No".into())],
        Some(f) => f.choices.iter().map(|(value, name)| (J::from(value).to_text(), name.clone())).collect(),
        None => vec![],
    };
    Ok(Some(Filter { key: format!("{name}__exact"), name: verbose.clone(), options }))
}

/// The condition of a filter. A wrong value finds nothing
async fn filter_cond<R: DBRunner>(q: Q<'_, R>, m: &Model, name: &str, value: &str) -> Res<SimpleExpr> {
    let nothing = || rows::is_in(&m.pk().column, []);
    if let Some(many) = m.many.iter().find(|x| x.name == name) {
        let Ok(id) = value.parse::<i32>() else { return Ok(nothing()) };
        let list = rows::select(at(q, &many.table), &many.table, one(&many.to_column, id), &Page::default()).await?;
        return Ok(rows::is_in(&m.pk().column, list.iter().filter_map(|r| int(r, &many.from_column))));
    }
    let Some(field) = m.field(name) else { return Ok(nothing()) };
    Ok(rows::parse(field, value).map_or_else(|_| nothing(), |v| rows::eq(&field.column, v)))
}

/// A value of an object for a person
fn show(field: &Field, value: &Value, names: &HashMap<(String, i32), String>) -> String {
    if let Some((_, name)) = field.choices.iter().find(|(v, _)| *v == rows::to_json(field, value)) {
        return name.clone();
    }
    let ret = match field.kind.as_str() {
        "BooleanField" => return if get::<bool>(value) == Some(true) { "Yes" } else { "No" }.into(),
        "DateTimeField" => time_text(get::<Time>(value)),
        "ForeignKey" => get::<i32>(value).and_then(|id| names.get(&(field.column.clone(), id)).cloned()).unwrap_or_default(),
        _ => raw_text(field, value),
    };
    if ret.is_empty() { "-".into() } else { ret }
}

pub async fn change_list(cx: Arc<Cx>, args: Args) -> Answer {
    let ret = list_page(&cx, &args).await;
    answer(&cx, ret)
}

async fn list_page(cx: &Arc<Cx>, args: &Args) -> Answer {
    let me = enter(cx).await?;
    let (site, m) = registered(args.text(0), args.text(1)).ok_or(Error::Http404)?;
    me.needs(me.sees(m))?;
    if cx.req.method == Method::POST {
        let form = form(cx).await?;
        let ids: Vec<i32> = form.list("_selected_action").iter().filter_map(|i| i.parse().ok()).collect();
        if form.text("action") != "delete_selected" || ids.is_empty() {
            cx.flash(ERROR, "Items must be selected in order to perform actions on them. No items have been changed.");
            return Ok(Resp::redirect(302, &format!("{}?{}", cx.req.path, cx.req.raw_query)));
        }
        return delete_objects(cx, &me, m, ids, form.text("post") == "yes", true).await;
    }
    let conn = cx.conn()?;
    let q = cx.q(&conn);

    let mut cond = all_of();
    let search = cx.req.text("q");
    if !site.search.is_empty() {
        for word in search.split_whitespace() {
            let any = site.search.iter().fold(Condition::any(), |any, column| any.add(contains_in(Expr::col(Alias::new(*column)), word)));
            cond = cond.add(any);
        }
    }
    let mut filters = vec![];
    for name in site.filters {
        let Some(filter) = filter_of(q, m, name).await? else { continue };
        let current = cx.req.has(&filter.key);
        if let Some(value) = current {
            cond = cond.add(filter_cond(q, m, name, value).await?);
        }
        let mut list =
            vec![obj! {"name" => "All", "url" => with_query(&cx.req.query, &[(&filter.key, None)]), "selected" => current.is_none()}];
        list.extend(filter.options.iter().map(|(value, name)| {
            obj! {"name" => name, "url" => with_query(&cx.req.query, &[(&filter.key, Some(value.clone()))]), "selected" => current == Some(value)}
        }));
        filters.push(obj! {"name" => filter.name, "options" => list});
    }

    // `o=2` is the second column, `o=-2` is the opposite order
    let sort = cx.req.has("o").and_then(|o| o.parse::<i32>().ok()).filter(|o| (1..=site.list.len()).contains(&(o.unsigned_abs() as usize)));
    let column = |name: &str| m.field(name).map_or_else(|| name.to_owned(), |f| f.column.clone());
    let order = match sort {
        Some(o) => (column(site.list[o.unsigned_abs() as usize - 1]), o < 0),
        None => (column(site.order.trim_start_matches('-')), site.order.starts_with('-')),
    };
    let total = rows::count(at(q, &m.table), &m.table, cond.clone()).await?;
    let pages = Ord::max(total.div_ceil(PER_PAGE), 1);
    let page = cx.req.get("p").and_then(|p| p.parse::<u64>().ok()).map_or(1, |p| Ord::clamp(p, 1, pages));
    let order = vec![order, ("id".into(), true)];
    let window = Page { order, limit: Some(PER_PAGE), offset: (page - 1) * PER_PAGE };
    let list = rows::select(at(q, &m.table), &m.table, cond, &window).await?;

    let fields: Vec<&Field> = site.list.iter().filter_map(|name| m.field(name)).collect();
    let mut related = HashMap::new();
    for f in fields.iter().filter(|f| f.kind == "ForeignKey") {
        let Some(to) = f.to.as_deref().and_then(schema::model) else { continue };
        let ids = list.iter().filter_map(|r| int(r, &f.column)).collect();
        related.extend(names(q, to, &ids).await?.into_iter().map(|(id, name)| ((f.column.clone(), id), name)));
    }
    let object_names = if fields.is_empty() { titles(q, m, &list).await? } else { vec![] };
    let table = list.iter().enumerate().map(|(n, row)| {
        let id = int(row, "id").unwrap_or(0);
        let cells: Vec<J> = match object_names.get(n) {
            Some(name) => vec![if name.trim().is_empty() { "-".into() } else { name.into() }],
            None => fields.iter().map(|f| row.get(&f.column).map(|v| show(f, v, &related)).into()).collect(),
        };
        obj! {"id" => id, "url" => url(m, format!("{id}/change/")), "cells" => cells}
    });
    let table = table.collect::<Vec<_>>();
    let mut heads: Vec<J> = fields
        .iter()
        .enumerate()
        .map(|(n, f)| {
            let n = n as i32 + 1;
            let (next, arrow) = match sort {
                Some(o) if o == n => (-n, " ▲"),
                Some(o) if o == -n => (n, " ▼"),
                _ => (n, ""),
            };
            obj! {"name" => capital(&f.verbose), "arrow" => arrow, "url" => with_query(&cx.req.query, &[("o", Some(next.to_string()))])}
        })
        .collect();
    if heads.is_empty() {
        heads.push(obj! {"name" => capital(&m.verbose)});
    }
    let turn = |p: u64| with_query(&cx.req.query, &[("p", Some(p.to_string()))]);
    let keep = cx.req.query.iter().filter(|(k, _)| k != "q" && k != "p").map(|(k, v)| J::List(vec![k.into(), v.into()]));
    let params = obj! {
        "searchable" => !site.search.is_empty(), "search" => search, "keep" => keep.collect::<Vec<_>>(), "filters" => filters,
        "add" => me.can("add", m).then(|| url(m, "add/")), "can_delete" => me.can("delete", m), "heads" => heads, "rows" => table,
        "total" => total, "verbose" => &m.verbose, "verbose_plural" => &m.verbose_plural, "page" => page, "pages" => pages,
        "prev" => (page > 1).then(|| turn(page - 1)), "next" => (page < pages).then(|| turn(page + 1)),
    };
    render(cx, 200, "admin/change_list.html", &capital(&m.verbose_plural), &crumbs(Some(m), &[]), params)
}

// The form of an object ###

enum Item {
    Field(&'static Field),
    Many(&'static Many),
}

impl Item {
    fn name(&self) -> &'static str {
        match self {
            Item::Field(f) => &f.name,
            Item::Many(x) => &x.name,
        }
    }
    fn label(&self) -> String {
        match self {
            Item::Field(f) => capital(&f.verbose),
            Item::Many(x) => capital(&x.verbose),
        }
    }
}

fn items(site: &Registered, m: &'static Model) -> Vec<Item> {
    if site.fields.is_empty() {
        let fields = m.fields.iter().filter(|f| !f.primary_key && !f.readonly && f.auto.is_none()).map(Item::Field);
        return fields.chain(m.many.iter().filter(|x| !x.readonly).map(Item::Many)).collect();
    }
    let item = |name: &&str| m.field(name).map(Item::Field).or_else(|| m.many.iter().find(|x| x.name == *name).map(Item::Many));
    site.fields.iter().filter_map(item).collect()
}

/// What the fields of the form have, as texts
type Texts = BTreeMap<String, Vec<String>>;

fn raw_text(field: &Field, value: &Value) -> String {
    match field.kind.as_str() {
        "DateTimeField" => get::<Time>(value).map_or_else(String::new, |t| py::local(&t).format("%Y-%m-%d %H:%M:%S%.f").to_string()),
        "JSONField" => match rows::to_json(field, value) {
            serde_json::Value::Null => String::new(),
            json => serde_json::to_string_pretty(&json).unwrap_or_default(),
        },
        "DurationField" => rows::duration(value).map_or_else(String::new, |d| py::duration_string(&d)),
        _ => match rows::to_json(field, value) {
            serde_json::Value::Null => String::new(),
            serde_json::Value::String(s) => s,
            other => J::from(&other).to_text(),
        },
    }
}

async fn many_ids<R: DBRunner>(q: Q<'_, R>, many: &Many, id: i32) -> Res<BTreeSet<i32>> {
    let list = rows::select(at(q, &many.table), &many.table, one(&many.from_column, id), &Page::default()).await?;
    Ok(list.iter().filter_map(|r| int(r, &many.to_column)).collect())
}

async fn texts_of_row<R: DBRunner>(q: Q<'_, R>, items: &[Item], id: Option<i32>, row: &Row) -> Res<Texts> {
    let mut ret = Texts::new();
    for item in items {
        let texts = match item {
            Item::Field(f) if f.kind == "BooleanField" => {
                if row.get(&f.column).and_then(get::<bool>) == Some(true) {
                    vec!["on".to_owned()]
                } else {
                    vec![]
                }
            }
            Item::Field(f) => vec![row.get(&f.column).map_or_else(String::new, |v| raw_text(f, v))],
            Item::Many(x) => match id {
                Some(id) => many_ids(q, x, id).await?.iter().map(i32::to_string).collect(),
                None => vec![],
            },
        };
        ret.insert(item.name().into(), texts);
    }
    Ok(ret)
}

/// A text from a form: a browser sends the ends of lines as \r\n
fn typed(text: &str) -> String {
    text.replace("\r\n", "\n").trim().to_owned()
}

fn texts_of_form(items: &[Item], form: &Form) -> Texts {
    let texts = |item: &Item| {
        let name = item.name();
        match item {
            Item::Many(_) => {
                let list = form.list(name);
                list.iter().flat_map(|t| t.split(',')).map(|t| t.trim().to_owned()).filter(|t| !t.is_empty()).collect()
            }
            Item::Field(f) if f.kind == "BooleanField" => {
                let on = form.has(name) && !matches!(form.text(name), "" | "0" | "false" | "False");
                if on { vec!["on".to_owned()] } else { vec![] }
            }
            // The forms of Django have two fields for a time
            Item::Field(f) if f.kind == "DateTimeField" && !form.has(name) => {
                let text = format!("{} {}", form.text(&format!("{name}_0")), form.text(&format!("{name}_1")));
                vec![text.trim().to_owned()]
            }
            Item::Field(_) => vec![typed(form.text(name))],
        }
    };
    items.iter().map(|item| (item.name().to_owned(), texts(item))).collect()
}

type Errors = BTreeMap<String, Vec<String>>;

#[derive(Default)]
struct Parsed {
    values: Row,
    many: BTreeMap<String, BTreeSet<i32>>,
    errors: Errors,
}

impl Parsed {
    fn error(&mut self, name: &str, text: impl Into<String>) {
        self.errors.entry(name.into()).or_default().push(text.into());
    }
}

/// An empty value of a field that can be empty
fn empty_value(f: &Field) -> Option<Value> {
    if f.null {
        return Some(rows::null(f));
    }
    match f.kind.as_str() {
        _ if !f.blank => None,
        "CharField" | "TextField" => Some("".into()),
        _ => rows::default(f),
    }
}

async fn parse<R: DBRunner>(q: Q<'_, R>, m: &Model, items: &[Item], id: Option<i32>, old: Option<&Row>, texts: &Texts) -> Res<Parsed> {
    let mut ret = Parsed::default();
    for item in items {
        let list = texts.get(item.name()).map_or(&[][..], Vec::as_slice);
        match item {
            Item::Field(f) => {
                let text = list.first().map_or("", String::as_str);
                // What nobody has edited must stay as it is: a text with spaces around it, a duration in another form, NULL
                // instead of an empty text. The test suites don't send all fields, so a required one can be empty here
                let same = old.and_then(|r| r.get(&f.column)).filter(|v| typed(&raw_text(f, v)) == text);
                let value = if let Some(same) = same.filter(|_| f.kind != "BooleanField") {
                    Ok(same.clone())
                } else if f.kind == "BooleanField" {
                    Ok((!text.is_empty()).into())
                } else if text.is_empty() {
                    empty_value(f).ok_or_else(|| REQUIRED.to_owned())
                } else if f.choices.is_empty() || f.choices.iter().any(|(v, _)| J::from(v).to_text() == text) {
                    rows::parse(f, text)
                } else {
                    Err(format!("Select a valid choice. {text} is not one of the available choices."))
                };
                match value {
                    Err(e) => ret.error(&f.name, e),
                    Ok(value) => {
                        if let (Some(to), Some(other)) = (f.to.as_deref().and_then(schema::model), get::<i32>(&value))
                            && row_of(q, to, other).await?.is_none()
                        {
                            ret.error(&f.name, NO_CHOICE);
                        }
                        ret.values.insert(f.column.clone(), value);
                    }
                }
            }
            Item::Many(x) => {
                let ids: Option<BTreeSet<i32>> = list.iter().map(|t| t.parse().ok()).collect();
                let Some(ids) = ids else {
                    ret.error(&x.name, "Enter a list of numbers.");
                    continue;
                };
                if ids.is_empty() && !x.blank {
                    ret.error(&x.name, REQUIRED);
                }
                let to = schema::model(&x.to).ok_or(Error::Http404)?;
                let found =
                    rows::count(at(q, &to.table), &to.table, all_of().add(rows::is_in(&to.pk().column, ids.iter().copied()))).await?;
                if found != ids.len() as u64 {
                    ret.error(&x.name, "Select a valid choice. Some of them are not among the available choices.");
                }
                ret.many.insert(x.name.clone(), ids);
            }
        }
    }
    clean(q, m, id, &mut ret).await?;
    Ok(ret)
}

/// The rules of the models that are not in the descriptions of the fields
async fn clean<R: DBRunner>(q: Q<'_, R>, m: &Model, id: Option<i32>, p: &mut Parsed) -> Res<()> {
    let text = |p: &Parsed, name: &str| p.values.get(name).and_then(get::<String>).unwrap_or_default();
    match m.model.as_str() {
        "regressionmodel" if !p.values.contains_key("jobs") && p.errors.get("jobs").is_some_and(|e| e == &[REQUIRED]) => {
            // It can be left blank, then the server counts the jobs
            p.errors.remove("jobs");
            let count = match id {
                Some(id) => regression::linked_jobs(q, id).await?.len() as i32,
                None => 0,
            };
            p.values.insert("jobs".into(), count.into());
        }
        "hwfarmnodelocktypemodel" => {
            for (column, name) in [("bg_color", "Background"), ("fg_color", "Foreground")] {
                let color = text(p, column);
                let is_hex = color.strip_prefix('#').is_some_and(|c| matches!(c.len(), 3 | 6) && c.bytes().all(|b| b.is_ascii_hexdigit()));
                if !color.is_empty() && !is_hex {
                    p.error(column, format!("{name} color is invalid, must be #000000"));
                }
            }
        }
        "hwfarmnodelockmodel" => {
            let ids = p.many.get("hw_nodes").cloned().unwrap_or_default();
            // The rows are locked, so two users can't lock the same host at the same time
            let hosts = q.find::<host::Entity>(all_of().add(host::Column::Id.is_in(ids))).lock_exclusive().all(q.run).await?;
            for h in hosts.iter().filter(|h| h.locked_by_id.is_some() && h.locked_by_id != id) {
                p.error("hw_nodes", format!("Node '#{}, {}' is already locked", h.id, h.name));
            }
        }
        "user" => {
            if !text(p, "username").is_empty() && !auth::is_username(&text(p, "username")) {
                p.error("username", "Enter a valid username. This value may contain only letters, numbers, and @/./+/-/_ characters.");
            }
            if !text(p, "email").is_empty() && !auth::is_email(&text(p, "email")) {
                p.error("email", "Enter a valid email address.");
            }
        }
        _ => {}
    }
    let singles = m.fields.iter().filter(|f| f.unique && !f.primary_key).map(|f| vec![f.name.clone()]);
    for names in singles.chain(m.unique_together.iter().cloned()) {
        let mut cond = all_of();
        let fields: Vec<&Field> = names.iter().filter_map(|n| m.field(n)).collect();
        let values: Option<Vec<_>> = fields.iter().map(|f| p.values.get(&f.column).map(|v| (f, v.clone()))).collect();
        let Some(values) = values else { continue };
        for (f, value) in values {
            cond = cond.add(rows::eq(&f.column, value));
        }
        if let Some(id) = id {
            cond = cond.add(Expr::col(Alias::new(&m.pk().column)).ne(id));
        }
        if rows::count(at(q, &m.table), &m.table, cond).await? > 0 {
            let labels: Vec<String> = fields.iter().map(|f| capital(&f.verbose)).collect();
            p.error(&names[0], format!("{} with this {} already exists.", capital(&m.verbose), labels.join(" and ")));
        }
    }
    Ok(())
}

/// The fields for the template
async fn controls<R: DBRunner>(q: Q<'_, R>, m: &Model, items: &[Item], id: Option<i32>, texts: &Texts, errors: &Errors) -> Res<Vec<J>> {
    let mut ret = vec![];
    for item in items {
        let list = texts.get(item.name()).map_or(&[][..], Vec::as_slice);
        let text = list.first().map_or("", String::as_str);
        let option = |value: &str, name: &str| obj! {"value" => value, "name" => name, "selected" => list.iter().any(|t| t == value)};
        let blank = || obj! {"value" => "", "name" => "---------", "selected" => text.is_empty()};
        let (help, required, to) = match item {
            Item::Field(f) => (&f.help, !f.blank && f.kind != "BooleanField", f.to.as_deref()),
            Item::Many(x) => (&x.help, !x.blank, Some(x.to.as_str())),
        };
        let mut help: Vec<J> = if help.is_empty() { vec![] } else { vec![help.into()] };
        let mut c = obj! {"name" => item.name(), "label" => item.label(), "errors" => errors.get(item.name()).cloned().unwrap_or_default()};
        let J::Dict(c_) = &mut c else { continue };
        let (mut kind, mut value) = ("text", J::from(text));
        let mut choices = None;
        if let Some(to) = to.and_then(schema::model) {
            let cond = if item.name() == "hw_nodes" && m.model == "hwfarmnodelockmodel" { free_hosts(id) } else { all_of() };
            let is_many = matches!(item, Item::Many(_));
            if let Some(found) = options(q, to, cond).await? {
                kind = if is_many { "multiple" } else { "select" };
                let mut options: Vec<J> = if is_many { vec![] } else { vec![blank()] };
                options.extend(found.iter().map(|(id, name)| option(&id.to_string(), name)));
                choices = Some(options);
                if is_many {
                    help.push("Hold down “Control”, or “Command” on a Mac, to select more than one.".into());
                }
            } else if is_many {
                kind = "textarea";
                value = list.join(", ").into();
                help.push("The ids with commas between them".into());
            } else {
                c_.set("short", true);
                help.push(format!("The id of an object. There are too many of them for a list: {}", capital(&to.verbose_plural)).into());
            }
            // A link to the object that is chosen now
            let current = if is_many { None } else { text.parse::<i32>().ok() };
            if let Some(other) = current.filter(|_| exists(&to.app, &to.model))
                && let Some(row) = row_of(q, to, other).await?
            {
                c_.set("link", url(to, format!("{other}/change/")));
                c_.set("link_text", titles(q, to, &[row]).await?.pop());
            }
        } else if let Item::Field(f) = item {
            if !f.choices.is_empty() {
                kind = "select";
                let mut options: Vec<J> = if f.blank || f.default.is_none() { vec![blank()] } else { vec![] };
                options.extend(f.choices.iter().map(|(v, name)| option(&J::from(v).to_text(), name)));
                choices = Some(options);
            }
            match f.kind.as_str() {
                "BooleanField" => {
                    kind = "checkbox";
                    value = (!text.is_empty()).into();
                }
                "TextField" | "JSONField" => kind = "textarea",
                "CharField" => c_.set("max", f.max_length.map(|n| n as i64)),
                "DateTimeField" => help.push(format!("YYYY-MM-DD HH:MM:SS, the time zone is {}", py::time_zone().name()).into()),
                "IntegerField" | "BigIntegerField" | "FloatField" | "PositiveSmallIntegerField" => c_.set("short", true),
                _ => {}
            }
        }
        c_.set("type", kind);
        c_.set("value", value);
        c_.set("options", choices);
        c_.set("help", help);
        c_.set("required", required);
        ret.push(c);
    }
    Ok(ret)
}

/// A row of the table under the form
#[derive(Default, Clone)]
struct Line {
    id: Option<i32>,
    deleted: bool,
    texts: Vec<String>,
    values: Row,
    errors: Vec<Vec<String>>,
}

impl Inline {
    fn model(&self) -> Res<&'static Model> {
        schema::model(self.label).ok_or(Error::Http404)
    }
    fn fields(&self) -> Res<Vec<&'static Field>> {
        let m = self.model()?;
        Ok(self.fields.iter().filter_map(|n| m.field(n)).collect())
    }

    async fn rows<R: DBRunner>(&self, q: Q<'_, R>, id: i32) -> Res<Vec<Row>> {
        let page = Page { order: vec![("id".into(), false)], ..Page::default() };
        rows::select(q, &self.model()?.table, one(self.parent, id), &page).await
    }

    async fn lines<R: DBRunner>(&self, q: Q<'_, R>, id: i32) -> Res<Vec<Line>> {
        let fields = self.fields()?;
        let line = |r: Row| Line {
            id: int(&r, "id"),
            texts: fields.iter().map(|f| r.get(&f.column).map_or_else(String::new, |v| raw_text(f, v))).collect(),
            ..Line::default()
        };
        Ok(self.rows(q, id).await?.into_iter().map(line).collect())
    }

    /// The rows of the form. The empty new ones are skipped
    async fn parse<R: DBRunner>(&self, q: Q<'_, R>, form: &Form) -> Res<Vec<Line>> {
        let fields = self.fields()?;
        let total = form.text(&format!("{}-TOTAL_FORMS", self.prefix)).parse::<usize>().unwrap_or(0).min(1000);
        let mut ret: Vec<Line> = vec![];
        for n in 0..total {
            let name = |field: &str| format!("{}-{n}-{field}", self.prefix);
            let texts: Vec<String> = fields.iter().map(|f| form.text(&name(&f.name)).trim().to_owned()).collect();
            let id = form.text(&name("id")).parse::<i32>().ok();
            let deleted = form.has(&name("DELETE"));
            if id.is_none() && (deleted || texts.iter().all(String::is_empty)) {
                continue;
            }
            let mut line = Line { id, deleted, errors: vec![vec![]; fields.len()], texts, values: Row::new() };
            for (n, f) in fields.iter().enumerate().filter(|_| !deleted) {
                let text = &line.texts[n];
                let value = if text.is_empty() { empty_value(f).ok_or_else(|| REQUIRED.to_owned()) } else { rows::parse(f, text) };
                match value {
                    Err(e) => line.errors[n].push(e),
                    Ok(value) => {
                        if let (Some(to), Some(other)) = (f.to.as_deref().and_then(schema::model), get::<i32>(&value))
                            && row_of(q, to, other).await?.is_none()
                        {
                            line.errors[n].push(NO_CHOICE.into());
                        }
                        line.values.insert(f.column.clone(), value);
                    }
                }
            }
            if !deleted && ret.iter().any(|other| !other.deleted && other.values == line.values) {
                line.errors[0].push("It is a duplicate of another row.".into());
            }
            ret.push(line);
        }
        Ok(ret)
    }

    /// Returns what has changed, for the log
    async fn save<R: DBRunner>(&self, q: Q<'_, R>, id: i32, lines: &[Line]) -> Res<Vec<J>> {
        let m = self.model()?;
        let old: HashMap<i32, Row> = self.rows(q, id).await?.into_iter().filter_map(|r| Some((int(&r, "id")?, r))).collect();
        let mut log = vec![];
        let mut note = |action: &str, row: &Row| {
            let what = obj! {"name" => &m.verbose, "object" => rows::title(m, row, &|_| String::new())};
            log.push(J::Dict(py::Dict(vec![(action.into(), what)])));
        };
        // The deleted rows go first: a new row can be the same as one of them
        for line in lines.iter().filter(|l| l.deleted) {
            if let Some((line, row)) = line.id.and_then(|i| old.get_key_value(&i)) {
                rows::delete(q, &m.table, one("id", *line)).await?;
                note("deleted", row);
            }
        }
        for line in lines.iter().filter(|l| !l.deleted) {
            match line.id {
                Some(line_id) => {
                    // The id comes from the browser: a row of another object must not change
                    let Some(row) = old.get(&line_id) else { continue };
                    if line.values.iter().any(|(k, v)| row.get(k) != Some(v)) {
                        rows::update(q, &m.table, line.values.clone(), one("id", line_id)).await?;
                        note("changed", &line.values);
                    }
                }
                None => {
                    let mut values = line.values.clone();
                    values.insert(self.parent.into(), id.into());
                    note("added", &rows::insert(q, &m.table, values).await?);
                }
            }
        }
        Ok(log)
    }

    fn params(&self, lines: &[Line]) -> Res<J> {
        let fields = self.fields()?;
        let cell = |f: &Field| obj! {"name" => &f.name, "label" => capital(&f.verbose), "max" => f.max_length.map(|n| n as i64)};
        let row = |(n, line): (usize, &Line)| {
            let cells = fields.iter().enumerate().map(|(i, f)| {
                let mut c = cell(f);
                if let J::Dict(d) = &mut c {
                    d.set("name", format!("{}-{n}-{}", self.prefix, f.name));
                    d.set("value", line.texts.get(i));
                    d.set("errors", line.errors.get(i).cloned().unwrap_or_default());
                }
                c
            });
            obj! {"name" => format!("{}-{n}", self.prefix), "id" => line.id, "deleted" => line.deleted, "fields" => cells.collect::<Vec<_>>()}
        };
        let heads = fields.iter().map(|f| if f.to.is_some() { format!("{} id", capital(&f.verbose)) } else { capital(&f.verbose) });
        Ok(obj! {
            "title" => capital(&self.model()?.verbose_plural), "prefix" => self.prefix, "heads" => heads.collect::<Vec<_>>(),
            "initial" => lines.iter().filter(|l| l.id.is_some()).count() as i64,
            "fields" => fields.iter().map(|f| cell(f)).collect::<Vec<_>>(), "rows" => lines.iter().enumerate().map(row).collect::<Vec<_>>(),
        })
    }
}

/// The object that is saved, or the form with its errors
enum Saved {
    Done { id: i32, title: String },
    Wrong { texts: Texts, errors: Errors, lines: Vec<Line> },
    Gone,
}

async fn save<R: DBRunner>(q: Q<'_, R>, me: i32, site: &Registered, m: &'static Model, id: Option<i32>, form: &Form) -> Res<Saved> {
    let items = items(site, m);
    let old = match id {
        Some(id) => match row_of(q, m, id).await? {
            Some(row) => Some(row),
            None => return Ok(Saved::Gone),
        },
        None => None,
    };
    let texts = texts_of_form(&items, form);
    let mut parsed = parse(q, m, &items, id, old.as_ref(), &texts).await?;
    let lines = match site.inline {
        Some(inline) => inline.parse(q, form).await?,
        None => vec![],
    };
    if !parsed.errors.is_empty() || lines.iter().any(|l| l.errors.iter().any(|e| !e.is_empty())) {
        return Ok(Saved::Wrong { texts, errors: parsed.errors, lines });
    }

    let mut changed: Vec<String> = vec![];
    let new_id = if let (Some(id), Some(old)) = (id, &old) {
        for item in &items {
            let is_changed = match item {
                Item::Field(f) => parsed.values.get(&f.column) != old.get(&f.column),
                Item::Many(x) => parsed.many.get(&x.name) != Some(&many_ids(q, x, id).await?),
            };
            if is_changed {
                changed.push(item.label());
            }
        }
        for f in m.fields.iter().filter(|f| f.auto.as_deref() == Some("now")) {
            parsed.values.insert(f.column.clone(), py::now().into());
        }
        rows::update(at(q, &m.table), &m.table, parsed.values.clone(), one(&m.pk().column, id)).await?;
        id
    } else {
        for f in m.fields.iter().filter(|f| !f.primary_key) {
            if !parsed.values.contains_key(&f.column) {
                let value = rows::default(f).or_else(|| f.null.then(|| rows::null(f)));
                parsed.values.insert(f.column.clone(), value.or_else(|| empty_value(f)).unwrap_or_else(|| "".into()));
            }
        }
        int(&rows::insert(at(q, &m.table), &m.table, parsed.values.clone()).await?, "id").unwrap_or(0)
    };
    for x in &m.many {
        let Some(ids) = parsed.many.get(&x.name) else { continue };
        let (now, q) = (many_ids(q, x, new_id).await?, at(q, &x.table));
        for other in now.difference(ids) {
            rows::delete(q, &x.table, one(&x.from_column, new_id).add(rows::eq(&x.to_column, *other))).await?;
        }
        for other in ids.difference(&now) {
            let values = Row::from([(x.from_column.clone(), new_id.into()), (x.to_column.clone(), (*other).into())]);
            rows::insert(q, &x.table, values).await?;
        }
    }
    let inline_log = match site.inline {
        Some(inline) => inline.save(q, new_id, &lines).await?,
        None => vec![],
    };
    after_save(q, m, new_id).await?;

    let row = row_of(q, m, new_id).await?.ok_or(Error::Http404)?;
    let title = titles(q, m, &[row]).await?.pop().unwrap_or_default();
    let mut log = vec![];
    if id.is_none() {
        log.push(obj! {"added" => obj! {}});
    } else if !changed.is_empty() {
        log.push(obj! {"changed" => obj! {"fields" => changed}});
    }
    log.extend(inline_log);
    let flag = if id.is_none() { ADDITION } else { CHANGE };
    write_log(q, Action { me, model: m, id: new_id, title: &title, flag, message: J::List(log).dumps() }).await?;
    Ok(Saved::Done { id: new_id, title })
}

/// What `save()` of the models does
async fn after_save<R: DBRunner>(q: Q<'_, R>, m: &Model, id: i32) -> Res<()> {
    match m.model.as_str() {
        "jobmodel" => {
            if let Some(regr) = q.get::<job::Entity>(id.into()).await?.and_then(|j| j.regression_original_id) {
                regression::set_first_last_job(q, regr).await?;
            }
        }
        "hwfarmnodelockmodel" => {
            if let Some(lock) = q.get::<lock::Entity>(id.into()).await? {
                locks::lock_hosts(q, &lock).await?;
            }
        }
        _ => {}
    }
    Ok(())
}

/// The object is deleted, or there was no such object
fn gone(cx: &Cx, m: &Model, id: i64) -> Answer {
    cx.flash(ERROR, format!("{} with ID “{id}” doesn’t exist. Perhaps it was deleted?", capital(&m.verbose)));
    Ok(Resp::redirect(302, "/admin/"))
}

pub async fn to_change(cx: Arc<Cx>, args: Args) -> Answer {
    enter(&cx).await?;
    let (_, m) = registered(args.text(0), args.text(1)).ok_or(Error::Http404)?;
    Ok(Resp::redirect(302, &url(m, format!("{}/change/", args.id(2)))))
}

pub async fn add(cx: Arc<Cx>, args: Args) -> Answer {
    let ret = if (args.text(0), args.text(1)) == ("auth", "user") { add_user(&cx).await } else { change_page(&cx, &args, None).await };
    answer(&cx, ret)
}

pub async fn change(cx: Arc<Cx>, args: Args) -> Answer {
    let ret = change_page(&cx, &args, Some(args.id(2))).await;
    answer(&cx, ret)
}

async fn change_page(cx: &Arc<Cx>, args: &Args, long_id: Option<i64>) -> Answer {
    let me = enter(cx).await?;
    let (site, m) = registered(args.text(0), args.text(1)).ok_or(Error::Http404)?;
    let id = match long_id {
        Some(n) => match i32::try_from(n) {
            Ok(n) => Some(n),
            Err(_) => return gone(cx, m, n),
        },
        None => None,
    };
    let can_edit = me.can(if id.is_some() { "change" } else { "add" }, m);
    me.needs(can_edit || (id.is_some() && me.sees(m)))?;
    let form = form(cx).await?;
    let is_post = cx.req.method == Method::POST;
    let (mut texts, mut errors, mut lines) = (Texts::new(), Errors::new(), vec![]);
    let mut is_wrong = false;
    if is_post {
        me.needs(can_edit)?;
        let (form, my_id) = (Arc::new(form), me.id);
        let copy = form.clone();
        match tx!(cx, |q| save(q, my_id, site, m, id, &copy).await)? {
            Saved::Gone => return gone(cx, m, long_id.unwrap_or(0)),
            Saved::Done { id: new_id, title } => {
                let action = if id.is_some() { "changed" } else { "added" };
                let page = |rest: &str| Ok(Resp::redirect(302, &url(m, rest)));
                let done = format!("The {} “{title}” was {action} successfully.", m.verbose);
                if form.has("_continue") {
                    cx.flash(SUCCESS, format!("{done} You may edit it again below."));
                    return page(&format!("{new_id}/change/"));
                }
                if form.has("_addanother") && me.can("add", m) {
                    cx.flash(SUCCESS, format!("{done} You may add another {} below.", m.verbose));
                    return page("add/");
                }
                cx.flash(SUCCESS, done);
                return if me.sees(m) { page("") } else { Ok(Resp::redirect(302, "/admin/")) };
            }
            Saved::Wrong { texts: t, errors: e, lines: l } => (texts, errors, lines, is_wrong) = (t, e, l, true),
        }
    }

    let conn = cx.conn()?;
    let q = cx.q(&conn);
    let items = items(site, m);
    let row = match id {
        Some(id) => match row_of(q, m, id).await? {
            Some(row) => row,
            None => return gone(cx, m, id.into()),
        },
        None => m.fields.iter().filter_map(|f| Some((f.column.clone(), rows::default(f)?))).collect(),
    };
    if !is_wrong {
        texts = texts_of_row(q, &items, id, &row).await?;
        if let (Some(inline), Some(id)) = (site.inline, id) {
            lines = inline.lines(q, id).await?;
        }
    }
    let name = match id {
        Some(_) => titles(q, m, std::slice::from_ref(&row)).await?.pop().unwrap_or_default(),
        None => format!("Add {}", m.verbose),
    };
    let title = match id {
        Some(_) if !can_edit => format!("View {}: {name}", m.verbose),
        Some(_) => format!("Change {}: {name}", m.verbose),
        None => name.clone(),
    };
    let password = row.get("password").and_then(get::<String>).filter(|_| m.model == "user" && id.is_some());
    let params = obj! {
        "fields" => controls(q, m, &items, id, &texts, &errors).await?, "readonly" => !can_edit, "more" => true, "back" => url(m, ""),
        "errors" => is_wrong.then(|| J::List(vec![HAS_ERRORS.into()])),
        "history" => id.map(|id| url(m, format!("{id}/history/"))),
        "delete" => id.filter(|_| me.can("delete", m)).map(|id| url(m, format!("{id}/delete/"))),
        "inline" => match site.inline { Some(inline) => inline.params(&lines)?, None => J::Null },
        "password_url" => password.as_ref().filter(|_| can_edit).zip(id).map(|(_, id)| url(m, format!("{id}/password/"))),
        "password_state" => password.map(|p| if p.starts_with('!') || p.is_empty() { "No password is set." } else { "It is set, but nobody can see it." }),
    };
    render(cx, 200, "admin/change_form.html", &title, &crumbs(Some(m), &[(&name, String::new())]), params)
}

/// Asks only for the name and the password, the rest is on the next page
async fn add_user(cx: &Arc<Cx>) -> Answer {
    let me = enter(cx).await?;
    let m = schema::model("auth.user").ok_or(Error::Http404)?;
    // Somebody who only adds users could give them more rights than he has, so Django asks for both permissions
    me.needs(me.can("add", m) && me.can("change", m))?;
    let form = form(cx).await?;
    let name = form.text("username").trim().to_owned();
    let mut errors = [vec![], vec![], vec![]];
    if cx.req.method == Method::POST {
        let conn = cx.conn()?;
        let q = users(cx.q(&conn));
        let name_error = if name.is_empty() {
            Some(REQUIRED)
        } else if !auth::is_username(&name) {
            Some("Enter a valid username. This value may contain only letters, numbers, and @/./+/-/_ characters.")
        } else if q.count::<user::Entity>(all_of().add(user::Column::Username.eq(&name))).await? > 0 {
            Some("A user with that username already exists.")
        } else {
            None
        };
        let [first, second] = check_new_password(&form, ["password1", "password2"], &[("username", &name)]);
        errors = [name_error.map(str::to_owned).into_iter().collect(), first, second];
        if errors.iter().all(Vec::is_empty) {
            let password = make_password(form.text("password1").to_owned()).await?;
            let am = user::ActiveModel {
                username: Set(name.clone()),
                password: Set(password),
                first_name: Set(String::new()),
                last_name: Set(String::new()),
                email: Set(String::new()),
                is_active: Set(true),
                is_staff: Set(false),
                is_superuser: Set(false),
                date_joined: Set(py::now()),
                last_login: Set(None),
                ..Default::default()
            };
            let my_id = me.id;
            let id = tx!(cx, |q| {
                let user = users(q).insert::<user::Entity>(am).await?;
                let message = r#"[{"added": {}}]"#.into();
                write_log(q, Action { me: my_id, model: m, id: user.id, title: &user.username, flag: ADDITION, message }).await?;
                Ok(user.id)
            })?;
            cx.flash(SUCCESS, format!("The user “{name}” was added successfully. You may edit it again below."));
            return Ok(Resp::redirect(302, &if form.has("_addanother") { url(m, "add/") } else { url(m, format!("{id}/change/")) }));
        }
    }
    let has_errors = errors.iter().any(|e| !e.is_empty());
    let [name_errors, first, second] = errors;
    let help = m.field("username").map_or("", |f| &f.help);
    let params = obj! {
        "fields" => vec![
            input("username", "Username", "text", &name, name_errors, &[help]),
            input("password1", "Password", "password", "", first, &auth::HELP),
            input("password2", "Password confirmation", "password", "", second, &["Enter the same password as before, for verification."]),
        ],
        "more" => true, "errors" => has_errors.then(|| J::List(vec![HAS_ERRORS.into()])),
        "about" => "After you’ve created a user, you’ll be able to edit more user options.",
    };
    render(cx, 200, "admin/change_form.html", "Add user", &crumbs(Some(m), &[("Add user", String::new())]), params)
}

// Deletion ###

/// Everything that goes away with some objects
#[derive(Default)]
struct Doomed {
    /// In the order they were found: an object goes before the ones that refer to it
    objects: Vec<(&'static Model, BTreeSet<i32>)>,
    /// The columns that get NULL: (table, column, ids)
    cleared: Vec<(&'static str, &'static Field, Vec<i32>)>,
    /// The rows of the relations: (table, column, ids)
    links: Vec<(&'static str, &'static str, Vec<i32>)>,
}

async fn doomed<R: DBRunner>(q: Q<'_, R>, m: &'static Model, ids: BTreeSet<i32>) -> Res<Doomed> {
    let mut ret = Doomed::default();
    let mut queue = vec![(m, ids)];
    while let Some((m, ids)) = queue.pop() {
        let seen = |ids: BTreeSet<i32>, ret: &Doomed| -> BTreeSet<i32> {
            let is_new = |id: &i32| !ret.objects.iter().any(|(other, list)| other.table == m.table && list.contains(id));
            ids.into_iter().filter(is_new).collect()
        };
        let ids = seen(ids, &ret);
        if ids.is_empty() {
            continue;
        }
        let list: Vec<i32> = ids.iter().copied().collect();
        ret.objects.push((m, ids));
        let label = m.label();
        for other in schema::models() {
            for f in other.fields.iter().filter(|f| f.to.as_ref() == Some(&label)) {
                if f.on_delete.as_deref() == Some("SET_NULL") {
                    ret.cleared.push((&other.table, f, list.clone()));
                    continue;
                }
                let mut found = BTreeSet::new();
                for part in list.chunks(1000) {
                    let cond = all_of().add(rows::is_in(&f.column, part.iter().copied()));
                    found.extend(rows::ids(at(q, &other.table), &other.table, cond).await?);
                }
                queue.push((other, found));
            }
            for x in &other.many {
                if x.to == label {
                    ret.links.push((&x.table, &x.to_column, list.clone()));
                }
                if other.table == m.table {
                    ret.links.push((&x.table, &x.from_column, list.clone()));
                }
            }
        }
    }
    Ok(ret)
}

impl Doomed {
    async fn delete<R: DBRunner>(&self, q: Q<'_, R>) -> Res<()> {
        for (table, f, ids) in &self.cleared {
            for part in ids.chunks(1000) {
                let values = Row::from([(f.column.clone(), rows::null(f))]);
                rows::update(at(q, table), table, values, all_of().add(rows::is_in(&f.column, part.iter().copied()))).await?;
            }
        }
        for (table, column, ids) in &self.links {
            for part in ids.chunks(1000) {
                rows::delete(at(q, table), table, all_of().add(rows::is_in(column, part.iter().copied()))).await?;
            }
        }
        for (m, ids) in self.objects.iter().rev() {
            for part in ids.iter().copied().collect::<Vec<_>>().chunks(1000) {
                rows::delete(at(q, &m.table), &m.table, all_of().add(rows::is_in(&m.pk().column, part.iter().copied()))).await?;
            }
        }
        Ok(())
    }

    /// (the name of the model, the number of objects)
    fn summary(&self) -> Vec<(&'static Model, usize)> {
        let mut ret: Vec<(&'static Model, usize)> = vec![];
        for (m, ids) in &self.objects {
            match ret.iter_mut().find(|(other, _)| other.table == m.table) {
                Some((_, count)) => *count += ids.len(),
                None => ret.push((m, ids.len())),
            }
        }
        ret
    }
}

async fn delete_rows<R: DBRunner>(q: Q<'_, R>, me: i32, m: &'static Model, ids: Vec<i32>) -> Res<usize> {
    let page = Page { order: vec![("id".into(), false)], ..Page::default() };
    let list = rows::select(at(q, &m.table), &m.table, all_of().add(rows::is_in(&m.pk().column, ids)), &page).await?;
    let names = titles(q, m, &list).await?;
    let ids: Vec<i32> = list.iter().filter_map(|r| int(r, "id")).collect();
    let doomed = doomed(q, m, ids.iter().copied().collect()).await?;
    // The jobs that go away change their regressions
    let mut regressions: BTreeSet<i32> = BTreeSet::new();
    for (_, jobs) in doomed.objects.iter().filter(|(m, _)| m.model == "jobmodel") {
        for part in jobs.iter().copied().collect::<Vec<_>>().chunks(1000) {
            let jobs = q.all::<job::Entity>(all_of().add(job::Column::Id.is_in(part.iter().copied())), &[]).await?;
            regressions.extend(jobs.iter().flat_map(|j| [j.regression_original_id, j.regression_linked_id]).flatten());
        }
    }
    let (count, deletes_me) = (ids.len(), m.model == "user" && ids.contains(&me));
    if !deletes_me {
        for (id, title) in ids.iter().zip(&names) {
            write_log(q, Action { me, model: m, id: *id, title, flag: DELETION, message: String::new() }).await?;
        }
    }
    doomed.delete(q).await?;
    for id in regressions {
        regression::set_first_last_job(q, id).await?;
    }
    Ok(count)
}

pub async fn delete(cx: Arc<Cx>, args: Args) -> Answer {
    let ret = delete_page(&cx, &args).await;
    answer(&cx, ret)
}

async fn delete_page(cx: &Arc<Cx>, args: &Args) -> Answer {
    let me = enter(cx).await?;
    let (_, m) = registered(args.text(0), args.text(1)).ok_or(Error::Http404)?;
    form(cx).await?;
    let Ok(id) = i32::try_from(args.id(2)) else { return gone(cx, m, args.id(2)) };
    let is_post = cx.req.method == Method::POST;
    delete_objects(cx, &me, m, vec![id], is_post, false).await
}

/// Shows what will be deleted, or deletes it
async fn delete_objects(cx: &Arc<Cx>, me: &Me, m: &'static Model, ids: Vec<i32>, is_sure: bool, is_list: bool) -> Answer {
    const SHOWN: usize = 100;
    me.needs(me.can("delete", m))?;
    let conn = cx.conn()?;
    let q = cx.q(&conn);
    let page = Page { order: vec![("id".into(), false)], ..Page::default() };
    let list = rows::select(at(q, &m.table), &m.table, all_of().add(rows::is_in(&m.pk().column, ids.iter().copied())), &page).await?;
    if list.is_empty() {
        return gone(cx, m, ids.first().copied().unwrap_or(0).into());
    }
    let names = titles(q, m, &list).await?;
    let doomed = doomed(q, m, list.iter().filter_map(|r| int(r, "id")).collect()).await?;
    let summary = doomed.summary();
    let denied = summary.iter().filter(|(other, _)| exists(&other.app, &other.model) && !me.can("delete", other));
    let denied: Vec<String> = denied.map(|(other, _)| other.verbose_plural.clone()).collect();
    if is_sure {
        me.needs(denied.is_empty())?;
        let my_id = me.id;
        let boards = match m.model.as_str() {
            "dashboardmodel" => q.all::<dashboard::Entity>(all_of().add(dashboard::Column::Id.is_in(ids.iter().copied())), &[]).await?,
            _ => vec![],
        };
        let count = tx!(cx, |q| delete_rows(q, my_id, m, ids).await)?;
        dashboards::remove(&cx.app, &boards).await;
        cx.flash(
            SUCCESS,
            match &names[..] {
                [name] if !is_list => format!("The {} “{name}” was deleted successfully.", m.verbose),
                _ => format!("Successfully deleted {count} {}.", if count == 1 { &m.verbose } else { &m.verbose_plural }),
            },
        );
        return Ok(Resp::redirect(302, &if me.sees(m) { url(m, "") } else { "/admin/".into() }));
    }
    let first = int(&list[0], "id").unwrap_or(0);
    let mut objects: Vec<J> = list
        .iter()
        .zip(&names)
        .take(SHOWN)
        .map(|(r, name)| obj! {"name" => name, "url" => url(m, format!("{}/change/", int(r, "id").unwrap_or(0)))})
        .collect();
    if list.len() > SHOWN {
        objects.push(obj! {"name" => format!("and {} more", list.len() - SHOWN), "url" => url(m, "")});
    }
    let what = match &names[..] {
        [name] => format!("the {} “{name}”", m.verbose),
        _ => format!("the selected {} {}", list.len(), m.verbose_plural),
    };
    let params = obj! {
        "what" => what, "objects" => objects, "denied" => denied.join(", "),
        "summary" => summary.iter().map(|(m, n)| J::List(vec![capital(&m.verbose_plural).into(), (*n as i64).into()])).collect::<Vec<_>>(),
        "ids" => if is_list { ids.iter().map(|id| J::from(*id)).collect::<Vec<_>>() } else { vec![] },
        "back" => if is_list { url(m, "") } else { url(m, format!("{first}/change/")) },
    };
    render(cx, 200, "admin/delete_confirmation.html", "Are you sure?", &crumbs(Some(m), &[("Delete", String::new())]), params)
}

pub async fn history(cx: Arc<Cx>, args: Args) -> Answer {
    let ret = history_page(&cx, &args).await;
    answer(&cx, ret)
}

async fn history_page(cx: &Cx, args: &Args) -> Answer {
    const SHOWN: u64 = 500;
    let me = enter(cx).await?;
    let (_, m) = registered(args.text(0), args.text(1)).ok_or(Error::Http404)?;
    me.needs(me.sees(m))?;
    let Ok(id) = i32::try_from(args.id(2)) else { return gone(cx, m, args.id(2)) };
    let conn = cx.conn()?;
    let q = cx.q(&conn);
    let Some(row) = row_of(q, m, id).await? else { return gone(cx, m, id.into()) };
    let name = titles(q, m, &[row]).await?.pop().unwrap_or_default();
    let q = users(q);
    let kind = all_of().add(content_type::Column::AppLabel.eq(&m.app)).add(content_type::Column::Model.eq(&m.model));
    let kind = q.first::<content_type::Entity>(kind, content_type::Column::Id, Order::Asc).await?.map_or(0, |k| k.id);
    let cond = all_of().add(log_entry::Column::ObjectId.eq(id.to_string())).add(log_entry::Column::ContentTypeId.eq(kind));
    let query = q.find::<log_entry::Entity>(cond).order_by(log_entry::Column::ActionTime, Order::Desc).limit(SHOWN);
    let log = query.all(q.run).await?;
    let people = schema::model("auth.user").ok_or(Error::Http404)?;
    let people = names(q, people, &log.iter().map(|e| e.user_id).collect()).await?;
    let log = log.iter().map(|e| {
        let action = action_text(e.action_flag, &e.change_message);
        obj! {"time" => time_text(Some(e.action_time)), "user" => people.get(&e.user_id), "action" => action}
    });
    let log = log.collect::<Vec<_>>();
    let next = (log.len() as u64 == SHOWN).then_some(SHOWN as i64);
    let crumbs = crumbs(Some(m), &[(&name, url(m, format!("{id}/change/"))), ("History", String::new())]);
    render(cx, 200, "admin/object_history.html", &format!("Change history: {name}"), &crumbs, obj! {"log" => log, "next" => next})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_site_has_models_with_their_fields() {
        for r in SITE {
            let m = schema::model(r.label).unwrap();
            assert_eq!(items(r, m).len(), if r.fields.is_empty() { items(r, m).len() } else { r.fields.len() }, "{}", r.label);
            for name in r.list.iter().chain(r.search).chain([&r.order.trim_start_matches('-')]) {
                assert!(m.field(name).is_some(), "{} {name}", r.label);
            }
            for name in r.filters {
                assert!(m.field(name).is_some() || m.many.iter().any(|x| x.name == *name), "{} {name}", r.label);
            }
            if let Some(inline) = r.inline {
                assert_eq!(inline.fields().unwrap().len(), inline.fields.len());
            }
        }
    }

    #[test]
    fn next_page_is_on_this_site() {
        assert_eq!(safe_next("/admin/auth/user/?q=a"), "/admin/auth/user/?q=a");
        for bad in ["", "http://evil.com", "//evil.com", "/\\evil.com", "javascript:alert(1)", "/a\r\nb"] {
            assert_eq!(safe_next(bad), "/admin/", "{bad}");
        }
    }

    #[test]
    fn log_messages() {
        assert_eq!(action_text(CHANGE, r#"[{"changed": {"fields": ["Title", "Jobs"]}}]"#), "Changed Title, Jobs.");
        assert_eq!(action_text(ADDITION, r#"[{"added": {}}]"#), "Added.");
        assert_eq!(action_text(CHANGE, r#"[{"added": {"name": "test", "object": "a"}}]"#), "Added test “a”.");
        assert_eq!((action_text(CHANGE, "[]"), action_text(DELETION, "")), ("No fields changed.".into(), "Deleted.".into()));
        assert_eq!(action_text(CHANGE, "Old text"), "Old text");
    }
}
