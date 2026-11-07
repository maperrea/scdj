// Run with `node --test packages/ui/src/filterSnapshot.test.ts` (no test runner is set up for the UI).
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { FilterSnapshot } from './filterSnapshot.ts';

type Row = { id: number; v: number };
const big = (r: Row) => r.v > 5;

test('an inactive filter passes everything', () => {
  const snapshot = new FilterSnapshot();
  const rows = [{ id: 1, v: 1 }];
  assert.equal(snapshot.apply(rows, false, 'k', big), rows);
});

test('rows that stopped matching stay until the key changes', () => {
  const snapshot = new FilterSnapshot();
  const rows = [
    { id: 1, v: 9 },
    { id: 2, v: 1 },
  ];
  assert.deepEqual(snapshot.apply(rows, true, 'k1', big), [rows[0]]);
  const edited = [{ id: 1, v: 2 }, rows[1]];
  assert.deepEqual(snapshot.apply(edited, true, 'k1', big), [edited[0]]);
  assert.deepEqual(snapshot.apply(edited, true, 'k2', big), []);
  // A row that starts matching shows up at once.
  assert.deepEqual(snapshot.apply([{ id: 2, v: 8 }], true, 'k2', big), [{ id: 2, v: 8 }]);
});

test('turning the filter off forgets the snapshot', () => {
  const snapshot = new FilterSnapshot();
  snapshot.apply([{ id: 1, v: 9 }], true, 'k', big);
  snapshot.apply([{ id: 1, v: 9 }], false, '', big);
  assert.deepEqual(snapshot.apply([{ id: 1, v: 1 }], true, 'k', big), []);
});
