//! The sidecar program: a backend served on stdin and stdout.
//!
//! ```text
//! kantha-sidecar [--queue N] [--cluster-threshold P] [--session-threshold P]
//!                [--verify-threshold P]
//! kantha-sidecar --backend external --program PATH [--argument A]… [--queue N]
//!                [--verify-threshold P]
//! ```
//!
//! The reference backend is the default. Thresholds are cosine similarities in thousandths. It
//! prints nothing of its own: stdout carries the protocol, and nothing about sound or voices
//! goes to stderr.

use std::ffi::OsString;
use std::io::{self, BufReader, BufWriter};
use std::path::PathBuf;
use std::process::ExitCode;

use kantha_sidecar::{
    Backend, ExternalBackend, ExternalSettings, ReferenceBackend, ReferenceSettings, ServeSettings,
    serve,
};

/// What the arguments ask for.
struct Arguments {
    /// `--backend`: `reference` or `external`.
    backend: String,
    /// The reference backend's settings.
    reference: ReferenceSettings,
    /// The external program and its arguments, when one is named.
    program: Option<PathBuf>,
    /// The external program's arguments.
    program_arguments: Vec<OsString>,
    /// `--verify-threshold`, for either backend.
    verify_threshold: Option<i16>,
    /// How to serve.
    serving: ServeSettings,
}

/// Runs the sidecar; exit code 2 for arguments it does not understand, 1 for a backend that
/// does not start or a stream that breaks.
fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let Some(chosen) = parse(&arguments) else {
        return ExitCode::from(2);
    };
    let Some(mut backend) = backend(&chosen) else {
        return ExitCode::FAILURE;
    };
    let mut input = BufReader::new(io::stdin());
    let mut output = BufWriter::new(io::stdout());
    match serve(&mut *backend, &mut input, &mut output, chosen.serving) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}

/// The backend the arguments ask for; none when an external program does not start.
fn backend(chosen: &Arguments) -> Option<Box<dyn Backend>> {
    if chosen.backend == "external" {
        let mut settings = ExternalSettings::new(chosen.program.clone()?);
        settings.arguments.clone_from(&chosen.program_arguments);
        if let Some(threshold) = chosen.verify_threshold {
            settings.verify_threshold = threshold;
        }
        let started = ExternalBackend::start(settings).ok()?;
        return Some(Box::new(started));
    }
    let mut reference = chosen.reference;
    if let Some(threshold) = chosen.verify_threshold {
        reference.verify_threshold = threshold;
    }
    Some(Box::new(ReferenceBackend::new(reference)))
}

/// The arguments; none for one it does not understand.
fn parse(arguments: &[String]) -> Option<Arguments> {
    let mut chosen = Arguments {
        backend: "reference".to_owned(),
        reference: ReferenceSettings::default(),
        program: None,
        program_arguments: Vec::new(),
        verify_threshold: None,
        serving: ServeSettings::default(),
    };
    let mut rest = arguments.iter();
    while let Some(name) = rest.next() {
        take(&mut chosen, name, rest.next()?)?;
    }
    let known = chosen.backend == "reference" || chosen.backend == "external";
    let consistent = (chosen.backend == "external") == chosen.program.is_some();
    (known && consistent).then_some(chosen)
}

/// Takes one argument and its value in; none for one it does not understand.
fn take(chosen: &mut Arguments, name: &str, value: &str) -> Option<()> {
    match name {
        "--backend" => value.clone_into(&mut chosen.backend),
        "--program" => chosen.program = Some(PathBuf::from(value)),
        "--argument" => chosen.program_arguments.push(OsString::from(value)),
        "--queue" => chosen.serving.queue_max = value.parse().ok().filter(|queue| *queue > 0)?,
        "--cluster-threshold" => chosen.reference.cluster_threshold = permille(value)?,
        "--session-threshold" => chosen.reference.session_threshold = permille(value)?,
        "--verify-threshold" => chosen.verify_threshold = Some(permille(value)?),
        _ => return None,
    }
    Some(())
}

/// A threshold in thousandths, from -1000 to 1000.
fn permille(text: &str) -> Option<i16> {
    text.parse::<i16>()
        .ok()
        .filter(|value| (-1000..=1000).contains(value))
}
