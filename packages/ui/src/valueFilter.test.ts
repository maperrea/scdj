import { expect, test } from 'vitest';
import { activeFields, emptyValueFilter, filterKey, isActive, matchesValueFilter } from './valueFilter';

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
  expect(isActive(f)).toBe(false);
  expect(filterKey(f)).toBe('');
  expect(activeFields(f)).toEqual([]);
  expect(matchesValueFilter(track({ bpm: null, key: null, energy: null, rating: null }), f)).toBe(true);
});

test('lists the fields with a limit and keys them', () => {
  const f = filter({ bpmMax: 130, keys: ['8A'], ratingMin: 2 });
  expect(activeFields(f)).toEqual(['bpm', 'key', 'rating']);
  expect(isActive(f)).toBe(true);
  expect(filterKey(f)).not.toBe('');
  expect(filterKey(filter({ keys: ['8A', '1B'] }))).toBe(filterKey(filter({ keys: ['1B', '8A'] })));
  expect(filterKey(filter({ bpmMin: 120 }))).not.toBe(filterKey(filter({ bpmMax: 120 })));
});

test('BPM uses the user value, else SoundCloud, and bounds are inclusive', () => {
  const f = filter({ bpmMin: 120, bpmMax: 130 });
  expect(matchesValueFilter(track({ bpm: 120 }), f)).toBe(true);
  expect(matchesValueFilter(track({ bpm: 130 }), f)).toBe(true);
  expect(matchesValueFilter(track({ bpm: 131 }), f)).toBe(false);
  expect(matchesValueFilter(track({ bpm: null, scBpm: 125 }), f)).toBe(true);
  expect(matchesValueFilter(track({ bpm: 140, scBpm: 125 }), f)).toBe(false);
  expect(matchesValueFilter(track({ bpm: null, scBpm: null }), f)).toBe(false);
  expect(matchesValueFilter(track({ bpm: 0, scBpm: null }), filter({ bpmMin: 0 }))).toBe(false);
  expect(matchesValueFilter(track({ bpm: 125 }), filter({ bpmMin: 130, bpmMax: 120 }))).toBe(true);
});

test('keys match any of the chosen ones', () => {
  const f = filter({ keys: ['8A', '12B'] });
  expect(matchesValueFilter(track({ key: '8A' }), f)).toBe(true);
  expect(matchesValueFilter(track({ key: '12B' }), f)).toBe(true);
  expect(matchesValueFilter(track({ key: '3A' }), f)).toBe(false);
  expect(matchesValueFilter(track({ key: null }), f)).toBe(false);
});

test('energy and rating bounds exclude rows without a value', () => {
  expect(matchesValueFilter(track({ energy: 7 }), filter({ energyMin: 7 }))).toBe(true);
  expect(matchesValueFilter(track({ energy: 6 }), filter({ energyMin: 7 }))).toBe(false);
  expect(matchesValueFilter(track({ energy: null }), filter({ energyMax: 10 }))).toBe(false);
  expect(matchesValueFilter(track({ rating: 3 }), filter({ ratingMin: 2, ratingMax: 4 }))).toBe(true);
  expect(matchesValueFilter(track({ rating: 5 }), filter({ ratingMin: 2, ratingMax: 4 }))).toBe(false);
  expect(matchesValueFilter(track({ rating: null }), filter({ ratingMin: 1 }))).toBe(false);
});

test('every limit has to hold', () => {
  const f = filter({ bpmMin: 120, keys: ['8A'], energyMax: 5 });
  expect(matchesValueFilter(track({ energy: 6 }), f)).toBe(false);
  expect(matchesValueFilter(track({ energy: 5 }), f)).toBe(true);
});
