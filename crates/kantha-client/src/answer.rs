//! Jobs as they go to the sidecar, and what the sidecar's answers mean: whether a message is the
//! answer to a job, and whether it fits the job (every turn inside the clip, every match naming
//! a voice the job carried). An answer that does not fit is a broken sidecar.

use kantha_core::{Diarization, Enrollment, Label, Permille, RawTurn, VoiceMatch, Voiceprint};
use kantha_proto::{
    DiarizeJob, EnrollJob, FailureReason, Message, VOICEPRINT_VALUES_MAX, WireMatch, WireTurn,
};

use crate::diarize::DiarizeFailure;

/// The prefix of a sidecar's speaker labels: label 3 of a session is `s3`.
pub const SIDECAR_LABEL_PREFIX: &str = "s";

/// Work for the sidecar, without its job number yet.
pub(crate) enum Work {
    /// A diarize job.
    Diarize(DiarizeJob),
    /// An enroll job.
    Enroll(EnrollJob),
    /// A session to forget; not answered.
    EndSession(u64),
}

/// What answer a job expects, to judge the answer by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Expect {
    /// Turns within a clip of `samples`, matches of fewer than `enrolled` voices.
    Diarized {
        /// Samples in the clip.
        samples: u64,
        /// Voices the job carried.
        enrolled: usize,
    },
    /// A voiceprint.
    Enrolled,
}

/// What a message from the sidecar means for the job waiting on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Verdict {
    /// The answer, and it fits.
    Answer,
    /// The sidecar says it did not do the job.
    Failed(DiarizeFailure),
    /// A late answer to a health check: read on.
    Ignore,
    /// Not an answer, or an answer that does not fit.
    Broken,
}

impl Work {
    /// What the answer must be.
    pub(crate) fn expect(&self) -> Option<Expect> {
        match self {
            Work::Diarize(job) => Some(Expect::Diarized {
                samples: u64::try_from(job.pcm.len()).unwrap_or(u64::MAX),
                enrolled: job.enrolled.len(),
            }),
            Work::Enroll(_) => Some(Expect::Enrolled),
            Work::EndSession(_) => None,
        }
    }

    /// The message, numbered `id`.
    pub(crate) fn into_message(self, id: u64) -> Message {
        match self {
            Work::Diarize(job) => Message::Diarize(DiarizeJob { id, ..job }),
            Work::Enroll(job) => Message::Enroll(EnrollJob { id, ..job }),
            Work::EndSession(session) => Message::EndSession { session },
        }
    }
}

/// What `message` means for job `id`, which expects `expect`. The scrutinee is a pair, so the
/// last arm is every other pair: an answer to another job, of another kind, or no answer.
pub(crate) fn judge(message: &Message, id: u64, expect: Expect) -> Verdict {
    match (message, expect) {
        (
            Message::Diarized {
                id: answered,
                turns,
                matches,
            },
            Expect::Diarized { samples, enrolled },
        ) if *answered == id => fits(turns, matches, samples, enrolled),
        (
            Message::Enrolled {
                id: answered,
                backend,
                values,
            },
            Expect::Enrolled,
        ) if *answered == id => voiceprint_fits(backend, values),
        (
            Message::Failed {
                id: answered,
                reason,
            },
            _,
        ) if *answered == id => Verdict::Failed(failure(*reason)),
        (Message::Healthy { .. }, _) => Verdict::Ignore,
        _ => Verdict::Broken,
    }
}

/// Answer when a voiceprint names its backend with a label and holds 1 to the most numbers.
fn voiceprint_fits(backend: &str, values: &[i16]) -> Verdict {
    let fine = Label::new(backend).is_some()
        && !values.is_empty()
        && values.len() <= VOICEPRINT_VALUES_MAX;
    if fine {
        Verdict::Answer
    } else {
        Verdict::Broken
    }
}

/// Answer when every turn and match lies within the clip and every match names a voice the job
/// carried; broken otherwise.
fn fits(turns: &[WireTurn], matches: &[WireMatch], samples: u64, enrolled: usize) -> Verdict {
    let within = |start: u64, end: u64| start < end && end <= samples;
    let turns_fit = turns.iter().all(|turn| within(turn.start, turn.end));
    let matches_fit = matches.iter().all(|found| {
        let known = usize::try_from(found.enrolled).is_ok_and(|index| index < enrolled);
        known && within(found.start, found.end)
    });
    if turns_fit && matches_fit {
        Verdict::Answer
    } else {
        Verdict::Broken
    }
}

/// The failure a sidecar's reason stands for.
const fn failure(reason: FailureReason) -> DiarizeFailure {
    match reason {
        FailureReason::Refused => DiarizeFailure::Refused,
        FailureReason::Error | FailureReason::Expired => DiarizeFailure::Error,
        FailureReason::Busy => DiarizeFailure::Busy,
        FailureReason::TooLittleSpeech => DiarizeFailure::TooLittleSpeech,
    }
}

/// A judged diarize answer on the dictation's clock: its clip started at `start`, and its
/// matches name the voices of `enrolled`.
pub(crate) fn diarization(
    message: Message,
    start: u64,
    enrolled: &[Enrollment],
) -> Result<Diarization, DiarizeFailure> {
    let Message::Diarized { turns, matches, .. } = message else {
        return Err(DiarizeFailure::Broken);
    };
    let turns = turns
        .iter()
        .map(|turn| {
            Some(RawTurn {
                start: start.checked_add(turn.start)?,
                end: start.checked_add(turn.end)?,
                label: Label::numbered(SIDECAR_LABEL_PREFIX, turn.label),
                confidence: Permille::new(turn.confidence),
            })
        })
        .collect::<Option<Vec<RawTurn>>>()
        .ok_or(DiarizeFailure::Broken)?;
    let matches = matches
        .iter()
        .map(|found| {
            let index = usize::try_from(found.enrolled).ok()?;
            Some(VoiceMatch {
                start: start.checked_add(found.start)?,
                end: start.checked_add(found.end)?,
                enrolled: enrolled.get(index)?.enrolled.clone(),
                score: Permille::new(found.score)?,
            })
        })
        .collect::<Option<Vec<VoiceMatch>>>()
        .ok_or(DiarizeFailure::Broken)?;
    Ok(Diarization { turns, matches })
}

/// A judged enroll answer as a voiceprint.
pub(crate) fn voiceprint(message: Message) -> Result<Voiceprint, DiarizeFailure> {
    let Message::Enrolled {
        backend, values, ..
    } = message
    else {
        return Err(DiarizeFailure::Broken);
    };
    let backend = Label::new(&backend).ok_or(DiarizeFailure::Broken)?;
    Ok(Voiceprint { backend, values })
}

#[cfg(test)]
#[allow(
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    unused_results
)]
mod tests {
    use super::*;

    fn diarized(id: u64, end: u64, enrolled: u32) -> Message {
        Message::Diarized {
            id,
            turns: vec![WireTurn {
                start: 0,
                end,
                label: 1,
                confidence: 500,
            }],
            matches: vec![WireMatch {
                start: 0,
                end: 10,
                enrolled,
                score: 900,
            }],
        }
    }

    // covers: REQ-KANTHA-038
    #[test]
    fn answers_outside_the_clip_or_naming_unknown_voices_are_broken() {
        let expect = Expect::Diarized {
            samples: 100,
            enrolled: 1,
        };
        assert_eq!(judge(&diarized(4, 100, 0), 4, expect), Verdict::Answer);
        assert_eq!(judge(&diarized(4, 101, 0), 4, expect), Verdict::Broken);
        assert_eq!(judge(&diarized(4, 100, 1), 4, expect), Verdict::Broken);
        assert_eq!(judge(&diarized(5, 100, 0), 4, expect), Verdict::Broken);
        let healthy = Message::Healthy { id: 1, sessions: 0 };
        assert_eq!(judge(&healthy, 4, expect), Verdict::Ignore);
    }

    // covers: REQ-KANTHA-038
    #[test]
    fn turns_come_back_on_the_dictations_clock() {
        let voice = Enrollment {
            enrolled: Label::new("person-1").unwrap(),
            voiceprint: Voiceprint {
                backend: Label::new("reference-1").unwrap(),
                values: vec![1],
            },
        };
        let found = diarization(diarized(4, 100, 0), 48_000, &[voice]).unwrap();
        assert_eq!((found.turns[0].start, found.turns[0].end), (48_000, 48_100));
        assert_eq!(found.turns[0].label.as_str(), "s1");
        assert_eq!(found.matches[0].enrolled.as_str(), "person-1");
    }
}
