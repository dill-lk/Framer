//! # framer-format
//!
//! Pure-Rust container demuxers and muxers for FRAMER (Phase 2 of the roadmap).
//!
//! Implemented:
//! - [`demux`] — the [`demux::Demuxer`] trait + [`demux::StreamInfo`].
//! - [`reader`] — a bounds-checked big-endian [`reader::Reader`] (no
//!   panics on malformed input).
//! - [`mp4`] — an ISO-BMFF box parser, sample-table resolver, and a working
//!   [`mp4::Mp4Demuxer`].
//!
//! Roadmap next: extradata (`avcC`/`esds`) extraction, fragmented MP4, MKV, TS,
//! and the matching muxers.

#![warn(missing_docs)]

pub mod demux;
pub mod mkv;
pub mod mp4;
pub mod mux;
pub mod reader;
pub mod wav;

pub use demux::{CodecId, Demuxer, MediaKind, StreamInfo};
pub use mkv::MkvDemuxer;
pub use mp4::{Mp4Demuxer, Mp4Muxer};
pub use mux::{Muxer, OutputStream};
pub use reader::{FourCc, Reader};
pub use wav::{WavDemuxer, WavMuxer};
