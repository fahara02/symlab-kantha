//! What Kantha gives back: turns of numbered speakers on the dictation's clock, and what is known
//! about each speaker.

use crate::base::label::Label;
use crate::base::span::Span;
use crate::base::units::Permille;

/// A speaker of one dictation, numbered from 1 in the order Kantha first met them. A number once
/// given is never given to another speaker and never changes (see `Resolver`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SpeakerId(pub u32);

/// One speaker's stretch of speech on the dictation's clock, in samples. Turns of different
/// speakers may overlap (overlapped speech, see `MergeSettings::keep_overlap`); two turns of one
/// speaker never do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Turn {
    /// The first sample.
    pub start: u64,
    /// The sample after the last.
    pub end: u64,
    /// Who spoke.
    pub speaker: SpeakerId,
    /// How sure the evidence was, when it said.
    pub confidence: Option<Permille>,
}

impl Turn {
    /// Its samples; none when the turn is empty or runs backwards.
    #[must_use]
    pub const fn span(&self) -> Option<Span> {
        Span::new(self.start, self.end)
    }
}

/// What is known about a speaker: the host's role and the enrolled voice it was matched to, when
/// either is known. A speaker with neither is known only by its number.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct SpeakerInfo {
    /// The speaker.
    pub id: SpeakerId,
    /// The first role a host label gave it.
    pub role: Option<Label>,
    /// The first enrolled voice it was matched to.
    pub enrolled: Option<Label>,
}
