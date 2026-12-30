// Collecting every track of the list shown, for "Download all" and "Export to folder".
import type { LibraryQuery, TrackRow } from '@scdj/types';
import type { PagedTracks } from '../pagedTracks.svelte';
import type { AppState } from './appState.svelte';

/** The most rows the backend returns per call. */
const ROWS_CHUNK = 1000;

/** Every track of a paged list (not only the loaded pages), in its order. */
async function collectPaged({ backend, sort, order }: PagedTracks, query: LibraryQuery): Promise<TrackRow[]> {
  const rows: TrackRow[] = [];
  // A re-sort may still be loading its order.
  const ids = sort && (order ?? (await backend.libraryOrder(query, sort)));
  if (ids) {
    for (let i = 0; i < ids.length; i += ROWS_CHUNK) {
      rows.push(...(await backend.libraryRows(ids.slice(i, i + ROWS_CHUNK))));
    }
    return rows;
  }
  // The natural order pages by offset; whoever gets the list drops repeated ids.
  for (;;) {
    const page = await backend.libraryPage(query, rows.length, ROWS_CHUNK);
    rows.push(...page);
    if (page.length < ROWS_CHUNK) return rows;
  }
}

/**
 * The tracks of the list shown, in its order, with its key and the view's name. `null` if the
 * user moved on while they were collected (another view, search or filter): the list isn't
 * the one they asked about.
 */
export async function collectViewList(
  app: AppState,
): Promise<{ list: readonly (TrackRow | null)[]; listKey: string; viewName: string } | null> {
  const { views, library } = app;
  const { listKey, heading: viewName, search, filterKey } = views;
  let list: readonly (TrackRow | null)[] = views.filtered;
  if (views.isPaged) {
    await library.pagedSettled();
    const { query } = library.paged;
    if (!query) return null;
    list = await collectPaged(library.paged, query);
  }
  if (views.listKey !== listKey || views.search !== search || views.filterKey !== filterKey) return null;
  return { list, listKey, viewName };
}
