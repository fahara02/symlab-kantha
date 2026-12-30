//! The running external program, as the sidecar sees it: jobs written to its stdin as a header
//! line and the clip's samples, answers read from its stdout line by line, each line bounded.
//! Ending the link kills the program and collects its exit.
//!
//! The sidecar keeps no deadline of its own here: the hub keeps one on every job, and a sidecar
//! whose program hangs is killed and replaced by the hub, the program with it (its stdin closes).

use std::ffi::OsString;
use std::io::{BufRead, BufReader, BufWriter, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use crate::backend::BackendFailure;
use crate::external::lines::{Answer, Hello, Step, hello};

/// The longest line the program may say, in bytes: an embedding of 4096 values fits.
const LINE_BYTES_MAX: u64 = 64 * 1024;
/// The most lines one answer may hold: every turn, every embedding, and `done`.
const LINES_MAX: usize = 200_000;
/// Samples written to the program at a time.
const CHUNK_SAMPLES: usize = 8_192;

/// How to start the program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Program {
    /// Its path.
    pub path: PathBuf,
    /// Its arguments.
    pub arguments: Vec<OsString>,
}

/// A running program.
pub(crate) struct Link {
    child: Child,
    input: BufWriter<ChildStdin>,
    output: BufReader<ChildStdout>,
}

impl Link {
    /// Starts the program and reads its start line.
    ///
    /// # Errors
    ///
    /// [`BackendFailure::Error`] when it does not start or does not say `ready`.
    pub(crate) fn start(program: &Program) -> Result<(Link, Hello), BackendFailure> {
        let mut child = Command::new(&program.path)
            .args(&program.arguments)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|_| BackendFailure::Error)?;
        let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
            let _ended = child.kill().and_then(|()| child.wait());
            return Err(BackendFailure::Error);
        };
        let mut link = Link {
            child,
            input: BufWriter::new(input),
            output: BufReader::new(output),
        };
        let said = link.line()?;
        let started = hello(&said).ok_or(BackendFailure::Error)?;
        Ok((link, started))
    }

    /// Writes one job: its header line, then its samples as 16-bit little-endian numbers.
    ///
    /// # Errors
    ///
    /// [`BackendFailure::Error`] when the program's stdin is closed.
    pub(crate) fn send(&mut self, header: &str, pcm: &[i16]) -> Result<(), BackendFailure> {
        let fail = |_| BackendFailure::Error;
        self.input.write_all(header.as_bytes()).map_err(fail)?;
        self.input.write_all(b"\n").map_err(fail)?;
        let mut bytes = Vec::with_capacity(CHUNK_SAMPLES.saturating_mul(2));
        for chunk in pcm.chunks(CHUNK_SAMPLES) {
            bytes.clear();
            bytes.extend(chunk.iter().flat_map(|sample| sample.to_le_bytes()));
            self.input.write_all(&bytes).map_err(fail)?;
        }
        self.input.flush().map_err(fail)
    }

    /// Reads the answer to the job sent last, up to `done` or `failed` (then in
    /// [`Answer::failed`]).
    ///
    /// # Errors
    ///
    /// [`BackendFailure::Error`] for a line that cannot be read, too many lines, or a program
    /// that is gone: the link is no good after it.
    pub(crate) fn answer(&mut self) -> Result<Answer, BackendFailure> {
        let mut answer = Answer::default();
        for _ in 0..LINES_MAX {
            let line = self.line()?;
            match answer.take(&line)? {
                Step::More => {}
                Step::Done => return Ok(answer),
                Step::Failed(failure) => {
                    answer.failed = Some(failure);
                    return Ok(answer);
                }
            }
        }
        Err(BackendFailure::Error)
    }

    /// One line, without its end; refused past [`LINE_BYTES_MAX`] or at the end of the stream.
    fn line(&mut self) -> Result<String, BackendFailure> {
        let mut bytes = Vec::new();
        let read = (&mut self.output)
            .take(LINE_BYTES_MAX)
            .read_until(b'\n', &mut bytes)
            .map_err(|_| BackendFailure::Error)?;
        if read == 0 || bytes.last() != Some(&b'\n') {
            return Err(BackendFailure::Error);
        }
        let text = String::from_utf8(bytes).map_err(|_| BackendFailure::Error)?;
        Ok(text.trim_end().to_owned())
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        let _killed = self.child.kill();
        let _waited = self.child.wait();
    }
}
