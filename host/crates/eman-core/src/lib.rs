pub mod mirror_input;
pub mod security;

use anyhow::Result;
use eman_proto::{KeyEventMsg, MobileInfoMsg, MonitorInfo, MouseEventMsg};
use std::collections::VecDeque;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionState {
    Idle,
    Handshake,
    Streaming,
    Disconnected,
}

#[derive(Debug, Clone, Copy)]
pub struct EncoderConfig {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub bitrate_bps: u32,
}

impl Default for EncoderConfig {
    fn default() -> Self {
        Self {
            width: 1280,
            height: 720,
            fps: 60,
            bitrate_bps: 4_000_000,
        }
    }
}

/// Captured raw frame from the OS desktop duplicator.
/// Platform backends can pass CPU BGRA or GPU-backed handles; for cross-platform
/// trait uniformity we expose dimensions, dirty-rect flag, and optional BGRA slice.
pub struct CapturedFrame {
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    pub timestamp_us: u64,
    pub has_dirty_rects: bool,
    pub bgra_data: Vec<u8>,
}

pub struct EncodedPacket {
    pub timestamp_us: u64,
    pub is_keyframe: bool,
    pub annex_b_data: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MonitorRect {
    pub id: u32,
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
    pub primary: bool,
}

impl Default for MonitorRect {
    fn default() -> Self {
        Self {
            id: 0,
            left: 0,
            top: 0,
            width: 1920,
            height: 1080,
            primary: true,
        }
    }
}

/// SHA-256 anti-echo guard for bidirectional clipboard sync.
#[derive(Default)]
pub struct ClipboardAntiEcho {
    last_remote_hash: Mutex<Option<String>>,
}

impl ClipboardAntiEcho {
    pub fn record_remote(&self, text: &str) {
        let h = security::sha256_hex(text.as_bytes());
        *self.last_remote_hash.lock().unwrap() = Some(h);
    }

    /// Returns true if `local_text` should be sent to remote (does NOT match last remote hash).
    pub fn should_send_local(&self, local_text: &str) -> bool {
        if local_text.len() > eman_proto::MAX_CLIPBOARD_LEN {
            return false;
        }
        let h = security::sha256_hex(local_text.as_bytes());
        let guard = self.last_remote_hash.lock().unwrap();
        guard.as_deref() != Some(h.as_str())
    }
}

pub trait ScreenCapturer: Send {
    fn primary_monitor(&self) -> Result<MonitorInfo>;
    fn monitors(&self) -> Result<Vec<MonitorInfo>> {
        Ok(vec![self.primary_monitor()?])
    }
    fn active_monitor_rect(&self) -> Result<MonitorRect> {
        let m = self.primary_monitor()?;
        Ok(MonitorRect {
            id: m.id,
            left: 0,
            top: 0,
            width: m.width as i32,
            height: m.height as i32,
            primary: m.primary,
        })
    }
    fn switch_monitor(&mut self, _monitor_id: u32) -> Result<bool> {
        Ok(false)
    }
    /// Capture next frame up to `timeout_ms`. Returns `Ok(None)` on timeout (no new frame).
    fn capture_frame(&mut self, timeout_ms: u32) -> Result<Option<CapturedFrame>>;
}

pub trait VideoEncoder: Send {
    fn encoder_name(&self) -> &str;
    fn output_resolution(&self) -> (u32, u32);
    fn force_keyframe(&mut self) -> Result<()>;
    fn encode(&mut self, frame: &CapturedFrame) -> Result<Vec<EncodedPacket>>;
}

pub trait InputInjector: Send {
    fn set_active_monitor_rect(&mut self, _rect: MonitorRect) {}
    fn handle_mouse(&mut self, event: MouseEventMsg) -> Result<()>;
    fn handle_key(&mut self, event: KeyEventMsg) -> Result<()>;
    fn handle_text(&mut self, text: &str) -> Result<()>;
    /// Must release every held modifier/key so zero keys stay stuck on disconnect.
    fn release_all_keys(&mut self) -> Result<()>;
}

pub trait MirrorViewer: Send {
    fn decoder_name(&self) -> &str;
    fn update_mobile_info(&mut self, info: &MobileInfoMsg) -> Result<()>;
    fn decode_and_present(
        &mut self,
        timestamp_us: u64,
        is_keyframe: bool,
        annex_b_data: &[u8],
    ) -> Result<bool>;
    fn update_telemetry(&mut self, _fps: u32, _rtt_ms: u64) {}
    fn set_control_badge(&mut self, _badge: &str) {}
    fn drain_outbound_events(&mut self) -> Vec<eman_proto::Packet> {
        Vec::new()
    }
    fn should_close(&self) -> bool {
        false
    }
    fn close(&mut self) {}
}

/// Computes the client-area `(width, height)` for the floating Phone Mirror Window
/// so the phone video fits within ~80% of the desktop work area while preserving
/// exact aspect ratio and leaving `bar_h` pixels for the slim bottom status pill bar.
pub fn compute_mirror_window_size(
    mobile_w: u32,
    mobile_h: u32,
    work_w: u32,
    work_h: u32,
    bar_h: u32,
) -> (u32, u32) {
    let mw = mobile_w.max(1) as f64;
    let mh = mobile_h.max(1) as f64;
    let max_vid_w = ((work_w.max(320) as f64) * 0.80).max(240.0);
    let max_vid_h = ((work_h.max(320) as f64) * 0.80 - (bar_h as f64)).max(240.0);
    let scale = (max_vid_w / mw).min(max_vid_h / mh).min(1.0);
    let vid_w = ((mw * scale).round() as u32).max(220);
    let vid_h = ((mh * scale).round() as u32).max(220);
    (vid_w, vid_h + bar_h)
}

pub trait HostService {
    fn create_capturer(&self) -> Result<Box<dyn ScreenCapturer>>;
    fn create_encoder(&self, cfg: EncoderConfig, src_w: u32, src_h: u32) -> Result<Box<dyn VideoEncoder>>;
    fn create_input_injector(&self) -> Result<Box<dyn InputInjector>>;
    fn create_mirror_viewer(&self, info: &MobileInfoMsg) -> Result<Box<dyn MirrorViewer>>;
    fn host_os(&self) -> &'static str;
}

/// Drop-stale-frame bounded queue (max 2 queued frames).
/// When full, drops the oldest queued frame and sets `force_idr = true`
/// so the encoder/sender recovers cleanly without latency buildup.
pub struct FrameDropQueue {
    inner: Mutex<QueueInner>,
    cv: Condvar,
    max_len: usize,
}

struct QueueInner {
    frames: VecDeque<EncodedPacket>,
    force_idr: bool,
    closed: bool,
}

impl FrameDropQueue {
    pub fn new(max_len: usize) -> Self {
        Self {
            inner: Mutex::new(QueueInner {
                frames: VecDeque::with_capacity(max_len),
                force_idr: false,
                closed: false,
            }),
            cv: Condvar::new(),
            max_len: max_len.max(1),
        }
    }

    /// Push a frame. Returns `true` if an older frame had to be dropped (backpressure).
    pub fn push(&self, pkt: EncodedPacket) -> bool {
        let mut guard = self.inner.lock().unwrap();
        let mut dropped = false;
        while guard.frames.len() >= self.max_len {
            guard.frames.pop_front();
            guard.force_idr = true;
            dropped = true;
        }
        guard.frames.push_back(pkt);
        self.cv.notify_one();
        dropped
    }

    pub fn take_force_idr(&self) -> bool {
        let mut guard = self.inner.lock().unwrap();
        let v = guard.force_idr;
        guard.force_idr = false;
        v
    }

    pub fn request_idr(&self) {
        let mut guard = self.inner.lock().unwrap();
        guard.force_idr = true;
    }

    pub fn pop_timeout(&self, timeout: Duration) -> Option<EncodedPacket> {
        let mut guard = self.inner.lock().unwrap();
        let deadline = Instant::now() + timeout;
        while guard.frames.is_empty() && !guard.closed {
            let now = Instant::now();
            if now >= deadline {
                return None;
            }
            let (g, _) = self.cv.wait_timeout(guard, deadline - now).unwrap();
            guard = g;
        }
        guard.frames.pop_front()
    }

    pub fn close(&self) {
        let mut guard = self.inner.lock().unwrap();
        guard.closed = true;
        self.cv.notify_all();
    }
}

static MONO_EPOCH: OnceLock<Instant> = OnceLock::new();

pub fn monotonic_ms() -> u64 {
    MONO_EPOCH.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// Thread-safe handle to wake `AdaptiveFpsController` to full active FPS from any thread.
#[derive(Clone)]
pub struct ActivitySignal {
    last_activity_ms: Arc<AtomicU64>,
}

impl ActivitySignal {
    pub fn mark(&self) {
        self.last_activity_ms
            .store(monotonic_ms(), Ordering::Relaxed);
    }
}

/// Wall-clock two-stage adaptive FPS throttling controller:
/// Keeps full `active_fps` (up to 60 FPS) for a `2000 ms` grace window after any
/// pixel, cursor, or remote input activity, then gently steps down to `15 FPS`
/// (never 3 FPS) while keeping `AcquireNextFrame` waits <= 33 ms.
pub struct AdaptiveFpsController {
    active_fps: u32,
    idle_fps: u32,
    grace_ms: u64,
    last_activity_ms: Arc<AtomicU64>,
    last_emit: Instant,
}

impl AdaptiveFpsController {
    pub fn new(active_fps: u32) -> Self {
        Self::with_grace(active_fps, 2000)
    }

    pub fn with_grace(active_fps: u32, grace_ms: u64) -> Self {
        let now_ms = monotonic_ms();
        Self {
            active_fps: active_fps.clamp(15, 60),
            idle_fps: 15,
            grace_ms,
            last_activity_ms: Arc::new(AtomicU64::new(now_ms)),
            last_emit: Instant::now() - Duration::from_secs(1),
        }
    }

    pub fn activity_signal(&self) -> ActivitySignal {
        ActivitySignal {
            last_activity_ms: self.last_activity_ms.clone(),
        }
    }

    pub fn mark_activity(&self) {
        self.last_activity_ms
            .store(monotonic_ms(), Ordering::Relaxed);
    }

    pub fn is_active(&self) -> bool {
        monotonic_ms().saturating_sub(self.last_activity_ms.load(Ordering::Relaxed)) <= self.grace_ms
    }

    pub fn capture_timeout_ms(&self) -> u32 {
        if self.is_active() {
            16
        } else {
            33
        }
    }

    /// Remaining capture wait bounded by `capture_timeout_ms()` so idle 15 FPS
    /// cadence (~66.6 ms) is not overshot by two full 33 ms waits + timer jitter.
    pub fn next_capture_timeout_ms(&self) -> u32 {
        let cap = self.capture_timeout_ms();
        let interval = self.current_interval();
        let elapsed = self.last_emit.elapsed();
        if elapsed >= interval {
            1
        } else {
            ((interval - elapsed).as_millis() as u32).clamp(1, cap)
        }
    }

    pub fn current_interval(&self) -> Duration {
        let fps = if self.is_active() {
            self.active_fps
        } else {
            self.idle_fps
        };
        Duration::from_micros(1_000_000 / fps as u64)
    }

    pub fn should_emit(&mut self, has_activity: bool) -> bool {
        if has_activity {
            self.mark_activity();
        }
        let now = Instant::now();
        if now.duration_since(self.last_emit) >= self.current_interval() {
            self.last_emit = now;
            true
        } else {
            false
        }
    }
}

/// Helper to run `adb reverse tcp:<port> tcp:<port>` using explicit adb path.
pub fn setup_adb_reverse(adb_path: &str, port: u16) -> Result<()> {
    let spec = format!("tcp:{port}");
    let mut cmd = Command::new(adb_path);
    cmd.args(["reverse", &spec, &spec]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let out = cmd.output()?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        anyhow::bail!("adb reverse failed: {}", stderr.trim());
    }
    Ok(())
}

/// Event-driven, non-blocking helper that locates `adb` and runs `adb reverse tcp:<port> tcp:<port>`.
/// Silently no-ops if `adb` is not installed or no phone is attached.
pub fn ensure_adb_reverse(port: u16) {
    let mut candidates: Vec<std::path::PathBuf> = Vec::new();
    if let Ok(home) = std::env::var("ANDROID_HOME") {
        #[cfg(windows)]
        candidates.push(std::path::PathBuf::from(home).join("platform-tools").join("adb.exe"));
        #[cfg(not(windows))]
        candidates.push(std::path::PathBuf::from(home).join("platform-tools").join("adb"));
    }
    #[cfg(windows)]
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        candidates.push(
            std::path::PathBuf::from(local)
                .join("Android")
                .join("Sdk")
                .join("platform-tools")
                .join("adb.exe"),
        );
    }
    #[cfg(target_os = "macos")]
    {
        candidates.push(std::path::PathBuf::from("/opt/homebrew/bin/adb"));
        if let Ok(home) = std::env::var("HOME") {
            candidates.push(
                std::path::PathBuf::from(home)
                    .join("Library/Android/sdk/platform-tools/adb"),
            );
        }
    }
    candidates.push(std::path::PathBuf::from("adb"));

    for path in candidates {
        if path.as_os_str() != "adb" && !path.exists() {
            continue;
        }
        if setup_adb_reverse(&path.to_string_lossy(), port).is_ok() {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_drop_stale_frame_queue_max_2() {
        let q = FrameDropQueue::new(2);
        assert!(!q.push(EncodedPacket {
            timestamp_us: 1,
            is_keyframe: true,
            annex_b_data: vec![1],
        }));
        assert!(!q.push(EncodedPacket {
            timestamp_us: 2,
            is_keyframe: false,
            annex_b_data: vec![2],
        }));
        // 3rd push drops oldest (1) and sets force_idr
        assert!(q.push(EncodedPacket {
            timestamp_us: 3,
            is_keyframe: false,
            annex_b_data: vec![3],
        }));
        assert!(q.take_force_idr());
        assert_eq!(q.pop_timeout(Duration::from_millis(10)).unwrap().timestamp_us, 2);
        assert_eq!(q.pop_timeout(Duration::from_millis(10)).unwrap().timestamp_us, 3);
    }

    #[test]
    fn test_adaptive_fps_throttling() {
        let mut ctrl = AdaptiveFpsController::with_grace(60, 80);
        // Active during grace window
        assert!(ctrl.is_active());
        assert!(ctrl.current_interval() <= Duration::from_millis(20));
        assert_eq!(ctrl.capture_timeout_ms(), 16);

        // Past grace window -> steps down to 15 FPS idle floor (~66.6ms), never 3 FPS
        std::thread::sleep(Duration::from_millis(95));
        assert!(!ctrl.is_active());
        let idle_iv = ctrl.current_interval();
        assert!(idle_iv >= Duration::from_millis(60) && idle_iv <= Duration::from_millis(75));
        assert_eq!(ctrl.capture_timeout_ms(), 33);

        // Activity signal wakes back to 60 FPS immediately
        let sig = ctrl.activity_signal();
        sig.mark();
        assert!(ctrl.is_active());
        assert!(ctrl.current_interval() <= Duration::from_millis(20));
        assert!(ctrl.should_emit(true));
    }

    #[test]
    fn test_clipboard_anti_echo_guard() {
        let guard = ClipboardAntiEcho::default();
        assert!(guard.should_send_local("hello"));
        guard.record_remote("from_android");
        assert!(!guard.should_send_local("from_android"));
        assert!(guard.should_send_local("new_pc_copy"));
        assert!(!guard.should_send_local(&"x".repeat(eman_proto::MAX_CLIPBOARD_LEN + 1)));
    }

    #[test]
    fn test_compute_mirror_window_size_portrait_and_landscape() {
        // 1366x768 work area -> 576x1280 portrait phone should fit within ~80% height
        let (pw, ph) = compute_mirror_window_size(576, 1280, 1366, 768, 36);
        assert!(ph <= (768.0 * 0.82) as u32);
        assert!(pw < ph);
        // 1280x576 landscape phone
        let (lw, lh) = compute_mirror_window_size(1280, 576, 1366, 768, 36);
        assert!(lw <= (1366.0 * 0.82) as u32);
        assert!(lw > lh);
    }
}
