// The background jobs of one kind that work through a list of tracks ("Download all", an
// export), as the backend reports them: which tracks are left, and their ends.
import type { JobInfo, SyncStarted } from '@scdj/types';
import { SvelteSet } from 'svelte/reactivity';
import { isActive, jobs } from '../jobs.svelte';

interface Run {
  jobId: number;
  /** The list it was started from; `null` if unknown (found already running). */
  list: string | null;
  total: number | null;
  /** How many are done, as last reported by the job. */
  done: number;
  /** The tracks not finished yet; `null` for a job found already running (after a reload). */
  remaining: SvelteSet<number> | null;
}

/** A job started, and the tracks it works through; no job if there is nothing to do. */
type Started = Pick<SyncStarted, 'jobId' | 'trackIds'>;

export class BatchRun<Item extends { trackId: number }> {
  /** The jobs followed, oldest first. */
  #runs = $state<Run[]>([]);
  /** Items of jobs not followed, kept while a start is pending: they may be of its job. */
  #early: { jobId: number; item: Item }[] = [];
  /** How many starts wait for their job's id. */
  #starting = 0;
  readonly #isOurs: (job: JobInfo) => boolean;
  readonly #ondone: (item: Item) => void;
  readonly #onend: (job: JobInfo) => void;

  /**
   * `isOurs`: whether a job in the backend's list is one of this kind. `ondone`: a track
   * finished (however it went). `onend`: a job ended.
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

  /** The oldest job's id, if there is one. */
  get jobId(): number | null {
    return this.#runs[0]?.jobId ?? null;
  }

  /** The track still waits for its turn. */
  has(trackId: number): boolean {
    return this.#runs.some((run) => run.remaining?.has(trackId));
  }

  /** The job started from this list, if there is one. */
  jobOf(list: string): number | null {
    return this.#runs.find((run) => run.list === list)?.jobId ?? null;
  }

  /** How many tracks of a job are left; `null` while the size of a restored job isn't known. */
  leftOf(jobId: number | null): number | null {
    const run = this.#runs.find((r) => r.jobId === jobId);
    if (!run) return 0;
    const { remaining, total, done } = run;
    if (remaining) return remaining.size;
    return total === null ? null : Math.max(0, total - done);
  }

  /** Follows the job that `launch` starts for the tracks (of `list`); rejects if it can't be started. */
  async start(ids: number[], launch: () => Promise<number>, list: string | null = null): Promise<void> {
    await this.startListed(async () => ({ jobId: await launch(), trackIds: ids }), list);
  }

  /**
   * Like `start` for a job whose tracks `launch` finds out; follows nothing if it started none.
   */
  async startListed(launch: () => Promise<Started>, list: string | null = null): Promise<void> {
    this.#starting++;
    try {
      const { jobId, trackIds } = await launch();
      if (jobId === null) return;
      this.#follow({ jobId, list, total: trackIds.length, done: 0, remaining: new SvelteSet(trackIds) });
      // Whatever happened before the job was known.
      for (const early of this.#early) {
        if (early.jobId === jobId) this.onItem(jobId, early.item);
      }
      const job = jobs.items.find((j) => j.id === jobId);
      if (job) this.onJob(job);
    } finally {
      if (--this.#starting === 0) this.#early = [];
    }
  }

  /** The backend's job list arrived: jobs already active (after a reload) are picked up. */
  restore(list: JobInfo[]) {
    for (const job of list) {
      if (!this.#isOurs(job) || !isActive(job) || this.#find(job.id)) continue;
      const { id: jobId, total, done } = job;
      this.#follow({ jobId, list: null, total, done: done ?? 0, remaining: null });
    }
  }

  onJob(job: JobInfo) {
    const run = this.#find(job.id);
    if (!run) return;
    // Keep the last known progress when an update leaves it out.
    run.total = job.total ?? run.total;
    run.done = job.done ?? run.done;
    if (isActive(job)) return;
    this.#runs = this.#runs.filter((r) => r.jobId !== job.id);
    this.#onend(job);
  }

  /** A track of a job finished. */
  onItem(jobId: number, item: Item) {
    const run = this.#find(jobId);
    if (!run) {
      if (this.#starting > 0) this.#early.push({ jobId, item });
      return;
    }
    run.remaining?.delete(item.trackId);
    this.#ondone(item);
  }

  /** The followed job, as the state's proxy (changes to it are seen). */
  #find(jobId: number): Run | undefined {
    return this.#runs.find((run) => run.jobId === jobId);
  }

  /** Adds a job (in place of one with its id), keeping the oldest first. */
  #follow(run: Run) {
    const others = this.#runs.filter((r) => r.jobId !== run.jobId);
    this.#runs = [...others, run].sort((a, b) => a.jobId - b.jobId);
  }
}
