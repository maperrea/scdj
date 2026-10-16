// Run with `node --test packages/ui/src/trackOrder.test.ts` (no test runner is set up for the UI).
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { isNoopMove, mergeOrder, moveInOrder } from './trackOrder.ts';

const DEFAULTS = ['title', 'bpm', 'key', 'energy', 'comment'];

test('an empty stored order is the default', () => {
  assert.deepEqual(mergeOrder([], DEFAULTS), DEFAULTS);
});

test('the stored order wins; unknown and repeated ids are ignored', () => {
  assert.deepEqual(mergeOrder(['comment', 'gone', 'title', 'bpm', 'key', 'energy', 'bpm'], DEFAULTS), [
    'comment',
    'title',
    'bpm',
    'key',
    'energy',
  ]);
});

test('a missing id goes after its default predecessor', () => {
  assert.deepEqual(mergeOrder(['energy', 'key', 'title', 'comment'], DEFAULTS), [
    'energy',
    'key',
    'title',
    'bpm',
    'comment',
  ]);
});

test('missing ids at the start and several in a row keep their default places', () => {
  assert.deepEqual(mergeOrder(['comment', 'energy'], DEFAULTS), ['title', 'bpm', 'key', 'comment', 'energy']);
});

test('moving before another column, or to the end of the shown ones', () => {
  assert.deepEqual(moveInOrder(DEFAULTS, 'energy', 'bpm', DEFAULTS), [
    'title',
    'energy',
    'bpm',
    'key',
    'comment',
  ]);
  assert.deepEqual(moveInOrder(DEFAULTS, 'title', null, ['title', 'bpm', 'key']), [
    'bpm',
    'key',
    'title',
    'energy',
    'comment',
  ]);
});

test('drops that change nothing are no-ops', () => {
  const shown = ['title', 'bpm', 'key'];
  assert.equal(isNoopMove(shown, 'bpm', 'bpm'), true);
  assert.equal(isNoopMove(shown, 'bpm', 'key'), true);
  assert.equal(isNoopMove(shown, 'key', null), true);
  assert.equal(isNoopMove(shown, 'bpm', 'title'), false);
  assert.equal(isNoopMove(shown, 'title', null), false);
});
