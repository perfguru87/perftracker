//! The import of a job: the zip file of `export.rs`, or a JSON file with results only.
//!
//! The results are saved in one transaction. The logs, the output, the dashboards and the metrics can fail one by one: then
//! the user sees which, and one more import of the same file adds what is missing.
use std::collections::HashMap;
use std::io::{BufReader, Read, Seek};
use std::sync::{Arc, Mutex, PoisonError};

use bytes::Bytes;
use sea_orm::ColumnTrait;
use tokio::sync::mpsc;
use toolkit_db::secure::DBRunner;

use crate::db::{Q, Set, all_of};
use crate::dbtypes::Uuid;
use crate::entity::artifact::Model as Artifact;
use crate::entity::job::{ActiveModel, Column, Entity, Model};
use crate::error::{Error, Res, suspicious};
use crate::export::{FORMAT, PARTS, VERSION, Worker, reason, run_of};
use crate::limits::heavy;
use crate::py::{self, Dict, J};
use crate::transfers::{Cursor, Part, Phase, Progress, Transfer};
use crate::{artifact, dashboards, job, output, server_log, tx, upload, vm};

/// The results have to fit into the memory, the other files do not
const MAX_JSON: u64 = 200 << 20;
const PIECE: usize = 256 << 10;

type Zip = zip::ZipArchive<BufReader<Cursor>>;

fn open(t: &Arc<Transfer>) -> Res<Zip> {
    zip::ZipArchive::new(BufReader::new(t.open())).map_err(|e| Error::Suspicious(format!("can't read the zip file: {e}")))
}

/// Reads a file that must fit into the memory
fn read(mut from: impl Read, name: &str) -> Res<Vec<u8>> {
    let mut data = vec![];
    from.by_ref().take(MAX_JSON + 1).read_to_end(&mut data).map_err(|e| Error::Suspicious(format!("can't read {name}: {e}")))?;
    if data.len() as u64 > MAX_JSON { suspicious(format!("{name} is too large")) } else { Ok(data) }
}

fn entry(zip: &mut Zip, name: &str) -> Res<Vec<u8>> {
    let file = zip.by_name(name).map_err(|e| Error::Suspicious(format!("can't read {name} in the zip file: {e}")))?;
    read(file, name)
}

fn object(data: &[u8], name: &str) -> Res<Dict> {
    match py::loads(data) {
        Ok(J::Dict(d)) => Ok(d),
        Ok(_) => suspicious(format!("{name} must have a JSON object")),
        Err(e) => suspicious(format!("can't read the JSON of {name}: {e}")),
    }
}

/// The manifest and the results. A JSON file has no manifest
fn load(t: &Arc<Transfer>) -> Res<(Option<Dict>, Dict)> {
    let mut magic = vec![];
    t.open().take(4).read_to_end(&mut magic)?;
    if magic != b"PK\x03\x04" {
        let mut file = t.open();
        file.rewind()?;
        return Ok((None, object(&read(file, "the file")?, "the file")?));
    }
    let mut zip = open(t)?;
    if zip.index_for_name("manifest.json").is_none() {
        return suspicious("This zip file is not an export of PerfTracker: it has no manifest.json");
    }
    let manifest = object(&entry(&mut zip, "manifest.json")?, "manifest.json")?;
    let version = manifest.get("version").and_then(J::as_int);
    if manifest.get("format").and_then(J::as_str) != Some(FORMAT) || version.is_none() {
        return suspicious("This zip file is not an export of PerfTracker: its manifest.json has another format");
    }
    if version > Some(VERSION.into()) {
        return suspicious("A newer PerfTracker has made this file. Update this server first");
    }
    Ok((Some(manifest), object(&entry(&mut zip, "job.json")?, "job.json")?))
}

// Links ###

/// The addresses of Grafana in the links have to be the ones of this server
pub struct Links {
    /// `https://this.site/grafana`, None if there is no Grafana
    pub base: Option<String>,
    /// {the uid there: the uid here}
    uids: HashMap<String, String>,
}

impl Links {
    fn uid(&self, uid: &str) -> Option<String> {
        if dashboards::is_own(uid) { Some(uid.to_owned()) } else { self.uids.get(uid).cloned() }
    }
    /// None if the link does not open a run in a dashboard that is here too
    fn url(&self, url: &str) -> Option<String> {
        let (address, query) = url.split_once('?')?;
        let (_, path) = address.split_once("/d/")?;
        let (uid, slug) = path.split_once('/').map_or((path, String::new()), |(uid, slug)| (uid, format!("/{slug}")));
        if !query.split(['&', '#']).any(|p| p.starts_with("var-run=")) {
            return None;
        }
        Some(format!("{}/d/{}{slug}?{query}", self.base.as_ref()?, self.uid(uid)?))
    }
    /// `links` of a job or of a test: an object, or its JSON
    fn rewrite(&self, data: &mut Dict) {
        let links = match data.get("links") {
            Some(J::Dict(links)) => links.clone(),
            Some(J::Str(text)) if text.contains("/d/") => match py::loads(text.as_bytes()) {
                Ok(J::Dict(links)) => links,
                _ => return,
            },
            _ => return,
        };
        let links = links.0.into_iter().map(|(name, url)| {
            let new = url.as_str().and_then(|url| self.url(url));
            (name, new.map_or(url, J::Str))
        });
        data.set("links", Dict(links.collect()));
    }
}

// Results ###

/// (the status, its message). A job that was running there does not run here
fn status(data: &Dict, manifest: &Dict) -> (String, String) {
    let text = |d: &Dict, key: &str| d.get(key).and_then(J::as_str).unwrap_or("").to_owned();
    let (name, message) = (text(manifest, "status"), text(data, "status_msg"));
    match name.as_str() {
        job::COMPLETED | job::ABORTED | job::CANCELLED => (name, py::cut(&py::storable(&message), 512).to_owned()),
        job::STALE => (job::CANCELLED.into(), "The suite had stopped to report before the export".into()),
        _ => (job::CANCELLED.into(), "The job was still running at the time of the export".into()),
    }
}

async fn project<R: DBRunner>(q: Q<'_, R>, t: &Transfer, data: &Dict) -> Res<Option<String>> {
    if t.project != 0 {
        return match q.get::<crate::entity::project::Entity>(t.project).await? {
            Some(p) => Ok(Some(p.name)),
            None => suspicious(format!("project {} doesn't exist", t.project)),
        };
    }
    Ok(data.get("project").and_then(|p| p.get("name").as_str()).map(str::to_owned))
}

async fn results(cx: &Worker, t: &Transfer, mut data: Dict, manifest: Option<&Dict>, links: &Links) -> Res<Model> {
    let conn = cx.app.db.conn()?;
    if let Some(project) = project(cx.q(&conn), t, &data).await? {
        data.set("project_name", project);
    }
    if !t.title.is_empty() {
        data.set("job_title", &t.title);
    }
    let uuid = uuid_of(&data)?;
    if let Some(manifest) = manifest {
        links.rewrite(&mut data);
        if let Some(J::List(mut tests)) = data.remove("tests") {
            heavy(|| tests.iter_mut().filter_map(J::as_dict_mut).for_each(|t| links.rewrite(t)));
            data.set("tests", J::List(tests));
        }
        if let Some(tag) = data.get("regression_original").and_then(|r| r.get("tag").as_str()).map(str::to_owned) {
            data.set("regression_tag", tag);
        }
        // A job that has only begun has no end
        for key in ["end", "begin"] {
            if data.get(key).is_none_or(|v| !v.is_true()) {
                let other = data.get("end").filter(|v| v.is_true()).or(manifest.get("exported")).cloned();
                data.set(key, other);
            }
        }
        if let Some(uids) = data.get("dashboards").and_then(J::as_list) {
            let uids: Vec<String> = uids.iter().filter_map(|u| links.uids.get(u.as_str()?).cloned()).collect();
            data.set("dashboards", uids);
        }
        data.remove("append");
        data.remove("is_edited");
    }
    let status = manifest.map(|m| status(&data, m));
    let duration = data.get("duration").and_then(J::as_int).and_then(|d| i64::try_from(d).ok());
    let duration = duration.and_then(chrono::Duration::try_seconds).filter(|_| manifest.is_some());
    tx!(cx, |q| {
        q.lock_job_uuid(uuid, true).await?;
        let old = job::by_uuid(q, uuid).await?;
        let id = upload::update_job(q, old.unwrap_or_else(|| job::new(uuid)), &data).await?;
        if let Some((status, message)) = status {
            let mut am = ActiveModel { status: Set(status), status_msg: Set(message), ..Default::default() };
            // The active time of a job that was continued on another day
            if let Some(duration) = duration {
                am.duration = Set(py::interval(&duration));
            }
            q.update::<Entity>(am, all_of().add(Column::Id.eq(id))).await?;
        }
        q.get::<Entity>(id.into()).await?.ok_or(Error::Http404)
    })
}

fn uuid_of(data: &Dict) -> Res<Uuid> {
    let text = data.get("uuid").map(J::to_text).unwrap_or_default().to_lowercase();
    py::valid_uuid(&text).ok_or_else(|| Error::Suspicious("the file has no valid 'uuid' of a job".into()))
}

// The other parts ###

async fn dashboards(cx: &Worker, t: &Arc<Transfer>, manifest: &Dict, links: &mut Links) -> Res<()> {
    let names: Vec<String> = strings(manifest.get("dashboards"));
    let mut failed = vec![];
    for name in names.iter().take(20) {
        let imported = async {
            let content = heavy(|| object(&entry(&mut open(t)?, name)?, name)).map(J::Dict)?;
            let uid = content.get("uid").as_str().unwrap_or("").to_owned();
            let mut model = tx!(cx, |q| dashboards::import(q, &content).await)?;
            let conn = cx.app.db.conn()?;
            dashboards::push(&cx.app, cx.q(&conn), &mut model).await?;
            Ok((uid, model))
        };
        match imported.await {
            Ok((uid, model)) => {
                if !model.error.is_empty() {
                    failed.push(format!("'{}' is not in Grafana: {}", model.title, model.error));
                }
                links.uids.insert(uid, model.uid);
            }
            Err(e) => failed.push(format!("{name}: {}", reason(e))),
        }
    }
    if !failed.is_empty() {
        t.note("metrics", format!("Dashboards: {}", failed.join("; ")));
    }
    Ok(())
}

fn strings(list: Option<&J>) -> Vec<String> {
    list.and_then(J::as_list).unwrap_or_default().iter().filter_map(J::as_str).map(str::to_owned).collect()
}

struct File {
    path: String,
    links: Vec<Uuid>,
    a: Artifact,
}

fn described(file: &J) -> Option<File> {
    let text = |key: &str, max: usize| py::cut(&py::storable(file.get(key).as_str().unwrap_or("")), max).to_owned();
    let mut a = artifact::new(py::valid_uuid(&text("uuid", 36).to_lowercase())?);
    (a.filename, a.description, a.mime, a.kind) = (text("filename", 128), text("description", 256), text("mime", 255), text("kind", 32));
    if !a.kind.is_empty() && !artifact::LOG_KINDS.contains(&a.kind.as_str()) {
        return None;
    }
    (a.inline, a.compression) = (file.get("inline").is_true(), file.get("compression").is_true());
    a.ttl_days = file.get("ttl_days").as_int().and_then(|d| i32::try_from(d).ok()).unwrap_or(a.ttl_days).clamp(1, 3650);
    a.expires_dt = (*a.uploaded_dt + chrono::Duration::days(a.ttl_days.into())).into();
    let links = strings(Some(file.get("links"))).iter().filter_map(|u| py::valid_uuid(u)).collect();
    Some(File { path: file.get("path").as_str()?.to_owned(), links, a })
}

struct Counted<'a, R> {
    from: R,
    t: &'a Transfer,
    part: &'a str,
}

impl<R: Read> Read for Counted<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let read = self.from.read(buf)?;
        self.t.add(self.part, read as u64);
        Ok(read)
    }
}

async fn files(cx: &Worker, t: &Arc<Transfer>, manifest: &Dict, part: &'static str) -> Res<()> {
    let all = manifest.get("files").and_then(J::as_list).unwrap_or_default();
    let list: Vec<File> = all.iter().filter(|f| f.get("part").as_str() == Some(part)).filter_map(described).collect();
    if list.is_empty() {
        return Ok(());
    }
    if cx.app.artifacts_dir().is_none() {
        t.skip(part, "This server does not keep files");
        return Ok(());
    }
    let zip = Arc::new(Mutex::new(open(t)?));
    let total = {
        let mut zip = zip.lock().unwrap_or_else(PoisonError::into_inner);
        list.iter().filter_map(|f| zip.by_name(&f.path).ok().map(|e| e.size())).sum()
    };
    t.begin(part, total);
    let max = cx.app.config.artifacts_max_unpacked_size;
    let mut failed = 0;
    for File { path, links, mut a } in list {
        if t.is_cancelled() {
            return suspicious("cancelled");
        }
        let conn = cx.app.db.conn()?;
        let old = artifact::by_uuid(cx.q(&conn), a.uuid).await?;
        let target = artifact::path(&cx.app, a.uuid)?;
        let mut is_new = true;
        if let Some(old) = old {
            is_new = old.deleted || !target.exists();
            a = if is_new { Artifact { id: old.id, tenant_id: old.tenant_id, ..a } } else { old };
        }
        let (zip, t2, compression) = (zip.clone(), t.clone(), a.compression);
        let stored = tokio::task::spawn_blocking(move || -> anyhow::Result<u64> {
            let mut zip = zip.lock().unwrap_or_else(PoisonError::into_inner);
            let file = zip.by_name(&path)?;
            if !is_new {
                t2.add(part, file.size());
                return Ok(0);
            }
            let size = artifact::store(&target, &mut Counted { from: file.take(max), t: &t2, part }, compression)?;
            Ok(size)
        });
        match stored.await.map_err(anyhow::Error::new)? {
            Ok(size) if is_new => a.size = i32::try_from(size).unwrap_or(i32::MAX),
            Ok(_) => {}
            Err(e) => {
                tracing::warn!(uuid = a.uuid.to_string(), "can't import a file: {e:#}");
                failed += 1;
                continue;
            }
        }
        let is_log = is_new && a.kind.is_empty();
        let saved = tx!(cx, |q| artifact::adopt(q, a, &links).await)?;
        if is_log {
            let conn = cx.app.db.conn()?;
            if let Err(e) = server_log::on_upload(&cx.app, cx.q(&conn), &saved).await {
                tracing::warn!("after the import of the artifact {}: {e}", saved.uuid);
            }
        }
    }
    if failed > 0 {
        t.note(part, format!("Files that can't be read or saved: {failed}"));
    }
    Ok(())
}

async fn printed(cx: &Worker, t: &Arc<Transfer>, manifest: &Dict, job: i32) -> Res<()> {
    if !manifest.get("output").is_some_and(J::is_true) {
        return Ok(());
    }
    let lines = heavy(|| entry(&mut open(t)?, "output.jsonl"))?;
    t.begin("output", lines.len() as u64);
    let (max, size) = (cx.app.config.job_output_max_chars, lines.len() as u64);
    tx!(cx, |q| output::replace(q, job, &lines, max).await)?;
    t.add("output", size);
    Ok(())
}

async fn metrics(cx: &Worker, t: &Arc<Transfer>, manifest: &Dict, job: &Model) -> Res<()> {
    let app = &cx.app;
    let Some(there) = manifest.get("metrics").filter(|m| m.is_true()) else {
        t.skip("metrics", "The file has no metrics of this job");
        return Ok(());
    };
    if app.config.metrics_url.is_empty() {
        t.skip("metrics", "This server has no VictoriaMetrics, so the charts of Grafana are not available");
        return Ok(());
    }
    let Some(mut run) = run_of(job) else {
        t.skip("metrics", "The job has no name of its run");
        return Ok(());
    };
    let time = |key: &str| there.get(key).as_int().and_then(|n| i64::try_from(n).ok());
    (run.begin, run.end) = (time("begin").unwrap_or(run.begin), time("end").unwrap_or(run.end));
    let is_broken = app.transfers.is_broken(&run.name);
    let fail = |e: String| Error::Suspicious(e);
    if !is_broken && vm::has(app, &run).await.map_err(fail)? {
        t.skip("metrics", "This server has them already");
        return Ok(());
    }
    let (tx, rx) = mpsc::channel::<std::io::Result<Bytes>>(4);
    let mut zip = open(t)?;
    let size = zip.by_name("metrics.native").map_err(|e| fail(format!("can't read metrics.native in the zip file: {e}")))?.size();
    t.begin("metrics", size);
    let reader = t.clone();
    tokio::task::spawn_blocking(move || {
        let Ok(mut file) = zip.by_name("metrics.native") else { return };
        loop {
            let mut piece = Vec::with_capacity(PIECE);
            let read = file.by_ref().take(PIECE as u64).read_to_end(&mut piece);
            if matches!(read, Ok(0)) {
                return;
            }
            let (size, is_end) = (piece.len() as u64, read.is_err());
            if tx.blocking_send(read.map(|_| piece.into())).is_err() || is_end {
                return;
            }
            reader.add("metrics", size);
        }
    });
    app.transfers.set_broken(&run.name, true);
    vm::import(app, &run, rx).await.map_err(fail)?;
    app.transfers.set_broken(&run.name, false);
    if !vm::has(app, &run).await.map_err(fail)? {
        t.skip("metrics", "VictoriaMetrics has not kept them: they are older than its retention period, see VICTORIAMETRICS_RETENTION");
    }
    Ok(())
}

// All together ###

/// Returns false if the user has to allow to replace the job
async fn run(cx: &Worker, t: &Arc<Transfer>, mut links: Links, update: bool) -> Res<bool> {
    let (manifest, data) = heavy(|| load(t))?;
    let uuid = uuid_of(&data)?;
    let selected = manifest.as_ref().map_or_else(|| vec!["results".to_owned()], |m| strings(m.get("parts")));
    let parts = PARTS.into_iter().filter(|k| *k == "results" || selected.iter().any(|s| s == k));
    t.state().parts = parts.map(|key| Part { key, progress: Progress::Waiting, done: 0, total: 0, note: String::new() }).collect();

    let conn = cx.app.db.conn()?;
    if let Some(old) = job::by_uuid(cx.q(&conn), uuid).await? {
        t.state().job = Some(old.id);
        if job::ALIVE.contains(&job::status(&old).name.as_str()) {
            return suspicious(format!("The job #{} is running on this server, so its results can't be replaced", old.id));
        }
        if !update {
            return Ok(false);
        }
    }
    let has = |key: &str| t.state().parts.iter().any(|p| p.key == key);
    if let Some(manifest) = manifest.as_ref().filter(|_| has("metrics")) {
        dashboards(cx, t, manifest, &mut links).await?;
    }
    t.begin("results", 1);
    let job = results(cx, t, data, manifest.as_ref(), &links).await?;
    t.state().job = Some(job.id);
    t.add("results", 1);
    t.end("results");
    let Some(manifest) = manifest else { return Ok(true) };
    for part in PARTS.into_iter().skip(1).filter(|p| has(p)) {
        t.begin(part, 0);
        let done = match part {
            "output" => printed(cx, t, &manifest, job.id).await,
            "metrics" => metrics(cx, t, &manifest, &job).await,
            part => files(cx, t, &manifest, part).await,
        };
        if t.is_cancelled() {
            return Ok(true);
        }
        if let Err(e) = done {
            t.skip(part, reason(e));
        }
        t.end(part);
    }
    Ok(true)
}

/// Imports the file in the background. `base` is the address of Grafana, see `Links`
pub fn start(cx: Worker, t: Arc<Transfer>, base: Option<String>, update: bool) {
    tokio::spawn(async move {
        let links = Links { base, uids: HashMap::new() };
        let done = run(&cx, &t, links, update).await;
        match done {
            _ if t.is_cancelled() => {}
            Ok(true) => t.finish(Phase::Done, ""),
            Ok(false) => t.finish(Phase::Confirm, ""),
            Err(e) => t.finish(Phase::Failed, reason(e)),
        }
    });
}

/// The address of Grafana of this server for the links. They have to be absolute
pub fn grafana_base(cx: &crate::web::Cx) -> Option<String> {
    let config = &cx.app.config;
    if config.grafana_url.is_empty() {
        return None;
    }
    let url = config.grafana_public_url.trim_end_matches('/');
    if url.contains("://") {
        return Some(url.to_owned());
    }
    let scheme = if crate::security::is_https(&cx.app.trusted_origins, &cx.req) { "https" } else { "http" };
    Some(format!("{scheme}://{}{url}", cx.req.header(http::header::HOST)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::obj;

    #[test]
    fn links() {
        let links = Links { base: Some("https://b/grafana".into()), uids: HashMap::from([("mine".into(), "mine-1234abcd".into())]) };
        for (old, new) in [
            ("http://localhost:8032/grafana/d/perf-run?var-run=a&from=1#x", Some("https://b/grafana/d/perf-run?var-run=a&from=1#x")),
            ("http://a/d/mine/my-title?orgId=1&var-run=a", Some("https://b/grafana/d/mine-1234abcd/my-title?orgId=1&var-run=a")),
            ("http://a/d/other?var-run=a", None),
            ("http://a/d/mine?orgId=1", None),
            ("http://a/wiki", None),
        ] {
            assert_eq!(links.url(old).as_deref(), new, "{old}");
        }
        let mut data = obj! {"links" => r#"{"Run": "http://a/d/mine?var-run=a", "Wiki": "http://a"}"#}.as_dict().cloned().unwrap();
        links.rewrite(&mut data);
        assert_eq!(data.get("links").unwrap().dumps(), r#"{"Run": "https://b/grafana/d/mine-1234abcd?var-run=a", "Wiki": "http://a"}"#);
        assert_eq!(Links { base: None, uids: HashMap::new() }.url("http://a/d/perf-run?var-run=a"), None);
    }

    #[test]
    fn statuses() {
        let status = |name: &str| {
            let manifest = obj! {"status" => name}.as_dict().cloned().unwrap();
            super::status(&obj! {"status_msg" => "why"}.as_dict().cloned().unwrap(), &manifest)
        };
        assert_eq!(status("ABORTED"), ("ABORTED".into(), "why".into()));
        assert_eq!(status("RUNNING").0, "CANCELLED");
        assert!(status("STALE").1.contains("stopped"));
    }
}
