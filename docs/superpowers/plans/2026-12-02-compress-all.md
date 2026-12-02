# Compress All Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** One-click "compress all clips" with overall progress, cancel, and a SteelSeries Moments compatibility warning.

**Architecture:** Batch counters live in `compress::Queue`; new Tauri commands expose progress/summary/cancel; `lib.rs` emits `compress-progress` from the existing stage callback. React reads it in Settings and Library.

**Tech Stack:** Rust (Tauri 2, rusqlite), React + TS (Vite, vitest).

**Spec:** `docs/superpowers/specs/2026-12-02-compress-all-design.md`

## Global Constraints
- Warning copy: "Compression re-encodes clips to AV1 and replaces the files in place. SteelSeries Moments may no longer play or recognize the imported Moments clips afterwards. This can't be undone."
- Only `native` and `moments` sources are compressed (unchanged).

## Review Focus
- Cancel while a clip encodes: running clip finishes; progress then resets to 0/0.
- Compress all while some clips already queued: no double count.
- Single-clip compress (ClipView) still works and counts as a batch of 1.
- No uncompressed clips: button disabled, says "All clips are compressed".
- Library pill hidden when total is 0.

---

### Task 1: Backend batch progress + cancel
**Files:** Modify `clipvault/src-tauri/src/compress.rs`, `src-tauri/src/db/clips.rs`
**Produces:** `Compressor::progress() -> Progress { done: u32, total: u32, current: Option<String> }` (serde), `Compressor::cancel_pending() -> usize`, `clips::uncompressed_summary(&Connection) -> Result<CompressSummary { count: u32, moments: u32, bytes: u64 }>`
- [ ] Tests: `progress_counts_batch_and_resets` (push 2 ids, finish 1 → 1/2, finish other → 0/0), `cancel_pending_drops_waiting` (push 3 → cancel → total 0, stages cleared), `push_existing_does_not_double_count`, `uncompressed_summary_counts_moments`.
- [ ] Implement; worker uses `Shared::finish(id)`; `cargo test`.

### Task 2: Commands + event
**Files:** `src-tauri/src/commands.rs`, `src-tauri/src/lib.rs`
- [ ] `compress_all`, `compress_progress`, `compress_cancel`, `compress_summary`; register; emit `compress-progress` with `progress()` in on_stage callback. `cargo clippy`.

### Task 3: Frontend
**Files:** `src/api.ts`, `src/mock/backend.ts`, `src/pages/Settings.tsx`, `src/pages/Library.tsx`, `src/components/CompressProgress.tsx` (new hook + pill), CSS
- [ ] API types + calls; mock implements queue-ish progress.
- [ ] Settings row: summary, button, ConfirmDialog with warning when `moments > 0`, progress bar + Cancel.
- [ ] Toggle on: confirm with warning when `moments > 0`.
- [ ] Library: pill in header; bulk Compress confirm when selection has Moments clips.
- [ ] `npm run build`, `npm test`, verify in browser with mock.
