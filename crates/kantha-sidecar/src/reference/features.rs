//! Frames of sound turned into numbers about the voice, all in whole numbers:
//!
//! 1. Pre-emphasis (`y[n] = x[n] - 31/32 x[n-1]`) lifts the high frequencies, so the spectral
//!    tilt every voice shares does not swamp what tells voices apart.
//! 2. Frames of 256 samples (16 ms at 16 kHz) every 160 samples (10 ms), with a Hann window.
//! 3. The power of each frequency bin from 125 Hz to 4 kHz by a discrete Fourier transform over
//!    whole-number sine tables, summed into 20 bands spaced like the mel scale.
//! 4. The base-2 logarithm of each band's power, in 1/256ths (Q8).
//! 5. A cosine transform of the 20 log powers: cepstral coefficients 1 to 12 (coefficient 0, the
//!    loudness, is left out so a louder speaker is the same speaker).
//!
//! Each frame also keeps its pitch (`pitch.rs`) and the log of its energy before pre-emphasis,
//! for voice detection: a voice whose power lies low in frequency must not look quieter than
//! it is.

use crate::reference::pitch::pitch_log_q8;
use crate::reference::trig::{cosine_table, sine_table};

/// The only sample rate the reference backend takes.
pub(crate) const SAMPLE_RATE: u32 = 16_000;
/// Samples in a frame, and points of the transform.
pub(crate) const FRAME_SAMPLES: usize = 256;
/// Samples from one frame's start to the next.
pub(crate) const HOP_SAMPLES: usize = 160;
/// Samples the pitch of a frame is measured over, from the frame's start: 32 ms, enough for
/// two and a half periods of the lowest pitch.
const PITCH_SAMPLES: usize = 512;
/// Cepstral coefficients kept per frame.
pub(crate) const CEPSTRA: usize = 12;
/// Band edges in transform bins (62.5 Hz each at 16 kHz): 20 bands from 125 Hz to 4 kHz.
const BAND_EDGES: [usize; 21] = [
    2, 3, 4, 5, 6, 7, 8, 9, 11, 13, 15, 17, 20, 23, 27, 31, 36, 42, 48, 56, 64,
];
/// Bands.
const BANDS: usize = 20;
/// Bits a Q15 product is shifted back by.
const Q15_BITS: u32 = 15;
/// Pre-emphasis: the previous sample times 31, shifted right by this many bits (31/32).
const EMPHASIS_BITS: u32 = 5;

/// One frame's numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Frame {
    /// The log of the frame's energy, in Q8.
    pub energy: i32,
    /// Cepstral coefficients 1 to 12.
    pub cepstrum: [i32; CEPSTRA],
    /// The base-2 log of its pitch in Q8, when it is voiced.
    pub pitch: Option<i32>,
}

/// The tables the analysis needs, made once.
pub(crate) struct Analyser {
    window: Vec<i32>,
    cosines: Vec<i32>,
    sines: Vec<i32>,
    band_cosines: Vec<i32>,
}

impl Analyser {
    /// The tables.
    pub(crate) fn new() -> Analyser {
        let cosines = cosine_table(FRAME_SAMPLES);
        let window = cosines
            .iter()
            .map(|cosine| {
                let raised = 32_768_i64.saturating_sub(i64::from(*cosine));
                i32::try_from(raised.wrapping_shr(1)).unwrap_or(0)
            })
            .collect();
        Analyser {
            window,
            sines: sine_table(FRAME_SAMPLES),
            cosines,
            band_cosines: cosine_table(BANDS.saturating_mul(4)),
        }
    }

    /// The frames of `pcm`: one every hop, each a whole frame long.
    pub(crate) fn frames(&self, pcm: &[i16]) -> Vec<Frame> {
        let emphasised = emphasise(pcm);
        let count = emphasised
            .len()
            .saturating_sub(FRAME_SAMPLES)
            .checked_div(HOP_SAMPLES)
            .map_or(0, |hops| hops.saturating_add(1));
        let count = if emphasised.len() < FRAME_SAMPLES {
            0
        } else {
            count
        };
        (0..count)
            .filter_map(|index| {
                let start = index.saturating_mul(HOP_SAMPLES);
                let end = start.saturating_add(FRAME_SAMPLES);
                let mut frame = self.frame(emphasised.get(start..end)?);
                frame.energy = raw_energy(pcm.get(start..end)?);
                let pitch_end = start.saturating_add(PITCH_SAMPLES).min(pcm.len());
                frame.pitch = pitch_log_q8(pcm.get(start..pitch_end)?);
                Some(frame)
            })
            .collect()
    }

    /// One frame's numbers.
    fn frame(&self, samples: &[i32]) -> Frame {
        let windowed: Vec<i64> = samples
            .iter()
            .zip(&self.window)
            .map(|(sample, weight)| {
                i64::from(*sample)
                    .saturating_mul(i64::from(*weight))
                    .wrapping_shr(Q15_BITS)
            })
            .collect();
        let bands = self.band_logs(&windowed);
        Frame {
            energy: 0,
            cepstrum: self.cepstrum(&bands),
            pitch: None,
        }
    }

    /// The log power of each band.
    fn band_logs(&self, windowed: &[i64]) -> [i32; BANDS] {
        let mut logs = [0_i32; BANDS];
        for (band, log) in logs.iter_mut().enumerate() {
            let low = BAND_EDGES.get(band).copied().unwrap_or(0);
            let high = BAND_EDGES.get(band.saturating_add(1)).copied().unwrap_or(0);
            let power = (low..high)
                .map(|bin| self.bin_power(windowed, bin))
                .fold(0, u128::saturating_add);
            *log = log2_q8(power.saturating_add(1));
        }
        logs
    }

    /// The power of one transform bin.
    fn bin_power(&self, windowed: &[i64], bin: usize) -> u128 {
        let mut real: i64 = 0;
        let mut imaginary: i64 = 0;
        for (index, value) in windowed.iter().enumerate() {
            // FRAME_SAMPLES is a power of two: the angle wraps with a mask.
            let step = bin.wrapping_mul(index) & FRAME_SAMPLES.saturating_sub(1);
            let cosine = i64::from(self.cosines.get(step).copied().unwrap_or(0));
            let sine = i64::from(self.sines.get(step).copied().unwrap_or(0));
            real = real.saturating_add(value.saturating_mul(cosine));
            imaginary = imaginary.saturating_sub(value.saturating_mul(sine));
        }
        let real = u128::from(real.wrapping_shr(Q15_BITS).unsigned_abs());
        let imaginary = u128::from(imaginary.wrapping_shr(Q15_BITS).unsigned_abs());
        real.saturating_mul(real)
            .saturating_add(imaginary.saturating_mul(imaginary))
    }

    /// Cepstral coefficients 1 to 12 of the band logs: `c_j = Σ_b L_b cos(π j (2b + 1) / 40)`.
    fn cepstrum(&self, bands: &[i32; BANDS]) -> [i32; CEPSTRA] {
        let steps = BANDS.saturating_mul(4);
        let mut cepstrum = [0_i32; CEPSTRA];
        for (index, coefficient) in cepstrum.iter_mut().enumerate() {
            let order = index.saturating_add(1);
            let sum = bands
                .iter()
                .enumerate()
                .map(|(band, log)| {
                    let step = order
                        .saturating_mul(band.saturating_mul(2).saturating_add(1))
                        .checked_rem(steps)
                        .unwrap_or(0);
                    let cosine = self.band_cosines.get(step).copied().unwrap_or(0);
                    i64::from(*log).saturating_mul(i64::from(cosine))
                })
                .fold(0_i64, i64::saturating_add);
            *coefficient = i32::try_from(sum.wrapping_shr(Q15_BITS)).unwrap_or(0);
        }
        cepstrum
    }
}

/// The base-2 logarithm in Q8 (1/256ths), from the top bit and the next eight; 0 for 0.
pub(crate) fn log2_q8(value: u128) -> i32 {
    if value == 0 {
        return 0;
    }
    let top = 127_u32.saturating_sub(value.leading_zeros());
    let aligned = if top >= 8 {
        value.wrapping_shr(top.saturating_sub(8))
    } else {
        value.wrapping_shl(8_u32.saturating_sub(top))
    };
    let fraction = aligned & 0xFF;
    let whole = i32::try_from(top).unwrap_or(0).saturating_mul(256);
    whole.saturating_add(i32::try_from(fraction).unwrap_or(0))
}

/// The log energy of a frame's samples as they came, in Q8.
fn raw_energy(samples: &[i16]) -> i32 {
    let energy = samples
        .iter()
        .map(|sample| {
            let size = u128::from(sample.unsigned_abs());
            size.saturating_mul(size)
        })
        .fold(0, u128::saturating_add);
    log2_q8(energy)
}

/// Pre-emphasis: each sample less 31/32 of the one before.
fn emphasise(pcm: &[i16]) -> Vec<i32> {
    let mut previous = 0_i32;
    pcm.iter()
        .map(|sample| {
            let current = i32::from(*sample);
            let lifted =
                current.saturating_sub(previous.saturating_mul(31).wrapping_shr(EMPHASIS_BITS));
            previous = current;
            lifted
        })
        .collect()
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

    #[test]
    fn the_log_is_close_to_the_true_log() {
        assert_eq!(log2_q8(1), 0);
        assert_eq!(log2_q8(2), 256);
        assert_eq!(log2_q8(1 << 40), 40 * 256);
        let three = log2_q8(3);
        assert!((three - 406).abs() <= 25, "{three}");
    }

    #[test]
    fn a_tone_puts_its_power_in_its_own_band() {
        let analyser = Analyser::new();
        // 1 kHz is bin 16, in band 10 (bins 15 and 16).
        let tone: Vec<i16> = (0..1_600)
            .map(|n| {
                ((n as f64 * 2.0 * std::f64::consts::PI * 1000.0 / 16_000.0).sin() * 8000.0) as i16
            })
            .collect();
        let frames = analyser.frames(&tone);
        assert_eq!(frames.len(), (1_600 - 256) / 160 + 1);
        let emphasised = emphasise(&tone);
        let windowed: Vec<i64> = emphasised[..256]
            .iter()
            .zip(&analyser.window)
            .map(|(x, w)| (i64::from(*x) * i64::from(*w)) >> 15)
            .collect();
        let logs = analyser.band_logs(&windowed);
        let loudest = (0..BANDS).max_by_key(|band| logs[*band]).unwrap();
        assert_eq!(loudest, 10);
        assert!(analyser.frames(&tone[..255]).is_empty());
    }
}
