//! The models: their fields, names and relations. The admin site, the fixtures, the permissions and `makemigrations` use them.
//! To change a table, change `models.json`, run `makemigrations`, and change `entity.rs`
use std::sync::LazyLock;

use serde::Deserialize;
use serde_json::Value;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Field {
    pub name: String,
    pub column: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub verbose: String,
    #[serde(default)]
    pub help: String,
    #[serde(default)]
    pub null: bool,
    #[serde(default)]
    pub blank: bool,
    #[serde(default)]
    pub primary_key: bool,
    #[serde(default)]
    pub unique: bool,
    /// A relation always has an index
    #[serde(default)]
    pub index: bool,
    #[serde(default)]
    pub readonly: bool,
    pub max_length: Option<usize>,
    #[serde(default)]
    pub choices: Vec<(Value, String)>,
    /// `@now`, `@uuid1`, `@list` and `@dict` are made for each object
    #[serde(default, deserialize_with = "some")]
    pub default: Option<Value>,
    /// `now`: the time of the last change, `add`: the time of the creation
    pub auto: Option<String>,
    /// `app.model`
    pub to: Option<String>,
    pub on_delete: Option<String>,
}

/// `null` is a default too
fn some<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(d).map(Some)
}

/// A relation "many to many", it has a table of its own
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Many {
    pub name: String,
    pub verbose: String,
    pub help: String,
    pub to: String,
    pub blank: bool,
    pub table: String,
    pub from_column: String,
    pub to_column: String,
    pub readonly: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Model {
    pub app: String,
    pub app_verbose: String,
    pub model: String,
    pub object: String,
    pub table: String,
    pub verbose: String,
    pub verbose_plural: String,
    pub unique_together: Vec<Vec<String>>,
    pub fields: Vec<Field>,
    pub many: Vec<Many>,
}

impl Model {
    pub fn label(&self) -> String {
        format!("{}.{}", self.app, self.model)
    }
    pub fn pk(&self) -> &Field {
        self.fields.iter().find(|f| f.primary_key).unwrap_or(&self.fields[0])
    }
    pub fn field(&self, name: &str) -> Option<&Field> {
        self.fields.iter().find(|f| f.name == name || f.column == name)
    }
}

pub fn models() -> &'static [Model] {
    static MODELS: LazyLock<Vec<Model>> = LazyLock::new(|| serde_json::from_str(include_str!("models.json")).expect("models.json"));
    &MODELS
}

/// `label` is `app.model`, in any case
pub fn model(label: &str) -> Option<&'static Model> {
    let label = label.to_lowercase();
    models().iter().find(|m| m.label() == label)
}
