//! How the values of a chart should change along its X axis, see `expected` of a test. The suite says only the shape, and
//! the level and the slope come from the points. Medians are used for that, so that some bad points do not move the
//! allowed zone to themselves
use std::sync::LazyLock;

use regex::Regex;

use crate::error::{Res, suspicious};
use crate::obj;
use crate::py::{self, J};

const MAX_THRESHOLD: f64 = 1000.0;
const MAX_SPEEDUP: f64 = 1_000_000.0;
/// In `speedup` of a test
const MAX_LINES: usize = 100;
/// In %, for the shapes. A limit is exact by default
const THRESHOLD: f64 = 20.0;
/// The most points for the fit, it compares all pairs of them
const MAX_FIT: usize = 200;
/// The places for the end of the flat part between two points
const KNEES: usize = 4;

static LIMIT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(below|above)-(-?\d+(?:\.\d+)?)$").expect("regex"));

#[derive(Debug, Clone, Copy, PartialEq)]
enum Growth {
    Flat,
    Linear,
    /// Flat in the beginning, then linear
    Stick,
    Zero,
    Below(f64),
    Above(f64),
}

impl Growth {
    fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "flat" => Growth::Flat,
            "linear-growing" => Growth::Linear,
            "linear-stick" => Growth::Stick,
            "zero" => Growth::Zero,
            _ => {
                let found = LIMIT.captures(name)?;
                let limit = py::parse_float(&found[2]).filter(|l| l.is_finite())?;
                if &found[1] == "below" { Growth::Below(limit) } else { Growth::Above(limit) }
            }
        })
    }
    fn threshold(self) -> f64 {
        if matches!(self, Growth::Flat | Growth::Linear | Growth::Stick) { THRESHOLD } else { 0.0 }
    }
}

/// What a suite says about the values of a chart. The growth is empty if it expects nothing
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Expected {
    pub growth: String,
    pub threshold: Option<f64>,
    /// A point that is better than the zone is out of it too
    pub strict: bool,
}

/// `{"growth": "flat", "threshold": 10, "strict": true}`. Only the growth is required
pub fn parse(tag: &str, expected: Option<&J>) -> Res<Expected> {
    let Some(expected) = expected.filter(|e| e.is_true()) else { return Ok(Expected::default()) };
    let Some(name) = expected.get("growth").as_str().filter(|n| n.len() <= 64 && Growth::parse(n).is_some()) else {
        return suspicious(format!(
            "{tag}: 'expected' must be like {{'growth': 'flat', 'threshold': 20}}, where the growth is flat, linear-growing, \
             linear-stick, zero, below-X or above-X"
        ));
    };
    let threshold = match expected.get("threshold") {
        J::Null => None,
        value @ (J::Int(_) | J::Float(_)) if (0.0..=MAX_THRESHOLD).contains(&py::number(value)) => Some(py::number(value)),
        _ => return suspicious(format!("{tag}: 'threshold' must be a number of percents from 0 to {MAX_THRESHOLD}")),
    };
    let strict = match expected.get("strict") {
        J::Null => false,
        J::Bool(strict) => *strict,
        _ => return suspicious(format!("{tag}: 'strict' must be true or false")),
    };
    Ok(Expected { growth: name.to_owned(), threshold, strict })
}

/// The same object as `parse()` takes
pub fn json(name: &str, threshold: Option<f64>, strict: bool) -> J {
    if name.is_empty() {
        J::Null
    } else if strict {
        obj! {"growth" => name, "threshold" => threshold, "strict" => true}
    } else {
        obj! {"growth" => name, "threshold" => threshold}
    }
}

fn median(mut a: Vec<f64>) -> f64 {
    a.sort_by(f64::total_cmp);
    let half = a.len() / 2;
    if a.is_empty() {
        0.0
    } else if a.len() % 2 == 1 {
        a[half]
    } else {
        f64::midpoint(a[half - 1], a[half])
    }
}

type Points = [(f64, f64)];

/// Y = k * X + c by the medians of Theil and Sen. A falling line becomes flat
fn line(points: &Points) -> (f64, f64) {
    let pairs = points.iter().enumerate().flat_map(|(n, a)| points[n + 1..].iter().map(move |b| (a, b)));
    let slope = median(pairs.filter(|(a, b)| a.0 != b.0).map(|(a, b)| (b.1 - a.1) / (b.0 - a.0)).collect()).max(0.0);
    (slope, median(points.iter().map(|p| p.1 - slope * p.0).collect()))
}

/// (the end of the flat part, its level, the slope after it): the ones with the smallest distance to the points
fn stick(points: &Points) -> (f64, f64, f64) {
    let last = points[points.len() - 1].0;
    let flat = median(points.iter().map(|p| p.1).collect());
    let distance =
        |knee: f64, level: f64, slope: f64| -> f64 { points.iter().map(|p| (p.1 - level - slope * (p.0 - knee).max(0.0)).abs()).sum() };
    let mut best = (distance(last, flat, 0.0), (last, flat, 0.0));
    for pair in points.windows(2) {
        let level = median(points.iter().filter(|p| p.0 <= pair[0].0).map(|p| p.1).collect());
        for part in 0..KNEES {
            let knee = pair[0].0 + (pair[1].0 - pair[0].0) * part as f64 / KNEES as f64;
            let slope = median(points.iter().filter(|p| p.0 > knee).map(|p| (p.1 - level) / (p.0 - knee)).collect()).max(0.0);
            let found = distance(knee, level, slope);
            if found < best.0 {
                best = (found, (knee, level, slope));
            }
        }
    }
    best.1
}

/// Which points out of the zone are bad
#[derive(Debug, Clone, Copy, PartialEq)]
enum Bad {
    Lower,
    Higher,
    Both,
}

impl Bad {
    /// A shape is fine if a result is better than expected, unless the suite is strict. A limit says itself which side is bad
    fn of(growth: Growth, less_better: bool, strict: bool) -> Self {
        match growth {
            Growth::Flat | Growth::Linear | Growth::Stick if !strict => {
                if less_better {
                    Bad::Higher
                } else {
                    Bad::Lower
                }
            }
            _ => Bad::Both,
        }
    }
}

/// The allowed values at each point of the X axis, and the numbers of the points that are out of them
#[derive(Debug, PartialEq)]
pub struct Zone {
    /// None: there is no limit on this side
    low: Vec<Option<f64>>,
    high: Vec<Option<f64>>,
    out: Vec<usize>,
}

/// `numbers` are the values of the X axis if it has any, `scores` are the results of one line. None is a point without
/// a result, for example of a failed test: it has an error, and that is another kind of a problem
fn zone(growth: Growth, threshold: f64, bad: Bad, numbers: Option<&[f64]>, scores: &[Option<f64>]) -> Zone {
    let x = |n: usize| numbers.map_or(n as f64, |a| a[n]);
    let part = threshold / 100.0;
    let known: Vec<(f64, f64)> = scores.iter().enumerate().filter_map(|(n, s)| Some((x(n), (*s)?))).collect();
    let known: Vec<_> = known.iter().step_by(known.len().div_ceil(MAX_FIT).max(1)).copied().collect();
    let around = |fit: &dyn Fn(f64) -> f64| {
        let fits: Vec<f64> = (0..scores.len()).map(|n| fit(x(n))).collect();
        // A line that crosses zero must not have a zone without any height there
        let least = known.iter().map(|p| fit(p.0).abs()).fold(0.0, f64::max) / 10.0;
        let side = |sign: f64| fits.iter().map(|f| Some(f + sign * f.abs().max(least) * part)).collect::<Vec<_>>();
        (side(-1.0), side(1.0))
    };
    let all = |limit: Option<f64>| vec![limit; scores.len()];
    let (low, high) = match growth {
        _ if known.is_empty() => (all(None), all(None)),
        Growth::Flat => {
            let level = median(known.iter().map(|p| p.1).collect());
            around(&|_| level)
        }
        Growth::Linear => {
            let (slope, start) = line(&known);
            around(&|x| slope * x + start)
        }
        Growth::Stick => {
            let (knee, level, slope) = stick(&known);
            around(&|x| level + slope * (x - knee).max(0.0))
        }
        Growth::Zero => (all(Some(0.0)), all(Some(0.0))),
        Growth::Below(limit) => (all(None), all(Some(limit + limit.abs() * part))),
        Growth::Above(limit) => (all(Some(limit - limit.abs() * part)), all(None)),
    };
    // The last digits of a calculated value are not exact
    let slack = |limit: f64| limit.abs() * 1e-9;
    let lower = |n: usize, s: f64| bad != Bad::Higher && low[n].is_some_and(|l| s < l - slack(l));
    let higher = |n: usize, s: f64| bad != Bad::Lower && high[n].is_some_and(|h| s > h + slack(h));
    let out = (0..scores.len()).filter(|n| scores[*n].is_some_and(|s| lower(*n, s) || higher(*n, s))).collect();
    Zone { low, high, out }
}

/// What the page of a job draws for one line of a chart. Null if the suite expects nothing
pub fn check(expected: &Expected, less_better: bool, numbers: Option<&[f64]>, scores: &[Option<f64>]) -> J {
    let Some(growth) = Growth::parse(&expected.growth) else { return J::Null };
    let threshold = if growth == Growth::Zero { 0.0 } else { expected.threshold.unwrap_or(growth.threshold()) };
    let zone = zone(growth, threshold, Bad::of(growth, less_better, expected.strict), numbers, scores);
    let out: Vec<i64> = zone.out.into_iter().map(|n| n as i64).collect();
    obj! {
        "growth" => &expected.growth, "threshold" => threshold, "strict" => expected.strict, "low" => zone.low, "high" => zone.high,
        "out" => out,
    }
}

/// `{"8": 4, "64": 12}`: the result with 8 workers must be at least 4 times better than with one, and with 64 workers 12 times
pub fn parse_speedup(tag: &str, value: Option<&J>) -> Res<Option<J>> {
    let data = match value {
        None | Some(J::Null) => return Ok(None),
        Some(J::Dict(data)) => data,
        Some(_) => return suspicious(format!("{tag}: 'speedup' must be an object like {{'8': 4, '64': 12}}")),
    };
    let is_right = |(workers, times): &(String, J)| {
        let digits = workers.len() < 10 && workers.bytes().all(|b| b.is_ascii_digit()) && !workers.starts_with('0');
        digits && workers.parse::<u32>().is_ok_and(|n| n > 1) && matches!(times, J::Int(_) | J::Float(_)) && {
            let times = py::number(times);
            times > 0.0 && times <= MAX_SPEEDUP
        }
    };
    if data.0.len() > MAX_LINES || !data.0.iter().all(is_right) {
        return suspicious(format!(
            "{tag}: 'speedup' must be like {{'8': 4, '64': 12}}: numbers of workers from 2, and how many times better than one worker"
        ));
    }
    Ok((!data.0.is_empty()).then(|| J::Dict(data.clone())))
}

/// The points where a line is not `times` better than the line of one worker. A point without both results is fine
pub fn slower(times: f64, less_better: bool, one: &[Option<f64>], line: &[Option<f64>]) -> Vec<i64> {
    let is_slower = |one: f64, value: f64| {
        let (more, less) = if less_better { (one, value) } else { (value, one) };
        // Nothing can be said about zero
        one > 0.0 && more < less * times * (1.0 - 1e-9)
    };
    let points = one.iter().zip(line).enumerate();
    points.filter_map(|(n, (one, value))| is_slower((*one)?, (*value)?).then_some(n as i64)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speedup() {
        let v = |a: &[f64]| a.iter().map(|v| Some(*v)).collect::<Vec<_>>();
        let one = v(&[100.0, 100.0, 0.0]);
        assert_eq!(slower(4.0, false, &one, &v(&[400.0, 399.0, 1.0])), [1]);
        assert_eq!(slower(4.0, false, &one, &[None, Some(0.0), None]), [1]);
        assert_eq!(slower(1.1, false, &v(&[0.1]), &v(&[0.11])), [0i64; 0]); // the edge
        // The latency must fall
        assert_eq!(slower(2.0, true, &one, &v(&[50.0, 51.0, 1.0])), [1]);
        assert_eq!(slower(0.5, true, &one, &v(&[200.0, 201.0, 1.0])), [1]); // may be two times worse
    }

    fn out(name: &str, threshold: f64, x: &[f64], y: &[f64]) -> Vec<usize> {
        let scores: Vec<_> = y.iter().map(|y| Some(*y)).collect();
        zone(Growth::parse(name).unwrap(), threshold, Bad::Both, Some(x), &scores).out
    }
    fn expect(growth: &str, threshold: Option<f64>, strict: bool) -> Expected {
        Expected { growth: growth.to_owned(), threshold, strict }
    }
    fn x(n: usize) -> Vec<f64> {
        (0..n).map(|n| n as f64 * 1000.0).collect()
    }

    #[test]
    fn names() {
        for (name, growth) in [
            ("flat", Some(Growth::Flat)),
            ("below-100", Some(Growth::Below(100.0))),
            ("above--0.5", Some(Growth::Above(-0.5))),
            ("below-", None),
            ("below-1e5", None),
            ("Flat", None),
            ("", None),
        ] {
            assert_eq!(Growth::parse(name), growth, "{name}");
        }
    }

    #[test]
    fn flat() {
        assert_eq!(out("flat", 20.0, &x(5), &[100.0, 119.0, 100.0, 81.0, 100.0]), [0; 0]);
        // Bad points are found on both sides, and do not move the level
        assert_eq!(out("flat", 20.0, &x(6), &[100.0, 500.0, 101.0, 10.0, 99.0, 100.0]), [1, 3]);
        assert_eq!(out("flat", 5.0, &x(3), &[100.0, 106.0, 100.0]), [1]);
        assert_eq!(out("flat", 20.0, &x(3), &[-100.0, -119.0, -100.0]), [0; 0]);
        // The exact edge is allowed, also when the numbers of the computer are not exact
        assert_eq!(out("flat", 20.0, &x(3), &[0.1, 0.12, 0.1]), [0; 0]);
        assert_eq!(out("flat", 0.0, &x(3), &[7.0, 7.0, 7.0]), [0; 0]);
        // A flat chart does not grow
        assert!(!out("flat", 20.0, &x(6), &[100.0, 200.0, 300.0, 400.0, 500.0, 600.0]).is_empty());
    }

    #[test]
    fn linear() {
        let y: Vec<f64> = (0..10).map(|n| f64::from(n) * 50.0 + 20.0).collect();
        assert_eq!(out("linear-growing", 1.0, &x(10), &y), [0; 0]);
        let mut bad = y.clone();
        (bad[4], bad[9]) = (900.0, 100.0);
        assert_eq!(out("linear-growing", 20.0, &x(10), &bad), [4, 9]);
        // The points are at their own places on the X axis
        assert_eq!(out("linear-growing", 1.0, &[1.0, 2.0, 100.0, 1000.0], &[1.0, 2.0, 100.0, 1000.0]), [0; 0]);
        // Faster than linear, and falling
        let squares: Vec<f64> = (0..10).map(|n| f64::from(n * n)).collect();
        assert!(out("linear-growing", 20.0, &x(10), &squares).contains(&9));
        assert!(!out("linear-growing", 20.0, &x(5), &[500.0, 400.0, 300.0, 200.0, 100.0]).is_empty());
        // It can cross zero with a small noise there
        assert_eq!(out("linear-growing", 20.0, &x(5), &[0.5, 100.0, 200.0, 300.0, 400.0]), [0; 0]);
    }

    #[test]
    fn linear_stick() {
        let y = [10.0, 10.0, 10.0, 10.0, 20.0, 30.0, 40.0, 50.0];
        assert_eq!(out("linear-stick", 1.0, &x(8), &y), [0; 0]);
        assert_eq!(out("linear-stick", 1.0, &x(8), &[10.0, 10.0, 10.0, 10.0, 15.0, 25.0, 35.0, 45.0]), [0; 0]); // the end is between points
        assert_eq!(out("linear-stick", 20.0, &x(8), &[10.0, 90.0, 10.0, 10.0, 20.0, 30.0, 40.0, 50.0]), [1]);
        assert_eq!(out("linear-stick", 20.0, &x(8), &[10.0, 10.0, 10.0, 10.0, 20.0, 30.0, 90.0, 50.0]), [6]);
        // Both a flat chart and a line are its special cases
        assert_eq!(out("linear-stick", 1.0, &x(4), &[5.0; 4]), [0; 0]);
        assert_eq!(out("linear-stick", 1.0, &x(4), &[5.0, 10.0, 15.0, 20.0]), [0; 0]);
    }

    #[test]
    fn limits() {
        assert_eq!(out("zero", 0.0, &x(4), &[0.0, 0.0, 0.001, 0.0]), [2]);
        assert_eq!(out("below-100", 0.0, &x(3), &[100.0, 101.0, 5.0]), [1]);
        assert_eq!(out("below-100", 10.0, &x(3), &[110.0, 111.0, 5.0]), [1]);
        assert_eq!(out("above-100", 0.0, &x(3), &[100.0, 99.0, 500.0]), [1]);
        assert_eq!(out("above--100", 10.0, &x(3), &[-110.0, -111.0, 500.0]), [1]);
    }

    #[test]
    fn points_without_results() {
        let found = zone(Growth::Flat, 10.0, Bad::Both, None, &[None, Some(100.0), None, Some(200.0), Some(100.0)]);
        assert_eq!((found.low[0], found.high[0], found.out), (Some(90.0), Some(110.0), vec![3]));
        let nothing = zone(Growth::Linear, 10.0, Bad::Both, None, &[None, None]);
        assert_eq!(nothing, Zone { low: vec![None; 2], high: vec![None; 2], out: vec![] });
        for name in ["flat", "linear-growing", "linear-stick"] {
            assert_eq!(out(name, 0.0, &x(1), &[5.0]), [0; 0]); // one point is always as expected
        }
        // A long chart
        let y: Vec<f64> = (0..5000).map(|n| if n == 4321 { 9e9 } else { f64::from(n) + 7.0 }).collect();
        assert_eq!(out("linear-stick", 20.0, &x(5000), &y), [4321]);
    }

    #[test]
    fn better_than_expected() {
        let bad = |name: &str, y: &[f64], less_better, strict| {
            let scores: Vec<_> = y.iter().map(|y| Some(*y)).collect();
            check(&expect(name, None, strict), less_better, None, &scores).get("out").clone()
        };
        let list = |a: &[i64]| J::from(a.to_vec());
        let line: Vec<f64> = (1..=10)
            .map(|n| {
                if n == 4 {
                    90.0
                } else if n == 8 {
                    10.0
                } else {
                    f64::from(n) * 10.0
                }
            })
            .collect();
        let stick = [10.0, 90.0, 10.0, 10.0, 10.0, 20.0, 5.0, 40.0, 50.0];
        for (name, y, high, low) in
            [("flat", &[100.0, 500.0, 101.0, 10.0, 99.0, 100.0][..], 1, 3), ("linear-growing", &line, 3, 7), ("linear-stick", &stick, 1, 6)]
        {
            assert_eq!(bad(name, y, false, false), list(&[low]), "{name}, higher is better");
            assert_eq!(bad(name, y, true, false), list(&[high]), "{name}, lower is better");
            for less_better in [false, true] {
                assert_eq!(bad(name, y, less_better, true), list(&[high, low]), "{name}, strict");
            }
        }
        // A limit names its bad side, whatever is better
        for less_better in [false, true] {
            assert_eq!(bad("zero", &[0.0, 1.0, -1.0], less_better, false), list(&[1, 2]));
            assert_eq!(bad("below-5", &[4.0, 6.0], less_better, false), list(&[1]));
            assert_eq!(bad("above-5", &[4.0, 6.0], less_better, false), list(&[0]));
        }
    }

    #[test]
    fn threshold() {
        assert_eq!(check(&Expected::default(), false, None, &[Some(1.0)]), J::Null);
        let of = |name, threshold| check(&expect(name, threshold, false), false, None, &[Some(1.0)]).get("threshold").clone();
        assert_eq!([of("flat", None), of("flat", Some(5.0)), of("below-5", None)], [J::Float(20.0), J::Float(5.0), J::Float(0.0)]);
        assert_eq!(of("zero", Some(50.0)), J::Float(0.0)); // it is always exact
    }
}
