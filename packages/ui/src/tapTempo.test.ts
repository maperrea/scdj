// Run with `node --test packages/ui/src/tapTempo.test.ts` (no test runner is set up for the UI).
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { TapTempo } from './tapTempo.ts';

/** Taps at a steady interval from `start`; returns the BPM after the last one. */
function tapSteady(tempo: TapTempo, count: number, interval: number, start = 0): number | null {
  let bpm: number | null = null;
  for (let i = 0; i < count; i++) bpm = tempo.tap(start + i * interval);
  return bpm;
}

test('no BPM before the fourth tap', () => {
  const tempo = new TapTempo();
  assert.equal(tempo.tap(0), null);
  assert.equal(tempo.tap(500), null);
  assert.equal(tempo.tap(1000), null);
  assert.equal(tempo.tap(1500), 120);
});

test('the BPM is rounded to 0.1', () => {
  // 470 ms is 127.659... BPM.
  assert.equal(tapSteady(new TapTempo(), 5, 470), 127.7);
});

test('a pause of more than 2 s starts a new series', () => {
  const tempo = new TapTempo();
  tapSteady(tempo, 5, 500);
  assert.equal(tempo.tap(10_000), null);
  assert.equal(tempo.count, 1);
  assert.equal(tapSteady(tempo, 4, 600, 10_600), 100);
});

test('a pause of exactly 2 s continues the series', () => {
  const tempo = new TapTempo();
  tempo.tap(0);
  tempo.tap(2000);
  assert.equal(tempo.count, 2);
});

test('only the last 16 taps count', () => {
  const tempo = new TapTempo();
  tapSteady(tempo, 8, 1000); // 60 BPM, then
  const bpm = tapSteady(tempo, 16, 500, 7000 + 500); // 120 BPM fills the window
  assert.equal(tempo.count, 16);
  assert.equal(bpm, 120);
});

test('a bounce (under 150 ms) is ignored', () => {
  const tempo = new TapTempo();
  tapSteady(tempo, 3, 500);
  assert.equal(tempo.tap(1050), null);
  assert.equal(tempo.count, 3);
  assert.equal(tempo.tap(1500), 120);
});

test('a BPM outside 20 to 300 is refused', () => {
  // 150 ms intervals are 400 BPM; 2000 ms (the slowest a series allows) are 30 BPM.
  assert.equal(tapSteady(new TapTempo(), 4, 150), null);
  assert.equal(tapSteady(new TapTempo(), 4, 2000), 30);
});

test('the status tells too few taps from an out-of-range BPM', () => {
  const tempo = new TapTempo();
  tapSteady(tempo, 3, 150);
  assert.equal(tempo.status, 'tooFew');
  assert.equal(tempo.rawBpm, null);
  tempo.tap(450);
  assert.equal(tempo.status, 'outOfRange');
  assert.equal(tempo.rawBpm, 400);
  tempo.reset();
  tapSteady(tempo, 4, 500);
  assert.equal(tempo.status, 'ok');
});

test('reset forgets the taps', () => {
  const tempo = new TapTempo();
  tapSteady(tempo, 4, 500);
  tempo.reset();
  assert.equal(tempo.count, 0);
  assert.equal(tempo.bpm, null);
});
