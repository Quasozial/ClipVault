import { describe, expect, it, vi } from "vitest";
import type { Health } from "../api";
import { currentHealth, startHealth } from "./stores";

const mock = vi.hoisted(() => ({
  listeners: new Map<string, (payload: unknown) => void>(),
  resolveHealth: (_h: Health) => {},
}));

vi.mock("../api", () => ({
  api: { getHealth: () => new Promise<Health>((r) => (mock.resolveHealth = r)) },
  on: (event: string, cb: (payload: unknown) => void) => {
    mock.listeners.set(event, cb);
    return () => mock.listeners.delete(event);
  },
}));
vi.mock("./toast", () => ({ reportError: vi.fn() }));

describe("health store", () => {
  it("keeps a health-changed event that arrives before the initial get_health", async () => {
    startHealth();
    const recording: Health = { state: "recording", reason: null, target: "Desktop" };
    mock.listeners.get("health-changed")!(recording);
    mock.resolveHealth({ state: "idle", reason: null, target: null });
    await new Promise((r) => setTimeout(r, 0));
    expect(currentHealth()).toEqual(recording);
  });
});
