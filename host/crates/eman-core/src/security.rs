use anyhow::{Context, Result};
use rand::Rng;
use rcgen::{CertificateParams, DistinguishedName, KeyPair, PKCS_ECDSA_P256_SHA256};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::ServerConfig;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::net::{IpAddr, Ipv4Addr, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use subtle::ConstantTimeEq;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostConfig {
    pub host_id: String,
    pub host_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PairedDevice {
    pub device_id: String,
    pub device_name: String,
    pub token_sha256: String,
    pub paired_at_epoch_sec: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QrPairingPayload {
    pub v: u32,
    pub host_id: String,
    pub host_name: String,
    pub addrs: Vec<String>,
    pub port: u16,
    pub cert_sha256: String,
    pub pin: String,
}

pub struct ActivePin {
    pub pin: String,
    pub expires_at: Instant,
    pub failed_attempts: u8,
}

pub struct SecurityStore {
    data_dir: PathBuf,
    pub host_config: HostConfig,
    pub cert_sha256: String,
    pub tls_config: Arc<ServerConfig>,
    paired_devices: Mutex<Vec<PairedDevice>>,
    active_pin: Mutex<Option<ActivePin>>,
}

impl SecurityStore {
    pub fn default_data_dir() -> PathBuf {
        if let Ok(appdata) = std::env::var("APPDATA") {
            PathBuf::from(appdata).join("eman")
        } else if let Ok(home) = std::env::var("HOME") {
            PathBuf::from(home).join(".eman")
        } else {
            PathBuf::from(".eman")
        }
    }

    #[allow(deprecated)]
    pub fn load_or_init(data_dir: Option<PathBuf>) -> Result<Arc<Self>> {
        let dir = data_dir.unwrap_or_else(Self::default_data_dir);
        fs::create_dir_all(&dir).context("create data_dir")?;

        let cfg_path = dir.join("host_config.json");
        let host_config = if cfg_path.exists() {
            let s = fs::read_to_string(&cfg_path)?;
            serde_json::from_str(&s)?
        } else {
            let host_name = std::env::var("COMPUTERNAME")
                .or_else(|_| std::env::var("HOSTNAME"))
                .unwrap_or_else(|_| "eman-host".into());
            let hc = HostConfig {
                host_id: Uuid::new_v4().to_string(),
                host_name,
            };
            fs::write(&cfg_path, serde_json::to_string_pretty(&hc)?)?;
            hc
        };

        let cert_path = dir.join("host_cert.pem");
        let key_path = dir.join("host_key.pem");
        let (cert_der, key_der) = load_or_create_p256_cert(&cert_path, &key_path, &host_config.host_name)?;
        let cert_sha256 = sha256_hex(cert_der.as_ref());

        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let tls_config = ServerConfig::builder_with_provider(provider)
            .with_protocol_versions(&[&rustls::version::TLS13])?
            .with_no_client_auth()
            .with_single_cert(vec![cert_der], key_der)
            .context("build TLS 1.3 ServerConfig")?;

        let devices_path = dir.join("paired_devices.json");
        let devices: Vec<PairedDevice> = if devices_path.exists() {
            let s = fs::read_to_string(&devices_path)?;
            serde_json::from_str(&s).unwrap_or_default()
        } else {
            fs::write(&devices_path, "[]")?;
            Vec::new()
        };

        Ok(Arc::new(Self {
            data_dir: dir,
            host_config,
            cert_sha256,
            tls_config: Arc::new(tls_config),
            paired_devices: Mutex::new(devices),
            active_pin: Mutex::new(None),
        }))
    }

    pub fn start_pairing_window(&self) -> (String, Instant) {
        let mut rng = rand::thread_rng();
        let pin_num: u32 = rng.gen_range(0..1_000_000);
        let pin = format!("{pin_num:06}");
        let expires_at = Instant::now() + Duration::from_secs(120);
        let mut guard = self.active_pin.lock().unwrap();
        *guard = Some(ActivePin {
            pin: pin.clone(),
            expires_at,
            failed_attempts: 0,
        });
        (pin, expires_at)
    }

    pub fn active_pin_remaining_secs(&self) -> Option<(String, u64)> {
        let mut guard = self.active_pin.lock().unwrap();
        if let Some(ref ap) = *guard {
            let now = Instant::now();
            if now >= ap.expires_at {
                *guard = None;
                return None;
            }
            let rem = ap.expires_at.duration_since(now).as_secs();
            return Some((ap.pin.clone(), rem));
        }
        None
    }

    pub fn qr_payload_json(&self, port: u16, pin: &str) -> Result<String> {
        let payload = QrPairingPayload {
            v: 1,
            host_id: self.host_config.host_id.clone(),
            host_name: self.host_config.host_name.clone(),
            addrs: detect_local_ipv4_addrs(),
            port,
            cert_sha256: self.cert_sha256.clone(),
            pin: pin.to_string(),
        };
        Ok(serde_json::to_string(&payload)?)
    }

    /// Validates a PairRequest against the active 120s one-time PIN.
    /// Burns the PIN on 1 success OR 5 failures OR expiry.
    pub fn try_pair(&self, pin: &str, device_id: &str, device_name: &str) -> Result<String, &'static str> {
        let mut pin_guard = self.active_pin.lock().unwrap();
        let ap = pin_guard.as_mut().ok_or("no_active_pairing")?;

        if Instant::now() >= ap.expires_at {
            *pin_guard = None;
            return Err("pin_expired");
        }

        let matched = pin.as_bytes().len() == ap.pin.as_bytes().len()
            && bool::from(pin.as_bytes().ct_eq(ap.pin.as_bytes()));

        if !matched {
            ap.failed_attempts += 1;
            if ap.failed_attempts >= 5 {
                *pin_guard = None;
                return Err("pin_burned");
            }
            return Err("invalid_pin");
        }

        // Burn PIN immediately on 1st successful pairing
        *pin_guard = None;
        drop(pin_guard);

        let mut token_bytes = [0u8; 32];
        rand::thread_rng().fill(&mut token_bytes);
        let raw_token = hex::encode(token_bytes);
        let token_hash = sha256_hex(raw_token.as_bytes());
        let now_sec = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);

        let mut devs = self.paired_devices.lock().unwrap();
        devs.retain(|d| d.device_id != device_id);
        devs.push(PairedDevice {
            device_id: device_id.to_string(),
            device_name: device_name.to_string(),
            token_sha256: token_hash,
            paired_at_epoch_sec: now_sec,
        });
        let _ = self.save_devices_locked(&devs);
        Ok(raw_token)
    }

    pub fn verify_auth(&self, device_id: &str, raw_token: &str) -> Option<String> {
        let candidate_hash = sha256_hex(raw_token.as_bytes());
        let devs = self.paired_devices.lock().unwrap();
        for d in devs.iter() {
            if d.device_id == device_id
                && bool::from(
                    candidate_hash
                        .as_bytes()
                        .ct_eq(d.token_sha256.as_bytes()),
                )
            {
                return Some(d.device_name.clone());
            }
        }
        None
    }

    pub fn list_paired_devices(&self) -> Vec<PairedDevice> {
        self.paired_devices.lock().unwrap().clone()
    }

    pub fn revoke_device(&self, device_id: &str) -> bool {
        let mut devs = self.paired_devices.lock().unwrap();
        let before = devs.len();
        devs.retain(|d| d.device_id != device_id);
        let removed = devs.len() < before;
        if removed {
            let _ = self.save_devices_locked(&devs);
        }
        removed
    }

    fn save_devices_locked(&self, devs: &[PairedDevice]) -> Result<()> {
        let path = self.data_dir.join("paired_devices.json");
        fs::write(path, serde_json::to_string_pretty(devs)?)?;
        Ok(())
    }
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

fn load_or_create_p256_cert(
    cert_path: &Path,
    key_path: &Path,
    host_name: &str,
) -> Result<(CertificateDer<'static>, PrivateKeyDer<'static>)> {
    if cert_path.exists() && key_path.exists() {
        let cert_pem = fs::read_to_string(cert_path)?;
        let key_pem = fs::read_to_string(key_path)?;
        if let (Some(cert_der), Some(key_der)) = (
            pem_to_der(&cert_pem, "CERTIFICATE"),
            pem_to_der(&key_pem, "PRIVATE KEY"),
        ) {
            return Ok((
                CertificateDer::from(cert_der),
                PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key_der)),
            ));
        }
    }

    // Generate persistent ECDSA P-256 (secp256r1) cert for Android TrustManager compatibility
    let mut params = CertificateParams::new(vec![host_name.to_string(), "localhost".into()])?;
    let mut dn = DistinguishedName::new();
    dn.push(rcgen::DnType::CommonName, host_name);
    params.distinguished_name = dn;
    let key_pair = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256)?;
    let cert = params.self_signed(&key_pair)?;

    fs::write(cert_path, cert.pem())?;
    fs::write(key_path, key_pair.serialize_pem())?;

    let cert_der = CertificateDer::from(cert.der().to_vec());
    let key_der = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key_pair.serialize_der()));
    Ok((cert_der, key_der))
}

fn pem_to_der(pem: &str, label: &str) -> Option<Vec<u8>> {
    let begin = format!("-----BEGIN {label}-----");
    let end = format!("-----END {label}-----");
    let start = pem.find(&begin)? + begin.len();
    let stop = pem[start..].find(&end)? + start;
    let b64: String = pem[start..stop].chars().filter(|c| !c.is_whitespace()).collect();
    base64_decode(&b64)
}

fn base64_decode(input: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buf = 0u32;
    let mut bits = 0u8;
    for ch in input.bytes() {
        let val = match ch {
            b'A'..=b'Z' => ch - b'A',
            b'a'..=b'z' => ch - b'a' + 26,
            b'0'..=b'9' => ch - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            _ => return None,
        };
        buf = (buf << 6) | (val as u32);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
        }
    }
    Some(out)
}

pub fn detect_local_ipv4_addrs() -> Vec<String> {
    let mut addrs = Vec::new();
    // Primary outbound LAN IP via UDP socket connect trick (no packets sent)
    if let Ok(sock) = UdpSocket::bind("0.0.0.0:0") {
        if sock.connect("8.8.8.8:80").is_ok() {
            if let Ok(local) = sock.local_addr() {
                if let IpAddr::V4(v4) = local.ip() {
                    if !v4.is_loopback() {
                        addrs.push(v4.to_string());
                    }
                }
            }
        }
    }
    // Check Tailscale CGNAT (100.64.0.0/10) or additional interface IPs via if-addrs
    if let Ok(ifaces) = if_addrs::get_if_addrs() {
        for iface in ifaces {
            if let IpAddr::V4(v4) = iface.ip() {
                if !v4.is_loopback() && !v4.is_link_local() && !is_apipa(v4) {
                    let s = v4.to_string();
                    if !addrs.contains(&s) {
                        addrs.push(s);
                    }
                }
            }
        }
    }
    addrs
}

fn is_apipa(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    o[0] == 169 && o[1] == 254
}

pub fn classify_peer_route(ip: IpAddr) -> &'static str {
    match ip {
        IpAddr::V4(v4) if v4.is_loopback() => "USB",
        IpAddr::V4(v4) => {
            let o = v4.octets();
            // Tailscale 100.64.0.0/10
            if o[0] == 100 && (o[1] >= 64 && o[1] <= 127) {
                "WAN"
            } else if v4.is_private() {
                "LAN"
            } else {
                "WAN"
            }
        }
        IpAddr::V6(v6) if v6.is_loopback() => "USB",
        IpAddr::V6(_) => "WAN",
    }
}

pub fn start_mdns_advertiser(
    host_id: &str,
    host_name: &str,
    host_os: &str,
    port: u16,
) -> Result<mdns_sd::ServiceDaemon> {
    let mdns = mdns_sd::ServiceDaemon::new().context("start mdns-sd daemon")?;
    let service_type = "_eman._tcp.local.";
    let instance_name = format!("eman-{}", &host_id[..8.min(host_id.len())]);
    let host_fqdn = format!("{host_name}.local.");
    let properties = [
        ("v", "1"),
        ("host_id", host_id),
        ("host_name", host_name),
        ("host_os", host_os),
    ];
    let info = mdns_sd::ServiceInfo::new(
        service_type,
        &instance_name,
        &host_fqdn,
        "",
        port,
        &properties[..],
    )?
    .enable_addr_auto();
    mdns.register(info)?;
    Ok(mdns)
}
