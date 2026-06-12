//! The demuxer abstraction: turn a container into streams of [`Packet`]s.

use framer_core::Packet;
use framer_util::{Rational, Result};

/// The kind of media a stream carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKind {
    /// Video stream.
    Video,
    /// Audio stream.
    Audio,
    /// Subtitle/timed-text stream.
    Subtitle,
    /// Anything else (data, metadata).
    Other,
}

/// Codec identification, kept simple for now (extended as codecs land).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CodecId {
    /// H.264 / AVC.
    H264,
    /// H.265 / HEVC.
    H265,
    /// AV1.
    Av1,
    /// VP9.
    Vp9,
    /// VP8.
    Vp8,
    /// AAC audio.
    Aac,
    /// Opus audio.
    Opus,
    /// MP3 audio.
    Mp3,
    /// Uncompressed PCM.
    Pcm,
    /// Uncompressed (raw) video.
    RawVideo,
    /// Unknown / unmapped.
    #[default]
    Unknown,
}

/// Per-stream metadata returned by a demuxer.
#[derive(Debug, Clone)]
pub struct StreamInfo {
    /// Index of this stream within the container.
    pub index: u32,
    /// Media kind.
    pub kind: MediaKind,
    /// Codec id.
    pub codec: CodecId,
    /// Stream time base (timestamps are expressed in these units).
    pub time_base: Rational,
    /// Duration in `time_base` units (0 if unknown).
    pub duration: u64,
    /// Video width (0 for non-video).
    pub width: u32,
    /// Video height (0 for non-video).
    pub height: u32,
    /// Audio sample rate (0 for non-audio).
    pub sample_rate: u32,
    /// Audio channel count (0 for non-audio).
    pub channels: u16,
    /// Codec-private configuration (e.g. `avcC` / `esds` contents), if any.
    pub extradata: Vec<u8>,
}

impl StreamInfo {
    /// A blank info record for the given index.
    pub fn new(index: u32) -> Self {
        StreamInfo {
            index,
            kind: MediaKind::Other,
            codec: CodecId::Unknown,
            time_base: Rational::new(1, 1),
            duration: 0,
            width: 0,
            height: 0,
            sample_rate: 0,
            channels: 0,
            extradata: Vec::new(),
        }
    }
}

/// A container demuxer: enumerate streams and pull packets in decode order.
pub trait Demuxer: Send {
    /// Information about every stream in the container.
    fn streams(&self) -> &[StreamInfo];

    /// Return the next packet in decode order, or `None` at end of file.
    fn next_packet(&mut self) -> Result<Option<Packet>>;

    /// Seek the given stream to `timestamp` (in that stream's time base).
    /// Default: unsupported.
    fn seek(&mut self, _stream: u32, _timestamp: i64) -> Result<()> {
        Err(framer_util::FramerError::unsupported("seek"))
    }
}
