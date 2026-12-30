//! Assembles the lab's play from the lines `synth.mjs` spoke, and checks it on this machine.
//!
//!   cargo run --release --bin make-play -- <script.json> <spoken folder> <data folder>
//!
//! Writes into the data folder:
//! - `play.adpcm` and `reel-<who>.adpcm`: the sound, four bits a sample (see `adpcm.rs`).
//! - `play.json`: the lines with the samples each voice really spoke (the script's truth, known
//!   exactly because the voices are synthesized), the parts as a client would cut them at the
//!   pauses, the dark stretch, the reels, and a stand-in recogniser's labels.
//! - `box.json`: what the reference backend and the resolver gave on this machine for the same
//!   samples, run for run as the page runs them, with digests the page compares with its own.
//!
//! A build tool, not library code: it may stop with a message on a bad input.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::float_arithmetic,
    clippy::panic
)]

use std::fs;
use std::path::Path;

use kantha_lab::adpcm;
use kantha_lab::lab::{Desk, Ear, JsEvidence, JsPart, JsScoped, JsSegment, digest, score};
use serde_json::{Value, json};

const RATE: usize = 16_000;
/// A sample louder than this is speech, for trimming and for the script's truth.
const SPEECH: i32 = 500;
/// The collar of the DER the page shows, in samples (a quarter of a second).
pub const COLLAR: u64 = 4_000;
/// The resolver joins one speaker's turns across this many samples (a fifth of a second).
pub const JOIN_GAP: u64 = 3_200;

fn ms(value: &Value, fallback: u64) -> usize {
    (value.as_u64().unwrap_or(fallback) as usize) * RATE / 1000
}

/// The samples of a 16-bit mono WAV file.
fn read_wav(path: &Path) -> Vec<i16> {
    let bytes = fs::read(path).unwrap_or_else(|_| panic!("cannot read {}", path.display()));
    let mut at = 12;
    while at + 8 <= bytes.len() {
        let size = u32::from_le_bytes(bytes[at + 4..at + 8].try_into().unwrap()) as usize;
        if &bytes[at..at + 4] == b"data" {
            let body = &bytes[at + 8..(at + 8 + size).min(bytes.len())];
            return body
                .chunks_exact(2)
                .map(|pair| i16::from_le_bytes([pair[0], pair[1]]))
                .collect();
        }
        at += 8 + size + (size & 1);
    }
    panic!("{} has no data chunk", path.display());
}

/// The clip cut to its speech with 20 ms either side, brought to one loudness; and where its
/// speech starts and ends in the cut clip.
fn trimmed(samples: &[i16]) -> (Vec<i16>, usize, usize) {
    let loud = |s: &i16| i32::from(*s).abs() > SPEECH / 2;
    let first = samples.iter().position(loud).unwrap_or(0);
    let last = samples.iter().rposition(loud).unwrap_or(samples.len() - 1);
    let pad = RATE / 50;
    let from = first.saturating_sub(pad);
    let to = (last + pad + 1).min(samples.len());
    let cut = &samples[from..to];
    let rms = (cut.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / cut.len() as f64).sqrt();
    let gain = 3_600.0 / rms.max(1.0);
    let scaled: Vec<i16> = cut
        .iter()
        .map(|s| (f64::from(*s) * gain).round().clamp(-32_000.0, 32_000.0) as i16)
        .collect();
    let speech = |s: &i16| i32::from(*s).abs() > SPEECH;
    let start = scaled.iter().position(speech).unwrap_or(0);
    let end = scaled
        .iter()
        .rposition(speech)
        .map_or(scaled.len(), |last| last + 1);
    (scaled, start, end)
}

/// The play as laid out: its sound, its lines, its parts, and the script's truth.
struct Play {
    pcm: Vec<i16>,
    lines: Vec<Line>,
    parts: Vec<(usize, usize, Vec<usize>)>,
    truth: Vec<JsSegment>,
}

struct Line {
    who: String,
    text: String,
    start: usize,
    end: usize,
    dark: bool,
    gap_before: usize,
    /// The stretches really spoken: the line cut at its silences of 200 ms or more.
    spans: Vec<(usize, usize)>,
}

/// The stretches of `clip` from `start` to `end` that are spoken, cut at silences of at least
/// 200 ms, shifted by `at`.
fn spoken_spans(clip: &[i16], (start, end): (usize, usize), at: usize) -> Vec<(usize, usize)> {
    let silence = RATE / 5;
    let mut spans = Vec::new();
    let mut open = start;
    let mut last_loud = start;
    for (index, sample) in clip.iter().enumerate().take(end).skip(start) {
        if i32::from(*sample).abs() > SPEECH {
            if index - last_loud >= silence {
                spans.push((at + open, at + last_loud + 1));
                open = index;
            }
            last_loud = index;
        }
    }
    spans.push((at + open, at + end));
    spans
}

/// Lays the lines out on one clock; returns the sound and the lines with their true samples.
fn assemble(script: &Value, spoken: &Path) -> (Vec<i16>, Vec<Line>) {
    let mut sound: Vec<i16> = vec![0; ms(&script["leadInMs"], 700)];
    let mut lines = Vec::new();
    for (index, line) in script["lines"].as_array().unwrap().iter().enumerate() {
        let gap = if index == 0 {
            0
        } else {
            ms(&line["gapMs"], script["gapMs"].as_u64().unwrap())
        };
        sound.extend(std::iter::repeat_n(0, gap));
        let (clip, start, end) = trimmed(&read_wav(&spoken.join(format!("line-{index:02}.wav"))));
        lines.push(Line {
            who: line["who"].as_str().unwrap().to_owned(),
            text: line["text"].as_str().unwrap().to_owned(),
            start: sound.len() + start,
            end: sound.len() + end,
            dark: line["dark"].as_bool().unwrap_or(false),
            gap_before: gap,
            spans: spoken_spans(&clip, (start, end), sound.len()),
        });
        sound.extend(clip);
    }
    sound.extend(std::iter::repeat_n(0, RATE));
    (sound, lines)
}

/// Parts as a client cuts them: a new part after a pause of at least `pause` samples; each
/// part from 150 ms before its first line to 150 ms after its last.
fn parts(lines: &[Line], pause: usize, length: usize) -> Vec<(usize, usize, Vec<usize>)> {
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        match groups.last_mut() {
            Some(group) if line.gap_before < pause => group.push(index),
            _ => groups.push(vec![index]),
        }
    }
    let margin = RATE * 150 / 1000;
    groups
        .into_iter()
        .map(|group| {
            let start = lines[group[0]].start.saturating_sub(margin);
            let end = (lines[*group.last().unwrap()].end + margin).min(length);
            (start, end, group)
        })
        .collect()
}

/// A stand-in for a recogniser's speaker labels: it tells the inspector ("A") from the women,
/// but hears the two women as one speaker ("B"), with its edges on tenths of a second. Written
/// here by rule, and said so on the page; no recogniser ran.
fn recogniser(lines: &[Line], parts: &[(usize, usize, Vec<usize>)]) -> Value {
    let tenth = RATE / 10;
    let scoped: Vec<Value> = parts
        .iter()
        .enumerate()
        .map(|(number, (_, _, group))| {
            let turns: Vec<Value> = group
                .iter()
                .map(|index| {
                    let line = &lines[*index];
                    let label = if line.who == "gale" { "A" } else { "B" };
                    let start = line.start / tenth * tenth;
                    let end = line.end.div_ceil(tenth) * tenth;
                    json!({ "start": start, "end": end, "label": label, "confidence": 700 })
                })
                .collect();
            json!({ "scope": number, "turns": turns })
        })
        .collect();
    Value::Array(scoped)
}

fn main() {
    let arguments: Vec<String> = std::env::args().collect();
    let [_, script_path, spoken, data] = &arguments[..] else {
        panic!("usage: make-play <script.json> <spoken folder> <data folder>");
    };
    let script: Value = serde_json::from_str(&fs::read_to_string(script_path).unwrap()).unwrap();
    let (sound, lines) = assemble(&script, Path::new(spoken));
    let packed = adpcm::encode(&sound);
    let pcm = adpcm::decode(&packed).unwrap();
    let data = Path::new(data);
    fs::create_dir_all(data).unwrap();
    fs::write(data.join("play.adpcm"), &packed).unwrap();
    let parts = parts(&lines, ms(&script["partPauseMs"], 300), pcm.len());
    let mut reels = serde_json::Map::new();
    let mut reel_pcm = Vec::new();
    for (who, text) in script["reels"].as_object().unwrap() {
        let (clip, _, _) = trimmed(&read_wav(
            &Path::new(spoken).join(format!("reel-{who}.wav")),
        ));
        let packed = adpcm::encode(&clip);
        fs::write(data.join(format!("reel-{who}.adpcm")), &packed).unwrap();
        reels.insert(
            who.clone(),
            json!({ "text": text, "file": format!("reel-{who}.adpcm"), "length": clip.len() }),
        );
        reel_pcm.push((who.clone(), adpcm::decode(&packed).unwrap()));
    }
    let truth = truth(&lines);
    let play = Play {
        pcm,
        lines,
        parts,
        truth,
    };
    let described = play_json(&script, &play, Value::Object(reels));
    fs::write(
        data.join("play.json"),
        serde_json::to_string_pretty(&described).unwrap() + "\n",
    )
    .unwrap();
    let runs = json!({
        "plain": run(&play, &[]),
        "enrolled": run(&play, &reel_pcm),
    });
    let checked = json!({
        "machine": format!("{}-{}", std::env::consts::ARCH, std::env::consts::OS),
        "collar": COLLAR,
        "joinGap": JOIN_GAP,
        "runs": runs,
    });
    fs::write(
        data.join("box.json"),
        serde_json::to_string_pretty(&checked).unwrap() + "\n",
    )
    .unwrap();
    println!(
        "{} s of sound, {} lines, {} parts",
        play.pcm.len() / RATE,
        play.lines.len(),
        play.parts.len()
    );
    for (name, result) in checked["runs"].as_object().unwrap() {
        println!(
            "{name}: DER {} permille, digest {}, dark line by speaker {}, speakers {}",
            result["der"]["permille"], result["digest"], result["darkSpeaker"], result["speakers"]
        );
    }
}

fn play_json(script: &Value, play: &Play, reels: Value) -> Value {
    let (lines, parts, length) = (&play.lines, &play.parts, play.pcm.len());
    let part_of = |index: usize| {
        parts
            .iter()
            .position(|(_, _, group)| group.contains(&index))
            .unwrap()
    };
    let dark: Vec<&Line> = lines.iter().filter(|line| line.dark).collect();
    let dark_from = dark
        .first()
        .map_or(0, |line| line.start.saturating_sub(RATE * 6 / 10));
    let dark_to = dark.last().map_or(0, |line| line.end + RATE / 2);
    json!({
        "title": script["title"],
        "note": script["note"],
        "sampleRate": RATE,
        "length": length,
        "collar": COLLAR,
        "joinGap": JOIN_GAP,
        "voices": script["voices"].as_object().unwrap().iter()
            .map(|(who, voice)| (who.clone(), json!({ "name": voice["name"], "espeak": voice["espeak"], "pitch": voice["pitch"], "speed": voice["speed"] })))
            .collect::<serde_json::Map<_, _>>(),
        "lines": lines.iter().enumerate().map(|(index, line)| json!({
            "who": line.who, "text": line.text, "start": line.start, "end": line.end,
            "dark": line.dark, "part": part_of(index), "spans": line.spans,
        })).collect::<Vec<_>>(),
        "parts": parts.iter().enumerate().map(|(number, (start, end, group))| json!({
            "number": number, "start": start, "length": end - start, "lines": group,
        })).collect::<Vec<_>>(),
        "dark": { "start": dark_from, "end": dark_to },
        "reels": reels,
        "recogniser": recogniser(lines, parts),
    })
}

fn truth(lines: &[Line]) -> Vec<JsSegment> {
    lines
        .iter()
        .flat_map(|line| {
            line.spans.iter().map(|(start, end)| JsSegment {
                start: *start as u64,
                end: *end as u64,
                speaker: line.who.clone(),
            })
        })
        .collect()
}

/// One run of the play as the page runs it with no button pressed: each part diarized as it
/// ends, then resolved with its clusters and matches.
fn run(play: &Play, reels: &[(String, Vec<i16>)]) -> Value {
    let (pcm, parts, truth, lines) = (&play.pcm, &play.parts, &play.truth, &play.lines);
    let mut ear = Ear::default();
    for (who, clip) in reels {
        ear.enroll(who, clip).unwrap();
    }
    let mut desk = Desk::new(JOIN_GAP);
    let mut trail = String::new();
    let mut turns = Vec::new();
    let mut speakers = Vec::new();
    for (number, (start, end, _)) in parts.iter().enumerate() {
        let heard = ear.diarize(1, *start as u64, &pcm[*start..*end]).unwrap();
        trail.push_str(&serde_json::to_string(&heard).unwrap());
        let evidence = JsEvidence {
            parts: vec![JsPart {
                number: number as u32,
                start: *start as u64,
                length: (*end - *start) as u64,
                role: None,
            }],
            clusters: vec![JsScoped {
                scope: 1,
                turns: heard.clusters.clone(),
            }],
            matches: heard.matches.clone(),
            provider: Vec::<JsScoped>::new(),
        };
        let resolution = desk.resolve(&evidence).unwrap();
        trail.push_str(&serde_json::to_string(&resolution).unwrap());
        turns.extend(resolution.turns);
        speakers = resolution.speakers;
    }
    let hypothesis: Vec<JsSegment> = turns
        .iter()
        .map(|turn| JsSegment {
            start: turn.start,
            end: turn.end,
            speaker: format!("S{}", turn.speaker),
        })
        .collect();
    let der = score(truth, &hypothesis, COLLAR).unwrap();
    let dark = lines
        .iter()
        .find(|line| line.who == "lark" && line.dark)
        .map(|line| (line.start + line.end) / 2)
        .unwrap_or(0) as u64;
    let dark_speaker = turns
        .iter()
        .find(|turn| turn.start <= dark && dark < turn.end)
        .map(|turn| turn.speaker);
    let majority: Vec<String> = lines
        .iter()
        .map(|line| {
            let mut best = (0, 0);
            for turn in &turns {
                let overlap = turn
                    .end
                    .min(line.end as u64)
                    .saturating_sub(turn.start.max(line.start as u64));
                if overlap > best.1 {
                    best = (turn.speaker, overlap);
                }
            }
            format!("{}{}", &line.who[..1], best.0)
        })
        .collect();
    eprintln!("  lines {}", majority.join(" "));
    json!({ "digest": digest(&trail), "der": der, "darkSpeaker": dark_speaker, "speakers": speakers, "turns": turns })
}
