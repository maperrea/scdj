// The stores against a fake backend: views, loads that overtake each other, and the queue.
import type { ScdjBackend } from '@scdj/backend';
import type {
  DownloadItem,
  JobInfo,
  LibraryQuery,
  PlaybackState,
  PlaylistRow,
  Playlists,
  SearchResults,
  TrackRow,
  UserRow,
} from '@scdj/types';
import { flushSync } from 'svelte';
import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { canSaveFile } from '../downloadAll';
import { setJobs } from '../jobs.svelte';
import { openModal } from '../modal.svelte';
import { tags } from '../tags.svelte';
import { toasts } from '../toasts.svelte';
import { StableSorter } from '../trackColumns';
import { AppState } from './appState.svelte';
import { BatchRun } from './batchRun.svelte';
import { collectViewList } from './collectList';
import { onKeydown, onPointerdown } from './keyboard';

const track = (id: number, over: Partial<TrackRow> = {}) =>
  ({
    id,
    title: `Track ${id}`,
    artist: 'A',
    tagIds: [],
    playability: 'full',
    inLibrary: true,
    ...over,
  }) as TrackRow;
const playback = (trackId: number, status: PlaybackState['status']) =>
  ({ trackId, status, positionMs: 0, durationMs: 1000 }) as PlaybackState;
const playlists = { own: [{ id: 5, title: 'Mine' }], liked: [] } as unknown as Playlists;
const results = (over: Partial<SearchResults> = {}): SearchResults => ({
  tracks: [track(7)],
  moreTracks: false,
  users: [],
  playlists: [],
  resolved: null,
  ...over,
});

const fake = {
  // The title says which text the page was loaded for.
  libraryPage: async ({ text }: LibraryQuery) => {
    return [track(1, { title: `for "${text ?? ''}"` })];
  },
  libraryCount: async () => 1,
  playHistoryMark: async () => 1,
  tagMark: async () => 1,
  setLastView: async () => {},
  trackDetails: async (id: number) => ({ id }),
  waveform: async () => null,
  preload: async () => {},
  loadLikes: async () => [track(1)],
  loadPlaylists: async () => playlists,
  loadPlaylistTracks: async () => [track(9)],
  libraryLikes: async () => [track(1), track(2), track(3)],
  libraryPlaylists: async () => playlists,
  libraryPlaylistTracks: async () => [track(9)],
  libraryInfo: async () => ({ account: { username: 'me' }, feedUnseen: 0 }),
  libraryFeed: async () => [],
  searchSoundCloud: async () => results(),
  play: async (id: number) => playback(id, 'playing'),
  tags: async () => [],
  crates: async () => [],
};

let stop = () => {};

/** The app with an imported account, started on Likes. */
async function start(over: Record<string, unknown> = {}, lastView: string | null = null) {
  let app!: AppState;
  stop = $effect.root(() => {
    app = new AppState({ ...fake, ...over } as unknown as ScdjBackend);
  });
  app.library.linkedAccount = { username: 'me' } as AppState['library']['linkedAccount'];
  app.ui.settings = { lastView } as AppState['ui']['settings'];
  flushSync();
  return app;
}

/** Lets everything that is due happen, `ms` later. */
async function wait(ms = 0) {
  flushSync();
  await vi.advanceTimersByTimeAsync(ms);
  flushSync();
}

/** Presses a key with the focus on a button; whether the button still gets it. */
function press(app: AppState, key: string): boolean {
  const button = { tagName: 'BUTTON', matches: (s: string) => s.startsWith('button'), closest: () => null };
  const e = {
    key,
    code: key,
    target: button,
    defaultPrevented: false,
    preventDefault: () => (e.defaultPrevented = true),
  };
  onKeydown(app, e as unknown as KeyboardEvent);
  return !e.defaultPrevented;
}

const titles = (app: AppState) => app.views.currentTracks?.map((t) => t?.title);

beforeEach(() => void vi.useFakeTimers());
afterEach(() => {
  stop();
  tags.list = [];
  tags.clearFilter();
  toasts.items = [];
  setJobs([]);
  vi.useRealTimers();
});

test('a search is shown although a playlist was still loading', async () => {
  const slow = Promise.withResolvers<TrackRow[]>();
  const app = await start({ libraryPlaylistTracks: () => slow.promise });
  await app.views.loadLibrary();
  void app.views.selectView({ kind: 'playlist', id: 5 });
  await app.sc.runSearch('x');
  slow.resolve([track(9)]);
  await wait();
  expect(titles(app)).toEqual(['Track 7']);
});

test('reloading Likes stays on Likes', async () => {
  const app = await start({}, 'library');
  await app.views.loadLibrary();
  expect(app.views.view.kind).toBe('library');
  await app.views.selectView({ kind: 'likes' });
  await app.views.refresh();
  expect(app.views.view.kind).toBe('likes');
});

test('a view picked while the lists load is kept', async () => {
  const slow = Promise.withResolvers<Playlists>();
  const app = await start({ libraryPlaylists: () => slow.promise }, 'library');
  const loading = app.views.loadLibrary();
  await app.views.selectView({ kind: 'playlist', id: 5 });
  slow.resolve(playlists);
  await loading;
  expect(app.views.view.kind).toBe('playlist');
});

test('a sync neither changes the view nor clears the filter field', async () => {
  let lists = Promise.resolve(playlists);
  const app = await start({ libraryPlaylists: () => lists });
  await app.views.loadLibrary();
  await app.views.selectView({ kind: 'playlist', id: 5 });
  app.views.search = 'track';
  await app.importer.refreshAfterImport();
  expect(app.views.search).toBe('track');
  expect(titles(app)).toEqual(['Track 9']);

  const slow = Promise.withResolvers<Playlists>();
  lists = slow.promise;
  const refreshing = app.importer.refreshAfterImport();
  await wait();
  await app.views.selectView({ kind: 'library' });
  slow.resolve(playlists);
  await refreshing;
  expect(app.views.view.kind).toBe('library');
});

test('the library list follows the filter field when a character is retyped quickly', async () => {
  const app = await start();
  await app.views.selectView({ kind: 'library' });
  app.views.search = 'ab';
  await wait(250);
  expect(titles(app)).toEqual(['for "ab"']);
  app.views.search = 'a';
  await wait(50);
  app.views.search = 'ab';
  await wait(250);
  expect(titles(app)).toEqual(['for "ab"']);
});

test('a filter typed just before opening a tag does not filter the tag', async () => {
  tags.list = [{ id: 't', name: 'Techno', parentId: null, trackCount: 1 }] as typeof tags.list;
  const app = await start();
  await app.views.selectView({ kind: 'library' });
  app.views.search = 'ab';
  await wait(50);
  await app.views.selectView({ kind: 'tag', id: 't' });
  await wait(250);
  expect(titles(app)).toEqual(['for ""']);
});

test('the queue goes on when an overtaken play answers last', async () => {
  const first = Promise.withResolvers<PlaybackState>();
  const play = vi.fn((id: number) => (id === 1 ? first.promise : fake.play(id)));
  const app = await start({ play });
  await app.views.loadLibrary();
  const [one, two] = app.views.likes!;
  void app.player.play(one);
  await app.player.play(two);
  first.reject('no stream');
  await wait();
  app.player.onPlayback(playback(2, 'ended'));
  await wait();
  expect(play).toHaveBeenLastCalledWith(3);
  expect(toasts.items).toEqual([]);
});

test('Likes that failed to load are loaded again when opened', async () => {
  const loadLikes = vi.fn(fake.loadLikes).mockRejectedValueOnce('offline');
  const app = await start({ loadLikes });
  app.library.linkedAccount = null;
  app.session.profile = 'someone';
  await app.views.loadLibrary();
  expect(app.views.viewError).toBe('offline');
  await app.views.selectView({ kind: 'playlist', id: 5 });
  await app.views.selectView({ kind: 'likes' });
  expect(titles(app)).toEqual(['Track 1']);
});

test("a playlist's error does not show on the next one", async () => {
  const failing = Promise.withResolvers<TrackRow[]>();
  const app = await start({
    loadPlaylistTracks: (id: number) => (id === 1 ? failing.promise : new Promise(() => {})),
  });
  void app.views.selectView({ kind: 'remotePlaylist', id: 1, title: 'A', owner: null });
  void app.views.selectView({ kind: 'remotePlaylist', id: 2, title: 'B', owner: null });
  failing.reject('gone');
  await wait();
  expect(app.views.viewError).toBe(null);
});

test('a changed row does not load the details again', async () => {
  const trackDetails = vi.fn(fake.trackDetails);
  const app = await start({ trackDetails });
  await app.views.loadLibrary();
  app.selection.focus(1);
  await wait();
  app.rows.patchRows(new Map([[1, { playCount: 1 }]]));
  await wait();
  expect(trackDetails).toHaveBeenCalledTimes(1);
});

test("adding a track of someone's likes to the library updates its row", async () => {
  const app = await start({
    loadLikes: async () => [track(1, { inLibrary: false })],
    addToLibrary: async () => 1,
  });
  app.session.profile = 'someone';
  await app.views.loadLibrary();
  await app.rows.addToLibrary(app.views.likes![0]);
  expect(app.views.likes![0].inLibrary).toBe(true);
});

test('a row edited out of a filter that was set before the list loaded stays listed', async () => {
  tags.list = [{ id: 't', name: 'Techno', parentId: null, trackCount: 1 }] as typeof tags.list;
  tags.toggleFilterTag('t');
  const app = await start({ libraryLikes: async () => [track(1, { tagIds: ['t'] })] });
  const loading = app.views.loadLibrary();
  expect(app.views.filtered).toEqual([]);
  await loading;
  expect(app.views.filtered.length).toBe(1);
  app.rows.patchRows(new Map([[1, { tagIds: [] }]]));
  expect(app.views.filtered.length).toBe(1);
});

test('a batch that ends before its id is known is not left running', async () => {
  const id = Promise.withResolvers<number>();
  const app = await start({ desktop: { downloadBatch: () => id.promise, download: async () => null } });
  await app.views.loadLibrary();
  await app.downloads.requestAll();
  const starting = app.downloads.confirmAll();
  const source = 'soundcloud-download';
  const result = { format: 'm4a', lossless: true, source, linked: true, alreadySaved: false };
  app.downloads.onItem({ batchJobId: 8, trackId: 1, result } as DownloadItem);
  setJobs([{ id: 8, kind: 'download', status: 'done', outcome: 'Downloaded 3', trackId: null } as JobInfo]);
  id.resolve(8);
  await starting;
  expect(app.views.likes![0].localFile?.format).toBe('m4a');
  expect(app.views.likes![0].localFile?.source).toBe(source);
  expect(app.downloads.batch).toBe(false);
  expect(toasts.items.at(-1)?.message).toBe('Downloaded 3');
});

test('closing the login window keeps the browsed profile', async () => {
  const app = await start({ login: async () => ({ account: null, storageWarning: null, fromEnv: false }) });
  app.session.profile = 'someone';
  await app.session.login('window');
  expect(app.session.profile).toBe('someone');
});

test('clearing the sort forgets the order it gave', () => {
  const sorter = new StableSorter();
  const sort = { column: 'bpm', descending: false } as const;
  const [low, high] = [track(1, { bpm: 100 }), track(2, { bpm: 120 })];
  expect(sorter.apply([low, high], sort, '')).toEqual([low, high]);
  const edited = { ...low, bpm: 130 };
  expect(sorter.apply([edited, high], sort, '')).toEqual([edited, high]); // stays while it is shown
  sorter.apply([edited, high], null, '');
  expect(sorter.apply([edited, high], sort, '')).toEqual([high, edited]);
});

test('only streaming a track clears its DRM badge', async () => {
  const app = await start({ libraryLikes: async () => [track(1, { playability: 'drm' })] });
  await app.views.loadLibrary();
  const badge = () => app.views.currentTracks?.[0]?.playability;
  app.player.onPlayback({ ...playback(1, 'playing'), localFile: true });
  expect(badge()).toBe('drm');
  app.player.onPlayback({ ...playback(1, 'playing'), localFile: false });
  expect(badge()).toBe('full');
});

test('Enter plays the selected track after a click on a button, and presses a button reached with Tab', async () => {
  const play = vi.fn(fake.play);
  const app = await start({ play });
  await app.views.loadLibrary();
  onPointerdown();
  press(app, 'ArrowDown');
  expect(press(app, 'Enter')).toBe(false);
  expect(play).toHaveBeenCalledTimes(1);
  press(app, 'Tab');
  expect(press(app, 'Enter')).toBe(true);
  expect(press(app, ' ')).toBe(true);
  expect(play).toHaveBeenCalledTimes(1);
  onPointerdown();
});

test('Escape closes the jobs drawer before it collapses the selection', async () => {
  const app = await start();
  await app.views.loadLibrary();
  app.selection.selectAll();
  app.ui.showJobs = true;
  press(app, 'Escape');
  expect([app.ui.showJobs, app.selection.selectedIds.size]).toEqual([false, 3]);
  press(app, 'Escape');
  expect(app.selection.selectedIds.size).toBe(1);
});

test('clicks select a row, toggle rows and stretch from the last one clicked', async () => {
  const app = await start();
  await app.views.loadLibrary();
  const [one, two, three] = app.views.likes!;
  const click = (row: TrackRow, keys = {}) => {
    app.selection.click(row, { shiftKey: false, ctrlKey: false, metaKey: false, ...keys });
    return [[...app.selection.selectedIds], app.selection.selectedId];
  };
  expect(click(one)).toEqual([[1], 1]);
  expect(click(three, { shiftKey: true })).toEqual([[1, 2, 3], 3]);
  expect(click(three, { ctrlKey: true })).toEqual([[1, 2], 2]);
  expect(click(two, { ctrlKey: true })).toEqual([[1], 1]);
  expect(click(two, { shiftKey: true })).toEqual([[1, 2], 2]);
  app.selection.focus(1); // the playing track: the others stay selected
  expect(app.selection.selectedIds.size).toBe(2);
  await app.views.selectView({ kind: 'feed' });
  expect([...app.selection.selectedIds]).toEqual([1]);
});

test('details that are read again stay up meanwhile', async () => {
  const app = await start();
  await app.views.loadLibrary();
  app.selection.focus(1);
  await wait();
  app.details.detailsVersion++;
  flushSync();
  expect(app.details.details?.id).toBe(1);
  app.selection.focus(2);
  flushSync();
  expect(app.details.details).toBe(null);
});

test('Space is a shortcut again after a dialog or a shortcut followed Tab', async () => {
  const app = await start();
  await app.views.loadLibrary();
  press(app, 'Tab');
  const dialog = openModal();
  press(app, 'Tab');
  dialog.close();
  expect(press(app, ' ')).toBe(false);
  press(app, 'Tab');
  expect(press(app, ' ')).toBe(true);
  press(app, 'ArrowDown');
  expect(press(app, ' ')).toBe(false);
});

test('a playlist still loading during a sync gets its rows', async () => {
  const slow = Promise.withResolvers<TrackRow[]>();
  const libraryPlaylistTracks = vi.fn(fake.libraryPlaylistTracks).mockReturnValueOnce(slow.promise);
  const app = await start({ libraryPlaylistTracks });
  await app.views.loadLibrary();
  void app.views.selectView({ kind: 'playlist', id: 5 });
  await app.importer.refreshAfterImport();
  expect(titles(app)).toEqual(['Track 9']);
  slow.resolve([track(8)]);
  await wait();
  expect(titles(app)).toEqual(['Track 9']);
});

test('nothing queues or collects the whole library while "Not heard yet" opens', async () => {
  const mark = Promise.withResolvers<number>();
  const libraryPage = vi.fn(fake.libraryPage);
  const app = await start({ playHistoryMark: () => mark.promise, libraryPage });
  void app.views.selectView({ kind: 'notHeard' });
  await app.player.playNext();
  const collecting = collectViewList(app);
  mark.resolve(1);
  expect((await collecting)?.list.length).toBe(1);
  for (const [query] of libraryPage.mock.calls) expect(query.scope?.kind).toBe('notHeard');
});

test('an overtaken load of the lists ends once they are there', async () => {
  const first = Promise.withResolvers<Playlists>();
  const second = Promise.withResolvers<Playlists>();
  const libraryPlaylists = vi
    .fn(fake.libraryPlaylists)
    .mockReturnValueOnce(first.promise)
    .mockReturnValueOnce(second.promise);
  const app = await start({ libraryPlaylists });
  const overtaken = app.views.loadSoundCloudLists().then(() => app.views.playlists);
  void app.views.loadSoundCloudLists();
  first.resolve(playlists);
  await wait();
  second.resolve(playlists);
  expect(await overtaken).toEqual(playlists);
});

test('two overlapping starts of a batch both finish', async () => {
  const run = new BatchRun(
    () => true,
    () => {},
    () => {},
  );
  const [one, two] = [Promise.withResolvers<number>(), Promise.withResolvers<number>()];
  const first = run.start([1, 3], () => one.promise);
  const second = run.start([2, 4], () => two.promise);
  run.onItem(8, { trackId: 1 });
  run.onItem(9, { trackId: 2 });
  two.resolve(9);
  await second;
  one.resolve(8);
  await expect(first).resolves.toBeUndefined();
  expect([run.leftOf(8), run.leftOf(9)]).toEqual([1, 1]);
  expect([1, 2, 3, 4].map((id) => run.has(id))).toEqual([false, false, true, true]);
});

/** A "Download all" of Likes (tracks 1–3) running as job 21, and one of a playlist (1, 9, 10)
 * counted but not confirmed yet, which gets `second` as its id. */
async function twoBatches(second: Promise<number> = Promise.resolve(22)) {
  const downloadBatch = vi.fn().mockResolvedValueOnce(21).mockReturnValueOnce(second);
  const cancelJob = vi.fn(async () => true);
  const app = await start({
    desktop: { downloadBatch, download: async () => null },
    cancelJob,
    libraryPlaylistTracks: async () => [track(1), track(9), track(10)],
  });
  await app.views.loadLibrary();
  await app.downloads.requestAll();
  await app.downloads.confirmAll();
  await app.views.selectView({ kind: 'playlist', id: 5 });
  await app.downloads.requestAll();
  return { app, downloadBatch, cancelJob };
}

const ended = (id: number, status: JobInfo['status']) =>
  ({ id, kind: 'download', status, outcome: 'Downloaded 3', trackId: null }) as JobInfo;

test('only the list a batch was started from shows it, and others queue behind it', async () => {
  const { app, downloadBatch } = await twoBatches();
  expect(app.downloads.listJobId).toBe(null);
  await app.downloads.confirmAll();
  expect(downloadBatch.mock.calls[1][0]).toEqual([9, 10]);
  expect(toasts.items.at(-1)?.message).toBe('Queued 2 tracks: they download after the ones already waiting.');
  expect([app.downloads.listJobId, app.downloads.listLeft]).toEqual([22, 2]);
  expect(app.downloads.stateOf(2)?.queued).toBe(true);
  await app.views.selectView({ kind: 'likes' });
  expect([app.downloads.listJobId, app.downloads.listLeft]).toEqual([21, 3]);
  await app.downloads.requestAll();
  expect(app.downloads.pendingPlan).toBe(null);
  app.downloads.onJob(ended(21, 'done'));
  expect(app.downloads.listJobId).toBe(null);
  expect(app.downloads.batch).toBe(true);
  expect(app.downloads.stateOf(2)).toBeUndefined();
});

test("cancelling a list's downloads cancels only its batch", async () => {
  const { app, cancelJob } = await twoBatches();
  await app.downloads.confirmAll();
  await app.downloads.cancel();
  expect(cancelJob.mock.calls).toEqual([[22]]);
});

test('a batch belongs to the list counted, not the one shown when confirming', async () => {
  const { app } = await twoBatches();
  await app.views.selectView({ kind: 'likes' });
  await app.downloads.confirmAll();
  expect(app.downloads.listJobId).toBe(21);
  await app.views.selectView({ kind: 'playlist', id: 5 });
  expect(app.downloads.listJobId).toBe(22);
});

test('cancelling every batch says so once', async () => {
  const { app } = await twoBatches();
  await app.downloads.confirmAll();
  app.downloads.onJob(ended(22, 'cancelled'));
  app.downloads.onJob(ended(21, 'cancelled'));
  expect(app.downloads.batch).toBe(false);
  expect(toasts.items.filter((t) => t.message === 'Downloads cancelled.')).toHaveLength(1);
});

test('items that arrive before a second batch has its id are not lost', async () => {
  const id = Promise.withResolvers<number>();
  const { app } = await twoBatches(id.promise);
  const starting = app.downloads.confirmAll();
  app.downloads.onItem({ batchJobId: 22, trackId: 9, result: null } as DownloadItem);
  id.resolve(22);
  await starting;
  expect(app.downloads.listLeft).toBe(1);
  expect(app.downloads.stateOf(9)).toBeUndefined();
});

test('"Cancel all" cancels each active job once, the waiting ones first', async () => {
  const cancelJob = vi.fn(async () => true);
  const app = await start({ cancelJob });
  const statuses = ['running', 'queued', 'done', 'queued', 'cancelled'] as const;
  setJobs(statuses.map((status, i) => ({ id: i + 1, kind: 'download', status }) as JobInfo));
  await app.ui.cancelAllJobs();
  expect(cancelJob.mock.calls).toEqual([[2], [4], [1]]);
});

/** The app with a "Download all" of Likes running as job 21. */
async function likesBatch(downloadBatch = vi.fn(async () => 21)) {
  const app = await start({ desktop: { downloadBatch, download: async () => null } });
  await app.views.loadLibrary();
  await app.downloads.requestAll();
  const starting = app.downloads.confirmAll();
  return { app, starting };
}

test("a search or tag filter doesn't make it another list", async () => {
  const { app, starting } = await likesBatch();
  await starting;
  app.views.search = 'Track';
  tags.list = [{ id: 't', name: 'Techno', parentId: null, trackCount: 1 }] as typeof tags.list;
  tags.toggleFilterTag('t');
  flushSync();
  expect(app.downloads.listJobId).toBe(21);
});

test("your Likes and a browsed profile's Likes are different lists", async () => {
  const { app, starting } = await likesBatch();
  await starting;
  app.session.profile = 'someone';
  flushSync();
  expect(app.downloads.listJobId).toBe(null);
  app.session.profile = null;
  flushSync();
  expect(app.downloads.listJobId).toBe(21);
});

test('nothing can be requested while a confirmed batch is starting', async () => {
  const id = Promise.withResolvers<number>();
  const downloadBatch = vi.fn(() => id.promise);
  const { app, starting } = await likesBatch(downloadBatch);
  await app.downloads.requestAll();
  expect(app.downloads.pendingPlan).toBe(null);
  await app.downloads.confirmAll();
  expect(downloadBatch).toHaveBeenCalledTimes(1);
  id.resolve(21);
  await starting;
  expect(app.downloads.confirming).toBe(false);
});

test('YouTube results open in the browser instead of playing or browsing', async () => {
  const openUrl = vi.fn(async (_url: string) => {});
  const play = vi.fn(async (id: number) => playback(id, 'playing'));
  const app = await start({ play, desktop: { openUrl } });
  const url = (kind: string) => `https://www.youtube.com/${kind}`;
  const video = track(2 ** 52, { source: 'youTube', permalinkUrl: url('watch'), unavailable: true });
  await app.player.play(video);
  await app.sc.openUser({ source: 'youTube', permalinkUrl: url('@x') } as UserRow);
  await app.sc.openPlaylist({ source: 'youTube', permalinkUrl: url('playlist') } as PlaylistRow);
  expect(openUrl.mock.calls.flat()).toEqual([url('watch'), url('@x'), url('playlist')]);
  expect(play).not.toHaveBeenCalled();
  expect(toasts.items).toEqual([]);
});

test('"Show more" counts only the SoundCloud tracks shown', async () => {
  const searchMoreTracks = vi.fn(async (_query: string, _offset: number) => ({ tracks: [], more: false }));
  const tracks = [track(7, { source: 'soundCloud' }), track(2 ** 52, { source: 'youTube' })];
  const app = await start({ searchSoundCloud: async () => results({ tracks }), searchMoreTracks });
  await app.sc.runSearch('x');
  await app.sc.moreSearchTracks();
  expect(searchMoreTracks).toHaveBeenCalledWith('x', 1);
});

test('a YouTube video is saved as a file without going into the library', async () => {
  const result = {
    path: '/a.m4a',
    format: 'm4a',
    lossless: false,
    size: 1,
    source: 'youtube',
    linked: false,
  };
  const video = track(2 ** 52, { source: 'youTube', unavailable: true, inLibrary: false });
  const app = await start({
    searchSoundCloud: async () => results({ tracks: [video] }),
    desktop: { download: async () => result },
  });
  await app.sc.runSearch('x');
  expect(canSaveFile(video)).toBe(true);
  await app.downloads.download(video);
  const row = app.views.currentTracks![0]!;
  expect(row).toMatchObject({ inLibrary: false, localFile: { source: 'youtube' } });
  expect(canSaveFile(row)).toBe(false);
  expect(toasts.items.map((t) => t.kind)).toEqual(['success']);
});
