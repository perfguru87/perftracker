use std::io::IsTerminal;

use anyhow::{Result, bail};
use sea_orm::{ColumnTrait, ConnectionTrait, Order, Statement};
use toolkit_db::secure::{AccessScope, DBRunner};

use super::{ask, confirm, everything};
use crate::connect::Site;
use crate::db::{Q, Set, all_of};
use crate::entity::{content_type, session, user};
use crate::{auth, py, schema};

#[derive(clap::Args)]
pub struct CreateSuperuser {
    /// Or the variable `DJANGO_SUPERUSER_USERNAME` with --noinput
    #[arg(long)]
    username: Option<String>,
    /// Or the variable `DJANGO_SUPERUSER_EMAIL` with --noinput
    #[arg(long)]
    email: Option<String>,
    /// Does not ask anything. The password is in the variable `DJANGO_SUPERUSER_PASSWORD`
    #[arg(long, visible_alias = "no-input")]
    noinput: bool,
}

#[derive(clap::Args)]
pub struct ChangePassword {
    /// Deletes the password: the user can sign in only via the directory (LDAP)
    #[arg(long)]
    unusable: bool,
    username: String,
}

#[derive(clap::Args)]
pub struct RemoveStale {
    #[arg(long, visible_alias = "no-input")]
    noinput: bool,
    /// Also deletes the types of the apps that are not installed any more
    #[arg(long)]
    include_stale_apps: bool,
}

/// None if the name is good
async fn wrong_name<R: DBRunner>(q: Q<'_, R>, name: &str) -> Result<Option<String>> {
    if name.is_empty() {
        return Ok(Some("Username cannot be blank.".into()));
    }
    if !auth::is_username(name) {
        return Ok(Some("Enter a valid username. This value may contain only letters, numbers, and @/./+/-/_ characters.".into()));
    }
    let taken = q.count::<user::Entity>(all_of().add(user::Column::Username.eq(name))).await? > 0;
    Ok(taken.then(|| "That username is already taken.".into()))
}

fn ask_password(question: &str) -> Result<String> {
    Ok(rpassword::prompt_password(question)?)
}

fn var(name: &str) -> Option<String> {
    std::env::var(format!("DJANGO_SUPERUSER_{name}")).ok()
}

pub async fn create_superuser(site: &Site, args: CreateSuperuser) -> Result<()> {
    let (db, scope) = (site.secure().await?, AccessScope::allow_all());
    let conn = db.conn()?;
    let q = everything(&conn, &scope);
    let (username, email, password);
    if args.noinput {
        let Some(name) = args.username.or_else(|| var("USERNAME")) else { bail!("You must use --username with --noinput.") };
        if let Some(e) = wrong_name(q, &name).await? {
            bail!("{e}");
        }
        let given = args.email.or_else(|| var("EMAIL"));
        let Some(address) = given else { bail!("You must use --email with --noinput.") };
        if !address.is_empty() && !auth::is_email(&address) {
            bail!("Enter a valid email address.");
        }
        (username, email, password) = (name, address, var("PASSWORD"));
    } else {
        if !std::io::stdin().is_terminal() {
            println!(
                "Superuser creation skipped due to not running in a TTY. You can run `perftracker-server createsuperuser` to create one manually."
            );
            return Ok(());
        }
        let mut name = args.username;
        username = loop {
            let text = match name.take() {
                Some(name) => name,
                None => ask("Username: ")?,
            };
            match wrong_name(q, &text).await? {
                Some(e) => eprintln!("Error: {e}"),
                None => break text,
            }
        };
        let mut address = args.email;
        email = loop {
            let text = match address.take() {
                Some(address) => address,
                None => ask("Email address: ")?,
            };
            if text.is_empty() || auth::is_email(&text) {
                break text;
            }
            eprintln!("Error: Enter a valid email address.");
        };
        password = Some(loop {
            let first = ask_password("Password: ")?;
            if first != ask_password("Password (again): ")? {
                eprintln!("Error: Your passwords didn't match.");
                continue;
            }
            if first.trim().is_empty() {
                eprintln!("Error: Blank passwords aren't allowed.");
                continue;
            }
            let errors = auth::validate(&first, &[("username", &username), ("email address", &email)]);
            if !errors.is_empty() {
                eprintln!("{}", errors.join("\n"));
                if ask("Bypass password validation and create user anyway? [y/N]: ")?.to_lowercase() != "y" {
                    continue;
                }
            }
            break first;
        });
    }
    let am = user::ActiveModel {
        username: Set(username),
        email: Set(auth::normalize_email(&email)),
        // Without a password nobody can sign in as this user, until somebody sets one
        password: Set(password.map_or_else(auth::unusable_password, |p| auth::make_password(&p))),
        is_superuser: Set(true),
        is_staff: Set(true),
        is_active: Set(true),
        first_name: Set(String::new()),
        last_name: Set(String::new()),
        last_login: Set(None),
        date_joined: Set(py::now()),
        ..Default::default()
    };
    q.insert::<user::Entity>(am).await?;
    println!("Superuser created successfully.");
    Ok(())
}

pub async fn change_password(site: &Site, args: ChangePassword) -> Result<()> {
    let (db, scope) = (site.secure().await?, AccessScope::allow_all());
    let conn = db.conn()?;
    let q = everything(&conn, &scope);
    let name = args.username;
    let found = q.first::<user::Entity>(all_of().add(user::Column::Username.eq(&name)), user::Column::Id, Order::Asc).await?;
    let Some(user) = found else { bail!("user '{name}' does not exist") };
    let save = async |password| {
        let am = user::ActiveModel { password: Set(password), ..Default::default() };
        q.update::<user::Entity>(am, all_of().add(user::Column::Id.eq(user.id))).await
    };
    if args.unusable {
        save(auth::unusable_password()).await?;
        println!("User '{name}' has no local password now");
        return Ok(());
    }
    println!("Changing password for user '{name}'");
    for _ in 0..3 {
        let password = ask_password("Password: ")?;
        if password.is_empty() {
            bail!("aborted");
        }
        if password != ask_password("Password (again): ")? {
            println!("Passwords do not match. Please try again.");
            continue;
        }
        let errors = auth::validate(&password, &auth::about(&user));
        if !errors.is_empty() {
            eprintln!("{}", errors.join("\n"));
            continue;
        }
        save(auth::make_password(&password)).await?;
        println!("Password changed successfully for user '{name}'");
        return Ok(());
    }
    bail!("Aborting password change for user '{name}' after 3 attempts")
}

pub async fn clear_sessions(site: &Site) -> Result<()> {
    let (db, scope) = (site.secure().await?, AccessScope::allow_all());
    let conn = db.conn()?;
    everything(&conn, &scope).delete::<session::Entity>(all_of().add(session::Column::ExpireDate.lt(py::now()))).await?;
    Ok(())
}

pub async fn remove_stale(site: &Site, args: &RemoveStale) -> Result<()> {
    let stale: Vec<_> = {
        let (db, scope) = (site.secure().await?, AccessScope::allow_all());
        let conn = db.conn()?;
        let all = everything(&conn, &scope).all::<content_type::Entity>(all_of(), &[(content_type::Column::Id, Order::Asc)]).await?;
        let is_installed = |app: &str| schema::models().iter().any(|m| m.app == app);
        all.into_iter()
            .filter(|t| schema::model(&format!("{}.{}", t.app_label, t.model)).is_none())
            .filter(|t| args.include_stale_apps || is_installed(&t.app_label))
            .collect()
    };
    if stale.is_empty() {
        println!("No stale content types");
        return Ok(());
    }
    let list: Vec<_> = stale.iter().map(|t| format!("    - Content type for {}.{}", t.app_label, t.model)).collect();
    let question = "Some content types in your database are stale and can be deleted.\nTheir permissions, and the permissions of the users and \
                    of the groups, will also be deleted:\n\n";
    confirm(args.noinput, &format!("{question}{}\n\nAre you sure you want to delete these content types?", list.join("\n")))?;
    let db = site.raw().await?;
    use sea_orm::TransactionTrait;
    let tx = db.begin().await?;
    for t in &stale {
        let permissions = "SELECT id FROM auth_permission WHERE content_type_id = $1";
        for sql in [
            format!("DELETE FROM auth_group_permissions WHERE permission_id IN ({permissions})"),
            format!("DELETE FROM auth_user_user_permissions WHERE permission_id IN ({permissions})"),
            "DELETE FROM auth_permission WHERE content_type_id = $1".into(),
            "UPDATE django_admin_log SET content_type_id = NULL WHERE content_type_id = $1".into(),
            "DELETE FROM django_content_type WHERE id = $1".into(),
        ] {
            tx.execute_raw(Statement::from_sql_and_values(tx.get_database_backend(), sql, [t.id.into()])).await?;
        }
        println!("Deleting stale content type '{} | {}'", t.app_label, t.model);
    }
    tx.commit().await?;
    Ok(())
}
