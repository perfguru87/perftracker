use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::path::PathBuf;

use anyhow::{Context, Result, anyhow, bail};
use sea_orm::Condition;
use sea_orm::Value as DbValue;
use sea_orm::sea_query::{Alias, Expr, ExprTrait as _};
use serde_json::{Value, json};
use toolkit_db::secure::{AccessScope, DBRunner};
use toolkit_security::constants::DEFAULT_TENANT_ID;

use super::everything;
use crate::connect::Site;
use crate::db::{Q, all_of};
use crate::rows::{self, Page, Row, eq, int, is_in};
use crate::schema::{self, Model};

const CHUNK: u64 = 500;

#[derive(clap::Args)]
pub struct Dump {
    /// `app` or `app.Model`. All models by default
    labels: Vec<String>,
    /// The same, for what must not be in the output
    #[arg(short, long)]
    exclude: Vec<String>,
    /// The spaces before a line
    #[arg(long)]
    indent: Option<usize>,
    /// The file for the output
    #[arg(short, long)]
    output: Option<PathBuf>,
    /// The keys of the objects, with commas between them. Only for one model
    #[arg(long)]
    pks: Option<String>,
}

#[derive(clap::Args)]
pub struct Load {
    /// `*.json` or `*.json.gz`, `-` is the standard input
    #[arg(required = true)]
    pub files: Vec<String>,
}

fn select(labels: &[String]) -> Result<Vec<&'static Model>> {
    let mut ret = vec![];
    for label in labels {
        let found: Vec<_> = if label.contains('.') {
            schema::model(label).into_iter().collect()
        } else {
            schema::models().iter().filter(|m| m.app == label.to_lowercase()).collect()
        };
        if found.is_empty() {
            bail!("No installed app or model '{label}'.");
        }
        ret.extend(found);
    }
    Ok(ret)
}

/// The models that others refer to go first
fn sorted(mut models: Vec<&'static Model>) -> Vec<&'static Model> {
    let mut ret: Vec<&'static Model> = vec![];
    while !models.is_empty() {
        let waits = |m: &Model| {
            let to = m.fields.iter().filter_map(|f| f.to.as_deref()).chain(m.many.iter().map(|m| m.to.as_str()));
            to.into_iter().any(|to| to != m.label() && models.iter().any(|other| other.label() == to))
        };
        // The jobs and the regressions refer to each other, so there can be no good order. The database checks it at the end
        let n = models.iter().position(|m| !waits(m)).unwrap_or(0);
        ret.push(models.remove(n));
    }
    ret
}

/// The keys of the related objects by the keys of the rows
async fn related<R: DBRunner>(q: Q<'_, R>, many: &schema::Many, ids: &[i32]) -> Result<HashMap<i32, Vec<i32>>> {
    let page = Page { order: vec![(many.to_column.clone(), false)], ..Default::default() };
    let rows = rows::select(q, &many.table, all_of().add(is_in(&many.from_column, ids.iter().copied())), &page).await?;
    let mut ret: HashMap<i32, Vec<i32>> = HashMap::new();
    for row in rows {
        if let (Some(from), Some(to)) = (int(&row, &many.from_column), int(&row, &many.to_column)) {
            ret.entry(from).or_default().push(to);
        }
    }
    Ok(ret)
}

pub async fn dump(site: &Site, args: Dump) -> Result<()> {
    let excluded = select(&args.exclude)?;
    let mut models = if args.labels.is_empty() { schema::models().iter().collect() } else { select(&args.labels)? };
    let mut seen = HashSet::new();
    models.retain(|m| seen.insert(m.label()) && !excluded.iter().any(|e| e.label() == m.label()));
    if args.pks.is_some() && models.len() != 1 {
        bail!("You can only use --pks option with one model");
    }
    let (db, scope) = (site.secure().await?, AccessScope::allow_all());
    let conn = db.conn()?;
    let q = everything(&conn, &scope);
    let mut out: Box<dyn Write + Send> = match &args.output {
        Some(path) => {
            Box::new(std::io::BufWriter::new(std::fs::File::create(path).with_context(|| format!("can't write {}", path.display()))?))
        }
        None => Box::new(std::io::BufWriter::new(std::io::stdout())),
    };
    let mut first = true;
    out.write_all(b"[")?;
    for m in sorted(models) {
        let pk = m.pk();
        let mut base = all_of();
        if let Some(pks) = &args.pks {
            let mut any = Condition::any();
            for key in pks.split(',') {
                any = any.add(eq(&pk.column, rows::parse(pk, key).map_err(|e| anyhow!("--pks: {e}"))?));
            }
            base = base.add(any);
        }
        let mut last: Option<DbValue> = None;
        loop {
            let mut cond = base.clone();
            if let Some(last) = last.take() {
                cond = cond.add(Expr::col(Alias::new(&pk.column)).gt(Expr::val(last)));
            }
            let page = Page { order: vec![(pk.column.clone(), false)], limit: Some(CHUNK), offset: 0 };
            let found = rows::select(q, &m.table, cond, &page).await?;
            let ids: Vec<i32> = found.iter().filter_map(|r| int(r, &pk.column)).collect();
            let mut many = vec![];
            for rel in &m.many {
                many.push((rel.name.as_str(), related(q, rel, &ids).await?));
            }
            for row in &found {
                let mut fields = serde_json::Map::new();
                for f in m.fields.iter().filter(|f| !f.primary_key) {
                    fields.insert(f.name.clone(), row.get(&f.column).map_or(Value::Null, |v| rows::to_json(f, v)));
                }
                for (name, related) in &many {
                    let ids = int(row, &pk.column).and_then(|id| related.get(&id)).cloned().unwrap_or_default();
                    fields.insert((*name).to_owned(), ids.into());
                }
                let key = row.get(&pk.column).map_or(Value::Null, |v| rows::to_json(pk, v));
                let item = json!({"model": m.label(), "pk": key, "fields": fields});
                out.write_all(match (first, args.indent) {
                    (true, None) => b"",
                    (false, None) => b", ",
                    (true, Some(_)) => b"\n",
                    (false, Some(_)) => b",\n",
                })?;
                first = false;
                match args.indent {
                    Some(n) => {
                        let spaces = vec![b' '; n];
                        let format = serde_json::ser::PrettyFormatter::with_indent(&spaces);
                        serde::Serialize::serialize(&item, &mut serde_json::Serializer::with_formatter(&mut out, format))?;
                    }
                    None => serde_json::to_writer(&mut out, &item)?,
                }
            }
            last = found.last().and_then(|r| r.get(&pk.column).cloned());
            if (found.len() as u64) < CHUNK {
                break;
            }
        }
    }
    out.write_all(if args.indent.is_some() { b"\n]\n" } else { b"]\n" })?;
    out.flush()?;
    Ok(())
}

fn read(name: &str) -> Result<Vec<Value>> {
    let mut text = Vec::new();
    if name == "-" {
        std::io::stdin().read_to_end(&mut text)?;
    } else {
        let file = std::fs::File::open(name).with_context(|| format!("No fixture named '{name}' found"))?;
        if name.ends_with(".gz") {
            flate2::read::GzDecoder::new(file).read_to_end(&mut text)?;
        } else {
            std::io::BufReader::new(file).read_to_end(&mut text)?;
        }
    }
    serde_json::from_slice(&text).with_context(|| format!("'{name}' is not a list of objects in JSON"))
}

/// A key can be a "natural" one, see `dumpdata --natural-foreign` of Django: the names of the object instead of its id
async fn natural<R: DBRunner>(q: Q<'_, R>, to: &str, key: &[Value]) -> Result<i32> {
    let names: Vec<&str> = key.iter().filter_map(Value::as_str).collect();
    let (table, cond) = match (to, &names[..]) {
        ("contenttypes.contenttype", [app, model]) => ("django_content_type", all_of().add(eq("app_label", *app)).add(eq("model", *model))),
        ("auth.user", [name]) => ("auth_user", all_of().add(eq("username", *name))),
        ("auth.group", [name]) => ("auth_group", all_of().add(eq("name", *name))),
        ("auth.permission", [code, app, model]) => {
            let cond = all_of().add(eq("app_label", *app)).add(eq("model", *model));
            let types = rows::select(q, "django_content_type", cond, &Page::default()).await?;
            let id = types.first().and_then(|t| int(t, "id")).unwrap_or(0);
            ("auth_permission", all_of().add(eq("codename", *code)).add(eq("content_type_id", id)))
        }
        _ => bail!("a wrong key of {to}: {}", Value::from(key)),
    };
    let found = rows::select(q, table, cond, &Page::default()).await?;
    found.first().and_then(|r| int(r, "id")).with_context(|| format!("{to} {names:?} does not exist"))
}

async fn key<R: DBRunner>(q: Q<'_, R>, to: &str, value: &Value) -> Result<i32> {
    match value {
        Value::Array(key) => natural(q, to, key).await,
        Value::Number(n) => n.as_i64().and_then(|n| i32::try_from(n).ok()).context("a wrong key"),
        Value::String(s) => s.parse().context("a wrong key"),
        _ => bail!("a wrong key of {to}: {value}"),
    }
}

/// Writes one object of a fixture
async fn load_one<R: DBRunner>(q: Q<'_, R>, item: &Value) -> Result<()> {
    let label = item["model"].as_str().context("an object has no 'model'")?;
    let m = schema::model(label).with_context(|| format!("Invalid model identifier: '{label}'"))?;
    let given = item["fields"].as_object().context("an object has no 'fields'")?;
    let pk = m.pk();
    if let Some(name) = given.keys().find(|k| !m.fields.iter().any(|f| f.name == **k) && !m.many.iter().any(|r| r.name == **k)) {
        bail!("{label} has no field named '{name}'");
    }
    let mut row = Row::new();
    for f in m.fields.iter().filter(|f| !f.primary_key) {
        let value = match (given.get(&f.name), &f.to) {
            (Some(Value::Array(key)), Some(to)) => natural(q, to, key).await?.into(),
            (Some(value), _) => rows::from_json(f, value).map_err(|e| anyhow!("{label}.{}: {e}", f.name))?,
            (None, _) => match rows::default(f) {
                Some(value) => value,
                None if f.null => rows::null(f),
                None if matches!(f.kind.as_str(), "CharField" | "TextField") => "".into(),
                None => bail!("{label}: the field '{}' is missing", f.name),
            },
        };
        row.insert(f.column.clone(), value);
    }
    let id = if item["pk"] == Value::Null {
        int(&rows::insert(q, &m.table, row).await?, &pk.column)
    } else {
        let value = rows::from_json(pk, &item["pk"]).map_err(|e| anyhow!("{label}, pk: {e}"))?;
        let id = rows::get::<i32>(&value);
        if rows::count(q, &m.table, all_of().add(eq(&pk.column, value.clone()))).await? > 0 {
            rows::update(q, &m.table, row, all_of().add(eq(&pk.column, value))).await?;
        } else {
            row.insert(pk.column.clone(), value);
            rows::insert(q, &m.table, row).await?;
        }
        id
    };
    let Some(id) = id else { return Ok(()) };
    for many in &m.many {
        let Some(list) = given.get(&many.name) else { continue };
        rows::delete(q, &many.table, all_of().add(eq(&many.from_column, id))).await?;
        for value in list.as_array().with_context(|| format!("{label}.{} must be a list", many.name))? {
            let to = key(q, &many.to, value).await?;
            let row = Row::from([(many.from_column.clone(), id.into()), (many.to_column.clone(), to.into())]);
            rows::insert(q, &many.table, row).await?;
        }
    }
    Ok(())
}

pub async fn load(site: &Site, files: &[String]) -> Result<()> {
    let mut items = vec![];
    for file in files {
        items.extend(read(file)?);
    }
    let count = items.len();
    // All or nothing. The database checks the foreign keys at the end
    let db = site.secure().await?;
    db.transaction(move |tx| {
        Box::pin(async move {
            let scope = AccessScope::allow_all();
            let q = Q { run: tx, scope: &scope, tenant: DEFAULT_TENANT_ID };
            for (n, item) in items.iter().enumerate() {
                load_one(q, item).await.with_context(|| format!("the object {} of {count}", n + 1))?;
            }
            Ok(())
        })
    })
    .await?;
    super::database::reset_sequences(site).await?;
    println!("Installed {count} object(s) from {} fixture(s)", files.len());
    Ok(())
}
