//! The muxer abstraction: write [`Packet`]s into a container.
//!
//! Usage mirrors FFmpeg: declare streams, `write_header`, feed packets, then
//! `finish` to flush the index/metadata (the `moov` box for MP4).

use framer_core::Packet;
use framer_util::{Rational, Result};

use crate::demux::{CodecId, MediaKind};

/// Description of a stream to be written into the output container.
#[derive(Debug, Clone)]
pub struct OutputStream {
    /// Media kind.
    pub kind: MediaKind,
    /// Codec id of the (already-encoded) packets.
    pub codec: CodecId,
    /// Time base the packet timestamps are expressed in.
    pub time_base: Rational,
    /// Video width (0 for non-video).
    pub width: u32,
    /// Video height (0 for non-video).
    pub height: u32,
    /// Audio sample rate (0 for non-audio).
    pub sample_rate: u32,
    /// Audio channel count (0 for non-audio).
    pub channels: u16,
    /// Codec-private extradata (`avcC`/`esds`) to embed in the sample entry.
    pub extradata: Vec<u8>,
}

impl OutputStream {
    /// A blank video stream descriptor.
    pub fn video(codec: CodecId, width: u32, height: u32, time_base: Rational) -> Self {
        OutputStream {
            kind: MediaKind::Video,
            codec,
            time_base,
            width,
            height,
            sample_rate: 0,
            channels: 0,
            extradata: Vec::new(),
        }
    }
}

/// A container muxer.
pub trait Muxer {
    /// Register a stream and return its index.
    fn add_stream(&mut self, stream: OutputStream) -> Result<u32>;

    /// Write any container header. Call after all streams are added.
    fn write_header(&mut self) -> Result<()>;

    /// Write one packet (its `stream_idx` must reference an added stream).
    fn write_packet(&mut self, packet: &Packet) -> Result<()>;

    /// Finalize the container, returning the complete byte buffer.
    fn finish(self: Box<Self>) -> Result<Vec<u8>>;
}
