//! Pitch by autocorrelation, in whole numbers. The sound is halved to 8 kHz (each pair of samples
//! averaged), then for every lag from 2 ms to 12.5 ms (500 Hz down to 80 Hz) the normalised
//! correlation of the frame with itself that lag later is measured. The pitch is the shortest
//! lag whose correlation is within a tenth of the best one (so a period twice as long, which
//! correlates as well, is not taken for the pitch), when the best reaches one half: below that
//! the frame is not voiced.

use crate::reference::features::log2_q8;

/// The shortest lag at 8 kHz: 500 Hz.
const LAG_MIN: usize = 16;
/// The longest lag at 8 kHz: 80 Hz.
const LAG_MAX: usize = 100;
/// The rate the pitch is measured at.
const HALVED_RATE: u128 = 8_000;
/// Correlation, in thousandths, a frame needs to be voiced.
const VOICED_PERMILLE: i128 = 500;
/// A lag within this many thousandths of the best correlation counts as good as the best.
const NEAR_BEST_PERMILLE: i128 = 900;

/// The base-2 log of the pitch of `samples` (at 16 kHz) in Q8, when the frame is voiced.
pub(crate) fn pitch_log_q8(samples: &[i16]) -> Option<i32> {
    let halved: Vec<i64> = samples
        .chunks_exact(2)
        .map(|pair| {
            pair.iter()
                .map(|sample| i64::from(*sample))
                .fold(0, i64::saturating_add)
        })
        .collect();
    let scores: Vec<(usize, i128)> = (LAG_MIN..=LAG_MAX)
        .filter_map(|lag| Some((lag, correlation(&halved, lag)?)))
        .collect();
    let best = scores.iter().map(|(_, score)| *score).max()?;
    if best < VOICED_PERMILLE {
        return None;
    }
    let near = best.saturating_mul(NEAR_BEST_PERMILLE).checked_div(1000)?;
    let (lag, _) = scores.iter().find(|(_, score)| *score >= near)?;
    let lag = u128::try_from(*lag).ok()?;
    // log2(8000 / lag) = log2(8000 << 16) - log2(lag << 16), each in Q8.
    let rate = log2_q8(HALVED_RATE.checked_shl(16)?);
    Some(rate.saturating_sub(log2_q8(lag.checked_shl(16)?)))
}

/// The normalised correlation of `values` with itself `lag` later, in thousandths; none when
/// either part is silent or too short.
fn correlation(values: &[i64], lag: usize) -> Option<i128> {
    let later = values.get(lag..)?;
    if later.len() < lag {
        return None;
    }
    let mut product: i128 = 0;
    let mut early_energy: u128 = 0;
    let mut late_energy: u128 = 0;
    for (early, late) in values.iter().zip(later) {
        product = product.saturating_add(i128::from(*early).saturating_mul(i128::from(*late)));
        early_energy = early_energy.saturating_add(square(*early));
        late_energy = late_energy.saturating_add(square(*late));
    }
    let norm = i128::try_from(early_energy.checked_mul(late_energy)?.isqrt()).ok()?;
    if norm == 0 {
        return None;
    }
    product.checked_mul(1000)?.checked_div(norm)
}

/// A value squared.
fn square(value: i64) -> u128 {
    let size = u128::from(value.unsigned_abs());
    size.saturating_mul(size)
}

#[cfg(test)]
#[allow(
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::float_arithmetic,
    clippy::cast_possible_truncation,
    unused_results
)]
mod tests {
    use super::*;

    fn tone(hz: f64) -> Vec<i16> {
        (0..512)
            .map(|n| {
                let phase = (n as f64 * hz / 16_000.0).fract();
                // A sawtooth: rich in harmonics, as a voice is.
                ((phase - 0.5) * 12_000.0) as i16
            })
            .collect()
    }

    #[test]
    fn the_pitch_of_a_tone_is_found_and_silence_has_none() {
        for hz in [100.0, 150.0, 220.0, 400.0] {
            let found = pitch_log_q8(&tone(hz)).unwrap();
            let truth = (hz.log2() * 256.0) as i32;
            assert!((found - truth).abs() <= 20, "{hz} Hz: {found} vs {truth}");
        }
        assert_eq!(pitch_log_q8(&[0; 512]), None);
    }
}
