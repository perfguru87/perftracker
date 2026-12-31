//! Rows of any table: the admin site and the fixtures work with all models in the same way. The queries go through the
//! secure ORM, so they are limited to the scope of the user
use std::collections::BTreeMap;

use base64::Engine;
use chrono::Duration;
use sea_orm::sea_query::{Alias, Expr, ExprTrait, SimpleExpr, ValueType};
use sea_orm::{ActiveModelTrait, Condition, IdenStatic, Iterable, ModelTrait, Order, QuerySelect, Value};
use serde_json::Value as Json;
use toolkit_db::secure::DBRunner;

use crate::db::{Q, Table, pk};
use crate::dbtypes::{Time, Uuid};
use crate::entity;
use crate::error::{Error, Res};
use crate::py;
use crate::schema::{self, Field};

/// The values by the names of the columns
pub type Row = BTreeMap<String, Value>;

macro_rules! tables {
    ($($table:literal $module:ident),* $(,)?) => {
        /// All tables of the models and of their relations
        pub const TABLES: &[&str] = &[$($table),*];

        macro_rules! with_table {
            ($name:expr, $e:ident => $body:expr) => {
                match $name {
                    $($table => { type $e = entity::$module::Entity; $body })*
                    name => Err(Error::Internal(anyhow::anyhow!("no entity for the table {name}"))),
                }
            };
        }
    };
}

tables! {
    "auth_user" user, "auth_group" group, "auth_permission" permission, "auth_group_permissions" group_permission,
    "auth_user_groups" user_group, "auth_user_user_permissions" user_permission, "django_content_type" content_type,
    "django_admin_log" log_entry, "django_session" session, "perftracker_artifactlinkmodel" artifact_link,
    "perftracker_artifactlogerrorsmodel" artifact_log_errors, "perftracker_artifactmetamodel" artifact,
    "perftracker_chartsettingsmodel" chart_settings, "perftracker_comparisonmodel" comparison, "perftracker_comparisonmodel__jobs" comparison_job, "perftracker_dashboardmodel" dashboard, "perftracker_envnodemodel" env_node,
    "perftracker_envnodetypemodel" env_node_type, "perftracker_hwchassismodel" hw_chassis, "perftracker_hwfarmnodelockmodel" lock,
    "perftracker_hwfarmnodelockmodel_hw_nodes" lock_host, "perftracker_hwfarmnodelocktypemodel" lock_type,
    "perftracker_hwfarmnodemodel" host, "perftracker_hwfarmnodemodel_projects" host_project, "perftracker_jobmodel" job,
    "perftracker_jobconfigmodel" job_config, "perftracker_joboutputmodel" job_output, "perftracker_notemodel" note, "perftracker_problemmodel" problem, "perftracker_problemtestmodel" problem_test,
    "perftracker_projectmodel" project, "perftracker_regressionmodel" regression, "perftracker_runlockmodel" run_lock, "perftracker_testgroupmodel" test_group,
    "perftracker_testmodel" test, "perftracker_traindatamodel" train_data, "perftracker_tenant" tenant,
}

fn row<E: Table>(model: &E::Model) -> Row
where
    E::Model: ModelTrait<Entity = E>,
{
    E::Column::iter().map(|c| (c.as_str().to_owned(), model.get(c))).collect()
}

fn active<E: Table>(values: Row) -> Res<E::ActiveModel> {
    let mut am = <E::ActiveModel as ActiveModelTrait>::default();
    for col in E::Column::iter() {
        if let Some(value) = values.get(col.as_str()) {
            am.try_set(col, value.clone()).map_err(|e| Error::Data(format!("{}: {e}", col.as_str())))?;
        }
    }
    Ok(am)
}

/// The columns of the entity, for `makemigrations --check`
pub fn columns(table: &str) -> Res<Vec<&'static str>> {
    with_table!(table, E => Ok(<E as sea_orm::EntityTrait>::Column::iter().map(|c| c.as_str()).collect()))
}

#[derive(Default)]
pub struct Page {
    /// (the column, true for the descending order)
    pub order: Vec<(String, bool)>,
    pub limit: Option<u64>,
    pub offset: u64,
}

pub async fn select<R: DBRunner>(q: Q<'_, R>, table: &str, cond: Condition, page: &Page) -> Res<Vec<Row>> {
    async fn go<E: Table, R: DBRunner>(q: Q<'_, R>, cond: Condition, page: &Page) -> Res<Vec<Row>> {
        let mut query = q.find::<E>(cond);
        for (name, desc) in &page.order {
            if let Some(col) = E::Column::iter().find(|c| c.as_str() == name) {
                query = query.order_by(col, if *desc { Order::Desc } else { Order::Asc });
            }
        }
        if page.offset > 0 {
            query = query.offset(page.offset);
        }
        if let Some(limit) = page.limit {
            query = query.limit(limit);
        }
        Ok(query.all(q.run).await?.iter().map(row::<E>).collect())
    }
    with_table!(table, E => go::<E, R>(q, cond, page).await)
}

pub async fn count<R: DBRunner>(q: Q<'_, R>, table: &str, cond: Condition) -> Res<u64> {
    with_table!(table, E => q.count::<E>(cond).await)
}

/// Returns the new row
pub async fn insert<R: DBRunner>(q: Q<'_, R>, table: &str, values: Row) -> Res<Row> {
    with_table!(table, E => Ok(row::<E>(&q.insert::<E>(active::<E>(values)?).await?)))
}

pub async fn update<R: DBRunner>(q: Q<'_, R>, table: &str, values: Row, cond: Condition) -> Res<u64> {
    with_table!(table, E => q.update::<E>(active::<E>(values)?, cond).await)
}

pub async fn delete<R: DBRunner>(q: Q<'_, R>, table: &str, cond: Condition) -> Res<u64> {
    with_table!(table, E => q.delete::<E>(cond).await)
}

/// The keys of the rows, for the tables with numbers as keys
pub async fn ids<R: DBRunner>(q: Q<'_, R>, table: &str, cond: Condition) -> Res<Vec<i32>> {
    with_table!(table, E => {
        let rows: Vec<(i32,)> = q.columns::<E, _>(cond, |s| s.column(pk::<E>())).await?;
        Ok(rows.into_iter().map(|r| r.0).collect())
    })
}

pub fn eq(column: &str, value: impl Into<Value>) -> SimpleExpr {
    Expr::col(Alias::new(column)).eq(Expr::val(value.into()))
}

pub fn is_in(column: &str, ids: impl IntoIterator<Item = i32>) -> SimpleExpr {
    Expr::col(Alias::new(column)).is_in(ids)
}

pub fn int(row: &Row, column: &str) -> Option<i32> {
    match row.get(column)? {
        Value::Int(v) => *v,
        _ => None,
    }
}

/// `<T as ValueType>::try_from`, None for NULL
pub fn get<T: ValueType>(value: &Value) -> Option<T> {
    T::try_from(value.clone()).ok()
}

pub fn null(field: &Field) -> Value {
    use sea_orm::sea_query::Nullable;
    match field.kind.as_str() {
        "AutoField" | "IntegerField" | "ForeignKey" | "OneToOneField" => Value::Int(None),
        "BigIntegerField" => Value::BigInt(None),
        "PositiveSmallIntegerField" => Value::SmallInt(None),
        "BooleanField" => Value::Bool(None),
        "FloatField" => Value::Double(None),
        "DateTimeField" => Time::null(),
        "UUIDField" => Uuid::null(),
        "JSONField" => Value::Json(None),
        "BinaryField" => Value::Bytes(None),
        _ => Value::String(None),
    }
}

pub fn duration(value: &Value) -> Option<Duration> {
    Some(py::parse_interval(&get::<String>(value)?))
}

/// The form of a fixture of Django, without the loss of microseconds
pub fn to_json(field: &Field, value: &Value) -> Json {
    match field.kind.as_str() {
        "AutoField" | "IntegerField" | "ForeignKey" | "OneToOneField" => get::<i32>(value).into(),
        "BigIntegerField" => get::<i64>(value).into(),
        "PositiveSmallIntegerField" => get::<i16>(value).into(),
        "BooleanField" => get::<bool>(value).into(),
        "FloatField" => get::<f64>(value).map_or(Json::Null, |f| {
            // JSON has no such numbers, but Python writes and reads them. A text is a valid JSON
            if f.is_finite() { f.into() } else { py::float_repr(f).into() }
        }),
        "DateTimeField" => get::<Time>(value).map(|t| py::time_iso(&t, 'T').replace("+00:00", "Z")).into(),
        "DurationField" => duration(value).map(|d| py::duration_string(&d)).into(),
        "UUIDField" => get::<Uuid>(value).map(|u| u.to_string()).into(),
        "JSONField" => get::<Json>(value).unwrap_or(Json::Null),
        "BinaryField" => get::<Vec<u8>>(value).map(|b| base64::engine::general_purpose::STANDARD.encode(b)).into(),
        _ => get::<String>(value).into(),
    }
}

/// A time without a zone is in the time zone of the server
fn time(text: &str) -> Option<Time> {
    use chrono::TimeZone;
    match py::parse_datetime(text).ok()?? {
        py::Parsed::Aware(t) => Some(t.into()),
        py::Parsed::Naive(t) => py::time_zone().from_local_datetime(&t).earliest().map(|t| t.to_utc().into()),
    }
}

/// `[days ][[hours:]minutes:]seconds[.fraction]`, like `parse_duration` of Django
fn parse_duration(text: &str) -> Option<Duration> {
    let (days, rest) = match text.trim().replace(" days,", "").replace(" day,", "").split_once(' ') {
        Some((days, rest)) => (days.parse::<i64>().ok()?, rest.trim().to_owned()),
        None => (0, text.trim().to_owned()),
    };
    let (sign, rest) = rest.strip_prefix('-').map_or((1.0, rest.as_str()), |r| (-1.0, r));
    let parts: Vec<f64> = rest.split(':').map(|p| p.parse::<f64>().ok().filter(|n| *n >= 0.0 && n.is_finite())).collect::<Option<_>>()?;
    let secs = match parts[..] {
        [s] => s,
        [m, s] => m * 60.0 + s,
        [h, m, s] => h * 3600.0 + m * 60.0 + s,
        _ => return None,
    };
    Duration::try_days(days)?.checked_add(&Duration::microseconds((sign * secs * 1e6).round() as i64))
}

/// Reads what a person has typed, or a text of a fixture. An error is for this person
pub fn parse(field: &Field, text: &str) -> Result<Value, String> {
    let text = if matches!(field.kind.as_str(), "TextField" | "CharField") { text } else { text.trim() };
    if !py::is_storable(text) {
        return Err("Null characters are not allowed.".into());
    }
    let is_text = matches!(field.kind.as_str(), "CharField" | "TextField");
    if text.is_empty() && (!is_text || field.null) {
        return Ok(null(field));
    }
    Ok(match field.kind.as_str() {
        "AutoField" | "IntegerField" => text.parse::<i32>().map_err(|_| "Enter a whole number.")?.into(),
        "BigIntegerField" => text.parse::<i64>().map_err(|_| "Enter a whole number.")?.into(),
        "ForeignKey" | "OneToOneField" => {
            text.parse::<i32>().map_err(|_| "Select a valid choice. That choice is not one of the available choices.")?.into()
        }
        "PositiveSmallIntegerField" => text.parse::<i16>().ok().filter(|n| *n >= 0).ok_or("Enter a whole number.")?.into(),
        "BooleanField" => matches!(text.to_lowercase().as_str(), "true" | "on" | "1").into(),
        "FloatField" => py::parse_float(text).filter(|f| f.is_finite()).ok_or("Enter a number.")?.into(),
        "DateTimeField" => time(text).ok_or("Enter a valid date/time.")?.into(),
        "DurationField" => py::interval(&parse_duration(text).ok_or("Enter a valid duration.")?).into(),
        "UUIDField" => Uuid::try_parse(text).ok_or("Enter a valid UUID.")?.into(),
        "JSONField" => serde_json::from_str::<Json>(text).map_err(|_| "Enter a valid JSON.")?.into(),
        "BinaryField" => base64::engine::general_purpose::STANDARD.decode(text).map_err(|_| "Enter a valid base64.")?.into(),
        _ => {
            if let Some(max) = field.max_length.filter(|max| py::len(text) > *max) {
                return Err(format!("Ensure this value has at most {max} characters (it has {}).", py::len(text)));
            }
            text.into()
        }
    })
}

pub fn from_json(field: &Field, value: &Json) -> Result<Value, String> {
    match value {
        _ if field.kind == "JSONField" => Ok(value.clone().into()),
        Json::Null => Ok(null(field)),
        Json::String(s) if field.kind == "FloatField" => Ok(py::parse_float(s).ok_or("Enter a number.")?.into()),
        Json::String(s) if s.is_empty() && field.kind == "TextField" => Ok(s.as_str().into()),
        Json::String(s) if s.is_empty() && field.kind == "CharField" => Ok(s.as_str().into()),
        Json::String(s) => parse(field, s),
        Json::Bool(_) | Json::Number(_) => parse(field, &value.to_string()),
        _ => Err("The value has a wrong type.".into()),
    }
}

/// The value of a new row. None if the field has no default
pub fn default(field: &Field) -> Option<Value> {
    if field.auto.is_some() {
        return Some(Time::now().into());
    }
    match field.default.as_ref()? {
        Json::String(s) if s.starts_with('@') => Some(match s.as_str() {
            "@now" => Time::now().into(),
            "@uuid1" => Uuid::from(uuid::Uuid::now_v1(&rand::random())).into(),
            "@dict" => serde_json::json!({}).into(),
            "@list" => serde_json::json!([]).into(),
            _ => return None,
        }),
        value => from_json(field, value).ok(),
    }
}

/// How `__str__()` of the models looks. `related` has the names of the objects that the row refers to, by the columns
pub fn title(model: &schema::Model, row: &Row, related: &dyn Fn(&str) -> String) -> String {
    let text = |name: &str| row.get(name).and_then(get::<String>).unwrap_or_default();
    let id = int(row, "id").unwrap_or(0);
    match model.model.as_str() {
        "dashboardmodel" => format!("{} ({})", text("title"), text("uid")),
        "projectmodel" => {
            let hidden = row.get("nav_visible").and_then(get::<bool>) == Some(false);
            format!("{}{}", text("name"), if hidden { " (hidden)" } else { "" })
        }
        "jobmodel" => {
            let (name, ver) = (text("product_name"), text("product_ver"));
            let product = if name.is_empty() && ver.is_empty() { String::new() } else { format!(" [{name} {ver}]") };
            format!("#{id}, {}{product}", text("title"))
        }
        "regressionmodel" | "comparisonmodel" | "hwfarmnodelockmodel" | "problemmodel" => format!("#{id}, {}", text("title")),
        "hwfarmnodemodel" => format!("#{id}, {}", text("name")),
        "testgroupmodel" | "testmodel" => text("tag"),
        "envnodemodel" => {
            let params = text("params");
            let params = if params.is_empty() { params } else { format!(" ({params})") };
            format!("{} {} {}{params}", related("node_type_id"), text("name"), text("version"))
        }
        "envnodetypemodel" | "hwfarmnodelocktypemodel" | "group" => text("name"),
        "problemtestmodel" => format!("#{} {}", int(row, "job_id").unwrap_or(0), text("tag")),
        "user" => text("username"),
        "permission" => format!("{} | {}", related("content_type_id"), text("name")),
        "contenttype" => match schema::model(&format!("{}.{}", text("app_label"), text("model"))) {
            Some(m) => format!("{} | {}", m.app_verbose, m.verbose),
            None => text("model"),
        },
        _ => format!("{} object ({id})", model.object),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `dbtypes::set_sqlite()` is not called in the unit tests, so the values have the forms of `PostgreSQL`
    #[test]
    fn every_model_has_an_entity_with_its_columns() {
        for m in schema::models() {
            let columns = columns(&m.table).unwrap();
            for f in &m.fields {
                assert!(columns.contains(&f.column.as_str()), "{}.{}", m.table, f.column);
                // The types of the values must be the types of the entity
                let row = Row::from([(f.column.clone(), if f.null { null(f) } else { sample(f) })]);
                with_table!(m.table.as_str(), E => active::<E>(row).map(|_| ())).unwrap();
            }
            for many in &m.many {
                assert!(super::columns(&many.table).unwrap().contains(&many.from_column.as_str()));
            }
        }
    }

    fn sample(field: &Field) -> Value {
        parse(
            field,
            match field.kind.as_str() {
                "DateTimeField" => "2026-12-25 10:00:00",
                "DurationField" => "1 02:03:04.5",
                "UUIDField" => "5cc0b364-c095-11ee-8dd4-0242ac120002",
                "JSONField" => "[1]",
                "BinaryField" => "AAEC",
                "CharField" | "TextField" => "a",
                _ => "1",
            },
        )
        .unwrap()
    }

    #[test]
    fn values_survive_a_fixture() {
        for m in schema::models() {
            for f in &m.fields {
                let json = to_json(f, &sample(f));
                assert_eq!(to_json(f, &from_json(f, &json).unwrap()), json, "{}.{}", m.model, f.name);
            }
        }
    }

    #[test]
    fn durations() {
        let secs = |t: &str| parse_duration(t).map(|d| d.num_seconds());
        assert_eq!(secs("90"), Some(90));
        assert_eq!(secs("1:30"), Some(90));
        assert_eq!(secs("1 day, 0:00:01"), Some(86401));
        assert_eq!(secs("2 00:00:00"), Some(172_800));
        assert_eq!((secs("x"), secs("1:2:3:4"), secs("")), (None, None, None));
    }
}
