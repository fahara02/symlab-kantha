//! RTTM references: any text, at a sample rate chosen by the first two bytes, for every file or
//! for one. Segments that read must be whole (start before end), and scoring them against
//! themselves must find no error; a line that does not read is an error naming its line.
#![no_main]

use kantha_core::{DerSettings, parse_rttm, seconds_to_samples, der};
use libfuzzer_sys::fuzz_target;

/// The rates a reference may be read at.
const RATES: [u32; 6] = [0, 1, 8_000, 16_000, 44_100, u32::MAX];

fuzz_target!(|bytes: &[u8]| {
    let Some((&[rate, filter], rest)) = bytes.split_first_chunk::<2>() else {
        return;
    };
    let Ok(text) = std::str::from_utf8(rest) else {
        return;
    };
    let sample_rate = RATES[usize::from(rate) % RATES.len()];
    let file = (filter & 1 == 1).then_some("meeting");
    for word in text.split_ascii_whitespace().take(64) {
        let _samples = seconds_to_samples(word, sample_rate);
    }
    match parse_rttm(text, file, sample_rate) {
        Ok(segments) => {
            assert!(segments.iter().all(|segment| segment.start < segment.end), "whole");
            if segments.len() <= 256 {
                if let Ok(scored) = der(&segments, &segments, DerSettings::default()) {
                    assert_eq!(scored.errors(), 0, "against itself");
                }
                let collar = DerSettings::default().with_collar_samples(4_000).with_skip_overlap(true);
                let _scored = der(&segments, &segments, collar);
            }
        }
        Err(error) => assert!(error.line >= 1 && error.line <= text.lines().count().max(1)),
    }
});
