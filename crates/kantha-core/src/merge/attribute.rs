//! Turns onto Shruti's units: each part gets its turns, cut to its samples, and the speaker who
//! spoke most of it; each word of a phrase gets the speaker of the turn it overlaps most, and
//! words of one speaker in a row become a run (`fromWord`, `toWord`, speaker).

use std::collections::BTreeMap;

use crate::base::span::Span;
use crate::model::evidence::{Part, WordSpan};
use crate::model::turn::{SpeakerId, Turn};

/// The speakers of one part.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartSpeakers {
    /// The part's number.
    pub part: u32,
    /// The speaker of most of its samples; ties go to the lower number. None when no turn
    /// touches the part.
    pub speaker: Option<SpeakerId>,
    /// The turns within it, cut to its samples, by start.
    pub turns: Vec<Turn>,
}

/// Words of one speaker in a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WordRun {
    /// The first word's index in the phrase.
    pub from_word: u32,
    /// The last word's index, included.
    pub to_word: u32,
    /// Who said them.
    pub speaker: SpeakerId,
}

/// The speakers of each part, in the order of `parts`. A part whose span is empty or past the
/// end of the clock gets no turns.
#[must_use]
pub fn attribute_parts(turns: &[Turn], parts: &[Part]) -> Vec<PartSpeakers> {
    parts
        .iter()
        .map(|part| {
            let inside = part.span().map(|span| cut(turns, span)).unwrap_or_default();
            PartSpeakers {
                part: part.number,
                speaker: dominant(&inside),
                turns: inside,
            }
        })
        .collect()
}

/// The runs of words of one speaker in a phrase of `part`. Each word goes to the turn it
/// overlaps most (ties to the earlier turn); a word no turn overlaps goes to the part's speaker,
/// and when the part has none either it is in no run.
#[must_use]
pub fn attribute_words(turns: &[Turn], part: &Part, words: &[WordSpan]) -> Vec<WordRun> {
    let inside = part.span().map(|span| cut(turns, span)).unwrap_or_default();
    let fallback = dominant(&inside);
    let mut runs: Vec<WordRun> = Vec::new();
    for (index, word) in words.iter().enumerate() {
        let Ok(index) = u32::try_from(index) else {
            break;
        };
        let at = Span::new(word.start, word.end).and_then(|span| span.shifted(part.start));
        let Some(speaker) = at.and_then(|span| best_turn(&inside, span)).or(fallback) else {
            continue;
        };
        match runs.last_mut() {
            Some(run) if run.speaker == speaker && run.to_word.checked_add(1) == Some(index) => {
                run.to_word = index;
            }
            Some(_) | None => runs.push(WordRun {
                from_word: index,
                to_word: index,
                speaker,
            }),
        }
    }
    runs
}

/// The turns that overlap `span`, cut to it, by start.
fn cut(turns: &[Turn], span: Span) -> Vec<Turn> {
    let mut inside: Vec<Turn> = turns
        .iter()
        .filter_map(|turn| {
            let shared = turn.span()?.intersect(span)?;
            Some(Turn {
                start: shared.start(),
                end: shared.end(),
                ..*turn
            })
        })
        .collect();
    inside.sort_by_key(|turn| (turn.start, turn.end, turn.speaker));
    inside
}

/// The speaker with the most samples among `turns`; ties go to the lower number.
fn dominant(turns: &[Turn]) -> Option<SpeakerId> {
    let mut samples: BTreeMap<SpeakerId, u64> = BTreeMap::new();
    for turn in turns {
        let length = turn.span().map_or(0, Span::samples);
        let total = samples.entry(turn.speaker).or_insert(0);
        *total = total.saturating_add(length);
    }
    samples
        .into_iter()
        .fold(
            None,
            |kept: Option<(SpeakerId, u64)>, (speaker, length)| match kept {
                Some((_, most)) if most >= length => kept,
                Some(_) | None => Some((speaker, length)),
            },
        )
        .map(|(speaker, _)| speaker)
}

/// The speaker of the turn that overlaps `word` most; ties go to the earlier turn.
fn best_turn(turns: &[Turn], word: Span) -> Option<SpeakerId> {
    turns
        .iter()
        .filter_map(|turn| Some((turn.speaker, turn.span()?.overlap(word))))
        .filter(|(_, shared)| *shared > 0)
        .fold(None, |kept: Option<(SpeakerId, u64)>, found| match kept {
            Some((_, most)) if most >= found.1 => kept,
            Some(_) | None => Some(found),
        })
        .map(|(speaker, _)| speaker)
}
