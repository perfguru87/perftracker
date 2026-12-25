//! There is one tenant now. The rows of any other one must not be visible
use crate::common::*;

fn move_to_another(t: &T, table: &str) {
    let tenant = uuid::Uuid::new_v4();
    let value = if t.is_postgres() { format!("'{tenant}'") } else { format!("X'{}'", tenant.simple()) };
    t.exec(&format!("UPDATE perftracker_{table} SET tenant_id = {value}"));
}

#[test]
fn new_rows() {
    let t = T::new();
    t.job(json!({"regression_tag": "r"}));
    let tenant = if t.is_postgres() { "CAST(tenant_id AS text)" } else { "lower(hex(tenant_id))" };
    for table in ["jobmodel", "testmodel", "regressionmodel", "projectmodel"] {
        let found = t.one(&format!("SELECT DISTINCT {tenant} FROM perftracker_{table}"));
        eq!(found.as_str().unwrap().replace('-', ""), "00000000df515b429538d2b56b7ee953");
    }
}

#[test]
fn jobs() {
    let t = T::new();
    t.login();
    let id = t.job(json!({}));
    let test = t.last("testmodel");
    move_to_another(&t, "jobmodel");
    move_to_another(&t, "testmodel");
    eq!(t.rows("/job/"), []);
    let path = format!("/job/{id}");
    for path in [path.clone(), format!("{path}/tables"), format!("{path}/log/"), format!("~{path}")] {
        t.get(&path).is(404);
    }
    eq!(t.json(&format!("{path}/group/0/test/{test}")), []);
    eq!(t.json(&format!("/results/?jobs={id}"))["jobs"], []);
    t.delete(&path).is(404);
    t.patch(&path, json!({"title": "x"})).is(404);
    eq!(t.sql("SELECT title, CASE WHEN deleted THEN 1 ELSE 0 END FROM perftracker_jobmodel"), [["My job", 0]]);
    // The admin site
    t.get("!/admin/perftracker/jobmodel/").ok().has("0 Jobs");
    for page in ["change/", "delete/", "history/"] {
        let path = format!("!/admin/perftracker{}/{page}", path.replace("job", "jobmodel"));
        eq!(t.get(&path).is(302).header("location"), "/admin/");
        t.form(&path, &[("post", "yes")]).is(302);
    }
    let regression = [("title", "r"), ("tag", "r"), ("project", &t.project.to_string()), ("first_job", &id.to_string())];
    t.form("!/admin/perftracker/regressionmodel/add/", &regression).ok().has("Select a valid choice");
    eq!(t.count("jobmodel"), 1);
}

#[test]
fn projects_and_hosts() {
    let t = T::new();
    let host = t.add_host("s1", json!({}));
    t.add_lock(&[host], json!({"title": "Mine"}));
    for table in ["projectmodel", "hwfarmnodemodel", "hwfarmnodelockmodel"] {
        move_to_another(&t, table);
    }
    eq!((t.rows("/hw_farm/"), t.rows("/hw_lock/")), [[], []]);
    t.get("~/job/").is(404);
    t.upload(json!({})).is(400);
    eq!((t.count("jobmodel"), t.count("projectmodel")), [0, 1]);
}
