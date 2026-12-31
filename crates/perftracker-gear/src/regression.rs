//! A regression is the results of the same tests in several versions of a product
use std::collections::HashMap;

use sea_orm::{ColumnTrait, FromQueryResult, Order, QueryOrder, QuerySelect};
use toolkit_db::secure::DBRunner;

use crate::app::App;
use crate::db::{Q, Set, all_of, is_any};
use crate::entity::regression::{ActiveModel, Column, Entity, Model};
use crate::entity::{job, project, test};
use crate::error::Res;
use crate::limits::heavy;
use crate::py::{self, J};
use crate::{job as jobs, obj, stats};

pub async fn linked_jobs<R: DBRunner>(q: Q<'_, R>, id: i32) -> Res<Vec<job::Model>> {
    let cond = all_of().add(job::Column::RegressionLinkedId.eq(id)).add(job::Column::Deleted.eq(false));
    q.all::<job::Entity>(cond, &[(job::Column::End, Order::Asc), (job::Column::Id, Order::Asc)]).await
}

async fn all_jobs<R: DBRunner>(q: Q<'_, R>, id: i32) -> Res<Vec<job::Model>> {
    let cond = all_of().add(job::Column::RegressionOriginalId.eq(id)).add(job::Column::Deleted.eq(false));
    q.all::<job::Entity>(cond, &[(job::Column::End, Order::Desc), (job::Column::Id, Order::Desc)]).await
}

/// A job that has not ended is after the ones that have
pub async fn set_first_last_job<R: DBRunner>(q: Q<'_, R>, id: i32) -> Res<()> {
    use job::Column as C;
    let linked = || all_of().add(C::RegressionLinkedId.eq(id)).add(C::Deleted.eq(false));
    let ended = async |order: Order| -> Res<Option<i32>> {
        let sorted = |s: sea_orm::Select<job::Entity>| s.column(C::Id).order_by(C::End, order.clone()).order_by(C::Id, order).limit(1);
        let found: Vec<(i32,)> = q.columns::<job::Entity, _>(linked().add(C::End.is_not_null()), sorted).await?;
        Ok(found.first().map(|j| j.0))
    };
    let mut open: Vec<(i32,)> = q.columns::<job::Entity, _>(linked().add(C::End.is_null()), |s| s.column(C::Id)).await?;
    open.sort_unstable();
    let first = ended(Order::Asc).await?.or(open.first().map(|j| j.0));
    let last = match open.last() {
        Some(j) => Some(j.0),
        None => ended(Order::Desc).await?,
    };
    let count = q.count::<job::Entity>(linked()).await? as i32;
    let Some(r) = q.get::<Entity>(id.into()).await? else { return Ok(()) };
    if (r.first_job_id, r.last_job_id, r.jobs) != (first, last, count) {
        let am = ActiveModel { first_job_id: Set(first), last_job_id: Set(last), jobs: Set(count), ..Default::default() };
        q.update::<Entity>(am, all_of().add(Column::Id.eq(id))).await?;
    }
    Ok(())
}

/// Two first uploads at the same time can create two regressions with this tag, then the first one counts
pub async fn find_or_create<R: DBRunner>(q: Q<'_, R>, project: &project::Model, tag: &str) -> Res<i32> {
    let cond = all_of().add(Column::Tag.eq(tag)).add(Column::ProjectId.eq(project.id));
    if let Some(r) = q.first::<Entity>(cond, Column::Id, Order::Asc).await? {
        return Ok(r.id);
    }
    let am = ActiveModel {
        title: Set(format!("{} regression", project.name)),
        tag: Set(tag.to_owned()),
        project_id: Set(project.id),
        jobs: Set(0),
        deleted: Set(false),
        first_job_id: Set(None),
        last_job_id: Set(None),
        ..Default::default()
    };
    Ok(q.insert::<Entity>(am).await?.id)
}

fn json(r: &Model, project: J) -> py::Dict {
    match obj! {"id" => r.id, "title" => &r.title, "tag" => &r.tag, "jobs" => r.jobs, "project" => project} {
        J::Dict(d) => d,
        _ => py::Dict::default(),
    }
}

/// A regression without jobs has nulls in place of the first and the last one, but still has all their fields
fn no_job() -> J {
    const TEXTS: [&str; 5] = ["title", "suite_name", "suite_ver", "product_name", "product_ver"];
    let mut d = py::Dict::default();
    for key in [
        "title",
        "suite_name",
        "suite_ver",
        "end",
        "upload",
        "tests_total",
        "tests_completed",
        "tests_failed",
        "tests_errors",
        "tests_warnings",
        "product_name",
        "product_ver",
        "testcases_total",
        "testcases_errors",
    ] {
        d.set(key, if TEXTS.contains(&key) { J::from("") } else { J::Null });
    }
    J::Dict(d)
}

pub async fn simple_json<R: DBRunner>(app: &App, q: Q<'_, R>, list: &[Model]) -> Res<J> {
    let ids: Vec<i32> = list.iter().flat_map(|r| [r.first_job_id, r.last_job_id]).flatten().collect();
    let mut found: HashMap<i32, job::Model> = HashMap::new();
    for part in ids.chunks(1000) {
        let cond = all_of().add(is_any(job::Column::Id, part.iter().copied()));
        found.extend(q.all::<job::Entity>(cond, &[]).await?.into_iter().map(|j| (j.id, j)));
    }
    let related = jobs::Related::load(q, found.values()).await?;
    let job = |id: Option<i32>| id.and_then(|id| found.get(&id)).map_or_else(no_job, |j| jobs::simple_json(app, j, &related));
    let rows = list.iter().map(|r| {
        let mut d = json(r, related.project(r.project_id));
        d.set("first_job", job(r.first_job_id));
        d.set("last_job", job(r.last_job_id));
        J::Dict(d)
    });
    Ok(J::List(rows.collect()))
}

pub async fn nested_json<R: DBRunner>(app: &App, q: Q<'_, R>, r: &Model) -> Res<J> {
    let list = all_jobs(q, r.id).await?;
    let related = jobs::Related::load(q, list.iter()).await?;
    let mut d = json(r, related.project(r.project_id));
    d.set("jobs_list", list.iter().map(|j| jobs::simple_json(app, j, &related)).collect::<Vec<_>>());
    Ok(J::Dict(d))
}

// The page of a regression ###

const TRENDS: [(f64, &str); 4] = [(0.5, "pt_regr_neg2"), (0.9, "pt_regr_neg"), (1.1, "pt_regr_norm"), (1.5, "pt_regr_pos")];
const CLASSES: [(&str, &str, bool); 5] = [
    ("pt_regr_neg2", "Degradation > 50%", true),
    ("pt_regr_neg", "Degradation > 10%", true),
    ("pt_regr_norm", "No degradation", false),
    ("pt_regr_pos", "Improvement > 10%", false),
    ("pt_regr_pos2", "Improvement > 50%", false),
];

/// The scores of a test in all versions
#[derive(Debug)]
pub struct Series {
    pub key: String,
    /// (the version, the score)
    pub data: Vec<(String, J)>,
    pub title: String,
    pub css_class: &'static str,
    pub less_better: bool,
    pub ratio: f64,
    pub show_regression: bool,
}

impl Series {
    fn new(key: String) -> Self {
        Series {
            key,
            data: vec![],
            title: String::new(),
            css_class: "pt_regr_norm",
            less_better: false,
            ratio: 1.0,
            show_regression: false,
        }
    }

    fn calc_trend(&mut self) {
        let y: Vec<f64> = self.data.iter().map(|d| py::number(&d.1)).collect();
        let (begin, end) = match y.len() {
            0 | 1 => return,
            2..=6 => {
                let x: Vec<f64> = (0..y.len()).map(|n| n as f64).collect();
                let (slope, begin) = stats::linear_fit(&x, &y);
                (begin, begin + slope * (y.len() - 1) as f64)
            }
            n => (stats::mean(&y[..3]), stats::mean(&y[n - 3..])),
        };
        if begin != 0.0 && !self.less_better {
            self.ratio = end / begin;
        } else if end != 0.0 && self.less_better {
            self.ratio = begin / end;
        }
        self.css_class = TRENDS.iter().find(|(thr, _)| self.ratio < *thr).map_or("pt_regr_pos2", |t| t.1);
        self.show_regression = self.ratio <= 0.9 || self.ratio >= 1.1;
    }
}

pub struct Class {
    pub name: &'static str,
    pub count: usize,
    pub title: &'static str,
    pub shown: bool,
}

pub struct View {
    pub jobs: Vec<job::Model>,
    pub groups: Vec<(String, Vec<Series>)>,
    pub classes: Vec<Class>,
}

/// The tests of so many jobs are read by one query, and are in memory at the same time
const AT_ONCE: usize = 100;

#[derive(FromQueryResult)]
struct Row {
    job_id: i32,
    seq_num: i32,
    id: i32,
    tag: String,
    group: String,
    category: String,
    avg_score: Option<f64>,
    metrics: String,
    less_better: bool,
}

pub async fn view<R: DBRunner>(q: Q<'_, R>, id: i32) -> Res<View> {
    use test::Column as T;
    let jobs = linked_jobs(q, id).await?;
    let mut groups: Vec<(String, Vec<Series>)> = vec![];
    let mut group_index: HashMap<String, usize> = HashMap::new();
    let mut index: HashMap<(String, String), (usize, usize)> = HashMap::new();
    let mut found: HashMap<i32, Vec<Row>> = HashMap::new();
    for (n, job) in jobs.iter().enumerate() {
        if n % AT_ONCE == 0 {
            let ids = jobs[n..].iter().take(AT_ONCE).map(|j| j.id);
            let rows: Vec<Row> = q
                .models::<test::Entity, _>(all_of().add(T::JobId.is_in(ids)), |s| {
                    s.columns([T::JobId, T::SeqNum, T::Id, T::Tag, T::Group, T::Category, T::AvgScore, T::Metrics, T::LessBetter])
                        .into_model()
                })
                .await?;
            rows.into_iter().for_each(|t| found.entry(t.job_id).or_default().push(t));
        }
        let mut rows = found.remove(&job.id).unwrap_or_default();
        rows.sort_by_key(|t| (t.seq_num, t.id));
        heavy(|| {
            for t in rows {
                let key = format!("{} {{{}}}", t.tag, t.category);
                let (g, s) = *index.entry((t.group.clone(), key.clone())).or_insert_with(|| {
                    let g = *group_index.entry(t.group.clone()).or_insert_with(|| {
                        groups.push((t.group.clone(), vec![]));
                        groups.len() - 1
                    });
                    groups[g].1.push(Series::new(key));
                    (g, groups[g].1.len() - 1)
                });
                let Some(score) = t.avg_score.filter(|s| *s != 0.0) else { continue };
                let series = &mut groups[g].1[s];
                series.data.push((job.product_ver.clone().unwrap_or_else(|| "?".into()), py::round_float(score)));
                if series.title.is_empty() || t.less_better != series.less_better {
                    series.title = format!("{} [{} is better]", t.metrics, if t.less_better { "lower" } else { "bigger" });
                    series.less_better = t.less_better;
                }
            }
        });
    }
    groups.iter_mut().flat_map(|g| &mut g.1).for_each(Series::calc_trend);

    let mut classes: Vec<Class> = CLASSES.iter().map(|(name, title, shown)| Class { name, count: 0, title, shown: *shown }).collect();
    for class in &mut classes {
        class.count = groups.iter().flat_map(|g| &g.1).filter(|s| s.css_class == class.name).count();
    }
    // The page shows the worst charts at first
    match classes.iter().position(|c| c.count > 0) {
        Some(first) => {
            classes[..first].iter_mut().for_each(|c| c.shown = false);
            classes[first].shown = true;
        }
        None => classes.iter_mut().for_each(|c| c.shown = false),
    }
    Ok(View { jobs, groups, classes })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trend(scores: &[f64], less_better: bool) -> (&'static str, bool) {
        let mut s = Series::new("a".into());
        s.data = scores.iter().map(|v| (String::new(), J::Float(*v))).collect();
        s.less_better = less_better;
        s.calc_trend();
        (s.css_class, s.show_regression)
    }

    #[test]
    fn trends() {
        assert_eq!(trend(&[1.0], false), ("pt_regr_norm", false));
        assert_eq!(trend(&[100.0, 101.0], false), ("pt_regr_norm", false));
        assert_eq!(trend(&[100.0, 80.0], false), ("pt_regr_neg", true));
        assert_eq!(trend(&[100.0, 40.0], false), ("pt_regr_neg2", true));
        assert_eq!(trend(&[100.0, 40.0], true), ("pt_regr_pos2", true));
        assert_eq!(trend(&[1.0, 1.0, 1.0, 9.0, 9.0, 1.3, 1.3, 1.3], false), ("pt_regr_pos", true));
    }
}
