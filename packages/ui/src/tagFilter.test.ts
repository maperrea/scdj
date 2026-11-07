// Run with `node --test packages/ui/src/tagFilter.test.ts` (no test runner is set up for the UI).
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { isActive, matchesTagFilter, TagFilterSnapshot } from './tagFilter.ts';

const any = (...tagIds: string[]) => ({ tagIds, matchAll: false });
const all = (...tagIds: string[]) => ({ tagIds, matchAll: true });
// Techno > Industrial > Raw, Techno > Acid; Position > Opener
const tree: Record<string, string[]> = {
  techno: ['techno', 'industrial', 'raw', 'acid'],
  industrial: ['industrial', 'raw'],
  position: ['position', 'opener'],
};
const subtreeOf = (id: string) => new Set(tree[id] ?? [id]);

test('no tags selected is no filter', () => {
  assert.equal(isActive(any()), false);
  assert.equal(isActive(all('a')), true);
  assert.equal(matchesTagFilter([], any(), subtreeOf), true);
  assert.equal(matchesTagFilter(['x'], all(), subtreeOf), true);
});

test('any needs one of the tags', () => {
  assert.equal(matchesTagFilter(['b'], any('a', 'b'), subtreeOf), true);
  assert.equal(matchesTagFilter(['c'], any('a', 'b'), subtreeOf), false);
  assert.equal(matchesTagFilter([], any('a'), subtreeOf), false);
});

test('all needs every tag', () => {
  assert.equal(matchesTagFilter(['a', 'b', 'c'], all('a', 'b'), subtreeOf), true);
  assert.equal(matchesTagFilter(['a'], all('a', 'b'), subtreeOf), false);
  assert.equal(matchesTagFilter([], all('a'), subtreeOf), false);
});

test('a parent stands for its whole subtree', () => {
  assert.equal(matchesTagFilter(['raw'], any('techno'), subtreeOf), true);
  assert.equal(matchesTagFilter(['techno'], any('industrial'), subtreeOf), false);
  assert.equal(matchesTagFilter(['acid'], any('industrial'), subtreeOf), false);
  assert.equal(matchesTagFilter(['opener'], any('techno'), subtreeOf), false);
  assert.equal(matchesTagFilter(['acid'], any('industrial', 'techno'), subtreeOf), true);
});

test('all needs every filter tag somewhere in its subtree', () => {
  assert.equal(matchesTagFilter(['raw', 'opener'], all('techno', 'opener'), subtreeOf), true);
  assert.equal(matchesTagFilter(['raw', 'opener'], all('techno', 'position'), subtreeOf), true);
  assert.equal(matchesTagFilter(['raw'], all('techno', 'position'), subtreeOf), false);
  assert.equal(matchesTagFilter(['raw'], all('techno', 'industrial'), subtreeOf), true);
  assert.equal(matchesTagFilter(['acid'], all('techno', 'industrial'), subtreeOf), false);
});

test('a snapshot keeps rows that stopped matching until the key changes', () => {
  const snapshot = new TagFilterSnapshot();
  const rows = [
    { id: 1, tagIds: ['a'] },
    { id: 2, tagIds: [] },
  ];
  assert.deepEqual(snapshot.apply(rows, any('a'), 'k1', subtreeOf), [rows[0]]);
  const untagged = [{ id: 1, tagIds: [] }, rows[1]];
  assert.deepEqual(snapshot.apply(untagged, any('a'), 'k1', subtreeOf), [untagged[0]]);
  assert.deepEqual(snapshot.apply(untagged, any('a'), 'k2', subtreeOf), []);
  // A row that starts matching shows up at once.
  assert.deepEqual(snapshot.apply([{ id: 2, tagIds: ['a'] }], any('a'), 'k2', subtreeOf), [
    { id: 2, tagIds: ['a'] },
  ]);
});
