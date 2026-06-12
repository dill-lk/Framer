//! Compressed packets that flow from demuxer → decoder and encoder → muxer.

use std::sync::Arc;

use framer_util::Rational;

/// A compressed/encoded unit of media (one or more NAL units, an audio frame,
/// etc.). The payload is reference-counted so packets are cheap to clone/route.
#[derive(Clone)]
pub struct Packet {
    data: Arc<[u8]>,
    /// Presentation timestamp in `time_base` units (may equal `dts`).
    pub pts: i64,
    /// Decode timestamp in `time_base` units.
    pub dts: i64,
    /// Duration of this packet in `time_base` units (0 if unknown).
    pub duration: i64,
    /// Index of the stream this packet belongs to.
    pub stream_idx: u32,
    /// True if this packet begins a keyframe / sync sample.
    pub keyframe: bool,
    /// Time base for the timestamps.
    pub time_base: Rational,
}

impl Packet {
    /// Build a packet from owned bytes.
    pub fn new(data: Vec<u8>, stream_idx: u32, time_base: Rational) -> Self {
        Packet {
            data: Arc::from(data.into_boxed_slice()),
            pts: 0,
            dts: 0,
            duration: 0,
            stream_idx,
            keyframe: false,
            time_base,
        }
    }

    /// Build a packet from an existing shared buffer (true zero-copy demux).
    pub fn from_arc(data: Arc<[u8]>, stream_idx: u32, time_base: Rational) -> Self {
        Packet {
            data,
            pts: 0,
            dts: 0,
            duration: 0,
            stream_idx,
            keyframe: false,
            time_base,
        }
    }

    /// Encoded payload bytes.
    pub fn data(&self) -> &[u8] {
        &self.data
    }

    /// Payload length in bytes.
    pub fn len(&self) -> usize {
        self.data.len()
    }

    /// True if the payload is empty.
    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    /// Builder-style: set pts (returns self).
    pub fn with_pts(mut self, pts: i64) -> Self {
        self.pts = pts;
        self
    }

    /// Builder-style: set dts.
    pub fn with_dts(mut self, dts: i64) -> Self {
        self.dts = dts;
        self
    }

    /// Builder-style: mark as keyframe.
    pub fn with_keyframe(mut self, key: bool) -> Self {
        self.keyframe = key;
        self
    }
}

impl std::fmt::Debug for Packet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Packet")
            .field("len", &self.data.len())
            .field("pts", &self.pts)
            .field("dts", &self.dts)
            .field("stream_idx", &self.stream_idx)
            .field("keyframe", &self.keyframe)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packet_builder() {
        let p = Packet::new(vec![1, 2, 3], 0, Rational::new(1, 90_000))
            .with_pts(100)
            .with_keyframe(true);
        assert_eq!(p.len(), 3);
        assert_eq!(p.pts, 100);
        assert!(p.keyframe);
    }

    #[test]
    fn packet_clone_shares_buffer() {
        let p = Packet::new(vec![0u8; 1024], 0, Rational::new(1, 1000));
        let q = p.clone();
        assert_eq!(Arc::strong_count(&p.data), 2);
        assert_eq!(q.len(), 1024);
    }
}
