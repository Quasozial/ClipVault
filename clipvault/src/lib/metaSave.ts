/**
 * The clip page's title/description/tags saves, without React.
 *
 * `wanted` is the metadata the user last committed, `saved` the last the
 * backend accepted. Saves run one at a time and always send all of `wanted`,
 * so a slow save can never revert a newer edit; `wanted !== saved` (by
 * identity) means a commit is not confirmed yet.
 */
export type Meta = { title: string; description: string; tags: string[] };

export const metaOf = (c: Meta): Meta => ({ title: c.title, description: c.description, tags: c.tags });

export function sameMeta(a: Meta, b: Meta): boolean {
  return a.title === b.title && a.description === b.description && a.tags.join("\u0000") === b.tags.join("\u0000");
}

export interface SaveJob<C> {
  /** Stores `want` and resolves to what the backend kept. */
  send(want: Meta): Promise<C>;
  /**
   * The save of `want` succeeded. `latest`: no newer commit is queued, so
   * `clip` is what the view should show; otherwise the newer save's answer will.
   */
  saved(clip: C, latest: boolean, want: Meta): void;
  /**
   * The save failed. `rollback`: the metadata the view goes back to, when
   * this was the newest commit; `null` when a newer one is queued.
   */
  failed(error: unknown, rollback: Meta | null): void;
}

export class MetaSaver {
  wanted: Meta | null = null;
  saved: Meta | null = null;
  private chain: Promise<void> = Promise.resolve();

  /** A clip (re)loaded, or `null` while loading: nothing pending. */
  reset(m: Meta | null) {
    this.wanted = this.saved = m;
  }

  /** A commit is not confirmed by the backend yet. */
  get editing(): boolean {
    return this.wanted !== this.saved;
  }

  /**
   * Metadata changed in the background (e.g. Moments restore). Adopted
   * unless a save is pending (the user's text wins) or nothing is loaded.
   * Returns the metadata it replaced when adopted, else `null`.
   */
  adopt(m: Meta): Meta | null {
    const prev = this.saved;
    if (!prev || this.editing) return null;
    this.wanted = this.saved = m;
    return prev;
  }

  /**
   * Commits `next` on top of the newest wanted metadata and queues its save
   * behind any running one. Returns the full metadata being saved, or `null`
   * when nothing is loaded or nothing changed.
   */
  commit<C extends Meta>(next: Partial<Meta>, job: SaveJob<C>): Meta | null {
    const base = this.wanted;
    if (!base) return null;
    const want = { ...base, ...next };
    if (sameMeta(want, base)) return null;
    this.wanted = want;
    this.chain = this.chain.then(async () => {
      try {
        const c = await job.send(want);
        this.saved = metaOf(c);
        const latest = this.wanted === want;
        if (latest) this.wanted = this.saved;
        job.saved(c, latest, want);
      } catch (e) {
        let rollback: Meta | null = null;
        if (this.wanted === want && this.saved) {
          this.wanted = this.saved;
          rollback = this.saved;
        }
        job.failed(e, rollback);
      }
    });
    return want;
  }

  /** Resolves once every queued save has finished (tests). */
  idle(): Promise<void> {
    return this.chain;
  }
}
