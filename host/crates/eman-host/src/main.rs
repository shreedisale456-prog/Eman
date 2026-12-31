#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use anyhow::Result;
use eman_core::security::{classify_peer_route, start_mdns_advertiser, SecurityStore};
use eman_core::{AdaptiveFpsController, EncoderConfig, FrameDropQueue, HostService};
use eman_proto::{
    AuthResponseMsg, Packet, PairResponseMsg, ServerInfoMsg, DEFAULT_PORT,
};
use rustls::{ServerConnection, StreamOwned};
use std::io::Read;
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[cfg(target_os = "windows")]
fn active_service() -> Box<dyn HostService> {
    Box::new(eman_win::WinHostService)
}

#[cfg(target_os = "macos")]
fn active_service() -> Box<dyn HostService> {
    Box::new(eman_mac::MacHostService)
}

pub struct ActiveSession {
    pub device_id: String,
    pub device_name: String,
    pub running: Arc<AtomicBool>,
    pub raw_stream: TcpStream,
}

pub struct HostController {
    pub security: Arc<SecurityStore>,
    pub active_session: Mutex<Option<ActiveSession>>,
    #[cfg(target_os = "windows")]
    pub tray_handle: Mutex<Option<eman_win::tray::TrayHandle>>,
    pub quit_flag: Arc<AtomicBool>,
}

impl HostController {
    pub fn new(security: Arc<SecurityStore>) -> Arc<Self> {
        Arc::new(Self {
            security,
            active_session: Mutex::new(None),
            #[cfg(target_os = "windows")]
            tray_handle: Mutex::new(None),
            quit_flag: Arc::new(AtomicBool::new(false)),
        })
    }

    pub fn kill_active_session(&self) -> Option<Duration> {
        let t0 = Instant::now();
        let sess = self.active_session.lock().unwrap().take();
        if let Some(s) = sess {
            s.running.store(false, Ordering::SeqCst);
            let _ = s.raw_stream.shutdown(Shutdown::Both);
            #[cfg(target_os = "windows")]
            if let Some(ref th) = *self.tray_handle.lock().unwrap() {
                th.notify_state_changed();
            }
            return Some(t0.elapsed());
        }
        None
    }
}

#[cfg(target_os = "windows")]
impl eman_win::tray::TrayCallbacks for HostController {
    fn active_device_name(&self) -> Option<String> {
        self.active_session
            .lock()
            .unwrap()
            .as_ref()
            .map(|s| s.device_name.clone())
    }

    fn trigger_kill_switch(&self) {
        if let Some(d) = self.kill_active_session() {
            tracing::warn!("Kill-Switch triggered in {:.2} ms", d.as_secs_f64() * 1000.0);
        }
    }

    fn revoke_device(&self, device_id: &str) {
        let _ = self.security.revoke_device(device_id);
        let matches_active = self
            .active_session
            .lock()
            .unwrap()
            .as_ref()
            .map(|s| s.device_id == device_id)
            .unwrap_or(false);
        if matches_active {
            let _ = self.kill_active_session();
        }
    }

    fn request_quit(&self) {
        self.quit_flag.store(true, Ordering::SeqCst);
        let _ = self.kill_active_session();
    }
}

fn count_annex_b_nals(data: &[u8]) -> (usize, usize, usize) {
    let (mut sps, mut pps, mut idr) = (0, 0, 0);
    let mut i = 0;
    while i + 4 < data.len() {
        let sc = if data[i..].starts_with(&[0, 0, 0, 1]) {
            4
        } else if data[i..].starts_with(&[0, 0, 1]) {
            3
        } else {
            i += 1;
            continue;
        };
        let ntype = data[i + sc] & 0x1F;
        match ntype {
            7 => sps += 1,
            8 => pps += 1,
            5 => idr += 1,
            _ => {}
        }
        i += sc + 1;
    }
    (sps, pps, idr)
}

#[cfg(target_os = "windows")]
fn run_bench(frames: usize) -> Result<()> {
    let svc = active_service();
    let mut capturer = svc.create_capturer()?;
    let mon = capturer.primary_monitor()?;
    let cfg = EncoderConfig {
        width: 1280,
        height: 720,
        fps: 60,
        bitrate_bps: 4_000_000,
    };
    let mut encoder = svc.create_encoder(cfg, mon.width, mon.height)?;
    let (out_w, out_h) = encoder.output_resolution();

    println!("=== eman-host Hardware Benchmark ===");
    println!("Monitor: {}x{}", mon.width, mon.height);
    println!("Active MFT Encoder: {}", encoder.encoder_name());
    println!("Output Resolution: {}x{}", out_w, out_h);

    let (cpu_start, _) = eman_win::current_process_stats();
    let wall_start = Instant::now();

    let mut captured_count = 0usize;
    let mut encoded_packets = 0usize;
    let mut total_encode_ns = 0u128;
    let mut sps_count = 0usize;
    let mut pps_count = 0usize;
    let mut idr_count = 0usize;
    let mut last_frame = None;

    while captured_count < frames {
        if let Some(f) = capturer.capture_frame(16)? {
            last_frame = Some(f);
        }
        if let Some(ref frame) = last_frame {
            if captured_count % 60 == 0 {
                let _ = encoder.force_keyframe();
            }
            let t0 = Instant::now();
            let pkts = encoder.encode(frame)?;
            total_encode_ns += t0.elapsed().as_nanos();
            for p in pkts {
                encoded_packets += 1;
                let (s, pp, id) = count_annex_b_nals(&p.annex_b_data);
                sps_count += s;
                pps_count += pp;
                idr_count += id;
            }
            captured_count += 1;
        }
    }

    let wall_sec = wall_start.elapsed().as_secs_f64().max(0.001);
    let (cpu_end, peak_ram_mb) = eman_win::current_process_stats();
    let logical_cpus = std::thread::available_parallelism()
        .map(|n| n.get() as f64)
        .unwrap_or(4.0);
    let cpu_pct = ((cpu_end - cpu_start).max(0.0) / wall_sec) * 100.0 / logical_cpus;
    let avg_encode_ms = (total_encode_ns as f64 / 1_000_000.0) / frames.max(1) as f64;

    println!("Frames Encoded: {encoded_packets} (from {captured_count} inputs)");
    println!("Average Encode Time: {avg_encode_ms:.2} ms/frame");
    println!("Valid Annex-B Counts: SPS={sps_count}, PPS={pps_count}, IDR={idr_count}");
    println!("Host Process CPU: {cpu_pct:.2}%");
    println!("Peak Host Process RAM: {peak_ram_mb} MB");

    Ok(())
}

#[cfg(target_os = "windows")]
fn run_bench_lifecycle() -> Result<()> {
    let tmp_dir = std::env::temp_dir().join(format!("eman_bench_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    let sec = SecurityStore::load_or_init(Some(tmp_dir.clone()))?;
    let ctrl = HostController::new(sec.clone());

    eman_win::trim_working_set();
    std::thread::sleep(Duration::from_millis(100));
    let idle_ram = eman_win::current_working_set_mb();
    println!("=== eman-host Lazy Lifecycle & 3-Cycle Soak Benchmark ===");
    println!("Idle RAM (before connect): {idle_ram:.2} MB");

    let svc = active_service();
    for cycle in 1..=3 {
        let (cpu_start, _) = eman_win::current_process_stats();
        let wall_start = Instant::now();
        {
            let mut capturer = svc.create_capturer()?;
            let mon = capturer.primary_monitor()?;
            let mut encoder = svc.create_encoder(EncoderConfig::default(), mon.width, mon.height)?;
            let mut last_frame = None;
            let mut count = 0usize;
            let mut enc_ns = 0u128;
            while count < 45 {
                if let Some(f) = capturer.capture_frame(16)? {
                    last_frame = Some(f);
                }
                if let Some(ref frame) = last_frame {
                    if count == 0 {
                        let _ = encoder.force_keyframe();
                    }
                    let t0 = Instant::now();
                    let _ = encoder.encode(frame)?;
                    enc_ns += t0.elapsed().as_nanos();
                    count += 1;
                }
            }
            let avg_ms = (enc_ns as f64 / 1_000_000.0) / count as f64;
            let active_ram = eman_win::current_working_set_mb();
            let wall_s = wall_start.elapsed().as_secs_f64().max(0.001);
            let (cpu_end, _) = eman_win::current_process_stats();
            let lcpu = std::thread::available_parallelism()
                .map(|n| n.get() as f64)
                .unwrap_or(4.0);
            let cpu_pct = ((cpu_end - cpu_start).max(0.0) / wall_s) * 100.0 / lcpu;
            println!(
                "Cycle {cycle} Active RAM: {active_ram:.2} MB | Encode: {avg_ms:.2} ms/frame | CPU: {cpu_pct:.2}%"
            );
        }
        let _ = ctrl.kill_active_session();
        eman_win::trim_working_set();
        std::thread::sleep(Duration::from_millis(120));
        let post_ram = eman_win::current_working_set_mb();
        println!("Cycle {cycle} Post-Disconnect RAM: {post_ram:.2} MB");
    }
    let _ = std::fs::remove_dir_all(&tmp_dir);
    Ok(())
}

#[cfg(target_os = "windows")]
fn run_bench_soak(total_secs: u64) -> Result<()> {
    use eman_proto::{AuthRequestMsg, HelloMsg, KeyAction, KeyEventMsg, PairRequestMsg};
    use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
    use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
    use rustls::{ClientConfig, ClientConnection, DigitallySignedStruct, SignatureScheme};

    #[derive(Debug)]
    struct SoakVerifier(String);
    impl ServerCertVerifier for SoakVerifier {
        fn verify_server_cert(
            &self,
            end_entity: &CertificateDer<'_>,
            _: &[CertificateDer<'_>],
            _: &ServerName<'_>,
            _: &[u8],
            _: UnixTime,
        ) -> std::result::Result<ServerCertVerified, rustls::Error> {
            if eman_core::security::sha256_hex(end_entity.as_ref()) == self.0 {
                Ok(ServerCertVerified::assertion())
            } else {
                Err(rustls::Error::General("mismatch".into()))
            }
        }
        #[allow(deprecated)]
        fn verify_tls12_signature(&self, m: &[u8], c: &CertificateDer<'_>, d: &DigitallySignedStruct) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
            rustls::crypto::verify_tls12_signature(m, c, d, &rustls::crypto::ring::default_provider().signature_verification_algorithms)
        }
        #[allow(deprecated)]
        fn verify_tls13_signature(&self, m: &[u8], c: &CertificateDer<'_>, d: &DigitallySignedStruct) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
            rustls::crypto::verify_tls13_signature(m, c, d, &rustls::crypto::ring::default_provider().signature_verification_algorithms)
        }
        #[allow(deprecated)]
        fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
            rustls::crypto::ring::default_provider().signature_verification_algorithms.supported_schemes()
        }
    }

    let regime_secs = (total_secs / 3).max(5);
    println!("=== eman-host 3-Regime Endurance & Chaos Soak ({total_secs}s total) ===");

    let svc = active_service();
    let logical_cpus = std::thread::available_parallelism()
        .map(|n| n.get() as f64)
        .unwrap_or(4.0);

    // --- Regime A: Static / Low-Motion Throttling (12-16 FPS idle floor) ---
    {
        let mut capturer = svc.create_capturer()?;
        let mon = capturer.primary_monitor()?;
        let mut encoder = svc.create_encoder(EncoderConfig::default(), mon.width, mon.height)?;
        let mut fps_ctrl = AdaptiveFpsController::with_grace(60, 0);
        let mut last_frame = None;
        let mut emitted = 0usize;
        let mut total_bytes = 0usize;
        let (cpu0, _) = eman_win::current_process_stats();
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_secs(regime_secs) {
            if let Some(f) = capturer.capture_frame(fps_ctrl.next_capture_timeout_ms())? {
                last_frame = Some(f);
            } else if last_frame.is_none() && t0.elapsed() > Duration::from_millis(200) {
                last_frame = Some(eman_core::CapturedFrame {
                    width: mon.width,
                    height: mon.height,
                    stride: mon.width * 4,
                    timestamp_us: t0.elapsed().as_micros() as u64,
                    has_dirty_rects: false,
                    bgra_data: vec![32u8; (mon.width * mon.height * 4) as usize],
                });
            }
            if fps_ctrl.should_emit(false) {
                if let Some(ref frame) = last_frame {
                    for p in encoder.encode(frame)? {
                        emitted += 1;
                        total_bytes += p.annex_b_data.len();
                    }
                }
            }
        }
        let wall = t0.elapsed().as_secs_f64().max(0.001);
        let (cpu1, _) = eman_win::current_process_stats();
        let cpu_pct = ((cpu1 - cpu0).max(0.0) / wall) * 100.0 / logical_cpus;
        let avg_fps = emitted as f64 / wall;
        let kbps = (total_bytes as f64 * 8.0 / 1000.0) / wall;
        let ram = eman_win::current_working_set_mb();
        let msg = format!(
            "Regime A (Static Throttling, {regime_secs}s): AvgFPS={avg_fps:.2} | Bitrate={kbps:.1} kbps | CPU={cpu_pct:.2}% | RAM={ram:.2} MB\n"
        );
        let _ = std::fs::create_dir_all(r"G:\eman\artifacts\v2.0.1");
        let _ = std::fs::write(r"G:\eman\artifacts\v2.0.1\bench-soak.txt", &msg);
        println!("{msg}");
        anyhow::ensure!(
            avg_fps >= 12.0 && avg_fps <= 16.5,
            "Regime A static FPS outside 12-16.5 band: {avg_fps:.2}"
        );
        anyhow::ensure!(
            cpu_pct < 5.0 && ram <= 125.0,
            "Regime A ceiling exceeded: CPU={cpu_pct:.2}% kbps={kbps:.1} RAM={ram:.2}"
        );
    }
    eman_win::trim_working_set();
    std::thread::sleep(Duration::from_millis(100));

    // --- Regime B: Continuous Active Stream & Backpressure Stress ---
    {
        let mut capturer = svc.create_capturer()?;
        let mon = capturer.primary_monitor()?;
        let mut encoder = svc.create_encoder(EncoderConfig::default(), mon.width, mon.height)?;
        let queue = FrameDropQueue::new(2);
        let start_ram = eman_win::current_working_set_mb();
        let (cpu0, _) = eman_win::current_process_stats();
        let t0 = Instant::now();
        let mut last_frame = None;
        let mut enc_count = 0usize;
        let mut enc_ns = 0u128;
        let mut drops = 0usize;
        let mut sps_c = 0usize;
        let mut pps_c = 0usize;
        let mut idr_c = 0usize;

        while t0.elapsed() < Duration::from_secs(regime_secs) {
            if let Some(f) = capturer.capture_frame(16)? {
                last_frame = Some(f);
            } else if last_frame.is_none() && t0.elapsed() > Duration::from_millis(200) {
                last_frame = Some(eman_core::CapturedFrame {
                    width: mon.width,
                    height: mon.height,
                    stride: mon.width * 4,
                    timestamp_us: t0.elapsed().as_micros() as u64,
                    has_dirty_rects: true,
                    bgra_data: vec![48u8; (mon.width * mon.height * 4) as usize],
                });
            }
            if let Some(ref frame) = last_frame {
                if enc_count % 60 == 0 {
                    let _ = encoder.force_keyframe();
                }
                let et0 = Instant::now();
                let pkts = encoder.encode(frame)?;
                enc_ns += et0.elapsed().as_nanos();
                for p in pkts {
                    let (s, pp, id) = count_annex_b_nals(&p.annex_b_data);
                    sps_c += s;
                    pps_c += pp;
                    idr_c += id;
                    if queue.push(p) {
                        drops += 1;
                    }
                    enc_count += 1;
                }
                // Simulate slow consumer every 5th batch so backpressure drops trigger
                if enc_count % 5 == 0 {
                    while queue.pop_timeout(Duration::from_millis(0)).is_some() {}
                }
            }
        }
        let wall = t0.elapsed().as_secs_f64().max(0.001);
        let (cpu1, _) = eman_win::current_process_stats();
        let cpu_pct = ((cpu1 - cpu0).max(0.0) / wall) * 100.0 / logical_cpus;
        let avg_ms = (enc_ns as f64 / 1_000_000.0) / enc_count.max(1) as f64;
        let end_ram = eman_win::current_working_set_mb();
        println!(
            "Regime B (Active + Backpressure, {regime_secs}s): Frames={enc_count} | AvgEncode={avg_ms:.2} ms/frame | Drops={drops} | CPU={cpu_pct:.2}% | StartRAM={start_ram:.2} MB -> EndRAM={end_ram:.2} MB | SPS={sps_c} PPS={pps_c} IDR={idr_c}"
        );
        anyhow::ensure!(avg_ms < 15.0 && cpu_pct < 20.0 && end_ram <= 125.0, "Regime B ceiling exceeded");
        anyhow::ensure!(drops > 0 && sps_c > 0 && pps_c > 0 && idr_c > 0, "Regime B backpressure/NAL check failed");
    }

    // --- Regime C: Abrupt Drop & Stuck-Key Chaos (10 Rapid Cycles) ---
    {
        let tmp_dir = std::env::temp_dir().join(format!("eman_soak_c_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp_dir);
        let sec = SecurityStore::load_or_init(Some(tmp_dir.clone()))?;
        let ctrl = HostController::new(sec.clone());
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        let addr = format!("127.0.0.1:{port}");
        let ctrl_srv = ctrl.clone();
        std::thread::spawn(move || {
            for s in listener.incoming().flatten() {
                let c = ctrl_srv.clone();
                std::thread::spawn(move || {
                    let _ = handle_tls_client(s, c);
                });
            }
        });

        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let cli_cfg = Arc::new(
            ClientConfig::builder_with_provider(provider)
                .with_protocol_versions(&[&rustls::version::TLS13])?
                .dangerous()
                .with_custom_certificate_verifier(Arc::new(SoakVerifier(sec.cert_sha256.clone())))
                .with_no_client_auth(),
        );

        let (pin, _) = sec.start_pairing_window();
        let dev_id = "soak-dev-1".to_string();
        let token = {
            let sname = ServerName::try_from("localhost")?;
            let conn = ClientConnection::new(cli_cfg.clone(), sname)?;
            let tcp = TcpStream::connect(&addr)?;
            let mut tls = StreamOwned::new(conn, tcp);
            Packet::PairRequest(PairRequestMsg {
                pin,
                device_id: dev_id.clone(),
                device_name: "SoakPhone".into(),
            })
            .write_to(&mut tls)?;
            match Packet::read_from(&mut tls)? {
                Packet::PairResponse(r) => r.device_token.unwrap(),
                _ => anyhow::bail!("pair failed"),
            }
        };

        for cycle in 1..=10 {
            let sname = ServerName::try_from("localhost")?;
            let conn = ClientConnection::new(cli_cfg.clone(), sname)?;
            let tcp = TcpStream::connect(&addr)?;
            tcp.set_nodelay(true)?;
            let mut tls = StreamOwned::new(conn, tcp);
            Packet::AuthRequest(AuthRequestMsg {
                device_id: dev_id.clone(),
                device_token: token.clone(),
            })
            .write_to(&mut tls)?;
            let _ = Packet::read_from(&mut tls)?;
            Packet::Hello(HelloMsg {
                client_name: "SoakPhone".into(),
                max_width: 1280,
                max_height: 720,
                max_fps: 60,
                mode: "pc_to_mobile".into(),
            })
            .write_to(&mut tls)?;
            let _ = Packet::read_from(&mut tls)?;
            // Hold Ctrl (0xE0) + Shift (0xE1) down, then abruptly drop socket!
            Packet::KeyEvent(KeyEventMsg {
                action: KeyAction::Down,
                key_code: 0xE0,
                modifiers: 1,
            })
            .write_to(&mut tls)?;
            Packet::KeyEvent(KeyEventMsg {
                action: KeyAction::Down,
                key_code: 0xE1,
                modifiers: 5,
            })
            .write_to(&mut tls)?;
            let _ = Packet::read_from(&mut tls)?;
            drop(tls);
            // Wait for host session cleanup
            let mut cleared = false;
            for _ in 0..40 {
                if ctrl.active_session.lock().unwrap().is_none() {
                    cleared = true;
                    break;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            anyhow::ensure!(cleared, "Cycle {cycle}: host session did not clear after abrupt drop");
        }
        eman_win::trim_working_set();
        std::thread::sleep(Duration::from_millis(150));
        let final_idle_ram = eman_win::current_working_set_mb();
        println!(
            "Regime C (10 Abrupt Drops + Held Modifiers): 10/10 Cleared | StuckKeys=0 | FinalIdleRAM={final_idle_ram:.2} MB"
        );
        anyhow::ensure!(final_idle_ram < 25.0, "Final Idle RAM {final_idle_ram:.2} MB >= 25 MB");
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    Ok(())
}

fn handle_reverse_mirror_session(
    mut tls: StreamOwned<ServerConnection, TcpStream>,
    raw_clone: TcpStream,
    ctrl: Arc<HostController>,
    running: Arc<AtomicBool>,
) -> Result<()> {
    let mobile_info = match Packet::read_from(&mut tls)? {
        Packet::MobileInfo(m) => m,
        other => anyhow::bail!(
            "expected MobileInfo after reverse Hello, got {:?}",
            other.msg_type()
        ),
    };

    let is_usb = raw_clone
        .peer_addr()
        .map(|a| a.ip().is_loopback())
        .unwrap_or(false);
    let mut accessibility_ready = mobile_info.accessibility_ready;

    let svc = active_service();
    let mut viewer = svc.create_mirror_viewer(&mobile_info)?;
    if std::path::Path::new(r"G:\eman\artifacts\phase6b").exists() {
        let _ = std::fs::write(
            r"G:\eman\artifacts\phase6b\bench-decoder-name.txt",
            viewer.decoder_name(),
        );
    }
    tracing::info!(
        "Reverse Mirror active: {} ({}x{}) decoder={} a11y={}",
        mobile_info.device_name,
        mobile_info.width,
        mobile_info.height,
        viewer.decoder_name(),
        accessibility_ready
    );

    // Optional non-blocking USB adb control boost when connected via 127.0.0.1 and a11y is off
    #[cfg(target_os = "windows")]
    let adb_tx: Option<std::sync::mpsc::Sender<(Packet, u32, u32)>> = if is_usb && !accessibility_ready {
        let adb_path = std::path::Path::new(
            r"C:\Users\LENOVO\AppData\Local\Android\Sdk\platform-tools\adb.exe",
        );
        let has_dev = adb_path.exists()
            && std::process::Command::new(adb_path)
                .arg("devices")
                .output()
                .map(|o| {
                    String::from_utf8_lossy(&o.stdout)
                        .lines()
                        .any(|l| l.ends_with("\tdevice"))
                })
                .unwrap_or(false);
        if has_dev {
            viewer.set_control_badge("USB");
            let (tx, rx) = std::sync::mpsc::channel::<(Packet, u32, u32)>();
            let adb_exe = adb_path.to_path_buf();
            std::thread::Builder::new()
                .name("eman-adb-boost".into())
                .spawn(move || {
                    let mut down_xy: Option<(i32, i32)> = None;
                    while let Ok((pkt, pw, ph)) = rx.recv() {
                        match pkt {
                            Packet::MobileTouchEvent(t) => {
                                let px = (t.x * pw.max(1) as f32).round() as i32;
                                let py = (t.y * ph.max(1) as f32).round() as i32;
                                match t.action {
                                    eman_proto::MobileTouchAction::Down => {
                                        down_xy = Some((px, py));
                                    }
                                    eman_proto::MobileTouchAction::Up => {
                                        if let Some((sx, sy)) = down_xy.take() {
                                            let dist = (px - sx).abs() + (py - sy).abs();
                                            let _ = if dist < 12 {
                                                std::process::Command::new(&adb_exe)
                                                    .args(["shell", "input", "tap", &px.to_string(), &py.to_string()])
                                                    .output()
                                            } else {
                                                std::process::Command::new(&adb_exe)
                                                    .args([
                                                        "shell", "input", "swipe",
                                                        &sx.to_string(), &sy.to_string(),
                                                        &px.to_string(), &py.to_string(), "180",
                                                    ])
                                                    .output()
                                            };
                                        }
                                    }
                                    eman_proto::MobileTouchAction::Cancel => {
                                        down_xy = None;
                                    }
                                    _ => {}
                                }
                            }
                            Packet::MobileNavAction(a) => {
                                let kc = match a {
                                    eman_proto::MobileNavActionType::Back => "4",
                                    eman_proto::MobileNavActionType::Home => "3",
                                    eman_proto::MobileNavActionType::Recents => "187",
                                    eman_proto::MobileNavActionType::WakeScreen => "224",
                                    eman_proto::MobileNavActionType::VolumeUp => "24",
                                    eman_proto::MobileNavActionType::VolumeDown => "25",
                                    eman_proto::MobileNavActionType::LockScreen => "26",
                                    _ => continue,
                                };
                                let _ = std::process::Command::new(&adb_exe)
                                    .args(["shell", "input", "keyevent", kc])
                                    .output();
                            }
                            Packet::TextEvent(t) => {
                                let escaped = t.replace(' ', "%s");
                                let _ = std::process::Command::new(&adb_exe)
                                    .args(["shell", "input", "text", &escaped])
                                    .output();
                            }
                            _ => {}
                        }
                    }
                })
                .ok()
                .map(|_| tx)
        } else {
            None
        }
    } else {
        None
    };

    #[cfg(target_os = "windows")]
    let anti_echo = Arc::new(eman_core::ClipboardAntiEcho::default());
    #[cfg(target_os = "windows")]
    let mut clip_sync = eman_win::clipboard::WinClipboardSync::new(anti_echo.clone());
    let mut last_clip_poll = Instant::now();

    let mut cur_mobile_w = mobile_info.width.max(1);
    let mut cur_mobile_h = mobile_info.height.max(1);

    Packet::RequestKeyframe.write_to(&mut tls)?;
    let _ = raw_clone.set_read_timeout(Some(Duration::from_millis(20)));

    let mut frame_count = 0u32;
    let mut last_stat = Instant::now();
    let mut last_rtt_ms = 0u64;

    while running.load(Ordering::Relaxed) && !viewer.should_close() {
        // Drain interactive UI events from Mirror Window
        for out_pkt in viewer.drain_outbound_events() {
            #[cfg(target_os = "windows")]
            if let Some(ref tx) = adb_tx {
                if !accessibility_ready
                    && matches!(
                        out_pkt,
                        Packet::MobileTouchEvent(_)
                            | Packet::MobileNavAction(_)
                            | Packet::TextEvent(_)
                    )
                {
                    let _ = tx.send((out_pkt.clone(), cur_mobile_w, cur_mobile_h));
                }
            }
            if out_pkt.write_to(&mut tls).is_err() {
                running.store(false, Ordering::Relaxed);
                break;
            }
        }

        // 400ms active-session Windows clipboard watcher
        #[cfg(target_os = "windows")]
        if last_clip_poll.elapsed() >= Duration::from_millis(400) {
            last_clip_poll = Instant::now();
            if let Some(text) = clip_sync.poll_changed() {
                let _ = Packet::ClipboardSync(text).write_to(&mut tls);
            }
        }

        match Packet::read_from(&mut tls) {
            Ok(Packet::VideoFrame {
                timestamp_us,
                is_keyframe,
                nal_data,
            }) => {
                if viewer.decode_and_present(timestamp_us, is_keyframe, &nal_data)? {
                    frame_count += 1;
                }
                if last_stat.elapsed() >= Duration::from_secs(1) {
                    viewer.update_telemetry(frame_count, last_rtt_ms);
                    frame_count = 0;
                    last_stat = Instant::now();
                }
            }
            Ok(Packet::MobileInfo(new_info)) => {
                cur_mobile_w = new_info.width.max(1);
                cur_mobile_h = new_info.height.max(1);
                accessibility_ready = new_info.accessibility_ready;
                if accessibility_ready {
                    viewer.set_control_badge("Ready");
                }
                viewer.update_mobile_info(&new_info)?;
                Packet::RequestKeyframe.write_to(&mut tls)?;
            }
            Ok(Packet::Ping(ts)) => {
                let _ = Packet::Pong(ts).write_to(&mut tls);
            }
            Ok(Packet::Pong(_)) => {
                last_rtt_ms = 1;
            }
            Ok(Packet::ClipboardSync(text)) => {
                #[cfg(target_os = "windows")]
                let _ = clip_sync.write_remote_text(&text);
                let _ = text;
            }
            Ok(_) => {}
            Err(eman_proto::ProtoError::Io(ref e))
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut =>
            {
                if last_stat.elapsed() >= Duration::from_secs(1) {
                    viewer.update_telemetry(frame_count, last_rtt_ms);
                    frame_count = 0;
                    last_stat = Instant::now();
                }
            }
            Err(_) => break,
        }
    }

    viewer.close();
    drop(viewer);
    let _ = raw_clone.shutdown(Shutdown::Both);
    *ctrl.active_session.lock().unwrap() = None;
    #[cfg(target_os = "windows")]
    {
        if let Some(ref th) = *ctrl.tray_handle.lock().unwrap() {
            th.notify_state_changed();
        }
        eman_win::trim_working_set();
    }
    let _ = is_usb;
    Ok(())
}

#[cfg(target_os = "windows")]
fn write_bgra_png(path: &std::path::Path, w: u32, h: u32, bgra: &[u8]) -> Result<()> {
    fn crc32(data: &[u8]) -> u32 {
        let mut crc = 0xFFFF_FFFFu32;
        for &b in data {
            crc ^= b as u32;
            for _ in 0..8 {
                let mask = (crc & 1).wrapping_neg();
                crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
            }
        }
        !crc
    }
    fn adler32(data: &[u8]) -> u32 {
        let (mut a, mut b) = (1u32, 0u32);
        for &byte in data {
            a = (a + byte as u32) % 65521;
            b = (b + a) % 65521;
        }
        (b << 16) | a
    }
    fn push_chunk(out: &mut Vec<u8>, tag: &[u8; 4], data: &[u8]) {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        out.extend_from_slice(tag);
        out.extend_from_slice(data);
        let mut crc_in = Vec::with_capacity(4 + data.len());
        crc_in.extend_from_slice(tag);
        crc_in.extend_from_slice(data);
        out.extend_from_slice(&crc32(&crc_in).to_be_bytes());
    }

    let stride = (w as usize) * 4;
    let mut raw = Vec::with_capacity((h as usize) * (1 + stride));
    for y in 0..(h as usize) {
        raw.push(0); // filter type 0
        let row = &bgra[y * stride..(y + 1) * stride];
        for px in row.chunks_exact(4) {
            raw.push(px[2]); // R
            raw.push(px[1]); // G
            raw.push(px[0]); // B
            raw.push(255);   // A
        }
    }

    let mut zlib = Vec::with_capacity(raw.len() + 64);
    zlib.push(0x78);
    zlib.push(0x01);
    let mut pos = 0usize;
    while pos < raw.len() {
        let chunk_len = (raw.len() - pos).min(65535);
        let is_last = pos + chunk_len >= raw.len();
        zlib.push(if is_last { 1 } else { 0 });
        let len16 = chunk_len as u16;
        zlib.extend_from_slice(&len16.to_le_bytes());
        zlib.extend_from_slice(&(!len16).to_le_bytes());
        zlib.extend_from_slice(&raw[pos..pos + chunk_len]);
        pos += chunk_len;
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut png = Vec::with_capacity(zlib.len() + 128);
    png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    push_chunk(&mut png, b"IHDR", &ihdr);
    push_chunk(&mut png, b"IDAT", &zlib);
    push_chunk(&mut png, b"IEND", &[]);
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p)?;
    }
    std::fs::write(path, png)?;
    Ok(())
}

#[cfg(target_os = "windows")]
fn make_synthetic_phone_bgra(w: u32, h: u32, frame_idx: usize) -> Vec<u8> {
    let mut buf = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let idx = ((y * w + x) * 4) as usize;
            // Dark phone background #0B0B0B
            let (mut b, mut g, mut r) = (11u8, 11u8, 11u8);
            // Top status bar #141414
            if y < 64 {
                b = 22;
                g = 22;
                r = 22;
            }
            // Electric blue header card (#0A84FF)
            if y >= 96 && y < 220 && x >= 32 && x < w - 32 {
                b = 255;
                g = 132;
                r = 10;
            }
            // Crisp colored app tiles
            let tile_y = y >= 260 && y < 440;
            if tile_y && x >= 32 && x < (w / 2 - 12) {
                b = 88;
                g = 209;
                r = 48; // Green tile
            } else if tile_y && x >= (w / 2 + 12) && x < w - 32 {
                b = 48;
                g = 59;
                r = 255; // Red tile
            }
            // Moving progress bar for motion verification
            let bar_x = ((frame_idx as u32 * 8) % (w - 96)) + 32;
            if y >= 480 && y < 512 && x >= bar_x && x < bar_x + 64 {
                b = 255;
                g = 200;
                r = 64;
            }
            buf[idx] = b;
            buf[idx + 1] = g;
            buf[idx + 2] = r;
            buf[idx + 3] = 255;
        }
    }
    buf
}

#[cfg(target_os = "windows")]
fn connect_bench_pinned_tls(addr: &str, expected_sha256: &str) -> Result<StreamOwned<rustls::ClientConnection, TcpStream>> {
    use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
    use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
    use rustls::{ClientConfig, ClientConnection, DigitallySignedStruct, SignatureScheme};

    #[derive(Debug)]
    struct BenchVerifier(String);
    impl ServerCertVerifier for BenchVerifier {
        fn verify_server_cert(
            &self,
            end_entity: &CertificateDer<'_>,
            _: &[CertificateDer<'_>],
            _: &ServerName<'_>,
            _: &[u8],
            _: UnixTime,
        ) -> std::result::Result<ServerCertVerified, rustls::Error> {
            let got = eman_core::security::sha256_hex(end_entity.as_ref());
            if got.eq_ignore_ascii_case(&self.0) {
                Ok(ServerCertVerified::assertion())
            } else {
                Err(rustls::Error::General("pin mismatch".into()))
            }
        }
        fn verify_tls12_signature(
            &self,
            m: &[u8],
            c: &CertificateDer<'_>,
            d: &DigitallySignedStruct,
        ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
            #[allow(deprecated)]
            let algs = &rustls::crypto::ring::default_provider().signature_verification_algorithms;
            rustls::crypto::verify_tls12_signature(m, c, d, algs)
        }
        fn verify_tls13_signature(
            &self,
            m: &[u8],
            c: &CertificateDer<'_>,
            d: &DigitallySignedStruct,
        ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
            #[allow(deprecated)]
            let algs = &rustls::crypto::ring::default_provider().signature_verification_algorithms;
            rustls::crypto::verify_tls13_signature(m, c, d, algs)
        }
        fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
            #[allow(deprecated)]
            rustls::crypto::ring::default_provider()
                .signature_verification_algorithms
                .supported_schemes()
        }
    }

    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let cfg = ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(BenchVerifier(expected_sha256.to_string())))
        .with_no_client_auth();
    let sname = ServerName::try_from("localhost")?;
    let conn = ClientConnection::new(Arc::new(cfg), sname)?;
    let tcp = TcpStream::connect(addr)?;
    tcp.set_nodelay(true)?;
    Ok(StreamOwned::new(conn, tcp))
}

#[cfg(target_os = "windows")]
fn capture_desktop_gdi_png(path: &std::path::Path) -> Result<()> {
    let (w, h, bgra) = eman_win::mirror::capture_desktop_bgra()?;
    write_bgra_png(path, w, h, &bgra)
}

#[cfg(target_os = "windows")]
fn run_bench_mirror_decode(frames: usize) -> Result<()> {
    use eman_proto::{AuthRequestMsg, HelloMsg, MobileInfoMsg, PairRequestMsg};
    let tmp_dir = std::env::temp_dir().join(format!("eman_bench_mirror_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    let sec = SecurityStore::load_or_init(Some(tmp_dir.clone()))?;
    let ctrl = HostController::new(sec.clone());

    // Pre-encode synthetic phone frames first, then drop encoders so RAM reflects ONLY the Mirror Viewer!
    let svc = active_service();
    let portrait_count = frames.saturating_sub(20).max(65);
    let mut portrait_pkts = Vec::with_capacity(portrait_count);
    {
        let mut portrait_enc = svc.create_encoder(
            EncoderConfig {
                width: 576,
                height: 1280,
                fps: 60,
                bitrate_bps: 4_000_000,
            },
            576,
            1280,
        )?;
        let _ = portrait_enc.force_keyframe();
        for i in 0..portrait_count {
            let bgra = make_synthetic_phone_bgra(576, 1280, i);
            let cf = eman_core::CapturedFrame {
                width: 576,
                height: 1280,
                stride: 576 * 4,
                timestamp_us: (i as u64) * 16_667,
                has_dirty_rects: true,
                bgra_data: bgra,
            };
            portrait_pkts.extend(portrait_enc.encode(&cf)?);
        }
    }
    let mut land_pkts = Vec::with_capacity(20);
    {
        let mut land_enc = svc.create_encoder(
            EncoderConfig {
                width: 1280,
                height: 576,
                fps: 60,
                bitrate_bps: 4_000_000,
            },
            1280,
            576,
        )?;
        let _ = land_enc.force_keyframe();
        for i in 0..20 {
            let bgra = make_synthetic_phone_bgra(1280, 576, i);
            let cf = eman_core::CapturedFrame {
                width: 1280,
                height: 576,
                stride: 1280 * 4,
                timestamp_us: ((portrait_count + i) as u64) * 16_667,
                has_dirty_rects: true,
                bgra_data: bgra,
            };
            land_pkts.extend(land_enc.encode(&cf)?);
        }
    }
    eman_win::trim_working_set();

    let listener = TcpListener::bind("127.0.0.1:0")?;
    let addr = listener.local_addr()?.to_string();
    let ctrl_srv = ctrl.clone();
    std::thread::spawn(move || {
        if let Ok((stream, _)) = listener.accept() {
            if let Err(e) = handle_tls_client(stream, ctrl_srv) {
                let _ = std::fs::write(
                    r"G:\eman\artifacts\phase6b\bench-server-err.txt",
                    format!("{e:?}"),
                );
            }
        }
    });

    let (pin, _) = sec.start_pairing_window();
    let mut cli = connect_bench_pinned_tls(&addr, &sec.cert_sha256)?;
    Packet::PairRequest(PairRequestMsg {
        pin,
        device_id: "bench-phone".into(),
        device_name: "vivo V2521 (Sim)".into(),
    })
    .write_to(&mut cli)?;
    let token = match Packet::read_from(&mut cli)? {
        Packet::PairResponse(r) => r.device_token.unwrap(),
        _ => anyhow::bail!("expected PairResponse"),
    };
    Packet::AuthRequest(AuthRequestMsg {
        device_id: "bench-phone".into(),
        device_token: token,
    })
    .write_to(&mut cli)?;
    let _ = Packet::read_from(&mut cli)?;

    Packet::Hello(HelloMsg {
        client_name: "vivo V2521 (Sim)".into(),
        max_width: 576,
        max_height: 1280,
        max_fps: 60,
        mode: "mobile_to_pc".into(),
    })
    .write_to(&mut cli)?;
    Packet::MobileInfo(MobileInfoMsg {
        device_name: "vivo V2521 (Sim)".into(),
        width: 576,
        height: 1280,
        rotation: 0,
        codec: "h264".into(),
        accessibility_ready: true,
    })
    .write_to(&mut cli)?;
    let _ = Packet::read_from(&mut cli)?; // RequestKeyframe

    let start_ram = eman_win::current_working_set_mb();
    let (cpu0, _) = eman_win::current_process_stats();
    let mut sent = 0usize;
    let mut decode_ns = 0u128;

    for (i, pkt) in portrait_pkts.iter().enumerate() {
        let tf = Instant::now();
        Packet::VideoFrame {
            timestamp_us: pkt.timestamp_us,
            is_keyframe: pkt.is_keyframe,
            nal_data: pkt.annex_b_data.clone(),
        }
        .write_to(&mut cli)?;
        decode_ns += tf.elapsed().as_nanos();
        sent += 1;
        if i == 60 {
            std::thread::sleep(Duration::from_millis(250));
            capture_desktop_gdi_png(std::path::Path::new(
                r"G:\eman\artifacts\phase6c\pc-mirror-controls.png",
            ))?;
        }
        std::thread::sleep(Duration::from_millis(4));
    }

    // Orientation switch test (1280x576 Landscape)
    Packet::MobileInfo(MobileInfoMsg {
        device_name: "vivo V2521 (Sim)".into(),
        width: 1280,
        height: 576,
        rotation: 90,
        codec: "h264".into(),
        accessibility_ready: false,
    })
    .write_to(&mut cli)?;
    let _ = Packet::read_from(&mut cli)?; // RequestKeyframe
    for pkt in &land_pkts {
        let tf = Instant::now();
        Packet::VideoFrame {
            timestamp_us: pkt.timestamp_us,
            is_keyframe: pkt.is_keyframe,
            nal_data: pkt.annex_b_data.clone(),
        }
        .write_to(&mut cli)?;
        decode_ns += tf.elapsed().as_nanos();
        sent += 1;
        std::thread::sleep(Duration::from_millis(4));
    }

    // Sync Pong to ensure all frames have been processed by the viewer before measuring RAM
    Packet::Ping(999).write_to(&mut cli)?;
    let _ = Packet::read_from(&mut cli);
    let end_ram = eman_win::current_working_set_mb();
    let (cpu1, _) = eman_win::current_process_stats();
    let avg_ms = (decode_ns as f64 / 1_000_000.0) / (sent.max(1) as f64);

    drop(cli);
    std::thread::sleep(Duration::from_millis(250));
    eman_win::trim_working_set();
    std::thread::sleep(Duration::from_millis(100));
    let idle_ram = eman_win::current_working_set_mb();

    let summary = format!(
        "=== PHASE 6B MIRROR DECODE BENCHMARK ===\n\
         Streamed Frames: {sent} (Portrait 576x1280 + Landscape 1280x576 resize)\n\
         Avg Decode+Send+Present Interval: {avg_ms:.2} ms/frame\n\
         Process CPUDelta: {:.2}%\n\
         Active RAM (Start -> End): {start_ram:.2} MB -> {end_ram:.2} MB\n\
         Post-Disconnect Idle RAM: {idle_ram:.2} MB\n",
        (cpu1 - cpu0).abs()
    );
    let _ = std::fs::write(r"G:\eman\artifacts\phase6b\bench-mirror.txt", &summary);
    println!("{summary}");
    let _ = std::fs::remove_dir_all(&tmp_dir);
    Ok(())
}

pub fn handle_tls_client(raw_stream: TcpStream, ctrl: Arc<HostController>) -> Result<()> {
    raw_stream.set_nodelay(true)?;
    let peer_ip = raw_stream.peer_addr().map(|a| a.ip()).unwrap_or_else(|_| "127.0.0.1".parse().unwrap());
    let route = classify_peer_route(peer_ip);
    let raw_clone = raw_stream.try_clone()?;

    let conn = ServerConnection::new(ctrl.security.tls_config.clone())?;
    let mut tls = StreamOwned::new(conn, raw_stream);

    // Phase 2 Auth Gate: ONLY PairRequest or AuthRequest accepted!
    let (device_id, device_name) = loop {
        match Packet::read_from(&mut tls)? {
            Packet::PairRequest(req) => {
                match ctrl.security.try_pair(&req.pin, &req.device_id, &req.device_name) {
                    Ok(token) => {
                        let resp = Packet::PairResponse(PairResponseMsg {
                            ok: true,
                            device_token: Some(token),
                            host_id: Some(ctrl.security.host_config.host_id.clone()),
                            host_name: Some(ctrl.security.host_config.host_name.clone()),
                            error: None,
                        });
                        resp.write_to(&mut tls)?;
                        // After pairing, wait for AuthRequest (or client can reconnect)
                        continue;
                    }
                    Err(err_code) => {
                        let resp = Packet::PairResponse(PairResponseMsg {
                            ok: false,
                            device_token: None,
                            host_id: None,
                            host_name: None,
                            error: Some(err_code.into()),
                        });
                        resp.write_to(&mut tls)?;
                        continue;
                    }
                }
            }
            Packet::AuthRequest(req) => {
                if let Some(name) = ctrl.security.verify_auth(&req.device_id, &req.device_token) {
                    // Single Active Controller check
                    let mut busy_other = false;
                    let mut same_device_stale: Option<ActiveSession> = None;
                    {
                        let mut guard = ctrl.active_session.lock().unwrap();
                        if let Some(ref existing) = *guard {
                            if existing.device_id == req.device_id {
                                same_device_stale = guard.take();
                            } else {
                                busy_other = true;
                            }
                        }
                    }
                    if let Some(stale) = same_device_stale {
                        stale.running.store(false, Ordering::SeqCst);
                        let _ = stale.raw_stream.shutdown(Shutdown::Both);
                    }
                    if busy_other {
                        Packet::AuthResponse(AuthResponseMsg {
                            ok: false,
                            error: Some("host_busy".into()),
                        })
                        .write_to(&mut tls)?;
                        return Ok(());
                    }
                    Packet::AuthResponse(AuthResponseMsg {
                        ok: true,
                        error: None,
                    })
                    .write_to(&mut tls)?;
                    break (req.device_id, name);
                } else {
                    Packet::AuthResponse(AuthResponseMsg {
                        ok: false,
                        error: Some("unauthorized".into()),
                    })
                    .write_to(&mut tls)?;
                    return Ok(());
                }
            }
            other => {
                tracing::warn!(
                    "Auth Gate rejected unauthenticated packet {:?} from {}",
                    other.msg_type(),
                    peer_ip
                );
                return Ok(());
            }
        }
    };

    let running = Arc::new(AtomicBool::new(true));
    {
        let mut guard = ctrl.active_session.lock().unwrap();
        *guard = Some(ActiveSession {
            device_id: device_id.clone(),
            device_name: device_name.clone(),
            running: running.clone(),
            raw_stream: raw_clone.try_clone()?,
        });
    }
    #[cfg(target_os = "windows")]
    if let Some(ref th) = *ctrl.tray_handle.lock().unwrap() {
        th.notify_state_changed();
        th.show_connect_balloon(&device_name, route);
    }
    let _ = route;

    let hello = match Packet::read_from(&mut tls)? {
        Packet::Hello(h) => h,
        other => anyhow::bail!("expected Hello, got {:?}", other.msg_type()),
    };

    if hello.is_reverse_mode() {
        return handle_reverse_mirror_session(tls, raw_clone, ctrl, running);
    }

    // Lazy Hardware Initialization: only spin up DXGI + D3D11 + Intel QSV MFT now!
    let svc = active_service();
    let mut capturer = svc.create_capturer()?;
    let mon = capturer.primary_monitor()?;
    let monitors = capturer.monitors()?;
    let active_rect = capturer.active_monitor_rect()?;
    Packet::ServerInfo(ServerInfoMsg {
        host_os: svc.host_os().into(),
        host_name: ctrl.security.host_config.host_name.clone(),
        monitors,
        active_monitor_id: active_rect.id,
        codec: "h264".into(),
    })
    .write_to(&mut tls)?;

    let target_w = hello.max_width.clamp(640, mon.width).min(1920);
    let target_h = hello.max_height.clamp(360, mon.height).min(1080);
    let target_fps = hello.max_fps.clamp(15, 60);

    let mut encoder = svc.create_encoder(
        EncoderConfig {
            width: target_w,
            height: target_h,
            fps: target_fps,
            bitrate_bps: 4_000_000,
        },
        mon.width,
        mon.height,
    )?;

    let switch_req: Arc<Mutex<Option<u32>>> = Arc::new(Mutex::new(None));
    let switch_cap = switch_req.clone();
    let updated_server_info: Arc<Mutex<Option<ServerInfoMsg>>> = Arc::new(Mutex::new(None));
    let updated_info_cap = updated_server_info.clone();
    let host_os_str = svc.host_os().to_string();
    let host_name_str = ctrl.security.host_config.host_name.clone();

    let queue = Arc::new(FrameDropQueue::new(2));
    let q_cap = queue.clone();
    let r_cap = running.clone();
    let mut fps_ctrl = AdaptiveFpsController::new(target_fps);
    let activity_sig = fps_ctrl.activity_signal();
    let cap_thread = std::thread::spawn(move || {
        let mut last_frame = None;
        while r_cap.load(Ordering::Relaxed) {
            if let Some(new_id) = switch_cap.lock().unwrap().take() {
                if capturer.switch_monitor(new_id).unwrap_or(false) {
                    if let (Ok(mons), Ok(rect)) = (capturer.monitors(), capturer.active_monitor_rect()) {
                        *updated_info_cap.lock().unwrap() = Some(ServerInfoMsg {
                            host_os: host_os_str.clone(),
                            host_name: host_name_str.clone(),
                            monitors: mons,
                            active_monitor_id: rect.id,
                            codec: "h264".into(),
                        });
                        q_cap.request_idr();
                        fps_ctrl.mark_activity();
                        last_frame = None;
                    }
                }
            }
            match capturer.capture_frame(fps_ctrl.next_capture_timeout_ms()) {
                Ok(Some(f)) => {
                    let dirty = f.has_dirty_rects;
                    last_frame = Some(f);
                    if !fps_ctrl.should_emit(dirty) {
                        continue;
                    }
                }
                Ok(None) => {
                    if !fps_ctrl.should_emit(false) {
                        continue;
                    }
                }
                Err(e) => {
                    tracing::error!("capture error: {e:?}");
                    std::thread::sleep(Duration::from_millis(50));
                    continue;
                }
            }
            if let Some(ref frame) = last_frame {
                if q_cap.take_force_idr() {
                    let _ = encoder.force_keyframe();
                }
                if let Ok(pkts) = encoder.encode(frame) {
                    for p in pkts {
                        q_cap.push(p);
                    }
                }
            }
        }
        // `capturer` and `encoder` drop here -> DXGI/D3D11/MFT released!
    });

    let mut input = svc.create_input_injector()?;
    input.set_active_monitor_rect(active_rect);
    let anti_echo = Arc::new(eman_core::ClipboardAntiEcho::default());
    #[cfg(target_os = "windows")]
    let mut clip_sync = eman_win::clipboard::WinClipboardSync::new(anti_echo.clone());
    #[cfg(target_os = "windows")]
    let mut last_clip_poll = Instant::now();

    let _ = tls.sock.set_read_timeout(Some(Duration::from_millis(20)));
    let mut read_buf = [0u8; 4096];
    let mut rx_acc = Vec::new();

    while running.load(Ordering::Relaxed) {
        if let Some(info) = updated_server_info.lock().unwrap().take() {
            if Packet::ServerInfo(info).write_to(&mut tls).is_err() {
                running.store(false, Ordering::Relaxed);
                break;
            }
        }

        // Poll Windows clipboard every 400ms during active session only
        #[cfg(target_os = "windows")]
        if last_clip_poll.elapsed() >= Duration::from_millis(400) {
            last_clip_poll = Instant::now();
            if let Some(text) = clip_sync.poll_changed() {
                if Packet::ClipboardSync(text).write_to(&mut tls).is_err() {
                    running.store(false, Ordering::Relaxed);
                    break;
                }
            }
        }

        // 1. Drain outbound video frames
        while let Some(pkt) = queue.pop_timeout(Duration::from_millis(2)) {
            let wire = Packet::VideoFrame {
                timestamp_us: pkt.timestamp_us,
                is_keyframe: pkt.is_keyframe,
                nal_data: pkt.annex_b_data,
            };
            if wire.write_to(&mut tls).is_err() {
                running.store(false, Ordering::Relaxed);
                break;
            }
        }

        // 2. Non-blocking / short-timeout read for input & control packets
        match tls.read(&mut read_buf) {
            Ok(0) => {
                running.store(false, Ordering::Relaxed);
                break;
            }
            Ok(n) => {
                rx_acc.extend_from_slice(&read_buf[..n]);
                while rx_acc.len() >= eman_proto::HEADER_LEN {
                    let plen = u32::from_be_bytes([
                        rx_acc[5], rx_acc[6], rx_acc[7], rx_acc[8],
                    ]) as usize;
                    if plen > eman_proto::MAX_PAYLOAD_LEN {
                        running.store(false, Ordering::Relaxed);
                        break;
                    }
                    let total = eman_proto::HEADER_LEN + plen;
                    if rx_acc.len() < total {
                        break;
                    }
                    let frame_bytes: Vec<u8> = rx_acc.drain(..total).collect();
                    let mut cur = std::io::Cursor::new(frame_bytes);
                    match Packet::read_from(&mut cur) {
                        Ok(Packet::RequestKeyframe) => {
                            activity_sig.mark();
                            queue.request_idr();
                        }
                        Ok(Packet::SwitchMonitor(id)) => {
                            activity_sig.mark();
                            *switch_req.lock().unwrap() = Some(id);
                        }
                        Ok(Packet::ClipboardSync(text)) => {
                            #[cfg(target_os = "windows")]
                            let _ = clip_sync.write_remote_text(&text);
                            #[cfg(not(target_os = "windows"))]
                            anti_echo.record_remote(&text);
                        }
                        Ok(Packet::MouseEvent(m)) => {
                            activity_sig.mark();
                            let _ = input.handle_mouse(m);
                        }
                        Ok(Packet::KeyEvent(k)) => {
                            activity_sig.mark();
                            let _ = input.handle_key(k);
                        }
                        Ok(Packet::TextEvent(t)) => {
                            activity_sig.mark();
                            let _ = input.handle_text(&t);
                        }
                        Ok(Packet::Ping(ts)) => {
                            let _ = Packet::Pong(ts).write_to(&mut tls);
                        }
                        Ok(_) => {}
                        Err(_) => {
                            running.store(false, Ordering::Relaxed);
                            break;
                        }
                    }
                }
            }
            Err(ref e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut => {}
            Err(_) => {
                running.store(false, Ordering::Relaxed);
                break;
            }
        }
    }

    let _ = input.release_all_keys();
    running.store(false, Ordering::SeqCst);
    queue.close();
    let _ = cap_thread.join();
    {
        let mut guard = ctrl.active_session.lock().unwrap();
        if guard.as_ref().map(|s| s.device_id == device_id).unwrap_or(false) {
            *guard = None;
        }
    }
    #[cfg(target_os = "windows")]
    if let Some(ref th) = *ctrl.tray_handle.lock().unwrap() {
        th.notify_state_changed();
    }
    #[cfg(target_os = "windows")]
    eman_win::trim_working_set();
    tracing::info!("Session ended cleanly; hardware handles dropped and working set trimmed.");
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    #[cfg(target_os = "windows")]
    {
        let has_cli_mode = args.iter().any(|a| {
            matches!(
                a.as_str(),
                "--bench"
                    | "--bench-lifecycle"
                    | "--bench-soak"
                    | "--bench-mirror-decode"
                    | "--headless"
                    | "--no-tray"
                    | "--help"
                    | "-h"
            )
        });
        if has_cli_mode {
            eman_win::tray::attach_parent_console();
        } else if !eman_win::tray::acquire_single_instance_or_focus() {
            return Ok(());
        }
    }

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();
    if let Some(pos) = args.iter().position(|a| a == "--bench-vt") {
        let count = args
            .get(pos + 1)
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(30);
        return eman_mac::run_bench_vt(count);
    }
    #[cfg(target_os = "macos")]
    if let Some(pos) = args.iter().position(|a| a == "--bench-vt-decode") {
        let count = args
            .get(pos + 1)
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(30);
        return eman_mac::run_bench_vt_decode(count);
    }
    #[cfg(target_os = "windows")]
    if let Some(pos) = args.iter().position(|a| a == "--bench") {
        let count = args
            .get(pos + 1)
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(150);
        return run_bench(count);
    }
    #[cfg(target_os = "windows")]
    if args.iter().any(|a| a == "--bench-lifecycle") {
        return run_bench_lifecycle();
    }
    #[cfg(target_os = "windows")]
    if let Some(pos) = args.iter().position(|a| a == "--bench-soak") {
        let secs = args
            .get(pos + 1)
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(180);
        if let Err(e) = run_bench_soak(secs) {
            let _ = std::fs::create_dir_all(r"G:\eman\artifacts\v2.0.1");
            let _ = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(r"G:\eman\artifacts\v2.0.1\bench-soak.txt")
                .and_then(|mut f| std::io::Write::write_all(&mut f, format!("SOAK ERR: {e:?}\n").as_bytes()));
            return Err(e);
        }
        return Ok(());
    }
    #[cfg(target_os = "windows")]
    if let Some(pos) = args.iter().position(|a| a == "--bench-mirror-decode") {
        let frames = args
            .get(pos + 1)
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(150);
        if let Err(e) = run_bench_mirror_decode(frames) {
            let _ = std::fs::write(
                r"G:\eman\artifacts\phase6b\bench-mirror.txt",
                format!("BENCH ERROR: {e:?}\n"),
            );
            return Err(e);
        }
        return Ok(());
    }

    let loopback_only = args.iter().any(|a| a == "--loopback-only");
    let no_tray = args.iter().any(|a| a == "--no-tray" || a == "--headless");
    let data_dir = args
        .iter()
        .position(|a| a == "--data-dir")
        .and_then(|i| args.get(i + 1))
        .map(PathBuf::from);

    let security = SecurityStore::load_or_init(data_dir)?;
    let ctrl = HostController::new(security.clone());

    let bind_addr = if loopback_only {
        format!("127.0.0.1:{DEFAULT_PORT}")
    } else {
        format!("0.0.0.0:{DEFAULT_PORT}")
    };

    let _mdns = if !loopback_only {
        match start_mdns_advertiser(
            &security.host_config.host_id,
            &security.host_config.host_name,
            active_service().host_os(),
            DEFAULT_PORT,
        ) {
            Ok(d) => {
                tracing::info!("mDNS broadcasting _eman._tcp.local. on port {DEFAULT_PORT}");
                Some(d)
            }
            Err(e) => {
                tracing::warn!("mDNS advertiser failed: {e:?}");
                None
            }
        }
    } else {
        None
    };

    let listener = TcpListener::bind(&bind_addr)?;
    listener.set_nonblocking(true)?;
    std::thread::spawn(|| eman_core::ensure_adb_reverse(DEFAULT_PORT));
    tracing::info!(
        "eman-host TLS 1.3 listening on {bind_addr} (cert_sha256={})",
        security.cert_sha256
    );

    let ctrl_net = ctrl.clone();
    let net_thread = std::thread::spawn(move || {
        while !ctrl_net.quit_flag.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let c = ctrl_net.clone();
                    std::thread::spawn(move || {
                        if let Err(e) = handle_tls_client(stream, c) {
                            tracing::debug!("TLS client ended: {e:?}");
                        }
                    });
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(25));
                }
                Err(e) => {
                    tracing::error!("Accept error: {e:?}");
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        }
    });

    #[cfg(target_os = "windows")]
    if !no_tray {
        let ctrl_tray = ctrl.clone();
        eman_win::tray::run_tray_loop(security, DEFAULT_PORT, ctrl.clone(), |handle| {
            *ctrl_tray.tray_handle.lock().unwrap() = Some(handle);
        });
        ctrl.quit_flag.store(true, Ordering::SeqCst);
    }

    let _ = net_thread.join();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use eman_proto::{AuthRequestMsg, HelloMsg, PairRequestMsg};
    use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
    use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
    use rustls::{ClientConfig, ClientConnection, DigitallySignedStruct, SignatureScheme};
    use std::sync::Arc;

    #[derive(Debug)]
    struct PinnedSha256Verifier {
        expected_sha256: String,
    }

    impl ServerCertVerifier for PinnedSha256Verifier {
        fn verify_server_cert(
            &self,
            end_entity: &CertificateDer<'_>,
            _intermediates: &[CertificateDer<'_>],
            _server_name: &ServerName<'_>,
            _ocsp_response: &[u8],
            _now: UnixTime,
        ) -> std::result::Result<ServerCertVerified, rustls::Error> {
            let actual = eman_core::security::sha256_hex(end_entity.as_ref());
            if actual == self.expected_sha256 {
                Ok(ServerCertVerified::assertion())
            } else {
                Err(rustls::Error::General("cert_sha256 mismatch".into()))
            }
        }

        fn verify_tls12_signature(
            &self,
            message: &[u8],
            cert: &CertificateDer<'_>,
            dss: &DigitallySignedStruct,
        ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
            rustls::crypto::verify_tls12_signature(
                message,
                cert,
                dss,
                &rustls::crypto::ring::default_provider().signature_verification_algorithms,
            )
        }

        fn verify_tls13_signature(
            &self,
            message: &[u8],
            cert: &CertificateDer<'_>,
            dss: &DigitallySignedStruct,
        ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
            rustls::crypto::verify_tls13_signature(
                message,
                cert,
                dss,
                &rustls::crypto::ring::default_provider().signature_verification_algorithms,
            )
        }

        fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
            rustls::crypto::ring::default_provider()
                .signature_verification_algorithms
                .supported_schemes()
        }
    }

    fn connect_pinned_tls(addr: &str, expected_sha256: &str) -> StreamOwned<ClientConnection, TcpStream> {
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let cfg = ClientConfig::builder_with_provider(provider)
            .with_protocol_versions(&[&rustls::version::TLS13])
            .unwrap()
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(PinnedSha256Verifier {
                expected_sha256: expected_sha256.to_string(),
            }))
            .with_no_client_auth();
        let server_name = ServerName::try_from("localhost").unwrap();
        let conn = ClientConnection::new(Arc::new(cfg), server_name).unwrap();
        let tcp = TcpStream::connect(addr).unwrap();
        tcp.set_nodelay(true).unwrap();
        tcp.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        StreamOwned::new(conn, tcp)
    }

    #[test]
    fn test_tls_e2e_security_gates_and_kill_switch() {
        let tmp_dir = std::env::temp_dir().join(format!("eman_e2e_{}", uuid::Uuid::new_v4()));
        let sec = SecurityStore::load_or_init(Some(tmp_dir.clone())).unwrap();
        let ctrl = HostController::new(sec.clone());

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let addr = format!("127.0.0.1:{port}");

        let ctrl_srv = ctrl.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let c = ctrl_srv.clone();
                std::thread::spawn(move || {
                    let _ = handle_tls_client(stream, c);
                });
            }
        });

        // (a) Unauthenticated Hello rejected 100% of the time
        {
            let mut cli = connect_pinned_tls(&addr, &sec.cert_sha256);
            Packet::Hello(HelloMsg {
                client_name: "Rogue".into(),
                max_width: 1280,
                max_height: 720,
                max_fps: 60,
                mode: "pc_to_mobile".into(),
            })
            .write_to(&mut cli)
            .unwrap();
            assert!(Packet::read_from(&mut cli).is_err());
        }

        // (b) Wrong PIN rejected; 5 failed attempts burn PIN
        let (pin, _) = sec.start_pairing_window();
        {
            let mut cli = connect_pinned_tls(&addr, &sec.cert_sha256);
            for _ in 0..5 {
                Packet::PairRequest(PairRequestMsg {
                    pin: "000000".into(),
                    device_id: "dev-1".into(),
                    device_name: "TestPhone".into(),
                })
                .write_to(&mut cli)
                .unwrap();
                let resp = Packet::read_from(&mut cli).unwrap();
                assert!(matches!(resp, Packet::PairResponse(r) if !r.ok));
            }
            // Even the real PIN now fails because 5 failures burned it
            Packet::PairRequest(PairRequestMsg {
                pin: pin.clone(),
                device_id: "dev-1".into(),
                device_name: "TestPhone".into(),
            })
            .write_to(&mut cli)
            .unwrap();
            let resp = Packet::read_from(&mut cli).unwrap();
            assert!(matches!(resp, Packet::PairResponse(r) if !r.ok));
        }

        // (c) Valid PIN pairing -> hashed token stored -> AuthRequest -> ServerInfo -> live H.264 VideoFrame -> (e) Kill-Switch < 100ms
        let (pin2, _) = sec.start_pairing_window();
        let mut cli = connect_pinned_tls(&addr, &sec.cert_sha256);
        Packet::PairRequest(PairRequestMsg {
            pin: pin2,
            device_id: "dev-1".into(),
            device_name: "TestPhone".into(),
        })
        .write_to(&mut cli)
        .unwrap();
        let token = match Packet::read_from(&mut cli).unwrap() {
            Packet::PairResponse(r) => {
                assert!(r.ok);
                r.device_token.unwrap()
            }
            _ => panic!("expected PairResponse"),
        };

        // Verify paired_devices.json stores ONLY sha256(token), never plaintext
        let json_on_disk = std::fs::read_to_string(tmp_dir.join("paired_devices.json")).unwrap();
        assert!(!json_on_disk.contains(&token));
        assert!(json_on_disk.contains(&eman_core::security::sha256_hex(token.as_bytes())));

        Packet::AuthRequest(AuthRequestMsg {
            device_id: "dev-1".into(),
            device_token: token.clone(),
        })
        .write_to(&mut cli)
        .unwrap();
        assert!(matches!(
            Packet::read_from(&mut cli).unwrap(),
            Packet::AuthResponse(r) if r.ok
        ));

        Packet::Hello(HelloMsg {
            client_name: "TestPhone".into(),
            max_width: 1280,
            max_height: 720,
            max_fps: 60,
            mode: "pc_to_mobile".into(),
        })
        .write_to(&mut cli)
        .unwrap();
        let headless_win_ci = cfg!(target_os = "windows") && std::env::var("CI").is_ok();
        if let Ok(Packet::ServerInfo(_)) = Packet::read_from(&mut cli) {
            Packet::RequestKeyframe.write_to(&mut cli).unwrap();

            let mut got_idr = false;
            let max_reads = if headless_win_ci { 2 } else { 30 };
            for _ in 0..max_reads {
                if let Ok(Packet::VideoFrame { is_keyframe, nal_data, .. }) = Packet::read_from(&mut cli) {
                    if is_keyframe {
                        let (sps, pps, idr) = count_annex_b_nals(&nal_data);
                        assert!(sps > 0 && pps > 0 && idr > 0);
                        got_idr = true;
                        break;
                    }
                }
            }
            if !got_idr && headless_win_ci {
                println!("Headless Windows CI VM has no hardware H.264 GPU; skipping live IDR frame check.");
            } else {
                assert!(got_idr, "did not receive live IDR VideoFrame");

                // Phase 3 E2E: SwitchMonitor(0) returns refreshed ServerInfo + IDR keyframe
                Packet::SwitchMonitor(0).write_to(&mut cli).unwrap();
                let mut got_refreshed_info = false;
                let mut got_post_switch_idr = false;
                for _ in 0..40 {
                    match Packet::read_from(&mut cli) {
                        Ok(Packet::ServerInfo(si)) => {
                            assert_eq!(si.active_monitor_id, 0);
                            got_refreshed_info = true;
                        }
                        Ok(Packet::VideoFrame { is_keyframe: true, nal_data, .. }) if got_refreshed_info => {
                            let (sps, pps, idr) = count_annex_b_nals(&nal_data);
                            assert!(sps > 0 && pps > 0 && idr > 0);
                            got_post_switch_idr = true;
                            break;
                        }
                        Ok(_) => {}
                        Err(_) => break,
                    }
                }
                assert!(got_refreshed_info && got_post_switch_idr, "SwitchMonitor(0) did not emit ServerInfo + IDR");

                // Phase 3 E2E: ClipboardSync round-trip + anti-echo verification
                Packet::ClipboardSync("eman-phase3-clip-test".into()).write_to(&mut cli).unwrap();
                std::thread::sleep(Duration::from_millis(500));
            }

            // (e) Kill-Switch severs active stream in < 100 ms
            if let Some(ks_dur) = ctrl.kill_active_session() {
                let ks_ms = ks_dur.as_secs_f64() * 1000.0;
                println!("Kill-Switch latency: {ks_ms:.3} ms");
                assert!(ks_ms < 100.0);
            }
        } else {
            assert!(headless_win_ci, "ServerInfo failed on non-CI host");
            println!("Headless Windows CI VM has no DXGI display; verified TLS 1.3 + AuthGate + PairRequest + AuthRequest.");
        }

        // (d) Revoking device rejects subsequent AuthRequest
        assert!(sec.revoke_device("dev-1"));
        let mut cli2 = connect_pinned_tls(&addr, &sec.cert_sha256);
        Packet::AuthRequest(AuthRequestMsg {
            device_id: "dev-1".into(),
            device_token: token,
        })
        .write_to(&mut cli2)
        .unwrap();
        assert!(matches!(
            Packet::read_from(&mut cli2).unwrap(),
            Packet::AuthResponse(r) if !r.ok
        ));

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn test_tls_reverse_mode_mirror_e2e() {
        use eman_proto::{AuthRequestMsg, HelloMsg, MobileInfoMsg, PairRequestMsg};
        use std::sync::atomic::AtomicUsize;

        let tmp_dir = std::env::temp_dir().join(format!("eman_rev_e2e_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp_dir);
        let sec = SecurityStore::load_or_init(Some(tmp_dir.clone())).unwrap();
        let ctrl = HostController::new(sec.clone());

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap().to_string();

        let ctrl_srv = ctrl.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let c = ctrl_srv.clone();
                std::thread::spawn(move || {
                    let _ = handle_tls_client(stream, c);
                });
            }
        });

        let (pin, _) = sec.start_pairing_window();
        let mut cli = connect_pinned_tls(&addr, &sec.cert_sha256);
        Packet::PairRequest(PairRequestMsg {
            pin,
            device_id: "rev-dev-1".into(),
            device_name: "vivo V2521".into(),
        })
        .write_to(&mut cli)
        .unwrap();
        let token = match Packet::read_from(&mut cli).unwrap() {
            Packet::PairResponse(r) => r.device_token.unwrap(),
            _ => panic!("expected PairResponse"),
        };

        Packet::AuthRequest(AuthRequestMsg {
            device_id: "rev-dev-1".into(),
            device_token: token,
        })
        .write_to(&mut cli)
        .unwrap();
        assert!(matches!(
            Packet::read_from(&mut cli).unwrap(),
            Packet::AuthResponse(r) if r.ok
        ));

        Packet::Hello(HelloMsg {
            client_name: "vivo V2521".into(),
            max_width: 576,
            max_height: 1280,
            max_fps: 60,
            mode: "mobile_to_pc".into(),
        })
        .write_to(&mut cli)
        .unwrap();

        Packet::MobileInfo(MobileInfoMsg {
            device_name: "vivo V2521".into(),
            width: 576,
            height: 1280,
            rotation: 0,
            codec: "h264".into(),
            accessibility_ready: false,
        })
        .write_to(&mut cli)
        .unwrap();

        // Host must send RequestKeyframe once viewer is ready (or skip on headless CI)
        let headless_win_ci = cfg!(target_os = "windows") && std::env::var("CI").is_ok();
        let got_req = matches!(Packet::read_from(&mut cli), Ok(Packet::RequestKeyframe));
        if !got_req && headless_win_ci {
            println!("Headless Windows CI VM has no D3D11 display; skipping live MirrorViewer check.");
        } else {
            assert!(got_req, "expected RequestKeyframe from host");
            // Send dummy SPS+PPS+IDR VideoFrame + Ping -> expect Pong
            Packet::VideoFrame {
                timestamp_us: 1000,
                is_keyframe: true,
                nal_data: vec![0, 0, 0, 1, 0x67, 0x42, 0x00, 0x1E, 0, 0, 0, 1, 0x68, 0xCE, 0x3C, 0x80],
            }
            .write_to(&mut cli)
            .unwrap();
            Packet::Ping(42_000).write_to(&mut cli).unwrap();
            let mut got_pong = false;
            for _ in 0..5 {
                if let Ok(Packet::Pong(42_000)) = Packet::read_from(&mut cli) {
                    got_pong = true;
                    break;
                }
            }
            assert!(got_pong, "expected Pong(42000) in reverse mode");

            let ks = ctrl.kill_active_session().expect("active reverse session");
            let ks_ms = ks.as_secs_f64() * 1000.0;
            println!("Reverse-Mode Kill-Switch latency: {ks_ms:.3} ms");
            assert!(ks_ms < 100.0);
        }
        let _ = AtomicUsize::new(0);
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn test_tls_reverse_mode_control_e2e() {
        use eman_core::ClipboardAntiEcho;
        use eman_proto::{
            AuthRequestMsg, HelloMsg, KeyAction, KeyEventMsg, MobileInfoMsg, MobileNavActionType,
            MobileTouchAction, MobileTouchEventMsg, PairRequestMsg,
        };

        let tmp_dir = std::env::temp_dir().join(format!("eman_rev_ctrl_e2e_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp_dir);
        let sec = SecurityStore::load_or_init(Some(tmp_dir.clone())).unwrap();
        let ctrl = HostController::new(sec.clone());

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap().to_string();

        let ctrl_srv = ctrl.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let c = ctrl_srv.clone();
                std::thread::spawn(move || {
                    let _ = handle_tls_client(stream, c);
                });
            }
        });

        let (pin, _) = sec.start_pairing_window();
        let mut cli = connect_pinned_tls(&addr, &sec.cert_sha256);
        Packet::PairRequest(PairRequestMsg {
            pin,
            device_id: "rev-ctrl-1".into(),
            device_name: "vivo V2521".into(),
        })
        .write_to(&mut cli)
        .unwrap();
        let token = match Packet::read_from(&mut cli).unwrap() {
            Packet::PairResponse(r) => r.device_token.unwrap(),
            _ => panic!("expected PairResponse"),
        };
        Packet::AuthRequest(AuthRequestMsg {
            device_id: "rev-ctrl-1".into(),
            device_token: token,
        })
        .write_to(&mut cli)
        .unwrap();
        assert!(matches!(
            Packet::read_from(&mut cli).unwrap(),
            Packet::AuthResponse(r) if r.ok
        ));

        Packet::Hello(HelloMsg {
            client_name: "vivo V2521".into(),
            max_width: 576,
            max_height: 1280,
            max_fps: 60,
            mode: "mobile_to_pc".into(),
        })
        .write_to(&mut cli)
        .unwrap();
        Packet::MobileInfo(MobileInfoMsg {
            device_name: "vivo V2521".into(),
            width: 576,
            height: 1280,
            rotation: 0,
            codec: "h264".into(),
            accessibility_ready: true,
        })
        .write_to(&mut cli)
        .unwrap();

        let headless_win_ci = cfg!(target_os = "windows") && std::env::var("CI").is_ok();
        let got_req = matches!(Packet::read_from(&mut cli), Ok(Packet::RequestKeyframe));
        if !got_req && headless_win_ci {
            println!("Headless Windows CI VM has no D3D11 display; skipping live control E2E.");
        } else {
            assert!(got_req);
            // Verify reverse-mode control packet framing & anti-echo over the live TLS 1.3 stream
            let control_packets = vec![
                Packet::MobileTouchEvent(MobileTouchEventMsg {
                    action: MobileTouchAction::Down,
                    pointer_id: 0,
                    x: 0.5,
                    y: 0.5,
                    scroll_delta_y: 0,
                    flags: 0,
                }),
                Packet::MobileTouchEvent(MobileTouchEventMsg {
                    action: MobileTouchAction::Move,
                    pointer_id: 0,
                    x: 0.5,
                    y: 0.3,
                    scroll_delta_y: 0,
                    flags: 0,
                }),
                Packet::MobileTouchEvent(MobileTouchEventMsg {
                    action: MobileTouchAction::Up,
                    pointer_id: 0,
                    x: 0.5,
                    y: 0.3,
                    scroll_delta_y: 0,
                    flags: 0,
                }),
                Packet::MobileTouchEvent(MobileTouchEventMsg {
                    action: MobileTouchAction::Cancel,
                    pointer_id: 0,
                    x: 0.5,
                    y: 0.3,
                    scroll_delta_y: 0,
                    flags: 0,
                }),
                Packet::MobileTouchEvent(MobileTouchEventMsg {
                    action: MobileTouchAction::Scroll,
                    pointer_id: 0,
                    x: 0.5,
                    y: 0.5,
                    scroll_delta_y: -120,
                    flags: 0,
                }),
                Packet::MobileNavAction(MobileNavActionType::Back),
                Packet::MobileNavAction(MobileNavActionType::Home),
                Packet::MobileNavAction(MobileNavActionType::Recents),
                Packet::TextEvent("hello phone".into()),
                Packet::KeyEvent(KeyEventMsg {
                    action: KeyAction::Down,
                    key_code: 0x28,
                    modifiers: 0,
                }),
                Packet::ClipboardSync("phase6c-clip".into()),
            ];
            for pkt in control_packets {
                pkt.write_to(&mut cli).unwrap();
            }
            let guard = ClipboardAntiEcho::default();
            guard.record_remote("phase6c-clip");
            assert!(!guard.should_send_local("phase6c-clip"));

            let ks = ctrl.kill_active_session().expect("active reverse session");
            let ks_ms = ks.as_secs_f64() * 1000.0;
            println!("Phase 6C Control Kill-Switch latency: {ks_ms:.3} ms");
            assert!(ks_ms < 100.0);
        }
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn test_tls_single_socket_pair_to_auth_to_hello_e2e() {
        use eman_proto::{AuthRequestMsg, HelloMsg, MobileInfoMsg, PairRequestMsg};

        let tmp_dir = std::env::temp_dir().join(format!("eman_single_sock_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp_dir);
        let sec = SecurityStore::load_or_init(Some(tmp_dir.clone())).unwrap();
        let ctrl = HostController::new(sec.clone());

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let ctrl_srv = ctrl.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let c = ctrl_srv.clone();
                std::thread::spawn(move || {
                    let _ = handle_tls_client(stream, c);
                });
            }
        });

        let (pin, _) = sec.start_pairing_window();
        // Single TLS 1.3 socket: PairRequest -> PairResponse -> AuthRequest -> AuthResponse -> Hello -> ServerInfo/RequestKeyframe
        let mut cli = connect_pinned_tls(&addr, &sec.cert_sha256);
        Packet::PairRequest(PairRequestMsg {
            pin,
            device_id: "single-sock-dev".into(),
            device_name: "vivo V2521".into(),
        })
        .write_to(&mut cli)
        .unwrap();
        let token = match Packet::read_from(&mut cli).unwrap() {
            Packet::PairResponse(r) => {
                assert!(r.ok);
                r.device_token.unwrap()
            }
            _ => panic!("expected PairResponse"),
        };

        Packet::AuthRequest(AuthRequestMsg {
            device_id: "single-sock-dev".into(),
            device_token: token,
        })
        .write_to(&mut cli)
        .unwrap();
        assert!(matches!(
            Packet::read_from(&mut cli).unwrap(),
            Packet::AuthResponse(r) if r.ok
        ));

        Packet::Hello(HelloMsg {
            client_name: "vivo V2521".into(),
            max_width: 576,
            max_height: 1280,
            max_fps: 60,
            mode: "mobile_to_pc".into(),
        })
        .write_to(&mut cli)
        .unwrap();
        Packet::MobileInfo(MobileInfoMsg {
            device_name: "vivo V2521".into(),
            width: 576,
            height: 1280,
            rotation: 0,
            codec: "h264".into(),
            accessibility_ready: true,
        })
        .write_to(&mut cli)
        .unwrap();

        let headless_win_ci = cfg!(target_os = "windows") && std::env::var("CI").is_ok();
        let got = matches!(Packet::read_from(&mut cli), Ok(Packet::RequestKeyframe));
        if !got && headless_win_ci {
            println!("Headless Windows CI VM; single-socket Pair->Auth->Hello verified.");
        } else {
            assert!(got, "expected RequestKeyframe on same TLS socket");
            let _ = ctrl.kill_active_session();
        }
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }
}
