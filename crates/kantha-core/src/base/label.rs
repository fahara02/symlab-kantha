//! A short name a host or a diarizer gives: a role from a button ("interviewer"), an enrolled
//! speaker's id, a provider's speaker label ("A", "spk_0"). Checked once, so every label that
//! exists is a short token, never free text.

use std::fmt;

/// The longest label, in bytes.
pub const LABEL_BYTES_MAX: usize = 64;

/// A checked label: 1 to [`LABEL_BYTES_MAX`] ASCII letters, digits, `-`, `_`, `.` or `:`.
/// Labels are a host's or a provider's own ids; Kantha never gives them a meaning.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Label(String);

impl Label {
    /// The label, when `text` fits the rule above.
    ///
    /// ```
    /// use kantha_core::Label;
    /// assert!(Label::new("speaker_0").is_some());
    /// assert!(Label::new("two words").is_none());
    /// assert!(Label::new("").is_none());
    /// ```
    #[must_use]
    pub fn new(text: &str) -> Option<Label> {
        let fits = !text.is_empty()
            && text.len() <= LABEL_BYTES_MAX
            && text
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-_.:".contains(&byte));
        fits.then(|| Label(text.to_owned()))
    }

    /// The label for a number, such as a diarizer's cluster: `prefix` then the number. Prefixes
    /// are this crate's own and always fit.
    #[must_use]
    pub fn numbered(prefix: &str, number: u32) -> Label {
        Label::new(&format!("{prefix}{number}")).unwrap_or_else(|| Label("?".to_owned()))
    }

    /// The text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Label {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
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
    fn labels_are_short_tokens() {
        assert!(Label::new(&"a".repeat(LABEL_BYTES_MAX)).is_some());
        assert!(Label::new(&"a".repeat(LABEL_BYTES_MAX + 1)).is_none());
        assert!(Label::new("é").is_none());
        assert_eq!(Label::numbered("s", 7).as_str(), "s7");
    }
}
