//! /hw_farm/ and /hw_lock/: the hosts and their locks. And the hosts of the jobs
use crate::common::*;

fn names(t: &T, params: &[(&str, &str)]) -> Value {
    each(&t.rows(&format!("/hw_farm/{}", query(params))), "name")
}

fn three_hosts() -> (T, i64) {
    let t = T::new();
    let first = t.add_host(
        "s1",
        json!({"hostname": "s1.local", "os": "Debian 13", "cpus_count": 8, "vendor": "HP", "model": "DL380", "order": 2,
                                        "ssh_passwd": "secret", "ssh_user": "bob"}),
    );
    t.add_host("s2", json!({"hostname": "s2.local", "os": "Fedora", "cpus_count": 64, "purpose": "database", "order": 1}));
    t.add_host("hidden", json!({"hostname": "s3.local", "hidden": true}));
    (t, first)
}

#[test]
fn list() {
    let (t, _) = three_hosts();
    let order = [("order[0][column]", "1"), ("order[0][dir]", "asc")];
    eq!(names(&t, &order), ["s2", "s1"]);
    eq!(names(&t, &[order[0], order[1], ("start", "1"), ("length", "1")]), ["s1"]);
    for (text, found) in
        [("debian", json!(["s1"])), ("DATABASE", json!(["s2"])), ("dl3", json!(["s1"])), ("s2.local", json!(["s2"])), ("nope", json!([]))]
    {
        same(names(&t, &[("search[value]", text)]), found, text);
    }
    let (other, _) = t.add_project("Other project");
    eq!(t.json(&format!("{other}/hw_farm/"))["data"], []);
    eq!(t.json("!/api/v1.0/0/hw_farm/")["data"].as_array().unwrap().len(), 2);
}

#[test]
fn filter() {
    let (t, first) = three_hosts();
    let filter = |column: &str, value: &str| [("filter[0][column]", column.to_owned()), ("filter[0][value]", value.to_owned())];
    let found = |column: &str, value: &str| names(&t, &filter(column, value).each_ref().map(|(k, v)| (*k, v.as_str())));
    eq!(found("cpus_count", "64"), ["s2"]);
    eq!(
        names(
            &t,
            &[
                ("filter[0][column]", "cpus_count"),
                ("filter[0][value]", "64"),
                ("filter[1][column]", "os"),
                ("filter[1][value]", "Debian 13")
            ]
        ),
        []
    );
    let lock = t.add_lock(&[first], json!({"title": "x"}));
    t.apply_lock(lock);
    eq!(names(&t, &[("filter[0][column]", "locked_by")]), ["s2"]); // the free ones
    // The filter does not tell the passwords
    for (column, value) in [
        ("cpus_count", "many"),
        ("ssh_passwd", "s"),
        ("ssh_passwd__startswith", "s"),
        ("ipmi_passwd", "s"),
        ("locked_by__owner", "s"),
        ("nothing", "s"),
    ] {
        t.get(&format!("/hw_farm/{}", query(&[("filter[0][column]", column), ("filter[0][value]", value)]))).is(400);
    }
}

#[test]
fn get() {
    let (t, first) = three_hosts();
    let host = t.json(&format!("/hw_farm/{first}"));
    eq!(pick(&host, "name cpus_count model locked_by"), ["s1", 8, "DL380", null]);
    assert!(!host.as_object().unwrap().keys().any(|k| k.contains("passwd") || k.contains("user")), "{host}");
    t.get(&format!("/hw_farm/{first}")).ok().hasnt("secret");
    eq!(t.json("/hw_farm/1000000"), []);
    t.get(&format!("~/hw_farm/{first}")).ok().hasnt("secret");
    t.get("~/hw_farm/1000000").is(404);
}

const HW_UUID: &str = "80a21512-79ba-12c3-0083-e12089140fa2";

fn register(t: &T, fields: Value) -> R {
    let profile = json!({"hw_uuid": HW_UUID, "name": "mac", "hostname": "mac.local", "os": "macOS 26", "vendor": "Apple", "model": "Mac17,8",
                         "cpus_count": 18, "cpu_info": "Apple M5 Pro", "ram_gb": 64, "storage_tb": 1});
    t.post("/hw_farm/", merge(profile, fields))
}

#[test]
fn registration() {
    let t = T::new();
    let answer = register(&t, json!({})).ok().json();
    eq!(answer, {"id": t.last("hwfarmnodemodel"), "created": true});
    eq!(pick(&t.rows("/hw_farm/")[0], "name model cpus_count"), ["mac", "Mac17,8", 18]);
    // What a person has changed stays
    t.exec("UPDATE perftracker_hwfarmnodemodel SET name = 'my mac', purpose = 'tests'");
    let again = register(&t, json!({"os": "macOS 27", "hostname": "other.local", "purpose": "x", "ssh_user": "x"})).ok().json();
    eq!(again, {"id": answer["id"], "created": false});
    eq!(
        t.sql("SELECT name, purpose, os, hostname, ssh_user FROM perftracker_hwfarmnodemodel"),
        [["my mac", "tests", "macOS 27", "other.local", ""]]
    );
    for wrong in [json!({"hw_uuid": null}), json!({"cpus_count": "many"})] {
        register(&t, wrong).is(400);
    }
    t.post("/hw_farm/", "[").is(400);
    t.post("!/api/v1.0/0/hw_farm/", json!({})).is(404);
}

#[test]
fn registration_of_a_host_added_by_hand() {
    let t = T::new();
    let id = t.add_host("by hand", json!({"hostname": "mac.local"}));
    eq!(register(&t, json!({})).ok().json(), {"id": id, "created": false});
}

fn node(name: &str, fields: Value) -> Value {
    merge(json!({"name": name, "uuid": uuid(), "node_type": "Host"}), fields)
}

fn env_node(t: &T, id: i64) -> Value {
    only(&t.json(&format!("/job/{id}"))["env_node"]).clone()
}

#[test]
fn a_job_refers_to_its_host() {
    let t = T::new();
    let host = register(&t, json!({})).ok().json()["id"].clone();
    let vm = node("colima", json!({"node_type": "Docker VM"}));
    let job = t.job(json!({"env_nodes": [node("mac", json!({"hw_uuid": HW_UUID, "children": [vm]}))]}));
    let shown = env_node(&t, job);
    // The page shows this host above a virtual machine that a suite reports without it
    eq!([&shown["hw_node"], &shown["host"]["id"], &shown["host"]["name"]], [host, host, "mac"]);
    for key in ["hostname", "os", "cpus_count", "cpu_info", "ram_gb", "storage_tb"] {
        assert!(shown["host"].get(key).is_some(), "{key}");
    }
    eq!(pick(&shown["children"][0], "hw_node host"), [null, null]);
    eq!(each(&t.rows(&format!("/job/?host={host}")), "id"), [job]);
    for hw_uuid in [uuid().as_str(), "not a uuid"] {
        t.job(json!({"env_nodes": [node("mac", json!({"hw_uuid": hw_uuid}))]}));
    }
}

#[test]
fn limits_and_software_of_the_nodes() {
    let t = T::new();
    let docker = |name: &str, fields: Value| node(name, merge(json!({"node_type": "Docker container"}), fields));
    let limited = docker("db", json!({"disk_iops": 6000, "disk_mbps": 145, "software": {"PostgreSQL": "18.7"}}));
    let job = t.job(json!({"env_nodes": [node("mac", json!({"children": [limited, docker("client", json!({}))]}))]}));
    let config = t.add("artifactmetamodel", json!({"filename": "postgresql.conf", "description": "Settings", "size": 7}));
    t.add("artifactlinkmodel", json!({"artifact_id": config, "linked_uuid": limited["uuid"]}));
    let shown = env_node(&t, job);
    eq!(pick(&shown, "disk_iops disk_mbps software files"), [null, null, {}, []]);
    let children = &shown["children"];
    eq!([pick(&children[0], "name disk_iops disk_mbps software"), pick(&children[1], "name disk_iops disk_mbps software")],
        [["db", 6000, 145, {"PostgreSQL": "18.7"}], ["client", null, null, {}]]);
    eq!(
        pick(only(&children[0]["files"]), "uuid filename description"),
        [t.uuid_of("artifactmetamodel", config), "postgresql.conf", "Settings"]
    );
    // One number is for the reads and for the writes. It is not shown if it is not true for both
    let names = "disk_iops disk_read_iops disk_write_iops";
    for (sent, shown) in [
        (json!({"disk_iops": 6000}), json!([6000, 6000, 6000])),
        (json!({"disk_read_iops": 500, "disk_write_iops": 200}), json!([null, 500, 200])),
        (json!({"disk_read_iops": 300, "disk_write_iops": 300}), json!([300, 300, 300])),
        (json!({"disk_iops": 100, "disk_write_iops": null}), json!([null, 100, null])),
        (json!({"disk_write_iops": 200}), json!([null, null, 200])),
    ] {
        let job = t.job(json!({"env_nodes": [docker("db", sent)]}));
        eq!(pick(&env_node(&t, job), names), shown);
        let saved = t.json(&format!("~/job/{job}?as_json=1"));
        let copy =
            t.job(json!({"env_nodes": [merge(saved["env_nodes"][0].clone(), json!({"uuid": uuid(), "node_type": "Docker container"}))]}));
        eq!(pick(&env_node(&t, copy), names), shown);
    }
    let long = "x".repeat(129);
    for wrong in [
        json!({"disk_iops": "fast"}),
        json!({"disk_read_iops": "fast"}),
        json!({"software": "PostgreSQL 18"}),
        json!({"software": {"PostgreSQL": {"major": 18}}}),
        json!({"software": {long: "1"}}),
    ] {
        t.upload(json!({"env_nodes": [docker("db", wrong)]})).is(400);
    }
}

fn locks() -> (T, [i64; 2]) {
    let t = T::new();
    let hosts = ["s1", "s2"].map(|name| t.add_host(name, json!({})));
    t.add("hwfarmnodelocktypemodel", json!({"name": "Manual tests", "bg_color": "#111111", "fg_color": "#eeeeee"}));
    (t, hosts)
}

fn lock(hosts: &[i64], fields: Value) -> Value {
    merge(json!({"title": "Mine", "planned_dur_hrs": 2, "hw_nodes": hosts, "lock_type": {"name": "Manual tests"}}), fields)
}

fn add_lock(t: &T, hosts: &[i64]) -> String {
    t.post("/hw_lock/", lock(hosts, json!({}))).ok();
    format!("/hw_lock/{}", t.last("hwfarmnodelockmodel"))
}

fn locked(t: &T) -> Value {
    t.sql("SELECT name FROM perftracker_hwfarmnodemodel WHERE locked_by_id IS NOT NULL ORDER BY id")
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r[0].clone())
        .collect()
}

#[test]
fn get_a_lock() {
    let (t, hosts) = locks();
    t.login();
    let path = add_lock(&t, &hosts[..1]);
    let data = t.json(&path);
    eq!(pick(&data, "title planned_dur_hrs end active lock_type"), ["Mine", 2, null, true, {"name": "Manual tests", "bg_color": "#111111", "fg_color": "#eeeeee"}]);
    // Its hosts and the free ones, the dialog offers them all
    let nodes = data["hw_nodes"].as_array().unwrap();
    let mut shown: Vec<_> = nodes.iter().map(|h| (h["name"].as_str().unwrap(), !h["locked_by"].is_null())).collect();
    shown.sort_unstable();
    eq!(shown, [["s1", true], ["s2", false]]);
    eq!(pick(only(&t.rows("/hw_lock/")), "title active hw_nodes"), ["Mine", true, [hosts[0]]]);
}

#[test]
fn change_and_unlock() {
    let (t, hosts) = locks();
    t.login();
    let path = add_lock(&t, &hosts[..1]);
    t.post("/hw_lock/", lock(&hosts, json!({}))).is(400); // one of them is locked
    eq!((locked(&t), t.count("hwfarmnodelockmodel")), [["s1"], 1]);
    t.put(&path, lock(&hosts[1..], json!({"title": "New", "planned_dur_hrs": 5, "lock_type": {"name": "nope"}}))).ok();
    eq!(locked(&t), ["s2"]);
    let data = t.json(&path);
    eq!([&data["title"], &data["planned_dur_hrs"], &data["lock_type"]["name"]], ["New", 5, "Default lock type"]);
    t.delete(&path).ok();
    eq!((locked(&t), &t.json(&path)["active"]), [[], false]);
    // A lock that has ended can only be renamed
    t.put(&path, lock(&hosts[1..], json!({"title": "Newer"}))).ok();
    eq!((locked(&t), &t.json(&path)["title"]), [[], "Newer"]);
}

#[test]
fn deep_environment() {
    let t = T::new();
    let mut tree = json!({"name": "n100", "uuid": uuid()});
    for n in (0..100).rev() {
        tree = json!({"name": format!("n{n}"), "uuid": uuid(), "children": [tree, {"name": format!("leaf{n}"), "uuid": uuid()}]});
    }
    t.job(json!({"env_nodes": [tree.clone()]}));
    let depth = "WITH RECURSIVE tree(id, depth) AS (SELECT id, 0 FROM perftracker_envnodemodel WHERE parent_id IS NULL
                 UNION ALL SELECT n.id, depth + 1 FROM perftracker_envnodemodel n JOIN tree ON n.parent_id = tree.id)
                 SELECT count(*), max(depth) FROM tree";
    eq!(t.sql(depth), [[201, 100]]);
    t.upload(json!({"env_nodes": [{"name": "top", "uuid": uuid(), "children": [tree]}]})).is(400);
}

#[test]
fn locks_at_the_same_time() {
    let (t, hosts) = locks();
    t.login();
    let back = [hosts[1], hosts[0], hosts[1]];
    let work = |hosts: &[i64]| {
        for _ in 0..25 {
            let title = uuid();
            let r = t.post("/hw_lock/", lock(hosts, json!({"title": title})));
            if r.status != 200 {
                r.is(400); // another user has them
                continue;
            }
            let id = t.one(&format!("SELECT id FROM perftracker_hwfarmnodelockmodel WHERE title = {}", quote(&title)));
            t.put(&format!("/hw_lock/{id}"), lock(&hosts[..1], json!({}))).ok();
            t.delete(&format!("/hw_lock/{id}")).ok();
        }
    };
    std::thread::scope(|s| {
        for hosts in [&hosts[..], &back, &hosts, &back] {
            s.spawn(move || work(hosts));
        }
    });
    eq!(locked(&t), []);
}

#[test]
fn wrong_locks() {
    let (t, hosts) = locks();
    t.login();
    let path = add_lock(&t, &hosts[..1]);
    let long = "x".repeat(129);
    for (method, url) in [("post", "/hw_lock/"), ("put", &path)] {
        t.all(
            400,
            method,
            url,
            [
                json!({"hw_nodes": 1}),
                json!({"hw_nodes": [1_000_000]}),
                json!({"hw_nodes": ["x"]}),
                json!({"lock_type": "x"}),
                json!({"lock_type": {}}),
                json!({"lock_type": {"name": 5}}),
                json!({"planned_dur_hrs": "x"}),
                json!({"planned_dur_hrs": -1}),
                json!({"planned_dur_hrs": null}),
                json!({"planned_dur_hrs": 100_000_000}),
                json!({"title": long}),
                json!({"title": 5}),
                json!({"title": "a\0"}),
            ]
            .map(|wrong| lock(&[], wrong)),
        );
        t.all(400, method, url, [json!({}), json!({"title": "x"}), json!(1)]);
        t.send(method, url, "not json").is(400);
        t.send(method, url, b"\xff".as_slice()).is(400);
    }
    t.put(&path, Body::Raw(b"{}".to_vec(), "text/plain")).is(400);
    t.patch("/hw_lock/", json!({})).is(400);
    for method in ["get", "put", "delete"] {
        t.send(method, "/hw_lock/999", json!({})).is(404);
    }
    eq!((locked(&t), t.sql("SELECT title FROM perftracker_hwfarmnodelockmodel")), [["s1"], [["Mine"]]]);
    // And without a login
    let guest = t.browser();
    guest.post("/hw_lock/", lock(&hosts[1..], json!({}))).is(401);
    guest.put(&path, lock(&hosts[1..], json!({"title": "New"}))).is(401);
    guest.delete(&path).is(401);
    eq!(locked(&t), ["s1"]);
}

#[test]
fn lock_types_with_the_same_name() {
    let (t, hosts) = locks();
    t.login();
    t.add("hwfarmnodelocktypemodel", json!({"name": "dup", "bg_color": "#111111", "order": 2}));
    t.add("hwfarmnodelocktypemodel", json!({"name": "dup", "bg_color": "#222222", "order": 1}));
    t.post("/hw_lock/", lock(&hosts, json!({"lock_type": {"name": "dup"}}))).ok();
    eq!(t.rows("/hw_lock/")[0]["lock_type"]["bg_color"], "#222222");
}

#[test]
fn search_and_timeline() {
    let (t, hosts) = locks();
    t.login();
    let (_, other) = t.add_project("Other project");
    t.exec(&format!("UPDATE perftracker_hwfarmnodemodel_projects SET projectmodel_id = {other} WHERE hwfarmnodemodel_id = {}", hosts[1]));
    t.post("/hw_lock/", lock(&hosts, json!({"planned_dur_hrs": 5}))).ok();
    let day = 24 * 3600;
    t.add_lock(&hosts[..1], json!({"title": "Old", "begin": time(-30 * day), "end": time(-29 * day)}));
    t.add_lock(&hosts[..1], json!({"title": "Late", "begin": time(-3 * day), "planned_dur_hrs": 1, "owner": "Jenkins"}));
    let timeline = t.json("/hw_lock/timeline/");
    eq!(each(&timeline["hosts"], "name"), ["s1"]);
    let locks: Vec<_> = timeline["locks"].as_array().unwrap().iter().map(|l| pick(l, "title overdue hosts other_hosts")).collect();
    eq!(locks, [["Late", true, [hosts[0]], []], ["Mine", false, [hosts[0]], [hosts[1]]]]);
    for (text, title) in [("jenk", "Late"), ("OLD", "Old")] {
        eq!(each(&t.rows(&format!("/hw_lock/?search[value]={text}")), "title"), [title]);
    }
}

#[test]
fn no_booking() {
    let t = T::with(&[("HOST_BOOKING", "false")]);
    let host = t.add_host("s1", json!({}));
    let late = t.add_lock(&[host], json!({"title": "Late", "begin": time(-24 * 3600), "planned_dur_hrs": 1}));
    t.apply_lock(late);
    t.login();
    for path in ["/hw_lock/", "/hw_lock/timeline/", &format!("/hw_lock/{late}")] {
        t.get(path).is(404).has("turned off");
    }
    t.post("/hw_lock/", lock(&[host], json!({}))).is(404);
    eq!(t.json("/home/summary/")["attention"], []);
    t.get("~/hw_farm/").ok().has(r#""booking": false"#);
    t.get("!/admin/").ok().has("hwfarmnodemodel").hasnt("hwfarmnodelock");
    // The hosts are still there
    eq!(names(&t, &[]), ["s1"]);
}
