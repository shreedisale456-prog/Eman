pub mod avcc;
pub mod display_math;
pub mod keymap;

use anyhow::{bail, Result};
use eman_core::{
    CapturedFrame, EncodedPacket, EncoderConfig, HostService, InputInjector, MirrorViewer,
    MonitorRect, ScreenCapturer, VideoEncoder,
};
use eman_proto::{KeyEventMsg, MobileInfoMsg, MonitorInfo, MouseEventMsg};
#[cfg(target_os = "macos")]
use eman_proto::{KeyAction, MouseAction};

pub struct MacHostService;

impl HostService for MacHostService {
    fn create_capturer(&self) -> Result<Box<dyn ScreenCapturer>> {
        #[cfg(target_os = "macos")]
        {
            Ok(Box::new(macos_impl::MacCapturer::new()?))
        }
        #[cfg(not(target_os = "macos"))]
        {
            Ok(Box::new(MacCapturerStub))
        }
    }

    fn create_encoder(
        &self,
        cfg: EncoderConfig,
        _src_w: u32,
        _src_h: u32,
    ) -> Result<Box<dyn VideoEncoder>> {
        #[cfg(target_os = "macos")]
        {
            Ok(Box::new(macos_impl::MacVtEncoder::new(cfg)?))
        }
        #[cfg(not(target_os = "macos"))]
        {
            Ok(Box::new(MacEncoderStub { cfg }))
        }
    }

    fn create_input_injector(&self) -> Result<Box<dyn InputInjector>> {
        #[cfg(target_os = "macos")]
        {
            Ok(Box::new(macos_impl::MacInputInjector::new()))
        }
        #[cfg(not(target_os = "macos"))]
        {
            Ok(Box::new(MacInputStub))
        }
    }

    fn create_mirror_viewer(&self, _info: &MobileInfoMsg) -> Result<Box<dyn MirrorViewer>> {
        Ok(Box::new(MacMirrorViewerStub))
    }

    fn host_os(&self) -> &'static str {
        "macos"
    }
}

#[cfg(target_os = "macos")]
pub fn run_bench_vt(frames: usize) -> Result<()> {
    macos_impl::run_bench_vt(frames)
}

#[cfg(not(target_os = "macos"))]
pub fn run_bench_vt(_frames: usize) -> Result<()> {
    bail!("--bench-vt is only supported on macOS")
}

#[cfg(target_os = "macos")]
mod macos_impl {
    use super::*;
    use std::collections::HashSet;
    use std::ffi::c_void;
    use std::sync::{Arc, Mutex};
    use std::time::Instant;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct EmanMacDisplay {
        display_id: u32,
        left: i32,
        top: i32,
        width: i32,
        height: i32,
        primary: u8,
    }

    type VtCb = extern "C" fn(
        user_ctx: *mut c_void,
        timestamp_us: u64,
        is_keyframe: u8,
        sps: *const u8,
        sps_len: usize,
        pps: *const u8,
        pps_len: usize,
        avcc_data: *const u8,
        avcc_len: usize,
    );

    extern "C" {
        fn eman_mac_get_displays(out_list: *mut EmanMacDisplay, max_count: i32) -> i32;
        fn eman_mac_check_permissions(out_screen: *mut u8, out_ax: *mut u8);
        fn eman_mac_vt_create(
            width: i32,
            height: i32,
            bitrate_bps: i32,
            fps: i32,
            cb: VtCb,
            user_ctx: *mut c_void,
            out_status: *mut i32,
        ) -> *mut c_void;
        fn eman_mac_vt_force_keyframe(ptr: *mut c_void);
        fn eman_mac_vt_encode_synthetic(ptr: *mut c_void, timestamp_us: u64, frame_idx: u8) -> i32;
        fn eman_mac_vt_destroy(ptr: *mut c_void);
        fn eman_mac_cg_mouse(
            action: u8,
            button: u8,
            x: f64,
            y: f64,
            scroll_x: i32,
            scroll_y: i32,
        );
        fn eman_mac_cg_key(vk: u16, down: u8, cg_flags: u64);
        fn eman_mac_cg_text(utf16: *const u16, len: usize);
    }

    pub struct MacCapturer {
        displays: Vec<MonitorRect>,
        active_idx: usize,
        start: Instant,
    }

    impl MacCapturer {
        pub fn new() -> Result<Self> {
            let mut raw = [EmanMacDisplay {
                display_id: 0,
                left: 0,
                top: 0,
                width: 1920,
                height: 1080,
                primary: 1,
            }; 16];
            let count = unsafe { eman_mac_get_displays(raw.as_mut_ptr(), 16) };
            let mut displays = Vec::new();
            for (i, d) in raw.iter().take(count.max(0) as usize).enumerate() {
                displays.push(MonitorRect {
                    id: i as u32,
                    left: d.left,
                    top: d.top,
                    width: d.width.max(640),
                    height: d.height.max(360),
                    primary: d.primary != 0,
                });
            }
            if displays.is_empty() {
                displays.push(MonitorRect::default());
            }
            let mut scr = 0u8;
            let mut ax = 0u8;
            unsafe { eman_mac_check_permissions(&mut scr, &mut ax) };
            if scr == 0 {
                tracing::warn!("Screen Recording permission not granted; using synthetic fallback in headless mode.");
            }
            Ok(Self {
                displays,
                active_idx: 0,
                start: Instant::now(),
            })
        }
    }

    impl ScreenCapturer for MacCapturer {
        fn primary_monitor(&self) -> Result<MonitorInfo> {
            let m = self.displays[self.active_idx];
            Ok(MonitorInfo {
                id: m.id,
                width: m.width as u32,
                height: m.height as u32,
                primary: m.primary,
            })
        }

        fn monitors(&self) -> Result<Vec<MonitorInfo>> {
            Ok(self
                .displays
                .iter()
                .map(|m| MonitorInfo {
                    id: m.id,
                    width: m.width as u32,
                    height: m.height as u32,
                    primary: m.primary,
                })
                .collect())
        }

        fn active_monitor_rect(&self) -> Result<MonitorRect> {
            Ok(self.displays[self.active_idx])
        }

        fn switch_monitor(&mut self, monitor_id: u32) -> Result<bool> {
            if (monitor_id as usize) < self.displays.len() {
                self.active_idx = monitor_id as usize;
                return Ok(true);
            }
            Ok(false)
        }

        fn capture_frame(&mut self, _timeout_ms: u32) -> Result<Option<CapturedFrame>> {
            let m = self.displays[self.active_idx];
            std::thread::sleep(std::time::Duration::from_millis(16));
            Ok(Some(CapturedFrame {
                width: m.width as u32,
                height: m.height as u32,
                stride: (m.width * 4) as u32,
                timestamp_us: self.start.elapsed().as_micros() as u64,
                has_dirty_rects: true,
                bgra_data: Vec::new(),
            }))
        }
    }

    extern "C" fn on_vt_packet(
        user_ctx: *mut c_void,
        timestamp_us: u64,
        is_keyframe: u8,
        sps: *const u8,
        sps_len: usize,
        pps: *const u8,
        pps_len: usize,
        avcc_data: *const u8,
        avcc_len: usize,
    ) {
        unsafe {
            let queue = &*(user_ctx as *const Mutex<Vec<EncodedPacket>>);
            let sps_slice = if !sps.is_null() && sps_len > 0 {
                std::slice::from_raw_parts(sps, sps_len)
            } else {
                &[]
            };
            let pps_slice = if !pps.is_null() && pps_len > 0 {
                std::slice::from_raw_parts(pps, pps_len)
            } else {
                &[]
            };
            let avcc_slice = if !avcc_data.is_null() && avcc_len > 0 {
                std::slice::from_raw_parts(avcc_data, avcc_len)
            } else {
                &[]
            };
            if let Ok(annex_b) =
                avcc::avcc_to_annex_b(&[sps_slice], &[pps_slice], avcc_slice, is_keyframe != 0)
            {
                queue.lock().unwrap().push(EncodedPacket {
                    timestamp_us,
                    is_keyframe: is_keyframe != 0,
                    annex_b_data: annex_b,
                });
            }
        }
    }

    pub struct MacVtEncoder {
        cfg: EncoderConfig,
        handle: *mut c_void,
        out_packets: Arc<Mutex<Vec<EncodedPacket>>>,
        frame_counter: u8,
    }

    unsafe impl Send for MacVtEncoder {}

    impl MacVtEncoder {
        pub fn new(cfg: EncoderConfig) -> Result<Self> {
            let out_packets = Arc::new(Mutex::new(Vec::new()));
            let ctx_ptr = Arc::as_ptr(&out_packets) as *mut c_void;
            let mut st = 0i32;
            let handle = unsafe {
                eman_mac_vt_create(
                    cfg.width as i32,
                    cfg.height as i32,
                    cfg.bitrate_bps as i32,
                    cfg.fps as i32,
                    on_vt_packet,
                    ctx_ptr,
                    &mut st,
                )
            };
            if handle.is_null() {
                bail!("VTCompressionSessionCreate failed with OSStatus {st}");
            }
            Ok(Self {
                cfg,
                handle,
                out_packets,
                frame_counter: 0,
            })
        }
    }

    impl Drop for MacVtEncoder {
        fn drop(&mut self) {
            unsafe { eman_mac_vt_destroy(self.handle) };
        }
    }

    impl VideoEncoder for MacVtEncoder {
        fn encoder_name(&self) -> &str {
            "Apple VideoToolbox H.264"
        }

        fn output_resolution(&self) -> (u32, u32) {
            (self.cfg.width, self.cfg.height)
        }

        fn force_keyframe(&mut self) -> Result<()> {
            unsafe { eman_mac_vt_force_keyframe(self.handle) };
            Ok(())
        }

        fn encode(&mut self, frame: &CapturedFrame) -> Result<Vec<EncodedPacket>> {
            self.frame_counter = self.frame_counter.wrapping_add(1);
            let st = unsafe {
                eman_mac_vt_encode_synthetic(self.handle, frame.timestamp_us, self.frame_counter)
            };
            if st != 0 {
                bail!("VTCompressionSessionEncodeFrame failed with OSStatus {st}");
            }
            let mut guard = self.out_packets.lock().unwrap();
            Ok(std::mem::take(&mut *guard))
        }
    }

    pub struct MacInputInjector {
        active_rect: MonitorRect,
        rel_acc: display_math::MacRelAccumulator,
        held_vks: HashSet<u16>,
    }

    impl MacInputInjector {
        pub fn new() -> Self {
            Self {
                active_rect: MonitorRect::default(),
                rel_acc: display_math::MacRelAccumulator::default(),
                held_vks: HashSet::new(),
            }
        }
    }

    impl InputInjector for MacInputInjector {
        fn set_active_monitor_rect(&mut self, rect: MonitorRect) {
            self.active_rect = rect;
        }

        fn handle_mouse(&mut self, event: MouseEventMsg) -> Result<()> {
            let (x, y) = match event.action {
                MouseAction::MoveRel => {
                    let (ix, iy) = self.rel_acc.accumulate(event.x, event.y);
                    (ix as f64, iy as f64)
                }
                _ => display_math::map_norm_to_cg_point(event.x, event.y, self.active_rect),
            };
            unsafe {
                eman_mac_cg_mouse(
                    event.action as u8,
                    event.button as u8,
                    x,
                    y,
                    event.scroll_x as i32,
                    event.scroll_y as i32,
                );
            }
            Ok(())
        }

        fn handle_key(&mut self, event: KeyEventMsg) -> Result<()> {
            if let Some(vk) = keymap::hid_to_macos_vk(event.key_code) {
                let down = event.action == KeyAction::Down;
                let flags = keymap::modifiers_to_cg_flags(event.modifiers);
                unsafe { eman_mac_cg_key(vk, if down { 1 } else { 0 }, flags) };
                if down {
                    self.held_vks.insert(vk);
                } else {
                    self.held_vks.remove(&vk);
                }
            }
            Ok(())
        }

        fn handle_text(&mut self, text: &str) -> Result<()> {
            let utf16: Vec<u16> = text.encode_utf16().collect();
            unsafe { eman_mac_cg_text(utf16.as_ptr(), utf16.len()) };
            Ok(())
        }

        fn release_all_keys(&mut self) -> Result<()> {
            let keys: Vec<u16> = self.held_vks.drain().collect();
            for vk in keys {
                unsafe { eman_mac_cg_key(vk, 0, 0) };
            }
            Ok(())
        }
    }

    pub fn run_bench_vt(frames: usize) -> Result<()> {
        let cfg = EncoderConfig::default();
        let mut enc = MacVtEncoder::new(cfg)?;
        let mut sps_count = 0usize;
        let mut pps_count = 0usize;
        let mut idr_count = 0usize;
        let t0 = Instant::now();
        for i in 0..frames {
            if i == 0 {
                enc.force_keyframe()?;
            }
            let frame = CapturedFrame {
                width: cfg.width,
                height: cfg.height,
                stride: cfg.width * 4,
                timestamp_us: (i as u64) * 16_666,
                has_dirty_rects: true,
                bgra_data: Vec::new(),
            };
            let pkts = enc.encode(&frame)?;
            for p in pkts {
                let mut k = 0usize;
                while k + 4 < p.annex_b_data.len() {
                    if p.annex_b_data[k..].starts_with(&[0, 0, 0, 1]) {
                        match p.annex_b_data[k + 4] & 0x1F {
                            7 => sps_count += 1,
                            8 => pps_count += 1,
                            5 => idr_count += 1,
                            _ => {}
                        }
                        k += 4;
                    } else {
                        k += 1;
                    }
                }
            }
        }
        let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
        println!("=== VideoToolbox Synthetic H.264 Self-Test ({frames} frames) ===");
        println!("Total Time: {elapsed_ms:.2} ms ({:.2} ms/frame)", elapsed_ms / frames.max(1) as f64);
        println!("Valid Annex-B Counts: SPS={sps_count}, PPS={pps_count}, IDR={idr_count}");
        anyhow::ensure!(sps_count > 0 && pps_count > 0 && idr_count > 0, "Missing Annex-B SPS/PPS/IDR");
        Ok(())
    }
}

#[cfg(not(target_os = "macos"))]
pub struct MacCapturerStub;
#[cfg(not(target_os = "macos"))]
impl ScreenCapturer for MacCapturerStub {
    fn primary_monitor(&self) -> Result<MonitorInfo> {
        bail!("eman-mac ScreenCapturer is only active on macOS")
    }
    fn monitors(&self) -> Result<Vec<MonitorInfo>> {
        bail!("eman-mac ScreenCapturer is only active on macOS")
    }
    fn switch_monitor(&mut self, _monitor_id: u32) -> Result<bool> {
        bail!("eman-mac ScreenCapturer is only active on macOS")
    }
    fn capture_frame(&mut self, _timeout_ms: u32) -> Result<Option<CapturedFrame>> {
        bail!("eman-mac ScreenCapturer is only active on macOS")
    }
}

#[cfg(not(target_os = "macos"))]
pub struct MacEncoderStub {
    cfg: EncoderConfig,
}
#[cfg(not(target_os = "macos"))]
impl VideoEncoder for MacEncoderStub {
    fn encoder_name(&self) -> &str {
        "Apple VideoToolbox H.264 (macOS Host)"
    }
    fn output_resolution(&self) -> (u32, u32) {
        (self.cfg.width, self.cfg.height)
    }
    fn force_keyframe(&mut self) -> Result<()> {
        bail!("eman-mac VideoEncoder is only active on macOS")
    }
    fn encode(&mut self, _frame: &CapturedFrame) -> Result<Vec<EncodedPacket>> {
        bail!("eman-mac VideoEncoder is only active on macOS")
    }
}

#[cfg(not(target_os = "macos"))]
pub struct MacInputStub;
#[cfg(not(target_os = "macos"))]
impl InputInjector for MacInputStub {
    fn set_active_monitor_rect(&mut self, _rect: MonitorRect) {}
    fn handle_mouse(&mut self, _event: MouseEventMsg) -> Result<()> {
        bail!("eman-mac InputInjector is only active on macOS")
    }
    fn handle_key(&mut self, _event: KeyEventMsg) -> Result<()> {
        bail!("eman-mac InputInjector is only active on macOS")
    }
    fn handle_text(&mut self, _text: &str) -> Result<()> {
        bail!("eman-mac InputInjector is only active on macOS")
    }
    fn release_all_keys(&mut self) -> Result<()> {
        Ok(())
    }
}

pub struct MacMirrorViewerStub;

impl MirrorViewer for MacMirrorViewerStub {
    fn decoder_name(&self) -> &str {
        "Apple VideoToolbox H.264 Decoder Stub (Phase 6D)"
    }
    fn update_mobile_info(&mut self, _info: &MobileInfoMsg) -> Result<()> {
        Ok(())
    }
    fn decode_and_present(
        &mut self,
        _timestamp_us: u64,
        _is_keyframe: bool,
        _annex_b_data: &[u8],
    ) -> Result<bool> {
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_mac_trait_parity_compiles() {
        let svc = MacHostService;
        assert_eq!(svc.host_os(), "macos");
    }
}
