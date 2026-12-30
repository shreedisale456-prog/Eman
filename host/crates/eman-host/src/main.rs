use anyhow::Result;
use eman_core::{
    AdaptiveFpsController, EncoderConfig, FrameDropQueue, HostService,
};
use eman_proto::{Packet, ServerInfoMsg, DEFAULT_PORT};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[cfg(target_os = "windows")]
fn active_service() -> Box<dyn HostService> {
    Box::new(eman_win::WinHostService)
}

#[cfg(target_os = "macos")]
fn active_service() -> Box<dyn HostService> {
    Box::new(eman_mac::MacHostService)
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

fn handle_client(mut stream: TcpStream) -> Result<()> {
    stream.set_nodelay(true)?;
    let svc = active_service();

    let hello = match Packet::read_from(&mut stream)? {
        Packet::Hello(h) => h,
        other => anyhow::bail!("expected Hello, got {:?}", other.msg_type()),
    };
    tracing::info!(
        "Client connected: {} ({}x{} @ {}fps)",
        hello.client_name,
        hello.max_width,
        hello.max_height,
        hello.max_fps
    );

    let mut capturer = svc.create_capturer()?;
    let mon = capturer.primary_monitor()?;
    let host_name = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "eman-host".into());
    let server_info = Packet::ServerInfo(ServerInfoMsg {
        host_os: svc.host_os().into(),
        host_name,
        monitors: vec![mon.clone()],
        codec: "h264".into(),
    });
    server_info.write_to(&mut stream)?;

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

    let queue = Arc::new(FrameDropQueue::new(2));
    let running = Arc::new(AtomicBool::new(true));

    let q_cap = queue.clone();
    let r_cap = running.clone();
    let cap_thread = std::thread::spawn(move || {
        let mut fps_ctrl = AdaptiveFpsController::new(target_fps);
        let mut last_frame = None;
        while r_cap.load(Ordering::Relaxed) {
            match capturer.capture_frame(16) {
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
                match encoder.encode(frame) {
                    Ok(pkts) => {
                        for p in pkts {
                            q_cap.push(p);
                        }
                    }
                    Err(e) => {
                        tracing::error!("encode error: {e:?}");
                    }
                }
            }
        }
    });

    let mut writer_stream = stream.try_clone()?;
    let q_write = queue.clone();
    let r_write = running.clone();
    let write_thread = std::thread::spawn(move || {
        while r_write.load(Ordering::Relaxed) {
            if let Some(pkt) = q_write.pop_timeout(Duration::from_millis(100)) {
                let wire = Packet::VideoFrame {
                    timestamp_us: pkt.timestamp_us,
                    is_keyframe: pkt.is_keyframe,
                    nal_data: pkt.annex_b_data,
                };
                if wire.write_to(&mut writer_stream).is_err() {
                    r_write.store(false, Ordering::Relaxed);
                    break;
                }
            }
        }
    });

    let mut input = svc.create_input_injector()?;
    while running.load(Ordering::Relaxed) {
        match Packet::read_from(&mut stream) {
            Ok(Packet::RequestKeyframe) => queue.request_idr(),
            Ok(Packet::MouseEvent(m)) => {
                let _ = input.handle_mouse(m);
            }
            Ok(Packet::KeyEvent(k)) => {
                let _ = input.handle_key(k);
            }
            Ok(Packet::TextEvent(t)) => {
                let _ = input.handle_text(&t);
            }
            Ok(Packet::Ping(ts)) => {
                let _ = Packet::Pong(ts).write_to(&mut stream);
            }
            Ok(_) => {}
            Err(_) => {
                running.store(false, Ordering::Relaxed);
                break;
            }
        }
    }

    let _ = input.release_all_keys();
    running.store(false, Ordering::Relaxed);
    queue.close();
    let _ = cap_thread.join();
    let _ = write_thread.join();
    tracing::info!("Client disconnected cleanly; all held keys released.");
    Ok(())
}

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let args: Vec<String> = std::env::args().collect();
    if let Some(pos) = args.iter().position(|a| a == "--bench") {
        let count = args
            .get(pos + 1)
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(150);
        return run_bench(count);
    }

    // STRICTLY bind to 127.0.0.1:7420 ONLY (NEVER 0.0.0.0 in Phase 1)
    let addr = format!("127.0.0.1:{DEFAULT_PORT}");
    let listener = TcpListener::bind(&addr)?;
    tracing::info!("eman-host listening strictly on {addr} (USB Direct / loopback only)");

    for conn in listener.incoming() {
        match conn {
            Ok(stream) => {
                if let Err(e) = handle_client(stream) {
                    tracing::warn!("Session ended: {e:?}");
                }
            }
            Err(e) => tracing::error!("Accept error: {e:?}"),
        }
    }
    Ok(())
}
