//! The errors in the server logs, which are attached to the jobs as artifacts.
//!
//! An error belongs to a job or a test when the time of its line is between their begin and end. The same rules are in
//! parseLog() of static/js/pt_new.js, which shows the lines of a log
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read};
use std::sync::LazyLock;

use regex::Regex;
use sea_orm::sea_query::{Expr, ExprTrait, Func};
use sea_orm::{ColumnTrait, Condition};
use toolkit_db::secure::DBRunner;

use crate::app::App;
use crate::artifact;
use crate::db::{Q, Set, all_of};
use crate::dbtypes::Uuid;
use crate::entity::artifact::{Column, Entity, Model};
use crate::entity::{artifact_log_errors as saved, job};
use crate::error::Res;
use crate::py::{self, J, Parsed, Time};

const MAX_LOGS: usize = 3; // of a job
const MAX_FILE_SIZE: i32 = 1000 * 1000; // as it is stored, usually compressed
const MAX_TEXT_SIZE: usize = 16 << 20;
const MAX_LINE_SIZE: u64 = 64 << 10;
const MAX_JOBS: usize = 200;

static COLOR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\x1b\[[0-9;]*m").expect("regex"));
static LEVEL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(FATAL|CRITICAL|PANIC|ERROR|WARNING|WARN)\b").expect("regex"));
/// A quick check, colors can split a word
static MAYBE: LazyLock<regex::bytes::Regex> =
    LazyLock::new(|| regex::bytes::Regex::new(r"(?i-u)FATAL|CRITICAL|PANIC|ERROR|\x1b").expect("regex"));
static TIME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"[0-9]{4}-[0-9]{2}-[0-9]{2}[T ][0-9]{2}:[0-9]{2}:[0-9]{2}(?:[.,][0-9]+)?(?:Z|[+-][0-9]{2}:?[0-9]{2})?").expect("regex")
});

fn is_log() -> Condition {
    let is_named = Func::upper(Expr::col(Column::Filename)).like("%.LOG");
    all_of().add(Condition::any().add(Column::Mime.like("text/plain%")).add(is_named)).add(Column::Size.lt(MAX_FILE_SIZE))
}

/// The time of the error in the line, in milliseconds. A time without a zone is in UTC
fn error_time(line: &str) -> Option<i64> {
    let line = COLOR.replace_all(line, "");
    let level = LEVEL.find(py::cut(&line, 400))?;
    if level.as_str().starts_with(['W', 'w']) {
        return None;
    }
    let time = TIME.find(py::cut(&line, 80))?.as_str().replace(',', ".");
    match py::parse_datetime(&time).ok()?? {
        Parsed::Aware(t) => Some(t.timestamp_millis()),
        Parsed::Naive(t) => Some(t.and_utc().timestamp_millis()),
    }
}

/// The sorted times of the lines with errors
fn error_times(file: impl Read) -> std::io::Result<Vec<i64>> {
    let mut file = BufReader::new(file);
    let (mut size, mut times, mut line) = (0, vec![], vec![]);
    while size < MAX_TEXT_SIZE {
        line.clear();
        if file.by_ref().take(MAX_LINE_SIZE).read_until(b'\n', &mut line)? == 0 {
            break;
        }
        size += line.len();
        if MAYBE.is_match(&line) {
            times.extend(error_time(&String::from_utf8_lossy(&line)));
        }
    }
    times.sort_unstable();
    Ok(times)
}

/// Reads the log, and saves the result so that the log is read only once
async fn parse<R: DBRunner>(app: &App, q: Q<'_, R>, a: &Model) -> Res<Option<Vec<i64>>> {
    let (path, compression) = (artifact::path(app, a.uuid)?, a.compression);
    let times = tokio::task::spawn_blocking(move || artifact::open(&path, compression).and_then(error_times)).await;
    // No file, or it is not what it should be
    let Ok(Ok(times)) = times else { return Ok(None) };
    let bytes: Vec<u8> = times.iter().flat_map(|t| t.to_le_bytes()).collect();
    let am = saved::ActiveModel { artifact_id: Set(a.id), uploaded_dt: Set(a.uploaded_dt), times: Set(bytes), tenant_id: Set(q.tenant) };
    let same = all_of().add(saved::Column::ArtifactId.eq(a.id));
    let result = match q.update::<saved::Entity>(am.clone(), same).await {
        Ok(0) => q.insert_or_ignore::<saved::Entity>(am, &[saved::Column::ArtifactId]).await,
        other => other.map(|_| ()),
    };
    if let Err(e) = result {
        tracing::info!("can't save the errors of the log {}, it can be already deleted: {e}", a.uuid);
    }
    Ok(Some(times))
}

/// Called after an upload, so that the pages do not wait for it
pub async fn on_upload<R: DBRunner>(app: &App, q: Q<'_, R>, a: &Model) -> Res<()> {
    if q.count::<Entity>(is_log().add(Column::Id.eq(a.id))).await? > 0 {
        parse(app, q, a).await?;
    }
    Ok(())
}

/// Counts the errors of many jobs with a few queries
pub struct LogErrors(HashMap<Uuid, Vec<Vec<i64>>>);

impl LogErrors {
    pub async fn load<R: DBRunner>(app: &App, q: Q<'_, R>, jobs: impl Iterator<Item = &job::Model>) -> Res<Self> {
        let mut ret = LogErrors(HashMap::new());
        if app.artifacts_dir().is_none() {
            return Ok(ret);
        }
        let uuids: Vec<Uuid> = jobs.take(MAX_JOBS).map(|j| j.uuid).collect();
        let mut logs: HashMap<Uuid, Vec<Model>> = HashMap::new();
        for (uuid, a) in artifact::linked(q, &uuids, is_log().add(Column::Deleted.eq(false))).await? {
            let list = logs.entry(uuid).or_default();
            if list.len() < MAX_LOGS {
                list.push(a);
            }
        }
        let ids: Vec<i32> = logs.values().flatten().map(|a| a.id).collect();
        let known = q.all::<saved::Entity>(all_of().add(saved::Column::ArtifactId.is_in(ids)), &[]).await?;
        let known: HashMap<i32, saved::Model> = known.into_iter().map(|s| (s.artifact_id, s)).collect();
        for (uuid, list) in logs {
            for a in list {
                // Another time of the upload means another file
                let times = match known.get(&a.id).filter(|s| s.uploaded_dt == a.uploaded_dt) {
                    Some(s) => Some(s.times.as_chunks::<8>().0.iter().map(|b| i64::from_le_bytes(*b)).collect()),
                    None => parse(app, q, &a).await?,
                };
                if let Some(times) = times {
                    ret.0.entry(uuid).or_default().push(times);
                }
            }
        }
        Ok(ret)
    }

    /// The sorted times of the errors of each log of the job, in milliseconds. None if the job has no log
    pub fn times(&self, job: &job::Model) -> Option<&[Vec<i64>]> {
        self.0.get(&job.uuid).map(Vec::as_slice)
    }

    /// None if the job has no log
    pub fn count(&self, job: &job::Model, begin: Option<Time>, end: Option<Time>) -> Option<i64> {
        let (logs, begin, end) = (self.0.get(&job.uuid)?, begin?.timestamp_millis(), end?.timestamp_millis());
        let count = |times: &Vec<i64>| times.partition_point(|t| *t <= end) as i64 - times.partition_point(|t| *t < begin) as i64;
        Some(logs.iter().map(count).sum())
    }
}

/// Adds `log_errors` to the serialized jobs
pub async fn add_log_errors<R: DBRunner>(app: &App, q: Q<'_, R>, jobs: &[job::Model], rows: Vec<J>) -> Res<Vec<J>> {
    let with_times = jobs.iter().filter(|j| j.begin.is_some() && j.end.is_some()); // the others have no count
    let errors = LogErrors::load(app, q, with_times).await?;
    let add = |(job, mut row): (&job::Model, J)| {
        if let J::Dict(d) = &mut row {
            d.set("log_errors", errors.count(job, job.begin, job.end));
        }
        row
    };
    Ok(jobs.iter().zip(rows).map(add).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_of_a_log() {
        let log = "1970-01-01T00:00:03Z ERROR late\n\
                   1970-01-01 00:00:01,5 [error] no zone\n\
                   1970-01-01T01:00:02+01:00 \x1b[31mFA\x1b[0mTAL color\n\
                   1970-01-01T00:00:04Z WARN an error in the text\n\
                   1970-01-01T00:00:05Z INFO errors: 5\n\
                   ERROR without a time\n\
                   1970-13-01T00:00:05Z ERROR a wrong time\n";
        assert_eq!(error_times(log.as_bytes()).unwrap(), [1500, 2000, 3000]);
    }
}
