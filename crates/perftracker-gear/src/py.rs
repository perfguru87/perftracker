//! The values of Python that the API of PerfTracker exposes: `json.loads`, `json.dumps`, `repr`, `round`, datetimes.
//!
//! The clients and the database have texts that Python wrote, so the same data must give the same texts here.
use std::fmt::Write;
use std::sync::{LazyLock, OnceLock};

use chrono::{DateTime, Datelike, Duration, FixedOffset, NaiveDate, NaiveDateTime, TimeZone, Timelike};
use chrono_tz::Tz;
use regex::Regex;

use crate::dbtypes::Uuid;
use crate::error::{Error, Res};

/// Stands for a half of a surrogate pair, which a JSON can have and a Rust string can't
const SURROGATE: char = '\u{FDD0}';

pub use crate::dbtypes::Time;

/// A JSON value of Python. Unlike `serde_json` it has NaN, and keeps the difference between 1 and 1.0
#[derive(Debug, Clone, PartialEq, Default)]
pub enum J {
    #[default]
    Null,
    Bool(bool),
    Int(i128),
    Float(f64),
    Str(String),
    List(Vec<J>),
    Dict(Dict),
}

/// Keeps the order of the keys
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Dict(pub Vec<(String, J)>);

impl Dict {
    pub fn get(&self, key: &str) -> Option<&J> {
        self.0.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }
    pub fn has(&self, key: &str) -> bool {
        self.get(key).is_some()
    }
    pub fn set(&mut self, key: &str, value: impl Into<J>) {
        let value = value.into();
        match self.0.iter_mut().find(|(k, _)| k == key) {
            Some((_, v)) => *v = value,
            None => self.0.push((key.to_owned(), value)),
        }
    }
    pub fn remove(&mut self, key: &str) -> Option<J> {
        let n = self.0.iter().position(|(k, _)| k == key)?;
        Some(self.0.remove(n).1)
    }
}

macro_rules! from_int { ($($t:ty),*) => { $(impl From<$t> for J { fn from(v: $t) -> Self { J::Int(v as i128) } })* } }
from_int!(i16, i32, i64, u64, usize);
impl From<bool> for J {
    fn from(v: bool) -> Self {
        J::Bool(v)
    }
}
impl From<f64> for J {
    fn from(v: f64) -> Self {
        J::Float(v)
    }
}
impl From<&str> for J {
    fn from(v: &str) -> Self {
        J::Str(v.to_owned())
    }
}
impl From<String> for J {
    fn from(v: String) -> Self {
        J::Str(v)
    }
}
impl From<&String> for J {
    fn from(v: &String) -> Self {
        J::Str(v.clone())
    }
}
impl From<Uuid> for J {
    fn from(v: Uuid) -> Self {
        J::Str(v.to_string())
    }
}
impl From<Dict> for J {
    fn from(v: Dict) -> Self {
        J::Dict(v)
    }
}
impl<T: Into<J>> From<Option<T>> for J {
    fn from(v: Option<T>) -> Self {
        v.map_or(J::Null, Into::into)
    }
}
impl<T: Into<J>> From<Vec<T>> for J {
    fn from(v: Vec<T>) -> Self {
        J::List(v.into_iter().map(Into::into).collect())
    }
}
impl From<&serde_json::Value> for J {
    fn from(v: &serde_json::Value) -> Self {
        use serde_json::Value as V;
        match v {
            V::Null => J::Null,
            V::Bool(b) => J::Bool(*b),
            V::Number(n) => match (n.as_i64(), n.as_u64()) {
                (Some(i), _) => i.into(),
                (_, Some(i)) => i.into(),
                _ => J::Float(n.as_f64().unwrap_or(f64::NAN)),
            },
            V::String(s) => s.as_str().into(),
            V::Array(a) => J::List(a.iter().map(Into::into).collect()),
            V::Object(o) => J::Dict(Dict(o.iter().map(|(k, v)| (k.clone(), v.into())).collect())),
        }
    }
}
impl From<&J> for serde_json::Value {
    fn from(v: &J) -> Self {
        use serde_json::Value as V;
        match v {
            J::Null => V::Null,
            J::Bool(b) => V::Bool(*b),
            J::Int(i) => i64::try_from(*i).map_or_else(|_| V::from(*i as f64), V::from),
            J::Float(f) => V::from(*f),
            J::Str(s) => V::String(s.clone()),
            J::List(l) => V::Array(l.iter().map(Into::into).collect()),
            J::Dict(d) => V::Object(d.0.iter().map(|(k, v)| (k.clone(), v.into())).collect()),
        }
    }
}

/// `obj! { "id" => 1, "title" => title }`
#[macro_export]
macro_rules! obj {
    ($($k:expr => $v:expr),* $(,)?) => { $crate::py::J::Dict($crate::py::Dict(vec![$(($k.to_string(), $crate::py::J::from($v))),*])) };
}

impl J {
    pub fn as_dict(&self) -> Option<&Dict> {
        match self {
            J::Dict(d) => Some(d),
            _ => None,
        }
    }
    pub fn as_dict_mut(&mut self) -> Option<&mut Dict> {
        match self {
            J::Dict(d) => Some(d),
            _ => None,
        }
    }
    pub fn as_list(&self) -> Option<&[J]> {
        match self {
            J::List(l) => Some(l),
            _ => None,
        }
    }
    pub fn as_str(&self) -> Option<&str> {
        match self {
            J::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_int(&self) -> Option<i128> {
        match self {
            J::Int(i) => Some(*i),
            _ => None,
        }
    }
    pub fn get(&self, key: &str) -> &J {
        self.as_dict().and_then(|d| d.get(key)).unwrap_or(&J::Null)
    }
    pub fn is_null(&self) -> bool {
        matches!(self, J::Null)
    }
    pub fn is_true(&self) -> bool {
        match self {
            J::Null => false,
            J::Bool(b) => *b,
            J::Int(i) => *i != 0,
            J::Float(f) => *f != 0.0,
            J::Str(s) => !s.is_empty(),
            J::List(l) => !l.is_empty(),
            J::Dict(d) => !d.0.is_empty(),
        }
    }
    fn type_name(&self) -> &'static str {
        match self {
            J::Null => "NoneType",
            J::Bool(_) => "bool",
            J::Int(_) => "int",
            J::Float(_) => "float",
            J::Str(_) => "str",
            J::List(_) => "list",
            J::Dict(_) => "dict",
        }
    }

    /// `str(value)`
    pub fn to_text(&self) -> String {
        match self {
            J::Str(s) => s.clone(),
            _ => self.repr(),
        }
    }

    /// `repr(value)`
    pub fn repr(&self) -> String {
        match self {
            J::Null => "None".into(),
            J::Bool(b) => if *b { "True" } else { "False" }.into(),
            J::Int(i) => i.to_string(),
            J::Float(f) => float_repr(*f),
            J::Str(s) => str_repr(s),
            J::List(l) => format!("[{}]", l.iter().map(J::repr).collect::<Vec<_>>().join(", ")),
            J::Dict(d) => {
                format!("{{{}}}", d.0.iter().map(|(k, v)| format!("{}: {}", str_repr(k), v.repr())).collect::<Vec<_>>().join(", "))
            }
        }
    }

    /// `json.dumps(value)`
    pub fn dumps(&self) -> String {
        let mut out = String::new();
        self.write(&mut out, None, 0);
        out
    }

    /// `json.dumps(value, indent=2)`
    pub fn dumps_pretty(&self) -> String {
        let mut out = String::new();
        self.write(&mut out, Some(2), 0);
        out
    }

    fn write(&self, out: &mut String, indent: Option<usize>, level: usize) {
        fn items<T>(
            out: &mut String,
            list: &[T],
            ends: (char, char),
            indent: Option<usize>,
            level: usize,
            mut item: impl FnMut(&mut String, &T),
        ) {
            out.push(ends.0);
            for (n, i) in list.iter().enumerate() {
                match indent {
                    Some(width) => {
                        out.push_str(if n > 0 { ",\n" } else { "\n" });
                        out.extend(std::iter::repeat_n(' ', width * (level + 1)));
                    }
                    None if n > 0 => out.push_str(", "),
                    None => {}
                }
                item(out, i);
            }
            if let (Some(width), false) = (indent, list.is_empty()) {
                out.push('\n');
                out.extend(std::iter::repeat_n(' ', width * level));
            }
            out.push(ends.1);
        }
        match self {
            J::Null => out.push_str("null"),
            J::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            J::Int(i) => _ = write!(out, "{i}"),
            J::Float(f) if f.is_nan() => out.push_str("NaN"),
            J::Float(f) if f.is_infinite() => out.push_str(if *f > 0.0 { "Infinity" } else { "-Infinity" }),
            J::Float(f) => out.push_str(&float_repr(*f)),
            J::Str(s) => write_json_str(out, s),
            J::List(l) => items(out, l, ('[', ']'), indent, level, |out, v| v.write(out, indent, level + 1)),
            J::Dict(d) => items(out, &d.0, ('{', '}'), indent, level, |out, (k, v)| {
                write_json_str(out, k);
                out.push_str(": ");
                v.write(out, indent, level + 1);
            }),
        }
    }
}

fn write_json_str(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            ' '..='~' => out.push(c),
            _ => {
                for unit in c.encode_utf16(&mut [0; 2]) {
                    _ = write!(out, "\\u{unit:04x}");
                }
            }
        }
    }
    out.push('"');
}

/// `repr(float)`
pub fn float_repr(f: f64) -> String {
    if f.is_nan() {
        return "nan".into();
    }
    if f.is_infinite() {
        return if f > 0.0 { "inf" } else { "-inf" }.into();
    }
    let text = format!("{f:e}");
    let (mantissa, exp) = text.split_once('e').unwrap_or((&text, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    if (-4..16).contains(&exp) {
        let text = format!("{f}");
        return if text.contains('.') { text } else { text + ".0" };
    }
    format!("{mantissa}e{}{:02}", if exp < 0 { '-' } else { '+' }, exp.abs())
}

pub fn str_repr(s: &str) -> String {
    let quote = if s.contains('\'') && !s.contains('"') { '"' } else { '\'' };
    let mut out = String::from(quote);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if (c as u32) < 0x20 || (0x7f..0xa0).contains(&(c as u32)) => _ = write!(out, "\\x{:02x}", c as u32),
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

/// `json.loads`. Unlike the strict parsers it accepts NaN, Infinity, and halves of surrogate pairs
pub fn loads(data: &[u8]) -> Res<J> {
    let text = std::str::from_utf8(data).map_err(|e| {
        let at = e.valid_up_to();
        Error::Value(format!("'utf-8' codec can't decode byte 0x{:02x} in position {at}: invalid start byte", data[at]))
    })?;
    let mut p = Parser { text, pos: 0, depth: 0 };
    p.spaces();
    let value = p.value()?;
    p.spaces();
    if p.pos < text.len() {
        return Err(p.error("Extra data"));
    }
    Ok(value)
}

struct Parser<'a> {
    text: &'a str,
    pos: usize,
    depth: usize,
}

impl Parser<'_> {
    fn error(&self, what: &str) -> Error {
        let before = &self.text[..self.pos];
        let line = before.matches('\n').count() + 1;
        let column = before.rsplit('\n').next().unwrap_or("").chars().count() + 1;
        Error::Value(format!("{what}: line {line} column {column} (char {})", before.chars().count()))
    }
    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.pos).copied()
    }
    fn spaces(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.pos += 1;
        }
    }
    fn word(&mut self, word: &str) -> bool {
        let found = self.text[self.pos..].starts_with(word);
        if found {
            self.pos += word.len();
        }
        found
    }

    fn value(&mut self) -> Res<J> {
        match self.peek() {
            Some(b'"') => self.string().map(J::Str),
            Some(b'{' | b'[') => {
                self.depth += 1;
                if self.depth > 500 {
                    return Err(Error::Value("maximum recursion depth exceeded".into()));
                }
                let ret = if self.peek() == Some(b'{') { self.dict() } else { self.list() };
                self.depth -= 1;
                ret
            }
            Some(b'-' | b'0'..=b'9') => {
                if self.word("-Infinity") {
                    return Ok(J::Float(f64::NEG_INFINITY));
                }
                static NUMBER: LazyLock<Regex> =
                    LazyLock::new(|| Regex::new(r"^(-?(?:0|[1-9][0-9]*))(\.[0-9]+)?([eE][-+]?[0-9]+)?").expect("regex"));
                let Some(found) = NUMBER.captures(&self.text[self.pos..]) else { return Err(self.error("Expecting value")) };
                self.pos += found[0].len();
                if found.get(2).is_none()
                    && found.get(3).is_none()
                    && let Ok(i) = found[0].parse()
                {
                    return Ok(J::Int(i));
                }
                Ok(J::Float(found[0].parse().unwrap_or(f64::NAN)))
            }
            _ if self.word("null") => Ok(J::Null),
            _ if self.word("true") => Ok(J::Bool(true)),
            _ if self.word("false") => Ok(J::Bool(false)),
            _ if self.word("NaN") => Ok(J::Float(f64::NAN)),
            _ if self.word("Infinity") => Ok(J::Float(f64::INFINITY)),
            _ => Err(self.error("Expecting value")),
        }
    }

    fn list(&mut self) -> Res<J> {
        self.pos += 1;
        let mut ret = vec![];
        self.spaces();
        if self.word("]") {
            return Ok(J::List(ret));
        }
        loop {
            self.spaces();
            ret.push(self.value()?);
            self.spaces();
            if self.word("]") {
                return Ok(J::List(ret));
            }
            if !self.word(",") {
                return Err(self.error("Expecting ',' delimiter"));
            }
        }
    }

    fn dict(&mut self) -> Res<J> {
        self.pos += 1;
        let mut ret: Vec<(String, J)> = vec![];
        let mut index = std::collections::HashMap::new();
        self.spaces();
        if self.word("}") {
            return Ok(J::Dict(Dict(ret)));
        }
        loop {
            self.spaces();
            if self.peek() != Some(b'"') {
                return Err(self.error("Expecting property name enclosed in double quotes"));
            }
            let key = self.string()?;
            self.spaces();
            if !self.word(":") {
                return Err(self.error("Expecting ':' delimiter"));
            }
            self.spaces();
            let value = self.value()?;
            match index.get(&key) {
                Some(&n) => {
                    let slot: &mut (String, J) = &mut ret[n];
                    slot.1 = value;
                }
                None => {
                    index.insert(key.clone(), ret.len());
                    ret.push((key, value));
                }
            }
            self.spaces();
            if self.word("}") {
                return Ok(J::Dict(Dict(ret)));
            }
            if !self.word(",") {
                return Err(self.error("Expecting ',' delimiter"));
            }
        }
    }

    fn hex4(&mut self) -> Res<u32> {
        let code = self.text.get(self.pos..self.pos + 4).filter(|t| t.bytes().all(|b| b.is_ascii_hexdigit()));
        let Some(code) = code.and_then(|t| u32::from_str_radix(t, 16).ok()) else { return Err(self.error("Invalid \\uXXXX escape")) };
        self.pos += 4;
        Ok(code)
    }

    fn string(&mut self) -> Res<String> {
        let begin = self.pos;
        self.pos += 1;
        let mut out = String::new();
        loop {
            let rest = &self.text[self.pos..];
            let Some(end) = rest.find(|c: char| c == '"' || c == '\\' || c < ' ') else {
                self.pos = begin;
                return Err(self.error("Unterminated string starting at"));
            };
            out.push_str(&rest[..end]);
            self.pos += end;
            match rest.as_bytes()[end] {
                b'"' => {
                    self.pos += 1;
                    return Ok(out);
                }
                b'\\' => {
                    self.pos += 1;
                    let Some(c) = self.peek() else { return Err(self.error("Unterminated string starting at")) };
                    if !c.is_ascii() {
                        return Err(self.error("Invalid \\escape"));
                    }
                    self.pos += 1;
                    match c {
                        b'"' | b'\\' | b'/' => out.push(c as char),
                        b'b' => out.push('\u{8}'),
                        b'f' => out.push('\u{c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let mut code = self.hex4()?;
                            if (0xD800..0xDC00).contains(&code) && self.text[self.pos..].starts_with("\\u") {
                                let after = self.pos;
                                self.pos += 2;
                                let low = self.hex4()?;
                                if (0xDC00..0xE000).contains(&low) {
                                    code = 0x10000 + ((code - 0xD800) << 10) + (low - 0xDC00);
                                } else {
                                    self.pos = after;
                                }
                            }
                            out.push(char::from_u32(code).unwrap_or(SURROGATE));
                        }
                        _ => return Err(self.error("Invalid \\escape")),
                    }
                }
                _ => return Err(self.error("Invalid control character at")),
            }
        }
    }
}

/// PostgreSQL can't store NUL characters and halves of surrogate pairs, which a JSON can have
pub fn storable(text: &str) -> String {
    text.replace('\0', "").replace(SURROGATE, "?")
}

pub fn is_storable(text: &str) -> bool {
    !text.contains(['\0', SURROGATE])
}

/// The first characters, like `text[:count]`
pub fn cut(text: &str, count: usize) -> &str {
    text.char_indices().nth(count).map_or(text, |(n, _)| &text[..n])
}

pub fn len(text: &str) -> usize {
    text.chars().count()
}

/// `int(text)`
pub fn parse_int(text: &str) -> Option<i64> {
    let text = text.trim();
    let digits = text.strip_prefix(['+', '-']).unwrap_or(text);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let max = if text.starts_with('-') { i64::MIN } else { i64::MAX };
    Some(text.strip_prefix('+').unwrap_or(text).parse().unwrap_or(max))
}

/// `float(text)`
pub fn parse_float(text: &str) -> Option<f64> {
    let text = text.trim();
    if text.is_empty() { None } else { text.parse().ok() }
}

pub fn valid_uuid(text: &str) -> Option<Uuid> {
    let lower = text.to_lowercase();
    Uuid::try_parse(&lower).filter(|u| u.to_string() == lower)
}

// Numbers ###

/// `round(value)`, the halves go to the even numbers
pub fn round_int(value: f64) -> i128 {
    value.round_ties_even() as i128
}

/// `round(value, digits)`
pub fn round_to(value: f64, digits: usize) -> f64 {
    if value.is_finite() { format!("{value:.digits$}").parse().unwrap_or(value) } else { value }
}

/// Three significant digits: 12.3456 -> 12.3
pub fn round_float(value: f64) -> J {
    let abs = value.abs();
    if abs > 100.0 {
        return if abs.is_finite() { J::Int(round_int(value)) } else { J::Float(value) };
    }
    if abs < 0.000_000_01 {
        return J::Int(0);
    }
    let (mut thr, mut prec) = (100.0, 0);
    while abs < thr {
        prec += 1;
        thr /= 10.0;
    }
    J::Float(round_to(value, prec))
}

/// 12345678 -> '12.3M'
pub fn float_to_human(value: f64) -> J {
    let abs = value.abs();
    if abs < 1e3 || !abs.is_finite() {
        return round_float(value);
    }
    let (div, suffix) = if abs >= 1e9 {
        (1e9, "G")
    } else if abs >= 1e6 {
        (1e6, "M")
    } else {
        (1e3, "K")
    };
    J::Str(round_float(value / div).to_text() + suffix)
}

pub fn number(value: &J) -> f64 {
    match value {
        J::Int(i) => *i as f64,
        J::Float(f) => *f,
        J::Bool(true) => 1.0,
        _ => 0.0,
    }
}

// Datetimes ###

static TIME_ZONE: OnceLock<Tz> = OnceLock::new();

pub fn set_time_zone(name: &str) -> anyhow::Result<()> {
    let tz: Tz = name.parse().map_err(|_| anyhow::anyhow!("unknown time zone '{name}'"))?;
    _ = TIME_ZONE.set(tz);
    Ok(())
}

pub fn time_zone() -> &'static Tz {
    TIME_ZONE.get().unwrap_or(&Tz::UTC)
}

pub fn local(time: &Time) -> DateTime<Tz> {
    time.with_timezone(time_zone())
}

/// The beginning of a day of the time zone of the server
pub fn day_begin(day: NaiveDate) -> Time {
    let tz = TIME_ZONE.get().unwrap_or(&Tz::UTC);
    let midnight = day.and_time(chrono::NaiveTime::MIN);
    (0..3)
        .find_map(|hour| tz.from_local_datetime(&(midnight + Duration::hours(hour))).earliest())
        .map_or(midnight.and_utc(), |t| t.to_utc())
        .into()
}

pub fn now() -> Time {
    Time::now()
}

fn offset(time: &DateTime<Tz>) -> String {
    let text = time.format("%:z").to_string();
    if text == "+00:00" { "Z".into() } else { text }
}

/// How the serializers of DRF write a datetime
pub fn time_drf(time: &Time) -> J {
    let time = local(time);
    let micros = time.nanosecond() / 1000;
    let fraction = if micros > 0 { format!(".{micros:06}") } else { String::new() };
    J::Str(format!("{}{fraction}{}", time.format("%Y-%m-%dT%H:%M:%S"), offset(&time)))
}

/// How the JSON encoder of Django writes a datetime
pub fn time_json(time: &Time) -> J {
    let micros = time.nanosecond() / 1000;
    let fraction = if micros > 0 { format!(".{:03}", micros / 1000) } else { String::new() };
    J::Str(format!("{}{fraction}Z", time.format("%Y-%m-%dT%H:%M:%S")))
}

/// `datetime.isoformat(sep)`, in UTC
pub fn time_iso(time: &Time, sep: char) -> String {
    let micros = time.nanosecond() / 1000;
    let fraction = if micros > 0 { format!(".{micros:06}") } else { String::new() };
    format!("{}{sep}{}{fraction}+00:00", time.format("%Y-%m-%d"), time.format("%H:%M:%S"))
}

pub enum Parsed {
    Aware(DateTime<FixedOffset>),
    Naive(NaiveDateTime),
}

/// `parse_datetime` of Django: None if it does not look like a datetime, an error if it does and has a wrong number
pub fn parse_datetime(text: &str) -> Result<Option<Parsed>, String> {
    static TIME: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"^(?:(\d{4})-(\d{1,2})-(\d{1,2})|(\d{4})(\d{2})(\d{2}))",
            r"(?:.(\d{1,2})(?::?(\d{1,2})(?::?(\d{1,2})(?:[.,](\d+))?)?)?\s*(Z|[+-]\d{2}(?::?\d{2}(?::?\d{2})?)?)?)?$"
        ))
        .expect("regex")
    });
    let Some(m) = TIME.captures(text) else { return Ok(None) };
    let get = |n: usize| m.get(n).and_then(|g| g.as_str().parse::<u32>().ok());
    let part = |a: usize, b: usize| get(a).or_else(|| get(b)).unwrap_or(0);
    let micros = m.get(10).map_or(0, |g| format!("{:0<6}", cut(g.as_str(), 6)).parse().unwrap_or(0));
    let date = NaiveDate::from_ymd_opt(part(1, 4) as i32, part(2, 5), part(3, 6)).filter(|d| d.year() >= 1);
    let Some(date) = date else { return Err("day is out of range for month".into()) };
    let time = date.and_hms_micro_opt(get(7).unwrap_or(0), get(8).unwrap_or(0), get(9).unwrap_or(0), micros);
    let Some(time) = time else { return Err("hour must be in 0..23".into()) };
    let Some(zone) = m.get(11) else { return Ok(Some(Parsed::Naive(time))) };
    let digits: String = zone.as_str().chars().filter(char::is_ascii_digit).collect();
    let num = |n: usize| digits.get(n..n + 2).and_then(|d| d.parse::<i32>().ok()).unwrap_or(0);
    let secs = (num(0) * 3600 + num(2) * 60 + num(4)) * if zone.as_str().starts_with('-') { -1 } else { 1 };
    let aware = FixedOffset::east_opt(secs).and_then(|z| z.from_local_datetime(&time).single());
    aware.map(|t| Some(Parsed::Aware(t))).ok_or_else(|| "offset must be a timedelta strictly between -24 and 24 hours".into())
}

// Durations ###
// A column of the type `interval` is read and written as a text. SQLite has microseconds there

pub fn parse_interval(text: &str) -> Duration {
    if let Ok(micros) = text.parse() {
        return Duration::microseconds(micros);
    }
    let mut ret = Duration::zero();
    let mut parts = text.split_whitespace().peekable();
    while let Some(part) = parts.next() {
        if part.contains(':') {
            let negative = part.starts_with('-');
            let mut micros = 0i64;
            for (n, value) in part.trim_start_matches(['-', '+']).split(':').enumerate() {
                let value: f64 = value.parse().unwrap_or(0.0);
                micros += (value * 1e6).round() as i64 * [3600, 60, 1].get(n).copied().unwrap_or(0);
            }
            ret += Duration::microseconds(if negative { -micros } else { micros });
        } else {
            let count: i64 = part.parse().unwrap_or(0);
            let days = match parts.next().unwrap_or("") {
                unit if unit.starts_with("day") => 1,
                unit if unit.starts_with("mon") => 30,
                unit if unit.starts_with("year") => 365,
                _ => 0,
            };
            ret += Duration::days(count * days);
        }
    }
    ret
}

/// (days, seconds, microseconds) like in `datetime.timedelta`: only the days can be negative
pub fn timedelta(duration: &Duration) -> (i64, i64, i64) {
    let micros = duration.num_microseconds().unwrap_or(0);
    const DAY: i64 = 86400 * 1_000_000;
    let rest = micros.rem_euclid(DAY);
    (micros.div_euclid(DAY), rest / 1_000_000, rest % 1_000_000)
}

pub fn interval(duration: &Duration) -> String {
    if crate::dbtypes::is_sqlite() {
        return duration.num_microseconds().unwrap_or(0).to_string();
    }
    let (days, secs, micros) = timedelta(duration);
    format!("{days} days {secs}.{micros:06} seconds")
}

pub fn seconds(duration: &Duration) -> f64 {
    duration.num_microseconds().unwrap_or(0) as f64 / 1e6
}

/// How DRF writes a duration
pub fn duration_string(duration: &Duration) -> String {
    let (days, secs, micros) = timedelta(duration);
    let mut ret = if days != 0 { format!("{days} ") } else { String::new() };
    _ = write!(ret, "{:02}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60);
    if micros > 0 {
        _ = write!(ret, ".{micros:06}");
    }
    ret
}

// PTJson ###

/// Reads the fields of a JSON object that a client sends. `strict` is false for the readers that ignore the errors
pub struct PtJson<'a> {
    pub data: &'a Dict,
    pub name: String,
    pub strict: bool,
}

impl<'a> PtJson<'a> {
    pub fn new(data: &'a Dict, name: &str) -> Self {
        PtJson { data, name: name.into(), strict: true }
    }

    fn fail(&self, message: String) -> Res<()> {
        if self.strict { Err(Error::Suspicious(message)) } else { Ok(()) }
    }

    /// None if the key is absent, or has one of the texts that mean it
    fn known(&self, key: &str) -> Option<&'a J> {
        self.data.get(key).filter(|v| !matches!(v, J::Null) && !matches!(v, J::Str(s) if s == "null" || s == "None"))
    }

    fn convert<T>(&self, key: &str, kind: &str, cb: impl Fn(&J) -> Result<T, Option<String>>) -> Res<Option<T>> {
        let Some(v) = self.known(key) else { return Ok(None) };
        match cb(v) {
            Ok(v) => Ok(Some(v)),
            Err(None) => {
                let t = v.type_name();
                self.fail(format!("{}: key '{key}' type must be '{kind}', got '<class '{t}'>'", self.name))?;
                Ok(None)
            }
            Err(Some(_)) => {
                let (value, t) = (v.to_text(), v.type_name());
                self.fail(format!(
                    "{}: fetching '{key}' key of type '{kind}', got unexpected: {value} (of type '<class '{t}'>')",
                    self.name
                ))?;
                Ok(None)
            }
        }
    }

    pub fn not_found<T>(&self, key: &str) -> Res<T> {
        Err(Error::Suspicious(format!("{}: key '{key}' is not found", self.name)))
    }

    pub fn float(&self, key: &str) -> Res<Option<f64>> {
        self.convert(key, "float", |v| match v {
            J::Int(_) | J::Float(_) | J::Bool(_) => Ok(number(v)),
            J::Str(s) => parse_float(s).ok_or_else(|| Some(String::new())),
            _ => Err(None),
        })
    }

    pub fn int(&self, key: &str) -> Res<Option<i64>> {
        self.convert(key, "integer", |v| match v {
            J::Int(i) => Ok(i64::try_from(*i).unwrap_or(i64::MAX)),
            J::Bool(b) => Ok((*b).into()),
            J::Float(f) if f.is_finite() => Ok(f.trunc() as i64),
            J::Float(_) => Err(Some(String::new())),
            J::Str(s) => parse_int(s).ok_or_else(|| Some(String::new())),
            _ => Err(None),
        })
    }

    pub fn str(&self, key: &str) -> String {
        self.known(key).map(J::to_text).unwrap_or_default()
    }

    pub fn str_or(&self, key: &str, default: &str) -> String {
        self.known(key).map_or_else(|| default.to_owned(), J::to_text)
    }

    pub fn required_str(&self, key: &str) -> Res<String> {
        let ret = self.str(key);
        if ret.is_empty() { self.not_found(key) } else { Ok(ret) }
    }

    pub fn bool(&self, key: &str) -> Option<bool> {
        self.known(key).map(|v| match v {
            J::Bool(b) => *b,
            J::Int(i) => *i == 1,
            J::Float(f) => *f == 1.0,
            J::Str(s) => matches!(s.as_str(), "True" | "true" | "Yes" | "yes" | "y"),
            _ => false,
        })
    }

    /// None if the field is absent, or is not a datetime at all
    pub fn datetime(&self, key: &str) -> Res<Option<Parsed>> {
        let ret = self.convert(key, "datetime", |v| match v {
            J::Str(s) => parse_datetime(s).map_err(Some),
            _ => Err(None),
        })?;
        Ok(ret.flatten())
    }

    /// A datetime without a time zone can't be compared with the others
    pub fn datetime_tz(&self, key: &str) -> Res<Option<Time>> {
        match self.datetime(key)? {
            None => Ok(None),
            Some(Parsed::Aware(t)) => Ok(Some(t.into())),
            Some(Parsed::Naive(t)) => {
                self.fail(format!("{}: '{key}' datetime object must include timezone: {t}", self.name))?;
                Ok(Some(t.and_utc().into()))
            }
        }
    }

    /// A list, or a text with a JSON
    fn structure(&self, key: &str, is_known: fn(&J) -> bool) -> Res<Option<J>> {
        match self.data.get(key) {
            None | Some(J::Null) => Ok(None),
            Some(v) if is_known(v) => Ok(Some(v.clone())),
            Some(_) => self.convert(key, "json", |v| match v {
                J::Str(s) => loads(s.as_bytes()).map_err(|_| Some(String::new())),
                _ => Err(None),
            }),
        }
    }

    pub fn list(&self, key: &str) -> Res<Option<J>> {
        self.structure(key, |v| matches!(v, J::List(_)))
    }

    pub fn dict(&self, key: &str) -> Res<J> {
        Ok(self.structure(key, |v| matches!(v, J::Dict(_)))?.unwrap_or(J::Dict(Dict::default())))
    }

    /// A list of json objects
    pub fn objects(&self, key: &str) -> Res<Vec<Dict>> {
        let ret = match self.list(key)? {
            None => return Ok(vec![]),
            Some(J::List(l)) => l.into_iter().map(|i| if let J::Dict(d) = i { Some(d) } else { None }).collect::<Option<Vec<_>>>(),
            Some(_) => None,
        };
        ret.ok_or_else(|| Error::Suspicious(format!("{}: '{key}' must be a list of objects", self.name)))
    }

    /// A list of numbers. NaN and Infinity are not numbers: they can't be shown and compared
    pub fn numbers(&self, key: &str, require: bool) -> Res<Vec<J>> {
        let list = self.list(key)?;
        if require && self.data.get(key).is_none_or(J::is_null) {
            return self.not_found(key);
        }
        match list {
            None => Ok(vec![]),
            Some(J::List(l)) if l.iter().all(|i| matches!(i, J::Int(_) | J::Float(_)) && number(i).abs() <= 1e100) => {
                if l.is_empty() && require { self.not_found(key) } else { Ok(l) }
            }
            Some(_) => Err(Error::Suspicious(format!("{}: '{key}' must be a list of numbers", self.name))),
        }
    }

    pub fn uuid(&self, key: &str) -> Res<Option<Uuid>> {
        let text = self.str(key).to_lowercase();
        if text.is_empty() {
            return Ok(None);
        }
        match valid_uuid(&text) {
            Some(u) => Ok(Some(u)),
            None => Err(Error::Suspicious(format!("{}: '{key}' key value '{text}' is not a valid UUID1", self.name))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(json: &str) -> String {
        loads(json.as_bytes()).map_or_else(|e| e.to_string(), |v| v.dumps())
    }

    #[test]
    fn json_is_like_in_python() {
        assert_eq!(
            text(r#" {"a": [1, 1.0, -0.0, 1e16, 1e-5, 1E400, NaN], "b": "é\n\u0000", "a2": {}} "#),
            r#"{"a": [1, 1.0, -0.0, 1e+16, 1e-05, Infinity, NaN], "b": "\u00e9\n\u0000", "a2": {}}"#
        );
        assert_eq!(text(r#""\ud83d\ude00""#), r#""\ud83d\ude00""#);
        assert_eq!(storable(loads(br#""a\ud83db\u0000""#).unwrap().as_str().unwrap()), "a?b");
        assert_eq!(text("{\"a\": 1, \"a\": 2}"), "{\"a\": 2}");
        assert_eq!(text("[1,]"), "Expecting value: line 1 column 4 (char 3)");
        assert_eq!(text("not json"), "Expecting value: line 1 column 1 (char 0)");
        assert_eq!(text("1 2"), "Extra data: line 1 column 3 (char 2)");
        assert!(loads(b"\xff").is_err());
        assert!(loads("[".repeat(100_000).as_bytes()).is_err());
    }

    #[test]
    fn repr_is_like_in_python() {
        let value = loads(br#"[1, 2.5, 100000000000000000000.0, "it's", "\"'", null, true, {"a": "b"}]"#).unwrap();
        assert_eq!(value.repr(), r#"[1, 2.5, 1e+20, "it's", '"\'', None, True, {'a': 'b'}]"#);
    }

    #[test]
    fn numbers_for_people() {
        for (value, expected) in [
            (0.0, "0"),
            (1.0, "1.0"),
            (12.345, "12.3"),
            (0.012345, "0.0123"),
            (100.0, "100.0"),
            (100.5, "100"),
            (999.0, "999"),
            (1000.0, "1.0K"),
            (123456.0, "123K"),
            (1234567.0, "1.23M"),
            (-2.5e9, "-2.5G"),
        ] {
            assert_eq!(float_to_human(value).to_text(), expected, "{value}");
        }
        assert_eq!(round_int(2.5), 2);
        assert_eq!(round_int(-3.5), -4);
    }

    #[test]
    fn datetimes() {
        let parse = |t: &str| match parse_datetime(t) {
            Ok(Some(Parsed::Aware(t))) => time_iso(&t.into(), 'T'),
            Ok(Some(Parsed::Naive(t))) => t.to_string(),
            Ok(None) => "none".into(),
            Err(_) => "error".into(),
        };
        assert_eq!(parse("2024-04-30T10:00:00+02:00"), "2024-04-30T08:00:00+00:00");
        assert_eq!(parse("2024-04-30 10:00:00.5Z"), "2024-04-30T10:00:00.500000+00:00");
        assert_eq!(parse("2024-04-30T10:00:00"), "2024-04-30 10:00:00");
        assert_eq!(parse("2024-04-31T10:00:00Z"), "error");
        assert_eq!(parse("yesterday"), "none");
        let time = chrono::Utc.timestamp_opt(0, 123_456_000).unwrap().into();
        assert_eq!(
            (time_drf(&time).to_text(), time_json(&time).to_text()),
            ("1970-01-01T00:00:00.123456Z".into(), "1970-01-01T00:00:00.123Z".into())
        );
    }

    #[test]
    fn intervals() {
        for (text, micros) in [
            ("01:00:00", 3_600_000_000),
            ("1 day 00:00:01.5", 86_401_500_000),
            ("-1 days +23:59:59", -1_000_000),
            ("-00:00:01", -1_000_000),
        ] {
            assert_eq!(parse_interval(text).num_microseconds(), Some(micros), "{text}");
        }
        assert_eq!(interval(&Duration::seconds(-1)), "-1 days 86399.000000 seconds");
        assert_eq!(duration_string(&Duration::seconds(90061)), "1 01:01:01");
    }
}
