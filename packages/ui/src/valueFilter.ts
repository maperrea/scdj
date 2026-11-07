// The value filter of the track table: BPM, key, energy and rating limits.
import type { ValueFilterDto } from '@scdj/types';

/** Bounds of BPM, energy and rating (an unset one is `null`) and the Camelot keys to match. */
export type ValueFilterState = ValueFilterDto;

/** The filterable fields, in the order the popover shows them. */
export type ValueField = 'bpm' | 'key' | 'energy' | 'rating';

/** What a row needs to be tested against the filter. */
export interface Filterable {
  bpm: number | null;
  scBpm: number | null;
  key: string | null;
  energy: number | null;
  rating: number | null;
}

export const emptyValueFilter = (): ValueFilterState => ({
  bpmMin: null,
  bpmMax: null,
  keys: [],
  energyMin: null,
  energyMax: null,
  ratingMin: null,
  ratingMax: null,
});

/** The fields with a limit set. */
export function activeFields(filter: ValueFilterState): ValueField[] {
  const fields: ValueField[] = [];
  if (filter.bpmMin !== null || filter.bpmMax !== null) fields.push('bpm');
  if (filter.keys.length > 0) fields.push('key');
  if (filter.energyMin !== null || filter.energyMax !== null) fields.push('energy');
  if (filter.ratingMin !== null || filter.ratingMax !== null) fields.push('rating');
  return fields;
}

/** Whether the filter limits the list at all. */
export function isActive(filter: ValueFilterState): boolean {
  return activeFields(filter).length > 0;
}

/** A string that changes when the filter does (empty: no filter). */
export function filterKey(filter: ValueFilterState): string {
  if (!isActive(filter)) return '';
  const { bpmMin, bpmMax, energyMin, energyMax, ratingMin, ratingMax } = filter;
  return JSON.stringify([
    bpmMin,
    bpmMax,
    [...filter.keys].sort(),
    energyMin,
    energyMax,
    ratingMin,
    ratingMax,
  ]);
}

/** Whether `value` is within the bounds (reversed bounds are swapped); no value never is, once a bound is set. */
function within(value: number | null, a: number | null, b: number | null): boolean {
  if (a === null && b === null) return true;
  if (value === null) return false;
  const min = a !== null && b !== null ? Math.min(a, b) : a;
  const max = a !== null && b !== null ? Math.max(a, b) : b;
  return (min === null || value >= min) && (max === null || value <= max);
}

/** Whether a row passes the filter (an inactive filter passes everything), like the backend's listings. */
export function matchesValueFilter(track: Filterable, filter: ValueFilterState): boolean {
  // The effective BPM: the user's, else SoundCloud's; 0 counts as none.
  const bpm = track.bpm ?? track.scBpm;
  return (
    within(bpm || null, filter.bpmMin, filter.bpmMax) &&
    (filter.keys.length === 0 || (track.key !== null && filter.keys.includes(track.key.toUpperCase()))) &&
    within(track.energy, filter.energyMin, filter.energyMax) &&
    within(track.rating, filter.ratingMin, filter.ratingMax)
  );
}
