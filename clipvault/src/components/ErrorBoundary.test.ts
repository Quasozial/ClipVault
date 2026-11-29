import { describe, expect, it } from "vitest";
import { ErrorBoundary, pageKey } from "./ErrorBoundary";

describe("ErrorBoundary", () => {
  it("switches to the error state on any thrown value", () => {
    const e = new Error("boom");
    expect(ErrorBoundary.getDerivedStateFromError(e)).toEqual({ error: e, failed: true });
    // `throw undefined` must still show the error screen.
    expect(ErrorBoundary.getDerivedStateFromError(undefined).failed).toBe(true);
  });

  it("is reset by navigating to another page or clip, not by a settings section", () => {
    expect(pageKey({ page: "clip", id: "a" })).not.toBe(pageKey({ page: "clip", id: "b" }));
    expect(pageKey({ page: "library" })).not.toBe(pageKey({ page: "settings" }));
    expect(pageKey({ page: "settings", section: "audio" })).toBe(pageKey({ page: "settings" }));
  });
});
