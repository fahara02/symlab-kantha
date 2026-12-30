//! Overlapped speech: who speaks at once with a stretch's winner, when the resolver keeps it.
//!
//! A source is one origin, and for an anonymous label one scope: one diarizer request, one
//! sidecar session, the voice matches, the host's labels. A source *agrees* with the winner
//! when it has a piece in the stretch that is the winner's speaker: the winner's own piece, a
//! piece of the same key, or one whose key has (or is linked to) the winner's number. Every
//! other speaker an agreeing source says in the stretch speaks too; a source that does not
//! agree is overruled, as without overlap.
//!
//! So a recogniser that hears A and B at once gives two speakers, and still does when a
//! voiceprint names A; two requests that disagree about one stretch do not make overlap.

use std::collections::{BTreeMap, BTreeSet};

use crate::base::span::Span;
use crate::merge::piece::{Piece, Source, SpeakerKey};
use crate::merge::registry::Registry;
use crate::model::turn::SpeakerId;

/// A stretch of the clock and the pieces that cover it.
pub(crate) struct Covered {
    /// Its samples.
    pub span: Span,
    /// The winning piece.
    pub winner: usize,
    /// The other pieces covering it, by rank; empty unless overlap is kept.
    pub others: Vec<usize>,
}

/// The pieces that speak at once with the winner of `stretch`, whose number is `winner_id`:
/// those of every agreeing source, by rank, the first of each key other than the winner's.
pub(crate) fn alongside(
    registry: &Registry,
    pieces: &[Piece],
    links: &BTreeMap<SpeakerKey, SpeakerKey>,
    (stretch, winner_id): (&Covered, SpeakerId),
) -> Vec<usize> {
    let Some(first) = pieces.get(stretch.winner) else {
        return Vec::new();
    };
    let is_winner = |key: &SpeakerKey| {
        key == &first.key
            || registry.id(key) == Some(winner_id)
            || links
                .get(key)
                .is_some_and(|named| named == &first.key || registry.id(named) == Some(winner_id))
    };
    let mut agreeing: BTreeSet<Source> = BTreeSet::new();
    let _own = agreeing.insert(first.source());
    let covering = || {
        stretch
            .others
            .iter()
            .filter_map(|index| Some((*index, pieces.get(*index)?)))
    };
    for (_, piece) in covering() {
        if is_winner(&piece.key) {
            let _agrees = agreeing.insert(piece.source());
        }
    }
    let mut keys: Vec<&SpeakerKey> = vec![&first.key];
    let mut found = Vec::new();
    for (index, piece) in covering() {
        if agreeing.contains(&piece.source()) && !keys.contains(&&piece.key) {
            keys.push(&piece.key);
            found.push(index);
        }
    }
    found
}
