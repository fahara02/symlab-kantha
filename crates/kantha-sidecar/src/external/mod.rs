//! A backend in a program of its own: the way a model plugs into Kantha without changing it.
//!
//! The sidecar starts the program, which says `ready` with its model's name and version. For
//! each job the sidecar writes a header line and the clip's samples to the program's stdin; the
//! program answers on its stdout with turns (its own speaker names, overlapping when it hears
//! overlapped speech), an embedding per speaker when it has one, and `done` (`lines.rs`,
//! `docs/external-backend.md`). This backend does the rest:
//!
//! - the program's speaker names become the session's labels, numbered from 1 in the order the
//!   session first heard them (the program keeps its names the same within a session);
//! - a speaker whose embedding is alike enough to an enrolled voice of the same model (the
//!   cosine at or above `verify_threshold`) is matched to it, on every turn of that speaker;
//! - every turn is checked to lie within the clip, so a program that says otherwise fails the
//!   job with an error instead of breaking the hub's sidecar.
//!
//! A program that dies fails the job it was on; the next job starts it again.

mod lines;
mod link;

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::PathBuf;

use kantha_core::{Label, similarity_permille};
use kantha_proto::{WireEnrollment, WireMatch, WireTurn};

use crate::backend::{Backend, BackendFailure, BackendInfo, DiarizeInput, Found, Measured};
use crate::external::lines::{Answer, Hello};
use crate::external::link::{Link, Program};

/// Sessions held at most; past it, the one used longest ago is forgotten.
const SESSIONS_MAX: usize = 256;
/// Speakers one session may name; a job that names more fails.
const SPEAKERS_MAX: usize = 64;

/// How to run an external program. `non_exhaustive`: make it with [`ExternalSettings::new`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ExternalSettings {
    /// The program.
    pub program: PathBuf,
    /// Its arguments.
    pub arguments: Vec<OsString>,
    /// A speaker at least this alike to an enrolled voice (cosine in thousandths) is that voice.
    pub verify_threshold: i16,
}

impl ExternalSettings {
    /// The program, with no arguments and a verify threshold of 800.
    #[must_use]
    pub fn new(program: impl Into<PathBuf>) -> ExternalSettings {
        ExternalSettings {
            program: program.into(),
            arguments: Vec::new(),
            verify_threshold: 800,
        }
    }
}

/// The labels of one session.
#[derive(Default)]
struct Session {
    /// Each speaker name the program gave, with its label.
    labels: BTreeMap<Label, u32>,
    /// When it was last used, by the job counter.
    used: u64,
}

/// A backend in a program of its own. See the module comment.
///
/// ```no_run
/// use kantha_sidecar::{ExternalBackend, ExternalSettings, ServeSettings, serve};
///
/// let mut settings = ExternalSettings::new("/opt/model/diarize");
/// settings.arguments.push("--device=cpu".into());
/// let mut backend = ExternalBackend::start(settings).expect("the program says ready");
/// let (mut input, mut output) = (std::io::stdin(), std::io::stdout());
/// serve(&mut backend, &mut input, &mut output, ServeSettings::default()).ok();
/// ```
pub struct ExternalBackend {
    settings: ExternalSettings,
    hello: Hello,
    link: Option<Link>,
    sessions: BTreeMap<u64, Session>,
    jobs: u64,
}

impl ExternalBackend {
    /// Starts the program and waits for its `ready` line.
    ///
    /// # Errors
    ///
    /// [`BackendFailure::Error`] when the program does not start or does not say `ready`.
    pub fn start(settings: ExternalSettings) -> Result<ExternalBackend, BackendFailure> {
        let (link, hello) = Link::start(&program(&settings))?;
        Ok(ExternalBackend {
            settings,
            hello,
            link: Some(link),
            sessions: BTreeMap::new(),
            jobs: 0,
        })
    }

    /// Sends one job and reads its answer, starting the program again first when it died. A
    /// program that does not answer properly is dropped; the next job starts it again.
    fn ask(&mut self, header: &str, pcm: &[i16]) -> Result<Answer, BackendFailure> {
        let mut link = match self.link.take() {
            Some(link) => link,
            None => self.restart()?,
        };
        let answer = link.send(header, pcm).and_then(|()| link.answer())?;
        self.link = Some(link);
        match answer.failed {
            Some(failure) => Err(failure),
            None => Ok(answer),
        }
    }

    /// The program started again; it must be the same model.
    fn restart(&self) -> Result<Link, BackendFailure> {
        let (link, hello) = Link::start(&program(&self.settings))?;
        if hello == self.hello {
            Ok(link)
        } else {
            Err(BackendFailure::Error)
        }
    }

    /// The session's label of each speaker of `answer`, giving new speakers the next labels.
    fn labels(&mut self, session: u64, answer: &Answer) -> Result<Vec<u32>, BackendFailure> {
        self.jobs = self.jobs.saturating_add(1);
        if !self.sessions.contains_key(&session) && self.sessions.len() >= SESSIONS_MAX {
            let oldest = self.sessions.iter().min_by_key(|(_, held)| held.used);
            if let Some(oldest) = oldest.map(|(key, _)| *key) {
                let _forgotten = self.sessions.remove(&oldest);
            }
        }
        let held = self.sessions.entry(session).or_default();
        held.used = self.jobs;
        let mut labels = Vec::with_capacity(answer.turns.len());
        for turn in &answer.turns {
            let next = u32::try_from(held.labels.len().saturating_add(1)).unwrap_or(u32::MAX);
            let label = *held.labels.entry(turn.speaker.clone()).or_insert(next);
            if held.labels.len() > SPEAKERS_MAX {
                return Err(BackendFailure::Error);
            }
            labels.push(label);
        }
        Ok(labels)
    }

    /// The enrolled voice of this model most alike to `embedding`, at or above the threshold.
    fn identify(&self, embedding: &[i16], enrolled: &[WireEnrollment]) -> Option<(u32, u16)> {
        let own = self.info().voiceprint_name();
        let mut best: Option<(u32, i16)> = None;
        for (index, voice) in enrolled.iter().enumerate() {
            if voice.backend != own {
                continue;
            }
            let Some(similarity) = similarity_permille(embedding, &voice.values) else {
                continue;
            };
            let better = best.is_none_or(|(_, most)| similarity > most);
            if similarity >= self.settings.verify_threshold && better {
                best = Some((u32::try_from(index).ok()?, similarity));
            }
        }
        best.and_then(|(index, similarity)| Some((index, u16::try_from(similarity).ok()?)))
    }
}

impl Backend for ExternalBackend {
    fn info(&self) -> BackendInfo {
        let mut info = BackendInfo::new(self.hello.name.as_str(), self.hello.version);
        info.sample_rate = self.hello.sample_rate;
        info.identifies = true;
        info.enrolls = self.hello.enrolls;
        info
    }

    fn diarize(&mut self, input: &DiarizeInput<'_>) -> Result<Found, BackendFailure> {
        self.refuse(input.pcm, input.sample_rate)?;
        let samples = u64::try_from(input.pcm.len()).map_err(|_| BackendFailure::Refused)?;
        let header = format!(
            "diarize {} {} {} {samples}",
            input.session,
            input.sample_rate,
            input.speakers_max.unwrap_or(0)
        );
        let answer = self.ask(&header, input.pcm)?;
        let inside = |start: u64, end: u64| start < end && end <= samples;
        if !answer.turns.iter().all(|turn| inside(turn.start, turn.end)) {
            return Err(BackendFailure::Error);
        }
        let labels = self.labels(input.session, &answer)?;
        Ok(self.found(&answer, &labels, input.enrolled))
    }

    fn enroll(&mut self, pcm: &[i16], sample_rate: u32) -> Result<Measured, BackendFailure> {
        if !self.hello.enrolls {
            return Err(BackendFailure::Refused);
        }
        self.refuse(pcm, sample_rate)?;
        let header = format!("enroll {sample_rate} {}", pcm.len());
        let values = self.ask(&header, pcm)?.voiceprint;
        Ok(Measured {
            backend: self.info().voiceprint_name(),
            values: values.ok_or(BackendFailure::Error)?,
        })
    }

    fn end_session(&mut self, session: u64) {
        let _forgotten = self.sessions.remove(&session);
        let header = format!("end {session}");
        let broken = self
            .link
            .as_mut()
            .is_some_and(|link| link.send(&header, &[]).is_err());
        if broken {
            self.link = None;
        }
    }

    fn sessions(&self) -> u32 {
        u32::try_from(self.sessions.len()).unwrap_or(u32::MAX)
    }
}

impl ExternalBackend {
    /// Refuses an empty clip, or one at a rate the program does not take.
    fn refuse(&self, pcm: &[i16], sample_rate: u32) -> Result<(), BackendFailure> {
        let rate_taken = self.hello.sample_rate == 0 || self.hello.sample_rate == sample_rate;
        if pcm.is_empty() || !rate_taken {
            return Err(BackendFailure::Refused);
        }
        Ok(())
    }

    /// The turns, by start, with their labels, and a match on each turn of an identified
    /// speaker.
    fn found(&self, answer: &Answer, labels: &[u32], enrolled: &[WireEnrollment]) -> Found {
        let identified: BTreeMap<&Label, (u32, u16)> = answer
            .embeddings
            .iter()
            .filter_map(|(speaker, embedding)| Some((speaker, self.identify(embedding, enrolled)?)))
            .collect();
        let mut found = Found::default();
        for (turn, label) in answer.turns.iter().zip(labels) {
            found.turns.push(WireTurn {
                start: turn.start,
                end: turn.end,
                label: *label,
                confidence: turn.confidence,
            });
            if let Some((index, score)) = identified.get(&turn.speaker) {
                found.matches.push(WireMatch {
                    start: turn.start,
                    end: turn.end,
                    enrolled: *index,
                    score: *score,
                });
            }
        }
        found
            .turns
            .sort_by_key(|turn| (turn.start, turn.end, turn.label));
        found
            .matches
            .sort_by_key(|seen| (seen.start, seen.end, seen.enrolled));
        found
    }
}

/// The program of the settings.
fn program(settings: &ExternalSettings) -> Program {
    Program {
        path: settings.program.clone(),
        arguments: settings.arguments.clone(),
    }
}
