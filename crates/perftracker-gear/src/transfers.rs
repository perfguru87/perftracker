//! The files that take long: an export that the server prepares, and an import that comes in parts.
//!
//! Such a file can have gigabytes, but one request has a limit of its size and of its time, here and in every proxy on the
//! way. So the server makes the file of an export in the background, and a browser sends the file of an import in many small
//! requests. The page asks for the progress.
//!
//! The files have no names, so they disappear together with the server, or when nobody has used them for a while.
use std::collections::{HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::unix::fs::FileExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use anyhow::Context;
use axum::body::Body;
use bytes::Bytes;
use http::header;
use uuid::Uuid;

use crate::app::App;
use crate::error::{Error, Res};
use crate::obj;
use crate::py::{Dict, J};
use crate::web::{Cx, Resp};

/// How many files the server has at once. Anybody can ask for them, and they need a lot of disk
const MAX_COUNT: usize = 8;
/// The ones that have ended and have no file any more, for the pages that still ask about them
const MAX_ENDED: usize = 50;
/// A ready file, and an import that waits for its next part or for an answer of the user
const KEEP: Duration = Duration::from_secs(3600);
/// A user needs time to see that a file is ready
const SHOWN: Duration = Duration::from_secs(600);
const CHECK: Duration = Duration::from_secs(60);
const CHUNK_SIZE: usize = 256 << 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// The browser sends the file
    Uploading,
    Running,
    /// The server has this job already: the user must allow to replace it
    Confirm,
    Done,
    Failed,
}

impl Phase {
    fn name(self) -> &'static str {
        match self {
            Phase::Uploading => "uploading",
            Phase::Running => "running",
            Phase::Confirm => "confirm",
            Phase::Done => "done",
            Phase::Failed => "failed",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Progress {
    Waiting,
    Running,
    Done,
    /// It is not in the file, or this server can't take it. `note` says why
    Skipped,
}

/// A part of a job: its results, its logs, ...
#[derive(Debug, Clone)]
pub struct Part {
    pub key: &'static str,
    pub progress: Progress,
    pub done: u64,
    pub total: u64,
    pub note: String,
}

#[derive(Debug)]
pub struct State {
    pub phase: Phase,
    pub parts: Vec<Part>,
    pub message: String,
    pub size: u64,
    pub job: Option<i32>,
    touched: Instant,
}

pub struct Transfer {
    pub uuid: Uuid,
    pub tenant: Uuid,
    /// 0: the project that the file names
    pub project: i64,
    pub filename: String,
    /// The new title of an imported job, if it is not empty
    pub title: String,
    /// The size of the file of an import, 0 for an export
    pub expected: u64,
    file: std::fs::File,
    max_size: u64,
    cancelled: AtomicBool,
    /// Only one request writes the next part
    pub writing: tokio::sync::Mutex<()>,
    state: Mutex<State>,
}

impl Transfer {
    pub fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
    /// Changes a part of the progress
    pub fn part(&self, key: &str, change: impl FnOnce(&mut Part)) {
        if let Some(part) = self.state().parts.iter_mut().find(|p| p.key == key) {
            change(part);
        }
    }
    pub fn begin(&self, key: &str, total: u64) {
        self.part(key, |p| (p.progress, p.total) = (Progress::Running, total));
    }
    pub fn add(&self, key: &str, done: u64) {
        self.part(key, |p| p.done += done);
    }
    pub fn end(&self, key: &str) {
        self.part(key, |p| {
            if p.progress != Progress::Skipped {
                p.progress = Progress::Done;
            }
        });
    }
    pub fn skip(&self, key: &str, note: impl Into<String>) {
        self.part(key, |p| (p.progress, p.note) = (Progress::Skipped, note.into()));
    }
    pub fn note(&self, key: &str, note: impl Into<String>) {
        self.part(key, |p| p.note = note.into());
    }
    pub fn finish(&self, phase: Phase, message: impl Into<String>) {
        {
            let mut state = self.state();
            (state.phase, state.message, state.touched) = (phase, message.into(), Instant::now());
        }
        // Nobody needs the file, and it can have gigabytes
        if !self.has_file()
            && let Err(e) = self.file.set_len(0)
        {
            tracing::warn!("can't free the file of a transfer: {e}");
        }
    }
    /// Only a ready export and an import that goes on need the file
    fn has_file(&self) -> bool {
        match self.state().phase {
            Phase::Failed => false,
            Phase::Done => self.expected == 0,
            _ => true,
        }
    }
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }
    /// A reader or a writer with its own position
    pub fn open(self: &Arc<Self>) -> Cursor {
        Cursor { transfer: self.clone(), position: 0 }
    }
    pub fn write_at(&self, data: &[u8], offset: u64) -> std::io::Result<()> {
        self.file.write_all_at(data, offset)?;
        let mut state = self.state();
        (state.size, state.touched) = (state.size.max(offset + data.len() as u64), Instant::now());
        Ok(())
    }
    pub fn json(&self) -> J {
        let state = self.state();
        let parts = state.parts.iter().map(|p| {
            let progress = match p.progress {
                Progress::Waiting => "waiting",
                Progress::Running => "running",
                Progress::Done => "done",
                Progress::Skipped => "skipped",
            };
            obj! {"key" => p.key, "state" => progress, "done" => p.done as i64, "total" => p.total as i64, "note" => &p.note}
        });
        obj! {
            "uuid" => self.uuid.to_string(), "state" => state.phase.name(), "message" => &state.message, "filename" => &self.filename,
            "size" => state.size as i64, "expected" => self.expected as i64, "job" => state.job.map(i64::from),
            "parts" => J::List(parts.collect()),
        }
    }
    /// The file for a download
    pub fn content(self: &Arc<Self>) -> Resp {
        let size = {
            let mut state = self.state();
            state.touched = Instant::now();
            state.size
        };
        let (tx, rx) = tokio::sync::mpsc::channel::<std::io::Result<Bytes>>(2);
        let mut file = self.open().take(size);
        tokio::task::spawn_blocking(move || {
            loop {
                let mut chunk = Vec::with_capacity(CHUNK_SIZE);
                let read = file.by_ref().take(CHUNK_SIZE as u64).read_to_end(&mut chunk);
                if matches!(read, Ok(0)) || tx.blocking_send(read.map(|_| chunk.into())).is_err() {
                    return;
                }
            }
        });
        let mut resp = Resp::new(200, "application/zip", "");
        resp.size = None;
        resp.body = sync_wrapper::SyncWrapper::new(Body::from_stream(tokio_stream::wrappers::ReceiverStream::new(rx)));
        resp.with(header::CONTENT_LENGTH, &size.to_string())
            .with(header::CONTENT_DISPOSITION, &format!("attachment; filename=\"{}\"", self.filename))
    }
}

/// It stops with an error when the user cancels, or when the file is too big
pub struct Cursor {
    transfer: Arc<Transfer>,
    position: u64,
}

impl Cursor {
    fn check(&self) -> std::io::Result<()> {
        if self.transfer.is_cancelled() { Err(std::io::Error::other("cancelled")) } else { Ok(()) }
    }
}

impl Read for Cursor {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.check()?;
        let read = self.transfer.file.read_at(buf, self.position)?;
        self.position += read as u64;
        Ok(read)
    }
}

impl Write for Cursor {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.check()?;
        if self.position + buf.len() as u64 > self.transfer.max_size {
            return Err(std::io::Error::other(TooBig(self.transfer.max_size)));
        }
        self.transfer.write_at(buf, self.position)?;
        self.position += buf.len() as u64;
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Seek for Cursor {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        let position = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::Current(n) => self.position.checked_add_signed(n),
            SeekFrom::End(n) => self.transfer.state().size.checked_add_signed(n),
        };
        self.position = position.ok_or_else(|| std::io::Error::from(std::io::ErrorKind::InvalidInput))?;
        Ok(self.position)
    }
}

#[derive(Debug, thiserror::Error)]
#[error("The file is larger than {}", size(*.0))]
pub struct TooBig(u64);

/// 4 GB, 1.5 MB
pub fn size(bytes: u64) -> String {
    let (value, unit) =
        if bytes >= 1 << 30 { (bytes as f64 / f64::from(1 << 30), "GB") } else { (bytes as f64 / f64::from(1 << 20), "MB") };
    format!("{} {unit}", (value * 10.0).round() / 10.0)
}

#[derive(Default)]
pub struct Transfers {
    all: Mutex<HashMap<Uuid, Arc<Transfer>>>,
    /// The runs with only a part of their metrics: their import has failed
    broken: Mutex<HashSet<String>>,
}

pub struct New {
    pub project: i64,
    pub filename: String,
    pub title: String,
    pub expected: u64,
    pub parts: Vec<&'static str>,
}

impl Transfers {
    fn all(&self) -> MutexGuard<'_, HashMap<Uuid, Arc<Transfer>>> {
        self.all.lock().unwrap_or_else(PoisonError::into_inner)
    }
    pub fn is_broken(&self, run: &str) -> bool {
        self.broken.lock().unwrap_or_else(PoisonError::into_inner).contains(run)
    }
    pub fn set_broken(&self, run: &str, is_broken: bool) {
        let mut broken = self.broken.lock().unwrap_or_else(PoisonError::into_inner);
        if is_broken { _ = broken.insert(run.to_owned()) } else { _ = broken.remove(run) }
    }
}

pub fn add(app: &Arc<App>, tenant: Uuid, new: New) -> Res<Arc<Transfer>> {
    let part = |key| Part { key, progress: Progress::Waiting, done: 0, total: 0, note: String::new() };
    let phase = if new.expected > 0 { Phase::Uploading } else { Phase::Running };
    let state = State {
        phase,
        parts: new.parts.into_iter().map(part).collect(),
        message: String::new(),
        size: 0,
        job: None,
        touched: Instant::now(),
    };
    let transfer = Arc::new(Transfer {
        uuid: Uuid::new_v4(),
        tenant,
        project: new.project,
        filename: new.filename,
        title: new.title,
        expected: new.expected,
        file: tempfile::tempfile().context("can't create a temporary file")?,
        max_size: app.config.transfer_max_size,
        cancelled: AtomicBool::new(false),
        writing: Default::default(),
        state: Mutex::new(state),
    });
    {
        let mut all = app.transfers.all();
        // The oldest file that is ready gives its place, if there was time to download it
        let oldest = |all: &HashMap<Uuid, Arc<Transfer>>, is_free: &dyn Fn(&Transfer) -> bool| {
            all.values().filter(|t| is_free(t)).min_by_key(|t| t.state().touched).map(|t| t.uuid)
        };
        if all.values().filter(|t| t.has_file()).count() >= MAX_COUNT {
            let is_ready = |t: &Transfer| t.has_file() && t.state().phase == Phase::Done && t.state().touched.elapsed() >= SHOWN;
            let Some(uuid) = oldest(&all, &is_ready) else {
                let text = format!("The server works on {MAX_COUNT} other exports and imports, try again later");
                return Err(Error::Resp(Box::new(Resp::message(429, text).with(header::RETRY_AFTER, "60"))));
            };
            all.remove(&uuid);
        }
        if all.values().filter(|t| !t.has_file()).count() >= MAX_ENDED
            && let Some(uuid) = oldest(&all, &|t| !t.has_file())
        {
            all.remove(&uuid);
        }
        all.insert(transfer.uuid, transfer.clone());
    }
    let (app, uuid) = (app.clone(), transfer.uuid);
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(CHECK).await;
            let Some(transfer) = app.transfers.all().get(&uuid).cloned() else { return };
            let is_old = {
                let state = transfer.state();
                state.phase != Phase::Running && state.touched.elapsed() >= KEEP
            };
            if is_old {
                app.transfers.all().remove(&uuid);
                return;
            }
        }
    });
    Ok(transfer)
}

/// The uuid is a secret of the browser that has begun the transfer
pub fn find(cx: &Cx, uuid: &str) -> Res<Arc<Transfer>> {
    let uuid = Uuid::parse_str(uuid).map_err(|_| Error::Http404)?;
    let found = cx.app.transfers.all().get(&uuid).cloned();
    found.filter(|t| t.tenant == cx.tenant).ok_or(Error::Http404)
}

pub fn cancel(app: &App, transfer: &Transfer) {
    transfer.cancelled.store(true, Ordering::Relaxed);
    app.transfers.all().remove(&transfer.uuid);
}

/// The keys of the parts that the user has selected. The results are always there
pub fn selected(data: &Dict, known: &[&'static str]) -> Res<Vec<&'static str>> {
    let Some(list) = data.get("parts").filter(|p| !p.is_null()) else { return Ok(known.to_vec()) };
    let wanted: Option<Vec<&str>> = list.as_list().and_then(|l| l.iter().map(J::as_str).collect());
    let Some(wanted) = wanted.filter(|w| w.iter().all(|k| known.contains(k))) else {
        return Err(Error::Value(format!("'parts' must be a list of: {}", known.join(", "))));
    };
    Ok(known.iter().copied().filter(|k| *k == known[0] || wanted.contains(k)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        assert_eq!([size(4 << 30), size(1_610_612_736), size(1_572_864)], ["4 GB", "1.5 GB", "1.5 MB"]);
    }

    #[test]
    fn parts() {
        let known = ["results", "files", "metrics"];
        let select = |parts: J| selected(&obj! {"parts" => parts}.as_dict().cloned().unwrap(), &known);
        assert_eq!(select(J::Null).unwrap(), known);
        assert_eq!(select(J::List(vec!["metrics".into()])).unwrap(), ["results", "metrics"]);
        assert!(select(J::List(vec!["other".into()])).is_err() && select(1.into()).is_err());
    }
}
