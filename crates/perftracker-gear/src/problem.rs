//! What people have decided about the results of some tests: a confirmed verdict is a problem, and a result that nobody trusts needs
//! a rerun.
//!
//! A verdict has two states. The server finds the first one: a fail, a warning, unsure. A person gives the second one, and it is the
//! status of the problem: open, closed or ignored. An ignored problem is not in the lists, it only keeps what a person has said.
use std::collections::{BTreeSet, HashMap};

use sea_orm::sea_query::{Expr, ExprTrait};
use sea_orm::{ColumnTrait, Condition, Order};
use toolkit_db::secure::DBRunner;

use crate::contract::{Confirmation, Problem, ProblemKind, ProblemTest};
use crate::db::{Q, Set, all_of, contains, in_select, int4, is_any};
use crate::entity::problem::{ActiveModel, Column, Entity, Model};
use crate::entity::{job, problem_test as ptest};
use crate::error::{Error, Res, suspicious};
use crate::obj;
use crate::py::{self, Dict, J, time_drf};
use crate::web::Req;

const PROBLEM: &str = ProblemKind::Problem.word().code;
const RERUN: &str = ProblemKind::Rerun.word().code;
const KINDS: [&str; 2] = [PROBLEM, RERUN];
const OPEN: &str = Confirmation::Open.word().code;
const CLOSED: &str = Confirmation::Closed.word().code;
const IGNORED: &str = Confirmation::Ignored.word().code;
const STATUSES: [&str; 3] = [OPEN, CLOSED, IGNORED];
/// The status of a list that means the open and the closed ones, and the one that means the ignored ones too
const ALL: &str = "all";
const ANY: &str = "any";
const LINKS_MAX: usize = 20;
const DESCRIPTION_MAX: usize = 65536;

fn choice(data: &Dict, key: &str, choices: &[&str]) -> Res<Option<String>> {
    let Some(value) = data.get(key) else { return Ok(None) };
    match value.as_str().filter(|v| choices.contains(v)) {
        Some(value) => Ok(Some(value.into())),
        None => suspicious(format!("'{key}' must be one of: {}", choices.join(", "))),
    }
}

fn text(data: &Dict, key: &str, max: usize) -> Res<Option<String>> {
    let Some(value) = data.get(key) else { return Ok(None) };
    let Some(value) = value.as_str().filter(|v| py::is_storable(v)) else { return suspicious(format!("'{key}' must be a string")) };
    if py::len(value) > max {
        return suspicious(format!("'{key}' is longer than {max} characters"));
    }
    Ok(Some(value.trim().into()))
}

fn links(data: &Dict) -> Res<Option<J>> {
    let Some(value) = data.get("links") else { return Ok(None) };
    let list: Option<Vec<&str>> = value.as_list().and_then(|l| l.iter().map(|i| i.as_str().map(str::trim)).collect());
    let Some(list) = list else { return suspicious("'links' must be a list of strings") };
    let list: Vec<&str> = list.into_iter().filter(|l| !l.is_empty()).collect();
    if list.len() > LINKS_MAX {
        return suspicious(format!("a problem can have up to {LINKS_MAX} links"));
    }
    let mut ret: Vec<&str> = vec![];
    for link in list {
        if !py::is_storable(link) {
            return suspicious("a link has characters that can't be stored");
        }
        let rest = link.split_once("://").filter(|(scheme, _)| scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https"));
        let host = rest.map_or("", |(_, rest)| rest.split(['/', '?', '#']).next().unwrap_or(""));
        if host.is_empty() || host.contains('[') != host.contains(']') {
            return suspicious(format!("a link must begin with http:// or https://, got: {}", py::cut(link, 200)));
        }
        if !ret.contains(&link) {
            ret.push(link);
        }
    }
    Ok(Some(ret.into()))
}

/// (the id of the job, the group, the tag, the reason: what the decision covers, see `reason`)
type Key = (i64, String, String, String);

const REASON_MAX: usize = 256;

/// A decision about one check of the verdicts, or about one measured thing of it. An empty reason is the whole chart
pub fn reason(check: usize, what: Option<&str>) -> String {
    what.map_or_else(|| check.to_string(), |what| py::cut(&format!("{check}:{what}"), REASON_MAX).to_string())
}

fn tests(data: &Dict, key: &str) -> Res<Option<BTreeSet<Key>>> {
    let Some(value) = data.get(key) else { return Ok(None) };
    let parse = |t: &J| -> Option<Key> {
        let t1 = t.as_dict()?;
        let optional = |name: &str| t1.get(name).map_or(Some(""), J::as_str);
        let (group, reason) = (optional("group")?, optional("reason")?);
        let tag = t.get("tag").as_str().filter(|t| !t.is_empty())?;
        Some((i64::try_from(t.get("job").as_int()?).ok()?, group.into(), tag.into(), reason.into()))
    };
    let keys: Option<BTreeSet<Key>> = value.as_list().and_then(|l| l.iter().map(parse).collect());
    let Some(keys) = keys else { return suspicious("'tests' must be a list like [{'job': 1, 'group': '...', 'tag': '...'}, ...]") };
    if keys.iter().any(|(_, group, tag, reason)| [group, tag, reason].iter().any(|s| !py::is_storable(s))) {
        return suspicious("the tag, the group or the reason of a test can't have NUL characters");
    }
    if keys.iter().any(|(_, group, tag, reason)| py::len(tag) > 512 || py::len(group) > 128 || py::len(reason) > REASON_MAX) {
        return suspicious("the tag, the group or the reason of a test is too long");
    }
    Ok(Some(keys))
}

/// The results of a new problem that the request is about
pub fn tests_of(data: &Dict) -> Res<Vec<ProblemTest>> {
    let all = tests(data, "tests")?.unwrap_or_default();
    let test = |(job, group, tag, reason): Key| {
        let reason = Some(reason).filter(|r| !r.is_empty());
        Ok(ProblemTest { job: crate::test::int32(job)?, group, tag, reason })
    };
    all.into_iter().map(test).collect()
}

/// The jobs can be of any projects, like the jobs of a comparison
async fn new_tests<R: DBRunner>(q: Q<'_, R>, data: &Dict, key: &str) -> Res<Option<BTreeSet<Key>>> {
    let Some(keys) = tests(data, key)? else { return Ok(None) };
    let ids: Vec<i64> = keys.iter().map(|k| k.0).collect::<BTreeSet<_>>().into_iter().collect();
    let mut found = 0;
    for part in ids.chunks(1000) {
        found += q.count::<job::Entity>(all_of().add(is_any(job::Column::Id, part.iter().map(|id| int4(*id))))).await?;
    }
    if found != ids.len() as u64 {
        return suspicious("some of the jobs don't exist");
    }
    Ok(Some(keys))
}

/// Changes only the given fields. `tests` replaces the list of the tests, `add_tests` adds new ones to it,
/// so that two users can attach different tests at the same time. `remove_tests` detaches only the given ones.
///
/// `id` is None for a new problem. Returns its id
pub async fn update<R: DBRunner>(q: Q<'_, R>, id: Option<i32>, project: i32, author: &str, data: &Dict) -> Res<i32> {
    let mut am = ActiveModel::default();
    let (kind, status) = (choice(data, "kind", &KINDS)?, choice(data, "status", &STATUSES)?);
    let old = match id {
        Some(id) => q.get::<Entity>(id.into()).await?,
        None => None,
    };
    let is = |new: &Option<String>, old: Option<&String>, word: &str| new.as_ref().or(old).is_some_and(|w| w == word);
    if is(&kind, old.as_ref().map(|p| &p.kind), RERUN) && is(&status, old.as_ref().map(|p| &p.status), IGNORED) {
        return suspicious("a request to run again can't be ignored: close it or delete it");
    }
    if let Some(kind) = kind {
        am.kind = Set(kind);
    }
    if let Some(status) = status {
        am.status = Set(status);
    }
    match text(data, "title", 512)? {
        Some(title) if !title.is_empty() => am.title = Set(title),
        None if id.is_some() => {}
        _ => return suspicious("'title' is empty"),
    }
    if let Some(description) = text(data, "description", DESCRIPTION_MAX)? {
        am.description = Set(description);
    }
    if let Some(links) = links(data)? {
        am.links = Set((&links).into());
    }
    let replace = new_tests(q, data, "tests").await?;
    let mut add = new_tests(q, data, "add_tests").await?.unwrap_or_default();
    let remove = tests(data, "remove_tests")?.unwrap_or_default();

    let now = py::now();
    am.updated = Set(now);
    let id = match id {
        // The update locks the row, so two changes of the tests go one after another
        Some(id) => {
            q.update::<Entity>(am, all_of().add(Column::Id.eq(id))).await?;
            id
        }
        None => {
            fn default<T: Into<sea_orm::Value>>(value: sea_orm::ActiveValue<T>, default: T) -> sea_orm::ActiveValue<T> {
                if value.is_set() { value } else { Set(default) }
            }
            am.kind = default(am.kind, PROBLEM.into());
            am.status = default(am.status, OPEN.into());
            am.description = default(am.description, String::new());
            am.links = default(am.links, serde_json::json!([]));
            am.project_id = Set(project);
            am.author = Set(author.into());
            am.created = Set(now);
            q.insert::<Entity>(am).await?.id
        }
    };
    let of_problem = || all_of().add(ptest::Column::ProblemId.eq(id));
    if let Some(mut replace) = replace {
        for t in q.all::<ptest::Entity>(of_problem(), &[]).await? {
            if !replace.remove(&(t.job_id.into(), t.group, t.tag, t.reason)) {
                q.delete::<ptest::Entity>(all_of().add(ptest::Column::Id.eq(t.id))).await?;
            }
        }
        add.extend(replace);
    }
    for (job, group, tag, reason) in remove {
        let mut cond = of_problem().add(ptest::Column::JobId.eq(job)).add(ptest::Column::Group.eq(group)).add(ptest::Column::Tag.eq(tag));
        // Without a reason the whole chart is detached
        if !reason.is_empty() {
            cond = cond.add(ptest::Column::Reason.eq(reason));
        }
        q.delete::<ptest::Entity>(cond).await?;
    }
    for (job, group, tag, reason) in add {
        let am = ptest::ActiveModel {
            problem_id: Set(id),
            job_id: Set(crate::test::int32(job)?),
            group: Set(group),
            tag: Set(tag),
            reason: Set(reason),
            ..Default::default()
        };
        use ptest::Column as C;
        q.insert_or_ignore::<ptest::Entity>(am, &[C::ProblemId, C::JobId, C::Group, C::Tag, C::Reason]).await?;
    }
    Ok(id)
}

/// A problem about a verdict leaves the list, and the verdict is ignored from now on: it is not a problem. What was written about it
/// stays, so a person can confirm it again. Nothing else needs a request to run again, or a problem without results.
///
/// Is it ignored now? If not, it does not exist any more
pub async fn delete<R: DBRunner>(q: Q<'_, R>, p: &Model) -> Res<bool> {
    let of_problem = || all_of().add(ptest::Column::ProblemId.eq(p.id));
    let is_ignored = p.kind == PROBLEM && q.count::<ptest::Entity>(of_problem()).await? > 0;
    if is_ignored {
        let am = ActiveModel { status: Set(IGNORED.into()), updated: Set(py::now()), ..Default::default() };
        q.update::<Entity>(am, all_of().add(Column::Id.eq(p.id))).await?;
    } else {
        q.delete::<ptest::Entity>(of_problem()).await?;
        q.delete::<Entity>(all_of().add(Column::Id.eq(p.id))).await?;
    }
    Ok(is_ignored)
}

/// An open request to run some tests again
pub struct Rerun {
    pub id: i32,
    pub tests: Vec<ProblemTest>,
}

/// The requests that the results of this job can answer: all their jobs are older
pub async fn reruns<R: DBRunner>(q: Q<'_, R>, project: i32, job: i32) -> Res<Vec<Rerun>> {
    let cond = all_of().add(Column::ProjectId.eq(project)).add(Column::Kind.eq(RERUN)).add(Column::Status.eq(OPEN));
    let mut found: HashMap<i32, Vec<ProblemTest>> = HashMap::new();
    for t in q.all::<ptest::Entity>(all_of().add(in_select(ptest::Column::ProblemId, q.select::<Entity>(Column::Id, cond))), &[]).await? {
        found.entry(t.problem_id).or_default().push(test_of(t).1);
    }
    let mut ret: Vec<Rerun> = found.into_iter().map(|(id, tests)| Rerun { id, tests }).collect();
    ret.retain(|r| r.tests.iter().all(|t| t.job < job));
    ret.sort_by_key(|r| r.id);
    Ok(ret)
}

/// The tests have passed. `text` tells where, at the end of the description
pub async fn close_rerun<R: DBRunner>(q: Q<'_, R>, id: i32, text: &str) -> Res<()> {
    let Some(old) = q.get::<Entity>(id.into()).await? else { return Ok(()) };
    let description = format!("{}\n\n{text}", old.description).trim().to_owned();
    let am = ActiveModel { status: Set(CLOSED.into()), description: Set(description), updated: Set(py::now()), ..Default::default() };
    // Somebody can close it at the same time
    q.update::<Entity>(am, all_of().add(Column::Id.eq(id)).add(Column::Status.eq(OPEN))).await?;
    Ok(())
}

/// With the number of its problem
fn test_of(t: ptest::Model) -> (i32, ProblemTest) {
    (t.problem_id, ProblemTest { job: t.job_id, group: t.group, tag: t.tag, reason: Some(t.reason).filter(|r| !r.is_empty()) })
}

pub async fn get<R: DBRunner>(q: Q<'_, R>, project: i64, id: i64) -> Res<Option<Model>> {
    let p = q.get::<Entity>(id).await?;
    Ok(p.filter(|p| project == 0 || i64::from(p.project_id) == project))
}

pub async fn json<R: DBRunner>(q: Q<'_, R>, list: &[Model]) -> Res<J> {
    let mut tests: HashMap<i32, Vec<ProblemTest>> = HashMap::new();
    let cond = all_of().add(ptest::Column::ProblemId.is_in(list.iter().map(|p| p.id)));
    for t in q.all::<ptest::Entity>(cond, &[(ptest::Column::JobId, Order::Desc), (ptest::Column::Id, Order::Asc)]).await? {
        let (id, test) = test_of(t);
        tests.entry(id).or_default().push(test);
    }
    let rows = list.iter().map(|p| {
        let problem = Problem {
            id: p.id,
            project: p.project_id,
            kind: ProblemKind::ALL.into_iter().find(|k| k.word().code == p.kind).unwrap_or(ProblemKind::Problem),
            status: Confirmation::ALL.into_iter().find(|c| c.word().code == p.status).unwrap_or(Confirmation::Open),
            title: p.title.clone(),
            description: p.description.clone(),
            links: serde_json::from_value(p.links.clone()).unwrap_or_default(),
            author: p.author.clone(),
            created: time_drf(&p.created).to_text(),
            updated: time_drf(&p.updated).to_text(),
            tests: tests.remove(&p.id).unwrap_or_default(),
        };
        J::from(&serde_json::to_value(problem).unwrap_or_default())
    });
    Ok(J::List(rows.collect()))
}

pub async fn one_json<R: DBRunner>(q: Q<'_, R>, id: i32) -> Res<J> {
    let p = q.get::<Entity>(id.into()).await?.ok_or(Error::Http404)?;
    match json(q, &[p]).await? {
        J::List(mut l) => Ok(l.pop().unwrap_or_default()),
        j => Ok(j),
    }
}

/// `#12` and `12` find the object with this id
pub fn number(word: &str) -> Option<i32> {
    let word = word.trim_start_matches('#');
    (!word.is_empty() && word.len() < 10 && word.bytes().all(|b| b.is_ascii_digit())).then(|| word.parse().ok()).flatten()
}

/// A page of the problems, the newest first. The ignored ones are in it only if the request asks for them
pub async fn page<R: DBRunner>(q: Q<'_, R>, project: i64, req: &Req) -> Res<J> {
    let mut cond = all_of();
    let with_tests = |c: Condition| in_select(Column::Id, q.select::<ptest::Entity>(ptest::Column::ProblemId, c));
    if req.get("jobs").is_some() {
        // A problem of any project can have their tests
        cond = cond.add(with_tests(all_of().add(ptest::Column::JobId.is_in(req.ids("jobs", 50)?.into_iter().map(int4)))));
    } else if project != 0 {
        cond = cond.add(Column::ProjectId.eq(int4(project)));
    }
    if let Some(kind) = req.get("kind").filter(|k| KINDS.contains(k)) {
        cond = cond.add(Column::Kind.eq(kind));
    }
    let search = req.text("search");
    let search = search.trim();
    if !search.is_empty() {
        let mut any = Condition::any();
        for col in [Column::Title, Column::Description, Column::Links, Column::Author] {
            any = any.add(contains(col, search));
        }
        any = any.add(with_tests(all_of().add(contains(ptest::Column::Tag, search))));
        if let Some(id) = number(search) {
            any = any.add(Column::Id.eq(id));
        }
        cond = cond.add(any);
    }

    let status = req.get("status").filter(|s| STATUSES.contains(s) || *s == ANY).unwrap_or(ALL);
    let mut counts = Dict::default();
    let (mut all, mut count) = (0, 0);
    for name in STATUSES {
        // The ignored ones are not problems, so the page does not need their number
        if name == IGNORED && status != IGNORED && status != ANY {
            continue;
        }
        let found = q.count::<Entity>(cond.clone().add(Column::Status.eq(name))).await? as i64;
        counts.set(name, found);
        all += if name == IGNORED { 0 } else { found };
        count += if [name, ALL, ANY].contains(&status) { found } else { 0 };
    }
    counts.set(ALL, all);
    cond = match status {
        ANY => cond,
        ALL => cond.add(Column::Status.ne(IGNORED)),
        status => cond.add(Column::Status.eq(status)),
    };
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
    Ok(obj! {"counts" => counts, "page" => page, "pages" => pages, "per_page" => per_page, "problems" => json(q, &list).await?})
}

/// The latest open problems for the home page, and the number of all of them
pub async fn latest<R: DBRunner>(q: Q<'_, R>, project: i64) -> Res<(Vec<Model>, i64)> {
    let mut cond = all_of().add(Column::Status.eq(OPEN)).add(Column::Kind.eq(PROBLEM));
    if project != 0 {
        cond = cond.add(Expr::col(Column::ProjectId).eq(int4(project)));
    }
    let count = q.count::<Entity>(cond.clone()).await? as i64;
    Ok((q.find::<Entity>(cond).order_by(Column::Id, Order::Desc).limit(8).all(q.run).await?, count))
}

/// What people have decided about a test
#[derive(Clone)]
pub struct Decision {
    id: i32,
    project: i32,
    kind: String,
    status: String,
    title: String,
}

impl Decision {
    pub fn is_rerun(&self) -> bool {
        self.kind == RERUN
    }
    pub fn confirmation(&self) -> Confirmation {
        Confirmation::ALL.into_iter().find(|c| c.word().code == self.status).unwrap_or(Confirmation::Open)
    }
    pub fn json(&self) -> J {
        obj! {"id" => self.id, "project" => self.project, "kind" => &self.kind, "status" => &self.status, "title" => &self.title}
    }
}

pub type Decisions = HashMap<(String, String), Vec<(String, Decision)>>;

/// By the (group, tag) of a test, with the reasons, the most important ones first: what is decided about it in this job, or in a problem of
/// the project that is open or ignored, so that nobody decides the same again after each run. A request to run again is only about
/// its own jobs. The newest problem counts, and an open one is before the other ones
pub async fn decisions<R: DBRunner>(q: Q<'_, R>, job: i32, project: i32) -> Res<Decisions> {
    let lasting = all_of().add(Column::Status.is_in([OPEN, IGNORED])).add(Column::Kind.eq(PROBLEM)).add(Column::ProjectId.eq(project));
    let open = q.select::<Entity>(Column::Id, lasting);
    let cond = Condition::any().add(ptest::Column::JobId.eq(job)).add(in_select(ptest::Column::ProblemId, open));
    let tests = q.all::<ptest::Entity>(cond, &[]).await?;
    let ids: Vec<i32> = tests.iter().map(|t| t.problem_id).collect();
    let mut known: HashMap<i32, Decision> = HashMap::new();
    for part in ids.chunks(500) {
        for p in q.all::<Entity>(all_of().add(is_any(Column::Id, part.iter().copied())), &[]).await? {
            known.insert(p.id, Decision { id: p.id, project: p.project_id, kind: p.kind, status: p.status, title: p.title });
        }
    }
    let mut ret = Decisions::new();
    for t in tests {
        let Some(found) = known.get(&t.problem_id) else { continue };
        ret.entry((t.group, t.tag)).or_default().push((t.reason, found.clone()));
    }
    for list in ret.values_mut() {
        list.sort_by_key(|(_, d)| std::cmp::Reverse((!d.is_rerun(), d.status == OPEN, d.id)));
    }
    Ok(ret)
}
