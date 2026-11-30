import type { Clip } from "../api";

/**
 * Library view model: the whole library is loaded once and searched, filtered,
 * counted and sorted here, so chips can show counts and filtering is instant.
 */

export type LibrarySort = "newest" | "oldest" | "longest" | "largest" | "markers";
export type MarkerFacet = "goal" | "laugh" | "manual" | "imported" | "kill" | "round_win" | "assist" | "save" | "demo";
type Facet = "game" | "markers" | "tags" | "starred";

export interface LibraryFilter {
  search: string;
  game: string | null;
  markers: MarkerFacet[];
  tags: string[];
  starred: boolean;
}

export const EMPTY_FILTER: LibraryFilter = { search: "", game: null, markers: [], tags: [], starred: false };

export interface Facets {
  games: [string, number][];
  markers: [MarkerFacet, number][];
  tags: [string, number][];
  starred: number;
}

export function isFiltered(f: LibraryFilter): boolean {
  return Boolean(f.search.trim() || f.game || f.markers.length || f.tags.length || f.starred);
}

/** Markers shown on the card and used by the "Most markers" sort (`saved` excluded). */
export function markerCount(c: Clip): number {
  return c.markers.filter((m) => m.kind !== "saved").length;
}

/** Per-clip values the filters and sorts need, computed once per clip object. */
interface Derived {
  /** Every field `matchesSearch` (clips.ts) looks at, lowercased, one per line. */
  search: string;
  /** `recorded_at` in ms. */
  time: number;
  /** Lowercased tags. */
  tags: Set<string>;
}

// Clips are replaced, never mutated, when they change, so a clip object's
// derived values stay valid; a reloaded list brings new objects.
const derivedCache = new WeakMap<Clip, Derived>();

export function derived(c: Clip): Derived {
  let d = derivedCache.get(c);
  if (!d) {
    const fields = [c.title, c.description, ...c.tags, c.game, c.recorded_at, ...c.markers.flatMap((m) => [m.label, m.kind])];
    // A search word has no whitespace, so it can never match across the "\n".
    d = { search: fields.join("\n").toLowerCase(), time: new Date(c.recorded_at).getTime(), tags: new Set(c.tags.map((t) => t.toLowerCase())) };
    derivedCache.set(c, d);
  }
  return d;
}

let lastSearch: { text: string; words: string[] } = { text: "", words: [] };
/** Lowercased words of the search box (the last one is reused). */
function searchWords(text: string): string[] {
  if (text !== lastSearch.text) lastSearch = { text, words: text.toLowerCase().split(/\s+/).filter(Boolean) };
  return lastSearch.words;
}

/** `ignore`: leave that facet out (for counting its own chips). */
export function matchesLibraryFilter(c: Clip, f: LibraryFilter, ignore?: Facet): boolean {
  if (ignore !== "game" && f.game && c.game !== f.game) return false;
  if (ignore !== "starred" && f.starred && !c.starred) return false;
  if (ignore !== "markers" && f.markers.length && !c.markers.some((m) => (f.markers as string[]).includes(m.kind))) return false;
  if (ignore !== "tags" && f.tags.length) {
    const have = derived(c).tags;
    if (!f.tags.every((t) => have.has(t.toLowerCase()))) return false;
  }
  // Same result as `matchesSearch`, without lowercasing every field per call.
  const words = searchWords(f.search);
  if (words.length === 0) return true;
  const text = derived(c).search;
  return words.every((w) => text.includes(w));
}

const time = (c: Clip) => derived(c).time;

/** New array; ties in non-date sorts go newest first. */
export function sortClips(clips: Clip[], sort: LibrarySort): Clip[] {
  const newest = (a: Clip, b: Clip) => time(b) - time(a);
  const by: Record<LibrarySort, (a: Clip, b: Clip) => number> = {
    newest,
    oldest: (a, b) => time(a) - time(b),
    longest: (a, b) => b.duration_s - a.duration_s || newest(a, b),
    largest: (a, b) => b.size - a.size || newest(a, b),
    markers: (a, b) => markerCount(b) - markerCount(a) || newest(a, b),
  };
  return clips.slice().sort(by[sort]);
}

export function applyView(all: Clip[], f: LibraryFilter, sort: LibrarySort): Clip[] {
  return sortClips(
    all.filter((c) => matchesLibraryFilter(c, f)),
    sort,
  );
}

const BASE_MARKERS: MarkerFacet[] = ["goal", "laugh", "manual"];
/** Listed only when some clip has one (imported clips, CS2 events). */
const OPTIONAL_MARKERS: MarkerFacet[] = ["kill", "round_win", "assist", "save", "demo", "imported"];

export function facetCounts(all: Clip[], f: LibraryFilter, topTagCount = 8): Facets {
  const games = new Map<string, number>();
  const markers = new Map<MarkerFacet, number>(BASE_MARKERS.map((k) => [k, 0]));
  const tagCounts = new Map<string, number>();
  let starred = 0;
  const present = new Set<MarkerFacet>();
  for (const c of all) {
    if (!games.has(c.game)) games.set(c.game, 0);
    if (matchesLibraryFilter(c, f, "game")) games.set(c.game, games.get(c.game)! + 1);
    const kinds = new Set(c.markers.map((m) => m.kind));
    for (const k of OPTIONAL_MARKERS) if (kinds.has(k)) present.add(k);
    if (matchesLibraryFilter(c, f, "markers")) {
      for (const k of kinds) if (k !== "saved") markers.set(k as MarkerFacet, (markers.get(k as MarkerFacet) ?? 0) + 1);
    }
    if (matchesLibraryFilter(c, f, "tags")) {
      for (const t of derived(c).tags) tagCounts.set(t, (tagCounts.get(t) ?? 0) + 1);
    }
    if (c.starred && matchesLibraryFilter(c, f, "starred")) starred++;
  }
  const markerList = [...BASE_MARKERS, ...OPTIONAL_MARKERS.filter((k) => present.has(k))];
  const ranked = [...tagCounts.entries()].sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]));
  const tags = ranked.slice(0, topTagCount);
  for (const sel of f.tags.map((t) => t.toLowerCase())) {
    if (!tags.some(([t]) => t === sel)) tags.push([sel, tagCounts.get(sel) ?? 0]);
  }
  return {
    games: [...games.entries()].sort((a, b) => a[0].localeCompare(b[0])),
    markers: markerList.map((k) => [k, markers.get(k) ?? 0]),
    tags,
    starred,
  };
}
