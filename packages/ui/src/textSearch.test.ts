import { expect, test } from 'vitest';
import { filterByText, fold, tokenize } from './textSearch';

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
  expect(fold('Beyoncé ÀÉÎ')).toBe('beyonce aei');
  expect(tokenize('  Hard-Techno, 100%! ')).toEqual(['hard', 'techno', '100']);
  expect(tokenize('- ( )')).toEqual([]);
});

test('every word must start a word of the row', () => {
  const rows = [row(1), row(2, { title: 'Acid Rain', genre: 'House' })];
  expect(ids(filterByText(rows, 'tech', tagName))).toEqual([1]);
  expect(ids(filterByText(rows, 'HALBTON acid', tagName))).toEqual([2]);
  expect(ids(filterByText(rows, 'ech', tagName))).toEqual([]);
  expect(ids(filterByText(rows, 'halbton zzz', tagName))).toEqual([]);
});

test('a query without words keeps every row', () => {
  const rows = [row(1), row(2)];
  expect(filterByText(rows, '', tagName)).toBe(rows);
  expect(filterByText(rows, ' - * ', tagName)).toBe(rows);
});

test('splits words like the index and finds uploader and remixer', () => {
  const rows = [row(1, { artist: 'Jean-Michel Jarre', uploader: 'jarre_official', remixer: 'Dubfire' })];
  expect(ids(filterByText(rows, 'jea-mi', tagName))).toEqual([1]);
  expect(ids(filterByText(rows, 'official', tagName))).toEqual([1]);
  expect(ids(filterByText(rows, 'dubf', tagName))).toEqual([1]);
});

test('finds label, comment, tag names and ignores accents', () => {
  const rows = [
    row(1, { label: 'Parlophone', artist: 'Beyoncé' }),
    row(2, { comment: 'needs a crossfade', tagIds: ['t1', 'unknown'] }),
  ];
  expect(ids(filterByText(rows, 'parlo', tagName))).toEqual([1]);
  expect(ids(filterByText(rows, 'beyonce', tagName))).toEqual([1]);
  expect(ids(filterByText(rows, 'cross', tagName))).toEqual([2]);
  expect(ids(filterByText(rows, 'peak time', tagName))).toEqual([2]);
  expect(ids(filterByText(rows, 'dark', tagName))).toEqual([]);
});
