# Harness-1.2 - By shree

**Harness-1.2** (codename `eman`) is a lightweight, hardware-accelerated, bidirectional **PC / Mac ↔ Android** remote desktop and screen-mirroring system built in **Rust** and **Native Kotlin (Jetpack Compose)**. It brings sub-second USB/Wi-Fi pairing, 60 FPS adaptive hardware H.264 streaming, and Apple-style desktop-to-phone mirroring to Windows, macOS, and Android—without Electron, cloud relays, or heavy background bloat.

---

## One-Command Download & Launch

### Windows 10 / 11 (`x64`) — Main Host Program
Downloads the latest release, extracts `eman-host.exe` to your Desktop, and launches the tray host in one PowerShell command:

```powershell
irm https://github.com/shreedisale456-prog/Harness-1.2-By-shree/releases/latest/download/eman-host-windows-x64-v2.0.1.zip -OutFile "$env:TEMP\eman-host.zip"; Expand-Archive "$env:TEMP\eman-host.zip" "$env:USERPROFILE\Desktop\eman-host" -Force; Start-Process "$env:USERPROFILE\Desktop\eman-host\eman-host.exe"
```

### Android Client (`APK`, Android 8.0+ / API 26+)
Download and install via `adb` in one command (or download `eman-android-v2.0.1-release.apk` directly from [Releases](https://github.com/shreedisale456-prog/Harness-1.2-By-shree/releases/latest)):

```bash
curl -LO https://github.com/shreedisale456-prog/Harness-1.2-By-shree/releases/latest/download/eman-android-v2.0.1-release.apk && adb install -r eman-android-v2.0.1-release.apk
```

### macOS (`Apple Silicon arm64`)
```bash
curl -L https://github.com/shreedisale456-prog/Harness-1.2-By-shree/releases/latest/download/eman-host-macos-arm64-v2.0.1.tar.gz | tar -xz -C ~/Desktop && open ~/Desktop/EmanHost.app
```

---

## Detailed Summary

Modern remote desktop tools are often either too heavy (CPU-encoding WebRTC/Electron wrappers that peg dual-core laptops) or locked into a single ecosystem. **Harness-1.2** solves both problems with a bare-metal native pipeline:

- **Bidirectional Control & Mirroring:**
  - **Android → PC/Mac:** Stream your Windows or macOS desktop to your phone at up to **60 FPS** with hardware H.264 encoding, touch/trackpad mouse injection, keyboard/text input, multi-monitor switching, and clipboard sync.
  - **PC/Mac → Android (Phone Mirroring):** Mirror your Android screen into a floating desktop window and control your phone directly with your desktop mouse and keyboard.
- **Sub-Second Connection (`v2.0.1`):**
  - Single-socket TLS 1.3 handshake (`PairRequest → PairResponse → AuthRequest → AuthResponse → Hello → ServerInfo`).
  - Pre-warmed `SSLContext` certificate-pinning cache (`TlsPinning`).
  - Tiered parallel **"Happy Eyeballs"** connection racer (`FastConnect`: `250 ms` USB loopback, `600 ms` parallel LAN, `150 ms`-staggered Tailscale).
  - Event-driven `adb reverse` setup on host startup, QR modal open, and Windows USB plug-in (`WM_DEVICECHANGE`).
- **Zero-Drop 60 FPS Adaptive Streaming:**
  - Wall-clock two-stage `AdaptiveFpsController` holds **60 FPS** during a `2000 ms` activity grace window and steps down to a **15 FPS** idle floor (preventing sluggish 3 FPS stalls).
  - Max-2 `FrameDropQueue` drops stale frames under backpressure and immediately requests an IDR keyframe.

---

## How It Is Made

### 1. Rust Host Workspace (`host/`)
- **`eman-proto`:** Zero-OS-dependency Big-Endian binary wire protocol (`EM` magic header, v1, 8 MB payload cap, `TCP_NODELAY`) covering video frames, input events, clipboard sync, pairing, and monitor switching.
- **`eman-core`:** Shared cross-platform traits (`ScreenCapturer`, `VideoEncoder`, `InputInjector`, `HostService`, `MirrorViewer`), `AdaptiveFpsController`, `FrameDropQueue`, and SHA-256 `ClipboardAntiEcho`.
- **`eman-win`:** Windows 10/11 native pipeline using **DXGI Desktop Duplication** (with hardware cursor tracking), **D3D11** GPU `BGRA → NV12` conversion, **MediaFoundation Hardware H.264 Async MFT** (`ICodecAPI` low-latency mode, zero B-frames, inline Annex-B `SPS/PPS` on every IDR), Win32 `SendInput` with per-monitor DPI awareness and automatic modifier release on disconnect, and a Win32 system-tray QR/PIN UI.
- **`eman-mac`:** Apple Silicon macOS host implementation using **VideoToolbox** hardware H.264, `AVCC ↔ Annex-B` translation, and `CoreGraphics` display/input mapping.
- **`eman-host`:** Lightweight host binary (`eman-host.exe` / `EmanHost.app`) with built-in `--bench-lifecycle`, `--bench-soak`, and `--bench-mirror-decode` verification harnesses.

### 2. Native Android Client (`android/`)
- Built in **Kotlin + Jetpack Compose** (`minSdk 26`, `targetSdk 35`) with a dark studio UI.
- Hardware **`MediaCodec` (`video/avc`)** low-latency decoding directly into a `TextureView`.
- **`MediaProjection` + `AccessibilityService`** for Phone-to-PC screen mirroring and remote touch/key/text injection.
- **CameraX + ML Kit** QR code pairing + 6-digit PIN verification over pinned TLS 1.3 (`SHA-256` certificate fingerprint).

### 3. Security Model
- **Peer-to-Peer Pinned TLS 1.3:** Self-signed X.509 certificate pinned via `SHA-256` fingerprint during QR or manual PIN pairing.
- **Automatic Kill-Switch:** Disconnecting immediately releases all held modifier keys (`Ctrl`, `Alt`, `Shift`, `Win`) and tears down capture/encode handles cleanly.

---

## Inspiration

**Harness-1.2** was inspired by **Apple Continuity / iPhone Mirroring** (macOS ↔ iPhone seamless bidirectional mirroring and control) and engineered by **Shree** to bring that same instant, fluid, hardware-accelerated experience to **Windows, macOS, and Android**—specifically tuned and verified to run effortlessly on modest hardware (tested on an Intel Core i3-6100, Intel HD Graphics 530, 8 GB RAM at ~1% idle CPU and ~102 MB RAM).

---

## Best Use Cases

- **Desk-Free PC/Mac Control:** Control your desktop from your Android phone over USB (`adb reverse`), local Wi-Fi, or Tailscale at 60 FPS.
- **Phone Mirroring on Desktop:** Reply to messages, test mobile apps, or present your Android screen directly in a floating desktop window with mouse and keyboard support.
- **Low-Resource Workstation Access:** Remotely operate older or dual-core Windows machines without CPU encoding bottlenecks.
- **Cross-Device Workflow:** Instant bidirectional clipboard sync and multi-monitor switching between desktop and mobile.

---

## Who Is It For?

- **Developers & Indie Builders** testing Android/desktop apps side-by-side or needing fast, zero-cloud device mirroring.
- **Power Users & Creators** who want Apple-style Continuity between **Windows/Mac and Android**.
- **Privacy-First & Low-Spec Hardware Users** who want direct, encrypted peer-to-peer streaming with zero third-party relay servers or heavy background services.
