use eman_core::security::SecurityStore;
use qrcode::{Color, QrCode};
use std::sync::{Arc, OnceLock};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{
    GetLastError, COLORREF, ERROR_ALREADY_EXISTS, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateBitmap, CreateFontW, CreateSolidBrush, DeleteObject, DrawTextW, EndPaint,
    FillRect, InvalidateRect, SelectObject, SetBkMode, SetTextColor, DT_CENTER, DT_SINGLELINE,
    DT_VCENTER, PAINTSTRUCT, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_SZ,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, VK_PAUSE,
};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
    DestroyIcon, DestroyMenu, DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW,
    IsWindow, PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW,
    SetForegroundWindow, ShowWindow, TrackPopupMenu, TranslateMessage, BS_PUSHBUTTON,
    CW_USEDEFAULT, HICON, HWND_BROADCAST, ICONINFO, MF_CHECKED, MF_GRAYED, MF_POPUP,
    MF_SEPARATOR, MF_STRING, MSG, SW_RESTORE, SW_SHOW, TPM_BOTTOMALIGN, TPM_LEFTALIGN, WM_APP,
    WM_COMMAND, WM_DESTROY, WM_HOTKEY, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_PAINT, WM_RBUTTONUP,
    WM_TIMER, WNDCLASSW, WS_CAPTION, WS_CHILD, WS_OVERLAPPED, WS_SYSMENU, WS_VISIBLE,
};

const WM_TRAYICON: u32 = WM_APP + 1;
const WM_APP_UPDATE_STATE: u32 = WM_APP + 2;
const WM_APP_BALLOON: u32 = WM_APP + 3;

const ID_TRAY_STATUS: usize = 1001;
const ID_TRAY_DISCONNECT: usize = 1002;
const ID_TRAY_PAIR: usize = 1003;
const ID_TRAY_BOOT: usize = 1004;
const ID_TRAY_QUIT: usize = 1005;
const ID_REVOKE_BASE: usize = 2000;
const ID_BTN_REGEN: usize = 3001;
const HOTKEY_KILL_SWITCH: i32 = 1;
const TIMER_QR_TICK: usize = 1;

pub trait TrayCallbacks: Send + Sync + 'static {
    fn active_device_name(&self) -> Option<String>;
    fn trigger_kill_switch(&self);
    fn revoke_device(&self, device_id: &str);
    fn request_quit(&self);
}

struct TrayContext {
    security: Arc<SecurityStore>,
    port: u16,
    callbacks: Arc<dyn TrayCallbacks>,
    idle_icon: HICON,
    active_icon: HICON,
    tray_hwnd: HWND,
    qr_hwnd: std::sync::Mutex<Option<HWND>>,
    pending_balloon: std::sync::Mutex<Option<String>>,
    show_ui_msg: u32,
}

unsafe impl Send for TrayContext {}
unsafe impl Sync for TrayContext {}

static TRAY_CTX: OnceLock<Arc<TrayContext>> = OnceLock::new();

pub fn attach_parent_console() {
    use windows::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
    unsafe {
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

/// Acquires single-instance mutex `Local\EmanHostSingleInstance`.
/// If another instance is already running, broadcasts `EMAN_HOST_SHOW_UI` and returns `false`.
pub fn acquire_single_instance_or_focus() -> bool {
    use windows::Win32::System::Threading::CreateMutexW;
    unsafe {
        let _h = CreateMutexW(None, false, w!("Local\\EmanHostSingleInstance"));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let msg = RegisterWindowMessageW(w!("EMAN_HOST_SHOW_UI"));
            let _ = PostMessageW(HWND_BROADCAST, msg, WPARAM(0), LPARAM(0));
            return false;
        }
        true
    }
}

pub struct TrayHandle {
    hwnd_raw: isize,
}

impl TrayHandle {
    pub fn notify_state_changed(&self) {
        unsafe {
            let hwnd = HWND(self.hwnd_raw as *mut _);
            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                hwnd,
                WM_APP_UPDATE_STATE,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }

    pub fn show_connect_balloon(&self, device_name: &str, route: &str) {
        if let Some(ctx) = TRAY_CTX.get() {
            let msg = format!("Connected: {device_name} ({route})");
            *ctx.pending_balloon.lock().unwrap() = Some(msg);
            unsafe {
                let hwnd = HWND(self.hwnd_raw as *mut _);
                let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                    hwnd,
                    WM_APP_BALLOON,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
    }
}

pub fn run_tray_loop(
    security: Arc<SecurityStore>,
    port: u16,
    callbacks: Arc<dyn TrayCallbacks>,
    on_ready: impl FnOnce(TrayHandle),
) {
    unsafe {
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let class_name = w!("EmanTrayClass");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(tray_wnd_proc),
            hInstance: hinst.into(),
            lpszClassName: class_name,
            ..Default::default()
        };
        RegisterClassW(&wc);

        let qr_class = w!("EmanQrModalClass");
        let qr_wc = WNDCLASSW {
            lpfnWndProc: Some(qr_wnd_proc),
            hInstance: hinst.into(),
            lpszClassName: qr_class,
            hbrBackground: CreateSolidBrush(COLORREF(0x000B0B0B)),
            ..Default::default()
        };
        RegisterClassW(&qr_wc);

        let hwnd = CreateWindowExW(
            Default::default(),
            class_name,
            w!("eman-host"),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            None,
            None,
            hinst,
            None,
        )
        .unwrap();

        let idle_icon = create_solid_icon(0xFF_8E8E93);
        let active_icon = create_solid_icon(0xFF_0A84FF);

        let show_ui_msg = RegisterWindowMessageW(w!("EMAN_HOST_SHOW_UI"));
        let ctx = Arc::new(TrayContext {
            security: security.clone(),
            port,
            callbacks,
            idle_icon,
            active_icon,
            tray_hwnd: hwnd,
            qr_hwnd: std::sync::Mutex::new(None),
            pending_balloon: std::sync::Mutex::new(None),
            show_ui_msg,
        });
        let _ = TRAY_CTX.set(ctx.clone());

        let mut nid = NOTIFYICONDATAW::default();
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = 1;
        nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        nid.uCallbackMessage = WM_TRAYICON;
        nid.hIcon = idle_icon;
        copy_wide("eman Host (Idle)", &mut nid.szTip);
        let _ = Shell_NotifyIconW(NIM_ADD, &nid);

        // Global Emergency Kill-Switch: Ctrl + Alt + Pause
        let _ = RegisterHotKey(
            hwnd,
            HOTKEY_KILL_SWITCH,
            MOD_CONTROL | MOD_ALT,
            VK_PAUSE.0 as u32,
        );

        on_ready(TrayHandle {
            hwnd_raw: hwnd.0 as isize,
        });

        // Auto-open QR + 6-digit PIN window on first run when 0 devices are paired
        if security.list_paired_devices().is_empty() {
            open_qr_modal(&ctx);
        }

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).into() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        let _ = UnregisterHotKey(hwnd, HOTKEY_KILL_SWITCH);
        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
        let _ = DestroyIcon(idle_icon);
        let _ = DestroyIcon(active_icon);
    }
}

unsafe extern "system" fn tray_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_HOTKEY => {
            if wparam.0 as i32 == HOTKEY_KILL_SWITCH {
                if let Some(ctx) = TRAY_CTX.get() {
                    ctx.callbacks.trigger_kill_switch();
                    update_tray_icon(ctx);
                }
            }
            LRESULT(0)
        }
        WM_APP_UPDATE_STATE => {
            if let Some(ctx) = TRAY_CTX.get() {
                update_tray_icon(ctx);
            }
            LRESULT(0)
        }
        WM_APP_BALLOON => {
            if let Some(ctx) = TRAY_CTX.get() {
                if let Some(text) = ctx.pending_balloon.lock().unwrap().take() {
                    show_balloon(ctx, &text);
                }
            }
            LRESULT(0)
        }
        WM_TRAYICON => {
            let ev = lparam.0 as u32;
            if ev == WM_RBUTTONUP {
                if let Some(ctx) = TRAY_CTX.get() {
                    show_context_menu(hwnd, ctx);
                }
            } else if ev == WM_LBUTTONUP || ev == WM_LBUTTONDBLCLK {
                if let Some(ctx) = TRAY_CTX.get() {
                    open_qr_modal(ctx);
                }
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = wparam.0 & 0xFFFF;
            if let Some(ctx) = TRAY_CTX.get() {
                match id {
                    ID_TRAY_DISCONNECT => {
                        ctx.callbacks.trigger_kill_switch();
                        update_tray_icon(ctx);
                    }
                    ID_TRAY_PAIR => {
                        open_qr_modal(ctx);
                    }
                    ID_TRAY_BOOT => {
                        toggle_autostart();
                    }
                    ID_TRAY_QUIT => {
                        ctx.callbacks.request_quit();
                        let _ = DestroyWindow(hwnd);
                    }
                    n if n >= ID_REVOKE_BASE => {
                        let idx = n - ID_REVOKE_BASE;
                        let devs = ctx.security.list_paired_devices();
                        if let Some(d) = devs.get(idx) {
                            ctx.callbacks.revoke_device(&d.device_id);
                        }
                    }
                    _ => {}
                }
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        0x0219 => {
            // WM_DEVICECHANGE: DBT_DEVICEARRIVAL (0x8000) -> event-driven zero-CPU adb reverse
            if wparam.0 == 0x8000 {
                if let Some(ctx) = TRAY_CTX.get() {
                    trigger_adb_reverse_debounced(ctx.port);
                }
            }
            LRESULT(0)
        }
        other => {
            if let Some(ctx) = TRAY_CTX.get() {
                if other == ctx.show_ui_msg {
                    open_qr_modal(ctx);
                    return LRESULT(0);
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
    }
}

static LAST_ADB_REVERSE_MS: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

fn trigger_adb_reverse_debounced(port: u16) {
    let now = eman_core::monotonic_ms();
    let prev = LAST_ADB_REVERSE_MS.load(std::sync::atomic::Ordering::Relaxed);
    if now.saturating_sub(prev) >= 1500
        && LAST_ADB_REVERSE_MS
            .compare_exchange(
                prev,
                now,
                std::sync::atomic::Ordering::SeqCst,
                std::sync::atomic::Ordering::Relaxed,
            )
            .is_ok()
    {
        std::thread::spawn(move || eman_core::ensure_adb_reverse(port));
    }
}

unsafe fn update_tray_icon(ctx: &TrayContext) {
    let active = ctx.callbacks.active_device_name();
    let mut nid = NOTIFYICONDATAW::default();
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = ctx.tray_hwnd;
    nid.uID = 1;
    nid.uFlags = NIF_ICON | NIF_TIP;
    if let Some(ref dev) = active {
        nid.hIcon = ctx.active_icon;
        copy_wide(&format!("eman Host (Streaming: {dev})"), &mut nid.szTip);
    } else {
        nid.hIcon = ctx.idle_icon;
        copy_wide("eman Host (Idle)", &mut nid.szTip);
    }
    let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
}

unsafe fn show_balloon(ctx: &TrayContext, text: &str) {
    let mut nid = NOTIFYICONDATAW::default();
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = ctx.tray_hwnd;
    nid.uID = 1;
    nid.uFlags = NIF_INFO;
    nid.dwInfoFlags = NIIF_INFO;
    copy_wide("eman Remote Desktop", &mut nid.szInfoTitle);
    copy_wide(text, &mut nid.szInfo);
    let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
}

unsafe fn show_context_menu(hwnd: HWND, ctx: &TrayContext) {
    let menu = CreatePopupMenu().unwrap();
    let active = ctx.callbacks.active_device_name();
    let status_str = match &active {
        Some(dev) => format!("Streaming: {dev}"),
        None => "Status: Idle (0 MB GPU)".to_string(),
    };
    let status_w: Vec<u16> = status_str.encode_utf16().chain(Some(0)).collect();
    let _ = AppendMenuW(menu, MF_STRING | MF_GRAYED, ID_TRAY_STATUS, PCWSTR(status_w.as_ptr()));

    if active.is_some() {
        let _ = AppendMenuW(menu, MF_STRING, ID_TRAY_DISCONNECT, w!("Disconnect Now (Ctrl+Alt+Pause)"));
    } else {
        let _ = AppendMenuW(menu, MF_STRING | MF_GRAYED, ID_TRAY_DISCONNECT, w!("Disconnect Now (Ctrl+Alt+Pause)"));
    }
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
    let _ = AppendMenuW(menu, MF_STRING, ID_TRAY_PAIR, w!("Pair New Device (QR + PIN)..."));

    let sub = CreatePopupMenu().unwrap();
    let devs = ctx.security.list_paired_devices();
    if devs.is_empty() {
        let _ = AppendMenuW(sub, MF_STRING | MF_GRAYED, 0, w!("(No paired devices)"));
    } else {
        for (i, d) in devs.iter().enumerate() {
            let label: Vec<u16> = format!("Revoke: {}", d.device_name)
                .encode_utf16()
                .chain(Some(0))
                .collect();
            let _ = AppendMenuW(sub, MF_STRING, ID_REVOKE_BASE + i, PCWSTR(label.as_ptr()));
        }
    }
    let _ = AppendMenuW(menu, MF_POPUP, sub.0 as usize, w!("Paired Devices"));

    let boot_flags = if is_autostart_enabled() {
        MF_STRING | MF_CHECKED
    } else {
        MF_STRING
    };
    let _ = AppendMenuW(menu, boot_flags, ID_TRAY_BOOT, w!("Start on Windows Boot"));
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
    let _ = AppendMenuW(menu, MF_STRING, ID_TRAY_QUIT, w!("Quit"));

    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    let _ = SetForegroundWindow(hwnd);
    let _ = TrackPopupMenu(menu, TPM_LEFTALIGN | TPM_BOTTOMALIGN, pt.x, pt.y, 0, hwnd, None);
    let _ = DestroyMenu(menu);
}

unsafe fn open_qr_modal(ctx: &TrayContext) {
    trigger_adb_reverse_debounced(ctx.port);
    if ctx.security.active_pin_remaining_secs().is_none() {
        let _ = ctx.security.start_pairing_window();
    }
    {
        let guard = ctx.qr_hwnd.lock().unwrap();
        if let Some(existing) = *guard {
            if IsWindow(existing).as_bool() {
                let _ = ShowWindow(existing, SW_RESTORE);
                let _ = SetForegroundWindow(existing);
                let _ = InvalidateRect(existing, None, true);
                return;
            }
        }
    }
    let hinst = GetModuleHandleW(None).unwrap_or_default();
    let qr_win = CreateWindowExW(
        Default::default(),
        w!("EmanQrModalClass"),
        w!("eman — Pair New Device"),
        WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_VISIBLE,
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        380,
        490,
        ctx.tray_hwnd,
        None,
        hinst,
        None,
    )
    .unwrap();
    *ctx.qr_hwnd.lock().unwrap() = Some(qr_win);

    let _ = CreateWindowExW(
        Default::default(),
        w!("BUTTON"),
        w!("Regenerate PIN & QR"),
        WS_CHILD | WS_VISIBLE | windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(BS_PUSHBUTTON as u32),
        90,
        405,
        180,
        32,
        qr_win,
        windows::Win32::UI::WindowsAndMessaging::HMENU(ID_BTN_REGEN as *mut _),
        hinst,
        None,
    );

    windows::Win32::UI::WindowsAndMessaging::SetTimer(qr_win, TIMER_QR_TICK, 1000, None);
    let _ = ShowWindow(qr_win, SW_SHOW);
    let _ = SetForegroundWindow(qr_win);
}

unsafe extern "system" fn qr_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_TIMER => {
            let _ = InvalidateRect(hwnd, None, true);
            LRESULT(0)
        }
        WM_COMMAND => {
            if (wparam.0 & 0xFFFF) == ID_BTN_REGEN {
                if let Some(ctx) = TRAY_CTX.get() {
                    let _ = ctx.security.start_pairing_window();
                    let _ = InvalidateRect(hwnd, None, true);
                }
            }
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            if let Some(ctx) = TRAY_CTX.get() {
                if let Some((pin, rem)) = ctx.security.active_pin_remaining_secs() {
                    if let Ok(json) = ctx.security.qr_payload_json(ctx.port, &pin) {
                        if let Ok(code) = QrCode::new(json.as_bytes()) {
                            let w = code.width();
                            let cell = (240 / w.max(1)) as i32;
                            let qr_px = cell * w as i32;
                            let ox = (344 - qr_px) / 2;
                            let oy = 20;
                            let white = CreateSolidBrush(COLORREF(0x00FFFFFF));
                            let black = CreateSolidBrush(COLORREF(0x00000000));
                            let pad_rc = RECT {
                                left: ox - 10,
                                top: oy - 10,
                                right: ox + qr_px + 10,
                                bottom: oy + qr_px + 10,
                            };
                            FillRect(hdc, &pad_rc, white);
                            for y in 0..w {
                                for x in 0..w {
                                    if code[(x, y)] == Color::Dark {
                                        let rc = RECT {
                                            left: ox + (x as i32) * cell,
                                            top: oy + (y as i32) * cell,
                                            right: ox + ((x + 1) as i32) * cell,
                                            bottom: oy + ((y + 1) as i32) * cell,
                                        };
                                        FillRect(hdc, &rc, black);
                                    }
                                }
                            }
                            let _ = DeleteObject(white);
                            let _ = DeleteObject(black);
                        }
                    }

                    SetBkMode(hdc, TRANSPARENT);
                    SetTextColor(hdc, COLORREF(0x00FFFFFF));
                    let font = CreateFontW(
                        34, 0, 0, 0, 700, 0, 0, 0, 0, 0, 0, 0, 0, w!("Consolas"),
                    );
                    let old_f = SelectObject(hdc, font);
                    let mut pin_rc = RECT { left: 0, top: 280, right: 344, bottom: 325 };
                    let mut pin_w: Vec<u16> = format!("PIN: {pin}").encode_utf16().collect();
                    DrawTextW(hdc, &mut pin_w, &mut pin_rc, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
                    SelectObject(hdc, old_f);
                    let _ = DeleteObject(font);

                    SetTextColor(hdc, COLORREF(0x00FF840A));
                    let mut rem_rc = RECT { left: 0, top: 325, right: 364, bottom: 355 };
                    let mut rem_w: Vec<u16> = format!("Expires in {rem}s").encode_utf16().collect();
                    DrawTextW(hdc, &mut rem_w, &mut rem_rc, DT_CENTER | DT_VCENTER | DT_SINGLELINE);

                    let sc = eman_proto::safety_code(&ctx.security.cert_sha256);
                    SetTextColor(hdc, COLORREF(0x0058D130));
                    let mut sc_rc = RECT { left: 0, top: 358, right: 364, bottom: 392 };
                    let mut sc_w: Vec<u16> = format!("Safety Code: {sc}").encode_utf16().collect();
                    DrawTextW(hdc, &mut sc_w, &mut sc_rc, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
                } else {
                    SetBkMode(hdc, TRANSPARENT);
                    SetTextColor(hdc, COLORREF(0x00303BFF));
                    let mut exp_rc = RECT { left: 0, top: 160, right: 344, bottom: 200 };
                    let mut exp_w: Vec<u16> = "PIN Expired — Click Regenerate".encode_utf16().collect();
                    DrawTextW(hdc, &mut exp_w, &mut exp_rc, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
                }
            }
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_DESTROY => {
            let _ = windows::Win32::UI::WindowsAndMessaging::KillTimer(hwnd, TIMER_QR_TICK);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn create_solid_icon(argb: u32) -> HICON {
    let pixels = [argb; 16 * 16];
    let mask = [0u32; 16];
    let hbm_color = CreateBitmap(16, 16, 1, 32, Some(pixels.as_ptr() as *const _));
    let hbm_mask = CreateBitmap(16, 16, 1, 1, Some(mask.as_ptr() as *const _));
    let ii = ICONINFO {
        fIcon: true.into(),
        xHotspot: 0,
        yHotspot: 0,
        hbmMask: hbm_mask,
        hbmColor: hbm_color,
    };
    let icon = CreateIconIndirect(&ii).unwrap_or_default();
    let _ = DeleteObject(hbm_color);
    let _ = DeleteObject(hbm_mask);
    icon
}

fn copy_wide(s: &str, dst: &mut [u16]) {
    let mut i = 0;
    for u in s.encode_utf16() {
        if i + 1 >= dst.len() {
            break;
        }
        dst[i] = u;
        i += 1;
    }
    if !dst.is_empty() {
        dst[i] = 0;
    }
}

fn is_autostart_enabled() -> bool {
    unsafe {
        let mut hkey = HKEY::default();
        let sub = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
        if RegOpenKeyExW(HKEY_CURRENT_USER, sub, 0, KEY_READ, &mut hkey).is_err() {
            return false;
        }
        let res = RegQueryValueExW(hkey, w!("EmanHost"), None, None, None, None).is_ok();
        let _ = RegCloseKey(hkey);
        res
    }
}

fn toggle_autostart() {
    unsafe {
        let mut hkey = HKEY::default();
        let sub = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
        if RegOpenKeyExW(HKEY_CURRENT_USER, sub, 0, KEY_WRITE | KEY_READ, &mut hkey).is_err() {
            return;
        }
        if RegQueryValueExW(hkey, w!("EmanHost"), None, None, None, None).is_ok() {
            let _ = RegDeleteValueW(hkey, w!("EmanHost"));
        } else if let Ok(exe) = std::env::current_exe() {
            let val: Vec<u16> = format!("\"{}\"", exe.display())
                .encode_utf16()
                .chain(Some(0))
                .collect();
            let bytes = std::slice::from_raw_parts(val.as_ptr() as *const u8, val.len() * 2);
            let _ = RegSetValueExW(hkey, w!("EmanHost"), 0, REG_SZ, Some(bytes));
        }
        let _ = RegCloseKey(hkey);
    }
}
