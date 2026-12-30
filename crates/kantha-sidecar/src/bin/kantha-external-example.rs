//! A skeleton of an external backend program: what a model team writes to plug a model into
//! Kantha without changing it (see `docs/external-backend.md`). Cargo feature
//! `external-example`. Run it under the sidecar:
//!
//! ```text
//! kantha-sidecar --backend external --program kantha-external-example
//! kantha-sidecar --backend external --program kantha-external-example \
//!                --argument --answers --argument answers.txt
//! ```
//!
//! With `--answers FILE` it reads its answers from a file instead of working them out: every
//! `turn` and `embedding` line of the file (in samples of the clip) for each diarize job, the
//! turns that fit in the clip only, and the file's `voiceprint` line for each enroll job. That
//! is how the tests drive it, and how a team can try Kantha with segments a model wrote
//! beforehand.
//!
//! Without it, it is a toy: voiced stretches by energy, each one speaker named by how often
//! its sound crosses zero (`low` or `high`), with that rate as the speaker's embedding. Replace
//! `toy_answer` and `toy_voiceprint` with the model.

use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::process::ExitCode;

/// The name and version this program's voiceprints carry: `example-1`.
const READY: &str = "ready example 1 0 1";
/// Bytes of a header line at most.
const HEADER_BYTES_MAX: u64 = 1_024;
/// Samples of one clip at most: 17 minutes at 16 kHz, as the sidecar protocol's body limit.
const CLIP_SAMPLES_MAX: usize = 16_777_216;

/// What the program was started with.
struct Answers {
    /// The file's `turn` and `embedding` lines, when one was named.
    lines: Option<Vec<String>>,
    /// The file's `voiceprint` line.
    voiceprint: Option<String>,
}

/// Runs the program until the sidecar closes its stdin. Exit code 2 for arguments it does not
/// understand or a file it cannot read, 1 when its streams break.
fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let Some(answers) = answers(&arguments) else {
        return ExitCode::from(2);
    };
    let mut input = BufReader::new(io::stdin().lock());
    let mut output = io::stdout().lock();
    match run(&answers, &mut input, &mut output) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}

/// The answers the arguments name; none when they cannot be read.
fn answers(arguments: &[String]) -> Option<Answers> {
    match arguments {
        [] => Some(Answers {
            lines: None,
            voiceprint: None,
        }),
        [flag, path] if flag == "--answers" => {
            let text = fs::read_to_string(path).ok()?;
            let mut lines: Vec<String> = starting(&text, "turn ").collect();
            lines.extend(starting(&text, "embedding "));
            Some(Answers {
                lines: Some(lines),
                voiceprint: starting(&text, "voiceprint ").next(),
            })
        }
        _ => None,
    }
}

/// The lines of `text` that start with `word`.
fn starting<'a>(text: &'a str, word: &'a str) -> impl Iterator<Item = String> + 'a {
    text.lines()
        .filter(move |line| line.starts_with(word))
        .map(str::to_owned)
}

/// Says ready, then answers every job.
fn run(answers: &Answers, input: &mut dyn BufRead, output: &mut dyn Write) -> io::Result<()> {
    writeln!(output, "{READY}")?;
    output.flush()?;
    // Bounded by the stream: it ends when the sidecar closes it.
    loop {
        let mut header = String::new();
        if (&mut *input)
            .take(HEADER_BYTES_MAX)
            .read_line(&mut header)?
            == 0
        {
            return Ok(());
        }
        let words: Vec<&str> = header.split_ascii_whitespace().collect();
        match words.as_slice() {
            ["diarize", _session, _rate, _most, samples] => {
                let pcm = samples_of(input, samples)?;
                answer_diarize(answers, &pcm, output)?;
            }
            ["enroll", _rate, samples] => {
                let pcm = samples_of(input, samples)?;
                answer_enroll(answers, &pcm, output)?;
            }
            ["end", _session] => {}
            _ => return Err(io::Error::from(io::ErrorKind::InvalidData)),
        }
        output.flush()?;
    }
}

/// The samples that follow a header, as many as it says.
fn samples_of(input: &mut dyn BufRead, count: &str) -> io::Result<Vec<i16>> {
    let count: usize = count
        .parse()
        .ok()
        .filter(|count| *count <= CLIP_SAMPLES_MAX)
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidData))?;
    let mut bytes = vec![0_u8; count.saturating_mul(2)];
    input.read_exact(&mut bytes)?;
    Ok(bytes
        .chunks_exact(2)
        .map(|pair| match pair {
            [low, high] => i16::from_le_bytes([*low, *high]),
            _ => 0,
        })
        .collect())
}

/// Answers a diarize job: the file's lines that fit the clip, or the toy's.
fn answer_diarize(answers: &Answers, pcm: &[i16], output: &mut dyn Write) -> io::Result<()> {
    let samples = u64::try_from(pcm.len()).unwrap_or(u64::MAX);
    let lines = match &answers.lines {
        Some(lines) => lines
            .iter()
            .filter(|line| fits(line, samples))
            .cloned()
            .collect(),
        None => toy_answer(pcm),
    };
    for line in lines {
        writeln!(output, "{line}")?;
    }
    writeln!(output, "done")
}

/// True for an embedding line, or a turn line that ends within the clip.
fn fits(line: &str, samples: u64) -> bool {
    let mut words = line.split_ascii_whitespace();
    match (words.next(), words.nth(1)) {
        (Some("turn"), Some(end)) => end.parse::<u64>().is_ok_and(|end| end <= samples),
        (Some(_) | None, _) => true,
    }
}

/// Answers an enroll job: the file's voiceprint, or the toy's.
fn answer_enroll(answers: &Answers, pcm: &[i16], output: &mut dyn Write) -> io::Result<()> {
    let line = match &answers.voiceprint {
        Some(line) => Some(line.clone()),
        None => toy_voiceprint(pcm),
    };
    match line {
        Some(line) => writeln!(output, "{line}\ndone"),
        None => writeln!(output, "failed too-little-speech"),
    }
}

/// The toy model: each voiced stretch (by the energy of 20 ms frames at 16 kHz, 320 samples) is
/// one turn, its speaker `low` or `high` by how often it crosses zero. Replace it with yours.
fn toy_answer(pcm: &[i16]) -> Vec<String> {
    let mut lines = Vec::new();
    let mut rates: Vec<(String, u64)> = Vec::new();
    for (start, end) in voiced(pcm) {
        let stretch = pcm.get(start..end).unwrap_or_default();
        let rate = crossings_permille(stretch);
        let speaker = if rate < 60 { "low" } else { "high" };
        lines.push(format!("turn {start} {end} {speaker} 500"));
        rates.push((speaker.to_owned(), rate));
    }
    for (speaker, rate) in rates {
        lines.push(format!("embedding {speaker} {rate} 100"));
    }
    lines
}

/// The toy's voiceprint: the crossing rate of the whole clip, when it has a second of voice.
fn toy_voiceprint(pcm: &[i16]) -> Option<String> {
    let voiced: usize = voiced(pcm)
        .iter()
        .map(|(start, end)| end.saturating_sub(*start))
        .sum();
    (voiced >= 16_000).then(|| format!("voiceprint {} 100", crossings_permille(pcm)))
}

/// Stretches of frames louder than a fixed level, as sample ranges.
fn voiced(pcm: &[i16]) -> Vec<(usize, usize)> {
    let mut stretches: Vec<(usize, usize)> = Vec::new();
    for (index, frame) in pcm.chunks(320).enumerate() {
        let loud = frame
            .iter()
            .map(|sample| sample.unsigned_abs())
            .max()
            .unwrap_or(0)
            > 1_000;
        let start = index.saturating_mul(320);
        let end = start.saturating_add(frame.len());
        let extends = loud && stretches.last().is_some_and(|last| last.1 == start);
        if extends {
            if let Some(last) = stretches.last_mut() {
                last.1 = end;
            }
        } else if loud {
            stretches.push((start, end));
        }
    }
    stretches
}

/// How often the sound changes sign, in thousandths of its samples.
fn crossings_permille(pcm: &[i16]) -> u64 {
    let crossings = pcm
        .windows(2)
        .filter(|pair| matches!(pair, [left, right] if (*left < 0) != (*right < 0)))
        .count();
    let crossings = u64::try_from(crossings).unwrap_or(0);
    let samples = u64::try_from(pcm.len()).unwrap_or(0);
    crossings
        .saturating_mul(1_000)
        .checked_div(samples)
        .unwrap_or(0)
}
