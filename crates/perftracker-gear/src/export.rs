//! The export of a job: one zip file with its results, logs, output, files, and its metrics and dashboards of Grafana.
//! Another server can import it, see `import.rs`.
//!
//! ```text
//! manifest.json          what is inside, and the descriptions of the files
//! job.json               the results as a suite uploads them, see `job_upload.rs`, and some facts about the job
//! logs/client/*          the logs of the load tool
//! logs/server/*          the logs of the tested server
//! output.jsonl           what the suite has printed: [number, stream, time, text] in each line
//! files/*                the other files of the job and of its tests
//! metrics.native         all metrics of the run, in the native format of VictoriaMetrics
//! dashboards/*.json      the dashboards of the suite
//! ```
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::Arc;

use bytes::Bytes;
use sea_orm::ColumnTrait;
use tokio::sync::mpsc;
use toolkit_db::secure::{AccessScope, DBRunner};
use zip::write::SimpleFileOptions;

use crate::app::App;
use crate::contract::{ExportedFile, ExportedRun, Manifest, Upload};
use crate::db::{Q, all_of};
use crate::dbtypes::Uuid;
use crate::entity::artifact::{Column, Model as Artifact};
use crate::entity::job::{Entity, Model};
use crate::error::{Error, Res};
use crate::limits::heavy;
use crate::py::{self, Dict, J};
use crate::transfers::{Phase, Transfer};
use crate::{artifact, dashboards, env_node, job, note, obj, output, test, usage, vm};

pub const FORMAT: &str = "perftracker-job";
pub const VERSION: i64 = 1;
/// The first one is always there
pub const PARTS: [&str; 6] = ["results", "client_logs", "server_logs", "output", "files", "metrics"];

/// What the work in the background needs instead of a request
pub struct Worker {
    pub app: Arc<App>,
    pub scope: Arc<AccessScope>,
    pub tenant: uuid::Uuid,
}

impl Worker {
    pub fn new(cx: &crate::web::Cx) -> Worker {
        Worker { app: cx.app.clone(), scope: cx.scope.clone(), tenant: cx.tenant }
    }
    pub fn q<'a, R: DBRunner>(&'a self, run: &'a R) -> Q<'a, R> {
        Q { run, scope: &self.scope, tenant: self.tenant }
    }
}

struct File {
    part: &'static str,
    /// The job, its tests, or the nodes of its environment
    links: Vec<Uuid>,
    a: Artifact,
}

async fn files<R: DBRunner>(q: Q<'_, R>, job: &Model) -> Res<Vec<File>> {
    let mut owners = vec![job.uuid];
    owners.extend(test::of_job(q, job.id).await?.into_iter().map(|t| t.uuid));
    // For example the configuration of a database
    owners.extend(env_node::of_jobs(q, &[job.id], false).await?.into_values().flatten().map(|n| n.uuid));
    let mut index: HashMap<i32, usize> = HashMap::new();
    let mut ret: Vec<File> = vec![];
    for (owner, a) in artifact::linked(q, &owners, all_of().add(Column::Deleted.eq(false))).await? {
        if let Some(n) = index.get(&a.id) {
            ret[*n].links.push(owner);
            continue;
        }
        index.insert(a.id, ret.len());
        // The whole log of the server belongs to the job, and has no kind
        let is_log = std::path::Path::new(&a.filename).extension().is_some_and(|e| e.eq_ignore_ascii_case("log"));
        let part = match a.kind.as_str() {
            "client_log" => "client_logs",
            "server_log" => "server_logs",
            _ if is_log => "server_logs",
            _ => "files",
        };
        ret.push(File { part, links: vec![owner], a });
    }
    Ok(ret)
}

/// The metrics of the job. None if it can't have any
pub fn run_of(job: &Model) -> Option<vm::Run> {
    let begin = job.begin?.timestamp();
    let is_alive = job::ALIVE.contains(&job::status(job).name.as_str());
    let now = py::now().timestamp();
    let end = if is_alive { now } else { job.end?.timestamp().min(now) };
    Some(vm::Run { name: usage::run_of(job)?, begin, end: end.max(begin + 1) })
}

/// The database has a list and an object as a text
fn untext(from: &mut Dict, keys: &[&str]) {
    for key in keys {
        if let Some(value) = from.get(key).and_then(J::as_str).and_then(|text| py::loads(text.as_bytes()).ok()) {
            from.set(key, value);
        }
    }
}

/// The results as any `PerfTracker` can import them
async fn json_text<R: DBRunner>(q: Q<'_, R>, job: &Model) -> Res<String> {
    let mut json = job::detailed_json(q, job).await?;
    if let Some(json) = json.as_dict_mut() {
        let nodes = env_node::of_jobs(q, &[job.id], false).await?.remove(&job.id).unwrap_or_default();
        json.set("env_nodes", env_node::upload_json(q, &nodes).await?);
        untext(json, &["links"]);
        if let Some(name) = json.get("project").map(|p| p.get("name").clone()) {
            json.set("project_name", name);
        }
        let mut notes = note::for_export(q, job.id).await?;
        if let Some(own) = notes.remove(&note::Place::default()) {
            json.set("notes", own);
        }
        if let Some(J::List(mut tests)) = json.remove("tests") {
            for test in tests.iter_mut().filter_map(J::as_dict_mut) {
                let text = |key: &str| test.get(key).and_then(J::as_str).unwrap_or("").to_owned();
                let place = note::Place { group: text("group"), tag: text("tag"), category: text("category") };
                if let Some(own) = notes.remove(&place) {
                    test.set("notes", own);
                }
                untext(test, &["scores", "deviations", "links", "attribs"]);
                // A suite can send its own duration, in whole seconds. Any other one is the time between the begin and the end
                let duration = test.get("duration").and_then(J::as_str).map(|d| py::seconds(&py::parse_interval(d)));
                if let Some(seconds) = duration.filter(|d| *d > 0.0 && d.fract() == 0.0) {
                    test.set("duration_sec", seconds);
                }
            }
            json.set("tests", J::List(tests));
        }
    }
    Ok(heavy(|| json.dumps_pretty()))
}

// Sizes ###

fn size_json(key: &str, count: usize, size: u64, note: &str) -> J {
    obj! {"key" => key, "count" => count as i64, "size" => size as i64, "note" => note}
}

/// About how much the parts need in the zip file. The metrics have a request of their own, they can take long
pub async fn sizes<R: DBRunner>(app: &App, q: Q<'_, R>, job: &Model) -> Res<J> {
    let text = json_text(q, job).await?;
    let results = heavy(|| {
        let mut zip = flate2::write::DeflateEncoder::new(vec![], flate2::Compression::default());
        zip.write_all(text.as_bytes()).and_then(|()| zip.finish()).map(|z| z.len() as u64)
    })?;
    let files = if app.artifacts_dir().is_some() { files(q, job).await? } else { vec![] };
    let of = |part: &str| {
        let list = files.iter().filter(|f| f.part == part);
        let (count, size) = list.fold((0, 0), |(n, size), f| (n + 1, size + u64::try_from(f.a.size).unwrap_or(0)));
        size_json(part, count, size, "")
    };
    let chars = output::size(q, job.id).await?;
    let parts = PARTS.iter().filter(|p| **p != "metrics").map(|part| match *part {
        "results" => size_json(part, usize::try_from(job.tests_completed).unwrap_or(0), results, ""),
        "output" => size_json(part, usize::from(chars > 0), chars / 6, ""),
        part => of(part),
    });
    let is_live = job::ALIVE.contains(&job::status(job).name.as_str());
    Ok(obj! {"parts" => J::List(parts.collect()), "live" => is_live, "max_size" => app.config.transfer_max_size as i64})
}

pub async fn metrics_size<R: DBRunner>(app: &App, q: Q<'_, R>, job: &Model) -> Res<J> {
    let count = dashboards::with_uids(q, job).await?.len();
    let none = |note: &str| size_json("metrics", count, 0, note);
    let Some(run) = run_of(job).filter(|_| !app.config.metrics_url.is_empty()) else {
        return Ok(none("The server has no metrics of this job"));
    };
    Ok(match vm::amount(app, &run).await {
        Ok(amount) if amount.samples > 0.0 => size_json("metrics", count + 1, amount.packed(), ""),
        Ok(_) => none("The server has no metrics of this job"),
        Err(e) => {
            tracing::warn!(job = job.id, "can't count the metrics of the job: {e}");
            none(&e)
        }
    })
}

// The file ###

enum Msg {
    /// A new file in the zip file, then its data
    Begin(String),
    Data(Bytes),
    /// A whole artifact
    Stored {
        name: String,
        path: PathBuf,
        compression: bool,
        part: &'static str,
        size: u64,
    },
    Progress(&'static str, u64),
    End(&'static str),
}

/// Runs in a thread of its own, because it compresses
fn pack(t: &Arc<Transfer>, mut messages: mpsc::Receiver<Msg>, max_unpacked: u64) -> anyhow::Result<()> {
    let mut zip = zip::ZipWriter::new(std::io::BufWriter::with_capacity(1 << 20, t.open()));
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated).large_file(true);
    let mut missing: HashMap<&str, usize> = HashMap::new();
    let mut buf = vec![0; 256 << 10];
    while let Some(message) = messages.blocking_recv() {
        match message {
            Msg::Begin(name) => zip.start_file(name, options)?,
            Msg::Data(data) => zip.write_all(&data)?,
            Msg::Stored { name, path, compression, part, size } => {
                match artifact::open(&path, compression) {
                    Ok(file) => {
                        zip.start_file(name, options)?;
                        let mut file = file.take(max_unpacked);
                        loop {
                            match file.read(&mut buf) {
                                Ok(0) => break,
                                Ok(n) => zip.write_all(&buf[..n])?,
                                Err(e) => {
                                    tracing::warn!("can't read {}: {e}", path.display());
                                    *missing.entry(part).or_default() += 1;
                                    break;
                                }
                            }
                        }
                    }
                    Err(_) => *missing.entry(part).or_default() += 1,
                }
                t.add(part, size);
            }
            Msg::Progress(part, done) => t.add(part, done),
            Msg::End(part) => {
                if let Some(count) = missing.get(part) {
                    t.note(part, format!("Files that can't be read: {count}"));
                }
                t.end(part);
            }
        }
    }
    zip.finish()?.into_inner().map_err(|e| e.into_error())?.flush()?;
    Ok(())
}

struct Feed(mpsc::Sender<Msg>);

impl Feed {
    async fn send(&self, message: Msg) -> Res<()> {
        self.0.send(message).await.map_err(|_| Error::Internal(anyhow::anyhow!("the export has stopped")))
    }
    async fn file(&self, name: &str, data: impl Into<Bytes>) -> Res<()> {
        self.send(Msg::Begin(name.into())).await?;
        self.send(Msg::Data(data.into())).await
    }
}

/// It must be safe to unpack the file on any system
fn safe_filename(name: &str) -> String {
    let name: String = name.chars().map(|c| if c.is_alphanumeric() || "-_. ()+,=".contains(c) { c } else { '_' }).collect();
    py::cut(name.trim_matches(['.', ' ']), 100).to_owned()
}

async fn feed(cx: &Worker, t: &Arc<Transfer>, id: i32, out: Feed) -> Res<()> {
    let app = &cx.app;
    let conn = app.db.conn()?;
    let q = cx.q(&conn);
    let job = q.get::<Entity>(id.into()).await?.ok_or(Error::Http404)?;
    let selected: Vec<&str> = t.state().parts.iter().map(|p| p.key).collect();
    let has = |part: &str| selected.contains(&part);

    t.begin("results", 1);
    out.file("job.json", json_text(q, &job).await?).await?;
    out.send(Msg::Progress("results", 1)).await?;
    out.send(Msg::End("results")).await?;

    let mut described = vec![];
    let all = if app.artifacts_dir().is_some() { files(q, &job).await? } else { vec![] };
    for (part, folder) in [("client_logs", "logs/client"), ("server_logs", "logs/server"), ("files", "files")] {
        if !has(part) {
            continue;
        }
        let list: Vec<&File> = all.iter().filter(|f| f.part == part).collect();
        let size = |a: &Artifact| u64::try_from(a.size).unwrap_or(0);
        t.begin(part, list.iter().map(|f| size(&f.a)).sum());
        for (n, File { a, links, .. }) in list.into_iter().enumerate() {
            let name = format!("{folder}/{:04}-{}", n + 1, safe_filename(&a.filename));
            described.push(ExportedFile {
                path: name.clone(),
                part: part.to_owned(),
                uuid: a.uuid.to_string(),
                filename: a.filename.clone(),
                description: a.description.clone(),
                mime: a.mime.clone(),
                kind: a.kind.clone(),
                inline: a.inline,
                compression: a.compression,
                ttl_days: Some(a.ttl_days.into()),
                links: links.iter().map(ToString::to_string).collect(),
            });
            let path = artifact::path(app, a.uuid)?;
            out.send(Msg::Stored { name, path, compression: a.compression, part, size: size(a) }).await?;
        }
        out.send(Msg::End(part)).await?;
    }

    if has("output") {
        t.begin("output", output::size(q, id).await?);
        out.send(Msg::Begin("output.jsonl".into())).await?;
        let mut after = -1;
        loop {
            let found = output::read(q, id, after, 0, i64::MAX).await?;
            let chunks = found.get("chunks").as_list().unwrap_or_default();
            let text: String = chunks.iter().map(|c| c.dumps() + "\n").collect();
            let chars: usize = chunks.iter().filter_map(|c| c.as_list()?.get(3)?.as_str()).map(py::len).sum();
            out.send(Msg::Data(text.into())).await?;
            out.send(Msg::Progress("output", chars as u64)).await?;
            after = found.get("next").as_int().and_then(|n| i64::try_from(n).ok()).unwrap_or(after);
            if !found.get("more").is_true() {
                break;
            }
        }
        out.send(Msg::End("output")).await?;
    }

    let run = run_of(&job);
    let mut boards = vec![];
    let mut has_metrics = false;
    if has("metrics") {
        for d in dashboards::with_uids(q, &job).await? {
            let name = format!("dashboards/{}.json", d.uid);
            out.file(&name, d.content).await?;
            boards.push(name);
        }
        match run.as_ref().filter(|_| !app.config.metrics_url.is_empty()) {
            None => t.skip("metrics", "The server has no metrics of this job"),
            Some(run) => has_metrics = metrics(app, t, run, &out).await?,
        }
        out.send(Msg::End("metrics")).await?;
    }
    let manifest = Manifest {
        format: FORMAT.to_owned(),
        version: VERSION,
        server: env!("CARGO_PKG_VERSION").to_owned(),
        exported: py::time_drf(&py::now()).as_str().map(str::to_owned),
        job: job.id.into(),
        uuid: job.uuid.to_string(),
        title: job.title.clone(),
        status: job::status(&job).name.to_string(),
        parts: selected.iter().map(ToString::to_string).collect(),
        output: has("output"),
        metrics: run.filter(|_| has_metrics).map(|r| ExportedRun { run: r.name, begin: r.begin, end: r.end }),
        dashboards: boards,
        files: described,
    };
    out.file("manifest.json", manifest.json().dumps_pretty()).await
}

/// Returns false if there are none. The export goes on without them: the results are worth more
async fn metrics(app: &App, t: &Arc<Transfer>, run: &vm::Run, out: &Feed) -> Res<bool> {
    t.begin("metrics", 0);
    let amount = vm::amount(app, run).await.unwrap_or_default();
    t.begin("metrics", amount.native());
    let mut answer = match vm::export(app, run).await {
        Ok(answer) => answer,
        Err(e) => {
            tracing::warn!(run = run.name, "can't export the metrics: {e}");
            t.skip("metrics", e);
            return Ok(false);
        }
    };
    let mut is_begun = false;
    loop {
        // A part of the metrics would look like all of them
        let piece = answer.chunk().await.map_err(|e| Error::Suspicious(format!("VictoriaMetrics has stopped in the middle: {e}")))?;
        let Some(piece) = piece else { break };
        if !is_begun {
            out.send(Msg::Begin("metrics.native".into())).await?;
            is_begun = true;
        }
        let size = piece.len() as u64;
        out.send(Msg::Data(piece)).await?;
        out.send(Msg::Progress("metrics", size)).await?;
    }
    if !is_begun {
        t.skip("metrics", "The server has no metrics of this job");
    }
    Ok(is_begun)
}

/// The text for the user. What only an administrator can fix is in the log too
pub fn reason(e: Error) -> String {
    match e {
        Error::Resp(resp) => serde_json::from_str::<serde_json::Value>(&resp.text)
            .ok()
            .and_then(|v| Some(v["message"].as_str()?.to_owned()))
            .unwrap_or(resp.text),
        Error::Internal(e) => {
            tracing::error!("{e:?}");
            e.chain().last().map_or_else(String::new, ToString::to_string) // zip hides it: "i/o error"
        }
        e => e.to_string(),
    }
}

/// Makes the file in the background
pub fn start(cx: Worker, t: Arc<Transfer>, job: i32) {
    tokio::spawn(async move {
        let (tx, rx) = mpsc::channel(8);
        let (writer, max) = (t.clone(), cx.app.config.artifacts_max_unpacked_size);
        let writer = tokio::task::spawn_blocking(move || pack(&writer, rx, max));
        let fed = feed(&cx, &t, job, Feed(tx)).await;
        // If the writer has stopped, then only it knows why
        let done = match writer.await {
            Ok(Ok(())) => fed,
            Ok(Err(e)) => Err(Error::Internal(e)),
            Err(e) => Err(Error::Internal(e.into())),
        };
        if t.is_cancelled() {
            return;
        }
        match done {
            Ok(()) => t.finish(Phase::Done, ""),
            Err(e) => {
                let why = reason(e);
                let hint = if why.contains("is larger than") { ". Export it without the data of Grafana or without the logs" } else { "" };
                t.finish(Phase::Failed, format!("{why}{hint}"));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_in_the_zip_file() {
        for (name, safe) in
            [("../../etc/passwd", "_.._etc_passwd"), ("a b.log", "a b.log"), ("C:\\x\n.txt", "C__x_.txt"), ("журнал.log", "журнал.log")]
        {
            assert_eq!(safe_filename(name), safe);
        }
    }
}
