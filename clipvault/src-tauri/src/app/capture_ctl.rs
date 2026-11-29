//! Capture lifecycle for one target: display selection, audio layout, the
//! FFmpeg supervisor and the Rocket League stats listener.
//!
//! Owned by the control loop (one task), so no locking. Start order per
//! (re)start: resolve display ⇒ plan audio (pipes + sources only recreated when
//! the layout changes; pipe servers exist before FFmpeg spawns) ⇒
//! `SaveService::set_capture_info` ⇒ `Supervisor::start`.
use super::plan::{is_cs2, is_rocket_league, output_size, target_name};
use crate::audio::pipes::PipeWriter;
use crate::audio::sources::{plan_sources, process_loopback_supported, AudioSource, LevelCallback, SourceKind};
use crate::capture::args::{layout_key, AudioInput, AudioPipe, CaptureSpec, VideoSource};
use crate::capture::display::{list_displays, resolve_display, window_monitor};
use crate::capture::supervisor::{Health, Supervisor};
use crate::db::games::Game;
use crate::events::EventBus;
use crate::game_watcher::{game_exes, CaptureTarget};
use crate::notify::{Ui, APP_TITLE};
use crate::cs2_gsi::{self, server::CS2_GSI_PORT};
use crate::rl_stats;
use crate::save::{CaptureInfo, SaveService};
use crate::settings::{Encoder, GameCapture, Settings};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

/// One mic level window: linear RMS and window start.
pub type Level = (f32, SystemTime);

struct AudioLayout {
    plan: Vec<(SourceKind, &'static str)>,
    pipes: Vec<AudioPipe>,
    /// Dropped (threads joined) when the layout changes or capture stops.
    _sources: Vec<AudioSource>,
    /// Keep the pipe servers alive as long as the layout.
    _writers: Vec<PipeWriter>,
}

static PIPE_GEN: AtomicU64 = AtomicU64::new(0);

/// How long stopping the audio sources may take before their threads are left behind.
const AUDIO_STOP_WAIT: Duration = Duration::from_secs(5);

impl AudioLayout {
    fn create(plan: Vec<(SourceKind, &'static str)>, levels: &mpsc::Sender<Level>) -> anyhow::Result<AudioLayout> {
        let generation = PIPE_GEN.fetch_add(1, Ordering::Relaxed);
        let (mut pipes, mut writers, mut sources) = (Vec::new(), Vec::new(), Vec::new());
        for (i, (kind, title)) in plan.iter().enumerate() {
            let name = format!("clipvault-{}-{generation}-{i}", std::process::id());
            let w = PipeWriter::new(&name)?;
            let on_level: Option<LevelCallback> = (*title == "Mic").then(|| {
                let tx = levels.clone();
                // Capture thread: never block, drop the window if the consumer lags.
                Box::new(move |rms: f32, at: SystemTime| {
                    let _ = tx.try_send((rms, at));
                }) as LevelCallback
            });
            sources.push(AudioSource::start(kind.clone(), w.clone(), on_level)?);
            pipes.push(AudioPipe { pipe_name: name, title });
            writers.push(w);
        }
        Ok(AudioLayout { plan, pipes, _sources: sources, _writers: writers })
    }
}

pub struct CaptureController {
    pub(super) supervisor: Arc<Supervisor>,
    pub(super) save: Arc<SaveService>,
    pub(super) bus: Arc<EventBus>,
    pub(super) ui: Arc<dyn Ui>,
    pub(super) levels: mpsc::Sender<Level>,
    pub(super) video_source: VideoSource,
    pub(super) ffmpeg_found: bool,
    /// Shared with the UI: the stats listener has a socket to Rocket League.
    rl_connected: Arc<AtomicBool>,
    audio: Option<AudioLayout>,
    rl: Option<CancellationToken>,
    /// Unix ms of the last accepted CS2 game-state post (0: none).
    cs2_last_post: Arc<AtomicU64>,
    cs2: Option<CancellationToken>,
    target: CaptureTarget,
    /// Exe names of the target game (None for Desktop/None); recorded as a
    /// window when `Settings::game_capture` says so.
    game_exes: Option<Vec<String>>,
    /// ddagrab output in use by the running capture.
    output_idx: Option<u32>,
    /// Set after FFmpeg could not open the selected output; cleared by a new
    /// target, a capture-relevant settings change, or the wanted output being
    /// listed again (see [`PrimaryFallback`]).
    force_primary: PrimaryFallback,
    /// Video encoders this PC can run, best first (empty: unknown).
    encoders: Vec<Encoder>,
    /// Encoder notices already shown (once per process each).
    notices_shown: Vec<String>,
    /// The app's player can decode HEVC (else Auto avoids it).
    hevc_playable: bool,
}

impl CaptureController {
    #[allow(clippy::too_many_arguments)] // wires the app's parts together once at startup; a builder would only add noise
    pub fn new(
        supervisor: Arc<Supervisor>,
        save: Arc<SaveService>,
        bus: Arc<EventBus>,
        ui: Arc<dyn Ui>,
        levels: mpsc::Sender<Level>,
        video_source: VideoSource,
        ffmpeg_found: bool,
        rl_connected: Arc<AtomicBool>,
        cs2_last_post: Arc<AtomicU64>,
        encoders: Vec<Encoder>,
        hevc_playable: bool,
    ) -> Self {
        Self {
            supervisor,
            save,
            bus,
            ui,
            levels,
            video_source,
            ffmpeg_found,
            rl_connected,
            audio: None,
            rl: None,
            cs2_last_post,
            cs2: None,
            target: CaptureTarget::None,
            game_exes: None,
            output_idx: None,
            force_primary: PrimaryFallback::default(),
            encoders,
            notices_shown: Vec::new(),
            hevc_playable,
        }
    }

    /// The player's HEVC support changed: restart a running capture whose
    /// encoder pick changes with it.
    pub async fn set_hevc_playable(&mut self, ok: bool, s: &Settings) {
        let pick = |c: &Self| crate::capture::encoders::resolve_for_playback(s.encoder, &c.encoders, c.hevc_playable).0;
        let before = pick(self);
        self.hevc_playable = ok;
        if pick(self) != before && self.target != CaptureTarget::None {
            tracing::info!("player HEVC support changed: restarting capture with {:?}", pick(self));
            self.start(s).await;
        }
    }

    /// The encoder recording uses for `wanted`, toasting (once each) when it is
    /// not the one picked or when it is the CPU.
    fn pick_encoder(&mut self, wanted: Encoder) -> Encoder {
        let (enc, notice) = crate::capture::encoders::resolve_for_playback(wanted, &self.encoders, self.hevc_playable);
        let cpu = (enc == Encoder::X264 && wanted != Encoder::X264 && !self.encoders.is_empty())
            .then(|| crate::capture::encoders::CPU_NOTICE.to_string());
        for n in [notice, cpu].into_iter().flatten() {
            if !self.notices_shown.contains(&n) {
                tracing::warn!("{n}");
                self.ui.toast(APP_TITLE, &n);
                self.notices_shown.push(n);
            }
        }
        enc
    }

    /// SDR white in scRGB units for the native FP16 grabber
    /// (`capture::hdr_grab`), used on every monitor; `None` for test sources.
    fn hdr_sdr_white(&self, display: &crate::capture::display::DisplayInfo) -> Option<f32> {
        (self.video_source == VideoSource::Ddagrab).then(|| sdr_white(display.hdr, display.sdr_white_level))
    }

    pub fn target(&self) -> &CaptureTarget {
        &self.target
    }

    /// New target from the game watcher.
    pub async fn set_target(&mut self, t: CaptureTarget, s: &Settings, games: &[Game]) {
        self.target = t.clone();
        self.game_exes = game_window_for(&t, games);
        // A new target picks its own monitor; an old output blip must not pin it.
        self.force_primary.clear();
        self.stop_rl();
        self.stop_cs2();
        if t == CaptureTarget::None {
            self.stop().await;
            return;
        }
        if is_rocket_league(&t, games) {
            self.start_rl(games);
        }
        if is_cs2(&t, games) {
            self.start_cs2(s);
        }
        self.start(s).await;
    }

    /// The watcher's current target, called on ticks that report no change:
    /// takes over a new pid of the same game (relaunch within the grace,
    /// Easy Anti-Cheat bootstrap then game) without a restart, so the monitor
    /// checks follow the live process. Returns whether the pid changed.
    pub fn follow_game_pid(&mut self, t: &CaptureTarget) -> bool {
        if !same_game_new_pid(&self.target, t) {
            return false;
        }
        tracing::info!("game process changed: {:?} -> {t:?}", self.target);
        self.target = t.clone();
        true
    }

    /// Restart for a capture-relevant settings change (no-op while idle).
    pub async fn settings_changed(&mut self, s: &Settings) {
        self.force_primary.clear();
        if self.target != CaptureTarget::None {
            self.start(s).await;
        }
    }

    /// Game window moved to another monitor (or appeared after capture
    /// started): restart on that monitor. Also leaves the primary-monitor
    /// fallback once the wanted output is listed again. Called on every
    /// watcher tick.
    pub async fn recheck_game_monitor(&mut self, s: &Settings) {
        if self.force_primary.active() {
            self.recheck_forced_primary(s).await;
            return;
        }
        let CaptureTarget::Game { pid, .. } = &self.target else { return };
        let (Some(current), Some(id)) = (self.output_idx, window_monitor(*pid)) else { return };
        let Ok(displays) = list_displays() else { return };
        let Some(d) = displays.iter().find(|d| d.id.eq_ignore_ascii_case(&id)) else { return };
        if d.output_idx != current {
            tracing::info!("game window on {id} (output {}), was output {current}: restarting capture", d.output_idx);
            self.start(s).await;
        }
    }

    /// Recording the primary after an output went missing: once the wanted
    /// output is listed again (and the fallback is old enough not to flap),
    /// restart on it.
    async fn recheck_forced_primary(&mut self, s: &Settings) {
        let wanted = match &self.target {
            CaptureTarget::Game { pid, .. } => window_monitor(*pid),
            CaptureTarget::Desktop => s.monitor_id.clone(),
            CaptureTarget::None => return,
        };
        let Some(id) = wanted else { return };
        let Ok(displays) = list_displays() else { return };
        let back = displays.iter().any(|d| d.id.eq_ignore_ascii_case(&id) && Some(d.output_idx) != self.output_idx);
        if self.force_primary.retry_due(Instant::now(), back) {
            tracing::info!("monitor {id} available again: leaving the primary-monitor fallback");
            self.force_primary.clear();
            self.start(s).await;
        }
    }

    /// FFmpeg reported that the selected output cannot be enumerated: fall back
    /// to the primary monitor once (toast) and restart.
    pub async fn output_missing(&mut self, s: &Settings) {
        if self.target == CaptureTarget::None || self.force_primary.active() {
            return;
        }
        let primary = primary_output();
        if self.output_idx == Some(primary) {
            return; // already on the primary; the watchdog keeps retrying
        }
        tracing::warn!("output {:?} not available; falling back to primary output {primary}", self.output_idx);
        self.force_primary.force(Instant::now());
        self.ui.toast(APP_TITLE, "Selected monitor not available – recording primary monitor");
        self.start(s).await;
    }

    async fn start(&mut self, s: &Settings) {
        if !self.ffmpeg_found {
            let h = Health::Failing { reason: "FFmpeg not found".into() };
            self.ui.health_changed(&h, None);
            return;
        }
        // a. Display.
        let displays = list_displays().unwrap_or_else(|e| {
            tracing::warn!("listing displays: {e:#}");
            Vec::new()
        });
        // Games record the monitor their window is on; the configured monitor
        // applies to desktop recording only.
        let (wanted, desktop) = match &self.target {
            CaptureTarget::Game { pid, .. } => (window_monitor(*pid), false),
            _ => (s.monitor_id.clone(), true),
        };
        let (display, fell_back) = resolve_display(&displays, wanted.as_deref());
        let output_idx = if self.force_primary.active() { primary_output() } else { display.output_idx };
        // The monitor actually captured (differs from `display` when forced to primary).
        let display = displays.iter().find(|d| d.output_idx == output_idx).cloned().unwrap_or(display);
        if fell_back && desktop && !self.force_primary.active() {
            self.ui.toast(APP_TITLE, "Selected monitor not found – recording primary");
        }
        // b. Audio: keep pipes and sources while the layout is unchanged.
        let plan = plan_sources(s, process_loopback_supported());
        if audio_setup_needed(self.audio.as_ref().map(|a| a.plan.as_slice()), &plan) {
            self.drop_audio().await;
            match AudioLayout::create(plan, &self.levels) {
                Ok(a) => self.audio = Some(a),
                Err(e) => {
                    // FFmpeg still starts, without audio inputs: this capture
                    // records video only. `self.audio` stays `None`, so the next
                    // capture start (new target, settings change, monitor
                    // fallback) tries the audio setup again. Not on a watchdog
                    // restart of FFmpeg: that keeps the buffer, and segments
                    // with and without audio tracks cannot be concatenated
                    // into one clip.
                    tracing::error!("audio setup failed: {e:#}; recording video only until the next capture start");
                    self.ui.toast(APP_TITLE, &format!("Audio capture could not start ({e}) – recording video only"));
                }
            }
        }
        let pipes: Vec<AudioPipe> = self.audio.as_ref().map(|a| a.pipes.clone()).unwrap_or_default();
        // c. Spec + capture info, before every start.
        let hdr_sdr_white = self.hdr_sdr_white(&display);
        let (mut out_w, out_h) = output_size(s.output_height);
        if hdr_sdr_white.is_some() {
            out_w = out_w.div_ceil(4) * 4; // the HDR shader writes 4 pixels per store
        }
        let encoder = self.pick_encoder(s.encoder);
        let game_window = spec_game_window(self.game_exes.as_ref(), s.game_capture);
        let spec = CaptureSpec {
            output_idx,
            fps: s.fps,
            out_w,
            out_h,
            hdr_sdr_white,
            ddagrab_fallback: !display.hdr,
            encoder,
            bitrate_kbps: s.bitrate_kbps,
            audio_inputs: pipes.iter().cloned().map(AudioInput::Pipe).collect(),
            segment_dir: s.segment_dir(),
            segment_prefix: String::new(),
            video_source: self.video_source,
            wallclock_origin_us: 0,
            game_window,
        };
        // Keyed by stream layout: a later save of this footage (after the game
        // ended, or after a restart with another layout) still gets its info.
        self.save.set_capture_info(
            layout_key(&spec),
            CaptureInfo {
                fps: s.fps,
                width: out_w,
                height: out_h,
                track_titles: pipes.iter().map(|p| p.title.to_string()).collect(),
                label: target_name(&self.target).unwrap_or_else(|| "Desktop".into()),
            },
        );
        let (dw, dh, dhz, hdr) = (display.width, display.height, display.refresh_hz, display.hdr);
        let white = spec.hdr_sdr_white;
        let tracks = pipes.iter().map(|p| p.title).collect::<Vec<_>>();
        match &spec.game_window {
            Some(exes) => tracing::info!(
                "capture start: {:?} as its window {exes:?} (window capture; monitor output {output_idx} {dw}x{dh}@{dhz} hdr={hdr} sdr_white={white:?}), {out_w}x{out_h}@{} {:?}, tracks {tracks:?}",
                self.target,
                s.fps,
                encoder,
            ),
            None => tracing::info!(
                "capture start: {:?} on output {output_idx} ({dw}x{dh}@{dhz} hdr={hdr} sdr_white={white:?}), {out_w}x{out_h}@{} {:?}, tracks {tracks:?}",
                self.target,
                s.fps,
                encoder,
            ),
        }
        self.output_idx = Some(output_idx);
        // d. Go.
        self.supervisor.start(spec).await;
    }

    pub async fn stop(&mut self) {
        self.stop_rl();
        self.stop_cs2();
        self.supervisor.stop().await;
        self.output_idx = None;
        self.drop_audio().await;
    }

    async fn drop_audio(&mut self) {
        if let Some(a) = self.audio.take() {
            // Dropping joins the capture threads: keep that off the async
            // workers, and bounded: a WASAPI call on a removed device or a
            // restarting audio service can hang, and this is the control loop.
            // Pipe names are unique per layout, so a stuck thread left behind
            // does not collide with the next one.
            let join = tokio::task::spawn_blocking(move || drop(a));
            if tokio::time::timeout(AUDIO_STOP_WAIT, join).await.is_err() {
                tracing::warn!("audio capture did not stop within {} s; leaving its threads behind", AUDIO_STOP_WAIT.as_secs());
            }
        }
    }

    fn start_rl(&mut self, games: &[Game]) {
        let port = rl_stats::configured_port(rl_stats::find_rl_install(games).as_deref());
        let addr = SocketAddr::from(([127, 0, 0, 1], port));
        let token = CancellationToken::new();
        tracing::info!("Rocket League active: stats listener on {addr}");
        tokio::spawn(rl_stats::run_listener_flagged(addr, self.bus.clone(), token.clone(), self.rl_connected.clone()));
        self.rl = Some(token);
    }

    /// No token yet: the integration was never installed, CS2 posts nothing.
    fn start_cs2(&mut self, s: &Settings) {
        if s.cs2_gsi_token.is_empty() {
            tracing::info!("CS2 active: game state integration not installed, no listener");
            return;
        }
        let token = CancellationToken::new();
        tracing::info!("CS2 active: game state listener on 127.0.0.1:{CS2_GSI_PORT}");
        tokio::spawn(cs2_gsi::server::run_server(
            CS2_GSI_PORT,
            s.cs2_gsi_token.clone(),
            self.bus.clone(),
            token.clone(),
            self.cs2_last_post.clone(),
        ));
        self.cs2 = Some(token);
    }

    fn stop_cs2(&mut self) {
        if let Some(t) = self.cs2.take() {
            t.cancel();
        }
    }

    fn stop_rl(&mut self) {
        if let Some(t) = self.rl.take() {
            tracing::info!("stats listener stopped");
            t.cancel();
        }
    }
}

/// Same game (by name), different process.
fn same_game_new_pid(current: &CaptureTarget, new: &CaptureTarget) -> bool {
    matches!(
        (current, new),
        (CaptureTarget::Game { name: a, pid: p }, CaptureTarget::Game { name: b, pid: q }) if a == b && p != q
    )
}

/// Minimum time on the primary-monitor fallback before the wanted output is
/// tried again, so an output that is listed but cannot be opened does not
/// flip capture back and forth every watcher tick.
const FORCE_PRIMARY_RETRY: Duration = Duration::from_secs(30);

/// Primary-monitor fallback after FFmpeg could not open the selected output.
#[derive(Debug, Default)]
struct PrimaryFallback {
    since: Option<Instant>,
}

impl PrimaryFallback {
    fn force(&mut self, now: Instant) {
        self.since = Some(now);
    }

    fn clear(&mut self) {
        self.since = None;
    }

    fn active(&self) -> bool {
        self.since.is_some()
    }

    /// Leave the fallback: the wanted output is listed again (`wanted_back`)
    /// and the fallback is at least [`FORCE_PRIMARY_RETRY`] old.
    fn retry_due(&self, now: Instant, wanted_back: bool) -> bool {
        wanted_back && self.since.is_some_and(|t| now.saturating_duration_since(t) >= FORCE_PRIMARY_RETRY)
    }
}

/// Whether pipes and audio sources must be (re)created for `plan`: the layout
/// changed, or there is none because the last setup failed (so a failed setup
/// is retried on every capture start).
fn audio_setup_needed(current: Option<&[(SourceKind, &'static str)]>, plan: &[(SourceKind, &'static str)]) -> bool {
    current != Some(plan)
}

/// Exe names of the target game (None for Desktop/None, or a game whose exe
/// names are unknown: logged, that game then records its monitor).
fn game_window_for(target: &CaptureTarget, games: &[Game]) -> Option<Vec<String>> {
    let CaptureTarget::Game { name, .. } = target else { return None };
    let exes = games.iter().find(|g| &g.name == name).map(game_exes).filter(|e| !e.is_empty());
    if exes.is_none() {
        tracing::warn!("no exe names known for game {name:?}: its window cannot be found, recording its monitor");
    }
    exes
}

/// The window to record for this capture: the game's exes when the setting
/// records games as windows. The one place `Settings::game_capture` applies.
fn spec_game_window(exes: Option<&Vec<String>>, mode: GameCapture) -> Option<Vec<String>> {
    exes.filter(|_| mode == GameCapture::Window).cloned()
}

/// SDR white in scRGB units (1.0 = 80 nits). An SDR desktop duplicated as FP16
/// arrives as linear sRGB with white at exactly 1.0. On an HDR desktop it is
/// Windows' "SDR content brightness" (`level` in thousandths; unknown: the
/// default 200 nits).
pub(crate) fn sdr_white(hdr: bool, level: u32) -> f32 {
    if !hdr {
        return 1.0;
    }
    (if level > 0 { level } else { 2500 }) as f32 / 1000.0
}

/// ddagrab output of the primary monitor (0 if unknown).
fn primary_output() -> u32 {
    list_displays().ok().and_then(|d| d.into_iter().find(|d| d.primary).map(|d| d.output_idx)).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_exes_only_for_games_with_window_setting() {
        let games = [Game { id: 1, name: "Rocket League".into(), exe_names: vec!["RocketLeague_EAC.exe".into()], path: None, enabled: true }];
        let rl = CaptureTarget::Game { name: "Rocket League".into(), pid: 7 };
        let exes = game_window_for(&rl, &games);
        assert_eq!(exes, Some(vec!["rocketleague_eac.exe".into(), "rocketleague.exe".into()]));
        assert_eq!(spec_game_window(exes.as_ref(), GameCapture::Window), exes);
        assert_eq!(spec_game_window(exes.as_ref(), GameCapture::Monitor), None, "Monitor setting records the monitor");
        assert_eq!(game_window_for(&CaptureTarget::Desktop, &games), None);
        assert_eq!(spec_game_window(None, GameCapture::Window), None);
        let unknown = CaptureTarget::Game { name: "Unknown".into(), pid: 8 };
        assert_eq!(game_window_for(&unknown, &games), None);
    }

    #[test]
    fn sdr_white_per_desktop_kind() {
        assert_eq!(sdr_white(false, 0), 1.0);
        assert_eq!(sdr_white(false, 3000), 1.0, "level only applies with HDR on");
        assert_eq!(sdr_white(true, 3000), 3.0);
        assert_eq!(sdr_white(true, 0), 2.5);
    }

    #[test]
    fn follows_a_new_pid_of_the_same_game_only() {
        let rl = |pid| CaptureTarget::Game { name: "Rocket League".into(), pid };
        assert!(same_game_new_pid(&rl(7), &rl(42)));
        assert!(!same_game_new_pid(&rl(42), &rl(42)));
        assert!(!same_game_new_pid(&rl(7), &CaptureTarget::Game { name: "Other".into(), pid: 42 }));
        assert!(!same_game_new_pid(&CaptureTarget::Desktop, &rl(42)));
        assert!(!same_game_new_pid(&rl(7), &CaptureTarget::None));
    }

    #[test]
    fn primary_fallback_is_left_when_the_output_returns() {
        let t0 = Instant::now();
        let mut f = PrimaryFallback::default();
        assert!(!f.active());
        assert!(!f.retry_due(t0, true), "not forced => nothing to retry");
        f.force(t0);
        assert!(f.active());
        assert!(!f.retry_due(t0 + FORCE_PRIMARY_RETRY, false), "output still missing => stay on primary");
        assert!(!f.retry_due(t0 + Duration::from_secs(2), true), "too soon => no flapping");
        assert!(f.retry_due(t0 + FORCE_PRIMARY_RETRY, true), "output back => try it again");
        f.clear();
        assert!(!f.active(), "new target / settings change clears the fallback");
    }

    #[test]
    fn failed_audio_setup_is_retried_on_the_next_start() {
        let plan = vec![(SourceKind::Mic { device: None }, "Mic"), (SourceKind::Silence, "Discord")];
        assert!(audio_setup_needed(None, &plan), "no layout (setup failed) => set up again");
        assert!(!audio_setup_needed(Some(&plan), &plan), "same layout => keep pipes and sources");
        let other = vec![(SourceKind::Silence, "Mic"), (SourceKind::Silence, "Discord")];
        assert!(audio_setup_needed(Some(&other), &plan), "layout changed => recreate");
    }
}
