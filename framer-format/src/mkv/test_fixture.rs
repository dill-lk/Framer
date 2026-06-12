//! Hand-built minimal WebM/Matroska file for tests (no external tools).
//!
//! Produces a valid EBML tree: EBML header + Segment{ Info, Tracks{one video
//! track}, Cluster{ two SimpleBlocks } }.

/// Encode a value as an EBML size VINT using the minimal number of bytes.
fn vint_size(mut value: u64) -> Vec<u8> {
    // Find the smallest length whose value range fits, then set the marker bit.
    for len in 1..=8u32 {
        let max = (1u64 << (7 * len)) - 1;
        if value <= max {
            let marker = 1u64 << (7 * len);
            let v = marker | value;
            let bytes = v.to_be_bytes();
            return bytes[(8 - len as usize)..].to_vec();
        }
    }
    value = u64::MAX;
    value.to_be_bytes().to_vec()
}

/// Encode an element ID (already includes marker bits) as its big-endian bytes.
fn id_bytes(id: u64) -> Vec<u8> {
    let bytes = id.to_be_bytes();
    let first = bytes.iter().position(|&b| b != 0).unwrap_or(7);
    bytes[first..].to_vec()
}

/// Build an element: id + size(VINT) + payload.
fn element(id: u64, payload: &[u8]) -> Vec<u8> {
    let mut v = id_bytes(id);
    v.extend_from_slice(&vint_size(payload.len() as u64));
    v.extend_from_slice(payload);
    v
}

fn uint(id: u64, value: u64) -> Vec<u8> {
    // Minimal big-endian encoding (at least 1 byte).
    let bytes = value.to_be_bytes();
    let first = bytes.iter().position(|&b| b != 0).unwrap_or(7);
    element(id, &bytes[first..])
}

fn string(id: u64, s: &str) -> Vec<u8> {
    element(id, s.as_bytes())
}

fn float64(id: u64, value: f64) -> Vec<u8> {
    element(id, &value.to_be_bytes())
}

use super::ids::*;

/// Build a minimal valid WebM with one video track and two block frames.
pub fn build_minimal_webm() -> Vec<u8> {
    // EBML header (DocType "webm" etc. — content beyond DocType is optional here)
    let ebml_header = element(EBML_HEADER, &string(0x4282, "webm")); // 0x4282 = DocType

    // --- Info ---
    let mut info = Vec::new();
    info.extend_from_slice(&uint(TIMESTAMP_SCALE, 1_000_000)); // 1ms ticks
    info.extend_from_slice(&float64(DURATION, 2.0));
    let info_el = element(INFO, &info);

    // --- Tracks: one video track, number 1, V_VP9, 320x240 ---
    let mut video = Vec::new();
    video.extend_from_slice(&uint(PIXEL_WIDTH, 320));
    video.extend_from_slice(&uint(PIXEL_HEIGHT, 240));
    let video_el = element(VIDEO, &video);

    let mut track_entry = Vec::new();
    track_entry.extend_from_slice(&uint(TRACK_NUMBER, 1));
    track_entry.extend_from_slice(&uint(TRACK_TYPE, 1)); // video
    track_entry.extend_from_slice(&string(CODEC_ID, "V_VP9"));
    track_entry.extend_from_slice(&video_el);
    let track_entry_el = element(TRACK_ENTRY, &track_entry);
    let tracks_el = element(TRACKS, &track_entry_el);

    // --- Cluster with two SimpleBlocks ---
    let mut cluster = Vec::new();
    cluster.extend_from_slice(&uint(CLUSTER_TIMESTAMP, 0));
    cluster.extend_from_slice(&simple_block(1, 0, true, &[1, 2, 3, 4]));
    cluster.extend_from_slice(&simple_block(1, 100, false, &[5, 6, 7, 8, 9]));
    let cluster_el = element(CLUSTER, &cluster);

    // --- Segment ---
    let mut segment = Vec::new();
    segment.extend_from_slice(&info_el);
    segment.extend_from_slice(&tracks_el);
    segment.extend_from_slice(&cluster_el);
    let segment_el = element(SEGMENT, &segment);

    let mut file = Vec::new();
    file.extend_from_slice(&ebml_header);
    file.extend_from_slice(&segment_el);
    file
}

/// Build a SimpleBlock element: track VINT + int16 rel ts + flags + frame.
fn simple_block(track_number: u64, rel_ts: i16, keyframe: bool, frame: &[u8]) -> Vec<u8> {
    let mut payload = Vec::new();
    payload.extend_from_slice(&vint_size(track_number)); // track number VINT
    payload.extend_from_slice(&rel_ts.to_be_bytes()); // signed 16-bit
    payload.push(if keyframe { 0x80 } else { 0x00 }); // flags (keyframe bit)
    payload.extend_from_slice(frame);
    element(SIMPLE_BLOCK, &payload)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixture_starts_with_ebml_id() {
        let webm = build_minimal_webm();
        assert_eq!(&webm[0..4], &[0x1A, 0x45, 0xDF, 0xA3]);
        assert!(webm.len() > 40);
    }

    #[test]
    fn vint_roundtrip() {
        assert_eq!(vint_size(1), vec![0x81]);
        assert_eq!(vint_size(127), vec![0xFF]);
        assert_eq!(vint_size(128), vec![0x40, 0x80]);
    }
}
