//! One client can't take the server from the others
use crate::common::*;

const URL: &str = "!/api/v1.0/auth";

#[test]
fn wrong_passwords() {
    let t = T::new();
    t.add_user("bob", json!({"is_staff": true}));
    let from = |address: &str| {
        let mut web = t.browser();
        web.headers.push(("X-Real-IP", address.into()));
        web
    };
    let (bad, good) = (from("192.0.2.1"), from("192.0.2.2"));
    for _ in 0..10 {
        bad.sign_in("bob", "wrong").is(401);
    }
    // Even with the right password, and on the other page too
    let refused = bad.sign_in("Bob ", PASSWORD).is(429).has("Too many wrong passwords");
    assert!((1..=600).contains(&refused.header("retry-after").parse::<u32>().unwrap()));
    let fields = [("username", "bob"), ("password", PASSWORD)];
    bad.form("!/admin/login/", &fields).is(429).has("Too many wrong passwords").has("csrfmiddlewaretoken");
    // Bob works on another computer
    good.sign_in("bob", PASSWORD).ok();
    good.form("!/admin/login/", &fields).is(302);
    eq!(good.json(URL)["username"], "bob");
}

#[test]
fn many_logins_at_once() {
    let t = T::new();
    t.add_user("bob", json!({}));
    let mut answers: Vec<u16> = std::thread::scope(|s| {
        let all: Vec<_> =
            (0..60).map(|n| (n, t.browser())).map(|(n, web)| s.spawn(move || web.sign_in(&format!("user{n}"), "x").status)).collect();
        all.into_iter().map(|a| a.join().unwrap()).collect()
    });
    answers.sort_unstable();
    answers.dedup();
    eq!(answers, [401, 429]);
    t.sign_in("bob", PASSWORD).ok(); // the places in the queue are free again
}

#[test]
fn forms() {
    let t = T::new();
    let names: Vec<String> = (0..1001).map(|n| format!("f{n}")).collect();
    let fields: Vec<_> = names.iter().map(|n| (n.as_str(), "x")).collect();
    t.form("!/admin/login/", &fields).is(400);
    t.form("!/admin/login/", &fields[1..]).ok().has("Please enter the correct username");
    let all = |count: usize| {
        Body::File(names[..count].iter().map(|n| (n.clone(), "x".into())).collect(), Some(("file", "a.txt".into(), vec![1])))
    };
    let path = format!("/artifact/{}", uuid());
    t.post(&path, all(1001)).is(400);
    t.post(&path, all(1000)).ok();
    // A name and a password are short
    t.form("!/admin/login/", &[("username", &"x".repeat(300_000))]).is(413);
    t.post(URL, json!({"action": "x".repeat(300_000)})).is(413);
}

#[test]
fn big_bodies() {
    let t = T::new();
    let data: Vec<u8> = (0..5_000_000_u32).map(|n| (n % 251) as u8).collect();
    std::thread::scope(|s| {
        for _ in 0..8 {
            s.spawn(|| {
                let path = format!("/artifact/{}", uuid());
                t.post(&path, Body::File(vec![], Some(("file", "a.bin".into(), data.clone())))).ok();
                assert!(t.get(&path.replace("/artifact/", "/artifact_content/")).ok().bytes() == data);
            });
        }
    });
    let job = t.job(json!({"job_title": "Big", "tests": [{"tag": "a", "scores": [1], "description": "x".repeat(2_000_000)}]}));
    eq!(t.json(&format!("/job/{job}"))["title"], "Big");
}

#[test]
fn a_user_is_checked_before_the_body() {
    let t = T::with(&[("allow_anonymous", "false")]);
    let job = json!({"tests": [{"tag": "a", "scores": [1], "description": "x".repeat(1_000_000)}]});
    t.upload(job.clone()).is(401);
    t.login();
    t.upload(job).ok();
}
