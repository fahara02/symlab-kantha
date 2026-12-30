//! The resolver: all evidence of one call in, turns of numbered speakers out, with the numbers
//! kept stable over every call of one dictation.
//!
//! 1. The evidence becomes pieces (`piece.rs`) and is painted (`paint.rs`): each stretch of the
//!    clock goes to the piece of highest rank that covers it.
//! 2. An anonymous label (a provider's or the sidecar's) is linked to a named speaker (a role
//!    or an enrolled voice) when that named speaker won more than half of the samples the label
//!    covers in this call. Ties go to the smaller key (roles before enrolled voices, then by
//!    name).
//! 3. Each winning key gets its speaker number: the one it has, the one of the named speaker it
//!    is linked to, or the next new number, in the order the stretches come along the clock.
//!    A key that has a number keeps it; when a link would join two keys that already have
//!    different numbers they stay apart, and the call counts a conflict.
//! 4. Neighbouring stretches of one speaker are joined into turns, across a gap of at most
//!    `join_gap_samples`.
//!
//! A call that fails changes nothing: the numbers are worked out on a copy and kept only at the
//! end.

use std::collections::{BTreeMap, BTreeSet};

use crate::base::span::Span;
use crate::base::units::Permille;
use crate::merge::paint::{Rank, paint};
use crate::merge::piece::{Evidence, Piece, SpeakerKey, gather};
use crate::merge::registry::Registry;
use crate::model::turn::{SpeakerId, SpeakerInfo, Turn};

/// The most pieces of evidence one call may hold.
pub const PIECES_MAX: usize = 1_000_000;

/// How the resolver joins turns.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct MergeSettings {
    /// Two turns of one speaker with at most this many samples between them become one turn.
    pub join_gap_samples: u64,
}

/// What one call gives.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Resolution {
    /// The turns, by start, never overlapping.
    pub turns: Vec<Turn>,
    /// Evidence left out because its span was empty, backwards or past the end of the clock.
    pub dropped: u32,
    /// Links that would have joined two speakers that already had different numbers.
    pub conflicts: u32,
}

/// Why a call failed. It changed nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum MergeError {
    /// More pieces of evidence than [`PIECES_MAX`].
    TooMuchEvidence,
    /// More speaker keys than the dictation may hold (`SPEAKER_KEYS_MAX`).
    TooManySpeakers,
}

/// The resolver of one dictation. Keep one per dictation and call it as evidence arrives; the
/// speaker numbers it gives stay the same across calls.
#[derive(Clone, Debug, Default)]
pub struct Resolver {
    settings: MergeSettings,
    registry: Registry,
}

/// What the walk along the clock counted for linking, by anonymous key.
#[derive(Default)]
struct Tally {
    /// Samples each anonymous key covers.
    totals: BTreeMap<SpeakerKey, u64>,
    /// Samples each anonymous key covers where a named key won.
    votes: BTreeMap<(SpeakerKey, SpeakerKey), u64>,
}

/// A stretch with its speaker.
struct Painted {
    span: Span,
    speaker: SpeakerId,
    confidence: Option<Permille>,
}

/// A turn being joined.
struct Running {
    start: u64,
    end: u64,
    speaker: SpeakerId,
    /// Confidence times samples, over the samples whose confidence is known.
    weighted: u128,
    /// Samples whose confidence is known.
    known: u64,
}

impl Resolver {
    /// A resolver with no speakers yet.
    #[must_use]
    pub fn new(settings: MergeSettings) -> Resolver {
        Resolver {
            settings,
            registry: Registry::default(),
        }
    }

    /// Resolves one call's evidence; see the module comment.
    ///
    /// # Errors
    ///
    /// Too much evidence, or too many speakers; nothing is changed.
    pub fn resolve(&mut self, evidence: &Evidence<'_>) -> Result<Resolution, MergeError> {
        let gathered = gather(evidence);
        if gathered.pieces.len() > PIECES_MAX {
            return Err(MergeError::TooMuchEvidence);
        }
        let (stretches, tally) = walk(&gathered.pieces);
        let links = links(&tally);
        let mut registry = self.registry.clone();
        let conflicts = unite(&mut registry, &links);
        let painted = number(&mut registry, &stretches, &gathered.pieces, &links)?;
        settle(&mut registry, &links);
        let turns = join(&painted, self.settings.join_gap_samples);
        self.registry = registry;
        Ok(Resolution {
            turns,
            dropped: gathered.dropped,
            conflicts,
        })
    }

    /// What is known about every speaker so far, by number.
    #[must_use]
    pub fn speakers(&self) -> Vec<SpeakerInfo> {
        self.registry.speakers()
    }

    /// What is known about one speaker.
    #[must_use]
    pub fn speaker(&self, id: SpeakerId) -> Option<SpeakerInfo> {
        self.registry.speaker(id)
    }
}

/// The winning piece of each stretch, and the tally for linking.
fn walk(pieces: &[Piece]) -> (Vec<(Span, usize)>, Tally) {
    let mut stretches = Vec::new();
    let mut tally = Tally::default();
    paint(pieces, &mut |span, covering| {
        let Some(winner) = covering.first() else {
            return;
        };
        stretches.push((span, winner.index));
        tally.add(pieces, (span.samples(), winner.index), covering);
    });
    (stretches, tally)
}

impl Tally {
    /// Counts one stretch of `samples` won by piece `winner`.
    fn add(
        &mut self,
        pieces: &[Piece],
        (samples, winner): (u64, usize),
        covering: &BTreeSet<Rank>,
    ) {
        let anonymous: BTreeSet<&SpeakerKey> = covering
            .iter()
            .filter_map(|rank| pieces.get(rank.index))
            .map(|piece| &piece.key)
            .filter(|key| !key.is_named())
            .collect();
        let named = pieces
            .get(winner)
            .map(|piece| &piece.key)
            .filter(|key| key.is_named());
        for key in anonymous {
            let total = self.totals.entry(key.clone()).or_insert(0);
            *total = total.saturating_add(samples);
            if let Some(named) = named {
                let votes = self.votes.entry((key.clone(), named.clone())).or_insert(0);
                *votes = votes.saturating_add(samples);
            }
        }
    }
}

/// Each anonymous key linked to the named key that won most of its samples, when that is more
/// than half of them. Ties go to the smaller named key: votes come in key order and only more
/// votes replace the kept one.
fn links(tally: &Tally) -> BTreeMap<SpeakerKey, SpeakerKey> {
    let mut best: BTreeMap<&SpeakerKey, (&SpeakerKey, u64)> = BTreeMap::new();
    for ((anonymous, named), votes) in &tally.votes {
        let kept = best.entry(anonymous).or_insert((named, 0));
        if *votes > kept.1 {
            *kept = (named, *votes);
        }
    }
    best.into_iter()
        .filter(|(anonymous, (_, votes))| {
            let total = tally.totals.get(*anonymous).copied().unwrap_or(0);
            u128::from(*votes).saturating_mul(2) > u128::from(total)
        })
        .map(|(anonymous, (named, _))| (anonymous.clone(), named.clone()))
        .collect()
}

/// Gives a linked key the number of the key it is linked to when one of them has a number and
/// the other has none; returns how many links joined two different numbers (kept apart).
fn unite(registry: &mut Registry, links: &BTreeMap<SpeakerKey, SpeakerKey>) -> u32 {
    let mut conflicts = 0_u32;
    for (anonymous, named) in links {
        match (registry.id(anonymous), registry.id(named)) {
            (Some(id), None) => {
                let _given = registry.give(named, id);
            }
            (None, Some(id)) => {
                let _given = registry.give(anonymous, id);
            }
            (Some(left), Some(right)) if left != right => {
                conflicts = conflicts.saturating_add(1);
            }
            (Some(_), Some(_)) | (None, None) => {}
        }
    }
    conflicts
}

/// The speaker of every stretch, numbering keys that have no number yet in order of time.
fn number(
    registry: &mut Registry,
    stretches: &[(Span, usize)],
    pieces: &[Piece],
    links: &BTreeMap<SpeakerKey, SpeakerKey>,
) -> Result<Vec<Painted>, MergeError> {
    let mut painted = Vec::with_capacity(stretches.len());
    for (span, winner) in stretches {
        let Some(piece) = pieces.get(*winner) else {
            continue;
        };
        let speaker = speaker_of(registry, &piece.key, links).ok_or(MergeError::TooManySpeakers)?;
        painted.push(Painted {
            span: *span,
            speaker,
            confidence: piece.confidence,
        });
    }
    Ok(painted)
}

/// The number of a key: its own, its link's (given to it too), or the next new one.
fn speaker_of(
    registry: &mut Registry,
    key: &SpeakerKey,
    links: &BTreeMap<SpeakerKey, SpeakerKey>,
) -> Option<SpeakerId> {
    if let Some(id) = registry.id(key) {
        return Some(id);
    }
    let Some(named) = links.get(key) else {
        return registry.id_or_new(key);
    };
    let id = registry.id_or_new(named)?;
    let _given = registry.give(key, id);
    Some(id)
}

/// Gives every linked key that won no stretch the number of the key it is linked to, so the
/// next call knows them as the same speaker.
fn settle(registry: &mut Registry, links: &BTreeMap<SpeakerKey, SpeakerKey>) {
    for (anonymous, named) in links {
        if registry.id(anonymous).is_none() {
            if let Some(id) = registry.id(named) {
                let _given = registry.give(anonymous, id);
            }
        }
    }
}

/// Neighbouring stretches of one speaker joined into turns across gaps of at most `gap`.
fn join(painted: &[Painted], gap: u64) -> Vec<Turn> {
    let mut running: Vec<Running> = Vec::new();
    for stretch in painted {
        let joins = running.last().is_some_and(|last| {
            last.speaker == stretch.speaker && stretch.span.start().saturating_sub(last.end) <= gap
        });
        if joins {
            if let Some(last) = running.last_mut() {
                last.extend(stretch);
            }
        } else {
            let mut started = Running {
                start: stretch.span.start(),
                end: stretch.span.start(),
                speaker: stretch.speaker,
                weighted: 0,
                known: 0,
            };
            started.extend(stretch);
            running.push(started);
        }
    }
    running.iter().map(Running::turn).collect()
}

impl Running {
    /// Takes a stretch of the same speaker in.
    fn extend(&mut self, stretch: &Painted) {
        self.end = stretch.span.end();
        if let Some(confidence) = stretch.confidence {
            let samples = stretch.span.samples();
            let weight = u128::from(confidence.get()).saturating_mul(u128::from(samples));
            self.weighted = self.weighted.saturating_add(weight);
            self.known = self.known.saturating_add(samples);
        }
    }

    /// The finished turn: its confidence the mean over the samples whose confidence is known.
    fn turn(&self) -> Turn {
        let confidence = self
            .weighted
            .checked_div(u128::from(self.known))
            .and_then(|mean| u16::try_from(mean).ok())
            .and_then(Permille::new);
        Turn {
            start: self.start,
            end: self.end,
            speaker: self.speaker,
            confidence,
        }
    }
}
