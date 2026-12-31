const pad = (n: number) => n.toString().padStart(2, '0');

/** 65432 → "1:05", 3723000 → "1:02:03". */
export function clock(ms: number): string {
  const total = Math.max(0, Math.floor(ms / 1000));
  const h = Math.floor(total / 3600);
  const m = Math.floor(total / 60) % 60;
  const s = total % 60;
  return h > 0 ? `${h}:${pad(m)}:${pad(s)}` : `${m}:${pad(s)}`;
}

/** "2024-05-01T12:34:56Z" → "2024-05-01". */
export function day(iso: string | null | undefined): string {
  return iso ? iso.slice(0, 10) : '';
}

/** A unix time in ms → "2024-05-01" in the local time zone. */
export function localDay(ms: number): string {
  const d = new Date(ms);
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
}

/** "1 track", "1,240 tracks". */
export function plural(count: number, one: string, many = `${one}s`): string {
  return `${count.toLocaleString()} ${count === 1 ? one : many}`;
}

/**
 * A folder path in three parts, to shorten it from the start: the last folder, the one it is
 * in, and the rest. Separators stay with the name after them ("/home/me", "/Music", "/Set").
 */
export function splitPath(path: string): [rest: string, parent: string, last: string] {
  const [, rest, parent, last] = /^(.*?)([\\/]*[^\\/]*)([\\/]+[^\\/]*[\\/]*)$/s.exec(path) ?? [
    '',
    '',
    '',
    path,
  ];
  return [rest, parent, last];
}

/** Orders playlists by title, as people read them ("Set 2" before "Set 10"). */
export const byTitle = (a: { title: string }, b: { title: string }) =>
  a.title.localeCompare(b.title, undefined, { sensitivity: 'base', numeric: true });

export function megabytes(bytes: number): string {
  return `${(bytes / 1_000_000).toFixed(1)} MB`;
}

let imageSrc = (url: string) => url;

/** Where images load from: the backend's `imageSrc` (set once by `App`). */
export function setImageSource(source: (url: string) => string) {
  imageSrc = source;
}

/**
 * SoundCloud artwork in another size: `-large` (100 px) → `-t67x67`, `-t500x500`, …
 * (`scdj_soundcloud::artwork::sized` does the same for the cache's pre-warming).
 */
export function artwork(url: string | null | undefined, size = 't67x67'): string | null {
  return url ? imageSrc(url.replace(/-large\.(jpg|png)$/, `-${size}.$1`)) : null;
}
