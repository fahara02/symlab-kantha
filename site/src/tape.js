// The tape: the play laid out in time, one lane for each kind of evidence, and the lane Kantha
// resolves from them. Drawn on a canvas; the lane names are HTML beside it.

export const LANES = [
  { key: "wave", label: "The tape", height: 34 },
  { key: "host", label: "Your buttons", height: 22, rank: "1st" },
  { key: "voice", label: "Voiceprints", height: 22, rank: "2nd" },
  { key: "provider", label: "Recogniser", height: 22, rank: "3rd" },
  { key: "cluster", label: "Kantha's ear", height: 22, rank: "4th" },
  { key: "who", label: "Who spoke", height: 46 },
  { key: "script", label: "The script", height: 22 },
];
const RULER = 20;
const GAP = 5;
const SPEAKER_COLOURS = ["#f2b33d", "#6cc6d9", "#ec7a8a", "#a5d46f", "#c6a0f2", "#f08a4b", "#5fd1b0", "#e6d36a", "#8fa8ff", "#ff9fd0"];
const INK = "#efe4cc";

/** The colour of a speaker number: the same number keeps its colour for the whole run. */
export function speakerColour(id) {
  return SPEAKER_COLOURS[(id - 1) % SPEAKER_COLOURS.length];
}

export class Tape {
  constructor(canvas, labels, scroller, play, pcm) {
    this.canvas = canvas;
    this.scroller = scroller;
    this.play = play;
    this.envelope = null;
    this.pcm = pcm;
    this.height = RULER + LANES.reduce((sum, lane) => sum + lane.height + GAP, 0);
    labels.replaceChildren(
      ...[{ label: "", height: RULER - GAP }, ...LANES].map((lane) => {
        const item = document.createElement("li");
        item.style.height = `${lane.height + GAP}px`;
        item.dataset.lane = lane.key ?? "";
        item.innerHTML = lane.rank ? `${lane.label}<small>${lane.rank}</small>` : lane.label;
        return item;
      }),
    );
    new ResizeObserver(() => this.resize()).observe(scroller);
    this.resize();
  }

  resize() {
    const seconds = this.play.length / this.play.sampleRate;
    const width = Math.max(this.scroller.clientWidth, Math.round(seconds * 22));
    const ratio = Math.min(window.devicePixelRatio || 1, 2);
    this.width = width;
    this.canvas.style.width = `${width}px`;
    this.canvas.style.height = `${this.height}px`;
    this.canvas.width = Math.round(width * ratio);
    this.canvas.height = Math.round(this.height * ratio);
    this.ratio = ratio;
    this.envelope = this.makeEnvelope(width);
    this.dirty = true;
  }

  makeEnvelope(width) {
    const per = this.pcm.length / width;
    const out = new Float32Array(width);
    for (let x = 0; x < width; x++) {
      let peak = 0;
      const from = Math.floor(x * per);
      const to = Math.min(this.pcm.length, Math.floor((x + 1) * per));
      for (let index = from; index < to; index += 4) peak = Math.max(peak, Math.abs(this.pcm[index]));
      out[x] = peak / 32768;
    }
    return out;
  }

  x(sample) {
    return (sample / this.play.length) * this.width;
  }

  /** Keeps the playhead in view on a narrow screen. */
  follow(sample) {
    const x = this.x(sample);
    const view = this.scroller.clientWidth;
    if (this.width <= view + 2) return;
    const left = this.scroller.scrollLeft;
    if (x < left + view * 0.15 || x > left + view * 0.7) this.scroller.scrollLeft = Math.max(0, x - view * 0.3);
  }

  lane(key) {
    let y = RULER;
    for (const lane of LANES) {
      if (lane.key === key) return { y, height: lane.height };
      y += lane.height + GAP;
    }
    throw new Error(key);
  }

  draw(view) {
    const g = this.canvas.getContext("2d");
    g.setTransform(this.ratio, 0, 0, this.ratio, 0, 0);
    g.clearRect(0, 0, this.width, this.height);
    g.font = '600 12px "Barlow Condensed", "Arial Narrow", sans-serif';
    g.textBaseline = "middle";
    this.drawDark(g);
    this.drawRuler(g, view);
    this.drawWave(g, view.now);
    for (const lane of LANES.slice(1)) this.drawLaneBed(g, lane.key);
    this.drawEvidence(g, view);
    this.drawWho(g, view);
    if (view.script) this.drawScript(g, view);
    this.drawPlayhead(g, view.now);
  }

  drawDark(g) {
    const { start, end } = this.play.dark;
    g.fillStyle = "rgba(4, 6, 14, 0.75)";
    g.fillRect(this.x(start), 0, this.x(end) - this.x(start), this.height);
    g.fillStyle = "rgba(239, 228, 204, 0.55)";
    g.fillText("lights out", this.x(start) + 4, 9);
  }

  drawRuler(g, view) {
    const rate = this.play.sampleRate;
    g.fillStyle = "rgba(239, 228, 204, 0.4)";
    for (let second = 0; second * rate < this.play.length; second++) {
      const x = this.x(second * rate);
      const tall = second % 5 === 0;
      g.fillRect(x, tall ? 12 : 15, 1, tall ? 6 : 3);
      if (tall && second > 0 && Math.abs(x - this.x(this.play.dark.start)) > 60) {
        g.fillText(`${second}s`, x + 3, 9);
      }
    }
    for (const part of this.play.parts) {
      const x = this.x(part.start);
      const width = this.x(part.start + part.length) - x;
      const heard = view.run?.turns.has(part.number);
      const listening = view.listening === part.number;
      g.fillStyle = heard ? "rgba(239, 228, 204, 0.55)" : listening ? `rgba(242, 179, 61, ${0.45 + 0.35 * Math.sin(view.clock * 8)})` : "rgba(239, 228, 204, 0.16)";
      g.fillRect(x, RULER - 3, Math.max(1, width), 2);
    }
  }

  drawWave(g, now) {
    const { y, height } = this.lane("wave");
    const middle = y + height / 2;
    const played = this.x(now);
    for (let x = 0; x < this.width; x++) {
      const h = Math.max(0.5, this.envelope[x] * height * 1.1);
      g.fillStyle = x <= played ? "rgba(239, 228, 204, 0.85)" : "rgba(239, 228, 204, 0.22)";
      g.fillRect(x, middle - h / 2, 1, h);
    }
  }

  drawLaneBed(g, key) {
    const { y, height } = this.lane(key);
    g.fillStyle = key === "who" ? "rgba(239, 228, 204, 0.07)" : "rgba(239, 228, 204, 0.035)";
    g.fillRect(0, y, this.width, height);
  }

  block(g, key, start, end, fill, text, textFill = "#14100c") {
    const { y, height } = this.lane(key);
    const x = this.x(start);
    const width = Math.max(1, this.x(end) - x);
    g.fillStyle = fill;
    g.beginPath();
    g.roundRect(x, y + 1, width, height - 2, 3);
    g.fill();
    if (text && g.measureText(text).width + 8 < width) {
      g.fillStyle = textFill;
      g.fillText(text, x + 4, y + height / 2 + 0.5);
    }
  }

  drawEvidence(g, view) {
    const run = view.run;
    if (!run) return;
    for (const [number, role] of run.roles) {
      const part = this.play.parts[number];
      this.block(g, "host", part.start, part.start + part.length, INK, view.shortName(role));
    }
    for (const [number, heard] of run.heard) {
      for (const found of heard.matches) {
        this.block(g, "voice", found.start, found.end, "#d9c48f", `${view.shortName(found.enrolled)} ${(found.score / 10).toFixed(0)}%`);
      }
      for (const turn of heard.clusters) {
        const shade = 0.25 + ((Number(turn.label.slice(1)) * 0.17) % 0.5);
        this.block(g, "cluster", turn.start, turn.end, `rgba(239, 228, 204, ${shade})`, turn.label, "#efe4cc");
      }
      if (run.recogniser) {
        for (const turn of this.play.recogniser[number].turns) {
          this.block(g, "provider", turn.start, turn.end, turn.label === "A" ? "#9b9384" : "#6f6a62", turn.label, "#14100c");
        }
      }
    }
  }

  drawWho(g, view) {
    const run = view.run;
    if (!run) return;
    for (const turn of run.allTurns()) {
      this.block(g, "who", turn.start, turn.end, speakerColour(turn.speaker), view.speakerName(turn.speaker));
    }
  }

  drawScript(g, view) {
    for (const line of this.play.lines) {
      const mapped = view.mapping.get(line.who);
      const fill = mapped ? speakerColour(mapped) : "#8a8378";
      for (const [start, end] of line.spans) this.block(g, "script", start, end, fill, view.shortName(line.who));
    }
  }

  drawPlayhead(g, now) {
    if (now <= 0) return;
    const x = this.x(now);
    g.fillStyle = "#f2b33d";
    g.fillRect(x - 1, 0, 2, this.height);
    g.beginPath();
    g.moveTo(x - 5, 0);
    g.lineTo(x + 5, 0);
    g.lineTo(x, 7);
    g.fill();
  }
}
