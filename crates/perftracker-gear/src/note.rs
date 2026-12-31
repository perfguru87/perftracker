//! Notes: what people, AI models and the suites themselves write about a suite, a job or a test
use std::collections::{BTreeSet, HashMap};

use sea_orm::{ColumnTrait, Condition, Order, QuerySelect};
use toolkit_db::secure::DBRunner;

use crate::db::{Q, Set, all_of, contains, in_select, int4};
use crate::entity::note::{ActiveModel, Column, Entity, Model};
use crate::entity::{job, project, test};
use crate::error::{Error, Res, suspicious};
use crate::obj;
use crate::py::{self, Dict, J, time_drf};
use crate::web::Req;

pub const TEXT_MAX: usize = 10_000;
/// Of one job or of one test in an upload
pub const PER_UPLOAD: usize = 20;
const SOURCES: [&str; 3] = ["person", "model", SUITE];
/// The suite has sent it with its results. The next upload of the job replaces such notes
const SUITE: &str = "suite";

/// Where a note is in its job. All fields are empty for the whole job, an empty category is all points of the test
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Place {
    pub group: String,
    pub tag: String,
    pub category: String,
}

impl Place {
    fn of(note: &Model) -> Self {
        Self { group: note.group.clone(), tag: note.tag.clone(), category: note.category.clone() }
    }
}

/// The jobs of a suite. A job without the name of its suite is known by its title, as on the page of the suites
fn of_suite(project: i64, name: &str) -> Condition {
    let unnamed = all_of().add(job::Column::SuiteName.eq("")).add(job::Column::Title.eq(name));
    let ret = all_of().add(Condition::any().add(job::Column::SuiteName.eq(name)).add(unnamed)).add(job::Column::Deleted.eq(false));
    if project == 0 { ret } else { ret.add(job::Column::ProjectId.eq(int4(project))) }
}

fn string(data: &Dict, key: &str, max: usize) -> Res<String> {
    let Some(value) = data.get(key).filter(|v| !v.is_null()) else { return Ok(String::new()) };
    let Some(value) = value.as_str().filter(|v| py::is_storable(v)) else { return suspicious(format!("'{key}' must be a string")) };
    if py::len(value) > max {
        return suspicious(format!("'{key}' is longer than {max} characters"));
    }
    Ok(value.into())
}

fn text(data: &Dict) -> Res<String> {
    let text = string(data, "text", TEXT_MAX)?.trim().to_owned();
    if text.is_empty() { suspicious("'text' is empty") } else { Ok(text) }
}

/// A note about a `suite`, or about a `job` and maybe its test. Returns its id.
///
/// The place must exist: a note with a mistake in the name of a test would never be seen
pub async fn add<R: DBRunner>(q: Q<'_, R>, project: i64, author: &str, data: &Dict) -> Res<i32> {
    let (text, suite) = (text(data)?, string(data, "suite", 512)?);
    let place = Place { group: string(data, "group", 128)?, tag: string(data, "tag", 512)?, category: string(data, "category", 128)? };
    let source = match data.get("source") {
        None => SOURCES[0],
        Some(value) => match value.as_str().and_then(|v| SOURCES.into_iter().find(|s| *s == v)) {
            Some(source) => source,
            None => return suspicious(format!("'source' must be one of: {}", SOURCES.join(", "))),
        },
    };
    let job = match data.get("job").filter(|j| !j.is_null()) {
        None => None,
        Some(id) => match id.as_int().and_then(|id| i64::try_from(id).ok()) {
            Some(id) => Some(id),
            None => return suspicious("'job' must be the number of a job"),
        },
    };
    if job.is_some() != suite.is_empty() {
        return suspicious("a note needs either 'suite' or 'job'");
    }
    if place.tag.is_empty() && place != Place::default() {
        return suspicious("'group' and 'category' need the 'tag' of a test");
    }
    let mut am = ActiveModel::default();
    if let Some(id) = job {
        let found = q.get::<job::Entity>(id).await?.filter(|j| project == 0 || i64::from(j.project_id) == project);
        let Some(job) = found else { return suspicious(format!("job {id} doesn't exist")) };
        if !place.tag.is_empty() {
            use test::Column as T;
            let mut cond = all_of().add(T::JobId.eq(job.id)).add(T::Tag.eq(&*place.tag)).add(T::Group.eq(&*place.group));
            if !place.category.is_empty() {
                cond = cond.add(T::Category.eq(&*place.category));
            }
            if q.count::<test::Entity>(cond).await? == 0 {
                return suspicious(format!(
                    "job {id} has no such test. The group, the tag and the category must be the same as in the job"
                ));
            }
        }
        am.job_id = Set(Some(job.id));
        am.project_id = Set(None);
    } else {
        if place != Place::default() {
            return suspicious("a note about a test needs its 'job'");
        }
        if q.get::<project::Entity>(project).await?.is_none() {
            return suspicious(format!("project {project} doesn't exist"));
        }
        if q.count::<job::Entity>(of_suite(project, &suite)).await? == 0 {
            return suspicious(format!("the project has no jobs of the suite '{suite}'"));
        }
        am.job_id = Set(None);
        am.project_id = Set(Some(int4(project)));
    }
    let now = py::now();
    am.suite = Set(suite);
    (am.group, am.tag, am.category) = (Set(place.group), Set(place.tag), Set(place.category));
    (am.text, am.author, am.source) = (Set(text), Set(author.into()), Set(source.into()));
    (am.created, am.updated) = (Set(now), Set(now));
    Ok(q.insert::<Entity>(am).await?.id)
}

pub async fn change<R: DBRunner>(q: Q<'_, R>, id: i32, data: &Dict) -> Res<i32> {
    let am = ActiveModel { text: Set(text(data)?), updated: Set(py::now()), ..Default::default() };
    q.update::<Entity>(am, all_of().add(Column::Id.eq(id))).await?;
    Ok(id)
}

pub async fn delete<R: DBRunner>(q: Q<'_, R>, id: i32) -> Res<()> {
    q.delete::<Entity>(all_of().add(Column::Id.eq(id))).await?;
    Ok(())
}

/// The notes of a project: about its suites, and about its jobs
fn of_project<R: DBRunner>(q: Q<'_, R>, project: i64) -> Condition {
    let jobs = q.select::<job::Entity>(job::Column::Id, all_of().add(job::Column::ProjectId.eq(int4(project))));
    Condition::any().add(Column::ProjectId.eq(int4(project))).add(in_select(Column::JobId, jobs))
}

pub async fn get<R: DBRunner>(q: Q<'_, R>, project: i64, id: i64) -> Res<Option<Model>> {
    let mut cond = all_of().add(Column::Id.eq(int4(id)));
    if project != 0 {
        cond = cond.add(of_project(q, project));
    }
    Ok(q.find::<Entity>(cond).one(q.run).await?)
}

async fn json<R: DBRunner>(q: Q<'_, R>, list: &[Model]) -> Res<J> {
    use job::Column as C;
    let ids: BTreeSet<i32> = list.iter().filter_map(|n| n.job_id).collect();
    let jobs: Vec<(i32, i32, String, String)> =
        q.columns::<job::Entity, _>(all_of().add(C::Id.is_in(ids)), |s| s.columns([C::Id, C::ProjectId, C::Title, C::SuiteName])).await?;
    let jobs: HashMap<i32, (i32, String, String)> =
        jobs.into_iter().map(|(id, project, title, suite)| (id, (project, title, suite))).collect();
    let rows = list.iter().map(|n| {
        let job = n.job_id.and_then(|id| jobs.get(&id));
        let suite = job.map_or(&n.suite, |(_, title, suite)| if suite.is_empty() { title } else { suite });
        obj! {
            "id" => n.id, "project" => job.map(|j| j.0).or(n.project_id), "suite" => suite, "job" => n.job_id, "job_title" => job.map(|j| j.1.clone()),
            "group" => &n.group, "tag" => &n.tag, "category" => &n.category, "text" => &n.text, "author" => &n.author, "source" => &n.source,
            "created" => time_drf(&n.created), "updated" => time_drf(&n.updated),
        }
    });
    Ok(J::List(rows.collect()))
}

pub async fn one_json<R: DBRunner>(q: Q<'_, R>, id: i32) -> Res<J> {
    let note = q.get::<Entity>(id.into()).await?.ok_or(Error::Http404)?;
    match json(q, &[note]).await? {
        J::List(mut l) => Ok(l.pop().unwrap_or_default()),
        j => Ok(j),
    }
}

/// A page of the notes, the newest first. `suite` is a name, with `with_jobs=1` the notes about its jobs are here too.
/// `jobs` has the numbers of jobs of any projects. `group`, `tag` and `category` are about one test
pub async fn page<R: DBRunner>(q: Q<'_, R>, project: i64, req: &Req) -> Res<J> {
    let mut cond = all_of();
    if req.get("jobs").is_some() {
        cond = cond.add(Column::JobId.is_in(req.ids("jobs", 50)?.into_iter().map(int4)));
    } else if project != 0 {
        cond = cond.add(of_project(q, project));
    }
    if let Some(suite) = req.has("suite") {
        let mut any = Condition::any().add(Column::Suite.eq(suite));
        if req.text("with_jobs") == "1" {
            any = any.add(in_select(Column::JobId, q.select::<job::Entity>(job::Column::Id, of_suite(project, suite))));
        }
        cond = cond.add(any);
    }
    for (key, column) in [("group", Column::Group), ("tag", Column::Tag), ("category", Column::Category), ("source", Column::Source)] {
        if let Some(value) = req.get(key) {
            cond = cond.add(column.eq(value));
        }
    }
    let search = req.text("search");
    let search = search.trim();
    if !search.is_empty() {
        let mut any = Condition::any();
        for column in [Column::Text, Column::Author, Column::Suite, Column::Tag] {
            any = any.add(contains(column, search));
        }
        cond = cond.add(any);
    }
    let count = i64::try_from(q.count::<Entity>(cond.clone()).await?).unwrap_or(i64::MAX);
    let per_page = req.id("per_page")?.unwrap_or(25).clamp(1, 200);
    let pages = Ord::max((count + per_page - 1) / per_page, 1);
    let page = req.id("page")?.unwrap_or(1).clamp(1, pages);
    let list = q
        .find::<Entity>(cond)
        .order_by(Column::Id, Order::Desc)
        .offset(((page - 1) * per_page) as u64)
        .limit(per_page as u64)
        .all(q.run)
        .await?;
    Ok(obj! {"count" => count, "page" => page, "pages" => pages, "per_page" => per_page, "notes" => json(q, &list).await?})
}

/// Makes the notes of the suite the same as in its upload. The ones of people and models stay, and so does a note that has not changed.
/// `is_whole`: the upload has the whole job, so what it does not mention is gone
pub async fn replace<R: DBRunner>(q: Q<'_, R>, job: i32, notes: Vec<(Place, Vec<String>)>, is_whole: bool) -> Res<()> {
    if notes.is_empty() && !is_whole {
        return Ok(());
    }
    let places: BTreeSet<Place> = notes.iter().map(|(place, _)| place.clone()).collect();
    let mut wanted: Vec<(Place, String)> =
        notes.into_iter().flat_map(|(p, texts)| texts.into_iter().map(move |t| (p.clone(), t))).collect();
    let mut old = vec![];
    for note in q.all::<Entity>(all_of().add(Column::JobId.eq(job)).add(Column::Source.eq(SUITE)), &[]).await? {
        let place = Place::of(&note);
        if let Some(same) = wanted.iter().position(|(p, text)| *p == place && *text == note.text) {
            wanted.remove(same);
        } else if is_whole || places.contains(&place) {
            old.push(note.id);
        }
    }
    for part in old.chunks(500) {
        q.delete::<Entity>(all_of().add(Column::Id.is_in(part.iter().copied()))).await?;
    }
    let now = py::now();
    for part in wanted.chunks(500) {
        let rows = part.iter().map(|(place, text)| ActiveModel {
            project_id: Set(None),
            suite: Set(String::new()),
            job_id: Set(Some(job)),
            group: Set(place.group.clone()),
            tag: Set(place.tag.clone()),
            category: Set(place.category.clone()),
            text: Set(text.clone()),
            author: Set(String::new()),
            source: Set(SUITE.into()),
            created: Set(now),
            updated: Set(now),
            ..Default::default()
        });
        q.insert_many::<Entity>(rows.collect()).await?;
    }
    Ok(())
}

/// The notes of a job as a suite uploads them. The other server shows them as notes of the suite, so the text says who has written it
pub async fn for_export<R: DBRunner>(q: Q<'_, R>, job: i32) -> Res<HashMap<Place, Vec<J>>> {
    let mut ret: HashMap<Place, Vec<J>> = HashMap::new();
    for note in q.all::<Entity>(all_of().add(Column::JobId.eq(job)), &[(Column::Id, Order::Asc)]).await? {
        let by = match (&*note.source, &*note.author) {
            (SUITE, _) => String::new(),
            ("model", "") => "\n\nWritten by an AI model".into(),
            ("model", author) => format!("\n\nWritten by an AI model for {author}"),
            (_, "") => "\n\nWritten by a person".into(),
            (_, author) => format!("\n\nWritten by {author}"),
        };
        let text = format!("{}{by}", py::cut(&note.text, TEXT_MAX - py::len(&by)));
        let own = ret.entry(Place::of(&note)).or_default();
        if own.len() < PER_UPLOAD {
            own.push(text.into());
        }
    }
    Ok(ret)
}
