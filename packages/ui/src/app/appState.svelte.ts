// The app's state, split into stores by topic. The stores are interlinked (a view shows
// lists from several of them, playing changes rows in all of them), so each gets this root
// and reaches the others through it when it runs, never while it is constructed.
import type { ScdjBackend } from '@scdj/backend';
import { Crating } from './crating.svelte';
import { Details } from './details.svelte';
import { Drag } from './drag.svelte';
import { Downloads } from './downloads.svelte';
import { Edits } from './edits.svelte';
import { Exports } from './exports.svelte';
import { Feed } from './feed.svelte';
import { Importer } from './importer.svelte';
import { LibraryState } from './library.svelte';
import { Player } from './player.svelte';
import { Rows } from './rows.svelte';
import { ScSearch } from './scSearch.svelte';
import { SelectedRows } from './selectedRows.svelte';
import { Session } from './session.svelte';
import { Tagging } from './tagging.svelte';
import { Tapping } from './tapping.svelte';
import { AppUi } from './ui.svelte';
import { Views } from './views.svelte';
import { Volume } from './volume.svelte';

export class AppState {
  readonly backend: ScdjBackend;
  /** The filter field (Ctrl+F focuses it); bound by the header. */
  searchInput: HTMLInputElement | undefined = $state();
  readonly session: Session;
  readonly library: LibraryState;
  readonly views: Views;
  readonly sc: ScSearch;
  readonly feed: Feed;
  readonly rows: Rows;
  readonly selection: SelectedRows;
  readonly details: Details;
  readonly player: Player;
  readonly volume: Volume;
  readonly downloads: Downloads;
  readonly exports: Exports;
  readonly edits: Edits;
  readonly tagging: Tagging;
  readonly tapping: Tapping;
  readonly crating: Crating;
  readonly drag: Drag;
  readonly importer: Importer;
  readonly ui: AppUi;

  constructor(backend: ScdjBackend) {
    this.backend = backend;
    // Effects run in the order they are created, so these stores come in the order their
    // effects must run: selection (2), details, player (waveform), library (filter), edits (2), tagging.
    this.selection = new SelectedRows(this);
    this.details = new Details(this);
    this.player = new Player(this);
    this.library = new LibraryState(this);
    this.edits = new Edits(this);
    this.tagging = new Tagging(this);
    this.tapping = new Tapping(this);
    this.crating = new Crating(this);
    this.drag = new Drag(this);
    this.session = new Session(this);
    this.views = new Views(this);
    this.sc = new ScSearch(this);
    this.feed = new Feed(this);
    this.rows = new Rows(this);
    this.volume = new Volume(this);
    this.downloads = new Downloads(this);
    this.exports = new Exports(this);
    this.importer = new Importer(this);
    this.ui = new AppUi(this);
  }

  get desktop() {
    return this.backend.desktop;
  }
}
