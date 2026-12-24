import { expect, test } from 'vitest';
import { fold, type Searchable, textMatcher, tokenize } from './textSearch';

const row = (id: number, over: Partial<Searchable> = {}) => ({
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
const search = (rows: (Searchable & { id: number })[], query: string) =>
  rows.filter(textMatcher(query, tagName)).map((r) => r.id);

test('folds case and accents', () => {
  expect(fold('Beyoncé ÀÉÎ')).toBe('beyonce aei');
  expect(tokenize('  Hard-Techno, 100%! ')).toEqual(['hard', 'techno', '100']);
  expect(tokenize('- ( )')).toEqual([]);
});

test('every word must start a word of the row', () => {
  const rows = [row(1), row(2, { title: 'Acid Rain', genre: 'House' })];
  expect(search(rows, 'tech')).toEqual([1]);
  expect(search(rows, 'HALBTON acid')).toEqual([2]);
  expect(search(rows, 'ech')).toEqual([]);
  expect(search(rows, 'halbton zzz')).toEqual([]);
});

test('a query without words keeps every row', () => {
  const rows = [row(1), row(2)];
  expect(search(rows, '')).toEqual([1, 2]);
  expect(search(rows, ' - * ')).toEqual([1, 2]);
});

test('splits words like the index and finds uploader and remixer', () => {
  const rows = [row(1, { artist: 'Jean-Michel Jarre', uploader: 'jarre_official', remixer: 'Dubfire' })];
  expect(search(rows, 'jea-mi')).toEqual([1]);
  expect(search(rows, 'official')).toEqual([1]);
  expect(search(rows, 'dubf')).toEqual([1]);
});

test('finds label, comment, tag names and ignores accents', () => {
  const rows = [
    row(1, { label: 'Parlophone', artist: 'Beyoncé' }),
    row(2, { comment: 'needs a crossfade', tagIds: ['t1', 'unknown'] }),
  ];
  expect(search(rows, 'parlo')).toEqual([1]);
  expect(search(rows, 'beyonce')).toEqual([1]);
  expect(search(rows, 'cross')).toEqual([2]);
  expect(search(rows, 'peak time')).toEqual([2]);
  expect(search(rows, 'dark')).toEqual([]);
});
