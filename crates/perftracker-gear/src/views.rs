//! The API. Every view answers like the one of PerfTracker 0.5 with the same address
use std::sync::Arc;

use base64::Engine;
use http::{Method, header};
use sea_orm::sea_query::{CaseStatement, Expr, ExprTrait, SimpleExpr};
use sea_orm::{ColumnTrait, Condition, Order, QuerySelect};
use toolkit_db::secure::{AccessScope, DBRunner};

use crate::db::{Q, Set, all_of, contains, in_select, int4, is_any};
use crate::entity::{
    comparison as cmp_entity, env_node, host, job as job_entity, lock as lock_entity, regression as regr_entity, test, test_group,
};
use crate::error::{Error, Res, suspicious};
use crate::py::{self, Dict, J};
use crate::routes::Args;
use crate::table::{self, Sort};
use crate::transfers::Phase;
use crate::upload::{self, Form};
use crate::web::{Cx, Resp, SUCCESS, login_required};
use crate::{
    analysis, artifact as artifacts_db, charts, comparison as cmps, dashboards as dashboards_db, django, events, export, grafana,
    hosts as hosts_db, import, job as jobs_db, ldap, limits, locks as locks_db, note as notes_db, obj, output, page_token,
    problem as problems_db, project as projects_db, regression as regrs, results as results_db, run_lock, server_log, test as tests_db,
    train_data, transfers, tx, usage,
};

type Answer = Res<Resp>;

const NO_ARTIFACTS: &str = "Artifacts management is not configured, set the ARTIFACTS_STORAGE_DIR setting";

fn method_not_allowed(cx: &Cx) -> Answer {
    Ok(Resp::message(405, format!("Method {} is not allowed", cx.req.method)))
}

/// `[]` with a status
fn nothing(status: u16) -> Answer {
    Ok(Resp::json_status(status, J::List(vec![])))
}

/// A mistake in the request is explained as `{"message": ...}`
fn explained(result: Answer) -> Answer {
    match result {
        Err(Error::Validation(e)) => Ok(Resp::message(400, e)),
        Err(e @ (Error::Suspicious(_) | Error::Value(_) | Error::Data(_))) => Ok(Resp::message(400, upload::explain(e)?)),
        other => other,
    }
}

// The server ###

pub async fn root(_: Arc<Cx>, _: Args) -> Answer {
    Ok(Resp::redirect(302, "/1/home/"))
}

pub async fn favicon(_: Arc<Cx>, _: Args) -> Answer {
    Ok(Resp::redirect(302, "/static/img/favicon.ico"))
}

pub async fn metrics(cx: Arc<Cx>, _: Args) -> Answer {
    Ok(Resp::new(200, "text/plain; version=0.0.4; charset=utf-8", cx.app.metrics.text()))
}

/// The latest comparisons, for the filters in Grafana
pub async fn comparison_metrics(cx: Arc<Cx>, _: Args) -> Answer {
    let conn = cx.conn()?;
    let q = cx.q(&conn);
    let list = q
        .find::<cmp_entity::Entity>(all_of().add(cmp_entity::Column::Deleted.eq(false)))
        .order_by(cmp_entity::Column::Id, Order::Desc)
        .limit(500)
        .all(q.run)
        .await?;
    let ids = cmps::job_ids(q, &list).await?;
    let mut all: Vec<i64> = ids.values().flatten().map(|id| i64::from(*id)).collect();
    all.sort_unstable();
    all.dedup();
    let mut jobs = std::collections::HashMap::new();
    for part in all.chunks(1000) {
        jobs.extend(jobs_db::by_ids(q, 0, part).await?.into_iter().map(|j| (j.id, j)));
    }
    let text: String = list
        .iter()
        .map(|c| {
            let own: Vec<_> = ids.get(&c.id).into_iter().flatten().filter_map(|id| jobs.get(id).cloned()).collect();
            grafana::comparison_metric(c, &own)
        })
        .collect();
    Ok(Resp::new(200, "text/plain; version=0.0.4", text))
}

/// The tables of the users have no tenant
fn users() -> AccessScope {
    AccessScope::allow_all()
}

pub async fn auth(cx: Arc<Cx>, _: Args) -> Answer {
    const ANONYMOUS: &str = "AnonymousUser";
    if cx.req.method == Method::GET {
        let name = cx.user.as_ref().map_or(ANONYMOUS, |u| &u.name);
        return Ok(Resp::json(obj! {"is_authenticated" => cx.user.is_some(), "username" => name}).with(header::VARY, "Cookie"));
    }
    if cx.req.method != Method::POST {
        return Ok(Resp::text(501, "Not implemented"));
    }
    let decode = |data: &Dict, key: &str| -> Option<String> {
        String::from_utf8(base64::engine::general_purpose::STANDARD.decode(data.get(key)?.as_str()?).ok()?).ok()
    };
    let wrong = || Ok(Resp::text(400, "Wrong json"));
    let Ok(data) = cx.req.object() else { return wrong() };
    let Some(action) = data.get("action") else { return wrong() };
    let (conn, scope) = (cx.conn()?, users());
    let q = Q { run: &conn, scope: &scope, tenant: cx.tenant };
    let secret = cx.app.config.secret_key.as_str();
    let old = match cx.req.cookie(django::SESSION_COOKIE) {
        Some(key) => django::load_session(q, secret, &key).await?,
        None => None,
    };
    let mut name = cx.user.as_ref().map_or(ANONYMOUS, |u| &u.name).to_owned();
    let mut is_authenticated = false;
    match action.as_str() {
        Some("login") => {
            let (Some(login), Some(password)) = (decode(&data, "encoded_email"), decode(&data, "encoded_password")) else { return wrong() };
            let Some(user) = ldap::authenticate(&cx.app, q, &cx.req.address, login, password).await? else {
                return Ok(Resp::text(401, "Authentication failed"));
            };
            cx.set_cookie(django::login(q, secret, &user, old).await?);
            is_authenticated = true;
            name = user.username;
        }
        Some("logout") => {
            if let Some(old) = old {
                django::delete_session(q, &old.key).await?;
            }
            cx.set_cookie(django::logout_cookie());
            name = ANONYMOUS.into();
        }
        _ => {}
    }
    Ok(Resp::json(obj! {"is_authenticated" => is_authenticated, "username" => name}).never_cache())
}

pub async fn redirect(cx: Arc<Cx>, _: Args) -> Answer {
    let (conn, scope) = (cx.conn()?, users());
    let q = Q { run: &conn, scope: &scope, tenant: cx.tenant };
    let secret = cx.app.config.secret_key.as_str();
    if let Some(key) = cx.req.cookie(django::SESSION_COOKIE)
        && let Some(mut session) = django::load_session(q, secret, &key).await?
        && let Some(to) = session.data.remove("redirect").filter(J::is_true)
    {
        django::save_session(q, secret, &session).await?;
        return Ok(Resp::redirect(302, &to.to_text()));
    }
    Ok(Resp::text(200, ""))
}

pub async fn gts_types(_: Arc<Cx>, _: Args) -> Answer {
    Ok(Resp::json(crate::gts::list_json()))
}

pub async fn gts_type(cx: Arc<Cx>, args: Args) -> Answer {
    let id = args.text(0);
    let found = if cx.req.get("bundle") == Some("1") { crate::gts::bundle(id) } else { crate::gts::get(id).cloned() };
    Ok(Resp::json(&found.ok_or(Error::Http404)?))
}

pub async fn projects(cx: Arc<Cx>, _: Args) -> Answer {
    use crate::entity::project::{Column, Entity};
    let conn = cx.conn()?;
    let all = cx.q(&conn).all::<Entity>(all_of(), &[(Column::Id, Order::Asc)]).await?;
    Ok(Resp::json(J::List(all.iter().map(projects_db::json).collect())))
}

pub async fn home(_: Arc<Cx>, _: Args) -> Answer {
    nothing(200)
}

pub async fn home_summary(cx: Arc<Cx>, args: Args) -> Answer {
    let conn = cx.conn()?;
    Ok(Resp::json(crate::home::Home::load(&cx.app, cx.q(&conn), args.project).await?.json()))
}

pub async fn verdicts(cx: Arc<Cx>, _: Args) -> Answer {
    let ids = cx.req.ids("jobs", crate::suites::MAX_JOBS)?;
    let conn = cx.conn()?;
    Ok(Resp::json(crate::suites::verdicts(&cx.app, cx.q(&conn), &ids, cx.req.get("run_difference") == Some("1")).await?))
}

pub async fn job_summary(cx: Arc<Cx>, args: Args) -> Answer {
    let conn = cx.conn()?;
    Ok(Resp::json(crate::suites::summary(&cx.app, cx.q(&conn), args.id(0)).await?))
}

pub async fn suites(cx: Arc<Cx>, args: Args) -> Answer {
    let conn = cx.conn()?;
    let page = cx.req.get("page").and_then(|p| p.parse().ok()).unwrap_or(1);
    let search = cx.req.get("search").unwrap_or_default();
    Ok(Resp::json(crate::suites::list_json(&cx.app, cx.q(&conn), args.project, page, search).await?))
}

pub async fn suite(cx: Arc<Cx>, args: Args) -> Answer {
    let conn = cx.conn()?;
    Ok(Resp::json(crate::suites::json(&cx.app, cx.q(&conn), args.project, args.id(0)).await?))
}

async fn get_job<R: DBRunner>(q: Q<'_, R>, id: i64) -> Res<job_entity::Model> {
    q.get::<job_entity::Entity>(id).await?.ok_or(Error::Http404)
}

async fn get_cmp<R: DBRunner>(q: Q<'_, R>, id: i64) -> Res<cmp_entity::Model> {
    q.get::<cmp_entity::Entity>(id).await?.ok_or(Error::Http404)
}

// Regressions ###

pub async fn regression(cx: Arc<Cx>, args: Args) -> Answer {
    let conn = cx.conn()?;
    let q = cx.q(&conn);
    match q.get::<regr_entity::Entity>(args.id(0)).await? {
        Some(r) => Ok(Resp::json(regrs::nested_json(&cx.app, q, &r).await?)),
        None => nothing(200),
    }
}

pub async fn regressions(cx: Arc<Cx>, args: Args) -> Answer {
    use regr_entity::Column as C;
    let conn = cx.conn()?;
    let q = cx.q(&conn);
    let mut cond = all_of().add(C::Deleted.eq(false));
    let search = cx.req.text("search[value]");
    if !search.is_empty() {
        cond = cond.add(contains(C::Title, &search));
    }
    if args.project != 0 {
        cond = cond.add(C::ProjectId.eq(int4(args.project)));
    }
    let col = |c| Some(Sort::Col(c));
    let columns = [None, col(C::Id), col(C::ProjectId), col(C::Title), col(C::Tag), col(C::Jobs), col(C::FirstJobId), col(C::LastJobId)];
    let page = table::page::<regr_entity::Entity, _>(q, &cx.req, cond, &columns, false).await?;
    Ok(Resp::json(page.json(regrs::simple_json(&cx.app, q, &page.rows).await?)).never_cache())
}

// Comparisons ###

pub async fn comparison_test(cx: Arc<Cx>, args: Args) -> Answer {
    use test::Column as T;
    let conn = cx.conn()?;
    let q = cx.q(&conn);
    let cmp = get_cmp(q, args.id(0)).await?;
    let Some(sample) = q.get::<test::Entity>(args.id(2)).await? else { return nothing(200) };
    let ids = cmps::job_ids(q, std::slice::from_ref(&cmp)).await?.remove(&cmp.id).unwrap_or_default();
    let mut ret = vec![];
    for id in ids {
        let cond =
            all_of().add(T::JobId.eq(id)).add(T::Tag.eq(&sample.tag)).add(T::Group.eq(&sample.group)).add(T::Category.eq(&sample.category));
        // Versions < 0.3 could save several tests with the same tag and category
        let tests = q.all::<test::Entity>(cond, &[(T::Id, Order::Asc)]).await?;
        if tests.is_empty() {
            ret.push(J::Dict(Dict::default()));
        }
        for t in &tests {
            ret.push(tests_db::detailed_json(q, t, true).await?);
        }
    }
    Ok(Resp::json(J::List(ret)))
}

pub async fn comparison_tests(cx: Arc<Cx>, args: Args) -> Answer {
    let conn = cx.conn()?;
    let q = cx.q(&conn);
    let cmp = get_cmp(q, args.id(0)).await?;
    let ids = cmps::job_ids(q, std::slice::from_ref(&cmp)).await?.remove(&cmp.id).unwrap_or_default();
    let mut ret = vec![];
    for id in ids {
        ret.push(tests_table(&cx, q, id.into(), args.id(1)).await?.dumps());
    }
    Ok(Resp::new(200, "application/json", format!("[{}]", ret.join(","))))
}

fn section(args: &Args) -> Option<i64> {
    (!args.text(2).is_empty()).then(|| args.id(2))
}

pub async fn comparison_tables(cx: Arc<Cx>, args: Args) -> Answer {
    let conn = cx.conn()?;
    let q = cx.q(&conn);
    let cmp = get_cmp(q, args.id(0)).await?;
    let ids = cmps::job_ids(q, std::slice::from_ref(&cmp)).await?.remove(&cmp.id).unwrap_or_default();
    Ok(Resp::json(cmps::tables(q, &ids, section(&args)).await?))
}

pub async fn comparison_analyze(cx: Arc<Cx>, _: Args) -> Answer {
    let Ok(data) = cx.req.json() else { return Ok(Resp::text(400, "Wrong json")) };
    let is_series = |d: &&Dict| !d.0.is_empty() && d.0.iter().all(|(_, s)| s.as_list().is_some_and(|s| !s.is_empty()));
    let Some(data) = data.as_dict().filter(is_series) else {
        return Ok(Resp::text(400, "Series are expected: {'<id>': [[x, y], ...]}"));
    };
    match analysis::analyze(data) {
        Ok(ret) => Ok(Resp::json(ret)),
        // Wrong points, or it is not possible to fit a curve to them, e.g. to a single one
        Err(e) => Ok(Resp::text(400, format!("can't analyze the series: {}", upload::explain(e)?))),
    }
}

pub async fn section_properties(cx: Arc<Cx>, args: Args) -> Answer {
    cx.needs_login(&[Method::PUT])?;
    let conn = cx.conn()?;
    let q = cx.q(&conn);
    let ids = match q.get::<cmp_entity::Entity>(args.id(0)).await? {
        Some(cmp) => cmps::job_ids(q, std::slice::from_ref(&cmp)).await?.remove(&cmp.id).unwrap_or_default(),
        None => vec![],
    };
    // All jobs of a comparison can be gone
    let Some(job) = ids.first().copied() else { return Ok(Resp::text(400, "")) };
    if cx.req.method == Method::GET {
        return Ok(Resp::json(train_data::json(q, job).await?));
    }
    if cx.req.method != Method::PUT {
        return method_not_allowed(&cx);
    }
    let Ok(data) = cx.req.json() else { return Ok(Resp::text(400, "Wrong json")) };
    let id = args.text(2);
    let Some(data) = data.get(id).as_dict() else { return Ok(Resp::text(400, format!("There is no data of the section {id}"))) };
    let am = match train_data::parse(data, job, args.id(2))? {
        Ok(am) => am,
        Err(train_data::Wrong(e)) => return Ok(Resp::text(400, format!("{e} {id}"))),
    };
    tx!(cx, |q| train_data::save(q, am).await)?;
    Ok(Resp::json(Dict::default()))
}

pub async fn comparison_groups(cx: Arc<Cx>, args: Args) -> Answer {
    let conn = cx.conn()?;
    let q = cx.q(&conn);
    let cmp = get_cmp(q, args.id(0)).await?;
    let ids = cmps::job_ids(q, std::slice::from_ref(&cmp)).await?.remove(&cmp.id).unwrap_or_default();
    Ok(Resp::json(J::List(tests_db::groups_of_jobs(q, &ids).await?)))
}

pub async fn comparison(cx: Arc<Cx>, args: Args) -> Answer {
    cx.needs_login(&[Method::PATCH, Method::PUT, Method::DELETE])?;
    if ![Method::PUT, Method::PATCH, Method::GET, Method::DELETE].contains(&cx.req.method) {
        return nothing(501);
    }
    let conn = cx.conn()?;
    let q = cx.q(&conn);
    let id = args.text(0);
    let Some(cmp) = q.get::<cmp_entity::Entity>(args.id(0)).await? else { return nothing(404) };
    if cx.req.method == Method::GET {
        return Ok(Resp::json(cmps::nested_json(&cx.app, q, &cmp).await?));
    }
    if cx.req.method == Method::DELETE {
        let am = cmp_entity::ActiveModel { deleted: Set(true), ..Default::default() };
        q.update::<cmp_entity::Entity>(am, all_of().add(cmp_entity::Column::Id.eq(cmp.id))).await?;
        cx.flash(SUCCESS, format!("comparison #{id} was deleted"));
        return nothing(200);
    }
    if cx.req.method == Method::PATCH {
        let patch = async {
            let data = cx.req.safe_object()?;
            let id = tx!(cx, |q| cmps::patch(q, cmp, &data).await)?;
            Ok(Resp::json(obj! {"id" => id}))
        };
        return explained(patch.await);
    }
    if cx.req.content_type() != "application/json" {
        return Ok(Resp::text(400, "content_type must be 'application/json'"));
    }
    let data = match cx.req.json() {
        Ok(data) => data,
        Err(e) => return Ok(Resp::text(400, format!("unable to parse JSON data. Error : {e}"))),
    };
    let data = match cmps::validate(&data) {
        Ok(data) => data.clone(),
        Err(e) => return Ok(Resp::text(400, upload::explain(e)?)),
    };
    tx!(cx, |q| cmps::update(q, cmp, &data, false).await)?;
    cx.flash(SUCCESS, format!("comparison #{id} was successfully updated"));
    Ok(Resp::text(200, "OK"))
}

pub async fn comparisons(cx: Arc<Cx>, args: Args) -> Answer {
    let conn = cx.conn()?;
    let q = cx.q(&conn);
    if cx.req.method != Method::POST {
        let (page, rows) = cmps::table(&cx.app, q, args.project, &cx.req).await?;
        return Ok(Resp::json(page.json(rows)).never_cache());
    }
    let project = cmps::project_of(q, args.project).await?;
    let data = match cx.req.json() {
        Ok(data) => data,
        Err(e) => return Ok(Resp::text(400, format!("unable to parse JSON data. Error : {e}"))),
    };
    let created = async {
        let data = cmps::validate(&data)?.clone();
        tx!(cx, |q| cmps::update(q, cmps::new(project), &data, false).await)
    };
    match created.await {
        Ok(id) => Ok(Resp::json(obj! {"id" => id})),
        Err(e) => Ok(Resp::text(400, upload::explain(e)?)),
    }
}

// Jobs ###

pub async fn job_test(cx: Arc<Cx>, args: Args) -> Answer {
    let conn = cx.conn()?;
    let q = cx.q(&conn);
    match q.get::<test::Entity>(args.id(2)).await? {
        Some(t) => Ok(Resp::json(tests_db::detailed_json(q, &t, true).await?)),
        None => nothing(200),
    }
}

async fn tests_table<R: DBRunner>(cx: &Cx, q: Q<'_, R>, job: i64, group: i64) -> Res<J> {
    use test::Column as T;
    let mut cond = all_of().add(T::JobId.eq(int4(job)));
    if group != 0 {
        cond = match q.get::<test_group::Entity>(group).await? {
            Some(g) => cond.add(T::Group.eq(g.tag)),
            None => cond.add(T::Id.is_null()),
        };
    }
    let search = cx.req.text("search[value]");
    if !search.is_empty() {
        cond = cond.add(Condition::any().add(contains(T::Tag, &search)).add(contains(T::Category, &search)));
    }
    let col = |c| Some(Sort::Col(c));
    let columns = [
        None,
        col(T::Id),
        col(T::SeqNum),
        col(T::Group),
        col(T::Tag),
        col(T::Category),
        col(T::Duration),
        col(T::AvgScore),
        col(T::AvgPlusmin),
        // A failed test is an error too
        Some(Sort::Opposite(T::Errors, T::Status)),
        col(T::Status),
    ];
    let page = table::page::<test::Entity, _>(q, &cx.req, cond, &columns, false).await?;
    Ok(page.json(J::List(page.rows.iter().map(tests_db::simple_json).collect())))
}

pub async fn job_tests(cx: Arc<Cx>, args: Args) -> Answer {
    let conn = cx.conn()?;
    Ok(Resp::json(tests_table(&cx, cx.q(&conn), args.id(0), args.id(1)).await?).never_cache())
}

pub async fn job_tables(cx: Arc<Cx>, args: Args) -> Answer {
    let conn = cx.conn()?;
    let q = cx.q(&conn);
    let job = get_job(q, args.id(0)).await?;
    Ok(Resp::json(cmps::tables(q, &[job.id], section(&args)).await?))
}

pub async fn job_groups(cx: Arc<Cx>, args: Args) -> Answer {
    let conn = cx.conn()?;
    let q = cx.q(&conn);
    let job = get_job(q, args.id(0)).await?;
    Ok(Resp::json(J::List(tests_db::groups_of_jobs(q, &[job.id]).await?)))
}

/// Changes some fields of a job, or its link to the regression
async fn job_patch(cx: &Cx, args: &Args) -> Answer {
    let Ok(data) = cx.req.json() else { return Ok(Resp::text(400, "Wrong json")) };
    if data.as_dict().is_some_and(|d| !d.has("job_id") && !d.has("link")) {
        let patch = async {
            let (data, id) = (cx.req.safe_object()?, args.id(0));
            tx!(cx, |q| {
                let Some(job) = q.get::<job_entity::Entity>(id).await? else { return Ok(None) };
                jobs_db::patch(q, &job, &data).await?;
                Ok(Some(job.id))
            })
        };
        return match patch.await {
            Ok(Some(id)) => Ok(Resp::json(obj! {"id" => id})),
            Ok(None) => Ok(Resp::message(404, format!("job {} doesn't exist", args.text(0)))),
            Err(e) => explained(Err(e)),
        };
    }
    let Some((id, link)) = data.as_dict().and_then(|d| Some((d.get("job_id")?, d.get("link")?.clone()))) else {
        return Ok(Resp::text(400, "Wrong data in json"));
    };
    let J::Int(id) = id else { return Ok(Resp::text(400, "'job_id' must be a number")) };
    let id = i64::try_from(*id).unwrap_or(i64::MAX);
    match tx!(cx, |q| jobs_db::change_regression_link(q, id, &link).await)? {
        Ok(()) => Ok(Resp::text(200, "OK")),
        Err(e) => Ok(Resp::text(400, e)),
    }
}

/// Delete only marks a job, and needs no login for now. The same for Restore, so that everybody can take it back
fn only_deletes(cx: &Cx) -> bool {
    cx.req.safe_object().is_ok_and(|data| data.0.len() == 1 && data.has("deleted"))
}

pub async fn job(cx: Arc<Cx>, args: Args) -> Answer {
    if !(cx.req.method == Method::PATCH && only_deletes(&cx)) {
        cx.needs_login(&[Method::PATCH, Method::PUT])?;
    }
    match cx.req.method {
        Method::PATCH => return job_patch(&cx, &args).await,
        Method::PUT | Method::GET | Method::DELETE => {}
        _ => return nothing(501),
    }
    let conn = cx.conn()?;
    let q = cx.q(&conn);
    let id = args.text(0);
    let Some(job) = q.get::<job_entity::Entity>(args.id(0)).await? else { return nothing(404) };
    if cx.req.method == Method::GET {
        let row = jobs_db::nested_json(&cx.app, q, &job).await?;
        let mut rows = server_log::add_log_errors(&cx.app, q, std::slice::from_ref(&job), vec![row]).await?;
        let mut row = rows.pop().unwrap_or_default();
        if let J::Dict(row) = &mut row {
            row.set("dashboards", dashboards_db::job_links(&cx, q, &job).await?);
        }
        return Ok(Resp::json(row));
    }
    if cx.req.method == Method::DELETE {
        tx!(cx, |q| jobs_db::delete(q, &job).await)?;
        cx.flash(SUCCESS, format!("job #{id} was deleted"));
        return nothing(200);
    }
    let data = match cx.req.safe_object() {
        Ok(data) => data,
        Err(e) => {
            let e = upload::explain(e)?;
            let is_type = cx.req.content_type() != "application/json";
            return Ok(Resp::text(400, if is_type { e } else { format!("unable to parse JSON data. Error : {e}") }));
        }
    };
    let saved = tx!(cx, |q| {
        q.lock_job_uuid(job.uuid, true).await?;
        // Another request could change it before the lock
        let job = q.get::<job_entity::Entity>(job.id.into()).await?.ok_or(Error::Http404)?;
        upload::update_job(q, job, &data).await
    });
    if let Err(e) = saved {
        return Ok(Resp::text(400, upload::explain(e)?));
    }
    cx.flash(SUCCESS, format!("job #{id} was successfully updated"));
    Ok(Resp::text(200, "OK"))
}

pub async fn job_log(cx: Arc<Cx>, args: Args) -> Answer {
    let conn = cx.conn()?;
    let q = cx.q(&conn);
    match jobs_db::by_ids(q, args.project, &[args.id(0)]).await?.first() {
        Some(job) => Ok(Resp::json(obj! {"tests" => results_db::test_log(&cx.app, q, job).await?})),
        None => Ok(Resp::message(404, format!("job {} doesn't exist", args.text(0)))),
    }
}

/// Like the upload of a job, it needs no login
pub async fn job_heartbeat(cx: Arc<Cx>, args: Args) -> Answer {
    if cx.req.method != Method::POST {
        return method_not_allowed(&cx);
    }
    let save = async {
        let (data, uuid) = (cx.req.object()?, upload::job_uuid(args.text(0))?);
        let conn = cx.conn()?;
        let q = cx.q(&conn);
        let Some(project) = q.get::<crate::entity::project::Entity>(args.project).await? else {
            return Ok(Resp::message(404, format!("project {} doesn't exist", args.project)));
        };
        let report = jobs_db::parse_heartbeat(&data)?;
        let running = report.is_alive.then_some(report.session);
        let mut saved = jobs_db::heartbeat(q, uuid, &report).await?;
        if saved.is_none() {
            saved = tx!(cx, |q| {
                if jobs_db::create_by_heartbeat(q, &project, uuid, &data, &report).await?.is_none() {
                    return Ok(None);
                }
                jobs_db::heartbeat(q, uuid, &report).await
            })?;
        }
        if let Some((id, true)) = saved {
            events::job_ended(&cx, id).await;
        }
        let id = saved.map(|(id, _)| id);
        let mut answer = obj! {"id" => id};
        if let (Some(id), Some(session), J::Dict(answer)) = (id, running, &mut answer)
            && let Some((what, by)) = jobs_db::asked(q, id, session).await?
        {
            answer.set(what, obj! {"by" => by});
        }
        Ok(Resp::json(answer))
    };
    explained(save.await)
}

/// The sizes of the parts for the dialog, then a file that is prepared in the background
pub async fn job_export(cx: Arc<Cx>, args: Args) -> Answer {
    let conn = cx.conn()?;
    let q = cx.q(&conn);
    let Some(job) = q.get::<job_entity::Entity>(args.id(0)).await? else {
        return Ok(Resp::message(404, format!("job #{} doesn't exist", args.text(0))));
    };
    match cx.req.method {
        Method::GET if cx.req.has("metrics").is_some() => Ok(Resp::json(export::metrics_size(&cx.app, q, &job).await?).never_cache()),
        Method::GET => Ok(Resp::json(export::sizes(&cx.app, q, &job).await?).never_cache()),
        Method::POST => explained(
            async {
                let parts = transfers::selected(&cx.req.safe_object()?, &export::PARTS)?;
                let new = transfers::New {
                    project: args.project,
                    filename: format!("{}.zip", jobs_db::filename(&job)),
                    title: String::new(),
                    expected: 0,
                    parts,
                };
                let transfer = transfers::add(&cx.app, cx.tenant, new)?;
                export::start(export::Worker::new(&cx), transfer.clone(), job.id);
                Ok(Resp::json(transfer.json()))
            }
            .await,
        ),
        _ => method_not_allowed(&cx),
    }
}

/// Like the upload of a job, it needs no login
pub async fn import_job(cx: Arc<Cx>, args: Args) -> Answer {
    if cx.req.method != Method::POST {
        return method_not_allowed(&cx);
    }
    explained(
        async {
            let data = cx.req.safe_object()?;
            let text =
                |key: &str, max: usize| py::cut(py::storable(data.get(key).and_then(J::as_str).unwrap_or("")).trim(), max).to_owned();
            let Some(size) = data.get("size").and_then(J::as_int).and_then(|n| u64::try_from(n).ok()).filter(|n| *n > 0) else {
                return Err(Error::Value("the file is empty".into()));
            };
            let max = cx.app.config.transfer_max_size;
            if size > max {
                return Ok(Resp::message(413, format!("The file is larger than {}", transfers::size(max))));
            }
            let new = transfers::New {
                project: args.project,
                filename: text("name", 255),
                title: text("title", 512),
                expected: size,
                parts: vec![],
            };
            Ok(Resp::json(transfers::add(&cx.app, cx.tenant, new)?.json()))
        }
        .await,
    )
}

pub async fn transfer(cx: Arc<Cx>, args: Args) -> Answer {
    let t = transfers::find(&cx, args.text(0))?;
    match cx.req.method {
        Method::GET => {}
        Method::DELETE => transfers::cancel(&cx.app, &t),
        Method::PUT => {
            let _one = t.writing.lock().await;
            let (phase, size) = {
                let state = t.state();
                (state.phase, state.size)
            };
            let offset = cx.req.get("offset").and_then(py::parse_int).and_then(|n| u64::try_from(n).ok());
            let end = offset.map(|n| n + cx.req.body.len() as u64);
            // The answer to the previous request was lost, and the browser has sent the same part again
            let is_known = end.is_some_and(|end| end <= size);
            if !is_known {
                if phase != Phase::Uploading || offset != Some(size) || end > Some(t.expected) {
                    return Ok(Resp::message(409, format!("a wrong part of the file: the server has {size} bytes of {}", t.expected)));
                }
                limits::heavy(|| t.write_at(&cx.req.body, size))?;
                if end == Some(t.expected) {
                    t.finish(Phase::Running, "");
                    import::start(export::Worker::new(&cx), t.clone(), import::grafana_base(&cx), false);
                }
            }
        }
        Method::POST => {
            if let Err(e) = cx.req.safe_object() {
                return explained(Err(e));
            }
            let is_waiting = {
                let mut state = t.state();
                let is_waiting = state.phase == Phase::Confirm;
                if is_waiting {
                    state.phase = Phase::Running;
                }
                is_waiting
            };
            if !is_waiting {
                return Ok(Resp::message(409, "the import does not wait for an answer"));
            }
            import::start(export::Worker::new(&cx), t.clone(), import::grafana_base(&cx), true);
        }
        _ => return method_not_allowed(&cx),
    }
    Ok(Resp::json(t.json()).never_cache())
}

pub async fn transfer_file(cx: Arc<Cx>, args: Args) -> Answer {
    let t = transfers::find(&cx, args.text(0))?;
    if t.expected > 0 || t.state().phase != Phase::Done {
        return Ok(Resp::message(409, "the file is not ready"));
    }
    Ok(t.content().never_cache())
}

/// Asks the client of a running job to end its suite. It needs no login for now
pub async fn job_stop(cx: Arc<Cx>, args: Args) -> Answer {
    ask_client(cx, args, Ask::Stop).await
}

/// The client waits before its next test, until the job is resumed
pub async fn job_pause(cx: Arc<Cx>, args: Args) -> Answer {
    ask_client(cx, args, Ask::Pause).await
}

pub async fn job_resume(cx: Arc<Cx>, args: Args) -> Answer {
    ask_client(cx, args, Ask::Resume).await
}

#[derive(Clone, Copy)]
enum Ask {
    Stop,
    Pause,
    Resume,
}

async fn ask_client(cx: Arc<Cx>, args: Args, ask: Ask) -> Answer {
    if cx.req.method != Method::POST {
        return method_not_allowed(&cx);
    }
    if !matches!(ask, Ask::Stop) {
        cx.needs_login(&[Method::POST])?;
    }
    let conn = cx.conn()?;
    let Some(job) = cx.q(&conn).get::<job_entity::Entity>(args.id(0)).await?.filter(|j| !j.deleted) else {
        return Ok(Resp::message(404, format!("job #{} doesn't exist", args.text(0))));
    };
    let by = cx.user.as_ref().map_or_else(|| "somebody".to_owned(), |u| u.name.clone());
    let id = job.id;
    // A client that reports ends the job itself
    let ends = matches!(ask, Ask::Stop) && jobs_db::status(&job).name == jobs_db::STALE;
    let done = tx!(cx, |q| match ask {
        Ask::Stop => jobs_db::stop(q, &job, &by).await,
        Ask::Pause => jobs_db::pause(q, &job, &by, true).await,
        Ask::Resume => jobs_db::pause(q, &job, &by, false).await,
    })?;
    match done {
        Ok(()) => {
            if ends {
                events::job_ended(&cx, id).await;
            }
            Ok(Resp::json(obj! {"id" => id}))
        }
        Err(why) => Ok(Resp::message(409, why)),
    }
}

/// Adds or updates some tests of a job. Like the upload of a job, it needs no login
pub async fn job_patch_tests(cx: Arc<Cx>, args: Args) -> Answer {
    if cx.req.method != Method::PATCH {
        return method_not_allowed(&cx);
    }
    let project = args.project;
    let save = async {
        let (data, uuid) = (cx.req.object()?, upload::job_uuid(args.text(0))?);
        match tx!(cx, |q| jobs_db::patch_tests(q, project, uuid, &data).await)? {
            Some(id) => Ok(Resp::json(obj! {"id" => id})),
            None => Ok(Resp::message(404, format!("job {uuid} doesn't exist in project {project}"))),
        }
    };
    explained(save.await)
}

/// A launcher takes the lock of its host or of its suite before it starts the tests, and releases it in the end.
/// Like the upload of a job, it needs no login
pub async fn job_lock(cx: Arc<Cx>, args: Args) -> Answer {
    if ![Method::POST, Method::DELETE].contains(&cx.req.method) {
        return method_not_allowed(&cx);
    }
    let change = async {
        let uuid = upload::job_uuid(args.text(0))?;
        if cx.req.method == Method::DELETE {
            let released = tx!(cx, |q| run_lock::release(q, uuid).await)?;
            return Ok(Resp::json(obj! {"released" => released as i64}));
        }
        let ask = run_lock::parse(&cx.req.object()?)?;
        let conn = cx.conn()?;
        // The first heartbeat creates the job, so a job that asks for a lock is there already
        let Some(job) = jobs_db::by_uuid(cx.q(&conn), uuid).await?.filter(|j| i64::from(j.project_id) == args.project) else {
            return Ok(Resp::message(404, format!("job {uuid} doesn't exist in project {}", args.project)));
        };
        Ok(Resp::json(tx!(cx, |q| run_lock::acquire(q, &job, &ask).await)?))
    };
    explained(change.await)
}

/// A running client adds what its launcher has printed. Like the upload of a job, it needs no login
pub async fn job_output_append(cx: Arc<Cx>, args: Args) -> Answer {
    if cx.req.method != Method::POST {
        return method_not_allowed(&cx);
    }
    let save = async {
        let (data, uuid) = (cx.req.object()?, upload::job_uuid(args.text(0))?);
        let missing = || Ok(Resp::message(404, format!("job {uuid} doesn't exist in project {}", args.project)));
        let conn = cx.conn()?;
        if jobs_db::by_uuid(cx.q(&conn), uuid).await?.is_none_or(|j| i64::from(j.project_id) != args.project) {
            return missing();
        }
        let chunks = output::parse(&data)?;
        let max_chars = cx.app.config.job_output_max_chars;
        match tx!(cx, |q| output::append(q, uuid, chunks, max_chars).await)? {
            Some(ret) => Ok(Resp::json(ret)),
            None => missing(),
        }
    };
    explained(save.await)
}

pub async fn job_output(cx: Arc<Cx>, args: Args) -> Answer {
    let conn = cx.conn()?;
    let q = cx.q(&conn);
    let Some(job) = jobs_db::by_ids(q, args.project, &[args.id(0)]).await?.pop() else {
        return Ok(Resp::message(404, format!("job {} doesn't exist", args.text(0))));
    };
    let stream = cx.req.has("stream").map(str::to_owned);
    if stream.as_deref().is_some_and(|s| !output::STREAMS.contains(&s)) {
        return Ok(Resp::message(400, format!("'stream' must be one of: {}", output::STREAMS.join(", "))));
    }
    if cx.req.has("download").is_some() {
        let name = format!("attachment; filename=\"job-{}-{}.txt\"", args.text(0), stream.as_deref().unwrap_or("output"));
        // It can be too big to keep the whole text in the memory
        let parts = futures_util::stream::try_unfold((cx.clone(), stream, -1), move |(cx, stream, after)| async move {
            let part = async {
                let conn = cx.conn()?;
                output::texts(cx.q(&conn), job.id, stream.as_deref(), after).await
            };
            match part.await {
                Ok(part) => Ok(part.map(|(text, last)| (text, (cx, stream, last)))),
                Err(e) => Err(std::io::Error::other(e.to_string())),
            }
        });
        let mut resp = Resp::new(200, "text/plain; charset=utf-8", "").with(header::CONTENT_DISPOSITION, &name);
        resp.size = None;
        resp.body = sync_wrapper::SyncWrapper::new(axum::body::Body::from_stream(parts));
        return Ok(resp);
    }
    let number = |key: &str, default: i64| cx.req.get(key).map_or(Some(default), py::parse_int);
    let (Some(after), Some(tail)) = (number("after", -1), number("tail", 0)) else {
        return Ok(Resp::message(400, "'after' and 'tail' must be numbers"));
    };
    Ok(Resp::json(output::read(q, job.id, after, tail, cx.app.config.job_output_max_chars).await?))
}

pub async fn job_usage(cx: Arc<Cx>, args: Args) -> Answer {
    let conn = cx.conn()?;
    let q = cx.q(&conn);
    let Some(job) = jobs_db::by_ids(q, args.project, &[args.id(0)]).await?.pop() else {
        return Ok(Resp::message(404, format!("job {} doesn't exist", args.text(0))));
    };
    // ?tests=1,2,3: the load during these tests, and not over the time of the job
    if cx.req.get("tests").is_some() {
        let Ok(ids) = cx.req.ids("tests", usage::MAX_TESTS) else {
            return Ok(Resp::message(400, "'tests' must be a list of numbers"));
        };
        return Ok(Resp::json(usage::tests_usage(&cx.app, q, &job, &ids).await?));
    }
    Ok(Resp::json(usage::job_usage(&cx.app, q, &job).await?))
}

pub async fn job_configs(cx: Arc<Cx>, args: Args) -> Answer {
    let conn = cx.conn()?;
    let q = cx.q(&conn);
    let Some(job) = jobs_db::by_ids(q, args.project, &[args.id(0)]).await?.pop() else {
        return Ok(Resp::message(404, format!("job {} doesn't exist", args.text(0))));
    };
    Ok(Resp::json(crate::profiles::configs_json(q, job.id).await?))
}

/// ?jobs=1,2,3: what differs between these jobs in their three profiles
pub async fn profiles(cx: Arc<Cx>, args: Args) -> Answer {
    const MAX_JOBS: usize = 20;
    let Ok(ids) = cx.req.ids("jobs", MAX_JOBS) else {
        return Ok(Resp::message(400, format!("'jobs' must be a list of at most {MAX_JOBS} numbers")));
    };
    let conn = cx.conn()?;
    let q = cx.q(&conn);
    let jobs = jobs_db::by_ids(q, args.project, &ids).await?;
    if jobs.len() != ids.len() || jobs.len() < 2 {
        return Ok(Resp::message(404, "give at least two jobs of this project"));
    }
    Ok(Resp::json(crate::profiles::compare(&cx.app, q, &jobs).await?))
}

/// What a page needs to read the ends of the jobs from the event broker. `browser` is a random UUID that the browser keeps: the
/// broker must tell the visitors without a login from each other
pub async fn event_token(cx: Arc<Cx>, _: Args) -> Answer {
    if cx.req.method != Method::POST {
        return method_not_allowed(&cx);
    }
    let data = cx.req.safe_object()?;
    let Some(browser) = data.get("browser").and_then(J::as_str).and_then(crate::py::valid_uuid) else {
        return Ok(Resp::message(400, "'browser' must be a UUID"));
    };
    let owner = cx.user.as_ref().map_or_else(|| "visitor".to_owned(), |u| format!("user:{}", u.name));
    let subject = uuid::Uuid::new_v5(&cx.tenant, format!("page:{owner}:{browser}").as_bytes());
    let token = page_token::create(&cx.app.config.secret_key, subject, cx.tenant)?;
    let answer = obj! {"token" => token, "lifetime" => page_token::LIFETIME, "topic" => events::TOPIC, "type" => events::JOB_ENDED};
    Ok(Resp::json(answer).never_cache())
}

/// The status of the jobs ?ids=1,2,3 and the id of the newest job, for the pages that refresh themselves
pub async fn job_status(cx: Arc<Cx>, args: Args) -> Answer {
    use job_entity::Column as C;
    let Ok(ids) = cx.req.ids("ids", 1000) else { return Ok(Resp::message(400, "'ids' must be a list of numbers")) };
    let conn = cx.conn()?;
    let q = cx.q(&conn);
    let mut cond = all_of().add(C::Deleted.eq(false));
    if args.project != 0 {
        cond = cond.add(C::ProjectId.eq(int4(args.project)));
    }
    let newest: Vec<(Option<i32>,)> = q.columns::<job_entity::Entity, _>(cond.clone(), |s| s.column_as(C::Id.max(), "newest")).await?;
    let newest = newest.first().and_then(|r| r.0).unwrap_or(0);
    // The jobs that run now, for the menu. A job that does not report is stale, it does not count
    let alive = py::now() - chrono::Duration::seconds(jobs_db::STALE_SEC);
    let running = q.count::<job_entity::Entity>(cond.clone().add(C::Status.is_in(jobs_db::BEGUN)).add(C::Heartbeat.gt(alive))).await?;
    let waiting = q.count::<job_entity::Entity>(cond.add(C::Status.eq(jobs_db::WAITING)).add(C::Heartbeat.gt(alive))).await?;
    // A comparison can have jobs of several projects
    let cond = all_of().add(C::Deleted.eq(false)).add(is_any(C::Id, ids.into_iter().map(int4)));
    let list = q.all::<job_entity::Entity>(cond, &[(C::Id, Order::Asc)]).await?;
    let rows = list.iter().map(jobs_db::changes_json).collect();
    let rows = server_log::add_log_errors(&cx.app, q, &list, rows).await?;
    Ok(Resp::json(obj! {"newest" => newest, "running" => running as i64, "waiting" => waiting as i64, "jobs" => J::List(rows)}))
}

/// What the list of jobs can be filtered by: the suites, and the first nodes of the environments, of all jobs of the project.
/// With many jobs a new suite is here in a minute
async fn job_filters<R: DBRunner>(cx: &Cx, q: Q<'_, R>, project: i64, is_big: bool) -> Res<J> {
    use job_entity::Column as C;
    static FILTERS: table::Remembered<J> = table::Remembered::new();
    let key = format!("{project} {} {:?}", q.tenant, q.scope);
    if let Some(filters) = FILTERS.get(&key).filter(|_| is_big) {
        return Ok(filters);
    }
    let mut cond = all_of().add(C::Deleted.eq(false));
    if project != 0 {
        cond = cond.add(C::ProjectId.eq(int4(project)));
    }
    let nodes = all_of()
        .add(env_node::Column::ParentId.is_null())
        .add(in_select(env_node::Column::JobId, q.select::<job_entity::Entity>(C::Id, cond.clone())));
    let suites = q.columns::<job_entity::Entity, (String,)>(cond, |s| s.column(C::SuiteName).distinct()).await?;
    let envs = q.columns::<env_node::Entity, (String,)>(nodes, |s| s.column(env_node::Column::Name).distinct()).await?;
    let sorted = |list: Vec<(String,)>| {
        let mut list: Vec<String> = list.into_iter().map(|r| r.0).filter(|name| !name.is_empty()).collect();
        list.sort_by_cached_key(|name| (name.to_lowercase(), name.clone()));
        list
    };
    let envs: Vec<J> = sorted(envs).iter().map(|name| obj! {"name" => name, "display_name" => cx.app.display_name(name)}).collect();
    let filters = obj! {"suites" => sorted(suites), "envs" => envs};
    FILTERS.set(key, is_big.then(|| filters.clone()));
    Ok(filters)
}

async fn jobs_table<R: DBRunner>(cx: &Cx, q: Q<'_, R>, project: i64) -> Res<J> {
    use job_entity::Column as C;
    let req = &cx.req;
    let mut cond = all_of();
    let search = req.text("search[value]");
    if !search.is_empty() {
        cond = cond.add(Condition::any().add(contains(C::Title, &search)).add(contains(C::SuiteVer, &search)));
    }
    let with_nodes = |c: Condition| in_select(C::Id, q.select::<env_node::Entity>(env_node::Column::JobId, c));
    // All words must be in the job
    for word in req.text("q").split_whitespace().take(10) {
        let node = Condition::any().add(contains(env_node::Column::Name, word)).add(contains(env_node::Column::Params, word));
        let mut any = Condition::any();
        for col in [C::Title, C::SuiteName, C::SuiteVer, C::ProductName, C::ProductVer] {
            any = any.add(contains(col, word));
        }
        any = any.add(with_nodes(all_of().add(env_node::Column::ParentId.is_null()).add(node)));
        if let Some(id) = problems_db::number(word) {
            any = any.add(C::Id.eq(id));
        }
        cond = cond.add(any);
    }
    if req.get("host").is_some() {
        cond = cond.add(with_nodes(all_of().add(env_node::Column::HwNodeId.is_in(req.ids("host", 1)?.into_iter().map(int4)))));
    }
    if req.get("ids").is_some() {
        cond = cond.add(C::Id.is_in(req.ids("ids", 50)?.into_iter().map(int4)));
    }
    if req.get("suite").is_some() {
        cond = cond.add(C::SuiteName.eq(req.text("suite")));
    }
    if req.get("env").is_some() {
        let first = env_node::Column::Name.eq(req.text("env"));
        cond = cond.add(with_nodes(all_of().add(env_node::Column::ParentId.is_null()).add(first)));
    }
    if req.has("with_tests").is_some() {
        cond = cond.add(C::TestsTotal.gt(0));
    }
    if project != 0 {
        cond = cond.add(C::ProjectId.eq(int4(project)));
    }
    cond = cond.add(C::Deleted.eq(false));

    // A job without a reported status is shown as completed, sort it so
    let shown = CaseStatement::new().case(C::Status.eq(""), jobs_db::COMPLETED).finally(Expr::col(C::Status.as_column_ref()));
    let mut first_host = q.select::<env_node::Entity>(env_node::Column::Name, all_of().add(env_node::Column::ParentId.is_null()));
    first_host
        .and_where(Expr::col(env_node::Column::JobId.as_column_ref()).equals(C::Id.as_column_ref()))
        .order_by(env_node::Column::Id.as_column_ref(), Order::Asc)
        .limit(1);
    let first_host = SimpleExpr::SubQuery(None, Box::new(first_host.into()));
    let col = |c| Some(Sort::Col(c));
    let columns = [
        None,
        col(C::Id),
        Some(Sort::Exprs(vec![shown.into(), Expr::col(C::Heartbeat.as_column_ref())])),
        col(C::End),
        col(C::ProjectId),
        Some(Sort::Exprs(vec![first_host])),
        col(C::ProductName),
        col(C::ProductVer),
        col(C::Title),
        col(C::SuiteVer),
        col(C::Duration),
        col(C::TestsTotal),
        col(C::TestsCompleted),
        col(C::TestsErrors),
        col(C::TestcasesTotal),
        col(C::TestcasesErrors),
    ];
    let page = table::page::<job_entity::Entity, _>(q, req, cond, &columns, false).await?;
    let related = jobs_db::Related::load(q, page.rows.iter()).await?;
    let mut rows: Vec<J> = page.rows.iter().map(|j| jobs_db::simple_json(&cx.app, j, &related)).collect();
    if req.has("with_logs").is_some() {
        rows = server_log::add_log_errors(&cx.app, q, &page.rows, rows).await?;
    }
    let mut json = page.json(J::List(rows));
    if req.has("with_filters").is_some()
        && let J::Dict(d) = &mut json
    {
        d.set("filters", job_filters(cx, q, project, page.is_big()).await?);
    }
    Ok(json)
}

pub async fn jobs(cx: Arc<Cx>, args: Args) -> Answer {
    if cx.req.method == Method::POST {
        return Ok(upload::text_answer(upload::job(&cx, &cx.req.body, "", None).await?));
    }
    let conn = cx.conn()?;
    Ok(Resp::json(jobs_table(&cx, cx.q(&conn), args.project).await?).never_cache())
}

// Hosts ###

pub async fn host(cx: Arc<Cx>, args: Args) -> Answer {
    let conn = cx.conn()?;
    match cx.q(&conn).get::<host::Entity>(args.id(0)).await? {
        Some(h) => Ok(Resp::json(hosts_db::nested_json(&h))),
        None => nothing(200),
    }
}

pub async fn hosts(cx: Arc<Cx>, args: Args) -> Answer {
    let conn = cx.conn()?;
    let q = cx.q(&conn);
    if cx.req.method != Method::POST {
        return match hosts_db::table(q, args.project, &cx.req).await {
            Ok(page) => Ok(Resp::json(page.json(J::List(page.rows.iter().map(hosts_db::simple_json).collect()))).never_cache()),
            Err(Error::Value(_)) => Ok(Resp::text(400, "bad request")),
            Err(e) => Err(e),
        };
    }
    // Like the upload of a job, it needs no login
    let Some(project) = q.get::<crate::entity::project::Entity>(args.project).await? else {
        return Ok(Resp::message(404, format!("project {} doesn't exist", args.project)));
    };
    let register = async {
        let data = cx.req.object()?;
        let (id, created) = tx!(cx, |q| hosts_db::register(q, &project, &data).await)?;
        tracing::info!("host {id} has been {}", if created { "registered" } else { "updated" });
        Ok(Resp::json(obj! {"id" => id, "created" => created}))
    };
    explained(register.await)
}

fn no_booking() -> Answer {
    Ok(Resp::message(404, "The bookings of the hosts are turned off on this server, see 'host_booking' in its settings"))
}

/// Creates or changes a lock
async fn save_lock(cx: &Cx, lock: Option<lock_entity::Model>) -> Answer {
    let data = match cx.req.json() {
        Ok(data) => data,
        Err(e) => return Ok(Resp::text(400, format!("unable to parse JSON data. Error : {e}"))),
    };
    let change = match locks_db::parse(&data) {
        Ok(change) => change,
        Err(e) => return Ok(Resp::text(400, upload::explain(e)?)),
    };
    let what = if lock.is_some() { "updated" } else { "set" };
    let id = tx!(cx, |q| locks_db::update(q, lock, &change).await)?;
    tracing::info!("{} has {what} a lock {id}", cx.user.as_ref().map_or("", |u| &u.name));
    Ok(Resp::text(200, "OK"))
}

pub async fn lock(cx: Arc<Cx>, args: Args) -> Answer {
    if !cx.app.has_booking() {
        return no_booking();
    }
    let conn = cx.conn()?;
    let q = cx.q(&conn);
    let Some(lock) = q.get::<lock_entity::Entity>(args.id(0)).await? else { return Ok(Resp::text(404, "")) };
    let method = &cx.req.method;
    if [Method::PUT, Method::DELETE].contains(method) && cx.user.is_none() {
        return Ok(Resp::text(401, ""));
    }
    if method == Method::DELETE {
        let id = lock.id;
        tx!(cx, |q| locks_db::unlock(q, lock).await)?;
        tracing::info!("{} has deleted a lock {id}", cx.user.as_ref().map_or("", |u| &u.name));
        return Ok(Resp::text(200, "OK"));
    }
    if method == Method::PUT {
        if cx.req.content_type() != "application/json" {
            return Ok(Resp::text(400, "content_type must be 'application/json'"));
        }
        return save_lock(&cx, Some(lock)).await;
    }
    Ok(Resp::json(locks_db::nested_json(q, &lock).await?))
}

pub async fn locks_timeline(cx: Arc<Cx>, args: Args) -> Answer {
    if !cx.app.has_booking() {
        return no_booking();
    }
    let conn = cx.conn()?;
    Ok(Resp::json(locks_db::timeline(cx.q(&conn), args.project).await?))
}

pub async fn locks(cx: Arc<Cx>, _: Args) -> Answer {
    if !cx.app.has_booking() {
        return no_booking();
    }
    match cx.req.method {
        Method::POST if cx.user.is_none() => Ok(Resp::text(401, "")),
        Method::POST => save_lock(&cx, None).await,
        Method::GET => {
            let conn = cx.conn()?;
            let (page, rows) = locks_db::table(cx.q(&conn), &cx.req).await?;
            Ok(Resp::json(page.json(rows)).never_cache())
        }
        _ => Ok(Resp::text(400, "")),
    }
}

// Artifacts ###

pub async fn artifacts(cx: Arc<Cx>, args: Args) -> Answer {
    if cx.app.artifacts_dir().is_none() {
        return Ok(Resp::message(501, NO_ARTIFACTS));
    }
    if cx.req.method != Method::GET {
        return method_not_allowed(&cx);
    }
    let number = |key: &str, default: i64| cx.req.get(key).map_or(Some(default), py::parse_int);
    let (Some(start), Some(length)) = (number("start", 0), number("length", 10)) else {
        return suspicious("start and length must be integer");
    };
    let (Ok(start), Ok(length)) = (u64::try_from(start), u64::try_from(length)) else {
        return suspicious("start and length must not be negative");
    };
    let conn = cx.conn()?;
    Ok(Resp::json(artifacts_db::page(cx.q(&conn), args.project, start, length).await?))
}

pub async fn artifact(cx: Arc<Cx>, args: Args) -> Answer {
    cx.needs_login(&[Method::PATCH, Method::DELETE])?;
    let uuid = args.text(0).to_lowercase();
    let Some(uuid) = py::valid_uuid(&uuid) else { return Ok(Resp::message(400, format!("Invalid artifact UUID {uuid}"))) };
    if cx.app.artifacts_dir().is_none() {
        return Ok(Resp::message(501, NO_ARTIFACTS));
    }
    let conn = cx.conn()?;
    let q = cx.q(&conn);
    let found = artifacts_db::by_uuid(q, uuid).await?;
    if cx.req.method == Method::POST {
        let mut form = Form::read(&cx.req).await?;
        let file = form.file("file").map(|f| f.data);
        let is_upload = file.is_some() || !form.files.is_empty();
        let model = found.unwrap_or_else(|| artifacts_db::new(uuid));
        let (saved, resp) = artifacts_db::update(&cx, model, &form.fields, file, is_upload).await?;
        // The file is already saved, so the client must not send it again because of what goes next
        let after = if saved.kind.is_empty() {
            let conn = cx.conn()?;
            server_log::on_upload(&cx.app, cx.q(&conn), &saved).await
        } else {
            artifacts_db::gc_logs(&cx).await
        };
        if let Err(e) = after {
            tracing::warn!("after the upload of the artifact {uuid}: {e}");
        }
        return Ok(resp);
    }
    let Some(found) = found else { return Ok(Resp::message(404, format!("Artifact with UUID {uuid} is not found"))) };
    match cx.req.method {
        Method::PATCH => match cx.req.safe_object() {
            Ok(data) => Ok(artifacts_db::update(&cx, found, &data, None, false).await?.1),
            Err(e) => explained(Err(e)),
        },
        Method::DELETE => artifacts_db::delete(&cx.app, q, &found).await,
        Method::GET => match artifacts_db::json(q, &[found]).await? {
            J::List(mut l) => Ok(Resp::json(l.pop().unwrap_or_default())),
            j => Ok(Resp::json(j)),
        },
        _ => method_not_allowed(&cx),
    }
}

pub async fn artifact_content(cx: Arc<Cx>, args: Args) -> Answer {
    if cx.app.artifacts_dir().is_none() {
        return Ok(Resp::message(501, NO_ARTIFACTS));
    }
    let uuid = args.text(0).to_lowercase();
    let Some(uuid) = py::valid_uuid(&uuid) else { return Ok(Resp::message(400, format!("Invalid artifact content UUID {uuid}"))) };
    let conn = cx.conn()?;
    match artifacts_db::by_uuid(cx.q(&conn), uuid).await? {
        Some(a) => artifacts_db::content(&cx.app, &a).await,
        None => Ok(Resp::message(404, format!("Artifact with UUID {uuid} is not found"))),
    }
}

// Results ###

/// All results of the jobs ?jobs=1,2,3 side by side. ?comparison=1 is for the links to Grafana
pub async fn results(cx: Arc<Cx>, _: Args) -> Answer {
    let conn = cx.conn()?;
    let q = cx.q(&conn);
    let list = jobs_db::by_ids(q, 0, &cx.req.ids("jobs", 50)?).await?; // a comparison can have jobs of several projects
    let cmp = match cx.req.id("comparison")? {
        Some(id) => q.get::<cmp_entity::Entity>(id).await?,
        None => None,
    };
    // Grafana knows only the saved jobs. The user can look at other ones before saving
    let saved = match &cmp {
        Some(cmp) => {
            let ids = cmps::job_ids(q, std::slice::from_ref(cmp)).await?.remove(&cmp.id).unwrap_or_default();
            if ids.iter().eq(list.iter().map(|j| &j.id)) { cmp.id } else { 0 }
        }
        None => 0,
    };
    let mut ret = results_db::json(&cx.app, q, &list, saved).await?;
    if let (Some(cmp), J::Dict(ret)) = (&cmp, &mut ret) {
        let filter = if saved == 0 { String::new() } else { grafana::comparison_filter(cmp.id, &list) };
        ret.set("dashboards", dashboards_db::comparison_links(&cx, q, &list, &filter).await?);
    }
    Ok(Resp::json(ret))
}

/// The scores of the same tests as ?tests=1,2,3 in the latest jobs, and in ?jobs=1,2
pub async fn history(cx: Arc<Cx>, _: Args) -> Answer {
    let conn = cx.conn()?;
    Ok(Resp::json(results_db::history(cx.q(&conn), &cx.req.ids("tests", 50)?, &cx.req.ids("jobs", 50)?).await?))
}

// Dashboards ###

/// GET: the dashboards of Grafana that the suites have uploaded. They belong to all projects.
/// POST: `{"dashboard": <the JSON of a dashboard>}`, a suite uploads it at every start, see `dashboards.rs`
pub async fn dashboards(cx: Arc<Cx>, _: Args) -> Answer {
    let conn = cx.conn()?;
    let q = cx.q(&conn);
    if cx.req.method == Method::GET {
        let list = dashboards_db::all(q).await?;
        return Ok(Resp::json(obj! {"dashboards" => list.iter().map(|d| J::from(dashboards_db::json(&cx.app, d))).collect::<Vec<_>>()}));
    }
    if cx.req.method != Method::POST {
        return method_not_allowed(&cx);
    }
    // Like the upload of a job, it needs no login
    let save = async {
        let data = cx.req.safe_object()?;
        let new = dashboards_db::parse(data.get("dashboard").unwrap_or(&J::Null))?;
        let (mut dashboard, changed) = tx!(cx, |q| dashboards_db::save(q, new).await)?;
        dashboards_db::push(&cx.app, q, &mut dashboard).await?;
        let mut ret = dashboards_db::json(&cx.app, &dashboard);
        ret.set("changed", changed);
        Ok(Resp::json(ret))
    };
    explained(save.await)
}

pub async fn dashboard(cx: Arc<Cx>, args: Args) -> Answer {
    cx.needs_login(&[Method::DELETE])?;
    let conn = cx.conn()?;
    let q = cx.q(&conn);
    let uid = args.text(0);
    let Some(dashboard) = dashboards_db::by_uid(q, uid).await? else {
        return Ok(Resp::message(404, format!("dashboard '{uid}' doesn't exist")));
    };
    match cx.req.method {
        Method::GET => {
            let mut ret = dashboards_db::json(&cx.app, &dashboard);
            ret.set("dashboard", py::loads(dashboard.content.as_bytes())?);
            Ok(Resp::json(ret))
        }
        Method::DELETE => {
            q.delete::<crate::entity::dashboard::Entity>(all_of().add(crate::entity::dashboard::Column::Id.eq(dashboard.id))).await?;
            dashboards_db::remove(&cx.app, &[dashboard]).await;
            Ok(Resp::json(obj! {"uid" => uid}))
        }
        _ => method_not_allowed(&cx),
    }
}

// Charts ###

/// ?job=1 also returns the settings of this job
pub async fn chart_settings(cx: Arc<Cx>, args: Args) -> Answer {
    let job = match cx.req.method {
        Method::GET => cx.req.id("job")?,
        Method::PATCH => {
            let Some(user) = &cx.user else { return Ok(login_required()) };
            let save = async {
                let change = charts::Change::parse(&cx.req.safe_object()?)?;
                let conn = cx.conn()?;
                if let (charts::Scope::Job, Some(id)) = (change.scope, change.job)
                    && jobs_db::by_ids(cx.q(&conn), args.project, &[id]).await?.is_empty()
                {
                    return Ok(Resp::message(404, format!("job {id} doesn't exist")));
                }
                let job = change.job;
                let user = user.clone();
                tx!(cx, |q| charts::save(q, &user, change).await)?;
                Ok(Resp::json(charts::settings(cx.q(&conn), cx.user.as_ref(), job).await?).never_cache())
            };
            return explained(save.await);
        }
        _ => return method_not_allowed(&cx),
    };
    let conn = cx.conn()?;
    Ok(Resp::json(charts::settings(cx.q(&conn), cx.user.as_ref(), job).await?).never_cache())
}

// Notes ###

async fn save_note(cx: &Cx, id: Option<i32>, project: i64) -> Answer {
    let author = cx.user.as_ref().map_or("", |u| &u.name).to_owned();
    let save = async {
        let data = cx.req.safe_object()?;
        let json = tx!(cx, |q| {
            let id = match id {
                Some(id) => notes_db::change(q, id, &data).await?,
                None => notes_db::add(q, project, &author, &data).await?,
            };
            notes_db::one_json(q, id).await
        })?;
        Ok(Resp::json(json))
    };
    explained(save.await)
}

pub async fn notes(cx: Arc<Cx>, args: Args) -> Answer {
    match cx.req.method {
        Method::POST => save_note(&cx, None, args.project).await,
        Method::GET => {
            let conn = cx.conn()?;
            Ok(Resp::json(notes_db::page(cx.q(&conn), args.project, &cx.req).await?))
        }
        _ => method_not_allowed(&cx),
    }
}

/// Everybody can leave a note, like a problem. To change or to delete one needs a user
pub async fn note(cx: Arc<Cx>, args: Args) -> Answer {
    if [Method::PATCH, Method::DELETE].contains(&cx.req.method) && cx.user.is_none() {
        return Ok(login_required());
    }
    let id = {
        let conn = cx.conn()?;
        let q = cx.q(&conn);
        let Some(note) = notes_db::get(q, args.project, args.id(0)).await? else {
            return Ok(Resp::message(404, format!("note {} doesn't exist", args.text(0))));
        };
        match cx.req.method {
            Method::GET => return Ok(Resp::json(notes_db::one_json(q, note.id).await?)),
            Method::DELETE => {
                notes_db::delete(q, note.id).await?;
                return Ok(Resp::json(obj! {"id" => note.id, "deleted" => true}));
            }
            Method::PATCH => note.id,
            _ => return method_not_allowed(&cx),
        }
    };
    save_note(&cx, Some(id), args.project).await
}

// Problems ###

async fn save_problem(cx: &Cx, id: Option<i32>, project: i32) -> Answer {
    let author = cx.user.as_ref().map_or("", |u| &u.name).to_owned();
    let save = async {
        let mut data = cx.req.safe_object()?;
        if id.is_none() && data.get("title").is_none() {
            // A button of the page sends only the results, and the verdict says what is wrong
            let tests = problems_db::tests_of(&data)?;
            let conn = cx.conn()?;
            if let Some((title, description)) = crate::suites::describe(&cx.app, cx.q(&conn), &tests).await? {
                data.set("title", title);
                if data.get("description").is_none() {
                    data.set("description", description);
                }
            }
        }
        let json = tx!(cx, |q| {
            let id = problems_db::update(q, id, project, &author, &data).await?;
            problems_db::one_json(q, id).await
        })?;
        Ok(Resp::json(json))
    };
    explained(save.await)
}

pub async fn problems(cx: Arc<Cx>, args: Args) -> Answer {
    let conn = cx.conn()?;
    let q = cx.q(&conn);
    match cx.req.method {
        Method::POST => {
            let Some(project) = cmps::project_of(q, args.project).await? else {
                return Ok(Resp::message(404, format!("project {} doesn't exist", args.project)));
            };
            save_problem(&cx, None, project).await
        }
        Method::GET => Ok(Resp::json(problems_db::page(q, args.project, &cx.req).await?)),
        _ => method_not_allowed(&cx),
    }
}

pub async fn problem(cx: Arc<Cx>, args: Args) -> Answer {
    if [Method::PATCH, Method::DELETE].contains(&cx.req.method) && cx.user.is_none() {
        return Ok(login_required());
    }
    let conn = cx.conn()?;
    let q = cx.q(&conn);
    let Some(p) = problems_db::get(q, args.project, args.id(0)).await? else {
        return Ok(Resp::message(404, format!("problem {} doesn't exist", args.text(0))));
    };
    match cx.req.method {
        Method::GET => Ok(Resp::json(problems_db::one_json(q, p.id).await?)),
        Method::PATCH => save_problem(&cx, Some(p.id), p.project_id).await,
        Method::DELETE => {
            let id = p.id;
            let is_ignored = tx!(cx, |q| problems_db::delete(q, &p).await)?;
            Ok(Resp::json(obj! {"id" => id, "deleted" => true, "ignored" => is_ignored}))
        }
        _ => method_not_allowed(&cx),
    }
}
