/**
 * Settings search: every query word must appear somewhere in a setting's
 * section title, label, hint or keywords. Case- and accent-insensitive.
 */

const fold = (s: string) =>
  s
    .toLowerCase()
    .normalize("NFD")
    .replace(/[̀-ͯ]/g, "");

export function queryWords(q: string): string[] {
  return fold(q).split(/\s+/).filter(Boolean);
}

/** Every query word starts a word somewhere in `texts` ("mic" finds "Microphone", not "dynamic"). */
export function matches(q: string, ...texts: (string | null | undefined)[]): boolean {
  const words = queryWords(q);
  if (!words.length) return true;
  const hay = fold(texts.filter(Boolean).join(" "));
  return words.every((w) => startsWord(hay, w));
}

function startsWord(hay: string, w: string): boolean {
  let i = hay.indexOf(w);
  while (i !== -1) {
    if (i === 0 || !/[a-z0-9]/.test(hay[i - 1])) return true;
    i = hay.indexOf(w, i + 1);
  }
  return false;
}

/** A setting or section as the page renders it (read from its data-sk attributes). */
export interface SearchEntry {
  id: string;
  kind: "section" | "row";
  section: string;
  label: string;
  hint: string;
  keywords: string;
}

export interface SearchHit extends SearchEntry {
  sectionTitle: string;
  score: number;
}

const escapeRe = (s: string) => s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

/** Higher is better: words at the start of the label, then at a word start, then anywhere. */
export function score(q: string, e: SearchEntry): number {
  const label = fold(e.label);
  let s = e.kind === "section" ? 0.5 : 0;
  for (const w of queryWords(q)) {
    if (label.startsWith(w)) s += 4;
    else if (new RegExp(`\\b${escapeRe(w)}`).test(label)) s += 3;
    else if (label.includes(w)) s += 2;
    else if (fold(e.keywords).includes(w)) s += 1;
  }
  return s;
}

/**
 * Entries matching the query: a section by its own title, intro and keywords;
 * a row by those plus its section's title. `ranked` is best first,
 * `inOrder` keeps page order.
 */
export function search(entries: SearchEntry[], q: string): { ranked: SearchHit[]; inOrder: SearchHit[] } {
  if (!queryWords(q).length) return { ranked: [], inOrder: [] };
  const titles = new Map(entries.filter((e) => e.kind === "section").map((e) => [e.section, e.label]));
  const inOrder: SearchHit[] = [];
  for (const e of entries) {
    const sectionTitle = titles.get(e.section) ?? "";
    const hit =
      e.kind === "section" ? matches(q, e.label, e.hint, e.keywords) : matches(q, sectionTitle, e.label, e.hint, e.keywords);
    if (hit) inOrder.push({ ...e, sectionTitle, score: score(q, e) });
  }
  const ranked = inOrder
    .map((h, i) => [h, i] as const)
    .sort(([a, i], [b, j]) => b.score - a.score || i - j)
    .map(([h]) => h);
  return { ranked, inOrder };
}

/** Splits text into plain and matched parts for highlighting. */
export function highlightParts(text: string, q: string): { text: string; hit: boolean }[] {
  const words = queryWords(q);
  if (!words.length || !text) return [{ text, hit: false }];
  const lower = text.toLowerCase();
  const marks = new Array<boolean>(text.length).fill(false);
  for (const w of words) {
    let i = lower.indexOf(w);
    while (i !== -1) {
      if (i === 0 || !/[\p{L}\p{N}]/u.test(lower[i - 1])) marks.fill(true, i, i + w.length);
      i = lower.indexOf(w, i + 1);
    }
  }
  const parts: { text: string; hit: boolean }[] = [];
  for (let i = 0; i < text.length; i++) {
    const last = parts[parts.length - 1];
    if (last && last.hit === marks[i]) last.text += text[i];
    else parts.push({ text: text[i], hit: marks[i] });
  }
  return parts;
}

export function slug(s: string): string {
  return fold(s)
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-|-$/g, "");
}
