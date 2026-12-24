import { expect, test } from 'vitest';
import { syncedIndex } from './queueSync';

const A = 1,
  B = 2,
  C = 3,
  D = 4,
  E = 5;

test('syncing again and again keeps the index', () => {
  let ids = [A, B, C, D, E];
  let index = 2;
  for (let i = 0; i < 5; i++) index = syncedIndex(ids, index, C, ids);
  expect(index).toBe(2);
  ids = [C, A, B, D, E];
  index = syncedIndex([A, B, C, D, E], 2, C, ids);
  expect(index).toBe(0);
  for (let i = 0; i < 5; i++) index = syncedIndex(ids, index, C, ids);
  expect(index).toBe(0);
});

test('removing A and C while C plays makes D next', () => {
  const index = syncedIndex([A, B, C, D, E], 2, C, [B, D, E]);
  expect(index).toBe(0); // next is [1] = D
});

test('the playing track moved by a reorder keeps playing', () => {
  expect(syncedIndex([A, B, C, D, E], 2, C, [A, C, B, D, E])).toBe(1);
  expect(syncedIndex([A, B, C, D, E], 2, C, [C, A, B, D, E])).toBe(0);
});

test('nothing after the removed track is left: the queue ends', () => {
  expect(syncedIndex([A, B, C], 2, C, [A, B])).toBe(1);
  expect(syncedIndex([A, B, C], 2, C, [])).toBe(-1);
});
