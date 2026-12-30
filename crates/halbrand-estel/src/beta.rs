//! The beta and Student t distributions, as far as intervals need them.

/// `ln Γ(x)` for `x > 0`, by the Lanczos approximation with nine terms.
fn ln_gamma(x: f64) -> f64 {
    const G: f64 = 7.0;
    const FIRST: f64 = 0.999_999_999_999_809_9;
    const REST: [f64; 8] = [
        676.520_368_121_885_1,
        -1_259.139_216_722_402_8,
        771.323_428_777_653_1,
        -176.615_029_162_140_6,
        12.507_343_278_686_905,
        -0.138_571_095_265_720_12,
        9.984_369_578_019_572e-6,
        1.505_632_735_149_311_6e-7,
    ];
    let mut series = FIRST;
    for (i, term) in REST.iter().enumerate() {
        series += term / (x + i as f64);
    }
    let t = x + G - 0.5;
    0.5 * (2.0 * std::f64::consts::PI).ln() + (x - 0.5) * t.ln() - t + series.ln()
}

/// The continued fraction of the incomplete beta function, by Lentz's method.
fn continued_fraction(a: f64, b: f64, x: f64) -> f64 {
    const MOST_STEPS: usize = 1_000_000;
    let away_from_zero = |v: f64| if v.abs() < 1e-300 { 1e-300 } else { v };
    let mut c = 1.0;
    let mut d = 1.0 / away_from_zero(1.0 - (a + b) * x / (a + 1.0));
    let mut value = d;
    for step in 1..=MOST_STEPS {
        let m = step as f64;
        let even = m * (b - m) * x / ((a + 2.0 * m - 1.0) * (a + 2.0 * m));
        let odd = -(a + m) * (a + b + m) * x / ((a + 2.0 * m) * (a + 2.0 * m + 1.0));
        let mut change = 1.0;
        for term in [even, odd] {
            d = 1.0 / away_from_zero(1.0 + term * d);
            c = away_from_zero(1.0 + term / c);
            change = c * d;
            value *= change;
        }
        if (change - 1.0).abs() < 1e-15 {
            break;
        }
    }
    value
}

/// The chance that a beta variable with shapes `a, b > 0` is at most `x`.
pub(crate) fn beta_cdf(a: f64, b: f64, x: f64) -> f64 {
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    let front = ln_gamma(a + b) - ln_gamma(a) - ln_gamma(b) + a * x.ln() + b * (-x).ln_1p();
    // The fraction converges fast on one side of the bulk, so mirror the other side.
    if x < (a + 1.0) / (a + b + 2.0) {
        front.exp() * continued_fraction(a, b, x) / a
    } else {
        1.0 - front.exp() * continued_fraction(b, a, 1.0 - x) / b
    }
}

/// The `x` that a beta variable stays below with chance `p`.
pub(crate) fn beta_quantile(p: f64, a: f64, b: f64) -> f64 {
    const MOST_HALVINGS: usize = 200;
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..MOST_HALVINGS {
        let middle = 0.5 * (low + high);
        if middle <= low || middle >= high {
            break;
        }
        if beta_cdf(a, b, middle) < p {
            low = middle;
        } else {
            high = middle;
        }
    }
    0.5 * (low + high)
}

/// The square of the value that Student's t exceeds in size with chance `alpha`.
pub(crate) fn t_critical_squared(alpha: f64, degrees: f64) -> f64 {
    let rest = beta_quantile(alpha, degrees / 2.0, 0.5);
    if rest < 0.5 {
        return degrees * (1.0 - rest) / rest;
    }
    // With many degrees `rest` is close to 1, so take its distance from 1 directly.
    let share = beta_quantile(1.0 - alpha, 0.5, degrees / 2.0);
    degrees * share / (1.0 - share)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(got: f64, expected: f64, tolerance: f64) {
        let error = ((got - expected) / expected).abs();
        assert!(error < tolerance, "{got} is not {expected}");
    }

    // The expected values are from SciPy 1.18.

    #[test]
    fn cdf_matches_reference_values() {
        for (a, b, x, expected) in [
            (2.5, 3.5, 0.4, 0.486_904_191_526_117_3),
            (0.5, 0.5, 0.1, 0.204_832_764_699_133_45),
            (80.0, 21.0, 0.85, 0.933_680_234_181_118_2),
        ] {
            close(beta_cdf(a, b, x), expected, 1e-12);
        }
        close(beta_cdf(1e4, 2e4, 0.334), 0.597_246_422_953_115_6, 1e-9);
        close(beta_cdf(5e8, 5e8, 0.50001), 0.736_455_371_534_827_2, 1e-5);
        assert_eq!(beta_cdf(2.0, 3.0, 0.0), 0.0);
        assert_eq!(beta_cdf(2.0, 3.0, 1.0), 1.0);
    }

    #[test]
    fn quantile_matches_reference_values() {
        for (p, a, b, expected) in [
            (0.025, 8.0, 3.0, 0.443_904_537_692_358_5),
            (0.975, 9.0, 2.0, 0.974_789_273_673_166_6),
            (0.025, 3.7, 1.3, 0.325_820_076_850_426_4),
            (0.5, 120.5, 30.25, 0.800_662_725_217_192_3),
            (1e-9, 2.0, 5.0, 8.165_054_699_768_939e-6),
        ] {
            close(beta_quantile(p, a, b), expected, 1e-12);
        }
    }

    #[test]
    fn t_matches_reference_values() {
        for (alpha, degrees, expected) in [
            (0.05, 1.0, 161.447_638_797_588_5),
            (0.05, 2.0, 18.512_820_512_820_51),
            (0.05, 9.0, 5.117_355_029_199_228),
            (0.01, 30.0, 7.562_476_094_638_634),
            (1e-6, 4.0, 2_446.156_749_854_405_5),
        ] {
            close(t_critical_squared(alpha, degrees), expected, 1e-11);
        }
        close(t_critical_squared(0.05, 1e6), 3.841_468_119_843_163_3, 1e-8);
    }
}
