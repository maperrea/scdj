// Tap tempo: tapping a key (or the detail panel's button) in time with the music sets the
// BPM of the playing track (or, when nothing plays, of the focused row). The series' logic
// is in `tapTempo.ts`; this store picks the target, shows the running result in a toast
// and saves it once the tapping stops.
import type { TrackRow } from '@scdj/types';
import { notify } from '../toasts.svelte';
import { formatBpm } from '../trackColumns';
import { SERIES_GAP_MS, TapTempo } from '../tapTempo';
import type { AppState } from './appState.svelte';

const TOAST_GROUP = 'tap-tempo';
const OUT_OF_RANGE = 'Tap tempo: out of range (20–300 BPM)';
const OUT_OF_RANGE_SAVED = 'Tap tempo: out of range (20–300 BPM), nothing saved';

export class Tapping {
  readonly #tempo = new TapTempo();
  #targetId: number | null = null;
  /** The row tapped on, for when it has left the lists by the time the series ends. */
  #targetRow: TrackRow | null = null;
  #timer: ReturnType<typeof setTimeout> | undefined;
  readonly #app: AppState;

  constructor(app: AppState) {
    this.#app = app;
  }

  /** The row a tap from the keyboard is for: the playing (or paused) track, else the focused row. */
  #keyboardTarget(): TrackRow | null {
    const { player, views, selection } = this.#app;
    const { status, trackId } = player.playback;
    if ((status === 'playing' || status === 'paused') && trackId !== null) {
      return this.#row(trackId) ?? null;
    }
    return views.filtered.find((t): t is TrackRow => !!t && t.id === selection.selectedId) ?? null;
  }

  /** The current version of a row (the one the lists hold, which edits patch). */
  #row(id: number): TrackRow | undefined {
    const { views, player } = this.#app;
    const listed = views.filtered.find((t): t is TrackRow => !!t && t.id === id);
    return listed ?? (player.nowPlaying?.id === id ? player.nowPlaying : undefined);
  }

  /**
   * Counts a tap. `track` is the track to set (the detail panel's); without it the playing
   * track or the focused row is. `timeMs` is the event's time stamp, which is more exact
   * than the moment this runs.
   */
  tap(track?: TrackRow | null, timeMs: number = performance.now()) {
    const target = track ?? this.#keyboardTarget();
    if (!target || target.unavailable) return;
    // Another track: the old series is dropped (it never ended, so nothing is saved).
    if (this.#targetId !== target.id) this.#tempo.reset();
    this.#targetId = target.id;
    this.#targetRow = target;
    const bpm = this.#tempo.tap(timeMs);
    clearTimeout(this.#timer);
    this.#timer = setTimeout(() => void this.#finish(), SERIES_GAP_MS);
    const message =
      this.#tempo.status === 'outOfRange'
        ? OUT_OF_RANGE
        : bpm === null
          ? 'Tap tempo: keep tapping…'
          : `Tap tempo: ${formatBpm(bpm)} BPM — keep tapping`;
    notify('info', message, [], TOAST_GROUP);
  }

  /** Tapping stopped: the result becomes the track's BPM. */
  async #finish() {
    const id = this.#targetId;
    const stored = this.#targetRow;
    const bpm = this.#tempo.bpm;
    const status = this.#tempo.status;
    this.#tempo.reset();
    this.#targetId = null;
    this.#targetRow = null;
    this.#timer = undefined;
    // The row may have left the view during the wait; the one tapped on stands in then.
    const track = id === null ? undefined : (this.#row(id) ?? stored ?? undefined);
    if (!track || bpm === null) {
      const message = status === 'outOfRange' ? OUT_OF_RANGE_SAVED : 'Tap tempo: too few taps, nothing saved';
      notify('info', message, [], TOAST_GROUP);
      return;
    }
    const previous = track.bpm;
    // Saved even when it equals SoundCloud's BPM (a tapped value is the user's own now),
    // but not when it is the user's BPM already.
    if (previous === bpm) {
      notify('info', `BPM is already ${formatBpm(bpm)} · ${track.title}`, [], TOAST_GROUP);
      return;
    }
    const saved = await this.#app.edits.editField(track, { field: 'bpm', value: bpm });
    if (!saved) return; // the error toast says why
    const added = track.inLibrary === false ? ' (added to the library)' : '';
    notify(
      'success',
      `BPM set to ${formatBpm(bpm)} · ${track.title}${added}`,
      [
        {
          label: 'Undo',
          run: () => {
            // Only while it is still the tapped value; a later edit stays. (A row that is
            // in no list any more can't have been edited since, as far as we can tell.)
            const current = this.#row(track.id);
            if (current && current.bpm !== bpm) {
              notify('info', 'BPM changed since, not undone', [], TOAST_GROUP);
              return;
            }
            void this.#app.edits.editField(current ?? track, { field: 'bpm', value: previous });
          },
        },
      ],
      TOAST_GROUP,
    );
  }
}
