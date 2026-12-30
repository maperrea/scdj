import { expect, test } from 'vitest';
import type { TrackRow } from '@scdj/types';
import { planDownloads, planExport, skippedText } from './downloadAll';

function track(id: number, over: Partial<TrackRow> = {}): TrackRow {
  return {
    id,
    unavailable: false,
    downloadable: false,
    playability: 'full',
    localFile: null,
    ...over,
  } as TrackRow;
}

const file = (source: string) => ({ format: 'm4a', lossless: false, source });

test('a download sorts tracks into originals, streams and the skipped ones', () => {
  const list = [
    track(1, { downloadable: true }),
    track(2),
    track(3, { localFile: file('soundcloud-download') }),
    track(4, { playability: 'drm' }),
    track(5, { unavailable: true }),
    track(6, { playability: 'preview' }),
    null,
    track(7, { localFile: file('soundcloud-stream'), downloadable: true }),
    track(8, { localFile: file('soundcloud-stream') }),
  ];
  const plan = planDownloads(list, () => false);
  expect(plan.ids).toEqual([1, 2, 7]);
  expect(plan.originals).toBe(2); // 1, and 7 (a stream copy that the original replaces)
  expect(plan.streams).toBe(1);
  expect(plan.alreadySaved).toBe(2); // 3 and 8
  expect(plan.unsaveable).toBe(3); // 4, 5 and 6
});

test('tracks already downloading or waiting are left out and counted, and repeats count once', () => {
  const plan = planDownloads([track(1), track(1), track(2), track(2), track(3)], (id) => id === 1);
  expect(plan.ids).toEqual([2, 3]);
  expect(plan.queued).toBe(1);
  expect(plan.alreadySaved + plan.unsaveable).toBe(0);
});

test('describes what is skipped', () => {
  const none = { ids: [], originals: 0, streams: 0, alreadySaved: 0, unsaveable: 0, queued: 0 };
  expect(skippedText(none)).toBe('');
  expect(skippedText({ ...none, alreadySaved: 3, unsaveable: 1 })).toBe(
    "3 already saved, 1 can't be saved (DRM, preview or blocked)",
  );
  expect(skippedText({ ...none, queued: 12 })).toBe('12 already queued');
});

test('an export sorts tracks into saved, to download first and unsaveable, in list order', () => {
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

test('an export takes repeats once, and an empty list plans nothing', () => {
  const plan = planExport([track(1), track(1), track(2, { localFile: file('local') }), track(2)]);
  expect(plan.ids).toEqual([1, 2]);
  expect(planExport([null])).toEqual({ ids: [], local: 0, toDownload: 0, unsaveable: 0 });
});

test('a saved file of any source is exported even if the track is unavailable now', () => {
  const plan = planExport([track(1, { unavailable: true, localFile: file('soundcloud-stream') })]);
  expect(plan.ids).toEqual([1]);
});
