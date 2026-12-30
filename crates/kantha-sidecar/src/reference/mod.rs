//! The reference backend: honest, deterministic and light, not the state of the art. Every step
//! is whole-number arithmetic, so the same sound gives the same turns on every machine.
//!
//! 1. Features (`features.rs`): pre-emphasis, 16 ms frames every 10 ms, band powers by a
//!    whole-number Fourier transform, cepstral coefficients 1 to 12.
//! 2. Voice detection (`vad.rs`) by frame energy against a threshold taken from the clip.
//! 3. Embeddings (`embed.rs`): each voiced stretch measured in one-second windows every quarter
//!    second, each described by the mean of its cepstra and its median pitch (`pitch.rs`).
//! 4. Clustering (`cluster.rs`): average-linkage agglomeration on cosine similarity measured
//!    from the clip's mean voice, then clusters whose own mean voices are alike joined again.
//! 5. Session labels (`session.rs`): a clip's clusters matched to the speakers its session met.
//! 6. Voiceprints: an enrolled voice is the mean embedding of its clip's windows; a turn is
//!    matched to the most alike enrolled voice when the cosine reaches the threshold.
//!
//! Turns change speaker only where one window's share of frames meets the next, so a change
//! inside a voiced stretch is placed to within about a quarter of a second; the tests measure it.

mod cluster;
mod embed;
mod features;
mod pitch;
mod session;
mod trig;
mod turns;
mod vad;

use kantha_core::similarity_permille;
use kantha_proto::{WireEnrollment, WireMatch};

use crate::backend::{Backend, BackendFailure, BackendInfo, DiarizeInput, Found, Measured};
use crate::reference::cluster::{WINDOWS_MAX, cluster, merge_alike};
use crate::reference::embed::{Window, mean_embedding, windows};
use crate::reference::features::{Analyser, HOP_SAMPLES, SAMPLE_RATE};
use crate::reference::session::{Cluster, Sessions, centred, centroid};
use crate::reference::turns::{Grouped, group};
use crate::reference::vad::{VadSettings, voiced_regions};

/// The backend's name.
pub const REFERENCE_NAME: &str = "reference";
/// The backend's version. Voiceprints of another version never match.
pub const REFERENCE_VERSION: u32 = 1;
/// The longest clip: five minutes at 16 kHz. Clustering grows with the cube of the windows.
pub const CLIP_SAMPLES_MAX: usize = 4_800_000;

/// The reference backend's thresholds, as cosine similarities in thousandths.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReferenceSettings {
    /// Windows at least this alike on average, measured from the clip's mean voice, are one
    /// cluster within a clip (the first stage).
    pub cluster_threshold: i16,
    /// Clusters whose mean voices are at least this alike are one speaker (the second stage).
    pub merge_threshold: i16,
    /// A clip's speaker at least this alike to a session's speaker is that speaker.
    pub session_threshold: i16,
    /// A turn at least this alike to an enrolled voice is that voice.
    pub verify_threshold: i16,
    /// Voiced frames (10 ms each) an enrollment clip needs at least.
    pub enroll_frames_min: usize,
}

impl Default for ReferenceSettings {
    /// Thresholds chosen on synthesized voices, in the middle of the range where every test
    /// dialogue scores best (300 for the first stage, 780 to 890 for the second); one second of
    /// voice to enroll.
    fn default() -> ReferenceSettings {
        ReferenceSettings {
            cluster_threshold: 300,
            merge_threshold: 850,
            session_threshold: 850,
            verify_threshold: 880,
            enroll_frames_min: 100,
        }
    }
}

/// The reference backend. See the module comment.
pub struct ReferenceBackend {
    settings: ReferenceSettings,
    analyser: Analyser,
    sessions: Sessions,
}

impl ReferenceBackend {
    /// A backend with these thresholds and no session yet.
    #[must_use]
    pub fn new(settings: ReferenceSettings) -> ReferenceBackend {
        ReferenceBackend {
            settings,
            analyser: Analyser::new(),
            sessions: Sessions::default(),
        }
    }

    /// The windows of a clip's voiced stretches, with the stretches.
    fn windows_of(&self, pcm: &[i16]) -> (Vec<Window>, Vec<std::ops::Range<usize>>) {
        let frames = self.analyser.frames(pcm);
        let regions = voiced_regions(&frames, VadSettings::default());
        (windows(&frames, &regions), regions)
    }

    /// The enrolled voice most alike to `embedding`, when it reaches the threshold.
    fn identify(&self, embedding: &[i16], enrolled: &[WireEnrollment]) -> Option<(u32, u16)> {
        let own = self.info().voiceprint_name();
        enrolled
            .iter()
            .enumerate()
            .filter(|(_, voice)| voice.backend == own)
            .filter_map(|(index, voice)| {
                let similarity = similarity_permille(embedding, &voice.values)?;
                Some((u32::try_from(index).ok()?, similarity))
            })
            .filter(|(_, similarity)| *similarity >= self.settings.verify_threshold)
            .fold(None, |kept: Option<(u32, i16)>, found| match kept {
                Some((_, most)) if most >= found.1 => kept,
                Some(_) | None => Some(found),
            })
            .and_then(|(index, similarity)| Some((index, u16::try_from(similarity).ok()?)))
    }
}

impl Default for ReferenceBackend {
    fn default() -> ReferenceBackend {
        ReferenceBackend::new(ReferenceSettings::default())
    }
}

impl Backend for ReferenceBackend {
    fn info(&self) -> BackendInfo {
        BackendInfo {
            name: REFERENCE_NAME.to_owned(),
            version: REFERENCE_VERSION,
            sample_rate: SAMPLE_RATE,
            identifies: true,
        }
    }

    fn diarize(&mut self, input: &DiarizeInput<'_>) -> Result<Found, BackendFailure> {
        refuse(input.pcm, input.sample_rate)?;
        let (windows, regions) = self.windows_of(input.pcm);
        if windows.len() > WINDOWS_MAX {
            return Err(BackendFailure::Refused);
        }
        let embeddings: Vec<Vec<i16>> = windows
            .iter()
            .map(|window| window.embedding.clone())
            .collect();
        let speakers_max = input
            .speakers_max
            .and_then(|most| usize::try_from(most).ok());
        // Split on likeness from the clip's mean voice, then join what is one voice after all.
        let clip_mean = centroid(&embeddings.iter().map(Vec::as_slice).collect::<Vec<_>>());
        let from_mean: Vec<Vec<i16>> = embeddings
            .iter()
            .map(|embedding| centred(embedding, &clip_mean))
            .collect();
        let split = cluster(&from_mean, self.settings.cluster_threshold, None);
        let local = merge_alike(
            &embeddings,
            &split,
            self.settings.merge_threshold,
            speakers_max,
        );
        let centroids = centroids(&windows, &local);
        let clusters: Vec<Cluster<'_>> = centroids
            .iter()
            .map(|(centroid, windows)| Cluster {
                centroid,
                windows: *windows,
            })
            .collect();
        let labels =
            self.sessions
                .labels(input.session, &clusters, self.settings.session_threshold);
        let grouped = group(&windows, &local, &regions, input.pcm.len());
        Ok(self.found(&grouped, (&labels, &centroids), input.enrolled))
    }

    fn enroll(&mut self, pcm: &[i16], sample_rate: u32) -> Result<Measured, BackendFailure> {
        refuse(pcm, sample_rate)?;
        let (windows, regions) = self.windows_of(pcm);
        let voiced: usize = regions.iter().map(std::ops::Range::len).sum();
        if voiced < self.settings.enroll_frames_min || windows.is_empty() {
            return Err(BackendFailure::TooLittleSpeech);
        }
        let weighted = windows.iter().map(|window| {
            let frames = u64::try_from(window.frames.len()).unwrap_or(0);
            (window.embedding.as_slice(), frames)
        });
        Ok(Measured {
            backend: self.info().voiceprint_name(),
            values: mean_embedding(weighted),
        })
    }

    fn end_session(&mut self, session: u64) {
        self.sessions.end(session);
    }

    fn sessions(&self) -> u32 {
        u32::try_from(self.sessions.count()).unwrap_or(u32::MAX)
    }
}

impl ReferenceBackend {
    /// The turns and matches of a clip's grouped windows.
    fn found(
        &self,
        grouped: &[Grouped],
        (labels, centroids): (&[u32], &[(Vec<i16>, u64)]),
        enrolled: &[WireEnrollment],
    ) -> Found {
        let mut found = Found::default();
        for group in grouped {
            let label = labels.get(group.cluster).copied().unwrap_or(0);
            let centroid = centroids
                .get(group.cluster)
                .map(|(centroid, _)| centroid.as_slice());
            found
                .turns
                .push(group.turn(label, centroid.unwrap_or_default()));
            if let Some((index, score)) = self.identify(&group.embedding, enrolled) {
                found.matches.push(WireMatch {
                    start: group.start,
                    end: group.end,
                    enrolled: index,
                    score,
                });
            }
        }
        found
    }
}

/// Refuses a clip the backend does not take: empty, too long, or at another sample rate.
fn refuse(pcm: &[i16], sample_rate: u32) -> Result<(), BackendFailure> {
    if pcm.is_empty() || pcm.len() > CLIP_SAMPLES_MAX || sample_rate != SAMPLE_RATE {
        return Err(BackendFailure::Refused);
    }
    Ok(())
}

/// The mean embedding and window count of each local cluster, by cluster number.
fn centroids(windows: &[Window], local: &[usize]) -> Vec<(Vec<i16>, u64)> {
    let clusters = local.iter().max().map_or(0, |most| most.saturating_add(1));
    (0..clusters)
        .map(|wanted| {
            let members: Vec<&[i16]> = windows
                .iter()
                .zip(local)
                .filter(|(_, cluster)| **cluster == wanted)
                .map(|(window, _)| window.embedding.as_slice())
                .collect();
            let count = u64::try_from(members.len()).unwrap_or(0);
            (centroid(&members), count)
        })
        .collect()
}

/// Samples from the start of the clip to the start of frame `frame`.
pub(crate) fn frame_start(frame: usize) -> u64 {
    u64::try_from(frame.saturating_mul(HOP_SAMPLES)).unwrap_or(u64::MAX)
}
