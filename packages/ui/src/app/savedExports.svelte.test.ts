// Saving exports and syncing them, against a fake backend.
import type { ScdjBackend } from '@scdj/backend';
import type { ExportItem, JobInfo, SavedExportRow, SyncStarted, TrackRow } from '@scdj/types';
import { flushSync } from 'svelte';
import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { setJobs } from '../jobs.svelte';
import { tags } from '../tags.svelte';
import { toasts } from '../toasts.svelte';
import { AppState } from './appState.svelte';
import { exportSource } from './exports.svelte';
import { groupByDevice } from './savedExports.svelte';

const row = (id: string, over: Partial<SavedExportRow> = {}): SavedExportRow => ({
  id,
  name: id,
  source: { kind: 'likes' },
  deviceKey: 'uuid:1',
  deviceName: 'STICK',
  deviceKind: 'removable',
  folder: '/media/STICK/Music',
  connected: true,
  sourceMissing: false,
  trackCount: 3,
  newCount: 0,
  skippedCount: 0,
  lastSyncedAt: null,
  ...over,
});
const track = (id: number) =>
  ({ id, title: `Track ${id}`, artist: 'A', tagIds: [], playability: 'full', inLibrary: true }) as TrackRow;
const job = (id: number, status: JobInfo['status'], over: Partial<JobInfo> = {}) =>
  ({ id, kind: 'export', status, trackId: null, ...over }) as JobInfo;

const desktop = {
  pickFolder: async () => '/media/STICK/Music',
  exportTracks: vi.fn(async () => 7),
  savedExports: vi.fn(async () => [row('a')]),
  connectedExportDevices: vi.fn(async () => ['computer']),
  deleteSavedExport: vi.fn(async () => {}),
  syncExports: vi.fn(async (): Promise<SyncStarted> => ({ jobId: null, trackIds: [], problems: [] })),
};
const fake = {
  desktop,
  libraryCount: async () => 1,
  setLastView: async () => {},
  libraryLikes: async () => [track(1), track(2)],
  libraryPlaylists: async () => ({ own: [], liked: [] }),
};

let app: AppState;
let stop = () => {};

beforeEach(() => {
  vi.useFakeTimers();
  vi.clearAllMocks();
  stop = $effect.root(() => {
    app = new AppState(fake as unknown as ScdjBackend);
  });
  app.library.linkedAccount = { username: 'me' } as AppState['library']['linkedAccount'];
  flushSync();
});
afterEach(() => {
  stop();
  tags.list = [];
  tags.clearFilter();
  toasts.items = [];
  setJobs([]);
  vi.useRealTimers();
});

const lastToast = () => toasts.items.at(-1)?.message;

test('exports are grouped by device, in the order of the list', () => {
  const devices = groupByDevice([
    row('a', { newCount: 2 }),
    row('b', { deviceKey: 'computer', deviceName: 'This computer' }),
    row('c', { newCount: 3 }),
    // Another stick with the same label.
    row('d', { deviceKey: 'uuid:2', connected: false }),
  ]);
  expect(devices.map((d) => [d.key, d.newCount, d.connected, d.exports.map((e) => e.id)])).toEqual([
    ['uuid:1', 5, true, ['a', 'c']],
    ['computer', 0, true, ['b']],
    ['uuid:2', 0, false, ['d']],
  ]);
});

test('only a whole list of the library can be saved', () => {
  const { views, session } = app;
  tags.list = [{ id: 't', name: 'Techno', parentId: null, trackCount: 1 }] as typeof tags.list;
  for (const view of [
    { kind: 'library' },
    { kind: 'likes' },
    { kind: 'notHeard' },
    { kind: 'untagged' },
    { kind: 'tag', id: 't' },
    { kind: 'crate', id: 'c' },
    { kind: 'playlist', id: 5 },
  ] as const) {
    views.view = view;
    expect(exportSource(views)).toEqual(view);
  }
  for (const view of [
    { kind: 'feed' },
    { kind: 'exports' },
    { kind: 'search', query: 'x' },
    { kind: 'remotePlaylist', id: 5, title: 'P', owner: null },
  ] as const) {
    views.view = view;
    expect(exportSource(views)).toBe(null);
  }

  views.view = { kind: 'likes' };
  views.search = 'x';
  expect(exportSource(views)).toBe(null);
  views.search = '';
  tags.toggleFilterTag('t');
  expect(exportSource(views)).toBe(null);
  tags.clearFilter();
  expect(exportSource(views)).toEqual({ kind: 'likes' });
  // Someone else's likes aren't in the library.
  session.profile = 'someone';
  expect(exportSource(views)).toBe(null);
});

test('an export is saved as the list it was asked for, unless that is unticked', async () => {
  await app.views.loadLibrary();
  await app.exports.request();
  // Another view by the time it is confirmed.
  app.views.view = { kind: 'crate', id: 'c' };
  await app.exports.confirm();
  const args = [[1, 2], '/media/STICK/Music', 'Export · Likes'];
  expect(desktop.exportTracks.mock.lastCall).toEqual([...args, { source: { kind: 'likes' }, name: 'Likes' }]);
  app.exports.onJob(job(7, 'done'));

  app.views.view = { kind: 'likes' };
  await app.exports.request();
  app.exports.save = false;
  await app.exports.confirm();
  expect(desktop.exportTracks.mock.lastCall).toEqual([...args, undefined]);
  app.exports.onJob(job(7, 'done'));
  // Ticked again the next time.
  await app.exports.request();
  expect(app.exports.save).toBe(true);
});

test('a sync with nothing to copy says so and runs no job', async () => {
  app.views.view = { kind: 'exports' };
  await app.savedExports.sync([row('a'), row('b')], 'STICK');
  expect(desktop.syncExports).toHaveBeenCalledWith(['a', 'b'], 'Sync · STICK');
  expect(lastToast()).toBe('STICK is up to date.');
  expect(app.exports.busy).toBe(false);
  // The time of the last sync changed.
  expect(desktop.savedExports).toHaveBeenCalledTimes(1);
});

test('exports left out of a sync are named, and it is not called up to date', async () => {
  const messages = () => toasts.items.map((t) => [t.kind, t.message]);
  const problems = ["Peak: /out/peak doesn't exist any more.", "Warm-up: Can't write to /out/warm"];
  desktop.syncExports.mockResolvedValueOnce({ jobId: null, trackIds: [], problems });
  await app.savedExports.sync([row('a'), row('b'), row('c')], 'STICK');
  expect(messages()).toEqual(problems.map((p) => ['warning', p]));

  toasts.items = [];
  desktop.syncExports.mockResolvedValueOnce({ jobId: 7, trackIds: [1], problems: [problems[0]] });
  await app.savedExports.sync([row('a'), row('b')], 'STICK');
  expect(messages()).toEqual([
    ['info', 'Copying 1 track in the background.'],
    ['warning', problems[0]],
  ]);
  expect(app.exports.run).toBe(true);
});

test('a sync follows the tracks its start names, also those done before that', async () => {
  const started = Promise.withResolvers<SyncStarted>();
  desktop.syncExports.mockReturnValueOnce(started.promise);
  const syncing = app.savedExports.sync([row('a')], 'Likes');
  expect(app.savedExports.blocked([row('a')])).toBe('An export is running');
  await app.savedExports.sync([row('b')], 'Other');
  expect(desktop.syncExports).toHaveBeenCalledTimes(1);

  const item = (trackId: number) => ({ jobId: 7, trackId, downloaded: null }) as ExportItem;
  app.exports.onItem(item(1));
  started.resolve({ jobId: 7, trackIds: [1, 2, 3], problems: [] });
  await syncing;
  expect([app.exports.run, app.exports.left]).toEqual([true, 2]);
  app.exports.onItem(item(2));
  expect(app.exports.left).toBe(1);

  app.views.view = { kind: 'exports' };
  app.exports.onJob(job(7, 'done', { outcome: 'Copied 3 to STICK' }));
  expect(app.exports.busy).toBe(false);
  expect(lastToast()).toBe('Copied 3 to STICK');
  expect(desktop.savedExports).toHaveBeenCalledTimes(1);
});

test('a sync that ended before its start was known is not left running', async () => {
  const started = Promise.withResolvers<SyncStarted>();
  desktop.syncExports.mockReturnValueOnce(started.promise);
  const syncing = app.savedExports.sync([row('a')], 'Likes');
  setJobs([job(7, 'failed', { error: 'STICK was disconnected.' })]);
  started.resolve({ jobId: 7, trackIds: [1], problems: [] });
  await syncing;
  expect(app.exports.busy).toBe(false);
  expect(lastToast()).toBe('STICK was disconnected.');
});

test('exports that are away or whose lists are gone are not synced', async () => {
  const { savedExports } = app;
  expect(savedExports.blocked([row('a', { connected: false })])).toBe('STICK is not connected');
  const gone = row('a', { sourceMissing: true });
  expect(savedExports.blocked([gone])).toBe('The list was deleted');
  expect(savedExports.blocked([gone, row('b')])).toBe(null);
  await savedExports.sync([gone], 'Likes');
  expect(desktop.syncExports).not.toHaveBeenCalled();
});

test('a list that could not be read shows why and is read again', async () => {
  app.views.view = { kind: 'exports' };
  desktop.savedExports.mockRejectedValueOnce('locked').mockRejectedValueOnce('still locked');
  const close = app.savedExports.watch();
  await vi.advanceTimersByTimeAsync(0);
  expect([app.savedExports.list, app.savedExports.error]).toEqual([null, 'locked']);
  // Retry.
  await app.savedExports.refresh();
  expect(app.savedExports.error).toBe('still locked');
  // Also by itself, until it works; then only when something changes.
  await vi.advanceTimersByTimeAsync(2000);
  expect([app.savedExports.list?.length, app.savedExports.error]).toEqual([1, null]);
  await vi.advanceTimersByTimeAsync(6000);
  expect(desktop.savedExports).toHaveBeenCalledTimes(3);
  close();
});

test('the page reads the list again after an import', async () => {
  app.savedExports.onJob(job(3, 'done', { kind: 'import' }));
  expect(desktop.savedExports).not.toHaveBeenCalled(); // not shown
  app.views.view = { kind: 'exports' };
  app.savedExports.onJob(job(3, 'running', { kind: 'import' }));
  app.savedExports.onJob(job(4, 'done', { kind: 'download' }));
  expect(desktop.savedExports).not.toHaveBeenCalled();
  app.savedExports.onJob(job(3, 'done', { kind: 'import' }));
  app.savedExports.onJob(job(5, 'done', { kind: 'sync' }));
  expect(desktop.savedExports).toHaveBeenCalledTimes(2);
});

test('the page reads the list again only when a device comes or goes', async () => {
  const close = app.savedExports.watch();
  await vi.advanceTimersByTimeAsync(0);
  expect(app.savedExports.list?.length).toBe(1);
  await vi.advanceTimersByTimeAsync(4000);
  expect(desktop.savedExports).toHaveBeenCalledTimes(1);

  const slow = Promise.withResolvers<SavedExportRow[]>();
  desktop.savedExports.mockReturnValueOnce(slow.promise);
  desktop.connectedExportDevices.mockResolvedValue(['uuid:1', 'computer']);
  await vi.advanceTimersByTimeAsync(2000);
  expect(desktop.savedExports).toHaveBeenCalledTimes(2);

  // Closed meanwhile: the late list is dropped, and nothing asks any more.
  close();
  slow.resolve([]);
  const asked = desktop.connectedExportDevices.mock.calls.length;
  await vi.advanceTimersByTimeAsync(10_000);
  expect(app.savedExports.list?.length).toBe(1);
  expect(desktop.connectedExportDevices).toHaveBeenCalledTimes(asked);
});
