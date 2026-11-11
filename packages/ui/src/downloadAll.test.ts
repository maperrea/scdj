// Run with `node --test packages/ui/src/downloadAll.test.ts` (no test runner is set up for the UI).
import assert from 'node:assert/strict';
import { test } from 'node:test';
import type { TrackRow } from '@scdj/types';
import {
  confirmTitle,
  originalsText,
  planDownloads,
  plannedText,
  skippedText,
  streamCopiesText,
  tracksText,
} from './downloadAll.ts';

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
  assert.deepEqual(plan.ids, [1, 2, 7]);
  assert.equal(plan.originals, 2); // 1, and 7 (a stream copy that the original replaces)
  assert.equal(plan.streams, 1);
  assert.equal(plan.alreadySaved, 2); // 3 and 8
  assert.equal(plan.unsaveable, 3); // 4, 5 and 6
});

test('tracks already downloading or waiting are left out, and repeats count once', () => {
  const plan = planDownloads([track(1), track(2), track(2), track(3)], (id) => id === 1);
  assert.deepEqual(plan.ids, [2, 3]);
  assert.equal(plan.alreadySaved + plan.unsaveable, 0);
});

test('describes what is skipped', () => {
  assert.equal(skippedText({ ids: [], originals: 0, streams: 0, alreadySaved: 0, unsaveable: 0 }), '');
  assert.equal(
    skippedText({ ids: [], originals: 0, streams: 0, alreadySaved: 3, unsaveable: 1 }),
    "3 already saved, 1 can't be saved (DRM, preview or blocked)",
  );
});

test('counts and the confirmation title use thousands separators and the singular', () => {
  assert.equal(tracksText(1), '1 track');
  assert.equal(tracksText(1240), `${(1240).toLocaleString()} tracks`);
  assert.equal(confirmTitle(1, 'Likes'), 'Download 1 track from Likes?');
  assert.equal(confirmTitle(2, 'Likes'), 'Download 2 tracks from Likes?');
  assert.equal(
    skippedText({ ids: [], originals: 0, streams: 0, alreadySaved: 12000, unsaveable: 0 }),
    `${(12000).toLocaleString()} already saved`,
  );
});

test('originals and stream copies use the singular for one', () => {
  assert.equal(originalsText(1), '1 original');
  assert.equal(originalsText(2), '2 originals');
  assert.equal(streamCopiesText(1), '1 stream copy');
  assert.equal(streamCopiesText(3), '3 stream copies');
  assert.equal(plannedText({ originals: 1, streams: 1 }), '1 original · 1 stream copy (lossy)');
  assert.equal(plannedText({ originals: 0, streams: 2 }), '2 stream copies (lossy)');
  assert.equal(plannedText({ originals: 5, streams: 0 }), '5 originals');
});
