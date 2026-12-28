//! The pages. Most of them load their data from the API, see `static/js/pt_new.js`
use std::sync::Arc;
use std::time::Duration;

use http::{Method, header};
use toolkit_db::secure::DBRunner;

use crate::app::App;
use crate::db::Q;
use crate::entity::{comparison as cmp_entity, host as host_entity, job as job_entity, project, regression as regr_entity};
use crate::error::{Error, Res};
use crate::home::{ACTIVITY_DAYS, Home, RECENT_DAYS};
use crate::problem::{self as problems_db, KINDS};
use crate::py::{self, J};
use crate::routes::Args;
use crate::templates::{duration, full_date, script, short_day, since};
use crate::upload::{self, Form};
use crate::web::{Cx, ERROR, Resp, SUCCESS};
use crate::{charts, comparison as cmps, excel, home as homes, job as jobs_db, obj, project as projects, regression as regrs};

type Answer = Res<Resp>;

const API_VER: &str = "1.0";
const PT_VERSION: &str = env!("CARGO_PKG_VERSION");
const HOME: &str = "Home";
const JOBS: &str = "Jobs";
const COMPARISONS: &str = "Comparisons";
const REGRESSIONS: &str = "Regressions";
const PROBLEMS: &str = "Problems";
const HOSTS: &str = "Test Infrastructure";

async fn get_project<R: DBRunner>(q: Q<'_, R>, id: i64) -> Res<Option<J>> {
    if id == 0 {
        return Ok(Some(obj! {"id" => 0, "name" => "All projects"}));
    }
    Ok(q.get::<project::Entity>(id).await?.as_ref().map(projects::json))
}

/// The menu and the messages, which all pages have, and `params`
async fn render<R: DBRunner>(cx: &Cx, q: Q<'_, R>, project: i64, name: &str, template: &str, params: J) -> Answer {
    if cx.req.method == Method::POST {
        return Err(Error::Http404);
    }
    let parts: Vec<&str> = cx.req.path.split('/').collect();
    let verb = if parts.len() > 3 { parts[2] } else { "home" };
    let screens = [
        (HOME, "home"),
        (JOBS, "job"),
        (COMPARISONS, "comparison"),
        (REGRESSIONS, "regression"),
        (PROBLEMS, "problem"),
        (HOSTS, "hw_farm"),
    ];
    let screens = screens.map(|(name, path)| J::List(vec![name.into(), format!("/{project}/{path}/").into()]));
    let messages = cx.take_flashes().into_iter().map(|m| {
        let (level, css) = if m.level == ERROR {
            ("error", "danger")
        } else if m.level == SUCCESS {
            ("success", "success")
        } else {
            ("info", "info")
        };
        obj! {"level" => level, "css" => css, "text" => m.text}
    });
    let J::Dict(mut all) = params else { return Err(Error::Http404) };
    all.set("messages", J::List(messages.collect()));
    all.set("projects", J::List(projects::visible(q).await?.iter().map(projects::json).collect()));
    all.set("verb", verb);
    all.set("page_name", name);
    all.set("pt_version", PT_VERSION);
    all.set("project", get_project(q, project).await?);
    all.set("api_ver", API_VER);
    all.set("user", cx.user.as_ref().map(|u| &u.name));
    all.set("screens", J::List(screens.to_vec()));
    Ok(Resp::text(200, cx.app.templates.render(template, &J::Dict(all))?).with(header::VARY, "Cookie"))
}

/// A page that loads its data itself. `obj` is (id, title, deleted)
async fn page(cx: &Cx, project: i64, kind: &str, name: &str, obj: Option<(i32, &str, bool)>) -> Answer {
    let conn = cx.conn()?;
    let q = cx.q(&conn);
    if get_project(q, project).await?.is_none() {
        return Err(Error::Http404);
    }
    let (id, title, deleted) = obj.unwrap_or_default();
    // In the page, so that the charts do not change after they are drawn
    let charts = match kind {
        "job" => charts::settings(q, cx.user.as_ref(), Some(id.into())).await?,
        "comparison" => charts::settings(q, cx.user.as_ref(), None).await?,
        _ => J::Null,
    };
    let boot = obj! {
        "page" => kind, "project" => project, "api" => format!("/api/v{API_VER}/{project}"), "user" => cx.user.is_some(), "id" => id,
        "title" => title, "deleted" => deleted, "charts" => charts,
    };
    render(cx, q, project, name, "page.html", obj! {"boot_json" => script(&boot), "boot" => boot}).await
}

pub fn not_found(app: &App) -> Resp {
    let html = app.templates.render("404.html", &obj! {"verb" => "home", "api_ver" => API_VER, "pt_version" => PT_VERSION});
    Resp::text(404, html.unwrap_or_else(|_| "Not found".into()))
}

fn percent(part: i64, all: i64) -> J {
    J::Int(if all == 0 { 0 } else { py::round_int(100.0 * part as f64 / all as f64) })
}

fn home_json(h: &Home) -> J {
    let running = h.running.iter().map(|j| {
        obj! {
            "id" => j.id, "project_id" => j.project_id, "title" => &j.title, "status_text" => homes::status_text(j),
            "product_name" => j.product_name.clone(), "product_ver" => j.product_ver.clone(), "tests_errors" => j.tests_errors,
            "begin" => since(j.begin.as_ref()),
        }
    });
    let latest = h.latest_jobs.iter().map(|j| {
        obj! {
            "id" => j.id, "project_id" => j.project_id, "title" => &j.title, "tests_completed" => j.tests_completed,
            "tests_total" => j.tests_total, "tests_errors" => j.tests_errors, "end" => since(j.end.as_ref()),
        }
    });
    let comparisons = h.latest_comparisons.iter().map(|c| {
        obj! {"id" => c.id, "project_id" => c.project_id, "title" => &c.title, "updated" => since(Some(&c.updated))}
    });
    let max = h.activity_max();
    let activity = h.activity.iter().map(|d| {
        let clean = d.total - d.problems;
        obj! {
            "day" => short_day(&d.day), "total" => d.total, "problems" => d.problems, "clean" => clean, "clean_percent" => percent(clean, max),
            "problems_percent" => percent(d.problems, max),
        }
    });
    let regressions = h.regressions.iter().map(|(r, last, s)| {
        obj! {
            "id" => r.id, "project_id" => r.project_id, "title" => &r.title, "tag" => &r.tag, "jobs" => r.jobs,
            "last_job" => obj! {"product_ver" => last.product_ver.clone(), "end" => since(last.end.as_ref())},
            "summary" => obj! {"total" => s.total as i64, "degraded" => s.degraded as i64, "improved" => s.improved as i64},
        }
    });
    let regressions: Vec<J> = regressions.collect();
    let degraded: Vec<J> = regressions.iter().filter(|r| r.get("summary").get("degraded").is_true()).map(|r| r.get("id").clone()).collect();
    let attention = h.attention.iter().map(|a| {
        obj! {
            "severity" => if a.critical { "critical" } else { "warning" }, "kind" => a.kind, "url" => &a.url, "title" => &a.title,
            "reason" => &a.reason, "since" => since(a.since.as_ref()), "since_full" => a.since.as_ref().map(full_date),
        }
    });
    let (recent, previous) = h.counts();
    obj! {
        "attention" => J::List(attention.collect()), "attention_count" => h.attention_count as i64,
        "attention_hidden" => (h.attention_count - h.attention.len()) as i64, "running" => J::List(running.collect()),
        "recent_days" => RECENT_DAYS as i64, "recent_count" => recent, "previous_count" => previous, "degraded_regressions" => J::List(degraded),
        "regressions" => J::List(regressions), "hosts_free" => (h.hosts_count - h.hosts_locked) as i64, "hosts_count" => h.hosts_count as i64,
        "hosts_locked" => h.hosts_locked as i64, "latest_jobs" => J::List(latest.collect()), "activity_days" => ACTIVITY_DAYS as i64,
        "activity_max" => max, "activity" => J::List(activity.collect()), "latest_comparisons" => J::List(comparisons.collect()),
    }
}

pub async fn home(cx: Arc<Cx>, args: Args) -> Answer {
    let conn = cx.conn()?;
    let q = cx.q(&conn);
    let home = home_json(&Home::load(&cx.app, q, args.project).await?);
    let problems = problems_db::latest(q, args.project).await?.into_iter().map(|p| {
        let kind = KINDS.iter().find(|(name, _)| *name == p.kind).map_or(p.kind.as_str(), |k| k.1);
        obj! {
            "id" => p.id, "project_id" => p.project_id, "kind" => &p.kind, "kind_title" => kind, "title" => p.title,
            "created" => since(Some(&p.created)),
        }
    });
    let problems = J::List(problems.collect());
    render(&cx, q, args.project, HOME, "home.html", obj! {"home" => home, "problems" => problems}).await
}

pub async fn problems(cx: Arc<Cx>, args: Args) -> Answer {
    page(&cx, args.project, "problems", PROBLEMS, None).await
}

fn threshold(cx: &Cx) -> Res<i64> {
    Ok(cx.req.id("threshold")?.unwrap_or(5).clamp(0, 1000))
}

pub async fn job(cx: Arc<Cx>, args: Args) -> Answer {
    let conn = cx.conn()?;
    let q = cx.q(&conn);
    let job = q.get::<job_entity::Entity>(args.id(0)).await?.ok_or(Error::Http404)?;
    if cx.req.has("as_json").is_some() {
        let name = format!("attachment; filename={}.json", jobs_db::filename(&job));
        let json = jobs_db::detailed_json(q, &job).await?;
        let json = crate::limits::heavy(|| json.dumps_pretty());
        return Ok(Resp::new(200, "application/json", json).with(header::CONTENT_DISPOSITION, &name));
    }
    if cx.req.has("as_xlsx").is_some() {
        let baseline = jobs_db::by_ids(q, 0, &cx.req.ids("baseline", 1)?).await?.pop();
        return excel::one_job(&cx.app, q, job, baseline, threshold(&cx)?).await;
    }
    page(&cx, args.project, "job", JOBS, Some((job.id, &job.title, job.deleted))).await
}

/// A form with the file of a job
async fn upload_job(cx: &Cx, project: i64) -> Res<(u16, String)> {
    let mut form = Form::read(&cx.req).await?;
    let title = form.fields.get("job_title").map(J::to_text).unwrap_or_default().trim().to_owned();
    let mut errors = vec![];
    if py::len(&title) > 256 {
        errors.push(("job_title", format!("Ensure this value has at most 256 characters (it has {}).", py::len(&title))));
    }
    let file = form.file("job_file");
    match &file {
        None => errors.push(("job_file", "This field is required.".into())),
        Some(f) if f.data.is_empty() => errors.push(("job_file", "The submitted file is empty.".into())),
        Some(f) if !f.name.ends_with(".json") => errors.push(("job_file", "Only *.json file can be uploaded".into())),
        Some(_) => {}
    }
    let Some(file) = file.filter(|_| errors.is_empty()) else {
        let errors: Vec<String> = errors.iter().map(|(field, e)| format!("* {field}\n  * {e}")).collect();
        return Ok((400, format!("Upload failed: {}", errors.join("\n"))));
    };
    let conn = cx.conn()?;
    let project = cx.q(&conn).get::<project::Entity>(project).await?.ok_or(Error::Http404)?;
    upload::job(cx, &file.data, &title, Some(&project.name)).await
}

pub async fn jobs(cx: Arc<Cx>, args: Args) -> Answer {
    if cx.req.method == Method::POST {
        let (status, message) = upload_job(&cx, args.project).await?;
        cx.flash(if status == 200 { SUCCESS } else { ERROR }, message);
        let query = if cx.req.raw_query.is_empty() { String::new() } else { format!("?{}", cx.req.raw_query) };
        return Ok(Resp::redirect(302, &format!("{}{query}", cx.req.path)));
    }
    page(&cx, args.project, "jobs", JOBS, None).await
}

pub async fn comparison(cx: Arc<Cx>, args: Args) -> Answer {
    let conn = cx.conn()?;
    let q = cx.q(&conn);
    let cmp = q.get::<cmp_entity::Entity>(args.id(0)).await?.ok_or(Error::Http404)?;
    if cx.req.has("as_xlsx").is_some() {
        // The page can show other jobs or another baseline before the user saves them
        let jobs = match cx.req.get("jobs") {
            Some(_) => jobs_db::by_ids(q, 0, &cx.req.ids("jobs", 50)?).await?,
            None => cmps::jobs_of(q, &cmp).await?,
        };
        let baseline = match cx.req.get("baseline") {
            Some(_) => cx.req.id("baseline")?,
            None => cmp.baseline_id.map(Into::into),
        };
        return excel::jobs(&cx.app, q, format!("comparison-{}-{}", cmp.id, cmp.title), &jobs, baseline, true, threshold(&cx)?).await;
    }
    page(&cx, args.project, "comparison", COMPARISONS, Some((cmp.id, &cmp.title, cmp.deleted))).await
}

pub async fn comparisons(cx: Arc<Cx>, args: Args) -> Answer {
    page(&cx, args.project, "comparisons", COMPARISONS, None).await
}

pub async fn regression(cx: Arc<Cx>, args: Args) -> Answer {
    let conn = cx.conn()?;
    let q = cx.q(&conn);
    let r = q.get::<regr_entity::Entity>(args.id(0)).await?.ok_or(Error::Http404)?;
    if cx.req.has("as_xlsx").is_some() {
        let jobs = regrs::linked_jobs(q, r.id).await?;
        return excel::jobs(&cx.app, q, format!("regression-{}-{}", r.id, r.title), &jobs, None, false, 5).await;
    }
    let mut ends = vec![];
    for id in [r.first_job_id, r.last_job_id] {
        // A regression has no first and last jobs until the first job is linked to it
        ends.push(match id {
            Some(id) => q.get::<job_entity::Entity>(id.into()).await?,
            None => None,
        });
    }
    let (last, first) = (ends.pop().flatten(), ends.pop().flatten());
    let range = first.as_ref().and_then(|j| j.end).zip(last.as_ref().and_then(|j| j.end)).map(|(a, b)| duration(&(b - a)));
    let end = |j: &job_entity::Model| obj! {"id" => j.id, "title" => &j.title, "end" => j.end.as_ref().map(full_date)};

    let view = regrs::view(q, r.id).await?;
    let groups = (0i64..).zip(&view.groups).map(|(id, (tag, series))| {
        let series = (0i64..).zip(series).map(|(id, s)| {
            let values: Vec<J> = s.data.iter().map(|d| d.1.clone()).collect();
            let points: Vec<J> = (0i64..).zip(&values).map(|(n, v)| J::List(vec![n.into(), v.clone()])).collect();
            let categories: Vec<&str> = s.data.iter().map(|d| d.0.as_str()).collect();
            obj! {
                "id" => id, "key" => &s.key, "css_class" => s.css_class, "show_regression" => s.show_regression,
                "values_json" => script(&values.into()), "xy_json" => script(&points.into()), "title_json" => script(&s.title.as_str().into()),
                "categories_json" => script(&categories.into()),
            }
        });
        obj! {"id" => id, "tag" => tag, "series" => J::List(series.collect())}
    });
    let classes = view.classes.iter().map(|c| obj! {"name" => c.name, "count" => c.count as i64, "title" => c.title, "shown" => c.shown});
    let params = obj! {
        "obj" => obj! {"id" => r.id, "title" => &r.title},
        "jobs" => J::List(view.jobs.iter().map(|j| obj! {"id" => j.id, "name" => jobs_db::title(j)}).collect()),
        "first_job" => first.as_ref().map(end), "last_job" => last.as_ref().map(end), "duration" => range,
        "groups" => J::List(groups.collect()), "classes" => J::List(classes.collect()),
    };
    render(&cx, q, args.project, REGRESSIONS, "regression_id.html", params).await
}

pub async fn regressions(cx: Arc<Cx>, args: Args) -> Answer {
    let conn = cx.conn()?;
    render(&cx, cx.q(&conn), args.project, REGRESSIONS, "regression_all.html", J::Dict(py::Dict::default())).await
}

pub async fn host(cx: Arc<Cx>, args: Args) -> Answer {
    let conn = cx.conn()?;
    let host = cx.q(&conn).get::<host_entity::Entity>(args.id(0)).await?.ok_or(Error::Http404)?;
    page(&cx, args.project, "host", HOSTS, Some((host.id, &host.name, false))).await
}

pub async fn hosts(cx: Arc<Cx>, args: Args) -> Answer {
    page(&cx, args.project, "hosts", HOSTS, None).await
}

// The test endpoint: the pages with different performance, to try a test suite ###

const ENDPOINTS: [(&str, &str, &str); 7] = [
    ("< Back to perftracker...", "/", ""),
    (HOME, "/test_endpoint/", "this page is the fastest one"),
    ("News", "/test_endpoint/news/", "this page has some artificial CPU loop inside, so it will be CPU bound and not scale well"),
    ("Blog", "/test_endpoint/blog/", "this page has large response size, so performance will be network bound"),
    ("Contact", "/test_endpoint/contact/", "this page has a mutex inside, so it is not scalable well"),
    (
        "About",
        "/test_endpoint/about/",
        "this page has some artificial sleep inside, so latency will be high but it should scale well with number of concurrent requests",
    ),
    ("Empty", "/test_endpoint/empty/", "this page is empty"),
];

const LOREM: &str = "Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor incididunt ut labore et dolore magna \
    aliqua. Ut enim ad minim veniam, quis nostrud exercitation ullamco laboris nisi ut aliquip ex ea commodo consequat. Duis aute irure dolor \
    in reprehenderit in voluptate velit esse cillum dolore eu fugiat nulla pariatur. Excepteur sint occaecat cupidatat non proident, sunt in \
    culpa qui officia deserunt mollit anim id est laborum. ";

fn endpoint(cx: &Cx, title: &str, lorems: usize) -> Answer {
    let screens = ENDPOINTS.map(|(name, url, text)| J::List(vec![name.into(), url.into(), text.into()])).to_vec();
    let lorem = obj! {"title" => "A message title...", "date" => "2018, Oct 12", "author" => "perfguru87@", "message" => LOREM.repeat(2)};
    let params = obj! {
        "title" => title, "page_name" => title, "screens" => J::List(screens), "lorems" => vec![lorem; lorems], "verb" => "home",
        "api_ver" => API_VER, "pt_version" => PT_VERSION,
    };
    Ok(Resp::text(200, cx.app.templates.render("test_endpoint.html", &params)?))
}

pub async fn endpoint_home(cx: Arc<Cx>, _: Args) -> Answer {
    endpoint(&cx, HOME, 0)
}

pub async fn endpoint_news(cx: Arc<Cx>, _: Args) -> Answer {
    let work = || (0..100_000_000u64).fold(0u64, |sum, i| std::hint::black_box(sum.wrapping_add(i)));
    tokio::task::spawn_blocking(work).await.map_err(anyhow::Error::new)?;
    endpoint(&cx, "News", 5)
}

pub async fn endpoint_blog(cx: Arc<Cx>, _: Args) -> Answer {
    endpoint(&cx, "Blog", 100)
}

pub async fn endpoint_contact(cx: Arc<Cx>, _: Args) -> Answer {
    let _lock = cx.app.contact.lock().await;
    tokio::time::sleep(Duration::from_millis(5)).await;
    endpoint(&cx, "Contact", 1)
}

pub async fn endpoint_about(cx: Arc<Cx>, _: Args) -> Answer {
    tokio::time::sleep(Duration::from_millis(500)).await;
    endpoint(&cx, "About", 0)
}

pub async fn endpoint_empty(_: Arc<Cx>, _: Args) -> Answer {
    Ok(Resp::text(200, ""))
}
