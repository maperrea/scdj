// The detail panel: the selected track, or the playing one when nothing is selected.
import { untrack } from 'svelte';
import type { TrackDetails, TrackRow } from '@scdj/types';
import type { AppState } from './appState.svelte';

function noDetails(id: number): TrackDetails {
  return {
    id,
    uploader: null,
    uploaderUrl: null,
    tags: [],
    label: null,
    released: null,
    uploadedAt: null,
    description: null,
    plays: null,
    likes: null,
    likedAt: null,
    playlists: [],
    crates: [],
  };
}

export class Details {
  detailsOpen = $state(true);
  details = $state<TrackDetails | null>(null);
  /** Bumped when the library changed, so the panel reloads. */
  detailsVersion = $state(0);
  /** None on the exports page: the panel is hidden there, so nothing acts on its track. */
  detailTrack = $derived.by((): TrackRow | null => {
    if (this.#app.views.view.kind === 'exports') return null;
    const selected = this.#app.views.filtered.find(
      (t): t is TrackRow => t !== null && t.id === this.#app.selection.selectedId,
    );
    return selected ?? this.#app.player.nowPlaying;
  });
  /** The tracks the selection stands for (loaded rows of the list shown), else the detail panel's track. */
  tagTargets = $derived.by((): TrackRow[] => {
    const { views, selection } = this.#app;
    const ids = selection.selectedIds;
    const rows = ids.size ? views.filtered.filter((t): t is TrackRow => !!t && ids.has(t.id)) : [];
    return rows.length ? rows : this.detailTrack ? [this.detailTrack] : [];
  });
  /** Its id: an edit replaces the row, which is no reason to load the details again. */
  #detailId = $derived(this.detailTrack?.id);
  #request = 0;
  readonly #app: AppState;

  constructor(app: AppState) {
    this.#app = app;
    $effect(() => {
      const id = this.#detailId;
      void this.detailsVersion;
      if (!this.detailsOpen || id === undefined) return;
      const request = ++this.#request;
      // The same track's details stay up while they are read again.
      if (untrack(() => this.details?.id) !== id) this.details = null;
      app.backend
        .trackDetails(id)
        .then((d) => {
          if (request === this.#request) this.details = d;
        })
        .catch(() => {
          if (request === this.#request) this.details = noDetails(id);
        });
    });
  }
}
