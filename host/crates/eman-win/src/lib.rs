#[cfg(windows)]
mod capture;
#[cfg(windows)]
pub mod clipboard;
#[cfg(windows)]
mod encoder;
#[cfg(windows)]
mod input;
#[cfg(windows)]
pub mod mirror;
#[cfg(windows)]
pub mod tray;

use anyhow::Result;
use eman_core::{
    EncoderConfig, HostService, InputInjector, MirrorViewer, ScreenCapturer, VideoEncoder,
};
use eman_proto::MobileInfoMsg;

pub struct WinHostService;

#[cfg(windows)]
impl HostService for WinHostService {
    fn create_capturer(&self) -> Result<Box<dyn ScreenCapturer>> {
        Ok(Box::new(capture::DxgiCapturer::new()?))
    }

    fn create_encoder(
        &self,
        cfg: EncoderConfig,
        src_w: u32,
        src_h: u32,
    ) -> Result<Box<dyn VideoEncoder>> {
        Ok(Box::new(encoder::MfH264Encoder::new(cfg, src_w, src_h)?))
    }

    fn create_input_injector(&self) -> Result<Box<dyn InputInjector>> {
        Ok(Box::new(input::WinInputInjector::new()?))
    }

    fn create_mirror_viewer(&self, info: &MobileInfoMsg) -> Result<Box<dyn MirrorViewer>> {
        Ok(Box::new(mirror::WinMirrorViewer::new(info)?))
    }

    fn host_os(&self) -> &'static str {
        "windows"
    }
}

#[cfg(windows)]
pub fn current_process_stats() -> (f64, u64) {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
    };
    use windows::Win32::System::Threading::{
        GetCurrentProcess, GetProcessTimes,
    };

    unsafe {
        let proc = GetCurrentProcess();
        let mut mem = PROCESS_MEMORY_COUNTERS::default();
        mem.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        let _ = GetProcessMemoryInfo(proc, &mut mem, mem.cb);
        let peak_mb = mem.PeakWorkingSetSize as u64 / (1024 * 1024);

        let mut creation = FILETIME::default();
        let mut exit = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        let _ = GetProcessTimes(proc, &mut creation, &mut exit, &mut kernel, &mut user);
        let ft_to_sec = |ft: FILETIME| -> f64 {
            let v = ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64);
            v as f64 * 1e-7
        };
        let cpu_sec = ft_to_sec(kernel) + ft_to_sec(user);
        (cpu_sec, peak_mb)
    }
}

#[cfg(windows)]
pub fn current_working_set_mb() -> f64 {
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows::Win32::System::Threading::GetCurrentProcess;

    unsafe {
        let proc = GetCurrentProcess();
        let mut mem = PROCESS_MEMORY_COUNTERS::default();
        mem.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        if GetProcessMemoryInfo(proc, &mut mem, mem.cb).is_ok() {
            mem.WorkingSetSize as f64 / (1024.0 * 1024.0)
        } else {
            0.0
        }
    }
}

#[cfg(windows)]
pub fn trim_working_set() {
    use windows::Win32::System::ProcessStatus::EmptyWorkingSet;
    use windows::Win32::System::Threading::GetCurrentProcess;

    unsafe {
        let _ = EmptyWorkingSet(GetCurrentProcess());
    }
}

#[cfg(not(windows))]
impl HostService for WinHostService {
    fn create_capturer(&self) -> Result<Box<dyn ScreenCapturer>> {
        anyhow::bail!("WinHostService is only supported on Windows")
    }
    fn create_encoder(
        &self,
        _cfg: EncoderConfig,
        _src_w: u32,
        _src_h: u32,
    ) -> Result<Box<dyn VideoEncoder>> {
        anyhow::bail!("WinHostService is only supported on Windows")
    }
    fn create_input_injector(&self) -> Result<Box<dyn InputInjector>> {
        anyhow::bail!("WinHostService is only supported on Windows")
    }
    fn create_mirror_viewer(&self, _info: &MobileInfoMsg) -> Result<Box<dyn MirrorViewer>> {
        anyhow::bail!("WinHostService is only supported on Windows")
    }
    fn host_os(&self) -> &'static str {
        "windows"
    }
}
