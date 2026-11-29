import { describe, expect, it } from "vitest";
import { cs2InstallLabel, cs2ListenerText, cs2StatusText } from "./cs2";
import type { Cs2GsiInfo } from "../api";

const info = (over: Partial<Cs2GsiInfo>): Cs2GsiInfo => ({
  status: "installed",
  cfg_path: "C:\cs\game\csgo\cfg\gamestate_integration_clipvault.cfg",
  receiving: false,
  listener_error: null,
  note: null,
  ...over,
});

describe("cs2 status texts", () => {
  it("names each status", () => {
    expect(cs2StatusText(null)).toBe("Checking…");
    expect(cs2StatusText(info({ status: "installed" }))).toBe("Installed");
    expect(cs2StatusText(info({ status: "stale" }))).toBe("Needs update");
    expect(cs2StatusText(info({ status: "not_installed" }))).toBe("Not installed");
    expect(cs2StatusText(info({ status: "not_found", cfg_path: null }))).toBe("Counter-Strike 2 not found");
  });
  it("describes the listener", () => {
    expect(cs2ListenerText(null)).toBe("–");
    expect(cs2ListenerText(info({ receiving: true }))).toBe("Receiving data from CS2");
    expect(cs2ListenerText(info({ receiving: false }))).toBe("Waiting for CS2");
    expect(cs2ListenerText(info({ listener_error: "Port 49124 is in use by another program" }))).toBe(
      "Port 49124 is in use by another program. Close that program; ClipVault keeps trying.",
    );
  });
  it("offers install or update only when possible", () => {
    expect(cs2InstallLabel(info({ status: "not_installed" }))).toBe("Install integration");
    expect(cs2InstallLabel(info({ status: "stale" }))).toBe("Update integration");
    expect(cs2InstallLabel(info({ status: "installed" }))).toBeNull();
    expect(cs2InstallLabel(info({ status: "not_found" }))).toBeNull();
    expect(cs2InstallLabel(null)).toBeNull();
  });
});
