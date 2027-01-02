//! The commands of the server
use crate::common::*;

/// {(model, id): fields}
fn objects(text: &str) -> Value {
    let all: Vec<Value> = serde_json::from_str(text).unwrap();
    all.into_iter()
        .map(|o| (format!("{} {}", o["model"].as_str().unwrap(), o["pk"]), o["fields"].clone()))
        .collect::<serde_json::Map<_, _>>()
        .into()
}

#[test]
fn migrations() {
    let t = T::new();
    let all = t.run(&["showmigrations", "--plan"]);
    assert!(
        all.contains("[X]  perftracker.0072_run_lock") && all.contains("[X]  perftracker_rust.0005_job_pause") && !all.contains("[ ]"),
        "{all}"
    );
    assert!(t.run(&["makemigrations", "--check"]).contains("No changes detected"));
    assert!(t.run(&["migrate"]).contains("No migrations to apply"));
    t.run(&["migrate", "--check"]);
    assert!(t.run(&["sqlmigrate", "perftracker", "0069"]).contains("CREATE TABLE \"perftracker_joboutputmodel\""));
    t.run(&["check", "--database"]);
    // Back to the tables of the Python server, and forward again. The data stays
    t.job(json!({}));
    let schema = |t: &T| {
        if t.is_postgres() {
            t.sql("SELECT CAST(table_name AS text), CAST(column_name AS text), CAST(data_type AS text) FROM information_schema.columns WHERE table_schema = 'public' ORDER BY 1, 2")
        } else {
            t.sql("SELECT name, sql FROM sqlite_master ORDER BY 1")
        }
    };
    // The jobs are vacuumed after a fixed number of changes, not after a part of the table
    let vacuum_is_set = |t: &T| {
        let sql = "SELECT CAST(reloptions AS text) FROM pg_class WHERE relname = 'perftracker_jobmodel'";
        t.is_postgres() && t.sql(sql).to_string().contains("autovacuum_vacuum_threshold=2000")
    };
    let before = schema(&t);
    eq!(vacuum_is_set(&t), t.is_postgres());
    t.run(&["migrate", "perftracker_rust", "zero"]);
    assert!(!schema(&t).to_string().contains("tenant_id"));
    assert!(!vacuum_is_set(&t));
    t.run(&["migrate"]);
    eq!(schema(&t), before);
    eq!(vacuum_is_set(&t), t.is_postgres());
    eq!(t.rows("/job/").as_array().unwrap().len(), 1);
}

/// Before it, two groups could have the same tag
#[test]
fn a_migration_merges_the_duplicates() {
    let t = T::new();
    t.run(&["migrate", "perftracker_rust", "zero"]);
    t.run(&["migrate", "perftracker", "0062"]);
    for (tag, title) in [("a", "a"), ("a", "Edited"), ("a", "a"), ("b", "b")] {
        t.exec(&format!("INSERT INTO perftracker_testgroupmodel (tag, title, icon, glyphicon) VALUES ('{tag}', '{title}', '', '')"));
    }
    t.run(&["migrate"]);
    eq!(t.sql("SELECT tag, title FROM perftracker_testgroupmodel ORDER BY tag"), [["a", "Edited"], ["b", "b"]]);
}

/// The checks have a new order, and a decision keeps the place of its check
#[test]
fn a_migration_makes_problems_from_the_bugs() {
    let t = T::new();
    t.run(&["migrate", "perftracker_rust", "0022"]);
    let states = [("bug", "open"), ("bug", "closed"), ("expected", "open"), ("expected", "closed"), ("rerun", "open")];
    for (n, (kind, status)) in states.iter().enumerate() {
        t.add("problemmodel", json!({"project_id": t.project, "title": format!("p{n}"), "kind": kind, "status": status}));
    }
    let now = || t.sql("SELECT kind, status FROM perftracker_problemmodel ORDER BY id");
    t.run(&["migrate"]);
    eq!(now(), [["problem", "open"], ["problem", "closed"], ["problem", "ignored"], ["problem", "closed"], ["rerun", "open"]]);
    t.run(&["migrate", "perftracker_rust", "0022"]);
    eq!(now(), [["bug", "open"], ["bug", "closed"], ["expected", "open"], ["bug", "closed"], ["rerun", "open"]]);
}

#[test]
fn a_migration_moves_the_decisions() {
    let t = T::new();
    let job = t.job(json!({"tests": [{"tag": "a", "group": "g", "scores": [1]}]}));
    let old = ["0", "1", "2", "3", "4", "5", "6", "7:Disk: reads", "7:CPU", "8", "", "9", "another"];
    let new = ["2", "0", "3", "4", "5", "6", "1", "8:Disk: reads", "8:CPU", "7", "", "9", "another"];
    t.run(&["migrate", "perftracker_rust", "0021"]);
    let tests = old.map(|reason| json!({"job": job, "group": "g", "tag": "a", "reason": reason}));
    t.post("/problem/", json!({"title": "p", "tests": tests})).ok();
    let reasons = |t: &T| {
        let mut all: Vec<_> = t.sql("SELECT id, reason FROM perftracker_problemtestmodel ORDER BY id").as_array().unwrap().clone();
        all.sort_by_key(|row| row[0].as_i64());
        all.iter().map(|row| row[1].as_str().unwrap().to_owned()).collect::<Vec<_>>()
    };
    let before = reasons(&t);
    t.run(&["migrate"]);
    let after = reasons(&t);
    let place = |reason: &String| old.iter().position(|r| r == reason).unwrap();
    eq!(after, before.iter().map(|reason| new[place(reason)]).collect::<Vec<_>>());
    eq!(before.len(), old.len());
    t.run(&["migrate", "perftracker_rust", "0021"]);
    eq!(reasons(&t), before);
}

#[test]
fn dump_and_load() {
    let t = T::new();
    t.login();
    t.exec("INSERT INTO auth_group (id, name) VALUES (5, 'g')");
    t.exec(
        "INSERT INTO auth_group_permissions (group_id, permission_id) SELECT 5, id FROM auth_permission WHERE codename LIKE '%jobmodel'",
    );
    let job = t.job(
        json!({"regression_tag": "r", "job_title": "Ё \"\\ \n", "env_nodes": [{"name": "n", "uuid": uuid(), "software": {"a": "1"}}]}),
    );
    t.post(&format!("/job/{}/output", t.uuid_of("jobmodel", job)), json!({"first": 0, "chunks": [{"stream": "stdout", "text": "a"}]})).ok();
    t.post("/problem/", json!({"title": "p", "links": ["http://a"]})).ok();
    let file = t.home().join("data.json").display().to_string();
    t.run(&["dumpdata", "-o", &file]);
    let before = objects(&std::fs::read_to_string(&file).unwrap());
    eq!(before[format!("perftracker.jobmodel {job}")]["title"], "Ё \"\\ \n");
    eq!(before["auth.group 5"]["permissions"].as_array().unwrap().len(), 4);
    assert!(before.as_object().unwrap().len() > 100);
    let part = objects(&t.run(&["dumpdata", "perftracker", "-e", "perftracker.testmodel"]));
    assert!(part.as_object().unwrap().keys().all(|k| k.starts_with("perftracker.") && !k.contains(".testmodel ")));

    t.run(&["flush", "--noinput"]);
    eq!((t.count("jobmodel"), t.one("SELECT count(*) FROM auth_user")), [0, 0]);
    assert!(t.one("SELECT count(*) FROM auth_permission").as_i64().unwrap() > 50);
    t.run(&["loaddata", &file]);
    let after = objects(&t.run(&["dumpdata"]));
    for (key, fields) in before.as_object().unwrap() {
        same(after[key].clone(), fields.clone(), key);
    }
    let new: Vec<_> = after.as_object().unwrap().keys().filter(|k| before.get(k).is_none()).collect();
    eq!(new, ["perftracker.projectmodel 1"]); // the default project comes back with the empty tables
    eq!(each(&t.rows("/job/"), "id"), [job]);
    assert!(t.job(json!({})) > job); // the next ids are after the loaded ones
    // Nothing stays of a wrong file
    let wrong = json!([{"model": "auth.group", "pk": 77, "fields": {"name": "x", "permissions": []}}, {"model": "perftracker.jobmodel", "pk": 78, "fields": {"project": 1}}]);
    std::fs::write(&file, wrong.to_string()).unwrap();
    let (is_ok, _, error) = t.try_run(&["loaddata", &file], &[]);
    assert!(!is_ok && error.contains("jobmodel"), "{error}");
    eq!(t.one("SELECT count(*) FROM auth_group WHERE id = 77"), 0);
}

#[test]
fn users() {
    let t = T::new();
    let env = [
        ("DJANGO_SUPERUSER_PASSWORD", "My-password-1"),
        ("DJANGO_SUPERUSER_USERNAME", "root"),
        ("DJANGO_SUPERUSER_EMAIL", "root@Example.com"),
    ];
    let create = || t.try_run(&["createsuperuser", "--noinput"], &env);
    assert!(create().0);
    eq!(t.sql("SELECT email FROM auth_user WHERE is_staff AND is_superuser AND is_active"), [["root@example.com"]]);
    let (is_ok, _, error) = create();
    assert!(!is_ok && error.contains("That username is already taken"), "{error}");
    t.sign_in("root", "My-password-1").ok();
    t.exec(&format!(
        "INSERT INTO django_session (session_key, session_data, expire_date) VALUES ('old', '', {})",
        quote(&time(-24 * 3600))
    ));
    t.run(&["clearsessions"]);
    eq!(t.one("SELECT count(*) FROM django_session"), 1);
}

#[test]
fn other_commands() {
    let t = T::new();
    let (_, out, errors) = t.try_run(
        &["check", "--deploy"],
        &[("ALLOWED_HOSTS", "*"), ("AUTH_LDAP_SERVER_URI", "ldap://dc"), ("AUTH_LDAP_USER_SEARCH_BASE", "dc=x")],
    );
    assert!((out.clone() + &errors).contains("ALLOWED_HOSTS") && (out + &errors).contains("AUTH_LDAP"));
    let (_, settings, _) = t.try_run(&["diffsettings"], &[("AUTH_LDAP_BIND_PASSWORD", "bind-secret")]);
    assert!(!settings.contains("the-key-of-the-tests") && !settings.contains("bind-secret"), "{settings}");
    assert!(t.run(&["inspectdb", "perftracker_projectmodel"]).contains("pub struct Model"));
    let folder = t.home().join("static").display().to_string();
    let (is_ok, out, _) = t.try_run(&["collectstatic", "--noinput"], &[("STATIC_ROOT", &folder)]);
    assert!(is_ok && out.contains("static files copied"), "{out}");
    assert!(t.home().join("static/js/pt_new.js").is_file());
}
