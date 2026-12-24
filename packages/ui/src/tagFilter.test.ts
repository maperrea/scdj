import { expect, test } from 'vitest';
import { isActive, matchesTagFilter } from './tagFilter';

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
  expect(isActive(any())).toBe(false);
  expect(isActive(all('a'))).toBe(true);
  expect(matchesTagFilter([], any(), subtreeOf)).toBe(true);
  expect(matchesTagFilter(['x'], all(), subtreeOf)).toBe(true);
});

test('a parent stands for its whole subtree', () => {
  expect(matchesTagFilter(['raw'], any('techno'), subtreeOf)).toBe(true);
  expect(matchesTagFilter(['techno'], any('industrial'), subtreeOf)).toBe(false);
  expect(matchesTagFilter(['acid'], any('industrial'), subtreeOf)).toBe(false);
  expect(matchesTagFilter(['opener'], any('techno'), subtreeOf)).toBe(false);
  expect(matchesTagFilter(['acid'], any('industrial', 'techno'), subtreeOf)).toBe(true);
});

test('all needs every filter tag somewhere in its subtree', () => {
  expect(matchesTagFilter(['raw', 'opener'], all('techno', 'opener'), subtreeOf)).toBe(true);
  expect(matchesTagFilter(['raw', 'opener'], all('techno', 'position'), subtreeOf)).toBe(true);
  expect(matchesTagFilter(['raw'], all('techno', 'position'), subtreeOf)).toBe(false);
  expect(matchesTagFilter(['raw'], all('techno', 'industrial'), subtreeOf)).toBe(true);
  expect(matchesTagFilter(['acid'], all('techno', 'industrial'), subtreeOf)).toBe(false);
});
