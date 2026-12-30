//! Windows into turns: neighbouring windows of one voiced stretch and one cluster become one
//! turn. A turn starts where its first frame starts and ends where its last window ends; at the
//! end of a voiced stretch it runs on to the end of the stretch's last frame.

use std::ops::Range;

use kantha_core::similarity_permille;
use kantha_proto::WireTurn;

use crate::reference::embed::{Window, mean_embedding};
use crate::reference::features::{FRAME_SAMPLES, HOP_SAMPLES};
use crate::reference::frame_start;

/// One turn of a clip, before it has its session label.
pub(crate) struct Grouped {
    /// The first sample, from the clip's start.
    pub start: u64,
    /// The sample after the last.
    pub end: u64,
    /// The clip's cluster.
    pub cluster: usize,
    /// The mean embedding of its windows.
    pub embedding: Vec<i16>,
    /// Its windows' embeddings.
    members: Vec<Vec<i16>>,
}

/// A turn being built, in frames.
struct Building {
    frames: Range<usize>,
    region: usize,
    cluster: usize,
    members: Vec<(Vec<i16>, u64)>,
}

/// The turns of a clip of `samples` samples, in order.
pub(crate) fn group(
    windows: &[Window],
    local: &[usize],
    regions: &[Range<usize>],
    samples: usize,
) -> Vec<Grouped> {
    let mut building: Vec<Building> = Vec::new();
    for (window, cluster) in windows.iter().zip(local) {
        let frames = u64::try_from(window.frames.len()).unwrap_or(0);
        let member = (window.embedding.clone(), frames);
        match building.last_mut() {
            Some(last)
                if last.region == window.region
                    && last.cluster == *cluster
                    && last.frames.end == window.frames.start =>
            {
                last.frames.end = window.frames.end;
                last.members.push(member);
            }
            Some(_) | None => building.push(Building {
                frames: window.frames.clone(),
                region: window.region,
                cluster: *cluster,
                members: vec![member],
            }),
        }
    }
    let samples = u64::try_from(samples).unwrap_or(u64::MAX);
    building
        .into_iter()
        .map(|turn| finish(turn, regions, samples))
        .collect()
}

/// A built turn in samples.
fn finish(turn: Building, regions: &[Range<usize>], samples: u64) -> Grouped {
    let region_end = regions.get(turn.region).map(|region| region.end);
    let tail = u64::try_from(FRAME_SAMPLES.saturating_sub(HOP_SAMPLES)).unwrap_or(0);
    let mut end = frame_start(turn.frames.end);
    if region_end == Some(turn.frames.end) {
        end = end.saturating_add(tail);
    }
    let embedding = mean_embedding(
        turn.members
            .iter()
            .map(|(embedding, frames)| (embedding.as_slice(), *frames)),
    );
    Grouped {
        start: frame_start(turn.frames.start),
        end: end.min(samples),
        cluster: turn.cluster,
        embedding,
        members: turn
            .members
            .into_iter()
            .map(|(embedding, _)| embedding)
            .collect(),
    }
}

impl Grouped {
    /// The turn with its session label; its confidence the mean likeness of its windows to
    /// their cluster's centroid, from 0 to 1000.
    pub(crate) fn turn(&self, label: u32, centroid: &[i16]) -> WireTurn {
        let count = i64::try_from(self.members.len()).unwrap_or(i64::MAX);
        let sum = self
            .members
            .iter()
            .map(|member| i64::from(similarity_permille(member, centroid).unwrap_or(0)))
            .fold(0_i64, i64::saturating_add);
        let mean = sum.checked_div(count).unwrap_or(0).clamp(0, 1000);
        WireTurn {
            start: self.start,
            end: self.end,
            label,
            confidence: u16::try_from(mean).unwrap_or(0),
        }
    }
}
