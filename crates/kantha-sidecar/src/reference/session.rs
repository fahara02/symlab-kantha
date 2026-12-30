//! Sessions: one per dictation, so a speaker keeps the same label in every clip of it. A
//! session holds, for each speaker it has met, the sum of their embeddings and how many windows
//! went into it; nothing else. A clip's
//! clusters are matched to the session's speakers, in order of first appearance, each to the
//! most alike speaker not yet taken in that clip when the likeness reaches the threshold, and to
//! a new speaker otherwise. Sessions are bounded: the least recently
//! used is forgotten first.

use std::collections::BTreeMap;

use kantha_core::similarity_permille;

use crate::reference::embed::{EMBEDDING_VALUES, mean_embedding};

/// The most sessions held at once.
pub(crate) const SESSIONS_MAX: usize = 256;
/// The most speakers one session tells apart; past it, a cluster goes to the most alike one.
pub(crate) const SESSION_SPEAKERS_MAX: usize = 64;

/// One speaker of a session.
struct Speaker {
    label: u32,
    sums: [i64; EMBEDDING_VALUES],
    windows: u64,
}

/// One session.
struct Session {
    speakers: Vec<Speaker>,
    used: u64,
}

/// A clip's cluster: its mean embedding and how many windows it has.
pub(crate) struct Cluster<'a> {
    /// The mean embedding.
    pub centroid: &'a [i16],
    /// Its windows.
    pub windows: u64,
}

/// The sessions.
#[derive(Default)]
pub(crate) struct Sessions {
    sessions: BTreeMap<u64, Session>,
    uses: u64,
}

impl Sessions {
    /// The session label of each of a clip's clusters, and the session updated with them.
    pub(crate) fn labels(
        &mut self,
        session: u64,
        clusters: &[Cluster<'_>],
        threshold: i16,
    ) -> Vec<u32> {
        self.make_room(session);
        self.uses = self.uses.saturating_add(1);
        let uses = self.uses;
        let held = self.sessions.entry(session).or_insert_with(|| Session {
            speakers: Vec::new(),
            used: uses,
        });
        held.used = uses;
        let mut taken: Vec<u32> = Vec::new();
        clusters
            .iter()
            .map(|cluster| {
                let label = held.place(cluster, &taken, threshold);
                taken.push(label);
                label
            })
            .collect()
    }

    /// Forgets a session.
    pub(crate) fn end(&mut self, session: u64) {
        let _forgotten = self.sessions.remove(&session);
    }

    /// Sessions held.
    pub(crate) fn count(&self) -> usize {
        self.sessions.len()
    }

    /// Forgets the least recently used session when a new one would pass the limit.
    fn make_room(&mut self, session: u64) {
        if self.sessions.contains_key(&session) || self.sessions.len() < SESSIONS_MAX {
            return;
        }
        let oldest = self
            .sessions
            .iter()
            .min_by_key(|(_, held)| held.used)
            .map(|(key, _)| *key);
        if let Some(oldest) = oldest {
            self.end(oldest);
        }
    }
}

impl Session {
    /// The label of one cluster, not one of `taken`, and the speaker updated with it.
    fn place(&mut self, cluster: &Cluster<'_>, taken: &[u32], threshold: i16) -> u32 {
        let best = self
            .speakers
            .iter()
            .enumerate()
            .filter(|(_, speaker)| !taken.contains(&speaker.label))
            .filter_map(|(index, speaker)| {
                let similarity = similarity_permille(&speaker.centroid(), cluster.centroid)?;
                Some((index, similarity))
            })
            .fold(None, |kept: Option<(usize, i16)>, found| match kept {
                Some((_, most)) if most >= found.1 => kept,
                Some(_) | None => Some(found),
            });
        let full = self.speakers.len() >= SESSION_SPEAKERS_MAX;
        let index = match best {
            Some((index, similarity)) if similarity >= threshold || full => index,
            Some(_) | None => self.add_speaker(),
        };
        let Some(speaker) = self.speakers.get_mut(index) else {
            return 0;
        };
        speaker.take(cluster.centroid, cluster.windows);
        speaker.label
    }

    /// A new speaker, labelled one more than the last; its index.
    fn add_speaker(&mut self) -> usize {
        let label = u32::try_from(self.speakers.len())
            .unwrap_or(u32::MAX)
            .saturating_add(1);
        self.speakers.push(Speaker::empty(label));
        self.speakers.len().saturating_sub(1)
    }
}

impl Speaker {
    /// A speaker with no window yet.
    const fn empty(label: u32) -> Speaker {
        Speaker {
            label,
            sums: [0; EMBEDDING_VALUES],
            windows: 0,
        }
    }

    /// The mean embedding so far.
    fn centroid(&self) -> Vec<i16> {
        let windows = i64::try_from(self.windows).unwrap_or(i64::MAX);
        self.sums
            .iter()
            .map(|sum| {
                let mean = sum.checked_div(windows).unwrap_or(0);
                i16::try_from(mean.clamp(i64::from(i16::MIN), i64::from(i16::MAX))).unwrap_or(0)
            })
            .collect()
    }

    /// Adds `windows` windows whose mean embedding is `centroid`.
    fn take(&mut self, centroid: &[i16], windows: u64) {
        let weight = i64::try_from(windows).unwrap_or(0);
        for (sum, value) in self.sums.iter_mut().zip(centroid) {
            *sum = sum.saturating_add(i64::from(*value).saturating_mul(weight));
        }
        self.windows = self.windows.saturating_add(windows);
    }
}

/// `embedding` less `mean`, held to 16 bits.
pub(crate) fn centred(embedding: &[i16], mean: &[i16]) -> Vec<i16> {
    embedding
        .iter()
        .zip(mean)
        .map(|(value, middle)| value.saturating_sub(*middle))
        .collect()
}

/// The mean embedding of the windows of one cluster.
pub(crate) fn centroid(embeddings: &[&[i16]]) -> Vec<i16> {
    mean_embedding(embeddings.iter().map(|embedding| (*embedding, 1)))
}
