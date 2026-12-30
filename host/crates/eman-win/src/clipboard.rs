use anyhow::{bail, Result};
use eman_core::ClipboardAntiEcho;
use std::ffi::c_void;
use std::sync::Arc;
use windows::Win32::Foundation::{HANDLE, HGLOBAL};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardSequenceNumber, OpenClipboard,
    SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};

const CF_UNICODETEXT_U32: u32 = 13;

pub struct WinClipboardSync {
    last_seq: u32,
    anti_echo: Arc<ClipboardAntiEcho>,
}

impl WinClipboardSync {
    pub fn new(anti_echo: Arc<ClipboardAntiEcho>) -> Self {
        let seq = unsafe { GetClipboardSequenceNumber() };
        Self {
            last_seq: seq,
            anti_echo,
        }
    }

    /// Polls `GetClipboardSequenceNumber()` and returns `Some(text)` if changed and passes anti-echo.
    pub fn poll_changed(&mut self) -> Option<String> {
        let seq = unsafe { GetClipboardSequenceNumber() };
        if seq == self.last_seq {
            return None;
        }
        self.last_seq = seq;
        if let Ok(Some(text)) = read_clipboard_unicode() {
            if self.anti_echo.should_send_local(&text) {
                return Some(text);
            }
        }
        None
    }

    pub fn write_remote_text(&mut self, text: &str) -> Result<()> {
        if text.len() > eman_proto::MAX_CLIPBOARD_LEN {
            bail!("ClipboardSync exceeds 64 KB cap");
        }
        self.anti_echo.record_remote(text);
        write_clipboard_unicode(text)?;
        self.last_seq = unsafe { GetClipboardSequenceNumber() };
        Ok(())
    }
}

fn open_clipboard_with_retry() -> Result<()> {
    unsafe {
        for _ in 0..8 {
            if OpenClipboard(None).is_ok() {
                return Ok(());
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        bail!("OpenClipboard failed after retries")
    }
}

pub fn read_clipboard_unicode() -> Result<Option<String>> {
    open_clipboard_with_retry()?;
    let res = unsafe {
        let handle = match GetClipboardData(CF_UNICODETEXT_U32) {
            Ok(h) => h,
            Err(_) => {
                let _ = CloseClipboard();
                return Ok(None);
            }
        };
        let hglobal = HGLOBAL(handle.0 as *mut c_void);
        let ptr = GlobalLock(hglobal) as *const u16;
        if ptr.is_null() {
            let _ = CloseClipboard();
            return Ok(None);
        }
        let mut len = 0usize;
        while *ptr.add(len) != 0 && len < eman_proto::MAX_CLIPBOARD_LEN {
            len += 1;
        }
        let slice = std::slice::from_raw_parts(ptr, len);
        let s = String::from_utf16_lossy(slice);
        let _ = GlobalUnlock(hglobal);
        let _ = CloseClipboard();
        Ok(Some(s))
    };
    res
}

fn write_clipboard_unicode(text: &str) -> Result<()> {
    let utf16: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    let byte_len = utf16.len() * 2;
    open_clipboard_with_retry()?;
    unsafe {
        if EmptyClipboard().is_err() {
            let _ = CloseClipboard();
            bail!("EmptyClipboard failed");
        }
        let hmem = match GlobalAlloc(GMEM_MOVEABLE, byte_len) {
            Ok(h) => h,
            Err(e) => {
                let _ = CloseClipboard();
                return Err(e.into());
            }
        };
        let ptr = GlobalLock(hmem) as *mut u16;
        if ptr.is_null() {
            let _ = CloseClipboard();
            bail!("GlobalLock failed");
        }
        std::ptr::copy_nonoverlapping(utf16.as_ptr(), ptr, utf16.len());
        let _ = GlobalUnlock(hmem);
        let handle = HANDLE(hmem.0 as *mut c_void);
        if SetClipboardData(CF_UNICODETEXT_U32, handle).is_err() {
            let _ = CloseClipboard();
            bail!("SetClipboardData failed");
        }
        let _ = CloseClipboard();
    }
    Ok(())
}
