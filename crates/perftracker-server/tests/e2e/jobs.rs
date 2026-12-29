//! /job/: the jobs, their tests, groups and tables
use crate::common::*;

#[test]
fn get() {
    let t = T::new();
    let id = t.job(json!({"suite_name": "Suite", "suite_ver": "1.2", "product_name": "App", "product_ver": "3", "cmdline": "run.sh -x",
                          "links": {"CI": "https://ci.example.com/1"}}));
    let job = t.json(&format!("/job/{id}"));
    eq!(
        pick(
            &job,
            "id title suite_name suite_ver product_name product_ver cmdline duration tests_total tests_completed tests_errors artifacts"
        ),
        [id, "My job", "Suite", "1.2", "App", "3", "run.sh -x", 3600, 1, 1, 0, []]
    );
    eq!(job["uuid"], t.uuid_of("jobmodel", id));
    eq!(job["project"], {"id": t.project, "name": "Test project"});
    eq!(job["status"]["name"], "COMPLETED");
    t.get(&format!("~/job/{id}")).ok();
}

#[test]
fn unknown_job_and_other_methods() {
    let t = T::new();
    t.login();
    for method in ["get", "put", "delete"] {
        t.send(method, "/job/999", json!({})).is(404);
    }
    for path in ["group/", "tables", "group/0/section/1", "log/"] {
        t.get(&format!("/job/999/{path}")).is(404);
    }
    t.get("/job/0/tables").is(404);
    let id = t.job(json!({}));
    t.post(&format!("/job/{id}"), json!({})).is(501);
}

#[test]
fn delete() {
    // It needs no login
    let t = T::new();
    let jobs = [t.job(json!({})), t.job(json!({}))];
    t.delete(&format!("/job/{}", jobs[0])).ok();
    eq!(each(&t.rows("/job/"), "id"), [jobs[1]]);
    eq!(t.json("/job/status/"), {"newest": jobs[1], "running": 0, "waiting": 0, "jobs": []});
    // The page marks a job and can restore it, but a change of anything else needs a login
    let path = format!("/job/{}", jobs[0]);
    t.patch(&path, json!({"deleted": false})).ok();
    eq!(each(&t.rows("/job/"), "id"), jobs);
    t.patch(&path, json!({"deleted": true, "title": "x"})).is(401);
    t.patch(&path, json!({})).is(401);
    t.patch(&path, "not json").is(401);
    eq!(t.rows("/job/").as_array().unwrap().len(), 2);
    t.patch(&path, json!({"deleted": true})).ok();
    eq!(each(&t.rows("/job/"), "id"), [jobs[1]]);
}

#[test]
fn put() {
    let t = T::new();
    t.login();
    let path = format!("/job/{}", t.job(json!({})));
    let data = merge(t.json(&path), json!({"append": true, "project_name": "Test project", "title": "New"}));
    t.put(&path, data.clone()).ok();
    eq!(pick(&t.json(&path), "title tests_total"), ["New", 1]);
    t.put(&path, Body::Raw(data.to_string().into(), "text/plain")).is(400);
    t.put(&path, "not json").is(400);
    t.all(400, "put", &path, [json!([]), merge(data, json!({"begin": "yesterday"}))]);
    eq!(t.json(&path)["title"], "New");
}

#[test]
fn patch() {
    let t = T::new();
    t.login();
    let id = t.job(json!({}));
    let path = format!("/job/{id}");
    let rest = "SELECT CAST(uuid AS text), CAST(upload AS text), CAST(\"end\" AS text), tests_total FROM perftracker_jobmodel";
    let before = t.sql(rest);
    let data = json!({"title": "New title", "product_name": "App", "product_ver": "2.0", "suite_ver": "7", "links": {"CI": "https://ci.example.com/1"}});
    t.patch(&path, data.clone()).ok();
    let job = t.json(&path);
    eq!(pick(&job, "title product_name product_ver suite_ver"), ["New title", "App", "2.0", "7"]);
    eq!(serde_json::from_str::<Value>(job["links"].as_str().unwrap()).unwrap(), data["links"]);
    eq!(t.sql(rest), before);
    let long = |n| "x".repeat(n);
    t.all(
        400,
        "patch",
        &path,
        [
            json!({}),
            json!({"title": " "}),
            json!({"title": 1}),
            json!({"title": long(513)}),
            json!({"deleted": "False"}),
            json!({"links": []}),
            json!({"links": {"a": 1}}),
            json!({"links": {"a": "javascript:alert(1)"}}),
            json!({"links": {"a": format!("https://a.b/{}", long(1024))}}),
            json!({"product_ver": long(129)}),
            json!([]),
            json!({"job_id": "x", "link": false}),
            json!({"job_id": [], "link": false}),
        ],
    );
    t.patch(&path, b"\xff".as_slice()).is(400);
    t.patch(&path, Body::Raw(br#"{"title": "x"}"#.to_vec(), "text/plain")).is(400);
    t.patch("/job/0", json!({"title": "x"})).is(404);
    t.patch("/job/999", json!({"job_id": 999, "link": true})).is(400);
}

#[test]
fn upload_of_the_same_job() {
    let t = T::new();
    let uuid = uuid();
    t.upload(json!({"uuid": uuid})).ok().has("created");
    t.upload(json!({"uuid": uuid, "append": true, "tests": [{"tag": "throughput", "group": "disk", "scores": [5]}]})).ok().has("appended");
    eq!(t.sql("SELECT tests_total FROM perftracker_jobmodel"), [[2]]);
    t.upload(json!({"uuid": uuid})).ok().has("updated");
    eq!(t.sql("SELECT tests_total FROM perftracker_jobmodel"), [[1]]);
}

/// A suite selects the charts of the card Environment of its job
#[test]
fn env_charts() {
    let t = T::new();
    let uuid = uuid();
    let charts = |fields: Value| {
        t.upload(merge(json!({"uuid": uuid}), fields)).ok();
        let id = t.one("SELECT id FROM perftracker_jobmodel");
        (t.json(&format!("/job/{id}"))["env_charts"].clone(), t.json(&format!("/job/{id}?download=1"))["env_charts"].clone())
    };
    let selected = json!(["cpu", "ram", "disk", "api"]);
    eq!(charts(json!({"env_charts": ["CPU", "ram", " disk", "api", "cpu"]})), [selected, selected]);
    eq!(charts(json!({"append": true, "tests": []})), [selected, selected]); // new results keep them
    eq!(charts(json!({"is_edited": true})), [selected, selected]);
    eq!(charts(json!({})), [null, null]); // a whole upload without them
    eq!(charts(json!({"env_charts": []})), [null, null]);
}

/// The limits that the tests ran with
#[test]
fn env_profile() {
    let t = T::new();
    let uuid = uuid();
    let profile = |fields: Value| {
        t.upload(merge(json!({"uuid": uuid}), fields)).ok();
        let id = t.one("SELECT id FROM perftracker_jobmodel");
        let job = t.json(&format!("/job/{id}"))["env_profile"].clone();
        eq!(t.rows("/job/")[0]["env_profile"], job); // the list of jobs
        eq!(t.json(&format!("/results/?jobs={id}"))["jobs"][0]["env_profile"], job);
        (job, t.json(&format!("~/job/{id}?as_json=1"))["env_profile"].clone())
    };
    let small = json!({"name": "small", "about": "2 vCPU"});
    eq!(profile(json!({"env_profile": {"name": " small ", "about": "2 vCPU"}})), [small, small]);
    eq!(profile(json!({"append": true, "tests": []})), [small, small]); // new results keep it
    eq!(profile(json!({"is_edited": true})), [small, small]);
    let short = json!({"name": "large", "about": ""});
    eq!(profile(json!({"env_profile": {"name": "large"}})), [short, short]);
    eq!(profile(json!({})), [null, null]); // a whole upload without it
    // An older suite has it only in the parameters of the host. The download has what the suite has sent
    let node = |params: &str| json!({"env_nodes": [{"name": "mac", "uuid": self::uuid(), "params": params}]});
    eq!(profile(node("profile=small, batch=10")), [json!({"name": "small", "about": ""}), null]);
    eq!(profile(node("build=release, profile=small")), [null, null]);
    eq!(profile(node("profile=")), [null, null]);
}

#[test]
fn wrong_uploads() {
    let t = T::new();
    t.upload(json!({"project_name": "Nope"})).is(400).has("Project 'Nope' doesn't exist");
    t.all(400, "post", "/job/", [json!([]), json!(1), json!({"uuid": 5}), json!({"uuid": uuid()})]);
    t.post("/job/", b"\xff\xfe".as_slice()).is(415);
    let test = |fields: Value| json!({"tests": [merge(json!({"tag": "a", "group": "g", "scores": [1]}), fields)]});
    for wrong in [
        json!({"uuid": null}),
        json!({"begin": "2024-04-30T10:00:00"}),
        json!({"end": "2024-04-30T10:00:00"}),
        json!({"begin": "yesterday"}),
        json!({"links": [1]}),
        json!({"tests": ["x"]}),
        json!({"tests": {"a": 1}}),
        json!({"env_nodes": ["x"]}),
        test(json!({"scores": ["a"]})),
        test(json!({"scores": [null]})),
        test(json!({"scores": 5})),
        test(json!({"deviations": ["a"]})),
        test(json!({"begin": "2024-04-30T10:00:00", "end": "2024-04-30T10:00:00+00:00"})),
        test(json!({"seq_num": "x"})),
        test(json!({"scores": [1e-300], "deviations": [1e99]})),
        json!({"planned_tests": "x"}),
        json!({"planned_tests": {"a": 1}}),
        json!({"planned_tests": [1]}),
        json!({"planned_tests": [{"categories": []}]}),
        json!({"planned_tests": [{"tag": "t"}]}),
        json!({"planned_tests": [{"tag": "t", "categories": [1]}]}),
        json!({"planned_tests": [{"tag": "t", "group": 1, "categories": []}]}),
        json!({"env_charts": "cpu"}),
        json!({"env_charts": ["cpu", "gpu"]}),
        json!({"env_charts": [1]}),
        json!({"env_profile": "small"}),
        json!({"env_profile": ["small"]}),
        json!({"env_profile": {"about": "2 vCPU"}}),
        json!({"env_profile": {"name": 5}}),
        json!({"env_profile": {"name": "x".repeat(65)}}),
        json!({"env_profile": {"name": "small", "about": [1]}}),
    ] {
        let r = t.upload(wrong.clone());
        assert!(r.status == 400 && !r.bytes().is_empty(), "{wrong}: {} {}", r.status, r.text());
    }
    // Python writes them, though they are not in the standard of JSON
    for (key, value) in
        [("scores", "[NaN]"), ("scores", "[Infinity]"), ("score", "NaN"), ("duration_sec", "Infinity"), ("loops", "Infinity")]
    {
        let job = json!({"uuid": uuid(), "project_name": "Test project", "job_title": "j", "begin": "2024-04-30T10:00:00+00:00",
                         "end": "2024-04-30T11:00:00+00:00", "tests": [{"tag": "a", "group": "g", "scores": [1], key: "@"}]});
        t.post("/job/", job.to_string().replace("\"@\"", value).as_str()).is(400);
    }
    eq!(t.count("jobmodel"), 0);
    t.upload(test(json!({"scores": [1, 2.5], "begin": null, "end": ""}))).ok();
}

#[test]
fn too_long_title() {
    let t = T::new();
    if t.is_postgres() {
        t.upload(json!({"job_title": "x".repeat(600)})).is(400); // SQLite does not check the length
    }
}

#[test]
fn long_texts_of_a_test() {
    let t = T::new();
    let long = "d".repeat(5000);
    t.job(json!({"tests": [{"tag": "a", "scores": vec![1.5; 5000], "description": long, "cmdline": long}]}));
    eq!(t.sql("SELECT samples, length(description), length(cmdline) FROM perftracker_testmodel"), [[5000, 5000, 5000]]);
}

#[test]
fn a_failed_upload_changes_nothing() {
    let t = T::new();
    t.login();
    let (uuid, tests) = (
        uuid(),
        json!([{"uuid": uuid(), "tag": "a", "group": "disk", "scores": [1]}, {"uuid": uuid(), "tag": "b", "group": "disk", "scores": [1]}]),
    );
    let id = t.job(json!({"uuid": uuid, "tests": tests}));
    let bad_node = json!([{"uuid": crate::common::uuid(), "name": "n", "node_type": "Host", "cpus": "many"}]);
    t.upload(json!({"uuid": uuid, "job_title": "New", "tests": [tests[0]], "env_nodes": bad_node})).is(400);
    let path = format!("/job/{id}");
    let edit = merge(
        t.json(&path),
        json!({"is_edited": true, "append": true, "project_name": "Test project", "title": "New", "env_nodes": bad_node}),
    );
    t.put(&path, edit).is(400);
    eq!(pick(&t.json(&path), "title tests_total"), ["My job", 2]);
    eq!(t.count("testmodel"), 2);
}

#[test]
fn tests_of_another_job() {
    let t = T::new();
    let (uuid, test) = (uuid(), json!({"uuid": uuid(), "tag": "a", "group": "disk", "scores": [1]}));
    t.job(json!({"uuid": uuid, "tests": [test]}));
    t.upload(json!({"tests": [test]})).is(400).has("belongs to another job");
    eq!((t.count("jobmodel"), t.count("testmodel")), [1, 1]);
    for append in [false, true] {
        // Its own tests are updated
        t.upload(json!({"uuid": uuid, "append": append, "tests": [merge(test.clone(), json!({"scores": [5]}))]})).ok();
        eq!(t.sql("SELECT avg_score FROM perftracker_testmodel"), [[5]]);
    }
}

#[test]
fn the_list() {
    let t = T::new();
    for (title, version) in [("Nightly", "1"), ("Quick", "2-night"), ("Other", "3")] {
        t.job(json!({"job_title": title, "suite_ver": version}));
    }
    let order = "order[0][column]=8&order[0][dir]=desc";
    eq!(each(&t.rows(&format!("/job/?{order}")), "title"), ["Quick", "Other", "Nightly"]);
    eq!(each(&t.rows(&format!("/job/?{order}&start=1&length=1")), "title"), ["Other"]);
    let page = t.json(&format!("/job/?{order}&search[value]=NIGHT&draw=5"));
    eq!(each(&page["data"], "title"), ["Quick", "Nightly"]);
    eq!(pick(&page, "draw recordsTotal recordsFiltered"), [5, 3, 2]);
}

#[test]
fn selector_and_search() {
    let t = T::new();
    let ids: Vec<_> = (0..3).map(|n| t.job(json!({"job_title": format!("Job {n}")}))).collect();
    t.exec(&format!("UPDATE perftracker_jobmodel SET suite_name = 'other' WHERE id = {}", ids[1]));
    t.job(json!({"job_title": "Empty audit", "tests": []}));
    for (query, titles) in [
        ("with_tests=1", json!(["Job 0", "Job 1", "Job 2"])),
        ("suite=other", json!(["Job 1"])),
        (&format!("ids={},{}", ids[0], ids[2]), json!(["Job 0", "Job 2"])),
        ("host=1", json!([])),
        ("q=audit+EMPTY", json!(["Empty audit"])),
    ] {
        let rows = t.rows(&format!("/job/?{query}"));
        let mut found: Vec<_> = rows.as_array().unwrap().iter().map(|j| j["title"].as_str().unwrap()).collect();
        found.sort_unstable();
        same(json!(found), titles, query);
    }
}

#[test]
fn filters() {
    let t = T::new();
    let node = |name: &str| json!([{"name": name, "uuid": uuid(), "children": [{"name": "child", "uuid": uuid()}]}]);
    for (title, suite, env) in [("A", "disk", "lab-2"), ("B", "disk", "lab-1"), ("C", "Net", "lab-1"), ("Deleted", "old", "lab-0")] {
        let id = t.job(json!({"job_title": title, "env_nodes": node(env)}));
        t.exec(&format!("UPDATE perftracker_jobmodel SET suite_name = '{suite}' WHERE id = {id}"));
    }
    t.exec("UPDATE perftracker_jobmodel SET deleted = true WHERE title = 'Deleted'");
    // The lists have what all jobs of the project have, whatever is selected now
    let page = t.json("/job/?with_filters=1&suite=Net");
    eq!(page["filters"]["suites"], ["disk", "Net"]);
    eq!(page["filters"]["envs"], [{"name": "lab-1", "display_name": "lab-1"}, {"name": "lab-2", "display_name": "lab-2"}]);
    let (other, _) = t.add_project("Other project");
    eq!(t.json(&format!("{other}/job/?with_filters=1"))["filters"], {"suites": [], "envs": []});
    eq!(t.json("/job/")["filters"], null);
    for (query, titles) in
        [("env=lab-1", json!(["B", "C"])), ("env=lab-1&suite=disk", json!(["B"])), ("env=lab", json!([])), ("env=child", json!([]))]
    {
        let mut found: Vec<_> =
            t.rows(&format!("/job/?{query}")).as_array().unwrap().iter().map(|j| j["title"].as_str().unwrap().to_owned()).collect();
        found.sort_unstable();
        same(json!(found), titles, query);
    }
}

fn job_with_tests(t: &T) -> (i64, String) {
    let id = t.job(json!({"tests": [
        {"tag": "read", "group": "disk", "category": "1 thread", "scores": [10, 20], "errors": 3, "metrics": "MB/s"},
        {"tag": "write", "group": "disk", "category": "1 thread", "scores": [5], "status": "FAILED"},
        {"tag": "hash", "group": "cpu", "category": "sha1", "scores": [7]}]}));
    (id, format!("/job/{id}/group/"))
}

#[test]
fn tests_and_groups() {
    let t = T::new();
    let (job, path) = job_with_tests(&t);
    let groups = t.json(&path);
    let group =
        |tag: &str| groups.as_array().unwrap().iter().find(|g| g["tag"] == tag && g["title"] == tag).unwrap()["id"].as_i64().unwrap();
    let tags = |group: i64, query: &str| each(&t.rows(&format!("{path}{group}/test/?{query}")), "tag");
    let by_score = "order[0][column]=7&order[0][dir]=desc";
    eq!(tags(0, by_score), ["read", "hash", "write"]);
    eq!(tags(group("cpu"), ""), ["hash"]);
    eq!(tags(group("disk"), by_score), ["read", "write"]);
    eq!(tags(1_000_000, ""), []);
    eq!(tags(0, "search[value]=SHA"), ["hash"]); // in the category
    // The failed tests are sorted with the errors
    eq!(tags(0, "order[0][column]=9&order[0][dir]=desc"), ["read", "write", "hash"]);
    eq!(tags(0, "order[0][column]=9&order[0][dir]=asc"), ["hash", "write", "read"]);

    let id = t.one("SELECT id FROM perftracker_testmodel WHERE tag = 'read'");
    let test = t.json(&format!("{path}0/test/{id}"));
    eq!(
        pick(&test, "id group tag category metrics errors status avg_score job"),
        [id, "disk", "read", "1 thread", "MB/s", 3, "SUCCESS", 15, job]
    );
    eq!(t.json(&format!("{path}0/test/1000000")), []);
}

#[test]
fn tables() {
    let t = T::new();
    let (job, path) = job_with_tests(&t);
    let tables = t.json(&format!("/job/{job}/tables"));
    let mut names = vec![];
    for (section, table) in tables.as_object().unwrap() {
        names.extend(table["table_data"].as_array().unwrap().iter().map(|row| row[3].as_str().unwrap().to_owned()));
        eq!(t.json(&format!("{path}0/section/{section}")), {section: table});
    }
    names.sort();
    eq!(names, ["1 thread", "1 thread", "sha1"]);
}

#[test]
fn the_log_of_the_tests() {
    let t = T::new();
    let mut tests: Vec<Value> = [7, 1, 6, 2, 5, 3, 4]
        .iter()
        .map(|n| {
            json!({
        "tag": format!("read {n}"), "group": "disk", "category": "c", "scores": [n], "status": "SUCCESS",
        "begin": format!("2024-04-30T10:0{n}:00+00:00"), "end": format!("2024-04-30T10:0{n}:30+00:00")})
        })
        .collect();
    tests.push(json!({"tag": "later", "group": "disk", "status": "NOTTESTED", "scores": [0], "end": "2024-04-30T10:59:00+00:00"}));
    let id = t.job(json!({"tests": tests}));
    let log = t.json(&format!("/job/{id}/log/"))["tests"].clone();
    eq!(each(&log, "tag"), ["read 7", "read 6", "read 5", "read 4", "read 3", "read 2", "read 1"]);
    eq!(each(&log, "score"), [7, 6, 5, 4, 3, 2, 1]);
}

#[test]
fn uploads_at_the_same_time() {
    let t = T::new();
    if !t.is_postgres() {
        return; // SQLite has one writer at a time
    }
    // All of them create the same new groups, in another order
    std::thread::scope(|s| {
        for n in 0..4 {
            let t = &t;
            s.spawn(move || {
                let mut tests: Vec<_> = (0..20).map(|g| json!({"tag": "t", "group": format!("g{g}"), "scores": [1]})).collect();
                if n % 2 == 1 {
                    tests.reverse();
                }
                t.upload(json!({"tests": tests})).ok();
            });
        }
    });
    eq!((t.count("jobmodel"), t.count("testgroupmodel")), [4, 20]);
}
