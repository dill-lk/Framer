//! SIMD-accelerated kernels with runtime CPU dispatch.
//!
//! Each kernel exposes a safe public entry point that picks the widest available
//! implementation (AVX2/AVX-512/NEON/scalar) at runtime, plus a `*_scalar`
//! reference the SIMD paths are tested against bit-for-bit.

pub mod blend;

pub use blend::{active_kernel, alpha_blend, blend_scalar};
