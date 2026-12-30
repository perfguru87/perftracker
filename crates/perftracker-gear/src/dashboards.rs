//! The dashboards of Grafana that the test suites bring with them.
//!
//! A suite uploads the JSON of its dashboard, and names the uid in its job: `"dashboards": ["my-product"]`. `PerfTracker`
//! keeps the dashboard in the database, puts it into its Grafana, and makes the links on the pages of the jobs and of
//! their comparisons. So a suite needs no address and no password of Grafana.
//!
//! Grafana gets a dashboard only if it has no such version yet. If it has lost the dashboard, or did not answer, the page
//! of a job with this dashboard brings it back, see `check_later()`. What people change in Grafana stays there until a
//! suite uploads another version.
use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use http::{Method, header};
use sea_orm::{ColumnTrait, Order};
use serde_json::{Value, json as js};
use sha2::{Digest, Sha256};
use toolkit_db::secure::DBRunner;

use crate::app::App;
use crate::db::{Q, Set, all_of};
use crate::entity::dashboard::{ActiveModel, Column, Entity, Model};
use crate::entity::job::Model as Job;
use crate::error::{Error, Res, suspicious};
use crate::py::{self, Dict, J};
use crate::web::Cx;
use crate::{job, obj, usage};

const FOLDER: &str = "perftracker-suites";
/// The dashboards of `PerfTracker` itself, from `compose/grafana/dashboards`. `perf-env` was one until 1.0.0-alpha.12, the
/// links to it in old jobs lead to `perf-run`, see `compose/nginx/grafana.inc`
const OWN: [&str; 5] = ["perftracker", "perf-run", "perf-chart", "perf-results", "perf-env"];
/// The uploads need no login
const MAX_SIZE: usize = 1024 * 1024;
const MAX_COUNT: u64 = 200;
const MAX_TITLE: usize = 200;
/// What `is_uid()` accepts, for the schema
pub const UID: &str = "^[A-Za-z0-9_-]{1,40}$";
pub const MAX_PER_JOB: usize = 20;
/// The length of the version in the uid of an imported dashboard
const PINNED: usize = 8;

/// The pages do not look for the same dashboard more often
const CHECK: Duration = Duration::from_secs(60);
/// Grafana locks a user after 5 wrong passwords in 5 minutes, and then a person can't sign in as this user either
const DENIED: Duration = Duration::from_secs(600);
const WRONG_PASSWORD: &str = "Grafana has refused the user or the password, see GRAFANA_USER and GRAFANA_PASSWORD";

#[derive(Default)]
pub struct State {
    /// {the id of a dashboard: when a page has looked for it in Grafana}
    checked: Mutex<HashMap<i32, Instant>>,
    denied: Mutex<Option<Instant>>,
}

pub fn is_uid(text: &str) -> bool {
    (1..=40).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Is it a dashboard of `PerfTracker` itself? Every server has them
pub fn is_own(uid: &str) -> bool {
    OWN.contains(&uid)
}

fn is_on(app: &App) -> bool {
    !app.config.grafana_url.is_empty()
}

// Grafana ###

type Done<T> = Result<T, String>;

/// (the status, the JSON of the answer)
async fn call(app: &App, method: Method, path: &str, data: Option<Value>) -> Done<(u16, Value)> {
    let denied = || app.grafana.denied.lock().unwrap_or_else(PoisonError::into_inner);
    if denied().is_some_and(|t| t.elapsed() < DENIED) {
        return Err(WRONG_PASSWORD.into());
    }
    let config = &app.config;
    let mut request = usage::HTTP
        .request(method, format!("{}/api{path}", config.grafana_url.trim_end_matches('/')))
        .basic_auth(&config.grafana_user, Some(&config.grafana_password));
    if let Some(data) = data {
        request = request.header(header::CONTENT_TYPE, "application/json").body(data.to_string());
    }
    let answer = async {
        let answer = request.send().await?;
        Ok((answer.status().as_u16(), answer.bytes().await?))
    };
    let (status, body) = answer.await.map_err(|e: reqwest::Error| format!("Grafana does not answer: {:#}", anyhow::Error::new(e)))?;
    if status == 401 {
        *denied() = Some(Instant::now());
        return Err(WRONG_PASSWORD.into());
    }
    Ok((status, serde_json::from_slice(&body).unwrap_or_default()))
}

fn expect((status, data): (u16, Value), statuses: &[u16]) -> Done<()> {
    if statuses.contains(&status) {
        return Ok(());
    }
    Err(format!("Grafana has answered {status}: {}", data["message"].as_str().unwrap_or("no message")))
}

/// Puts the dashboard into Grafana, if it does not have this version
async fn try_push(app: &App, dashboard: &Model) -> Done<()> {
    let (status, found) = call(app, Method::GET, &format!("/dashboards/uid/{}", dashboard.uid), None).await?;
    let folder = if status == 200 {
        if dashboard.pushed == dashboard.hash {
            return Ok(());
        }
        let meta = &found["meta"];
        let folder = meta["folderUid"].as_str().unwrap_or("");
        // A dashboard that somebody else has made. The ones from here can be moved to another folder, and stay there
        if meta["provisioned"] == true || (dashboard.pushed.is_empty() && folder != FOLDER) {
            return Err(format!("Grafana has another dashboard with the uid '{}', choose another uid", dashboard.uid));
        }
        folder
    } else {
        expect((status, found.clone()), &[404])?;
        let folder = js!({"uid": FOLDER, "title": "Test suites"});
        expect(call(app, Method::POST, "/folders", Some(folder)).await?, &[200, 409, 412])?; // the last two: it exists
        FOLDER
    };
    let content: Value = serde_json::from_str(&dashboard.content).map_err(|e| e.to_string())?;
    let message = format!("PerfTracker, version {}", py::cut(&dashboard.hash, 8));
    let data = js!({"dashboard": content, "folderUid": folder, "overwrite": true, "message": message});
    expect(call(app, Method::POST, "/dashboards/db", Some(data)).await?, &[200])
}

/// The same. The result is in the fields `pushed` and `error`
pub async fn push<R: DBRunner>(app: &App, q: Q<'_, R>, dashboard: &mut Model) -> Res<()> {
    if !is_on(app) {
        return Ok(());
    }
    let (pushed, error) = match try_push(app, dashboard).await {
        Ok(()) => (dashboard.hash.clone(), String::new()),
        Err(e) => {
            tracing::warn!(uid = dashboard.uid, "the dashboard is not in Grafana: {e}");
            (dashboard.pushed.clone(), py::cut(&py::storable(&e), 512).to_owned())
        }
    };
    if (&pushed, &error) != (&dashboard.pushed, &dashboard.error) {
        (dashboard.pushed, dashboard.error) = (pushed.clone(), error.clone());
        let am = ActiveModel { pushed: Set(pushed), error: Set(error), ..Default::default() };
        q.update::<Entity>(am, all_of().add(Column::Id.eq(dashboard.id))).await?;
    }
    Ok(())
}

/// Brings back the dashboards that Grafana does not have, in the background: a page does not wait for Grafana
fn check_later(cx: &Cx, dashboards: impl Iterator<Item = Model>) {
    let now = Instant::now();
    let mut due: Vec<Model> = {
        let mut checked = cx.app.grafana.checked.lock().unwrap_or_else(PoisonError::into_inner);
        let is_due = |d: &Model| checked.get(&d.id).is_none_or(|t| now.duration_since(*t) >= CHECK);
        let due: Vec<Model> = dashboards.filter(is_due).collect();
        checked.extend(due.iter().map(|d| (d.id, now)));
        due
    };
    if due.is_empty() {
        return;
    }
    let (app, scope, tenant) = (cx.app.clone(), cx.scope.clone(), cx.tenant);
    tokio::spawn(async move {
        for dashboard in &mut due {
            let done = async {
                let conn = app.db.conn()?;
                push(&app, Q { run: &conn, scope: &scope, tenant }, dashboard).await
            };
            if let Err(e) = done.await {
                tracing::error!(uid = dashboard.uid, "can't check the dashboard in Grafana: {e}");
            }
        }
    });
}

/// Removes the deleted dashboards from Grafana
pub async fn remove(app: &App, dashboards: &[Model]) {
    for dashboard in dashboards.iter().filter(|d| is_on(app) && !d.pushed.is_empty()) {
        let done = async { expect(call(app, Method::DELETE, &format!("/dashboards/uid/{}", dashboard.uid), None).await?, &[200, 404]) };
        if let Err(e) = done.await {
            tracing::warn!(uid = dashboard.uid, "the dashboard stays in Grafana: {e}");
        }
    }
}

// Uploads ###

pub struct New {
    uid: String,
    title: String,
    content: String,
}

/// Checks a dashboard from a suite
pub fn parse(dashboard: &J) -> Res<New> {
    let Some(mut dashboard) = dashboard.as_dict().cloned() else {
        return suspicious("'dashboard' must be an object: the JSON of a dashboard of Grafana");
    };
    // Grafana has its own id and number of the version
    dashboard.0.retain(|(key, _)| key != "id" && key != "version");
    let text = |key: &str| dashboard.get(key).and_then(J::as_str);
    let Some(uid) = text("uid").filter(|uid| is_uid(uid)).map(str::to_owned) else {
        return suspicious("the dashboard needs a 'uid': up to 40 letters, digits, '-' and '_'");
    };
    if is_own(&uid) {
        return suspicious(format!("the dashboard '{uid}' belongs to PerfTracker, choose another 'uid'"));
    }
    let title = text("title").filter(|t| !t.trim().is_empty() && py::len(t) <= MAX_TITLE && py::is_storable(t));
    let Some(title) = title.map(|t| t.trim().to_owned()) else {
        return suspicious(format!("the dashboard needs a 'title', up to {MAX_TITLE} characters"));
    };
    let content = J::Dict(dashboard).dumps();
    if content.len() > MAX_SIZE {
        return suspicious(format!("the dashboard is too large, the limit is {} KB", MAX_SIZE / 1024));
    }
    Ok(New { uid, title, content })
}

pub async fn by_uid<R: DBRunner>(q: Q<'_, R>, uid: &str) -> Res<Option<Model>> {
    q.first::<Entity>(all_of().add(Column::Uid.eq(uid)), Column::Id, Order::Asc).await
}

pub async fn all<R: DBRunner>(q: Q<'_, R>) -> Res<Vec<Model>> {
    q.all::<Entity>(all_of(), &[(Column::Title, Order::Asc), (Column::Id, Order::Asc)]).await
}

fn hash(content: &str) -> String {
    Sha256::digest(content.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// `my-product-5cc0b364`: a version of a dashboard that has come with a job
fn is_pinned(uid: &str) -> bool {
    uid.rsplit_once('-')
        .is_some_and(|(_, end)| end.len() == PINNED && end.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
}

/// Saves a dashboard that has come with a job from another server. A suite here can have another version of it, now or later.
/// The versions must not replace each other, so this one gets a uid of its own
pub async fn import<R: DBRunner>(q: Q<'_, R>, content: &J) -> Res<Model> {
    let new = parse(content)?;
    let (version, old) = (hash(&new.content), by_uid(q, &new.uid).await?);
    match old {
        Some(old) if old.hash == version => return Ok(old),
        None if is_pinned(&new.uid) => return Ok(save(q, new).await?.0),
        _ => {}
    }
    let version = &version[..PINNED];
    let mut dashboard = content.as_dict().cloned().unwrap_or_default();
    dashboard.set("uid", format!("{}-{version}", &new.uid[..new.uid.len().min(40 - PINNED - 1)]));
    dashboard.set("title", format!("{} ({version})", py::cut(&new.title, MAX_TITLE - PINNED - 3)));
    Ok(save(q, parse(&J::Dict(dashboard))?).await?.0)
}

/// Returns the dashboard, and true if it is a new one or a new version
pub async fn save<R: DBRunner>(q: Q<'_, R>, new: New) -> Res<(Model, bool)> {
    let hash = hash(&new.content);
    let mut am = ActiveModel {
        title: Set(new.title),
        content: Set(new.content),
        hash: Set(hash.clone()),
        updated: Set(py::now()),
        ..Default::default()
    };
    let old = match by_uid(q, &new.uid).await? {
        Some(old) if old.hash == hash => return Ok((old, false)),
        old => old,
    };
    if old.is_none() {
        if q.count::<Entity>(all_of()).await? >= MAX_COUNT {
            return suspicious(format!("there are {MAX_COUNT} dashboards already, delete the old ones on the admin site"));
        }
        (am.uid, am.pushed, am.error) = (Set(new.uid.clone()), Set(String::new()), Set(String::new()));
        // Another suite can upload it at the same time
        q.insert_or_ignore::<Entity>(am, &[Column::Uid, Column::TenantId]).await?;
    } else {
        q.update::<Entity>(am, all_of().add(Column::Uid.eq(&new.uid))).await?;
    }
    let saved = by_uid(q, &new.uid).await?.ok_or(Error::Http404)?;
    Ok((saved, true))
}

/// `dashboards` of a job: `["my-product"]`, None if it has none. A dashboard can be uploaded later than its job
pub fn parse_uids(uids: Option<&J>) -> Res<Option<Vec<String>>> {
    let Some(uids) = uids.filter(|u| u.is_true()) else { return Ok(None) };
    let list = uids.as_list().filter(|l| l.len() <= MAX_PER_JOB);
    let list = list.and_then(|l| l.iter().map(|u| u.as_str().filter(|u| is_uid(u))).collect::<Option<Vec<_>>>());
    let Some(list) = list else {
        return suspicious(format!("job json: 'dashboards' must be a list of up to {MAX_PER_JOB} uids of dashboards: ['my-product']"));
    };
    let mut ret: Vec<String> = vec![];
    for uid in list {
        if !ret.iter().any(|u| u == uid) {
            ret.push(uid.to_owned());
        }
    }
    Ok(Some(ret))
}

// Links ###

pub fn json(app: &App, d: &Model) -> Dict {
    let has_any = is_on(app) && !d.pushed.is_empty();
    let ret = obj! {
        "uid" => &d.uid, "title" => &d.title, "hash" => &d.hash, "updated" => py::time_drf(&d.updated),
        "in_grafana" => has_any && d.pushed == d.hash, "message" => &d.error, "url" => if has_any { url(app, d, &[]) } else { String::new() },
    };
    ret.as_dict().cloned().unwrap_or_default()
}

fn url(app: &App, dashboard: &Model, params: &[(&str, String)]) -> String {
    let url = format!("{}/d/{}", app.config.grafana_public_url.trim_end_matches('/'), dashboard.uid);
    if params.is_empty() {
        return url;
    }
    format!("{url}?{}", form_urlencoded::Serializer::new(String::new()).extend_pairs(params).finish())
}

/// The time of the jobs. The dashboard of a running job goes on
fn time(jobs: &[&Job]) -> Vec<(&'static str, String)> {
    let Some(begin) = jobs.iter().filter_map(|j| j.begin.map(|t| t.timestamp_millis())).min() else { return vec![] };
    let begin = ("from", begin.to_string());
    if jobs.iter().any(|j| job::BEGUN.contains(&job::status(j).name.as_str())) {
        return vec![begin, ("to", "now".into()), ("refresh", "10s".into())];
    }
    match jobs.iter().filter_map(|j| j.end.map(|t| t.timestamp_millis())).max() {
        Some(end) => vec![begin, ("to", end.to_string())],
        None => vec![],
    }
}

fn job_url(app: &App, dashboard: &Model, job: &Job) -> String {
    let Some(run) = usage::run_of(job) else { return String::new() };
    let mut params = vec![("var-run", run)];
    params.extend(time(&[job]));
    url(app, dashboard, &params)
}

/// The dashboards of the job as they are saved here, also if Grafana does not have them
pub async fn with_uids<R: DBRunner>(q: Q<'_, R>, job: &Job) -> Res<Vec<Model>> {
    let list: Vec<&str> = uids(job).collect();
    if list.is_empty() {
        return Ok(vec![]);
    }
    q.all::<Entity>(all_of().add(Column::Uid.is_in(list)), &[(Column::Id, Order::Asc)]).await
}

fn uids(job: &Job) -> impl Iterator<Item = &str> {
    job.dashboards.as_ref().and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str)
}

/// The dashboards that Grafana has, in the order of the jobs
async fn of_jobs<R: DBRunner>(cx: &Cx, q: Q<'_, R>, jobs: &[Job]) -> Res<Vec<Model>> {
    let mut order: Vec<&str> = vec![];
    for uid in jobs.iter().flat_map(uids) {
        if !order.contains(&uid) {
            order.push(uid);
        }
    }
    if order.is_empty() || !is_on(&cx.app) {
        return Ok(vec![]);
    }
    let mut found = q.all::<Entity>(all_of().add(Column::Uid.is_in(order.iter().copied())), &[]).await?;
    check_later(cx, found.iter().cloned());
    found.retain(|d| !d.pushed.is_empty());
    found.sort_by_key(|d| order.iter().position(|uid| *uid == d.uid));
    Ok(found)
}

/// `[{uid, title, url}]` for the page of the job
pub async fn job_links<R: DBRunner>(cx: &Cx, q: Q<'_, R>, job: &Job) -> Res<Vec<J>> {
    let list = of_jobs(cx, q, std::slice::from_ref(job)).await?;
    let links = list.iter().map(|d| (d, job_url(&cx.app, d, job))).filter(|(_, url)| !url.is_empty());
    Ok(links.map(|(d, url)| obj! {"uid" => &d.uid, "title" => &d.title, "url" => url}).collect())
}

fn has_comparison(dashboard: &Model) -> bool {
    let content: Value = serde_json::from_str(&dashboard.content).unwrap_or_default();
    content["templating"]["list"].as_array().is_some_and(|l| l.iter().any(|v| v["name"] == "comparison"))
}

/// `[{uid, title, url, jobs: [url or '' for each job]}]` for the page of a comparison.
///
/// `comparison`: see `grafana::comparison_filter()`, empty if the comparison is not saved. Only a dashboard with the
/// variable `comparison` can show all jobs together, the `url` of the other ones is empty
pub async fn comparison_links<R: DBRunner>(cx: &Cx, q: Q<'_, R>, jobs: &[Job], comparison: &str) -> Res<Vec<J>> {
    let mut ret = vec![];
    for d in of_jobs(cx, q, jobs).await? {
        let is_own = |job: &Job| uids(job).any(|uid| uid == d.uid);
        let own: Vec<&Job> = jobs.iter().filter(|j| is_own(j)).collect();
        let run = own.iter().find_map(|j| usage::run_of(j)).filter(|_| !comparison.is_empty() && has_comparison(&d));
        let common = run.map_or(String::new(), |run| {
            let mut params = vec![("var-run", run), ("var-comparison", comparison.to_owned())];
            params.extend(time(&own));
            url(&cx.app, &d, &params)
        });
        let each: Vec<String> = jobs.iter().map(|j| if is_own(j) { job_url(&cx.app, &d, j) } else { String::new() }).collect();
        ret.push(obj! {"uid" => &d.uid, "title" => &d.title, "url" => common, "jobs" => each});
    }
    Ok(ret)
}
