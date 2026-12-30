//! /results/, /history/ and the files of Excel
use std::collections::BTreeMap;
use std::io::Read;

use crate::common::*;

/// Two tags with other numbers of workers, two categories each
fn run(t: &T, score: i32, fields: Value) -> i64 {
    let tests: Value = [1, 8].iter().flat_map(|n| [0, 1000].map(|x| json!({"tag": format!("write, {n} workers"), "group": "disk", "category": format!("{x} events"),
                                                                          "scores": [score * n], "errors": fields.get("errors").cloned().unwrap_or(json!(0))}))).collect();
    let title = fields.get("title").cloned().unwrap_or(json!("My job"));
    t.job(json!({"job_title": title, "tests": tests}))
}

#[test]
fn results() {
    let t = T::new();
    let jobs = [run(&t, 10, json!({})), run(&t, 20, json!({"errors": 2}))];
    let results = t.json(&format!("/results/?jobs={},{}", jobs[0], jobs[1]));
    eq!(each(&results["jobs"], "id"), jobs);
    let group = only(&results["groups"]);
    eq!(group["x"], ["0 events", "1000 events"]);
    eq!(each(&group["flavours"], "tag"), ["write, 1 workers", "write, 8 workers"]);
    let cells = &group["flavours"][1]["cells"];
    eq!([&cells[0][0][1], &cells[1][0][1], &cells[1][0][3]], [80, 160, 2]);
    for query in ["", "?jobs=", "?jobs=999"] {
        eq!(t.json(&format!("/results/{query}")), {"jobs": [], "groups": [], "profiles": null});
    }
    for query in ["", "?tests=", "?tests=999"] {
        eq!(t.json(&format!("/history/{query}")), {"jobs": [], "tags": {}});
    }
    t.get("/results/?jobs=x").is(400);
    t.get("/history/?tests=x").is(400);
    // The jobs of other projects too
    let (other, _) = t.add_project("Other project");
    eq!(each(&t.json(&format!("{other}/results/?jobs={}", jobs[0]))["jobs"], "id"), [jobs[0]]);
    eq!(each(&t.json(&format!("{other}/job/status/?ids={}", jobs[0]))["jobs"], "id"), [jobs[0]]);
}

/// A suite says how a chart should change, and the server finds the points that are out of this zone
#[test]
fn expected_growth() {
    let t = T::new();
    let job = |scores: &[f64], fields: Value| {
        let tests: Vec<_> = scores
            .iter()
            .enumerate()
            .map(|(n, s)| merge(json!({"tag": "read", "category": format!("{n}000 rows"), "scores": [s]}), fields.clone()))
            .collect();
        t.job(json!({"tests": tests}))
    };
    let expected = |id: i64| only(&t.json(&format!("/results/?jobs={id}"))["groups"])["flavours"][0]["expected"].clone();
    let flat = job(&[100.0, 100.0, 150.0, 100.0], json!({"less_better": true, "expected": {"growth": "flat"}}));
    let found = expected(flat)[0].clone();
    eq!(pick(&found, "growth threshold out tolerance tolerated"), ["flat", 20, [], 5, [2]]);
    eq!([&found["low"], &found["high"]], [[80, 80, 80, 80], [120, 120, 120, 120]]);
    // A point that is better than expected is fine, unless the suite is strict
    for (less_better, strict, out) in
        [(false, false, json!([1])), (true, false, json!([2])), (false, true, json!([1, 2])), (true, true, json!([1, 2]))]
    {
        let sent = json!({"less_better": less_better, "expected": {"growth": "flat", "strict": strict, "tolerance": 0}});
        let found = expected(job(&[100.0, 50.0, 150.0, 100.0], sent))[0].clone();
        eq!(pick(&found, "strict out"), [strict, out]);
    }
    let limit = expected(job(&[1.0, 5.0], json!({"expected": {"growth": "below-4", "threshold": 10, "tolerance": 0}})))[0].clone();
    eq!(pick(&limit, "threshold low high out"), [10, [null, null], [4.4, 4.4], [1]]);
    // The last point is a problem: the line has not come back. Unless it is only just out
    let last = expected(job(&[1.0, 5.0], json!({"expected": {"growth": "below-4"}})))[0].clone();
    eq!(pick(&last, "out tolerated"), [[1], []]);
    let near = expected(job(&[1.0, 121.0], json!({"expected": {"growth": "below-100", "threshold": 20}})))[0].clone();
    eq!(pick(&near, "out tolerated"), [[], [1]]);
    // One bad result with a good one after it is a glitch, however far it is. The suite says how many longer ones are fine
    let mut long = [100.0; 25];
    long[3] = 1.0;
    eq!(pick(&expected(job(&long, json!({"expected": {"growth": "flat"}})))[0], "out tolerated"), [[], [3]]);
    (long[3], long[4]) = (50.0, 50.0);
    for (tolerance, out, tolerated) in
        [(Value::Null, json!([3, 4]), json!([])), (json!(8), json!([3, 4]), json!([])), (json!(8.5), json!([]), json!([3, 4]))]
    {
        let found = expected(job(&long, json!({"expected": {"growth": "flat", "tolerance": tolerance}})))[0].clone();
        eq!(pick(&found, "out tolerated"), [out, tolerated]);
    }
    // The shape is fine, but the suite says that it is too slow
    let slow = job(&[100.0, 100.0], json!({"less_better": true, "expected": {"growth": "flat", "limit": 50}}));
    eq!(pick(&expected(slow)[0], "out high limit limit_side"), [[0, 1], [50, 50], 50, "at most"]);
    let none = job(&[1.0, 5.0], json!({"less_better": true}));
    eq!(expected(none), [null]);
    // The suite expects nothing, but the last result is far from all the other ones
    let jump = job(&[20.0, 10.0, 10.0, 11.0, 10.0, 10.0, 41.0], json!({"less_better": true}));
    eq!(pick(&expected(jump)[0], "growth out tolerated limit"), ["no-jump", [6], [], null]);
    // Each job of a comparison has its own expectation
    eq!(only(&t.json(&format!("/results/?jobs={flat},{none}"))["groups"])["flavours"][0]["expected"][1], null);
    // A failed test has an error, it is not out of the zone
    let failed = job(&[0.0, 0.0], json!({"status": "FAILED", "expected": {"growth": "above-5"}}));
    eq!(expected(failed)[0]["out"], []);

    // The JSON of a job has what the suite has sent, so that it can be uploaded again
    let id = job(&[7.0], json!({"expected": {"growth": "linear-stick", "threshold": 0}}));
    let sent = json!({"growth": "linear-stick", "threshold": 0});
    eq!(t.json(&format!("~/job/{id}?as_json=1"))["tests"][0]["expected"], sent);
    let strict = json!({"growth": "flat", "threshold": null, "strict": true, "tolerance": 7.5, "limit": 5.5});
    let id = job(&[7.0], json!({"expected": strict}));
    eq!(t.json(&format!("~/job/{id}?as_json=1"))["tests"][0]["expected"], strict);
    for wrong in [
        json!("flat"),
        json!({"growth": "round"}),
        json!({"growth": "flat", "threshold": -1}),
        json!({"growth": "flat", "threshold": "5"}),
        json!({"growth": "flat", "strict": "yes"}),
        json!({"growth": "flat", "tolerance": 101}),
        json!({"growth": "flat", "tolerance": "5"}),
        json!({"growth": "flat", "limit": "5"}),
    ] {
        t.upload(json!({"tests": [{"tag": "read", "scores": [1], "expected": wrong}]})).is(400);
    }
}

#[test]
fn style() {
    let t = T::new();
    let all = json!({
        "line": "dotted", "shading": false, "shading_color": "#1767ab", "shading_transparency": 0, "background": "#FFF4D6",
        "background_transparency": 100
    });
    // A client without it, an empty one, and a field of a newer client
    let styles = [all.clone(), json!({"line": "dashed"}), Value::Null, json!({}), json!({"glow": 1, "line": null, "shading": true})];
    let expected = [all, json!({"line": "dashed"}), Value::Null, Value::Null, json!({"shading": true})];
    let tests: Vec<Value> =
        styles.iter().enumerate().map(|(n, s)| json!({"tag": "t", "group": format!("g{n}"), "scores": [1], "style": s})).collect();
    let id = t.job(json!({"tests": tests}));
    let groups = t.json(&format!("/results/?jobs={id}"))["groups"].clone();
    let sent = t.json(&format!("~/job/{id}?as_json=1"))["tests"].clone();
    for (n, style) in expected.iter().enumerate() {
        eq!([&groups[n]["flavours"][0]["style"], &sent[n]["style"]], [style, style]);
    }
    // It becomes a part of a style on the page
    let bad = [
        json!("dashed"),
        json!({"line": "spanned"}),
        json!({"shading": 1}),
        json!({"shading_color": "red"}),
        json!({"background": "#1767ab;x"}),
        json!({"background": "#1767ab\n"}),
        json!({"background_transparency": 101}),
        json!({"shading_transparency": 1.5}),
        json!({"shading_transparency": "5%"}),
    ];
    for style in bad {
        t.upload(json!({"tests": [{"tag": "t", "scores": [1], "style": style}]})).is(400);
    }
}

#[test]
fn speedup() {
    let t = T::new();
    let test = |workers: i32, rows: i32, score: f64, speedup: Value| json!({"tag": format!("Read, {workers} workers"), "group": "db", "category": format!("{rows} rows"), "scores": [score], "speedup": speedup});
    let all = json!({"8": 4, "64": 12.5});
    let tests = json!([
        test(1, 10, 100.0, all.clone()),
        test(8, 10, 400.0, all.clone()),
        test(64, 10, 950.0, all.clone()),
        test(1, 20, 100.0, all.clone()),
        test(8, 20, 390.0, all.clone()),
        test(64, 20, 1250.0, all.clone()),
        test(128, 10, 1.0, all.clone()),
    ]);
    let id = t.job(json!({"tests": tests}));
    let flavours = t.json(&format!("/results/?jobs={id}"))["groups"][0]["flavours"].clone();
    let found: Vec<_> = flavours.as_array().unwrap().iter().map(|f| f["speedup"].clone()).collect();
    eq!(found, [json!([null]), json!([{"times": 4.0, "out": [1]}]), json!([{"times": 12.5, "out": []}]), json!([null])]);
    eq!(t.json(&format!("~/job/{id}?as_json=1"))["tests"][0]["speedup"], all);
    // Nothing to compare with
    let id = t.job(json!({"tests": [test(8, 10, 1.0, all.clone()), test(64, 10, 1.0, Value::Null)]}));
    eq!(t.json(&format!("/results/?jobs={id}"))["groups"][0]["flavours"][0]["speedup"], [null]);
    for bad in [
        json!(4),
        json!([4]),
        json!({"1": 4}),
        json!({"08": 4}),
        json!({"many": 4}),
        json!({"8": 0}),
        json!({"8": "4"}),
        json!({"8": true}),
    ] {
        t.upload(json!({"tests": [test(8, 10, 1.0, bad)]})).is(400);
    }
}

#[test]
fn expectations() {
    let t = T::new();
    let e = |guard: bool, verdict: &str, value: Value| json!({"what": if guard { "CPU: client" } else { "Disk reads" }, "op": "<", "bound": 70, "unit": "%", "because": "", "guard": guard, "value": value, "verdict": verdict});
    let test = |tag: &str, rows: i32, score: f64, list: Value| json!({"tag": tag, "group": "db", "category": format!("{rows} rows"), "scores": [score], "expected": {"growth": "flat"}, "expectations": list});
    let proved = json!([e(false, "proved", json!(5)), e(true, "proved", json!(40))]);
    let tests = json!([
        test("Read", 10, 100.0, proved.clone()),
        test("Read", 20, 100.0, json!([e(false, "disproved", json!(90.5)), e(true, "not_measured", Value::Null)])),
        // The client was at its limit, so the result is not valid. The line came back, so it is not out of the zone
        test("Read", 30, 10.0, json!([e(false, "proved", json!(5)), e(true, "disproved", json!(93))])),
        test("Read", 40, 100.0, Value::Null),
        {"tag": "Write", "group": "db", "category": "10 rows", "scores": [1]},
    ]);
    let id = t.job(json!({"tests": tests}));
    let results = t.json(&format!("/results/?jobs={id}"));
    let read = &results["groups"][0]["flavours"][0];
    eq!(read["expectations"], [{"proved": 1, "disproved": 1, "not_measured": 1, "not_valid": 1}]);
    eq!(read["expected"][0]["out"], json!([]));
    let cells = read["cells"][0].as_array().unwrap();
    eq!(cells[0][6], {"proved": 1, "disproved": 0, "not_measured": 0, "not_valid": 0});
    eq!(cells[0][7], json!([]));
    eq!(cells[2][6], {"proved": 0, "disproved": 0, "not_measured": 0, "not_valid": 1});
    eq!(cells[2][7], ["CPU: client 93 %, expected < 70 %"]);
    eq!(cells[3][6], Value::Null);
    eq!(results["groups"][1]["flavours"][0]["expectations"], [{"proved": 0, "disproved": 0, "not_measured": 0, "not_valid": 0}]);
    // 'Write' expects nothing
    eq!(results["jobs"][0]["expectations"], {"proved": 1, "disproved": 1, "not_measured": 1, "not_valid": 1, "no_expectation": 1});
    let job = t.json(&format!("~/job/{id}?as_json=1"));
    eq!(job["tests"][0]["expectations"], proved);
    eq!(job["tests"][3]["expectations"], Value::Null);
    // Without the guard, the same point is out of the zone
    let id = t.job(
        json!({"tests": [test("Read", 10, 100.0, Value::Null), test("Read", 20, 100.0, Value::Null), test("Read", 30, 10.0, Value::Null)]}),
    );
    let results = t.json(&format!("/results/?jobs={id}"));
    eq!(results["groups"][0]["flavours"][0]["expected"][0]["out"], [2]);
    eq!(results["jobs"][0]["expectations"], {"proved": 0, "disproved": 0, "not_measured": 0, "not_valid": 0, "no_expectation": 0});
    for bad in [
        json!({}),
        json!(["CPU"]),
        json!([{"op": "<", "bound": 1}]),
        json!([{"what": "a", "op": "!=", "bound": 1}]),
        json!([{"what": "a", "op": "<", "bound": "1"}]),
        json!([{"what": "a", "op": "<", "bound": 1, "verdict": "ok"}]),
        json!([{"what": "a", "op": "<", "bound": 1, "verdict": "proved"}]),
        json!(vec![json!({"what": "a", "op": "<", "bound": 1}); 51]),
    ] {
        t.upload(json!({"tests": [test("Read", 10, 1.0, bad)]})).is(400);
    }
}

#[test]
fn chart_settings() {
    let t = T::new();
    let tests = || json!({"tests": [{"tag": "t", "scores": [1]}]});
    let (job, other) = (t.job(tests()), t.job(tests()));
    let path = "/chart_settings/";
    let save = |scope: &str, settings: Value| t.patch(path, json!({"scope": scope, "job": job, "settings": settings}));
    save("user", json!({"columns": 3})).is(401);
    t.login();
    let card = json!({"height": 200, "show_change": false, "show_range": false, "show_expected": true, "show_buttons": true});
    eq!(save("user", card.clone()).ok().json()["user"], card);
    save("user", json!({"height": null, "show_change": null, "show_range": null, "show_expected": null, "show_buttons": null})).ok();
    save("user", json!({"columns": 3, "higher_line": "dashed"})).ok();
    save("job", json!({"columns": 4, "workers": true})).ok();
    let saved = save("all", json!({"lower_shading": "show", "lower_transparency": 0})).ok().json();
    let user = json!({"columns": 3, "higher_line": "dashed"});
    let all = json!({"lower_shading": "show", "lower_transparency": 0});
    eq!(saved, {"user": user, "job": {"columns": 4, "workers": true}, "all": all});
    eq!(t.json(&format!("{path}?job={job}")), saved);
    eq!(t.json(&format!("{path}?job={other}"))["job"], {});
    eq!(t.json(path)["job"], {});
    // The page has them at once, and it is safe
    let page = t.get(&format!("~/job/{job}")).ok().text();
    assert!(page.contains(r#""higher_line": "dashed""#) || page.contains(r#""higher_line":"dashed""#), "{page}");
    // Only the given ones change, null removes
    eq!(save("user", json!({"columns": null, "expected": false})).ok().json()["user"], {"higher_line": "dashed", "expected": false});
    eq!(save("user", json!({"higher_line": null, "expected": null})).ok().json()["user"], {});
    eq!(t.count("chartsettingsmodel"), 2);
    // Another user has only the common ones
    t.add_user("second", json!({}));
    t.sign_in("second", PASSWORD).ok();
    save("user", json!({"columns": 1})).ok();
    t.sign_in("admin", PASSWORD).ok();
    eq!(t.json(path)["user"], {});

    let bad = [
        json!({"columns": 7}),
        json!({"columns": true}),
        json!({"height": 39}),
        json!({"height": "64px"}),
        json!({"show_range": "yes"}),
        json!({"higher_line": "spanned"}),
        json!({"lower_shading": true}),
        json!({"higher_transparency": -1}),
        json!({"workers": "yes"}),
        json!({"color": "red"}),
        json!([]),
    ];
    for settings in bad {
        save("all", settings).is(400);
    }
    t.patch(path, json!({"scope": "project", "settings": {}})).is(400);
    t.patch(path, json!({"scope": "job", "settings": {}})).is(400);
    t.patch(path, json!({"scope": "job", "job": 99999, "settings": {}})).is(404);
    t.post(path, json!({})).is(405);
    eq!(t.json(path)["all"], all);
}

/// The X axis is the number of clients, and each size of the data is a line of the same chart
#[test]
fn lines_by_the_size_of_the_data() {
    let t = T::new();
    let mut tests: Vec<_> = [100_000, 1000].iter().flat_map(|size| [8, 1].map(|clients| json!({
        "tag": format!("Search, {size} events in DB"), "group": "Search by clients", "category": format!("{clients} clients"), "scores": [size + clients]}))).collect();
    tests.push(json!({"tag": "Search, 2 workers", "group": "Search by clients", "category": "1000 events in DB", "scores": [1]}));
    let id = t.job(json!({"tests": tests}));
    let groups = t.json(&format!("/results/?jobs={id}"))["groups"].clone();
    let by_size = &groups[0];
    eq!(pick(by_size, "title unit x numbers x_unit"), ["Search", "events in DB", ["1 clients", "8 clients"], [1, 8], "clients"]);
    eq!(each(&by_size["flavours"], "name"), ["1000 events in DB", "100000 events in DB"]);
    let score = |line: usize, x: usize| &by_size["flavours"][line]["cells"][0][x][1];
    eq!([score(0, 0), score(0, 1), score(1, 0), score(1, 1)], [1001, 1008, 100_001, 100_008]);
    // The number of workers wins, and the size stays the X axis
    eq!(pick(&groups[1], "unit x"), ["worker", ["1000 events in DB"]]);
}

#[test]
fn history() {
    let t = T::new();
    let jobs = [10, 20, 30].map(|score| run(&t, score, json!({})));
    let test =
        |job: i64| t.one(&format!("SELECT max(id) FROM perftracker_testmodel WHERE job_id = {job} AND category IN ('0 events', '')"));
    let history = t.json(&format!("/history/?tests={}", test(jobs[0])));
    eq!(each(&history["jobs"], "id"), jobs);
    eq!(history["tags"]["write, 8 workers"]["0 events"], [80, 160, 240]);
    // The failed results are not there
    let read = |fields: Value| t.job(json!({"job_title": "Read", "tests": [merge(json!({"tag": "read", "group": "disk"}), fields)]}));
    let first = read(json!({"scores": [100]}));
    read(json!({"scores": [5], "status": "FAILED"}));
    eq!(t.json(&format!("/history/?tests={}", test(first)))["tags"]["read"][""], [100, null]);
    // And the ones of another project
    let (_, other) = t.add_project("Other project");
    t.exec(&format!("UPDATE perftracker_jobmodel SET project_id = {other} WHERE id = {}", jobs[2]));
    eq!(t.json(&format!("/history/?tests={}", test(jobs[0])))["tags"]["write, 8 workers"]["0 events"], [80, 160]);
}

#[test]
fn links_to_grafana() {
    let t = T::new();
    let jobs = ["r1", "r2", ""].map(|run| {
        // The name of perftrackerlib 0.8.0 for the first job, and the older one for the second
        let name = if run == "r1" { "Grafana: this chart by data size" } else { "Grafana chart" };
        let link = |page: &str| {
            if run.is_empty() { json!({}) } else { json!({page: format!("http://grafana/d/perf-chart?var-run={run}&var-chart=a%2Fb+c")}) }
        };
        t.job(json!({"tests": [{"tag": "read", "group": "disk", "scores": [1], "links": link(name)}], "links": link("Grafana")}))
    });
    let id = t.post("/comparison/", json!({"title": "c", "jobs": jobs[..2]})).ok().json()["id"].clone();
    let links = |query: &str| -> Vec<BTreeMap<String, String>> {
        let urls = t.json(&format!("/results/?jobs={query}"))["groups"][0]["flavours"][0]["grafana"].clone();
        urls.as_array()
            .unwrap()
            .iter()
            .map(|url| {
                let query = url.as_str().unwrap_or("").split_once('?').map_or("", |(_, q)| q);
                let decode = |s: &str| s.replace('+', " ").replace("%2F", "/").replace("%7C", "|").replace("%20", " ");
                query.split('&').filter_map(|p| p.split_once('=')).map(|(k, v)| (decode(k), decode(v))).collect()
            })
            .collect()
    };
    let saved = |run: &str| json!({"var-chart": "a/b c", "var-comparison": format!("comparison-{id}|r1|r2"), "var-run": run});
    eq!(links(&format!("{},{}&comparison={id}", jobs[0], jobs[1])), [saved("r1"), saved("r2")]);
    // The filter of Grafana does not have the jobs that are not saved yet
    let all = format!("{},{},{}", jobs[0], jobs[1], jobs[2]);
    let plain = json!([{"var-chart": "a/b c", "var-run": "r1"}, {"var-chart": "a/b c", "var-run": "r2"}, {}]);
    eq!(links(&format!("{all}&comparison={id}")), plain);
    eq!(links(&all), plain);
    // A comparison of a job with a run and a job without it
    let id = t.post("/comparison/", json!({"title": "c", "jobs": [jobs[2], jobs[1]]})).ok().json()["id"].clone();
    eq!(links(&format!("{},{}&comparison={id}", jobs[2], jobs[1]))[1]["var-comparison"], format!("comparison-{id}|r2"));
    let unsafe_link = t.job(json!({"tests": [{"tag": "read", "group": "disk", "scores": [1], "links": {"Grafana chart": "javascript://grafana/d/x?var-run=r"}}]}));
    eq!(links(&unsafe_link.to_string()), [{}]);
}

/// The rows of a sheet: {the letter of a column: value}
fn sheet(t: &T, path: &str, name: &str) -> Vec<BTreeMap<String, String>> {
    let page = t.get(path).ok();
    assert!(page.header("content-disposition").contains(".xlsx"));
    let mut book = zip::ZipArchive::new(std::io::Cursor::new(page.bytes().to_vec())).unwrap();
    let mut read = |name: &str| {
        let mut text = String::new();
        book.by_name(name).unwrap().read_to_string(&mut text).unwrap();
        text
    };
    let texts: Vec<_> =
        find1("<si>(.*?)</si>", &read("xl/sharedStrings.xml")).iter().map(|s| find1("<t[^>]*>([^<]*)</t>", s).concat()).collect();
    let number = find1(r#"<sheet name="([^"]*)""#, &read("xl/workbook.xml")).iter().position(|n| n == name).expect("a sheet") + 1;
    find1("<row [^>]*>(.*?)</row>", &read(&format!("xl/worksheets/sheet{number}.xml")))
        .iter()
        .map(|row| {
            find(r#"<c r="([A-Z]+)\d+"([^>]*)>(?:<f>[^<]*</f>)?<v>([^<]*)</v></c>"#, row)
                .into_iter()
                .map(|cell| {
                    let value =
                        if cell[1].contains("t=\"s\"") { texts[cell[2].parse::<usize>().unwrap()].clone() } else { cell[2].clone() };
                    (cell[0].clone(), value)
                })
                .collect()
        })
        .collect()
}

fn numbers(row: &BTreeMap<String, String>, columns: &[&str]) -> Vec<f64> {
    columns.iter().map(|c| row[*c].parse().unwrap()).collect()
}

#[test]
fn excel() {
    let t = T::new();
    let jobs = [run(&t, 10, json!({})), run(&t, 20, json!({"title": "=1+1", "errors": 2})), run(&t, 5, json!({}))];
    let path = format!("~/job/{}?as_xlsx=1", jobs[1]);
    let rows = sheet(&t, &path, "Tests");
    eq!(rows.len(), 5);
    eq!([&rows[1]["B"], &rows[1]["C"], &rows[1]["D"], &rows[1]["L"]], ["disk", "write, 1 workers", "0 events", "2"]);
    eq!(numbers(&rows[1], &["E"]), [20]);
    assert!(sheet(&t, &path, "Job").iter().any(|r| r["A"] == "Title" && r.get("B").is_some_and(|b| b == "=1+1")));
    let rows = sheet(&t, &format!("{path}&baseline={}", jobs[0]), "Results");
    eq!(numbers(&rows[1], &["G", "H", "I"]), [10, 20, 1]);

    let id = t.post("/comparison/", json!({"title": "c", "jobs": jobs[..2]})).ok().json()["id"].clone();
    let path = format!("~/comparison/{id}?as_xlsx=1");
    let rows = sheet(&t, &path, "Results");
    eq!((numbers(&rows[1], &["G", "H"]), &rows[1]["I"]), [[10, 20], "B"]);
    // What the user sees, not saved yet
    let rows = sheet(&t, &format!("{path}&jobs={},{}&baseline={}", jobs[0], jobs[2], jobs[0]), "Results");
    eq!(numbers(&rows[1], &["G", "H", "I"]), [10, 5, -0.5]);
    eq!(sheet(&t, &path, "Jobs").len(), 3);
    t.get(&format!("{path}&jobs=x")).is(400);

    t.job(json!({"regression_tag": "main"}));
    eq!(sheet(&t, &format!("~/regression/{}?as_xlsx=1", t.last("regressionmodel")), "Results").len(), 2);
}
