//! Several jobs side by side
use std::collections::{HashMap, HashSet};

use sea_orm::sea_query::{Expr, ExprTrait, SimpleExpr};
use sea_orm::{ColumnTrait, Condition, FromQueryResult, IntoActiveModel, Order, QuerySelect};
use toolkit_db::secure::DBRunner;
use uuid::Uuid;

use crate::app::App;
use crate::db::{NotSet, Q, Set, all_of, contains, in_select, int4, is_any};
use crate::entity::comparison::{Column, Entity, Model};
use crate::entity::{comparison_job as link, env_node, job, project, test};
use crate::error::{Error, Res, suspicious};
use crate::limits::heavy;
use crate::py::{self, Dict, J, time_drf};
use crate::table::{self, Page, Sort};
use crate::web::Req;
use crate::{env_node as env, job as jobs, obj, project as projects, stats};

const CHARTS: [&str; 6] = ["Auto", "No charts", "XY-line", "XY-line + trend", "Bar charts", "Bar + trend"];
const TABLES: [&str; 3] = ["Auto", "Hide all tables", "Show all tables"];
const TESTS: [&str; 4] = ["Auto", "Tests w/o warnings", "Tests w/o errors", "All tests"];
const VALUES: [&str; 4] = ["Auto", "Average values", "Min values", "Max values"];
/// The tables of the API are never hidden
const SHOW_TABLE: i32 = 2;

/// The number of the type with this name. None if it is not given
pub fn type_id(types: &[&str], data: &Dict, key: &str) -> Res<Option<i32>> {
    let Some(value) = data.get(key) else { return Ok(None) };
    match types.iter().position(|t| value.as_str() == Some(t)) {
        Some(n) => Ok(Some(n as i32)),
        None => suspicious(format!("Unknown type: {}, acceptable types are: {}", value.to_text(), types.join(","))),
    }
}

pub fn validate(data: &J) -> Res<&Dict> {
    let Some(d) = data.as_dict() else { return suspicious("a json object is expected") };
    let Some(title) = d.get("title") else { return suspicious("Comparison title is not specified: it must be 'title': '...'") };
    if title.as_str().is_none_or(|t| !py::is_storable(t) || py::len(t) > 512) {
        return suspicious("Comparison title must be a text of up to 512 characters");
    }
    match d.get("jobs") {
        None => suspicious("Comparison jobs are not specified: it must be 'jobs': [1, 3, ...] "),
        Some(J::List(_)) => Ok(d),
        Some(_) => suspicious("Comparison jobs must be a list: 'jobs': [1, 3, ...] "),
    }
}

pub fn new(project: Option<i32>) -> Model {
    Model {
        id: 0,
        title: String::new(),
        author: None,
        updated: py::now(),
        is_public: false,
        charts_type: 0,
        tables_type: 0,
        tests_type: 0,
        values_type: 0,
        project_id: project.unwrap_or(0),
        deleted: false,
        job_ids: String::new(),
        baseline_id: None,
        tenant_id: Uuid::nil(),
    }
}

/// `int(id)`
fn job_id(id: &J) -> Option<i64> {
    match id {
        J::Int(i) => i64::try_from(*i).ok(),
        J::Bool(b) => Some((*b).into()),
        J::Float(f) if f.is_finite() => Some(f.trunc() as i64),
        J::Str(s) => py::parse_int(s),
        _ => None,
    }
}

/// Resets everything that is not given, except the baseline. A comparison with id = 0 is new. Returns its id
pub async fn update<R: DBRunner>(q: Q<'_, R>, mut cmp: Model, data: &Dict, deleted: bool) -> Res<i32> {
    cmp.title = data.get("title").map(J::to_text).unwrap_or_default();
    cmp.deleted = deleted;
    cmp.charts_type = type_id(&CHARTS, data, "charts_type")?.unwrap_or(0);
    cmp.tables_type = type_id(&TABLES, data, "tables_type")?.unwrap_or(0);
    cmp.tests_type = type_id(&TESTS, data, "tests_type")?.unwrap_or(0);
    cmp.values_type = type_id(&VALUES, data, "values_type")?.unwrap_or(0);

    let mut found: Vec<(i32, i32)> = vec![];
    for id in data.get("jobs").and_then(J::as_list).unwrap_or_default() {
        let row: Option<(i32, i32)> = match job_id(id) {
            Some(id) => {
                let cond = all_of().add(job::Column::Id.eq(int4(id)));
                q.columns::<job::Entity, _>(cond, |s| s.columns([job::Column::Id, job::Column::ProjectId])).await?.pop()
            }
            None => None,
        };
        let Some(row) = row else { return suspicious(format!("Job with id = '{}' doesn't exist", id.to_text())) };
        found.push(row);
    }
    if cmp.project_id == 0 {
        // The page of all projects, it is not a real project
        let Some((_, project)) = found.first() else { return suspicious("Comparison must have at least one job") };
        cmp.project_id = *project;
    }
    cmp.job_ids = found.iter().map(|(id, _)| id.to_string()).collect::<Vec<_>>().join(",");
    let baseline = match data.get("baseline") {
        Some(v @ (J::Int(_) | J::Float(_) | J::Bool(_))) => Some(py::number(v)),
        Some(_) => None,
        None => cmp.baseline_id.map(f64::from),
    };
    cmp.baseline_id = found.iter().map(|(id, _)| *id).find(|id| Some(f64::from(*id)) == baseline);
    if data.get("baseline").is_some_and(J::is_true) && cmp.baseline_id.is_none() {
        return suspicious("The baseline must be one of the jobs");
    }

    if cmp.id == 0 {
        let mut am = cmp.into_active_model();
        for col in <Column as sea_orm::Iterable>::iter() {
            sea_orm::ActiveModelTrait::reset(&mut am, col);
        }
        am.id = NotSet;
        am.tenant_id = NotSet;
        cmp = q.insert::<Entity>(am).await?;
    } else {
        q.save::<Entity>(cmp.clone(), &[]).await?;
    }
    q.delete::<link::Entity>(all_of().add(link::Column::ComparisonmodelId.eq(cmp.id))).await?;
    let mut seen = HashSet::new();
    for (id, _) in found {
        if seen.insert(id) {
            let am = link::ActiveModel { comparisonmodel_id: Set(cmp.id), jobmodel_id: Set(id), ..Default::default() };
            q.insert::<link::Entity>(am).await?;
        }
    }
    Ok(cmp.id)
}

/// Changes only the title, the jobs, the baseline or 'deleted'
pub async fn patch<R: DBRunner>(q: Q<'_, R>, cmp: Model, data: &Dict) -> Res<i32> {
    let ids = job_ids(q, std::slice::from_ref(&cmp)).await?.remove(&cmp.id).unwrap_or_default();
    let name = |types: &[&str], id: i32| types.get(id as usize).copied().unwrap_or("Auto").to_owned();
    let J::Dict(mut all) = obj!(
        "title" => &cmp.title, "jobs" => ids, "charts_type" => name(&CHARTS, cmp.charts_type), "tables_type" => name(&TABLES, cmp.tables_type),
        "tests_type" => name(&TESTS, cmp.tests_type), "values_type" => name(&VALUES, cmp.values_type),
    ) else {
        return Err(Error::Http404);
    };
    for key in ["title", "jobs", "baseline"] {
        if let Some(value) = data.get(key) {
            all.set(key, value.clone());
        }
    }
    let all = J::Dict(all);
    let all = validate(&all)?;
    if all.get("title").and_then(J::as_str).is_none_or(|t| t.trim().is_empty()) {
        return suspicious("Comparison title must have 1 to 512 characters");
    }
    // The jobs of an old comparison can be gone from the database, it can still be renamed or deleted
    let jobs = all.get("jobs").and_then(J::as_list).unwrap_or_default();
    if (data.has("jobs") && jobs.is_empty()) || !jobs.iter().all(|j| matches!(j, J::Int(_))) {
        return suspicious("Comparison jobs must be a list of numbers: 'jobs': [1, 3, ...] ");
    }
    let deleted = match data.get("deleted") {
        None => cmp.deleted,
        Some(J::Bool(b)) => *b,
        Some(_) => return suspicious("'deleted' must be true or false"),
    };
    update(q, cmp, all, deleted).await
}

/// The ids of the jobs of the comparisons, in the order that the user has set
pub async fn job_ids<R: DBRunner>(q: Q<'_, R>, list: &[Model]) -> Res<HashMap<i32, Vec<i32>>> {
    let mut ret: HashMap<i32, Vec<i32>> = HashMap::new();
    for part in list.chunks(1000) {
        let cond = all_of().add(link::Column::ComparisonmodelId.is_in(part.iter().map(|c| c.id)));
        for l in q.all::<link::Entity>(cond, &[(link::Column::JobmodelId, Order::Asc)]).await? {
            ret.entry(l.comparisonmodel_id).or_default().push(l.jobmodel_id);
        }
    }
    for cmp in list {
        let order: Option<Vec<i64>> = cmp.job_ids.split(',').map(py::parse_int).collect();
        if let (Some(ids), Some(order)) = (ret.get_mut(&cmp.id), order) {
            let place = |id: &i32| order.iter().position(|o| *o == i64::from(*id));
            if ids.iter().all(|id| place(id).is_some()) {
                ids.sort_by_key(place);
            }
        }
    }
    Ok(ret)
}

pub async fn jobs_of<R: DBRunner>(q: Q<'_, R>, cmp: &Model) -> Res<Vec<job::Model>> {
    let ids = job_ids(q, std::slice::from_ref(cmp)).await?.remove(&cmp.id).unwrap_or_default();
    jobs::by_ids(q, 0, &ids.into_iter().map(i64::from).collect::<Vec<_>>()).await
}

// Serializers ###

/// What a list of comparisons needs from the jobs
#[derive(FromQueryResult, Clone)]
struct Brief {
    id: i32,
    suite_name: String,
    suite_ver: String,
    tests_total: i32,
    tests_errors: i32,
    testcases_total: i32,
    testcases_errors: i32,
}

impl From<&job::Model> for Brief {
    fn from(j: &job::Model) -> Self {
        Brief {
            id: j.id,
            suite_name: j.suite_name.clone(),
            suite_ver: j.suite_ver.clone(),
            tests_total: j.tests_total,
            tests_errors: j.tests_errors,
            testcases_total: j.testcases_total,
            testcases_errors: j.testcases_errors,
        }
    }
}

fn json(app: &App, cmp: &Model, list: &[Brief], nodes: &HashMap<i32, Vec<env_node::Model>>, project: J) -> Dict {
    let mut names = HashSet::new();
    let nodes = list.iter().filter_map(|j| nodes.get(&j.id)).flatten().filter(|n| names.insert(n.name.as_str()));
    let env: Vec<J> = nodes.map(|n| env::simple_json(app, n)).collect();
    let texts = |get: fn(&Brief) -> &str| list.iter().map(get).collect::<Vec<_>>().join(", ");
    let numbers = |get: fn(&Brief) -> i32| list.iter().map(get).collect::<Vec<_>>();
    let ret = obj! {
        "id" => cmp.id, "title" => &cmp.title, "suite_name" => texts(|j| &j.suite_name), "suite_ver" => texts(|j| &j.suite_ver),
        "env_node" => env, "updated" => time_drf(&cmp.updated), "tests_total" => numbers(|j| j.tests_total),
        "tests_errors" => numbers(|j| j.tests_errors), "testcases_total" => numbers(|j| j.testcases_total),
        "testcases_errors" => numbers(|j| j.testcases_errors), "project" => project,
    };
    match ret {
        J::Dict(d) => d,
        _ => Dict::default(),
    }
}

pub async fn table<R: DBRunner>(app: &App, q: Q<'_, R>, project: i64, req: &Req) -> Res<(Page<Model>, J)> {
    let mut cond = all_of();
    if project != 0 {
        cond = cond.add(Column::ProjectId.eq(int4(project)));
    }
    cond = cond.add(Column::Deleted.eq(false));
    let job = req.text("job");
    if !job.is_empty() && job.bytes().all(|b| b.is_ascii_digit()) {
        let own = all_of().add(link::Column::JobmodelId.eq(int4(py::parse_int(&job).unwrap_or(i64::MAX))));
        cond = cond.add(in_select(Column::Id, q.select::<link::Entity>(link::Column::ComparisonmodelId, own)));
    }
    // All words must be in the comparison or in its jobs
    for word in req.text("q").split_whitespace().take(10) {
        use env_node::Column as N;
        use job::Column as C;
        let nodes = all_of().add(N::ParentId.is_null()).add(contains(N::Name, word));
        let with_nodes = in_select(C::Id, q.select::<env_node::Entity>(N::JobId, nodes));
        let found = Condition::any().add(contains(C::SuiteName, word)).add(with_nodes);
        let mut own = Condition::any().add(in_select(link::Column::JobmodelId, q.select::<job::Entity>(C::Id, found)));
        let mut any = Condition::any().add(contains(Column::Title, word));
        if let Some(id) = crate::problem::number(word) {
            any = any.add(Column::Id.eq(id));
            own = own.add(link::Column::JobmodelId.eq(id));
        }
        cond = cond.add(any.add(in_select(Column::Id, q.select::<link::Entity>(link::Column::ComparisonmodelId, own))));
    }
    // The jobs of the comparison in the row
    let of_jobs = |value: SimpleExpr| {
        let mut own = q.select::<link::Entity>(link::Column::JobmodelId, all_of());
        own.and_where(Expr::col(link::Column::ComparisonmodelId.as_column_ref()).equals(Column::Id.as_column_ref()));
        let mut found = q.select::<job::Entity>(job::Column::Id, all_of().add(in_select(job::Column::Id, own)));
        found.clear_selects().expr(value);
        Some(Sort::Exprs(vec![SimpleExpr::SubQuery(None, Box::new(found.into()))]))
    };
    let col = |c| Some(Sort::Col(c));
    let columns = [
        None,
        col(Column::Id),
        col(Column::Updated),
        col(Column::ProjectId),
        None,
        None,
        col(Column::Title),
        of_jobs(job::Column::TestsTotal.min()),
        of_jobs(job::Column::TestsErrors.sum()),
    ];
    let page = table::page::<Entity, _>(q, req, cond, &columns, true).await?;

    let mut ids = job_ids(q, &page.rows).await?;
    let all: Vec<i32> = ids.values().flatten().copied().collect::<HashSet<_>>().into_iter().collect();
    let mut briefs: HashMap<i32, Brief> = HashMap::new();
    for part in all.chunks(1000) {
        use job::Column as C;
        let rows: Vec<Brief> = q
            .models::<job::Entity, _>(all_of().add(is_any(C::Id, part.iter().copied())), |s| {
                s.columns([C::Id, C::SuiteName, C::SuiteVer, C::TestsTotal, C::TestsErrors, C::TestcasesTotal, C::TestcasesErrors])
                    .into_model()
            })
            .await?;
        briefs.extend(rows.into_iter().map(|b| (b.id, b)));
    }
    let nodes = env::of_jobs(q, &all, true).await?;
    let projects = projects::all_json(q).await?;
    let rows = page.rows.iter().map(|cmp| {
        let list: Vec<Brief> = ids.remove(&cmp.id).unwrap_or_default().iter().filter_map(|id| briefs.get(id).cloned()).collect();
        let mut d = json(app, cmp, &list, &nodes, projects.get(&cmp.project_id).cloned().unwrap_or_default());
        d.set("jobs", list.iter().map(|j| j.id).collect::<Vec<_>>());
        d.set("baseline", cmp.baseline_id);
        J::Dict(d)
    });
    let rows = J::List(rows.collect());
    Ok((page, rows))
}

pub async fn nested_json<R: DBRunner>(app: &App, q: Q<'_, R>, cmp: &Model) -> Res<J> {
    let list = jobs_of(q, cmp).await?;
    let related = jobs::Related::load(q, list.iter()).await?;
    let briefs: Vec<Brief> = list.iter().map(Into::into).collect();
    let mut d = json(app, cmp, &briefs, &related.env, related.project(cmp.project_id));
    d.set("jobs", list.iter().map(|j| jobs::simple_json(app, j, &related)).collect::<Vec<_>>());
    for (key, value) in [
        ("charts_type", cmp.charts_type),
        ("tables_type", cmp.tables_type),
        ("tests_type", cmp.tests_type),
        ("values_type", cmp.values_type),
    ] {
        d.set(key, value);
    }
    d.set("deleted", cmp.deleted);
    d.set("baseline", cmp.baseline_id);
    Ok(J::Dict(d))
}

// The tables of the tests ###
//  Group[]       : the tests with the same group
//  +- Section[]  : the tests with the same tag and different categories, or the tests of a group without categories
//     +- Row[]   : the same test in all jobs

#[derive(FromQueryResult)]
struct Cell {
    id: i32,
    seq_num: i32,
    tag: String,
    group: String,
    category: String,
    status: String,
    errors: i32,
    avg_score: Option<f64>,
    avg_dev: Option<f64>,
    samples: i32,
    less_better: bool,
}

struct Row {
    id: i32,
    seq_num: i32,
    title: String,
    cells: Vec<Option<Cell>>,
}

impl Row {
    fn json(&self) -> J {
        let mut ret: Vec<J> = vec!["".into(), self.id.into(), self.seq_num.into(), self.title.as_str().into()];
        for (n, cell) in self.cells.iter().enumerate() {
            match cell {
                Some(t) => {
                    let (score, dev) = (t.avg_score.unwrap_or(0.0), t.avg_dev.unwrap_or(0.0));
                    ret.push(py::round_float(score));
                    ret.push(if score == 0.0 { 0.into() } else { J::Int(py::round_int(100.0 * dev / score)) });
                    let failed = t.status == "FAILED";
                    let errors = (t.errors != 0).then(|| format!("{} errors", t.errors));
                    ret.push(errors.into_iter().chain(failed.then(|| t.status.clone())).collect::<Vec<_>>().join(", ").into());
                }
                None => ret.extend(["-".into(), "-".into(), "".into()]),
            }
            for prev in &self.cells[..n] {
                ret.push(match (prev, cell) {
                    (Some(prev), Some(cell)) => change(prev, cell).into(),
                    _ => "- 0".into(),
                });
            }
        }
        J::List(ret)
    }
}

/// '12 1' is 12% more, which is better. The second number is 0 if the difference is not significant, -1 if it is worse
fn change(prev: &Cell, cell: &Cell) -> String {
    let (old, new) = (prev.avg_score.unwrap_or(0.0), cell.avg_score.unwrap_or(0.0));
    let percent = if new == 0.0 || old == 0.0 {
        0.0
    } else if old < new {
        100.0 * (new / old - 1.0)
    } else if old > new {
        -100.0 * (old / new - 1.0)
    } else {
        0.0
    };
    let dev = |c: &Cell| c.avg_dev.unwrap_or(0.0);
    let p = stats::ttest(old, dev(prev), prev.samples.into(), new, dev(cell), cell.samples.into());
    let sign = if p < 0.1 && old != new { if (old < new) == prev.less_better { -1 } else { 1 } } else { 0 };
    format!("{} {sign}", py::round_int(percent))
}

struct Section {
    rows: Vec<Row>,
    index: HashMap<String, usize>,
    tags: HashSet<String>,
}

/// `{id of the section: {"table_data": ..., ...}}`. `section` limits them to one
pub async fn tables<R: DBRunner>(q: Q<'_, R>, jobs: &[i32], section: Option<i64>) -> Res<J> {
    use test::Column as T;
    let mut filter = all_of();
    if let Some(id) = section {
        // A section has the id of one of its tests
        if let Some(sample) = q.get::<test::Entity>(id).await? {
            filter = filter.add(if sample.category.is_empty() { T::Group.eq(sample.group) } else { T::Tag.eq(sample.tag) });
        }
    }
    let mut groups: Vec<Vec<Section>> = vec![];
    let mut group_index: HashMap<String, usize> = HashMap::new();
    let mut section_index: HashMap<(usize, String), usize> = HashMap::new();
    for (n, job) in jobs.iter().enumerate() {
        let mut cells: Vec<Cell> = q
            .models::<test::Entity, _>(all_of().add(T::JobId.eq(*job)).add(filter.clone()), |s| {
                s.columns([
                    T::Id,
                    T::SeqNum,
                    T::Tag,
                    T::Group,
                    T::Category,
                    T::Status,
                    T::Errors,
                    T::AvgScore,
                    T::AvgDev,
                    T::Samples,
                    T::LessBetter,
                ])
                .into_model()
            })
            .await?;
        cells.sort_by_key(|t| (t.seq_num, t.id));
        heavy(|| {
            for t in cells {
                let g = *group_index.entry(t.group.clone()).or_insert_with(|| {
                    groups.push(vec![]);
                    groups.len() - 1
                });
                let key = if t.category.is_empty() { String::new() } else { t.tag.clone() };
                let s = *section_index.entry((g, key)).or_insert_with(|| {
                    groups[g].push(Section { rows: vec![], index: HashMap::new(), tags: HashSet::new() });
                    groups[g].len() - 1
                });
                let section = &mut groups[g][s];
                if !section.tags.contains(&t.tag) {
                    section.tags.insert(t.tag.clone());
                }
                let row = *section.index.entry(format!("{} {}", t.tag, t.category)).or_insert_with(|| {
                    let title = if t.category.is_empty() { t.tag.clone() } else { t.category.clone() };
                    section.rows.push(Row { id: t.id, seq_num: t.seq_num, title, cells: jobs.iter().map(|_| None).collect() });
                    section.rows.len() - 1
                });
                section.rows[row].cells[n] = Some(t);
            }
        });
    }
    let mut ret = Dict::default();
    heavy(|| {
        for s in groups.iter().flatten() {
            let id = s.rows.iter().map(|r| (r.seq_num, r.id)).min().map_or(0, |r| r.1);
            if section.is_some_and(|section| section != i64::from(id)) {
                continue;
            }
            let J::Dict(mut d) = obj!(
                "table_data" => s.rows.iter().map(Row::json).collect::<Vec<_>>(), "table_type" => SHOW_TABLE,
                "pageable" => i32::from(s.rows.len() > 20), "add_title" => i32::from(s.tags.len() == 1),
            ) else {
                continue;
            };
            if s.tags.len() == 1 {
                d.set("title", s.tags.iter().next());
            }
            // Not set(), which looks through all of them: a test is only in one section
            ret.0.push((id.to_string(), d.into()));
        }
    });
    Ok(J::Dict(ret))
}

pub async fn project_of<R: DBRunner>(q: Q<'_, R>, project: i64) -> Res<Option<i32>> {
    Ok(q.get::<project::Entity>(project).await?.map(|p| p.id))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cell(score: f64, less_better: bool) -> Cell {
        Cell {
            id: 1,
            seq_num: 1,
            tag: "a".into(),
            group: String::new(),
            category: String::new(),
            status: "SUCCESS".into(),
            errors: 0,
            avg_score: Some(score),
            avg_dev: Some(0.1),
            samples: 5,
            less_better,
        }
    }

    #[test]
    fn changes() {
        assert_eq!(change(&cell(100.0, false), &cell(150.0, false)), "50 1");
        assert_eq!(change(&cell(100.0, true), &cell(150.0, true)), "50 -1");
        assert_eq!(change(&cell(150.0, false), &cell(100.0, false)), "-50 -1");
        assert_eq!(change(&cell(100.0, false), &cell(100.0, false)), "0 0");
        assert_eq!(change(&cell(0.0, false), &cell(100.0, false)), "0 1");
    }

    #[test]
    fn rows() {
        let failed = Cell { status: "FAILED".into(), errors: 2, ..cell(12.345, false) };
        let row = Row { id: 7, seq_num: 1, title: "a".into(), cells: vec![Some(failed), None] };
        assert_eq!(row.json().dumps(), r#"["", 7, 1, "a", 12.3, 1, "2 errors, FAILED", "-", "-", "", "- 0"]"#);
    }
}
