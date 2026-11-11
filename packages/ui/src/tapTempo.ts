// Tap tempo: the BPM of a series of taps. Plain logic (timestamps in, BPM out), no Svelte.

/** A longer pause between two taps starts a new series. */
export const SERIES_GAP_MS = 2000;
/** Closer taps are a bounce of the key or button, not a beat (400 BPM). */
const MIN_INTERVAL_MS = 150;
/** The BPM comes from the last this many taps, so a drifting tempo is followed. */
const MAX_TAPS = 16;
/** At least this many taps (three intervals) before a BPM is given. */
const MIN_TAPS = 4;
/** The BPM a track can have (like the backend's check). */
const BPM_MIN = 20;
const BPM_MAX = 300;

export class TapTempo {
  #taps: number[] = [];

  /** How many taps the series has. */
  get count(): number {
    return this.#taps.length;
  }

  /** The BPM of the series so far, whatever its size: `null` until 4 taps. */
  get rawBpm(): number | null {
    const taps = this.#taps;
    if (taps.length < MIN_TAPS) return null;
    const mean = (taps[taps.length - 1] - taps[0]) / (taps.length - 1);
    return Math.round((60000 / mean) * 10) / 10;
  }

  /** The BPM of the series so far: `null` until 4 taps, or when it is outside 20 to 300. */
  get bpm(): number | null {
    const bpm = this.rawBpm;
    return bpm !== null && bpm >= BPM_MIN && bpm <= BPM_MAX ? bpm : null;
  }

  /** `tooFew` before 4 taps, `outOfRange` when the BPM is outside 20 to 300, else `ok`. */
  get status(): 'tooFew' | 'outOfRange' | 'ok' {
    if (this.rawBpm === null) return 'tooFew';
    return this.bpm === null ? 'outOfRange' : 'ok';
  }

  /** Counts a tap at `timeMs` and returns the BPM of the series (see `bpm`). */
  tap(timeMs: number): number | null {
    const last = this.#taps[this.#taps.length - 1];
    if (last !== undefined) {
      const gap = timeMs - last;
      if (gap > SERIES_GAP_MS) this.#taps = [];
      else if (gap < MIN_INTERVAL_MS) return this.bpm;
    }
    this.#taps.push(timeMs);
    if (this.#taps.length > MAX_TAPS) this.#taps.shift();
    return this.bpm;
  }

  reset(): void {
    this.#taps = [];
  }
}
