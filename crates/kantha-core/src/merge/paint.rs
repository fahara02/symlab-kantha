//! The walk along the clock that decides who speaks: between consecutive boundaries of any
//! piece, the pieces that cover the stretch, ranked. The first of them is the winner.
//!
//! Rank, highest first: the origin's precedence (host, voiceprint, provider, cluster), then
//! confidence (absent counts as 0), then the piece's place in the canonical order (earlier wins).
//! So every sample has at most one speaker, and the same evidence always paints the same way.

use std::cmp::Reverse;
use std::collections::BTreeSet;

use crate::base::span::Span;
use crate::base::units::Permille;
use crate::merge::piece::Piece;
use crate::model::evidence::Origin;

/// A piece's rank among the pieces that cover a stretch; the smallest rank wins.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Rank {
    origin: Reverse<Origin>,
    confidence: Reverse<Permille>,
    /// The piece's index in the canonical order.
    pub index: usize,
}

/// One boundary of a piece.
#[derive(Clone, Copy)]
struct Boundary {
    at: u64,
    opens: bool,
    rank: Rank,
}

/// Calls `visit` for every stretch covered by at least one piece, in order along the clock,
/// with the ranks of the pieces covering it (the first is the winner).
pub(crate) fn paint(pieces: &[Piece], visit: &mut dyn FnMut(Span, &BTreeSet<Rank>)) {
    let boundaries = boundaries(pieces);
    let mut covering: BTreeSet<Rank> = BTreeSet::new();
    let mut index = 0_usize;
    while let Some(first) = boundaries.get(index) {
        let at = first.at;
        let rest = boundaries.get(index..).unwrap_or_default();
        let same = rest.iter().take_while(|boundary| boundary.at == at).count();
        for boundary in rest.iter().take(same) {
            if boundary.opens {
                let _added = covering.insert(boundary.rank);
            } else {
                let _removed = covering.remove(&boundary.rank);
            }
        }
        index = index.saturating_add(same);
        let Some(next) = boundaries.get(index) else {
            break;
        };
        if let Some(span) = Span::new(at, next.at).filter(|_| !covering.is_empty()) {
            visit(span, &covering);
        }
    }
}

/// Both boundaries of every piece, sorted by sample.
fn boundaries(pieces: &[Piece]) -> Vec<Boundary> {
    let mut boundaries = Vec::with_capacity(pieces.len().saturating_mul(2));
    for (index, piece) in pieces.iter().enumerate() {
        let rank = Rank {
            origin: Reverse(piece.origin),
            confidence: Reverse(piece.confidence.unwrap_or(Permille::ZERO)),
            index,
        };
        for (at, opens) in [(piece.span.start(), true), (piece.span.end(), false)] {
            boundaries.push(Boundary { at, opens, rank });
        }
    }
    boundaries.sort_by_key(|boundary| boundary.at);
    boundaries
}
