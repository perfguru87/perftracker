//! The locks of the runs: one job at a time runs on a host, or runs a suite.
//!
//! A launcher asks for the lock before it starts its tests, and asks again until it gets it. The lock belongs to a job
//! and lives while the job reports: every heartbeat of the job renews it, the final one releases it, and a job that
//! has stopped reporting loses it. So a launcher that was killed does not block the next ones.
use chrono::Duration;
use sea_orm::{ColumnTrait, Order};
use toolkit_db::secure::DBRunner;

use crate::db::{NotSet, Q, Set, all_of};
use crate::dbtypes::Uuid;
use crate::entity::run_lock::{ActiveModel, Column, Entity, Model};
use crate::error::{Res, suspicious};
use crate::py::{self, Dict, J, Time, time_drf};
use crate::{job, obj};

/// A job reports every 5 seconds. A lock of a job that is silent for this time is free: longer than the time after which
/// a job is shown as stale, because an upload of many results or a restart of the server must not cost the lock
pub const STALE_SEC: i64 = 60;
pub const HOST: &str = "host";
pub const SCOPES: [&str; 2] = [HOST, "suite"];

pub struct Ask {
    scope: String,
    key: String,
    name: String,
}

/// `{"scope": "host", "key": "the uuid of the host", "name": "its name for people"}`
pub fn parse(data: &Dict) -> Res<Ask> {
    let text = |key: &str| data.get(key).and_then(J::as_str).map(|s| py::storable(s).trim().to_owned()).unwrap_or_default();
    let (scope, key, name) = (text("scope"), text("key"), text("name"));
    if !SCOPES.contains(&scope.as_str()) {
        return suspicious(format!("'scope' must be one of: {}", SCOPES.join(", ")));
    }
    if key.is_empty() || py::len(&key) > 255 {
        return suspicious("'key' must be a text of 1 to 255 characters");
    }
    let name = if name.is_empty() { key.clone() } else { py::cut(&name, 255).to_owned() };
    Ok(Ask { scope, key, name })
}

fn what(lock: &Model) -> String {
    format!("the {} {}", lock.scope, lock.name)
}

/// Takes the lock for the job, or tells who has it:
/// `{"acquired": false, "holder": {"job_id": 7, "job_uuid": "...", "title": "...", "since": "..."}, "message": "..."}`.
/// A job that has the lock already keeps it
pub async fn acquire<R: DBRunner>(q: Q<'_, R>, job: &crate::entity::job::Model, ask: &Ask) -> Res<J> {
    let now = py::now();
    let this = || all_of().add(Column::Scope.eq(&ask.scope)).add(Column::Key.eq(&ask.key));
    q.delete::<Entity>(this().add(Column::Heartbeat.lt(now - Duration::seconds(STALE_SEC)))).await?;
    let am = ActiveModel {
        id: NotSet,
        scope: Set(ask.scope.clone()),
        key: Set(ask.key.clone()),
        name: Set(ask.name.clone()),
        job_uuid: Set(job.uuid),
        title: Set(job.title.clone()),
        begin: Set(now),
        heartbeat: Set(now),
        tenant_id: NotSet,
    };
    // Two jobs can ask at the same time: the unique index lets only one row in
    q.insert_or_ignore::<Entity>(am, &[Column::Scope, Column::Key, Column::TenantId]).await?;
    let Some(lock) = q.first::<Entity>(this(), Column::Id, Order::Asc).await? else {
        // Released between the two statements, the client asks again
        return Ok(obj! {"acquired" => false, "holder" => J::Null, "message" => format!("Waiting for {}", what_of(ask))});
    };
    if lock.job_uuid == job.uuid {
        touch(q, job.uuid, now).await?;
        return Ok(obj! {"acquired" => true, "holder" => J::Null, "message" => ""});
    }
    let holder = job::by_uuid(q, lock.job_uuid).await?;
    let who = match &holder {
        Some(h) => format!("job #{} '{}'", h.id, lock.title),
        None => format!("job '{}'", lock.title),
    };
    Ok(obj! {
        "acquired" => false,
        "holder" => obj! {
            "job_id" => holder.as_ref().map(|h| h.id), "job_uuid" => lock.job_uuid.to_string(), "title" => &lock.title,
            "since" => time_drf(&lock.begin),
        },
        "message" => format!("Waiting for {}: {who} runs there", what(&lock)),
    })
}

fn what_of(ask: &Ask) -> String {
    format!("the {} {}", ask.scope, ask.name)
}

/// The job reports, so it keeps its locks
pub async fn touch<R: DBRunner>(q: Q<'_, R>, job: Uuid, now: Time) -> Res<()> {
    let am = ActiveModel { heartbeat: Set(now), ..Default::default() };
    q.update::<Entity>(am, all_of().add(Column::JobUuid.eq(job))).await?;
    Ok(())
}

/// Returns the number of the locks that the job had
pub async fn release<R: DBRunner>(q: Q<'_, R>, job: Uuid) -> Res<u64> {
    q.delete::<Entity>(all_of().add(Column::JobUuid.eq(job))).await
}
