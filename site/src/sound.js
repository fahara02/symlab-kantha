// The studio's sound: the tape (the same samples Kantha hears), the audition reels, and the
// weather. Rain and thunder are made here from noise for the room only; Kantha never hears them.

const RATE = 16_000;

export class Studio {
  constructor() {
    this.context = null;
    this.effects = true;
    this.tape = null;
    this.rain = null;
  }

  /** The audio context, made on the first click (browsers want a gesture). */
  wake() {
    if (!this.context) this.context = new AudioContext();
    if (this.context.state === "suspended") this.context.resume();
    return this.context;
  }

  /** A buffer of 16-bit samples. */
  buffer(pcm) {
    const context = this.wake();
    const buffer = context.createBuffer(1, pcm.length, RATE);
    const channel = buffer.getChannelData(0);
    for (let index = 0; index < pcm.length; index++) channel[index] = pcm[index] / 32768;
    return buffer;
  }

  /** Plays the tape from the start; returns the context time it starts at. */
  playTape(pcm, onEnded) {
    this.stopTape();
    const context = this.wake();
    this.tapeBuffer ??= this.buffer(pcm);
    const source = context.createBufferSource();
    source.buffer = this.tapeBuffer;
    const gain = context.createGain();
    gain.gain.value = 0.9;
    source.connect(gain).connect(context.destination);
    const at = context.currentTime + 0.15;
    source.start(at);
    source.onended = () => {
      if (this.tape === source) {
        this.tape = null;
        onEnded();
      }
    };
    this.tape = source;
    this.startRain();
    return at;
  }

  stopTape() {
    const source = this.tape;
    this.tape = null;
    if (source) source.stop();
    this.stopRain();
  }

  /** Seconds since the tape started, by the audio clock. */
  now(startedAt) {
    return this.context ? this.context.currentTime - startedAt : 0;
  }

  /** Plays an audition reel. */
  playReel(pcm) {
    const context = this.wake();
    const source = context.createBufferSource();
    source.buffer = this.buffer(pcm);
    source.connect(context.destination);
    source.start();
    return source;
  }

  /** Soft rain on the window: filtered noise, quiet. */
  startRain() {
    if (!this.effects || this.rain) return;
    const context = this.wake();
    const noise = context.createBufferSource();
    noise.buffer = this.noise(4);
    noise.loop = true;
    const filter = context.createBiquadFilter();
    filter.type = "bandpass";
    filter.frequency.value = 2400;
    filter.Q.value = 0.6;
    const gain = context.createGain();
    gain.gain.setValueAtTime(0, context.currentTime);
    gain.gain.linearRampToValueAtTime(0.035, context.currentTime + 2);
    noise.connect(filter).connect(gain).connect(context.destination);
    noise.start();
    this.rain = { noise, gain };
  }

  stopRain() {
    if (!this.rain) return;
    const { noise, gain } = this.rain;
    const context = this.context;
    gain.gain.cancelScheduledValues(context.currentTime);
    gain.gain.setTargetAtTime(0, context.currentTime, 0.3);
    noise.stop(context.currentTime + 1.5);
    this.rain = null;
  }

  /** The lights go: a click, then thunder rolling in. */
  thunder() {
    if (!this.effects || !this.context) return;
    const context = this.context;
    const at = context.currentTime;
    const crack = context.createBufferSource();
    crack.buffer = this.noise(5);
    const filter = context.createBiquadFilter();
    filter.type = "lowpass";
    filter.frequency.setValueAtTime(1800, at);
    filter.frequency.exponentialRampToValueAtTime(140, at + 3.5);
    const gain = context.createGain();
    gain.gain.setValueAtTime(0, at);
    gain.gain.linearRampToValueAtTime(0.5, at + 0.05);
    gain.gain.exponentialRampToValueAtTime(0.18, at + 0.6);
    gain.gain.linearRampToValueAtTime(0.3, at + 1.1);
    gain.gain.exponentialRampToValueAtTime(0.001, at + 4.5);
    crack.connect(filter).connect(gain).connect(context.destination);
    crack.start(at);
    crack.stop(at + 5);
  }

  /** Seconds of white noise from a fixed seed, so the room sounds the same every time. */
  noise(seconds) {
    const context = this.wake();
    const length = Math.round(context.sampleRate * seconds);
    const buffer = context.createBuffer(1, length, context.sampleRate);
    const channel = buffer.getChannelData(0);
    let seed = 0x2545f491;
    for (let index = 0; index < length; index++) {
      seed ^= seed << 13;
      seed ^= seed >>> 17;
      seed ^= seed << 5;
      channel[index] = ((seed >>> 0) / 4294967296) * 2 - 1;
    }
    return buffer;
  }
}
