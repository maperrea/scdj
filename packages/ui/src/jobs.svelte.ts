// Background jobs (imports, syncs, downloads) as the backend reports them, for the jobs
// drawer and anything else that shows progress.
import type { JobEvent, JobInfo } from '@scdj/types';

/** Oldest first, like the backend's list. */
export const jobs = $state<{ items: JobInfo[] }>({ items: [] });

/** The backend's list; jobs that events already brought keep their newer state. */
export function setJobs(list: JobInfo[]): void {
  jobs.items = list.map((job) => jobs.items.find((j) => j.id === job.id) ?? job);
}

export function applyJobEvent(event: JobEvent): void {
  if (event.change === 'removed') {
    jobs.items = jobs.items.filter((j) => j.id !== event.id);
    return;
  }
  const index = jobs.items.findIndex((j) => j.id === event.job.id);
  if (index === -1) {
    jobs.items.push(event.job);
  } else {
    jobs.items[index] = event.job;
  }
}

/** Waiting or running. */
export function isActive(job: JobInfo): boolean {
  return job.status === 'queued' || job.status === 'running';
}
