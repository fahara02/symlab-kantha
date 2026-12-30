//! How alike two voiceprints (or any two embeddings) are: the cosine of the angle between them,
//! in thousandths, worked out in whole numbers so that every machine gives the same answer.
//! And FNV-1a, the checksum of the sidecar protocol.

/// The cosine similarity of two vectors in thousandths, from -1000 (opposite) to 1000 (the same
/// direction), rounded toward zero. None when the lengths differ, a vector is empty, or one is
/// all zeros (it has no direction).
///
/// ```
/// use kantha_core::similarity_permille;
/// assert_eq!(similarity_permille(&[3, 4], &[6, 8]), Some(1000));
/// assert_eq!(similarity_permille(&[1, 0], &[0, 1]), Some(0));
/// assert_eq!(similarity_permille(&[1, 0], &[-1, 0]), Some(-1000));
/// assert_eq!(similarity_permille(&[0, 0], &[1, 0]), None);
/// ```
#[must_use]
pub fn similarity_permille(left: &[i16], right: &[i16]) -> Option<i16> {
    if left.len() != right.len() || left.is_empty() {
        return None;
    }
    let mut dot: i128 = 0;
    let mut left_energy: u128 = 0;
    let mut right_energy: u128 = 0;
    for (a, b) in left.iter().zip(right) {
        let (a, b) = (i128::from(*a), i128::from(*b));
        dot = dot.saturating_add(a.saturating_mul(b));
        left_energy = left_energy.saturating_add(a.unsigned_abs().saturating_mul(a.unsigned_abs()));
        right_energy =
            right_energy.saturating_add(b.unsigned_abs().saturating_mul(b.unsigned_abs()));
    }
    let norm = i128::try_from(left_energy.checked_mul(right_energy)?.isqrt()).ok()?;
    if norm == 0 {
        return None;
    }
    let scaled = dot.checked_mul(1000)?.checked_div(norm)?;
    i16::try_from(scaled.clamp(-1000, 1000)).ok()
}

/// FNV-1a over `bytes`, 64 bits: the protocol's checksum of a message body.
#[must_use]
pub fn fnv1a(bytes: &[u8]) -> u64 {
    /// The FNV-1a offset basis for 64 bits.
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    /// The FNV-1a prime for 64 bits.
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    bytes.iter().fold(OFFSET, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(PRIME)
    })
}

#[cfg(test)]
#[allow(
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    unused_results
)]
mod tests {
    use super::*;

    // covers: REQ-KANTHA-016
    #[test]
    fn similarity_is_whole_numbers_and_has_none_for_no_direction() {
        assert_eq!(similarity_permille(&[1, 2], &[1]), None);
        assert_eq!(similarity_permille(&[], &[]), None);
        let big = [i16::MAX; 64];
        let small = [i16::MIN; 64];
        assert_eq!(similarity_permille(&big, &big), Some(1000));
        assert_eq!(similarity_permille(&big, &small), Some(-1000));
        assert_eq!(similarity_permille(&[1000, 1], &[1000, -1]), Some(999));
    }

    #[test]
    fn fnv1a_matches_the_published_vectors() {
        assert_eq!(fnv1a(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a(b"a"), 0xaf63_dc4c_8601_ec8c);
    }
}
