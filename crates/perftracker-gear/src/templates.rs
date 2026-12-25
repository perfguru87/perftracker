//! The pages that the server renders. They were made from the templates of PerfTracker 0.5
use chrono::{Datelike, Months, NaiveDate, Timelike};
use minijinja::value::Value;
use minijinja::{AutoEscape, Environment, Output, State, UndefinedBehavior};

use crate::error::{Error, Res};
use crate::limits::heavy;
use crate::py::{self, J, Time};

pub struct Templates(Environment<'static>);

/// The same characters as in Django, so '/' stays readable
fn escape(text: &str) -> String {
    let mut ret = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => ret.push_str("&amp;"),
            '<' => ret.push_str("&lt;"),
            '>' => ret.push_str("&gt;"),
            '"' => ret.push_str("&quot;"),
            '\'' => ret.push_str("&#x27;"),
            c => ret.push(c),
        }
    }
    ret
}

fn write(out: &mut Output, state: &State, value: &Value) -> Result<(), minijinja::Error> {
    if value.is_undefined() || value.is_none() {
        return Ok(());
    }
    if value.is_safe() || matches!(state.auto_escape(), AutoEscape::None) {
        write!(out, "{value}")?;
    } else {
        out.write_str(&escape(&value.to_string()))?;
    }
    Ok(())
}

impl Templates {
    pub fn new() -> anyhow::Result<Self> {
        let mut env = Environment::new();
        env.set_undefined_behavior(UndefinedBehavior::Chainable);
        env.set_formatter(write);
        env.add_filter("plural", |n: i64| if n == 1 { "" } else { "s" });
        env.add_template("_base.html", include_str!("../templates/_base.html"))?;
        env.add_template("admin/base.html", include_str!("../templates/admin/base.html"))?;
        env.add_template("admin/index.html", include_str!("../templates/admin/index.html"))?;
        env.add_template("admin/login.html", include_str!("../templates/admin/login.html"))?;
        env.add_template("admin/change_list.html", include_str!("../templates/admin/change_list.html"))?;
        env.add_template("admin/change_form.html", include_str!("../templates/admin/change_form.html"))?;
        env.add_template("admin/delete_confirmation.html", include_str!("../templates/admin/delete_confirmation.html"))?;
        env.add_template("admin/object_history.html", include_str!("../templates/admin/object_history.html"))?;
        env.add_template("admin/message.html", include_str!("../templates/admin/message.html"))?;
        env.add_template("_nav.html", include_str!("../templates/_nav.html"))?;
        env.add_template("404.html", include_str!("../templates/404.html"))?;
        env.add_template("home.html", include_str!("../templates/home.html"))?;
        env.add_template("page.html", include_str!("../templates/page.html"))?;
        env.add_template("regression_all.html", include_str!("../templates/regression_all.html"))?;
        env.add_template("regression_id.html", include_str!("../templates/regression_id.html"))?;
        env.add_template("test_endpoint.html", include_str!("../templates/test_endpoint.html"))?;
        Ok(Templates(env))
    }

    /// The names that end with `_json` are the scripts made by `script()`, all other texts are escaped
    pub fn render(&self, name: &str, params: &J) -> Res<String> {
        let render = || self.0.get_template(name)?.render(value(params));
        heavy(render).map_err(|e| Error::Internal(anyhow::Error::new(e).context(format!("can't render {name}"))))
    }
}

fn value(j: &J) -> Value {
    match j {
        J::Dict(d) => {
            d.0.iter()
                .map(|(k, v)| match v {
                    J::Str(s) if k.ends_with("_json") => (k.as_str(), Value::from_safe_string(s.clone())),
                    v => (k.as_str(), value(v)),
                })
                .collect()
        }
        J::List(l) => l.iter().map(value).collect::<Vec<_>>().into(),
        J::Null => Value::from(()),
        J::Bool(b) => (*b).into(),
        J::Int(i) => i64::try_from(*i).unwrap_or(i64::MAX).into(),
        J::Float(f) => (*f).into(),
        J::Str(s) => s.as_str().into(),
    }
}

/// JSON that is safe inside of `<script>`
pub fn script(value: &J) -> String {
    value.dumps().replace('<', "\\u003C").replace('>', "\\u003E").replace('&', "\\u0026").replace('\'', "\\u0027")
}

/// `timesince` of Django: '2 weeks, 3 days'
pub fn since(time: Option<&Time>) -> String {
    time.map_or_else(String::new, |t| time_between(t, &py::now()))
}

fn time_between(from: &Time, now: &Time) -> String {
    const NBSP: char = '\u{a0}';
    let zero = format!("0{NBSP}minutes");
    if (*now - *from).num_seconds() <= 0 {
        return zero;
    }
    let mut months = (now.year() - from.year()) * 12 + now.month() as i32 - from.month() as i32;
    if (from.day(), from.time()) > (now.day(), now.time()) {
        months -= 1;
    }
    let months = months.max(0) as u32;
    let mut start = from.checked_add_months(Months::new(months)).unwrap_or(**from);
    if months > 0 && (start.month(), start.day()) == (2, 29) {
        start -= chrono::Duration::days(1); // for Django February always has 28 days
    }
    let mut rest = (**now - start).num_seconds();
    let mut parts = vec![("year", i64::from(months / 12)), ("month", i64::from(months % 12))];
    for (name, secs) in [("week", 7 * 86400), ("day", 86400), ("hour", 3600), ("minute", 60)] {
        parts.push((name, rest / secs));
        rest %= secs;
    }
    let shown: Vec<String> = parts
        .iter()
        .skip_while(|p| p.1 == 0)
        .take(2)
        .take_while(|p| p.1 != 0)
        .map(|(name, n)| format!("{n}{NBSP}{name}{}", if *n == 1 { "" } else { "s" }))
        .collect();
    if shown.is_empty() { zero } else { shown.join(", ") }
}

/// 'April 30, 2024, 10:05 a.m.'
pub fn full_date(time: &Time) -> String {
    const MONTHS: [&str; 12] = ["Jan.", "Feb.", "March", "April", "May", "June", "July", "Aug.", "Sept.", "Oct.", "Nov.", "Dec."];
    let t = py::local(time);
    let clock = match (t.hour(), t.minute()) {
        (0, 0) => "midnight".into(),
        (12, 0) => "noon".into(),
        (h, m) => {
            let minutes = if m == 0 { String::new() } else { format!(":{m:02}") };
            format!("{}{minutes} {}", (h + 11) % 12 + 1, if h < 12 { "a.m." } else { "p.m." })
        }
    };
    format!("{} {}, {}, {clock}", MONTHS[t.month0() as usize], t.day(), t.year())
}

/// '5 Jan'
pub fn short_day(day: &NaiveDate) -> String {
    day.format("%-d %b").to_string()
}

/// `pt_dur2str()`: '2 days 03:15'
pub fn duration(duration: &chrono::Duration) -> String {
    let (days, secs, _) = py::timedelta(duration);
    let clock = format!("{:02}:{:02}", secs / 3600, secs / 60 % 60);
    match days {
        1 => format!("1 day {clock}"),
        2.. => format!("{days} days {clock}"),
        _ => clock,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::obj;

    fn time(text: &str) -> Time {
        text.parse::<chrono::DateTime<chrono::Utc>>().unwrap().into()
    }

    #[test]
    fn times() {
        let since = |a: &str, b: &str| time_between(&time(a), &time(b)).replace('\u{a0}', " ");
        assert_eq!(since("2024-01-01T00:00:00Z", "2024-01-01T00:00:59Z"), "0 minutes");
        assert_eq!(since("2024-01-02T00:00:00Z", "2024-01-01T00:00:59Z"), "0 minutes");
        assert_eq!(since("2024-01-01T00:00:00Z", "2024-01-18T05:00:00Z"), "2 weeks, 3 days");
        assert_eq!(since("2024-01-01T00:00:00Z", "2024-01-15T05:00:00Z"), "2 weeks");
        assert_eq!(since("2013-02-10T00:00:00Z", "2014-03-10T00:00:00Z"), "1 year, 1 month");
        assert_eq!(since("2024-01-31T00:00:00Z", "2024-03-01T00:01:00Z"), "1 month");
        assert_eq!(since("2024-01-31T00:00:00Z", "2024-03-07T00:01:00Z"), "1 month, 1 week");
        assert_eq!(full_date(&time("2024-09-05T00:00:00Z")), "Sept. 5, 2024, midnight");
        assert_eq!(full_date(&time("2024-04-30T13:05:00Z")), "April 30, 2024, 1:05 p.m.");
    }

    #[test]
    fn everything_is_escaped() {
        let t = Templates::new().unwrap();
        let bad = "</script>'\"<img>";
        let boot = script(&obj! {"title" => bad});
        assert!(!boot.contains('<'));
        let page = t
            .render(
                "page.html",
                &obj! {"boot" => obj! {"id" => 5, "title" => bad}, "boot_json" => boot.clone(), "screens" => J::List(vec![])},
            )
            .unwrap();
        assert!(!page.contains("<img>") && page.contains(&boot) && page.contains("&lt;/script&gt;&#x27;&quot;&lt;img&gt;"));
        let empty = || J::List(vec![]);
        let home = obj! {"running" => empty(), "regressions" => empty(), "degraded_regressions" => empty(), "activity" => empty()};
        for name in ["404.html", "home.html", "regression_all.html", "regression_id.html", "test_endpoint.html"] {
            t.render(name, &obj! {"title" => "a", "jobs" => empty(), "screens" => empty(), "home" => home.clone(), "obj" => obj! {"id" => 1, "title" => bad}}).unwrap();
        }
    }
}
