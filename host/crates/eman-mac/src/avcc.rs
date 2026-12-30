use anyhow::{bail, Result};

const START_CODE: [u8; 4] = [0x00, 0x00, 0x00, 0x01];

/// Converts VideoToolbox length-prefixed AVCC H.264 NALUs + separate SPS/PPS
/// into strict Annex-B (`00 00 00 01`) byte stream compatible with Android MediaCodec.
pub fn avcc_to_annex_b(
    sps_list: &[&[u8]],
    pps_list: &[&[u8]],
    avcc_payload: &[u8],
    is_keyframe: bool,
) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(avcc_payload.len() + 128);

    if is_keyframe {
        for sps in sps_list {
            if !sps.is_empty() {
                out.extend_from_slice(&START_CODE);
                out.extend_from_slice(sps);
            }
        }
        for pps in pps_list {
            if !pps.is_empty() {
                out.extend_from_slice(&START_CODE);
                out.extend_from_slice(pps);
            }
        }
    }

    let mut offset = 0usize;
    while offset < avcc_payload.len() {
        if offset + 4 > avcc_payload.len() {
            bail!("truncated AVCC 4-byte length prefix at offset {offset}");
        }
        let nalu_len = u32::from_be_bytes([
            avcc_payload[offset],
            avcc_payload[offset + 1],
            avcc_payload[offset + 2],
            avcc_payload[offset + 3],
        ]) as usize;
        offset += 4;
        if nalu_len == 0 || offset + nalu_len > avcc_payload.len() {
            bail!(
                "malformed AVCC NALU length {nalu_len} at offset {offset} (payload len {})",
                avcc_payload.len()
            );
        }
        out.extend_from_slice(&START_CODE);
        out.extend_from_slice(&avcc_payload[offset..offset + nalu_len]);
        offset += nalu_len;
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_avcc_keyframe_prepends_sps_pps_and_converts_nalus() {
        let sps = [0x67u8, 0x42, 0x00, 0x1E];
        let pps = [0x68u8, 0xCE, 0x3C, 0x80];
        let idr = [0x65u8, 0x88, 0x84, 0x21];
        let mut avcc = Vec::new();
        avcc.extend_from_slice(&(idr.len() as u32).to_be_bytes());
        avcc.extend_from_slice(&idr);

        let annex_b = avcc_to_annex_b(&[&sps], &[&pps], &avcc, true).unwrap();
        let mut expected = Vec::new();
        expected.extend_from_slice(&[0, 0, 0, 1]);
        expected.extend_from_slice(&sps);
        expected.extend_from_slice(&[0, 0, 0, 1]);
        expected.extend_from_slice(&pps);
        expected.extend_from_slice(&[0, 0, 0, 1]);
        expected.extend_from_slice(&idr);
        assert_eq!(annex_b, expected);
    }

    #[test]
    fn test_avcc_pframe_and_reject_malformed() {
        let pslice = [0x41u8, 0x9A, 0x22];
        let mut avcc = Vec::new();
        avcc.extend_from_slice(&(pslice.len() as u32).to_be_bytes());
        avcc.extend_from_slice(&pslice);

        let annex_b = avcc_to_annex_b(&[&[0x67]], &[&[0x68]], &avcc, false).unwrap();
        assert_eq!(annex_b, vec![0, 0, 0, 1, 0x41, 0x9A, 0x22]);

        // Truncated length prefix
        assert!(avcc_to_annex_b(&[], &[], &[0x00, 0x00, 0x01], false).is_err());
        // Oversized NALU length
        assert!(avcc_to_annex_b(&[], &[], &[0x00, 0x00, 0x00, 0x10, 0x41], false).is_err());
    }
}
