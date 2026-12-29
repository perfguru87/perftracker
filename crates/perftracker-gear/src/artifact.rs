//! An artifact is a file (tgz, txt, log, html, etc) that can be linked to any objects: tests, jobs, regressions, hosts.
//!
//! The logs of a test are what the tested server and the load tool wrote while the test ran
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use axum::body::Body;
use bytes::Bytes;
use http::header;
use sea_orm::{ColumnTrait, Condition, Order};
use toolkit_db::secure::DBRunner;

use crate::app::App;
use crate::db::{NotSet, Q, Set, all_of, in_select, int4};
use crate::dbtypes::Uuid;
use crate::entity::artifact::{ActiveModel, Column, Entity, Model};
use crate::entity::{artifact_link as link, job, test};
use crate::error::{Error, Res};
use crate::obj;
use crate::py::{self, Dict, J, PtJson, time_drf};
use crate::web::{Cx, Resp};

pub const LOG_KINDS: [&str; 2] = ["server_log", "client_log"];
/// The source code of the suite of a job in one JSON file, see `perftrackerlib.code`
pub const SOURCE: &str = "source";

pub fn is_kind(kind: &str) -> bool {
    kind.is_empty() || kind == SOURCE || LOG_KINDS.contains(&kind)
}

const GC_PERIOD: Duration = Duration::from_secs(3600);
/// In one pass, an upload must not wait for more
const GC_MAX_FILES: u64 = 1000;
const CHUNK_SIZE: usize = 256 << 10;

fn path_in(dir: &Path, uuid: Uuid) -> PathBuf {
    let u = uuid.to_string();
    dir.join(&u[0..2]).join(&u[2..4]).join(&u[4..6]).join(&u[6..8]).join(&u[9..]).join(&u)
}

fn dir(app: &App) -> Res<PathBuf> {
    app.artifacts_dir().ok_or_else(|| crate::error::Error::Suspicious("Artifacts storage is not enabled".into()))
}

pub fn path(app: &App, uuid: Uuid) -> Res<PathBuf> {
    Ok(path_in(&dir(app)?, uuid))
}

pub async fn by_uuid<R: DBRunner>(q: Q<'_, R>, uuid: Uuid) -> Res<Option<Model>> {
    q.first::<Entity>(all_of().add(Column::Uuid.eq(uuid)), Column::Id, Order::Asc).await
}

pub fn new(uuid: Uuid) -> Model {
    let now = py::now();
    Model {
        id: 0,
        uuid,
        description: String::new(),
        mime: String::new(),
        deleted: false,
        uploaded_dt: now,
        ttl_days: 180,
        deleted_dt: None,
        expires_dt: now,
        size: 0,
        inline: false,
        compression: false,
        filename: "artifact".into(),
        kind: String::new(),
        tenant_id: uuid::Uuid::nil(),
    }
}

fn bad<T>(message: impl Into<String>) -> Res<T> {
    Err(Error::Resp(Box::new(Resp::message(400, message))))
}

/// Changes the given fields, and the file if there is one
pub async fn update(cx: &Cx, mut a: Model, data: &Dict, file: Option<Bytes>, is_upload: bool) -> Res<(Model, Resp)> {
    let exists = a.id != 0;
    let j = PtJson::new(data, "artifact json");
    let mut uuids = [vec![], vec![]];
    let mut read = || -> Res<()> {
        a.description = j.str_or("description", &a.description);
        a.kind = j.str_or("kind", &a.kind);
        // A new log lives for 90 days, any other new file for 180
        let is_new_log = !exists && LOG_KINDS.contains(&a.kind.as_str());
        let ttl = if is_new_log { cx.app.config.artifacts_log_ttl_days } else { a.ttl_days };
        a.ttl_days = crate::test::int32(j.int("ttl_days")?.unwrap_or(ttl.into()))?;
        a.filename = j.str_or("filename", &a.filename);
        a.mime = j.str_or("mime", &a.mime);
        a.uploaded_dt = py::now();
        a.expires_dt = chrono::Duration::try_days(a.ttl_days.into())
            .and_then(|ttl| a.uploaded_dt.checked_add_signed(ttl))
            .filter(|t| (1..=9999).contains(&chrono::Datelike::year(t)))
            .ok_or_else(|| Error::Suspicious("'ttl_days' is too big".into()))?
            .into();
        a.inline = j.bool("inline").unwrap_or(a.inline);
        a.compression = j.bool("compression").unwrap_or(a.compression);
        for (key, out) in ["linked_uuids", "unlinked_uuids"].into_iter().zip(&mut uuids) {
            match j.list(key)? {
                None => {}
                Some(J::List(l)) => *out = l,
                Some(_) => return Err(Error::Suspicious(format!("artifact json: '{key}' must be a list"))),
            }
        }
        Ok(())
    };
    if let Err(e) = read() {
        return bad(e.to_string());
    }
    if a.mime.is_empty() {
        a.mime = mime_guess::from_path(&a.filename).first_raw().unwrap_or("application/octet-stream").into();
    }
    if !is_kind(&a.kind) {
        return bad(format!("'kind' must be empty or one of: {}, {SOURCE}", LOG_KINDS.join(", ")));
    }
    for (name, value, max) in [("filename", &a.filename, 128), ("description", &a.description, 256), ("mime", &a.mime, 255)] {
        if py::len(value) > max {
            return bad(format!("'{name}' is too long, the limit is {max} characters"));
        }
    }
    if file.is_none() && (is_upload || !exists) {
        return bad("can't get file data");
    }
    let mut links = [vec![], vec![]];
    for ((list, what), out) in uuids.iter().zip(["link", "unlink"]).zip(&mut links) {
        for u in list {
            match u.as_str().and_then(py::valid_uuid) {
                Some(u) => out.push(u),
                None => return bad(format!("trying to {what} resource with invalid UUID format: {}", u.to_text())),
            }
        }
    }
    if let Some(data) = &file {
        a.size = crate::test::int32(data.len() as i64)?;
        a.deleted = false;
        a.deleted_dt = None;
    }

    let file = match file {
        Some(data) => Some((path(&cx.app, a.uuid)?, data)),
        None => None,
    };
    let saved = crate::tx!(cx, |q| {
        a = save_row(q, a).await?;
        update_links(q, a.id, &links[0], &links[1]).await?;
        // The last step: nothing can fail after it and leave a file without its record
        if let Some((path, data)) = file {
            save_file(path, data).await?;
        }
        Ok(a)
    })?;
    let what = if exists { "updated" } else { "created" };
    let message = format!("Artifact has been {what}, uuid: {}", saved.uuid);
    let resp = Resp::json(obj! {"message" => message, "uuid" => saved.uuid});
    Ok((saved, resp))
}

async fn save_row<R: DBRunner>(q: Q<'_, R>, a: Model) -> Res<Model> {
    if a.id != 0 {
        q.save::<Entity>(a.clone(), &[]).await?;
        return Ok(a);
    }
    let mut am = ActiveModel::from(a);
    for col in <Column as sea_orm::Iterable>::iter() {
        sea_orm::ActiveModelTrait::reset(&mut am, col);
    }
    am.id = NotSet;
    am.tenant_id = NotSet;
    q.insert::<Entity>(am).await
}

/// Saves the description of an artifact that has come with a job from another server. Its file is already here
pub async fn adopt<R: DBRunner>(q: Q<'_, R>, a: Model, links: &[Uuid]) -> Res<Model> {
    let a = save_row(q, a).await?;
    update_links(q, a.id, links, &[]).await?;
    Ok(a)
}

/// The same as `save_file`, for a file that can be too big for the memory. Returns the size of the stored file
pub fn store(path: &Path, from: &mut dyn Read, compression: bool) -> std::io::Result<u64> {
    use std::io::Write;
    std::fs::create_dir_all(path.parent().unwrap_or(path))?;
    let tmp = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4().simple()));
    let mut write = || {
        let mut file = std::io::BufWriter::new(std::fs::File::create(&tmp)?);
        if compression {
            let mut zip = bzip2::write::BzEncoder::new(&mut file, bzip2::Compression::best());
            std::io::copy(from, &mut zip)?;
            zip.finish()?;
        } else {
            std::io::copy(from, &mut file)?;
        }
        file.flush()?;
        std::fs::rename(&tmp, path)?;
        Ok(std::fs::metadata(path)?.len())
    };
    let result = write();
    if result.is_err() {
        _ = std::fs::remove_file(&tmp);
    }
    result
}

async fn save_file(path: PathBuf, data: Bytes) -> Res<()> {
    let fail = |message: String| Err(Error::Resp(Box::new(Resp::message(500, message))));
    let dir = path.parent().unwrap_or(&path).to_owned();
    if tokio::fs::create_dir_all(&dir).await.is_err() {
        return fail(format!("Can't create directory {}", dir.display()));
    }
    // Readers see either the old file or the whole new one
    let tmp = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4().simple()));
    let result = match tokio::fs::write(&tmp, &data).await {
        Ok(()) => tokio::fs::rename(&tmp, &path).await,
        Err(e) => Err(e),
    };
    if let Err(e) = result {
        _ = tokio::fs::remove_file(&tmp).await;
        return fail(format!("Can't store artifact to file {}, {e}", path.display()));
    }
    Ok(())
}

async fn update_links<R: DBRunner>(q: Q<'_, R>, artifact: i32, linked: &[Uuid], unlinked: &[Uuid]) -> Res<()> {
    let set = |deleted| link::ActiveModel { deleted: Set(deleted), ..Default::default() };
    let same = |u: &Uuid| all_of().add(link::Column::ArtifactId.eq(artifact)).add(link::Column::LinkedUuid.eq(*u));
    for u in linked {
        if q.update::<link::Entity>(set(false), same(u)).await? == 0 {
            let am = link::ActiveModel { artifact_id: Set(artifact), linked_uuid: Set(*u), ..set(false) };
            q.insert::<link::Entity>(am).await?;
        }
    }
    for u in unlinked {
        q.update::<link::Entity>(set(true), same(u)).await?;
    }
    Ok(())
}

pub async fn delete<R: DBRunner>(app: &App, q: Q<'_, R>, a: &Model) -> Res<Resp> {
    delete_file(&dir(app)?, q, a).await?;
    Ok(Resp::json(obj! {"message" => format!("Artifact has been deleted, uuid: {}", a.uuid)}))
}

async fn delete_file<R: DBRunner>(dir: &Path, q: Q<'_, R>, a: &Model) -> Res<()> {
    match tokio::fs::remove_file(path_in(dir, a.uuid)).await {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
        _ => {}
    }
    let am = ActiveModel { deleted: Set(true), deleted_dt: Set(Some(py::now())), ..Default::default() };
    q.update::<Entity>(am, all_of().add(Column::Id.eq(a.id))).await?;
    Ok(())
}

/// Deletes the expired files, the oldest first. `logs` is false for the artifacts of all kinds. Returns their number
pub async fn delete_expired<R: DBRunner>(q: Q<'_, R>, dir: &Path, logs: bool, limit: Option<u64>) -> Res<usize> {
    let mut cond = all_of().add(Column::Deleted.eq(false)).add(Column::ExpiresDt.lt(py::now()));
    if logs {
        cond = cond.add(Column::Kind.is_in(LOG_KINDS));
    }
    let mut query = q.find::<Entity>(cond).order_by(Column::ExpiresDt, Order::Asc);
    if let Some(limit) = limit {
        query = query.limit(limit);
    }
    let mut count = 0;
    for a in query.all(q.run).await? {
        match delete_file(dir, q, &a).await {
            Ok(()) => count += 1,
            Err(e) => tracing::warn!("can't delete the expired artifact {}: {e}", a.uuid),
        }
    }
    Ok(count)
}

/// Deletes the expired logs of the tests, not more often than once an hour. Called when a new log comes, so a server
/// needs no scheduled job for it
pub async fn gc_logs(cx: &Cx) -> Res<()> {
    {
        let mut next = cx.app.next_gc.lock().await;
        if next.is_some_and(|t| Instant::now() < t) {
            return Ok(());
        }
        *next = Some(Instant::now() + GC_PERIOD);
    }
    let conn = cx.conn()?;
    let count = delete_expired(cx.q(&conn), &dir(&cx.app)?, true, Some(GC_MAX_FILES)).await?;
    if count > 0 {
        tracing::info!("deleted {count} expired logs of tests");
    }
    Ok(())
}

pub type Reader = Box<dyn Read + Send>;

/// The file, decompressed while it is read
pub fn open(path: &std::path::Path, compression: bool) -> std::io::Result<Reader> {
    let file = std::fs::File::open(path)?;
    Ok(if compression { Box::new(bzip2::read::MultiBzDecoder::new(std::io::BufReader::new(file))) } else { Box::new(file) })
}

fn read_chunk(f: &mut Reader) -> std::io::Result<Bytes> {
    let mut buf = Vec::with_capacity(CHUNK_SIZE);
    f.by_ref().take(CHUNK_SIZE as u64).read_to_end(&mut buf)?;
    Ok(buf.into())
}

/// `Content-Disposition` of Django for a file to save
fn disposition(filename: &str) -> String {
    if filename.is_empty() {
        "attachment".into()
    } else if filename.bytes().all(|b| b == b'\t' || (b' '..=b'~').contains(&b)) {
        format!("attachment; filename=\"{}\"", filename.replace('\\', "\\\\").replace('"', "\\\""))
    } else {
        let quoted: String = filename.bytes().fold(String::new(), |s, b| {
            if b.is_ascii_alphanumeric() || b"_.-~/".contains(&b) { s + &char::from(b).to_string() } else { s + &format!("%{b:02X}") }
        });
        format!("attachment; filename*=utf-8''{quoted}")
    }
}

pub async fn content(app: &App, a: &Model) -> Res<Resp> {
    let path = path(app, a.uuid)?;
    let Ok(meta) = tokio::fs::metadata(&path).await else {
        return Ok(if a.deleted {
            let when = a.deleted_dt.map_or_else(|| "None".into(), |t| py::time_iso(&t, ' '));
            Resp::message(410, format!("Data with UUID {} was deleted @ {when}", a.uuid))
        } else {
            Resp::json_status(404, obj! {"message" => format!("Can't find artifact file for UUID {}", a.uuid), "uuid" => a.uuid})
        });
    };
    let compression = a.compression;
    // A broken file must fail before the response begins
    let first = tokio::task::spawn_blocking(move || {
        let mut f = open(&path, compression)?;
        let first = read_chunk(&mut f)?;
        std::io::Result::Ok((f, first))
    });
    let Ok(Ok((mut f, first))) = first.await else {
        return Ok(Resp::message(500, format!("Internal error, can't read artifact for UUID {}", a.uuid)));
    };

    // A small compressed file can have gigabytes inside
    let mut left = if compression { app.config.artifacts_max_unpacked_size } else { meta.len() };
    let (tx, rx) = tokio::sync::mpsc::channel::<std::io::Result<Bytes>>(2);
    tokio::task::spawn_blocking(move || {
        let mut chunk = Ok(first);
        loop {
            match chunk {
                Ok(c) if c.is_empty() => return,
                Ok(c) if c.len() as u64 > left => {
                    // The status is already sent. The connection is closed, so the browser reports a failed download
                    _ = tx.blocking_send(Err(std::io::Error::other("the artifact is too big, see artifacts_max_unpacked_size")));
                    return;
                }
                Ok(c) => {
                    left -= c.len() as u64;
                    if tx.blocking_send(Ok(c)).is_err() {
                        return;
                    }
                }
                Err(e) => {
                    _ = tx.blocking_send(Err(e));
                    return;
                }
            }
            chunk = read_chunk(&mut f);
        }
    });

    let mut resp = Resp::new(200, &a.mime, "");
    resp.size = None;
    resp.body = sync_wrapper::SyncWrapper::new(Body::from_stream(tokio_stream::wrappers::ReceiverStream::new(rx)));
    if !resp.headers.contains_key(header::CONTENT_TYPE) {
        resp.set(header::CONTENT_TYPE, "application/octet-stream");
    }
    if !compression {
        resp.set(header::CONTENT_LENGTH, &meta.len().to_string());
    }
    resp.set(header::CONTENT_DISPOSITION, &if a.inline { "inline".into() } else { disposition(&a.filename) });
    if a.mime != "application/pdf" {
        // Browsers do not show PDF in a sandbox.
        // Anyone can upload a page. Its scripts work, but they can't act as the user who opens it
        resp.set(header::CONTENT_SECURITY_POLICY, "sandbox allow-scripts allow-popups allow-downloads");
    }
    Ok(resp)
}

// Serializers ###

pub async fn json<R: DBRunner>(q: Q<'_, R>, list: &[Model]) -> Res<J> {
    let mut links: HashMap<i32, Vec<J>> = HashMap::new();
    for part in list.chunks(1000) {
        let cond = all_of().add(link::Column::ArtifactId.is_in(part.iter().map(|a| a.id))).add(link::Column::Deleted.eq(false));
        for l in q.all::<link::Entity>(cond, &[(link::Column::Id, Order::Asc)]).await? {
            links.entry(l.artifact_id).or_default().push(l.linked_uuid.into());
        }
    }
    let rows = list.iter().map(|a| {
        obj! {
            "id" => a.id, "links" => links.remove(&a.id).unwrap_or_default(), "uuid" => a.uuid, "filename" => &a.filename,
            "description" => &a.description, "mime" => &a.mime, "deleted" => a.deleted, "uploaded_dt" => time_drf(&a.uploaded_dt),
            "ttl_days" => a.ttl_days, "deleted_dt" => a.deleted_dt.as_ref().map(time_drf), "expires_dt" => time_drf(&a.expires_dt),
            "size" => a.size, "inline" => a.inline, "compression" => a.compression, "kind" => &a.kind,
        }
    });
    Ok(J::List(rows.collect()))
}

/// (the uuid of the object, the artifact) in the order of the links
pub async fn linked<R: DBRunner>(q: Q<'_, R>, uuids: &[Uuid], cond: Condition) -> Res<Vec<(Uuid, Model)>> {
    let mut ret = vec![];
    for part in uuids.chunks(1000) {
        let wanted = all_of().add(link::Column::LinkedUuid.is_in(part.iter().copied())).add(link::Column::Deleted.eq(false));
        let links = q.all::<link::Entity>(wanted, &[(link::Column::Id, Order::Asc)]).await?;
        let mut found: HashMap<i32, Model> = HashMap::new();
        for ids in links.chunks(1000) {
            let cond = all_of().add(Column::Id.is_in(ids.iter().map(|l| l.artifact_id))).add(cond.clone());
            found.extend(q.all::<Entity>(cond, &[]).await?.into_iter().map(|a| (a.id, a)));
        }
        ret.extend(links.iter().filter_map(|l| Some((l.linked_uuid, found.get(&l.artifact_id)?.clone()))));
    }
    Ok(ret)
}

pub async fn of_job_json<R: DBRunner>(q: Q<'_, R>, uuid: Uuid) -> Res<J> {
    let list: Vec<Model> = linked(q, &[uuid], all_of()).await?.into_iter().map(|(_, a)| a).collect();
    json(q, &list).await
}

pub async fn files_of<R: DBRunner>(q: Q<'_, R>, uuids: &[Uuid]) -> Res<HashMap<Uuid, J>> {
    let mut ret: HashMap<Uuid, Vec<J>> = HashMap::new();
    for (uuid, a) in linked(q, uuids, all_of().add(Column::Deleted.eq(false))).await? {
        ret.entry(uuid)
            .or_default()
            .push(obj! {"uuid" => a.uuid, "filename" => a.filename, "description" => a.description, "size" => a.size});
    }
    let mut ret: HashMap<Uuid, J> = ret.into_iter().map(|(u, l)| (u, J::List(l))).collect();
    for u in uuids {
        ret.entry(*u).or_insert(J::List(vec![]));
    }
    Ok(ret)
}

/// The logs of a test for its page: the server ones, then the client ones
pub async fn test_logs<R: DBRunner>(q: Q<'_, R>, test: Uuid) -> Res<J> {
    let cond = all_of().add(Column::Deleted.eq(false)).add(Column::Kind.is_in(LOG_KINDS));
    let mut seen = HashSet::new();
    let mut list: Vec<Model> = linked(q, &[test], cond).await?.into_iter().map(|(_, a)| a).filter(|a| seen.insert(a.id)).collect();
    list.sort_by_key(|a| (LOG_KINDS.iter().position(|k| *k == a.kind), a.filename.clone(), a.id));
    let rows = list.iter().map(|a| {
        obj! {
            "uuid" => a.uuid, "kind" => &a.kind, "filename" => &a.filename, "description" => &a.description, "mime" => &a.mime,
            "size" => a.size, "uploaded_dt" => py::time_json(&a.uploaded_dt), "expires_dt" => py::time_json(&a.expires_dt),
        }
    });
    Ok(J::List(rows.collect()))
}

pub async fn page<R: DBRunner>(q: Q<'_, R>, project: i64, start: u64, length: u64) -> Res<J> {
    let mut cond = all_of().add(Column::Deleted.eq(false));
    if project != 0 {
        // An artifact has no project, but it is linked to the jobs and the tests of a project
        let jobs = || all_of().add(job::Column::ProjectId.eq(int4(project)));
        let tests = all_of().add(in_select(test::Column::JobId, q.select::<job::Entity>(job::Column::Id, jobs())));
        let owners = Condition::any()
            .add(in_select(link::Column::LinkedUuid, q.select::<job::Entity>(job::Column::Uuid, jobs())))
            .add(in_select(link::Column::LinkedUuid, q.select::<test::Entity>(test::Column::Uuid, tests)));
        let links = q.select::<link::Entity>(link::Column::ArtifactId, all_of().add(link::Column::Deleted.eq(false)).add(owners));
        cond = cond.add(in_select(Column::Id, links));
    }
    let list = q
        .find::<Entity>(cond)
        .order_by(Column::UploadedDt, Order::Desc)
        .order_by(Column::Id, Order::Desc)
        .offset(start)
        .limit(length)
        .all(q.run)
        .await?;
    json(q, &list).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_files() {
        assert_eq!(disposition("a \"b\".txt"), r#"attachment; filename="a \"b\".txt""#);
        assert_eq!(disposition("ж.txt"), "attachment; filename*=utf-8''%D0%B6.txt");
    }
}
