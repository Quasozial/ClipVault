import { describe, expect, it } from "vitest";
import { shareStatusText } from "./share";

describe("shareStatusText", () => {
  it("describes each copy state", () => {
    expect(shareStatusText("copying")).toBe("Copying…");
    expect(shareStatusText("copied")).toBe("Copied – paste it in Discord with Ctrl+V");
    expect(shareStatusText({ error: "the clipboard is in use by another program" })).toBe(
      "Exported, but could not copy: the clipboard is in use by another program",
    );
  });
});
