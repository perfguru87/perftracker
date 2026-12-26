//! /auth, and what needs a login
use base64::Engine;

use crate::common::*;

const URL: &str = "!/api/v1.0/auth";

#[test]
fn session() {
    let t = T::new();
    t.add_user("bob", json!({}));
    let nobody = json!({"is_authenticated": false, "username": "AnonymousUser"});
    let bob = json!({"is_authenticated": true, "username": "bob"});
    let logout = || t.post(URL, json!({"action": "logout"})).ok().json();
    eq!(t.json(URL), nobody);
    eq!(logout(), nobody);
    eq!(t.sign_in("bob", PASSWORD).ok().json(), bob);
    eq!(t.json(URL), bob);
    t.exec("UPDATE auth_user SET is_active = false");
    eq!(t.json(URL), nobody);
    t.sign_in("bob", PASSWORD).is(401);
    t.exec("UPDATE auth_user SET is_active = true");
    t.sign_in("bob", PASSWORD).ok();
    eq!(logout(), nobody);
    eq!(t.json(URL), nobody);
    for method in ["put", "patch", "delete"] {
        t.send(method, URL, ()).is(501);
    }
}

#[test]
fn cookies_over_https() {
    let t = T::with(&[("CSRF_TRUSTED_ORIGINS", "https://pt.example.com")]);
    t.add_user("bob", json!({"is_staff": true}));
    let cookies = |headers: &[(&'static str, &str)]| {
        let mut web = t.browser();
        web.headers.extend(headers.iter().map(|(k, v)| (*k, (*v).to_owned())));
        let page = web.get("!/admin/login/").ok();
        let login = web.form("!/admin/login/", &[("username", "bob"), ("password", PASSWORD)]).is(302);
        let all = [page, login].map(|r| r.headers.get_all("set-cookie").iter().map(|c| c.to_str().unwrap().to_owned()).collect::<Vec<_>>());
        all.concat()
    };
    let secure = |all: Vec<String>| {
        assert!(["sessionid=", "csrftoken="].iter().all(|name| all.iter().any(|c| c.starts_with(name))), "{all:?}");
        let count = all.iter().filter(|c| c.ends_with("; Secure")).count();
        assert!(count == 0 || count == all.len(), "{all:?}");
        count > 0
    };
    assert!(!secure(cookies(&[])));
    assert!(secure(cookies(&[("Host", "pt.example.com")])));
    assert!(secure(cookies(&[("X-Forwarded-Proto", "https")])));
}

#[test]
fn wrong_logins() {
    let t = T::new();
    t.add_user("bob", json!({}));
    let secret = "My-Secret-1";
    t.sign_in("bob", secret).is(401);
    t.sign_in("nobody", PASSWORD).is(401);
    t.form("!/admin/login/", &[("username", "bob"), ("password", secret)]).ok();
    let log = t.log();
    assert!(!log.contains(secret) && !log.contains(&base64::prelude::BASE64_STANDARD.encode(secret)));
    for body in ["{}", "[]", "1", r#"{"action": "login"}"#, r#"{"action": "login", "encoded_email": "Ym9i", "encoded_password": "a"}"#] {
        t.post(URL, body).is(400);
    }
    t.post(URL, b"\xff".as_slice()).is(400);
    let mut service = t.browser();
    service.headers.push(("Authorization", "Bearer nope".into()));
    service.get("/job/").is(401);
}

#[test]
fn edits_need_a_login() {
    let t = T::new();
    let job = t.job(json!({}));
    let uuid = t.uuid_of("jobmodel", job);
    let comparison = t.add("comparisonmodel", json!({"project_id": t.project, "title": "x", "_job_ids": "[]"}));
    let problem = t.add("problemmodel", json!({"project_id": t.project, "title": "x"}));
    let refused = || {
        for (path, methods) in [
            (format!("/job/{job}"), &["patch", "put", "delete"][..]),
            (format!("/job/{job}/stop"), &["post"]),
            (format!("/job/{job}/pause"), &["post"]),
            (format!("/job/{job}/resume"), &["post"]),
            (format!("/comparison/{comparison}"), &["patch", "put", "delete"]),
            (format!("/problem/{problem}"), &["patch"]),
            (format!("/artifact/{uuid}"), &["patch", "delete"]),
            (format!("/comparison/{comparison}/group/0/section/0/properties"), &["put"]),
        ] {
            for method in methods {
                t.send(method, &path, json!({"deleted": true})).is(401).has("Sign in");
            }
        }
    };
    refused();
    t.upload(json!({"uuid": uuid})).ok(); // a client has no login
    t.login();
    t.post(URL, json!({"action": "logout"})).ok();
    refused();
    eq!(t.one("SELECT CASE WHEN deleted THEN 1 ELSE 0 END FROM perftracker_jobmodel"), 0);
    t.sign_in("admin", PASSWORD).ok();
    t.delete(&format!("/job/{job}")).ok();
    eq!(t.rows("/job/"), []);
}
