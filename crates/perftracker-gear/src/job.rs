use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::LazyLock;

use chrono::Duration;
use regex::Regex;
use sea_orm::{ColumnTrait, IntoActiveModel, Order, QuerySelect};
use toolkit_db::secure::DBRunner;

use crate::app::App;
use crate::db::{NotSet, Q, Set, all_of, int4};
use crate::dbtypes::Uuid;
use crate::entity::job::{ActiveModel, Column, Entity, Model};
use crate::entity::{env_node, project, regression, test as test_entity};
use crate::error::{Error, Res, suspicious};
use crate::limits::heavy;
use crate::py::{self, Dict, J, Parsed, PtJson, Time, time_drf};
use crate::test::{self, Counters, Unique};
use crate::{artifact, dashboards, env_node as env, obj, project as projects, regression as regr};

/// A running client reports every 5 seconds. A job without reports for this time is stale: killed, frozen or disconnected
pub const STALE_SEC: i64 = 15;

pub const RUNNING: &str = "RUNNING";
/// The suite has done its work, some of the tests can be failed
pub const COMPLETED: &str = "COMPLETED";
/// The suite has crashed
pub const ABORTED: &str = "ABORTED";
/// The suite has been stopped: Ctrl+C, SIGTERM, ...
pub const CANCELLED: &str = "CANCELLED";
/// The suite waits for the lock of its host or of its suite: another job runs there
pub const WAITING: &str = "WAITING";
/// A user has paused the job: the suite waits before its next test, and has its locks
pub const PAUSED: &str = "PAUSED";
const REPORTED: [&str; 6] = [RUNNING, WAITING, PAUSED, COMPLETED, ABORTED, CANCELLED];
/// The statuses of a job that is not over
pub const ALIVE: [&str; 3] = [RUNNING, WAITING, PAUSED];
/// The statuses of a job that has begun its tests
pub const BEGUN: [&str; 2] = [RUNNING, PAUSED];
/// Must be running, but does not report. The server derives it and never stores
pub const STALE: &str = "STALE";

/// The fields of the test that is running now, and their longest values
const CURRENT_TEST_FIELDS: [(&str, usize); 5] = [("tag", 512), ("group", 128), ("category", 128), ("cmdline", 4096), ("description", 4096)];

/// Only heartbeats write these fields. An upload can take longer than the interval of heartbeats, so it must not
/// overwrite them with the old values
const STATUS_FIELDS: [&str; 8] =
    ["status", "status_msg", "heartbeat", "heartbeat_session", "progress_done", "progress_total", "eta", "current_test"];

pub async fn save<R: DBRunner>(q: Q<'_, R>, job: &Model) -> Res<()> {
    q.save::<Entity>(job.clone(), &STATUS_FIELDS).await?;
    match job.regression_original_id {
        Some(id) => regr::set_first_last_job(q, id).await,
        None => Ok(()),
    }
}

fn blank(uuid: Uuid) -> Model {
    Model {
        id: 0,
        title: String::new(),
        cmdline: None,
        uuid,
        suite_name: String::new(),
        suite_ver: String::new(),
        author: None,
        product_name: None,
        product_ver: None,
        begin: None,
        end: None,
        duration: String::new(),
        upload: py::now(),
        links: None,
        tests_total: 0,
        tests_completed: 0,
        tests_failed: 0,
        tests_errors: 0,
        tests_warnings: 0,
        project_id: 0,
        deleted: false,
        regression_linked_id: None,
        regression_original_id: None,
        testcases_total: 0,
        testcases_errors: 0,
        eta: None,
        heartbeat: None,
        heartbeat_session: None,
        progress_done: None,
        progress_total: None,
        status: String::new(),
        status_msg: String::new(),
        planned_tests: serde_json::json!([]),
        current_test: None,
        env_charts: None,
        env_profile: None,
        volume: None,
        can_stop: false,
        stop_request: None,
        can_pause: false,
        pause_request: None,
        dashboards: None,
        tenant_id: uuid::Uuid::nil(),
    }
}

async fn insert<R: DBRunner>(q: Q<'_, R>, job: Model) -> Res<Model> {
    let mut am = job.into_active_model();
    for col in <Column as sea_orm::Iterable>::iter() {
        sea_orm::ActiveModelTrait::reset(&mut am, col);
    }
    am.id = NotSet;
    am.tenant_id = Set(q.tenant);
    q.insert::<Entity>(am).await
}

pub async fn by_uuid<R: DBRunner>(q: Q<'_, R>, uuid: Uuid) -> Res<Option<Model>> {
    q.first::<Entity>(all_of().add(Column::Uuid.eq(uuid)), Column::Id, Order::Asc).await
}

async fn id_by_uuid<R: DBRunner>(q: Q<'_, R>, uuid: Uuid) -> Res<Option<i32>> {
    let ids: Vec<(i32,)> = q.columns::<Entity, _>(all_of().add(Column::Uuid.eq(uuid)), |s| s.column(Column::Id)).await?;
    Ok(ids.into_iter().map(|(id,)| id).min())
}

/// The jobs in the order of the ids. Unknown ids are skipped
pub async fn by_ids<R: DBRunner>(q: Q<'_, R>, project: i64, ids: &[i64]) -> Res<Vec<Model>> {
    let mut cond = all_of().add(Column::Id.is_in(ids.iter().map(|id| int4(*id))));
    if project != 0 {
        cond = cond.add(Column::ProjectId.eq(int4(project)));
    }
    let mut jobs: HashMap<i64, Model> = q.all::<Entity>(cond, &[]).await?.into_iter().map(|j| (j.id.into(), j)).collect();
    Ok(ids.iter().filter_map(|id| jobs.remove(id)).collect())
}

// Changes ###

/// Changes only the given fields: title, product_name, product_ver, suite_ver, links, deleted. The results are not touched
pub async fn patch<R: DBRunner>(q: Q<'_, R>, job: &Model, data: &Dict) -> Res<()> {
    let mut am = ActiveModel::default();
    let mut title = job.title.clone();
    let mut changed = false;
    for (name, max) in [("title", 512), ("product_name", 128), ("product_ver", 128), ("suite_ver", 128)] {
        let Some(value) = data.get(name) else { continue };
        let value = value.as_str().filter(|v| py::is_storable(v)).map(str::trim).filter(|v| py::len(v) <= max);
        let Some(value) = value.map(str::to_owned) else {
            return suspicious(format!("'{name}' must be a string, up to {max} characters"));
        };
        match name {
            "title" => {
                title.clone_from(&value);
                am.title = Set(value);
            }
            "product_name" => am.product_name = Set(Some(value)),
            "product_ver" => am.product_ver = Set(Some(value)),
            _ => am.suite_ver = Set(value),
        }
        changed = true;
    }
    if title.is_empty() {
        return suspicious("'title' must not be empty");
    }

    if let Some(links) = data.get("links") {
        static URL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^https?://\S+\n?$").expect("regex"));
        let Some(links) = links.as_dict().filter(|l| l.0.iter().all(|(_, url)| url.as_str().is_some())) else {
            return suspicious("'links' must be an object: {'link name': 'link url'}");
        };
        let known = py::loads(job.links.as_deref().filter(|l| !l.is_empty()).unwrap_or("{}").as_bytes()).unwrap_or_default();
        for (name, url) in &links.0 {
            // A suite can upload anything, it must not prevent the user from editing the rest
            let is_known = known.as_dict().and_then(|k| k.get(name)) == Some(url);
            if name.trim().is_empty() || !(is_known || URL.is_match(url.as_str().unwrap_or(""))) {
                return suspicious("A link must have a name and an address that begins with http:// or https://");
            }
        }
        let value = J::Dict(links.clone()).dumps();
        if py::len(&value) > 1024 || value.contains("\\u0000") {
            return suspicious("'links' are too long, the limit is 1024 characters in total");
        }
        am.links = Set(Some(value));
        changed = true;
    }
    if let Some(deleted) = data.get("deleted") {
        let J::Bool(deleted) = deleted else { return suspicious("'deleted' must be true or false") };
        am.deleted = Set(*deleted);
        changed = true;
    }
    if !changed {
        return suspicious("nothing to change");
    }
    q.update::<Entity>(am, all_of().add(Column::Id.eq(job.id))).await?;
    match job.regression_original_id {
        Some(id) => regr::set_first_last_job(q, id).await,
        None => Ok(()),
    }
}

/// The charts of the load of the environment that a suite can select for the page of its job, see `env_charts` of a job
pub const ENV_CHARTS: [&str; 5] = ["cpu", "ram", "disk", "net", "api"];

/// `['CPU', 'ram', 'api']` -> `['cpu', 'ram', 'api']`, None if the suite has not selected the charts
fn parse_env_charts(charts: Option<&J>) -> Res<Option<J>> {
    let Some(charts) = charts.filter(|c| c.is_true()) else { return Ok(None) };
    let names = charts.as_list().and_then(|l| l.iter().map(|c| c.as_str().map(|c| c.trim().to_lowercase())).collect::<Option<Vec<_>>>());
    let Some(names) = names else {
        return suspicious("job json: 'env_charts' must be a list like ['cpu', 'ram', 'disk', 'api']");
    };
    let mut ret: Vec<String> = vec![];
    for name in names {
        if !ret.contains(&name) {
            ret.push(name);
        }
    }
    let unknown: Vec<&str> = ret.iter().map(String::as_str).filter(|c| !ENV_CHARTS.contains(c)).collect();
    if !unknown.is_empty() {
        return suspicious(format!("job json: unknown 'env_charts': {}. The server has: {}", unknown.join(", "), ENV_CHARTS.join(", ")));
    }
    Ok(Some(J::from(ret)))
}

/// The limits that the tests ran with, see `env_profile` of a job: `{"name": "small", "about": "2 vCPU and 8 GB"}`. The text
/// `about` is optional
fn parse_env_profile(profile: Option<&J>) -> Res<Option<J>> {
    let Some(profile) = profile.filter(|p| p.is_true()) else { return Ok(None) };
    let text = |key: &str, max: usize| match profile.get(key) {
        J::Null => Some(String::new()),
        value => value.as_str().map(|s| s.trim().to_owned()).filter(|s| py::len(s) <= max && py::is_storable(s)),
    };
    match (profile, text("name", 64), text("about", 512)) {
        (J::Dict(_), Some(name), Some(about)) if !name.is_empty() => Ok(Some(obj! {"name" => name, "about" => about})),
        _ => suspicious(
            "job json: 'env_profile' must be an object like {'name': 'small', 'about': '2 vCPU and 8 GB'}, with at most 64 and 512 characters",
        ),
    }
}

/// The size of the data in the tested product, as the suite has measured it: `{"at": "<time>", "values": [{"name": "Tasks",
/// "value": 1000, "unit": ""}]}`. The suite decides what to measure. A value is a number or a short text
fn parse_volume(volume: Option<&J>) -> Res<Option<J>> {
    const MAX: usize = 32;
    let Some(volume) = volume.filter(|v| v.is_true()) else { return Ok(None) };
    let error = || {
        Error::Suspicious(format!(
            "'volume' must be an object like {{'at': '2026-01-31T10:00:00+00:00', 'values': [{{'name': 'Database size', 'value': 1.5, 'unit': 'GB'}}]}}, with at most {MAX} values"
        ))
    };
    let text = |from: &J, key: &str| match from.get(key) {
        J::Null => Some(String::new()),
        value => value.as_str().map(|s| s.trim().to_owned()).filter(|s| py::len(s) <= 64 && py::is_storable(s)),
    };
    let data = volume.as_dict().ok_or_else(error)?;
    let list = volume.get("values").as_list().filter(|l| !l.is_empty() && l.len() <= MAX).ok_or_else(error)?;
    let mut values = vec![];
    for from in list {
        let name = text(from, "name").filter(|s| !s.is_empty()).ok_or_else(error)?;
        let unit = text(from, "unit").ok_or_else(error)?;
        let value = match from.get("value") {
            J::Int(_) => from.get("value").clone(),
            J::Float(v) if v.is_finite() => J::Float(*v),
            J::Str(_) => J::Str(text(from, "value").filter(|s| !s.is_empty()).ok_or_else(error)?),
            _ => return Err(error()),
        };
        values.push(obj! {"name" => name, "value" => value, "unit" => unit});
    }
    let at = match PtJson::new(data, "volume json").datetime("at")? {
        None => py::now(),
        Some(Parsed::Aware(t)) => t.into(),
        Some(Parsed::Naive(t)) => return suspicious(format!("'at' datetime object must include timezone: {t}")),
    };
    Ok(Some(obj! {"at" => py::time_iso(&at, 'T'), "values" => values}))
}

/// The profile of the job. An older suite sends only its name, as the first parameter of its first node: "profile=small, ..."
pub fn env_profile(job: &Model, nodes: &[env_node::Model]) -> J {
    profile_of(job.env_profile.as_ref(), nodes)
}

pub fn profile_of(profile: Option<&sea_orm::JsonValue>, nodes: &[env_node::Model]) -> J {
    if let Some(profile) = profile {
        return J::from(profile);
    }
    let params = nodes.iter().filter(|n| n.parent_id.is_none()).filter_map(|n| n.params.as_deref()).next();
    let name = params.and_then(|p| p.strip_prefix("profile=")).and_then(|p| p.split(',').next()).map_or("", str::trim);
    if name.is_empty() {
        J::Null
    } else {
        obj! {"name" => name, "about" => ""}
    }
}

fn parse_planned_tests(planned: Option<&J>) -> Res<J> {
    let error = || {
        Error::Suspicious(
            "job json: 'planned_tests' must be a list like [{'tag': '...', 'group': '...', 'categories': ['...', ...]}, ...]".into(),
        )
    };
    let Some(planned) = planned.filter(|p| p.is_true()) else { return Ok(J::List(vec![])) };
    let mut ret = vec![];
    for p in planned.as_list().ok_or_else(error)? {
        let tag = p.get("tag").as_str().filter(|t| !t.is_empty()).ok_or_else(error)?;
        let group = if p.get("group").is_true() { p.get("group").as_str().ok_or_else(error)? } else { "" };
        let categories = p.get("categories").as_list().filter(|l| l.iter().all(|c| c.as_str().is_some())).ok_or_else(error)?;
        ret.push(obj! {"tag" => tag, "group" => group, "categories" => categories.to_vec()});
    }
    Ok(J::List(ret))
}

fn set_counters(job: &mut Model, c: &Counters) {
    job.tests_total = c.total;
    job.tests_completed = c.completed;
    job.tests_failed = c.failed;
    job.tests_errors = c.errors;
    job.tests_warnings = c.warnings;
    job.testcases_total = c.testcases_total;
    job.testcases_errors = c.testcases_errors;
}

/// Writes the uploaded results to the job. A job with id = 0 is new. Returns its id
pub async fn update<R: DBRunner>(q: Q<'_, R>, mut job: Model, data: &Dict) -> Res<i32> {
    let j = PtJson::new(data, "job json");
    let project_name = j.required_str("project_name")?;
    job.uuid = j.uuid("uuid")?.unwrap_or_else(test::new_uuid);
    job.title = j.str("job_title");
    if job.title.is_empty() {
        job.title = j.required_str("title")?;
    }
    job.cmdline = Some(j.str("cmdline"));
    let project = projects::by_name(q, &project_name).await?;
    job.project_id = project.id;

    let append = j.bool("append").unwrap_or(false);
    let is_edited = j.bool("is_edited").unwrap_or(false);
    let now = py::now();
    if data.has("planned_tests") || !append {
        job.planned_tests = (&parse_planned_tests(data.get("planned_tests"))?).into();
    }
    if data.has("env_charts") || !(append || is_edited) {
        job.env_charts = parse_env_charts(data.get("env_charts"))?.as_ref().map(Into::into);
    }
    if data.has("env_profile") || !(append || is_edited) {
        job.env_profile = parse_env_profile(data.get("env_profile"))?.as_ref().map(Into::into);
    }
    if data.has("volume") || !(append || is_edited) {
        job.volume = parse_volume(data.get("volume"))?.as_ref().map(Into::into);
    }
    if data.has("dashboards") || !(append || is_edited) {
        job.dashboards = dashboards::parse_uids(data.get("dashboards"))?.as_ref().map(Into::into);
    }
    let env_nodes = j.objects("env_nodes")?;
    let tests_json = heavy(|| j.objects("tests"))?;
    test::create_groups(q, test::group_tags(tests_json.iter())).await?;

    // `tests` are the ones to keep, `saved` are the same tests as they are in the database
    let mut saved: Vec<Option<test_entity::Model>> = vec![];
    let mut tests: Vec<test_entity::Model> = vec![];
    let mut index: HashMap<Uuid, usize> = HashMap::new();
    let mut unique = Unique::default();
    let mut to_delete: BTreeMap<Uuid, test_entity::Model> = BTreeMap::new();
    let mut extra: Vec<i32> = vec![]; // the old versions could save a test twice
    let mut seq_num = 0;
    if job.id != 0 {
        for t in test::of_job(q, job.id).await? {
            seq_num = seq_num.max(t.seq_num);
            if append {
                if let Some(&n) = index.get(&t.uuid) {
                    let old: test_entity::Model = std::mem::replace(&mut tests[n], t.clone());
                    extra.push(old.id);
                    saved[n] = Some(t);
                    continue;
                }
                index.insert(t.uuid, tests.len());
                tests.push(t.clone());
                saved.push(Some(t));
                unique.check(&tests, tests.len() - 1)?;
            } else if let Some(old) = to_delete.insert(t.uuid, t) {
                extra.push(old.id);
            }
        }
    }
    let mut given = vec![];
    for t in tests_json.iter().filter(|t| !t.0.is_empty()) {
        given.push((test::get_uuid(t)?, t));
    }
    let new: Vec<Uuid> = given.iter().map(|(u, _)| *u).filter(|u| !index.contains_key(u) && !to_delete.contains_key(u)).collect();
    let others = test::known_uuids(q, &new).await?;
    heavy(|| {
        for (uuid, t) in given {
            let n = match index.get(&uuid) {
                Some(&n) => n,
                None => {
                    if let Some(old) = to_delete.remove(&uuid) {
                        tests.push(old.clone());
                        saved.push(Some(old));
                    } else {
                        if others.contains(&uuid) {
                            return suspicious(format!("test {uuid} belongs to another job"));
                        }
                        seq_num = test::int32(i64::from(seq_num) + 1)?;
                        tests.push(test::new(uuid, seq_num, job.id));
                        saved.push(None);
                    }
                    index.insert(uuid, tests.len() - 1);
                    tests.len() - 1
                }
            };
            test::update(&mut tests[n], t)?;
            unique.check(&tests, n)?;
        }
        Ok(())
    })?;

    job.suite_name = j.str("suite_name");
    job.suite_ver = j.str("suite_ver");
    if data.has("author") || !is_edited {
        job.author = Some(j.str("author")); // the edit dialog does not know the author
    }
    job.product_name = Some(j.str("product_name"));
    job.product_ver = Some(j.str("product_ver"));
    job.links = Some(match data.get("links") {
        None | Some(J::Null) => "{}".into(),
        Some(J::Str(s)) if s.is_empty() => "{}".into(),
        Some(J::Str(s)) if !s.starts_with('{') => J::Dict(Dict(vec![(s.clone(), J::from(s))])).dumps(),
        Some(J::Str(_) | J::Dict(_)) => j.dict("links")?.dumps(),
        Some(_) => return suspicious("job json: 'links' must be an object: {'link name': 'link url'}"),
    });
    job.upload = now;
    let (Some(begin), Some(end)) = (j.datetime_tz("begin")?, j.datetime_tz("end")?) else {
        return suspicious("job json: 'begin' and 'end' must be datetimes like 2024-04-30T10:00:00+00:00");
    };
    if !append || is_edited {
        job.deleted = false; // new results of a running job do not restore it
    }
    let duration = py::parse_interval(&job.duration);
    match (job.begin, job.end) {
        (Some(_), Some(old_end)) if append && !is_edited && !duration.is_zero() => {
            // The job is being appended: only the time of its runs counts, not the time between them
            job.duration = py::interval(&(duration + if old_end < begin { end - begin } else { end - old_end }));
        }
        _ => {
            job.duration = py::interval(&(end - begin));
            job.begin = Some(begin);
        }
    }
    job.end = Some(end);

    if job.id == 0 {
        job.id = insert(q, job.clone()).await?.id; // the tests need its id
    }
    // An existing job is saved only in the end: its locked row would block the heartbeats until then

    env::replace(q, job.id, env_nodes).await?;

    set_counters(&mut job, &test::count(tests.iter()));
    test::delete(q, &extra).await?;
    test::delete(q, &to_delete.values().map(|t| t.id).collect::<Vec<_>>()).await?;
    let changed = tests.into_iter().zip(saved).filter(|(t, old)| old.as_ref().is_none_or(|old| !test::same(old, t)));
    test::save(q, changed.map(|(t, _)| test_entity::Model { job_id: job.id, ..t }).collect()).await?;

    let old = match job.regression_original_id {
        Some(id) => q.get::<regression::Entity>(id.into()).await?,
        None => None,
    };
    // Without a tag, new results and an edited title do not move the job to another regression
    let kept = old.as_ref().filter(|_| append || is_edited);
    if data.has("regression_tag") || kept.is_none_or(|r| r.project_id != job.project_id) {
        let tag = match data.get("regression_tag") {
            Some(J::Null) => None,
            Some(tag) => Some(tag.to_text()),
            None => Some(kept.map(|r| r.tag.clone()).unwrap_or_default()),
        };
        if let Some(tag) = tag {
            let id = regr::find_or_create(q, &project, &tag).await?;
            job.regression_original_id = Some(id);
            job.regression_linked_id = Some(id);
        }
    }
    save(q, &job).await?;
    if let Some(old) = old.filter(|r| job.regression_original_id != Some(r.id)) {
        regr::set_first_last_job(q, old.id).await?;
    }
    Ok(job.id)
}

pub fn new(uuid: Uuid) -> Model {
    blank(uuid)
}

/// Adds new tests to the job, and updates the ones that it has, by their uuids. All other tests stay.
///
/// A running client sends its results so, before the upload of the whole job. Only that upload sets everything
/// else: the attributes, the end and the regression of the job. Returns the job id, or None if there is no such job
pub async fn patch_tests<R: DBRunner>(q: Q<'_, R>, project: i64, uuid: Uuid, data: &Dict) -> Res<Option<i32>> {
    let given: Option<Vec<&Dict>> =
        data.get("tests").and_then(J::as_list).and_then(|l| l.iter().map(|t| t.as_dict().filter(|_| t.get("uuid").is_true())).collect());
    let Some(given) = given else { return suspicious("'tests' must be a list of objects with uuids") };

    q.lock_job_uuid(uuid, true).await?;
    let Some(job) = by_uuid(q, uuid).await?.filter(|j| i64::from(j.project_id) == project) else { return Ok(None) };
    test::create_groups(q, test::group_tags(given.iter().copied())).await?;

    let mut tests = test::light(q, job.id).await?;
    let mut index: HashMap<Uuid, usize> = tests.iter().enumerate().map(|(n, t)| (t.uuid, n)).collect();
    let mut uuids = vec![];
    for t in &given {
        uuids.push(test::get_uuid(t)?);
    }
    let new: Vec<Uuid> = uuids.iter().filter(|u| !index.contains_key(u)).copied().collect();
    let others = test::known_uuids(q, &new).await?;
    let known: Vec<Uuid> = uuids.iter().filter(|u| index.contains_key(u)).copied().collect();
    let mut changed: BTreeMap<usize, test_entity::Model> = BTreeMap::new();
    for t in test::by_uuids(q, job.id, &known).await? {
        changed.insert(index[&t.uuid], t);
    }
    heavy(|| {
        let mut last = tests.iter().map(|t| t.seq_num).max().unwrap_or(0);
        for (uuid, t) in uuids.into_iter().zip(given) {
            let n = match index.get(&uuid) {
                Some(&n) => n,
                None => {
                    if others.contains(&uuid) {
                        return suspicious(format!("test {uuid} belongs to another job"));
                    }
                    let model = test::new(uuid, test::int32(i64::from(last) + 1)?, job.id);
                    tests.push((&model).into());
                    changed.insert(tests.len() - 1, model);
                    index.insert(uuid, tests.len() - 1);
                    tests.len() - 1
                }
            };
            if let Some(model) = changed.get_mut(&n) {
                test::update(model, t)?;
                tests[n] = (&*model).into();
                last = last.max(model.seq_num); // the test can have its own number
            }
        }
        let mut unique = Unique::default();
        (0..tests.len()).try_for_each(|n| unique.check(&tests, n))
    })?;
    test::save(q, changed.into_values().collect()).await?;

    let now = py::now();
    let c = test::count(tests.iter());
    // Not save(): it would overwrite the changes that an upload or a user makes now
    let am = ActiveModel {
        upload: Set(now),
        tests_total: Set(c.total),
        tests_completed: Set(c.completed),
        tests_failed: Set(c.failed),
        tests_errors: Set(c.errors),
        tests_warnings: Set(c.warnings),
        testcases_total: Set(c.testcases_total),
        testcases_errors: Set(c.testcases_errors),
        ..Default::default()
    };
    q.update::<Entity>(am, all_of().add(Column::Id.eq(job.id))).await?;
    move_end(q, job.id, now).await?;
    Ok(Some(job.id))
}

/// While a job is not uploaded, nothing else sets its end
async fn move_end<R: DBRunner>(q: Q<'_, R>, id: i32, now: Time) -> Res<()> {
    use sea_orm::sea_query::{Expr, ExprTrait};
    let zero = Expr::col(Column::Duration).eq(Expr::val("0").cast_as("interval"));
    let am = ActiveModel { end: Set(Some(now)), ..Default::default() };
    q.update::<Entity>(am, all_of().add(Column::Id.eq(id)).add(zero).add(Column::Begin.lte(now))).await?;
    Ok(())
}

/// The test that the client runs now: only the known fields, or None
fn get_current_test(data: Option<&J>) -> Res<Option<J>> {
    let data = match data {
        None | Some(J::Null) => return Ok(None),
        Some(J::Dict(d)) => d,
        Some(_) => return suspicious("heartbeat json: 'current_test' must be an object"),
    };
    let mut ret = Dict::default();
    for (key, max) in CURRENT_TEST_FIELDS {
        let value = data.get(key).filter(|v| !v.is_null()).map(|v| py::storable(&v.to_text())).unwrap_or_default();
        ret.set(key, py::cut(&value, max));
    }
    if !ret.get("tag").is_some_and(J::is_true) {
        return suspicious("heartbeat json: 'current_test' has no 'tag'");
    }
    let begin = match PtJson::new(data, "current_test json").datetime("begin")? {
        None => py::time_iso(&py::now(), 'T'),
        Some(Parsed::Aware(t)) => py::time_iso(&t.into(), 'T'),
        Some(Parsed::Naive(t)) => return suspicious(format!("'begin' datetime object must include timezone: {t}")),
    };
    ret.set("begin", begin);
    Ok(Some(J::Dict(ret)))
}

/// What a client reports
pub struct Report {
    /// The job is not over: it runs, or waits for a lock
    pub is_alive: bool,
    am: ActiveModel,
    pub session: Uuid,
    now: Time,
}

pub fn parse_heartbeat(data: &Dict) -> Res<Report> {
    let j = PtJson::new(data, "heartbeat json");
    let status = j.str_or("status", RUNNING);
    if !REPORTED.contains(&status.as_str()) {
        let known = REPORTED.map(py::str_repr).join(", ");
        return suspicious(format!("invalid 'status' value '{status}', must be one of: ({known})"));
    }
    let Some(session) = j.uuid("session")? else { return j.not_found("session") };
    let number = |key: &str| match j.float(key)? {
        Some(v) if !(v.is_finite() && v >= 0.0) => {
            suspicious(format!("heartbeat json: '{key}' must be a non-negative number, got: {}", py::float_repr(v)))
        }
        v => Ok(v),
    };
    let is_running = status == RUNNING;
    let is_alive = ALIVE.contains(&status.as_str());
    let current = if is_running { get_current_test(data.get("current_test"))? } else { None };
    let now = py::now();
    // A client without it, or with nothing measured yet, leaves the one that the job has
    let volume = parse_volume(data.get("volume"))?;
    let am = ActiveModel {
        volume: volume.map_or(NotSet, |v| Set(Some((&v).into()))),
        status: Set(status),
        status_msg: Set(text(&j, "status_msg", 256)),
        heartbeat: Set(Some(now)),
        heartbeat_session: Set(Some(session)),
        progress_done: Set(number("progress_done")?),
        progress_total: Set(number("progress_total")?),
        eta: Set(number("eta")?),
        current_test: Set(current.as_ref().map(Into::into)),
        can_stop: Set(data.get("can_stop").is_some_and(J::is_true)),
        can_pause: Set(data.get("can_pause").is_some_and(J::is_true)),
        ..Default::default()
    };
    Ok(Report { am, session, is_alive, now })
}

fn text(j: &PtJson, key: &str, max: usize) -> String {
    py::cut(&py::storable(&j.str(key)), max).to_owned()
}

/// Saves the report in the job. Returns the job id and whether this report has ended the job, or None if there is no such job
pub async fn heartbeat<R: DBRunner>(q: Q<'_, R>, uuid: Uuid, report: &Report) -> Res<Option<(i32, bool)>> {
    let Some(id) = id_by_uuid(q, uuid).await? else { return Ok(None) };
    let cond = all_of().add(Column::Id.eq(id));
    // Requests can come in a wrong order: nothing follows the final report of a run, only another final one
    let ended = all_of().add(Column::HeartbeatSession.eq(report.session)).add(Column::HeartbeatSession.is_not_null());
    let ended = ended.add(Column::Status.is_in([COMPLETED, ABORTED, CANCELLED]));
    let is_first = q.update::<Entity>(report.am.clone(), cond.clone().add(ended.not())).await? > 0;
    if is_first || (!report.is_alive && q.update::<Entity>(report.am.clone(), cond).await? > 0) {
        move_end(q, id, report.now).await?;
    }
    // A job that reports keeps the locks of its host and of its suite, and the end of the job frees them
    if report.is_alive {
        crate::run_lock::touch(q, uuid, report.now).await?;
    } else {
        crate::run_lock::release(q, uuid).await?;
    }
    Ok(Some((id, is_first && !report.is_alive)))
}

/// What the client must do: `("stop" or "pause", who has asked)`. A request for another run with the same uuid does not count
pub async fn asked<R: DBRunner>(q: Q<'_, R>, id: i32, session: Uuid) -> Res<Option<(&'static str, String)>> {
    let rows: Vec<(Option<sea_orm::JsonValue>, Option<sea_orm::JsonValue>)> =
        q.columns::<Entity, _>(all_of().add(Column::Id.eq(id)), |s| s.column(Column::StopRequest).column(Column::PauseRequest)).await?;
    let by = |request: &Option<sea_orm::JsonValue>| asked_by(request.as_ref()?, session);
    Ok(rows.first().and_then(|(stop, pause)| by(stop).map(|by| ("stop", by)).or_else(|| by(pause).map(|by| ("pause", by)))))
}

/// Pauses the job, or resumes it: the answers to its heartbeats have `pause` until the job is resumed. The suite finishes the
/// test that runs now. Returns the reason if it is not possible
pub async fn pause<R: DBRunner>(q: Q<'_, R>, job: &Model, by: &str, is_pause: bool) -> Res<Result<(), &'static str>> {
    let status = status(job).name;
    let Some(session) = job.heartbeat_session.filter(|_| status == STALE || ALIVE.contains(&status.as_str())) else {
        return Ok(Err("The job has already ended"));
    };
    if is_pause {
        if job.stop_request.as_ref().and_then(|r| asked_by(r, session)).is_some() {
            return Ok(Err("The job is stopping"));
        }
        if status == STALE {
            return Ok(Err("The suite does not report, so it can't be paused"));
        }
        if !job.can_pause {
            return Ok(Err("The client of this job can't be paused from here, it needs perftrackerlib 0.16.0 or newer"));
        }
    }
    let request = is_pause.then(|| serde_json::json!({"session": session.to_string(), "by": py::cut(by, 150)}));
    let am = ActiveModel { pause_request: Set(request), ..Default::default() };
    let cond = all_of().add(Column::Id.eq(job.id)).add(Column::HeartbeatSession.eq(session)).add(Column::Status.is_in(ALIVE));
    if q.update::<Entity>(am, cond).await? == 0 {
        return Ok(Err("The status of the job has just changed, try again"));
    }
    Ok(Ok(()))
}

fn asked_by(request: &serde_json::Value, session: Uuid) -> Option<String> {
    (request["session"].as_str()? == session.to_string()).then(|| request["by"].as_str().unwrap_or_default().to_owned())
}

/// Asks the client to end its suite: the answer to its next heartbeat says so. A client that is silent gets the answer if it
/// comes back, and its job is cancelled at once. Returns the reason if the job can't be stopped
pub async fn stop<R: DBRunner>(q: Q<'_, R>, job: &Model, by: &str) -> Res<Result<(), &'static str>> {
    const ENDED: &str = "The job has already ended";
    let status = status(job).name;
    let Some(session) = job.heartbeat_session.filter(|_| status == STALE || ALIVE.contains(&status.as_str())) else {
        return Ok(Err(ENDED));
    };
    if status != STALE && !job.can_stop {
        return Ok(Err("The client of this job can't be stopped from here, it needs perftrackerlib 0.15.0 or newer"));
    }
    let by = py::cut(by, 150);
    let mut am =
        ActiveModel { stop_request: Set(Some(serde_json::json!({"session": session.to_string(), "by": by}))), ..Default::default() };
    // The client can report at the same time: its final status stays, and a job that is not silent any more is not cancelled here
    let mut cond = all_of().add(Column::Id.eq(job.id)).add(Column::HeartbeatSession.eq(session)).add(Column::Status.is_in(ALIVE));
    if status == STALE {
        am.status = Set(CANCELLED.into());
        am.status_msg = Set(format!("Stopped by {by}, the suite did not report"));
        let edge = py::now() - chrono::Duration::seconds(STALE_SEC);
        cond = cond.add(sea_orm::Condition::any().add(Column::Heartbeat.is_null()).add(Column::Heartbeat.lte(edge)));
    }
    if q.update::<Entity>(am, cond).await? == 0 {
        return Ok(Err("The status of the job has just changed, try again"));
    }
    if status == STALE {
        crate::run_lock::release(q, job.uuid).await?;
    }
    Ok(Ok(()))
}

/// The first heartbeat creates the job, so it is visible before the upload of its first results. Call `heartbeat()` after it.
/// Returns the job id, or None if the first upload of this job is in progress
pub async fn create_by_heartbeat<R: DBRunner>(
    q: Q<'_, R>,
    project: &project::Model,
    uuid: Uuid,
    data: &Dict,
    report: &Report,
) -> Res<Option<i32>> {
    let j = PtJson::new(data, "heartbeat json");
    let begin = match j.datetime("begin")? {
        None => report.now,
        Some(Parsed::Aware(t)) => t.into(),
        Some(Parsed::Naive(t)) => return suspicious(format!("'begin' datetime object must include timezone: {t}")),
    };
    let title = text(&j, "title", 512);
    if title.is_empty() {
        return suspicious("heartbeat json: key 'title' is not found");
    }
    if !q.lock_job_uuid(uuid, false).await? {
        return Ok(None);
    }
    if let Some(id) = id_by_uuid(q, uuid).await? {
        return Ok(Some(id));
    }
    let am = ActiveModel {
        uuid: Set(uuid),
        project_id: Set(project.id),
        title: Set(title),
        cmdline: Set(Some(text(&j, "cmdline", 1024))),
        suite_name: Set(text(&j, "suite_name", 128)),
        suite_ver: Set(text(&j, "suite_ver", 128)),
        product_name: Set(Some(text(&j, "product_name", 128))),
        product_ver: Set(Some(text(&j, "product_ver", 128))),
        begin: Set(Some(begin)),
        end: Set(Some(begin.max(report.now))),
        duration: Set(py::interval(&Duration::zero())),
        upload: Set(py::now()),
        tests_total: Set(0),
        tests_completed: Set(0),
        tests_failed: Set(0),
        tests_errors: Set(0),
        tests_warnings: Set(0),
        testcases_total: Set(0),
        testcases_errors: Set(0),
        deleted: Set(false),
        planned_tests: Set(serde_json::json!([])),
        heartbeat_session: Set(None), // heartbeat() sets it, and sees a job that begins with its final report
        ..report.am.clone()
    };
    Ok(Some(q.insert::<Entity>(am).await?.id))
}

/// Adds the job to its regression again, or hides it there
pub async fn change_regression_link<R: DBRunner>(q: Q<'_, R>, id: i64, link: &J) -> Res<Result<(), &'static str>> {
    let Some(mut job) = q.get::<Entity>(id).await? else { return Ok(Err("There is no such job")) };
    let is_linked = job.regression_linked_id.is_some();
    let same = match link {
        J::Bool(b) => *b == is_linked,
        J::Int(_) | J::Float(_) => py::number(link) == f64::from(u8::from(is_linked)),
        _ => false,
    };
    if same {
        return Ok(Err("Job has already been in this status"));
    }
    job.regression_linked_id = if is_linked { None } else { job.regression_original_id };
    save(q, &job).await?;
    Ok(Ok(()))
}

// Values ###

pub struct Status {
    pub name: String,
    pub age: Option<i64>,
}

/// The status to show
pub fn status(job: &Model) -> Status {
    let age = job.heartbeat.map(|t| (py::now() - t).num_seconds().max(0));
    // A client without heartbeats, e.g. an old one or a manual upload, uploads the results of a job that has ended
    let name = match job.status.as_str() {
        "" => COMPLETED,
        RUNNING | WAITING | PAUSED if age.is_none_or(|a| a >= STALE_SEC) => STALE,
        name => name,
    };
    Status { name: name.into(), age }
}

pub fn status_json(job: &Model) -> J {
    let status = status(job);
    let percent = match (job.progress_done, job.progress_total) {
        (Some(done), Some(total)) if total != 0.0 => Some(((100.0 * done / total) as i64).min(100)),
        _ => None,
    };
    let running = status.name == RUNNING;
    let is_alive = ALIVE.contains(&status.name.as_str());
    let stop = job.stop_request.as_ref().zip(job.heartbeat_session).filter(|_| is_alive).and_then(|(r, s)| asked_by(r, s));
    let pause = job.pause_request.as_ref().zip(job.heartbeat_session).filter(|_| is_alive || status.name == STALE);
    let pause = pause.and_then(|(r, s)| asked_by(r, s));
    let can_stop = status.name == STALE || (is_alive && job.can_stop);
    obj! {
        "name" => status.name, "message" => &job.status_msg, "heartbeat_age" => status.age, "percent" => percent,
        "done" => job.progress_done, "total" => job.progress_total, "eta" => job.eta.filter(|_| running),
        "current_test" => job.current_test.as_ref().filter(|_| running).map(J::from),
        "can_stop" => can_stop, "stop_by" => stop, "can_pause" => is_alive && job.can_pause, "pause_by" => pause,
    }
}

pub fn duration(job: &Model) -> i64 {
    let secs = |d: &Duration| py::round_int(py::seconds(d)) as i64;
    let total = job.begin.zip(job.end).map(|(begin, end)| secs(&(end - begin)));
    let duration = py::parse_interval(&job.duration);
    if duration.is_zero() {
        // It has only heartbeats, and maybe the first results, but it is not uploaded yet
        return if job.heartbeat.is_some() { total.unwrap_or(0).max(0) } else { 0 };
    }
    let duration = secs(&duration);
    total.map_or(duration, |t| t.min(duration))
}

pub fn title(job: &Model) -> String {
    let (name, ver) = (job.product_name.as_deref().unwrap_or(""), job.product_ver.as_deref().unwrap_or(""));
    let product = if name.is_empty() && ver.is_empty() { String::new() } else { format!(" [{name} {ver}]") };
    format!("#{}, {}{product}", job.id, job.title)
}

pub fn filename(job: &Model) -> String {
    safe_name(&format!("job-{}-{}", job.id, job.title))
}

pub fn safe_name(name: &str) -> String {
    name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect()
}

/// The categories of the tests that the charts of a running job are going to have
pub struct Planned {
    /// The categories by the group and the tag
    plan: HashMap<(String, String), Vec<String>>,
    previous: HashMap<(String, String), Vec<String>>,
}

impl Planned {
    pub async fn load<R: DBRunner>(q: Q<'_, R>, job: &Model) -> Res<Self> {
        let mut ret = Planned { plan: HashMap::new(), previous: HashMap::new() };
        if !matches!(status(job).name.as_str(), RUNNING | STALE) {
            return Ok(ret); // it will not run the rest of its plan
        }
        let text = |v: &serde_json::Value, key: &str| v.get(key).and_then(|v| v.as_str()).unwrap_or("").to_owned();
        for p in job.planned_tests.as_array().into_iter().flatten() {
            let categories = p.get("categories").and_then(|c| c.as_array()).into_iter().flatten();
            let categories = categories.filter_map(|c| c.as_str().map(str::to_owned)).collect();
            ret.plan.entry((text(p, "group"), text(p, "tag"))).or_insert(categories);
        }
        let Some(cmdline) = job.cmdline.as_ref().filter(|c| !c.is_empty()) else { return Ok(ret) };
        // If the client has not sent the plan, it is the same as in the last completed run of the same command
        let cond = all_of()
            .add(Column::ProjectId.eq(job.project_id))
            .add(Column::SuiteName.eq(&job.suite_name))
            .add(Column::Cmdline.eq(cmdline))
            .add(Column::Deleted.eq(false))
            .add(Column::Status.is_in(["", COMPLETED]))
            .add(Column::TestsTotal.gt(0))
            .add(Column::Id.ne(job.id));
        let Some(previous) = q.first::<Entity>(cond, Column::Id, Order::Desc).await? else { return Ok(ret) };
        use test_entity::Column as T;
        let mut rows: Vec<(i32, i32, String, String, String)> = q
            .columns::<test_entity::Entity, _>(all_of().add(T::JobId.eq(previous.id)).add(T::Category.ne("")), |s| {
                s.columns([T::SeqNum, T::Id, T::Group, T::Tag, T::Category])
            })
            .await?;
        rows.sort();
        for (_, _, group, tag, category) in rows {
            ret.previous.entry((group, tag)).or_default().push(category);
        }
        Ok(ret)
    }

    /// `tested` are the categories that the chart already has. If the previous run had no such ones, it was a different run
    pub fn categories(&self, group: &str, tag: &str, tested: &[&str]) -> Vec<String> {
        let key = (group.to_owned(), tag.to_owned());
        if let Some(categories) = self.plan.get(&key) {
            return categories.clone();
        }
        let Some(previous) = self.previous.get(&key) else { return vec![] };
        let known: HashSet<&str> = previous.iter().map(String::as_str).collect();
        if tested.iter().all(|t| known.contains(t)) { previous.clone() } else { vec![] }
    }
}

// Serializers ###

/// What the lists of jobs need besides the jobs, with one query for each kind
pub struct Related {
    pub projects: HashMap<i32, J>,
    /// The root nodes of the environment
    pub env: HashMap<i32, Vec<env_node::Model>>,
}

impl Related {
    pub async fn load<'a, R: DBRunner>(q: Q<'_, R>, jobs: impl Iterator<Item = &'a Model>) -> Res<Self> {
        let ids: Vec<i32> = jobs.map(|j| j.id).collect();
        Ok(Related { projects: projects::all_json(q).await?, env: env::of_jobs(q, &ids, true).await? })
    }
    pub fn project(&self, id: i32) -> J {
        self.projects.get(&id).cloned().unwrap_or_default()
    }
    pub fn env(&self, job: i32) -> &[env_node::Model] {
        self.env.get(&job).map_or(&[], Vec::as_slice)
    }
}

pub fn simple_json(app: &App, job: &Model, related: &Related) -> J {
    let env: Vec<J> = related.env(job.id).iter().map(|n| env::simple_json(app, n)).collect();
    obj! {
        "id" => job.id, "status" => status_json(job), "title" => &job.title, "suite_name" => &job.suite_name, "suite_ver" => &job.suite_ver,
        "env_node" => env, "env_profile" => env_profile(job, related.env(job.id)), "end" => job.end.as_ref().map(time_drf), "duration" => duration(job), "upload" => time_drf(&job.upload),
        "tests_total" => job.tests_total, "tests_completed" => job.tests_completed, "tests_failed" => job.tests_failed,
        "tests_errors" => job.tests_errors, "tests_warnings" => job.tests_warnings, "project" => related.project(job.project_id),
        "product_name" => job.product_name.clone(), "product_ver" => job.product_ver.clone(),
        "is_linked" => job.regression_linked_id.is_some(), "testcases_total" => job.testcases_total, "testcases_errors" => job.testcases_errors,
    }
}

/// What changes while a job is running
pub fn changes_json(job: &Model) -> J {
    obj! {
        "id" => job.id, "status" => status_json(job), "end" => job.end.as_ref().map(time_drf), "duration" => duration(job),
        "volume" => job.volume.as_ref().map(J::from),
        "upload" => time_drf(&job.upload), "tests_total" => job.tests_total, "tests_completed" => job.tests_completed,
        "tests_errors" => job.tests_errors, "testcases_total" => job.testcases_total, "testcases_errors" => job.testcases_errors,
    }
}

pub async fn nested_json<R: DBRunner>(app: &App, q: Q<'_, R>, job: &Model) -> Res<J> {
    let project = q.get::<project::Entity>(job.project_id.into()).await?;
    let nodes = env::of_jobs(q, &[job.id], true).await?.remove(&job.id).unwrap_or_default();
    Ok(obj! {
        "env_profile" => env_profile(job, &nodes), "volume" => job.volume.as_ref().map(J::from),
        "id" => job.id, "status" => status_json(job), "title" => &job.title, "cmdline" => job.cmdline.clone(), "uuid" => job.uuid,
        "suite_name" => &job.suite_name, "suite_ver" => &job.suite_ver, "product_name" => job.product_name.clone(),
        "product_ver" => job.product_ver.clone(), "links" => job.links.clone(), "env_node" => env::tree_json(app, q, job.id).await?,
        "env_charts" => job.env_charts.as_ref().map(J::from), "begin" => job.begin.as_ref().map(time_drf), "end" => job.end.as_ref().map(time_drf), "duration" => duration(job),
        "upload" => time_drf(&job.upload), "tests_total" => job.tests_total, "tests_completed" => job.tests_completed,
        "tests_failed" => job.tests_failed, "tests_errors" => job.tests_errors, "tests_warnings" => job.tests_warnings,
        "project" => project.as_ref().map(projects::json), "artifacts" => artifact::of_job_json(q, job.uuid).await?,
        "testcases_total" => job.testcases_total, "testcases_errors" => job.testcases_errors,
    })
}

/// The whole job, for a download. It can be uploaded to another server
pub async fn detailed_json<R: DBRunner>(q: Q<'_, R>, job: &Model) -> Res<J> {
    let nodes = env::of_jobs(q, &[job.id], false).await?.remove(&job.id).unwrap_or_default();
    let project = q.get::<project::Entity>(job.project_id.into()).await?;
    let mut regressions = vec![];
    for id in [job.regression_original_id, job.regression_linked_id] {
        regressions.push(match id {
            Some(id) => q.get::<regression::Entity>(id.into()).await?.map(|r| {
                obj! {
                    "id" => r.id, "title" => r.title, "tag" => r.tag, "jobs" => r.jobs, "deleted" => r.deleted, "project" => r.project_id,
                    "first_job" => r.first_job_id, "last_job" => r.last_job_id,
                }
            }),
            None => None,
        });
    }
    let linked = regressions.pop().flatten();
    let mut tests = test::of_job(q, job.id).await?;
    tests.sort_by_key(|t| t.id);
    Ok(obj! {
        "env_nodes" => nodes.iter().map(env::flat_json).collect::<Vec<_>>(), "id" => job.id, "title" => &job.title,
        "cmdline" => job.cmdline.clone(), "uuid" => job.uuid, "suite_name" => &job.suite_name, "suite_ver" => &job.suite_ver,
        "author" => job.author.clone(), "product_name" => job.product_name.clone(), "product_ver" => job.product_ver.clone(),
        "begin" => job.begin.as_ref().map(time_drf), "end" => job.end.as_ref().map(time_drf), "duration" => duration(job),
        "upload" => time_drf(&job.upload), "links" => job.links.clone(), "tests_total" => job.tests_total,
        "tests_completed" => job.tests_completed, "tests_failed" => job.tests_failed, "tests_errors" => job.tests_errors,
        "tests_warnings" => job.tests_warnings, "testcases_total" => job.testcases_total, "testcases_errors" => job.testcases_errors,
        "project" => project.map(|p| obj! {
            "id" => p.id, "name" => p.name, "description" => p.description, "nav_prio" => p.nav_prio, "nav_visible" => p.nav_visible,
        }),
        "regression_original" => regressions.pop().flatten(), "regression_linked" => linked, "deleted" => job.deleted,
        "status" => &job.status, "status_msg" => &job.status_msg, "heartbeat" => job.heartbeat.as_ref().map(time_drf),
        "heartbeat_session" => job.heartbeat_session, "progress_done" => job.progress_done, "progress_total" => job.progress_total,
        "eta" => job.eta, "current_test" => job.current_test.as_ref().map(J::from), "planned_tests" => J::from(&job.planned_tests),
        "env_charts" => job.env_charts.as_ref().map(J::from), "env_profile" => job.env_profile.as_ref().map(J::from),
        "volume" => job.volume.as_ref().map(J::from), "dashboards" => job.dashboards.as_ref().map(J::from),
        "tests" => tests.iter().map(test::nested_json).collect::<Vec<_>>(),
    })
}

/// The row stays in the database, so it can be restored
pub async fn delete<R: DBRunner>(q: Q<'_, R>, job: &Model) -> Res<()> {
    let am = ActiveModel { deleted: Set(true), ..Default::default() };
    q.update::<Entity>(am, all_of().add(Column::Id.eq(job.id))).await?;
    match job.regression_original_id {
        Some(id) => regr::set_first_last_job(q, id).await,
        None => Ok(()),
    }
}
