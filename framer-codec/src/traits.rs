//! The decoder/encoder abstractions.
//!
//! Both follow the **send/receive** model that maps cleanly onto FFI codecs
//! (libavcodec, dav1d, libx264) *and* native ones: push input, then pull as many
//! outputs as are ready. On end-of-stream you call `flush` and keep pulling so
//! trailing frames/packets are never lost.

use framer_core::{Frame, Packet};
use framer_util::Result;

/// Parameters needed to construct a codec instance.
#[derive(Debug, Clone)]
pub struct CodecParams {
    /// Codec id (from the demuxer's [`framer_format::CodecId`]).
    pub codec: framer_format::CodecId,
    /// Codec-private extradata (`avcC`, `esds`, …), if any.
    pub extradata: Vec<u8>,
    /// Video width (0 for audio).
    pub width: u32,
    /// Video height (0 for audio).
    pub height: u32,
    /// Audio sample rate (0 for video).
    pub sample_rate: u32,
    /// Audio channel count (0 for video).
    pub channels: u16,
    /// Pixel format hint for raw video (ignored by compressed codecs).
    pub pixel_format: Option<framer_util::PixelFormat>,
    /// Sample format hint for raw audio.
    pub sample_format: Option<framer_util::SampleFormat>,
    /// Stream time base (for stamping decoded frames).
    pub time_base: framer_util::Rational,
}

impl Default for CodecParams {
    fn default() -> Self {
        CodecParams {
            codec: framer_format::CodecId::Unknown,
            extradata: Vec::new(),
            width: 0,
            height: 0,
            sample_rate: 0,
            channels: 0,
            pixel_format: None,
            sample_format: None,
            time_base: framer_util::Rational::new(1, 1),
        }
    }
}

/// Turns compressed [`Packet`]s into raw [`Frame`]s.
pub trait Decoder: Send {
    /// Feed one compressed packet.
    fn send_packet(&mut self, packet: &Packet) -> Result<()>;

    /// Pull the next decoded frame, or `Ok(None)` if more input is needed.
    fn receive_frame(&mut self) -> Result<Option<Frame>>;

    /// Signal end-of-stream; after this, keep calling [`Decoder::receive_frame`]
    /// until it returns `None` to drain buffered frames.
    fn flush(&mut self) -> Result<()> {
        Ok(())
    }
}

/// Turns raw [`Frame`]s into compressed [`Packet`]s.
pub trait Encoder: Send {
    /// Feed one raw frame.
    fn send_frame(&mut self, frame: &Frame) -> Result<()>;

    /// Pull the next encoded packet, or `Ok(None)` if more input is needed.
    fn receive_packet(&mut self) -> Result<Option<Packet>>;

    /// Signal end-of-stream; drain remaining packets via
    /// [`Encoder::receive_packet`] until it returns `None`.
    fn flush(&mut self) -> Result<()> {
        Ok(())
    }
}
