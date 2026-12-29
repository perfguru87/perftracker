//! The tests of the jobs, and their groups
use std::collections::{BTreeSet, HashMap, HashSet};

use sea_orm::{ColumnTrait, FromQueryResult, Order, QuerySelect};
use toolkit_db::secure::DBRunner;

use crate::contract::{Expected, Upload};
use crate::db::{NotSet, Q, Set, all_of};
use crate::dbtypes::Uuid;
use crate::entity::test::{ActiveModel, Column, Entity, Model};
use crate::entity::test_group;
use crate::error::{Error, Res, suspicious};
use crate::py::{self, Dict, J, PtJson, number, time_drf};
use crate::{charts, growth, obj, stats};

const STATUSES: [&str; 5] = ["NOTTESTED", "SKIPPED", "INPROGRESS", "SUCCESS", "FAILED"];
/// PostgreSQL takes up to 65535 parameters in a query
const BATCH: usize = 1000;
const INSERT_BATCH: usize = 500;

pub fn int32(value: i64) -> Res<i32> {
    i32::try_from(value).map_err(|_| Error::Data("integer out of range".into()))
}

/// What the counters of a job need
pub trait Counted {
    fn status(&self) -> &str;
    fn errors(&self) -> i32;
    fn warnings(&self) -> i32;
    fn key(&self) -> (&str, &str, &str);
    fn uuid(&self) -> Uuid;
}

/// A test without its long fields
#[derive(Debug, Clone, FromQueryResult)]
pub struct Light {
    pub uuid: Uuid,
    pub seq_num: i32,
    pub tag: String,
    pub category: String,
    pub group: String,
    pub status: String,
    pub errors: i32,
    pub warnings: i32,
}

macro_rules! counted {
    ($($t:ty),*) => {$(
        impl Counted for $t {
            fn status(&self) -> &str { &self.status }
            fn errors(&self) -> i32 { self.errors }
            fn warnings(&self) -> i32 { self.warnings }
            fn key(&self) -> (&str, &str, &str) { (&self.group, &self.tag, &self.category) }
            fn uuid(&self) -> Uuid { self.uuid }
        }
    )*};
}
counted!(Light, Model);

impl From<&Model> for Light {
    fn from(t: &Model) -> Self {
        Light {
            uuid: t.uuid,
            seq_num: t.seq_num,
            tag: t.tag.clone(),
            category: t.category.clone(),
            group: t.group.clone(),
            status: t.status.clone(),
            errors: t.errors,
            warnings: t.warnings,
        }
    }
}

pub async fn light<R: DBRunner>(q: Q<'_, R>, job: i32) -> Res<Vec<Light>> {
    q.models::<Entity, _>(all_of().add(Column::JobId.eq(job)), |s| {
        s.columns([
            Column::Uuid,
            Column::SeqNum,
            Column::Tag,
            Column::Category,
            Column::Group,
            Column::Status,
            Column::Errors,
            Column::Warnings,
        ])
        .into_model()
    })
    .await
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Counters {
    pub total: i32,
    pub completed: i32,
    pub failed: i32,
    pub errors: i32,
    pub warnings: i32,
    pub testcases_total: i32,
    pub testcases_errors: i32,
}

/// The counters of a job with these tests.
///
/// A test case (a section of a comparison) is the tests with the same tag and different categories,
/// or the tests of a group without categories
pub fn count<'a, T: Counted + 'a>(tests: impl Iterator<Item = &'a T>) -> Counters {
    let mut ret = Counters::default();
    let mut testcases: HashMap<&str, bool> = HashMap::new();
    for t in tests {
        let failed = t.status() == "FAILED";
        let ok = !failed && t.errors() == 0;
        ret.total += 1;
        ret.completed += i32::from(failed || t.status() == "SUCCESS");
        ret.failed += i32::from(failed);
        ret.errors += i32::from(!ok);
        ret.warnings += i32::from(t.warnings() != 0);
        let (group, tag, category) = t.key();
        *testcases.entry(if category.is_empty() { group } else { tag }).or_insert(true) &= ok;
    }
    ret.testcases_total = testcases.len() as i32;
    ret.testcases_errors = testcases.values().filter(|ok| !**ok).count() as i32;
    ret
}

/// Finds two tests of a job with the same names
#[derive(Default)]
pub struct Unique(HashMap<String, usize>);

impl Unique {
    /// `n` is the number of the test to check
    pub fn check<T: Counted>(&mut self, tests: &[T], n: usize) -> Res<()> {
        let (group, tag, category) = tests[n].key();
        let known = *self.0.entry(format!("{group} {tag} {{{category}}}")).or_insert(n);
        if known == n || tests[known].uuid() == tests[n].uuid() || tests[known].key() != tests[n].key() {
            return Ok(());
        }
        Err(Error::Validation(format!("test with given group ('{group}'), tag ('{tag}') and category ('{category}') already exists")))
    }
}

pub fn get_uuid(data: &Dict) -> Res<Uuid> {
    match data.get("uuid") {
        None => Ok(new_uuid()),
        Some(u) => u.as_str().and_then(py::valid_uuid).ok_or_else(|| Error::Validation(format!("Invalid test uuid: '{}'", u.to_text()))),
    }
}

/// `uuid.uuid1()`
pub fn new_uuid() -> Uuid {
    use rand::Rng;
    static NODE: std::sync::LazyLock<[u8; 6]> = std::sync::LazyLock::new(|| {
        let mut node: [u8; 6] = rand::rng().random();
        node[0] |= 1; // it is not an address of a real network card
        node
    });
    uuid::Uuid::now_v1(&NODE).into()
}

pub fn new(uuid: Uuid, seq_num: i32, job_id: i32) -> Model {
    Model {
        id: 0,
        seq_num,
        uuid,
        tag: String::new(),
        binary: String::new(),
        cmdline: String::new(),
        group: String::new(),
        description: String::new(),
        scores: String::new(),
        scores_rejected: 0,
        deviations: String::new(),
        deviations_rejected: 0,
        category: String::new(),
        metrics: String::new(),
        links: String::new(),
        less_better: false,
        expected: String::new(),
        threshold: None,
        strict: false,
        tolerance: None,
        score_limit: None,
        style: None,
        speedup: None,
        expectations: None,
        rules: None,
        noise: None,
        errors: 0,
        warnings: 0,
        begin: None,
        end: None,
        loops: None,
        duration: String::new(),
        status: String::new(),
        avg_score: None,
        min_score: None,
        max_score: None,
        avg_dev: None,
        min_dev: None,
        max_dev: None,
        avg_plusmin: None,
        min_plusmin: None,
        max_plusmin: None,
        job_id,
        samples: 1,
        attribs: String::new(),
        tenant_id: uuid::Uuid::nil(),
    }
}

fn percent(dev: f64, score: f64) -> Res<f64> {
    if score == 0.0 {
        return Ok(0.0);
    }
    let ret = 100.0 * (dev / score).abs();
    if ret.is_finite() { Ok(ret.round_ties_even()) } else { Err(Error::Value("cannot convert float infinity to integer".into())) }
}

/// A number, or a list of messages
fn count_of(j: &PtJson, key: &str) -> Res<i32> {
    match j.data.get(key) {
        None => Ok(0),
        Some(J::Int(n)) => int32(i64::try_from(*n).unwrap_or(i64::MAX)),
        Some(_) => Ok(j.list(key)?.map_or(0, |l| match l {
            J::List(l) => l.len(),
            J::Dict(d) => d.0.len(),
            J::Str(s) => py::len(&s),
            _ => 0,
        }) as i32),
    }
}

/// Writes the fields of the JSON to the test
pub fn update(t: &mut Model, data: &Dict) -> Res<()> {
    let mut j = PtJson::new(data, "test json");
    match data.get("seq_num") {
        None => {}
        Some(v) if !v.is_true() => t.seq_num = 0,
        Some(v) => {
            let n = match v {
                J::Str(s) => py::parse_int(s),
                J::Int(_) | J::Bool(_) | J::Float(_) => j.int("seq_num")?,
                _ => None,
            };
            t.seq_num = int32(n.ok_or_else(|| Error::Value(format!("Field 'seq_num' expected a number but got {}.", v.repr())))?)?;
        }
    }
    t.tag = j.required_str("tag")?;
    j.name = t.tag.clone();
    t.binary = j.str("binary");
    t.cmdline = j.str("cmdline");
    t.description = j.str("description");
    t.status = j.str_or("status", "SUCCESS");

    let scores = if t.status == "FAILED" {
        j.numbers("scores", false)?
    } else {
        match j.float("score")? {
            None => j.numbers("scores", true)?,
            Some(score) if score.abs() <= 1e100 => vec![J::Float(score)],
            Some(_) => return suspicious(format!("{}: 'score' must be a number", t.tag)),
        }
    };
    let deviations = j.numbers("deviations", false)?;
    let zeros = || J::List(vec![J::Int(0); scores.len()]);
    t.scores = J::List(scores.clone()).repr();
    t.deviations = if deviations.is_empty() { zeros() } else { J::List(deviations.clone()) }.repr();

    t.category = j.str("category");
    t.metrics = j.str_or("metrics", "loops/sec");
    t.links = j.dict("links")?.dumps();
    t.attribs = j.dict("attribs")?.dumps();
    t.less_better = j.bool("less_better").unwrap_or(false);
    let expected = growth::parse(&t.tag, data.get("expected"))?;
    (t.threshold, t.strict, t.tolerance, t.score_limit) = (expected.threshold, expected.strict, expected.tolerance, expected.limit);
    t.expected = expected.growth;
    t.style = charts::style(&t.tag, data.get("style"))?.as_ref().map(Into::into);
    t.speedup = growth::parse_speedup(&t.tag, data.get("speedup"))?.as_ref().map(Into::into);
    t.expectations = crate::expectations::parse(&t.tag, data.get("expectations"))?.as_ref().map(Into::into);
    t.rules = crate::rules::parse(&t.tag, data.get("rules"))?.as_ref().map(Into::into);
    t.noise = crate::rules::parse_noise(&t.tag, data.get("noise"))?.as_ref().map(Into::into);
    t.begin = j.datetime_tz("begin")?;
    t.end = j.datetime_tz("end")?;
    t.loops = Some(int32(j.int("loops")?.unwrap_or(0))?);
    if !STATUSES.contains(&t.status.as_str()) {
        let known = J::from(STATUSES.to_vec()).repr();
        return suspicious(format!("invalid 'status' value '{}', must be one of: {known}", t.status));
    }
    t.errors = count_of(&j, "errors")?;
    t.warnings = count_of(&j, "warnings")?;

    let secs = j.float("duration_sec")?.unwrap_or(0.0);
    t.duration = py::interval(&if secs != 0.0 {
        if secs.is_nan() || secs.abs() >= 86400.0 * 999_999_999.0 {
            return Err(Error::Value(format!("cannot convert {} to a duration", py::float_repr(secs))));
        }
        chrono::Duration::seconds(secs.trunc() as i64)
    } else if let (Some(begin), Some(end)) = (t.begin, t.end) {
        end - begin
    } else {
        chrono::Duration::zero()
    });
    t.group = j.str("group");
    t.samples = int32(j.int("samples")?.unwrap_or(scores.len() as i64))?;

    let scores: Vec<f64> = scores.iter().map(number).collect();
    let deviations: Vec<f64> = deviations.iter().map(number).collect();
    let (avg, min, max) =
        if scores.is_empty() { (0.0, 0.0, 0.0) } else { (stats::mean(&scores), stats::min(&scores), stats::max(&scores)) };
    let (avg_dev, min_dev, max_dev) = if !deviations.is_empty() {
        (stats::mean(&deviations), stats::min(&deviations), stats::max(&deviations))
    } else if !scores.is_empty() {
        let dev = stats::std(&scores);
        (dev, dev, dev)
    } else {
        (0.0, 0.0, 0.0)
    };
    (t.avg_score, t.min_score, t.max_score) = (Some(avg), Some(min), Some(max));
    (t.avg_dev, t.min_dev, t.max_dev) = (Some(avg_dev), Some(min_dev), Some(max_dev));
    t.avg_plusmin = Some(percent(avg_dev, avg)?);
    t.min_plusmin = Some(percent(min_dev, min)?);
    t.max_plusmin = Some(percent(max_dev, max)?);
    Ok(())
}

/// What the suite expects from the values of the test
fn expected(t: &Model) -> Option<Expected> {
    let growth = Some(t.expected.clone()).filter(|g| !g.is_empty())?;
    Some(Expected { growth, threshold: t.threshold, strict: t.strict, tolerance: t.tolerance, limit: t.score_limit })
}

/// The database returns an interval in another form than it gets
pub fn same(a: &Model, b: &Model) -> bool {
    py::parse_interval(&a.duration) == py::parse_interval(&b.duration) && *a == Model { duration: a.duration.clone(), ..b.clone() }
}

pub async fn of_job<R: DBRunner>(q: Q<'_, R>, job: i32) -> Res<Vec<Model>> {
    q.all::<Entity>(all_of().add(Column::JobId.eq(job)), &[(Column::SeqNum, Order::Asc), (Column::Id, Order::Asc)]).await
}

/// Which of the uuids the database already has
pub async fn known_uuids<R: DBRunner>(q: Q<'_, R>, uuids: &[Uuid]) -> Res<HashSet<Uuid>> {
    let mut ret = HashSet::new();
    for part in uuids.chunks(BATCH) {
        let found: Vec<(Uuid,)> =
            q.columns::<Entity, _>(all_of().add(Column::Uuid.is_in(part.iter().copied())), |s| s.column(Column::Uuid)).await?;
        ret.extend(found.into_iter().map(|(u,)| u));
    }
    Ok(ret)
}

/// Tests of one job, in no order
pub async fn by_ids<R: DBRunner>(q: Q<'_, R>, job: i32, ids: &[i32]) -> Res<Vec<Model>> {
    q.all::<Entity>(all_of().add(Column::JobId.eq(job)).add(Column::Id.is_in(ids.iter().copied())), &[]).await
}

pub async fn by_uuids<R: DBRunner>(q: Q<'_, R>, job: i32, uuids: &[Uuid]) -> Res<Vec<Model>> {
    let mut ret = vec![];
    for part in uuids.chunks(BATCH) {
        ret.extend(q.all::<Entity>(all_of().add(Column::JobId.eq(job)).add(Column::Uuid.is_in(part.iter().copied())), &[]).await?);
    }
    Ok(ret)
}

pub async fn delete<R: DBRunner>(q: Q<'_, R>, ids: &[i32]) -> Res<()> {
    for part in ids.chunks(BATCH) {
        q.delete::<Entity>(all_of().add(Column::Id.is_in(part.iter().copied()))).await?;
    }
    Ok(())
}

/// The models with id = 0 are new
pub async fn save<R: DBRunner>(q: Q<'_, R>, tests: Vec<Model>) -> Res<()> {
    let mut new = vec![];
    for t in tests {
        if t.id != 0 {
            q.save::<Entity>(t, &[]).await?;
            continue;
        }
        let mut am = ActiveModel::from(t);
        am.id = NotSet;
        am.tenant_id = Set(q.tenant);
        // from() makes the values "unchanged", they would not get to the query
        for col in <Column as sea_orm::Iterable>::iter() {
            if !matches!(col, Column::Id) {
                sea_orm::ActiveModelTrait::reset(&mut am, col);
            }
        }
        new.push(am);
    }
    while !new.is_empty() {
        let rest = new.split_off(new.len().min(INSERT_BATCH));
        q.insert_many::<Entity>(std::mem::replace(&mut new, rest)).await?;
    }
    Ok(())
}

// Groups ###

/// All uploads create their groups in the same order, otherwise two of them could wait for each other forever
pub async fn create_groups<R: DBRunner>(q: Q<'_, R>, tags: BTreeSet<String>) -> Res<()> {
    let mut known: HashSet<String> = HashSet::new();
    let all: Vec<_> = tags.iter().cloned().collect();
    for part in all.chunks(BATCH) {
        let found: Vec<(String,)> = q
            .columns::<test_group::Entity, _>(all_of().add(test_group::Column::Tag.is_in(part.iter().cloned())), |s| {
                s.column(test_group::Column::Tag)
            })
            .await?;
        known.extend(found.into_iter().map(|(t,)| t));
    }
    for tag in tags.into_iter().filter(|t| !known.contains(t)) {
        let am = test_group::ActiveModel {
            title: Set(tag.clone()),
            tag: Set(tag),
            glyphicon: Set(String::new()),
            icon: Set(String::new()),
            ..Default::default()
        };
        q.insert_or_ignore::<test_group::Entity>(am, &[test_group::Column::Tag, test_group::Column::TenantId]).await?;
    }
    Ok(())
}

pub fn group_tags<'a>(tests: impl Iterator<Item = &'a Dict>) -> BTreeSet<String> {
    tests.filter(|t| !t.0.is_empty()).map(|t| PtJson { data: t, name: String::new(), strict: false }.str("group")).collect()
}

/// The groups of the tests of a job
pub async fn groups_of_jobs<R: DBRunner>(q: Q<'_, R>, jobs: &[i32]) -> Res<Vec<J>> {
    let mut ret = vec![];
    let mut seen = HashSet::new();
    for job in jobs {
        let mut tags: Vec<(String, i32)> = q
            .columns::<Entity, _>(all_of().add(Column::JobId.eq(*job)), |s| {
                s.column(Column::Group).column_as(Column::Id.min(), "first").group_by(Column::Group)
            })
            .await?;
        tags.sort_by_key(|(_, first)| *first);
        for (tag, _) in tags {
            if !seen.insert(tag.clone()) {
                continue;
            }
            let cond = || all_of().add(test_group::Column::Tag.eq(&tag));
            let g = match q.first::<test_group::Entity>(cond(), test_group::Column::Id, Order::Asc).await? {
                Some(g) => g,
                None => {
                    create_groups(q, [tag.clone()].into()).await?;
                    q.first::<test_group::Entity>(cond(), test_group::Column::Id, Order::Asc).await?.ok_or(Error::Http404)?
                }
            };
            ret.push(obj! {"id" => g.id, "tag" => g.tag, "title" => g.title, "glyphicon" => g.glyphicon, "icon" => g.icon});
        }
    }
    Ok(ret)
}

// Serializers ###

fn rounded_duration(t: &Model) -> J {
    J::Int(py::round_int(py::seconds(&py::parse_interval(&t.duration))))
}

pub fn simple_json(t: &Model) -> J {
    obj! {
        "id" => t.id, "seq_num" => t.seq_num, "group" => &t.group, "tag" => &t.tag, "category" => &t.category,
        "duration" => rounded_duration(t), "avg_score" => t.avg_score.map(py::float_to_human),
        "avg_plusmin" => t.avg_plusmin.map(py::round_float), "errors" => t.errors, "status" => &t.status,
    }
}

/// `nested` is the test in the JSON of a whole job: its values are not rounded
fn all_fields(t: &Model, nested: bool) -> Dict {
    let J::Dict(mut d) = obj!(
        "id" => t.id, "seq_num" => t.seq_num, "uuid" => t.uuid, "tag" => &t.tag, "binary" => &t.binary, "cmdline" => &t.cmdline,
        "group" => &t.group, "description" => &t.description, "scores" => &t.scores, "scores_rejected" => t.scores_rejected,
        "deviations" => &t.deviations, "deviations_rejected" => t.deviations_rejected, "samples" => t.samples, "category" => &t.category,
        "metrics" => &t.metrics, "links" => &t.links, "attribs" => &t.attribs, "less_better" => t.less_better,
        "expected" => expected(t).map(|e| e.json()),
        "style" => t.style.as_ref().map(J::from), "speedup" => t.speedup.as_ref().map(J::from),
        "expectations" => t.expectations.as_ref().map(J::from), "rules" => t.rules.as_ref().map(J::from),
        "noise" => t.noise.as_ref().map(J::from), "errors" => t.errors,
        "warnings" => t.warnings, "begin" => t.begin.as_ref().map(time_drf), "end" => t.end.as_ref().map(time_drf), "loops" => t.loops,
        "duration" => if nested { J::Str(py::duration_string(&py::parse_interval(&t.duration))) } else { rounded_duration(t) },
        "status" => &t.status,
    ) else {
        return Dict::default();
    };
    if !nested {
        d.set("job", t.job_id);
    }
    d.set("avg_score", if nested { t.avg_score.into() } else { J::from(t.avg_score.map(py::float_to_human)) });
    for (key, value) in
        [("min_score", t.min_score), ("max_score", t.max_score), ("avg_dev", t.avg_dev), ("min_dev", t.min_dev), ("max_dev", t.max_dev)]
    {
        d.set(key, value);
    }
    d.set("avg_plusmin", if nested { t.avg_plusmin.into() } else { J::from(t.avg_plusmin.map(py::round_float)) });
    d.set("min_plusmin", t.min_plusmin);
    d.set("max_plusmin", t.max_plusmin);
    if nested {
        d.set("job", t.job_id);
    }
    d
}

pub fn nested_json(t: &Model) -> J {
    J::Dict(all_fields(t, true))
}

pub async fn detailed_json<R: DBRunner>(q: Q<'_, R>, t: &Model, artifacts: bool) -> Res<J> {
    let mut d = all_fields(t, false);
    d.set("logs", if artifacts { crate::artifact::test_logs(q, t.uuid).await? } else { J::List(vec![]) });
    Ok(J::Dict(d))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(json: &str) -> Res<Model> {
        let J::Dict(d) = py::loads(json.as_bytes())? else { panic!("not an object") };
        let mut t = new(Uuid::nil(), 1, 1);
        update(&mut t, &d).map(|()| t)
    }

    #[test]
    fn scores() {
        let t = parse(r#"{"tag": "a", "scores": [1, 2.5], "errors": ["x", "y"], "warnings": 3}"#).unwrap();
        assert_eq!((t.scores.as_str(), t.deviations.as_str(), t.samples, t.errors, t.warnings), ("[1, 2.5]", "[0, 0]", 2, 2, 3));
        assert_eq!((t.avg_score, t.min_score, t.avg_dev, t.avg_plusmin), (Some(1.75), Some(1.0), Some(0.75), Some(43.0)));
        assert_eq!(parse(r#"{"tag": "a", "score": 5}"#).unwrap().scores, "[5.0]");
        assert_eq!(parse(r#"{"tag": "a", "status": "FAILED"}"#).unwrap().scores, "[]");
    }

    #[test]
    fn wrong_values() {
        for (json, error) in [
            (r#"{"score": 5}"#, "test json: key 'tag' is not found"),
            (r#"{"tag": "a"}"#, "a: key 'scores' is not found"),
            (r#"{"tag": "a", "scores": ["1"]}"#, "a: 'scores' must be a list of numbers"),
            (r#"{"tag": "a", "scores": [NaN]}"#, "a: 'scores' must be a list of numbers"),
            (r#"{"tag": "a", "score": NaN}"#, "a: 'score' must be a number"),
            (r#"{"tag": "a", "score": 1, "loops": 3000000000}"#, "integer out of range"),
            (
                r#"{"tag": "a", "score": 1, "begin": "2020-01-01T00:00:00"}"#,
                "a: 'begin' datetime object must include timezone: 2020-01-01 00:00:00",
            ),
        ] {
            assert_eq!(parse(json).unwrap_err().to_string(), error, "{json}");
        }
        assert!(
            parse(r#"{"tag": "a", "score": 1, "status": "OK"}"#)
                .unwrap_err()
                .to_string()
                .starts_with("invalid 'status' value 'OK', must be one of: ['NOTTESTED', ")
        );
    }

    #[test]
    fn counters_and_uniqueness() {
        let mut tests = vec![];
        for (tag, category, group, status, errors) in
            [("a", "1", "g", "SUCCESS", 0), ("a", "2", "g", "FAILED", 0), ("b", "", "g", "SKIPPED", 0), ("c", "", "g", "SUCCESS", 1)]
        {
            tests.push(Light {
                uuid: new_uuid(),
                seq_num: 1,
                tag: tag.into(),
                category: category.into(),
                group: group.into(),
                status: status.into(),
                errors,
                warnings: 0,
            });
        }
        let expected = Counters { total: 4, completed: 3, failed: 1, errors: 2, warnings: 0, testcases_total: 2, testcases_errors: 2 };
        assert_eq!(count(tests.iter()), expected);
        let mut unique = Unique::default();
        for n in 0..4 {
            unique.check(&tests, n).unwrap();
            unique.check(&tests, n).unwrap();
        }
        tests.push(Light { uuid: new_uuid(), ..tests[0].clone() });
        assert_eq!(
            unique.check(&tests, 4).unwrap_err().to_string(),
            "test with given group ('g'), tag ('a') and category ('1') already exists"
        );
    }
}
