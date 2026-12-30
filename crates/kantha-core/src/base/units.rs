//! Whole-number units: thousandths for confidence and rates, and the conversions between
//! milliseconds and samples. Decisions never use floating point.

/// Thousandths, 0 to 1000: a confidence or a score.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Permille(u16);

impl Permille {
    /// No confidence at all.
    pub const ZERO: Permille = Permille(0);
    /// Full confidence.
    pub const FULL: Permille = Permille(1000);

    /// The value in thousandths; none above 1000.
    #[must_use]
    pub const fn new(thousandths: u16) -> Option<Permille> {
        if thousandths <= 1000 {
            Some(Permille(thousandths))
        } else {
            None
        }
    }

    /// The value, clamped into 0 to 1000.
    #[must_use]
    pub fn clamped(thousandths: i64) -> Permille {
        let kept = thousandths.clamp(0, 1000);
        Permille(u16::try_from(kept).unwrap_or(0))
    }

    /// The thousandths.
    #[must_use]
    pub const fn get(self) -> u16 {
        self.0
    }
}

/// A whole-number ratio, such as an error rate: rounded only when asked, and only once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ratio {
    /// What is counted, such as samples in error.
    pub numerator: u64,
    /// What it is counted against, such as samples of reference speech.
    pub denominator: u64,
}

impl Ratio {
    /// The ratio in thousandths, rounded half up; none when the denominator is 0. A rate may
    /// pass 1000 (more errors than reference, as false alarms allow).
    ///
    /// ```
    /// use kantha_core::Ratio;
    /// assert_eq!(Ratio { numerator: 1, denominator: 8 }.permille(), Some(125));
    /// assert_eq!(Ratio { numerator: 1, denominator: 2000 }.permille(), Some(1));
    /// assert_eq!(Ratio { numerator: 1, denominator: 0 }.permille(), None);
    /// ```
    #[must_use]
    pub fn permille(self) -> Option<u64> {
        let denominator = u128::from(self.denominator);
        if denominator == 0 {
            return None;
        }
        let doubled = u128::from(self.numerator).checked_mul(2000)?;
        let rounded = doubled
            .checked_add(denominator)?
            .checked_div(denominator.checked_mul(2)?)?;
        u64::try_from(rounded).ok()
    }
}

/// The samples in `ms` milliseconds at `sample_rate`, rounded down; saturates at the end of
/// the clock.
///
/// ```
/// assert_eq!(kantha_core::samples_from_ms(250, 16_000), 4_000);
/// ```
#[must_use]
pub fn samples_from_ms(ms: u64, sample_rate: u32) -> u64 {
    let samples = u128::from(ms).saturating_mul(u128::from(sample_rate));
    let whole = samples.checked_div(1000).unwrap_or(0);
    u64::try_from(whole).unwrap_or(u64::MAX)
}

/// The milliseconds of `samples` at `sample_rate`, rounded down; 0 at a rate of 0.
#[must_use]
pub fn ms_from_samples(samples: u64, sample_rate: u32) -> u64 {
    let ms = u128::from(samples).saturating_mul(1000);
    let whole = ms.checked_div(u128::from(sample_rate)).unwrap_or(0);
    u64::try_from(whole).unwrap_or(u64::MAX)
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
    fn permille_is_bounded_and_ratios_round_half_up_once() {
        assert_eq!(Permille::new(1001), None);
        assert_eq!(Permille::clamped(-5), Permille::ZERO);
        assert_eq!(Permille::clamped(5000), Permille::FULL);
        let half = Ratio {
            numerator: 1,
            denominator: 2000,
        };
        assert_eq!(half.permille(), Some(1));
        let over = Ratio {
            numerator: 3,
            denominator: 2,
        };
        assert_eq!(over.permille(), Some(1500));
        assert_eq!(ms_from_samples(16_000, 16_000), 1000);
        assert_eq!(ms_from_samples(16_000, 0), 0);
    }
}
