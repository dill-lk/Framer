//! Native, pure-Rust codecs (no C dependencies).

pub mod rawvideo;

pub use rawvideo::{RawVideoDecoder, RawVideoEncoder};
