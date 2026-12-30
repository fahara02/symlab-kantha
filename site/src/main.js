// Somebody Spoke in the Dark: the Kantha lab. The play runs on the audio clock; when a part ends,
// the reference backend hears it and the resolver paints it, both in WebAssembly (kantha.js).
// This file only keeps time, takes your evidence and draws the answers.

import { Run, load, runThrough } from "./kantha.js";
import { Studio } from "./sound.js";
import { Tape, speakerColour } from "./tape.js";

const $ = (selector) => document.querySelector(selector);
const $$ = (selector) => [...document.querySelectorAll(selector)];

/** Kantha hears a part a little after it ends, as a client sends it after the pause. */
const LATENCY_SECONDS = 0.12;

const studio = new Studio();
const state = {
  lab: null,
  tape: null,
  run: null,
  enrolled: new Set(),
  recogniser: false,
  playing: false,
  ended: false,
  startedAt: 0,
  now: 0, // samples
  dark: false,
  listening: null,
  script: false,
  mapping: new Map(),
};

main().catch((problem) => {
  console.error(problem);
  $("#status").textContent = `The tape would not load: ${problem.message}`;
  document.body.dataset.state = "broken";
});

async function main() {
  const lab = await load();
  state.lab = lab;
  state.tape = new Tape($("#tape"), $("#lane-names"), $("#tape-scroll"), lab.play, lab.pcm);
  state.run = new Run(lab);
  wire();
  document.body.dataset.state = "ready";
  $("#play").disabled = false;
  $("#play").textContent = "Play the tape";
  for (const button of $$("#reels button, #check, #recogniser")) button.disabled = false;
  refresh();
  requestAnimationFrame(frame);
}

function wire() {
  $("#play").addEventListener("click", () => (state.playing ? stop() : start()));
  $("#again").addEventListener("click", () => {
    start();
    $(".theatre").scrollIntoView({ behavior: "smooth" });
  });
  $("#rest").addEventListener("click", hearTheRest);
  $("#effects").addEventListener("change", (event) => {
    studio.effects = event.target.checked;
    if (!studio.effects) studio.stopRain();
    else if (state.playing) studio.startRain();
  });
  $("#show-script").addEventListener("change", (event) => {
    state.script = event.target.checked;
    refresh();
  });
  for (const button of $$("#roles button")) button.addEventListener("click", () => press(button.dataset.role));
  for (const item of $$("#reels li")) item.querySelector("button").addEventListener("click", () => reel(item.dataset.who));
  $("#recogniser").addEventListener("change", (event) => {
    state.recogniser = event.target.checked;
    state.run.recogniser = state.recogniser;
    if (state.ended) readAgain("Kantha read the tape again with the recogniser's labels " + (state.recogniser ? "in." : "out."));
    else refresh();
  });
  for (const button of $$("#accuse button")) button.addEventListener("click", () => accuse(button.dataset.who));
  $("#check").addEventListener("click", () => {
    const button = $("#check");
    button.disabled = true;
    button.textContent = "Listening to both runs…";
    setTimeout(() => {
      check();
      button.disabled = false;
      button.textContent = "Run them again";
    }, 30);
  });
  document.addEventListener("keydown", (event) => {
    if (event.target.closest("input, textarea") || event.metaKey || event.ctrlKey || event.altKey) return;
    const role = { 1: "gale", 2: "vesper", 3: "lark" }[event.key];
    if (role && state.playing) press(role);
  });
}

// The play

function start() {
  const { lab } = state;
  state.run?.free();
  state.run = new Run(lab, { enrolled: [...state.enrolled], recogniser: state.recogniser });
  state.ended = false;
  state.playing = true;
  state.now = 0;
  state.script = $("#show-script").checked;
  state.startedAt = studio.playTape(lab.pcm, finish);
  document.body.dataset.state = "playing";
  $("#play").textContent = "Stop the tape";
  $("#rest").hidden = false;
  $("#verdict").hidden = true;
  $("#reveal").textContent = "";
  for (const button of $$("#roles button")) button.disabled = false;
  say("Listening. Press a button when you know who is speaking. Keys 1, 2 and 3 work too.");
  refresh();
}

function stop() {
  studio.stopTape();
  state.playing = false;
  document.body.dataset.state = "ready";
  setLights(true);
  $("#play").textContent = "Play the tape";
  $("#rest").hidden = true;
  for (const button of $$("#roles button")) button.disabled = true;
  say("Stopped. Play it again from the top whenever you like.");
  refresh();
}

/** The tape ran out: Kantha hears what is left, and the verdict opens. */
function finish() {
  const { run, lab } = state;
  state.playing = false;
  state.ended = true;
  state.now = lab.play.length;
  lab.play.parts.forEach((part) => {
    if (!run.turns.has(part.number)) run.hear(part.number);
  });
  setLights(true);
  document.body.dataset.state = "ended";
  $("#play").textContent = "Play the tape";
  $("#rest").hidden = true;
  for (const button of $$("#roles button")) button.disabled = true;
  verdict();
  refresh();
  say("The end. Now: who stopped the clock?");
}

function hearTheRest() {
  studio.stopTape();
  finish();
  $("#verdict").scrollIntoView({ behavior: "smooth", block: "center" });
}

function frame(time) {
  const { lab, run } = state;
  if (state.playing) {
    const seconds = studio.now(state.startedAt);
    state.now = Math.max(0, Math.min(lab.play.length, Math.round(seconds * lab.play.sampleRate)));
    const heardUpTo = state.now - LATENCY_SECONDS * lab.play.sampleRate;
    let changed = false;
    for (const part of lab.play.parts) {
      if (!run.turns.has(part.number) && part.start + part.length <= heardUpTo) {
        run.hear(part.number);
        changed = true;
      }
    }
    const part = lab.play.parts.find((p) => p.start <= state.now && state.now < p.start + p.length && !run.turns.has(p.number));
    state.listening = part ? part.number : null;
    setLights(!(state.now >= lab.play.dark.start && state.now < lab.play.dark.end));
    if (changed) refresh();
    state.tape.follow(state.now);
  } else {
    state.listening = null;
  }
  state.tape.draw(view(time / 1000));
  requestAnimationFrame(frame);
}

function setLights(on) {
  if (state.dark === !on) return;
  state.dark = !on;
  document.body.dataset.lights = on ? "on" : "off";
  if (!on) {
    studio.thunder();
    const stage = $("#stage");
    stage.classList.remove("flash");
    void stage.offsetWidth;
    stage.classList.add("flash");
  }
}

// Evidence

/** A button: the part playing now (or the one that just ended) is spoken by `role`. */
function press(role) {
  const { lab, run } = state;
  if (!state.playing) return;
  const parts = lab.play.parts;
  let part = parts.find((p) => p.start <= state.now && state.now < p.start + p.length);
  part ??= [...parts].reverse().find((p) => p.start + p.length <= state.now);
  part ??= parts[0];
  run.roles.set(part.number, role);
  if (run.turns.has(part.number)) run.resolve(part.number);
  const button = $(`#roles [data-role="${role}"]`);
  button.classList.remove("pressed");
  void button.offsetWidth;
  button.classList.add("pressed");
  say(`Part ${part.number + 1} is ${name(role)}, you say. Kantha believes you over its own ears.`);
  refresh();
}

function reel(who) {
  const { lab } = state;
  const item = $(`#reels li[data-who="${who}"]`);
  if (state.enrolled.has(who)) {
    state.enrolled.delete(who);
    state.run.ear.forget(who);
    state.run.enrolled.delete(who);
    item.classList.remove("enrolled");
    item.querySelector("small").textContent = "Enrol";
    if (state.ended) readAgain(`Kantha forgot ${name(who)}'s voice and read the tape again.`);
    else say(`Forgotten: ${name(who)}'s voiceprint. Parts heard from now on will not look for it.`);
    return;
  }
  try {
    state.run.enroll(who);
  } catch (problem) {
    say(`That reel could not be enrolled: ${problem.message}`);
    return;
  }
  state.enrolled.add(who);
  item.classList.add("enrolled");
  item.querySelector("small").textContent = "Enrolled";
  if (!state.playing) {
    item.classList.add("spinning");
    const source = studio.playReel(lab.reels[who]);
    source.onended = () => item.classList.remove("spinning");
  }
  if (state.ended) readAgain(`Enrolled ${name(who)}. Kantha read the whole tape again, listening for that voice.`);
  else if (state.playing) say(`Enrolled ${name(who)}. Every part Kantha hears from now on is checked for that voice.`);
  else say(`Enrolled ${name(who)}: "${lab.play.reels[who].text}" Play the tape and Kantha will listen for that voice.`);
}

/** After the play: a fresh run over the whole tape with everything known now, your buttons kept. */
function readAgain(message) {
  const old = state.run;
  const run = new Run(state.lab, { enrolled: [...state.enrolled], recogniser: state.recogniser });
  for (const [number, role] of old.roles) run.roles.set(number, role);
  state.lab.play.parts.forEach((part) => run.hear(part.number));
  old.free();
  state.run = run;
  verdict();
  refresh();
  say(message);
}

// Drawing

function name(who) {
  return state.lab.play.voices[who]?.name ?? who;
}

function shortName(who) {
  return name(who).split(" ").pop();
}

function infoOf(id) {
  return state.run.speakers.find((speaker) => speaker.id === id);
}

/** Who a speaker number is: the role a button gave it first, else the voice it matched. */
function whoIs(id) {
  const info = infoOf(id);
  return info?.role ?? info?.enrolled ?? null;
}

function speakerName(id) {
  const who = whoIs(id);
  return who ? `${shortName(who)} · ${id}` : `Speaker ${id}`;
}

function view(clock) {
  return {
    run: state.run,
    now: state.now,
    clock,
    listening: state.listening,
    script: state.script,
    mapping: state.mapping,
    speakerName,
    shortName,
  };
}

function chip(id) {
  const who = whoIs(id);
  const text = who ? `${shortName(who)} · ${id}` : `Speaker ${id}`;
  return `<span class="chip" style="--c:${speakerColour(id)}">${text}</span>`;
}

function refresh() {
  const { run } = state;
  const der = run.turns.size ? run.score() : null;
  state.mapping = new Map((der?.mapping ?? []).map(([who, hypothesis]) => [who, Number(hypothesis.slice(1))]));
  drawLog();
  drawCards();
  drawScore(der);
}

function drawLog() {
  const { run, lab } = state;
  const items = [];
  for (const part of lab.play.parts) {
    if (run.turns.has(part.number)) {
      const speakers = run.lineSpeakers(part.number);
      for (const index of part.lines) {
        const line = lab.play.lines[index];
        const id = speakers.get(index);
        items.push(
          `<li class="${line.dark ? "dark" : ""}">${id ? chip(id) : '<span class="chip none">nobody</span>'}<q>${line.text}</q></li>`,
        );
      }
    } else if (part.number === state.listening) {
      items.push('<li class="listening"><span class="chip none">listening</span><q>…</q></li>');
    }
  }
  $("#log").innerHTML = items.join("") || '<li class="empty">Nothing heard yet. Play the tape.</li>';
  const log = $("#log");
  log.scrollTop = log.scrollHeight;
}

function drawCards() {
  const { run } = state;
  for (const card of $$(".card")) {
    const ids = run.speakers.filter((speaker) => (speaker.role ?? speaker.enrolled) === card.dataset.who).map((speaker) => speaker.id);
    card.querySelector(".chips").innerHTML = ids.map(chip).join("");
    card.classList.toggle("known", ids.length > 0);
  }
  const unnamed = run.speakers.filter((speaker) => !speaker.role && !speaker.enrolled).map((speaker) => speaker.id);
  $("#unnamed").innerHTML = unnamed.length ? unnamed.map(chip).join("") : "<i>none</i>";
  const count = run.speakers.length;
  $("#voices-count").textContent =
    count === 0 ? "The cast is three." : `Kantha has met ${count} ${count === 1 ? "voice" : "voices"}. The cast is three.`;
}

function drawScore(der) {
  const rate = state.lab.play.sampleRate;
  const seconds = (samples) => `${(samples / rate).toFixed(1)} s`;
  if (!der || der.permille === null) {
    $("#der").textContent = "—";
    for (const id of ["missed", "false-alarm", "confusion"]) $(`#${id}`).textContent = "—";
    return;
  }
  $("#der").textContent = `${(der.permille / 10).toFixed(1)}%`;
  $("#der-words").textContent = `Of ${seconds(der.scored)} of speech so far, against the script, with a quarter-second collar at every change.`;
  $("#missed").textContent = seconds(der.missed);
  $("#false-alarm").textContent = seconds(der.falseAlarm);
  $("#confusion").textContent = seconds(der.confusion);
  document.body.dataset.score = der.permille <= 50 ? "good" : der.permille <= 150 ? "fair" : "poor";
}

function say(text) {
  $("#status").textContent = text;
}

// The verdict

function confession() {
  return state.lab.play.lines.findIndex((line) => line.text.startsWith("I stopped"));
}

function lineSpeaker(index) {
  const line = state.lab.play.lines[index];
  return state.run.lineSpeakers(line.part).get(index);
}

function verdict() {
  const { lab } = state;
  const index = confession();
  const id = lineSpeaker(index);
  $("#verdict").hidden = false;
  const who = id ? whoIs(id) : null;
  const same = lab.play.lines
    .map((line, other) => ({ line, other }))
    .filter(({ other }) => other !== index && lineSpeaker(other) === id)
    .map(({ line }) => `“${line.text}”`);
  let answer;
  if (!id) answer = "Kantha heard nobody in the dark. That should not happen; play it again.";
  else if (who) {
    const how = infoOf(id).role ? `the voice you marked with ${shortName(who)}'s button` : `the voice it measured from ${shortName(who)}'s reel`;
    answer = `Kantha's answer: <b>${name(who)}</b>. The voice in the dark is ${chip(id)}, ${how}.`;
  } else {
    answer = `Kantha's answer: ${chip(id)}. It cannot put a name to that voice, but it is the voice that also said ${
      same.length ? same.slice(0, 3).join(" and ") : "nothing else"
    }. Who talks like that? Or give Kantha a name: enrol a reel, and it reads the tape again.`;
  }
  $("#kantha-answer").innerHTML = answer;
}

function accuse(suspect) {
  const { lab } = state;
  const index = confession();
  const truth = lab.play.lines[index].who;
  const id = lineSpeaker(index);
  const linesOfId = lab.play.lines.filter((_, other) => lineSpeaker(other) === id);
  const kanthaRight = id && linesOfId.every((line) => line.who === truth);
  const you = suspect === truth ? "You were right." : `Not ${name(suspect)}.`;
  const kantha = kanthaRight
    ? whoIs(id) === truth
      ? `Kantha named ${name(truth)} outright.`
      : `Kantha pointed at ${name(truth)}'s voice: every line it gave that speaker is hers.`
    : `Kantha was fooled this time: the speaker it heard in the dark also said lines that are not ${name(truth)}'s.`;
  $("#reveal").innerHTML = `${you} It was <b>${name(truth)}</b>, who turned the pages and said "Nor I, sir." ${kantha} The script lane is open on the tape.`;
  $("#show-script").checked = true;
  state.script = true;
  for (const button of $$("#accuse button")) button.classList.toggle("chosen", button.dataset.who === suspect);
  refresh();
}

// Same in, same out

function check() {
  const { lab } = state;
  const rows = [];
  const began = performance.now();
  for (const [key, options, title] of [
    ["plain", {}, "Kantha's ear alone"],
    ["enrolled", { enrolled: ["gale", "lark", "vesper"] }, "All three reels enrolled"],
  ]) {
    const run = runThrough(lab, options);
    const mine = run.digest();
    const theirs = lab.box.runs[key].digest;
    const der = run.score();
    rows.push(
      `<div data-same="${mine === theirs}"><dt>${title}</dt><dd>Here <code>${mine}</code> · build machine <code>${theirs}</code> · ${
        mine === theirs ? "the same" : "DIFFERENT"
      } · DER ${(der.permille / 10).toFixed(1)}%</dd></div>`,
    );
    run.free();
  }
  const took = Math.round(performance.now() - began);
  $("#digests").innerHTML =
    rows.join("") +
    `<div><dt>Measured</dt><dd>Both runs, 50 seconds of sound each, in ${took} ms here. The build machine: ${lab.box.machine}, native.</dd></div>`;
}
