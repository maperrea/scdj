// The SoundCloud session: who is logged in, whose profile is browsed, and the welcome screen.
import { errorMessage } from '@scdj/backend';
import type { Account, LoginMethod, LoginProgress, SessionState } from '@scdj/types';
import { notify } from '../toasts.svelte';
import type { AppState } from './appState.svelte';

export function describeLogin(progress: LoginProgress): string {
  switch (progress.step) {
    case 'windowOpened':
      return 'Log in in the window that opened; ScDJ continues automatically. Close the window to cancel.';
    case 'searching':
      return 'Looking for your SoundCloud login in your browser…';
    case 'browserOpened':
      return 'Opened soundcloud.com in your browser. Log in there (in Firefox or a Firefox-based browser) and ScDJ continues automatically. Already logged in? Reload the page.';
    case 'browserOpenFailed':
      return `Couldn't open your browser (${progress.error}). Open soundcloud.com and log in there.`;
  }
}

export class Session {
  readonly #app!: AppState;
  account = $state<Account | null>(null);
  sessionChecked = $state(false);
  profile = $state<string | null>(null);
  loggingIn = $state(false);
  loginMessage = $state<string | null>(null);
  /** SoundCloud couldn't be reached when the session was checked. */
  offline = $state(false);
  /** The welcome screen (login options) over the library, opened from the sidebar. */
  showWelcome = $state(false);
  /** Set when the session is saved in a file because no system keychain is running. */
  storageWarning = $state<string | null>(null);
  /** The session comes from the `SCDJ_SC_OAUTH_TOKEN` environment variable. */
  sessionFromEnv = $state(false);
  hasSoundCloud = $derived(
    this.account !== null || this.profile !== null || this.#app.library.linkedAccount !== null,
  );
  hasLibrary = $derived(this.hasSoundCloud || (this.#app.library.libraryTotal ?? 0) > 0);

  constructor(app: AppState) {
    this.#app = app;
  }

  #apply({ account, storageWarning, fromEnv }: Pick<SessionState, 'account' | 'storageWarning' | 'fromEnv'>) {
    this.account = account;
    this.storageWarning = storageWarning;
    this.sessionFromEnv = fromEnv;
  }

  async login(method: LoginMethod) {
    this.loggingIn = true;
    this.loginMessage = null;
    try {
      const state = await this.#app.backend.login(method);
      if (!state.account) return; // the login window was closed
      this.#apply(state);
      this.profile = null;
      this.showWelcome = false;
      this.offline = false;
      notify('success', `Logged in as ${state.account.username}.`);
      if (this.storageWarning) notify('warning', this.storageWarning);
      await this.#app.views.loadLibrary();
    } catch (e) {
      notify('error', `Login failed: ${errorMessage(e)}`);
    } finally {
      this.loggingIn = false;
      this.loginMessage = null;
    }
  }

  async checkSession() {
    try {
      const state = await this.#app.backend.sessionState();
      this.#apply(state);
      this.offline = state.offline;
      if (state.offline) {
        notify(
          'info',
          "Can't reach SoundCloud. Showing your library; playing and updating need a connection.",
        );
      } else if (state.problem) {
        notify('error', state.problem);
      }
    } catch (e) {
      notify('error', `Couldn't check the session: ${errorMessage(e)}`);
    }
  }

  async logout() {
    try {
      await this.#app.backend.logout();
    } catch (e) {
      notify('error', errorMessage(e));
    }
    this.#apply({ account: null, storageWarning: null, fromEnv: false });
    this.profile = null;
    await this.#app.views.loadLibrary();
  }

  async browse(who: string | null) {
    this.showWelcome = false;
    this.profile = who;
    await this.#app.views.loadLibrary();
  }
}
