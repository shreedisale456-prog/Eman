#[derive(Debug, Default, Clone)]
pub struct AnnexBToAvccConverter {
    sps: Vec<u8>,
    pps: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvccFrame {
    pub avcc_data: Vec<u8>,
    pub sps: Vec<u8>,
    pub pps: Vec<u8>,
    pub format_changed: bool,
    pub is_keyframe: bool,
}

impl AnnexBToAvccConverter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Parses an Annex-B byte stream (`00 00 01` or `00 00 00 01` start codes),
    /// updates cached `SPS` (7) / `PPS` (8), and emits 4-byte Big-Endian length-prefixed AVCC VCL NALUs.
    pub fn convert(&mut self, annex_b: &[u8]) -> Option<AvccFrame> {
        if annex_b.is_empty() {
            return None;
        }
        let nalus = split_annex_b_nalus(annex_b);
        if nalus.is_empty() {
            return None;
        }

        let mut format_changed = false;
        let mut is_keyframe = false;
        let mut avcc_data = Vec::with_capacity(annex_b.len());

        for nalu in nalus {
            if nalu.is_empty() {
                continue;
            }
            let nalu_type = nalu[0] & 0x1F;
            match nalu_type {
                7 => {
                    if self.sps != nalu {
                        self.sps = nalu.to_vec();
                        format_changed = true;
                    }
                }
                8 => {
                    if self.pps != nalu {
                        self.pps = nalu.to_vec();
                        format_changed = true;
                    }
                }
                1 | 5 => {
                    if nalu_type == 5 {
                        is_keyframe = true;
                    }
                    let len = nalu.len() as u32;
                    avcc_data.extend_from_slice(&len.to_be_bytes());
                    avcc_data.extend_from_slice(nalu);
                }
                6 | 9 => {
                    // SEI / AUD: safely skip
                }
                _ => {
                    let len = nalu.len() as u32;
                    avcc_data.extend_from_slice(&len.to_be_bytes());
                    avcc_data.extend_from_slice(nalu);
                }
            }
        }

        if avcc_data.is_empty() {
            return None;
        }

        Some(AvccFrame {
            avcc_data,
            sps: self.sps.clone(),
            pps: self.pps.clone(),
            format_changed,
            is_keyframe,
        })
    }
}

fn find_start_code(data: &[u8], from: usize) -> Option<(usize, usize)> {
    let mut i = from;
    while i + 2 < data.len() {
        if data[i] == 0 && data[i + 1] == 0 {
            if data[i + 2] == 1 {
                return Some((i, 3));
            }
            if i + 3 < data.len() && data[i + 2] == 0 && data[i + 3] == 1 {
                return Some((i, 4));
            }
        }
        i += 1;
    }
    None
}

fn split_annex_b_nalus(data: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let mut pos = match find_start_code(data, 0) {
        Some((idx, sc)) => idx + sc,
        None => return out,
    };
    while pos < data.len() {
        match find_start_code(data, pos) {
            Some((next_idx, next_sc)) => {
                if next_idx > pos {
                    out.push(&data[pos..next_idx]);
                }
                pos = next_idx + next_sc;
            }
            None => {
                if pos < data.len() {
                    out.push(&data[pos..]);
                }
                break;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::avcc::avcc_to_annex_b;

    #[test]
    fn test_round_trip_avcc_to_annexb_to_avcc_parity() {
        let sps = vec![0x67, 0x42, 0x00, 0x1E, 0x9A];
        let pps = vec![0x68, 0xCE, 0x3C, 0x80];
        let idr = vec![0x65, 0x88, 0x84, 0x21, 0xA0];
        let mut orig_avcc = Vec::new();
        orig_avcc.extend_from_slice(&(idr.len() as u32).to_be_bytes());
        orig_avcc.extend_from_slice(&idr);

        let annex_b = avcc_to_annex_b(&[&sps[..]], &[&pps[..]], &orig_avcc, true).unwrap();
        let mut conv = AnnexBToAvccConverter::new();
        let parsed = conv.convert(&annex_b).unwrap();
        assert!(parsed.format_changed);
        assert!(parsed.is_keyframe);
        assert_eq!(parsed.sps, sps);
        assert_eq!(parsed.pps, pps);
        assert_eq!(parsed.avcc_data, orig_avcc);

        // Second frame with same SPS/PPS -> format_changed = false
        let pslice = vec![0x41, 0x9A, 0x22, 0x11];
        let mut p_avcc = Vec::new();
        p_avcc.extend_from_slice(&(pslice.len() as u32).to_be_bytes());
        p_avcc.extend_from_slice(&pslice);
        let p_annex = avcc_to_annex_b(&[&sps[..]], &[&pps[..]], &p_avcc, false).unwrap();
        let parsed_p = conv.convert(&p_annex).unwrap();
        assert!(!parsed_p.format_changed);
        assert!(!parsed_p.is_keyframe);
        assert_eq!(parsed_p.avcc_data, p_avcc);
    }

    #[test]
    fn test_three_byte_start_codes_and_rotation_format_change() {
        // 3-byte start codes + AUD (9) + SPS + PPS + IDR
        let mut frame = vec![0, 0, 1, 0x09, 0xF0];
        frame.extend_from_slice(&[0, 0, 1, 0x67, 0x42, 0x00, 0x1E]);
        frame.extend_from_slice(&[0, 0, 1, 0x68, 0xCE, 0x3C]);
        frame.extend_from_slice(&[0, 0, 1, 0x65, 0x11, 0x22]);

        let mut conv = AnnexBToAvccConverter::new();
        let f1 = conv.convert(&frame).unwrap();
        assert!(f1.format_changed);
        assert!(f1.is_keyframe);
        assert_eq!(f1.avcc_data, vec![0, 0, 0, 3, 0x65, 0x11, 0x22]);

        // Rotated SPS -> format_changed = true again
        let mut rot_frame = vec![0, 0, 0, 1, 0x67, 0x42, 0x00, 0x28];
        rot_frame.extend_from_slice(&[0, 0, 0, 1, 0x68, 0xCE, 0x3C]);
        rot_frame.extend_from_slice(&[0, 0, 0, 1, 0x65, 0x33, 0x44]);
        let f2 = conv.convert(&rot_frame).unwrap();
        assert!(f2.format_changed);
        assert_eq!(f2.sps, vec![0x67, 0x42, 0x00, 0x28]);
    }

    #[test]
    fn test_rejects_empty_and_malformed_inputs() {
        let mut conv = AnnexBToAvccConverter::new();
        assert!(conv.convert(&[]).is_none());
        assert!(conv.convert(&[0x12, 0x34, 0x56]).is_none());
        assert!(conv.convert(&[0, 0, 0, 1, 0x67, 0x42]).is_none()); // SPS only, no VCL slice
    }
}
