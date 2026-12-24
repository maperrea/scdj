import { expect, test } from 'vitest';
import { FilterSnapshot } from './filterSnapshot';

type Row = { id: number; v: number };
const big = (r: Row) => r.v > 5;

test('an inactive filter passes everything', () => {
  const snapshot = new FilterSnapshot();
  const rows = [{ id: 1, v: 1 }];
  expect(snapshot.apply(rows, false, 'k', big)).toBe(rows);
});

test('rows that stopped matching stay until the key changes', () => {
  const snapshot = new FilterSnapshot();
  const rows = [
    { id: 1, v: 9 },
    { id: 2, v: 1 },
  ];
  expect(snapshot.apply(rows, true, 'k1', big)).toEqual([rows[0]]);
  const edited = [{ id: 1, v: 2 }, rows[1]];
  expect(snapshot.apply(edited, true, 'k1', big)).toEqual([edited[0]]);
  expect(snapshot.apply(edited, true, 'k2', big)).toEqual([]);
  // A row that starts matching shows up at once.
  expect(snapshot.apply([{ id: 2, v: 8 }], true, 'k2', big)).toEqual([{ id: 2, v: 8 }]);
});

test('turning the filter off forgets the snapshot', () => {
  const snapshot = new FilterSnapshot();
  snapshot.apply([{ id: 1, v: 9 }], true, 'k', big);
  snapshot.apply([{ id: 1, v: 9 }], false, '', big);
  expect(snapshot.apply([{ id: 1, v: 1 }], true, 'k', big)).toEqual([]);
});
