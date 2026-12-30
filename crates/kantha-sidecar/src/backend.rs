//! What a diarization backend is, inside the sidecar. The sidecar's serve loop speaks the
//! protocol, keeps budgets and sheds load; a backend only works out turns and voiceprints. A
//! stronger backend (a segmentation and embedding model, or a service) implements this trait in
//! the sidecar and changes nothing on the hub's side.

use kantha_proto::{WireEnrollment, WireMatch, WireTurn};

/// What a backend is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackendInfo {
    /// Its name, such as `reference`.
    pub name: String,
    /// Its version: voiceprints made by another version never match.
    pub version: u32,
    /// The only sample rate it takes, in hertz; 0 for any.
    pub sample_rate: u32,
    /// It matches enrolled voices while it diarizes.
    pub identifies: bool,
}

impl BackendInfo {
    /// The name voiceprints carry: name and version, as `reference-1`.
    #[must_use]
    pub fn voiceprint_name(&self) -> String {
        format!("{}-{}", self.name, self.version)
    }
}

/// One clip to diarize.
#[derive(Clone, Copy, Debug)]
pub struct DiarizeInput<'a> {
    /// The session: labels stay the same speaker across its clips.
    pub session: u64,
    /// The sound's sample rate in hertz.
    pub sample_rate: u32,
    /// The most speakers to find, when known.
    pub speakers_max: Option<u32>,
    /// Enrolled voices to look for.
    pub enrolled: &'a [WireEnrollment],
    /// Mono 16-bit samples.
    pub pcm: &'a [i16],
}

/// What a backend found in a clip, in samples from its start.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    /// The turns, by start.
    pub turns: Vec<WireTurn>,
    /// The enrolled voices heard.
    pub matches: Vec<WireMatch>,
}

/// A voice measured for enrollment.
#[derive(Clone, PartialEq, Eq)]
pub struct Measured {
    /// The backend that made it, with its version.
    pub backend: String,
    /// Its numbers.
    pub values: Vec<i16>,
}

impl std::fmt::Debug for Measured {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Measured")
            .field("backend", &self.backend)
            .field("values", &self.values.len())
            .finish()
    }
}

/// Why a backend did not do a job.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum BackendFailure {
    /// A sample rate, size or kind of job it does not take.
    Refused,
    /// Too little speech to measure a voice.
    TooLittleSpeech,
    /// It failed.
    Error,
}

/// A diarization backend.
///
/// # Contract
///
/// 1. It never panics: every failure is a [`BackendFailure`].
/// 2. Turns and matches lie within the clip, each with at least one sample; a match names an
///    index of the clip's enrolled voices.
/// 3. Within a session, a label means the same speaker in every clip; sessions are bounded, and
///    an ended or evicted session is forgotten.
/// 4. It keeps no sound, and no voiceprint beyond the session's own speaker statistics.
pub trait Backend {
    /// What it is.
    fn info(&self) -> BackendInfo;

    /// Who speaks when in one clip.
    ///
    /// # Errors
    ///
    /// Why it was not done.
    fn diarize(&mut self, input: &DiarizeInput<'_>) -> Result<Found, BackendFailure>;

    /// Measures one speaker's voice.
    ///
    /// # Errors
    ///
    /// Why it was not done; [`BackendFailure::TooLittleSpeech`] for a clip with too little.
    fn enroll(&mut self, pcm: &[i16], sample_rate: u32) -> Result<Measured, BackendFailure>;

    /// Forgets a session.
    fn end_session(&mut self, session: u64);

    /// Sessions held.
    fn sessions(&self) -> u32;
}
