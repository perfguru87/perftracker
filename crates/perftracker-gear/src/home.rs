//! The data of the home page: the overall state of a project, and what needs attention
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::time::Instant;

use chrono::{Duration, NaiveDate};
use sea_orm::{ColumnTrait, Condition, FromQueryResult, Order, QuerySelect};
use toolkit_db::secure::DBRunner;

use crate::app::App;
use crate::db::{Q, all_of, in_select, int4};
use crate::entity::{comparison, host, job, lock, lock_host, regression};
use crate::error::Res;
use crate::job::{self as jobs, ABORTED, ALIVE, CANCELLED, RUNNING, STALE};
use crate::py::{self, J, Time};
use crate::{hosts, locks, regression as regr};

pub const RECENT_DAYS: usize = 7;
pub const ACTIVITY_DAYS: usize = 14;
/// A regression without new jobs for this time is not shown
const REGRESSION_DAYS: i64 = 30;
/// The calculation reads all tests of a regression
const REGRESSIONS_MAX: u64 = 10;
const ATTENTION_MAX: usize = 10;
const LATEST_MAX: u64 = 8;

/// The summaries of the regressions, and until when they are kept
pub type Cache = HashMap<i32, (Instant, Summary)>;

#[derive(Debug, Clone, Default)]
pub struct Summary {
    pub total: usize,
    pub degraded: usize,
    degraded_much: usize,
    pub improved: usize,
    worst: String,
    worst_percent: i128,
}

/// A line of the list 'Needs attention'
pub struct Attention {
    pub critical: bool,
    pub kind: &'static str,
    pub url: String,
    pub title: String,
    pub reason: String,
    pub since: Option<Time>,
}

pub struct Day {
    pub day: NaiveDate,
    pub total: i64,
    pub problems: i64,
}

pub struct Home {
    pub running: Vec<job::Model>,
    pub latest_jobs: Vec<job::Model>,
    pub latest_comparisons: Vec<comparison::Model>,
    pub activity: Vec<Day>,
    pub regressions: Vec<(regression::Model, job::Model, Summary)>,
    pub hosts_count: usize,
    pub hosts_locked: usize,
    pub attention: Vec<Attention>,
    pub attention_count: usize,
}

fn plural(count: impl Into<i64>, noun: &str) -> String {
    let count = count.into();
    format!("{count} {noun}{}", if count == 1 { "" } else { "s" })
}

/// Uses the same trends as the page of the regression, so the numbers are the same
async fn summary<R: DBRunner>(app: &App, q: Q<'_, R>, id: i32) -> Res<Summary> {
    let now = Instant::now();
    if let Ok(cache) = app.regressions.lock()
        && let Some((until, summary)) = cache.get(&id)
        && *until > now
    {
        return Ok(summary.clone());
    }
    let view = regr::view(q, id).await?;
    let count = |names: &[&str]| view.classes.iter().filter(|c| names.contains(&c.name)).map(|c| c.count).sum();
    let mut ret = Summary {
        total: view.groups.iter().map(|g| g.1.len()).sum(),
        degraded: count(&["pt_regr_neg", "pt_regr_neg2"]),
        degraded_much: count(&["pt_regr_neg2"]),
        improved: count(&["pt_regr_pos", "pt_regr_pos2"]),
        ..Default::default()
    };
    if let Some(worst) = view.groups.iter().flat_map(|g| &g.1).reduce(|a, b| if b.ratio < a.ratio { b } else { a }) {
        ret.worst.clone_from(&worst.key);
        ret.worst_percent = py::round_int(100.0 * (1.0 - worst.ratio));
    }
    if let Ok(mut cache) = app.regressions.lock() {
        cache.retain(|_, (until, _)| *until > now);
        cache.insert(id, (now + app.regression_cache(), ret.clone()));
    }
    Ok(ret)
}

/// What the charts need from the jobs of the last days
#[derive(FromQueryResult)]
struct Recent {
    id: i32,
    end: Option<Time>,
    status: String,
    heartbeat: Option<Time>,
    tests_errors: i32,
    project_id: i32,
    suite_name: String,
    title: String,
    env_profile: Option<sea_orm::JsonValue>,
}

impl Home {
    pub async fn load<R: DBRunner>(app: &App, q: Q<'_, R>, project: i64) -> Res<Home> {
        use job::Column as C;
        let now = py::now();
        let edge = now - Duration::seconds(jobs::STALE_SEC);
        let jobs = || {
            let cond = all_of().add(C::Deleted.eq(false));
            if project != 0 { cond.add(C::ProjectId.eq(int4(project))) } else { cond }
        };
        let alive = || all_of().add(C::Status.eq(RUNNING)).add(C::Heartbeat.gt(edge)).add(C::Heartbeat.is_not_null());
        let running = q.all::<job::Entity>(jobs().add(alive()), &[(C::Id, Order::Desc)]).await?;
        // A job that waits for a lock is not running, and it has not ended
        let not_alive = Condition::any().add(C::Status.is_not_in(ALIVE)).add(C::Heartbeat.is_null()).add(C::Heartbeat.lte(edge));
        let latest_jobs = q
            .find::<job::Entity>(jobs().add(not_alive))
            .order_by(C::End, Order::Desc)
            .order_by(C::Id, Order::Desc)
            .limit(LATEST_MAX)
            .all(q.run)
            .await?;
        let mut cond = all_of().add(comparison::Column::Deleted.eq(false));
        if project != 0 {
            cond = cond.add(comparison::Column::ProjectId.eq(int4(project)));
        }
        let latest_comparisons = q
            .find::<comparison::Entity>(cond)
            .order_by(comparison::Column::Updated, Order::Desc)
            .order_by(comparison::Column::Id, Order::Desc)
            .limit(LATEST_MAX)
            .all(q.run)
            .await?;

        let today = py::local(&now).date_naive();
        let first_day = today - Duration::days(ACTIVITY_DAYS as i64 - 1);
        let recent: Vec<Recent> = q
            .models::<job::Entity, _>(jobs().add(C::End.gte(py::day_begin(first_day))), |s| {
                s.columns([C::Id, C::End, C::Status, C::Heartbeat, C::TestsErrors, C::ProjectId, C::SuiteName, C::Title, C::EnvProfile])
                    .into_model()
            })
            .await?;
        let is_alive = |j: &Recent| ALIVE.contains(&j.status.as_str()) && j.heartbeat.is_some_and(|h| h > edge);

        let mut activity: Vec<Day> =
            (0..ACTIVITY_DAYS as i64).map(|n| Day { day: first_day + Duration::days(n), total: 0, problems: 0 }).collect();
        for j in &recent {
            let Some(end) = &j.end else { continue };
            let Some(day) = activity.iter_mut().find(|d| d.day == py::local(end).date_naive()) else { continue };
            day.total += 1;
            day.problems += i64::from(j.status == ABORTED || j.tests_errors > 0 || (ALIVE.contains(&j.status.as_str()) && !is_alive(j)));
        }

        // A cancelled run says nothing about the state, so the previous one counts
        let since = now - Duration::days(RECENT_DAYS as i64);
        let mut finished: Vec<&Recent> =
            recent.iter().filter(|j| j.end.is_some_and(|end| end >= since) && !is_alive(j) && j.status != CANCELLED).collect();
        finished.sort_by_key(|j| Reverse((j.end, j.id)));
        let mut kinds = HashSet::new();
        // The same suite with other limits is another test: its success says nothing about this one
        let profile = |j: &Recent| j.env_profile.as_ref().and_then(|p| p["name"].as_str()).unwrap_or_default().to_owned();
        finished.retain(|j| kinds.insert((j.project_id, &j.suite_name, &j.title, profile(j))));
        let bad: Vec<i64> = finished
            .iter()
            .filter(|j| j.tests_errors != 0 || [ABORTED, RUNNING, jobs::WAITING].contains(&j.status.as_str()))
            .map(|j| j.id.into())
            .collect();
        let problem_jobs = jobs::by_ids(q, 0, &bad).await?;

        let regressions = Self::regressions(app, q, project, now).await?;
        let list = hosts::visible(q, project).await?;
        let locked: Vec<i32> = list.iter().filter_map(|h| h.locked_by_id).collect();
        let cond = all_of().add(lock::Column::Id.is_in(locked)).add(lock::Column::Deleted.eq(false));
        let active: HashSet<i32> = q.all::<lock::Entity>(cond, &[]).await?.iter().filter(|l| locks::is_active(l)).map(|l| l.id).collect();
        let hosts_locked = list.iter().filter(|h| h.locked_by_id.is_some_and(|l| active.contains(&l))).count();

        let mut ret = Home {
            running,
            latest_jobs,
            latest_comparisons,
            activity,
            regressions,
            hosts_count: list.len(),
            hosts_locked,
            attention: vec![],
            attention_count: 0,
        };
        ret.add_attention(q, project, now, &problem_jobs, &list).await?;
        Ok(ret)
    }

    async fn regressions<R: DBRunner>(
        app: &App,
        q: Q<'_, R>,
        project: i64,
        now: Time,
    ) -> Res<Vec<(regression::Model, job::Model, Summary)>> {
        use regression::Column as C;
        let recent = all_of().add(job::Column::End.gte(now - Duration::days(REGRESSION_DAYS)));
        let mut cond = all_of().add(C::Deleted.eq(false)).add(in_select(C::LastJobId, q.select::<job::Entity>(job::Column::Id, recent)));
        if project != 0 {
            cond = cond.add(C::ProjectId.eq(int4(project)));
        }
        let all = q.all::<regression::Entity>(cond, &[(C::Id, Order::Asc)]).await?;
        let ids: Vec<i64> = all.iter().filter_map(|r| r.last_job_id).map(Into::into).collect();
        let mut last: HashMap<i32, job::Model> = jobs::by_ids(q, 0, &ids).await?.into_iter().map(|j| (j.id, j)).collect();
        let mut list: Vec<(regression::Model, job::Model)> =
            all.into_iter().filter_map(|r| Some((r.last_job_id.and_then(|id| last.remove(&id))?, r))).map(|(j, r)| (r, j)).collect();
        list.sort_by_key(|(_, j)| Reverse(j.end));
        list.truncate(REGRESSIONS_MAX as usize);
        let mut ret = vec![];
        for (r, j) in list {
            let s = summary(app, q, r.id).await?;
            ret.push((r, j, s));
        }
        Ok(ret)
    }

    async fn add_attention<R: DBRunner>(
        &mut self,
        q: Q<'_, R>,
        project: i64,
        now: Time,
        bad: &[job::Model],
        hosts: &[host::Model],
    ) -> Res<()> {
        let mut items = vec![];
        for job in bad {
            let mut reasons = vec![];
            let status = jobs::status(job).name;
            if status == ABORTED {
                reasons.push(if job.status_msg.is_empty() { "aborted".into() } else { format!("aborted: {}", job.status_msg) });
            } else if status == STALE {
                reasons.push("stopped reporting, the client is killed, frozen or disconnected".into());
            }
            if job.tests_errors != 0 {
                reasons.push(format!("{} of {} with errors", job.tests_errors, plural(job.tests_total, "test")));
            }
            items.push(Attention {
                critical: true,
                kind: "Job",
                url: format!("/{}/job/{}", job.project_id, job.id),
                title: format!("#{} {}", job.id, job.title),
                reason: reasons.join("; "),
                since: job.end,
            });
        }
        for (r, last, s) in self.regressions.iter().filter(|r| r.2.degraded > 0) {
            let total = plural(s.total as i64, "test");
            items.push(Attention {
                critical: s.degraded_much > 0,
                kind: "Regression",
                url: format!("/{}/regression/{}", r.project_id, r.id),
                title: r.title.clone(),
                reason: format!("{} of {total} degraded by more than 10%, the worst by {}%: {}", s.degraded, s.worst_percent, s.worst),
                since: last.end,
            });
        }
        let names: HashMap<i32, &str> = hosts.iter().map(|h| (h.id, h.name.as_str())).collect();
        let own = q.select::<lock_host::Entity>(
            lock_host::Column::HwfarmnodelockmodelId,
            all_of().add(lock_host::Column::HwfarmnodemodelId.is_in(names.keys().copied())),
        );
        let cond = all_of().add(lock::Column::Deleted.eq(false)).add(lock::Column::End.is_null()).add(in_select(lock::Column::Id, own));
        let open = q.all::<lock::Entity>(cond, &[(lock::Column::Id, Order::Asc)]).await?;
        let overdue: Vec<lock::Model> = open.into_iter().filter(|l| locks::deadline(l) < now).collect();
        let locked = locks::hosts_of(q, &overdue).await?;
        let ids = locked.values().flatten().copied().collect::<HashSet<_>>();
        let cond = all_of().add(host::Column::Id.is_in(ids)); // a lock can have the hosts of other projects too
        let names: HashMap<i32, String> = q.all::<host::Entity>(cond, &[]).await?.into_iter().map(|h| (h.id, h.name)).collect();
        for l in &overdue {
            let hosts: Vec<&str> = locked.get(&l.id).into_iter().flatten().filter_map(|id| names.get(id)).map(String::as_str).collect();
            let by = if l.owner.is_empty() { String::new() } else { format!(" by {}", l.owner) };
            items.push(Attention {
                critical: false,
                kind: "Host lock",
                url: format!("/{project}/hw_farm/"),
                title: if l.title.is_empty() { format!("Lock #{}", l.id) } else { l.title.clone() },
                reason: format!("{} locked longer than planned{by}", hosts.join(", ")),
                since: Some(locks::deadline(l)),
            });
        }
        // The most important first, then the newest
        items.sort_by_key(|i| (!i.critical, Reverse(i.since)));
        self.attention_count = items.len();
        items.truncate(ATTENTION_MAX);
        self.attention = items;
        Ok(())
    }

    pub fn activity_max(&self) -> i64 {
        self.activity.iter().map(|d| d.total).max().unwrap_or(0)
    }
    /// The jobs of the last days, and of the same time before them
    pub fn counts(&self) -> (i64, i64) {
        let sum = |days: &[Day]| days.iter().map(|d| d.total).sum();
        let edge = self.activity.len() - RECENT_DAYS;
        (sum(&self.activity[edge..]), sum(&self.activity[edge - RECENT_DAYS..edge]))
    }
}

pub fn status_text(job: &job::Model) -> String {
    J::dumps(&jobs::status_json(job))
}
