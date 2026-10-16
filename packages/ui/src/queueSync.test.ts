// Run with `node --test packages/ui/src/queueSync.test.ts`.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { syncedIndex } from './queueSync.ts';

const A = 1,
  B = 2,
  C = 3,
  D = 4,
  E = 5;

test('syncing again and again keeps the index', () => {
  let ids = [A, B, C, D, E];
  let index = 2;
  for (let i = 0; i < 5; i++) index = syncedIndex(ids, index, C, ids);
  assert.equal(index, 2);
  ids = [C, A, B, D, E];
  index = syncedIndex([A, B, C, D, E], 2, C, ids);
  assert.equal(index, 0);
  for (let i = 0; i < 5; i++) index = syncedIndex(ids, index, C, ids);
  assert.equal(index, 0);
});

test('removing A and C while C plays makes D next', () => {
  const index = syncedIndex([A, B, C, D, E], 2, C, [B, D, E]);
  assert.equal(index, 0); // next is [1] = D
});

test('the playing track moved by a reorder keeps playing', () => {
  assert.equal(syncedIndex([A, B, C, D, E], 2, C, [A, C, B, D, E]), 1);
  assert.equal(syncedIndex([A, B, C, D, E], 2, C, [C, A, B, D, E]), 0);
});

test('nothing after the removed track is left: the queue ends', () => {
  assert.equal(syncedIndex([A, B, C], 2, C, [A, B]), 1);
  assert.equal(syncedIndex([A, B, C], 2, C, []), -1);
});
