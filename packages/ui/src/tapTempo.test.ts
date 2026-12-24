import { expect, test } from 'vitest';
import { TapTempo } from './tapTempo';

/** Taps at a steady interval from `start`; returns the BPM after the last one. */
function tapSteady(tempo: TapTempo, count: number, interval: number, start = 0): number | null {
  let bpm: number | null = null;
  for (let i = 0; i < count; i++) bpm = tempo.tap(start + i * interval);
  return bpm;
}

test('no BPM before the fourth tap', () => {
  const tempo = new TapTempo();
  expect(tempo.tap(0)).toBe(null);
  expect(tempo.tap(500)).toBe(null);
  expect(tempo.tap(1000)).toBe(null);
  expect(tempo.tap(1500)).toBe(120);
});

test('the BPM is rounded to 0.1', () => {
  // 470 ms is 127.659... BPM.
  expect(tapSteady(new TapTempo(), 5, 470)).toBe(127.7);
});

test('a pause of more than 2 s starts a new series', () => {
  const tempo = new TapTempo();
  tapSteady(tempo, 5, 500);
  expect(tempo.tap(10_000)).toBe(null);
  expect(tempo.count).toBe(1);
  expect(tapSteady(tempo, 4, 600, 10_600)).toBe(100);
});

test('a pause of exactly 2 s continues the series', () => {
  const tempo = new TapTempo();
  tempo.tap(0);
  tempo.tap(2000);
  expect(tempo.count).toBe(2);
});

test('only the last 16 taps count', () => {
  const tempo = new TapTempo();
  tapSteady(tempo, 8, 1000); // 60 BPM, then
  const bpm = tapSteady(tempo, 16, 500, 7000 + 500); // 120 BPM fills the window
  expect(tempo.count).toBe(16);
  expect(bpm).toBe(120);
});

test('a bounce (under 150 ms) is ignored', () => {
  const tempo = new TapTempo();
  tapSteady(tempo, 3, 500);
  expect(tempo.tap(1050)).toBe(null);
  expect(tempo.count).toBe(3);
  expect(tempo.tap(1500)).toBe(120);
});

test('a BPM outside 20 to 300 is refused', () => {
  // 150 ms intervals are 400 BPM; 2000 ms (the slowest a series allows) are 30 BPM.
  expect(tapSteady(new TapTempo(), 4, 150)).toBe(null);
  expect(tapSteady(new TapTempo(), 4, 2000)).toBe(30);
});

test('the status tells too few taps from an out-of-range BPM', () => {
  const tempo = new TapTempo();
  tapSteady(tempo, 3, 150);
  expect(tempo.status).toBe('tooFew');
  expect(tempo.rawBpm).toBe(null);
  tempo.tap(450);
  expect(tempo.status).toBe('outOfRange');
  expect(tempo.rawBpm).toBe(400);
  tempo.reset();
  tapSteady(tempo, 4, 500);
  expect(tempo.status).toBe('ok');
});

test('reset forgets the taps', () => {
  const tempo = new TapTempo();
  tapSteady(tempo, 4, 500);
  tempo.reset();
  expect(tempo.count).toBe(0);
  expect(tempo.bpm).toBe(null);
});
