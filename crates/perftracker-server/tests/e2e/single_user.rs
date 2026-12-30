//! The default mode: one user in one tenant, and no login. See `users` in the settings of the gear
use crate::common::*;
use crate::mcp::call;

const OFF: &[(&str, &str)] = &[("USERS", "false")];

#[test]
fn edits_need_no_login() {
    let t = T::with(OFF);
    let id = t.job(json!({}));
    let path = format!("/job/{id}");
    t.patch(&path, json!({"title": "New title"})).ok();
    eq!(t.json(&path)["title"], "New title");
    t.post("/problem/", json!({"title": "p"})).ok();
    call(&t, "change_api", json!({"method": "PATCH", "path": format!("/api/v1.0/0{path}"), "body": {"title": "By an assistant"}})).unwrap();
    eq!(t.json(&path)["title"], "By an assistant");
    t.delete(&path).ok();
}

#[test]
fn there_is_no_login() {
    let t = T::with(OFF);
    // The users stay in the database, so that they are back later
    let user = t.add_user("bob", json!({"is_staff": true, "is_superuser": true}));
    t.get("!/api/v1.0/auth").is(404);
    t.sign_in("bob", PASSWORD).is(404);
    for path in ["login/", "logout/", "password_change/", "auth/", "auth/user/", &format!("auth/user/{user}/change/")] {
        t.get(&format!("!/admin/{path}")).is(404);
    }
    let api = t.get("!/openapi.json").ok().json();
    let paths: Vec<_> =
        api["paths"].as_object().unwrap().keys().filter(|p| p.ends_with("/auth") || p.starts_with("/admin/login")).collect();
    assert!(paths.is_empty(), "{paths:?}");
    for page in ["~/job/", "~/guide/"] {
        t.get(page).ok().hasnt("Sign in").hasnt("sign-in").hasnt("needs a token");
    }
}

#[test]
fn admin_site() {
    let t = T::with(OFF);
    t.get("!/admin/").ok().has("projectmodel").hasnt("/admin/auth/").hasnt("Log out");
    t.form("!/admin/perftracker/projectmodel/add/", &[("name", "Second"), ("description", "d"), ("nav_prio", "2")]).is(302);
    eq!(t.count("projectmodel"), 2);
    eq!(t.one("SELECT COUNT(*) FROM django_admin_log"), 0);
}

/// Another site can send a request with the browser of the user. It may do only what a test suite does
#[test]
fn pages_of_other_sites() {
    let t = T::with(OFF);
    let path = format!("/job/{}", t.job(json!({})));
    let from = |origin: &str| {
        let mut web = t.browser();
        web.headers.push(("Origin", origin.to_owned()));
        web
    };
    let evil = from("https://evil.com");
    evil.patch(&path, json!({"title": "x"})).is(401);
    evil.get("!/admin/").is(403);
    evil.form("!/admin/perftracker/projectmodel/add/", &[("name", "x"), ("description", "d"), ("nav_prio", "2")]).is(403);
    eq!((t.json(&path)["title"].clone(), t.count("projectmodel")), ["My job", 1]);
    from(&t.base).patch(&path, json!({"title": "y"})).ok();
    // A proxy can hide that the browser uses HTTPS
    from(&t.base.replace("http:", "https:")).patch(&path, json!({"title": "z"})).ok();
}

/// Nobody opens a server with a login by an upgrade
#[test]
fn it_does_not_start_open_by_mistake() {
    let mut t = T::new();
    t.stop();
    for (key, value) in
        [("APP__GEARS__PERFTRACKER__CONFIG__ALLOW_ANONYMOUS", "false"), ("AUTH_LDAP_SERVER_URI", "ldap://127.0.0.1:1"), ("USERS", "maybe")]
    {
        let users = if key == "USERS" { value } else { "false" };
        let (is_ok, out, errors) =
            t.try_run(&["runserver", "127.0.0.1:0"], &[("USERS", users), ("AUTH_LDAP_USER_SEARCH_BASE", "dc=example"), (key, value)]);
        let all = format!("{out}{errors}{}", t.log());
        assert!(!is_ok && (all.contains("USERS=true") || all.contains("must be true or false")), "{key}: {all}");
    }
}
