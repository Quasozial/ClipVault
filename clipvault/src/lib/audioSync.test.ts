import { describe, expect, it } from "vitest";
import { MAX_DRIFT, playsSeparately, resyncTarget, SYNC_TOLERANCE } from "./audioSync";

describe("playsSeparately", () => {
  it("needs at least one track and no failed audio element", () => {
    expect(playsSeparately(undefined, false)).toBe(false);
    expect(playsSeparately(0, false)).toBe(false);
    expect(playsSeparately(2, false)).toBe(true);
    expect(playsSeparately(2, true)).toBe(false);
  });
});

describe("resyncTarget", () => {
  it("leaves a track within the tolerance alone", () => {
    expect(resyncTarget(10.01, 10, SYNC_TOLERANCE)).toBeNull();
    expect(resyncTarget(9.99, 10, SYNC_TOLERANCE)).toBeNull();
  });

  it("moves a track beyond the tolerance to the video, either direction", () => {
    expect(resyncTarget(10.5, 10, SYNC_TOLERANCE)).toBe(10);
    expect(resyncTarget(0, 3.25, SYNC_TOLERANCE)).toBe(3.25);
  });

  it("tolerates more drift while playing than on play/pause/seek", () => {
    expect(MAX_DRIFT).toBeGreaterThan(SYNC_TOLERANCE);
    expect(resyncTarget(10.1, 10, MAX_DRIFT)).toBeNull();
    expect(resyncTarget(10.1, 10, SYNC_TOLERANCE)).toBe(10);
    expect(resyncTarget(10.2, 10, MAX_DRIFT)).toBe(10);
  });
});
