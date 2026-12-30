//! The protocol's bytes: every message round-trips, version 1 is pinned by golden bytes, and
//! bytes that are not a message are typed errors.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::too_many_lines,
    clippy::cognitive_complexity,
    clippy::wildcard_enum_match_arm,
    missing_docs,
    unused_results
)]

use std::io::Cursor;

use kantha_proto::{
    ABLE_DIARIZE, ABLE_ENROLL, BODY_BYTES_MAX, DiarizeJob, EnrollJob, FailureReason, HEADER_BYTES,
    Message, ProtocolError, Ready, WireEnrollment, WireError, WireMatch, WireTurn, decode, encode,
    read_header, read_message, write_message,
};

fn every_message() -> Vec<Message> {
    vec![
        Message::Ready(Ready {
            backend: "reference".to_owned(),
            version: 1,
            abilities: ABLE_DIARIZE | ABLE_ENROLL,
            sample_rate: 16_000,
            queue_max: 4,
        }),
        Message::Health { id: 3 },
        Message::Healthy { id: 3, sessions: 2 },
        Message::Diarize(DiarizeJob {
            id: 9,
            session: 77,
            budget_ms: 5_000,
            sample_rate: 16_000,
            speakers_max: 2,
            enrolled: vec![WireEnrollment {
                enrolled: "person-1".to_owned(),
                backend: "reference-1".to_owned(),
                values: vec![1, -2, 3],
            }],
            pcm: vec![0, 1, -1, i16::MAX, i16::MIN],
        }),
        Message::Diarized {
            id: 9,
            turns: vec![WireTurn {
                start: 0,
                end: 16_000,
                label: 1,
                confidence: 800,
            }],
            matches: vec![WireMatch {
                start: 0,
                end: 16_000,
                enrolled: 0,
                score: 910,
            }],
        },
        Message::Enroll(EnrollJob {
            id: 10,
            budget_ms: 1_000,
            sample_rate: 16_000,
            pcm: vec![5; 10],
        }),
        Message::Enrolled {
            id: 10,
            backend: "reference-1".to_owned(),
            values: vec![7; 24],
        },
        Message::EndSession { session: 77 },
        Message::Failed {
            id: 11,
            reason: FailureReason::TooLittleSpeech,
        },
        Message::Stop,
    ]
}

// covers: REQ-KANTHA-020
#[test]
fn every_message_round_trips_through_bytes_and_streams() {
    let mut stream = Vec::new();
    for message in every_message() {
        assert_eq!(decode(&encode(&message).unwrap()).unwrap(), message);
        write_message(&mut stream, &message).unwrap();
    }
    let mut reader = Cursor::new(stream);
    for message in every_message() {
        assert_eq!(read_message(&mut reader).unwrap(), message);
    }
    assert!(matches!(read_message(&mut reader), Err(WireError::Closed)));
}

// covers: REQ-KANTHA-020
#[test]
fn version_one_is_pinned_by_golden_bytes() {
    let health = [
        75, 78, 1, 2, 8, 0, 0, 0, 164, 239, 42, 29, 41, 49, 205, 137, 1, 0, 0, 0, 0, 0, 0, 0,
    ];
    assert_eq!(encode(&Message::Health { id: 1 }).unwrap(), health);
    let busy = [
        75, 78, 1, 9, 9, 0, 0, 0, 211, 69, 191, 102, 33, 129, 197, 43, 7, 0, 0, 0, 0, 0, 0, 0, 3,
    ];
    let failed = Message::Failed {
        id: 7,
        reason: FailureReason::Busy,
    };
    assert_eq!(encode(&failed).unwrap(), busy);
}

// covers: REQ-KANTHA-021
#[test]
fn bytes_that_are_not_a_message_are_typed_errors() {
    let good = encode(&Message::Health { id: 1 }).unwrap();
    let changed = |index: usize, value: u8| {
        let mut bytes = good.clone();
        bytes[index] = value;
        decode(&bytes)
    };
    assert_eq!(changed(0, b'X'), Err(ProtocolError::BadMagic));
    assert_eq!(changed(2, 2), Err(ProtocolError::BadVersion(2)));
    assert_eq!(changed(3, 99), Err(ProtocolError::UnknownKind(99)));
    assert_eq!(changed(HEADER_BYTES, 2), Err(ProtocolError::BadChecksum));
    assert_eq!(decode(&good[..10]), Err(ProtocolError::Truncated));
    assert_eq!(decode(&good[..20]), Err(ProtocolError::Truncated));
    let mut trailing = encode(&Message::Stop).unwrap();
    trailing.push(0);
    assert_eq!(decode(&trailing), Err(ProtocolError::TrailingBytes));
    let failed = Message::Failed {
        id: 1,
        reason: FailureReason::Busy,
    };
    let mut bad_reason = encode(&failed).unwrap();
    let last = bad_reason.len() - 1;
    bad_reason[last] = 200;
    let body = bad_reason[HEADER_BYTES..].to_vec();
    let checksum = kantha_core::fnv1a(&body).to_le_bytes();
    bad_reason[8..16].copy_from_slice(&checksum);
    assert_eq!(decode(&bad_reason), Err(ProtocolError::BadValue));
}

// covers: REQ-KANTHA-021
#[test]
fn a_header_over_the_limit_is_refused_before_its_body_is_read() {
    let mut head = [0_u8; HEADER_BYTES];
    head[..4].copy_from_slice(&[b'K', b'N', 1, 4]);
    head[4..8].copy_from_slice(&(BODY_BYTES_MAX + 1).to_le_bytes());
    assert_eq!(read_header(&head), Err(ProtocolError::TooLong));
    // A stream that announces such a body and then sends nothing is refused at once.
    let mut stream = Cursor::new(head.to_vec());
    assert!(matches!(
        read_message(&mut stream),
        Err(WireError::Protocol(ProtocolError::TooLong))
    ));
}

// covers: REQ-KANTHA-021
#[test]
fn a_count_larger_than_its_body_reserves_nothing_and_is_refused() {
    let job = Message::Diarize(DiarizeJob {
        id: 1,
        session: 1,
        budget_ms: 1,
        sample_rate: 16_000,
        speakers_max: 0,
        enrolled: Vec::new(),
        pcm: vec![1, 2],
    });
    let mut bytes = encode(&job).unwrap();
    // The sample count is the 4 bytes before the last 4 sample bytes.
    let at = bytes.len() - 8;
    bytes[at..at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
    let body = bytes[HEADER_BYTES..].to_vec();
    let checksum = kantha_core::fnv1a(&body).to_le_bytes();
    bytes[8..16].copy_from_slice(&checksum);
    assert_eq!(decode(&bytes), Err(ProtocolError::TooLong));
    let long_text = Message::Ready(Ready {
        backend: "x".repeat(300),
        version: 1,
        abilities: 0,
        sample_rate: 0,
        queue_max: 0,
    });
    assert_eq!(encode(&long_text), Err(ProtocolError::TooLong));
}

// covers: REQ-KANTHA-022
#[test]
fn debug_shows_lengths_never_samples_or_voiceprints() {
    for message in every_message() {
        let shown = format!("{message:?}");
        assert!(!shown.contains("32767"), "{shown}");
        assert!(!shown.contains("person-1"), "{shown}");
    }
}
