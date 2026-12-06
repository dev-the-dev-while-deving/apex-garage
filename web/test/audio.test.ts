// The engine worklet's safety: nothing it plays may jump suddenly or get louder than its ceiling, whatever the
// game sends it. Runs the worklet's own code with a stand-in for the browser's audio thread.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { WORKLET } from '../src/audio.ts';

const SR = 48000;

function worklet(engine: 'silent' | 'loud') {
  let Proc: any;
  new Function('sampleRate', 'AudioWorkletProcessor', 'registerProcessor', WORKLET)(
    SR, class { port: any = {}; }, (_n: string, c: any) => { Proc = c; });
  const p = new Proc();
  const send = (m: object) => p.port.onmessage({ data: m });
  // A 2x2 grid of one-cycle loops: silence, or full-scale noise (far louder than any real engine).
  const len = 256, flat = [1, 720, 2, 2, 1000, 9000, 0, 1];
  let seed = 1;
  for (let i = 0; i < 4; i++) {
    flat.push(len);
    for (let k = 0; k < 2 * len; k++) flat.push(engine === 'loud' ? ((seed = (seed * 16807) % 2147483647) / 2147483647) * 2 - 1 : 0);
  }
  send({ bank: new Float32Array(flat), profile: { redline_rpm: 7500, loudness: 3, crackle: 1, turbo: 1, spool_s: 0.2 }, volume: 1 });
  const out: number[] = [];
  const run = (sec: number, m?: object) => {
    for (let b = 0; b < Math.round(sec * SR / 128); b++) {
      if (m) send(m);
      const l = new Float32Array(128), r = new Float32Array(128);
      p.process([], [[l, r]]);
      for (let i = 0; i < 128; i++) out.push(l[i], r[i]);
    }
  };
  return { send, run, out };
}

const tyre = (o: object) => ({ squealL: 0, squealR: 0, pitch: 1150, rough: 0, kerb: 0, kerbHz: 20, dirt: 0, ...o });

/// The largest rise in level from one 10 ms window to the next, in dB, ignoring near-silence.
function worstRise(out: number[]): number {
  const win = 480 * 2; // 10 ms, both channels
  let prev = 0, worst = 0;
  for (let i = 0; i + win <= out.length; i += win) {
    let s = 0;
    for (let k = i; k < i + win; k++) s += out[k] * out[k];
    const rms = Math.sqrt(s / win);
    if (rms > 0.003) worst = Math.max(worst, 20 * Math.log10(rms / Math.max(prev, 0.003)));
    prev = rms;
  }
  return worst;
}

test('nothing ever goes above the ceiling, even with a deafening engine and every effect at once', () => {
  const w = worklet('loud');
  w.run(1, { rpm: 8000, throttle: 1, on: true, speed: 90, tyre: tyre({ squealL: 1, squealR: 1, kerb: 1, dirt: 1, rough: 1 }) });
  for (let i = 0; i < 10; i++) { w.send({ shift: 1 }); w.run(0.1, { rpm: 8000, throttle: i % 2, on: true, speed: 90 }); }
  const peak = w.out.reduce((m, x) => Math.max(m, Math.abs(x)), 0);
  assert.ok(peak <= 0.32, `peak ${peak}`);
});

test('a squeal, a kerb, gravel and a gear change all swell in rather than jump', () => {
  const w = worklet('silent');
  w.run(0.3, { on: true, speed: 30, tyre: tyre({}) });
  w.run(1, { on: true, speed: 30, tyre: tyre({ squealL: 1, squealR: 1 }) });
  w.run(0.5, { on: true, speed: 30, tyre: tyre({}) });
  w.run(1, { on: true, speed: 30, tyre: tyre({ kerb: 1, kerbHz: 30 }) });
  w.run(1, { on: true, speed: 30, tyre: tyre({ dirt: 1 }) });
  w.run(0.5, { on: true, speed: 30, tyre: tyre({}) });
  w.send({ shift: 1 });
  w.run(0.5, { on: true, speed: 30, tyre: tyre({}) });
  // Each 10 ms may be at most 10 dB louder than the 10 ms before. A swell, or the natural flutter of a low
  // rumble, is a few dB per step; the instant gear click this replaced jumped 17.5 dB.
  assert.ok(worstRise(w.out) < 10, `rise ${worstRise(w.out).toFixed(1)} dB`);
});

test('a full squeal is clearly heard but sits well under the engine', () => {
  const w = worklet('silent');
  w.run(2, { on: true, speed: 0, tyre: tyre({ squealL: 1, squealR: 1, rough: 0.5 }) });
  const tail = w.out.slice(SR * 2);
  const rms = Math.sqrt(tail.reduce((s, x) => s + x * x, 0) / tail.length);
  // About -28 dBFS, against about -19 dBFS for an engine at full throttle.
  assert.ok(rms > 0.02 && rms < 0.06, `rms ${rms}`);
});
