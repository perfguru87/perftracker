//! The admin site
use std::collections::{BTreeMap, BTreeSet};

use crate::common::*;

const PT: &str = "!/admin/perftracker/";
const NEW: &str = "Correct-horse-7";

type Data = BTreeMap<String, Vec<String>>;

fn new() -> T {
    let t = T::new();
    t.login();
    t
}

/// `data("title=a&hw_nodes=1&hw_nodes=2")`, the values are not encoded
fn data(text: &str) -> Data {
    let mut ret = Data::new();
    for (k, v) in text.split('&').filter_map(|p| p.split_once('=')) {
        ret.entry(k.into()).or_default().push(v.into());
    }
    ret
}

fn with(first: &Data, more: &str) -> Data {
    let mut ret = first.clone();
    ret.extend(data(more));
    ret
}

fn post(web: &Web, path: &str, data: &Data) -> R {
    web.post(path, Body::Form(data.iter().flat_map(|(k, all)| all.iter().map(|v| (k.clone(), v.clone()))).collect()))
}

#[track_caller]
fn save(t: &T, path: &str, data: &Data) -> R {
    let r = post(t, path, data);
    assert_eq!(r.status, 302, "{path}: {:?}", find1(r#"class="err">([^<]*)"#, &r.text()));
    r
}

fn unescape(text: &str) -> String {
    let named = text
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&#x2f;", "/");
    named.replace("&#x2F;", "/").replace("&amp;", "&")
}

/// What a browser would send if nobody changes anything
fn form(t: &T, path: &str) -> Data {
    let page = t.get(path).ok().text();
    let body = page.split("novalidate>").nth(1).unwrap().split("<template").next().unwrap();
    let mut ret = Data::new();
    for tag in find1("<input ([^>]*)>", body) {
        let get = |name: &str| find1(&format!(r#"(?:^|\s){name}="([^"]*)""#), &tag).pop();
        if let Some(name) = get("name").filter(|_| !tag.contains("type=\"checkbox\"") || tag.contains(" checked")) {
            ret.insert(name, vec![get("value").map_or("on".into(), |v| unescape(&v))]);
        }
    }
    for text in find(r#"<textarea[^>]*name="([^"]*)"[^>]*>\n(.*?)</textarea>"#, body) {
        ret.insert(text[0].clone(), vec![unescape(&text[1])]);
    }
    for select in find(r#"<select[^>]*name="([^"]*)"[^>]*>(.*?)</select>"#, body) {
        ret.insert(select[0].clone(), find1(r#"value="([^"]*)" selected"#, &select[1]));
    }
    ret.remove("csrfmiddlewaretoken");
    ret
}

/// A browser of a user with only these permissions
fn staff(t: &T, permissions: &[&str]) -> Web {
    let user = t.add_user("bob", json!({"is_staff": true}));
    for name in permissions {
        t.exec(&format!("INSERT INTO auth_user_user_permissions (user_id, permission_id) SELECT {user}, id FROM auth_permission WHERE codename = '{name}'"));
    }
    let web = t.browser();
    web.sign_in("bob", PASSWORD).ok();
    web
}

fn login_form(web: &Web, query: &str, name: &str, password: &str) -> R {
    web.form(&format!("!/admin/login/{query}"), &[("username", name), ("password", password)])
}

#[test]
fn login_and_logout() {
    let t = new();
    let web = t.browser();
    eq!(web.get("!/admin/auth/user/?q=a%20b").is(302).header("location"), "/admin/login/?next=/admin/auth/user/%3Fq%3Da%2520b");
    login_form(&web, "", "admin", "wrong").ok().has("Please enter the correct username and password for a staff account");
    eq!(login_form(&web, "?next=/admin/auth/", "admin", PASSWORD).is(302).header("location"), "/admin/auth/");
    web.get("!/admin/").ok().has("Site administration");
    web.get("!/admin/logout/").is(405);
    let sessions = "SELECT count(*) FROM django_session";
    let before = t.one(sessions).as_i64().unwrap();
    web.form("!/admin/logout/", &[]).ok().has("Logged out");
    web.get("!/admin/").is(302);
    eq!(t.one(sessions), before - 1);
    for url in ["http://evil.com/", "//evil.com/", "/\\evil.com", "javascript:alert(1)"] {
        eq!(login_form(&t.browser(), &format!("?next={}", encode(url)), "admin", PASSWORD).is(302).header("location"), "/admin/");
    }
}

#[test]
fn only_for_staff() {
    let t = new();
    let user = t.add_user("user", json!({}));
    let web = t.browser();
    login_form(&web, "", "user", PASSWORD).ok().has("for a staff account");
    web.sign_in("user", PASSWORD).ok();
    for path in [
        "",
        "auth/",
        "auth/user/",
        "auth/user/add/",
        &format!("auth/user/{user}/change/"),
        &format!("auth/user/{user}/password/"),
        "perftracker/jobmodel/1/delete/",
        "perftracker/jobmodel/1/history/",
        "password_change/",
    ] {
        for method in ["get", "post"] {
            let page = web.send(method, &format!("!/admin/{path}"), Body::Form(vec![])).is(302);
            assert!(page.header("location").starts_with("/admin/login/"), "{path}");
        }
    }
    web.get("!/admin/login/").ok().has("You are authenticated as user, but are not authorized");
}

#[test]
fn csrf() {
    let mut t = new();
    let mut web = t.browser();
    web.is_csrf_ok = false;
    web.sign_in("admin", PASSWORD).ok();
    let path = &format!("{PT}testgroupmodel/add/");
    let good = data("tag=a&title=a&glyphicon=a&icon=a");
    post(&web, path, &good).is(403);
    let token =
        find1(r#"novalidate>\s*<input type="hidden" name="csrfmiddlewaretoken" value="(\w{64})""#, &web.get(path).ok().text()).remove(0);
    post(&web, path, &with(&good, &format!("csrfmiddlewaretoken={}", "a".repeat(64)))).is(403);
    let good = with(&good, &format!("csrfmiddlewaretoken={token}"));
    for origin in ["http://evil.com", "null", "https://127.0.0.1.evil.com"] {
        web.headers = vec![("Origin", origin.into())];
        post(&web, path, &good).is(403);
    }
    eq!(t.count("testgroupmodel"), 0);
    web.headers = vec![("Origin", web.base.clone())];
    post(&web, path, &good).is(302);
    eq!(t.count("testgroupmodel"), 1);
    // TLS ends in a proxy
    t.start(&[("CSRF_TRUSTED_ORIGINS", "https://perf.example.com")]);
    web.base.clone_from(&t.base);
    web.headers = vec![("Origin", "https://perf.example.com".into())];
    post(&web, path, &with(&good, "tag=b")).is(302);
}

#[test]
fn own_password() {
    let t = new();
    let other = t.browser();
    other.sign_in("admin", PASSWORD).ok();
    let path = "!/admin/password_change/";
    let fields = |old: &str, new: &str| data(&format!("old_password={old}&new_password1={new}&new_password2={new}"));
    post(&t, path, &fields("no", NEW)).ok().has("Your old password was entered incorrectly");
    post(&t, path, &fields(PASSWORD, "12345")).ok().has("too short").has("too common").has("entirely numeric");
    save(&t, path, &fields(PASSWORD, NEW));
    t.get("!/admin/password_change/done/").ok().has("Your password was changed");
    other.get("!/admin/").is(302); // all other sessions have ended
    t.browser().sign_in("admin", NEW).ok();
}

/// The fields of the forms are the ones that the Python server had
#[test]
fn all_models() {
    let t = new();
    let links: BTreeSet<_> = find1(r#"href="(/admin/\w+/\w+/)""#, &t.get("!/admin/").ok().text())
        .into_iter()
        .filter(|l| l != "/admin/password_change/")
        .collect();
    let mut shown = json!({});
    for link in links {
        t.get(&format!("!{link}")).ok();
        if link == "/admin/perftracker/dashboardmodel/" {
            continue; // nobody can add them there, see dashboards.rs
        }
        let names: BTreeSet<_> = find1(r#"<(?:input|select|textarea)[^>]* name="(\w+)""#, &t.get(&format!("!{link}add/")).ok().text())
            .into_iter()
            .filter(|n| !n.starts_with('_') || n == "_jobs" || n == "_job_ids")
            .filter(|n| n != "csrfmiddlewaretoken" && n != "next")
            .collect();
        shown[link] = json!(names);
    }
    let expected: Value = serde_json::from_str(include_str!("admin_fields.json")).unwrap();
    assert!(shown == expected, "{shown:#}");
    for path in ["nope/", "auth/nope/", "auth/permission/", "sessions/session/", "perftracker/testmodel/", "auth/user/x/change/"] {
        t.get(&format!("!/admin/{path}")).is(404);
    }
    eq!(t.get(&format!("{PT}jobmodel/5/")).header("location"), "/admin/perftracker/jobmodel/5/change/");
    eq!(t.get(&format!("{PT}jobmodel/5/change/")).header("location"), "/admin/");
    t.get("!/admin/").ok().has("Job with ID “5” doesn’t exist");
}

/// What the form shows is exactly what it saves
#[test]
fn unchanged_forms_change_nothing() {
    let t = new();
    let job = t.job(json!({"regression_tag": "r", "job_title": format!("  {SCRIPT} & \"q\" "), "links": {"a": "http://a"},
                           "env_nodes": [{"name": "n", "uuid": uuid(), "software": {"PostgreSQL": "18.7", "б": "1"}}]}));
    let cmp = t.post("/comparison/", json!({"title": "c", "jobs": [job]})).ok().json()["id"].as_i64().unwrap();
    let host = t.add_host("h", json!({}));
    let problem = t
        .post(
            "/problem/",
            json!({"title": "p", "description": "line 1\nline 2 \\ é", "links": ["http://a"], "tests": [{"job": job, "tag": "t"}]}),
        )
        .ok()
        .json()["id"]
        .as_i64()
        .unwrap();
    let tables = [
        ("jobmodel", job),
        ("comparisonmodel", cmp),
        ("hwfarmnodemodel", host),
        ("problemmodel", problem),
        ("regressionmodel", t.last("regressionmodel")),
        ("envnodemodel", t.last("envnodemodel")),
        ("projectmodel", t.project),
    ];
    let rows = || {
        let all: Vec<Value> = serde_json::from_str(&t.run(&["dumpdata", "perftracker"])).unwrap();
        all.into_iter()
            .map(|mut o| {
                o["fields"].as_object_mut().unwrap().remove("updated");
                o
            })
            .collect::<Vec<_>>()
    };
    let before = rows();
    for (name, id) in tables {
        let path = format!("{PT}{name}/{id}/change/");
        t.get(&path).ok().hasnt(SCRIPT);
        save(&t, &path, &form(&t, &path));
        assert!(rows() == before, "{name}: {}\n{}", json!(before), json!(rows()));
    }
    eq!(t.sql("SELECT DISTINCT change_message FROM django_admin_log"), [["[]"]]);
    t.get(&format!("{PT}jobmodel/")).ok().has("&lt;script&gt;").hasnt(SCRIPT);
}

#[test]
fn add_change_history_delete() {
    let t = new();
    save(&t, &format!("{PT}projectmodel/add/"), &data("name=Новый&description=d&nav_prio=5&nav_visible=on"));
    let id = t.last("projectmodel");
    t.get(&format!("{PT}projectmodel/")).ok().has("The PerfTracker Project “Новый” was added successfully.");
    let path = format!("{PT}projectmodel/{id}/");
    let page = save(&t, &format!("{path}change/"), &data("name=New&description=d&nav_prio=5&_continue=1"));
    eq!(format!("!{}", page.header("location")), format!("{path}change/"));
    eq!(
        t.sql(&format!("SELECT name, nav_prio, CASE WHEN nav_visible THEN 1 ELSE 0 END FROM perftracker_projectmodel WHERE id = {id}")),
        [["New", 5, 0]]
    );
    t.get(&format!("{path}history/")).ok().has("Changed Name, Nav visible.");
    t.get(&format!("{path}delete/")).ok().has("the PerfTracker Project “New (hidden)”");
    eq!(t.count("projectmodel"), 2);
    save(&t, &format!("{path}delete/"), &data("post=yes"));
    eq!(t.count("projectmodel"), 1);
    eq!(
        t.sql("SELECT action_flag, object_repr FROM django_admin_log ORDER BY id"),
        [[1, "Новый"], [2, "New (hidden)"], [3, "New (hidden)"]]
    );
    t.get("!/admin/").ok().has("My recent actions");
}

#[test]
fn wrong_values() {
    let t = new();
    let (path, good) = (format!("{PT}projectmodel/add/"), data("name=typed text&description=d&nav_prio=5"));
    for (change, error) in [
        ("name=", "This field is required"),
        ("nav_prio=x", "Enter a whole number"),
        ("nav_prio=99999999999", "Enter a whole number"),
        (&format!("name={}", "a".repeat(65)), "at most 64 characters"),
        ("name=a\0", "Null characters"),
    ] {
        post(&t, &path, &with(&good, change)).ok().has(error).has("Please correct the errors below");
    }
    let path = format!("{PT}problemmodel/add/");
    let good = data(&format!("project={}&kind=problem&status=open&title=t&links=[]&author=&created=2026-01-02 03:04:05", t.project));
    for (change, error) in [
        ("project=999999", "Select a valid choice"),
        ("project=x", "Select a valid choice"),
        ("kind=nope", "nope is not one of the available"),
        ("links={", "Enter a valid JSON"),
        ("created=soon", "Enter a valid date/time"),
        ("created=2026-02-30 00:00", "Enter a valid date/time"),
    ] {
        post(&t, &path, &with(&good, change)).ok().has(error);
    }
    eq!(t.count("problemmodel"), 0);
    save(&t, &path, &good);
    assert!(t.one("SELECT CAST(created AS text) FROM perftracker_problemmodel").as_str().unwrap().starts_with("2026-01-02 03:04:05"));
    let (path, group) = (format!("{PT}testgroupmodel/add/"), data("tag=a&title=a&glyphicon=a&icon=a"));
    save(&t, &path, &group);
    post(&t, &path, &group).ok().has("Test group with this Tag already exists");
    save(&t, &format!("{PT}testgroupmodel/{}/change/", t.last("testgroupmodel")), &with(&group, "title=b"));
    eq!(t.sql("SELECT title FROM perftracker_testgroupmodel"), [["b"]]);
    let path = format!("{PT}hwfarmnodelocktypemodel/add/");
    post(&t, &path, &data("name=a&bg_color=red&fg_color=#12"))
        .ok()
        .has("Background color is invalid, must be #000000")
        .has("Foreground color is invalid");
    save(&t, &path, &data("name=a&bg_color=#fff&fg_color=#003399"));
}

#[test]
fn lists() {
    let t = new();
    for n in 0..105 {
        t.add("problemmodel", json!({"project_id": t.project, "title": format!("p{n:03}%"), "kind": if n % 2 == 1 { "problem" } else { "rerun" }, "author": "me"}));
    }
    let path = format!("{PT}problemmodel/");
    let titles = |query: &str| find1(r"<td>(p\d+%)</td>", &t.get(&format!("{path}{query}")).ok().text());
    let names = |numbers: &[i32]| numbers.iter().map(|n| format!("p{n:03}%")).collect::<Vec<_>>();
    let first = titles("");
    eq!((first.len(), &first[0]), [100, "p104%"]);
    eq!(titles("?p=2"), names(&[4, 3, 2, 1, 0]));
    eq!(titles("?o=4")[..2], names(&[0, 1]));
    eq!(titles("?q=P05"), names(&(50..60).rev().collect::<Vec<_>>()));
    eq!(titles("?q=p01%209%25&kind__exact=problem"), names(&[19]));
    eq!(titles("?q=%25&kind__exact=rerun&o=4")[..2], names(&[0, 2]));
    eq!(titles("?kind__exact=nope"), []);
    eq!(titles(&format!("?project__id__exact={}", t.project)).len(), 100);
    for query in ["project__id__exact=x", "project__id__exact=99999999999", "p=x", "p=-1", "o=99", "o=x", "q=%00", "p=99999999999999999999"]
    {
        t.get(&format!("{path}?{query}")).ok();
    }
    t.get(&format!("{path}?q={}", encode(&format!("\"{SCRIPT}")))).ok().hasnt(SCRIPT);

    let ids = t.sql("SELECT id FROM perftracker_problemmodel ORDER BY id LIMIT 2");
    let two = data(&format!("action=delete_selected&_selected_action={}&_selected_action={}", ids[0][0], ids[1][0]));
    post(&t, &path, &two).ok().has("the selected 2 Problems");
    eq!(t.count("problemmodel"), 105);
    save(&t, &path, &with(&two, "post=yes"));
    eq!(t.count("problemmodel"), 103);
    t.get(&path).ok().has("Successfully deleted 2 Problems.");
    save(&t, &path, &data("action=delete_selected"));
    t.get(&path).ok().has("Items must be selected");
}

#[test]
fn tests_of_a_problem() {
    let t = new();
    let job = t.job(json!({}));
    let [problem, other] = ["p", "other"].map(|title| t.add("problemmodel", json!({"project_id": t.project, "title": title})));
    let add = |problem: i64, tag: &str| t.add("problemtestmodel", json!({"problem_id": problem, "job_id": job, "tag": tag}));
    let (_, second, alien) = (add(problem, "a"), add(problem, "b"), add(other, "alien"));
    let path = format!("{PT}problemmodel/{problem}/change/");
    let shown = form(&t, &path);
    eq!([&shown["tests-TOTAL_FORMS"], &shown["tests-0-tag"], &shown["tests-1-tag"]], [["2"], ["a"], ["b"]]);
    save(
        &t,
        &path,
        &with(
            &shown,
            &format!(
                "tests-0-DELETE=on&tests-1-tag=B&tests-TOTAL_FORMS=5&tests-2-job={job}&tests-2-tag=a&\
                                            tests-3-id={alien}&tests-3-job={job}&tests-3-tag=stolen"
            ),
        ),
    );
    let tests = t.sql("SELECT id, tag, problem_id FROM perftracker_problemtestmodel ORDER BY id");
    eq!([&tests[0], &tests[1]], [[second, "B", problem], [alien, "alien", other]]);
    eq!([&tests[2][1], &tests[2][2]], ["a", problem]);
    post(&t, &path, &with(&form(&t, &path), "tests-0-job=99999&tests-1-tag="))
        .ok()
        .has("Select a valid choice")
        .has("This field is required");
}

#[test]
fn deletions() {
    let t = new();
    let jobs = [2, 3, 4].map(|n| t.job(json!({"regression_tag": "r", "end": format!("2024-04-30T1{n}:00:00+00:00")})));
    t.post("/problem/", json!({"title": "p", "tests": [{"job": jobs[2], "tag": "t"}]})).ok();
    t.post("/comparison/", json!({"title": "c", "jobs": [jobs[0], jobs[2]], "baseline": jobs[2]})).ok();
    let path = format!("{PT}jobmodel/{}/delete/", jobs[2]);
    t.get(&path).ok().has("Tests with problems: 1").has("Tests results: 1");
    save(&t, &path, &data("post=yes"));
    eq!(["jobmodel", "testmodel", "problemtestmodel", "problemmodel"].map(|n| t.count(n)), [2, 2, 0, 1]);
    eq!(t.sql("SELECT baseline_id FROM perftracker_comparisonmodel"), [[null]]);
    eq!(t.sql("SELECT jobmodel_id FROM perftracker_comparisonmodel__jobs"), [[jobs[0]]]);
    let regression = "SELECT first_job_id, last_job_id, jobs FROM perftracker_regressionmodel";
    eq!(t.sql(regression), [[jobs[0], jobs[1], 2]]);
    let path = format!("{PT}jobmodel/{}/change/", jobs[0]);
    save(&t, &path, &with(&form(&t, &path), "deleted=on"));
    eq!(t.one("SELECT jobs FROM perftracker_regressionmodel"), 1);
    save(&t, &format!("{PT}projectmodel/{}/delete/", t.project), &data("post=yes"));
    eq!(["jobmodel", "testmodel", "regressionmodel", "comparisonmodel"].map(|n| t.count(n)), [0, 0, 0, 0]);
}

#[test]
fn regressions_count_their_jobs() {
    let t = new();
    let fields = data(&format!("title=r&tag=r&project={}&first_job=&last_job=&jobs=", t.project));
    save(&t, &format!("{PT}regressionmodel/add/"), &fields);
    eq!(t.sql("SELECT jobs FROM perftracker_regressionmodel"), [[0]]);
    let page = t.get(&format!("~/regression/{}", t.last("regressionmodel"))).ok();
    page.hasnt("First job");
    t.exec("DELETE FROM perftracker_regressionmodel");
    t.job(json!({"regression_tag": "r"}));
    save(&t, &format!("{PT}regressionmodel/{}/change/", t.last("regressionmodel")), &fields);
    eq!(t.sql("SELECT jobs FROM perftracker_regressionmodel"), [[1]]);
}

#[test]
fn locks() {
    let t = new();
    let [free, mine, taken] = ["free", "mine", "taken"].map(|name| t.add_host(name, json!({})));
    let other = t.add_lock(&[taken], json!({"title": "other"}));
    t.apply_lock(other);
    let fields = data("title=l&owner=me&begin=2024-01-01 00:00:00&end=&planned_dur_hrs=5&manual=on");
    let nodes = |ids: &[i64]| ids.iter().map(|id| format!("hw_nodes={id}")).collect::<Vec<_>>().join("&");
    let path = format!("{PT}hwfarmnodelockmodel/add/");
    t.get(&path).ok().has(&format!("#{free}, free")).hasnt(&format!("#{taken}, taken"));
    post(&t, &path, &with(&fields, &nodes(&[mine, taken]))).ok().has("is already locked");
    save(&t, &path, &with(&fields, &nodes(&[mine])));
    let lock = t.last("hwfarmnodelockmodel");
    let locked = || t.sql("SELECT locked_by_id FROM perftracker_hwfarmnodemodel ORDER BY id");
    eq!(locked(), [[null], [lock], [other]]);
    let path = format!("{PT}hwfarmnodelockmodel/{lock}/change/");
    save(&t, &path, &with(&fields, &nodes(&[mine, free])));
    eq!(locked(), [[lock], [lock], [other]]);
    save(&t, &path, &with(&fields, &format!("{}&end=2024-01-02 00:00:00", nodes(&[free]))));
    eq!(locked(), [[null], [null], [other]]);
    post(&t, &path, &fields).ok().has("This field is required");
    save(&t, &format!("{PT}hwfarmnodelockmodel/{other}/delete/"), &data("post=yes"));
    eq!(locked(), [[null], [null], [null]]);
}

/// A list of all jobs would be too long, so the form has a field for the id
#[test]
fn many_objects() {
    let t = new();
    t.job(json!({"tests": []}));
    let columns = "title, uuid, suite_name, suite_ver, duration, upload, tests_total, tests_completed, tests_failed, tests_errors, tests_warnings, \
                   testcases_total, testcases_errors, project_id, deleted, status, status_msg, planned_tests";
    let numbers = "WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM n WHERE x < 501)";
    t.exec(&format!("{numbers} INSERT INTO perftracker_jobmodel ({columns}) SELECT {columns} FROM perftracker_jobmodel, n"));
    let ids = t.sql("SELECT id FROM perftracker_jobmodel ORDER BY id LIMIT 2");
    let (a, b) = (&ids[0][0], &ids[1][0]);
    let path = format!("{PT}comparisonmodel/add/");
    eq!(find1(r#"(<select[^>]* name="(?:_jobs|baseline)")"#, &t.get(&path).ok().text()), []);
    let fields = data(&format!(
        "title=c&project={}&updated=2026-01-01 00:00:00&charts_type=0&tables_type=0&tests_type=0&values_type=0&_job_ids=[]&baseline={b}",
        t.project
    ));
    post(&t, &path, &with(&fields, &format!("_jobs={a}, 999999999"))).ok().has("Select a valid choice");
    save(&t, &path, &with(&fields, &format!("_jobs={a}, {b}")));
    eq!(t.sql("SELECT jobmodel_id FROM perftracker_comparisonmodel__jobs ORDER BY 1"), [[a], [b]]);
    let shown = form(&t, &format!("{PT}comparisonmodel/{}/change/", t.last("comparisonmodel")));
    eq!([&shown["_jobs"], &shown["baseline"]], [[format!("{a}, {b}")], [b.to_string()]]);
    // And the ones with more ids than a query can have
    save(&t, &format!("{PT}projectmodel/{}/delete/", t.project), &data("post=yes"));
    eq!(t.count("jobmodel"), 0);
}

#[test]
fn users_and_groups() {
    let t = new();
    let permission = t.one("SELECT id FROM auth_permission WHERE codename = 'view_jobmodel'");
    save(&t, "!/admin/auth/group/add/", &data(&format!("name=Viewers&permissions={permission}")));
    let group = t.one("SELECT id FROM auth_group");
    eq!(t.sql("SELECT group_id, permission_id FROM auth_group_permissions"), [[group, permission]]);

    let path = "!/admin/auth/user/add/";
    post(&t, path, &data("username=admin&password1=a&password2=b"))
        .ok()
        .has("A user with that username already exists.")
        .has("The two password fields didn’t match.");
    post(&t, path, &data("username=a b&password1=a&password2=a")).ok().has("Enter a valid username").has("This password is too short");
    let page = save(&t, path, &data(&format!("username=alice&password1={NEW}&password2={NEW}")));
    let path = format!("!/admin/auth/user/{}/", t.one("SELECT id FROM auth_user WHERE username = 'alice'"));
    eq!(format!("!{}", page.header("location")), format!("{path}change/"));
    let hash = t.one("SELECT password FROM auth_user WHERE username = 'alice'");
    t.get(&format!("{path}change/")).ok().hasnt(hash.as_str().unwrap());
    let fields = with(&form(&t, &format!("{path}change/")), &format!("is_staff=on&groups={group}&email=alice@example.com"));
    save(&t, &format!("{path}change/"), &fields);
    let web = t.browser();
    login_form(&web, "", "alice", NEW).is(302);
    web.get(&format!("{PT}jobmodel/")).ok();
    web.get(&format!("{PT}jobmodel/add/")).is(403);
    post(&t, &format!("{path}change/"), &with(&fields, "email=nope")).ok().has("Enter a valid email address");
    // The administrator changes the password, so the user must sign in again
    save(&t, &format!("{path}password/"), &data(&format!("password1={NEW}x&password2={NEW}x")));
    web.get("!/admin/").is(302);
    web.sign_in("alice", &format!("{NEW}x")).ok();
    t.get(&format!("!/admin/auth/user/?groups__id__exact={group}")).ok().has("1 user");
    t.get("!/admin/auth/user/?is_superuser__exact=1&q=ALICE").ok().has("0 users");
    save(&t, &format!("{path}delete/"), &data("post=yes"));
    let admin = t.one("SELECT id FROM auth_user");
    save(&t, &format!("!/admin/auth/user/{admin}/delete/"), &data("post=yes"));
    t.get("!/admin/").is(302);
}

#[test]
fn permissions() {
    let t = new();
    let job = t.job(json!({"regression_tag": "r"}));
    let path = format!("{PT}jobmodel/{job}/");
    let web = staff(&t, &["view_jobmodel", "view_user", "view_projectmodel", "delete_projectmodel"]);
    let index: BTreeSet<_> = find1(r#"href="(/admin/\w+/\w+/(?:add/)?)""#, &web.get("!/admin/").ok().text())
        .into_iter()
        .filter(|l| l != "/admin/password_change/")
        .collect();
    eq!(index, ["/admin/auth/user/", "/admin/perftracker/jobmodel/", "/admin/perftracker/projectmodel/"]);
    web.get(&format!("{path}change/")).ok().has("View Job").hasnt("name=\"_save\"");
    let admin = t.one("SELECT id FROM auth_user WHERE username = 'admin'");
    let fields = data(&format!("post=yes&password1={NEW}&password2={NEW}"));
    for url in [
        format!("{path}change/"),
        format!("{path}delete/"),
        format!("{PT}jobmodel/add/"),
        format!("{PT}regressionmodel/"),
        format!("{PT}regressionmodel/add/"),
        "!/admin/auth/user/add/".into(),
        format!("!/admin/auth/user/{admin}/change/"),
        format!("!/admin/auth/user/{admin}/password/"),
    ] {
        post(&web, &url, &fields).is(403);
    }
    post(&web, &format!("{PT}jobmodel/"), &data(&format!("action=delete_selected&_selected_action={job}&post=yes"))).is(403);
    // It would delete the jobs too
    let path = format!("{PT}projectmodel/{}/delete/", t.project);
    web.get(&path).ok().has("your account can’t delete: ");
    post(&web, &path, &fields).is(403);
    eq!((t.count("jobmodel"), t.count("projectmodel")), [1, 1]);
    t.browser().sign_in("admin", PASSWORD).ok();
}
