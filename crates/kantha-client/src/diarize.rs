//! What a diarizer is: one purpose, to say who speaks when in a clip, or why it could not. Every
//! implementation keeps the contract written on [`Diarizer`]; `contract::check` proves it.

use std::fmt;
use std::time::Duration;

use kantha_core::{Diarization, Enrollment, Voiceprint};

/// One clip to diarize. Its `Debug` shows lengths only, so no sound reaches a log.
#[derive(Clone, Copy)]
#[non_exhaustive]
pub struct DiarizeRequest<'a> {
    /// Mono 16-bit samples.
    pub sound: &'a [i16],
    /// Their sample rate in hertz.
    pub sample_rate: u32,
    /// Where the first sample stands on the dictation's clock: turns come back on that clock.
    pub start: u64,
    /// The session, one per dictation: labels stay the same speaker across its clips.
    pub session: u64,
    /// The most speakers to find, when the host knows.
    pub speakers_max: Option<u32>,
    /// Enrolled voices to look for.
    pub enrolled: &'a [Enrollment],
    /// Time the diarizer has, from the moment it is called.
    pub budget: Duration,
}

impl<'a> DiarizeRequest<'a> {
    /// A request for this sound in a session, starting at sample 0 of the dictation's clock,
    /// with no enrolled voices and no limit on speakers.
    #[must_use]
    pub const fn new(
        sound: &'a [i16],
        sample_rate: u32,
        session: u64,
        budget: Duration,
    ) -> DiarizeRequest<'a> {
        DiarizeRequest {
            sound,
            sample_rate,
            start: 0,
            session,
            speakers_max: None,
            enrolled: &[],
            budget,
        }
    }
}

impl fmt::Debug for DiarizeRequest<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DiarizeRequest")
            .field("samples", &self.sound.len())
            .field("sample_rate", &self.sample_rate)
            .field("start", &self.start)
            .field("session", &self.session)
            .field("speakers_max", &self.speakers_max)
            .field("enrolled", &self.enrolled.len())
            .field("budget", &self.budget)
            .finish()
    }
}

/// One voice to enroll: a clip of one speaker. Its `Debug` shows lengths only.
#[derive(Clone, Copy)]
#[non_exhaustive]
pub struct EnrollRequest<'a> {
    /// Mono 16-bit samples of one speaker.
    pub sound: &'a [i16],
    /// Their sample rate in hertz.
    pub sample_rate: u32,
    /// Time the diarizer has.
    pub budget: Duration,
}

impl<'a> EnrollRequest<'a> {
    /// A request to enroll this sound.
    #[must_use]
    pub const fn new(sound: &'a [i16], sample_rate: u32, budget: Duration) -> EnrollRequest<'a> {
        EnrollRequest {
            sound,
            sample_rate,
            budget,
        }
    }
}

impl fmt::Debug for EnrollRequest<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("EnrollRequest")
            .field("samples", &self.sound.len())
            .field("sample_rate", &self.sample_rate)
            .field("budget", &self.budget)
            .finish()
    }
}

/// Why a clip was not diarized. The names say where it went wrong, never what was in the sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum DiarizeFailure {
    /// The clip had no sample: refused before any process saw it.
    EmptyClip,
    /// The diarizer refused the request: a sample rate or size it does not take.
    Refused,
    /// Too little speech in the clip to measure a voice.
    TooLittleSpeech,
    /// The diarizer is not there: not started, waiting to be started again, or gone. Answered at
    /// once; the caller goes on without speaker turns.
    Unavailable,
    /// The diarizer's queue is full. Answered at once.
    Busy,
    /// The budget ran out before an answer.
    TimedOut,
    /// The diarizer's process crashed while it worked.
    Crashed,
    /// The diarizer answered what is not an answer.
    Broken,
    /// Anything else that went wrong.
    Error,
}

impl DiarizeFailure {
    /// A short name, for counting and logs.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            DiarizeFailure::EmptyClip => "empty clip",
            DiarizeFailure::Refused => "refused",
            DiarizeFailure::TooLittleSpeech => "too little speech",
            DiarizeFailure::Unavailable => "unavailable",
            DiarizeFailure::Busy => "busy",
            DiarizeFailure::TimedOut => "timed out",
            DiarizeFailure::Crashed => "crashed",
            DiarizeFailure::Broken => "broken answer",
            DiarizeFailure::Error => "error",
        }
    }
}

impl fmt::Display for DiarizeFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}

impl std::error::Error for DiarizeFailure {}

/// A diarizer: says who speaks when, and measures voices for enrollment.
///
/// # Contract
///
/// 1. An empty clip is refused with [`DiarizeFailure::EmptyClip`] before any process sees it.
/// 2. A call returns within its budget, plus a small slack ([`crate::DEADLINE_SLACK`]). A
///    diarizer that is down or full says [`DiarizeFailure::Unavailable`] or
///    [`DiarizeFailure::Busy`] at once instead of waiting.
/// 3. It never panics: every failure is a [`DiarizeFailure`].
/// 4. After any failure the next call is served normally, or fails with its own reason.
/// 5. Turns and matches lie within the clip, on the dictation's clock (from `start`), each
///    with at least one sample.
/// 6. Calls may come from many threads at once (`Send + Sync`); each is answered on its own.
/// 7. No sound and no voiceprint goes into a log or an error text.
///
/// A host that has no diarizer yet uses [`NoDiarizer`], and gets the recognisers' own
/// diarization only.
pub trait Diarizer: Send + Sync {
    /// Says who speaks when in one clip.
    ///
    /// # Errors
    ///
    /// Why it was not done; see [`DiarizeFailure`].
    fn diarize(&self, request: &DiarizeRequest<'_>) -> Result<Diarization, DiarizeFailure>;

    /// Measures one speaker's voice for enrollment. The host keeps the voiceprint and hands it
    /// back in later requests; the diarizer keeps nothing.
    ///
    /// # Errors
    ///
    /// Why it was not done; [`DiarizeFailure::TooLittleSpeech`] for a clip with too little.
    fn enroll(&self, request: &EnrollRequest<'_>) -> Result<Voiceprint, DiarizeFailure>;

    /// Forgets a session (its dictation ended). Never waits and never fails: a diarizer that
    /// cannot take it now forgets the session later by itself.
    fn end_session(&self, session: u64);
}

/// The diarizer of a host that has none: every clip is [`DiarizeFailure::Unavailable`] at once
/// (after the empty-clip check), so turns come from the recognisers' diarization alone.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoDiarizer;

impl Diarizer for NoDiarizer {
    fn diarize(&self, request: &DiarizeRequest<'_>) -> Result<Diarization, DiarizeFailure> {
        refuse_empty(request.sound)?;
        Err(DiarizeFailure::Unavailable)
    }

    fn enroll(&self, request: &EnrollRequest<'_>) -> Result<Voiceprint, DiarizeFailure> {
        refuse_empty(request.sound)?;
        Err(DiarizeFailure::Unavailable)
    }

    fn end_session(&self, _session: u64) {}
}

/// Refuses an empty clip: the first line of every call.
///
/// # Errors
///
/// [`DiarizeFailure::EmptyClip`] when `sound` holds no sample.
pub const fn refuse_empty(sound: &[i16]) -> Result<(), DiarizeFailure> {
    if sound.is_empty() {
        return Err(DiarizeFailure::EmptyClip);
    }
    Ok(())
}
