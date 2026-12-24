// A background job that works through a list of tracks ("Download all", an export), as the
// backend reports it: which tracks are left, and its end.
import type { JobInfo } from '@scdj/types';
import { SvelteSet } from 'svelte/reactivity';
import { isActive, jobs } from '../jobs.svelte';

interface Run {
  jobId: number;
  total: number | null;
  /** How many are done, as last reported by the job. */
  done: number;
  /** The tracks not finished yet; `null` for a job found already running (after a reload). */
  remaining: SvelteSet<number> | null;
}

export class BatchRun<Item extends { trackId: number }> {
  #run = $state<Run | null>(null);
  /** How many tracks are left; `null` while the size of a restored job isn't known. */
  left = $derived.by(() => {
    if (!this.#run) return 0;
    const { remaining, total, done } = this.#run;
    if (remaining) return remaining.size;
    return total === null ? null : Math.max(0, total - done);
  });
  /** Items that arrived before the backend said which job is ours (`null` unless one starts). */
  #early: { jobId: number; item: Item }[] | null = null;
  readonly #isOurs: (job: JobInfo) => boolean;
  readonly #ondone: (item: Item) => void;
  readonly #onend: (job: JobInfo) => void;

  /**
   * `isOurs`: whether a job in the backend's list is one of this kind. `ondone`: a track
   * finished (however it went). `onend`: the job ended.
   */
  constructor(
    isOurs: (job: JobInfo) => boolean,
    ondone: (item: Item) => void,
    onend: (job: JobInfo) => void,
  ) {
    this.#isOurs = isOurs;
    this.#ondone = ondone;
    this.#onend = onend;
  }

  /** The running job's id, if there is one. */
  get jobId(): number | null {
    return this.#run?.jobId ?? null;
  }

  /** The track still waits for its turn. */
  has(trackId: number): boolean {
    return this.#run?.remaining?.has(trackId) ?? false;
  }

  /** Follows the job that `launch` starts for the tracks; rejects if it can't be started. */
  async start(ids: number[], launch: () => Promise<number>): Promise<void> {
    // Kept here too: an overlapping start replaces the field.
    const early: { jobId: number; item: Item }[] = [];
    this.#early = early;
    try {
      const jobId = await launch();
      this.#run = { jobId, total: ids.length, done: 0, remaining: new SvelteSet(ids) };
      // Whatever happened before the job was known.
      for (const { jobId, item } of early) this.onItem(jobId, item);
      const job = jobs.items.find((j) => j.id === jobId);
      if (job) this.onJob(job);
    } finally {
      if (this.#early === early) this.#early = null;
    }
  }

  /** The backend's job list arrived: a job already running (after a reload) is picked up. */
  restore(list: JobInfo[]) {
    const job = !this.#run && list.find((j) => this.#isOurs(j) && isActive(j));
    if (job) this.#run = { jobId: job.id, total: job.total, done: job.done ?? 0, remaining: null };
  }

  onJob(job: JobInfo) {
    if (this.#run?.jobId !== job.id) return;
    // Keep the last known progress when an update leaves it out.
    this.#run.total = job.total ?? this.#run.total;
    this.#run.done = job.done ?? this.#run.done;
    if (isActive(job)) return;
    this.#run = null;
    this.#onend(job);
  }

  /** A track of a job finished. */
  onItem(jobId: number, item: Item) {
    if (!this.#run) this.#early?.push({ jobId, item });
    if (this.#run?.jobId !== jobId) return;
    this.#run.remaining?.delete(item.trackId);
    this.#ondone(item);
  }
}
