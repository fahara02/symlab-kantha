// Speaks the lab's play with espeak-ng, a formant synthesizer, one file per line and per
// audition reel, at 16 kHz mono 16-bit (sox resamples espeak's 22.05 kHz). No person is
// recorded: every sound of the play starts here.
//
//   node site/play/synth.mjs <script.json> <out folder>
//
// Needs espeak-ng and sox (apt-get install espeak-ng sox). Then make-play assembles the files.

import { execFileSync } from "node:child_process";
import { mkdirSync, readFileSync, rmSync } from "node:fs";
import { join } from "node:path";

const [scriptPath, out] = process.argv.slice(2);
if (!scriptPath || !out) {
  console.error("usage: node synth.mjs <script.json> <out folder>");
  process.exit(2);
}
const script = JSON.parse(readFileSync(scriptPath, "utf8"));
mkdirSync(out, { recursive: true });

function speak(who, text, name) {
  const voice = script.voices[who];
  if (!voice) throw new Error(`no voice ${who}`);
  const raw = join(out, `${name}.22k.wav`);
  execFileSync("espeak-ng", ["-v", voice.espeak, "-p", String(voice.pitch), "-s", String(voice.speed), "-a", "110", "-w", raw, text]);
  execFileSync("sox", ["-D", raw, "-r", "16000", "-c", "1", "-b", "16", join(out, `${name}.wav`), ...(voice.sox ?? [])]);
  rmSync(raw);
}

script.lines.forEach((line, index) => speak(line.who, line.text, `line-${String(index).padStart(2, "0")}`));
for (const [who, text] of Object.entries(script.reels)) speak(who, text, `reel-${who}`);
console.log(`spoke ${script.lines.length} lines and ${Object.keys(script.reels).length} reels into ${out}`);
