//! # framer-filter
//!
//! Frame-processing filters for FRAMER (Phase 4 of the roadmap):
//!
//! - [`filter`] — the [`Filter`](filter::Filter) trait.
//! - [`video`] — video filters; [`ScaleFilter`](video::ScaleFilter) (bilinear).
//!
//! Filters are SIMD-ready: the hot kernels are isolated so a `std::simd`
//! implementation can be swapped in behind runtime CPU dispatch.

#![warn(missing_docs)]

pub mod chain;
pub mod filter;
pub mod simd;
pub mod video;

pub use chain::FilterChain;
pub use filter::Filter;
pub use video::{CropFilter, ScaleFilter};
