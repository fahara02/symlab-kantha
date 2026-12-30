//! The diarization error rate: how much of the reference speech a hypothesis gets wrong.
//!
//! `DER = (missed + false alarm + confusion) / scored reference speech`, all in samples, as in
//! the NIST evaluations. In each stretch of the clock with `R` reference and `H` hypothesis
//! speakers, of whom `C` reference speakers have their mapped hypothesis speaker speaking too:
//! missed is `max(0, R - H)`, false alarm `max(0, H - R)`, confusion `min(R, H) - C`, and the
//! reference speech `R`, each times the stretch's length. The mapping is the one-to-one pairing
//! of speakers that shares the most scored samples. Stretches within the collar of a reference
//! boundary are not scored; with `skip_overlap`, neither are stretches where two or more
//! reference speakers speak.

use std::collections::BTreeMap;

use crate::base::label::Label;
use crate::base::span::Span;
use crate::base::units::Ratio;
use crate::model::turn::Turn;
use crate::score::mapping::{Overlap, best_mapping};
use crate::score::sweep::{Placed, Sides, Stretch, sweep};

/// The most segments one side may hold.
pub const SEGMENTS_MAX: usize = 1_000_000;

/// A stretch of one speaker's speech, as a reference or a hypothesis gives it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Segment {
    /// The first sample.
    pub start: u64,
    /// The sample after the last.
    pub end: u64,
    /// The speaker's name on its side.
    pub speaker: Label,
}

impl Segment {
    /// A resolved turn as a hypothesis segment, its speaker named `S<number>`.
    #[must_use]
    pub fn from_turn(turn: &Turn) -> Segment {
        Segment {
            start: turn.start,
            end: turn.end,
            speaker: Label::numbered("S", turn.speaker.0),
        }
    }
}

/// How to score. `non_exhaustive`: start from [`DerSettings::default`] (no collar, overlapped
/// speech counted) and change what you need.
///
/// ```
/// use kantha_core::DerSettings;
///
/// let settings = DerSettings::default().with_collar_samples(4_000).with_skip_overlap(true);
/// assert_eq!(settings.collar_samples, 4_000);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct DerSettings {
    /// Samples on each side of every reference boundary left out of scoring: 0 for none; a
    /// quarter of a second (4000 at 16 kHz) is the usual choice.
    pub collar_samples: u64,
    /// Leave out stretches where two or more reference speakers speak at once. Off (the
    /// default), overlapped speech is scored for every speaker in it, on both sides.
    pub skip_overlap: bool,
}

impl DerSettings {
    /// The same settings with this collar.
    #[must_use]
    pub const fn with_collar_samples(self, collar_samples: u64) -> DerSettings {
        DerSettings {
            collar_samples,
            ..self
        }
    }

    /// The same settings, skipping overlapped reference speech or not.
    #[must_use]
    pub const fn with_skip_overlap(self, skip_overlap: bool) -> DerSettings {
        DerSettings {
            skip_overlap,
            ..self
        }
    }
}

/// Why a comparison could not be scored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ScoreError {
    /// A segment is empty or runs backwards; its index on its side.
    BadSegment {
        /// True on the reference side.
        reference: bool,
        /// Its index.
        index: usize,
    },
    /// More segments than [`SEGMENTS_MAX`] on a side.
    TooManySegments,
    /// More speakers than the exact mapping takes (see `SPEAKERS_SMALLER_MAX`).
    TooManySpeakers,
}

/// A scored comparison: its parts in samples, and the mapping of speakers it was scored with.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct Der {
    /// Scored reference speech, counted once per speaker.
    pub scored: u64,
    /// Reference speech the hypothesis has nobody for.
    pub missed: u64,
    /// Hypothesis speech beyond the reference speakers.
    pub false_alarm: u64,
    /// Reference speech given to the wrong speaker.
    pub confusion: u64,
    /// Each mapped pair (reference speaker, hypothesis speaker), by reference name.
    pub mapping: Vec<(Label, Label)>,
}

impl Der {
    /// Missed, false alarm and confusion together.
    #[must_use]
    pub const fn errors(&self) -> u64 {
        self.missed
            .saturating_add(self.false_alarm)
            .saturating_add(self.confusion)
    }

    /// The rate as a whole-number ratio.
    #[must_use]
    pub const fn ratio(&self) -> Ratio {
        Ratio {
            numerator: self.errors(),
            denominator: self.scored,
        }
    }

    /// The rate in thousandths, rounded once, half up. With no reference speech it is 0 when the
    /// hypothesis has none either, and none (no rate) when it has some.
    #[must_use]
    pub fn permille(&self) -> Option<u64> {
        if self.scored == 0 {
            return (self.errors() == 0).then_some(0);
        }
        self.ratio().permille()
    }

    /// The sums of two scores, for a corpus (a micro-average); the mapping is not carried.
    #[must_use]
    pub fn plus(&self, other: &Der) -> Der {
        Der {
            scored: self.scored.saturating_add(other.scored),
            missed: self.missed.saturating_add(other.missed),
            false_alarm: self.false_alarm.saturating_add(other.false_alarm),
            confusion: self.confusion.saturating_add(other.confusion),
            mapping: Vec::new(),
        }
    }
}

/// Scores `hypothesis` against `reference`; see the module comment. Either side may hold
/// overlapping segments of different speakers (overlapped speech); segments of one speaker that
/// overlap count that speaker once.
///
/// ```
/// use kantha_core::{DerSettings, Label, Segment, der};
/// let name = |text| Label::new(text).unwrap();
/// let segment = |start, end, speaker| Segment { start, end, speaker: name(speaker) };
/// let reference = [segment(0, 100, "a")];
/// let hypothesis = [segment(0, 75, "x")];
/// let scored = der(&reference, &hypothesis, DerSettings::default()).unwrap();
/// assert_eq!(scored.permille(), Some(250));
///
/// // a and b overlap from 50 to 100; a hypothesis that says both there makes no error.
/// let reference = [segment(0, 100, "a"), segment(50, 150, "b")];
/// let hypothesis = [segment(0, 100, "x"), segment(50, 150, "y")];
/// let scored = der(&reference, &hypothesis, DerSettings::default()).unwrap();
/// assert_eq!((scored.scored, scored.errors()), (200, 0));
/// ```
///
/// # Errors
///
/// A segment that is empty or backwards, too many segments, or too many speakers to map.
pub fn der(
    reference: &[Segment],
    hypothesis: &[Segment],
    settings: DerSettings,
) -> Result<Der, ScoreError> {
    if reference.len() > SEGMENTS_MAX || hypothesis.len() > SEGMENTS_MAX {
        return Err(ScoreError::TooManySegments);
    }
    let reference_names = names(reference);
    let hypothesis_names = names(hypothesis);
    let sides = Sides {
        reference: placed(reference, &reference_names, true)?,
        hypothesis: placed(hypothesis, &hypothesis_names, false)?,
        collars: collars(reference, settings.collar_samples),
        reference_speakers: reference_names.len(),
        hypothesis_speakers: hypothesis_names.len(),
    };
    let mut overlap = Overlap::new(sides.reference_speakers, sides.hypothesis_speakers);
    sweep(&sides, &mut |stretch| {
        if scored(stretch, settings) {
            share(&mut overlap, stretch);
        }
    });
    let mapping = best_mapping(&overlap).ok_or(ScoreError::TooManySpeakers)?;
    let mut result = Der::default();
    sweep(&sides, &mut |stretch| {
        if scored(stretch, settings) {
            count(&mut result, stretch, &mapping);
        }
    });
    result.mapping = named_pairs(&mapping, &reference_names, &hypothesis_names);
    Ok(result)
}

/// The speakers a side names, each once, in name order, with their index.
fn names(segments: &[Segment]) -> BTreeMap<&Label, usize> {
    let mut names: BTreeMap<&Label, usize> = segments
        .iter()
        .map(|segment| (&segment.speaker, 0))
        .collect();
    for (index, slot) in names.values_mut().enumerate() {
        *slot = index;
    }
    names
}

/// The segments of a side with their speakers' indexes; an empty or backwards one is refused.
fn placed(
    segments: &[Segment],
    names: &BTreeMap<&Label, usize>,
    reference: bool,
) -> Result<Vec<Placed>, ScoreError> {
    segments
        .iter()
        .enumerate()
        .map(|(index, segment)| {
            let span = Span::new(segment.start, segment.end)
                .ok_or(ScoreError::BadSegment { reference, index })?;
            let speaker = names.get(&segment.speaker).copied().unwrap_or(0);
            Ok(Placed { span, speaker })
        })
        .collect()
}

/// The zones of `collar` samples on each side of every reference boundary.
fn collars(reference: &[Segment], collar: u64) -> Vec<Span> {
    if collar == 0 {
        return Vec::new();
    }
    reference
        .iter()
        .flat_map(|segment| [segment.start, segment.end])
        .filter_map(|boundary| {
            Span::new(
                boundary.saturating_sub(collar),
                boundary.saturating_add(collar),
            )
        })
        .collect()
}

/// True when a stretch counts: outside every collar, and not overlapped speech when that is
/// left out.
fn scored(stretch: &Stretch<'_>, settings: DerSettings) -> bool {
    !stretch.in_collar && !(settings.skip_overlap && stretch.reference.len() > 1)
}

/// Adds a scored stretch to the samples each pair of speakers shares.
fn share(overlap: &mut Overlap, stretch: &Stretch<'_>) {
    for row in stretch.reference {
        for column in stretch.hypothesis {
            overlap.add(*row, *column, stretch.samples);
        }
    }
}

/// Adds one scored stretch to the score.
fn count(result: &mut Der, stretch: &Stretch<'_>, mapping: &[Option<usize>]) {
    let speakers_reference = u64::try_from(stretch.reference.len()).unwrap_or(u64::MAX);
    let speakers_hypothesis = u64::try_from(stretch.hypothesis.len()).unwrap_or(u64::MAX);
    let correct = stretch
        .reference
        .iter()
        .filter_map(|row| mapping.get(*row).copied().flatten())
        .filter(|column| stretch.hypothesis.binary_search(column).is_ok())
        .count();
    let correct = u64::try_from(correct).unwrap_or(0);
    let both = speakers_reference.min(speakers_hypothesis);
    let samples = stretch.samples;
    let times = |speakers: u64| speakers.saturating_mul(samples);
    result.scored = result.scored.saturating_add(times(speakers_reference));
    let missed = speakers_reference.saturating_sub(speakers_hypothesis);
    result.missed = result.missed.saturating_add(times(missed));
    let false_alarm = speakers_hypothesis.saturating_sub(speakers_reference);
    result.false_alarm = result.false_alarm.saturating_add(times(false_alarm));
    let confused = both.saturating_sub(correct);
    result.confusion = result.confusion.saturating_add(times(confused));
}

/// The mapped pairs by name, in reference-name order.
fn named_pairs(
    mapping: &[Option<usize>],
    reference: &BTreeMap<&Label, usize>,
    hypothesis: &BTreeMap<&Label, usize>,
) -> Vec<(Label, Label)> {
    let hypothesis_by_index: Vec<&Label> = hypothesis.keys().copied().collect();
    reference
        .iter()
        .filter_map(|(name, row)| {
            let column = mapping.get(*row).copied().flatten()?;
            let mapped = hypothesis_by_index.get(column)?;
            Some(((*name).clone(), (*mapped).clone()))
        })
        .collect()
}
