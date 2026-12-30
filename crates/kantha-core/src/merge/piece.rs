//! Evidence as pieces: each a span said to be one speaker key, with its origin and confidence,
//! in one canonical order, so the result never depends on the order the host handed them in.

use crate::base::label::Label;
use crate::base::span::Span;
use crate::base::units::Permille;
use crate::model::evidence::{Origin, Part, ScopedTurns, VoiceMatch};

/// Everything known about who spoke when, in one call of `Resolver::resolve`. Any part may be
/// empty. Samples are on the dictation's clock.
#[derive(Clone, Copy, Debug, Default)]
pub struct Evidence<'a> {
    /// The dictation's parts, with the roles host labels gave them.
    pub parts: &'a [Part],
    /// Recognisers' diarization, passed through, each with its scope (a request or a part).
    pub provider: &'a [ScopedTurns],
    /// Kantha's own clustering, each with its scope (the sidecar session).
    pub clusters: &'a [ScopedTurns],
    /// Enrolled voices heard.
    pub matches: &'a [VoiceMatch],
}

/// Who a piece says is speaking, before speakers are numbered.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum SpeakerKey {
    /// A role from a host label: the same role is the same speaker everywhere.
    Role(Label),
    /// An enrolled voice: the same everywhere.
    Enrolled(Label),
    /// A diarizer's label: the same speaker only within its origin and scope.
    Anonymous {
        /// Provider or cluster.
        origin: Origin,
        /// The request, part or session.
        scope: u64,
        /// The diarizer's label.
        label: Label,
    },
}

impl SpeakerKey {
    /// True for a role or an enrolled voice: a key that means one person wherever it is.
    pub(crate) const fn is_named(&self) -> bool {
        match self {
            SpeakerKey::Role(_) | SpeakerKey::Enrolled(_) => true,
            SpeakerKey::Anonymous { .. } => false,
        }
    }
}

/// One piece of evidence. The field order is the canonical order.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Piece {
    /// Its samples.
    pub span: Span,
    /// Where it comes from: its precedence.
    pub origin: Origin,
    /// How sure its source was; absent counts as 0 when pieces are ranked.
    pub confidence: Option<Permille>,
    /// Who it says is speaking.
    pub key: SpeakerKey,
}

/// The pieces of one call, and how many pieces of evidence were left out as empty or backwards.
pub(crate) struct Gathered {
    /// In canonical order, each once.
    pub pieces: Vec<Piece>,
    /// Evidence left out.
    pub dropped: u32,
}

/// Turns the evidence into pieces. A part with a role gives a host piece over each stretch of
/// speech other evidence found in it, or over the whole part when none did.
pub(crate) fn gather(evidence: &Evidence<'_>) -> Gathered {
    let mut gathered = Gathered {
        pieces: Vec::new(),
        dropped: 0,
    };
    for scoped in evidence.provider {
        gathered.turns(scoped, Origin::Provider);
    }
    for scoped in evidence.clusters {
        gathered.turns(scoped, Origin::Cluster);
    }
    for found in evidence.matches {
        gathered.matched(found);
    }
    let speech: Vec<Span> = gathered.pieces.iter().map(|piece| piece.span).collect();
    for part in evidence.parts {
        gathered.part(part, &speech);
    }
    gathered.pieces.sort();
    gathered.pieces.dedup();
    gathered
}

impl Gathered {
    /// Adds a piece, or counts a piece of evidence whose span was empty as dropped.
    fn add(&mut self, piece: Option<Piece>) {
        match piece {
            Some(piece) => self.pieces.push(piece),
            None => self.dropped = self.dropped.saturating_add(1),
        }
    }

    /// The turns of one diarizer scope.
    fn turns(&mut self, scoped: &ScopedTurns, origin: Origin) {
        for turn in &scoped.turns {
            let key = SpeakerKey::Anonymous {
                origin,
                scope: scoped.scope,
                label: turn.label.clone(),
            };
            self.add(turn.span().map(|span| Piece {
                span,
                origin,
                confidence: turn.confidence,
                key,
            }));
        }
    }

    /// One voice match.
    fn matched(&mut self, found: &VoiceMatch) {
        self.add(found.span().map(|span| Piece {
            span,
            origin: Origin::Voiceprint,
            confidence: Some(found.score),
            key: SpeakerKey::Enrolled(found.enrolled.clone()),
        }));
    }

    /// The host pieces of one part, if it has a role.
    fn part(&mut self, part: &Part, speech: &[Span]) {
        let Some(role) = &part.role else {
            return;
        };
        let Some(whole) = part.span() else {
            self.dropped = self.dropped.saturating_add(1);
            return;
        };
        let inside: Vec<Span> = speech
            .iter()
            .filter_map(|span| span.intersect(whole))
            .collect();
        let spans = if inside.is_empty() {
            vec![whole]
        } else {
            inside
        };
        for span in spans {
            self.add(Some(Piece {
                span,
                origin: Origin::Host,
                confidence: Some(Permille::FULL),
                key: SpeakerKey::Role(role.clone()),
            }));
        }
    }
}
