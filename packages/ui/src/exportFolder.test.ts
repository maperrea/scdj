import { expect, test } from 'vitest';
import type { TrackRow } from '@scdj/types';
import { canSaveFile } from './downloadAll';
import { exportLines, planExport as plan } from './exportFolder';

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
  expect(plan.ids).toEqual([1, 2, 4, 6]);
  expect(plan.local).toBe(2); // 2, and 4 (a stream copy is copied as it is)
  expect(plan.toDownload).toBe(2); // 1 and 6
  expect(plan.unsaveable).toBe(3); // 3, 5 and 7
});

test('repeats count once and an empty list plans nothing', () => {
  const plan = planExport([track(1), track(1), track(2, { localFile: file('local') }), track(2)]);
  expect(plan.ids).toEqual([1, 2]);
  expect(planExport([null])).toEqual({ ids: [], local: 0, toDownload: 0, unsaveable: 0 });
});

test('a saved file of any source is exported even if the track is unavailable now', () => {
  const plan = planExport([track(1, { unavailable: true, localFile: file('soundcloud-stream') })]);
  expect(plan.ids).toEqual([1]);
});

test('describes the plan, leaving out parts with none', () => {
  expect(exportLines({ local: 120, toDownload: 15, unsaveable: 5 })).toEqual([
    '120 already saved, copied',
    '15 downloaded first (to the download folder)',
    "5 can't be saved (skipped)",
  ]);
  expect(exportLines({ local: 0, toDownload: 1, unsaveable: 0 })).toEqual([
    '1 downloaded first (to the download folder)',
  ]);
});
