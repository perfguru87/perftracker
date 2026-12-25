//! The registered hosts of the test infrastructure
use sea_orm::sea_query::{Expr, ExprTrait};
use sea_orm::{ColumnTrait, Condition, IntoActiveModel, Order};
use toolkit_db::secure::DBRunner;

use crate::db::{NotSet, Q, Set, all_of, contains, in_select, int4};
use crate::dbtypes::Uuid;
use crate::drf::Validator;
use crate::entity::host::{Column, Entity, Model};
use crate::entity::{host_project, project};
use crate::error::{Res, suspicious};
use crate::obj;
use crate::py::{self, Dict, J};
use crate::table::{self, Page, Sort};
use crate::web::Req;

pub async fn by_hw_uuid<R: DBRunner>(q: Q<'_, R>, uuid: Uuid) -> Res<Option<Model>> {
    q.first::<Entity>(all_of().add(Column::HwUuid.eq(uuid)), Column::Id, Order::Asc).await
}

pub fn of_project<R: DBRunner>(q: Q<'_, R>, project: i64) -> Condition {
    let cond = all_of();
    if project == 0 {
        return cond;
    }
    use host_project::Column as C;
    cond.add(in_select(
        Column::Id,
        q.select::<host_project::Entity>(C::HwfarmnodemodelId, all_of().add(C::ProjectmodelId.eq(int4(project)))),
    ))
}

/// Creates the host, or updates its profile. Returns (id, created).
/// It never changes what people edit: the name, the purpose, the notes, the lock and so on
pub async fn register<R: DBRunner>(q: Q<'_, R>, project: &project::Model, data: &Dict) -> Res<(i32, bool)> {
    let mut v = Validator::new(data);
    let uuid = v.uuid("hw_uuid");
    let name = v.required("name", 64);
    let hostname = v.required("hostname", 256);
    let mut texts = vec![];
    // The order is the one of the fields in Python, and so is the order of the errors
    texts.push(v.optional("os", 128));
    texts.push(v.optional("vendor", 64));
    texts.push(v.optional("model", 128));
    let (numa_nodes, cpus_count) = (v.int("numa_nodes"), v.int("cpus_count"));
    texts.push(v.optional("cpu_info", 64));
    let ram_gb = v.float("ram_gb");
    texts.push(v.optional("ram_info", 64));
    let storage_tb = v.float("storage_tb");
    texts.push(v.optional("storage_info", 64));
    if let Err(e) = v.finish() {
        return suspicious(e);
    }

    let mut found = match uuid {
        Some(uuid) => by_hw_uuid(q, uuid).await?,
        None => None,
    };
    if found.is_none() {
        // Somebody could add this host by hand
        let cond = of_project(q, project.id.into()).add(Column::HwUuid.is_null()).add(Column::Hostname.eq(&hostname));
        found = q.first::<Entity>(cond, Column::Id, Order::Asc).await?;
    }
    let created = found.is_none();
    let mut am = match found {
        Some(h) => h.into_active_model(),
        None => blank(name).into_active_model(),
    };
    am.hw_uuid = Set(uuid);
    am.hostname = Set(hostname);
    let mut texts = texts.into_iter();
    for field in [&mut am.os, &mut am.vendor, &mut am.model, &mut am.cpu_info, &mut am.ram_info, &mut am.storage_info] {
        if let Some(Some(text)) = texts.next() {
            *field = Set(text);
        }
    }
    if data.has("numa_nodes") {
        am.numa_nodes = Set(numa_nodes);
    }
    if data.has("cpus_count") {
        am.cpus_count = Set(cpus_count);
    }
    if data.has("ram_gb") {
        am.ram_gb = Set(ram_gb);
    }
    if data.has("storage_tb") {
        am.storage_tb = Set(storage_tb);
    }
    let id = if created {
        for col in <Column as sea_orm::Iterable>::iter() {
            sea_orm::ActiveModelTrait::reset(&mut am, col);
        }
        am.id = NotSet;
        am.tenant_id = NotSet;
        q.insert::<Entity>(am).await?.id
    } else {
        let id = am.id.clone().unwrap();
        q.update::<Entity>(am, all_of().add(Column::Id.eq(id))).await?;
        id
    };
    let link = host_project::ActiveModel { hwfarmnodemodel_id: Set(id), projectmodel_id: Set(project.id), ..Default::default() };
    q.insert_or_ignore::<host_project::Entity>(link, &[host_project::Column::HwfarmnodemodelId, host_project::Column::ProjectmodelId])
        .await?;
    Ok((id, created))
}

fn blank(name: String) -> Model {
    let empty = String::new;
    Model {
        id: 0,
        name,
        hostname: empty(),
        hidden: false,
        order: 10,
        ssh_user: empty(),
        ssh_passwd: empty(),
        ipmi_ip: empty(),
        ipmi_user: empty(),
        ipmi_passwd: empty(),
        icon_url: empty(),
        dashboard: empty(),
        details_url: empty(),
        notes: empty(),
        description: empty(),
        inv_id: empty(),
        phys_location: empty(),
        vendor: empty(),
        model: empty(),
        os: empty(),
        cpus_count: None,
        ram_gb: None,
        network_gbs: None,
        storage_tb: None,
        cpu_info: empty(),
        ram_info: empty(),
        network_info: empty(),
        storage_info: empty(),
        cpu_score_up: None,
        ram_score_up: None,
        disk_score_up: None,
        network_score_up: None,
        storage_flush_per_sec_up: None,
        locked_by_id: None,
        ip: empty(),
        numa_nodes: None,
        cpu_score_smp: None,
        disk_score_smp: None,
        network_score_smp: None,
        ram_score_smp: None,
        storage_flush_per_sec_smp: None,
        purpose: None,
        hw_uuid: None,
        tenant_id: uuid::Uuid::nil(),
    }
}

const TABLE: [(&str, Column); 14] = [
    ("order", Column::Order),
    ("id", Column::Id),
    ("name", Column::Name),
    ("os", Column::Os),
    ("hostname", Column::Hostname),
    ("purpose", Column::Purpose),
    ("vendor", Column::Vendor),
    ("model", Column::Model),
    ("cpus_count", Column::CpusCount),
    ("ram_gb", Column::RamGb),
    ("storage_tb", Column::StorageTb),
    ("network_gbs", Column::NetworkGbs),
    ("notes", Column::Notes),
    ("locked_by", Column::LockedById),
];

/// `filter[0][column]=name&filter[0][value]=s1`
fn filters(req: &Req, mut cond: Condition) -> Res<Condition> {
    let mut n = 0;
    while let Some(name) = req.has(&format!("filter[{n}][column]")) {
        // Not any field: a filter by a hidden one, e.g. a password, tells its value
        let Some((_, col)) = TABLE.iter().find(|(known, _)| *known == name) else { return suspicious(format!("unknown filter: '{name}'")) };
        let wrong = || crate::error::Error::Value(format!("a wrong value of the filter '{name}'"));
        cond = cond.add(match req.has(&format!("filter[{n}][value]")) {
            None => col.is_null(),
            Some(value) => match name {
                "order" | "id" | "cpus_count" | "locked_by" => col.eq(int4(py::parse_int(value).ok_or_else(wrong)?)),
                "ram_gb" | "storage_tb" | "network_gbs" => col.eq(py::parse_float(value).ok_or_else(wrong)?),
                _ => col.eq(py::storable(value)),
            },
        });
        n += 1;
    }
    Ok(cond)
}

pub async fn table<R: DBRunner>(q: Q<'_, R>, project: i64, req: &Req) -> Res<Page<Model>> {
    let mut cond = of_project(q, project).add(Column::Hidden.eq(false));
    let search = req.text("search[value]");
    if !search.is_empty() {
        let mut any = Condition::any();
        for col in [Column::Name, Column::Os, Column::Hostname, Column::Purpose, Column::Model] {
            any = any.add(contains(col, &search));
        }
        cond = cond.add(any);
    }
    cond = filters(req, cond)?;
    let columns: Vec<_> =
        std::iter::once(None).chain(TABLE.iter().filter(|(name, _)| *name != "notes").map(|(_, col)| Some(Sort::Col(*col)))).collect();
    table::page::<Entity, _>(q, req, cond, &columns, false).await
}

pub fn simple_json(h: &Model) -> J {
    obj! {
        "order" => h.order, "id" => h.id, "name" => &h.name, "os" => &h.os, "hostname" => &h.hostname, "purpose" => h.purpose.clone(),
        "vendor" => &h.vendor, "model" => &h.model, "cpus_count" => h.cpus_count, "ram_gb" => h.ram_gb, "storage_tb" => h.storage_tb,
        "network_gbs" => h.network_gbs, "notes" => &h.notes, "locked_by" => h.locked_by_id,
    }
}

pub fn nested_json(h: &Model) -> J {
    obj! {
        "order" => h.order, "id" => h.id, "name" => &h.name, "os" => &h.os, "hostname" => &h.hostname, "purpose" => h.purpose.clone(),
        "ip" => &h.ip, "vendor" => &h.vendor, "model" => &h.model, "cpus_count" => h.cpus_count, "ram_gb" => h.ram_gb,
        "storage_tb" => h.storage_tb, "network_gbs" => h.network_gbs, "notes" => &h.notes, "locked_by" => h.locked_by_id,
        "cpu_info" => &h.cpu_info, "ram_info" => &h.ram_info, "storage_info" => &h.storage_info, "network_info" => &h.network_info,
        "dashboard" => &h.dashboard, "inv_id" => &h.inv_id, "phys_location" => &h.phys_location, "numa_nodes" => h.numa_nodes,
        "cpu_score_up" => h.cpu_score_up, "ram_score_up" => h.ram_score_up, "disk_score_up" => h.disk_score_up,
        "network_score_up" => h.network_score_up, "storage_flush_per_sec_up" => h.storage_flush_per_sec_up,
        "cpu_score_smp" => h.cpu_score_smp, "ram_score_smp" => h.ram_score_smp, "disk_score_smp" => h.disk_score_smp,
        "network_score_smp" => h.network_score_smp, "storage_flush_per_sec_smp" => h.storage_flush_per_sec_smp,
    }
}

/// The hosts on the pages, in their order
pub async fn visible<R: DBRunner>(q: Q<'_, R>, project: i64) -> Res<Vec<Model>> {
    let cond = of_project(q, project).add(Expr::col(Column::Hidden).eq(false));
    q.all::<Entity>(cond, &[(Column::Order, Order::Asc), (Column::Id, Order::Asc)]).await
}
