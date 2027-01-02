//! The numbers of the report

/// The weighted geometric mean of `(value, weight)`. Nothing if there is no weight, or a value is not positive
pub fn weighted_geomean(values: &[(f64, f64)]) -> Option<f64> {
    let total: f64 = values.iter().map(|(_, weight)| weight).sum();
    if total <= 0.0 || values.iter().any(|(value, weight)| *weight > 0.0 && !(*value > 0.0 && value.is_finite())) {
        return None;
    }
    let sum: f64 = values.iter().filter(|(_, weight)| *weight > 0.0).map(|(value, weight)| weight * value.ln()).sum();
    Some((sum / total).exp())
}

pub fn mean(samples: &[f64]) -> Option<f64> {
    if samples.is_empty() { None } else { Some(samples.iter().sum::<f64>() / samples.len() as f64) }
}

/// The largest distance of a sample from the mean, in percent of the mean. Nothing for one sample
pub fn deviation_pct(samples: &[f64]) -> Option<f64> {
    let mean = mean(samples).filter(|m| samples.len() > 1 && *m > 0.0)?;
    Some(samples.iter().map(|s| (s - mean).abs()).fold(0.0, f64::max) / mean * 100.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_geomean_uses_the_weights() {
        assert!((weighted_geomean(&[(2.0, 1.0), (8.0, 1.0)]).unwrap() - 4.0).abs() < 1e-12);
        assert!((weighted_geomean(&[(2.0, 1.0), (8.0, 0.5), (100.0, 0.0)]).unwrap() - 2.0_f64.powf(2.5 / 1.5)).abs() < 1e-12);
        // A test without a weight may have no score
        assert!((weighted_geomean(&[(3.0, 1.0), (0.0, 0.0)]).unwrap() - 3.0).abs() < 1e-12);
        assert_eq!(weighted_geomean(&[(3.0, 1.0), (0.0, 1.0)]), None);
        assert_eq!(weighted_geomean(&[(3.0, 0.0)]), None);
        assert_eq!(weighted_geomean(&[]), None);
    }

    #[test]
    fn the_deviation_is_the_largest_distance() {
        assert_eq!(deviation_pct(&[10.0]), None);
        assert!((deviation_pct(&[9.0, 10.0, 11.0]).unwrap() - 10.0).abs() < 1e-12);
        assert!((deviation_pct(&[10.0, 10.0, 13.0]).unwrap() - 18.181_818).abs() < 1e-5);
    }
}
