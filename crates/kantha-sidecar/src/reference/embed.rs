//! Voice statistics: each voiced stretch is measured in windows of one second, one every quarter
//! of a second, and each window is described by the mean of its frames' cepstral coefficients
//! and its median pitch: 13 whole numbers that differ between voices more than within one. A
//! second covers several vowels, so what is said moves the numbers less than who says it; each
//! window speaks only for the frames nearer its centre than any other window's, so speaker
//! changes are still placed to within about an eighth of a second of a window edge.
//!
//! The pitch enters as its distance from 150 Hz (the middle of adult speaking pitch) in octaves,
//! weighted so that an octave counts more than half as much as the whole spectral envelope; the
//! envelope alone changes with every vowel nearly as much as between voices. (The spreads of
//! the coefficients were tried too: being positive for every voice, they made all voices look
//! alike to the cosine.)

use std::ops::Range;

use crate::reference::features::{CEPSTRA, Frame};

/// Frames a window is measured over: one second.
pub(crate) const WINDOW_FRAMES: usize = 100;
/// Frames from one window's start to the next: a quarter of a second.
pub(crate) const STEP_FRAMES: usize = 25;
/// Numbers in an embedding: the mean of each cepstral coefficient, then the pitch.
pub(crate) const EMBEDDING_VALUES: usize = 13;
/// log2(150 Hz) in Q8: the pitch that counts as 0.
const PITCH_CENTRE_Q8: i64 = 1_851;
/// What one Q8 step of log pitch counts for in the embedding: an octave is 256 steps, so about
/// 6,000, more than half the size of a typical cepstral mean vector.
const PITCH_WEIGHT: i64 = 24;

/// A window of a voiced stretch, and its embedding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Window {
    /// The frames it speaks for: those nearer its centre than any other window's.
    pub frames: Range<usize>,
    /// The index of its voiced stretch.
    pub region: usize,
    /// Its embedding.
    pub embedding: Vec<i16>,
}

/// The windows of every voiced stretch, in order. A stretch shorter than a window is one
/// window.
pub(crate) fn windows(frames: &[Frame], regions: &[Range<usize>]) -> Vec<Window> {
    let mut windows = Vec::new();
    for (region, range) in regions.iter().enumerate() {
        let measured: Vec<Range<usize>> = window_starts(range)
            .into_iter()
            .map(|start| start..start.saturating_add(WINDOW_FRAMES).min(range.end))
            .collect();
        for (seen, spoken) in measured.iter().zip(cores(range, &measured)) {
            let Some(stretch) = frames
                .get(seen.clone())
                .filter(|stretch| !stretch.is_empty())
            else {
                continue;
            };
            if spoken.is_empty() {
                continue;
            }
            windows.push(Window {
                frames: spoken,
                region,
                embedding: embedding(stretch),
            });
        }
    }
    windows
}

/// Where the windows of a stretch start: every step while a whole window fits, and one more
/// ending at the stretch's end when the last left frames over.
fn window_starts(range: &Range<usize>) -> Vec<usize> {
    let Some(last) = range
        .end
        .checked_sub(WINDOW_FRAMES)
        .filter(|last| *last > range.start)
    else {
        return vec![range.start];
    };
    let mut starts: Vec<usize> = (range.start..=last).step_by(STEP_FRAMES).collect();
    if starts.last() != Some(&last) {
        starts.push(last);
    }
    starts
}

/// The frames each window speaks for: from the midpoint between its centre and the one before
/// to the midpoint with the one after; the first from the stretch's start, the last to its end.
fn cores(range: &Range<usize>, measured: &[Range<usize>]) -> Vec<Range<usize>> {
    let centres: Vec<usize> = measured
        .iter()
        .map(|seen| middle(seen.start, seen.end))
        .collect();
    let mut edges = vec![range.start];
    edges.extend(centres.windows(2).filter_map(|pair| match pair {
        [left, right] => Some(middle(*left, *right)),
        _ => None,
    }));
    edges.push(range.end);
    edges
        .windows(2)
        .filter_map(|pair| match pair {
            [start, end] => Some(*start..*end),
            _ => None,
        })
        .collect()
}

/// The middle of two frame numbers, rounded down.
fn middle(low: usize, high: usize) -> usize {
    low.saturating_add(high.saturating_sub(low).checked_div(2).unwrap_or(0))
}

/// The mean of each cepstral coefficient over `frames`, then the weighted pitch (0 when no frame
/// has one); zeros for no frame.
pub(crate) fn embedding(frames: &[Frame]) -> Vec<i16> {
    let count = i64::try_from(frames.len()).unwrap_or(i64::MAX);
    let mut values: Vec<i16> = (0..CEPSTRA)
        .map(|coefficient| {
            let sum = frames
                .iter()
                .map(|frame| i64::from(frame.cepstrum.get(coefficient).copied().unwrap_or(0)))
                .fold(0_i64, i64::saturating_add);
            clamp16(sum.checked_div(count).unwrap_or(0))
        })
        .collect();
    values.push(clamp16(pitch_value(frames)));
    values
}

/// The weighted distance of the median pitch of `frames` from the centre; 0 when none has one.
/// The median, not the mean: a frame now and then measured an octave off must not move it.
fn pitch_value(frames: &[Frame]) -> i64 {
    let mut pitches: Vec<i64> = frames
        .iter()
        .filter_map(|frame| frame.pitch.map(i64::from))
        .collect();
    pitches.sort_unstable();
    let Some(median) = pitches.get(pitches.len().checked_div(2).unwrap_or(0)) else {
        return 0;
    };
    median
        .saturating_sub(PITCH_CENTRE_Q8)
        .saturating_mul(PITCH_WEIGHT)
}

/// The mean of several embeddings, each weighted by `weight`; zeros for none.
pub(crate) fn mean_embedding<'a>(embeddings: impl Iterator<Item = (&'a [i16], u64)>) -> Vec<i16> {
    let mut sums = [0_i64; EMBEDDING_VALUES];
    let mut total = 0_i64;
    for (embedding, weight) in embeddings {
        let weight = i64::try_from(weight).unwrap_or(0);
        total = total.saturating_add(weight);
        for (sum, value) in sums.iter_mut().zip(embedding) {
            *sum = sum.saturating_add(i64::from(*value).saturating_mul(weight));
        }
    }
    sums.iter()
        .map(|sum| clamp16(sum.checked_div(total).unwrap_or(0)))
        .collect()
}

/// A value held to 16 bits.
fn clamp16(value: i64) -> i16 {
    i16::try_from(value.clamp(i64::from(i16::MIN), i64::from(i16::MAX))).unwrap_or(0)
}
