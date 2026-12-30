//! The sidecar program: the reference backend served on stdin and stdout.
//!
//! `kantha-sidecar [--queue N] [--cluster-threshold P] [--session-threshold P]
//! [--verify-threshold P]`, thresholds as cosine similarities in thousandths. It prints nothing
//! of its own: stdout carries the protocol, and nothing about sound or voices goes to stderr.

use std::io::{self, BufReader, BufWriter};
use std::process::ExitCode;

use kantha_sidecar::{ReferenceBackend, ReferenceSettings, ServeSettings, serve};

/// Runs the sidecar; exit code 2 for arguments it does not understand.
fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let Some((settings, serving)) = parse(&arguments) else {
        return ExitCode::from(2);
    };
    let mut backend = ReferenceBackend::new(settings);
    let mut input = BufReader::new(io::stdin());
    let mut output = BufWriter::new(io::stdout());
    match serve(&mut backend, &mut input, &mut output, serving) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}

/// The settings the arguments give; none for an argument it does not understand.
fn parse(arguments: &[String]) -> Option<(ReferenceSettings, ServeSettings)> {
    let mut settings = ReferenceSettings::default();
    let mut serving = ServeSettings::default();
    let mut rest = arguments.iter();
    while let Some(name) = rest.next() {
        let value = rest.next()?;
        match name.as_str() {
            "--queue" => serving.queue_max = value.parse().ok().filter(|queue| *queue > 0)?,
            "--cluster-threshold" => settings.cluster_threshold = permille(value)?,
            "--session-threshold" => settings.session_threshold = permille(value)?,
            "--verify-threshold" => settings.verify_threshold = permille(value)?,
            _ => return None,
        }
    }
    Some((settings, serving))
}

/// A threshold in thousandths, from -1000 to 1000.
fn permille(text: &str) -> Option<i16> {
    text.parse::<i16>()
        .ok()
        .filter(|value| (-1000..=1000).contains(value))
}
