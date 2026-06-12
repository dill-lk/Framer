//! # framer-util
//!
//! Shared primitives for the FRAMER media engine (Phase 0 of the roadmap):
//!
//! - [`error`] — unified [`FramerError`] / [`Result`] types.
//! - [`rational`] — exact [`Rational`] time bases + rescaling.
//! - [`buffer`] — [`AlignedBuf`], SIMD-aligned byte storage.
//! - [`pixel`] — [`PixelFormat`] and per-plane geometry.
//! - [`audio`] — [`SampleFormat`] and [`ChannelLayout`].
//! - [`color`] — [`ColorInfo`] (HDR-ready metadata).
//! - [`cpu`] — runtime SIMD feature detection.
//!
//! These types are intentionally dependency-light so every other FRAMER crate
//! can build on them without cycles.

#![forbid(unsafe_op_in_unsafe_fn)]
#![warn(missing_docs)]

pub mod audio;
pub mod buffer;
pub mod color;
pub mod cpu;
pub mod error;
pub mod pixel;
pub mod rational;

// Flat re-exports of the most-used items.
pub use audio::{Channel, ChannelLayout, SampleFormat};
pub use buffer::{AlignedBuf, DEFAULT_ALIGN};
pub use color::{ColorInfo, ColorMatrix, ColorPrimaries, ColorRange, TransferCharacteristic};
pub use cpu::{cpu_features, simd_level, CpuFeatures, SimdLevel};
pub use error::{FramerError, Result};
pub use pixel::PixelFormat;
pub use rational::{rescale_ts, Rational};
