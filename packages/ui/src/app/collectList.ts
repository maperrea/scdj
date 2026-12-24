// Collecting every track of the list shown, for "Download all" and "Export to folder".
import type { TrackRow } from '@scdj/types';
import type { PagedTracks } from '../pagedTracks.svelte';
import type { AppState } from './appState.svelte';

/** The most rows the backend returns per call. */
const ROWS_CHUNK = 1000;

/** Every track of a paged list (not only the loaded pages), in its order. */
async function collectPaged({ backend, query, order }: PagedTracks): Promise<TrackRow[]> {
  const rows: TrackRow[] = [];
  if (order) {
    for (let i = 0; i < order.length; i += ROWS_CHUNK) {
      rows.push(...(await backend.libraryRows(order.slice(i, i + ROWS_CHUNK))));
    }
    return rows;
  }
  // The natural order pages by offset; whoever gets the list drops repeated ids.
  for (;;) {
    const page = await backend.libraryPage(query ?? {}, rows.length, ROWS_CHUNK);
    rows.push(...page);
    if (page.length < ROWS_CHUNK) return rows;
  }
}

/**
 * The tracks of the list shown, in its order, with the name of the view. `null` if the
 * user moved on while they were collected (another view, search or filter): the list isn't
 * the one they asked about.
 */
export async function collectViewList(
  app: AppState,
): Promise<{ list: readonly (TrackRow | null)[]; viewName: string } | null> {
  const { views, library } = app;
  const { viewKey, heading: viewName, search, filterKey } = views;
  const list = views.isPaged ? await collectPaged(library.paged) : views.filtered;
  if (views.viewKey !== viewKey || views.search !== search || views.filterKey !== filterKey) return null;
  return { list, viewName };
}
