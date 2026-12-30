//! IMA ADPCM, four bits a sample: how the lab ships its synthesized sound at a quarter of the
//! size of 16-bit samples. Decoding is whole-number arithmetic, so the page and the build
//! machine hand the reference backend exactly the same samples.
//!
//! A file is the sample count (4 bytes, little-endian), then one nibble a sample, the low nibble
//! of each byte first. The predictor starts at 0 and the step index at 0.

/// The step sizes of IMA ADPCM.
const STEPS: [i32; 89] = [
    7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66,
    73, 80, 88, 97, 107, 118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449,
    494, 544, 598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066, 2272,
    2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894, 6484, 7132, 7845, 8630, 9493,
    10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794, 32767,
];

/// How the step index moves after each nibble's magnitude.
const INDEX_MOVES: [i32; 8] = [-1, -1, -1, -1, 2, 4, 6, 8];

/// The decoder's state, which the encoder tracks too.
#[derive(Default)]
struct State {
    predicted: i32,
    index: usize,
}

impl State {
    /// The current step size.
    fn step(&self) -> i32 {
        STEPS.get(self.index).copied().unwrap_or(7)
    }

    /// Takes one nibble in and gives the sample it stands for.
    fn take(&mut self, nibble: u8) -> i16 {
        let step = self.step();
        let mut difference = step >> 3;
        if nibble & 4 != 0 {
            difference = difference.saturating_add(step);
        }
        if nibble & 2 != 0 {
            difference = difference.saturating_add(step >> 1);
        }
        if nibble & 1 != 0 {
            difference = difference.saturating_add(step >> 2);
        }
        self.predicted = if nibble & 8 != 0 {
            self.predicted.saturating_sub(difference)
        } else {
            self.predicted.saturating_add(difference)
        };
        self.predicted = self
            .predicted
            .clamp(i32::from(i16::MIN), i32::from(i16::MAX));
        let moved = INDEX_MOVES
            .get(usize::from(nibble & 7))
            .copied()
            .unwrap_or(0);
        let index = i32::try_from(self.index).unwrap_or(0).saturating_add(moved);
        self.index = usize::try_from(index.clamp(0, 88)).unwrap_or(0);
        i16::try_from(self.predicted).unwrap_or(0)
    }

    /// The nibble that comes closest to `sample` from here.
    fn nibble_for(&self, sample: i16) -> u8 {
        let step = self.step();
        let mut difference = i32::from(sample).saturating_sub(self.predicted);
        let mut nibble = 0_u8;
        if difference < 0 {
            nibble = 8;
            difference = difference.saturating_neg();
        }
        if difference >= step {
            nibble |= 4;
            difference = difference.saturating_sub(step);
        }
        if difference >= step >> 1 {
            nibble |= 2;
            difference = difference.saturating_sub(step >> 1);
        }
        if difference >= step >> 2 {
            nibble |= 1;
        }
        nibble
    }
}

/// The samples of an ADPCM file; none when it is shorter than its count says.
#[must_use]
pub fn decode(bytes: &[u8]) -> Option<Vec<i16>> {
    let (count, body) = bytes.split_first_chunk::<4>()?;
    let count = usize::try_from(u32::from_le_bytes(*count)).ok()?;
    if body.len().saturating_mul(2) < count {
        return None;
    }
    let mut state = State::default();
    let mut samples = Vec::with_capacity(count);
    for byte in body {
        for nibble in [byte & 0x0f, byte >> 4] {
            if samples.len() < count {
                samples.push(state.take(nibble));
            }
        }
    }
    Some(samples)
}

/// An ADPCM file of `samples`.
#[must_use]
pub fn encode(samples: &[i16]) -> Vec<u8> {
    let count = u32::try_from(samples.len()).unwrap_or(u32::MAX);
    let mut bytes = count.to_le_bytes().to_vec();
    let mut state = State::default();
    for pair in samples.chunks(2) {
        let mut byte = 0_u8;
        for (place, sample) in pair.iter().enumerate() {
            let nibble = state.nibble_for(*sample);
            let _decoded = state.take(nibble);
            byte |= if place == 0 { nibble } else { nibble << 4 };
        }
        bytes.push(byte);
    }
    bytes
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::arithmetic_side_effects,
    clippy::as_conversions
)]
mod tests {
    use super::*;

    #[test]
    fn a_tone_comes_back_close_and_the_same_every_time() {
        let tone: Vec<i16> = (0..3201)
            .map(|n: i32| ((n % 80) - 40).abs() * 600 - 12_000)
            .map(|value| i16::try_from(value).unwrap())
            .collect();
        let packed = encode(&tone);
        assert_eq!(packed.len(), 4 + 1601);
        let back = decode(&packed).unwrap();
        assert_eq!(back.len(), tone.len());
        assert_eq!(back, decode(&packed).unwrap());
        let late_error: i32 = tone[400..]
            .iter()
            .zip(&back[400..])
            .map(|(a, b)| (i32::from(*a) - i32::from(*b)).abs())
            .max()
            .unwrap();
        assert!(late_error < 4000, "{late_error}");
    }

    #[test]
    fn a_short_file_is_refused() {
        assert_eq!(decode(&[10, 0, 0, 0, 1]), None);
        assert_eq!(decode(&[1, 0]), None);
    }
}
