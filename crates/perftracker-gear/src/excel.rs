//! The results as Excel files (xlsx). All texts are written as texts, so a title like '=1+1' never becomes a formula
use std::collections::HashMap;

use rust_xlsxwriter::utility::row_col_to_cell;
use rust_xlsxwriter::{
    ConditionalFormatFormula, ExcelDateTime, Format, FormatAlign, FormatBorder, Formula, Workbook, Worksheet, XlsxError,
};
use toolkit_db::secure::DBRunner;

use crate::app::App;
use crate::db::Q;
use crate::entity::{env_node, job};
use crate::error::{Error, Res};
use crate::py::{self, Time};
use crate::results::{self, Family};
use crate::web::Resp;
use crate::{env_node as env, job as jobs, project as projects, test};

const TYPE: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";
const MAX_TEXT: usize = 32767; // the limits of Excel
const LETTERS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ";
const TEST_COLUMNS: [(&str, u8); 25] = [
    ("#", 7),
    ("Group", 20),
    ("Test", 44),
    ("Category", 18),
    ("Score", 13),
    ("Metric", 14),
    ("Better is", 10),
    ("Min", 13),
    ("Max", 13),
    ("Deviation", 12),
    ("Status", 11),
    ("Errors", 9),
    ("Warnings", 10),
    ("Samples", 10),
    ("Loops", 10),
    ("Duration, sec", 13),
    ("Begin, UTC", 19),
    ("End, UTC", 19),
    ("Description", 40),
    ("Program", 24),
    ("Command line", 50),
    ("Raw scores", 30),
    ("Attributes", 30),
    ("Links", 30),
    ("UUID", 38),
];

enum Val {
    Text(String),
    Number(f64),
    Time(Time),
    Empty,
}

impl From<&str> for Val {
    fn from(v: &str) -> Self {
        Val::Text(v.into())
    }
}
impl From<String> for Val {
    fn from(v: String) -> Self {
        Val::Text(v)
    }
}
impl From<i32> for Val {
    fn from(v: i32) -> Self {
        Val::Number(v.into())
    }
}
impl From<f64> for Val {
    fn from(v: f64) -> Self {
        Val::Number(v)
    }
}
impl From<Time> for Val {
    fn from(v: Time) -> Self {
        Val::Time(v)
    }
}
impl<T: Into<Val>> From<Option<T>> for Val {
    fn from(v: Option<T>) -> Self {
        v.map_or(Val::Empty, Into::into)
    }
}

fn better(less_better: bool) -> &'static str {
    if less_better { "lower" } else { "higher" }
}

struct Book {
    book: Workbook,
    head: Format,
    bold: Format,
    left: Format,
    time: Format,
    percent: Format,
}

type Done = Result<(), XlsxError>;

impl Book {
    fn new() -> Self {
        Book {
            book: Workbook::new(),
            head: Format::new()
                .set_bold()
                .set_background_color("#E6EFF7")
                .set_text_wrap()
                .set_align(FormatAlign::Top)
                .set_border_bottom(FormatBorder::Thin),
            bold: Format::new().set_bold().set_align(FormatAlign::Top),
            left: Format::new().set_align(FormatAlign::Left),
            time: Format::new().set_num_format("yyyy-mm-dd hh:mm:ss").set_align(FormatAlign::Left),
            percent: Format::new().set_num_format("+0.0%;-0.0%;0.0%"),
        }
    }

    fn put(&self, sheet: &mut Worksheet, row: u32, col: usize, value: Val, format: Option<&Format>) -> Done {
        let col = col as u16;
        let format = format.cloned().unwrap_or_default();
        match value {
            Val::Text(text) if !text.is_empty() => _ = sheet.write_string_with_format(row, col, py::cut(&text, MAX_TEXT), &format)?,
            Val::Number(n) if n.is_finite() => _ = sheet.write_number_with_format(row, col, n, &format)?,
            // Excel knows only the years from 1900
            Val::Time(t) => {
                if let Ok(time) = ExcelDateTime::from_timestamp(t.timestamp()) {
                    sheet.write_datetime_with_format(row, col, &time, &self.time)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn table(&self, name: &str, columns: &[(String, u8)], frozen: u16) -> Result<Worksheet, XlsxError> {
        let mut sheet = Worksheet::new();
        sheet.set_name(name)?;
        for (col, (title, width)) in columns.iter().enumerate() {
            sheet.set_column_width(col as u16, *width)?;
            self.put(&mut sheet, 0, col, title.as_str().into(), Some(&self.head))?;
        }
        sheet.set_freeze_panes(1, frozen)?;
        Ok(sheet)
    }
}

/// What the files need from a job
struct Job {
    id: i32,
    name: String,
    fields: Vec<(&'static str, Val, u8)>,
}

fn job_fields(app: &App, job: &job::Model, nodes: &[env_node::Model], project: &str) -> Vec<(&'static str, Val, u8)> {
    let status = jobs::status(job).name.to_lowercase();
    let status = status[..1].to_uppercase() + &status[1..];
    let hosts: Vec<String> = nodes.iter().filter(|n| n.parent_id.is_none()).map(|n| results::host_name(app, n)).collect();
    let params: Vec<&str> = nodes.iter().filter_map(|n| n.params.as_deref()).filter(|p| !p.is_empty()).collect();
    let profile = jobs::env_profile(job, nodes).get("name").as_str().unwrap_or_default().to_owned();
    vec![
        ("Title", job.title.as_str().into(), 40),
        ("Status", status.into(), 12),
        ("Project", project.into(), 18),
        ("Product", job.product_name.clone().into(), 18),
        ("Product version", job.product_ver.clone().into(), 24),
        ("Suite", job.suite_name.as_str().into(), 18),
        ("Suite version", job.suite_ver.as_str().into(), 18),
        ("perftracker-lib version", job.lib_ver.as_str().into(), 18),
        ("Environment", hosts.join(", ").into(), 32),
        ("Profile", profile.into(), 12),
        ("Parameters", params.join("; ").into(), 32),
        ("Tests", job.tests_total.into(), 9),
        ("Tests with errors", job.tests_errors.into(), 16),
        ("Begin, UTC", job.begin.into(), 19),
        ("End, UTC", job.end.into(), 19),
        ("Duration, sec", (jobs::duration(job) as f64).into(), 13),
        ("Command line", job.cmdline.clone().into(), 50),
        ("UUID", job.uuid.to_string().into(), 38),
    ]
}

async fn load<R: DBRunner>(app: &App, q: Q<'_, R>, list: &[job::Model], letters: bool) -> Res<Vec<Job>> {
    let nodes = env::of_jobs(q, &list.iter().map(|j| j.id).collect::<Vec<_>>(), false).await?;
    let projects: HashMap<_, _> = projects::all_json(q).await?;
    let get = |(n, job): (usize, &job::Model)| {
        let letter = LETTERS.get(n).filter(|_| letters).map_or(String::new(), |l| format!("{} ", char::from(*l)));
        let project = projects.get(&job.project_id).map(|p| p.get("name").to_text()).unwrap_or_default();
        Job {
            id: job.id,
            name: format!("{letter}#{} {}", job.id, job.title),
            fields: job_fields(app, job, nodes.get(&job.id).map_or(&[], Vec::as_slice), &project),
        }
    };
    Ok(list.iter().enumerate().map(get).collect())
}

fn add_jobs(book: &mut Book, list: Vec<Job>, baseline: Option<i64>) -> Done {
    let mut columns = vec![("Job".to_owned(), 9)];
    match list.first() {
        Some(job) => columns.extend(job.fields.iter().map(|(title, _, width)| ((*title).to_owned(), *width))),
        None => return Ok(()),
    }
    columns.push(("Role".into(), 10));
    let mut sheet = book.table("Jobs", &columns, 1)?;
    for (row, job) in (1..).zip(list) {
        let short = job.name.split_inclusive(' ').take_while(|p| !p.starts_with('#')).collect::<String>() + &format!("#{}", job.id);
        book.put(&mut sheet, row, 0, short.into(), None)?;
        let count = job.fields.len();
        for (col, (_, value, _)) in job.fields.into_iter().enumerate() {
            book.put(&mut sheet, row, col + 1, value, None)?;
        }
        if Some(i64::from(job.id)) == baseline {
            book.put(&mut sheet, row, count + 1, "baseline".into(), None)?;
        }
    }
    book.book.push_worksheet(sheet);
    Ok(())
}

/// A row for every result, a column for every job
fn add_results(book: &mut Book, list: &[Job], families: &[Family], baseline: Option<i64>, best: bool, threshold: i64) -> Done {
    let count = list.len();
    let base = list.iter().position(|j| Some(i64::from(j.id)) == baseline);
    let others: Vec<usize> = (0..count).filter(|n| base.is_some_and(|b| b != *n)).collect();
    let best = best && base.is_none() && count > 1;

    let mut columns: Vec<(String, u8)> = [("Group", 20), ("Test", 44), ("Category", 18), ("X", 10), ("Metric", 14), ("Better is", 10)]
        .map(|(t, w)| (t.to_owned(), w))
        .to_vec();
    let first = columns.len();
    columns.extend(list.iter().map(|j| (j.name.clone(), 16)));
    let changes = columns.len();
    columns.extend(others.iter().map(|n| (format!("{}, change to the baseline", list[*n].name), 16)));
    if best {
        columns.push(("Best".into(), 10));
    }
    let extra = columns.len();
    columns.extend(list.iter().map(|j| (format!("{}, deviation %", j.name), 14)));
    columns.extend(list.iter().map(|j| (format!("{}, errors", j.name), 14)));

    let mut sheet = book.table("Results", &columns, 3)?;
    let mut row = 0;
    for family in families {
        for flavour in &family.flavours {
            for (i, category) in family.x.iter().enumerate() {
                let cells: Vec<_> = flavour.cells.iter().map(|line| line[i].as_ref()).collect();
                if cells.iter().all(Option::is_none) {
                    continue;
                }
                row += 1;
                let number = family.numbers.as_ref().map(|n| n[i]);
                let heads: [Val; 6] = [
                    family.group.as_str().into(),
                    flavour.tag.as_str().into(),
                    category.as_str().into(),
                    number.into(),
                    family.metrics.as_str().into(),
                    better(family.less_better).into(),
                ];
                for (col, value) in heads.into_iter().enumerate() {
                    book.put(&mut sheet, row, col, value, None)?;
                }
                let scores: Vec<Option<f64>> = cells.iter().map(|c| c.filter(|c| !c.failed).and_then(|c| c.score)).collect();
                for (n, cell) in cells.iter().enumerate() {
                    let Some(cell) = cell else { continue };
                    book.put(&mut sheet, row, first + n, if cell.failed { "failed".into() } else { scores[n].into() }, None)?;
                    book.put(&mut sheet, row, extra + n, cell.deviation.unwrap_or(0.0).into(), None)?;
                    book.put(&mut sheet, row, extra + count + n, cell.errors.into(), None)?;
                }
                for (k, n) in others.iter().enumerate() {
                    let base = base.unwrap_or(0);
                    let (old, new) = (row_col_to_cell(row, (first + base) as u16), row_col_to_cell(row, (first + n) as u16));
                    let formula = format!("=IF(AND(ISNUMBER({old}),ISNUMBER({new}),N({old})<>0),({new}-{old})/ABS({old}),\"\")");
                    let result = match (scores[base], scores[*n]) {
                        (Some(old), Some(new)) if old != 0.0 => ((new - old) / old.abs()).to_string(),
                        _ => String::new(),
                    };
                    let formula = Formula::new(formula).set_result(result);
                    sheet.write_formula_with_format(row, (changes + k) as u16, formula, &book.percent)?;
                }
                let known: Vec<f64> = scores.iter().flatten().copied().collect();
                if best && known.len() > 1 {
                    let top = known.iter().copied().reduce(if family.less_better { f64::min } else { f64::max });
                    let names: Vec<&str> =
                        (0..count).filter(|n| scores[*n] == top).map(|n| list[n].name.split(' ').next().unwrap_or("")).collect();
                    book.put(&mut sheet, row, changes, names.join(", ").into(), None)?;
                }
            }
        }
    }
    if row > 0 {
        sheet.autofilter(0, 0, row, columns.len() as u16 - 1)?;
        if !others.is_empty() {
            let cell = row_col_to_cell(1, changes as u16);
            let better = format!("({cell}>0)=($F2=\"higher\")");
            let limit = threshold as f64 / 100.0;
            for (condition, color) in [(better.clone(), "#17713A"), (format!("NOT({better})"), "#B8291E")] {
                let rule = format!("=IF(ISNUMBER({cell}),AND(ABS({cell})>={limit},{condition}),FALSE)");
                let format = ConditionalFormatFormula::new().set_rule(rule.as_str()).set_format(Format::new().set_font_color(color));
                sheet.add_conditional_format(1, changes as u16, row, (changes + others.len() - 1) as u16, &format)?;
            }
        }
    }
    book.book.push_worksheet(sheet);
    Ok(())
}

/// Making a big file takes seconds, so it must not block the other requests
async fn build(name: String, f: impl FnOnce(&mut Book) -> Done + Send + 'static) -> Res<Resp> {
    let data = tokio::task::spawn_blocking(move || {
        let mut book = Book::new();
        f(&mut book)?;
        book.book.save_to_buffer()
    });
    let data = data.await.map_err(anyhow::Error::new)?.map_err(|e| Error::Internal(e.into()))?;
    let name = format!("attachment; filename={}.xlsx", file_name(&name));
    Ok(Resp::new(200, TYPE, data).with(http::header::CONTENT_DISPOSITION, &name))
}

fn file_name(name: &str) -> String {
    name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect()
}

/// Jobs side by side. `baseline` is the id of the job to compare the others with
pub async fn jobs<R: DBRunner>(
    app: &App,
    q: Q<'_, R>,
    name: String,
    list: &[job::Model],
    baseline: Option<i64>,
    best: bool,
    threshold: i64,
) -> Res<Resp> {
    let families = results::families(app, q, list, 0, false).await?;
    let list = load(app, q, list, best).await?;
    build(name, move |book| {
        add_results(book, &list, &families, baseline, best, threshold)?;
        add_jobs(book, list, baseline)
    })
    .await
}

/// All tests of a job. `baseline` is another job, it adds a sheet with the changes
pub async fn one_job<R: DBRunner>(app: &App, q: Q<'_, R>, job: job::Model, baseline: Option<job::Model>, threshold: i64) -> Res<Resp> {
    let tests = test::of_job(q, job.id).await?;
    let name = jobs::filename(&job);
    let own = load(app, q, std::slice::from_ref(&job), false).await?;
    let compared = match baseline {
        Some(baseline) => {
            let id = baseline.id;
            let pair = [baseline, job];
            Some((results::families(app, q, &pair, 0, false).await?, load(app, q, &pair, false).await?, id))
        }
        None => None,
    };
    build(name, move |book| {
        let columns = TEST_COLUMNS.map(|(title, width)| (title.to_owned(), width));
        let mut sheet = book.table("Tests", &columns, 3)?;
        let count = tests.len() as u32;
        for (row, t) in (1..).zip(tests) {
            let values: [Val; 25] = [
                t.seq_num.into(),
                t.group.into(),
                t.tag.into(),
                t.category.into(),
                t.avg_score.into(),
                t.metrics.into(),
                better(t.less_better).into(),
                t.min_score.into(),
                t.max_score.into(),
                t.avg_dev.into(),
                t.status.into(),
                t.errors.into(),
                t.warnings.into(),
                t.samples.into(),
                t.loops.into(),
                py::seconds(&py::parse_interval(&t.duration)).into(),
                t.begin.into(),
                t.end.into(),
                t.description.into(),
                t.binary.into(),
                t.cmdline.into(),
                t.scores.into(),
                t.attribs.into(),
                t.links.into(),
                t.uuid.to_string().into(),
            ];
            for (col, value) in values.into_iter().enumerate() {
                book.put(&mut sheet, row, col, value, None)?;
            }
        }
        if count > 0 {
            sheet.autofilter(0, 0, count, TEST_COLUMNS.len() as u16 - 1)?;
        }
        book.book.push_worksheet(sheet);

        if let Some((families, list, baseline)) = &compared {
            add_results(book, list, families, Some((*baseline).into()), false, threshold)?;
        }

        let mut sheet = Worksheet::new();
        sheet.set_name("Job")?;
        sheet.set_column_width(0, 20)?;
        sheet.set_column_width(1, 90)?;
        for job in own {
            let fields = std::iter::once(("Job", format!("#{}", job.id).into(), 0)).chain(job.fields);
            for (row, (title, value, _)) in (0..).zip(fields) {
                book.put(&mut sheet, row, 0, title.into(), Some(&book.bold))?;
                let format = if matches!(value, Val::Text(_)) { None } else { Some(&book.left) };
                book.put(&mut sheet, row, 1, value, format)?;
            }
        }
        book.book.push_worksheet(sheet);
        Ok(())
    })
    .await
}
