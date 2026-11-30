import { describe, expect, it } from "vitest";
import { clampAutoSave, enableAutoSave } from "./autoSave";
import type { AutoSave } from "../api";

const off: AutoSave = {
  enabled: false,
  wait_s: 8,
  cs2_kill: false,
  cs2_multikill: false,
  cs2_multikill_min: 3,
  cs2_round_win: false,
  rl_goal: false,
  laugh: false,
  manual: false,
  rl_assist: false,
  rl_save: false,
  rl_epic_save: false,
  rl_demo: false,
};

describe("enableAutoSave", () => {
  it("pre-checks multi-kill, round win and goal the first time", () => {
    expect(enableAutoSave(off)).toEqual({ ...off, enabled: true, cs2_multikill: true, cs2_round_win: true, rl_goal: true });
  });
  it("keeps a Rocket League-only choice", () => {
    const mine = { ...off, rl_demo: true };
    expect(enableAutoSave(mine)).toEqual({ ...mine, enabled: true });
  });
  it("keeps the user's choices when any trigger is already set", () => {
    const mine = { ...off, laugh: true };
    expect(enableAutoSave(mine)).toEqual({ ...mine, enabled: true });
  });
});

describe("clampAutoSave", () => {
  it("bounds wait and multi-kill threshold like the backend", () => {
    expect(clampAutoSave({ ...off, wait_s: 99, cs2_multikill_min: 9 })).toMatchObject({ wait_s: 30, cs2_multikill_min: 5 });
    expect(clampAutoSave({ ...off, wait_s: 0, cs2_multikill_min: 0 })).toMatchObject({ wait_s: 2, cs2_multikill_min: 2 });
    expect(clampAutoSave({ ...off, wait_s: Number.NaN })).toMatchObject({ wait_s: 8 });
    expect(clampAutoSave({ ...off, wait_s: 7.6 })).toMatchObject({ wait_s: 8 });
  });
});
