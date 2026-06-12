//! Native rawvideo codec.
//!
//! "Rawvideo" is uncompressed: each packet holds exactly one frame's worth of
//! pixel bytes in a known [`PixelFormat`]. It's trivial, dependency-free, and
//! the perfect way to prove the full demux→decode→sink pipeline before real
//! codecs (H.264 via FFI) land.

use framer_core::frame::VideoFrame;
use framer_core::{Frame, Packet};
use framer_util::{FramerError, PixelFormat, Rational, Result};

use crate::traits::{Decoder, Encoder};

/// Decodes rawvideo packets into [`VideoFrame`]s.
pub struct RawVideoDecoder {
    format: PixelFormat,
    width: u32,
    height: u32,
    time_base: Rational,
    pending: Option<Frame>,
}

impl RawVideoDecoder {
    /// Create a decoder for a fixed geometry/format.
    pub fn new(format: PixelFormat, width: u32, height: u32, time_base: Rational) -> Self {
        RawVideoDecoder {
            format,
            width,
            height,
            time_base,
            pending: None,
        }
    }

    /// Bytes required for one frame in this format/geometry (tightly packed).
    fn frame_bytes(&self) -> usize {
        let mut total = 0;
        for i in 0..self.format.plane_count() {
            if let (Some((pw, ph)), Some(stride)) = (
                self.format.plane_dimensions(i, self.width, self.height),
                self.format.min_stride(i, self.width),
            ) {
                let _ = pw;
                total += stride * ph as usize;
            }
        }
        total
    }
}

impl Decoder for RawVideoDecoder {
    fn send_packet(&mut self, packet: &Packet) -> Result<()> {
        let expected = self.frame_bytes();
        if packet.len() != expected {
            return Err(FramerError::invalid_data(format!(
                "rawvideo packet has {} bytes, expected {} for {}x{} {:?}",
                packet.len(),
                expected,
                self.width,
                self.height,
                self.format
            )));
        }
        // Build a frame and copy the packet bytes plane-by-plane (rawvideo is
        // tightly packed, so source stride == min_stride).
        let mut frame = VideoFrame::alloc(self.format, self.width, self.height, 1);
        frame.pts = packet.pts;
        frame.time_base = self.time_base;

        let mut src_off = 0usize;
        for i in 0..self.format.plane_count() {
            let plane = *frame.plane(i).expect("plane exists");
            let dst = frame.plane_data_mut(i).expect("plane data");
            let row_bytes = self
                .format
                .min_stride(i, self.width)
                .ok_or_else(|| FramerError::Internal("stride".into()))?;
            for row in 0..plane.height as usize {
                let s = &packet.data()[src_off..src_off + row_bytes];
                let d = &mut dst[row * plane.stride..row * plane.stride + row_bytes];
                d.copy_from_slice(s);
                src_off += row_bytes;
            }
        }

        self.pending = Some(Frame::Video(frame));
        Ok(())
    }

    fn receive_frame(&mut self) -> Result<Option<Frame>> {
        Ok(self.pending.take())
    }
}

/// Encodes [`VideoFrame`]s back into tightly-packed rawvideo packets.
pub struct RawVideoEncoder {
    stream_idx: u32,
    pending: Option<Packet>,
}

impl RawVideoEncoder {
    /// Create an encoder writing packets tagged with `stream_idx`.
    pub fn new(stream_idx: u32) -> Self {
        RawVideoEncoder {
            stream_idx,
            pending: None,
        }
    }
}

impl Encoder for RawVideoEncoder {
    fn send_frame(&mut self, frame: &Frame) -> Result<()> {
        let Frame::Video(v) = frame else {
            return Err(FramerError::invalid_argument(
                "rawvideo encoder needs video",
            ));
        };
        let format = v.format();
        // Serialize planes tightly (drop stride padding).
        let mut out = Vec::new();
        for i in 0..format.plane_count() {
            let plane = *v.plane(i).expect("plane");
            let data = v.plane_data(i).expect("plane data");
            let row_bytes = format
                .min_stride(i, v.width())
                .ok_or_else(|| FramerError::Internal("stride".into()))?;
            for row in 0..plane.height as usize {
                out.extend_from_slice(&data[row * plane.stride..row * plane.stride + row_bytes]);
            }
        }
        let pkt = Packet::new(out, self.stream_idx, v.time_base)
            .with_pts(v.pts)
            .with_dts(v.pts)
            .with_keyframe(true); // rawvideo: every frame is a keyframe
        self.pending = Some(pkt);
        Ok(())
    }

    fn receive_packet(&mut self) -> Result<Option<Packet>> {
        Ok(self.pending.take())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use framer_core::frame::VideoFrame;

    #[test]
    fn decode_roundtrip_gray8() {
        let tb = Rational::new(1, 30);
        let mut dec = RawVideoDecoder::new(PixelFormat::Gray8, 4, 2, tb);
        // 4x2 gray = 8 bytes
        let pkt = Packet::new((0..8u8).collect(), 0, tb).with_pts(5);
        dec.send_packet(&pkt).unwrap();
        let frame = dec.receive_frame().unwrap().unwrap();
        let Frame::Video(v) = frame else { panic!() };
        assert_eq!(v.width(), 4);
        assert_eq!(v.height(), 2);
        assert_eq!(v.pts, 5);
        // first row first pixel
        assert_eq!(v.plane_data(0).unwrap()[0], 0);
    }

    #[test]
    fn rejects_wrong_size_packet() {
        let tb = Rational::new(1, 30);
        let mut dec = RawVideoDecoder::new(PixelFormat::Gray8, 4, 2, tb);
        let pkt = Packet::new(vec![0u8; 7], 0, tb); // should be 8
        assert!(dec.send_packet(&pkt).is_err());
    }

    #[test]
    fn encode_then_decode_is_identity() {
        let tb = Rational::new(1, 30);
        // Build a frame with known content.
        let mut frame = VideoFrame::alloc(PixelFormat::Gray8, 3, 3, 64);
        for (i, b) in frame.plane_data_mut(0).unwrap().iter_mut().enumerate() {
            *b = (i % 7) as u8;
        }
        frame.pts = 11;
        frame.time_base = tb;

        let mut enc = RawVideoEncoder::new(0);
        enc.send_frame(&Frame::Video(frame.clone())).unwrap();
        let pkt = enc.receive_packet().unwrap().unwrap();
        assert_eq!(pkt.len(), 9); // 3x3 tightly packed
        assert_eq!(pkt.pts, 11);

        let mut dec = RawVideoDecoder::new(PixelFormat::Gray8, 3, 3, tb);
        dec.send_packet(&pkt).unwrap();
        let Frame::Video(out) = dec.receive_frame().unwrap().unwrap() else {
            panic!()
        };
        // Compare logical pixels row by row (strides may differ).
        for row in 0..3 {
            for col in 0..3 {
                let a = frame.plane_data(0).unwrap()[row * frame.plane(0).unwrap().stride + col];
                let b = out.plane_data(0).unwrap()[row * out.plane(0).unwrap().stride + col];
                assert_eq!(a, b, "pixel ({row},{col})");
            }
        }
    }
}
