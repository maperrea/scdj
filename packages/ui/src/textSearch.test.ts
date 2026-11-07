// Run with `node --test packages/ui/src/textSearch.test.ts` (no test runner is set up for the UI).
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { filterByText, fold, tokenize } from './textSearch.ts';

const row = (id: number, over: Partial<Parameters<typeof filterByText>[0][number]> = {}) => ({
  id,
  title: 'Warehouse Ritual',
  artist: 'Halbton',
  genre: 'Techno',
  label: null,
  uploader: null,
  remixer: null,
  comment: null,
  tagIds: [] as string[],
  ...over,
});
const names: Record<string, string> = { t1: 'Peak time', t2: 'Dark' };
const tagName = (id: string) => names[id];
const ids = (rows: { id: number }[]) => rows.map((r) => r.id);

test('folds case and accents', () => {
  assert.equal(fold('Beyoncé ÀÉÎ'), 'beyonce aei');
  assert.deepEqual(tokenize('  Hard-Techno, 100%! '), ['hard', 'techno', '100']);
  assert.deepEqual(tokenize('- ( )'), []);
});

test('every word must start a word of the row', () => {
  const rows = [row(1), row(2, { title: 'Acid Rain', genre: 'House' })];
  assert.deepEqual(ids(filterByText(rows, 'tech', tagName)), [1]);
  assert.deepEqual(ids(filterByText(rows, 'HALBTON acid', tagName)), [2]);
  assert.deepEqual(ids(filterByText(rows, 'ech', tagName)), []);
  assert.deepEqual(ids(filterByText(rows, 'halbton zzz', tagName)), []);
});

test('a query without words keeps every row', () => {
  const rows = [row(1), row(2)];
  assert.equal(filterByText(rows, '', tagName), rows);
  assert.equal(filterByText(rows, ' - * ', tagName), rows);
});

test('splits words like the index and finds uploader and remixer', () => {
  const rows = [row(1, { artist: 'Jean-Michel Jarre', uploader: 'jarre_official', remixer: 'Dubfire' })];
  assert.deepEqual(ids(filterByText(rows, 'jea-mi', tagName)), [1]);
  assert.deepEqual(ids(filterByText(rows, 'official', tagName)), [1]);
  assert.deepEqual(ids(filterByText(rows, 'dubf', tagName)), [1]);
});

test('finds label, comment, tag names and ignores accents', () => {
  const rows = [
    row(1, { label: 'Parlophone', artist: 'Beyoncé' }),
    row(2, { comment: 'needs a crossfade', tagIds: ['t1', 'unknown'] }),
  ];
  assert.deepEqual(ids(filterByText(rows, 'parlo', tagName)), [1]);
  assert.deepEqual(ids(filterByText(rows, 'beyonce', tagName)), [1]);
  assert.deepEqual(ids(filterByText(rows, 'cross', tagName)), [2]);
  assert.deepEqual(ids(filterByText(rows, 'peak time', tagName)), [2]);
  assert.deepEqual(ids(filterByText(rows, 'dark', tagName)), []);
});
