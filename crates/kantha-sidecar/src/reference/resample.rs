//! Sound at another sample rate brought to the 16 kHz the reference backend works at, in whole
//! numbers, so the same sound gives the same samples on every machine.
//!
//! A rational resampler: output sample `n` stands at `n · M / L` input samples, where `L / M` is
//! 16 000 over the input rate in lowest terms (2 / 1 from 8 kHz, 160 / 441 from 44.1 kHz, 1 / 3
//! from 48 kHz). It is the sum of the 32 input samples around that point, each weighted by a
//! low-pass filter (a sinc cut at 46 % of the lower of the two rates, under a Hann window of 16
//! input samples each side). The weights are worked out once per rate for each of the `L`
//! fractional positions, in whole numbers: the sine by Bhaskara I's approximation on a fraction
//! of a half turn, π as 355/113. Each position's weights add up to exactly one (Q15), so a
//! steady level stays the same level.
//!
//! The filter is plain: its stop band is about 40 dB down, which is far more than the backend's
//! features (band powers up to 4 kHz) can tell apart.

/// The sample rates the reference backend takes, in hertz; anything else is refused.
pub const REFERENCE_SAMPLE_RATES: [u32; 4] = [8_000, 16_000, 44_100, 48_000];

/// The rate the backend works at.
pub(crate) const WORKING_RATE: u32 = 16_000;
/// Input samples weighted on each side of an output sample's position.
const TAPS_HALF: usize = 16;
/// Weights per fractional position: `2 · TAPS_HALF`.
const TAPS: usize = 32;
/// Bits of the weights' fixed point (Q15).
const WEIGHT_BITS: u32 = 15;
/// A weight of one, in Q15.
const WEIGHT_ONE: i128 = 32_768;
/// Half a unit of the output, before it is shifted back from Q15.
const WEIGHT_HALF: i64 = 16_384;
/// Bits of the fixed point the weights are worked out in (Q30).
const WORK_BITS: u32 = 30;
/// One, in Q30.
const WORK_ONE: i128 = 1_073_741_824;
/// π as a fraction: 355/113, within a ten-millionth.
const PI_NUMERATOR: i128 = 355;
/// π as a fraction: its denominator.
const PI_DENOMINATOR: i128 = 113;
/// The cut-off, in fiftieths of the lower rate: 23/50 is 46 %, a little under half.
const CUTOFF_FIFTIETHS: i128 = 23;

/// A resampler from one rate to [`WORKING_RATE`].
pub(crate) struct Resampler {
    /// Output samples per `step` input samples: `L`.
    phases: u64,
    /// Input samples per `phases` output samples: `M`.
    step: u64,
    /// `TAPS` weights for each of the `phases` fractional positions, in Q15.
    weights: Vec<i32>,
}

impl Resampler {
    /// The resampler from `rate`; none for a rate the backend does not take or the working
    /// rate itself.
    pub(crate) fn new(rate: u32) -> Option<Resampler> {
        if rate == WORKING_RATE || !REFERENCE_SAMPLE_RATES.contains(&rate) {
            return None;
        }
        let common = greatest_common_divisor(rate, WORKING_RATE);
        let phases = WORKING_RATE.checked_div(common)?;
        let step = rate.checked_div(common)?;
        let cutoff_hz = i128::from(rate.min(WORKING_RATE))
            .checked_mul(CUTOFF_FIFTIETHS)?
            .checked_div(50)?;
        let mut weights = Vec::with_capacity(usize::try_from(phases).ok()?.saturating_mul(TAPS));
        for phase in 0..phases {
            let filter = Filter {
                cutoff_hz,
                rate: i128::from(rate),
                phases: i128::from(phases),
            };
            weights.extend(normalised(&filter.weights(i128::from(phase))?)?);
        }
        Some(Resampler {
            phases: u64::from(phases),
            step: u64::from(step),
            weights,
        })
    }

    /// `input` at the working rate: `input.len() · L / M` samples, rounded down.
    pub(crate) fn apply(&self, input: &[i16]) -> Vec<i16> {
        let length = u64::try_from(input.len())
            .unwrap_or(u64::MAX)
            .saturating_mul(self.phases)
            .checked_div(self.step)
            .unwrap_or(0);
        (0..length)
            .map_while(|output| self.sample(input, output))
            .collect()
    }

    /// Output sample `output`.
    fn sample(&self, input: &[i16], output: u64) -> Option<i16> {
        let position = output.checked_mul(self.step)?;
        let whole = usize::try_from(position.checked_div(self.phases)?).ok()?;
        let phase = usize::try_from(position.checked_rem(self.phases)?).ok()?;
        let first = phase.checked_mul(TAPS)?;
        let weights = self.weights.get(first..first.checked_add(TAPS)?)?;
        let mut sum: i64 = 0;
        for (tap, weight) in weights.iter().enumerate() {
            // The tap stands at input sample `whole + tap - (TAPS_HALF - 1)`; before the first
            // sample or past the last the sound is silent.
            let Some(at) = whole
                .checked_add(tap)
                .and_then(|at| at.checked_sub(TAPS_HALF.saturating_sub(1)))
            else {
                continue;
            };
            let value = i64::from(input.get(at).copied().unwrap_or(0));
            sum = sum.saturating_add(value.saturating_mul(i64::from(*weight)));
        }
        let rounded = sum.saturating_add(WEIGHT_HALF).checked_shr(WEIGHT_BITS)?;
        i16::try_from(rounded.clamp(i64::from(i16::MIN), i64::from(i16::MAX))).ok()
    }
}

/// The low-pass filter of one input rate, sampled at one fractional position.
struct Filter {
    /// The cut-off in hertz.
    cutoff_hz: i128,
    /// The input rate in hertz.
    rate: i128,
    /// Fractional positions per input sample: `L`.
    phases: i128,
}

impl Filter {
    /// The `TAPS` raw weights (Q30) of fractional position `phase`: tap `j` stands
    /// `j - (TAPS_HALF - 1) - phase / L` input samples from the output sample.
    fn weights(&self, phase: i128) -> Option<Vec<i128>> {
        let half = i128::try_from(TAPS_HALF).ok()?;
        (0..half.checked_mul(2)?)
            .map(|tap| {
                let distance = tap
                    .checked_sub(half.checked_sub(1)?)?
                    .checked_mul(self.phases)?
                    .checked_sub(phase)?;
                self.weight(distance, half)
            })
            .collect()
    }

    /// The weight `distance / L` input samples away, in Q30: the sinc times the Hann window.
    fn weight(&self, distance: i128, half: i128) -> Option<i128> {
        self.sinc(distance)?
            .checked_mul(self.window(distance, half)?)?
            .checked_shr(WORK_BITS)
    }

    /// The sinc `distance / L` input samples away, in Q30: `sin(π x) / (π x)` with
    /// `x = 2 · cutoff / rate · distance / L`.
    fn sinc(&self, distance: i128) -> Option<i128> {
        let numerator = distance.checked_mul(self.cutoff_hz)?.checked_mul(2)?;
        let denominator = self.rate.checked_mul(self.phases)?;
        if numerator == 0 {
            return Some(WORK_ONE);
        }
        sine_of_pi_times(numerator, denominator)?
            .checked_mul(PI_DENOMINATOR)?
            .checked_mul(denominator)?
            .checked_div(PI_NUMERATOR.checked_mul(numerator)?)
    }

    /// The Hann window `distance / L` input samples away, in Q30:
    /// `(1 + cos(π · distance / (L · half))) / 2`, and `cos θ = sin(θ + π/2)`.
    fn window(&self, distance: i128, half: i128) -> Option<i128> {
        let span = self.phases.checked_mul(half)?;
        let cosine = sine_of_pi_times(
            distance.checked_mul(2)?.checked_add(span)?,
            span.checked_mul(2)?,
        )?;
        WORK_ONE.checked_add(cosine)?.checked_div(2)
    }
}

/// `sin(π · numerator / denominator)` in Q30, by Bhaskara I's approximation on the half turn
/// `u` in `[0, 1)`: `sin(π u) ≈ 16 u (1 - u) / (5 - 4 u (1 - u))`; the other half turn is the
/// same, negated. None for a denominator that is not positive.
fn sine_of_pi_times(numerator: i128, denominator: i128) -> Option<i128> {
    let (within, negative) = half_turn(numerator, denominator)?;
    let product = within.checked_mul(denominator.checked_sub(within)?)?;
    let top = product.checked_mul(16)?.checked_mul(WORK_ONE)?;
    let bottom = denominator
        .checked_mul(denominator)?
        .checked_mul(5)?
        .checked_sub(product.checked_mul(4)?)?;
    let value = top.checked_div(bottom)?;
    if negative {
        value.checked_neg()
    } else {
        Some(value)
    }
}

/// Where `numerator / denominator` of a half turn falls within its half turn, in
/// `denominator`ths, and whether that half turn is the negative one.
fn half_turn(numerator: i128, denominator: i128) -> Option<(i128, bool)> {
    if denominator <= 0 {
        return None;
    }
    let within = numerator.checked_rem_euclid(denominator.checked_mul(2)?)?;
    if within >= denominator {
        Some((within.checked_sub(denominator)?, true))
    } else {
        Some((within, false))
    }
}

/// Raw weights scaled so they add up to exactly one in Q15; what the scaling rounds away goes
/// to the middle tap, the largest.
fn normalised(raw: &[i128]) -> Option<Vec<i32>> {
    let total: i128 = raw
        .iter()
        .try_fold(0_i128, |sum, value| sum.checked_add(*value))?;
    if total <= 0 {
        return None;
    }
    let one = WEIGHT_ONE;
    let mut weights: Vec<i128> = raw
        .iter()
        .map(|value| value.checked_mul(one)?.checked_div(total))
        .collect::<Option<_>>()?;
    let given: i128 = weights
        .iter()
        .try_fold(0_i128, |sum, value| sum.checked_add(*value))?;
    let middle = weights.get_mut(TAPS_HALF.saturating_sub(1))?;
    *middle = middle.checked_add(one.checked_sub(given)?)?;
    weights
        .into_iter()
        .map(|value| i32::try_from(value).ok())
        .collect()
}

/// The greatest common divisor, by Euclid's algorithm.
fn greatest_common_divisor(mut left: u32, mut right: u32) -> u32 {
    // Bounded: the remainder shrinks every turn.
    while right != 0 {
        let remainder = left.checked_rem(right).unwrap_or(0);
        left = right;
        right = remainder;
    }
    left
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::float_arithmetic,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    unused_results
)]
mod tests {
    use super::*;

    fn tone(rate: u32, hz: f64, seconds: f64) -> Vec<i16> {
        let samples = (f64::from(rate) * seconds) as usize;
        (0..samples)
            .map(|n| {
                let phase = 2.0 * std::f64::consts::PI * hz * n as f64 / f64::from(rate);
                (phase.sin() * 10_000.0) as i16
            })
            .collect()
    }

    /// The root-mean-square level of the middle half, away from the silent edges.
    fn level(samples: &[i16]) -> f64 {
        let middle = &samples[samples.len() / 4..samples.len() * 3 / 4];
        let power: f64 = middle.iter().map(|value| f64::from(*value).powi(2)).sum();
        (power / middle.len() as f64).sqrt()
    }

    // covers: REQ-KANTHA-050
    #[test]
    fn every_rate_comes_to_sixteen_kilohertz_keeping_speech_and_dropping_what_is_above() {
        for rate in [8_000, 44_100, 48_000] {
            let resampler = Resampler::new(rate).unwrap();
            let speech = resampler.apply(&tone(rate, 1_000.0, 1.0));
            assert_eq!(speech.len(), 16_000, "{rate}");
            let kept = level(&speech) / (10_000.0 / 2.0_f64.sqrt());
            assert!(
                (0.97..1.03).contains(&kept),
                "{rate}: a 1 kHz tone kept {kept}"
            );
            // The same tone resampled must be the 16 kHz tone, sample for sample, near enough.
            let direct = tone(16_000, 1_000.0, 1.0);
            let worst = speech[100..15_900]
                .iter()
                .zip(&direct[100..15_900])
                .map(|(left, right)| (i32::from(*left) - i32::from(*right)).abs())
                .max()
                .unwrap();
            assert!(worst < 300, "{rate}: off by {worst}");
        }
    }

    // covers: REQ-KANTHA-050
    #[test]
    fn what_is_above_sixteen_kilohertz_s_half_is_dropped_and_other_rates_are_not_taken() {
        for rate in [44_100, 48_000] {
            let above = Resampler::new(rate)
                .unwrap()
                .apply(&tone(rate, 12_000.0, 1.0));
            let left = level(&above) / (10_000.0 / 2.0_f64.sqrt());
            assert!(left < 0.02, "{rate}: 12 kHz left at {left}");
        }
        assert!(Resampler::new(16_000).is_none());
        assert!(Resampler::new(22_050).is_none());
    }

    // covers: REQ-KANTHA-050
    #[test]
    fn the_weights_of_every_position_add_up_to_one_and_resampling_is_deterministic() {
        for rate in [8_000, 44_100, 48_000] {
            let resampler = Resampler::new(rate).unwrap();
            for weights in resampler.weights.chunks(TAPS) {
                assert_eq!(
                    weights.iter().map(|value| i64::from(*value)).sum::<i64>(),
                    32_768
                );
            }
            let steady = vec![1_234_i16; rate as usize / 10];
            let out = resampler.apply(&steady);
            assert!(
                out[100..out.len() - 100]
                    .iter()
                    .all(|value| *value == 1_234)
            );
            let again = Resampler::new(rate).unwrap().apply(&steady);
            assert_eq!(out, again);
            // A full-scale level overshoots at its edges; it is clamped, never wrapped round.
            let loud = vec![i16::MAX; 4_000];
            let clipped = resampler.apply(&loud);
            assert!(
                clipped[100..clipped.len() - 100]
                    .iter()
                    .all(|value| *value > 32_000)
            );
        }
    }

    #[test]
    fn the_sine_of_a_fraction_of_pi_is_close() {
        for step in -40..=40 {
            let exact = (std::f64::consts::PI * f64::from(step) / 16.0).sin();
            let whole = sine_of_pi_times(i128::from(step), 16).unwrap();
            let error = (whole as f64 / f64::from(1_u32 << 30) - exact).abs();
            assert!(error < 0.002, "{step}: {error}");
        }
        assert_eq!(sine_of_pi_times(1, 0), None);
    }
}
