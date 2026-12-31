//! How the values of a chart should change along its X axis, see `expected` of a test. The suite says only the shape, and
//! the level and the slope come from the points. Medians are used for that, so that some bad points do not move the
//! allowed zone to themselves
use std::sync::LazyLock;

use regex::Regex;

use crate::contract::{self, Expected};
use crate::error::Res;
use crate::obj;
use crate::py::{self, Dict, J};

/// In %, for the shapes. A limit is exact by default
const THRESHOLD: f64 = 20.0;
/// In % of the results of a line. Fewer points than that can be out of the zone if the line comes back to it
const TOLERANCE: f64 = 5.0;
/// So many last results out of the zone are a problem, whatever the tolerance is
const LAST: usize = 3;
/// A point is just out of the zone if it is not further from the border than this part of the way from the middle to the border
const NEAR: f64 = 0.1;
/// Two or more results in a row that are so many times worse than expected are a problem, also in a very long line
const FAR: f64 = 3.0;
/// A line where so many results are out of the zone, each one alone, is not stable: 1 of 3
const UNSTABLE: usize = 3;
/// For a line that the suite expects nothing from: the last result is a problem if it is so many times worse than the line before it
const JUMP: f64 = 2.0;
/// The results before it that are needed to know that, and the latest of them that it is compared with
const JUMP_AFTER: usize = 5;
const JUMP_FROM: usize = 3;
/// What `growth` is for such a line
pub const NO_JUMP: &str = "no-jump";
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

impl Expected {
    /// Is there a number that the points of the chart can't move? A shape alone has none
    pub fn has_limit(&self) -> bool {
        self.limit.is_some() || matches!(Growth::parse(&self.growth), Some(Growth::Zero | Growth::Below(_) | Growth::Above(_)))
    }
}

/// `{"growth": "flat", "threshold": 10, "strict": true, "tolerance": 5, "limit": 50}`. Only the growth is required
pub fn parse(tag: &str, expected: Option<&J>) -> Res<Expected> {
    let Some(expected) = expected.filter(|e| e.is_true()) else { return Ok(Expected::default()) };
    contract::read(&format!("{tag}: 'expected'"), expected)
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
#[derive(Debug, Default, PartialEq)]
pub struct Zone {
    /// None: there is no limit on this side
    low: Vec<Option<f64>>,
    high: Vec<Option<f64>>,
    out: Vec<usize>,
    /// The ones of `out` that are just out of the zone, see `NEAR`
    near: Vec<usize>,
    /// The ones of `out` that are very far from it, see `FAR`
    far: Vec<usize>,
}

/// `numbers` are the values of the X axis if it has any, `scores` are the results of one line. None is a point without
/// a result, for example of a failed test: it has an error, and that is another kind of a problem
fn zone(growth: Growth, threshold: f64, bad: Bad, numbers: Option<&[f64]>, scores: &[Option<f64>]) -> Zone {
    let x = |n: usize| numbers.map_or(n as f64, |a| a[n]);
    let part = threshold / 100.0;
    let known: Vec<(f64, f64)> = scores.iter().enumerate().filter_map(|(n, s)| Some((x(n), (*s)?))).collect();
    let known: Vec<_> = known.iter().step_by(known.len().div_ceil(MAX_FIT).max(1)).copied().collect();
    // The middle of the zone at each point, and the value that the threshold is a part of
    let around = |fit: &dyn Fn(f64) -> f64| {
        let fits: Vec<f64> = (0..scores.len()).map(|n| fit(x(n))).collect();
        // A line that crosses zero must not have a zone without any height there
        let least = known.iter().map(|p| fit(p.0).abs()).fold(0.0, f64::max) / 10.0;
        let middle: Vec<_> = fits.iter().map(|f| (*f, f.abs().max(least))).collect();
        let side = |sign: f64| middle.iter().map(|(f, of)| Some(f + sign * of * part)).collect::<Vec<_>>();
        (side(-1.0), side(1.0), middle)
    };
    let all = |limit: Option<f64>| vec![limit; scores.len()];
    let middle = |limit: f64| vec![(limit, limit.abs()); scores.len()];
    let (low, high, middle) = match growth {
        _ if known.is_empty() => (all(None), all(None), middle(0.0)),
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
        Growth::Zero => (all(Some(0.0)), all(Some(0.0)), middle(0.0)),
        Growth::Below(limit) => (all(None), all(Some(limit + limit.abs() * part)), middle(limit)),
        Growth::Above(limit) => (all(Some(limit - limit.abs() * part)), all(None), middle(limit)),
    };
    // The last digits of a calculated value are not exact
    let slack = |limit: f64| limit.abs() * 1e-9;
    let lower = |n: usize, s: f64| bad != Bad::Higher && low[n].is_some_and(|l| s < l - slack(l));
    let higher = |n: usize, s: f64| bad != Bad::Lower && high[n].is_some_and(|h| s > h + slack(h));
    let out: Vec<usize> = (0..scores.len()).filter(|n| scores[*n].is_some_and(|s| lower(*n, s) || higher(*n, s))).collect();
    // How far a point is from the middle, in the values that the threshold is a part of
    let some = |is: &dyn Fn(f64) -> bool| -> Vec<usize> {
        let distance = |n: usize| scores[n].filter(|_| middle[n].1 > 0.0).map(|s| (s - middle[n].0) / middle[n].1);
        out.iter().copied().filter(|n| distance(*n).is_some_and(is)).collect()
    };
    let near = some(&|d| d.abs() <= part * (1.0 + NEAR) + 1e-9);
    let far = some(&|d| d >= FAR - 1.0 - 1e-9 || d <= 1.0 / FAR - 1.0 + 1e-9);
    Zone { low, high, out, near, far }
}

/// The results of `known` that are out, as runs of neighbours: (their numbers, is it the end of the line)
fn runs(known: &[usize], out: &[usize]) -> Vec<(Vec<usize>, bool)> {
    let is_out = |n: &usize| out.contains(n);
    let mut ret = vec![];
    let mut at = 0;
    for run in known.chunk_by(|a, b| is_out(a) == is_out(b)) {
        at += run.len();
        if is_out(&run[0]) {
            ret.push((run.to_vec(), at == known.len()));
        }
    }
    ret
}

/// The bad results without the glitches. A glitch is one result with a good one after it: a paused computer, a closed lid.
/// The last result is not a glitch, nothing shows that the line comes back. Many glitches are not an accident
pub fn without_glitches(known: &[usize], out: &[usize]) -> Vec<usize> {
    let runs = runs(known, out);
    let glitches = runs.iter().filter(|(run, is_end)| run.len() == 1 && !is_end).count();
    if glitches > 1 && glitches * UNSTABLE >= known.len() {
        return out.to_vec();
    }
    runs.into_iter().filter(|(run, is_end)| run.len() > 1 || *is_end).flat_map(|(run, _)| run).collect()
}

/// Are the points out of the zone worth attention? `known` are the numbers of all points with a result, in the order of the X axis.
/// - One result with a good one after it is a glitch, however far it is, see `without_glitches`
/// - The last result is a problem, unless it is just out of the zone
/// - Some results in a row that are very far from the zone are a problem
/// - `LAST` last results are a problem, also if they are just out of the zone: a small but steady change is real
/// - The other points are a problem if they are `tolerance` percents of the results or more
fn is_problem(tolerance: f64, known: &[usize], zone: &Zone) -> bool {
    // Nothing can come back if there is only one result
    if zone.out.is_empty() || tolerance == 0.0 || known.len() == 1 {
        return !zone.out.is_empty();
    }
    let real = without_glitches(known, &zone.out);
    let is_near = |n: &usize| zone.near.binary_search(n).is_ok();
    let mut counted = 0;
    for (run, is_end) in runs(known, &real) {
        if is_end && (run.len() >= LAST || !is_near(&run[run.len() - 1])) {
            return true;
        }
        counted += if run.len() >= LAST { run.len() } else { run.iter().filter(|n| !is_near(n)).count() };
    }
    real.iter().any(|n| zone.far.contains(n)) || (counted > 0 && counted as f64 * 100.0 >= tolerance * known.len() as f64)
}

/// The suite expects nothing from a line, but its last result has jumped far away from the line: somebody must see that
fn jump(less_better: bool, numbers: Option<&[f64]>, scores: &[Option<f64>]) -> J {
    let known: Vec<(usize, f64)> = scores.iter().enumerate().filter_map(|(n, s)| Some((n, (*s)?))).collect();
    let Some(((last, value), before)) = known.split_last().filter(|(_, before)| before.len() >= JUMP_AFTER) else { return J::Null };
    let x = |n: usize| numbers.map_or(n as f64, |a| a[n]);
    let points: Vec<(f64, f64)> = before.iter().map(|(n, s)| (x(*n), *s)).collect();
    let points: Vec<_> = points.iter().step_by(points.len().div_ceil(MAX_FIT).max(1)).copied().collect();
    let (slope, start) = line(&points);
    let latest = before[before.len() - JUMP_FROM..].iter().map(|b| b.1).chain([slope * x(*last) + start]);
    // A line that is just very noisy has been there before
    let (border, is_new) = if less_better {
        (latest.fold(f64::MIN, f64::max) * JUMP, before.iter().all(|b| b.1 < *value))
    } else {
        (latest.fold(f64::MAX, f64::min) / JUMP, before.iter().all(|b| b.1 > *value))
    };
    let is_out = if less_better { *value > border } else { *value < border };
    if border <= 0.0 || !is_new || !is_out {
        return J::Null;
    }
    let side = |is_own: bool| (0..scores.len()).map(|n| (is_own && n == *last).then_some(border)).collect::<Vec<_>>();
    obj! {
        "growth" => NO_JUMP, "threshold" => 0.0, "strict" => false, "low" => side(!less_better), "high" => side(less_better),
        "out" => vec![*last as i64], "tolerance" => 0.0, "tolerated" => Vec::<i64>::new(), "limit" => None::<f64>,
        "limit_side" => if less_better { "at most" } else { "at least" },
    }
}

/// What the page of a job draws for one line of a chart. Null if the suite expects nothing and the line has no `jump`. `out` are the points to show and to
/// count, `tolerated` are the points out of the zone that are not a problem. One of these lists is always empty.
/// `errors` are the points with errors. The chart is a problem because of them already, so one such point is not very far too
pub fn check(expected: &Expected, less_better: bool, numbers: Option<&[f64]>, scores: &[Option<f64>], errors: &[bool]) -> J {
    let Some(growth) = Growth::parse(&expected.growth) else { return jump(less_better, numbers, scores) };
    let threshold = if growth == Growth::Zero { 0.0 } else { expected.threshold.unwrap_or(growth.threshold()) };
    let tolerance = expected.tolerance.unwrap_or(TOLERANCE);
    let mut zone = zone(growth, threshold, Bad::of(growth, less_better, expected.strict), numbers, scores);
    zone.far.retain(|n| !errors.get(*n).is_some_and(|e| *e));
    let known: Vec<usize> = (0..scores.len()).filter(|n| scores[*n].is_some()).collect();
    // A limit is exact: any result over it is a problem, unless it is a glitch
    let worse = |a: f64, b: f64| if less_better { a > b } else { a < b };
    let over: Vec<usize> =
        known.iter().copied().filter(|n| expected.limit.is_some_and(|l| scores[*n].is_some_and(|s| worse(s, l)))).collect();
    if let Some(limit) = expected.limit.filter(|_| !known.is_empty()) {
        let side = if less_better { &mut zone.high } else { &mut zone.low };
        side.iter_mut().for_each(|s| *s = Some(s.filter(|s| worse(limit, *s)).unwrap_or(limit)));
    }
    let is_shape = is_problem(tolerance, &known, &zone);
    let is_over = if tolerance == 0.0 || known.len() == 1 { !over.is_empty() } else { !without_glitches(&known, &over).is_empty() };
    if !is_shape && is_over {
        // The shape is fine, so only the limit is told about
        zone.out.clone_from(&over);
    } else {
        zone.out.extend(over.iter().filter(|n| !zone.out.contains(n)).copied().collect::<Vec<_>>());
        zone.out.sort_unstable();
    }
    let is_problem = is_shape || is_over;
    let points: Vec<i64> = zone.out.into_iter().map(|n| n as i64).collect();
    let (out, tolerated) = if is_problem { (points, vec![]) } else { (vec![], points) };
    obj! {
        "growth" => &expected.growth, "threshold" => threshold, "strict" => expected.strict, "low" => zone.low, "high" => zone.high,
        "out" => out, "tolerance" => tolerance, "tolerated" => tolerated, "limit" => expected.limit,
        "limit_side" => if less_better { "at most" } else { "at least" },
    }
}

/// So many results are the start of a line, and so many are used for its value at a place: one bad result changes nothing
const FEW: usize = 3;
/// In points of %: two runs of the same product differ by that much
pub const CLOSE: f64 = 10.0;
/// What `growth` is for a line that has only `slower`
pub const SLOWER: &str = "slower";

fn middle(all: Vec<f64>) -> Option<f64> {
    (!all.is_empty()).then(|| median(all))
}

/// How a line changes from its start to some place of the X axis
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Change {
    pub start: f64,
    pub value: f64,
    /// The number of the point that is the nearest to the place
    pub at: usize,
    /// The additional time of one request, in %. A rate that is two times lower is 100% slower, as a latency that is two times higher
    pub slower: f64,
}

/// The start and the end of a short line would have the same points, so each of them is one point there
fn enough(known: &[usize]) -> usize {
    if known.len() >= 2 * FEW { FEW } else { 1 }
}

/// None if the line has not reached this place, or if a number is zero: nothing can be said about it
pub fn change(less_better: bool, numbers: &[f64], scores: &[Option<f64>], place: f64) -> Option<Change> {
    let known: Vec<usize> = (0..scores.len()).filter(|n| scores[*n].is_some()).collect();
    let few = enough(&known);
    let last = *known.last()?;
    if known.len() < 2 || numbers[last] < place * (1.0 - 1e-9) {
        return None;
    }
    let mut near = known.clone();
    near.sort_by(|a, b| (numbers[*a] - place).abs().total_cmp(&(numbers[*b] - place).abs()));
    let begin = middle(known.iter().take(few).filter_map(|n| scores[*n]).collect())?;
    let value = middle(near.iter().take(few).filter_map(|n| scores[*n]).collect())?;
    let slower = if less_better { value / begin } else { begin / value };
    (begin > 0.0 && value > 0.0).then_some(Change { start: begin, value, at: near[0], slower: (slower - 1.0) * 100.0 })
}

/// Adds to the zone of `check` how much slower a line may become: up to the first of the places by its part, then up to the next
/// one by its own. After the last one the suite says nothing
pub fn stairs(zone: J, slower: &[(f64, f64)], less_better: bool, numbers: &[f64], scores: &[Option<f64>]) -> J {
    let known: Vec<usize> = (0..scores.len()).filter(|n| scores[*n].is_some()).collect();
    let Some(start) = middle(known.iter().take(enough(&known)).filter_map(|n| scores[*n]).collect()).filter(|s| *s > 0.0) else {
        return zone;
    };
    let border = |x: f64, more: f64| {
        let percent = slower.iter().find(|(at, _)| x <= at * (1.0 + 1e-9))?.1 + more;
        Some(if less_better { start * (1.0 + percent / 100.0) } else { start / (1.0 + percent / 100.0) })
    };
    let is_out = |n: &usize| match (border(numbers[*n], CLOSE), scores[*n]) {
        (Some(border), Some(score)) => {
            if less_better {
                score > border
            } else {
                score < border
            }
        }
        _ => false,
    };
    let own: Vec<usize> = known.iter().copied().filter(is_out).collect();
    // A point after the last place is neither good nor bad, so a line has not come back there
    let told: Vec<usize> = known.iter().copied().filter(|n| border(numbers[*n], 0.0).is_some()).collect();
    let bad = without_glitches(&told, &own);
    let glitches: Vec<usize> = own.iter().copied().filter(|n| !bad.contains(n)).collect();
    let points = |key: &str| -> Vec<usize> {
        zone.get(key).as_list().into_iter().flatten().filter_map(|n| usize::try_from(n.as_int()?).ok()).collect()
    };
    let joined = |mut a: Vec<usize>, b: &[usize]| -> Vec<i64> {
        a.extend(b);
        a.sort_unstable();
        a.dedup();
        a.into_iter().map(|n| n as i64).collect()
    };
    let has_shape = !zone.is_null() && zone.get("growth").as_str() != Some(NO_JUMP);
    let out = joined(points("out"), &bad);
    let tolerated = if out.is_empty() { joined(points("tolerated"), &glitches) } else { vec![] };
    let side = if less_better { "high" } else { "low" };
    let old = if has_shape { zone.get(side).as_list().unwrap_or_default() } else { &[] };
    let tight = |n: usize, x: f64| -> J {
        let old = old.get(n).filter(|v| !v.is_null()).map(py::number);
        let both = [old, border(x, 0.0)].into_iter().flatten();
        if less_better { both.reduce(f64::min) } else { both.reduce(f64::max) }.into()
    };
    let border: Vec<J> = numbers.iter().enumerate().map(|(n, x)| tight(n, *x)).collect();
    let none: Vec<J> = vec![J::Null; numbers.len()];
    let mut ret = match zone {
        J::Dict(zone) => zone,
        _ => Dict::default(),
    };
    if !has_shape {
        ret = Dict::default();
        ret.set("growth", SLOWER);
        ret.set("threshold", 0.0);
        ret.set("strict", false);
        ret.set(if less_better { "low" } else { "high" }, none);
        ret.set("tolerance", 0.0);
        ret.set("limit", J::Null);
        ret.set("limit_side", if less_better { "at most" } else { "at least" });
    }
    ret.set(side, border);
    ret.set("out", out);
    ret.set("tolerated", tolerated);
    ret.set("slower", J::List(slower.iter().map(|(at, percent)| J::List(vec![(*at).into(), (*percent).into()])).collect()));
    J::Dict(ret)
}

/// How far the results of a line are from its trend
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scatter {
    /// The distance of a typical result, as a part of the expected value
    pub typical: f64,
    /// The results that it is made from
    pub count: usize,
    /// The place of the result that is the furthest from the trend
    pub worst: f64,
}

/// With so many results the oddest one is left out: a glitch spoils its neighbours too, and it is not a scatter
const ENOUGH: usize = 5;

/// What a smooth line has at `x` between its two neighbours: the lowest and the highest value of a straight line, a logarithm and a
/// power. The places can be 1,000, 10,000 and 100,000, and a straight line alone would call each bend there a jump
fn between(a: (f64, f64), x: f64, b: (f64, f64)) -> (f64, f64) {
    let straight = a.1 + (b.1 - a.1) * (x - a.0) / (b.0 - a.0);
    let (mut low, mut high) = (straight, straight);
    if a.0 > 0.0 {
        let part = (x / a.0).ln() / (b.0 / a.0).ln();
        let mut add = |y: f64| (low, high) = (low.min(y), high.max(y));
        add(a.1 + (b.1 - a.1) * part);
        if a.1 > 0.0 && b.1 > 0.0 {
            add(a.1 * (b.1 / a.1).powf(part));
        }
    }
    (low, high)
}

/// The distance of each result between two others from a smooth line through them: (its number, the distance)
fn jumps(points: &Points) -> Vec<(usize, f64)> {
    let distance = |w: &[(f64, f64)]| {
        if w[0].0 >= w[1].0 || w[1].0 >= w[2].0 {
            return None;
        }
        let (low, high) = between(w[0], w[1].0, w[2]);
        let near = w[1].1.clamp(low, high);
        (near > 0.0).then(|| (w[1].1 / near - 1.0).abs())
    };
    points.windows(3).enumerate().filter_map(|(n, w)| Some((n + 1, distance(w)?))).collect()
}

/// The variation of a line, and not its growth: a line that becomes slower and slower without jumps has none. `points` are in the order
/// of the X axis. None if there are less than three of them
pub fn scatter(points: &Points) -> Option<Scatter> {
    // The lower one of two: if only the last result is far away, the one before it has a distance too
    let typical = |all: &[(usize, f64)]| {
        let mut all: Vec<f64> = all.iter().map(|j| j.1).collect();
        all.sort_by(f64::total_cmp);
        all.get(all.len().saturating_sub(1) / 2).copied()
    };
    let all = jumps(points);
    let (worst, _) = *all.iter().max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0)))?;
    let mut value = typical(&all)?;
    if points.len() >= ENOUGH {
        let others: Vec<_> = points.iter().enumerate().filter(|(n, _)| *n != worst).map(|(_, p)| *p).collect();
        value = typical(&jumps(&others)).map_or(value, |v| v.min(value));
    }
    Some(Scatter { typical: value, count: points.len(), worst: points[worst].0 })
}

/// The points where a line is not `times` better than the line of one worker. A point without both results is fine
pub fn slower(times: f64, less_better: bool, one: &[Option<f64>], line: &[Option<f64>]) -> Vec<usize> {
    let is_slower = |one: f64, value: f64| {
        let (more, less) = if less_better { (one, value) } else { (value, one) };
        // Nothing can be said about zero
        one > 0.0 && more < less * times * (1.0 - 1e-9)
    };
    let points = one.iter().zip(line).enumerate();
    points.filter_map(|(n, (one, value))| is_slower((*one)?, (*value)?).then_some(n)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variation_is_not_growth() {
        let line = |x: &[f64], y: &dyn Fn(f64) -> f64| x.iter().map(|x| (*x, y(*x))).collect::<Vec<_>>();
        let of = |points: &Points| scatter(points).map(|s| (s.typical * 1000.0).round() / 10.0);
        let even: Vec<f64> = (1..=8).map(|n| f64::from(n) * 100_000.0).collect();
        let decades: Vec<f64> = (3..=7).map(|n| 10f64.powi(n)).collect();
        let doubled: Vec<f64> = (0..8).map(|n| 1000.0 * 2f64.powi(n)).collect();
        let shapes: [&dyn Fn(f64) -> f64; 7] =
            [&|_| 10.0, &|x| x, &|x| 5.0 + x / 1000.0, &|x| x.ln(), &|x| x * x, &|x| x * x.ln(), &|x| 1e9 / x];
        for (n, shape) in shapes.iter().enumerate() {
            for x in [&even, &decades, &doubled] {
                assert!(of(&line(x, shape)).unwrap() < 0.1, "the shape {n} of {x:?}: {:?}", of(&line(x, shape)));
            }
        }
        // More workers give more, until the product is full
        assert_eq!(of(&line(&[1.0, 2.0, 4.0, 8.0, 16.0, 32.0], &|x| x.min(8.0))), Some(0.0));
        // The same jumps on a flat line and on a line that becomes much slower
        let jumps = |x: f64| if (x / 100_000.0) as i64 % 2 == 0 { 1.15 } else { 0.85 };
        let (flat, grows) =
            (of(&line(&even, &|x| 10.0 * jumps(x))).unwrap(), of(&line(&even, &|x| (10.0 + x / 10_000.0) * jumps(x))).unwrap());
        assert!(flat > 20.0 && (flat - grows).abs() < 6.0, "{flat} {grows}");
        // One glitch at any place is not a scatter, from five results
        for n in 0..5 {
            let mut points = line(&even[..5], &|_| 10.0);
            points[n].1 = 50.0;
            assert_eq!(of(&points), Some(0.0), "{n}");
        }
        assert_eq!(scatter(&[(1.0, 10.0), (2.0, 15.0), (3.0, 10.0)]), Some(Scatter { typical: 0.5, count: 3, worst: 2.0 }));
        assert_eq!(of(&[(1.0, 1.0), (2.0, 1.0), (3.0, 1.0), (4.0, 5.0)]), Some(0.0));
        // Two results have no trend. Nothing can be said about zeros, about the places that are the same, and nothing breaks at zero
        assert_eq!(scatter(&[(1.0, 10.0), (2.0, 15.0)]), None);
        assert_eq!(scatter(&line(&even, &|_| 0.0)), None);
        assert_eq!(scatter(&[(1.0, 1.0), (1.0, 2.0), (1.0, 3.0)]), None);
        assert_eq!(of(&[(0.0, 10.0), (1.0, 10.0), (2.0, 10.0)]), Some(0.0));
    }

    #[test]
    fn slower_than_at_the_start() {
        let x: Vec<f64> = (1..=10).map(|n| f64::from(n) * 100.0).collect();
        let v = |a: [f64; 10]| a.map(Some);
        let time = v([4.0, 4.0, 4.0, 5.0, 6.0, 6.0, 60.0, 7.0, 8.0, 8.0]);
        // One bad result changes nothing, and a rate of a half is as slow as a time of two
        let of = |place: f64| change(true, &x, &time, place).map(|c| (c.start, c.value, c.at, c.slower));
        assert_eq!(of(1000.0), Some((4.0, 8.0, 9, 100.0)));
        assert_eq!(of(500.0), Some((4.0, 6.0, 4, 50.0)));
        assert_eq!(of(1001.0), None);
        let rate = v([10.0, 10.0, 10.0, 9.0, 8.0, 8.0, 7.0, 6.0, 5.0, 5.0]);
        assert_eq!(change(false, &x, &rate, 1000.0).unwrap().slower, 100.0);
        assert_eq!(change(false, &x, &v([0.0; 10]), 1000.0), None);
        assert_eq!(change(true, &x[..2], &[Some(2.0), Some(3.0)], 200.0).unwrap().slower, 50.0);
        assert_eq!(change(true, &x[..1], &[Some(2.0)], 100.0), None);

        let zone = |slower: &[(f64, f64)]| stairs(J::Null, slower, true, &x, &time);
        let found = zone(&[(500.0, 60.0), (900.0, 110.0)]);
        assert_eq!(
            found.get("high").as_list().unwrap().iter().map(|h| (!h.is_null()).then(|| py::number(h))).collect::<Vec<_>>(),
            [[Some(6.4); 5].as_slice(), &[Some(8.4); 4], &[None]].concat()
        );
        // The glitch is shown, but it is not a problem
        assert_eq!((found.get("out"), found.get("tolerated")), (&J::List(vec![]), &J::from(vec![6i64])));
        assert_eq!(zone(&[(1000.0, 60.0)]).get("out"), &J::from(vec![6i64, 7, 8, 9]));
        // A rate, together with a shape: the tighter border is used
        let flat = Expected { growth: "flat".into(), threshold: Some(1000.0), ..Expected::default() };
        let shape = check(&flat, false, Some(&x), &rate, &[]);
        let both = stairs(shape, &[(1000.0, 25.0)], false, &x, &rate);
        assert_eq!((both.get("growth").as_str(), py::number(&both.get("low").as_list().unwrap()[9])), (Some("flat"), 8.0));
        assert_eq!(both.get("out"), &J::from(vec![6i64, 7, 8, 9]));
    }

    #[test]
    fn speedup() {
        let v = |a: &[f64]| a.iter().map(|v| Some(*v)).collect::<Vec<_>>();
        let one = v(&[100.0, 100.0, 0.0]);
        assert_eq!(slower(4.0, false, &one, &v(&[400.0, 399.0, 1.0])), [1]);
        assert_eq!(slower(4.0, false, &one, &[None, Some(0.0), None]), [1]);
        assert_eq!(slower(1.1, false, &v(&[0.1]), &v(&[0.11])), [0usize; 0]); // the edge
        // The latency must fall
        assert_eq!(slower(2.0, true, &one, &v(&[50.0, 51.0, 1.0])), [1]);
        assert_eq!(slower(0.5, true, &one, &v(&[200.0, 201.0, 1.0])), [1]); // may be two times worse
    }

    fn out(name: &str, threshold: f64, x: &[f64], y: &[f64]) -> Vec<usize> {
        let scores: Vec<_> = y.iter().map(|y| Some(*y)).collect();
        zone(Growth::parse(name).unwrap(), threshold, Bad::Both, Some(x), &scores).out
    }
    fn expect(growth: &str, threshold: Option<f64>, strict: bool) -> Expected {
        Expected { growth: growth.to_owned(), threshold, strict, tolerance: Some(0.0), limit: None }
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
        // It can cross zero with a small variation there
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
        assert_eq!(nothing, Zone { low: vec![None; 2], high: vec![None; 2], ..Zone::default() });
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
            check(&expect(name, None, strict), less_better, None, &scores, &[]).get("out").clone()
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
    fn a_limit_does_not_move_with_the_points() {
        let of = |limit: Option<f64>, less_better, y: &[f64]| {
            let scores: Vec<_> = y.iter().map(|y| Some(*y)).collect();
            let found = check(&Expected { limit, tolerance: None, ..expect("flat", None, false) }, less_better, None, &scores, &[]);
            ["out", "tolerated", "low", "high"].map(|k| found.get(k).clone())
        };
        let list = |a: &[i64]| J::from(a.to_vec());
        let same = |v: f64| J::from(vec![Some(v); 4]);
        let slow = [100.0, 100.0, 110.0, 100.0];
        // The shape is fine, and the results are too slow
        assert_eq!(of(None, true, &slow), [list(&[]), list(&[]), same(80.0), same(120.0)]);
        assert_eq!(of(Some(50.0), true, &slow), [list(&[0, 1, 2, 3]), list(&[]), same(80.0), same(50.0)]);
        assert_eq!(of(Some(105.0), true, &slow), [list(&[]), list(&[2]), same(80.0), same(105.0)]);
        assert_eq!(of(Some(500.0), true, &slow), [list(&[]), list(&[]), same(80.0), same(120.0)]);
        // The higher the better: the limit is the lowest result
        assert_eq!(of(Some(105.0), false, &slow), [list(&[0, 1, 3]), list(&[]), same(105.0), same(120.0)]);
        assert!(!expect("flat", None, false).has_limit() && expect("below-5", None, false).has_limit());
    }

    #[test]
    fn tolerance() {
        // The points out of the zone among `n` results: are they a problem?
        let zone_of = |out: &[usize]| Zone { out: out.to_vec(), ..Zone::default() };
        let is = |tolerance: f64, n: usize, out: &[usize]| is_problem(tolerance, &(0..n).collect::<Vec<_>>(), &zone_of(out));
        for (n, out, problem) in [
            (34, &[][..], false),
            (34, &[7], false),         // it came back
            (10, &[0], false),         // also if it is the first one
            (34, &[7, 20], false),     // two glitches
            (10, &[1, 3, 5, 7], true), // but this line is not stable
            (3, &[1], false),
            (34, &[7, 8], true),  // 5.9%
            (41, &[7, 8], false), // 4.9%
            (40, &[7, 8], true),  // exactly 5% is not less than 5%
            (4, &[3], true),      // the last one has not come back
            (2, &[1], true),
            (2, &[0], false),
            (1, &[0], true),
            (34, &[7, 33], true),
            (100, &[98, 99], true),
            (1000, &[996, 997, 998], false), // it came back
        ] {
            assert_eq!(is(TOLERANCE, n, out), problem, "{n}: {out:?}");
        }
        assert!(is(0.0, 1000, &[999]) && is(0.0, 1000, &[5]) && !is(0.0, 1000, &[]));
        assert!(!is(50.0, 10, &[1, 2, 3, 4]) && is(50.0, 10, &[1, 2, 3, 4, 5]) && is(100.0, 10, &[7, 8, 9]));
        assert_eq!(without_glitches(&[0, 1, 2, 3, 4, 5, 6, 7, 8, 9], &[1, 4, 5, 9]), [4, 5, 9]);
        // A point without a result is not in between
        assert!(is_problem(TOLERANCE, &[0, 1, 2, 3, 4, 5, 7, 9], &zone_of(&[7, 9])));

        let mut scores = vec![Some(100.0); 34];
        (scores[7], scores[8]) = (Some(60.0), Some(60.0));
        let found = |tolerance, scores: &[Option<f64>]| {
            let expected = Expected { growth: "flat".to_owned(), tolerance, ..Expected::default() };
            let found = check(&expected, false, None, scores, &[]);
            [found.get("out").clone(), found.get("tolerated").clone(), found.get("tolerance").clone()]
        };
        let list = |a: &[i64]| J::from(a.to_vec());
        assert_eq!(found(Some(6.0), &scores), [list(&[]), list(&[7, 8]), J::Float(6.0)]);
        assert_eq!(found(Some(2.0), &scores), [list(&[7, 8]), list(&[]), J::Float(2.0)]);
        scores[33] = Some(60.0);
        scores[32] = Some(60.0);
        assert_eq!(found(None, &scores), [list(&[7, 8, 32, 33]), list(&[]), J::Float(5.0)]);
    }

    #[test]
    fn a_jump_that_nobody_expects() {
        let found = |less_better: bool, y: &[f64]| {
            let scores: Vec<_> = y.iter().map(|y| Some(*y)).collect();
            let found = check(&Expected::default(), less_better, Some(&x(y.len())), &scores, &[]);
            if found.is_null() { None } else { Some(found.get("out").clone()) }
        };
        let last = |n: i64| Some(J::from(vec![n]));
        // As a real chart was: it starts slowly, has a glitch that is better, and jumps at the end
        let real = [2064.0, 1058.0, 1038.0, 1047.0, 1055.0, 212.0, 1040.0, 1045.0, 1014.0, 1020.0, 4153.0];
        assert_eq!(found(true, &real), last(10));
        assert_eq!(found(false, &real), None); // the higher the better
        assert_eq!(found(true, &real[..10]), None);
        assert_eq!(found(false, &[100.0, 101.0, 99.0, 100.0, 100.0, 40.0]), last(5));
        assert_eq!(found(true, &[100.0, 100.0, 100.0, 300.0]), None); // too few results to know
        assert_eq!(found(true, &[10.0, 20.0, 30.0, 40.0, 50.0, 60.0, 70.0]), None); // it grows
        assert_eq!(found(true, &[10.0, 90.0, 10.0, 11.0, 12.0, 10.0, 80.0]), None); // it has been there before
        assert_eq!(found(true, &[0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 5.0]), None);
    }

    #[test]
    fn near_and_far() {
        // The level is 100, and the zone is from 80 to 120. `at` are the points with other results
        let found = |growth: &str, less_better: bool, n: usize, at: &[(usize, f64)]| {
            let mut scores = vec![Some(100.0); n];
            at.iter().for_each(|(n, s)| scores[*n] = Some(*s));
            let expected = Expected { growth: growth.to_owned(), threshold: Some(20.0), ..Expected::default() };
            check(&expected, less_better, None, &scores, &[]).get("out") != &J::from(Vec::<i64>::new())
        };
        for (n, at, problem) in [
            (10, &[(3, 78.0)][..], false), // just out, although it is 10% of the results
            (10, &[(3, 10.0)], false),     // a glitch, however far it is
            (10, &[(3, 77.0), (4, 77.0)], true),
            (10, &[(3, 78.0), (6, 78.5), (8, 79.0)], false),
            (10, &[(3, 79.0), (4, 79.0), (5, 79.0)], true), // but it stays there
            (10, &[(3, 79.0), (4, 60.0), (5, 79.0)], true),
            (10, &[(8, 79.0), (9, 79.0)], false),
            (10, &[(7, 79.0), (8, 79.0), (9, 79.0)], true),
            (100, &[(50, 34.0), (51, 34.0)], false), // 2% of the results
            (100, &[(50, 34.0), (51, 33.0)], true),  // 3 times worse
            (100, &[(99, 77.0)], true),              // the last one
            (100, &[(99, 78.0)], false),             // just out
        ] {
            assert_eq!(found("flat", false, n, at), problem, "{n}: {at:?}");
        }
        assert!(!found("flat", true, 100, &[(50, 299.0), (51, 299.0)]) && found("flat", true, 100, &[(50, 300.0), (51, 299.0)]));
        // A result with errors is a problem of another kind, so it is not very far
        let mut scores = vec![Some(100.0); 100];
        (scores[50], scores[51]) = (Some(0.0), Some(0.0));
        let expected = Expected { tolerance: None, ..expect("flat", None, false) };
        let mut errors = vec![false; 100];
        let out = |errors: &[bool]| check(&expected, false, None, &scores, errors).get("out").clone();
        assert_eq!(out(&errors), J::from(vec![50i64, 51]));
        (errors[50], errors[51]) = (true, true);
        assert_eq!(out(&errors), J::from(Vec::<i64>::new()));
        // The middle of a limit is the limit: the zone is up to 120 again
        assert!(!found("below-100", true, 10, &[(9, 122.0)]) && found("below-100", true, 10, &[(9, 123.0)]));
        // Nothing is just out of zero or far from it, only the number of the points matters
        let zero = |n: usize| {
            let scores: Vec<_> = (0..n).map(|n| Some(if n == 3 || n == 4 { 500.0 } else { 0.0 })).collect();
            check(&Expected { growth: "zero".to_owned(), ..Expected::default() }, true, None, &scores, &[]).get("tolerated").clone()
        };
        assert_eq!([zero(100), zero(10)], [J::from(vec![3i64, 4]), J::from(Vec::<i64>::new())]);
    }

    #[test]
    fn threshold() {
        assert_eq!(check(&Expected::default(), false, None, &[Some(1.0)], &[]), J::Null);
        let of = |name, threshold| check(&expect(name, threshold, false), false, None, &[Some(1.0)], &[]).get("threshold").clone();
        assert_eq!([of("flat", None), of("flat", Some(5.0)), of("below-5", None)], [J::Float(20.0), J::Float(5.0), J::Float(0.0)]);
        assert_eq!(of("zero", Some(50.0)), J::Float(0.0)); // it is always exact
    }
}
