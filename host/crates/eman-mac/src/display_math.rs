use eman_core::MonitorRect;

/// Maps normalized `0.0..=1.0` coordinates into a macOS `CGRect` display bounds,
/// supporting secondary displays with negative X or negative Y origins.
pub fn map_norm_to_cg_point(norm_x: f32, norm_y: f32, rect: MonitorRect) -> (f64, f64) {
    let x = rect.left as f64 + (norm_x.clamp(0.0, 1.0) as f64) * (rect.width.max(1) as f64);
    let y = rect.top as f64 + (norm_y.clamp(0.0, 1.0) as f64) * (rect.height.max(1) as f64);
    (x, y)
}

/// Sub-pixel fractional accumulator for `MoveRel` on macOS.
#[derive(Default)]
pub struct MacRelAccumulator {
    pub rem_x: f32,
    pub rem_y: f32,
}

impl MacRelAccumulator {
    pub fn accumulate(&mut self, dx: f32, dy: f32) -> (i32, i32) {
        self.rem_x += dx;
        self.rem_y += dy;
        let ix = self.rem_x.trunc() as i32;
        let iy = self.rem_y.trunc() as i32;
        self.rem_x -= ix as f32;
        self.rem_y -= iy as f32;
        (ix, iy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_negative_origin_cg_display_mapping() {
        let sec = MonitorRect {
            id: 1,
            left: -1920,
            top: -200,
            width: 1920,
            height: 1080,
            primary: false,
        };
        let (x, y) = map_norm_to_cg_point(0.5, 0.5, sec);
        assert!((x - (-960.0)).abs() < 0.01);
        assert!((y - 340.0).abs() < 0.01);
    }

    #[test]
    fn test_mac_rel_accumulator() {
        let mut acc = MacRelAccumulator::default();
        assert_eq!(acc.accumulate(0.4, 0.4), (0, 0));
        assert_eq!(acc.accumulate(0.4, 0.4), (0, 0));
        assert_eq!(acc.accumulate(0.4, 0.4), (1, 1));
    }
}
