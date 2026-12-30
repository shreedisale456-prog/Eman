use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ViewportRect {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
}

/// Computes the centered aspect-preserving video viewport rectangle inside `(0, 0, win_w, win_h - bar_h)`.
pub fn compute_video_viewport(
    win_w: i32,
    win_h: i32,
    bar_h: i32,
    video_w: u32,
    video_h: u32,
) -> Option<ViewportRect> {
    let avail_w = win_w.max(0);
    let avail_h = (win_h - bar_h).max(0);
    if avail_w == 0 || avail_h == 0 || video_w == 0 || video_h == 0 {
        return None;
    }
    let scale = (avail_w as f64 / video_w as f64).min(avail_h as f64 / video_h as f64);
    let draw_w = ((video_w as f64 * scale).round() as i32).clamp(1, avail_w);
    let draw_h = ((video_h as f64 * scale).round() as i32).clamp(1, avail_h);
    let left = (avail_w - draw_w) / 2;
    let top = (avail_h - draw_h) / 2;
    Some(ViewportRect {
        left,
        top,
        width: draw_w,
        height: draw_h,
    })
}

/// Maps client-area `(client_x, client_y)` to normalized `(0.0..=1.0, 0.0..=1.0)` phone coordinates.
/// Returns `None` when outside the video viewport rect or inside the bottom `bar_h` nav bar.
pub fn map_client_point_to_phone(
    client_x: i32,
    client_y: i32,
    win_w: i32,
    win_h: i32,
    bar_h: i32,
    video_w: u32,
    video_h: u32,
) -> Option<(f32, f32)> {
    let vp = compute_video_viewport(win_w, win_h, bar_h, video_w, video_h)?;
    if client_x < vp.left
        || client_x >= vp.left + vp.width
        || client_y < vp.top
        || client_y >= vp.top + vp.height
    {
        return None;
    }
    let nx = ((client_x - vp.left) as f32 / (vp.width.max(1) as f32)).clamp(0.0, 1.0);
    let ny = ((client_y - vp.top) as f32 / (vp.height.max(1) as f32)).clamp(0.0, 1.0);
    Some((nx, ny))
}

/// Coalesces high-rate Move events while left button is held to max ~80 Hz (`min_interval = 12ms`),
/// always allowing immediate emission on `flush` (Up/Cancel).
pub struct TouchMoveThrottler {
    min_interval: Duration,
    last_emit: Option<Instant>,
    pending: Option<(f32, f32)>,
}

impl TouchMoveThrottler {
    pub fn new(min_interval_ms: u64) -> Self {
        Self {
            min_interval: Duration::from_millis(min_interval_ms.max(1)),
            last_emit: None,
            pending: None,
        }
    }

    pub fn reset(&mut self) {
        self.last_emit = None;
        self.pending = None;
    }

    pub fn on_move(&mut self, x: f32, y: f32, now: Instant) -> Option<(f32, f32)> {
        match self.last_emit {
            None => {
                self.last_emit = Some(now);
                self.pending = None;
                Some((x, y))
            }
            Some(prev) if now.duration_since(prev) >= self.min_interval => {
                self.last_emit = Some(now);
                self.pending = None;
                Some((x, y))
            }
            _ => {
                self.pending = Some((x, y));
                None
            }
        }
    }

    pub fn flush(&mut self) -> Option<(f32, f32)> {
        self.pending.take()
    }
}

/// Normalizes Win32 `WM_MOUSEWHEEL` delta (`±120` per notch) into `ScrollDeltaY: i16`.
pub fn normalize_wheel_delta(raw_wheel_delta: i16) -> i16 {
    raw_wheel_delta.clamp(-1200, 1200)
}

/// Maps Win32 Virtual-Key code (`VK_*`) + modifier state to `(usb_hid_usage_id, modifiers_bitmask)`.
/// Modifiers bitmask: `1=Ctrl, 2=Alt, 4=Shift, 8=Meta`.
pub fn win32_vk_to_hid(vk: u16, ctrl: bool, alt: bool, shift: bool, meta: bool) -> Option<(u16, u8)> {
    let mut mods = 0u8;
    if ctrl {
        mods |= 1;
    }
    if alt {
        mods |= 2;
    }
    if shift {
        mods |= 4;
    }
    if meta {
        mods |= 8;
    }

    let hid = match vk {
        0x08 => 0x2A, // VK_BACK -> Backspace
        0x09 => 0x2B, // VK_TAB -> Tab
        0x0D => 0x28, // VK_RETURN -> Enter
        0x1B => 0x29, // VK_ESCAPE -> Escape
        0x24 => 0x4A, // VK_HOME -> Home
        0x23 => 0x4D, // VK_END -> End
        0x25 => 0x50, // VK_LEFT -> LeftArrow
        0x26 => 0x52, // VK_UP -> UpArrow
        0x27 => 0x4F, // VK_RIGHT -> RightArrow
        0x28 => 0x51, // VK_DOWN -> DownArrow
        0x2E => 0x4C, // VK_DELETE -> Delete
        0x41 if ctrl => 0x04, // Ctrl+A
        0x43 if ctrl => 0x06, // Ctrl+C
        0x56 if ctrl => 0x19, // Ctrl+V
        0x58 if ctrl => 0x1B, // Ctrl+X
        _ => return None,
    };
    Some((hid, mods))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_viewport_hit_testing_portrait_and_letterbox() {
        // 400x636 window, 36px bar -> 400x600 video area, 576x1280 portrait -> draw_w=270, draw_h=600, left=65..335
        assert_eq!(map_client_point_to_phone(10, 300, 400, 636, 36, 576, 1280), None);
        assert_eq!(map_client_point_to_phone(200, 610, 400, 636, 36, 576, 1280), None);
        let center = map_client_point_to_phone(200, 300, 400, 636, 36, 576, 1280).unwrap();
        assert!((center.0 - 0.5).abs() < 0.02);
        assert!((center.1 - 0.5).abs() < 0.02);
    }

    #[test]
    fn test_viewport_hit_testing_landscape() {
        // 800x436 window, 36px bar -> 800x400 video area, 1280x576 landscape -> draw_w=800, draw_h=360, top=20..380
        assert_eq!(map_client_point_to_phone(400, 5, 800, 436, 36, 1280, 576), None);
        assert_eq!(map_client_point_to_phone(400, 410, 800, 436, 36, 1280, 576), None);
        let mid = map_client_point_to_phone(400, 200, 800, 436, 36, 1280, 576).unwrap();
        assert!((mid.0 - 0.5).abs() < 0.02);
        assert!((mid.1 - 0.5).abs() < 0.02);
    }

    #[test]
    fn test_touch_move_throttler_coalesces_at_12ms() {
        let mut t = TouchMoveThrottler::new(12);
        let t0 = Instant::now();
        assert_eq!(t.on_move(0.1, 0.1, t0), Some((0.1, 0.1)));
        assert_eq!(t.on_move(0.2, 0.2, t0 + Duration::from_millis(4)), None);
        assert_eq!(t.on_move(0.3, 0.3, t0 + Duration::from_millis(8)), None);
        assert_eq!(t.flush(), Some((0.3, 0.3)));
        assert_eq!(t.on_move(0.4, 0.4, t0 + Duration::from_millis(15)), Some((0.4, 0.4)));
    }

    #[test]
    fn test_wheel_and_vk_to_hid_mapping() {
        assert_eq!(normalize_wheel_delta(120), 120);
        assert_eq!(normalize_wheel_delta(-2400), -1200);
        assert_eq!(win32_vk_to_hid(0x08, false, false, false, false), Some((0x2A, 0)));
        assert_eq!(win32_vk_to_hid(0x0D, false, false, false, false), Some((0x28, 0)));
        assert_eq!(win32_vk_to_hid(0x56, true, false, false, false), Some((0x19, 1)));
        assert_eq!(win32_vk_to_hid(0x41, false, false, false, false), None);
    }
}
