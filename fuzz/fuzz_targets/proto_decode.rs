//! The sidecar protocol: bytes a sidecar (or a hub) sends on its pipe. A message that reads must
//! write back to the same bytes; a stream of messages must read one by one to an error, never a
//! panic. The same bytes are tried again with their header's length and checksum made right, so
//! the fuzzer reaches every body's fields and not only the checksum.
#![no_main]

use kantha_core::fnv1a;
use kantha_proto::{HEADER_BYTES, decode, encode, read_message};
use libfuzzer_sys::fuzz_target;

/// Reads `bytes` as one message and as a stream.
fn read(bytes: &[u8]) {
    if let Ok(message) = decode(bytes) {
        assert_eq!(encode(&message).ok().as_deref(), Some(bytes), "canonical");
        let _shown = format!("{message:?}");
    }
    let mut stream = bytes;
    for _ in 0..64 {
        if read_message(&mut stream).is_err() {
            break;
        }
    }
}

fuzz_target!(|bytes: &[u8]| {
    read(bytes);
    if bytes.len() >= HEADER_BYTES {
        let mut fixed = bytes.to_vec();
        let body_bytes = u32::try_from(fixed.len() - HEADER_BYTES).unwrap_or(u32::MAX);
        let checksum = fnv1a(&fixed[HEADER_BYTES..]);
        fixed[4..8].copy_from_slice(&body_bytes.to_le_bytes());
        fixed[8..16].copy_from_slice(&checksum.to_le_bytes());
        read(&fixed);
    }
});
