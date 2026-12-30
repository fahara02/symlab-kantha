//! The contract suite: any [`Diarizer`] can run it in its tests to show it keeps the contract
//! written on the trait. Cargo feature `contract`.

use std::time::{Duration, Instant};

use crate::diarize::{DiarizeFailure, DiarizeRequest, Diarizer, EnrollRequest};
use crate::sidecar::DEADLINE_SLACK;

/// The budget of the call that checks the deadline: too short for any real work.
const TINY_BUDGET: Duration = Duration::from_millis(1);

/// What the suite is run on. `non_exhaustive`: make it with [`ContractInput::new`].
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct ContractInput {
    /// A clip with speech in it.
    pub sound: Vec<i16>,
    /// Its sample rate.
    pub sample_rate: u32,
    /// Where it starts on the dictation's clock.
    pub start: u64,
    /// The budget of the normal call.
    pub budget: Duration,
}

impl ContractInput {
    /// A clip with speech in it at `sample_rate`, starting at sample 0 of the dictation's clock,
    /// with `budget` for the normal call.
    #[must_use]
    pub const fn new(sound: Vec<i16>, sample_rate: u32, budget: Duration) -> ContractInput {
        ContractInput {
            sound,
            sample_rate,
            start: 0,
            budget,
        }
    }
}

/// A rule of the contract that the diarizer broke.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ContractBreach {
    /// Rule 1: an empty clip was not refused as `EmptyClip`.
    EmptyClipServed,
    /// Rule 2: a call took longer than its budget and the slack.
    LateAnswer,
    /// Rule 5: a turn or match lies outside the clip, or is empty.
    OutsideClip,
    /// Rule 4: after a failure, the next call failed the same way for no reason of its own.
    NotRecovered,
}

/// Runs the suite: the empty clip, the deadline, turns within the clip, and recovery after a
/// failure. A diarizer that is unavailable passes every rule it can.
///
/// ```
/// use std::time::Duration;
/// use kantha_client::NoDiarizer;
/// use kantha_client::contract::{ContractInput, check};
///
/// let input = ContractInput::new(vec![100; 16_000], 16_000, Duration::from_secs(1));
/// assert_eq!(check(&NoDiarizer, &input), Ok(()));
/// ```
///
/// # Errors
///
/// The first rule broken.
pub fn check(diarizer: &dyn Diarizer, input: &ContractInput) -> Result<(), ContractBreach> {
    let empty = DiarizeRequest::new(&[], input.sample_rate, 0, input.budget);
    if diarizer.diarize(&empty).err() != Some(DiarizeFailure::EmptyClip) {
        return Err(ContractBreach::EmptyClipServed);
    }
    let empty_enroll = EnrollRequest::new(&[], input.sample_rate, input.budget);
    if diarizer.enroll(&empty_enroll).err() != Some(DiarizeFailure::EmptyClip) {
        return Err(ContractBreach::EmptyClipServed);
    }
    let mut tiny = DiarizeRequest::new(&input.sound, input.sample_rate, 1, TINY_BUDGET);
    tiny.start = input.start;
    let started = Instant::now();
    let _outcome = diarizer.diarize(&tiny);
    if started.elapsed() > TINY_BUDGET.saturating_add(DEADLINE_SLACK) {
        return Err(ContractBreach::LateAnswer);
    }
    normal_call(diarizer, input)
}

/// A normal call: within its budget, every turn inside the clip; a timeout before it (the tiny
/// budget) must not make it fail the same way.
fn normal_call(diarizer: &dyn Diarizer, input: &ContractInput) -> Result<(), ContractBreach> {
    let mut request = DiarizeRequest::new(&input.sound, input.sample_rate, 1, input.budget);
    request.start = input.start;
    let started = Instant::now();
    let outcome = diarizer.diarize(&request);
    if started.elapsed() > input.budget.saturating_add(DEADLINE_SLACK) {
        return Err(ContractBreach::LateAnswer);
    }
    let found = match outcome {
        Ok(found) => found,
        Err(DiarizeFailure::TimedOut) => return Err(ContractBreach::NotRecovered),
        Err(
            DiarizeFailure::EmptyClip
            | DiarizeFailure::Refused
            | DiarizeFailure::TooLittleSpeech
            | DiarizeFailure::Unavailable
            | DiarizeFailure::Busy
            | DiarizeFailure::Crashed
            | DiarizeFailure::Broken
            | DiarizeFailure::Error,
        ) => return Ok(()),
    };
    let samples = u64::try_from(input.sound.len()).unwrap_or(u64::MAX);
    let end = input.start.saturating_add(samples);
    let inside = |start: u64, stop: u64| input.start <= start && start < stop && stop <= end;
    let turns_inside = found.turns.iter().all(|turn| inside(turn.start, turn.end));
    let matches_inside = found
        .matches
        .iter()
        .all(|seen| inside(seen.start, seen.end));
    if turns_inside && matches_inside {
        Ok(())
    } else {
        Err(ContractBreach::OutsideClip)
    }
}
