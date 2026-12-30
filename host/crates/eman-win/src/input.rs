use anyhow::Result;
use eman_core::InputInjector;
use eman_proto::{KeyAction, KeyEventMsg, MouseAction, MouseButton, MouseEventMsg};
use std::collections::HashSet;
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_KEYUP,
    KEYEVENTF_UNICODE, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN,
    MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE,
    MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK, MOUSEEVENTF_WHEEL,
    MOUSEINPUT, VIRTUAL_KEY,
};

pub struct WinInputInjector {
    held_vks: HashSet<u16>,
}

impl WinInputInjector {
    pub fn new() -> Result<Self> {
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
        Ok(Self {
            held_vks: HashSet::new(),
        })
    }

    fn send_vk(&mut self, vk: u16, down: bool) {
        let flags = if down {
            Default::default()
        } else {
            KEYEVENTF_KEYUP
        };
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
            self.held_vks.insert(vk);
        } else {
            self.held_vks.remove(&vk);
        }
    }
}

impl Drop for WinInputInjector {
    fn drop(&mut self) {
        let _ = self.release_all_keys();
    }
}

impl InputInjector for WinInputInjector {
    fn handle_mouse(&mut self, event: MouseEventMsg) -> Result<()> {
        let mut flags = MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK;
        let dx = (event.x.clamp(0.0, 1.0) * 65535.0).round() as i32;
        let dy = (event.y.clamp(0.0, 1.0) * 65535.0).round() as i32;
        let mut mouse_data = 0u32;

        match event.action {
            MouseAction::MoveAbs => {
                flags |= MOUSEEVENTF_MOVE;
            }
            MouseAction::MoveRel => {
                flags = MOUSEEVENTF_MOVE;
            }
            MouseAction::Down => {
                flags |= MOUSEEVENTF_MOVE;
                flags |= match event.button {
                    MouseButton::Left => MOUSEEVENTF_LEFTDOWN,
                    MouseButton::Right => MOUSEEVENTF_RIGHTDOWN,
                    MouseButton::Middle => MOUSEEVENTF_MIDDLEDOWN,
                    MouseButton::None => Default::default(),
                };
            }
            MouseAction::Up => {
                flags |= MOUSEEVENTF_MOVE;
                flags |= match event.button {
                    MouseButton::Left => MOUSEEVENTF_LEFTUP,
                    MouseButton::Right => MOUSEEVENTF_RIGHTUP,
                    MouseButton::Middle => MOUSEEVENTF_MIDDLEUP,
                    MouseButton::None => Default::default(),
                };
            }
            MouseAction::Scroll => {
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
                    dx: if event.action == MouseAction::MoveRel {
                        event.x as i32
                    } else {
                        dx
                    },
                    dy: if event.action == MouseAction::MoveRel {
                        event.y as i32
                    } else {
                        dy
                    },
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
        if let Some(vk) = hid_to_vk(event.key_code) {
            self.send_vk(vk, event.action == KeyAction::Down);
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
        let keys: Vec<u16> = self.held_vks.drain().collect();
        for vk in keys {
            let input = INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VIRTUAL_KEY(vk),
                        wScan: 0,
                        dwFlags: KEYEVENTF_KEYUP,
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

fn hid_to_vk(hid: u16) -> Option<u16> {
    match hid {
        0x04..=0x1D => Some((hid - 0x04 + 0x41) as u16), // A-Z
        0x1E..=0x26 => Some((hid - 0x1E + 0x31) as u16), // 1-9
        0x27 => Some(0x30),                              // 0
        0x28 => Some(0x0D),                              // Enter
        0x29 => Some(0x1B),                              // Esc
        0x2A => Some(0x08),                              // Backspace
        0x2B => Some(0x09),                              // Tab
        0x2C => Some(0x20),                              // Space
        0x4F => Some(0x27),                              // Right
        0x50 => Some(0x25),                              // Left
        0x51 => Some(0x28),                              // Down
        0x52 => Some(0x26),                              // Up
        0xE0 => Some(0xA2),                              // LCtrl
        0xE1 => Some(0xA0),                              // LShift
        0xE2 => Some(0xA4),                              // LAlt
        0xE3 => Some(0x5B),                              // LWin
        _ => None,
    }
}
