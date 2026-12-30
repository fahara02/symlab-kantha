// The real Kantha crates, as WebAssembly (site/wasm, built by wasm-bindgen into pkg/), and one
// run of the play through them: each part diarized by the reference backend when it ends, then
// resolved with the buttons pressed and the voices enrolled. Nothing here decides who spoke:
// that is the Rust, the same code the build machine ran.

import init, { Desk, Ear, decode, digest, score, words } from "./pkg/kantha_lab.js";

/** The play, its sound, the reels, and what the build machine heard. */
export async function load() {
  const [_, play, box, sound] = await Promise.all([
    init({ module_or_path: new URL("./pkg/kantha_lab_bg.wasm", import.meta.url) }),
    fetchJson("data/play.json"),
    fetchJson("data/box.json"),
    fetchBytes("data/play.adpcm"),
  ]);
  const pcm = decode(sound);
  const reels = {};
  await Promise.all(
    Object.entries(play.reels).map(async ([who, reel]) => {
      reels[who] = decode(await fetchBytes(`data/${reel.file}`));
    }),
  );
  return { play, box, pcm, reels };
}

async function fetchJson(path) {
  const response = await fetch(path);
  if (!response.ok) throw new Error(`${path}: ${response.status}`);
  return response.json();
}

async function fetchBytes(path) {
  const response = await fetch(path);
  if (!response.ok) throw new Error(`${path}: ${response.status}`);
  return new Uint8Array(await response.arrayBuffer());
}

/** The session every part of a run is diarized in. */
const SESSION = 1;

/**
 * One run of the play: a fresh reference backend (with the voices enrolled so far) and a fresh
 * resolver, so speaker numbers start again from 1.
 */
export class Run {
  constructor(lab, { enrolled = [], recogniser = false } = {}) {
    this.lab = lab;
    this.ear = new Ear();
    this.desk = new Desk(lab.play.joinGap);
    this.recogniser = recogniser;
    this.enrolled = new Set();
    this.heard = new Map(); // part number -> what the backend heard
    this.turns = new Map(); // part number -> resolved turns
    this.roles = new Map(); // part number -> role a button gave it
    this.speakers = [];
    this.conflicts = 0;
    this.trail = ""; // every answer, in order, for the digest
    for (const who of enrolled) this.enroll(who);
  }

  /** Enrolls a voice from its audition reel; later parts are diarized looking for it. */
  enroll(who) {
    this.ear.enroll(who, this.lab.reels[who]);
    this.enrolled.add(who);
  }

  /** Diarizes part `number` (once) and resolves it with what is known now. */
  hear(number) {
    const part = this.lab.play.parts[number];
    if (!this.heard.has(number)) {
      const pcm = this.lab.pcm.subarray(part.start, part.start + part.length);
      const text = this.ear.diarize(SESSION, part.start, pcm);
      this.trail += text;
      this.heard.set(number, JSON.parse(text));
    }
    return this.resolve(number);
  }

  /** Resolves part `number` again, as when a button is pressed after it was heard. */
  resolve(number) {
    const part = this.lab.play.parts[number];
    const heard = this.heard.get(number);
    const role = this.roles.get(number) ?? null;
    const evidence = {
      parts: [{ number, start: part.start, length: part.length, role }],
      clusters: [{ scope: SESSION, turns: heard.clusters }],
      matches: heard.matches,
      provider: this.recogniser ? [this.lab.play.recogniser[number]] : [],
    };
    const text = this.desk.resolve(JSON.stringify(evidence));
    this.trail += text;
    const resolution = JSON.parse(text);
    this.turns.set(number, resolution.turns);
    this.speakers = resolution.speakers;
    this.conflicts += resolution.conflicts;
    return resolution;
  }

  /** Every resolved turn, by start. */
  allTurns() {
    return [...this.turns.keys()].sort((a, b) => a - b).flatMap((number) => this.turns.get(number));
  }

  /** The end of the last part heard: the score counts up to here. */
  horizon() {
    let end = 0;
    for (const number of this.turns.keys()) {
      const part = this.lab.play.parts[number];
      end = Math.max(end, part.start + part.length);
    }
    return end;
  }

  /** The DER against the script so far, by kantha-core, with the play's collar. */
  score() {
    const horizon = this.horizon();
    const reference = this.lab.play.lines.flatMap((line) =>
      line.spans
        .filter(([start]) => start < horizon)
        .map(([start, end]) => ({ start, end: Math.min(end, horizon), speaker: line.who })),
    );
    const hypothesis = this.allTurns().map((turn) => ({ start: turn.start, end: turn.end, speaker: `S${turn.speaker}` }));
    if (reference.length === 0) return null;
    return JSON.parse(score(JSON.stringify(reference), JSON.stringify(hypothesis), this.lab.play.collar));
  }

  /** The speaker of each line of a heard part, by kantha-core's attribution to words. */
  lineSpeakers(number) {
    const part = this.lab.play.parts[number];
    const turns = this.turns.get(number) ?? [];
    const lines = part.lines.map((index) => {
      const line = this.lab.play.lines[index];
      return [line.start - part.start, line.end - part.start];
    });
    const shape = { number, start: part.start, length: part.length, role: null };
    const runs = JSON.parse(words(JSON.stringify(turns), JSON.stringify(shape), JSON.stringify(lines)));
    const speakers = new Map();
    for (const run of runs) {
      for (let word = run.fromWord; word <= run.toWord; word++) speakers.set(part.lines[word], run.speaker);
    }
    return speakers;
  }

  /** The digest of every answer so far: the build machine's run gives the same. */
  digest() {
    return digest(this.trail);
  }

  free() {
    this.ear.free();
    this.desk.free();
  }
}

/** A whole run at once, as the build machine ran it: no button pressed. */
export function runThrough(lab, options) {
  const run = new Run(lab, options);
  lab.play.parts.forEach((_, number) => run.hear(number));
  return run;
}
