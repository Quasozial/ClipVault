import {
  createContext,
  useLayoutEffect,
  useRef,
  useState,
  type KeyboardEvent as ReactKeyboardEvent,
  type ReactNode,
  type RefObject,
} from "react";
import { highlightParts, search, type SearchEntry, type SearchHit } from "../lib/settingsSearch";

export interface SectionMeta {
  id: string;
  label: string;
  /** Heading the section is listed under in the rail. */
  group: string;
}

/** What sections and rows need to filter themselves: the query and the keyboard cursor. */
export const SearchContext = createContext<{ q: string; cursor: string | null }>({ q: "", cursor: null });
/** The enclosing section, and whether it matches the query as a whole (then all its rows show). */
export const SectionContext = createContext<{ id: string; title: string; matched: boolean }>({
  id: "",
  title: "",
  matched: true,
});

const ICONS: Record<string, ReactNode> = {
  storage: (
    <>
      <path d="M2.5 9.5h11v2.5a1.5 1.5 0 0 1-1.5 1.5H4A1.5 1.5 0 0 1 2.5 12z" />
      <path d="M2.5 9.5 4.3 3.6a1 1 0 0 1 1-.6h5.4a1 1 0 0 1 1 .6l1.8 5.9" />
      <circle cx="11" cy="11.5" r=".6" fill="currentColor" />
    </>
  ),
  capture: (
    <>
      <circle cx="8" cy="8" r="5.5" />
      <circle cx="8" cy="8" r="2.2" fill="currentColor" stroke="none" />
    </>
  ),
  audio: (
    <>
      <path d="M2.5 6.2h2.3L8.5 3v10L4.8 9.8H2.5z" />
      <path d="M11 5.6a3.4 3.4 0 0 1 0 4.8M12.8 3.8a6 6 0 0 1 0 8.4" />
    </>
  ),
  video: (
    <>
      <rect x="1.8" y="3.5" width="12.4" height="9" rx="1.5" />
      <path d="M5 3.5v9M11 3.5v9M1.8 8h3.2M11 8h3.2" />
    </>
  ),
  hotkeys: (
    <>
      <rect x="1.5" y="4" width="13" height="8.5" rx="1.5" />
      <path d="M4.5 10h7M4.5 7h.01M7 7h.01M9.5 7h.01M12 7h.01" strokeWidth="1.8" />
    </>
  ),
  games: (
    <>
      <path d="M5 4.5h6a3.5 3.5 0 0 1 3.5 3.5v1.2a2.3 2.3 0 0 1-4.2 1.3L9.6 9.5H6.4l-.7 1a2.3 2.3 0 0 1-4.2-1.3V8A3.5 3.5 0 0 1 5 4.5z" />
      <path d="M5 6.6v2.2M3.9 7.7h2.2M10.8 7.2h.01M11.8 8.3h.01" />
    </>
  ),
  "rocket-league": (
    <>
      <circle cx="8" cy="8" r="5.5" />
      <path d="M3 6.2c3.2 1.3 6.8 1.3 10 0M3.6 11c2.8-1.6 6-1.6 8.8 0M8 2.5v11" />
    </>
  ),
  cs2: (
    <>
      <circle cx="8" cy="8" r="4.5" />
      <path d="M8 1.5v3.2M8 11.3v3.2M1.5 8h3.2M11.3 8h3.2" />
    </>
  ),
  "auto-save": <path d="M9 1.8 3.6 9h4.1l-.9 5.2L12.4 7H8.3z" />,
  general: (
    <>
      <path d="M2.5 4.5h11M2.5 8h11M2.5 11.5h11" />
      <circle cx="5.5" cy="4.5" r="1.4" fill="var(--sx-icon-fill)" />
      <circle cx="10.5" cy="8" r="1.4" fill="var(--sx-icon-fill)" />
      <circle cx="7" cy="11.5" r="1.4" fill="var(--sx-icon-fill)" />
    </>
  ),
  import: (
    <>
      <path d="M8 2v7.5M5 6.6 8 9.6l3-3" />
      <path d="M2.5 10v2a1.5 1.5 0 0 0 1.5 1.5h8a1.5 1.5 0 0 0 1.5-1.5v-2" />
    </>
  ),
};

export function SectionIcon({ id, size = 16 }: { id: string; size?: number }) {
  return (
    <svg
      className="sx-icon"
      width={size}
      height={size}
      viewBox="0 0 16 16"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.4"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden
    >
      {ICONS[id]}
    </svg>
  );
}

/** Text with the query's words marked. */
export function Highlight({ text, q }: { text: string; q: string }) {
  if (!q) return <>{text}</>;
  return <>{highlightParts(text, q).map((p, i) => (p.hit ? <mark key={i}>{p.text}</mark> : p.text))}</>;
}

/** Searches every [data-sk] section and row rendered under `root`, in page order. */
export function useSearchHits(root: RefObject<HTMLElement | null>, q: string, ready: boolean): SearchHit[] {
  const [hits, setHits] = useState<SearchHit[]>([]);
  useLayoutEffect(() => {
    const els = root.current?.querySelectorAll<HTMLElement>("[data-sk]") ?? [];
    const entries: SearchEntry[] = [...els].map((el) => ({
      id: el.id,
      kind: el.dataset.sk === "section" ? "section" : "row",
      section: el.dataset.skSection ?? "",
      label: el.dataset.skLabel ?? "",
      hint: el.dataset.skHint ?? "",
      keywords: el.dataset.skKw ?? "",
    }));
    setHits(search(entries, q).inOrder);
  }, [root, q, ready]);
  return hits;
}

export interface SettingsShellProps {
  sections: SectionMeta[];
  active: string;
  onPick(id: string): void;
  query: string;
  onQuery(q: string): void;
  searchRef: RefObject<HTMLInputElement | null>;
  /** Matches in page order. */
  hits: SearchHit[];
  cursor: string | null;
  onCursor(id: string | null): void;
  onJump(hit: SearchHit): void;
  /** Sections with unsaved changes. */
  dirty: Set<string>;
  scrollerRef: RefObject<HTMLDivElement | null>;
  children: ReactNode;
}

function SearchBox(p: SettingsShellProps) {
  const onKeyDown = (e: ReactKeyboardEvent<HTMLInputElement>) => {
    const list = p.hits;
    const i = list.findIndex((h) => h.id === p.cursor);
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      if (!list.length) return;
      e.preventDefault();
      const next = e.key === "ArrowDown" ? (i + 1) % list.length : i <= 0 ? list.length - 1 : i - 1;
      p.onCursor(list[next].id);
      document.getElementById(list[next].id)?.scrollIntoView({ block: "nearest" });
    } else if (e.key === "Enter") {
      const hit = list[Math.max(i, 0)];
      if (hit) {
        e.preventDefault();
        p.onJump(hit);
        e.currentTarget.blur();
      }
    } else if (e.key === "Escape") {
      if (p.query) {
        e.preventDefault();
        e.stopPropagation();
        p.onQuery("");
      } else e.currentTarget.blur();
    }
  };
  const n = p.hits.length;
  return (
    <div className="sx-search">
      <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" aria-hidden>
        <circle cx="7" cy="7" r="4.6" />
        <path d="m10.5 10.5 3.2 3.2" />
      </svg>
      <input
        ref={p.searchRef}
        type="search"
        placeholder="Search settings"
        aria-label="Search settings"
        value={p.query}
        spellCheck={false}
        autoComplete="off"
        onChange={(e) => {
          p.onQuery(e.target.value);
          p.onCursor(null);
        }}
        onKeyDown={onKeyDown}
      />
      {p.query ? (
        <span className="sx-count" aria-live="polite">
          {n === 0 ? "No results" : n === 1 ? "1 result" : `${n} results`}
        </span>
      ) : (
        <span className="sx-keys" aria-hidden>
          <kbd>Ctrl</kbd>
          <kbd>K</kbd>
        </span>
      )}
      {p.query && (
        <button
          type="button"
          className="sx-clear"
          aria-label="Clear search"
          onMouseDown={(e) => e.preventDefault()}
          onClick={() => {
            p.onQuery("");
            p.searchRef.current?.focus();
          }}
        >
          <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden>
            <path d="M1.5 1.5l7 7M8.5 1.5l-7 7" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" />
          </svg>
        </button>
      )}
    </div>
  );
}

/** Per section while searching: how many settings match, or "all" when the section itself does. */
function sectionCounts(hits: SearchHit[]) {
  const counts = new Map<string, number | "all">();
  for (const h of hits) {
    const c = counts.get(h.section);
    if (h.kind === "section") counts.set(h.section, "all");
    else if (c !== "all") counts.set(h.section, (c ?? 0) + 1);
  }
  return counts;
}

function RailLinks(p: SettingsShellProps) {
  const counts = sectionCounts(p.hits);
  const list = useRef<HTMLDivElement>(null);
  const searching = Boolean(p.query);
  // Amber bar that slides to the active link.
  const [bar, setBar] = useState<{ top: number; height: number } | null>(null);
  useLayoutEffect(() => {
    const a = list.current?.querySelector<HTMLElement>(`[data-id="${p.active}"]`);
    setBar(a ? { top: a.offsetTop, height: a.offsetHeight } : null);
  }, [p.active]);
  const groups = [...new Set(p.sections.map((s) => s.group))];
  return (
    <div className="sx-links" ref={list}>
      {bar && <span className="sx-indicator" style={{ transform: `translateY(${bar.top}px)`, height: bar.height }} aria-hidden />}
      {groups.map((g) => (
        <div key={g} className="sx-group" role="group" aria-label={g}>
          <span className="sx-group-label">{g}</span>
          {p.sections
            .filter((s) => s.group === g)
            .map((s) => {
              const c = counts.get(s.id);
              return (
                <a
                  key={s.id}
                  data-id={s.id}
                  href={`#/settings/${s.id}`}
                  className={`sx-link${searching && c === undefined ? " is-dim" : ""}`}
                  aria-current={p.active === s.id ? "location" : undefined}
                  onClick={(e) => {
                    e.preventDefault();
                    p.onPick(s.id);
                  }}
                >
                  <SectionIcon id={s.id} />
                  <span className="sx-link-text">{s.label}</span>
                  {searching && c !== undefined ? (
                    <span className="sx-badge">{c}</span>
                  ) : (
                    p.dirty.has(s.id) && <span className="sx-dirty" title="Unsaved changes" aria-label="Unsaved changes" />
                  )}
                </a>
              );
            })}
        </div>
      ))}
    </div>
  );
}

/** Settings layout: a rail with search and sections, and the scrolling page that the search filters. */
export function SettingsShell(p: SettingsShellProps) {
  return (
    <div className="sx">
      <aside className="sx-rail">
        <h1 className="sx-title">Settings</h1>
        <SearchBox {...p} />
        <nav aria-label="Settings sections">
          <RailLinks {...p} />
        </nav>
        <p className="sx-tip">
          <kbd>↑</kbd> <kbd>↓</kbd> pick a result, <kbd>Enter</kbd> jumps to it
        </p>
      </aside>
      <div className="sx-main" ref={p.scrollerRef}>
        <div className="sx-body">
          {p.query && p.hits.length === 0 && (
            <div className="sx-empty">
              <p>
                Nothing matches <b>“{p.query}”</b>. Try one word, like <i>mic</i>, <i>hotkey</i> or <i>folder</i>.
              </p>
              <button type="button" className="btn" onClick={() => p.onQuery("")}>
                Clear search
              </button>
            </div>
          )}
          {p.children}
        </div>
      </div>
    </div>
  );
}
