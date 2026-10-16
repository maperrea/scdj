// The volume and mute state, sent to the player as the slider moves.
import { errorMessage } from '@scdj/backend';
import type { AppSettings } from '@scdj/types';
import { notify } from '../toasts.svelte';
import type { AppState } from './appState.svelte';

// Dragging the slider sends about one change per 50 ms, and always the final value.
const VOLUME_INTERVAL_MS = 50;

export class Volume {
  volume = $state(100);
  muted = $state(false);
  // Set once the user changed them, so the saved settings arriving late don't overwrite that.
  #volumeTouched = false;
  #mutedTouched = false;
  #pending: number | null = null;
  #sentAt = 0;
  #timer: ReturnType<typeof setTimeout> | undefined;
  readonly #app: AppState;

  constructor(app: AppState) {
    this.#app = app;
  }

  /** The saved volume and mute (ignored for what the user changed meanwhile). */
  load(settings: AppSettings) {
    if (!this.#volumeTouched) this.volume = settings.volume;
    if (!this.#mutedTouched) this.muted = settings.muted;
  }

  #send() {
    this.#timer = undefined;
    if (this.#pending === null) return;
    const value = this.#pending;
    this.#pending = null;
    this.#sentAt = Date.now();
    void this.#app.backend.setVolume(value);
  }

  setVolume(value: number) {
    this.#volumeTouched = true;
    this.volume = value;
    if (this.muted) void this.setMuted(false); // moving the slider unmutes
    this.#pending = value;
    if (this.#timer !== undefined) return;
    const wait = VOLUME_INTERVAL_MS - (Date.now() - this.#sentAt);
    if (wait <= 0) this.#send();
    else this.#timer = setTimeout(() => this.#send(), wait);
  }

  async setMuted(next: boolean) {
    const before = this.muted;
    this.#mutedTouched = true;
    this.muted = next;
    try {
      await this.#app.backend.setMuted(next);
    } catch (e) {
      if (this.muted === next) this.muted = before;
      notify('error', `Couldn't change the sound: ${errorMessage(e)}`);
    }
  }
}
