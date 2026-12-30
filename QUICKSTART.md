# Project `eman` v1.0.0 — Quick Start Guide

Control your Windows 10/11 PC or Apple Silicon Mac from your Android phone with hardware-accelerated H.264 video and end-to-end TLS 1.3 encryption.

---

## Mode 1 — USB Direct (Fastest, Zero Wi-Fi)
1. Enable **USB Debugging** on your Android phone and plug it into your PC via USB.
2. Run `scripts\run-usb-test.ps1` (installs the app, sets up `adb reverse tcp:7420 tcp:7420`, and launches `eman-host.exe`).
3. Open **eman** on your phone and tap the blue **USB Direct Ready** banner to pair or connect.

## Mode 2 — Home Wi-Fi (Wireless QR Pairing)
1. Launch `eman-host.exe` on Windows (or `EmanHost.app` on macOS).
2. Click the **eman** icon in your System Tray (Windows) or Menu Bar (Mac) and select **Pair New Device (QR + PIN)...**.
3. Open **eman** on your phone, tap **Scan QR**, and point your camera at the QR code on your computer screen. Your phone will automatically discover your computer on Wi-Fi from then on.

## Mode 3 — Anywhere Over the Internet (Tailscale)
1. Install **Tailscale** on both your computer and your Android phone, signed into the same account.
2. Scan the QR code once (it automatically includes your Tailscale `100.x.y.z` IP) or use **Manual Pair** with your computer's Tailscale IP, port `7420`, the certificate fingerprint, and the 6-digit PIN.

---

## Safety & Controls Cheat Sheet
- **Precision Trackpad (Default):** Slide 1 finger to move, tap to left-click, 2-finger tap to right-click, 2-finger drag to scroll, pinch to zoom up to 400%, or double-tap-and-drag to select/move windows.
- **Direct Touch Mode:** Tap the **HUD** pill and switch to **Touch** to tap directly on buttons (long-press 450 ms for right-click).
- **Modifier Bar & Clipboard:** Tap **Keys** in the HUD for sticky `Ctrl`, `Alt`, `Win`/`Cmd ⌘`, `Shift`, arrow keys, `Copy`/`Paste`, and two-way clipboard sync.
- **Emergency Kill-Switch:** Press **`Ctrl + Alt + Pause`** on your PC keyboard (or click **Disconnect Now** in the Tray/Menu Bar) to sever the connection and release all held keys in under a millisecond.
