//! The lines an external program says, read one at a time, and the answer they make up. Every
//! line is checked here: a number out of range, a label that is not one, or too many values is
//! a line that cannot be read, and the job fails with an error.
//!
//! ```text
//! ready <name> <version> <sample rate, 0 for several> <enrolls: 0 or 1>
//! turn <start> <end> <speaker> <confidence in thousandths>
//! embedding <speaker> <value> <value> …
//! voiceprint <value> <value> …
//! done
//! failed <refused | error | too-little-speech>
//! ```

use std::collections::BTreeMap;

use kantha_core::Label;
use kantha_proto::VOICEPRINT_VALUES_MAX;

use crate::backend::BackendFailure;

/// The most turns one answer may hold.
pub(crate) const TURNS_MAX: usize = 100_000;

/// What the program said when it started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Hello {
    /// Its model's name.
    pub name: Label,
    /// Its model's version.
    pub version: u32,
    /// The only sample rate it takes; 0 for several.
    pub sample_rate: u32,
    /// It measures voices for enrollment.
    pub enrolls: bool,
}

/// One turn the program found, in samples from the start of the clip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SaidTurn {
    /// The first sample.
    pub start: u64,
    /// The sample after the last.
    pub end: u64,
    /// The program's own name for the speaker, the same speaker within a session.
    pub speaker: Label,
    /// How sure, in thousandths.
    pub confidence: u16,
}

/// Everything the program said for one job, up to `done`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Answer {
    /// The turns, as said.
    pub turns: Vec<SaidTurn>,
    /// Each speaker's embedding, when the program measured one.
    pub embeddings: BTreeMap<Label, Vec<i16>>,
    /// The voiceprint of an enroll job.
    pub voiceprint: Option<Vec<i16>>,
    /// The program said it did not do the job.
    pub failed: Option<BackendFailure>,
}

/// What reading one more line gave.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// Read on.
    More,
    /// The answer is whole.
    Done,
    /// The program did not do the job.
    Failed(BackendFailure),
}

/// The start line; none when it is not one.
pub(crate) fn hello(line: &str) -> Option<Hello> {
    let mut words = line.split_ascii_whitespace();
    if words.next()? != "ready" {
        return None;
    }
    let name = Label::new(words.next()?)?;
    let version = words.next()?.parse().ok()?;
    let sample_rate = words.next()?.parse().ok()?;
    let enrolls = match words.next()? {
        "0" => false,
        "1" => true,
        _ => return None,
    };
    words.next().is_none().then_some(Hello {
        name,
        version,
        sample_rate,
        enrolls,
    })
}

impl Answer {
    /// Takes one line in.
    ///
    /// # Errors
    ///
    /// [`BackendFailure::Error`] for a line that cannot be read, or one too many.
    pub(crate) fn take(&mut self, line: &str) -> Result<Step, BackendFailure> {
        let mut words = line.split_ascii_whitespace();
        let step = match words.next() {
            Some("turn") => self.turn(&mut words).map(|()| Step::More),
            Some("embedding") => self.embedding(&mut words).map(|()| Step::More),
            Some("voiceprint") => self.voiceprint(&mut words).map(|()| Step::More),
            Some("done") => Some(Step::Done),
            Some("failed") => words.next().and_then(failure).map(Step::Failed),
            Some(_) | None => None,
        };
        step.ok_or(BackendFailure::Error)
    }

    fn turn<'a>(&mut self, words: &mut impl Iterator<Item = &'a str>) -> Option<()> {
        if self.turns.len() >= TURNS_MAX {
            return None;
        }
        let start = words.next()?.parse().ok()?;
        let end = words.next()?.parse().ok()?;
        let speaker = Label::new(words.next()?)?;
        let confidence = words.next()?.parse().ok().filter(|value| *value <= 1000)?;
        self.turns.push(SaidTurn {
            start,
            end,
            speaker,
            confidence,
        });
        words.next().is_none().then_some(())
    }

    fn embedding<'a>(&mut self, words: &mut impl Iterator<Item = &'a str>) -> Option<()> {
        let speaker = Label::new(words.next()?)?;
        let values = values(words)?;
        let _replaced = self.embeddings.insert(speaker, values);
        Some(())
    }

    fn voiceprint<'a>(&mut self, words: &mut impl Iterator<Item = &'a str>) -> Option<()> {
        self.voiceprint = Some(values(words)?);
        Some(())
    }
}

/// One to [`VOICEPRINT_VALUES_MAX`] whole numbers that fit 16 bits.
fn values<'a>(words: &mut impl Iterator<Item = &'a str>) -> Option<Vec<i16>> {
    let mut values = Vec::new();
    for word in words {
        if values.len() >= VOICEPRINT_VALUES_MAX {
            return None;
        }
        values.push(word.parse().ok()?);
    }
    (!values.is_empty()).then_some(values)
}

/// The failure a `failed` line names.
fn failure(word: &str) -> Option<BackendFailure> {
    match word {
        "refused" => Some(BackendFailure::Refused),
        "error" => Some(BackendFailure::Error),
        "too-little-speech" => Some(BackendFailure::TooLittleSpeech),
        _ => None,
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    unused_results
)]
mod tests {
    use super::*;

    // covers: REQ-KANTHA-052
    #[test]
    fn the_start_line_names_the_model() {
        let started = hello("ready segmenter 3 16000 1").unwrap();
        assert_eq!((started.name.as_str(), started.version), ("segmenter", 3));
        assert!(started.enrolls);
        assert_eq!(hello("ready segmenter 3 16000 2"), None);
        assert_eq!(hello("ready two words 3 16000 1"), None);
    }

    // covers: REQ-KANTHA-052
    #[test]
    fn an_answer_ends_at_done_or_failed() {
        let mut answer = Answer::default();
        assert_eq!(answer.take("turn 0 16000 A 900"), Ok(Step::More));
        assert_eq!(answer.take("turn 8000 24000 B 700"), Ok(Step::More));
        assert_eq!(answer.take("embedding A 3 -4 5"), Ok(Step::More));
        assert_eq!(answer.take("done"), Ok(Step::Done));
        assert_eq!(answer.turns.len(), 2);
        assert_eq!(answer.embeddings[&Label::new("A").unwrap()], vec![3, -4, 5]);
        assert_eq!(
            answer.take("failed too-little-speech"),
            Ok(Step::Failed(BackendFailure::TooLittleSpeech))
        );
    }

    // covers: REQ-KANTHA-052
    #[test]
    fn every_line_that_cannot_be_read_is_an_error() {
        let mut answer = Answer::default();
        let long = format!("voiceprint {}", "1 ".repeat(VOICEPRINT_VALUES_MAX + 1));
        let bad = [
            "turn 0 16000 A 1001",
            "turn 0 16000 two words 5",
            "turn -1 16000 A 5",
            "embedding A",
            "embedding A 40000",
            "voiceprint",
            "failed tired",
            "hello",
            "",
            long.as_str(),
        ];
        for line in bad {
            assert_eq!(answer.take(line), Err(BackendFailure::Error), "{line}");
        }
    }
}
