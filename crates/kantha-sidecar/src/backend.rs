//! What a diarization backend is, inside the sidecar. The sidecar's serve loop speaks the
//! protocol, keeps budgets and sheds load; a backend only works out turns and voiceprints. A
//! stronger backend (a segmentation and embedding model, or a service) implements this trait in
//! the sidecar and changes nothing on the hub's side.

use kantha_proto::{WireEnrollment, WireMatch, WireTurn};

/// What a backend is, said in the sidecar's `Ready`. `non_exhaustive`: make it with
/// [`BackendInfo::new`] and set what the backend can do.
///
/// ```
/// use kantha_sidecar::BackendInfo;
///
/// let mut info = BackendInfo::new("segmenter", 2);
/// info.sample_rate = 16_000;
/// info.enrolls = true;
/// assert_eq!(info.voiceprint_name(), "segmenter-2");
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct BackendInfo {
    /// Its name, such as `reference`.
    pub name: String,
    /// Its version: voiceprints made by another version never match.
    pub version: u32,
    /// The only sample rate it takes, in hertz; 0 when it takes several (a job at a rate it
    /// does not take is refused).
    pub sample_rate: u32,
    /// It matches enrolled voices while it diarizes.
    pub identifies: bool,
    /// It measures voices for enrollment.
    pub enrolls: bool,
}

impl BackendInfo {
    /// A backend of this name and version that takes several sample rates, diarizes, and
    /// neither enrolls nor identifies until told so.
    #[must_use]
    pub fn new(name: &str, version: u32) -> BackendInfo {
        BackendInfo {
            name: name.to_owned(),
            version,
            sample_rate: 0,
            identifies: false,
            enrolls: false,
        }
    }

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

/// A diarization backend: what the sidecar's serve loop calls, one job at a time. A model backend
/// implements it (in the sidecar, or through [`crate::ExternalBackend`] in a program of its own)
/// and nothing on the hub's side changes.
///
/// # Contract
///
/// 1. It never panics: every failure is a [`BackendFailure`].
/// 2. Turns and matches lie within the clip, each with at least one sample; a match names an
///    index of the clip's enrolled voices.
/// 3. Within a session, a label means the same speaker in every clip; sessions are bounded, and
///    an ended or evicted session is forgotten.
/// 4. It keeps no sound, and no voiceprint beyond the session's own speaker statistics.
/// 5. Turns of different speakers may overlap (overlapped speech); turns of one label do not.
///    The hub keeps overlapped turns when the host asks for them (`MergeSettings::keep_overlap`
///    in `kantha-core`).
/// 6. A backend that does not enroll says so in [`BackendInfo::enrolls`] and refuses enroll
///    jobs.
///
/// ```
/// use kantha_proto::WireTurn;
/// use kantha_sidecar::{Backend, BackendFailure, BackendInfo, DiarizeInput, Found, Measured};
///
/// /// One speaker over the whole clip: the smallest backend there is.
/// struct Whole;
///
/// impl Backend for Whole {
///     fn info(&self) -> BackendInfo {
///         BackendInfo::new("whole", 1)
///     }
///
///     fn diarize(&mut self, input: &DiarizeInput<'_>) -> Result<Found, BackendFailure> {
///         let end = u64::try_from(input.pcm.len()).map_err(|_| BackendFailure::Refused)?;
///         let turns = vec![WireTurn { start: 0, end, label: 1, confidence: 500 }];
///         Ok(Found { turns, matches: Vec::new() })
///     }
///
///     fn enroll(&mut self, _pcm: &[i16], _rate: u32) -> Result<Measured, BackendFailure> {
///         Err(BackendFailure::Refused)
///     }
///
///     fn end_session(&mut self, _session: u64) {}
///
///     fn sessions(&self) -> u32 {
///         0
///     }
/// }
///
/// let found = Whole.diarize(&DiarizeInput {
///     session: 1,
///     sample_rate: 16_000,
///     speakers_max: None,
///     enrolled: &[],
///     pcm: &[1, 2, 3],
/// });
/// assert_eq!(found.unwrap().turns[0].end, 3);
/// ```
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
