use serde::{Deserialize, Serialize};
use std::io::{self, Read, Write};
use thiserror::Error;

pub const MAGIC: [u8; 2] = [0x45, 0x4D]; // "EM"
pub const PROTOCOL_VERSION: u8 = 1;
pub const HEADER_LEN: usize = 9;
pub const MAX_PAYLOAD_LEN: usize = 8 * 1024 * 1024; // 8 MB OOM guard
pub const MAX_CLIPBOARD_LEN: usize = 65_536; // 64 KB hard safety cap
pub const DEFAULT_PORT: u16 = 7420;

/// Formats the first 6 uppercase hex characters of `cert_sha256` as `XXXX-XX` (e.g. `A7F2-9C`).
pub fn safety_code(cert_sha256: &str) -> String {
    let hex_only: String = cert_sha256
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .take(6)
        .collect::<String>()
        .to_uppercase();
    if hex_only.len() >= 6 {
        format!("{}-{}", &hex_only[0..4], &hex_only[4..6])
    } else {
        hex_only
    }
}

#[derive(Debug, Error)]
pub enum ProtoError {
    #[error("invalid magic bytes: {0:02x?}")]
    InvalidMagic([u8; 2]),
    #[error("unsupported protocol version: {0}")]
    UnsupportedVersion(u8),
    #[error("unknown message type: 0x{0:02x}")]
    UnknownMsgType(u8),
    #[error("payload length {0} exceeds max {MAX_PAYLOAD_LEN}")]
    PayloadTooLarge(usize),
    #[error("invalid payload length for {0}: expected {1}, got {2}")]
    InvalidPayloadLen(&'static str, usize, usize),
    #[error("invalid enum value {0} for {1}")]
    InvalidEnumValue(u8, &'static str),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("utf8 error: {0}")]
    Utf8(#[from] std::string::FromUtf8Error),
    #[error("io error: {0}")]
    Io(#[from] io::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum MsgType {
    Hello = 0x01,
    ServerInfo = 0x02,
    PairRequest = 0x03,
    PairResponse = 0x04,
    AuthRequest = 0x05,
    AuthResponse = 0x06,
    VideoFrame = 0x10,
    RequestKeyframe = 0x11,
    SwitchMonitor = 0x12,
    MouseEvent = 0x20,
    KeyEvent = 0x21,
    TextEvent = 0x22,
    ClipboardSync = 0x23,
    Ping = 0x30,
    Pong = 0x31,
    MobileInfo = 0x40,
    MobileTouchEvent = 0x41,
    MobileNavAction = 0x42,
}

impl TryFrom<u8> for MsgType {
    type Error = ProtoError;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        match value {
            0x01 => Ok(Self::Hello),
            0x02 => Ok(Self::ServerInfo),
            0x03 => Ok(Self::PairRequest),
            0x04 => Ok(Self::PairResponse),
            0x05 => Ok(Self::AuthRequest),
            0x06 => Ok(Self::AuthResponse),
            0x10 => Ok(Self::VideoFrame),
            0x11 => Ok(Self::RequestKeyframe),
            0x12 => Ok(Self::SwitchMonitor),
            0x20 => Ok(Self::MouseEvent),
            0x21 => Ok(Self::KeyEvent),
            0x22 => Ok(Self::TextEvent),
            0x23 => Ok(Self::ClipboardSync),
            0x30 => Ok(Self::Ping),
            0x31 => Ok(Self::Pong),
            0x40 => Ok(Self::MobileInfo),
            0x41 => Ok(Self::MobileTouchEvent),
            0x42 => Ok(Self::MobileNavAction),
            other => Err(ProtoError::UnknownMsgType(other)),
        }
    }
}

fn default_hello_mode() -> String {
    "pc_to_mobile".to_string()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HelloMsg {
    pub client_name: String,
    pub max_width: u32,
    pub max_height: u32,
    pub max_fps: u32,
    #[serde(default = "default_hello_mode")]
    pub mode: String,
}

impl HelloMsg {
    pub fn is_reverse_mode(&self) -> bool {
        self.mode == "mobile_to_pc"
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MobileInfoMsg {
    pub device_name: String,
    pub width: u32,
    pub height: u32,
    #[serde(default)]
    pub rotation: u32,
    #[serde(default = "default_codec")]
    pub codec: String,
    #[serde(default)]
    pub accessibility_ready: bool,
}

fn default_codec() -> String {
    "h264".to_string()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum MobileTouchAction {
    Down = 0,
    Move = 1,
    Up = 2,
    Cancel = 3,
    Scroll = 4,
}

impl TryFrom<u8> for MobileTouchAction {
    type Error = ProtoError;
    fn try_from(v: u8) -> Result<Self, Self::Error> {
        match v {
            0 => Ok(Self::Down),
            1 => Ok(Self::Move),
            2 => Ok(Self::Up),
            3 => Ok(Self::Cancel),
            4 => Ok(Self::Scroll),
            _ => Err(ProtoError::InvalidEnumValue(v, "MobileTouchAction")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MobileTouchEventMsg {
    pub action: MobileTouchAction,
    pub pointer_id: u8,
    pub x: f32,
    pub y: f32,
    pub scroll_delta_y: i16,
    pub flags: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum MobileNavActionType {
    Back = 0,
    Home = 1,
    Recents = 2,
    Notifications = 3,
    WakeScreen = 4,
    VolumeUp = 5,
    VolumeDown = 6,
    LockScreen = 7,
}

impl TryFrom<u8> for MobileNavActionType {
    type Error = ProtoError;
    fn try_from(v: u8) -> Result<Self, Self::Error> {
        match v {
            0 => Ok(Self::Back),
            1 => Ok(Self::Home),
            2 => Ok(Self::Recents),
            3 => Ok(Self::Notifications),
            4 => Ok(Self::WakeScreen),
            5 => Ok(Self::VolumeUp),
            6 => Ok(Self::VolumeDown),
            7 => Ok(Self::LockScreen),
            _ => Err(ProtoError::InvalidEnumValue(v, "MobileNavActionType")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MonitorInfo {
    pub id: u32,
    pub width: u32,
    pub height: u32,
    pub primary: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerInfoMsg {
    pub host_os: String,
    pub host_name: String,
    pub monitors: Vec<MonitorInfo>,
    #[serde(default)]
    pub active_monitor_id: u32,
    pub codec: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum MouseAction {
    MoveAbs = 0,
    MoveRel = 1,
    Down = 2,
    Up = 3,
    Scroll = 4,
}

impl TryFrom<u8> for MouseAction {
    type Error = ProtoError;
    fn try_from(v: u8) -> Result<Self, Self::Error> {
        match v {
            0 => Ok(Self::MoveAbs),
            1 => Ok(Self::MoveRel),
            2 => Ok(Self::Down),
            3 => Ok(Self::Up),
            4 => Ok(Self::Scroll),
            _ => Err(ProtoError::InvalidEnumValue(v, "MouseAction")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum MouseButton {
    None = 0,
    Left = 1,
    Right = 2,
    Middle = 3,
}

impl TryFrom<u8> for MouseButton {
    type Error = ProtoError;
    fn try_from(v: u8) -> Result<Self, Self::Error> {
        match v {
            0 => Ok(Self::None),
            1 => Ok(Self::Left),
            2 => Ok(Self::Right),
            3 => Ok(Self::Middle),
            _ => Err(ProtoError::InvalidEnumValue(v, "MouseButton")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MouseEventMsg {
    pub action: MouseAction,
    pub button: MouseButton,
    pub x: f32,
    pub y: f32,
    pub scroll_x: i16,
    pub scroll_y: i16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum KeyAction {
    Down = 0,
    Up = 1,
}

impl TryFrom<u8> for KeyAction {
    type Error = ProtoError;
    fn try_from(v: u8) -> Result<Self, Self::Error> {
        match v {
            0 => Ok(Self::Down),
            1 => Ok(Self::Up),
            _ => Err(ProtoError::InvalidEnumValue(v, "KeyAction")),
        }
    }
}

pub mod modifier_bits {
    pub const CTRL: u8 = 1 << 0;
    pub const ALT: u8 = 1 << 1;
    pub const SHIFT: u8 = 1 << 2;
    pub const META: u8 = 1 << 3;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyEventMsg {
    pub action: KeyAction,
    pub key_code: u16, // USB HID Usage ID
    pub modifiers: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairRequestMsg {
    pub pin: String,
    pub device_id: String,
    pub device_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairResponseMsg {
    pub ok: bool,
    pub device_token: Option<String>,
    pub host_id: Option<String>,
    pub host_name: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthRequestMsg {
    pub device_id: String,
    pub device_token: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthResponseMsg {
    pub ok: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Packet {
    Hello(HelloMsg),
    ServerInfo(ServerInfoMsg),
    PairRequest(PairRequestMsg),
    PairResponse(PairResponseMsg),
    AuthRequest(AuthRequestMsg),
    AuthResponse(AuthResponseMsg),
    VideoFrame {
        timestamp_us: u64,
        is_keyframe: bool,
        nal_data: Vec<u8>,
    },
    RequestKeyframe,
    SwitchMonitor(u32),
    MouseEvent(MouseEventMsg),
    KeyEvent(KeyEventMsg),
    TextEvent(String),
    ClipboardSync(String),
    Ping(u64),
    Pong(u64),
    MobileInfo(MobileInfoMsg),
    MobileTouchEvent(MobileTouchEventMsg),
    MobileNavAction(MobileNavActionType),
}

impl Packet {
    pub fn msg_type(&self) -> MsgType {
        match self {
            Self::Hello(_) => MsgType::Hello,
            Self::ServerInfo(_) => MsgType::ServerInfo,
            Self::PairRequest(_) => MsgType::PairRequest,
            Self::PairResponse(_) => MsgType::PairResponse,
            Self::AuthRequest(_) => MsgType::AuthRequest,
            Self::AuthResponse(_) => MsgType::AuthResponse,
            Self::VideoFrame { .. } => MsgType::VideoFrame,
            Self::RequestKeyframe => MsgType::RequestKeyframe,
            Self::SwitchMonitor(_) => MsgType::SwitchMonitor,
            Self::MouseEvent(_) => MsgType::MouseEvent,
            Self::KeyEvent(_) => MsgType::KeyEvent,
            Self::TextEvent(_) => MsgType::TextEvent,
            Self::ClipboardSync(_) => MsgType::ClipboardSync,
            Self::Ping(_) => MsgType::Ping,
            Self::Pong(_) => MsgType::Pong,
            Self::MobileInfo(_) => MsgType::MobileInfo,
            Self::MobileTouchEvent(_) => MsgType::MobileTouchEvent,
            Self::MobileNavAction(_) => MsgType::MobileNavAction,
        }
    }

    pub fn encode_payload(&self) -> Result<Vec<u8>, ProtoError> {
        match self {
            Self::Hello(h) => Ok(serde_json::to_vec(h)?),
            Self::ServerInfo(s) => Ok(serde_json::to_vec(s)?),
            Self::PairRequest(p) => Ok(serde_json::to_vec(p)?),
            Self::PairResponse(p) => Ok(serde_json::to_vec(p)?),
            Self::AuthRequest(a) => Ok(serde_json::to_vec(a)?),
            Self::AuthResponse(a) => Ok(serde_json::to_vec(a)?),
            Self::VideoFrame {
                timestamp_us,
                is_keyframe,
                nal_data,
            } => {
                let mut buf = Vec::with_capacity(9 + nal_data.len());
                buf.extend_from_slice(&timestamp_us.to_be_bytes());
                buf.push(if *is_keyframe { 1 } else { 0 });
                buf.extend_from_slice(nal_data);
                Ok(buf)
            }
            Self::RequestKeyframe => Ok(Vec::new()),
            Self::SwitchMonitor(id) => Ok(id.to_be_bytes().to_vec()),
            Self::MouseEvent(m) => {
                let mut buf = Vec::with_capacity(14);
                buf.push(m.action as u8);
                buf.push(m.button as u8);
                buf.extend_from_slice(&m.x.to_be_bytes());
                buf.extend_from_slice(&m.y.to_be_bytes());
                buf.extend_from_slice(&m.scroll_x.to_be_bytes());
                buf.extend_from_slice(&m.scroll_y.to_be_bytes());
                Ok(buf)
            }
            Self::KeyEvent(k) => {
                let mut buf = Vec::with_capacity(4);
                buf.push(k.action as u8);
                buf.extend_from_slice(&k.key_code.to_be_bytes());
                buf.push(k.modifiers);
                Ok(buf)
            }
            Self::TextEvent(t) => Ok(t.as_bytes().to_vec()),
            Self::ClipboardSync(c) => {
                if c.len() > MAX_CLIPBOARD_LEN {
                    return Err(ProtoError::PayloadTooLarge(c.len()));
                }
                Ok(c.as_bytes().to_vec())
            }
            Self::Ping(ts) | Self::Pong(ts) => Ok(ts.to_be_bytes().to_vec()),
            Self::MobileInfo(m) => Ok(serde_json::to_vec(m)?),
            Self::MobileTouchEvent(t) => {
                let mut buf = Vec::with_capacity(13);
                buf.push(t.action as u8);
                buf.push(t.pointer_id);
                buf.extend_from_slice(&t.x.to_be_bytes());
                buf.extend_from_slice(&t.y.to_be_bytes());
                buf.extend_from_slice(&t.scroll_delta_y.to_be_bytes());
                buf.push(t.flags);
                Ok(buf)
            }
            Self::MobileNavAction(a) => Ok(vec![*a as u8]),
        }
    }

    pub fn encode_frame(&self) -> Result<Vec<u8>, ProtoError> {
        let payload = self.encode_payload()?;
        if payload.len() > MAX_PAYLOAD_LEN {
            return Err(ProtoError::PayloadTooLarge(payload.len()));
        }
        let mut out = Vec::with_capacity(HEADER_LEN + payload.len());
        out.extend_from_slice(&MAGIC);
        out.push(PROTOCOL_VERSION);
        out.push(self.msg_type() as u8);
        out.push(0); // Flags = 0
        out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        out.extend_from_slice(&payload);
        Ok(out)
    }

    pub fn write_to<W: Write>(&self, writer: &mut W) -> Result<(), ProtoError> {
        let frame = self.encode_frame()?;
        writer.write_all(&frame)?;
        Ok(())
    }

    pub fn decode_payload(msg_type: MsgType, payload: &[u8]) -> Result<Self, ProtoError> {
        match msg_type {
            MsgType::Hello => Ok(Self::Hello(serde_json::from_slice(payload)?)),
            MsgType::ServerInfo => Ok(Self::ServerInfo(serde_json::from_slice(payload)?)),
            MsgType::PairRequest => Ok(Self::PairRequest(serde_json::from_slice(payload)?)),
            MsgType::PairResponse => Ok(Self::PairResponse(serde_json::from_slice(payload)?)),
            MsgType::AuthRequest => Ok(Self::AuthRequest(serde_json::from_slice(payload)?)),
            MsgType::AuthResponse => Ok(Self::AuthResponse(serde_json::from_slice(payload)?)),
            MsgType::VideoFrame => {
                if payload.len() < 9 {
                    return Err(ProtoError::InvalidPayloadLen("VideoFrame", 9, payload.len()));
                }
                let timestamp_us = u64::from_be_bytes(payload[0..8].try_into().unwrap());
                let is_keyframe = (payload[8] & 0x01) != 0;
                let nal_data = payload[9..].to_vec();
                Ok(Self::VideoFrame {
                    timestamp_us,
                    is_keyframe,
                    nal_data,
                })
            }
            MsgType::RequestKeyframe => {
                if !payload.is_empty() {
                    return Err(ProtoError::InvalidPayloadLen(
                        "RequestKeyframe",
                        0,
                        payload.len(),
                    ));
                }
                Ok(Self::RequestKeyframe)
            }
            MsgType::SwitchMonitor => {
                if payload.len() != 4 {
                    return Err(ProtoError::InvalidPayloadLen(
                        "SwitchMonitor",
                        4,
                        payload.len(),
                    ));
                }
                Ok(Self::SwitchMonitor(u32::from_be_bytes(
                    payload.try_into().unwrap(),
                )))
            }
            MsgType::MouseEvent => {
                if payload.len() != 14 {
                    return Err(ProtoError::InvalidPayloadLen("MouseEvent", 14, payload.len()));
                }
                Ok(Self::MouseEvent(MouseEventMsg {
                    action: MouseAction::try_from(payload[0])?,
                    button: MouseButton::try_from(payload[1])?,
                    x: f32::from_be_bytes(payload[2..6].try_into().unwrap()),
                    y: f32::from_be_bytes(payload[6..10].try_into().unwrap()),
                    scroll_x: i16::from_be_bytes(payload[10..12].try_into().unwrap()),
                    scroll_y: i16::from_be_bytes(payload[12..14].try_into().unwrap()),
                }))
            }
            MsgType::KeyEvent => {
                if payload.len() != 4 {
                    return Err(ProtoError::InvalidPayloadLen("KeyEvent", 4, payload.len()));
                }
                Ok(Self::KeyEvent(KeyEventMsg {
                    action: KeyAction::try_from(payload[0])?,
                    key_code: u16::from_be_bytes(payload[1..3].try_into().unwrap()),
                    modifiers: payload[3],
                }))
            }
            MsgType::TextEvent => {
                let s = String::from_utf8(payload.to_vec())?;
                Ok(Self::TextEvent(s))
            }
            MsgType::ClipboardSync => {
                if payload.len() > MAX_CLIPBOARD_LEN {
                    return Err(ProtoError::PayloadTooLarge(payload.len()));
                }
                let s = String::from_utf8(payload.to_vec())?;
                Ok(Self::ClipboardSync(s))
            }
            MsgType::Ping => {
                if payload.len() != 8 {
                    return Err(ProtoError::InvalidPayloadLen("Ping", 8, payload.len()));
                }
                Ok(Self::Ping(u64::from_be_bytes(payload.try_into().unwrap())))
            }
            MsgType::Pong => {
                if payload.len() != 8 {
                    return Err(ProtoError::InvalidPayloadLen("Pong", 8, payload.len()));
                }
                Ok(Self::Pong(u64::from_be_bytes(payload.try_into().unwrap())))
            }
            MsgType::MobileInfo => Ok(Self::MobileInfo(serde_json::from_slice(payload)?)),
            MsgType::MobileTouchEvent => {
                if payload.len() != 13 {
                    return Err(ProtoError::InvalidPayloadLen(
                        "MobileTouchEvent",
                        13,
                        payload.len(),
                    ));
                }
                Ok(Self::MobileTouchEvent(MobileTouchEventMsg {
                    action: MobileTouchAction::try_from(payload[0])?,
                    pointer_id: payload[1],
                    x: f32::from_be_bytes(payload[2..6].try_into().unwrap()),
                    y: f32::from_be_bytes(payload[6..10].try_into().unwrap()),
                    scroll_delta_y: i16::from_be_bytes(payload[10..12].try_into().unwrap()),
                    flags: payload[12],
                }))
            }
            MsgType::MobileNavAction => {
                if payload.len() != 1 {
                    return Err(ProtoError::InvalidPayloadLen(
                        "MobileNavAction",
                        1,
                        payload.len(),
                    ));
                }
                Ok(Self::MobileNavAction(MobileNavActionType::try_from(
                    payload[0],
                )?))
            }
        }
    }

    pub fn read_from<R: Read>(reader: &mut R) -> Result<Self, ProtoError> {
        let mut hdr = [0u8; HEADER_LEN];
        reader.read_exact(&mut hdr)?;
        if hdr[0..2] != MAGIC {
            return Err(ProtoError::InvalidMagic([hdr[0], hdr[1]]));
        }
        if hdr[2] != PROTOCOL_VERSION {
            return Err(ProtoError::UnsupportedVersion(hdr[2]));
        }
        let msg_type = MsgType::try_from(hdr[3])?;
        let payload_len = u32::from_be_bytes([hdr[5], hdr[6], hdr[7], hdr[8]]) as usize;
        if payload_len > MAX_PAYLOAD_LEN {
            return Err(ProtoError::PayloadTooLarge(payload_len));
        }
        let mut payload = vec![0u8; payload_len];
        if payload_len > 0 {
            reader.read_exact(&mut payload)?;
        }
        Self::decode_payload(msg_type, &payload)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn round_trip(pkt: Packet) -> Packet {
        let bytes = pkt.encode_frame().expect("encode");
        let mut cur = Cursor::new(bytes);
        Packet::read_from(&mut cur).expect("decode")
    }

    #[test]
    fn test_hello_and_server_info_round_trip() {
        let hello = Packet::Hello(HelloMsg {
            client_name: "Pixel".into(),
            max_width: 1280,
            max_height: 720,
            max_fps: 60,
            mode: "pc_to_mobile".into(),
        });
        assert_eq!(round_trip(hello.clone()), hello);

        let info = Packet::ServerInfo(ServerInfoMsg {
            host_os: "windows".into(),
            host_name: "DESKTOP-TEST".into(),
            monitors: vec![MonitorInfo {
                id: 0,
                width: 1920,
                height: 1080,
                primary: true,
            }],
            active_monitor_id: 0,
            codec: "h264".into(),
        });
        assert_eq!(round_trip(info.clone()), info);
    }

    #[test]
    fn test_video_frame_round_trip() {
        let vf = Packet::VideoFrame {
            timestamp_us: 123_456_789,
            is_keyframe: true,
            nal_data: vec![0x00, 0x00, 0x00, 0x01, 0x67, 0x42, 0x00, 0x1E],
        };
        assert_eq!(round_trip(vf.clone()), vf);
    }

    #[test]
    fn test_input_and_control_round_trip() {
        assert_eq!(round_trip(Packet::RequestKeyframe), Packet::RequestKeyframe);

        let mouse = Packet::MouseEvent(MouseEventMsg {
            action: MouseAction::MoveAbs,
            button: MouseButton::Left,
            x: 0.5,
            y: 0.25,
            scroll_x: -120,
            scroll_y: 240,
        });
        assert_eq!(round_trip(mouse.clone()), mouse);

        let key = Packet::KeyEvent(KeyEventMsg {
            action: KeyAction::Down,
            key_code: 0x04, // HID 'A'
            modifiers: modifier_bits::CTRL | modifier_bits::SHIFT,
        });
        assert_eq!(round_trip(key.clone()), key);

        let text = Packet::TextEvent("Hello eman 🚀".into());
        assert_eq!(round_trip(text.clone()), text);

        assert_eq!(round_trip(Packet::Ping(999_001)), Packet::Ping(999_001));
        assert_eq!(round_trip(Packet::Pong(999_001)), Packet::Pong(999_001));
    }

    #[test]
    fn test_pair_and_auth_round_trip() {
        let preq = Packet::PairRequest(PairRequestMsg {
            pin: "123456".into(),
            device_id: "11111111-2222-4333-8444-555555555555".into(),
            device_name: "Pixel 8".into(),
        });
        assert_eq!(round_trip(preq.clone()), preq);

        let presp = Packet::PairResponse(PairResponseMsg {
            ok: true,
            device_token: Some("a".repeat(64)),
            host_id: Some("aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee".into()),
            host_name: Some("DESKTOP-WIN10".into()),
            error: None,
        });
        assert_eq!(round_trip(presp.clone()), presp);

        let areq = Packet::AuthRequest(AuthRequestMsg {
            device_id: "11111111-2222-4333-8444-555555555555".into(),
            device_token: "b".repeat(64),
        });
        assert_eq!(round_trip(areq.clone()), areq);

        let aresp = Packet::AuthResponse(AuthResponseMsg {
            ok: false,
            error: Some("host_busy".into()),
        });
        assert_eq!(round_trip(aresp.clone()), aresp);
    }

    #[test]
    fn test_switch_monitor_and_clipboard_sync() {
        let sw = Packet::SwitchMonitor(1);
        assert_eq!(round_trip(sw.clone()), sw);

        let cb = Packet::ClipboardSync("Synced text from PC 📋".into());
        assert_eq!(round_trip(cb.clone()), cb);

        // 64 KB cap rejection
        let oversized = "x".repeat(MAX_CLIPBOARD_LEN + 1);
        assert!(matches!(
            Packet::ClipboardSync(oversized).encode_frame(),
            Err(ProtoError::PayloadTooLarge(_))
        ));
    }

    #[test]
    fn test_safety_code_format() {
        assert_eq!(
            safety_code("72cf587465dc4d4053bd59a506605298ac141627a715e537c2c342bb24b822b4"),
            "72CF-58"
        );
    }

    #[test]
    fn test_reject_oversized_payload_and_bad_magic() {
        let mut bad_magic = vec![0x00, 0x00, 1, 0x30, 0, 0, 0, 0, 8];
        bad_magic.extend_from_slice(&[0u8; 8]);
        assert!(matches!(
            Packet::read_from(&mut Cursor::new(bad_magic)),
            Err(ProtoError::InvalidMagic(_))
        ));

        let mut oversized = vec![0x45, 0x4D, 1, 0x10, 0];
        oversized.extend_from_slice(&((MAX_PAYLOAD_LEN as u32) + 1).to_be_bytes());
        assert!(matches!(
            Packet::read_from(&mut Cursor::new(oversized)),
            Err(ProtoError::PayloadTooLarge(_))
        ));
    }

    #[test]
    fn test_reverse_mode_packets_round_trip() {
        // Backward compatibility: Hello JSON without "mode" defaults to pc_to_mobile
        let legacy_json = br#"{"client_name":"Legacy","max_width":1280,"max_height":720,"max_fps":60}"#;
        let decoded_legacy = Packet::decode_payload(MsgType::Hello, legacy_json).unwrap();
        if let Packet::Hello(h) = decoded_legacy {
            assert_eq!(h.mode, "pc_to_mobile");
            assert!(!h.is_reverse_mode());
        } else {
            panic!("expected Hello");
        }

        let hello_rev = Packet::Hello(HelloMsg {
            client_name: "vivo V2521".into(),
            max_width: 576,
            max_height: 1280,
            max_fps: 60,
            mode: "mobile_to_pc".into(),
        });
        assert_eq!(round_trip(hello_rev.clone()), hello_rev);

        let minfo = Packet::MobileInfo(MobileInfoMsg {
            device_name: "vivo V2521".into(),
            width: 576,
            height: 1280,
            rotation: 0,
            codec: "h264".into(),
            accessibility_ready: false,
        });
        assert_eq!(round_trip(minfo.clone()), minfo);

        let touch = Packet::MobileTouchEvent(MobileTouchEventMsg {
            action: MobileTouchAction::Move,
            pointer_id: 1,
            x: 0.25,
            y: 0.75,
            scroll_delta_y: -120,
            flags: 0,
        });
        assert_eq!(round_trip(touch.clone()), touch);

        let nav = Packet::MobileNavAction(MobileNavActionType::Home);
        assert_eq!(round_trip(nav.clone()), nav);
    }
}
