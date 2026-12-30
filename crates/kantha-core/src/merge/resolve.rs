//! The resolver: all evidence of one call in, turns of numbered speakers out, with the numbers
//! kept stable over every call of one dictation.
//!
//! 1. The evidence becomes pieces (`piece.rs`) and is painted (`paint.rs`): each stretch of the
//!    clock goes to the piece of highest rank that covers it. With `keep_overlap`, the stretch
//!    also goes to the other speakers of every source that agrees with the winner about who it
//!    is (`overlap.rs`): one diarizer saying two speakers at once is believed, two sources
//!    disagreeing are not.
//! 2. An anonymous label (a provider's or the sidecar's) is linked to a named speaker (a role
//!    or an enrolled voice) when that named speaker won more than half of the samples the label
//!    covers in this call. Ties go to the smaller key (roles before enrolled voices, then by
//!    name).
//! 3. Each winning key gets its speaker number: the one it has, the one of the named speaker it
//!    is linked to, or the next new number, in the order the stretches come along the clock
//!    (within one stretch, by rank). A key that has a number keeps it; when a link would join
//!    two keys that already have different numbers they stay apart, and the call counts a
//!    conflict.
//! 4. Neighbouring stretches of one speaker are joined into turns, across a gap of at most
//!    `join_gap_samples` in which no other speaker spoke.
//!
//! A call that fails changes nothing: the numbers are worked out on a copy and kept only at the
//! end.

use std::collections::{BTreeMap, BTreeSet};

use crate::base::span::Span;
use crate::base::units::Permille;
use crate::merge::overlap::{Covered, alongside};
use crate::merge::paint::{Rank, paint};
use crate::merge::piece::{Evidence, Piece, SpeakerKey, gather};
use crate::merge::registry::Registry;
use crate::model::turn::{SpeakerId, SpeakerInfo, Turn};

/// The most pieces of evidence one call may hold.
pub const PIECES_MAX: usize = 1_000_000;

/// How the resolver joins turns and treats overlapped speech. `non_exhaustive`: start from
/// [`MergeSettings::default`] (no joining, no overlap) and change what you need.
///
/// ```
/// use kantha_core::MergeSettings;
///
/// let settings = MergeSettings::default().with_join_gap_samples(1_600).with_keep_overlap(true);
/// assert_eq!(settings.join_gap_samples, 1_600);
/// assert!(settings.keep_overlap);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct MergeSettings {
    /// Two turns of one speaker with at most this many samples between them, and no other
    /// speaker in between, become one turn.
    pub join_gap_samples: u64,
    /// Keep overlapped speech: where one source (one diarizer scope, the voice matches, or the
    /// host's labels) says two or more speakers speak at once, each gets a turn over those
    /// samples. Off, every sample has at most one speaker.
    pub keep_overlap: bool,
}

impl MergeSettings {
    /// The same settings with this join gap.
    #[must_use]
    pub const fn with_join_gap_samples(self, join_gap_samples: u64) -> MergeSettings {
        MergeSettings {
            join_gap_samples,
            ..self
        }
    }

    /// The same settings, keeping overlapped speech or not.
    #[must_use]
    pub const fn with_keep_overlap(self, keep_overlap: bool) -> MergeSettings {
        MergeSettings {
            keep_overlap,
            ..self
        }
    }
}

/// What one call gives.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct Resolution {
    /// The turns, by start, then end, then speaker. They overlap only with
    /// [`MergeSettings::keep_overlap`], and never two turns of one speaker.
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
///
/// ```
/// use kantha_core::{Evidence, Label, MergeSettings, RawTurn, Resolver, ScopedTurns};
///
/// let turn = |start, end, name| RawTurn {
///     start,
///     end,
///     label: Label::new(name).unwrap(),
///     confidence: None,
/// };
/// // One recogniser says A and B speak at once from 8 000 to 12 000.
/// let turns = vec![turn(0, 12_000, "A"), turn(8_000, 20_000, "B")];
/// let provider = [ScopedTurns { scope: 0, turns }];
/// let evidence = Evidence::new().with_provider(&provider);
///
/// let one_at_a_time = Resolver::default().resolve(&evidence).unwrap();
/// assert_eq!(one_at_a_time.turns.len(), 2);
/// assert!(one_at_a_time.turns[0].end <= one_at_a_time.turns[1].start);
///
/// let mut overlapping = Resolver::new(MergeSettings::default().with_keep_overlap(true));
/// let both = overlapping.resolve(&evidence).unwrap();
/// assert_eq!((both.turns[0].start, both.turns[0].end), (0, 12_000));
/// assert_eq!((both.turns[1].start, both.turns[1].end), (8_000, 20_000));
/// ```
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
        let (stretches, tally) = walk(&gathered.pieces, self.settings.keep_overlap);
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

/// The winning piece of each stretch (with `keep_overlap`, the other pieces covering it too),
/// and the tally for linking.
fn walk(pieces: &[Piece], keep_overlap: bool) -> (Vec<Covered>, Tally) {
    let mut stretches = Vec::new();
    let mut tally = Tally::default();
    paint(pieces, &mut |span, covering| {
        let Some(winner) = covering.first() else {
            return;
        };
        let others = if keep_overlap {
            covering.iter().skip(1).map(|rank| rank.index).collect()
        } else {
            Vec::new()
        };
        stretches.push(Covered {
            span,
            winner: winner.index,
            others,
        });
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

/// The speaker of every stretch, numbering keys that have no number yet in order of time; with
/// overlap kept, then the speakers alongside the winner, by rank.
fn number(
    registry: &mut Registry,
    stretches: &[Covered],
    pieces: &[Piece],
    links: &BTreeMap<SpeakerKey, SpeakerKey>,
) -> Result<Vec<Painted>, MergeError> {
    let mut painted = Vec::with_capacity(stretches.len());
    for stretch in stretches {
        let Some(piece) = pieces.get(stretch.winner) else {
            continue;
        };
        let speaker = speaker_of(registry, &piece.key, links).ok_or(MergeError::TooManySpeakers)?;
        let first = painted.len();
        painted.push(Painted {
            span: stretch.span,
            speaker,
            confidence: piece.confidence,
        });
        for index in alongside(registry, pieces, links, (stretch, speaker)) {
            let Some(other) = pieces.get(index) else {
                continue;
            };
            let speaker =
                speaker_of(registry, &other.key, links).ok_or(MergeError::TooManySpeakers)?;
            // Two keys of one speaker at once (a label linked to a role) are one turn.
            if painted
                .get(first..)
                .unwrap_or_default()
                .iter()
                .any(|done| done.speaker == speaker)
            {
                continue;
            }
            painted.push(Painted {
                span: stretch.span,
                speaker,
                confidence: other.confidence,
            });
        }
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

/// Neighbouring stretches of one speaker joined into turns, across gaps of at most `gap` in
/// which no other speaker spoke. Stretches come along the clock, those of one span together.
fn join(painted: &[Painted], gap: u64) -> Vec<Turn> {
    let mut joiner = Joiner {
        gap,
        running: Vec::new(),
        open: BTreeMap::new(),
        latest: Latest::default(),
    };
    let mut index = 0_usize;
    while let Some(first) = painted.get(index) {
        let rest = painted.get(index..).unwrap_or_default();
        let same = rest
            .iter()
            .take_while(|stretch| stretch.span == first.span)
            .count();
        joiner.take(rest.get(..same).unwrap_or_default());
        index = index.saturating_add(same.max(1));
    }
    let mut turns: Vec<Turn> = joiner.running.iter().map(Running::turn).collect();
    turns.sort_by_key(|turn| (turn.start, turn.end, turn.speaker));
    turns
}

/// Turns being joined.
struct Joiner {
    /// The longest gap a turn is joined across.
    gap: u64,
    /// Every turn so far.
    running: Vec<Running>,
    /// Each speaker's last turn, by its index in `running`.
    open: BTreeMap<SpeakerId, usize>,
    /// Who spoke last, before the stretches being taken.
    latest: Latest,
}

impl Joiner {
    /// Takes the stretches of one span in.
    fn take(&mut self, group: &[Painted]) {
        for stretch in group {
            let continues = self.open.get(&stretch.speaker).copied().filter(|at| {
                self.running
                    .get(*at)
                    .is_some_and(|last| joins(last, stretch, self.gap, &self.latest))
            });
            match continues.and_then(|at| self.running.get_mut(at)) {
                Some(last) => last.extend(stretch),
                None => {
                    let _previous = self.open.insert(stretch.speaker, self.running.len());
                    self.running.push(Running::start(stretch));
                }
            }
        }
        for stretch in group {
            self.latest.note(stretch.speaker, stretch.span.end());
        }
    }
}

/// True when `stretch` continues the turn `last` of its speaker: within the gap, and no other
/// speaker spoke after the turn ended.
fn joins(last: &Running, stretch: &Painted, gap: u64, latest: &Latest) -> bool {
    stretch.span.start().saturating_sub(last.end) <= gap
        && !latest.other_after(stretch.speaker, last.end)
}

/// The two speakers who spoke last, with where each last stopped: enough to know whether any
/// speaker but one spoke after a moment.
#[derive(Default)]
struct Latest {
    /// The speaker who stopped last.
    first: Option<(SpeakerId, u64)>,
    /// The speaker, another one, who stopped last before that.
    second: Option<(SpeakerId, u64)>,
}

impl Latest {
    /// `speaker` spoke until `end`, at least as late as anyone noted before.
    fn note(&mut self, speaker: SpeakerId, end: u64) {
        if self.first.is_some_and(|(last, _)| last != speaker) {
            self.second = self.first;
        }
        self.first = Some((speaker, end));
    }

    /// True when a speaker other than `speaker` spoke after `moment`.
    fn other_after(&self, speaker: SpeakerId, moment: u64) -> bool {
        let other = match self.first {
            Some((last, _)) if last == speaker => self.second,
            Some(_) | None => self.first,
        };
        other.is_some_and(|(_, end)| end > moment)
    }
}

impl Running {
    /// A turn begun with `stretch`.
    fn start(stretch: &Painted) -> Running {
        let mut started = Running {
            start: stretch.span.start(),
            end: stretch.span.start(),
            speaker: stretch.speaker,
            weighted: 0,
            known: 0,
        };
        started.extend(stretch);
        started
    }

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
