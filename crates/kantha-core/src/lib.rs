//! # kantha-core
//!
//! Who spoke when, worked out from what is known, as pure functions: no input or output, no
//! clock, no randomness, no dependency, and whole numbers in every decision, so the same
//! evidence gives the same turns on every machine.
//!
//! - [`Resolver`]: the evidence of a dictation ([`Evidence`]: recognisers' diarization passed
//!   through, Kantha's own clustering, voiceprint matches, and the host's labels on parts) in,
//!   [`Turn`]s of numbered speakers out. Every sample has at most one speaker, unless
//!   [`MergeSettings::keep_overlap`] keeps overlapped speech that one source reports; when sources
//!   disagree, the **host label wins over a voiceprint match, which wins over a provider's
//!   label, which wins over Kantha's own clustering** ([`Origin`]). Speaker numbers stay the same
//!   across every call of one dictation.
//! - [`attribute_parts`] and [`attribute_words`]: turns onto Shruti's parts and the words of a
//!   phrase, by sample range.
//! - [`der`]: the diarization error rate, with a collar and optional skipping of overlapped
//!   speech, as whole-number sums ([`Der`]); [`parse_rttm`] reads reference turns.
//! - [`similarity_permille`]: how alike two voiceprints are, in thousandths.
//!
//! ```
//! use kantha_core::{Evidence, Label, MergeSettings, Part, RawTurn, Resolver, ScopedTurns};
//!
//! let label = |text| Label::new(text).unwrap();
//! let parts = [Part { number: 0, start: 0, length: 32_000, role: Some(label("interviewer")) }];
//! let provider = [ScopedTurns {
//!     scope: 0,
//!     turns: vec![RawTurn { start: 0, end: 16_000, label: label("A"), confidence: None }],
//! }];
//! let mut resolver = Resolver::new(MergeSettings::default());
//! let evidence = Evidence::new().with_parts(&parts).with_provider(&provider);
//! let resolution = resolver.resolve(&evidence).unwrap();
//! assert_eq!(resolution.turns.len(), 1);
//! let speaker = resolver.speaker(resolution.turns[0].speaker).unwrap();
//! assert_eq!(speaker.role, Some(label("interviewer")));
//! ```
//!
//! The source folders are layers, lowest first: `base`, `model`, `score`, `merge`. A layer uses
//! only itself and the layers below it. This file is the table of contents of the public API.

#![forbid(unsafe_code)]

mod base;
mod merge;
mod model;
mod score;

pub use base::label::{LABEL_BYTES_MAX, Label};
pub use base::similarity::{fnv1a, similarity_permille};
pub use base::span::Span;
pub use base::units::{Permille, Ratio, ms_from_samples, samples_from_ms};
pub use merge::attribute::{PartSpeakers, WordRun, attribute_parts, attribute_words};
pub use merge::piece::Evidence;
pub use merge::registry::SPEAKER_KEYS_MAX;
pub use merge::resolve::{MergeError, MergeSettings, PIECES_MAX, Resolution, Resolver};
pub use model::evidence::{
    Diarization, Enrollment, Origin, Part, RawTurn, ScopedTurns, VoiceMatch, Voiceprint, WordSpan,
};
pub use model::turn::{SpeakerId, SpeakerInfo, Turn};
pub use score::der::{Der, DerSettings, SEGMENTS_MAX, ScoreError, Segment, der};
pub use score::mapping::{SPEAKERS_LARGER_MAX, SPEAKERS_SMALLER_MAX};
pub use score::rttm::{RttmError, RttmProblem, parse_rttm, seconds_to_samples};
