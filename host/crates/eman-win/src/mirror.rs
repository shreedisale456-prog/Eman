use anyhow::{bail, Context, Result};
use eman_core::mirror_input::{
    map_client_point_to_phone, normalize_wheel_delta, win32_vk_to_hid, TouchMoveThrottler,
};
use eman_core::{compute_mirror_window_size, MirrorViewer};
use eman_proto::{
    KeyAction, KeyEventMsg, MobileInfoMsg, MobileNavActionType, MobileTouchAction,
    MobileTouchEventMsg, Packet,
};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Instant;
use windows::core::{Interface, PCWSTR, PWSTR, VARIANT};
use windows::Win32::Foundation::{
    COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL_11_0};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
    ID3D11VideoContext, ID3D11VideoDevice, ID3D11VideoProcessor, ID3D11VideoProcessorEnumerator,
    ID3D11VideoProcessorInputView, ID3D11VideoProcessorOutputView, D3D11_BIND_RENDER_TARGET,
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_SDK_VERSION,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
    D3D11_VIDEO_PROCESSOR_CONTENT_DESC, D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC,
    D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC, D3D11_VIDEO_PROCESSOR_STREAM,
    D3D11_VIDEO_USAGE_PLAYBACK_NORMAL, D3D11_VPIV_DIMENSION_TEXTURE2D,
    D3D11_VPOV_DIMENSION_TEXTURE2D,
};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_ROUND,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_IGNORE, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_NV12, DXGI_RATIONAL,
    DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    IDXGIAdapter, IDXGIDevice, IDXGIFactory2, IDXGISwapChain1, DXGI_PRESENT, DXGI_SCALING_STRETCH,
    DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG, DXGI_SWAP_EFFECT_FLIP_DISCARD,
    DXGI_USAGE_RENDER_TARGET_OUTPUT,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreatePen, CreateSolidBrush, DeleteObject, DrawTextW, Ellipse,
    EndPaint, FillRect, InvalidateRect, LineTo, MoveToEx, RoundRect, ScreenToClient, SelectObject,
    SetBkMode, SetTextColor, DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_SINGLELINE, DT_VCENTER,
    HBRUSH, PAINTSTRUCT, PS_SOLID, TRANSPARENT,
};
use windows::Win32::Media::MediaFoundation::{
    ICodecAPI, IMFActivate, IMFMediaBuffer, IMFMediaEventGenerator, IMFSample, IMFTransform,
    MFCreateMediaType, MFCreateMemoryBuffer, MFCreateSample, MFStartup, MFTEnumEx,
    MFVideoFormat_H264, MFVideoFormat_NV12, MFVideoInterlace_Progressive,
    CODECAPI_AVLowLatencyMode, METransformHaveOutput, METransformNeedInput,
    MFT_CATEGORY_VIDEO_DECODER, MFT_ENUM_FLAG_ASYNCMFT, MFT_ENUM_FLAG_HARDWARE,
    MFT_ENUM_FLAG_SORTANDFILTER, MFT_ENUM_FLAG_SYNCMFT, MFT_FRIENDLY_NAME_Attribute,
    MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, MFT_MESSAGE_NOTIFY_START_OF_STREAM, MFT_OUTPUT_DATA_BUFFER,
    MFT_OUTPUT_STREAM_INFO, MFT_OUTPUT_STREAM_PROVIDES_SAMPLES, MFT_REGISTER_TYPE_INFO,
    MF_EVENT_FLAG_NO_WAIT, MF_E_TRANSFORM_NEED_MORE_INPUT, MF_E_TRANSFORM_STREAM_CHANGE,
    MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE,
    MF_TRANSFORM_ASYNC, MF_TRANSFORM_ASYNC_UNLOCK, MF_VERSION, MFMediaType_Video, MFSTARTUP_FULL,
};
use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, COINIT_MULTITHREADED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, SetFocus, VK_CONTROL, VK_MENU, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AdjustWindowRectEx, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    GetClientRect, GetMessageW, PostMessageW, PostQuitMessage, RegisterClassW, SetWindowPos,
    SetWindowTextW, ShowWindow, SystemParametersInfoW, TranslateMessage, CW_USEDEFAULT, HMENU,
    MSG, SPI_GETWORKAREA, SWP_NOMOVE, SWP_NOZORDER, SW_SHOW, WM_APP, WM_CANCELMODE,
    WM_CAPTURECHANGED, WM_CHAR, WM_CLOSE, WM_DESTROY, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PAINT, WM_RBUTTONUP, WM_SIZE, WNDCLASSW, WS_CHILD,
    WS_CLIPCHILDREN, WS_DISABLED, WS_EX_TOPMOST, WS_OVERLAPPED, WS_CAPTION, WS_SYSMENU,
    WS_MINIMIZEBOX, WS_VISIBLE,
};

const BAR_HEIGHT: i32 = 36;
const WM_EMAN_RESIZE: u32 = WM_APP + 1;
const WM_EMAN_TELEMETRY: u32 = WM_APP + 2;
const WM_EMAN_CLOSE: u32 = WM_APP + 3;

struct MirrorUiState {
    device_name: Mutex<String>,
    control_badge: Mutex<String>,
    fps: AtomicU32,
    rtt_ms: AtomicU64,
    should_close: AtomicBool,
    client_w: AtomicU32,
    client_h: AtomicU32,
    video_w: AtomicU32,
    video_h: AtomicU32,
    video_hwnd: Mutex<Option<usize>>,
    disconnect_rect: Mutex<RECT>,
    nav_rects: Mutex<[RECT; 3]>,
    events_tx: mpsc::Sender<Packet>,
    pressed: AtomicBool,
    last_norm_xy: Mutex<(f32, f32)>,
    throttler: Mutex<TouchMoveThrottler>,
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn get_work_area() -> (u32, u32) {
    unsafe {
        let mut rc = RECT::default();
        if SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut rc as *mut _ as *mut c_void), Default::default()).is_ok() {
            let w = (rc.right - rc.left).max(640) as u32;
            let h = (rc.bottom - rc.top).max(480) as u32;
            return (w, h);
        }
        (1366, 768)
    }
}

unsafe extern "system" fn mirror_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    use windows::Win32::UI::WindowsAndMessaging::{GetWindowLongPtrW, SetWindowLongPtrW, GWLP_USERDATA};

    if msg == windows::Win32::UI::WindowsAndMessaging::WM_NCCREATE {
        let cs = &*(lparam.0 as *const windows::Win32::UI::WindowsAndMessaging::CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }

    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const MirrorUiState;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let state = &*ptr;

    match msg {
        WM_SIZE => {
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            let cw = (rc.right - rc.left).max(1);
            let ch = (rc.bottom - rc.top).max(BAR_HEIGHT + 1);
            state.client_w.store(cw as u32, Ordering::Relaxed);
            state.client_h.store(ch as u32, Ordering::Relaxed);
            if let Some(vh) = *state.video_hwnd.lock().unwrap() {
                let _ = SetWindowPos(
                    HWND(vh as *mut c_void),
                    None,
                    0,
                    0,
                    cw,
                    ch - BAR_HEIGHT,
                    SWP_NOZORDER,
                );
            }
            let _ = InvalidateRect(hwnd, None, false);
            LRESULT(0)
        }
        WM_EMAN_RESIZE => {
            let vid_w = wparam.0 as i32;
            let vid_h = lparam.0 as i32;
            let mut wr = RECT {
                left: 0,
                top: 0,
                right: vid_w,
                bottom: vid_h + BAR_HEIGHT,
            };
            let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
            let _ = AdjustWindowRectEx(&mut wr, style, false, Default::default());
            let _ = SetWindowPos(
                hwnd,
                None,
                0,
                0,
                wr.right - wr.left,
                wr.bottom - wr.top,
                SWP_NOMOVE | SWP_NOZORDER,
            );
            let dev = state.device_name.lock().unwrap().clone();
            let title = to_wide(&format!("eman — {dev}"));
            let _ = SetWindowTextW(hwnd, PCWSTR(title.as_ptr()));
            LRESULT(0)
        }
        WM_EMAN_TELEMETRY => {
            let bar_rc = RECT {
                left: 0,
                top: state.client_h.load(Ordering::Relaxed) as i32 - BAR_HEIGHT,
                right: state.client_w.load(Ordering::Relaxed) as i32,
                bottom: state.client_h.load(Ordering::Relaxed) as i32,
            };
            let _ = InvalidateRect(hwnd, Some(&bar_rc), false);
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            let cw = rc.right - rc.left;
            let ch = rc.bottom - rc.top;

            // Fill entire background #0B0B0B
            let bg_brush: HBRUSH = CreateSolidBrush(COLORREF(0x000B0B0B));
            FillRect(hdc, &rc, bg_brush);
            let _ = DeleteObject(bg_brush);

            // Bottom bar #141414
            let bar_top = (ch - BAR_HEIGHT).max(0);
            let bar_rc = RECT {
                left: 0,
                top: bar_top,
                right: cw,
                bottom: ch,
            };
            let bar_brush: HBRUSH = CreateSolidBrush(COLORREF(0x00141414));
            FillRect(hdc, &bar_rc, bar_brush);
            let _ = DeleteObject(bar_brush);

            // 1px top border #242424
            let pen = CreatePen(PS_SOLID, 1, COLORREF(0x00242424));
            let old_pen = SelectObject(hdc, pen);
            let _ = MoveToEx(hdc, 0, bar_top, None);
            let _ = LineTo(hdc, cw, bar_top);
            SelectObject(hdc, old_pen);
            let _ = DeleteObject(pen);

            // Active electric blue dot (#0A84FF -> RGB(10,132,255) -> BGR 0x00FF840A)
            let dot_brush = CreateSolidBrush(COLORREF(0x00FF840A));
            let dot_pen = CreatePen(PS_SOLID, 1, COLORREF(0x00FF840A));
            let ob = SelectObject(hdc, dot_brush);
            let op = SelectObject(hdc, dot_pen);
            let _ = Ellipse(hdc, 8, bar_top + 14, 15, bar_top + 21);
            SelectObject(hdc, ob);
            SelectObject(hdc, op);
            let _ = DeleteObject(dot_brush);
            let _ = DeleteObject(dot_pen);

            // Right-to-left crisp non-overlapping layout:
            // [dot + badge/device]  [<] [O] [[]]  [FPS]  [X]
            let disc_rect = RECT {
                left: (cw - 30).max(160),
                top: bar_top + 6,
                right: (cw - 6).max(184),
                bottom: ch - 6,
            };
            *state.disconnect_rect.lock().unwrap() = disc_rect;

            let nav_start = (disc_rect.left - 34 - 84).max(76);
            let mut nrects = [RECT::default(); 3];
            for idx in 0..3 {
                let l = nav_start + (idx as i32) * 28;
                nrects[idx] = RECT {
                    left: l,
                    top: bar_top + 6,
                    right: l + 24,
                    bottom: ch - 6,
                };
            }
            *state.nav_rects.lock().unwrap() = nrects;

            let nav_brush = CreateSolidBrush(COLORREF(0x001E1E1E));
            let nav_pen = CreatePen(PS_SOLID, 1, COLORREF(0x002E2E30));
            let obn = SelectObject(hdc, nav_brush);
            let opn = SelectObject(hdc, nav_pen);
            for r in &nrects {
                let _ = RoundRect(hdc, r.left, r.top, r.right, r.bottom, 6, 6);
            }
            SelectObject(hdc, obn);
            SelectObject(hdc, opn);
            let _ = DeleteObject(nav_brush);
            let _ = DeleteObject(nav_pen);

            // Signal-red Disconnect X button (#FF3B30 -> BGR 0x00303BFF)
            let red_brush = CreateSolidBrush(COLORREF(0x00303BFF));
            let red_pen = CreatePen(PS_SOLID, 1, COLORREF(0x00303BFF));
            let ob2 = SelectObject(hdc, red_brush);
            let op2 = SelectObject(hdc, red_pen);
            let _ = RoundRect(hdc, disc_rect.left, disc_rect.top, disc_rect.right, disc_rect.bottom, 6, 6);
            SelectObject(hdc, ob2);
            SelectObject(hdc, op2);
            let _ = DeleteObject(red_brush);
            let _ = DeleteObject(red_pen);

            // Text
            SetBkMode(hdc, TRANSPARENT);
            let font_face = to_wide("Segoe UI");
            let hfont = CreateFontW(
                13,
                0,
                0,
                0,
                600,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                PCWSTR(font_face.as_ptr()),
            );
            let old_font = SelectObject(hdc, hfont);

            SetTextColor(hdc, COLORREF(0x00FFFFFF));
            let mut x_txt = to_wide("X");
            let mut x_tr = disc_rect;
            DrawTextW(hdc, &mut x_txt, &mut x_tr, DT_CENTER | DT_VCENTER | DT_SINGLELINE);

            let nav_labels = ["<", "O", "[]"];
            for (idx, lbl) in nav_labels.iter().enumerate() {
                let mut lw = to_wide(lbl);
                let mut lr = nrects[idx];
                DrawTextW(hdc, &mut lw, &mut lr, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
            }

            let fps = state.fps.load(Ordering::Relaxed);
            let mut fps_w = to_wide(&format!("{fps}f"));
            let mut fps_rc = RECT {
                left: nav_start + 84,
                top: bar_top + 2,
                right: disc_rect.left - 4,
                bottom: ch - 2,
            };
            SetTextColor(hdc, COLORREF(0x009E9EA4));
            DrawTextW(hdc, &mut fps_w, &mut fps_rc, DT_CENTER | DT_VCENTER | DT_SINGLELINE);

            let badge = state.control_badge.lock().unwrap().clone();
            let dev = state.device_name.lock().unwrap().clone();
            let badge_color = match badge.as_str() {
                "Ready" => COLORREF(0x0058D130), // #30D158
                "USB" => COLORREF(0x00FF840A),   // #0A84FF
                _ => COLORREF(0x00938E8E),       // #8E8E93
            };
            let left_str = if cw >= 400 {
                format!("{badge} • {dev}")
            } else {
                badge
            };
            let mut info_w = to_wide(&left_str);
            let mut info_rc = RECT {
                left: 20,
                top: bar_top + 2,
                right: nav_start - 4,
                bottom: ch - 2,
            };
            SetTextColor(hdc, badge_color);
            DrawTextW(hdc, &mut info_w, &mut info_rc, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);

            SelectObject(hdc, old_font);
            let _ = DeleteObject(hfont);
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let cw = state.client_w.load(Ordering::Relaxed) as i32;
            let ch = state.client_h.load(Ordering::Relaxed) as i32;
            let vw = state.video_w.load(Ordering::Relaxed);
            let vh = state.video_h.load(Ordering::Relaxed);
            let _ = SetFocus(hwnd);
            if let Some((nx, ny)) = map_client_point_to_phone(x, y, cw, ch, BAR_HEIGHT, vw, vh) {
                SetCapture(hwnd);
                state.pressed.store(true, Ordering::SeqCst);
                *state.last_norm_xy.lock().unwrap() = (nx, ny);
                state.throttler.lock().unwrap().reset();
                let _ = state.events_tx.send(Packet::MobileTouchEvent(MobileTouchEventMsg {
                    action: MobileTouchAction::Down,
                    pointer_id: 0,
                    x: nx,
                    y: ny,
                    scroll_delta_y: 0,
                    flags: 0,
                }));
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            if state.pressed.load(Ordering::Relaxed) {
                let x = (lparam.0 & 0xFFFF) as i16 as i32;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                let cw = state.client_w.load(Ordering::Relaxed) as i32;
                let ch = state.client_h.load(Ordering::Relaxed) as i32;
                let vw = state.video_w.load(Ordering::Relaxed);
                let vh = state.video_h.load(Ordering::Relaxed);
                if let Some((nx, ny)) = map_client_point_to_phone(x, y, cw, ch, BAR_HEIGHT, vw, vh) {
                    *state.last_norm_xy.lock().unwrap() = (nx, ny);
                    if let Some((mx, my)) = state.throttler.lock().unwrap().on_move(nx, ny, Instant::now()) {
                        let _ = state.events_tx.send(Packet::MobileTouchEvent(MobileTouchEventMsg {
                            action: MobileTouchAction::Move,
                            pointer_id: 0,
                            x: mx,
                            y: my,
                            scroll_delta_y: 0,
                            flags: 0,
                        }));
                    }
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            if state.pressed.swap(false, Ordering::SeqCst) {
                let _ = ReleaseCapture();
                let _ = state.throttler.lock().unwrap().flush();
                let cw = state.client_w.load(Ordering::Relaxed) as i32;
                let ch = state.client_h.load(Ordering::Relaxed) as i32;
                let vw = state.video_w.load(Ordering::Relaxed);
                let vh = state.video_h.load(Ordering::Relaxed);
                let (ux, uy) = map_client_point_to_phone(x, y, cw, ch, BAR_HEIGHT, vw, vh)
                    .unwrap_or_else(|| *state.last_norm_xy.lock().unwrap());
                let _ = state.events_tx.send(Packet::MobileTouchEvent(MobileTouchEventMsg {
                    action: MobileTouchAction::Up,
                    pointer_id: 0,
                    x: ux,
                    y: uy,
                    scroll_delta_y: 0,
                    flags: 0,
                }));
                return LRESULT(0);
            }
            let nrects = *state.nav_rects.lock().unwrap();
            let nav_actions = [
                MobileNavActionType::Back,
                MobileNavActionType::Home,
                MobileNavActionType::Recents,
            ];
            for (idx, r) in nrects.iter().enumerate() {
                if x >= r.left && x <= r.right && y >= r.top && y <= r.bottom {
                    let _ = state.events_tx.send(Packet::MobileNavAction(nav_actions[idx]));
                    return LRESULT(0);
                }
            }
            let btn = *state.disconnect_rect.lock().unwrap();
            if x >= btn.left && x <= btn.right && y >= btn.top && y <= btn.bottom {
                state.should_close.store(true, Ordering::SeqCst);
            }
            LRESULT(0)
        }
        WM_CANCELMODE | WM_CAPTURECHANGED => {
            if state.pressed.swap(false, Ordering::SeqCst) {
                let (lx, ly) = *state.last_norm_xy.lock().unwrap();
                let _ = state.events_tx.send(Packet::MobileTouchEvent(MobileTouchEventMsg {
                    action: MobileTouchAction::Cancel,
                    pointer_id: 0,
                    x: lx,
                    y: ly,
                    scroll_delta_y: 0,
                    flags: 0,
                }));
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let cw = state.client_w.load(Ordering::Relaxed) as i32;
            let ch = state.client_h.load(Ordering::Relaxed) as i32;
            let vw = state.video_w.load(Ordering::Relaxed);
            let vh = state.video_h.load(Ordering::Relaxed);
            if map_client_point_to_phone(x, y, cw, ch, BAR_HEIGHT, vw, vh).is_some() {
                let _ = state.events_tx.send(Packet::MobileNavAction(MobileNavActionType::Back));
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let raw_delta = ((wparam.0 >> 16) & 0xFFFF) as i16;
            let mut pt = POINT {
                x: (lparam.0 & 0xFFFF) as i16 as i32,
                y: ((lparam.0 >> 16) & 0xFFFF) as i16 as i32,
            };
            let _ = ScreenToClient(hwnd, &mut pt);
            let cw = state.client_w.load(Ordering::Relaxed) as i32;
            let ch = state.client_h.load(Ordering::Relaxed) as i32;
            let vw = state.video_w.load(Ordering::Relaxed);
            let vh = state.video_h.load(Ordering::Relaxed);
            let (sx, sy) = map_client_point_to_phone(pt.x, pt.y, cw, ch, BAR_HEIGHT, vw, vh)
                .unwrap_or((0.5, 0.5));
            let _ = state.events_tx.send(Packet::MobileTouchEvent(MobileTouchEventMsg {
                action: MobileTouchAction::Scroll,
                pointer_id: 0,
                x: sx,
                y: sy,
                scroll_delta_y: normalize_wheel_delta(raw_delta),
                flags: 0,
            }));
            LRESULT(0)
        }
        WM_CHAR => {
            let ch_code = wparam.0 as u32;
            let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
            if !ctrl && ch_code >= 0x20 && ch_code != 0x7F {
                if let Some(c) = char::from_u32(ch_code) {
                    let _ = state.events_tx.send(Packet::TextEvent(c.to_string()));
                }
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let vk = wparam.0 as u16;
            if vk == 0x1B {
                let _ = state.events_tx.send(Packet::MobileNavAction(MobileNavActionType::Back));
                return LRESULT(0);
            }
            let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
            let alt = GetKeyState(VK_MENU.0 as i32) < 0;
            let shift = GetKeyState(VK_SHIFT.0 as i32) < 0;
            if let Some((hid, mods)) = win32_vk_to_hid(vk, ctrl, alt, shift, false) {
                if vk == 0x56 && ctrl {
                    if let Ok(Some(clip)) = crate::clipboard::read_clipboard_unicode() {
                        if clip.len() <= eman_proto::MAX_CLIPBOARD_LEN {
                            let _ = state.events_tx.send(Packet::ClipboardSync(clip));
                        }
                    }
                }
                let _ = state.events_tx.send(Packet::KeyEvent(KeyEventMsg {
                    action: KeyAction::Down,
                    key_code: hid,
                    modifiers: mods,
                }));
                let _ = state.events_tx.send(Packet::KeyEvent(KeyEventMsg {
                    action: KeyAction::Up,
                    key_code: hid,
                    modifiers: mods,
                }));
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            state.should_close.store(true, Ordering::SeqCst);
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_EMAN_CLOSE => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

struct GpuNv12Presenter {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    video_dev: ID3D11VideoDevice,
    video_ctx: ID3D11VideoContext,
    swapchain: IDXGISwapChain1,
    processor: ID3D11VideoProcessor,
    enumerator: ID3D11VideoProcessorEnumerator,
    nv12_tex: ID3D11Texture2D,
    in_view: ID3D11VideoProcessorInputView,
    out_view: ID3D11VideoProcessorOutputView,
    src_w: u32,
    src_h: u32,
    dst_w: u32,
    dst_h: u32,
}

impl GpuNv12Presenter {
    fn new(video_hwnd: HWND, src_w: u32, src_h: u32, dst_w: u32, dst_h: u32) -> Result<Self> {
        unsafe {
            let mut device: Option<ID3D11Device> = None;
            let mut context: Option<ID3D11DeviceContext> = None;
            let feature_levels = [D3D_FEATURE_LEVEL_11_0];
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                None,
                D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
                Some(&feature_levels),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
            .context("D3D11CreateDevice for Mirror Presenter failed")?;

            let device = device.context("Missing D3D11Device")?;
            let context = context.context("Missing D3D11DeviceContext")?;
            let dxgi_dev: IDXGIDevice = device.cast()?;
            let adapter: IDXGIAdapter = dxgi_dev.GetAdapter()?;
            let factory: IDXGIFactory2 = adapter.GetParent()?;

            let sc_desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: dst_w.max(16),
                Height: dst_h.max(16),
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                Stereo: false.into(),
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                AlphaMode: DXGI_ALPHA_MODE_IGNORE,
                Flags: 0,
            };
            let swapchain = factory.CreateSwapChainForHwnd(&device, video_hwnd, &sc_desc, None, None)?;

            let video_dev: ID3D11VideoDevice = device.cast()?;
            let video_ctx: ID3D11VideoContext = context.cast()?;

            let (enumerator, processor, nv12_tex, in_view, out_view) =
                Self::create_pipeline(&device, &video_dev, &swapchain, src_w, src_h, dst_w, dst_h)?;

            Ok(Self {
                device,
                context,
                video_dev,
                video_ctx,
                swapchain,
                processor,
                enumerator,
                nv12_tex,
                in_view,
                out_view,
                src_w,
                src_h,
                dst_w,
                dst_h,
            })
        }
    }

    unsafe fn create_pipeline(
        device: &ID3D11Device,
        video_dev: &ID3D11VideoDevice,
        swapchain: &IDXGISwapChain1,
        src_w: u32,
        src_h: u32,
        dst_w: u32,
        dst_h: u32,
    ) -> Result<(
        ID3D11VideoProcessorEnumerator,
        ID3D11VideoProcessor,
        ID3D11Texture2D,
        ID3D11VideoProcessorInputView,
        ID3D11VideoProcessorOutputView,
    )> {
        let content_desc = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
            InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            InputFrameRate: DXGI_RATIONAL { Numerator: 60, Denominator: 1 },
            InputWidth: src_w.max(16),
            InputHeight: src_h.max(16),
            OutputFrameRate: DXGI_RATIONAL { Numerator: 60, Denominator: 1 },
            OutputWidth: dst_w.max(16),
            OutputHeight: dst_h.max(16),
            Usage: D3D11_VIDEO_USAGE_PLAYBACK_NORMAL,
        };
        let enumerator = video_dev.CreateVideoProcessorEnumerator(&content_desc)?;
        let processor = video_dev.CreateVideoProcessor(&enumerator, 0)?;

        let nv12_desc = D3D11_TEXTURE2D_DESC {
            Width: src_w.max(16),
            Height: src_h.max(16),
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_NV12,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: 0,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let mut nv12_tex: Option<ID3D11Texture2D> = None;
        device.CreateTexture2D(&nv12_desc, None, Some(&mut nv12_tex))?;
        let nv12_tex = nv12_tex.context("Missing NV12 texture")?;

        let mut in_view_desc = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC::default();
        in_view_desc.ViewDimension = D3D11_VPIV_DIMENSION_TEXTURE2D;
        let mut in_view: Option<ID3D11VideoProcessorInputView> = None;
        video_dev.CreateVideoProcessorInputView(&nv12_tex, &enumerator, &in_view_desc, Some(&mut in_view))?;
        let in_view = in_view.context("Missing InputView")?;

        let backbuffer: ID3D11Texture2D = swapchain.GetBuffer(0)?;
        let mut out_view_desc = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC::default();
        out_view_desc.ViewDimension = D3D11_VPOV_DIMENSION_TEXTURE2D;
        let mut out_view: Option<ID3D11VideoProcessorOutputView> = None;
        video_dev.CreateVideoProcessorOutputView(&backbuffer, &enumerator, &out_view_desc, Some(&mut out_view))?;
        let out_view = out_view.context("Missing OutputView")?;

        Ok((enumerator, processor, nv12_tex, in_view, out_view))
    }

    fn resize(&mut self, src_w: u32, src_h: u32, dst_w: u32, dst_h: u32) -> Result<()> {
        if self.src_w == src_w && self.src_h == src_h && self.dst_w == dst_w && self.dst_h == dst_h {
            return Ok(());
        }
        unsafe {
            // Release views before ResizeBuffers
            let dummy_desc = D3D11_TEXTURE2D_DESC {
                Width: 16,
                Height: 16,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
                CPUAccessFlags: 0,
                MiscFlags: 0,
            };
            let mut dummy: Option<ID3D11Texture2D> = None;
            self.device.CreateTexture2D(&dummy_desc, None, Some(&mut dummy))?;
            if let Some(d) = dummy {
                let mut ov_desc = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC::default();
                ov_desc.ViewDimension = D3D11_VPOV_DIMENSION_TEXTURE2D;
                let mut ov: Option<ID3D11VideoProcessorOutputView> = None;
                let _ = self.video_dev.CreateVideoProcessorOutputView(&d, &self.enumerator, &ov_desc, Some(&mut ov));
                if let Some(v) = ov {
                    self.out_view = v;
                }
            }
            self.context.ClearState();
            self.context.Flush();
            self.swapchain.ResizeBuffers(2, dst_w.max(16), dst_h.max(16), DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SWAP_CHAIN_FLAG(0))?;

            let (enumerator, processor, nv12_tex, in_view, out_view) = Self::create_pipeline(
                &self.device,
                &self.video_dev,
                &self.swapchain,
                src_w,
                src_h,
                dst_w,
                dst_h,
            )?;
            self.enumerator = enumerator;
            self.processor = processor;
            self.nv12_tex = nv12_tex;
            self.in_view = in_view;
            self.out_view = out_view;
            self.src_w = src_w;
            self.src_h = src_h;
            self.dst_w = dst_w;
            self.dst_h = dst_h;
            Ok(())
        }
    }

    fn present_nv12(&mut self, nv12_bytes: &[u8], stride: u32) -> Result<()> {
        unsafe {
            let expected = (stride * self.src_h * 3 / 2) as usize;
            if nv12_bytes.len() < expected {
                return Ok(());
            }
            self.context.UpdateSubresource(
                &self.nv12_tex,
                0,
                None,
                nv12_bytes.as_ptr() as *const c_void,
                stride,
                stride * self.src_h,
            );

            let stream = D3D11_VIDEO_PROCESSOR_STREAM {
                Enable: true.into(),
                pInputSurface: std::mem::ManuallyDrop::new(Some(self.in_view.clone())),
                ..Default::default()
            };
            let streams = [stream];
            let res = self
                .video_ctx
                .VideoProcessorBlt(&self.processor, &self.out_view, 0, &streams);
            // Explicitly drop ManuallyDrop wrapper so refcount returns to 1 (no COM leak!)
            for s in streams {
                let _ = std::mem::ManuallyDrop::into_inner(s.pInputSurface);
            }
            res?;
            let _ = self.swapchain.Present(0, DXGI_PRESENT(0));
            Ok(())
        }
    }
}

struct MfH264Decoder {
    transform: IMFTransform,
    event_gen: Option<IMFMediaEventGenerator>,
    is_async: bool,
    name: String,
    width: u32,
    height: u32,
    stride: u32,
    provides_samples: bool,
}

impl MfH264Decoder {
    fn new(width: u32, height: u32) -> Result<Self> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            MFStartup(MF_VERSION, MFSTARTUP_FULL)?;

            let in_info = MFT_REGISTER_TYPE_INFO {
                guidMajorType: MFMediaType_Video,
                guidSubtype: MFVideoFormat_H264,
            };
            let out_info = MFT_REGISTER_TYPE_INFO {
                guidMajorType: MFMediaType_Video,
                guidSubtype: MFVideoFormat_NV12,
            };

            let mut acts: *mut Option<IMFActivate> = std::ptr::null_mut();
            let mut count: u32 = 0;

            // Prefer hardware-accelerated H.264 decoder first
            let _ = MFTEnumEx(
                MFT_CATEGORY_VIDEO_DECODER,
                MFT_ENUM_FLAG_HARDWARE
                    | MFT_ENUM_FLAG_ASYNCMFT
                    | MFT_ENUM_FLAG_SYNCMFT
                    | MFT_ENUM_FLAG_SORTANDFILTER,
                Some(&in_info),
                Some(&out_info),
                &mut acts,
                &mut count,
            );

            // Fallback to built-in Microsoft H.264 Video Decoder MFT only if hardware enum is empty
            if count == 0 || acts.is_null() {
                MFTEnumEx(
                    MFT_CATEGORY_VIDEO_DECODER,
                    MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_ASYNCMFT | MFT_ENUM_FLAG_SORTANDFILTER,
                    Some(&in_info),
                    Some(&out_info),
                    &mut acts,
                    &mut count,
                )?;
            }

            if count == 0 || acts.is_null() {
                bail!("No MediaFoundation H.264 decoder MFT found");
            }

            let slice = std::slice::from_raw_parts(acts, count as usize);
            let act = slice[0].as_ref().context("Null IMFActivate for decoder")?;

            let mut name_ptr = PWSTR::null();
            let mut name_len = 0u32;
            let name = if act
                .GetAllocatedString(&MFT_FRIENDLY_NAME_Attribute, &mut name_ptr, &mut name_len)
                .is_ok()
                && !name_ptr.is_null()
            {
                let s = name_ptr.to_string().unwrap_or_else(|_| "MF H.264 Decoder".into());
                CoTaskMemFree(Some(name_ptr.0 as *const c_void));
                s
            } else {
                "MF H.264 Decoder".into()
            };

            let transform: IMFTransform = act.ActivateObject()?;
            for item in slice {
                drop(item.clone());
            }
            CoTaskMemFree(Some(acts as *const c_void));

            // Unlock Async MFT if required
            let mut is_async = false;
            if let Ok(attrs) = transform.GetAttributes() {
                if attrs.GetUINT32(&MF_TRANSFORM_ASYNC).unwrap_or(0) != 0 {
                    is_async = true;
                    let _ = attrs.SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1);
                }
            }

            if let Ok(codec_api) = transform.cast::<ICodecAPI>() {
                let low_lat = VARIANT::from(true);
                let _ = codec_api.SetValue(&CODECAPI_AVLowLatencyMode, &low_lat);
            }

            let in_type = MFCreateMediaType()?;
            in_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            in_type.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
            in_type.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            let packed_size = ((width.max(16) as u64) << 32) | (height.max(16) as u64);
            in_type.SetUINT64(&MF_MT_FRAME_SIZE, packed_size)?;
            transform.SetInputType(0, &in_type, 0)?;

            Self::negotiate_nv12_output(&transform)?;

            transform.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            transform.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;

            let out_info: MFT_OUTPUT_STREAM_INFO = transform.GetOutputStreamInfo(0)?;
            let provides_samples = (out_info.dwFlags & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32) != 0;
            let event_gen = if is_async {
                transform.cast::<IMFMediaEventGenerator>().ok()
            } else {
                None
            };

            Ok(Self {
                transform,
                event_gen,
                is_async,
                name,
                width,
                height,
                stride: width,
                provides_samples,
            })
        }
    }

    unsafe fn negotiate_nv12_output(transform: &IMFTransform) -> Result<(u32, u32)> {
        let mut idx = 0u32;
        while let Ok(mt) = transform.GetOutputAvailableType(0, idx) {
            if let Ok(sub) = mt.GetGUID(&MF_MT_SUBTYPE) {
                if sub == MFVideoFormat_NV12 {
                    transform.SetOutputType(0, &mt, 0)?;
                    let packed = mt.GetUINT64(&MF_MT_FRAME_SIZE).unwrap_or(0);
                    let w = (packed >> 32) as u32;
                    let h = (packed & 0xFFFF_FFFF) as u32;
                    return Ok((w, h));
                }
            }
            idx += 1;
        }
        bail!("Decoder MFT does not expose NV12 output type")
    }

    fn decode_frame(&mut self, timestamp_us: u64, annex_b: &[u8]) -> Result<Option<(Vec<u8>, u32, u32)>> {
        unsafe {
            if self.is_async {
                if let Some(ref eg) = self.event_gen {
                    for _ in 0..16 {
                        let ev = match eg.GetEvent(MF_EVENT_FLAG_NO_WAIT) {
                            Ok(e) => e,
                            Err(_) => break,
                        };
                        let etype = ev.GetType().unwrap_or(0);
                        if etype == METransformNeedInput.0 as u32 {
                            break;
                        }
                    }
                }
            }

            let sample: IMFSample = MFCreateSample()?;
            let buf: IMFMediaBuffer = MFCreateMemoryBuffer(annex_b.len() as u32)?;
            let mut ptr: *mut u8 = std::ptr::null_mut();
            buf.Lock(&mut ptr, None, None)?;
            std::ptr::copy_nonoverlapping(annex_b.as_ptr(), ptr, annex_b.len());
            buf.Unlock()?;
            buf.SetCurrentLength(annex_b.len() as u32)?;
            sample.AddBuffer(&buf)?;
            sample.SetSampleTime((timestamp_us * 10) as i64)?;
            let _ = self.transform.ProcessInput(0, &sample, 0);

            if self.is_async {
                if let Some(ref eg) = self.event_gen {
                    for _ in 0..32 {
                        if let Ok(ev) = eg.GetEvent(MF_EVENT_FLAG_NO_WAIT) {
                            if ev.GetType().unwrap_or(0) == METransformHaveOutput.0 as u32 {
                                break;
                            }
                        }
                        std::thread::sleep(std::time::Duration::from_millis(1));
                    }
                }
            }

            let mut out_bytes: Option<Vec<u8>> = None;
            loop {
                let mut out_sample_holder: Option<IMFSample> = None;
                if !self.provides_samples {
                    let s: IMFSample = MFCreateSample()?;
                    let sz = (self.width.max(16) * self.height.max(16) * 3 / 2).max(4096);
                    let b: IMFMediaBuffer = MFCreateMemoryBuffer(sz)?;
                    s.AddBuffer(&b)?;
                    out_sample_holder = Some(s);
                }

                let mut out_buf = [MFT_OUTPUT_DATA_BUFFER {
                    dwStreamID: 0,
                    pSample: std::mem::ManuallyDrop::new(out_sample_holder),
                    dwStatus: 0,
                    pEvents: std::mem::ManuallyDrop::new(None),
                }];
                let mut status = 0u32;
                let hr = self.transform.ProcessOutput(0, &mut out_buf, &mut status);

                // Always reclaim ManuallyDrop fields so COM refcounts never leak
                let ret_sample = std::mem::ManuallyDrop::into_inner(
                    std::ptr::read(&out_buf[0].pSample),
                );
                let _ret_events = std::mem::ManuallyDrop::into_inner(
                    std::ptr::read(&out_buf[0].pEvents),
                );

                match hr {
                    Ok(()) => {
                        if let Some(s) = ret_sample {
                            if let Ok(flat) = s.ConvertToContiguousBuffer() {
                                let mut p: *mut u8 = std::ptr::null_mut();
                                let mut cur_len = 0u32;
                                if flat.Lock(&mut p, None, Some(&mut cur_len)).is_ok() {
                                    let v = std::slice::from_raw_parts(p, cur_len as usize).to_vec();
                                    let _ = flat.Unlock();
                                    out_bytes = Some(v);
                                }
                            }
                        }
                    }
                    Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                        if let Ok((nw, nh)) = Self::negotiate_nv12_output(&self.transform) {
                            if nw > 0 && nh > 0 {
                                self.width = nw;
                                self.height = nh;
                                self.stride = nw;
                            }
                        }
                        continue;
                    }
                    Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => break,
                    Err(_) => break,
                }
            }

            Ok(out_bytes.map(|b| (b, self.width, self.height)))
        }
    }
}

pub struct WinMirrorViewer {
    ui_state: Arc<MirrorUiState>,
    hwnd: usize,
    ui_thread: Option<JoinHandle<()>>,
    decoder: MfH264Decoder,
    presenter: GpuNv12Presenter,
    dst_w: u32,
    dst_h: u32,
    events_rx: Mutex<mpsc::Receiver<Packet>>,
}

unsafe impl Send for WinMirrorViewer {}

impl WinMirrorViewer {
    pub fn new(info: &MobileInfoMsg) -> Result<Self> {
        let (work_w, work_h) = get_work_area();
        let (win_w, win_h) = compute_mirror_window_size(
            info.width,
            info.height,
            work_w,
            work_h,
            BAR_HEIGHT as u32,
        );
        let vid_w = win_w;
        let vid_h = (win_h - BAR_HEIGHT as u32).max(120);
        let (events_tx, events_rx) = mpsc::channel::<Packet>();

        let ui_state = Arc::new(MirrorUiState {
            device_name: Mutex::new(info.device_name.clone()),
            control_badge: Mutex::new(if info.accessibility_ready {
                "Ready".into()
            } else {
                "View".into()
            }),
            fps: AtomicU32::new(0),
            rtt_ms: AtomicU64::new(0),
            should_close: AtomicBool::new(false),
            client_w: AtomicU32::new(vid_w),
            client_h: AtomicU32::new(vid_h + BAR_HEIGHT as u32),
            video_w: AtomicU32::new(info.width.max(1)),
            video_h: AtomicU32::new(info.height.max(1)),
            video_hwnd: Mutex::new(None),
            disconnect_rect: Mutex::new(RECT::default()),
            nav_rects: Mutex::new([RECT::default(); 3]),
            events_tx,
            pressed: AtomicBool::new(false),
            last_norm_xy: Mutex::new((0.5, 0.5)),
            throttler: Mutex::new(TouchMoveThrottler::new(12)),
        });

        let (tx, rx) = mpsc::channel::<Result<(usize, usize)>>();
        let st_clone = ui_state.clone();
        let initial_title = format!("eman — {}", info.device_name);

        let ui_thread = std::thread::Builder::new()
            .name("eman-mirror-ui".into())
            .spawn(move || unsafe {
                let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
                let cls_name = to_wide("EmanMirrorWindowClass");
                let wc = WNDCLASSW {
                    lpfnWndProc: Some(mirror_wnd_proc),
                    hInstance: hinst,
                    lpszClassName: PCWSTR(cls_name.as_ptr()),
                    ..Default::default()
                };
                let _ = RegisterClassW(&wc);

                let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
                let mut wr = RECT {
                    left: 0,
                    top: 0,
                    right: vid_w as i32,
                    bottom: vid_h as i32 + BAR_HEIGHT,
                };
                let _ = AdjustWindowRectEx(&mut wr, style, false, Default::default());
                let title_w = to_wide(&initial_title);
                let state_ptr = Arc::as_ptr(&st_clone) as *const c_void;

                let hwnd = match CreateWindowExW(
                    WS_EX_TOPMOST,
                    PCWSTR(cls_name.as_ptr()),
                    PCWSTR(title_w.as_ptr()),
                    style,
                    CW_USEDEFAULT,
                    CW_USEDEFAULT,
                    wr.right - wr.left,
                    wr.bottom - wr.top,
                    None,
                    None,
                    hinst,
                    Some(state_ptr),
                ) {
                    Ok(h) => h,
                    Err(e) => {
                        let _ = tx.send(Err(anyhow::anyhow!("CreateWindowExW failed: {e}")));
                        return;
                    }
                };

                let dark: i32 = 1;
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_USE_IMMERSIVE_DARK_MODE,
                    &dark as *const _ as *const c_void,
                    4,
                );
                let corner = DWMWCP_ROUND.0 as i32;
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_WINDOW_CORNER_PREFERENCE,
                    &corner as *const _ as *const c_void,
                    4,
                );

                let static_cls = to_wide("STATIC");
                let empty_w = to_wide("");
                let video_hwnd = match CreateWindowExW(
                    Default::default(),
                    PCWSTR(static_cls.as_ptr()),
                    PCWSTR(empty_w.as_ptr()),
                    WS_CHILD | WS_VISIBLE | WS_DISABLED,
                    0,
                    0,
                    vid_w as i32,
                    vid_h as i32,
                    hwnd,
                    HMENU(std::ptr::null_mut()),
                    hinst,
                    None,
                ) {
                    Ok(vh) => vh,
                    Err(e) => {
                        let _ = DestroyWindow(hwnd);
                        let _ = tx.send(Err(anyhow::anyhow!("CreateWindowExW child failed: {e}")));
                        return;
                    }
                };

                *st_clone.video_hwnd.lock().unwrap() = Some(video_hwnd.0 as usize);
                let _ = ShowWindow(hwnd, SW_SHOW);
                let _ = tx.send(Ok((hwnd.0 as usize, video_hwnd.0 as usize)));

                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            })?;

        let (hwnd, video_hwnd) = rx.recv().context("Mirror UI thread exited early")??;
        let decoder = MfH264Decoder::new(info.width, info.height)?;
        let presenter = GpuNv12Presenter::new(
            HWND(video_hwnd as *mut c_void),
            info.width,
            info.height,
            vid_w,
            vid_h,
        )?;

        Ok(Self {
            ui_state,
            hwnd,
            ui_thread: Some(ui_thread),
            decoder,
            presenter,
            dst_w: vid_w,
            dst_h: vid_h,
            events_rx: Mutex::new(events_rx),
        })
    }
}

impl MirrorViewer for WinMirrorViewer {
    fn decoder_name(&self) -> &str {
        &self.decoder.name
    }

    fn update_mobile_info(&mut self, info: &MobileInfoMsg) -> Result<()> {
        *self.ui_state.device_name.lock().unwrap() = info.device_name.clone();
        self.ui_state.video_w.store(info.width.max(1), Ordering::Relaxed);
        self.ui_state.video_h.store(info.height.max(1), Ordering::Relaxed);
        if info.accessibility_ready {
            *self.ui_state.control_badge.lock().unwrap() = "Ready".into();
        }
        let (work_w, work_h) = get_work_area();
        let (win_w, win_h) = compute_mirror_window_size(
            info.width,
            info.height,
            work_w,
            work_h,
            BAR_HEIGHT as u32,
        );
        let vid_w = win_w;
        let vid_h = (win_h - BAR_HEIGHT as u32).max(120);
        self.dst_w = vid_w;
        self.dst_h = vid_h;

        unsafe {
            let _ = PostMessageW(
                HWND(self.hwnd as *mut c_void),
                WM_EMAN_RESIZE,
                WPARAM(vid_w as usize),
                LPARAM(vid_h as isize),
            );
        }
        self.presenter.resize(info.width, info.height, vid_w, vid_h)?;
        Ok(())
    }

    fn decode_and_present(
        &mut self,
        timestamp_us: u64,
        _is_keyframe: bool,
        annex_b_data: &[u8],
    ) -> Result<bool> {
        if self.ui_state.should_close.load(Ordering::Relaxed) {
            return Ok(false);
        }
        if let Some((nv12, dw, dh)) = self.decoder.decode_frame(timestamp_us, annex_b_data)? {
            self.presenter.resize(dw, dh, self.dst_w, self.dst_h)?;
            self.presenter.present_nv12(&nv12, dw)?;
            return Ok(true);
        }
        Ok(false)
    }

    fn update_telemetry(&mut self, fps: u32, rtt_ms: u64) {
        self.ui_state.fps.store(fps, Ordering::Relaxed);
        self.ui_state.rtt_ms.store(rtt_ms, Ordering::Relaxed);
        unsafe {
            let _ = PostMessageW(
                HWND(self.hwnd as *mut c_void),
                WM_EMAN_TELEMETRY,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }

    fn set_control_badge(&mut self, badge: &str) {
        *self.ui_state.control_badge.lock().unwrap() = badge.to_string();
        unsafe {
            let _ = PostMessageW(
                HWND(self.hwnd as *mut c_void),
                WM_EMAN_TELEMETRY,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }

    fn drain_outbound_events(&mut self) -> Vec<Packet> {
        let mut out = Vec::new();
        let rx = self.events_rx.lock().unwrap();
        while let Ok(p) = rx.try_recv() {
            out.push(p);
        }
        out
    }

    fn should_close(&self) -> bool {
        self.ui_state.should_close.load(Ordering::SeqCst)
    }

    fn close(&mut self) {
        self.ui_state.should_close.store(true, Ordering::SeqCst);
        unsafe {
            let _ = PostMessageW(
                HWND(self.hwnd as *mut c_void),
                WM_EMAN_CLOSE,
                WPARAM(0),
                LPARAM(0),
            );
        }
        if let Some(h) = self.ui_thread.take() {
            let _ = h.join();
        }
    }
}

pub fn capture_desktop_bgra() -> Result<(u32, u32, Vec<u8>)> {
    use windows::Win32::Graphics::Gdi::{
        BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC,
        SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, SRCCOPY,
    };
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};

    unsafe {
        let w = GetSystemMetrics(SM_CXSCREEN).max(1) as u32;
        let h = GetSystemMetrics(SM_CYSCREEN).max(1) as u32;
        let hdc_screen = GetDC(None);
        let hdc_mem = CreateCompatibleDC(hdc_screen);
        let mut bmi = BITMAPINFO::default();
        bmi.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w as i32,
            biHeight: -(h as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        };
        let mut bits: *mut c_void = std::ptr::null_mut();
        let hbmp = CreateDIBSection(hdc_screen, &bmi, DIB_RGB_COLORS, &mut bits, None, 0)?;
        let old = SelectObject(hdc_mem, hbmp);
        let _ = BitBlt(hdc_mem, 0, 0, w as i32, h as i32, hdc_screen, 0, 0, SRCCOPY);
        let slice = std::slice::from_raw_parts(bits as *const u8, (w * h * 4) as usize).to_vec();
        SelectObject(hdc_mem, old);
        let _ = DeleteObject(hbmp);
        let _ = DeleteDC(hdc_mem);
        let _ = ReleaseDC(None, hdc_screen);
        Ok((w, h, slice))
    }
}

impl Drop for WinMirrorViewer {
    fn drop(&mut self) {
        self.close();
    }
}
