// Tagging tracks: the tag hotkeys, toggling a tag on the selection, and following the
// tag manager (deleted or merged tags).
import { untrack } from 'svelte';
import { errorMessage } from '@scdj/backend';
import type { TagDto, TrackRow, TrackTagsDto } from '@scdj/types';
import { tags } from '../tags.svelte';
import { notify } from '../toasts.svelte';
import type { AppState } from './appState.svelte';

/** Quiet time (ms) after a tag toggle before the counts are read again. */
const COUNT_RELOAD_DELAY = 250;

export class Tagging {
  /** Tag changes run one after the other: each one reads the tracks' state the last one left. */
  #tagChain: Promise<void> = Promise.resolve();
  /** The trailing reload of the counts after toggles. */
  #countsTimer: ReturnType<typeof setTimeout> | undefined;
  readonly #app: AppState;

  constructor(app: AppState) {
    this.#app = app;
    // A tag view whose tag was deleted (in the tag manager) falls back to All tracks.
    $effect(() => {
      const current = app.views.view;
      const gone = current.kind === 'tag' && !tags.tagById(current.id);
      if (gone) untrack(() => void app.views.selectView({ kind: 'library' }));
    });
  }

  /** Tags the tracks with the tag, or removes it when they all have it. */
  toggleTag(tag: TagDto, rows: TrackRow[] = this.#app.details.tagTargets): Promise<void> {
    const ids = rows.filter((t) => !t.unavailable).map((t) => t.id);
    if (ids.length === 0) return Promise.resolve();
    this.#tagChain = this.#tagChain.then(() => this.#applyTagToggle(tag, ids, rows));
    return this.#tagChain;
  }

  async #applyTagToggle(tag: TagDto, ids: number[], asked: TrackRow[]) {
    const { backend, views, library, rows, details, player } = this.#app;
    // The state now, after earlier toggles: the rows asked for may be stale.
    const wanted = new Set(ids);
    const current = new Map<number, TrackRow>();
    for (const t of views.filtered) if (t && wanted.has(t.id)) current.set(t.id, t);
    const nowPlaying = player.nowPlaying;
    if (nowPlaying && wanted.has(nowPlaying.id) && !current.has(nowPlaying.id)) {
      current.set(nowPlaying.id, nowPlaying);
    }
    const targets = ids.map((id) => current.get(id) ?? asked.find((t) => t.id === id)!);
    const on = !targets.every((t) => t.tagIds.includes(tag.id));
    let result: TrackTagsDto[];
    try {
      result = await backend.setTrackTag(tag.id, ids, on);
    } catch (e) {
      notify('error', `Couldn't ${on ? 'tag' : 'untag'}: ${errorMessage(e)}`, [], 'tag');
      // Part of it may have been done (tracks added to the library): show what is stored.
      await Promise.all([tags.load(backend), library.loadLibraryCounts()]);
      return;
    }
    // Exclusive children change other tags too, so rows take the full answer.
    rows.patchRows(new Map(result.map((r) => [r.id, { tagIds: r.tagIds, inLibrary: r.inLibrary }])));
    if (on && targets.some((t) => !t.inLibrary)) details.detailsVersion++;
    const what = targets.length === 1 ? `“${targets[0].title}”` : `${targets.length} tracks`;
    notify('info', `${tag.name}: ${on ? 'tagged' : 'untagged'} ${what}`, [], 'tag');
    // The counts moved (tag sizes, the library's size, untagged tracks). Reading them takes
    // long on a big library, so it happens once after a burst, outside the chain.
    this.#scheduleCountReload();
  }

  #scheduleCountReload() {
    clearTimeout(this.#countsTimer);
    this.#countsTimer = setTimeout(() => {
      const { backend, library } = this.#app;
      void Promise.all([tags.load(backend), library.loadLibraryCounts()]);
    }, COUNT_RELOAD_DELAY);
  }

  /**
   * Tags were managed: lists drop or rename the tags that went away, and the counts move.
   * `structural`: tags moved, merged or went away, which changes what a tag view or the tag
   * filter matches in the lists that are read by page.
   */
  onTagsChanged(remap?: Map<string, string | null>, structural = false) {
    const { views, feed, library, sc, rows, player } = this.#app;
    if (remap?.size) {
      const kept = tags.filter.tagIds.flatMap((id) => {
        const to = remap.has(id) ? remap.get(id) : id;
        return to ? [to] : [];
      });
      tags.filter.tagIds = [...new Set(kept)];
      const changes = new Map<number, Partial<TrackRow>>();
      const visit = (list: (TrackRow | null)[]) => {
        for (const t of list) {
          if (!t || changes.has(t.id) || !t.tagIds.some((id) => remap.has(id))) continue;
          const mapped = new Set<string>();
          for (const id of t.tagIds) {
            const to = remap.has(id) ? remap.get(id) : id;
            if (to) mapped.add(to);
          }
          changes.set(t.id, { tagIds: tags.sortIds([...mapped]) });
        }
      };
      visit(library.library.rows);
      visit(library.notHeard.rows);
      visit(library.untagged.rows);
      visit(library.tagged.rows);
      visit(views.likes ?? []);
      visit(feed.feed ?? []);
      for (const list of Object.values(views.playlistTracks)) visit(list);
      for (const list of Object.values(views.crateTracks)) visit(list);
      for (const list of Object.values(sc.remoteTracks)) visit(list);
      visit(sc.scSearch?.tracks ?? []);
      visit([player.nowPlaying]);
      if (changes.size) rows.patchRows(changes);
    }
    const view = views.view;
    const merged = view.kind === 'tag' ? remap?.get(view.id) : undefined;
    if (merged) {
      // The tag the view shows was merged into another: follow it.
      void views.selectView({ kind: 'tag', id: merged });
    } else if (structural && views.isPaged && (view.kind === 'tag' || tags.filterKey)) {
      // Lists in memory re-filter live; the paged ones are read again.
      void library.reloadLibrary();
    } else {
      void library.loadLibraryCounts();
    }
  }

  /** Toggles the tag in a slot (a number key) on the selection; `false` if the slot is empty. */
  tagSlot(digit: number): boolean {
    const tag = tags.slotTag(digit);
    if (!tag) return false;
    void this.toggleTag(tag, this.#app.details.tagTargets);
    return true;
  }

  switchTagParent(delta: 1 | -1) {
    const parent = tags.step(delta);
    if (parent) notify('info', `Tags under: ${tags.path(parent.id)}`);
  }
}
