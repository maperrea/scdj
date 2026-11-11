// Collecting every track of the list shown, for "Download all" and "Export to folder".
import type { TrackRow } from '@scdj/types';
import type { AppState } from './appState.svelte';
import { activeTagFilter, activeValueFilter } from './library.svelte';

/** The most rows `libraryRows` returns per call. */
const ROWS_CHUNK = 1000;

/** Every track of the paged list shown (not only the loaded pages), in its order. */
async function collectPaged(app: AppState): Promise<TrackRow[]> {
  const { backend, views } = app;
  const { query } = views.paged;
  const scope = views.pagedScope();
  const tagFilter = activeTagFilter();
  const valueFilter = activeValueFilter();
  const sort = views.paged.sort;
  const rows: TrackRow[] = [];
  // The snapshot of the order the list shows, if it has one; otherwise a sorted list asks
  // for its own. (The natural order has none: it pages by offset, and the ids are
  // deduplicated afterwards.)
  const ids =
    views.paged.order ??
    (sort ? await backend.libraryOrder(query, scope, sort, tagFilter, valueFilter) : null);
  if (!ids) {
    for (;;) {
      const page = await backend.libraryPage(
        rows.length,
        ROWS_CHUNK,
        query,
        scope,
        undefined,
        tagFilter,
        valueFilter,
      );
      rows.push(...page);
      if (page.length < ROWS_CHUNK) return rows;
    }
  }
  for (let i = 0; i < ids.length; i += ROWS_CHUNK) {
    rows.push(...(await backend.libraryRows(ids.slice(i, i + ROWS_CHUNK))));
  }
  return rows;
}

/**
 * The tracks of the list shown, in its order, with the name of the view. `null` if the
 * user moved on while they were collected (another view, search or filter): the list isn't
 * the one they asked about.
 */
export async function collectViewList(
  app: AppState,
): Promise<{ list: readonly (TrackRow | null)[]; viewName: string } | null> {
  const { views } = app;
  const { viewKey, heading: viewName, search, filterKey } = views;
  const list = views.isPaged ? await collectPaged(app) : views.filtered;
  if (views.viewKey !== viewKey || views.search !== search || views.filterKey !== filterKey) return null;
  return { list, viewName };
}
