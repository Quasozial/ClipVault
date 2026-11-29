import { describe, expect, it } from "vitest";
import { FileSwapTracker } from "./fileSwap";

describe("FileSwapTracker", () => {
  it("releases the file at swapping and reloads once compression ends", () => {
    const t = new FileSwapTracker();
    t.loaded(100);
    expect(t.stage("queued", true)).toBeNull();
    expect(t.stage("encoding", true)).toBeNull();
    expect(t.stage("swapping", true)).toBe("release");
    // The new size arrives while released: the stage end does the reload.
    expect(t.clipUpdated(40)).toBe(false);
    expect(t.stage(null, true)).toBe("reload");
  });

  it("releases only once for repeated swapping events", () => {
    const t = new FileSwapTracker();
    t.loaded(100);
    expect(t.stage("swapping", true)).toBe("release");
    expect(t.stage("swapping", true)).toBeNull();
    expect(t.stage(null, true)).toBe("reload");
    expect(t.stage(null, true)).toBeNull();
  });

  it("does not release without a player element, and then reloads on the new size", () => {
    const t = new FileSwapTracker();
    t.loaded(100);
    expect(t.stage("swapping", false)).toBeNull();
    expect(t.stage(null, true)).toBeNull();
    expect(t.clipUpdated(40)).toBe(true);
  });

  it("reloads when the file was swapped under the player (no swapping stage seen)", () => {
    const t = new FileSwapTracker();
    t.loaded(100);
    expect(t.clipUpdated(40)).toBe(true);
    // Same size again (e.g. a metadata update): no reload.
    expect(t.clipUpdated(40)).toBe(false);
  });

  it("does not reload for an update that arrives before the clip loaded", () => {
    const t = new FileSwapTracker();
    expect(t.clipUpdated(40)).toBe(false);
    // That update's size is now the baseline.
    expect(t.clipUpdated(40)).toBe(false);
    expect(t.clipUpdated(30)).toBe(true);
  });

  it("does not reload for a metadata-only update", () => {
    const t = new FileSwapTracker();
    t.loaded(100);
    expect(t.clipUpdated(100)).toBe(false);
  });

  it("a stage that ends without swapping (failed or cancelled) does nothing", () => {
    const t = new FileSwapTracker();
    t.loaded(100);
    expect(t.stage("encoding", true)).toBeNull();
    expect(t.stage(null, true)).toBeNull();
    expect(t.clipUpdated(100)).toBe(false);
  });

  it("the initial status answer applies only until an event was heard", () => {
    const t = new FileSwapTracker();
    expect(t.initialStatusApplies()).toBe(true);
    t.stage(null, true);
    expect(t.initialStatusApplies()).toBe(false);
  });
});
