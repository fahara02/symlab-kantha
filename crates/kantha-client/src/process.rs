//! One running sidecar process, as the hub sees it: its stdin is written by a thread of its own
//! and its stdout read by another, so that no wait on the sidecar can outlast a deadline. Ending
//! it kills the process, collects its exit and joins both threads.

use std::ffi::OsString;
use std::io::{self, BufReader, BufWriter, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use kantha_proto::{Message, ProtocolError, WireError, encode, read_message};

/// Messages read ahead from a sidecar before the reader thread waits: the hub sends one job at a
/// time, so more than this is a sidecar gone wrong, and it is stopped when its time is up.
const READ_AHEAD_MAX: usize = 4;

/// Messages handed to the writer thread before it has written them: a job, a session to forget
/// and a health check may be on their way at once.
const WRITE_AHEAD_MAX: usize = 4;

/// How to start a sidecar. `non_exhaustive`: make it with [`SidecarCommand::new`] and change the
/// fields you need.
///
/// ```
/// use kantha_client::SidecarCommand;
///
/// let mut command = SidecarCommand::new("kantha-sidecar", &["--queue", "8"]);
/// command.show_errors = true;
/// assert_eq!(command.arguments.len(), 2);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct SidecarCommand {
    /// The sidecar program, such as the path of `kantha-sidecar`.
    pub program: PathBuf,
    /// Its arguments: the backend and its settings.
    pub arguments: Vec<OsString>,
    /// Environment variables set for it, beside the hub's own.
    pub environment: Vec<(OsString, OsString)>,
    /// Pass the sidecar's error output on to the hub's; off, it is dropped. A model runtime may
    /// print there; the sidecar itself never prints sound or voiceprints.
    pub show_errors: bool,
}

impl SidecarCommand {
    /// A sidecar program with arguments; its error output dropped.
    #[must_use]
    pub fn new(program: impl Into<PathBuf>, arguments: &[&str]) -> SidecarCommand {
        SidecarCommand {
            program: program.into(),
            arguments: arguments.iter().map(OsString::from).collect(),
            environment: Vec::new(),
            show_errors: false,
        }
    }
}

/// What waiting for a message gave.
#[derive(Debug)]
pub(crate) enum Received {
    /// A message.
    Message(Message),
    /// The sidecar's stream ended or broke.
    Gone(WireError),
    /// Nothing before the moment.
    Late,
}

/// A running sidecar.
pub(crate) struct Process {
    child: Child,
    to_sidecar: Option<SyncSender<Vec<u8>>>,
    from_sidecar: Option<Receiver<Result<Message, WireError>>>,
    threads: Vec<JoinHandle<()>>,
    started: Instant,
}

impl Process {
    /// Starts a sidecar.
    pub(crate) fn spawn(command: &SidecarCommand) -> io::Result<Process> {
        let errors = if command.show_errors {
            Stdio::inherit()
        } else {
            Stdio::null()
        };
        let mut child = Command::new(&command.program)
            .args(&command.arguments)
            .envs(command.environment.iter().map(|(key, value)| (key, value)))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(errors)
            .spawn()?;
        let started = Instant::now();
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            end_child(&mut child);
            return Err(io::Error::other("sidecar pipes missing"));
        };
        let (to_sidecar, outgoing) = mpsc::sync_channel(WRITE_AHEAD_MAX);
        let (incoming, from_sidecar) = mpsc::sync_channel(READ_AHEAD_MAX);
        let threads = match start_threads(stdin, stdout, outgoing, incoming) {
            Ok(threads) => threads,
            Err(error) => {
                end_child(&mut child);
                return Err(error);
            }
        };
        Ok(Process {
            child,
            to_sidecar: Some(to_sidecar),
            from_sidecar: Some(from_sidecar),
            threads,
            started,
        })
    }

    /// The moment it was started.
    pub(crate) const fn started(&self) -> Instant {
        self.started
    }

    /// Hands an encoded message ([`encoded`]) to the writer thread. False when the sidecar does
    /// not take it: the writer is still busy with the last one, or gone.
    pub(crate) fn send(&self, bytes: Vec<u8>) -> bool {
        let Some(to_sidecar) = &self.to_sidecar else {
            return false;
        };
        match to_sidecar.try_send(bytes) {
            Ok(()) => true,
            Err(TrySendError::Full(_) | TrySendError::Disconnected(_)) => false,
        }
    }

    /// Waits for the next message until `until`.
    pub(crate) fn receive(&self, until: Instant) -> Received {
        let Some(from_sidecar) = &self.from_sidecar else {
            return Received::Gone(WireError::Closed);
        };
        let left = until.saturating_duration_since(Instant::now());
        match from_sidecar.recv_timeout(left) {
            Ok(Ok(message)) => Received::Message(message),
            Ok(Err(error)) => Received::Gone(error),
            Err(RecvTimeoutError::Timeout) => Received::Late,
            Err(RecvTimeoutError::Disconnected) => Received::Gone(WireError::Closed),
        }
    }

    /// Asks the sidecar to leave, gives it `grace` to do so, then kills it either way.
    pub(crate) fn stop(mut self, grace: Duration) {
        let _sent = encoded(&Message::Stop).is_ok_and(|bytes| self.send(bytes));
        self.to_sidecar = None;
        let until = Instant::now()
            .checked_add(grace)
            .unwrap_or_else(Instant::now);
        while Instant::now() < until {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                break;
            }
            thread::sleep(STOP_POLL);
        }
    }
}

/// The bytes of a message, encoded by the caller before it is handed over, so that one the
/// protocol cannot carry (a body over its limit) is known at once, not when the writer fails.
///
/// # Errors
///
/// Why the protocol cannot carry it.
pub(crate) fn encoded(message: &Message) -> Result<Vec<u8>, ProtocolError> {
    encode(message)
}

/// How often a stopping sidecar is looked at.
const STOP_POLL: Duration = Duration::from_millis(5);

impl Drop for Process {
    fn drop(&mut self) {
        self.to_sidecar = None;
        end_child(&mut self.child);
        self.from_sidecar = None;
        for thread in self.threads.drain(..) {
            let _joined = thread.join();
        }
    }
}

/// Kills a child and collects its exit, so no zombie is left. A child already gone is fine.
fn end_child(child: &mut Child) {
    let _killed = child.kill();
    let _status = child.wait();
}

/// Starts the writer and the reader thread.
fn start_threads(
    stdin: ChildStdin,
    stdout: ChildStdout,
    outgoing: Receiver<Vec<u8>>,
    incoming: SyncSender<Result<Message, WireError>>,
) -> io::Result<Vec<JoinHandle<()>>> {
    Ok(vec![writer(stdin, outgoing)?, reader(stdout, incoming)?])
}

/// The thread that writes encoded messages to the sidecar's stdin until the channel closes or
/// the pipe breaks.
fn writer(stdin: ChildStdin, outgoing: Receiver<Vec<u8>>) -> io::Result<JoinHandle<()>> {
    thread::Builder::new()
        .name("kantha-sidecar-writer".to_owned())
        .spawn(move || {
            let mut out = BufWriter::new(stdin);
            for bytes in outgoing {
                if out.write_all(&bytes).and_then(|()| out.flush()).is_err() {
                    return;
                }
            }
        })
}

/// The thread that reads the sidecar's stdout until it ends or breaks; the error ends it too.
fn reader(
    stdout: ChildStdout,
    incoming: SyncSender<Result<Message, WireError>>,
) -> io::Result<JoinHandle<()>> {
    thread::Builder::new()
        .name("kantha-sidecar-reader".to_owned())
        .spawn(move || {
            let mut input = BufReader::new(stdout);
            // Bounded by the stream: it ends when the sidecar's stdout closes, and the sidecar is
            // killed at the latest when its process is ended.
            loop {
                let read = read_message(&mut input);
                let last = read.is_err();
                if incoming.send(read).is_err() || last {
                    return;
                }
            }
        })
}
