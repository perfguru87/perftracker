//! The pages of the site, the static files, the names of the hosts, and the metrics
use crate::common::*;

#[test]
fn menu() {
    let t = T::new();
    let page = t.get("~/home/").ok().text();
    let nav = &find1(r#"<nav class="ptn-menu"(.*?)</nav>"#, &page)[0];
    // "Jobs" has a badge for the number of the running jobs, empty until the page asks the server
    let links = find(r#"<a href="([^"]*)"[^>]*>([^<]*)(?:<b class="ptn-run" id="ptn_run" hidden></b>)?</a>"#, nav);
    eq!(find(r#">([^<]*)<b class="ptn-run""#, nav), [["Jobs"]]);
    let names: Vec<_> = links.iter().map(|l| l[1].trim()).collect();
    eq!(names, ["Home", "Suites", "Jobs", "Comparisons", "Regressions", "Problems", "Test Infrastructure"]);
    for link in &links {
        let page = t.get(&format!("!{}", link[0])).ok().text();
        eq!(find(r#"<a href="([^"]*)" aria-current="page">([^<]*)(?:<b[^>]*></b>)?</a>"#, &page), [[link[0], link[1].trim()]]);
    }
    eq!(t.get("!/").is(302).header("location"), "/1/home/");
    t.get("~/home/").ok().has("/static/js/pt_new.js").hasnt("bootstrap");
    // The old skin is no longer there
    t.get("~/job/?skin=classic").ok().has("/static/js/pt_new.js").hasnt("Classic");
    t.get("!/redirect/").ok();
    t.get("!/nope").is(404);
}

#[test]
fn guide() {
    let t = T::new();
    for page in ["home", "job", "regression", "guide"] {
        t.get(&format!("~/{page}/")).ok().has(&format!(r#"<a class="ptn-help" href="/{}/guide/""#, t.project));
    }
    let page = t.get("~/guide/").ok().has("/static/js/pt_guide.js").has("href=\"/docs\"").has("/openapi.json").has("change_api").text();
    let mcp = &find1(r#"<code id="mcp-url">([^<]*)</code>"#, &page)[0];
    assert!(mcp.starts_with("http://") && mcp.ends_with("/mcp"), "{mcp}");
    // Grafana is another program, it is not in the tests
    for link in find(r##"href="(/[^"#]*)""##, &page).into_iter().filter(|l| !l[0].starts_with("/grafana")) {
        t.get(&format!("!{}", link[0])).ok();
    }
}

#[test]
fn projects() {
    let t = T::new();
    let (_, second) = t.add_project("Second");
    let hidden = t.add("projectmodel", json!({"name": "Hidden", "nav_prio": 3, "nav_visible": false}));
    for page in ["home", "job", "comparison", "regression", "problem", "hw_farm"] {
        let html = t.get(&format!("~/{page}/")).ok().text();
        let links = find(&format!(r#"<a href="(/\d+)/{page}/?">([^<]*)</a>"#), &html);
        for (id, name) in [(t.project, "Test project"), (second, "Second"), (0, "All projects")] {
            assert!(links.contains(&vec![format!("/{id}"), name.into()]), "{page}: {links:?}");
        }
        assert!(!links.iter().any(|l| l[1] == "Hidden"));
    }
    // A client looks for the id of its project in the API, so the hidden ones are there too
    for api in ["!/api/v1.0/0", ""] {
        let mut ids: Vec<_> = t.json(&format!("{api}/project/")).as_array().unwrap().iter().map(|p| p["id"].as_i64().unwrap()).collect();
        ids.sort_unstable();
        eq!(ids, [t.project, second, hidden]);
    }
    eq!(t.json("/home/"), []);
}

#[test]
fn lists_of_a_project() {
    let t = T::new();
    t.login();
    let job = t.job(json!({"regression_tag": "r"}));
    t.post("/comparison/", json!({"title": "c", "jobs": [job]})).ok();
    t.post("/problem/", json!({"title": "p"})).ok();
    let (other, _) = t.add_project("Other project");
    for (path, key) in [("/job/", "data"), ("/comparison/", "data"), ("/regression/", "data"), ("/problem/", "problems")] {
        for (api, count) in [("", 1), ("!/api/v1.0/0", 1), (&other, 0)] {
            same(json!(t.json(&format!("{api}{path}"))[key].as_array().unwrap().len()), json!(count), &format!("{api}{path}"));
        }
    }
}

/// The numbers of the home page, and what needs attention
fn home(t: &T, project: i64) -> (Value, Value) {
    let d = t.json(&format!("!/api/v1.0/{project}/home/summary/"));
    let list = |key: &str| d[key].as_array().unwrap().clone();
    let jobs: usize = list("hosts").iter().map(|h| h["jobs"].as_array().unwrap().len()).sum();
    let charts: i64 = list("undecided").iter().map(|u| u["charts"].as_i64().unwrap()).sum();
    let attention = list("attention").iter().map(|a| json!([a["critical"], a["kind"], a["title"]])).collect::<Vec<_>>();
    (
        json!({"attention": d["attention_count"], "running": d["running"], "problems": d["problems_count"], "charts": charts, "on_hosts": jobs}),
        json!(attention),
    )
}

fn run(t: &T, title: &str, hours_ago: i64, errors: i32) -> i64 {
    let at = |hours: i64| time(-3600 * hours).replace(' ', "T");
    t.job(json!({"job_title": title, "begin": at(hours_ago + 1), "end": at(hours_ago), "tests": [{"tag": "latency", "group": "disk", "scores": [1], "errors": errors}]}))
}

#[test]
fn home_page() {
    let t = T::new();
    run(&t, "Old", 24 * 8, 1);
    eq!(home(&t, t.project), [{"attention": 0, "running": 0, "problems": 0, "charts": 0, "on_hosts": 0}, []]);
    t.exec("UPDATE perftracker_jobmodel SET \"end\" = \"begin\", deleted = true");
    // Only the latest run of a job counts
    run(&t, "My job", 5, 1);
    run(&t, "Other job", 4, 0);
    let failed = run(&t, "Other job", 3, 2);
    run(&t, "My job", 2, 0);
    eq!(home(&t, t.project), [{"attention": 1, "running": 0, "problems": 0, "charts": 1, "on_hosts": 4}, [[true, "Job", format!("#{failed} Other job")]]]);
    let (_, other) = t.add_project("Other project");
    eq!((&home(&t, other).0["attention"], &home(&t, 0).0["attention"]), [0, 1]);
}

/// The same suite with other limits is another test. A good run with small ones does not hide the errors with large ones
#[test]
fn home_page_and_profiles() {
    let t = T::new();
    for (profile, errors) in [("large", 1), ("small", 1), ("small", 0)] {
        let id = run(&t, "My job", 2, errors);
        t.exec(&format!("UPDATE perftracker_jobmodel SET env_profile = '{{\"name\": \"{profile}\"}}' WHERE id = {id}"));
    }
    eq!(home(&t, t.project).0["attention"], 1);
}

#[test]
fn home_page_and_live_jobs() {
    let t = T::new();
    for (status, seconds, running, problems) in
        [("RUNNING", 0, 1, 0), ("RUNNING", 60, 0, 1), ("ABORTED", 0, 0, 1), ("CANCELLED", 0, 0, 0), ("COMPLETED", 0, 0, 0)]
    {
        t.exec("DELETE FROM perftracker_jobmodel");
        t.post(&format!("/job/{}/heartbeat", uuid()), json!({"session": uuid(), "title": "Live job", "status": status})).ok();
        t.exec(&format!("UPDATE perftracker_jobmodel SET heartbeat = {}", quote(&time(-seconds))));
        let (tiles, _) = home(&t, t.project);
        same(pick(&tiles, "running attention"), json!([running, problems]), status);
    }
}

/// Nobody else can change the scripts of the pages
#[test]
fn everything_on_the_pages_is_from_this_server() {
    let t = T::new();
    t.job(json!({"regression_tag": "r"}));
    let regression = t.last("regressionmodel");
    for path in ["~/home/", "~/regression/", &format!("~/regression/{regression}"), "~/job/", "!/admin/login/", "!/nothing/"] {
        let page = t.get(path).text();
        let links = find1(r#"<(?:script|link|img)[^>]* (?:src|href)="([^"]*)""#, &page);
        assert!(!links.is_empty(), "{path}");
        for link in links {
            assert!(link.starts_with('/') && !link.starts_with("//"), "{path}: {link}");
            t.get(&format!("!{link}")).ok();
        }
    }
}

#[test]
fn home_page_and_locks() {
    let t = T::new();
    let host = t.add_host("s1", json!({}));
    let lock = t.add_lock(&[host], json!({"title": "Mine", "planned_dur_hrs": 2, "begin": time(-3600)}));
    t.apply_lock(lock);
    eq!(home(&t, t.project).1, []);
    t.exec(&format!("UPDATE perftracker_hwfarmnodelockmodel SET \"begin\" = {}", quote(&time(-6 * 3600))));
    eq!(home(&t, t.project).1, [[false, "Host lock", "Mine"]]);
}

/// A chart out of its zone waits until somebody decides about it. An open decision is for the next runs too
#[test]
fn home_page_and_decisions() {
    let t = T::new();
    t.login();
    let run = |hours: i64, last: i32| {
        let at = |hours: i64| time(-3600 * hours).replace(' ', "T");
        let test = |n: usize, score: i32| json!({"tag": "read", "group": "disk", "category": format!("{n} rows"), "scores": [score], "less_better": true, "expected": {"growth": "flat"}});
        let tests: Vec<_> = [100, 100, 100, last].iter().enumerate().map(|(n, score)| test(n + 1, *score)).collect();
        t.job(json!({"begin": at(hours + 1), "end": at(hours), "tests": tests, "env_nodes": [{"name": "s1", "uuid": uuid()}]}))
    };
    run(9, 100);
    eq!(home(&t, t.project), [{"attention": 0, "running": 0, "problems": 0, "charts": 0, "on_hosts": 1}, []]);
    let job = run(8, 900);
    let (numbers, list) = home(&t, t.project);
    eq!(pick(&numbers, "charts on_hosts"), [1, 2]);
    assert!(list.as_array().unwrap().iter().any(|a| a[1] == "Results"), "{list}");
    let problem = t
        .post("/problem/", json!({"title": "slow", "kind": "problem", "tests": [{"job": job, "group": "disk", "tag": "read"}]}))
        .ok()
        .json();
    eq!(pick(&home(&t, t.project).0, "charts problems"), [0, 1]);
    run(7, 900);
    eq!(home(&t, t.project).0["charts"], 0);
    // The problem is fixed, but the result is still bad
    t.patch(&format!("/problem/{}", problem["id"]), json!({"status": "closed"})).ok();
    eq!(pick(&home(&t, t.project).0, "charts problems"), [1, 0]);
}

#[test]
fn texts_are_not_scripts() {
    let t = T::new();
    for day in [1, 2] {
        t.job(json!({"regression_tag": "r", "product_ver": SCRIPT, "job_title": SCRIPT, "end": format!("2024-05-0{day}T10:00:00+00:00"),
                     "tests": [{"tag": SCRIPT, "group": SCRIPT, "metrics": SCRIPT, "scores": [1]}]}));
    }
    let host = t.add_host(SCRIPT, json!({"purpose": SCRIPT}));
    t.add_lock(&[host], json!({"title": SCRIPT}));
    let (job, regression) = (t.last("jobmodel"), t.last("regressionmodel"));
    for page in [
        "home/",
        "job/",
        "comparison/",
        "regression/",
        "problem/",
        "hw_farm/",
        &format!("job/{job}"),
        &format!("regression/{regression}"),
        &format!("hw_farm/{host}"),
    ] {
        t.get(&format!("~/{page}")).ok().hasnt("<script>alert(1)");
    }
    let boot = find1(r#"<script id="boot" type="application/json">(.*?)</script>"#, &t.get(&format!("~/job/{job}")).ok().text());
    eq!(serde_json::from_str::<Value>(&boot[0]).unwrap(),
        {"page": "job", "project": t.project, "api": t.api, "user": false, "id": job, "title": SCRIPT, "deleted": false,
         "charts": {"user": {}, "job": {}, "all": {}}, "booking": true});
    // And the messages
    let file = Body::File(
        vec![("job_title".into(), String::new())],
        Some(("job_file", "job.json".into(), json!({"uuid": SCRIPT}).to_string().into())),
    );
    let page = t.post("~/job/", file).is(302);
    t.get(&format!("!{}", page.header("location"))).ok().has("is not valid").hasnt(SCRIPT);
}

#[test]
fn upload_form() {
    let t = T::new();
    let send = |file: Option<(&'static str, String, Vec<u8>)>| {
        let page = t.post("~/job/", Body::File(vec![("job_title".into(), "From a file".into())], file)).is(302);
        let page = t.get(&format!("!{}", page.header("location"))).ok().text();
        find1(r#"<div class="flash" data-level="(\w+)""#, &page)
    };
    for file in [None, Some(("job_file", "a.txt".into(), b"{}".to_vec())), Some(("job_file", "a.json".into(), b"\xff".to_vec()))] {
        eq!(send(file), ["error"]);
    }
    let job = json!({"uuid": uuid(), "project_name": "Test project", "title": "x", "tests": [], "begin": "2024-04-30T10:00:00+00:00", "end": "2024-04-30T11:00:00+00:00"});
    assert!(!send(Some(("job_file", "a.json".into(), job.to_string().into()))).contains(&"error".to_owned()));
    eq!(each(&t.rows("/job/"), "title"), ["From a file"]);
}

#[test]
fn static_files_and_health() {
    let t = T::new();
    t.get("!/static/js/pt_new.js").ok().has("function");
    for path in ["/static/%2e%2e/models/job.py", "/static/..%2fsettings.py", "/static/js", "/static/nope.js"] {
        t.get(&format!("!{path}")).is(404);
    }
    // The event broker is ready some moments after the API
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while t.get("!/readyz").status == 503 && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    t.get("!/readyz").ok();
    t.get("!/openapi.json").ok().has("/api/{api_ver}/{project_id}/job/");
}

#[test]
fn allowed_hosts() {
    let t = T::new(); // ALLOWED_HOSTS=testserver, .example.com, 127.0.0.1
    let mut web = t.browser();
    for (host, status) in [
        ("testserver", 200),
        ("testserver:8000", 200),
        ("EXAMPLE.com", 200),
        ("a.b.example.com", 200),
        ("evil.com", 400),
        ("example.com.evil.com", 400),
        ("testserver.", 200),
        ("a b", 400),
        ("127.0.0.1", 200),
    ] {
        web.headers = vec![("Host", host.into())];
        for path in ["/api/v1.0/auth", "/metrics", "/static/js/pt_new.js", "/admin/login/"] {
            let r = web.get(&format!("!{path}"));
            assert_eq!(r.status, status, "{host} {path}");
        }
    }
    web.headers = vec![("Host", "evil.com".into())];
    web.get("!/nope").is(400).has("Bad Request (400)");
    t.wait_log("You may need to add 'evil.com' to ALLOWED_HOSTS");
}

/// {name and labels: value}
fn metrics(t: &T) -> std::collections::BTreeMap<String, f64> {
    let page = t.get("!/metrics").ok().text();
    page.lines()
        .filter(|l| l.starts_with("django_http_"))
        .filter_map(|l| l.rsplit_once(' '))
        .map(|(k, v)| (k.to_owned(), v.parse().unwrap()))
        .collect()
}

/// The dashboards of Grafana use these names, they are the ones of django-prometheus
#[test]
fn request_metrics() {
    let t = T::new();
    let job = t.job(json!({}));
    let before = metrics(&t);
    let path = format!("{}/job/{job}", t.api);
    t.get(&format!("!{path}")).ok();
    t.get("/job/999999").is(404);
    t.get("!/nope").is(404);
    t.get("~/job/").ok();
    t.patch(&format!("/job/{job}"), json!({"title": "x"})).is(401);
    let mut ajax = t.browser();
    ajax.headers.push(("X-Requested-With", "XMLHttpRequest".into()));
    ajax.get("/job/status/").ok();
    let after = metrics(&t);
    let grown = |name: &str, labels: &[&str]| -> f64 {
        let is_it = |k: &str| {
            k.strip_prefix(name).is_some_and(|rest| rest.is_empty() || rest.starts_with('{')) && labels.iter().all(|l| k.contains(l))
        };
        after.iter().filter(|(k, _)| is_it(k)).map(|(k, v)| v - before.get(k).unwrap_or(&0.0)).sum()
    };
    let views: Vec<_> = after.keys().filter(|k| k.starts_with("django_http_responses_total_by_status_view_method_total")).collect();
    // The last request for the metrics is counted before its answer is
    eq!(grown("django_http_requests_before_middlewares_total", &[]), 7);
    eq!(grown("django_http_requests_total_by_method_total", &[r#"method="GET""#]), 6);
    eq!(grown("django_http_requests_total_by_method_total", &[r#"method="PATCH""#]), 1);
    eq!(grown("django_http_responses_total_by_status_total", &[r#"status="404""#]), 2);
    eq!(grown("django_http_responses_total_by_status_total", &[r#"status="401""#]), 1);
    eq!(grown("django_http_ajax_requests_total", &[]), 1);
    assert!(
        grown("django_http_responses_total_by_status_view_method_total", &[r#"status="404""#, r#"view="<unnamed view>""#]) >= 1.0,
        "{views:?}"
    );
    let kinds = find(r"# TYPE (django_http_\w+) (counter|histogram)\n", &t.get("!/metrics").ok().text());
    let names: Vec<_> = kinds.iter().map(|k| k[0].as_str()).collect();
    for name in [
        "requests_before_middlewares_total",
        "responses_before_middlewares_total",
        "requests_latency_including_middlewares_seconds",
        "requests_unknown_latency_total",
        "requests_latency_seconds_by_view_method",
        "requests_total_by_method_total",
        "requests_total_by_transport_total",
        "ajax_requests_total",
        "requests_total_by_view_transport_method_total",
        "requests_body_total_bytes",
        "responses_total_by_status_total",
        "responses_total_by_status_view_method_total",
        "responses_body_total_bytes",
        "responses_total_by_charset_total",
        "responses_streaming_total",
    ] {
        assert!(names.contains(&format!("django_http_{name}").as_str()), "{name}: {names:?}");
    }
    assert!(names.len() >= 16, "{names:?}");
}
