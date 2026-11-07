// Run with `node --test packages/ui/src/valueFilter.test.ts` (no test runner is set up for the UI).
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { activeFields, emptyValueFilter, filterKey, isActive, matchesValueFilter } from './valueFilter.ts';

const filter = (over: Partial<ReturnType<typeof emptyValueFilter>>) => ({ ...emptyValueFilter(), ...over });
const track = (over: Partial<Parameters<typeof matchesValueFilter>[0]> = {}) => ({
  bpm: 128,
  scBpm: null,
  key: '8A',
  energy: 6,
  rating: 3,
  ...over,
});

test('an empty filter is no filter and passes everything', () => {
  const f = emptyValueFilter();
  assert.equal(isActive(f), false);
  assert.equal(filterKey(f), '');
  assert.deepEqual(activeFields(f), []);
  assert.equal(matchesValueFilter(track({ bpm: null, key: null, energy: null, rating: null }), f), true);
});

test('lists the fields with a limit and keys them', () => {
  const f = filter({ bpmMax: 130, keys: ['8A'], ratingMin: 2 });
  assert.deepEqual(activeFields(f), ['bpm', 'key', 'rating']);
  assert.equal(isActive(f), true);
  assert.notEqual(filterKey(f), '');
  assert.equal(filterKey(filter({ keys: ['8A', '1B'] })), filterKey(filter({ keys: ['1B', '8A'] })));
  assert.notEqual(filterKey(filter({ bpmMin: 120 })), filterKey(filter({ bpmMax: 120 })));
});

test('BPM uses the user value, else SoundCloud, and bounds are inclusive', () => {
  const f = filter({ bpmMin: 120, bpmMax: 130 });
  assert.equal(matchesValueFilter(track({ bpm: 120 }), f), true);
  assert.equal(matchesValueFilter(track({ bpm: 130 }), f), true);
  assert.equal(matchesValueFilter(track({ bpm: 131 }), f), false);
  assert.equal(matchesValueFilter(track({ bpm: null, scBpm: 125 }), f), true);
  assert.equal(matchesValueFilter(track({ bpm: 140, scBpm: 125 }), f), false);
  assert.equal(matchesValueFilter(track({ bpm: null, scBpm: null }), f), false);
  assert.equal(matchesValueFilter(track({ bpm: 0, scBpm: null }), filter({ bpmMin: 0 })), false);
  assert.equal(matchesValueFilter(track({ bpm: 125 }), filter({ bpmMin: 130, bpmMax: 120 })), true);
});

test('keys match any of the chosen ones', () => {
  const f = filter({ keys: ['8A', '12B'] });
  assert.equal(matchesValueFilter(track({ key: '8A' }), f), true);
  assert.equal(matchesValueFilter(track({ key: '12B' }), f), true);
  assert.equal(matchesValueFilter(track({ key: '3A' }), f), false);
  assert.equal(matchesValueFilter(track({ key: null }), f), false);
});

test('energy and rating bounds exclude rows without a value', () => {
  assert.equal(matchesValueFilter(track({ energy: 7 }), filter({ energyMin: 7 })), true);
  assert.equal(matchesValueFilter(track({ energy: 6 }), filter({ energyMin: 7 })), false);
  assert.equal(matchesValueFilter(track({ energy: null }), filter({ energyMax: 10 })), false);
  assert.equal(matchesValueFilter(track({ rating: 3 }), filter({ ratingMin: 2, ratingMax: 4 })), true);
  assert.equal(matchesValueFilter(track({ rating: 5 }), filter({ ratingMin: 2, ratingMax: 4 })), false);
  assert.equal(matchesValueFilter(track({ rating: null }), filter({ ratingMin: 1 })), false);
});

test('every limit has to hold', () => {
  const f = filter({ bpmMin: 120, keys: ['8A'], energyMax: 5 });
  assert.equal(matchesValueFilter(track({ energy: 6 }), f), false);
  assert.equal(matchesValueFilter(track({ energy: 5 }), f), true);
});
