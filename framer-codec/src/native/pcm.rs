//! Native PCM (uncompressed audio) codec.
//!
//! PCM "decoding" reinterprets raw sample bytes as an [`AudioFrame`]; "encoding"
//! serializes an `AudioFrame` back to bytes. Trivial, dependency-free, and it
//! brings the **entire audio path** online: demux → decode → (audio filters) →
//! encode → mux. Supports interleaved s16/s32/f32 and u8.

use framer_core::frame::AudioFrame;
use framer_core::{Frame, Packet};
use framer_util::{ChannelLayout, FramerError, Rational, Result, SampleFormat};

use crate::traits::{Decoder, Encoder};

/// Decodes PCM packets into [`AudioFrame`]s.
pub struct PcmDecoder {
    format: SampleFormat,
    channels: ChannelLayout,
    sample_rate: u32,
    time_base: Rational,
    pending: Option<Frame>,
}

impl PcmDecoder {
    /// Create a PCM decoder for a fixed format/layout/rate.
    pub fn new(
        format: SampleFormat,
        channels: ChannelLayout,
        sample_rate: u32,
        time_base: Rational,
    ) -> Self {
        PcmDecoder {
            format,
            channels,
            sample_rate,
            time_base,
            pending: None,
        }
    }

    fn bytes_per_frame_unit(&self) -> usize {
        // bytes for one sample across all channels (interleaved)
        self.format.bytes_per_sample() * self.channels.count() as usize
    }
}

impl Decoder for PcmDecoder {
    fn send_packet(&mut self, packet: &Packet) -> Result<()> {
        let unit = self.bytes_per_frame_unit();
        if unit == 0 || packet.len() % unit != 0 {
            return Err(FramerError::invalid_data(format!(
                "PCM packet of {} bytes is not a multiple of frame unit {}",
                packet.len(),
                unit
            )));
        }
        let samples = packet.len() / unit;
        let mut frame = AudioFrame::alloc(self.format, self.channels, self.sample_rate, samples);
        frame.pts = packet.pts;
        frame.time_base = self.time_base;
        frame.data_mut()[..packet.len()].copy_from_slice(packet.data());
        self.pending = Some(Frame::Audio(frame));
        Ok(())
    }

    fn receive_frame(&mut self) -> Result<Option<Frame>> {
        Ok(self.pending.take())
    }
}

/// Encodes [`AudioFrame`]s into PCM packets.
pub struct PcmEncoder {
    stream_idx: u32,
    pending: Option<Packet>,
}

impl PcmEncoder {
    /// Create an encoder tagging packets with `stream_idx`.
    pub fn new(stream_idx: u32) -> Self {
        PcmEncoder {
            stream_idx,
            pending: None,
        }
    }
}

impl Encoder for PcmEncoder {
    fn send_frame(&mut self, frame: &Frame) -> Result<()> {
        let Frame::Audio(a) = frame else {
            return Err(FramerError::invalid_argument("PCM encoder needs audio"));
        };
        let pkt = Packet::new(a.data().to_vec(), self.stream_idx, a.time_base)
            .with_pts(a.pts)
            .with_dts(a.pts)
            .with_keyframe(true);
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

    #[test]
    fn decode_s16_stereo() {
        let tb = Rational::new(1, 48_000);
        let mut dec = PcmDecoder::new(SampleFormat::S16, ChannelLayout::STEREO, 48_000, tb);
        // 4 stereo s16 samples = 4 * 2ch * 2 bytes = 16 bytes
        let pkt = Packet::new(vec![0u8; 16], 0, tb).with_pts(100);
        dec.send_packet(&pkt).unwrap();
        let Frame::Audio(a) = dec.receive_frame().unwrap().unwrap() else {
            panic!()
        };
        assert_eq!(a.samples(), 4);
        assert_eq!(a.channels().count(), 2);
        assert_eq!(a.pts, 100);
    }

    #[test]
    fn rejects_misaligned_packet() {
        let tb = Rational::new(1, 48_000);
        let mut dec = PcmDecoder::new(SampleFormat::S16, ChannelLayout::STEREO, 48_000, tb);
        let pkt = Packet::new(vec![0u8; 15], 0, tb); // not a multiple of 4
        assert!(dec.send_packet(&pkt).is_err());
    }

    #[test]
    fn encode_decode_roundtrip() {
        let tb = Rational::new(1, 48_000);
        let mut frame = AudioFrame::alloc(SampleFormat::S16, ChannelLayout::STEREO, 48_000, 8);
        for (i, b) in frame.data_mut().iter_mut().enumerate() {
            *b = (i % 256) as u8;
        }
        frame.pts = 42;
        frame.time_base = tb;

        let mut enc = PcmEncoder::new(0);
        enc.send_frame(&Frame::Audio(frame.clone())).unwrap();
        let pkt = enc.receive_packet().unwrap().unwrap();
        assert_eq!(pkt.len(), 8 * 2 * 2);

        let mut dec = PcmDecoder::new(SampleFormat::S16, ChannelLayout::STEREO, 48_000, tb);
        dec.send_packet(&pkt).unwrap();
        let Frame::Audio(out) = dec.receive_frame().unwrap().unwrap() else {
            panic!()
        };
        assert_eq!(out.data(), frame.data());
        assert_eq!(out.pts, 42);
    }
}
