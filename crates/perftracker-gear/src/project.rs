use std::collections::HashMap;

use sea_orm::{ColumnTrait, Order};
use toolkit_db::secure::DBRunner;

use crate::db::{Q, all_of};
use crate::entity::project::{Column, Entity, Model};
use crate::error::{Res, suspicious};
use crate::obj;
use crate::py::J;

pub async fn by_name<R: DBRunner>(q: Q<'_, R>, name: &str) -> Res<Model> {
    if let Some(p) = q.first::<Entity>(all_of().add(Column::Name.eq(name)), Column::Id, Order::Asc).await? {
        return Ok(p);
    }
    let all = q.all::<Entity>(all_of(), &[(Column::Id, Order::Asc)]).await?;
    let names: Vec<_> = all.iter().map(|p| format!("'{}'", p.name)).collect();
    suspicious(format!("Project '{name}' doesn't exist. Use: {}", names.join(", ")))
}

/// The projects for the menu
pub async fn visible<R: DBRunner>(q: Q<'_, R>) -> Res<Vec<Model>> {
    q.all::<Entity>(all_of().add(Column::NavVisible.eq(true)), &[(Column::NavPrio, Order::Asc), (Column::Id, Order::Asc)]).await
}

pub fn json(p: &Model) -> J {
    obj! {"id" => p.id, "name" => &p.name}
}

/// The names of all projects, there are not many of them
pub async fn all_json<R: DBRunner>(q: Q<'_, R>) -> Res<HashMap<i32, J>> {
    Ok(q.all::<Entity>(all_of(), &[]).await?.iter().map(|p| (p.id, json(p))).collect())
}
