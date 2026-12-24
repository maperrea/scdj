import { expect, test } from 'vitest';
import type { TrackRow } from '@scdj/types';
import {
  confirmTitle,
  originalsText,
  planDownloads,
  plannedText,
  skippedText,
  streamCopiesText,
  tracksText,
} from './downloadAll';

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

test('sorts tracks into originals, streams and the skipped ones', () => {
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

test('tracks already downloading or waiting are left out, and repeats count once', () => {
  const plan = planDownloads([track(1), track(2), track(2), track(3)], (id) => id === 1);
  expect(plan.ids).toEqual([2, 3]);
  expect(plan.alreadySaved + plan.unsaveable).toBe(0);
});

test('describes what is skipped', () => {
  expect(skippedText({ ids: [], originals: 0, streams: 0, alreadySaved: 0, unsaveable: 0 })).toBe('');
  expect(skippedText({ ids: [], originals: 0, streams: 0, alreadySaved: 3, unsaveable: 1 })).toBe(
    "3 already saved, 1 can't be saved (DRM, preview or blocked)",
  );
});

test('counts and the confirmation title use thousands separators and the singular', () => {
  expect(tracksText(1)).toBe('1 track');
  expect(tracksText(1240)).toBe(`${(1240).toLocaleString()} tracks`);
  expect(confirmTitle(1, 'Likes')).toBe('Download 1 track from Likes?');
  expect(confirmTitle(2, 'Likes')).toBe('Download 2 tracks from Likes?');
  expect(skippedText({ ids: [], originals: 0, streams: 0, alreadySaved: 12000, unsaveable: 0 })).toBe(
    `${(12000).toLocaleString()} already saved`,
  );
});

test('originals and stream copies use the singular for one', () => {
  expect(originalsText(1)).toBe('1 original');
  expect(originalsText(2)).toBe('2 originals');
  expect(streamCopiesText(1)).toBe('1 stream copy');
  expect(streamCopiesText(3)).toBe('3 stream copies');
  expect(plannedText({ originals: 1, streams: 1 })).toBe('1 original · 1 stream copy (lossy)');
  expect(plannedText({ originals: 0, streams: 2 })).toBe('2 stream copies (lossy)');
  expect(plannedText({ originals: 5, streams: 0 })).toBe('5 originals');
});
