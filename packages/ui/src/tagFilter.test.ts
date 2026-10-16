// Run with `node --test packages/ui/src/tagFilter.test.ts` (no test runner is set up for the UI).
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { isActive, matchesTagFilter, TagFilterSnapshot } from './tagFilter.ts';

const any = (...tagIds: string[]) => ({ tagIds, matchAll: false });
const all = (...tagIds: string[]) => ({ tagIds, matchAll: true });

test('no tags selected is no filter', () => {
  assert.equal(isActive(any()), false);
  assert.equal(isActive(all('a')), true);
  assert.equal(matchesTagFilter([], any()), true);
  assert.equal(matchesTagFilter(['x'], all()), true);
});

test('any needs one of the tags', () => {
  assert.equal(matchesTagFilter(['b'], any('a', 'b')), true);
  assert.equal(matchesTagFilter(['c'], any('a', 'b')), false);
  assert.equal(matchesTagFilter([], any('a')), false);
});

test('all needs every tag', () => {
  assert.equal(matchesTagFilter(['a', 'b', 'c'], all('a', 'b')), true);
  assert.equal(matchesTagFilter(['a'], all('a', 'b')), false);
  assert.equal(matchesTagFilter([], all('a')), false);
});

test('a snapshot keeps rows that stopped matching until the key changes', () => {
  const snapshot = new TagFilterSnapshot();
  const rows = [
    { id: 1, tagIds: ['a'] },
    { id: 2, tagIds: [] },
  ];
  assert.deepEqual(snapshot.apply(rows, any('a'), 'k1'), [rows[0]]);
  const untagged = [{ id: 1, tagIds: [] }, rows[1]];
  assert.deepEqual(snapshot.apply(untagged, any('a'), 'k1'), [untagged[0]]);
  assert.deepEqual(snapshot.apply(untagged, any('a'), 'k2'), []);
  // A row that starts matching shows up at once.
  assert.deepEqual(snapshot.apply([{ id: 2, tagIds: ['a'] }], any('a'), 'k2'), [{ id: 2, tagIds: ['a'] }]);
});
