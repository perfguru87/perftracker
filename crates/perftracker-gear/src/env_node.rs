//! The environment of a job: the hosts, the virtual machines, the containers
use std::collections::HashMap;

use sea_orm::{ColumnTrait, FromQueryResult, Order, QuerySelect};
use toolkit_db::secure::DBRunner;

use crate::app::App;
use crate::db::{Q, Set, all_of, is_any};
use crate::dbtypes::Uuid;
use crate::entity::env_node::{ActiveModel, Column, Entity, Model};
use crate::entity::{env_node_type, host, hw_chassis};
use crate::error::Res;
use crate::job_upload::NodeUpload;
use crate::py::J;
use crate::{artifact, hosts, obj};

async fn node_type<R: DBRunner>(q: Q<'_, R>, name: &str) -> Res<i32> {
    use env_node_type::{Column, Entity};
    if let Some(t) = q.first::<Entity>(all_of().add(Column::Name.eq(name)), Column::Id, Order::Asc).await? {
        return Ok(t.id);
    }
    let am = env_node_type::ActiveModel { name: Set(name.into()), css: Set(None), ..Default::default() };
    Ok(q.insert::<Entity>(am).await?.id)
}

/// Makes a list of the tree, the parents go first
fn flat(nodes: Vec<NodeUpload>, parent: Option<Uuid>, out: &mut Vec<(NodeUpload, Option<Uuid>)>) {
    for mut node in nodes {
        let (uuid, children) = (node.uuid, std::mem::take(&mut node.children));
        out.push((node, parent));
        flat(children, Some(uuid), out);
    }
}

/// Replaces the nodes of the job. An upload without nodes keeps the old ones
pub async fn replace<R: DBRunner>(q: Q<'_, R>, job: i32, tree: Vec<NodeUpload>) -> Res<()> {
    let mut nodes = vec![];
    flat(tree, None, &mut nodes);
    if nodes.is_empty() {
        return Ok(());
    }
    q.delete::<Entity>(all_of().add(Column::JobId.eq(job))).await?;
    let mut ids: HashMap<Uuid, i32> = HashMap::new();
    for (node, parent) in nodes {
        let type_id = match &node.node_type {
            Some(name) => Some(node_type(q, name).await?),
            None => None,
        };
        let hw_node = match node.hw_uuid {
            Some(uuid) => hosts::by_hw_uuid(q, uuid).await?.map(|h| h.id),
            None => None,
        };
        let am = ActiveModel {
            name: Set(node.name),
            uuid: Set(node.uuid),
            version: Set(node.version),
            node_type_id: Set(type_id),
            ip: Set(node.ip),
            hostname: Set(node.hostname),
            params: Set(node.params),
            cpus: Set(node.cpus),
            cpus_topology: Set(node.cpus_topology),
            ram_mb: Set(node.ram_mb),
            disk_gb: Set(node.disk_gb),
            disk_iops: Set(node.disk_iops),
            disk_read_iops: Set(node.disk_read_iops),
            disk_write_iops: Set(node.disk_write_iops),
            disk_mbps: Set(node.disk_mbps),
            links: Set(node.links),
            software: Set((&node.software).into()),
            parent_id: Set(parent.and_then(|p| ids.get(&p)).copied()),
            hw_chassis_id: Set(None),
            hw_node_id: Set(hw_node),
            job_id: Set(job),
            ..Default::default()
        };
        ids.insert(node.uuid, q.insert::<Entity>(am).await?.id);
    }
    Ok(())
}

/// The nodes by the ids of the jobs. `roots` means without the nodes inside of other ones
pub async fn of_jobs<R: DBRunner>(q: Q<'_, R>, jobs: &[i32], roots: bool) -> Res<HashMap<i32, Vec<Model>>> {
    let mut ret: HashMap<i32, Vec<Model>> = HashMap::new();
    for part in jobs.chunks(1000) {
        let mut cond = all_of().add(is_any(Column::JobId, part.iter().copied()));
        if roots {
            cond = cond.add(Column::ParentId.is_null());
        }
        for node in q.all::<Entity>(cond, &[(Column::Id, Order::Asc)]).await? {
            ret.entry(node.job_id).or_default().push(node);
        }
    }
    Ok(ret)
}

/// What the suites need from the first nodes of a job. A model has 21 columns, and the suites read the nodes of thousands of jobs
#[derive(FromQueryResult)]
pub struct Root {
    pub id: i32,
    pub job_id: i32,
    pub name: String,
    pub params: Option<String>,
    pub cpus: Option<i32>,
    pub ram_mb: Option<i32>,
    pub hw_node_id: Option<i32>,
}

pub async fn roots_of_jobs<R: DBRunner>(q: Q<'_, R>, jobs: &[i32]) -> Res<HashMap<i32, Vec<Root>>> {
    use Column as C;
    let mut ret: HashMap<i32, Vec<Root>> = HashMap::new();
    for part in jobs.chunks(1000) {
        let cond = all_of().add(is_any(C::JobId, part.iter().copied())).add(C::ParentId.is_null());
        let columns = [C::Id, C::JobId, C::Name, C::Params, C::Cpus, C::RamMb, C::HwNodeId];
        for node in q.models::<Entity, Root>(cond, |s| s.columns(columns).into_model()).await? {
            ret.entry(node.job_id).or_default().push(node);
        }
    }
    ret.values_mut().for_each(|nodes| nodes.sort_by_key(|n| n.id));
    Ok(ret)
}

pub fn simple_json(app: &App, n: &Model) -> J {
    obj! {"name" => &n.name, "display_name" => app.display_name(&n.name), "id" => n.id}
}

pub fn flat_json(n: &Model) -> J {
    obj! {
        "id" => n.id, "name" => &n.name, "uuid" => n.uuid, "version" => &n.version, "ip" => &n.ip, "hostname" => &n.hostname,
        "params" => n.params.clone(), "cpus" => n.cpus, "cpus_topology" => n.cpus_topology.clone(), "ram_mb" => n.ram_mb,
        "disk_gb" => n.disk_gb, "disk_iops" => n.disk_iops, "disk_read_iops" => n.disk_read_iops,
        "disk_write_iops" => n.disk_write_iops, "disk_mbps" => n.disk_mbps, "links" => &n.links,
        "software" => J::from(&n.software), "node_type" => n.node_type_id, "parent" => n.parent_id, "hw_chassis" => n.hw_chassis_id,
        "hw_node" => n.hw_node_id, "job" => n.job_id,
    }
}

/// The tree of the nodes in the form that an upload has: the ids mean nothing on another server
pub async fn upload_json<R: DBRunner>(q: Q<'_, R>, nodes: &[Model]) -> Res<J> {
    let types: HashMap<i32, String> = q.all::<env_node_type::Entity>(all_of(), &[]).await?.into_iter().map(|t| (t.id, t.name)).collect();
    let ids = nodes.iter().filter_map(|n| n.hw_node_id);
    let hosts = q.all::<host::Entity>(all_of().add(host::Column::Id.is_in(ids)), &[]).await?;
    let hosts: HashMap<i32, Option<Uuid>> = hosts.into_iter().map(|h| (h.id, h.hw_uuid)).collect();
    let mut children: HashMap<i32, Vec<J>> = HashMap::new();
    let mut roots = vec![];
    for n in nodes.iter().rev() {
        let mut own = children.remove(&n.id).unwrap_or_default();
        own.reverse();
        let J::Dict(mut json) = flat_json(n) else { continue };
        json.0.retain(|(key, _)| !["id", "parent", "hw_chassis", "hw_node", "job"].contains(&key.as_str()));
        json.set("node_type", n.node_type_id.and_then(|id| types.get(&id)));
        json.set("hw_uuid", n.hw_node_id.and_then(|id| hosts.get(&id).copied().flatten()));
        json.set("children", own);
        match n.parent_id {
            Some(parent) => children.entry(parent).or_default().push(J::Dict(json)),
            None => roots.push(J::Dict(json)),
        }
    }
    roots.reverse();
    Ok(J::List(roots))
}

/// The tree of the nodes with their files and registered hosts
pub async fn tree_json<R: DBRunner>(app: &App, q: Q<'_, R>, job: i32) -> Res<J> {
    let nodes = of_jobs(q, &[job], false).await?.remove(&job).unwrap_or_default();
    let ids = |get: fn(&Model) -> Option<i32>| nodes.iter().filter_map(get).collect::<Vec<i32>>();
    let types: HashMap<i32, String> = q
        .all::<env_node_type::Entity>(all_of().add(env_node_type::Column::Id.is_in(ids(|n| n.node_type_id))), &[])
        .await?
        .into_iter()
        .map(|t| (t.id, t.name))
        .collect();
    // A suite can report only the virtual machine of Docker as its node, and the page still shows the computer above it
    let hosts: HashMap<i32, host::Model> = q
        .all::<host::Entity>(all_of().add(host::Column::Id.is_in(ids(|n| n.hw_node_id))), &[])
        .await?
        .into_iter()
        .map(|h| (h.id, h))
        .collect();
    let chassis: HashMap<i32, hw_chassis::Model> = q
        .all::<hw_chassis::Entity>(all_of().add(hw_chassis::Column::Id.is_in(ids(|n| n.hw_chassis_id))), &[])
        .await?
        .into_iter()
        .map(|h| (h.id, h))
        .collect();
    // For example the configuration of its database. A suite links the files to the uuid of the node
    let files = artifact::files_of(q, &nodes.iter().map(|n| n.uuid).collect::<Vec<_>>()).await?;

    let mut children: HashMap<i32, Vec<J>> = HashMap::new();
    let mut roots = vec![];
    // A parent is always older than its children
    for n in nodes.iter().rev() {
        let mut own = children.remove(&n.id).unwrap_or_default();
        own.reverse();
        let json = obj! {
            "name" => &n.name, "display_name" => app.display_name(&n.name), "id" => n.id, "uuid" => n.uuid, "version" => &n.version,
            "node_type" => n.node_type_id.and_then(|id| types.get(&id)).map(|name| obj! {"name" => name}),
            "ip" => &n.ip, "hostname" => &n.hostname, "params" => n.params.clone(), "cpus" => n.cpus,
            "cpus_topology" => n.cpus_topology.clone(), "ram_mb" => n.ram_mb, "disk_gb" => n.disk_gb, "disk_iops" => n.disk_iops,
            "disk_read_iops" => n.disk_read_iops, "disk_write_iops" => n.disk_write_iops, "disk_mbps" => n.disk_mbps,
            "links" => &n.links, "software" => J::from(&n.software),
            "files" => files.get(&n.uuid).cloned().unwrap_or_default(), "parent" => n.parent_id, "job" => n.job_id,
            "hw_chassis" => n.hw_chassis_id.and_then(|id| chassis.get(&id)).map(|c| obj! {
                "model" => c.model.clone(), "hw_uuid" => c.hw_uuid.clone(), "serial_num" => c.serial_num.clone(),
                "numa_nodes" => c.numa_nodes, "ram_info" => c.ram_info.clone(), "cpu_info" => c.cpu_info.clone(),
            }),
            "hw_node" => n.hw_node_id,
            "host" => n.hw_node_id.and_then(|id| hosts.get(&id)).map(|h| obj! {
                "id" => h.id, "name" => &h.name, "hostname" => &h.hostname, "ip" => &h.ip, "os" => &h.os, "vendor" => &h.vendor,
                "model" => &h.model, "cpus_count" => h.cpus_count, "cpu_info" => &h.cpu_info, "ram_gb" => h.ram_gb,
                "ram_info" => &h.ram_info, "storage_tb" => h.storage_tb, "storage_info" => &h.storage_info,
            }),
            "children" => own,
        };
        match n.parent_id {
            Some(parent) => children.entry(parent).or_default().push(json),
            None => roots.push(json),
        }
    }
    roots.reverse();
    Ok(J::List(roots))
}
