import { describe, expect, it } from "vitest";
import { MetaSaver, metaOf, sameMeta, type Meta, type SaveJob } from "./metaSave";

const m = (title: string, tags: string[] = [], description = ""): Meta => ({ title, description, tags });

type Pending = { want: Meta; resolve(c: Meta): void; reject(e: unknown): void };

/** A backend whose saves answer only when the test says so, in any order. */
function backend() {
  const pending: Pending[] = [];
  const events: string[] = [];
  const job = (label: string): SaveJob<Meta> => ({
    send: (want) =>
      new Promise<Meta>((resolve, reject) => {
        events.push(`send ${label} ${want.title}`);
        pending.push({ want, resolve, reject });
      }),
    saved: (c, latest, want) => events.push(`saved ${label} ${c.title} latest=${latest} want=${want.title}`),
    failed: (e, rollback) => events.push(`failed ${label} ${String(e)} rollback=${rollback?.title ?? "none"}`),
  });
  return { pending, events, job };
}

const flush = () => new Promise((r) => setTimeout(r, 0));

describe("sameMeta / metaOf", () => {
  it("compares title, description and tags in order", () => {
    expect(sameMeta(m("a", ["x", "y"]), m("a", ["x", "y"]))).toBe(true);
    expect(sameMeta(m("a", ["x", "y"]), m("a", ["y", "x"]))).toBe(false);
    expect(sameMeta(m("a", ["xy"]), m("a", ["x", "y"]))).toBe(false);
    expect(sameMeta(m("a", [], "d"), m("a", [], "e"))).toBe(false);
  });
  it("keeps only the metadata fields", () => {
    expect(metaOf({ ...m("t", ["g"], "d"), id: "1" } as Meta)).toEqual(m("t", ["g"], "d"));
  });
});

describe("MetaSaver", () => {
  it("does nothing before a clip loaded or when nothing changed", async () => {
    const s = new MetaSaver();
    const b = backend();
    expect(s.commit({ title: "x" }, b.job("a"))).toBeNull();
    s.reset(m("t"));
    expect(s.commit({ title: "t" }, b.job("a"))).toBeNull();
    expect(s.editing).toBe(false);
    await flush();
    expect(b.events).toEqual([]);
  });

  it("sends everything wanted, merged onto the newest commit, one save at a time", async () => {
    const s = new MetaSaver();
    s.reset(m("t", ["a"], "d"));
    const b = backend();
    expect(s.commit({ title: "t2" }, b.job("1"))).toEqual(m("t2", ["a"], "d"));
    expect(s.commit({ tags: ["a", "b"] }, b.job("2"))).toEqual(m("t2", ["a", "b"], "d"));
    expect(s.editing).toBe(true);
    await flush();
    // The second save waits for the first.
    expect(b.pending.map((p) => p.want.title)).toEqual(["t2"]);
    b.pending[0].resolve(m("t2", ["a"], "d"));
    await flush();
    expect(b.pending[1].want).toEqual(m("t2", ["a", "b"], "d"));
    b.pending[1].resolve(m("t2", ["a", "b"], "d"));
    await s.idle();
    expect(b.events).toEqual([
      "send 1 t2",
      "saved 1 t2 latest=false want=t2",
      "send 2 t2",
      "saved 2 t2 latest=true want=t2",
    ]);
    expect(s.editing).toBe(false);
    expect(s.saved).toEqual(m("t2", ["a", "b"], "d"));
  });

  it("a slow older save cannot revert a newer edit", async () => {
    const s = new MetaSaver();
    s.reset(m("old"));
    const b = backend();
    s.commit({ title: "first" }, b.job("1"));
    s.commit({ title: "second" }, b.job("2"));
    await flush();
    b.pending[0].resolve(m("first"));
    await flush();
    // The first answer is not the newest commit: the view must not show it.
    expect(b.events).toContain("saved 1 first latest=false want=first");
    expect(s.wanted?.title).toBe("second");
    expect(s.editing).toBe(true);
    b.pending[1].resolve(m("second"));
    await s.idle();
    expect(s.wanted).toBe(s.saved);
    expect(s.saved?.title).toBe("second");
  });

  it("takes the backend's normalised metadata as saved", async () => {
    const s = new MetaSaver();
    s.reset(m("t"));
    const b = backend();
    s.commit({ title: "  padded  " }, b.job("1"));
    await flush();
    b.pending[0].resolve(m("padded"));
    await s.idle();
    expect(s.saved?.title).toBe("padded");
    expect(s.wanted).toBe(s.saved);
    // The next edit builds on the stored text.
    expect(s.commit({ tags: ["x"] }, b.job("2"))).toEqual(m("padded", ["x"]));
  });

  it("a failed newest save rolls back to what the backend has", async () => {
    const s = new MetaSaver();
    s.reset(m("t", ["a"]));
    const b = backend();
    s.commit({ tags: ["a", "b"] }, b.job("1"));
    await flush();
    b.pending[0].reject("disk full");
    await s.idle();
    expect(b.events[b.events.length - 1]).toBe("failed 1 disk full rollback=t");
    expect(s.wanted).toEqual(m("t", ["a"]));
    expect(s.editing).toBe(false);
    // A retry sends the same change again.
    expect(s.commit({ tags: ["a", "b"] }, b.job("2"))).toEqual(m("t", ["a", "b"]));
    await flush();
    b.pending[1].resolve(m("t", ["a", "b"]));
    await s.idle();
    expect(s.saved).toEqual(m("t", ["a", "b"]));
  });

  it("a failed older save keeps the newer edit queued and does not roll back", async () => {
    const s = new MetaSaver();
    s.reset(m("t"));
    const b = backend();
    s.commit({ title: "bad" }, b.job("1"));
    s.commit({ title: "good" }, b.job("2"));
    await flush();
    b.pending[0].reject("invalid title");
    await flush();
    expect(b.events).toContain("failed 1 invalid title rollback=none");
    expect(s.wanted?.title).toBe("good");
    // The queue keeps going after a failure.
    expect(b.pending[1].want.title).toBe("good");
    b.pending[1].resolve(m("good"));
    await s.idle();
    expect(s.saved?.title).toBe("good");
    expect(s.editing).toBe(false);
  });

  it("a callback that throws is reported as a failure and the queue continues", async () => {
    const s = new MetaSaver();
    s.reset(m("t"));
    const b = backend();
    const failures: unknown[] = [];
    s.commit(
      { title: "x" },
      {
        send: async (w) => w,
        saved: () => {
          throw new Error("render broke");
        },
        failed: (e) => failures.push(e),
      },
    );
    s.commit({ title: "y" }, b.job("2"));
    await flush();
    expect(failures).toHaveLength(1);
    b.pending[0].resolve(m("y"));
    await s.idle();
    expect(s.saved?.title).toBe("y");
  });

  describe("background updates (adopt)", () => {
    it("are adopted when nothing is pending and return what they replaced", () => {
      const s = new MetaSaver();
      expect(s.adopt(m("bg"))).toBeNull(); // nothing loaded yet
      s.reset(m("t"));
      expect(s.adopt(m("bg"))).toEqual(m("t"));
      expect(s.wanted).toEqual(m("bg"));
      expect(s.editing).toBe(false);
    });

    it("are ignored while a save is pending, so the user's text wins", async () => {
      const s = new MetaSaver();
      s.reset(m("t"));
      const b = backend();
      s.commit({ title: "mine" }, b.job("1"));
      expect(s.adopt(m("restored"))).toBeNull();
      expect(s.wanted?.title).toBe("mine");
      await flush();
      b.pending[0].resolve(m("mine"));
      await s.idle();
      expect(s.adopt(m("restored"))).toEqual(m("mine"));
    });

    it("become the base of the next edit", () => {
      const s = new MetaSaver();
      s.reset(m("t", ["a"]));
      s.adopt(m("restored", ["moments"]));
      expect(s.commit({ description: "d" }, backend().job("1"))).toEqual(m("restored", ["moments"], "d"));
    });
  });

  it("reset clears a pending edit (another clip opened)", () => {
    const s = new MetaSaver();
    s.reset(m("t"));
    s.commit({ title: "x" }, backend().job("1"));
    s.reset(null);
    expect(s.editing).toBe(false);
    expect(s.commit({ title: "y" }, backend().job("2"))).toBeNull();
  });
});
