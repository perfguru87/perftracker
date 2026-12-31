//! The answers for the DataTables plugin: a page of a table, with the search and the sorting
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use sea_orm::sea_query::SimpleExpr;
use sea_orm::{Condition, Order};
use toolkit_db::secure::{DBRunner, Scoped, SecureSelect};

use crate::db::{Q, Table, all_of};
use crate::error::Res;
use crate::obj;
use crate::py::{self, J};
use crate::web::Req;

const MAX_LENGTH: i64 = 5000;
const DEFAULT_LENGTH: i64 = 10;
/// Counting the rows of a tenant reads all of them. The total of a bigger one is remembered, the number of the found rows is
/// always exact
const BIG_TOTAL: u64 = 10_000;
const BIG_TOTAL_TTL: Duration = Duration::from_secs(60);

/// The answers of slow queries for a minute. When one gets old, one request asks again, and the others take the old one
pub struct Remembered<T>(LazyLock<Mutex<HashMap<String, (Instant, T)>>>);

impl<T: Clone> Remembered<T> {
    pub const fn new() -> Self {
        Self(LazyLock::new(|| Mutex::new(HashMap::new())))
    }
    pub fn get(&self, key: &str) -> Option<T> {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let (asked, value) = all.get_mut(key)?;
        if asked.elapsed() < BIG_TOTAL_TTL {
            return Some(value.clone());
        }
        *asked = Instant::now();
        None
    }
    /// None: it is not worth it
    pub fn set(&self, key: String, value: Option<T>) {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        all.retain(|k, (asked, _)| *k != key && asked.elapsed() < BIG_TOTAL_TTL);
        if let Some(value) = value {
            all.insert(key, (Instant::now(), value));
        }
    }
}

/// What to sort by when the user clicks a column. None: the column is not sortable
pub type Columns<'a, E> = &'a [Option<Sort<<E as sea_orm::EntityTrait>::Column>>];

pub enum Sort<C> {
    Col(C),
    Exprs(Vec<SimpleExpr>),
    /// The second one goes in the opposite order
    Opposite(C, C),
}

pub struct Page<M> {
    draw: i64,
    total: u64,
    filtered: u64,
    pub rows: Vec<M>,
}

impl<M> Page<M> {
    /// There are so many rows without a search that what is calculated from all of them should be remembered
    pub fn is_big(&self) -> bool {
        self.total >= BIG_TOTAL
    }
    pub fn json(&self, rows: J) -> J {
        obj! {"draw" => self.draw, "recordsTotal" => self.total, "recordsFiltered" => self.filtered, "data" => rows, "result" => "ok"}
    }
}

fn number(req: &Req, key: &str, default: i64) -> Res<i64> {
    match req.get(key) {
        None => Ok(default),
        Some(v) => py::parse_int(v).ok_or_else(|| crate::error::Error::Value(format!("invalid literal for int() with base 10: '{v}'"))),
    }
}

pub fn draw(req: &Req) -> Res<i64> {
    number(req, "draw", 0)
}

/// How many rows the user can see without a search
async fn total<E: Table, R: DBRunner>(q: Q<'_, R>) -> Res<u64> {
    static TOTALS: Remembered<u64> = Remembered::new();
    let key = format!("{} {} {:?}", E::default().table_name(), q.tenant, q.scope);
    if let Some(total) = TOTALS.get(&key) {
        return Ok(total);
    }
    let total = q.count::<E>(all_of()).await?;
    TOTALS.set(key, (total >= BIG_TOTAL).then_some(total));
    Ok(total)
}

/// `all` means that all rows are returned if the length is not given
pub async fn page<E: Table, R: DBRunner>(
    q: Q<'_, R>,
    req: &Req,
    cond: Condition,
    columns: Columns<'_, E>,
    all: bool,
) -> Res<Page<E::Model>> {
    let id = crate::db::pk::<E>();
    let mut query: SecureSelect<E, Scoped> = q.find::<E>(cond.clone());
    let mut n = 0;
    while req.get(&format!("order[{n}][column]")).is_some() {
        let col = py::parse_int(req.get(&format!("order[{n}][column]")).unwrap_or("")).unwrap_or(0);
        let order = if req.get(&format!("order[{n}][dir]")) == Some("desc") { Order::Desc } else { Order::Asc };
        match usize::try_from(col).ok().and_then(|c| columns.get(c)) {
            Some(Some(Sort::Col(col))) => query = query.order_by(*col, order),
            Some(Some(Sort::Exprs(list))) => {
                for expr in list {
                    query = query.order_by(expr.clone(), order.clone());
                }
            }
            Some(Some(Sort::Opposite(a, b))) => {
                let other = if matches!(order, Order::Asc) { Order::Desc } else { Order::Asc };
                query = query.order_by(*a, order).order_by(*b, other);
            }
            _ => {}
        }
        n += 1;
    }
    query = query.order_by(id, Order::Asc); // the pages must not have the same rows

    if !all || req.get("length").is_some() {
        let start = number(req, "start", 0)?.max(0);
        let length = number(req, "length", DEFAULT_LENGTH)?;
        // -1 is the choice "All" of a user
        let length = if length < 0 { -1 } else { length.min(MAX_LENGTH) };
        if length >= 0 {
            query = query.offset(start as u64).limit(length as u64);
        }
    }
    Ok(Page { draw: draw(req)?, total: total::<E, R>(q).await?, filtered: q.count::<E>(cond).await?, rows: query.all(q.run).await? })
}
