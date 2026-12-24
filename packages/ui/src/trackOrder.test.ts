import { expect, test } from 'vitest';
import { isNoopMove, mergeOrder, moveInOrder } from './trackOrder';

const DEFAULTS = ['title', 'bpm', 'key', 'energy', 'comment'];

test('an empty stored order is the default', () => {
  expect(mergeOrder([], DEFAULTS)).toEqual(DEFAULTS);
});

test('the stored order wins; unknown and repeated ids are ignored', () => {
  expect(mergeOrder(['comment', 'gone', 'title', 'bpm', 'key', 'energy', 'bpm'], DEFAULTS)).toEqual([
    'comment',
    'title',
    'bpm',
    'key',
    'energy',
  ]);
});

test('a missing id goes after its default predecessor', () => {
  expect(mergeOrder(['energy', 'key', 'title', 'comment'], DEFAULTS)).toEqual([
    'energy',
    'key',
    'title',
    'bpm',
    'comment',
  ]);
});

test('missing ids at the start and several in a row keep their default places', () => {
  expect(mergeOrder(['comment', 'energy'], DEFAULTS)).toEqual(['title', 'bpm', 'key', 'comment', 'energy']);
});

test('moving before another column, or to the end of the shown ones', () => {
  expect(moveInOrder(DEFAULTS, 'energy', 'bpm', DEFAULTS)).toEqual([
    'title',
    'energy',
    'bpm',
    'key',
    'comment',
  ]);
  expect(moveInOrder(DEFAULTS, 'title', null, ['title', 'bpm', 'key'])).toEqual([
    'bpm',
    'key',
    'title',
    'energy',
    'comment',
  ]);
});

test('drops that change nothing are no-ops', () => {
  const shown = ['title', 'bpm', 'key'];
  expect(isNoopMove(shown, 'bpm', 'bpm')).toBe(true);
  expect(isNoopMove(shown, 'bpm', 'key')).toBe(true);
  expect(isNoopMove(shown, 'key', null)).toBe(true);
  expect(isNoopMove(shown, 'bpm', 'title')).toBe(false);
  expect(isNoopMove(shown, 'title', null)).toBe(false);
});
