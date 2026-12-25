//! The same numbers as numpy and scipy give
use crate::error::{Error, Res};

/// The pairwise sum of numpy: another order of the operations gives other last digits
fn sum(a: &[f64]) -> f64 {
    if a.len() < 8 {
        return a.iter().fold(-0.0, |s, x| s + x);
    }
    if a.len() <= 128 {
        let mut r: [f64; 8] = std::array::from_fn(|n| a[n]);
        let (chunks, rest) = a[8..].as_chunks::<8>();
        for chunk in chunks {
            for (r, x) in r.iter_mut().zip(chunk) {
                *r += x;
            }
        }
        let ret = ((r[0] + r[1]) + (r[2] + r[3])) + ((r[4] + r[5]) + (r[6] + r[7]));
        return rest.iter().fold(ret, |s, x| s + x);
    }
    let half = a.len() / 2;
    let half = half - half % 8;
    sum(&a[..half]) + sum(&a[half..])
}

pub fn mean(a: &[f64]) -> f64 {
    sum(a) / a.len() as f64
}

pub fn std(a: &[f64]) -> f64 {
    let mean = mean(a);
    let squares: Vec<f64> = a.iter().map(|x| (x - mean) * (x - mean)).collect();
    self::mean(&squares).sqrt()
}

pub fn min(a: &[f64]) -> f64 {
    a.iter().copied().fold(f64::INFINITY, f64::min)
}

pub fn max(a: &[f64]) -> f64 {
    a.iter().copied().fold(f64::NEG_INFINITY, f64::max)
}

/// y = slope * x + intercept, the least squares
pub fn linear_fit(x: &[f64], y: &[f64]) -> (f64, f64) {
    let (mx, my) = (mean(x), mean(y));
    let sxx: f64 = sum(&x.iter().map(|x| (x - mx) * (x - mx)).collect::<Vec<_>>());
    let sxy: f64 = sum(&x.iter().zip(y).map(|(x, y)| (x - mx) * (y - my)).collect::<Vec<_>>());
    if sxx <= f64::EPSILON * f64::EPSILON * mx * mx * x.len() as f64 {
        // All x are the same. The solution with the smallest norm, like in numpy
        let k = my * mx / (mx * mx + 1.0);
        return (k, my / (mx * mx + 1.0));
    }
    let slope = sxy / sxx;
    (slope, my - slope * mx)
}

/// y = a / x + c. It is linear in 1 / x, so it needs no iterations
pub fn hyperbola_fit(x: &[f64], y: &[f64]) -> Res<(f64, f64)> {
    let inverse: Vec<f64> = x.iter().map(|x| 1.0 / x).collect();
    if x.len() < 2 {
        return Err(Error::Value("Improper input: func input vector length N=2 must not exceed func output vector length M=1".into()));
    }
    if !inverse.iter().chain(y).all(|v| v.is_finite()) {
        return Err(Error::Value("Residuals are not finite in the initial point.".into()));
    }
    Ok(linear_fit(&inverse, y))
}

#[allow(clippy::excessive_precision)]
fn ln_gamma(x: f64) -> f64 {
    const C: [f64; 9] = [
        0.999_999_999_999_809_93,
        676.520_368_121_885_1,
        -1_259.139_216_722_402_8,
        771.323_428_777_653_13,
        -176.615_029_162_140_59,
        12.507_343_278_686_905,
        -0.138_571_095_265_720_12,
        9.984_369_578_019_571_6e-6,
        1.505_632_735_149_311_6e-7,
    ];
    let x = x - 1.0;
    let t = x + 7.5;
    let a = C[1..].iter().enumerate().fold(C[0], |a, (i, c)| a + c / (x + i as f64 + 1.0));
    0.5 * (2.0 * std::f64::consts::PI).ln() + (x + 0.5) * t.ln() - t + a.ln()
}

/// The regularized incomplete beta function, by the continued fraction of Lentz
fn beta_inc(a: f64, b: f64, x: f64) -> f64 {
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    let front = (ln_gamma(a + b) - ln_gamma(a) - ln_gamma(b) + a * x.ln() + b * (1.0 - x).ln()).exp();
    if x > (a + 1.0) / (a + b + 2.0) {
        return 1.0 - beta_inc(b, a, 1.0 - x);
    }
    let tiny = |v: f64| if v.abs() < 1e-300 { 1e-300 } else { v };
    let mut c = 1.0;
    let mut d = 1.0 / tiny(1.0 - (a + b) * x / (a + 1.0));
    let mut f = d;
    for m in 1..=10_000 {
        let m = f64::from(m);
        let even = m * (b - m) * x / ((a + 2.0 * m - 1.0) * (a + 2.0 * m));
        d = 1.0 / tiny(1.0 + even * d);
        c = tiny(1.0 + even / c);
        f *= d * c;
        let odd = -(a + m) * (a + b + m) * x / ((a + 2.0 * m) * (a + 2.0 * m + 1.0));
        d = 1.0 / tiny(1.0 + odd * d);
        c = tiny(1.0 + odd / c);
        f *= d * c;
        if (d * c - 1.0).abs() < 1e-15 {
            break;
        }
    }
    front * f / a
}

/// The p-value of `scipy.stats.ttest_ind_from_stats` with equal variances. NaN if it can't be calculated
pub fn ttest(mean1: f64, std1: f64, n1: f64, mean2: f64, std2: f64, n2: f64) -> f64 {
    let df = n1 + n2 - 2.0;
    let part = |std: f64, n: f64| if n == 1.0 { 0.0 } else { (n - 1.0) * std * std };
    let variance = (part(std1, n1) + part(std2, n2)) / df;
    let t = (mean1 - mean2) / (variance * (1.0 / n1 + 1.0 / n2)).sqrt();
    if t.is_nan() || df.is_nan() || df <= 0.0 {
        return f64::NAN;
    }
    if t.is_infinite() { 0.0 } else { beta_inc(df / 2.0, 0.5, df / (df + t * t)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-9 * b.abs().max(1e-3), "{a} != {b}");
    }

    #[test]
    fn like_in_numpy() {
        assert_eq!(mean(&[106.921, 108.242, 108.835]), 107.999_333_333_333_33);
        assert_eq!(std(&[106.921, 108.242, 108.835]), 0.800_005_972_199_925_6);
        assert_eq!(std(&[156.231, 153.048, 155.914]), 1.431_624_329_991_01);
        let many: Vec<f64> = (0..1000).map(f64::from).collect();
        assert_eq!(mean(&many), 499.5);
    }

    #[test]
    fn like_in_scipy() {
        // scipy.stats.t.sf(abs(t), df) * 2 for the well known quantiles
        close(ttest(2.228_138_851_964_939, 1.0, 6.0, 0.0, 1.0, 6.0), {
            let t: f64 = 2.228_138_851_964_939 * 3f64.sqrt();
            beta_inc(5.0, 0.5, 10.0 / (10.0 + t * t))
        });
        close(beta_inc(5.0, 0.5, 10.0 / (10.0 + 2.228_138_851_964_939_f64.powi(2))), 0.05);
        close(beta_inc(0.5, 0.5, 1.0 / (1.0 + 12.706_204_736_432_1_f64.powi(2))), 0.05);
        assert!(ttest(1.0, 0.0, 1.0, 2.0, 0.0, 1.0).is_nan());
        assert_eq!(ttest(1.0, 0.0, 3.0, 2.0, 0.0, 3.0), 0.0);
        assert!(ttest(1.0, 0.0, 3.0, 1.0, 0.0, 3.0).is_nan());
    }

    #[test]
    fn fits() {
        let (k, b) = linear_fit(&[0.0, 1.0, 2.0], &[1.0, 3.0, 5.0]);
        close(k, 2.0);
        close(b, 1.0);
        let (a, c) = hyperbola_fit(&[1.0, 2.0, 4.0], &[5.0, 3.0, 2.0]).unwrap();
        close(a, 4.0);
        close(c, 1.0);
        assert!(hyperbola_fit(&[1.0], &[1.0]).is_err());
    }
}
