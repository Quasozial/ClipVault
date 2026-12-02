# Compress all clips — design (short)

## Why
User no longer uses SteelSeries Moments and wants to shrink the whole library in one go, with visible progress. Compression re-encodes files in place, so imported Moments clips may stop working in Moments: say so before it happens.

## Today
- `Compressor` queue (AV1, one clip at a time, waits while a game records), per-clip `compress-status` events.
- Library bulk "Compress" queues selected clips; only a toast.
- Turning on the "Compress saved clips" setting already calls `enqueue_pending()` (all uncompressed native + Moments clips), silently.

## Goals
- "Compress all clips now" button in Settings next to the toggle, showing how many uncompressed clips and their size.
- Confirm dialog; when Moments-imported clips are in the set, warn they may no longer play/be recognized in SteelSeries Moments and that it can't be undone.
- Overall progress (done / total, current clip) in Settings and a small indicator in the Library header, with Cancel (drops waiting clips; the running one finishes).
- Same Moments warning on bulk Compress (when selection has Moments clips) and when turning the auto-compress toggle on.

Non-goals: parallel encodes, choosing codec/quality, undo.

## Approaches
1. **Batch counters in the backend `Compressor` (picked).** `done/total` tracked where the queue lives; one `compress-progress` event; any page reads `compress_progress`. Correct across pages and app restarts of the UI.
2. Frontend counts `compress-status` events. No backend change, but each page counts separately and misses events from before it mounted.
3. New dedicated batch job separate from the queue. Duplicates the worker; rejected.

## Design
- `Queue` gains `batch_total`, `batch_done`; new id pushed: total+1; worker finish: done+1; queue empty and idle: both reset to 0.
- `Compressor::progress() -> Progress { done, total, current: Option<String> }`, `cancel_pending()` (removes waiting ids, emits stage `null` for each, lowers total).
- Commands: `compress_all` (= `enqueue_pending`), `compress_progress`, `compress_cancel`, `compress_summary` -> `{ count, moments, bytes }` of uncompressed native+Moments clips.
- Event `compress-progress` emitted from the existing stage callback in `lib.rs`.
- Frontend: `api` + mock backend; Settings row button + `ConfirmDialog` + progress bar; Library header pill "Compressing n / N" + Cancel; warnings as above.

## Builder's calls
Progress emitted on every stage change (no throttle; events are cheap). Cancel does not abort the running encode.
