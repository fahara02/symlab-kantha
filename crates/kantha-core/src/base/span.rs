//! A stretch of samples on one clock: half-open and never empty, so every function that takes a
//! span can count on `start < end`.

/// The samples `[start, end)` on one clock (a dictation's, or a clip's). Never empty.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Span {
    start: u64,
    end: u64,
}

impl Span {
    /// The span from `start` up to, not including, `end`; none when it would be empty or run
    /// backwards.
    ///
    /// ```
    /// use kantha_core::Span;
    /// assert_eq!(Span::new(10, 20).map(Span::samples), Some(10));
    /// assert_eq!(Span::new(20, 20), None);
    /// ```
    #[must_use]
    pub const fn new(start: u64, end: u64) -> Option<Span> {
        if start < end {
            Some(Span { start, end })
        } else {
            None
        }
    }

    /// The span of `length` samples from `start`; none when empty or past the end of the clock.
    #[must_use]
    pub const fn from_length(start: u64, length: u64) -> Option<Span> {
        match start.checked_add(length) {
            Some(end) => Span::new(start, end),
            None => None,
        }
    }

    /// The first sample.
    #[must_use]
    pub const fn start(self) -> u64 {
        self.start
    }

    /// The sample after the last.
    #[must_use]
    pub const fn end(self) -> u64 {
        self.end
    }

    /// How many samples it holds; at least one.
    #[must_use]
    pub const fn samples(self) -> u64 {
        self.end.saturating_sub(self.start)
    }

    /// The samples it shares with `other`, which may be none.
    #[must_use]
    pub fn intersect(self, other: Span) -> Option<Span> {
        Span::new(self.start.max(other.start), self.end.min(other.end))
    }

    /// How many samples it shares with `other`.
    #[must_use]
    pub fn overlap(self, other: Span) -> u64 {
        self.intersect(other).map_or(0, Span::samples)
    }

    /// The same span moved `offset` samples later; none past the end of the clock.
    #[must_use]
    pub const fn shifted(self, offset: u64) -> Option<Span> {
        match (self.start.checked_add(offset), self.end.checked_add(offset)) {
            (Some(start), Some(end)) => Some(Span { start, end }),
            _ => None,
        }
    }
}

#[cfg(test)]
#[allow(
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    unused_results
)]
mod tests {
    use super::*;

    #[test]
    fn spans_are_never_empty_and_overlap_counts_shared_samples() {
        assert_eq!(Span::new(5, 4), None);
        assert_eq!(Span::from_length(u64::MAX, 1), None);
        let left = Span::new(0, 10).unwrap();
        let right = Span::new(5, 20).unwrap();
        assert_eq!(left.overlap(right), 5);
        assert_eq!(left.intersect(Span::new(10, 11).unwrap()), None);
        assert_eq!(left.shifted(3), Span::new(3, 13));
    }
}
