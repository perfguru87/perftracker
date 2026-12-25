//! The order and the speed of the lists
use crate::common::*;

fn add_jobs(t: &T, names: &[&str]) {
    for name in names {
        t.job(json!({"job_title": name, "env_nodes": [{"name": name, "uuid": uuid(), "children": [{"name": "child", "uuid": uuid()}]}]}));
    }
}

#[test]
fn sort_by_env() {
    let t = T::new();
    add_jobs(&t, &["b", "c", "a"]);
    for (order, names) in [("asc", ["a", "b", "c"]), ("desc", ["c", "b", "a"])] {
        let rows = t.rows(&format!("/job/?length=100&order[0][column]=5&order[0][dir]={order}"));
        let shown: Vec<_> = rows.as_array().unwrap().iter().map(|r| only(&r["env_node"])["name"].clone()).collect();
        eq!(shown, names);
    }
}

/// The lists must not send a query for each row
#[test]
fn number_of_queries() {
    let t = T::with(&[("APP__LOGGING__DEFAULT__CONSOLE_LEVEL", "debug"), ("RUST_LOG", "sqlx=debug,info")]);
    // Only the queries of this request: the server also has its own ones
    let count = |path: &str| {
        let id = t.get(path).ok().header("x-request-id").to_owned();
        std::thread::sleep(std::time::Duration::from_millis(200));
        // Not PRAGMA: SQLite can open one more connection at any moment
        t.log().lines().filter(|l| l.contains("sqlx::query: summary=\"SELECT") && l.contains(&id)).count()
    };
    let mut counts = vec![];
    for names in [&["a", "b"][..], &["c", "d", "e", "f", "g", "h"]] {
        add_jobs(&t, names);
        let ids = t.sql("SELECT id FROM perftracker_jobmodel ORDER BY id");
        for id in ids.as_array().unwrap() {
            t.post("/comparison/", json!({"title": "x", "jobs": [id[0]]})).ok();
        }
        counts.push(["/job/?length=100", "/comparison/?length=100"].map(count));
    }
    assert!(counts[0].iter().all(|n| *n > 0), "the log has no queries");
    eq!(counts[0], counts[1]);
}
