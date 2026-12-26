//! The environment of a job: the hosts, the virtual machines, the containers
use std::collections::HashMap;

use sea_orm::{ColumnTrait, Order};
use toolkit_db::secure::DBRunner;

use crate::app::App;
use crate::db::{Q, Set, all_of};
use crate::dbtypes::Uuid;
use crate::drf::Validator;
use crate::entity::env_node::{ActiveModel, Column, Entity, Model};
use crate::entity::{env_node_type, host, hw_chassis};
use crate::error::{Error, Res, suspicious};
use crate::py::{self, Dict, J};
use crate::{artifact, hosts, obj};

/// The names of the installed software of one node
const MAX_SOFTWARE: usize = 32;
const MAX_DEPTH: usize = 100;

/// Makes a list of the tree, the parents go first. It takes the nodes apart: a copy of every level would need a lot of memory
fn scan(mut own: Dict, parent: Option<Uuid>, depth: usize, out: &mut Vec<(Dict, Option<Uuid>)>) -> Res<()> {
    let children = own.remove("children");
    if !own.has("uuid") {
        return suspicious(format!("'uuid' is not set in: {}", J::Dict(own).repr()));
    }
    let uuid = own.get("uuid").and_then(J::as_str).and_then(Uuid::try_parse);
    out.push((own, parent));
    let children = match children {
        None => return Ok(()),
        Some(J::List(l)) if depth < MAX_DEPTH => l,
        Some(_) => return Err(Error::Value("'children' of a node must be a list".into())),
    };
    for child in children {
        let J::Dict(child) = child else { return Err(Error::Value("a child of a node must be an object".into())) };
        scan(child, uuid, depth + 1, out)?;
    }
    Ok(())
}

async fn node_type<R: DBRunner>(q: Q<'_, R>, name: &J) -> Res<Option<i32>> {
    use env_node_type::{Column, Entity};
    if name.is_null() {
        return Ok(None);
    }
    let name = name.to_text();
    if let Some(t) = q.first::<Entity>(all_of().add(Column::Name.eq(&name)), Column::Id, Order::Asc).await? {
        return Ok(Some(t.id));
    }
    let am = env_node_type::ActiveModel { name: Set(name), css: Set(None), ..Default::default() };
    Ok(Some(q.insert::<Entity>(am).await?.id))
}

fn software(v: &mut Validator, data: &Dict) -> J {
    let given = match data.get("software") {
        None => return J::Dict(Dict::default()),
        Some(J::Dict(d)) => d,
        Some(J::Null) => {
            v.error("software", "This field may not be null.", "null");
            return J::Null;
        }
        Some(_) => {
            v.error("software", "Expected a dictionary of items.", "not_a_dict");
            return J::Null;
        }
    };
    let mut ret = Dict::default();
    for (name, value) in &given.0 {
        match value {
            J::Str(_) | J::Int(_) | J::Float(_)
                if py::len(&value.to_text()) <= 128 && py::is_storable(&value.to_text()) && py::is_storable(name) =>
            {
                ret.set(name, value.to_text().trim());
            }
            _ => {
                v.error("software", "a version must be a string of at most 128 characters", "invalid");
                return J::Null;
            }
        }
    }
    if ret.0.len() > MAX_SOFTWARE || ret.0.iter().any(|(name, _)| py::len(name) > 128) {
        v.error("software", &format!("at most {MAX_SOFTWARE} names of at most 128 characters"), "invalid");
    }
    J::Dict(ret)
}

/// Replaces the nodes of the job. An upload without nodes keeps the old ones
pub async fn replace<R: DBRunner>(q: Q<'_, R>, job: i32, tree: Vec<Dict>) -> Res<()> {
    let mut nodes = vec![];
    for node in tree {
        scan(node, None, 0, &mut nodes)?;
    }
    if nodes.is_empty() {
        return Ok(());
    }
    q.delete::<Entity>(all_of().add(Column::JobId.eq(job))).await?;
    let mut ids: HashMap<Uuid, i32> = HashMap::new();
    for (data, parent) in nodes {
        let type_id = match data.get("node_type") {
            Some(name) => node_type(q, name).await?,
            None => None,
        };
        let hw_node = match data.get("hw_uuid").and_then(J::as_str).and_then(Uuid::try_parse) {
            Some(uuid) => hosts::by_hw_uuid(q, uuid).await?.map(|h| h.id),
            None => None,
        };
        let mut v = Validator::new(&data);
        let software = software(&mut v, &data);
        let name = v.required("name", 128);
        let uuid = v.uuid("uuid").unwrap_or_default();
        let am = ActiveModel {
            name: Set(name),
            uuid: Set(uuid),
            version: Set(v.optional("version", 128).unwrap_or_default()),
            node_type_id: Set(type_id),
            ip: Set(v.optional("ip", 32).unwrap_or_default()),
            hostname: Set(v.optional("hostname", 256).unwrap_or_default()),
            params: Set(v.nullable("params", 512)),
            cpus: Set(v.int("cpus")),
            cpus_topology: Set(v.nullable("cpus_topology", 128)),
            ram_mb: Set(v.int("ram_mb")),
            disk_gb: Set(v.int("disk_gb")),
            disk_iops: Set(v.int("disk_iops")),
            disk_mbps: Set(v.int("disk_mbps")),
            links: Set(v.optional("links", 512).unwrap_or_default()),
            software: Set((&software).into()),
            parent_id: Set(parent.and_then(|p| ids.get(&p)).copied()),
            hw_chassis_id: Set(None),
            hw_node_id: Set(hw_node),
            job_id: Set(job),
            ..Default::default()
        };
        if let Err(e) = v.finish() {
            return suspicious(format!("{e}, original json: {}", J::Dict(data).repr()));
        }
        ids.insert(uuid, q.insert::<Entity>(am).await?.id);
    }
    Ok(())
}

/// The nodes by the ids of the jobs. `roots` means without the nodes inside of other ones
pub async fn of_jobs<R: DBRunner>(q: Q<'_, R>, jobs: &[i32], roots: bool) -> Res<HashMap<i32, Vec<Model>>> {
    let mut ret: HashMap<i32, Vec<Model>> = HashMap::new();
    for part in jobs.chunks(1000) {
        let mut cond = all_of().add(Column::JobId.is_in(part.iter().copied()));
        if roots {
            cond = cond.add(Column::ParentId.is_null());
        }
        for node in q.all::<Entity>(cond, &[(Column::Id, Order::Asc)]).await? {
            ret.entry(node.job_id).or_default().push(node);
        }
    }
    Ok(ret)
}

pub fn simple_json(app: &App, n: &Model) -> J {
    obj! {"name" => &n.name, "display_name" => app.display_name(&n.name), "id" => n.id}
}

pub fn flat_json(n: &Model) -> J {
    obj! {
        "id" => n.id, "name" => &n.name, "uuid" => n.uuid, "version" => &n.version, "ip" => &n.ip, "hostname" => &n.hostname,
        "params" => n.params.clone(), "cpus" => n.cpus, "cpus_topology" => n.cpus_topology.clone(), "ram_mb" => n.ram_mb,
        "disk_gb" => n.disk_gb, "disk_iops" => n.disk_iops, "disk_mbps" => n.disk_mbps, "links" => &n.links,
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
            "disk_mbps" => n.disk_mbps, "links" => &n.links, "software" => J::from(&n.software),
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
