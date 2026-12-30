//! Sine and cosine tables in whole numbers (Q15: 32767 is 1), by Bhaskara I's approximation
//! `sin x = 16 x (π - x) / (5 π² - 4 x (π - x))` on the first half turn, which needs only whole
//! numbers. Its error is below 0.002, far finer than the features need, and every machine
//! computes exactly the same table.

/// One, in Q15.
pub(crate) const Q15_ONE: i64 = 32_767;

/// `sin(2π t / steps)` for `t` in `0..steps`, in Q15. `steps` is even; an odd or zero `steps`
/// gives an empty table.
pub(crate) fn sine_table(steps: usize) -> Vec<i32> {
    if steps == 0 || steps & 1 != 0 {
        return Vec::new();
    }
    (0..steps).map(|step| sine(step, steps)).collect()
}

/// `cos(2π t / steps)` for `t` in `0..steps`, in Q15: the sine a quarter turn on. `steps` is a
/// multiple of 4; anything else gives an empty table.
pub(crate) fn cosine_table(steps: usize) -> Vec<i32> {
    if steps == 0 || steps & 3 != 0 {
        return Vec::new();
    }
    let sines = sine_table(steps);
    let quarter = steps.checked_div(4).unwrap_or(0);
    (0..steps)
        .map(|step| {
            let shifted = step.saturating_add(quarter).checked_rem(steps).unwrap_or(0);
            sines.get(shifted).copied().unwrap_or(0)
        })
        .collect()
}

/// One value of the sine table.
fn sine(step: usize, steps: usize) -> i32 {
    let half = steps.checked_div(2).unwrap_or(0);
    let (within, negative) = if step < half {
        (step, false)
    } else {
        (step.saturating_sub(half), true)
    };
    let (Ok(within), Ok(half)) = (i64::try_from(within), i64::try_from(half)) else {
        return 0;
    };
    let product = within.saturating_mul(half.saturating_sub(within));
    let numerator = Q15_ONE.saturating_mul(16).saturating_mul(product);
    let denominator = half
        .saturating_mul(half)
        .saturating_mul(5)
        .saturating_sub(product.saturating_mul(4));
    let value = numerator.checked_div(denominator).unwrap_or(0);
    let signed = if negative {
        value.saturating_neg()
    } else {
        value
    };
    i32::try_from(signed).unwrap_or(0)
}

#[cfg(test)]
#[allow(
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::float_arithmetic,
    clippy::cast_precision_loss,
    unused_results
)]
mod tests {
    use super::*;

    #[test]
    fn the_tables_are_close_to_the_true_functions() {
        let steps = 256;
        let sines = sine_table(steps);
        let cosines = cosine_table(steps);
        for step in 0..steps {
            let angle = 2.0 * std::f64::consts::PI * step as f64 / steps as f64;
            let sine_error = (f64::from(sines[step]) / 32767.0 - angle.sin()).abs();
            let cosine_error = (f64::from(cosines[step]) / 32767.0 - angle.cos()).abs();
            assert!(sine_error < 0.002, "sine at {step}: {sine_error}");
            assert!(cosine_error < 0.002, "cosine at {step}: {cosine_error}");
        }
        assert!(sine_table(7).is_empty());
        assert!(cosine_table(6).is_empty());
    }
}
