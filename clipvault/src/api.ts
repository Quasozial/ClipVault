/**
 * Typed wrappers for every ClipVault Tauri command and event.
 *
 * Commands reject with an `Error` whose message is the backend's
 * human-readable string; callers surface it (toast or inline) — see
 * `lib/toast.ts`. In dev, `?mock` in the URL (or `VITE_MOCK=1`) swaps the
 * Tauri IPC for in-memory fixtures (`mock/backend.ts`) so the UI can be
 * previewed in a plain browser; the mock is never part of a production build.
 */
import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { reportError } from "./lib/toast";

// ----- payload types (snake_case, as serialized by Rust) -----

export type MarkerKind = "saved" | "goal" | "laugh" | "manual" | "imported" | "kill" | "round_win" | "assist" | "save" | "demo";

export interface Marker {
  t_s: number;
  kind: MarkerKind;
  label: string;
}

export interface Clip {
  id: string;
  title: string;
  description: string;
  path: string;
  game: string;
  /** RFC3339 with offset. */
  recorded_at: string;
  duration_s: number;
  fps: number;
  width: number;
  height: number;
  size: number;
  trim_in: number | null;
  trim_out: number | null;
  thumbnail_path: string | null;
  source: "native" | "moments" | string;
  source_id: string | null;
  tags: string[];
  markers: Marker[];
  starred: boolean;
  /** Re-encoded to AV1 by background compression (or tried: it was not smaller). */
  compressed: boolean;
  /** Size before compression replaced the file; null if it never did (or did before this was recorded). */
  original_size: number | null;
}

export interface AudioTrack {
  /** Audio stream index in the file. */
  index: number;
  /** Title stored in the file (`Game`, `Mic`, ...). */
  title: string;
  /** Display name (`Desktop audio`, `Microphone`, ...). */
  label: string;
  kind: "game" | "mic" | "voice" | "other";
  /** This track alone, as an .m4a. */
  path: string;
  /** Peak level 0..1 per 1/peaks_per_sec s. */
  peaks: number[];
  peaks_per_sec: number;
}

export interface ExportTrack {
  /** `AudioTrack.index`. */
  index: number;
  /** 0..2, 1 = unchanged. */
  volume: number;
}

export interface ExportOptions {
  /** File name suffix. */
  label: string;
  /** Size cap in MB (decimal); null = quality-based. */
  max_mb: number | null;
  /** Output height; null = source. */
  height: number | null;
  /** Tracks to mix into the one output track; muted ones left out. */
  tracks: ExportTrack[];
}

export type SortOrder = "newest" | "oldest";

export interface ClipFilter {
  game?: string;
  /** Words that must all match title, description, tags, game, date (2026-11-20) or a marker. */
  search?: string;
  starred?: boolean;
  sort?: SortOrder;
}

export interface Game {
  id: number;
  name: string;
  exe_names: string[];
  path: string | null;
  enabled: boolean;
}

export interface RunningProcess {
  pid: number;
  name: string;
  exe: string;
  path: string | null;
}

export type Encoder =
  | "Auto"
  | "H264Nvenc"
  | "HevcNvenc"
  | "Av1Nvenc"
  | "H264Amf"
  | "HevcAmf"
  | "Av1Amf"
  | "H264Qsv"
  | "HevcQsv"
  | "Av1Qsv"
  | "X264";

export interface EncoderOption {
  id: Encoder;
  label: string;
  hardware: boolean;
}

/** Encoders this PC can run (best first; empty = not known yet) and what "Automatic" picks. */
export interface EncoderList {
  available: EncoderOption[];
  auto: EncoderOption;
}

export interface Settings {
  fps: number;
  save_length_s: number;
  max_save_length_s: number;
  encoder: Encoder;
  bitrate_kbps: number;
  output_height: number;
  monitor_id: string | null;
  game_capture: "Window" | "Monitor";
  desktop_capture: boolean;
  buffer_dir: string;
  capture_dir: string;
  mic_device: string | null;
  output_device: string | null;
  mic_enabled: boolean;
  discord_split: boolean;
  laugh_enabled: boolean;
  laugh_threshold_dbfs: number;
  hotkey_save: string;
  hotkey_mark: string;
  hotkey_toggle_desktop: string;
  start_with_windows: boolean;
  /** Re-encode saved clips to AV1 in the background. */
  compress_clips: boolean;
  auto_save: AutoSave;
  /** Shared secret in CS2's Game State Integration cfg; empty until installed. */
  cs2_gsi_token: string;
}

/** Which events save a clip on their own. */
export interface AutoSave {
  enabled: boolean;
  /** Seconds to wait after the last event (2–30). */
  wait_s: number;
  cs2_kill: boolean;
  cs2_multikill: boolean;
  /** Kills in one round that count as a multi-kill (2–5). */
  cs2_multikill_min: number;
  cs2_round_win: boolean;
  /** Rocket League, your own plays only. */
  rl_goal: boolean;
  rl_assist: boolean;
  rl_save: boolean;
  rl_epic_save: boolean;
  rl_demo: boolean;
  laugh: boolean;
  manual: boolean;
}

export type HotkeyAction = "SaveClip" | "Mark" | "ToggleDesktop";

export interface HotkeyError {
  action: HotkeyAction;
  accelerator: string;
  reason: string;
}

export interface DisplayInfo {
  id: string;
  output_idx: number;
  width: number;
  height: number;
  refresh_hz: number;
  primary: boolean;
  hdr: boolean;
}

export interface AudioDevice {
  id: string;
  name: string;
  is_input: boolean;
  is_default: boolean;
}

export interface RlStatsInfo {
  status: "enabled" | "disabled" | "not_found";
  ini_path: string | null;
  port: number;
  listener_connected: boolean;
  rl_install: string | null;
  note: string | null;
}

export interface Cs2GsiInfo {
  status: "installed" | "stale" | "not_installed" | "not_found";
  cfg_path: string | null;
  /** CS2 posted game state within the last 30 s. */
  receiving: boolean;
  /** The listener cannot open its port. */
  listener_error: string | null;
  note: string | null;
}

export interface Health {
  state: "idle" | "recording" | "restarting" | "failing";
  reason: string | null;
  target: string | null;
}

export interface ImportReport {
  imported: number;
  skipped_existing: number;
  missing_files: string[];
  games_imported: number;
  /** Known to be unreliable: re-fetch settings after an import instead. */
  settings_changed: boolean;
  imported_settings: { capture_dir: string | null; fps: number | null };
}

export interface ImportProgress {
  done: number;
  total: number;
}

/** Library clips stored directly in a folder (moving the clip folder). */
export interface MovePreview {
  count: number;
  bytes: number;
}

export interface MoveProgress {
  done: number;
  total: number;
  bytes_done: number;
  bytes_total: number;
}

export interface MoveReport {
  moved: number;
  /** Held by background compression; move again later. */
  skipped_busy: number;
  /** `"<file>: <reason>"` for clips that stayed where they were. */
  failed: string[];
  /** Moved, but the original file could not be deleted from the old folder. */
  originals_kept: string[];
  cancelled: boolean;
}

/** The running or last finished clip move. */
export interface MoveState {
  running: boolean;
  from: string;
  to: string;
  progress: MoveProgress | null;
  report: MoveReport | null;
  error: string | null;
}

/** Disk use shown on the Clips & storage page. */
export interface StorageInfo {
  /** Drive holding the clip folder. */
  total: number;
  free: number;
  /** All library clips. */
  clips_bytes: number;
  clip_count: number;
}

/** Where a clip is in background compression. */
export type CompressStage = "queued" | "encoding" | "swapping";

/** Current compression batch: clips queued since the queue was last empty. `total` 0: idle. */
export interface CompressProgress {
  done: number;
  total: number;
  /** Clip being encoded (or swapped in). */
  current: string | null;
}

/** Clips compression would still work on. */
export interface CompressSummary {
  count: number;
  /** Of `count`, clips imported from SteelSeries Moments. */
  moments: number;
  bytes: number;
}

export interface EventMap {
  "health-changed": Health;
  "clip-saved": Clip;
  /** A clip changed in the background (compression finished). */
  "clip-updated": Clip;
  /** A clip's compression stage changed (`null`: finished or given up). */
  "compress-status": { id: string; stage: CompressStage | null };
  /** Batch progress changed (any stage change). */
  "compress-progress": CompressProgress;
  "mic-level": { dbfs: number };
  "import-progress": ImportProgress;
  /** A clip move started, moved a file or ended. */
  "move-status": MoveState;
  /** Clips moved to another folder: lists reload their paths. */
  "clips-moved": null;
  /** Main window hidden to the tray (close button) or shown again from the tray. */
  "window-visibility": { visible: boolean };
  /** Stored settings changed (any source: this page, tray / hotkey desktop toggle, Moments import). */
  "settings-changed": null;
}

// ----- backend seam (real Tauri IPC or dev mock) -----

export interface Backend {
  invoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T>;
  listen<E extends keyof EventMap>(event: E, cb: (payload: EventMap[E]) => void): Promise<() => void>;
  fileSrc(path: string): string;
}

const tauriBackend: Backend = {
  invoke: (cmd, args) => invoke(cmd, args),
  listen: (event, cb) => listen(event, (e) => cb(e.payload as never)),
  fileSrc: (path) => convertFileSrc(path),
};

let backend: Backend = tauriBackend;
export let isMock = false;

/** Call once before rendering: picks the dev mock when asked for. */
export async function initApi(): Promise<void> {
  if (import.meta.env.DEV) {
    const wanted = import.meta.env.VITE_MOCK === "1" || new URLSearchParams(window.location.search).has("mock");
    if (wanted) {
      const { createMockBackend } = await import("./mock/backend");
      backend = createMockBackend();
      isMock = true;
    }
  }
}

/** Normalises whatever the IPC rejects with into an Error with a readable message. */
function asError(e: unknown): Error {
  if (e instanceof Error) return e;
  if (typeof e === "string") return new Error(e);
  try {
    return new Error(JSON.stringify(e));
  } catch {
    return new Error(String(e));
  }
}

async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await backend.invoke<T>(cmd, args);
  } catch (e) {
    throw asError(e);
  }
}

export const fileSrc = (path: string) => backend.fileSrc(path);

// ----- commands -----

export const api = {
  // health & misc
  getHealth: () => call<Health>("get_health"),
  getHotkeyErrors: () => call<HotkeyError[]>("get_hotkey_errors"),
  setSettingsOpen: (open: boolean) => call<null>("set_settings_open", { open }),
  momentsDbAvailable: () => call<boolean>("moments_db_available"),
  importMoments: (generateThumbnails: boolean) => call<ImportReport>("import_moments", { generateThumbnails }),

  // clips
  listClips: (filter: ClipFilter) => call<Clip[]>("list_clips", { filter }),
  getClip: (id: string) => call<Clip>("get_clip", { id }),
  updateClipMeta: (id: string, title: string, description: string, tags: string[]) =>
    call<Clip>("update_clip_meta", { id, title, description, tags }),
  setTrim: (id: string, trimIn: number | null, trimOut: number | null) =>
    call<Clip>("set_trim", { id, trimIn, trimOut }),
  exportTrimmed: (id: string, accurate: boolean) => call<string>("export_trimmed", { id, accurate }),
  deleteClip: (id: string) => call<null>("delete_clip", { id }),
  setStarred: (id: string, starred: boolean) => call<Clip>("set_starred", { id, starred }),
  /** One transaction; unknown ids skipped. Returns the changed clips. */
  setStarredMany: (ids: string[], starred: boolean) => call<Clip[]>("set_starred_many", { ids, starred }),
  /** Merges tags into every clip (case-insensitive, existing kept). Returns the changed clips. */
  addTagsMany: (ids: string[], tags: string[]) => call<Clip[]>("add_tags_many", { ids, tags }),
  /** Re-encodes for sharing into `<capture dir>/Exports`; returns the new file's path. */
  exportClip: (id: string, options: ExportOptions) => call<string>("export_clip", { id, options }),
  /** Only files in <capture dir>\Exports. */
  copyFileToClipboard: (path: string) => call<void>("copy_file_to_clipboard", { path }),
  revealInFolder: (path: string) => call<null>("reveal_in_folder", { path }),
  ensureThumbnail: (id: string) => call<string | null>("ensure_thumbnail", { id }),
  /** Hover-scrub strip: 8 frames side by side in one JPEG; `null` when it cannot be made. */
  ensureScrubStrip: (id: string) => call<string | null>("ensure_scrub_strip", { id }),
  audioTracks: (id: string) => call<AudioTrack[]>("audio_tracks", { id }),
  /** Queues background AV1 compression; `clip-updated` follows when done. */
  compressClip: (id: string) => call<null>("compress_clip", { id }),
  /** `null`: the clip is not waiting for or in compression. */
  compressStatus: (id: string) => call<CompressStage | null>("compress_status", { id }),
  /** Queues every uncompressed native / Moments clip. */
  compressAll: () => call<CompressProgress>("compress_all"),
  compressProgress: () => call<CompressProgress>("compress_progress"),
  /** Drops waiting clips; the running one finishes. Returns how many were dropped. */
  compressCancel: () => call<number>("compress_cancel"),
  compressSummary: () => call<CompressSummary>("compress_summary"),

  // games
  listGames: () => call<Game[]>("list_games"),
  setGameEnabled: (id: number, enabled: boolean) => call<null>("set_game_enabled", { id, enabled }),
  listRunningProcesses: () => call<RunningProcess[]>("list_running_processes"),
  addGameFromProcess: (pid: number) => call<Game>("add_game_from_process", { pid }),

  // settings & devices
  getSettings: () => call<Settings>("get_settings"),
  saveSettings: (settings: Settings) => call<HotkeyError[]>("save_settings", { settings }),
  listDisplays: () => call<DisplayInfo[]>("list_displays"),
  listEncoders: () => call<EncoderList>("list_encoders"),
  /** Whether this page's `<video>` decodes HEVC; without it Auto records H.264. */
  reportPlayback: (hevc: boolean) => call<null>("report_playback", { hevc }),
  openHevcStorePage: () => call<null>("open_hevc_store_page"),
  openLogsFolder: () => call<null>("open_logs_folder"),
  listAudioDevices: () => call<AudioDevice[]>("list_audio_devices"),
  /** Disk space of the drive holding `dir`, and the library's size. */
  storageInfo: (dir: string) => call<StorageInfo>("storage_info", { dir }),
  /** Windows folder picker; `null` when cancelled. */
  pickFolder: (start: string | null) => call<string | null>("pick_folder", { start }),
  /** Library clips stored directly in `from`. */
  moveClipsPreview: (from: string) => call<MovePreview>("move_clips_preview", { from }),
  /** Starts moving them to `to` in the background; `move-status` follows. */
  moveClips: (from: string, to: string) => call<null>("move_clips", { from, to }),
  /** The running or last finished move; `null`: none since ClipVault started. */
  moveStatus: () => call<MoveState | null>("move_status"),
  /** Stops a running move after the current file. */
  cancelMoveClips: () => call<null>("cancel_move_clips"),

  // Rocket League
  rlStatsStatus: () => call<RlStatsInfo>("rl_stats_status"),
  rlEnableStats: () => call<RlStatsInfo>("rl_enable_stats"),
  cs2GsiStatus: () => call<Cs2GsiInfo>("cs2_gsi_status"),
  cs2GsiInstall: () => call<Cs2GsiInfo>("cs2_gsi_install"),
};

// ----- events -----

/** Subscribes to a backend event; returns the unsubscribe function. */
export function on<E extends keyof EventMap>(event: E, cb: (payload: EventMap[E]) => void): () => void {
  let unlisten: (() => void) | null = null;
  let cancelled = false;
  backend
    .listen(event, cb)
    .then((u) => {
      if (cancelled) u();
      else unlisten = u;
    })
    .catch((e) => reportError(`Could not subscribe to ${event}`, e));
  return () => {
    cancelled = true;
    unlisten?.();
  };
}
