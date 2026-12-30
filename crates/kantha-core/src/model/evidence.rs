//! What Kantha is told about who spoke when: diarizers' turns with their own labels, matches of
//! enrolled voices, and the host's parts with their roles. Each source has a fixed rank.

use std::fmt;

use crate::base::label::Label;
use crate::base::span::Span;
use crate::base::units::Permille;

/// Where a piece of evidence comes from. The order is the precedence, lowest first: when two
/// sources disagree about a sample, the higher one wins.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Origin {
    /// Kantha's own clustering (the sidecar): anonymous labels, stable within a session.
    Cluster,
    /// A recogniser's diarization, passed through: anonymous labels, local to one request.
    Provider,
    /// A match of an enrolled voice, by voiceprint.
    Voiceprint,
    /// The host's label on a part (a button that says who speaks).
    Host,
}

/// A turn as a diarizer gives it: a label of its own, not yet a speaker of the dictation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawTurn {
    /// The first sample, on the dictation's clock.
    pub start: u64,
    /// The sample after the last.
    pub end: u64,
    /// The diarizer's label; it means the same speaker only within one scope.
    pub label: Label,
    /// How sure the diarizer was, when it says.
    pub confidence: Option<Permille>,
}

impl RawTurn {
    /// Its samples; none when empty or backwards.
    #[must_use]
    pub const fn span(&self) -> Option<Span> {
        Span::new(self.start, self.end)
    }
}

/// An enrolled voice heard in a stretch of sound.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VoiceMatch {
    /// The first sample, on the dictation's clock.
    pub start: u64,
    /// The sample after the last.
    pub end: u64,
    /// The enrolled speaker's id, as the host enrolled it.
    pub enrolled: Label,
    /// How alike the voices were, at or above the diarizer's threshold.
    pub score: Permille,
}

impl VoiceMatch {
    /// Its samples; none when empty or backwards.
    #[must_use]
    pub const fn span(&self) -> Option<Span> {
        Span::new(self.start, self.end)
    }
}

/// What one diarizer run found: turns with labels local to its scope, and voice matches.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Diarization {
    /// The turns, by start.
    pub turns: Vec<RawTurn>,
    /// The enrolled voices it heard.
    pub matches: Vec<VoiceMatch>,
}

/// Turns whose labels mean the same speaker only among themselves: one provider request, or one
/// sidecar session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScopedTurns {
    /// The scope: a request or part number for a provider, the session for the sidecar.
    pub scope: u64,
    /// The turns.
    pub turns: Vec<RawTurn>,
}

/// One part of a dictation, numbered and cut by the client as Shruti numbers it, with the role a
/// host label gave it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    /// The part's number.
    pub number: u32,
    /// Its first sample on the dictation's clock.
    pub start: u64,
    /// Its samples.
    pub length: u64,
    /// The role the host's label gives every word of it, when it has one.
    pub role: Option<Label>,
}

impl Part {
    /// Its samples; none when empty or past the end of the clock.
    #[must_use]
    pub const fn span(&self) -> Option<Span> {
        Span::from_length(self.start, self.length)
    }
}

/// A word of a phrase, in samples from the start of its part.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WordSpan {
    /// The word's first sample, from the part's start.
    pub start: u64,
    /// The sample after its last.
    pub end: u64,
}

/// A voice as a diarizer backend measured it. Only the backend that made it can compare it; a
/// voiceprint of another backend never matches. Its `Debug` shows lengths only: a voiceprint is
/// about a person and stays out of logs.
#[derive(Clone, PartialEq, Eq)]
pub struct Voiceprint {
    /// The backend that made it, with its version, such as `reference-1`.
    pub backend: Label,
    /// The backend's numbers.
    pub values: Vec<i16>,
}

impl fmt::Debug for Voiceprint {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Voiceprint")
            .field("backend", &self.backend)
            .field("values", &self.values.len())
            .finish()
    }
}

/// An enrolled speaker: the host's id for them and their voiceprint. The host keeps it; Kantha
/// is handed it for a session and keeps nothing after.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Enrollment {
    /// The host's id of the speaker.
    pub enrolled: Label,
    /// Their voice.
    pub voiceprint: Voiceprint,
}

#[cfg(test)]
#[allow(
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    unused_results
)]
mod tests {
    use super::*;

    // covers: REQ-KANTHA-022
    #[test]
    fn a_voiceprint_shows_no_values() {
        let print = Voiceprint {
            backend: Label::new("reference-1").unwrap(),
            values: vec![12_345, -4_321],
        };
        let shown = format!("{print:?}");
        assert!(!shown.contains("12345"));
        assert!(shown.contains("values: 2"));
    }

    #[test]
    fn host_outranks_voiceprint_outranks_provider_outranks_cluster() {
        assert!(Origin::Host > Origin::Voiceprint);
        assert!(Origin::Voiceprint > Origin::Provider);
        assert!(Origin::Provider > Origin::Cluster);
    }
}
