// Putting together new exports, against a fake backend.
import type { ScdjBackend } from '@scdj/backend';
import type { Crate, ExportSource, JobInfo, NewExportPlan, PlaylistRow, SyncStarted } from '@scdj/types';
import { flushSync } from 'svelte';
import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { crates } from '../crates.svelte';
import { setJobs } from '../jobs.svelte';
import { toasts } from '../toasts.svelte';
import { AppState } from './appState.svelte';
import type { NewExports } from './newExports.svelte';

const playlist = (id: number, title: string) => ({ id, title, trackCount: 1 }) as PlaylistRow;
const item = (id: string, kind: Crate['kind'], parentId: string | null = null): Crate => ({
  id,
  kind,
  parentId,
  name: id,
  trackCount: 1,
});
const plan = (...subfolders: string[]) =>
  ({ lists: subfolders.map((subfolder) => ({ subfolder })) }) as unknown as NewExportPlan;
const list = (id: string): ExportSource => ({ kind: 'crate', id });

const desktop = {
  pickFolder: vi.fn(async (): Promise<string | null> => '/out'),
  savedExports: vi.fn(async () => []),
  planNewExports: vi.fn(async () => plan('x')),
  createExports: vi.fn(async (): Promise<SyncStarted> => ({ jobId: 7, trackIds: [1], problems: [] })),
};
const fake = {
  desktop,
  libraryCount: vi.fn(async () => 1),
  setLastView: vi.fn(async () => {}),
  crates: vi.fn(async (): Promise<Crate[]> => []),
  libraryPlaylists: async () => ({
    own: [playlist(10, 'Set 10'), playlist(2, 'Set 2')],
    liked: [playlist(5, 'Été'), playlist(6, 'Afro')],
  }),
};

let app: AppState;
let draft: NewExports;
let stop = () => {};

beforeEach(async () => {
  vi.useFakeTimers();
  vi.clearAllMocks();
  // Gigs: Friday, and in Clubs: Late; Empty; and a crate at the top.
  crates.items = [
    item('Top', 'crate'),
    item('Gigs', 'folder'),
    item('Friday', 'crate', 'Gigs'),
    item('Clubs', 'folder', 'Gigs'),
    item('Late', 'crate', 'Clubs'),
    item('Empty', 'folder'),
  ];
  stop = $effect.root(() => {
    app = new AppState(fake as unknown as ScdjBackend);
  });
  app.views.view = { kind: 'exports' };
  app.savedExports.startNew();
  draft = app.savedExports.creating!;
  await draft.load();
  flushSync();
});
afterEach(() => {
  stop();
  crates.items = [];
  toasts.items = [];
  setJobs([]);
  vi.useRealTimers();
});

const crateRow = (id: string) => draft.crateRows.find((row) => row.item.id === id)!;
const states = (...ids: string[]) => ids.map((id) => draft.crateState(crateRow(id)));
/** Lets the backend answer for the selection. */
async function planned() {
  draft.replan();
  await vi.advanceTimersByTimeAsync(200);
}
const chosen = () => draft.sources.map((s) => ('id' in s ? s.id : s.kind));

test('a folder ticks the crates below it and shows when only some are', () => {
  expect(draft.crateRows.map((row) => [row.item.id, row.depth])).toEqual([
    ['Empty', 0],
    ['Gigs', 0],
    ['Clubs', 1],
    ['Late', 2],
    ['Friday', 1],
    ['Top', 0],
  ]);
  draft.toggleCrates(crateRow('Gigs'));
  expect(states('Gigs', 'Clubs', 'Late', 'Friday', 'Top')).toEqual(['all', 'all', 'all', 'all', 'none']);
  // Never the folders themselves.
  expect(chosen()).toEqual(['Late', 'Friday']);
  draft.toggleCrates(crateRow('Late'));
  expect(states('Gigs', 'Clubs', 'Friday')).toEqual(['some', 'none', 'all']);
  draft.toggleCrates(crateRow('Gigs'));
  expect(states('Gigs')).toEqual(['all']);
  draft.toggleCrates(crateRow('Gigs'));
  expect(chosen()).toEqual([]);
  expect(states('Empty')).toEqual(['none']);
});

test('the filter hides rows but keeps their ticks', () => {
  draft.togglePlaylist(10);
  draft.toggleCrates(crateRow('Top'));
  draft.filter = ' ete ';
  expect(draft.playlistRows.map((p) => p.title)).toEqual(['Été']);
  expect(draft.crateRows).toEqual([]);
  expect(chosen()).toEqual([10, 'Top']);
  // A folder shows for a crate below it, and its name finds what is in it.
  draft.filter = 'late';
  expect(draft.crateRows.map((row) => row.item.id)).toEqual(['Gigs', 'Clubs', 'Late']);
  draft.toggleCrates(crateRow('Gigs')); // only what is listed
  expect(states('Gigs', 'Clubs')).toEqual(['some', 'all']);
  draft.filter = 'gigs';
  expect(draft.crateRows.map((row) => row.item.id)).toEqual(['Gigs', 'Clubs', 'Late', 'Friday']);
  draft.filter = '';
  expect(chosen()).toEqual([10, 'Late', 'Top']);
});

test('"Select all" covers only the rows listed', () => {
  draft.togglePlaylist(6);
  draft.filter = 'set';
  draft.toggleAllPlaylists();
  expect(draft.playlistsState).toBe('all');
  expect(chosen()).toEqual([2, 10, 6]);
  draft.toggleAllPlaylists();
  expect(chosen()).toEqual([6]);
  draft.filter = 'clubs';
  draft.toggleAllCrates();
  expect(chosen()).toEqual([6, 'Late']);
  draft.filter = '';
  // The other rows show up again: only some are ticked.
  expect([draft.playlistsState, draft.cratesState]).toEqual(['some', 'some']);
});

test('lists are sent as they are listed, not as they were ticked', async () => {
  for (const id of ['Top', 'Friday']) draft.toggleCrates(crateRow(id));
  for (const id of [5, 10, 6, 2]) draft.togglePlaylist(id);
  draft.folder = '/out';
  desktop.planNewExports.mockResolvedValueOnce(plan('a', 'b', 'c', 'd', 'e', 'f'));
  await planned();
  await draft.create();
  const playlists = [2, 10, 6, 5].map((id) => ({ kind: 'playlist', id }));
  const sources = [...playlists, list('Friday'), list('Top')];
  expect(desktop.createExports).toHaveBeenCalledWith('/out', sources, 'Export · 6 lists');
  // Back to the list, while the export runs.
  expect(app.savedExports.creating).toBe(null);
  expect(desktop.savedExports).toHaveBeenCalled();
  expect(app.exports.run).toBe(true);
});

test('only the answer for the latest selection counts', async () => {
  const slow = Promise.withResolvers<NewExportPlan>();
  desktop.planNewExports.mockReturnValueOnce(slow.promise);
  draft.toggleCrates(crateRow('Top'));
  draft.replan();
  draft.replan(); // changed again at once: asked for once
  await vi.advanceTimersByTimeAsync(200);
  expect(desktop.planNewExports.mock.calls).toEqual([[[list('Top')], undefined]]);
  draft.toggleCrates(crateRow('Friday'));
  draft.folder = '/out';
  desktop.planNewExports.mockResolvedValueOnce(plan('Friday', 'Top'));
  draft.replan();
  await vi.advanceTimersByTimeAsync(200);
  expect(desktop.planNewExports).toHaveBeenLastCalledWith([list('Friday'), list('Top')], '/out');
  slow.resolve(plan('Top'));
  await vi.advanceTimersByTimeAsync(0);
  expect(draft.plan?.lists.map((l) => l.subfolder)).toEqual(['Friday', 'Top']);
  expect(draft.planning).toBe(false);

  // Nothing chosen any more, while an answer is on its way.
  draft.replan();
  await vi.advanceTimersByTimeAsync(200);
  draft.toggleAllCrates();
  draft.toggleAllCrates();
  expect(chosen()).toEqual([]);
  draft.replan();
  await vi.advanceTimersByTimeAsync(500);
  expect([draft.plan, draft.planning]).toEqual([null, false]);
});

test('after an error everything stays selected', async () => {
  draft.toggleCrates(crateRow('Top'));
  draft.folder = '/out';
  await planned();
  desktop.createExports.mockRejectedValueOnce('/out is full');
  await draft.create();
  // Some may be saved already.
  expect(desktop.savedExports).toHaveBeenCalledTimes(1);
  expect(toasts.items.at(-1)?.message).toBe("Couldn't start the export: /out is full");
  expect(app.savedExports.creating).toBe(draft);
  expect([chosen(), draft.folder]).toEqual([['Top'], '/out']);
  await vi.advanceTimersByTimeAsync(200);
  expect(draft.blocked).toBe(null);
});

test('nothing is exported before the preview is right', async () => {
  draft.toggleCrates(crateRow('Top'));
  draft.folder = '/out';
  await planned();
  expect(draft.blocked).toBe(null);
  // At once, also before it is asked for again.
  draft.toggleCrates(crateRow('Friday'));
  expect(draft.blocked).toBe('Checking the selection…');
  await draft.create();
  expect(desktop.createExports).not.toHaveBeenCalled();

  // A failure is shown, and retrying helps.
  desktop.planNewExports.mockRejectedValueOnce('locked');
  await planned();
  expect([draft.planning, draft.planError]).toEqual([false, 'locked']);
  expect(draft.blocked).toMatch('retry');
  desktop.planNewExports.mockResolvedValueOnce(plan('a', 'b'));
  await planned();
  expect([draft.planError, draft.blocked]).toEqual([null, null]);

  // Another name can mean another subfolder.
  crates.items = crates.items.map((c) => (c.id === 'Top' ? { ...c, name: 'Renamed' } : c));
  expect(draft.planning).toBe(true);
});

test('a ticked list that is gone counts nowhere', async () => {
  for (const id of ['Top', 'Friday']) draft.toggleCrates(crateRow(id));
  desktop.planNewExports.mockResolvedValueOnce(plan('Friday', 'Top'));
  await planned();
  expect(draft.count).toBe(2);
  // Deleted here.
  crates.items = crates.items.filter((c) => c.id !== 'Top');
  expect([draft.count, draft.planning]).toEqual([1, true]);
  // Deleted where only the backend knows: the lists are read again.
  const left = crates.items.filter((c) => c.id !== 'Friday');
  fake.crates.mockResolvedValueOnce(left);
  desktop.planNewExports.mockResolvedValueOnce(plan());
  await planned();
  expect([draft.count, draft.sources.length]).toEqual([0, 0]);
  expect(draft.blocked).toBe('Choose at least one playlist or crate');
});

test('the export says why it cannot start', async () => {
  expect(draft.blocked).toBe('Choose at least one playlist or crate');
  draft.togglePlaylist(2);
  expect(draft.blocked).toBe('Choose a folder first');
  app.ui.settings = { downloadDir: '/out' } as AppState['ui']['settings'];
  await draft.chooseFolder();
  expect(draft.folder).toBe(null); // the download folder
  desktop.pickFolder.mockResolvedValueOnce('/other');
  await draft.chooseFolder();
  expect(desktop.pickFolder).toHaveBeenLastCalledWith('/out');
  await planned();
  expect(draft.blocked).toBe(null);
  desktop.pickFolder.mockResolvedValueOnce(null);
  await draft.chooseFolder(); // cancelled
  expect(draft.folder).toBe('/other');
  app.exports.restore([{ id: 3, kind: 'export', status: 'running' } as JobInfo]);
  expect(draft.blocked).toBe('An export is running');
});

test('the exports page is no track list and is not remembered', async () => {
  const { views, details, player } = app;
  player.nowPlaying = { id: 1 } as typeof player.nowPlaying;
  await views.selectView({ kind: 'exports' });
  await views.refresh();
  expect(desktop.savedExports).toHaveBeenCalledTimes(1);
  expect(fake.setLastView).not.toHaveBeenCalled();
  expect(fake.libraryCount).not.toHaveBeenCalled();
  expect([views.heading, views.subheading, views.isPaged, views.liveView]).toEqual([
    'Exports',
    '',
    false,
    false,
  ]);
  expect(views.filtered).toEqual([]);
  expect([details.detailTrack, details.tagTargets]).toEqual([null, []]);
});
