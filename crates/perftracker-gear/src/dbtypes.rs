//! The values that `PostgreSQL` and `SQLite` keep in different forms. In `SQLite` they are written exactly as Django does,
//! so a file of PerfTracker 0.5 continues to work, and the texts of the times can be compared.
//!
//! One process works with one database, so the kind of the database is a global.
use std::fmt;
use std::ops::{Add, Deref, Sub};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use chrono::{DateTime, Duration, FixedOffset, NaiveDateTime, SubsecRound, Utc};
use sea_orm::sea_query::{ArrayType, ColumnType, Nullable, ValueType, ValueTypeErr};
use sea_orm::{ColIdx, DbErr, QueryResult, TryGetError, TryGetable, Value};

static SQLITE: AtomicBool = AtomicBool::new(false);

pub fn set_sqlite(yes: bool) {
    SQLITE.store(yes, Relaxed);
}
pub fn is_sqlite() -> bool {
    SQLITE.load(Relaxed)
}

fn wrong(what: &str, text: &str) -> TryGetError {
    TryGetError::DbErr(DbErr::Type(format!("the database has a wrong {what}: '{text}'")))
}

/// A uuid of an object. The tenants have the plain `uuid::Uuid`: Django has no such columns
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct Uuid(uuid::Uuid);

impl Uuid {
    pub const fn nil() -> Self {
        Uuid(uuid::Uuid::nil())
    }
    pub fn try_parse(text: &str) -> Option<Self> {
        uuid::Uuid::try_parse(text).ok().map(Uuid)
    }
}
impl From<uuid::Uuid> for Uuid {
    fn from(v: uuid::Uuid) -> Self {
        Uuid(v)
    }
}
impl Deref for Uuid {
    type Target = uuid::Uuid;
    fn deref(&self) -> &uuid::Uuid {
        &self.0
    }
}
impl fmt::Display for Uuid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}
impl fmt::Debug for Uuid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}
impl From<Uuid> for Value {
    fn from(v: Uuid) -> Self {
        if is_sqlite() { Value::String(Some(v.0.simple().to_string())) } else { Value::Uuid(Some(v.0)) }
    }
}
impl TryGetable for Uuid {
    fn try_get_by<I: ColIdx>(res: &QueryResult, index: I) -> Result<Self, TryGetError> {
        if is_sqlite() {
            let text = String::try_get_by(res, index)?;
            return Uuid::try_parse(&text).ok_or_else(|| wrong("uuid", &text));
        }
        uuid::Uuid::try_get_by(res, index).map(Uuid)
    }
}
impl ValueType for Uuid {
    fn try_from(v: Value) -> Result<Self, ValueTypeErr> {
        match v {
            Value::Uuid(Some(v)) => Ok(Uuid(v)),
            Value::String(Some(v)) => Uuid::try_parse(&v).ok_or(ValueTypeErr),
            _ => Err(ValueTypeErr),
        }
    }
    fn type_name() -> String {
        "Uuid".into()
    }
    fn array_type() -> ArrayType {
        if is_sqlite() { ArrayType::String } else { ArrayType::Uuid }
    }
    fn column_type() -> ColumnType {
        ColumnType::Uuid
    }
}
impl Nullable for Uuid {
    fn null() -> Value {
        if is_sqlite() { Value::String(None) } else { Value::Uuid(None) }
    }
}

/// A time with the precision of `PostgreSQL` and Python
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Time(DateTime<Utc>);

impl Time {
    pub fn now() -> Self {
        Utc::now().into()
    }
    /// `str()` of a datetime of Python in UTC. The texts have the same order as the times
    pub fn sqlite(&self) -> String {
        let format = if self.0.timestamp_subsec_micros() == 0 { "%Y-%m-%d %H:%M:%S" } else { "%Y-%m-%d %H:%M:%S%.6f" };
        self.0.format(format).to_string()
    }
    fn from_sqlite(text: &str) -> Option<Self> {
        let naive = ["%Y-%m-%d %H:%M:%S%.f", "%Y-%m-%dT%H:%M:%S%.f"].iter().find_map(|f| NaiveDateTime::parse_from_str(text, f).ok());
        let aware = || DateTime::parse_from_rfc3339(text).ok().map(|t| t.to_utc());
        naive.map(|t| t.and_utc()).or_else(aware).map(Into::into)
    }
}
impl From<DateTime<Utc>> for Time {
    fn from(v: DateTime<Utc>) -> Self {
        Time(v.trunc_subsecs(6))
    }
}
impl From<DateTime<FixedOffset>> for Time {
    fn from(v: DateTime<FixedOffset>) -> Self {
        v.to_utc().into()
    }
}
impl Deref for Time {
    type Target = DateTime<Utc>;
    fn deref(&self) -> &DateTime<Utc> {
        &self.0
    }
}
impl fmt::Debug for Time {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}
impl Add<Duration> for Time {
    type Output = Time;
    fn add(self, other: Duration) -> Time {
        Time(self.0 + other)
    }
}
impl Sub<Duration> for Time {
    type Output = Time;
    fn sub(self, other: Duration) -> Time {
        Time(self.0 - other)
    }
}
impl Sub<Time> for Time {
    type Output = Duration;
    fn sub(self, other: Time) -> Duration {
        self.0 - other.0
    }
}
impl From<Time> for Value {
    fn from(v: Time) -> Self {
        if is_sqlite() { Value::String(Some(v.sqlite())) } else { Value::ChronoDateTimeUtc(Some(v.0)) }
    }
}
impl TryGetable for Time {
    fn try_get_by<I: ColIdx>(res: &QueryResult, index: I) -> Result<Self, TryGetError> {
        if is_sqlite() {
            let text = String::try_get_by(res, index)?;
            return Time::from_sqlite(&text).ok_or_else(|| wrong("time", &text));
        }
        DateTime::<Utc>::try_get_by(res, index).map(Time)
    }
}
impl ValueType for Time {
    fn try_from(v: Value) -> Result<Self, ValueTypeErr> {
        match v {
            Value::ChronoDateTimeUtc(Some(v)) => Ok(v.into()),
            Value::String(Some(v)) => Time::from_sqlite(&v).ok_or(ValueTypeErr),
            _ => Err(ValueTypeErr),
        }
    }
    fn type_name() -> String {
        "Time".into()
    }
    fn array_type() -> ArrayType {
        if is_sqlite() { ArrayType::String } else { ArrayType::ChronoDateTimeUtc }
    }
    fn column_type() -> ColumnType {
        ColumnType::TimestampWithTimeZone
    }
}
impl Nullable for Time {
    fn null() -> Value {
        if is_sqlite() { Value::String(None) } else { Value::ChronoDateTimeUtc(None) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_of_sqlite() {
        for text in ["2026-12-25 10:00:00", "2026-12-25 10:00:00.000120"] {
            assert_eq!(Time::from_sqlite(text).map(|t| t.sqlite()).as_deref(), Some(text));
        }
        assert_eq!(Time::from_sqlite("2026-12-25T10:00:00+02:00").map(|t| t.sqlite()).as_deref(), Some("2026-12-25 08:00:00"));
        assert!(Time::from_sqlite("yesterday").is_none());
    }
}
