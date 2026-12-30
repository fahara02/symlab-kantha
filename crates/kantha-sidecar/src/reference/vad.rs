//! Voice detection by energy: a frame is voiced when its log energy reaches a threshold set from
//! the clip itself, then short gaps are bridged and short bursts dropped.
//!
//! The threshold is the larger of an absolute floor and the smaller of two marks: the quiet
//! level (the 10th percentile of frame energies) plus a margin, and the loud level (the 90th
//! percentile) less a drop. In a clip with pauses the first mark rules; in a clip that is all
//! speech the second keeps the softer syllables voiced.

use std::ops::Range;

use crate::reference::features::Frame;

/// How voice is told from silence. Energies are base-2 logs in Q8.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct VadSettings {
    /// Below this nothing is voiced: about -50 dB of full scale.
    pub floor: i32,
    /// Above the quiet level by this much: 3 bits, about 9 dB.
    pub margin: i32,
    /// Below the loud level by this much: 6 bits, about 18 dB (soft vowels sit well below the
    /// loud ones).
    pub drop: i32,
    /// Gaps of at most this many frames between voiced stretches are voiced too.
    pub gap_frames_max: usize,
    /// Voiced stretches shorter than this are dropped.
    pub speech_frames_min: usize,
}

impl Default for VadSettings {
    /// The values above; gaps up to 200 ms bridged, bursts under 150 ms dropped.
    fn default() -> VadSettings {
        VadSettings {
            floor: 5_120,
            margin: 768,
            drop: 1_536,
            gap_frames_max: 20,
            speech_frames_min: 15,
        }
    }
}

/// The voiced stretches of `frames`, as ranges of frame indexes, in order.
pub(crate) fn voiced_regions(frames: &[Frame], settings: VadSettings) -> Vec<Range<usize>> {
    let threshold = threshold(frames, settings);
    let mut regions: Vec<Range<usize>> = Vec::new();
    for (index, frame) in frames.iter().enumerate() {
        if frame.energy < threshold {
            continue;
        }
        let next = index.saturating_add(1);
        match regions.last_mut() {
            Some(last) if index.saturating_sub(last.end) <= settings.gap_frames_max => {
                last.end = next;
            }
            Some(_) | None => regions.push(index..next),
        }
    }
    regions.retain(|region| region.len() >= settings.speech_frames_min);
    regions
}

/// The voicing threshold of a clip; see the module comment.
fn threshold(frames: &[Frame], settings: VadSettings) -> i32 {
    let mut energies: Vec<i32> = frames.iter().map(|frame| frame.energy).collect();
    energies.sort_unstable();
    let at = |tenths: usize| {
        let index = energies
            .len()
            .saturating_mul(tenths)
            .checked_div(10)
            .unwrap_or(0);
        energies.get(index).copied().unwrap_or(0)
    };
    let quiet = at(1).saturating_add(settings.margin);
    let loud = at(9).saturating_sub(settings.drop);
    settings.floor.max(quiet.min(loud))
}
