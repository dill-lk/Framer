//! # framer-codec
//!
//! Codec layer for FRAMER (Phase 3/5 of the roadmap):
//!
//! - [`traits`] — the [`Decoder`](traits::Decoder) / [`Encoder`](traits::Encoder)
//!   send/receive abstractions and [`CodecParams`](traits::CodecParams).
//! - [`native`] — pure-Rust codecs (rawvideo today; PCM/FLAC/Opus to follow).
//! - [`registry`] — codec discovery by [`framer_format::CodecId`].
//!
//! FFI wrappers (libx264, dav1d, libopus) will register here behind the same
//! traits so native and C codecs are interchangeable.

#![warn(missing_docs)]

pub mod native;
pub mod registry;
pub mod traits;

pub use native::{RawVideoDecoder, RawVideoEncoder};
pub use registry::{make_decoder, make_rawvideo_decoder, make_rawvideo_encoder};
pub use traits::{CodecParams, Decoder, Encoder};
