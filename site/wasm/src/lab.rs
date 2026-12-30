//! The lab's use of the Kantha crates, with JSON in and out. The page (through `bindings`) and
//! the native tool (`make-play`) both call these, so the build machine and the browser run the
//! same code on the same samples.
//!
//! - [`Ear`]: the reference backend of `kantha-sidecar`, called directly as the sidecar's serve
//!   loop would call it, with the voices enrolled so far.
//! - [`Desk`]: one `kantha-core` resolver for one run of the play.
//! - [`score`]: `kantha-core`'s DER; [`words`]: its attribution of turns to the lines of a part.

use kantha_core::{
    DerSettings, Evidence, Label, MergeSettings, Part, Permille, RawTurn, Resolver, ScopedTurns,
    Segment, VoiceMatch, WordSpan, attribute_words, der, fnv1a,
};
use kantha_proto::WireEnrollment;
use kantha_sidecar::{Backend, BackendFailure, DiarizeInput, ReferenceBackend};
use serde::{Deserialize, Serialize};

/// The labels the sidecar's turns carry, as `kantha-client` names them.
const CLUSTER_PREFIX: &str = "s";
/// The play's sample rate.
pub const SAMPLE_RATE: u32 = 16_000;

/// A turn of a diarizer, as JSON.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct JsTurn {
    /// First sample on the play's clock.
    pub start: u64,
    /// The sample after the last.
    pub end: u64,
    /// The diarizer's own label.
    pub label: String,
    /// How sure it was, in thousandths.
    #[serde(default)]
    pub confidence: Option<u16>,
}

/// A voice match, as JSON.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct JsMatch {
    /// First sample on the play's clock.
    pub start: u64,
    /// The sample after the last.
    pub end: u64,
    /// The enrolled voice's id.
    pub enrolled: String,
    /// How alike, in thousandths.
    pub score: u16,
}

/// What the ear heard in one part.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Heard {
    /// Its clusters, on the play's clock.
    pub clusters: Vec<JsTurn>,
    /// The enrolled voices it recognised.
    pub matches: Vec<JsMatch>,
}

/// The reference backend with the voices enrolled so far.
#[derive(Default)]
pub struct Ear {
    backend: ReferenceBackend,
    enrolled: Vec<WireEnrollment>,
}

impl Ear {
    /// Enrolls (or enrolls again) the voice `id` from its clip.
    ///
    /// # Errors
    ///
    /// A bad id, or a clip the backend refuses or finds too little speech in.
    pub fn enroll(&mut self, id: &str, pcm: &[i16]) -> Result<(), String> {
        let label = Label::new(id).ok_or_else(|| format!("enroll: bad id {id:?}"))?;
        let measured = self
            .backend
            .enroll(pcm, SAMPLE_RATE)
            .map_err(|failure| format!("enroll: {}", failure_text(failure)))?;
        self.forget(label.as_str());
        self.enrolled.push(WireEnrollment {
            enrolled: label.as_str().to_owned(),
            backend: measured.backend,
            values: measured.values,
        });
        Ok(())
    }

    /// Forgets the voice `id`.
    pub fn forget(&mut self, id: &str) {
        self.enrolled.retain(|voice| voice.enrolled != id);
    }

    /// The ids of the voices enrolled, in order.
    #[must_use]
    pub fn enrolled(&self) -> Vec<String> {
        self.enrolled
            .iter()
            .map(|voice| voice.enrolled.clone())
            .collect()
    }

    /// Diarizes one part that starts at `start` on the play's clock.
    ///
    /// # Errors
    ///
    /// Why the backend did not do it.
    pub fn diarize(&mut self, session: u64, start: u64, pcm: &[i16]) -> Result<Heard, String> {
        let input = DiarizeInput {
            session,
            sample_rate: SAMPLE_RATE,
            speakers_max: None,
            enrolled: &self.enrolled,
            pcm,
        };
        let found = self
            .backend
            .diarize(&input)
            .map_err(|failure| format!("diarize: {}", failure_text(failure)))?;
        let clusters = found.turns.iter().map(|turn| JsTurn {
            start: start.saturating_add(turn.start),
            end: start.saturating_add(turn.end),
            label: Label::numbered(CLUSTER_PREFIX, turn.label)
                .as_str()
                .to_owned(),
            confidence: Some(turn.confidence),
        });
        let matches = found.matches.iter().filter_map(|found| {
            let voice = self.enrolled.get(usize::try_from(found.enrolled).ok()?)?;
            Some(JsMatch {
                start: start.saturating_add(found.start),
                end: start.saturating_add(found.end),
                enrolled: voice.enrolled.clone(),
                score: found.score,
            })
        });
        Ok(Heard {
            clusters: clusters.collect(),
            matches: matches.collect(),
        })
    }

    /// Forgets a session's speakers.
    pub fn end_session(&mut self, session: u64) {
        self.backend.end_session(session);
    }
}

/// A backend failure in words.
fn failure_text(failure: BackendFailure) -> &'static str {
    match failure {
        BackendFailure::Refused => "refused",
        BackendFailure::TooLittleSpeech => "too little speech",
        _ => "failed",
    }
}

/// A part, as JSON.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct JsPart {
    /// Its number.
    pub number: u32,
    /// Its first sample.
    pub start: u64,
    /// Its samples.
    pub length: u64,
    /// The role a host button gave it.
    #[serde(default)]
    pub role: Option<String>,
}

/// Turns of one scope, as JSON.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct JsScoped {
    /// The scope: a session or a request.
    pub scope: u64,
    /// Its turns.
    pub turns: Vec<JsTurn>,
}

/// One call's evidence, as JSON.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct JsEvidence {
    /// Parts, with the roles the host's buttons gave them.
    pub parts: Vec<JsPart>,
    /// A recogniser's labels.
    pub provider: Vec<JsScoped>,
    /// The sidecar's clusters.
    pub clusters: Vec<JsScoped>,
    /// Voice matches.
    pub matches: Vec<JsMatch>,
}

/// A resolved turn, as JSON.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct JsResolvedTurn {
    /// First sample.
    pub start: u64,
    /// The sample after the last.
    pub end: u64,
    /// The speaker's number.
    pub speaker: u32,
    /// How sure the evidence was.
    pub confidence: Option<u16>,
}

/// A speaker, as JSON.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct JsSpeaker {
    /// Its number.
    pub id: u32,
    /// The role a button gave it.
    pub role: Option<String>,
    /// The enrolled voice it was matched to.
    pub enrolled: Option<String>,
}

/// What one call of the resolver gave, as JSON.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct JsResolution {
    /// This call's turns.
    pub turns: Vec<JsResolvedTurn>,
    /// Every speaker so far.
    pub speakers: Vec<JsSpeaker>,
    /// Links kept apart because both sides had numbers.
    pub conflicts: u32,
    /// Evidence left out.
    pub dropped: u32,
}

/// One resolver: one run of the play.
#[derive(Default)]
pub struct Desk {
    resolver: Resolver,
}

impl Desk {
    /// A resolver that joins one speaker's turns across gaps of at most `join_gap` samples.
    #[must_use]
    pub fn new(join_gap: u64) -> Desk {
        Desk {
            resolver: Resolver::new(MergeSettings {
                join_gap_samples: join_gap,
            }),
        }
    }

    /// Resolves one call's evidence.
    ///
    /// # Errors
    ///
    /// A bad label, or the resolver's refusal.
    pub fn resolve(&mut self, evidence: &JsEvidence) -> Result<JsResolution, String> {
        let parts = evidence
            .parts
            .iter()
            .map(part)
            .collect::<Result<Vec<_>, _>>()?;
        let provider = scoped(&evidence.provider)?;
        let clusters = scoped(&evidence.clusters)?;
        let matches = evidence
            .matches
            .iter()
            .map(voice_match)
            .collect::<Result<Vec<_>, _>>()?;
        let call = Evidence {
            parts: &parts,
            provider: &provider,
            clusters: &clusters,
            matches: &matches,
        };
        let resolution = self
            .resolver
            .resolve(&call)
            .map_err(|problem| format!("resolve: {problem:?}"))?;
        let turns = resolution.turns.iter().map(|turn| JsResolvedTurn {
            start: turn.start,
            end: turn.end,
            speaker: turn.speaker.0,
            confidence: turn.confidence.map(Permille::get),
        });
        Ok(JsResolution {
            turns: turns.collect(),
            speakers: self.speakers(),
            conflicts: resolution.conflicts,
            dropped: resolution.dropped,
        })
    }

    /// Every speaker so far.
    #[must_use]
    pub fn speakers(&self) -> Vec<JsSpeaker> {
        let text = |label: Option<Label>| label.map(|label| label.as_str().to_owned());
        let speakers = self.resolver.speakers().into_iter();
        speakers
            .map(|info| JsSpeaker {
                id: info.id.0,
                role: text(info.role),
                enrolled: text(info.enrolled),
            })
            .collect()
    }
}

/// A label from JSON text.
fn label(text: &str) -> Result<Label, String> {
    Label::new(text).ok_or_else(|| format!("bad label {text:?}"))
}

/// A part from JSON.
fn part(part: &JsPart) -> Result<Part, String> {
    Ok(Part {
        number: part.number,
        start: part.start,
        length: part.length,
        role: part.role.as_deref().map(label).transpose()?,
    })
}

/// Scoped turns from JSON.
fn scoped(all: &[JsScoped]) -> Result<Vec<ScopedTurns>, String> {
    all.iter()
        .map(|scope| {
            let turns = scope.turns.iter().map(|turn| {
                Ok(RawTurn {
                    start: turn.start,
                    end: turn.end,
                    label: label(&turn.label)?,
                    confidence: turn.confidence.and_then(Permille::new),
                })
            });
            Ok(ScopedTurns {
                scope: scope.scope,
                turns: turns.collect::<Result<Vec<_>, String>>()?,
            })
        })
        .collect()
}

/// A voice match from JSON.
fn voice_match(found: &JsMatch) -> Result<VoiceMatch, String> {
    Ok(VoiceMatch {
        start: found.start,
        end: found.end,
        enrolled: label(&found.enrolled)?,
        score: Permille::new(found.score).ok_or("bad score")?,
    })
}

/// A scored segment, as JSON.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct JsSegment {
    /// First sample.
    pub start: u64,
    /// The sample after the last.
    pub end: u64,
    /// The speaker's name on its side.
    pub speaker: String,
}

/// A DER, as JSON.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JsDer {
    /// The rate in thousandths, when there is one.
    pub permille: Option<u64>,
    /// Scored reference speech, in samples.
    pub scored: u64,
    /// Missed speech.
    pub missed: u64,
    /// False alarm.
    pub false_alarm: u64,
    /// Speech given to the wrong speaker.
    pub confusion: u64,
    /// The pairs (reference, hypothesis) it was scored with.
    pub mapping: Vec<(String, String)>,
}

/// The DER of `hypothesis` against `reference`, with a collar of `collar` samples.
///
/// # Errors
///
/// A bad segment or label, or too many speakers.
pub fn score(
    reference: &[JsSegment],
    hypothesis: &[JsSegment],
    collar: u64,
) -> Result<JsDer, String> {
    let segments = |side: &[JsSegment]| -> Result<Vec<Segment>, String> {
        side.iter()
            .map(|segment| {
                Ok(Segment {
                    start: segment.start,
                    end: segment.end,
                    speaker: label(&segment.speaker)?,
                })
            })
            .collect()
    };
    let settings = DerSettings {
        collar_samples: collar,
        skip_overlap: false,
    };
    let scored = der(&segments(reference)?, &segments(hypothesis)?, settings)
        .map_err(|problem| format!("der: {problem:?}"))?;
    let mapping = scored
        .mapping
        .iter()
        .map(|(left, right)| (left.as_str().to_owned(), right.as_str().to_owned()));
    Ok(JsDer {
        permille: scored.permille(),
        scored: scored.scored,
        missed: scored.missed,
        false_alarm: scored.false_alarm,
        confusion: scored.confusion,
        mapping: mapping.collect(),
    })
}

/// A run of lines with one speaker, as JSON.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JsRun {
    /// The first line of the run, counted in the part.
    pub from_word: u32,
    /// The last line of the run.
    pub to_word: u32,
    /// Their speaker.
    pub speaker: u32,
}

/// Each line of a part (as Shruti's words, in samples from the part's start) with the speaker
/// of the turn it overlaps most.
///
/// # Errors
///
/// A bad part.
pub fn words(
    turns: &[JsResolvedTurn],
    part_json: &JsPart,
    lines: &[(u64, u64)],
) -> Result<Vec<JsRun>, String> {
    let turns: Vec<kantha_core::Turn> = turns
        .iter()
        .map(|turn| kantha_core::Turn {
            start: turn.start,
            end: turn.end,
            speaker: kantha_core::SpeakerId(turn.speaker),
            confidence: turn.confidence.and_then(Permille::new),
        })
        .collect();
    let spans: Vec<WordSpan> = lines
        .iter()
        .map(|(start, end)| WordSpan {
            start: *start,
            end: *end,
        })
        .collect();
    let runs = attribute_words(&turns, &part(part_json)?, &spans);
    let runs = runs.iter().map(|run| JsRun {
        from_word: run.from_word,
        to_word: run.to_word,
        speaker: run.speaker.0,
    });
    Ok(runs.collect())
}

/// The FNV-1a digest of `text`, as 16 hexadecimal digits.
#[must_use]
pub fn digest(text: &str) -> String {
    format!("{:016x}", fnv1a(text.as_bytes()))
}
