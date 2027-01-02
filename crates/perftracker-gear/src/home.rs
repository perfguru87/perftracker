//! The data of the home page: the overall state of a project, and what needs attention
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::time::Instant;

use chrono::Duration;
use sea_orm::{ColumnTrait, Condition, Order};
use toolkit_db::secure::DBRunner;

use crate::app::App;
use crate::db::{Q, all_of, in_select, int4};
use crate::entity::{comparison, host, job, lock, lock_host, problem, regression};
use crate::error::Res;
use crate::job::{self as jobs, ABORTED, ALIVE, CANCELLED, STALE};
use crate::py::{self, J, Time, time_drf};
use crate::{env_node, hosts, locks, obj, problem as problems, regression as regr, results};

/// The jobs on the chart of the hosts, and the ones that can need attention
const RECENT_DAYS: i64 = 7;
/// A regression without new jobs for this time is not shown
const REGRESSION_DAYS: i64 = 30;
/// The calculation reads all tests of a regression
const REGRESSIONS_MAX: usize = 10;
const ATTENTION_MAX: usize = 10;
const LATEST_MAX: u64 = 8;
/// The check of the results reads all tests of a job
const CHECKED_MAX: usize = 10;

/// The summaries of the regressions, and until when they are kept
pub type Cache = HashMap<i32, (Instant, Summary)>;

#[derive(Debug, Clone, Default)]
pub struct Summary {
    pub total: usize,
    pub degraded: usize,
    degraded_much: usize,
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

/// The charts of a job with a problem that nobody has decided about
struct Undecided {
    job: job::Model,
    charts: usize,
    total: usize,
}

pub struct Home {
    running: usize,
    latest_jobs: Vec<job::Model>,
    latest_comparisons: Vec<comparison::Model>,
    /// The jobs of the last days by their computers: (id of the registered host, name, numbers in `recent`)
    hosts: Vec<(Option<i32>, String, Vec<usize>)>,
    recent: Vec<job::Model>,
    undecided: Vec<Undecided>,
    problems: Vec<problem::Model>,
    problems_count: i64,
    regressions: Vec<(regression::Model, job::Model, Summary)>,
    regressions_count: usize,
    attention: Vec<Attention>,
    attention_count: usize,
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

impl Home {
    pub async fn load<R: DBRunner>(app: &App, q: Q<'_, R>, project: i64) -> Res<Home> {
        use job::Column as C;
        let now = py::now();
        let edge = now - Duration::seconds(jobs::STALE_SEC);
        let jobs = || {
            let cond = all_of().add(C::Deleted.eq(false));
            if project != 0 { cond.add(C::ProjectId.eq(int4(project))) } else { cond }
        };
        let is_alive = |j: &job::Model| ALIVE.contains(&j.status.as_str()) && j.heartbeat.is_some_and(|h| h > edge);
        // A job that waits for a lock is not running, and it has not ended
        let is_running = |j: &job::Model| is_alive(j) && jobs::BEGUN.contains(&j.status.as_str());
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

        let since = now - Duration::days(RECENT_DAYS);
        let alive = all_of().add(C::Status.is_in(ALIVE)).add(C::Heartbeat.gt(edge));
        let cond = jobs().add(Condition::any().add(C::End.gte(since)).add(alive));
        let recent = q.all::<job::Entity>(cond, &[(C::Id, Order::Desc)]).await?;
        let running = recent.iter().filter(|j| is_running(j)).count();

        // A cancelled run says nothing about the state, so the previous one counts
        let mut finished: Vec<&job::Model> =
            recent.iter().filter(|j| j.end.is_some_and(|end| end >= since) && !is_alive(j) && j.status != CANCELLED).collect();
        finished.sort_by_key(|j| Reverse((j.end, j.id)));
        let mut kinds = HashSet::new();
        // The same suite with other limits is another test: its success says nothing about this one
        let profile = |j: &job::Model| j.env_profile.as_ref().and_then(|p| p["name"].as_str()).unwrap_or_default().to_owned();
        finished.retain(|j| kinds.insert((j.project_id, &j.suite_name, &j.title, profile(j))));
        let is_bad = |j: &&&job::Model| j.tests_errors != 0 || j.status == ABORTED || ALIVE.contains(&j.status.as_str());
        let bad: Vec<job::Model> = finished.iter().filter(is_bad).map(|j| (*j).clone()).collect();
        let checked: Vec<job::Model> = finished.iter().filter(|j| j.tests_total > 0).take(CHECKED_MAX).map(|j| (*j).clone()).collect();
        let found = crate::suites::undecided(app, q, project, &checked).await?;
        let waiting = checked.into_iter().zip(found).filter(|(_, (charts, _))| *charts > 0);
        let waiting = waiting.map(|(job, (charts, total))| Undecided { job, charts, total }).collect();

        let hosts = Self::hosts(app, q, &recent).await?;
        let (regressions, regressions_count) = Self::regressions(app, q, project, now).await?;
        let (problems, problems_count) = problems::latest(q, project).await?;
        let mut ret = Home {
            running,
            latest_jobs,
            latest_comparisons,
            hosts,
            recent,
            undecided: waiting,
            problems,
            problems_count,
            regressions,
            regressions_count,
            attention: vec![],
            attention_count: 0,
        };
        ret.add_attention(app, q, project, now, &bad, &hosts::visible(q, project).await?).await?;
        Ok(ret)
    }

    /// The computers of the jobs, the one with the newest job first. The jobs without an environment are the last, under an empty name
    async fn hosts<R: DBRunner>(app: &App, q: Q<'_, R>, jobs: &[job::Model]) -> Res<Vec<(Option<i32>, String, Vec<usize>)>> {
        let ids: Vec<i32> = jobs.iter().map(|j| j.id).collect();
        let nodes = env_node::of_jobs(q, &ids, true).await?;
        let known: HashMap<i32, String> = hosts::visible(q, 0).await?.into_iter().map(|h| (h.id, h.name)).collect();
        let mut ret: Vec<(Option<i32>, String, Vec<usize>)> = vec![];
        for (n, job) in jobs.iter().enumerate() {
            for node in nodes.get(&job.id).into_iter().flatten() {
                let host = node.hw_node_id.and_then(|id| Some((id, known.get(&id)?)));
                let (id, name) = host.map_or_else(|| (None, results::host_name(app, node)), |(id, name)| (Some(id), name.clone()));
                match ret.iter_mut().find(|h| if id.is_some() { h.0 == id } else { h.0.is_none() && h.1 == name }) {
                    Some(h) if h.2.last() == Some(&n) => {}
                    Some(h) => h.2.push(n),
                    None => ret.push((id, name, vec![n])),
                }
            }
        }
        let unknown: Vec<usize> = (0..jobs.len()).filter(|n| !nodes.contains_key(&jobs[*n].id)).collect();
        if !unknown.is_empty() {
            ret.push((None, String::new(), unknown));
        }
        Ok(ret)
    }

    async fn regressions<R: DBRunner>(
        app: &App,
        q: Q<'_, R>,
        project: i64,
        now: Time,
    ) -> Res<(Vec<(regression::Model, job::Model, Summary)>, usize)> {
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
        let count = list.len();
        list.truncate(REGRESSIONS_MAX);
        let mut ret = vec![];
        for (r, j) in list {
            let s = summary(app, q, r.id).await?;
            ret.push((r, j, s));
        }
        Ok((ret, count))
    }

    async fn add_attention<R: DBRunner>(
        &mut self,
        app: &App,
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
        for u in &self.undecided {
            let url = format!("/{}/job/{}", u.job.project_id, u.job.id);
            // Errors are a problem of the charts too: the job is in the list only once
            if items.iter().any(|i: &Attention| i.url == url) {
                continue;
            }
            items.push(Attention {
                critical: false,
                kind: "Results",
                url,
                title: format!("#{} {}", u.job.id, u.job.title),
                reason: format!("{} of {} not as expected, nobody has decided why", u.charts, plural(u.total as i64, "chart")),
                since: u.job.end,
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
        if app.has_booking() {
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
        }
        // The most important first, then the newest
        items.sort_by_key(|i| (!i.critical, Reverse(i.since)));
        self.attention_count = items.len();
        items.truncate(ATTENTION_MAX);
        self.attention = items;
        Ok(())
    }

    pub fn json(&self) -> J {
        let at = |t: &Option<Time>| J::from(t.as_ref().map(time_drf));
        let job = |j: &job::Model| {
            obj! {
                "id" => j.id, "project" => j.project_id, "title" => &j.title, "status" => jobs::status_json(j), "begin" => at(&j.begin),
                "end" => at(&j.end), "tests_total" => j.tests_total, "tests_errors" => j.tests_errors,
            }
        };
        let hosts = self.hosts.iter().map(|(id, name, list)| {
            let list = list.iter().map(|n| job(&self.recent[*n])).collect();
            obj! {"id" => *id, "name" => name, "jobs" => J::List(list)}
        });
        let attention = self.attention.iter().map(|a| {
            obj! {
                "critical" => a.critical, "kind" => a.kind, "url" => &a.url, "title" => &a.title, "reason" => &a.reason,
                "since" => at(&a.since),
            }
        });
        let problems = self.problems.iter().map(|p| {
            obj! {"id" => p.id, "project" => p.project_id, "title" => &p.title, "created" => time_drf(&p.created)}
        });
        let comparisons = self.latest_comparisons.iter().map(|c| {
            obj! {"id" => c.id, "project" => c.project_id, "title" => &c.title, "updated" => time_drf(&c.updated)}
        });
        let undecided = self.undecided.iter().map(|u| obj! {"job" => u.job.id, "project" => u.job.project_id, "charts" => u.charts as i64});
        obj! {
            "running" => self.running as i64, "undecided" => J::List(undecided.collect()), "problems_count" => self.problems_count,
            "regressions" => self.regressions_count as i64,
            "degraded" => self.regressions.iter().filter(|r| r.2.degraded > 0).count() as i64,
            "days" => RECENT_DAYS, "hosts" => J::List(hosts.collect()),
            "attention" => J::List(attention.collect()), "attention_count" => self.attention_count as i64,
            "problems" => J::List(problems.collect()), "comparisons" => J::List(comparisons.collect()),
            "jobs" => J::List(self.latest_jobs.iter().map(job).collect()),
        }
    }
}
