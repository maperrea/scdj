// Putting together new exports: which playlists and crates, into which folder, and what that
// would do (the subfolder each list gets comes from the backend).
import { errorMessage } from '@scdj/backend';
import type { Crate, ExportSource, NewExportPlan, PlaylistRow } from '@scdj/types';
import { SvelteSet } from 'svelte/reactivity';
import { crates } from '../crates.svelte';
import { byTitle, plural } from '../format';
import type { AppState } from './appState.svelte';

/** How long the selection must stay the same before the backend is asked what it would do. */
const PLAN_AFTER_MS = 200;

/** How many of the lists a checkbox stands for are ticked. */
type Ticked = 'all' | 'some' | 'none';

/** A row of the crate tree. */
export interface CrateRow {
  item: Crate;
  depth: number;
  /** The crates it stands for: itself, or for a folder all those below it that are listed. */
  listed: string[];
  /** Like `listed`, with those the filter hides. */
  all: string[];
}

/** Ignoring case and accents. */
const plain = (text: string) => text.normalize('NFD').replace(/\p{M}/gu, '').toLowerCase();

export class NewExports {
  /** The playlists saved in the library: own ones, then liked ones, like in the sidebar. `null` until they are read. */
  playlists = $state.raw<PlaylistRow[] | null>(null);
  /** Why they couldn't be read. */
  loadError = $state<string | null>(null);
  filter = $state('');
  folder = $state<string | null>(null);
  /** What the selection would do, as last answered. */
  plan = $state.raw<NewExportPlan | null>(null);
  planError = $state<string | null>(null);
  /** The `planKey` that `plan` or `planError` is the answer for. */
  #answered = $state<string | null>(null);
  readonly #playlistIds = new SvelteSet<number>();
  readonly #crateIds = new SvelteSet<string>();
  #filterText = $derived(plain(this.filter.trim()));
  #loads = 0;
  #plans = 0;
  #timer: ReturnType<typeof setTimeout> | undefined;
  readonly #app: AppState;

  /** The playlists that pass the filter. */
  playlistRows = $derived((this.playlists ?? []).filter((p) => this.#matches(p.title)));
  /** The crate tree without what the filter hides: a folder shows if a crate below it does. */
  crateRows = $derived(this.#branch(null, 0));
  /** The lists chosen, in the order they are listed: playlists, then crates. */
  sources = $derived.by((): ExportSource[] => [
    ...(this.playlists ?? [])
      .filter((p) => this.#playlistIds.has(p.id))
      .map(({ id }) => ({ kind: 'playlist', id }) as const),
    ...this.#cratesBelow(null)
      .filter((c) => this.#crateIds.has(c.id))
      .map(({ id }) => ({ kind: 'crate', id }) as const),
  ]);
  /** Changes with what the plan depends on: the lists, their names and sizes, and the folder. */
  planKey = $derived(
    JSON.stringify([this.sources, this.sources.map((source) => this.#describe(source)), this.folder]),
  );
  /** The plan isn't the one for the selection (yet). */
  planning = $derived(this.sources.length > 0 && this.#answered !== this.planKey);
  /** How many lists would be exported. The backend can know that one was deleted before this does. */
  count = $derived(this.planning || !this.plan ? this.sources.length : this.plan.lists.length);

  constructor(app: AppState) {
    this.#app = app;
  }

  #matches(text: string): boolean {
    return plain(text).includes(this.#filterText);
  }

  /** The crates inside a folder (`null`: all), at any depth, in the order of the tree. */
  #cratesBelow(folderId: string | null): Crate[] {
    return crates
      .children(folderId)
      .flatMap((item) => (item.kind === 'folder' ? this.#cratesBelow(item.id) : [item]));
  }

  /** A crate matches by its path, so a folder's name finds everything in it. */
  #branch(folderId: string | null, depth: number): CrateRow[] {
    return crates.children(folderId).flatMap((item): CrateRow[] => {
      if (item.kind === 'crate') {
        return this.#matches(crates.path(item.id))
          ? [{ item, depth, listed: [item.id], all: [item.id] }]
          : [];
      }
      const below = this.#branch(item.id, depth + 1);
      const listed = below.filter((row) => row.item.kind === 'crate').map((row) => row.item.id);
      if (listed.length === 0 && this.#filterText) return [];
      return [{ item, depth, listed, all: this.#cratesBelow(item.id).map((c) => c.id) }, ...below];
    });
  }

  /** Reads the playlists (again). Not those of `Views`, which can be a browsed profile's. */
  async load() {
    const request = ++this.#loads;
    try {
      const { own, liked } = await this.#app.backend.libraryPlaylists();
      if (request !== this.#loads) return;
      this.playlists = [...[...own].sort(byTitle), ...[...liked].sort(byTitle)];
      this.loadError = null;
    } catch (e) {
      if (request === this.#loads) this.loadError = errorMessage(e);
    }
  }

  playlistTicked(id: number): boolean {
    return this.#playlistIds.has(id);
  }

  togglePlaylist(id: number) {
    if (!this.#playlistIds.delete(id)) this.#playlistIds.add(id);
  }

  /** Whether everything a row of the crate tree stands for is ticked, or only some of it. */
  crateState({ all }: CrateRow): Ticked {
    return stateOf(this.#crateIds, all);
  }

  /** Ticks a crate, or every crate listed below a folder; unticks them if all of them are. */
  toggleCrates({ listed }: Pick<CrateRow, 'listed'>) {
    toggleAll(this.#crateIds, listed);
  }

  /** Whether the rows of a group that pass the filter are ticked, or only some of them. */
  get playlistsState(): Ticked {
    return stateOf(this.#playlistIds, this.#playlistsListed);
  }

  get cratesState(): Ticked {
    return stateOf(this.#crateIds, this.#cratesListed);
  }

  /** Ticks (or unticks) the rows that pass the filter; the others stay as they are. */
  toggleAllPlaylists() {
    toggleAll(this.#playlistIds, this.#playlistsListed);
  }

  toggleAllCrates() {
    toggleAll(this.#crateIds, this.#cratesListed);
  }

  get #playlistsListed(): number[] {
    return this.playlistRows.map((p) => p.id);
  }

  get #cratesListed(): string[] {
    return this.crateRows.filter((row) => row.item.kind === 'crate').map((row) => row.item.id);
  }

  async chooseFolder() {
    this.folder = (await this.#app.exports.pickFolder()) ?? this.folder;
  }

  /** Asks what the selection would do, unless it changes again within a moment. */
  replan() {
    clearTimeout(this.#timer);
    const request = ++this.#plans;
    const { sources, folder, planKey } = this;
    const { desktop, backend } = this.#app;
    this.#answered = null;
    if (!desktop || sources.length === 0) {
      this.plan = null;
      this.planError = null;
      return;
    }
    this.#timer = setTimeout(async () => {
      try {
        const plan = await desktop.planNewExports(sources, folder ?? undefined);
        if (request !== this.#plans) return;
        this.plan = plan;
        this.planError = null;
        if (plan.lists.length < sources.length) {
          void this.load();
          void crates.load(backend);
        }
      } catch (e) {
        if (request !== this.#plans) return;
        this.plan = null;
        this.planError = errorMessage(e);
      }
      this.#answered = planKey;
    }, PLAN_AFTER_MS);
  }

  /** Why the export can't start; `null` if it can. */
  get blocked(): string | null {
    if (this.count === 0) return 'Choose at least one playlist or crate';
    if (this.folder === null) return 'Choose a folder first';
    if (this.#app.exports.busy) return 'An export is running';
    if (this.planning) return 'Checking the selection…';
    if (this.planError !== null) return "The selection couldn't be checked: retry above";
    return null;
  }

  /** Starts the export and goes back to the list; after an error everything stays as it was. */
  async create() {
    const { exports, savedExports } = this.#app;
    const { sources, folder } = this;
    if (this.blocked || folder === null) return;
    const [only] = sources;
    const name = this.count === 1 ? this.#nameOf(only) : plural(this.count, 'list');
    if (await exports.create(folder, sources, name)) {
      if (savedExports.creating === this) savedExports.creating = null;
    } else {
      this.replan();
    }
    // Also after an error: some may be saved already.
    await savedExports.refresh();
  }

  #nameOf(source: ExportSource): string {
    if (source.kind === 'crate') return crates.path(source.id);
    return this.#playlistOf(source)?.title ?? '1 list';
  }

  #playlistOf(source: ExportSource): PlaylistRow | undefined {
    return source.kind === 'playlist' ? this.playlists?.find((p) => p.id === source.id) : undefined;
  }

  #describe(source: ExportSource): [string, number | undefined] {
    const row = source.kind === 'crate' ? crates.byId.get(source.id) : this.#playlistOf(source);
    return [this.#nameOf(source), row?.trackCount];
  }
}

function stateOf<T>(ticked: ReadonlySet<T>, ids: T[]): Ticked {
  const count = ids.filter((id) => ticked.has(id)).length;
  return count === 0 ? 'none' : count === ids.length ? 'all' : 'some';
}

function toggleAll<T>(ticked: Set<T>, ids: T[]) {
  const untick = stateOf(ticked, ids) === 'all';
  for (const id of ids) {
    if (untick) ticked.delete(id);
    else ticked.add(id);
  }
}
