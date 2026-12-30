use anyhow::Result;
use eman_core::{InputInjector, MonitorRect};
use eman_proto::{KeyAction, KeyEventMsg, MouseAction, MouseButton, MouseEventMsg};
use std::collections::HashSet;
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
    KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_HWHEEL,
    MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP,
    MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK,
    MOUSEEVENTF_WHEEL, MOUSEINPUT, VIRTUAL_KEY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VirtualDesktopBounds {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
}

/// Maps normalized `0.0..=1.0` coordinates inside `mon` to Windows `0..=65535` virtual desktop space.
pub fn map_norm_to_virtual_desktop(
    norm_x: f32,
    norm_y: f32,
    mon: MonitorRect,
    vdesk: VirtualDesktopBounds,
) -> (i32, i32) {
    let px = mon.left as f32 + norm_x.clamp(0.0, 1.0) * (mon.width.max(1) as f32);
    let py = mon.top as f32 + norm_y.clamp(0.0, 1.0) * (mon.height.max(1) as f32);
    let vx = ((px - vdesk.left as f32) / (vdesk.width.max(1) as f32) * 65535.0)
        .round()
        .clamp(0.0, 65535.0) as i32;
    let vy = ((py - vdesk.top as f32) / (vdesk.height.max(1) as f32) * 65535.0)
        .round()
        .clamp(0.0, 65535.0) as i32;
    (vx, vy)
}

/// Sub-pixel fractional accumulator for `MoveRel` so slow drags (<1px/event) accumulate cleanly.
#[derive(Default)]
pub struct RelAccumulator {
    pub rem_x: f32,
    pub rem_y: f32,
}

impl RelAccumulator {
    pub fn accumulate(&mut self, dx: f32, dy: f32) -> (i32, i32) {
        self.rem_x += dx;
        self.rem_y += dy;
        let ix = self.rem_x.trunc() as i32;
        let iy = self.rem_y.trunc() as i32;
        self.rem_x -= ix as f32;
        self.rem_y -= iy as f32;
        (ix, iy)
    }
}

pub struct WinInputInjector {
    held_keys: HashSet<(u16, bool)>,
    active_mon: MonitorRect,
    rel_acc: RelAccumulator,
}

impl WinInputInjector {
    pub fn new() -> Result<Self> {
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
        Ok(Self {
            held_keys: HashSet::new(),
            active_mon: MonitorRect::default(),
            rel_acc: RelAccumulator::default(),
        })
    }

    fn virtual_desktop_bounds(&self) -> VirtualDesktopBounds {
        unsafe {
            let left = GetSystemMetrics(SM_XVIRTUALSCREEN);
            let top = GetSystemMetrics(SM_YVIRTUALSCREEN);
            let width = GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1);
            let height = GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1);
            VirtualDesktopBounds {
                left,
                top,
                width,
                height,
            }
        }
    }

    fn send_vk(&mut self, vk: u16, extended: bool, down: bool) {
        let mut flags = if down {
            Default::default()
        } else {
            KEYEVENTF_KEYUP
        };
        if extended {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        let input = INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(vk),
                    wScan: 0,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        unsafe {
            SendInput(&[input], std::mem::size_of::<INPUT>() as i32);
        }
        if down {
            self.held_keys.insert((vk, extended));
        } else {
            self.held_keys.remove(&(vk, extended));
        }
    }
}

impl Drop for WinInputInjector {
    fn drop(&mut self) {
        let _ = self.release_all_keys();
    }
}

impl InputInjector for WinInputInjector {
    fn set_active_monitor_rect(&mut self, rect: MonitorRect) {
        self.active_mon = rect;
    }

    fn handle_mouse(&mut self, event: MouseEventMsg) -> Result<()> {
        let mut flags = MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK;
        let vdesk = self.virtual_desktop_bounds();
        let (mut dx, mut dy) =
            map_norm_to_virtual_desktop(event.x, event.y, self.active_mon, vdesk);
        let mut mouse_data = 0u32;

        match event.action {
            MouseAction::MoveAbs => {
                flags |= MOUSEEVENTF_MOVE;
            }
            MouseAction::MoveRel => {
                let (ix, iy) = self.rel_acc.accumulate(event.x, event.y);
                if ix == 0 && iy == 0 {
                    return Ok(());
                }
                flags = MOUSEEVENTF_MOVE;
                dx = ix;
                dy = iy;
            }
            MouseAction::Down => {
                flags |= match event.button {
                    MouseButton::Left => MOUSEEVENTF_LEFTDOWN,
                    MouseButton::Right => MOUSEEVENTF_RIGHTDOWN,
                    MouseButton::Middle => MOUSEEVENTF_MIDDLEDOWN,
                    MouseButton::None => Default::default(),
                };
                if event.x != 0.0 || event.y != 0.0 {
                    flags |= MOUSEEVENTF_MOVE;
                } else {
                    flags &= !(MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK);
                    dx = 0;
                    dy = 0;
                }
            }
            MouseAction::Up => {
                flags |= match event.button {
                    MouseButton::Left => MOUSEEVENTF_LEFTUP,
                    MouseButton::Right => MOUSEEVENTF_RIGHTUP,
                    MouseButton::Middle => MOUSEEVENTF_MIDDLEUP,
                    MouseButton::None => Default::default(),
                };
                if event.x != 0.0 || event.y != 0.0 {
                    flags |= MOUSEEVENTF_MOVE;
                } else {
                    flags &= !(MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK);
                    dx = 0;
                    dy = 0;
                }
            }
            MouseAction::Scroll => {
                flags = Default::default();
                dx = 0;
                dy = 0;
                if event.scroll_y != 0 {
                    flags |= MOUSEEVENTF_WHEEL;
                    mouse_data = (event.scroll_y as i32) as u32;
                } else if event.scroll_x != 0 {
                    flags |= MOUSEEVENTF_HWHEEL;
                    mouse_data = (event.scroll_x as i32) as u32;
                }
            }
        }

        let input = INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx,
                    dy,
                    mouseData: mouse_data,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        unsafe {
            SendInput(&[input], std::mem::size_of::<INPUT>() as i32);
        }
        Ok(())
    }

    fn handle_key(&mut self, event: KeyEventMsg) -> Result<()> {
        if let Some((vk, ext)) = hid_to_vk(event.key_code) {
            self.send_vk(vk, ext, event.action == KeyAction::Down);
        }
        Ok(())
    }

    fn handle_text(&mut self, text: &str) -> Result<()> {
        let mut inputs = Vec::with_capacity(text.len() * 2);
        for u in text.encode_utf16() {
            inputs.push(INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VIRTUAL_KEY(0),
                        wScan: u,
                        dwFlags: KEYEVENTF_UNICODE,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            });
            inputs.push(INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VIRTUAL_KEY(0),
                        wScan: u,
                        dwFlags: KEYEVENTF_UNICODE | KEYEVENTF_KEYUP,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            });
        }
        if !inputs.is_empty() {
            unsafe {
                SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
            }
        }
        Ok(())
    }

    fn release_all_keys(&mut self) -> Result<()> {
        let keys: Vec<(u16, bool)> = self.held_keys.drain().collect();
        for (vk, ext) in keys {
            let mut flags = KEYEVENTF_KEYUP;
            if ext {
                flags |= KEYEVENTF_EXTENDEDKEY;
            }
            let input = INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VIRTUAL_KEY(vk),
                        wScan: 0,
                        dwFlags: flags,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            };
            unsafe {
                SendInput(&[input], std::mem::size_of::<INPUT>() as i32);
            }
        }
        Ok(())
    }
}

/// Complete USB HID Usage ID -> (Win32 VK, is_extended) table.
pub fn hid_to_vk(hid: u16) -> Option<(u16, bool)> {
    match hid {
        0x04..=0x1D => Some(((hid - 0x04 + 0x41) as u16, false)), // A-Z
        0x1E..=0x26 => Some(((hid - 0x1E + 0x31) as u16, false)), // 1-9
        0x27 => Some((0x30, false)),                              // 0
        0x28 => Some((0x0D, false)),                              // Enter
        0x29 => Some((0x1B, false)),                              // Esc
        0x2A => Some((0x08, false)),                              // Backspace
        0x2B => Some((0x09, false)),                              // Tab
        0x2C => Some((0x20, false)),                              // Space
        0x3A..=0x45 => Some(((hid - 0x3A + 0x70) as u16, false)), // F1-F12
        0x49 => Some((0x2D, true)),                               // Insert
        0x4A => Some((0x24, true)),                               // Home
        0x4B => Some((0x21, true)),                               // PageUp
        0x4C => Some((0x2E, true)),                               // Delete
        0x4D => Some((0x23, true)),                               // End
        0x4E => Some((0x22, true)),                               // PageDown
        0x4F => Some((0x27, true)),                               // Right Arrow
        0x50 => Some((0x25, true)),                               // Left Arrow
        0x51 => Some((0x28, true)),                               // Down Arrow
        0x52 => Some((0x26, true)),                               // Up Arrow
        0xE0 => Some((0xA2, false)),                              // LCtrl
        0xE1 => Some((0xA0, false)),                              // LShift
        0xE2 => Some((0xA4, false)),                              // LAlt
        0xE3 => Some((0x5B, true)),                               // LWin
        0xE4 => Some((0xA3, true)),                               // RCtrl
        0xE5 => Some((0xA1, false)),                              // RShift
        0xE6 => Some((0xA5, true)),                               // RAlt
        0xE7 => Some((0x5C, true)),                               // RWin
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_negative_x_multi_monitor_mapping() {
        // Mocked 2-monitor layout: secondary at [-1920, 0, 0, 1080], primary at [0, 0, 1920, 1080]
        let vdesk = VirtualDesktopBounds {
            left: -1920,
            top: 0,
            width: 3840,
            height: 1080,
        };
        let sec = MonitorRect {
            id: 1,
            left: -1920,
            top: 0,
            width: 1920,
            height: 1080,
            primary: false,
        };
        let (x0, y0) = map_norm_to_virtual_desktop(0.0, 0.5, sec, vdesk);
        assert_eq!(x0, 0);
        assert!((y0 - 32768).abs() <= 1);

        let (x_mid, _) = map_norm_to_virtual_desktop(0.5, 0.5, sec, vdesk);
        assert!((x_mid - 16384).abs() <= 1);
    }

    #[test]
    fn test_moverel_subpixel_fractional_accumulator() {
        let mut acc = RelAccumulator::default();
        assert_eq!(acc.accumulate(0.4, 0.4), (0, 0));
        assert_eq!(acc.accumulate(0.4, 0.4), (0, 0));
        // 0.4 + 0.4 + 0.4 = 1.2 -> emits (1, 1), leaves 0.2 remainder
        assert_eq!(acc.accumulate(0.4, 0.4), (1, 1));
        assert!((acc.rem_x - 0.2).abs() < 1e-5);
    }
}
