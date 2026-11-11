// Run with `node --test packages/ui/src/exportFolder.test.ts` (no test runner is set up for the UI).
import assert from 'node:assert/strict';
import { test } from 'node:test';
import type { TrackRow } from '@scdj/types';
import { canSaveFile } from './downloadAll.ts';
import { exportLines, planExport as plan } from './exportFolder.ts';

const planExport = (list: (TrackRow | null)[]) => plan(list, canSaveFile);

function track(id: number, over: Partial<TrackRow> = {}): TrackRow {
  return {
    id,
    unavailable: false,
    downloadable: false,
    playability: 'playable',
    localFile: null,
    ...over,
  } as TrackRow;
}

const file = (source: string) => ({ format: 'm4a', lossless: false, source });

test('sorts tracks into saved, to download first and unsaveable, in list order', () => {
  const list = [
    track(1),
    track(2, { localFile: file('soundcloud-download') }),
    track(3, { playability: 'drm' }),
    null,
    track(4, { localFile: file('soundcloud-stream'), downloadable: true }),
    track(5, { unavailable: true }),
    track(6, { downloadable: true, playability: 'preview' }),
    track(7, { playability: 'preview' }),
  ];
  const plan = planExport(list);
  assert.deepEqual(plan.ids, [1, 2, 4, 6]);
  assert.equal(plan.local, 2); // 2, and 4 (a stream copy is copied as it is)
  assert.equal(plan.toDownload, 2); // 1 and 6
  assert.equal(plan.unsaveable, 3); // 3, 5 and 7
});

test('repeats count once and an empty list plans nothing', () => {
  const plan = planExport([track(1), track(1), track(2, { localFile: file('local') }), track(2)]);
  assert.deepEqual(plan.ids, [1, 2]);
  assert.deepEqual(planExport([null]), { ids: [], local: 0, toDownload: 0, unsaveable: 0 });
});

test('a saved file of any source is exported even if the track is unavailable now', () => {
  const plan = planExport([track(1, { unavailable: true, localFile: file('soundcloud-stream') })]);
  assert.deepEqual(plan.ids, [1]);
});

test('describes the plan, leaving out parts with none', () => {
  assert.deepEqual(exportLines({ local: 120, toDownload: 15, unsaveable: 5 }), [
    '120 already saved, copied',
    '15 downloaded first (to the download folder)',
    "5 can't be saved (skipped)",
  ]);
  assert.deepEqual(exportLines({ local: 0, toDownload: 1, unsaveable: 0 }), [
    '1 downloaded first (to the download folder)',
  ]);
});
