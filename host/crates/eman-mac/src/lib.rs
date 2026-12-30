use anyhow::{bail, Result};
use eman_core::{
    CapturedFrame, EncodedPacket, EncoderConfig, HostService, InputInjector, MonitorRect,
    ScreenCapturer, VideoEncoder,
};
use eman_proto::{KeyEventMsg, MonitorInfo, MouseEventMsg};

/// macOS HostService stub (Phase 4: ScreenCaptureKit + VideoToolbox + CGEvent).
/// Kept compile-ready on all platforms to lock trait parity from Day 1.
pub struct MacHostService;

impl HostService for MacHostService {
    fn create_capturer(&self) -> Result<Box<dyn ScreenCapturer>> {
        Ok(Box::new(MacCapturerStub))
    }

    fn create_encoder(
        &self,
        cfg: EncoderConfig,
        _src_w: u32,
        _src_h: u32,
    ) -> Result<Box<dyn VideoEncoder>> {
        Ok(Box::new(MacEncoderStub { cfg }))
    }

    fn create_input_injector(&self) -> Result<Box<dyn InputInjector>> {
        Ok(Box::new(MacInputStub))
    }

    fn host_os(&self) -> &'static str {
        "macos"
    }
}

pub struct MacCapturerStub;

impl ScreenCapturer for MacCapturerStub {
    fn primary_monitor(&self) -> Result<MonitorInfo> {
        bail!("eman-mac ScreenCapturer is a Phase 4 stub (ScreenCaptureKit)")
    }

    fn monitors(&self) -> Result<Vec<MonitorInfo>> {
        bail!("eman-mac ScreenCapturer is a Phase 4 stub (ScreenCaptureKit)")
    }

    fn switch_monitor(&mut self, _monitor_id: u32) -> Result<bool> {
        bail!("eman-mac ScreenCapturer is a Phase 4 stub (ScreenCaptureKit)")
    }

    fn capture_frame(&mut self, _timeout_ms: u32) -> Result<Option<CapturedFrame>> {
        bail!("eman-mac ScreenCapturer is a Phase 4 stub (ScreenCaptureKit)")
    }
}

pub struct MacEncoderStub {
    cfg: EncoderConfig,
}

impl VideoEncoder for MacEncoderStub {
    fn encoder_name(&self) -> &str {
        "Apple VideoToolbox H.264 (Phase 4 Stub)"
    }

    fn output_resolution(&self) -> (u32, u32) {
        (self.cfg.width, self.cfg.height)
    }

    fn force_keyframe(&mut self) -> Result<()> {
        bail!("eman-mac VideoEncoder is a Phase 4 stub (VideoToolbox)")
    }

    fn encode(&mut self, _frame: &CapturedFrame) -> Result<Vec<EncodedPacket>> {
        bail!("eman-mac VideoEncoder is a Phase 4 stub (VideoToolbox)")
    }
}

pub struct MacInputStub;

impl InputInjector for MacInputStub {
    fn set_active_monitor_rect(&mut self, _rect: MonitorRect) {}

    fn handle_mouse(&mut self, _event: MouseEventMsg) -> Result<()> {
        bail!("eman-mac InputInjector is a Phase 4 stub (CGEvent)")
    }

    fn handle_key(&mut self, _event: KeyEventMsg) -> Result<()> {
        bail!("eman-mac InputInjector is a Phase 4 stub (CGEvent)")
    }

    fn handle_text(&mut self, _text: &str) -> Result<()> {
        bail!("eman-mac InputInjector is a Phase 4 stub (CGEvent)")
    }

    fn release_all_keys(&mut self) -> Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_mac_trait_parity_compiles() {
        let svc = MacHostService;
        assert_eq!(svc.host_os(), "macos");
        let enc = svc
            .create_encoder(EncoderConfig::default(), 1920, 1080)
            .unwrap();
        assert_eq!(enc.output_resolution(), (1280, 720));
    }
}
