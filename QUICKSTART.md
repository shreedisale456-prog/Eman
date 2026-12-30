# Project `eman` v2.0.0 — Quickstart Guide (Two-Way PC/Mac <-> Android)

`eman` is a native, hardware-accelerated, end-to-end encrypted (TLS 1.3) bidirectional remote desktop and phone-mirroring suite for **Windows 10/11**, **macOS Apple Silicon**, and **Android 8–15**.

---

## 1. First-Time Pairing (Zero Hex Typing)
1. **Launch `eman-host`** on your PC (`eman-host.exe`) or Mac (`EmanHost.app`).
   - On first run with no paired devices, `eman-host` opens a crisp dark pairing window showing a **QR Code**, a **6-digit PIN**, and a **6-character Safety Code** (e.g., `72CF-58`).
   - You can also reopen pairing anytime from the System Tray / Menu Bar -> **Pair New Device (QR + PIN)...**
2. **Pair from your Android phone (`eman` app):**
   - **USB Direct (Fastest):** Plug in via USB (`adb reverse tcp:7420 tcp:7420`), tap **Pair USB**, and enter the **6-digit PIN** only.
   - **Wi-Fi QR Scan:** Tap **Scan QR** and point your camera at the PC/Mac QR window.
   - **Manual / Tailscale IP:** Tap **Manual Pair**, enter the host IP, verify the **6-char Safety Code**, and enter the **6-digit PIN**.

---

## 2. Mode A — Control Your PC/Mac From Your Phone
Tap **Control PC** on any paired device card (or **Control PC** in the USB Direct banner):
- **Trackpad Mode (Default):** 1-finger drag moves cursor, tap = Left-Click, 2-finger tap = Right-Click, 2-finger drag = Scroll, **Pinch-to-Zoom** up to `400%` with 1-finger pan.
- **Direct Touch Mode:** Toggle via the floating HUD pill for direct screen-space tapping.
- **Modifier Bar & Keyboard:** Toggle `Ctrl`, `Alt`, `Shift`, `Win`/`Cmd ⌘` (single-tap sticky or double-tap locked), or open the soft keyboard.
- **Monitor Switcher:** Switch live between connected displays (`Monitor 1`, `Monitor 2`, ...).
- **Two-Way Clipboard:** Copying text on PC/Mac or Android syncs automatically (64 KB cap, SHA-256 anti-echo).

---

## 3. Mode B — Mirror & Control Your Android Phone on Your PC/Mac (iPhone-Mirroring Style)
Tap **Mirror Phone** on any paired device card (or in the USB Direct banner):
1. **Accept Android's Screen-Share Prompt** (`MediaProjection`). A dark floating Phone Mirror Window opens automatically on your Windows PC or Mac — auto-sized to your desktop and auto-rotating cleanly between Portrait and Landscape.
2. **Enable Wireless Control (1-Minute One-Time Setup):**
   - Tap **Enable Wireless Control** on the Android Mirror card to open Accessibility Settings and enable **eman**.
   - **Android 15 Tip:** If Android blocks the toggle as a restricted setting, open **Settings -> Apps -> eman -> 3-dot menu (top-right) -> Allow restricted settings**, then return to Accessibility and enable **eman**.
   - *Bonus USB Auto-Boost:* When connected over USB before Accessibility is enabled, `eman` automatically routes taps, swipes, and typing over `adb` so control works immediately!
3. **PC/Mac Controls in the Floating Mirror Window:**
   - **Left-Click / Drag:** Tap, long-press, or swipe on your phone screen.
   - **Mouse Wheel / Trackpad Scroll:** Smooth vertical scrolling.
   - **Right-Click or `Esc`:** Instant Android **Back**.
   - **PC/Mac Keyboard:** Type directly into focused phone text fields (`Backspace`, `Enter`, `Delete`, `Tab`, `Arrows`, `Home`, `End`, `Ctrl+A/C/X` or `Cmd+A/C/X`).
   - **Paste (`Ctrl+V` / `Cmd+V`):** Automatically flushes your PC/Mac clipboard to your phone and pastes immediately.
   - **Bottom Nav Bar:** Click **`<`** (Back), **`O`** (Home), **`[]`** (Recents), or red **`X`** (Disconnect).

---

## 4. Safety & Instant Kill-Switch
- **Active Indicator:** The PC System Tray / Mac Menu Bar icon turns **Electric Blue (`#0A84FF`)** whenever a Forward or Reverse session is active.
- **Instant Kill-Switch:** Press **`Ctrl + Alt + Pause`** on Windows (or click **Disconnect Now** in the Tray / Menu Bar, or **`X`** on the Mirror Window) to sever the TLS 1.3 session and release all hardware/memory resources in `< 100 ms`.
