//! The walk along the clock that scoring needs: the stretches between consecutive boundaries of
//! any segment or collar, each with the reference and hypothesis speakers speaking in it. Two
//! segments of one speaker that overlap count that speaker once.

use crate::base::span::Span;

/// A segment on one side of the comparison, its speaker as an index into that side's names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Placed {
    /// Its samples.
    pub span: Span,
    /// Its speaker's index.
    pub speaker: usize,
}

/// Both sides, the collar zones, and how many speakers each side names.
pub(crate) struct Sides {
    /// The reference segments.
    pub reference: Vec<Placed>,
    /// The hypothesis segments.
    pub hypothesis: Vec<Placed>,
    /// Zones not scored: around every reference boundary.
    pub collars: Vec<Span>,
    /// Speakers the reference names.
    pub reference_speakers: usize,
    /// Speakers the hypothesis names.
    pub hypothesis_speakers: usize,
}

/// One stretch between two boundaries.
pub(crate) struct Stretch<'a> {
    /// Its length in samples, at least one.
    pub samples: u64,
    /// The reference speakers speaking, ascending.
    pub reference: &'a [usize],
    /// The hypothesis speakers speaking, ascending.
    pub hypothesis: &'a [usize],
    /// It lies in a collar zone.
    pub in_collar: bool,
}

/// What a boundary does.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Change {
    /// A reference speaker starts or stops.
    Reference(usize),
    /// A hypothesis speaker starts or stops.
    Hypothesis(usize),
    /// A collar zone starts or stops.
    Collar,
}

/// One boundary.
#[derive(Clone, Copy)]
struct Boundary {
    at: u64,
    change: Change,
    opens: bool,
}

/// Who is speaking right now, on both sides.
struct Speaking {
    reference_counts: Vec<u32>,
    hypothesis_counts: Vec<u32>,
    reference: Vec<usize>,
    hypothesis: Vec<usize>,
    collars: u32,
}

/// Calls `visit` for every stretch, in order along the clock, where anything is going on (a
/// speaker on either side, or a collar). Stretches where nothing is are skipped.
pub(crate) fn sweep(sides: &Sides, visit: &mut dyn FnMut(&Stretch<'_>)) {
    let boundaries = boundaries(sides);
    let mut speaking = Speaking {
        reference_counts: vec![0; sides.reference_speakers],
        hypothesis_counts: vec![0; sides.hypothesis_speakers],
        reference: Vec::new(),
        hypothesis: Vec::new(),
        collars: 0,
    };
    let mut index = 0_usize;
    while let Some(first) = boundaries.get(index) {
        let at = first.at;
        let rest = boundaries.get(index..).unwrap_or_default();
        let same = rest.iter().take_while(|boundary| boundary.at == at).count();
        for boundary in rest.iter().take(same) {
            speaking.apply(*boundary);
        }
        index = index.saturating_add(same);
        let Some(next) = boundaries.get(index) else {
            break;
        };
        speaking.report(next.at.saturating_sub(at), visit);
    }
}

/// Every boundary of every segment and collar, sorted by sample. Their order within one sample
/// does not matter: all of them are applied before the next stretch.
fn boundaries(sides: &Sides) -> Vec<Boundary> {
    let mut boundaries = Vec::new();
    let mut add = |span: Span, change: Change| {
        boundaries.push(Boundary {
            at: span.start(),
            change,
            opens: true,
        });
        boundaries.push(Boundary {
            at: span.end(),
            change,
            opens: false,
        });
    };
    for placed in &sides.reference {
        add(placed.span, Change::Reference(placed.speaker));
    }
    for placed in &sides.hypothesis {
        add(placed.span, Change::Hypothesis(placed.speaker));
    }
    for collar in &sides.collars {
        add(*collar, Change::Collar);
    }
    boundaries.sort_by_key(|boundary| boundary.at);
    boundaries
}

impl Speaking {
    /// Takes one boundary into account.
    fn apply(&mut self, boundary: Boundary) {
        match boundary.change {
            Change::Reference(speaker) => count(
                &mut self.reference_counts,
                &mut self.reference,
                speaker,
                boundary.opens,
            ),
            Change::Hypothesis(speaker) => count(
                &mut self.hypothesis_counts,
                &mut self.hypothesis,
                speaker,
                boundary.opens,
            ),
            Change::Collar if boundary.opens => self.collars = self.collars.saturating_add(1),
            Change::Collar => self.collars = self.collars.saturating_sub(1),
        }
    }

    /// Visits the stretch of `samples` from here, when anything is going on in it.
    fn report(&self, samples: u64, visit: &mut dyn FnMut(&Stretch<'_>)) {
        let busy = !self.reference.is_empty() || !self.hypothesis.is_empty() || self.collars > 0;
        if samples > 0 && busy {
            visit(&Stretch {
                samples,
                reference: &self.reference,
                hypothesis: &self.hypothesis,
                in_collar: self.collars > 0,
            });
        }
    }
}

/// Counts a segment of `speaker` opening or closing, and keeps the list of speakers speaking
/// (those with at least one open segment) sorted.
fn count(counts: &mut [u32], speaking: &mut Vec<usize>, speaker: usize, opens: bool) {
    let Some(open) = counts.get_mut(speaker) else {
        return;
    };
    let was_speaking = *open > 0;
    *open = if opens {
        open.saturating_add(1)
    } else {
        open.saturating_sub(1)
    };
    let is_speaking = *open > 0;
    if was_speaking == is_speaking {
        return;
    }
    match speaking.binary_search(&speaker) {
        Ok(position) if !is_speaking => {
            let _stopped = speaking.remove(position);
        }
        Err(position) if is_speaking => speaking.insert(position, speaker),
        Ok(_) | Err(_) => {}
    }
}
