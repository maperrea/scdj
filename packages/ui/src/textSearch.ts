// The text search of lists held in memory (likes, playlists, feed, SoundCloud search): the
// same rules as the library's full-text index (`search_match` in scdj-core's repo.rs), so a
// search finds the same tracks everywhere. Words match from the start of a word in the title,
// artist, genre, label, comment or a tag name; case and accents don't matter.

/** The fields of a row the search looks at. */
export interface Searchable {
  title: string;
  artist: string;
  genre: string | null;
  label: string | null;
  uploader: string | null;
  remixer: string | null;
  comment: string | null;
  tagIds: string[];
}

/** Lowercase, without accents ("Beyoncé" → "beyonce"). */
export function fold(text: string): string {
  return text.toLowerCase().normalize('NFD').replace(/\p{M}/gu, '');
}

/** The words of a text: runs of letters and digits, folded. */
export function tokenize(text: string): string[] {
  return fold(text)
    .split(/[^\p{L}\p{N}]+/u)
    .filter(Boolean);
}

/**
 * Tests a row for having, for every word of `query`, a word that starts with it (every row
 * passes when the query has no words). `tagName` gives the name of a tag id (`undefined` for
 * an unknown one).
 */
export function textMatcher(
  query: string,
  tagName: (id: string) => string | undefined,
): (row: Searchable) => boolean {
  const wanted = tokenize(query);
  if (wanted.length === 0) return () => true;
  return (row) => {
    const words = tokenize(
      [
        row.title,
        row.artist,
        row.uploader,
        row.remixer,
        row.genre,
        row.label,
        row.comment,
        ...row.tagIds.map(tagName),
      ]
        .filter(Boolean)
        .join(' '),
    );
    return wanted.every((w) => words.some((word) => word.startsWith(w)));
  };
}
