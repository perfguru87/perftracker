//! The three profiles of a job: its environment, its deployment, and the configurations of its components
use crate::common::*;

const SERVER: &str = "aaaaaaaa-0000-0000-0000-000000000001";
const DATABASE: &str = "aaaaaaaa-0000-0000-0000-000000000002";

fn nodes(database_gb: i64) -> Value {
    json!([{"name": "lab-1", "uuid": uuid(), "node_type": "Host", "cpus": 16, "ram_mb": 65536, "version": "Linux 6.8", "params": "profile=small, batch=10",
    "children": [
        {"name": "perf_server", "uuid": SERVER, "node_type": "Docker container", "cpus": 2, "ram_mb": 2048, "params": "2 CPU, 2 GB RAM"},
        {"name": "perf_database", "uuid": DATABASE, "node_type": "Docker container", "cpus": 4, "ram_mb": database_gb * 1024,
         "software": {"PostgreSQL": "16.4"}},
    ]}])
}

fn deployment(replicas: i64) -> Value {
    json!({"name": if replicas > 1 { "database with replicas" } else { "single-node" }, "about": "everything on one computer", "components": [
        {"role": "server", "name": "Shop", "nodes": [SERVER], "uses": ["database"]},
        {"role": "database", "name": "PostgreSQL", "version": "16.4", "mode": if replicas > 1 { "primary_replica" } else { "single" },
         "instances": replicas, "nodes": [DATABASE]},
    ]})
}

fn postgres(shared_buffers: i64) -> Value {
    json!({"component": "database", "name": "PostgreSQL settings", "source": "pg_settings", "node": DATABASE, "settings": [
        {"name": "shared_buffers", "value": shared_buffers, "unit": "8kB", "default": shared_buffers == 16384, "origin": "configuration file"},
        {"name": "fsync", "value": true, "default": true},
        {"name": "work_mem", "value": " 4096 ", "unit": "kB"},
    ]})
}

#[test]
fn a_job_keeps_its_deployment_and_configurations() {
    let t = T::new();
    let uuid = uuid();
    let job = |fields: Value| {
        t.upload(merge(json!({"uuid": uuid}), fields)).ok();
        let id = t.one("SELECT id FROM perftracker_jobmodel");
        t.json(&format!("/job/{id}"))
    };
    let found = job(json!({"env_nodes": nodes(4), "deployment": deployment(1), "configs": [postgres(16384)]}));
    eq!(pick(&found["deployment"], "name about"), ["single-node", "everything on one computer"]);
    eq!(
        found["deployment"]["components"][1],
        {"role": "database", "name": "PostgreSQL", "version": "16.4", "mode": "single", "instances": 1, "managed": false, "nodes": [DATABASE],
         "uses": [], "about": ""}
    );
    // The page gets what each configuration is, the settings are a request of their own
    let config = only(&found["configs"]).clone();
    eq!(
        pick(&config, "component name source node file total changed knows_defaults"),
        ["database", "PostgreSQL settings", "pg_settings", DATABASE, null, 3, 0, true]
    );
    assert!(config.get("settings").is_none());
    let id = found["id"].as_i64().unwrap();
    let full = t.json(&format!("/job/{id}/configs/"));
    eq!(only(&full)["fingerprint"], config["fingerprint"]);
    eq!(
        only(&full)["settings"],
        [{"name": "shared_buffers", "value": "16384", "unit": "8kB", "default": true, "origin": "configuration file"},
         {"name": "fsync", "value": "true", "unit": "", "default": true}, {"name": "work_mem", "value": "4096", "unit": "kB"}]
    );
    t.get("/job/999/configs/").is(404);
    eq!(t.json(&format!("/results/?jobs={id}"))["jobs"][0]["deployment"], "single-node");

    // New results keep both, and a new list of configurations replaces the old one
    let kept = job(json!({"append": true, "tests": []}));
    eq!([&kept["deployment"], &kept["configs"]], [&found["deployment"], &found["configs"]]);
    let changed = job(
        json!({"append": true, "tests": [], "configs": [postgres(32768), {"component": "server", "name": "server.yaml", "settings": []}]}),
    );
    eq!(each(&changed["configs"], "name"), ["PostgreSQL settings", "server.yaml"]);
    eq!(pick(&changed["configs"][0], "changed"), [1]);
    assert_ne!(changed["configs"][0]["fingerprint"], config["fingerprint"]);
    eq!(pick(&changed["configs"][1], "total knows_defaults"), [0, false]);
    eq!(changed["deployment"], found["deployment"]);

    // The download can be uploaded to another server
    let download = t.json(&format!("~/job/{id}?as_json=1"));
    eq!(download["deployment"], found["deployment"]);
    eq!(download["configs"][0], merge(postgres(32768), json!({"settings": t.json(&format!("/job/{id}/configs/"))[0]["settings"]})));
    crate::gts::check(&crate::gts::validator(&t, "deployment.v0~"), &download["deployment"]);
    crate::gts::check(&crate::gts::validator(&t, "config.v0~"), &download["configs"][0]);

    // A whole upload without them
    let nothing = job(json!({}));
    eq!([&nothing["deployment"], &nothing["configs"]], [&json!(null), &json!([])]);
    eq!(t.count("jobconfigmodel"), 0);
}

#[test]
fn wrong_deployments_and_configurations() {
    let t = T::new();
    let setting = |fields: Value| json!({"configs": [{"component": "db", "name": "file", "settings": [fields]}]});
    for wrong in [
        json!({"deployment": "single"}),
        json!({"deployment": {"about": "no name"}}),
        json!({"deployment": {"name": "x", "components": [{"name": "no role"}]}}),
        json!({"deployment": {"name": "x", "components": [{"role": "db", "mode": "magic"}]}}),
        json!({"deployment": {"name": "x", "components": [{"role": "db", "instances": 0}]}}),
        json!({"deployment": {"name": "x", "components": [{"role": "db", "nodes": ["not a uuid"]}]}}),
        json!({"deployment": {"name": "x", "components": [{"role": "db"}, {"role": "db"}]}}),
        json!({"deployment": {"name": "x", "components": [{"role": "server", "uses": ["db"]}]}}),
        json!({"configs": "postgresql.conf"}),
        json!({"configs": [{"name": "no component", "settings": []}]}),
        json!({"configs": [{"component": "db", "name": "no settings"}]}),
        json!({"configs": [{"component": "db", "name": "file", "settings": []}, {"component": "db", "name": "file", "settings": []}]}),
        json!({"configs": [{"component": "db", "name": "file", "node": "x", "settings": []}]}),
        setting(json!({"value": "no name"})),
        setting(json!({"name": "a", "value": [1]})),
        setting(json!({"name": "a", "value": "x".repeat(4097)})),
        setting(json!({"name": "a", "default": "yes"})),
        json!({"configs": [{"component": "db", "name": "file", "settings": [{"name": "a"}, {"name": "a"}]}]}),
        json!({"configs": (0..65).map(|n| json!({"component": "db", "name": n.to_string(), "settings": []})).collect::<Vec<_>>()}),
    ] {
        let r = t.upload(wrong.clone());
        assert!(r.status == 400 && !r.bytes().is_empty(), "{wrong}: {} {}", r.status, r.text());
    }
    t.upload(json!({"deployment": {"name": "x", "components": [{"role": "db"}, {"role": "db"}]}}))
        .is(400)
        .has("the role 'db' is there twice");
    t.upload(json!({"deployment": null, "configs": null})).ok();
    t.upload(json!({"deployment": {}, "configs": []})).ok();
    eq!(t.count("jobconfigmodel"), 0);
}

#[test]
fn a_comparison_tells_what_differs() {
    let t = T::new();
    let first =
        t.job(json!({"env_profile": {"name": "small"}, "env_nodes": nodes(4), "deployment": deployment(1), "configs": [postgres(16384)]}));
    let same =
        t.job(json!({"env_profile": {"name": "small"}, "env_nodes": nodes(4), "deployment": deployment(1), "configs": [postgres(16384)]}));
    let found = t.json(&format!("/profiles/?jobs={first},{same}"));
    for profile in ["environment", "deployment", "configuration"] {
        eq!(found[profile], {"known": [true, true], "rows": [], "more": 0});
    }

    let mut other = nodes(8);
    other[0]["name"] = "lab-2".into();
    other[0]["children"].as_array_mut().unwrap().push(json!({"name": "perf_cache", "uuid": uuid(), "node_type": "Docker container"}));
    let second = t.job(json!({"env_profile": {"name": "medium"}, "env_nodes": other, "deployment": deployment(3),
        "configs": [postgres(32768), {"component": "server", "name": "server.yaml", "settings": [{"name": "workers", "value": 8}]}]}));
    let plain = t.job(json!({}));
    let found = t.json(&format!("/profiles/?jobs={first},{second},{plain}"));
    let rows = |profile: &str| -> Vec<String> {
        let rows = found[profile]["rows"].as_array().unwrap().iter();
        rows.map(|r| format!("{} | {} | {} | {}", r["what"].as_str().unwrap(), r["field"].as_str().unwrap(), r["values"], r["unknown"]))
            .collect()
    };
    eq!(found["environment"]["known"], [true, true, false]);
    eq!(
        rows("environment"),
        [
            r#"Host / perf_cache |  | [null,"yes",null] | [2]"#,
            r#"Profile | Name | ["small","medium",null] | [2]"#,
            r#"Host | Name | ["lab-1","lab-2",null] | [2]"#,
            r#"Host / perf_database | RAM | ["4 GB","8 GB",null] | [2]"#,
        ]
    );
    eq!(
        rows("deployment"),
        [
            r#"Deployment | Name | ["single-node","database with replicas",null] | [2]"#,
            r#"database | Mode | ["single","primary and replicas",null] | [2]"#,
            r#"database | Instances | ["1","3",null] | [2]"#,
        ]
    );
    // The first job has not read the configuration of the server, so nobody knows if it differs
    eq!(rows("configuration"), [r#"database: PostgreSQL settings | shared_buffers | ["16384 8kB","32768 8kB",null] | [2]"#]);

    // The comparison has it too, and one job has nothing to differ from
    eq!(t.json(&format!("/results/?jobs={first},{second},{plain}"))["profiles"], found);
    eq!(t.json(&format!("/results/?jobs={first}"))["profiles"], null);
    t.get(&format!("/profiles/?jobs={first}")).is(404);
    t.get(&format!("/profiles/?jobs={first},999")).is(404);
    t.get("/profiles/?jobs=x").is(400);

    // An assistant gets the same, each value at the number of its job, in any order of the jobs
    let tool = |name: &str, args: Value| crate::mcp::call(&t, name, args).unwrap();
    let job = tool("get_job", json!({"job_id": second}));
    eq!(pick(&job, "env_profile configurations_api"), ["medium", format!("/api/v1.0/0/job/{second}/configs/")]);
    eq!(pick(&job["deployment"], "name about"), ["database with replicas", "everything on one computer"]);
    eq!(each(&job["configurations"], "name"), ["PostgreSQL settings", "server.yaml"]);
    eq!(tool("list_jobs", json!({}))["jobs"][1]["deployment"], "database with replicas");
    assert!(tool("get_job", json!({"job_id": plain})).get("deployment").is_none());
    let differs = tool("get_results", json!({"job_ids": [second, plain, first]}))["differences"].clone();
    eq!(differs["deployment"]["jobs_that_do_not_describe_it"], [plain]);
    let mode = differs["deployment"]["differences"][1].clone();
    eq!(pick(&mode, "what field"), ["database", "Mode"]);
    eq!(mode["values"], json!({first.to_string(): "single", second.to_string(): "primary and replicas", plain.to_string(): "not known"}));
    eq!(differs["configuration"]["differences"][0]["field"], "shared_buffers");
    assert!(tool("get_results", json!({"job_ids": [first]})).get("differences").is_none());
}
