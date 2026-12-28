//! How the pages draw the charts. A test suite gives a style to its tests. The settings of the pages are stronger than it: those
//! of the user, then of the job, then of everybody. Without all of them, the page has its own defaults
use std::sync::LazyLock;

use regex::Regex;
use sea_orm::{ColumnTrait, Condition, Order};
use toolkit_db::secure::DBRunner;

use crate::db::{Q, Set, all_of};
use crate::entity::chart_settings::{ActiveModel, Column, Entity};
use crate::error::{Res, suspicious};
use crate::obj;
use crate::py::{self, Dict, J};
use crate::web::User;

const LINES: [&str; 3] = ["solid", "dashed", "dotted"];
/// The page puts it into a style, so nothing else is allowed
static COLOR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^#[0-9a-fA-F]{6}\z").expect("regex"));

fn percent(v: &J) -> bool {
    matches!(v, J::Int(0..=100))
}

fn one_of(v: &J, words: &[&str]) -> bool {
    v.as_str().is_some_and(|v| words.contains(&v))
}

/// A field, its check, and what it must be
type Field = (&'static str, fn(&J) -> bool, &'static str);

const LINE: &str = "'solid', 'dashed' or 'dotted'";
const COLOR_IS: &str = "a color like '#1767ab'";
const PERCENT: &str = "a whole number from 0 to 100";
const STYLE: [Field; 6] = [
    ("line", |v| one_of(v, &LINES), LINE),
    ("shading", |v| matches!(v, J::Bool(_)), "true or false"),
    ("shading_color", |v| v.as_str().is_some_and(|v| COLOR.is_match(v)), COLOR_IS),
    ("shading_transparency", percent, PERCENT),
    ("background", |v| v.as_str().is_some_and(|v| COLOR.is_match(v)), COLOR_IS),
    ("background_transparency", percent, PERCENT),
];

/// `style` of a test. None if the page decides everything. An unknown field is not an error: a newer client can have it, and
/// its results are more important
pub fn style(tag: &str, value: Option<&J>) -> Res<Option<J>> {
    let data = match value {
        None | Some(J::Null) => return Ok(None),
        Some(J::Dict(data)) => data,
        Some(_) => return suspicious(format!("{tag}: 'style' must be an object like {{'line': 'dashed', 'shading': false}}")),
    };
    let mut ret = Dict::default();
    for (name, is_right, what) in STYLE {
        match data.get(name) {
            None | Some(J::Null) => {}
            Some(v) if is_right(v) => ret.set(name, v.clone()),
            Some(_) => return suspicious(format!("{tag}: '{name}' of 'style' must be {what}")),
        }
    }
    Ok((!ret.0.is_empty()).then_some(J::Dict(ret)))
}

const IS_LINE: fn(&J) -> bool = |v| one_of(v, &["auto", "solid", "dashed", "dotted"]);
const IS_SHADING: fn(&J) -> bool = |v| one_of(v, &["auto", "show", "hide"]);
const IS_TRANSPARENCY: fn(&J) -> bool = |v| one_of(v, &["auto"]) || percent(v);
const IS_BOOL: fn(&J) -> bool = |v| matches!(v, J::Bool(_));
const AUTO_LINE: &str = "'auto', 'solid', 'dashed' or 'dotted'";
const AUTO_SHADING: &str = "'auto', 'show' or 'hide'";
const AUTO_PERCENT: &str = "'auto' or a whole number from 0 to 100";
/// 'auto' is a choice too: the style of the suite, whatever a weaker setting says
const SETTINGS: [Field; 14] = [
    ("workers", IS_BOOL, "true or false"),
    ("expected", IS_BOOL, "true or false"),
    ("columns", |v| matches!(v, J::Int(1..=6)), "a whole number from 1 to 6"),
    ("height", |v| matches!(v, J::Int(40..=600)), "a whole number of pixels from 40 to 600"),
    // The lines and the buttons of a card
    ("show_change", IS_BOOL, "true or false"),
    ("show_range", IS_BOOL, "true or false"),
    ("show_expected", IS_BOOL, "true or false"),
    ("show_buttons", IS_BOOL, "true or false"),
    ("higher_shading", IS_SHADING, AUTO_SHADING),
    ("lower_shading", IS_SHADING, AUTO_SHADING),
    ("higher_line", IS_LINE, AUTO_LINE),
    ("lower_line", IS_LINE, AUTO_LINE),
    ("higher_transparency", IS_TRANSPARENCY, AUTO_PERCENT),
    ("lower_transparency", IS_TRANSPARENCY, AUTO_PERCENT),
];

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Scope {
    User,
    Job,
    All,
}

impl Scope {
    fn name(self) -> &'static str {
        match self {
            Scope::User => "user",
            Scope::Job => "job",
            Scope::All => "all",
        }
    }
}

pub struct Change {
    pub scope: Scope,
    pub job: Option<i64>,
    /// None removes a setting
    settings: Vec<(&'static str, Option<J>)>,
}

impl Change {
    /// `{"scope": "job", "job": 1, "settings": {"higher_line": "dashed", "columns": null}}`
    pub fn parse(data: &Dict) -> Res<Self> {
        let scope = match data.get("scope").and_then(J::as_str) {
            Some("user") => Scope::User,
            Some("job") => Scope::Job,
            Some("all") => Scope::All,
            _ => return suspicious("'scope' must be 'user', 'job' or 'all'"),
        };
        let job = match data.get("job") {
            None | Some(J::Null) => None,
            Some(id) => match id.as_int().and_then(|id| i64::try_from(id).ok()) {
                Some(id) => Some(id),
                None => return suspicious("'job' must be the id of a job"),
            },
        };
        if scope == Scope::Job && job.is_none() {
            return suspicious("'job' must be the id of a job");
        }
        let Some(J::Dict(given)) = data.get("settings") else { return suspicious("'settings' must be an object") };
        let mut settings = vec![];
        for (name, value) in &given.0 {
            let Some((name, is_right, what)) = SETTINGS.iter().find(|f| f.0 == name) else {
                return suspicious(format!("'settings' can't have '{}'", py::cut(name, 100)));
            };
            settings.push(match value {
                J::Null => (*name, None),
                v if is_right(v) => (*name, Some(v.clone())),
                _ => return suspicious(format!("'{name}' must be {what}")),
            });
        }
        Ok(Self { scope, job, settings })
    }
}

/// Another service has no id, but its name does not change
fn key_of(user: &User) -> String {
    user.id.map_or_else(|| py::cut(&user.name, 150).to_owned(), |id| id.to_string())
}

fn is(scope: Scope, key: &str) -> Condition {
    all_of().add(Column::Scope.eq(scope.name())).add(Column::Key.eq(key))
}

/// Changes only the given settings
pub async fn save<R: DBRunner>(q: Q<'_, R>, user: &User, change: Change) -> Res<()> {
    let key = match change.scope {
        Scope::User => key_of(user),
        Scope::Job => change.job.unwrap_or_default().to_string(),
        Scope::All => String::new(),
    };
    let new = ActiveModel {
        scope: Set(change.scope.name().into()),
        key: Set(key.clone()),
        settings: Set(serde_json::json!({})),
        author: Set(String::new()),
        updated: Set(py::now()),
        ..Default::default()
    };
    // Two users can save at the same time: the unique index lets only one row in
    q.insert_or_ignore::<Entity>(new, &[Column::Scope, Column::Key, Column::TenantId]).await?;
    let mut settings = one(q, change.scope, &key).await?;
    settings.0.retain(|(name, _)| !change.settings.iter().any(|(n, _)| n == name));
    settings.0.extend(change.settings.into_iter().filter_map(|(name, value)| Some((name.to_owned(), value?))));
    if settings.0.is_empty() {
        q.delete::<Entity>(is(change.scope, &key)).await?;
        return Ok(());
    }
    let am = ActiveModel {
        settings: Set((&J::Dict(settings)).into()),
        author: Set(py::cut(&user.name, 150).to_owned()),
        updated: Set(py::now()),
        ..Default::default()
    };
    q.update::<Entity>(am, is(change.scope, &key)).await?;
    Ok(())
}

async fn one<R: DBRunner>(q: Q<'_, R>, scope: Scope, key: &str) -> Res<Dict> {
    let row = q.first::<Entity>(is(scope, key), Column::Id, Order::Asc).await?;
    Ok(row.map(|r| J::from(&r.settings)).and_then(|j| j.as_dict().cloned()).unwrap_or_default())
}

/// What everybody has chosen, for the page to join. The user can be None
pub async fn settings<R: DBRunner>(q: Q<'_, R>, user: Option<&User>, job: Option<i64>) -> Res<J> {
    let own = match user {
        Some(user) => one(q, Scope::User, &key_of(user)).await?,
        None => Dict::default(),
    };
    let of_job = match job {
        Some(id) => one(q, Scope::Job, &id.to_string()).await?,
        None => Dict::default(),
    };
    Ok(obj! {"user" => J::Dict(own), "job" => J::Dict(of_job), "all" => J::Dict(one(q, Scope::All, "").await?)})
}
