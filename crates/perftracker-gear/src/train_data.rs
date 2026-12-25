//! What people have told about the shape of the charts of a comparison
use sea_orm::{ColumnTrait, Order};
use toolkit_db::secure::DBRunner;

use crate::comparison::type_id;
use crate::db::{Q, Set, all_of};
use crate::entity::train_data::{ActiveModel, Column, Entity};
use crate::error::{Error, Res, suspicious};
use crate::obj;
use crate::py::{self, Dict, J, number};

const FUNCTIONS: [&str; 6] = ["Not specified", "Constant", "Linear", "Logarithm", "Square or exp", "Hyperbola"];
const OUTLIERS: [&str; 3] = ["0", "1", "Many"];
const BOOL: [&str; 2] = ["False", "True"];

pub async fn json<R: DBRunner>(q: Q<'_, R>, job: i32) -> Res<J> {
    let mut ret = Dict::default();
    for r in q.all::<Entity>(all_of().add(Column::JobId.eq(job)), &[(Column::Id, Order::Asc)]).await? {
        let row = obj! {
            "function_type" => r.function_type, "outliers" => r.outliers, "deviation" => r.deviation, "anomaly" => r.anomaly,
            "chart_is_ok" => r.chart_is_ok,
        };
        ret.set(&r.section_id.to_string(), row);
    }
    Ok(J::Dict(ret))
}

fn coordinate(point: &J, n: usize) -> Option<f64> {
    match point.as_list()?.get(n)? {
        J::Str(s) => py::parse_float(s),
        v @ (J::Int(_) | J::Float(_) | J::Bool(_)) => Some(number(v)),
        _ => None,
    }
}

/// `[x, y]` of a point, or of a failed one: {"value": [x, y]}
pub fn point(p: &J) -> Option<(f64, f64, bool)> {
    let failed = p.as_dict().is_some();
    let value = if failed { p.get("value") } else { p };
    Some((coordinate(value, 0)?, coordinate(value, 1)?, failed))
}

pub struct Wrong(pub &'static str);

/// Checks the data of a section. An inner error is an answer without details
pub fn parse(data: &Dict, job: i32, section: i64) -> Res<Result<ActiveModel, Wrong>> {
    let Some(serie) = data.get("serie").filter(|s| s.is_true()) else {
        return suspicious("Chart serie is not specified: it must be \"data\": <list>");
    };
    let Some(serie) = serie.as_list() else { return suspicious("Chart serie must be a list: \"serie\": <list>") };
    for field in ["less_better", "chart_is_ok"] {
        if !data.has(field) {
            return suspicious(format!("{field} field is not specified: it must be \"{field}\": <int>"));
        }
    }
    let (mut all, mut fails) = (vec![], vec![]);
    for p in serie {
        let Some((x, y, failed)) = point(p) else {
            if p.as_dict().is_some() {
                return Ok(Err(Wrong("Wrong data of the section")));
            }
            return suspicious("Serie must be float lists: \"point\": <[float, float]>; exception: ValueError");
        };
        // The failed points are written as they are, the others as float numbers
        let text = if failed {
            let value = p.get("value").as_list().unwrap_or_default();
            format!("{};{}", value[0].to_text(), value[1].to_text())
        } else {
            format!("{};{}", py::float_repr(x), py::float_repr(y))
        };
        if failed {
            fails.push(text.clone());
        }
        all.push(text);
    }
    let less_better = match data.get("less_better") {
        Some(J::List(l)) => l.iter().map(J::to_text).collect::<Vec<_>>().join("|"),
        Some(v) if !v.is_null() => v.to_text(),
        _ => return Ok(Err(Wrong("Wrong data of the section"))),
    };
    let get = |key: &str, types: &[&str]| type_id(types, data, key);
    let am = ActiveModel {
        data: Set(all.join("|")),
        section_id: Set(crate::test::int32(section)?),
        job_id: Set(job),
        fails: Set(Some(fails.join("|")).filter(|f| !f.is_empty())),
        less_better: Set(less_better),
        function_type: Set(get("function_type", &FUNCTIONS)?),
        outliers: Set(get("outliers", &OUTLIERS)?),
        deviation: Set(get("deviation", &BOOL)?),
        anomaly: Set(get("anomaly", &BOOL)?),
        chart_is_ok: Set(get("chart_is_ok", &BOOL)?.ok_or_else(|| Error::Suspicious("chart_is_ok field is not specified".into()))?),
        ..Default::default()
    };
    Ok(Ok(am))
}

pub async fn save<R: DBRunner>(q: Q<'_, R>, am: ActiveModel) -> Res<()> {
    let (job, section) = (am.job_id.clone().unwrap(), am.section_id.clone().unwrap());
    q.delete::<Entity>(all_of().add(Column::JobId.eq(job)).add(Column::SectionId.eq(section))).await?;
    q.insert::<Entity>(am).await?;
    Ok(())
}
