import type { AutoSave } from "../api";

const TRIGGERS = [
  "cs2_kill",
  "cs2_multikill",
  "cs2_round_win",
  "rl_goal",
  "rl_assist",
  "rl_save",
  "rl_epic_save",
  "rl_demo",
  "laugh",
  "manual",
] as const;

/** Turns auto-save on; the first time (no trigger chosen) pre-checks multi-kill, round win and goal. */
export function enableAutoSave(a: AutoSave): AutoSave {
  if (TRIGGERS.some((k) => a[k])) return { ...a, enabled: true };
  return { ...a, enabled: true, cs2_multikill: true, cs2_round_win: true, rl_goal: true };
}

function bound(v: number, lo: number, hi: number, fallback: number): number {
  if (!Number.isFinite(v)) return fallback;
  return Math.min(hi, Math.max(lo, Math.round(v)));
}

/** Same ranges as the backend: wait 2–30 s, multi-kill 2–5. */
export function clampAutoSave(a: AutoSave): AutoSave {
  return { ...a, wait_s: bound(a.wait_s, 2, 30, 8), cs2_multikill_min: bound(a.cs2_multikill_min, 2, 5, 3) };
}
