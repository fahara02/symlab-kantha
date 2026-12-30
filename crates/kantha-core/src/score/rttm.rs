//! Reading RTTM, the usual file of reference speaker turns:
//!
//! ```text
//! SPEAKER meeting 1 0.50 1.25 <NA> <NA> alice <NA> <NA>
//! ```
//!
//! Only `SPEAKER` lines are read: field 4 is the start and field 5 the duration in seconds, field
//! 8 the speaker. Seconds are read as decimal text straight into samples, with no floating point,
//! rounded half up to the nearest sample. Blank lines, lines starting with `;;` and lines of
//! other types are skipped.

use crate::base::label::Label;
use crate::score::der::Segment;

/// The most digits after the point that a time may have: nanoseconds.
const FRACTION_DIGITS_MAX: u32 = 9;
/// The most digits before the point: more than 300 years of seconds.
const WHOLE_DIGITS_MAX: usize = 10;

/// Why an RTTM text could not be read: the line, counted from 1, and what is wrong there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RttmError {
    /// The line, counted from 1.
    pub line: usize,
    /// What is wrong.
    pub problem: RttmProblem,
}

/// What is wrong with an RTTM line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum RttmProblem {
    /// Fewer than eight fields.
    TooFewFields,
    /// A start or duration that is not decimal seconds.
    BadTime,
    /// A duration of zero.
    Empty,
    /// A speaker name that is not a label.
    BadSpeaker,
}

/// The speaker segments of an RTTM text at `sample_rate`; with `file`, only the lines of that
/// file (field 2).
///
/// ```
/// use kantha_core::parse_rttm;
/// let text = "SPEAKER talk 1 0.5 1.25 <NA> <NA> alice <NA> <NA>\n";
/// let segments = parse_rttm(text, None, 16_000).unwrap();
/// assert_eq!((segments[0].start, segments[0].end), (8_000, 28_000));
/// ```
///
/// # Errors
///
/// The first line that cannot be read, and why.
pub fn parse_rttm(
    text: &str,
    file: Option<&str>,
    sample_rate: u32,
) -> Result<Vec<Segment>, RttmError> {
    let mut segments = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        let wanted = fields.first() == Some(&"SPEAKER")
            && file.is_none_or(|file| fields.get(1) == Some(&file));
        if !wanted {
            continue;
        }
        let at_line = |problem| RttmError {
            line: index.saturating_add(1),
            problem,
        };
        segments.push(segment(&fields, sample_rate).map_err(at_line)?);
    }
    Ok(segments)
}

/// The segment of one `SPEAKER` line's fields.
fn segment(fields: &[&str], sample_rate: u32) -> Result<Segment, RttmProblem> {
    let (Some(start), Some(duration), Some(speaker)) =
        (fields.get(3), fields.get(4), fields.get(7))
    else {
        return Err(RttmProblem::TooFewFields);
    };
    let start = seconds_to_samples(start, sample_rate).ok_or(RttmProblem::BadTime)?;
    let length = seconds_to_samples(duration, sample_rate).ok_or(RttmProblem::BadTime)?;
    if length == 0 {
        return Err(RttmProblem::Empty);
    }
    let end = start.checked_add(length).ok_or(RttmProblem::BadTime)?;
    let speaker = Label::new(speaker).ok_or(RttmProblem::BadSpeaker)?;
    Ok(Segment {
        start,
        end,
        speaker,
    })
}

/// Decimal seconds (`12`, `0.5`, `3.125`) as samples at `sample_rate`, rounded half up; none for
/// anything else (a sign, an exponent, too many digits).
///
/// ```
/// use kantha_core::seconds_to_samples;
/// assert_eq!(seconds_to_samples("1.25", 16_000), Some(20_000));
/// assert_eq!(seconds_to_samples("0.00003125", 16_000), Some(1)); // half a sample rounds up
/// assert_eq!(seconds_to_samples("-1", 16_000), None);
/// ```
#[must_use]
pub fn seconds_to_samples(text: &str, sample_rate: u32) -> Option<u64> {
    let (whole, fraction, fraction_digits) = decimal_parts(text)?;
    let rate = u128::from(sample_rate);
    let whole_samples = whole.parse::<u128>().ok()?.checked_mul(rate)?;
    let fraction_value = if fraction.is_empty() {
        0
    } else {
        fraction.parse::<u128>().ok()?
    };
    let scale = 10_u128.checked_pow(fraction_digits)?;
    let fraction_samples = fraction_value
        .checked_mul(rate)?
        .checked_mul(2)?
        .checked_add(scale)?
        .checked_div(scale.checked_mul(2)?)?;
    u64::try_from(whole_samples.checked_add(fraction_samples)?).ok()
}

/// The digits before and after the point, and how many there are after it; none unless the
/// text is digits with at most one point, within the limits.
fn decimal_parts(text: &str) -> Option<(&str, &str, u32)> {
    let (whole, fraction) = text.split_once('.').unwrap_or((text, ""));
    let digits_only = |part: &str| part.bytes().all(|byte| byte.is_ascii_digit());
    if whole.is_empty() || whole.len() > WHOLE_DIGITS_MAX || !digits_only(whole) {
        return None;
    }
    let fraction_digits = u32::try_from(fraction.len()).ok()?;
    if fraction_digits > FRACTION_DIGITS_MAX || !digits_only(fraction) {
        return None;
    }
    Some((whole, fraction, fraction_digits))
}

#[cfg(test)]
#[allow(
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    unused_results
)]
mod tests {
    use super::*;

    // covers: REQ-KANTHA-015
    #[test]
    fn rttm_lines_become_segments_and_bad_lines_are_named() {
        let text = ";; a comment\n\
                    SPKR-INFO talk 1 <NA> <NA> <NA> unknown alice <NA> <NA>\n\
                    SPEAKER talk 1 0.000 2.5 <NA> <NA> alice <NA> <NA>\n\
                    SPEAKER other 1 9 1 <NA> <NA> carol <NA> <NA>\n\
                    \n\
                    SPEAKER talk 1 2.5 0.25 <NA> <NA> bob <NA> <NA>\n";
        let all = parse_rttm(text, None, 16_000).unwrap();
        assert_eq!(all.len(), 3);
        let talk = parse_rttm(text, Some("talk"), 16_000).unwrap();
        assert_eq!(talk.len(), 2);
        assert_eq!((talk[1].start, talk[1].end), (40_000, 44_000));
        assert_eq!(talk[1].speaker.as_str(), "bob");
        let bad = "SPEAKER talk 1 1e3 1 <NA> <NA> alice\n";
        let error = parse_rttm(bad, None, 16_000).unwrap_err();
        assert_eq!((error.line, error.problem), (1, RttmProblem::BadTime));
        let short = "\nSPEAKER talk 1 1\n";
        assert_eq!(parse_rttm(short, None, 16_000).unwrap_err().line, 2);
        let empty = "SPEAKER talk 1 1 0 <NA> <NA> alice\n";
        assert_eq!(
            parse_rttm(empty, None, 16_000).unwrap_err().problem,
            RttmProblem::Empty
        );
    }

    #[test]
    fn seconds_are_read_exactly() {
        assert_eq!(seconds_to_samples("0.1", 44_100), Some(4_410));
        assert_eq!(seconds_to_samples("3", 8_000), Some(24_000));
        assert_eq!(seconds_to_samples(".5", 8_000), None);
        assert_eq!(seconds_to_samples("1.0000000001", 8_000), None);
        assert_eq!(seconds_to_samples("1.", 8_000), Some(8_000));
    }
}
