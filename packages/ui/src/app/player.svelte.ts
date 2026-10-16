// Playback: the player state, the play queue and the transport (play, next, seek...), and
// what the player's events change (the queue moving on, playability, play counts).
import { untrack } from 'svelte';
import { SvelteMap } from 'svelte/reactivity';
import { errorMessage } from '@scdj/backend';
import type { LibraryScope, PlayRecorded, PlaybackState, TrackRow } from '@scdj/types';
import { PlayQueue } from '../queue.svelte';
import { tags } from '../tags.svelte';
import { notify } from '../toasts.svelte';
import { trackTable } from '../trackTable.svelte';
import type { AppState } from './appState.svelte';
import { activeTagFilter, pagedSource } from './library.svelte';

const MAX_FAILURES_IN_A_ROW = 5;
/** A track played longer than this restarts on "previous" instead of going back. */
export const RESTART_AFTER_MS = 3000;

export class Player {
  playback = $state<PlaybackState>({
    status: 'idle',
    trackId: null,
    positionMs: 0,
    durationMs: null,
    stream: null,
    previewOnly: false,
    error: null,
    drmOnly: false,
  });
  nowPlaying = $state<TrackRow | null>(null);
  // Waveforms of the tracks played this session (`null`: none), by track id.
  readonly #waveforms = new SvelteMap<number, number[] | null>();
  waveform = $derived(
    this.playback.trackId === null ? null : (this.#waveforms.get(this.playback.trackId) ?? null),
  );
  // Tracks whose waveform request failed (offline, server error); they're asked again on
  // their next play.
  readonly #waveformFailed = new Set<number>();
  // The track to get the waveform of: once playing has started (it has loaded the full
  // track by then; a failed or DRM-only play never gets here) and not for a preview (the
  // bar hides it). A primitive, so the effect below only runs when it changes, not with
  // every playback event.
  #waveformTrack = $derived(
    this.playback.trackId !== null &&
      (this.playback.status === 'playing' ||
        this.playback.status === 'paused' ||
        this.playback.status === 'ended') &&
      !this.playback.previewOnly
      ? this.playback.trackId
      : null,
  );
  // The play queue: what the next/previous keys and the end of a track move through.
  readonly queue = new PlayQueue();
  /** The track the queue is at (the one it last played). */
  #queueTrackId: number | null = null;
  /** Counts plays, so a next/previous that waited for rows doesn't override a newer play. */
  #playRequest = 0;
  /** The latest play that got its answer; an event of an older play is stale. */
  #settledRequest = 0;
  /** Tracks whose end already moved on, whose preload was asked, and failures in a row. */
  #advancedFor: number | null = null;
  #preloadedFor: number | null = null;
  #failedInARow = 0;
  #seekCount = 0;
  readonly #app: AppState;

  constructor(app: AppState) {
    this.#app = app;
    $effect(() => {
      const id = this.#waveformTrack;
      if (id === null) return;
      untrack(() => {
        if (this.#waveforms.has(id) && !this.#waveformFailed.has(id)) return;
        this.#waveformFailed.delete(id);
        // Remember the miss at once, so the same track isn't asked for again while loading.
        this.#waveforms.set(id, null);
        app.backend
          .waveform(id)
          .then((samples) => this.#waveforms.set(id, samples))
          .catch(() => this.#waveformFailed.add(id));
      });
    });
  }

  /** Identifies the list shown, for the queue (see `PlayQueue.matches`). */
  listKey(): string {
    return this.#listKey();
  }

  /** Identifies the list shown, for the queue (library lists are by their loaded query). */
  #listKey(): string {
    const { views, library } = this.#app;
    const view = views.view;
    const order = trackTable.sortId;
    const filter = tags.filterKey;
    if (view.kind === 'notHeard')
      return `notHeard|${library.notHeardMark}|${views.paged.query}|${order}|${filter}`;
    if (view.kind === 'tag' || view.kind === 'tagCategory') {
      return `${views.viewKey}|${views.paged.query}|${order}|${filter}`;
    }
    return views.isPaged
      ? `${view.kind}|${views.paged.query}|${order}|${filter}`
      : `${views.viewKey}|${views.search}|${order}|${filter}`;
  }

  /** Makes the queue the list shown, at `track`; `false` if the track isn't in it. */
  #queueFromView(track: TrackRow | null): boolean {
    const { backend, views, library } = this.#app;
    const view = views.view;
    const filtered = views.filtered;
    const queue = this.queue;
    const index = track ? filtered.findIndex((t) => t?.id === track.id) : -1;
    if (track && index < 0) return false;
    const key = this.#listKey();
    if (views.isPaged) {
      // The queue's own copy may be out of date (the library changed meanwhile).
      // The queue matches what is on screen: same snapshot of the play history.
      const scope: LibraryScope | undefined =
        view.kind === 'notHeard'
          ? library.notHeardScope()
          : view.kind === 'untagged'
            ? library.untaggedScope()
            : view.kind === 'tag' || view.kind === 'tagCategory'
              ? library.taggedScope
              : undefined;
      // The queue keeps the tag filter it was made with, whatever the filter is later.
      const tagFilter = activeTagFilter();
      // ...and in the order shown, from the same snapshot.
      if (queue.matches(key) && (!track || queue.loadedRow(index)?.id === track.id)) {
        queue.moveTo(index);
      } else {
        queue.setLibrary(
          key,
          pagedSource(
            backend,
            () => scope,
            () => tagFilter,
          ),
          views.paged.query,
          views.paged.sort,
          views.paged.order,
          index,
        );
      }
    } else {
      queue.setRows(key, filtered as TrackRow[], index);
    }
    return true;
  }

  async play(track: TrackRow, fromQueue = false) {
    const { backend, selection, feed } = this.#app;
    if (track.unavailable) {
      notify('info', 'This track is deleted or private on SoundCloud.');
      return;
    }
    const request = ++this.#playRequest;
    this.#advancedFor = null;
    this.#preloadedFor = null;
    if (!fromQueue) {
      this.#failedInARow = 0;
      // A track from outside the shown list (e.g. the playing one) leaves no queue.
      if (!this.#queueFromView(track)) this.queue.clear();
    }
    this.#queueTrackId = track.id;
    this.nowPlaying = track;
    // The selection follows the playing track in the list it is queued from.
    if (!fromQueue || this.queue.matches(this.#listKey())) selection.selectedId = track.id;
    if (track.feed && !track.feed.seen) void feed.markSeen([track], true);
    try {
      this.playback = await backend.play(track.id);
      this.#settledRequest = request;
    } catch (e) {
      this.#settledRequest = request;
      // The error event came first: it says whether this track is DRM-only.
      const drmOnly =
        this.playback.trackId === track.id && this.playback.status === 'error' && this.playback.drmOnly;
      if (fromQueue && drmOnly && request === this.#playRequest) {
        // Skipping DRM-only tracks while previewing is routine: no toast for each.
        this.queue.markUnplayable(track.id);
        if (++this.#failedInARow >= MAX_FAILURES_IN_A_ROW) {
          notify('info', `Stopped skipping after ${MAX_FAILURES_IN_A_ROW} tracks that can't be played.`);
        } else {
          void this.playNext(true);
        }
      } else {
        notify('error', `Can't play “${track.title}”: ${errorMessage(e)}`);
      }
    }
  }

  /** Plays the next track of the queue (built from the shown list if there is none). */
  async playNext(auto = false) {
    const { views, selection } = this.#app;
    // Moving on by itself needs a queue that holds the track that was playing.
    if (
      this.queue.index < 0 &&
      (auto || !this.#queueFromView(views.filtered.find((t) => t?.id === selection.selectedId) ?? null))
    ) {
      return;
    }
    const request = this.#playRequest;
    const track = await this.queue.next();
    if (track && request === this.#playRequest) await this.play(track, true);
  }

  /** Plays the previous track; after the first seconds of a track it restarts it instead. */
  async playPrevious() {
    const { views, selection } = this.#app;
    const active = this.playback.status === 'playing' || this.playback.status === 'paused';
    if (active && this.playback.positionMs > RESTART_AFTER_MS) {
      void this.seek(0);
      return;
    }
    if (
      this.queue.index < 0 &&
      !this.#queueFromView(views.filtered.find((t) => t?.id === selection.selectedId) ?? null)
    ) {
      return;
    }
    const request = this.#playRequest;
    const track = await this.queue.previous();
    if (request !== this.#playRequest) return;
    if (track) await this.play(track, true);
    else if (active) void this.seek(0);
  }

  async toggle() {
    const { backend, views, selection } = this.#app;
    try {
      if (this.playback.status === 'playing') {
        this.playback = await backend.pause();
      } else if (this.playback.status === 'paused') {
        this.playback = await backend.resume();
      } else {
        const filtered = views.filtered;
        const track =
          filtered.find((t) => t?.id === selection.selectedId) ??
          this.nowPlaying ??
          filtered.find((t) => t !== null);
        if (track) await this.play(track);
      }
    } catch (e) {
      notify('error', errorMessage(e));
    }
  }

  /** Jumps by `deltaMs` (negative: back), within the track. Only while a track is loaded. */
  seekBy(deltaMs: number) {
    this.seekTo(this.playback.positionMs + deltaMs);
  }

  seekTo(positionMs: number) {
    if (this.playback.status !== 'playing' && this.playback.status !== 'paused') return;
    const end = this.playback.durationMs ?? Infinity;
    void this.seek(Math.round(Math.min(Math.max(positionMs, 0), end)));
  }

  async seek(positionMs: number) {
    // Show the jump right away; the next playback event confirms it. Further seeks
    // (arrow-key repeats) start from this position.
    const mine = ++this.#seekCount;
    this.playback = { ...this.playback, positionMs };
    try {
      const result = await this.#app.backend.seek(positionMs);
      // An older answer must not undo the position of a newer seek.
      if (mine === this.#seekCount) this.playback = result;
    } catch (e) {
      notify('error', errorMessage(e));
    }
  }

  async stop() {
    this.#playRequest++;
    this.playback = await this.#app.backend.stop();
  }

  /** The queue's track ended: go on with the next one; or get the next one ready. */
  #advanceQueue(state: PlaybackState) {
    const id = state.trackId;
    if (id === null || id !== this.#queueTrackId) return;
    if (state.status === 'playing') {
      this.#failedInARow = 0;
      // The first time: get the next track ready, so it starts at once.
      if (this.#preloadedFor !== id) {
        this.#preloadedFor = id;
        void this.queue
          .peekNext()
          .then((next) => {
            if (next && this.#queueTrackId === id && next.id !== id)
              return this.#app.backend.preload(next.id);
          })
          .catch(() => {});
      }
      return;
    }
    // Only the end of a play that already got its answer counts.
    if (state.status !== 'ended' || this.#advancedFor === id || this.#settledRequest !== this.#playRequest) {
      return;
    }
    this.#advancedFor = id;
    void this.playNext(true);
  }

  onPlayback(state: PlaybackState) {
    this.playback = state;
    if (state.trackId === null) return;
    this.#advanceQueue(state);
    // Playing tells for sure what the DRM badge only guesses from the stream formats.
    const rows = this.#app.rows;
    if (state.status === 'error' && state.drmOnly) {
      rows.setPlayability(state.trackId, 'drm');
    } else if (state.status === 'playing') {
      rows.setPlayability(state.trackId, state.previewOnly ? 'preview' : 'full', 'drm');
    }
  }

  /** Shows a new play count wherever the track is listed. */
  onPlayRecorded(recorded: PlayRecorded) {
    this.#app.rows.patchRows(
      new Map([[recorded.trackId, { playCount: recorded.playCount, lastPlayedAt: recorded.lastPlayedAt }]]),
    );
    void this.#app.library.refreshNotHeardCount();
  }
}
