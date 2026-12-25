//! Finds the function that looks like the series of a chart: a line or a hyperbola
use crate::error::{Error, Res};
use crate::py::{Dict, J, round_to};
use crate::{stats, train_data};

const EPS: f64 = 1e-3;
const DIGITS: usize = 3;

struct Series {
    incline: f64,
    mse_lin: f64,
    mse_hyp: f64,
    first_is_max: bool,
    outliers: Vec<f64>,
    fails: Vec<J>,
}

fn fit(points: &J) -> Res<Series> {
    let (mut x, mut y, mut fails) = (vec![], vec![], vec![]);
    for p in points.as_list().unwrap_or_default() {
        if !matches!(p, J::List(_) | J::Dict(_)) {
            break; // the rest of the series is not known
        }
        let (px, py, failed) = train_data::point(p).ok_or_else(|| Error::Value(format!("a wrong point: {}", p.repr())))?;
        x.push(px);
        y.push(py);
        if failed {
            fails.push(p.get("value").clone());
        }
    }
    if x.is_empty() {
        return Err(Error::Value("there are no points".into()));
    }
    let (mean_y, max_y, std_y) = (stats::mean(&y), stats::max(&y), stats::std(&y));
    if x[0].abs() < EPS {
        x[0] += EPS;
    }
    let mse = |f: &dyn Fn(f64) -> f64| {
        let squares: Vec<f64> = x.iter().zip(&y).map(|(x, y)| (y - f(*x)).powi(2)).collect();
        let mse = stats::mean(&squares);
        if max_y.abs() > EPS { mse / (max_y * max_y) } else { mse }
    };
    // y = a / x + c
    let (a, c) = stats::hyperbola_fit(&x, &y)?;
    let mse_hyp = mse(&|x| a / x + c);
    // y = k * x + b
    let (k, b) = stats::linear_fit(&x, &y);
    let mse_lin = mse(&|x| k * x + b);
    let outliers = x.iter().zip(&y).filter(|(_, y)| (*y - mean_y).abs() >= 3.0 * std_y).map(|(x, _)| *x).collect();
    Ok(Series { incline: k, mse_lin, mse_hyp, first_is_max: max_y == y[0], outliers, fails })
}

/// data: {id: [[x, y], ...]}
pub fn analyze(data: &Dict) -> Res<J> {
    let mut all = vec![];
    for (id, points) in &data.0 {
        all.push((id, fit(points)?));
    }
    let values: Vec<f64> = all.iter().flat_map(|(_, s)| [s.mse_lin, s.mse_hyp]).collect();
    let (min, max) = (stats::min(&values), stats::max(&values));
    let (low, med) = (min + (max - min) / 4.0, min + (max - min) / 2.0);

    let mut ret = Dict::default();
    for (id, s) in all {
        let is_falling = s.incline < 0.0;
        let is_hyp = is_falling && s.first_is_max && s.mse_lin > s.mse_hyp;
        let mse = if is_hyp { s.mse_hyp } else { s.mse_lin };
        let mut d = Dict::default();
        d.set("incline", round_to(s.incline, DIGITS));
        d.set("mse_lin", round_to(s.mse_lin, DIGITS));
        d.set("mse_hyp", round_to(s.mse_hyp, DIGITS));
        if !is_falling {
            d.set("first_is_max", i32::from(s.first_is_max));
        }
        if !s.outliers.is_empty() {
            d.set("outliers", s.outliers.iter().map(|x| round_to(*x, DIGITS)).collect::<Vec<_>>());
        }
        if !s.fails.is_empty() {
            d.set("fails", s.fails);
        }
        d.set("type", if is_hyp { "hyp" } else { "lin" });
        d.set(
            "confidence",
            if mse < low {
                "high"
            } else if low < mse && mse < med {
                "med"
            } else {
                "low"
            },
        );
        ret.set(id, d);
    }
    Ok(J::Dict(ret))
}
