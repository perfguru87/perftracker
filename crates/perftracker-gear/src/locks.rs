//! The locks of the hosts: nobody else runs tests there
use std::collections::{BTreeSet, HashMap, HashSet};

use chrono::Duration;
use sea_orm::{ColumnTrait, Condition, Order};
use toolkit_db::secure::DBRunner;
use uuid::Uuid;

use crate::db::{NotSet, Q, Set, all_of, contains, in_select, int4};
use crate::entity::lock::{ActiveModel, Column, Entity, Model};
use crate::entity::{host, lock_host, lock_type};
use crate::error::{Res, suspicious};
use crate::py::{self, J, Time, time_drf, time_json};
use crate::table::{self, Page, Sort};
use crate::web::Req;
use crate::{hosts, obj};

const MAX_DUR_HRS: i64 = 10 * 366 * 24;

pub fn is_active(lock: &Model) -> bool {
    lock.end.is_none_or(|end| end > py::now())
}

pub fn deadline(lock: &Model) -> Time {
    lock.begin + Duration::hours(i64::from(lock.planned_dur_hrs).clamp(0, MAX_DUR_HRS))
}

/// `int(value)`
fn to_int(v: &J) -> Option<i64> {
    match v {
        J::Int(i) => Some(i64::try_from(*i).unwrap_or(i64::MAX)),
        J::Bool(b) => Some((*b).into()),
        J::Float(f) if f.is_finite() => Some(f.trunc() as i64),
        J::Str(s) => py::parse_int(s),
        _ => None,
    }
}

pub struct Change {
    title: String,
    hosts: Vec<i64>,
    type_name: String,
    planned_dur_hrs: i32,
}

pub fn parse(data: &J) -> Res<Change> {
    let J::Dict(d) = data else { return suspicious("a json object is expected") };
    let Some(title) = d.get("title") else { return suspicious("'title' is not specified: it must be 'title': '...'") };
    let Some(title) = title.as_str().filter(|t| py::is_storable(t) && py::len(t) <= 128) else {
        return suspicious("'title' must be a text of up to 128 characters");
    };
    let Some(hours) = d.get("planned_dur_hrs") else {
        return suspicious("'planned_dur_hrs' is not specified: it must be 'planned_dur_hrs': 12");
    };
    let hosts: Option<Vec<i64>> = data.get("hw_nodes").as_list().and_then(|l| l.iter().map(to_int).collect());
    let Some(hosts) = hosts else { return suspicious("'hw_nodes' must be a list of numbers: 'hw_nodes': [1, 3, ...] ") };
    let Some(name) = data.get("lock_type").as_dict().and_then(|t| t.get("name")) else { return suspicious("'lock_type.name' is not set") };
    let type_name = match name {
        J::Null => String::new(),
        J::Str(s) if py::is_storable(s) => s.clone(),
        _ => return suspicious("'lock_type.name' must be a text"),
    };
    let Some(hours) = to_int(hours) else { return suspicious("'planned_dur_hrs' must be an int") };
    if !(0..=MAX_DUR_HRS).contains(&hours) {
        return suspicious(format!("'planned_dur_hrs' must be from 0 to {MAX_DUR_HRS}"));
    }
    Ok(Change { title: title.into(), hosts, type_name, planned_dur_hrs: hours as i32 })
}

/// Locks the rows of these hosts and of the ones of the lock, so two users can't lock the same host at the same time.
/// The order is always the same, otherwise two transactions could wait for each other
async fn take_hosts<R: DBRunner>(q: Q<'_, R>, lock: i32, hosts: &[i64]) -> Res<HashMap<i64, host::Model>> {
    let linked = q
        .select::<lock_host::Entity>(lock_host::Column::HwfarmnodemodelId, all_of().add(lock_host::Column::HwfarmnodelockmodelId.eq(lock)));
    let own = Condition::any().add(host::Column::LockedById.eq(lock)).add(in_select(host::Column::Id, linked));
    let mut ids: BTreeSet<i32> = hosts.iter().map(|id| int4(*id)).collect();
    ids.extend(q.all::<host::Entity>(own, &[]).await?.iter().map(|h| h.id));
    let mut ret = HashMap::new();
    for part in ids.into_iter().collect::<Vec<_>>().chunks(1000) {
        let part = all_of().add(host::Column::Id.is_in(part.iter().copied()));
        let found = q.find::<host::Entity>(part).order_by(host::Column::Id, Order::Asc).lock_exclusive().all(q.run).await?;
        ret.extend(found.into_iter().map(|h| (i64::from(h.id), h)));
    }
    Ok(ret)
}

/// Sets which hosts are locked by this lock now
pub async fn lock_hosts<R: DBRunner>(q: Q<'_, R>, lock: &Model) -> Res<()> {
    take_hosts(q, lock.id, &[]).await?;
    let set = |id| host::ActiveModel { locked_by_id: Set(id), ..Default::default() };
    q.update::<host::Entity>(set(None), all_of().add(host::Column::LockedById.eq(lock.id))).await?;
    let now = py::now();
    if lock.deleted || lock.end.is_some_and(|end| end <= now || lock.begin > now) {
        return Ok(());
    }
    let own = q.select::<lock_host::Entity>(
        lock_host::Column::HwfarmnodemodelId,
        all_of().add(lock_host::Column::HwfarmnodelockmodelId.eq(lock.id)),
    );
    q.update::<host::Entity>(set(Some(lock.id)), all_of().add(in_select(host::Column::Id, own))).await?;
    Ok(())
}

/// `lock` is None for a new one. Returns its id
pub async fn update<R: DBRunner>(q: Q<'_, R>, lock: Option<Model>, change: &Change) -> Res<i32> {
    let is_new = lock.is_none();
    let mut lock = lock.unwrap_or_else(|| Model {
        id: 0,
        title: String::new(),
        owner: String::new(),
        begin: py::now(),
        end: None,
        manual: true,
        deleted: false,
        planned_dur_hrs: 24,
        lock_type_id: None,
        tenant_id: Uuid::nil(),
    });
    lock.title.clone_from(&change.title);
    lock.deleted = false;
    lock.lock_type_id = None;
    if !change.type_name.is_empty() {
        // The names are not unique, so take the first one in the display order
        let types = q
            .all::<lock_type::Entity>(
                all_of().add(lock_type::Column::Name.eq(&change.type_name)),
                &[(lock_type::Column::Order, Order::Asc), (lock_type::Column::Id, Order::Asc)],
            )
            .await?;
        lock.lock_type_id = types.first().map(|t| t.id);
    }
    if !is_active(&lock) {
        q.save::<Entity>(lock.clone(), &[]).await?;
        return Ok(lock.id);
    }
    lock.planned_dur_hrs = change.planned_dur_hrs;

    if !is_new {
        // Before its hosts, like in unlock()
        q.find::<Entity>(all_of().add(Column::Id.eq(lock.id))).lock_exclusive().one(q.run).await?;
    }
    let hosts = take_hosts(q, lock.id, &change.hosts).await?;
    let mut ids: BTreeSet<i32> = BTreeSet::new();
    for id in &change.hosts {
        let Some(host) = hosts.get(id) else { return suspicious(format!("Hw node #{id} doesn't exist")) };
        if let Some(other) = host.locked_by_id.filter(|other| *other != lock.id) {
            return suspicious(format!("Hw node #{id} is already locked by lock #{other}"));
        }
        ids.insert(host.id);
    }
    if is_new {
        let am = ActiveModel {
            id: NotSet,
            title: Set(lock.title.clone()),
            owner: Set(String::new()),
            begin: Set(lock.begin),
            end: Set(None),
            manual: Set(true),
            deleted: Set(false),
            planned_dur_hrs: Set(lock.planned_dur_hrs),
            lock_type_id: Set(lock.lock_type_id),
            tenant_id: NotSet,
        };
        lock = q.insert::<Entity>(am).await?;
    } else {
        q.save::<Entity>(lock.clone(), &[]).await?;
    }
    q.delete::<lock_host::Entity>(all_of().add(lock_host::Column::HwfarmnodelockmodelId.eq(lock.id))).await?;
    for id in ids {
        let am = lock_host::ActiveModel { hwfarmnodelockmodel_id: Set(lock.id), hwfarmnodemodel_id: Set(id), ..Default::default() };
        q.insert::<lock_host::Entity>(am).await?;
    }
    lock_hosts(q, &lock).await?;
    Ok(lock.id)
}

pub async fn unlock<R: DBRunner>(q: Q<'_, R>, mut lock: Model) -> Res<()> {
    lock.end = Some(py::now());
    lock.deleted = false;
    q.save::<Entity>(lock.clone(), &[]).await?;
    lock_hosts(q, &lock).await
}

async fn types<R: DBRunner>(q: Q<'_, R>) -> Res<Vec<lock_type::Model>> {
    q.all::<lock_type::Entity>(all_of(), &[(lock_type::Column::Order, Order::Asc), (lock_type::Column::Id, Order::Asc)]).await
}

fn type_json(types: &[lock_type::Model], id: Option<i32>) -> J {
    match types.iter().find(|t| Some(t.id) == id) {
        Some(t) => obj! {"name" => &t.name, "bg_color" => &t.bg_color, "fg_color" => &t.fg_color},
        None => obj! {"name" => "Default lock type", "bg_color" => "#777", "fg_color" => "#fff"},
    }
}

/// The ids of the hosts by the ids of the locks
pub async fn hosts_of<R: DBRunner>(q: Q<'_, R>, locks: &[Model]) -> Res<HashMap<i32, Vec<i32>>> {
    let mut ret: HashMap<i32, Vec<i32>> = HashMap::new();
    for part in locks.chunks(1000) {
        let cond = all_of().add(lock_host::Column::HwfarmnodelockmodelId.is_in(part.iter().map(|l| l.id)));
        for l in q.all::<lock_host::Entity>(cond, &[(lock_host::Column::HwfarmnodemodelId, Order::Asc)]).await? {
            ret.entry(l.hwfarmnodelockmodel_id).or_default().push(l.hwfarmnodemodel_id);
        }
    }
    Ok(ret)
}

fn json(lock: &Model, hosts: J, types: &[lock_type::Model]) -> J {
    obj! {
        "title" => &lock.title, "owner" => &lock.owner, "begin" => time_drf(&lock.begin), "end" => lock.end.as_ref().map(time_drf),
        "manual" => lock.manual, "planned_dur_hrs" => lock.planned_dur_hrs, "hw_nodes" => hosts,
        "lock_type" => type_json(types, lock.lock_type_id), "active" => is_active(lock),
    }
}

pub async fn table<R: DBRunner>(q: Q<'_, R>, req: &Req) -> Res<(Page<Model>, J)> {
    let mut cond = all_of();
    let search = req.text("search[value]");
    if !search.is_empty() {
        cond = cond.add(Condition::any().add(contains(Column::Title, &search)).add(contains(Column::Owner, &search)));
    }
    let col = |c| Some(Sort::Col(c));
    let columns = [
        None,
        col(Column::Id),
        col(Column::Title),
        col(Column::Owner),
        col(Column::Begin),
        col(Column::End),
        col(Column::Manual),
        col(Column::PlannedDurHrs),
    ];
    let page = table::page::<Entity, _>(q, req, cond, &columns, false).await?;
    let (types, mut hosts) = (types(q).await?, hosts_of(q, &page.rows).await?);
    let rows = page.rows.iter().map(|l| json(l, hosts.remove(&l.id).unwrap_or_default().into(), &types)).collect();
    Ok((page, J::List(rows)))
}

/// The lock with its own hosts and the free ones, for the dialog that edits it
pub async fn nested_json<R: DBRunner>(q: Q<'_, R>, lock: &Model) -> Res<J> {
    let cond = Condition::any().add(host::Column::LockedById.eq(lock.id)).add(host::Column::LockedById.is_null());
    let list = q.all::<host::Entity>(cond, &[(host::Column::Id, Order::Asc)]).await?;
    Ok(json(lock, J::List(list.iter().map(hosts::nested_json).collect()), &types(q).await?))
}

/// The hosts and their locks of the last days and the next ones
pub async fn timeline<R: DBRunner>(q: Q<'_, R>, project: i64) -> Res<J> {
    let nodes = hosts::visible(q, project).await?;
    let ids: HashSet<i32> = nodes.iter().map(|n| n.id).collect();
    let now = py::now();
    // The page shows 7 days before today and 3 days after it in the time zone of the user
    let (begin, end) = (now - Duration::days(9), now + Duration::days(5));
    let cond = all_of()
        .add(Condition::any().add(Column::End.gte(begin)).add(Column::End.is_null()))
        .add(Column::Begin.lte(end))
        .add(Column::Deleted.eq(false));
    let locks = q.all::<Entity>(cond, &[(Column::Begin, Order::Asc), (Column::Id, Order::Asc)]).await?;
    let mut hosts = hosts_of(q, &locks).await?;
    let types = types(q).await?;
    let mut ret = vec![];
    for lock in &locks {
        let (own, other): (Vec<i32>, Vec<i32>) = hosts.remove(&lock.id).unwrap_or_default().into_iter().partition(|id| ids.contains(id));
        if own.is_empty() {
            continue;
        }
        let deadline = deadline(lock);
        ret.push(obj! {
            "id" => lock.id, "title" => &lock.title, "owner" => &lock.owner, "begin" => time_json(&lock.begin),
            "end" => lock.end.as_ref().map(time_json), "deadline" => time_json(&deadline), "active" => is_active(lock),
            "overdue" => lock.end.is_none() && deadline < now, "hosts" => own, "other_hosts" => other,
            "type" => type_json(&types, lock.lock_type_id),
        });
    }
    let names = if types.is_empty() { vec!["Default lock type".into()] } else { types.into_iter().map(|t| t.name).collect::<Vec<_>>() };
    let nodes: Vec<J> = nodes
        .iter()
        .map(|n| obj! {"id" => n.id, "name" => &n.name, "purpose" => n.purpose.as_deref().unwrap_or(""), "locked_by" => n.locked_by_id})
        .collect();
    Ok(obj! {"locks" => ret, "types" => names, "hosts" => nodes})
}
