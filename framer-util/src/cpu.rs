//! Runtime CPU feature detection for SIMD kernel dispatch.
//!
//! Detected once and cached. Filters query [`cpu_features`] at startup and pick
//! the best available kernel (scalar / SSE4.2 / AVX2 / AVX-512 / NEON).

use std::sync::OnceLock;

/// Best SIMD instruction set available on this CPU.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SimdLevel {
    /// No SIMD; portable scalar fallback.
    Scalar,
    /// x86 SSE4.2.
    Sse42,
    /// x86 AVX2.
    Avx2,
    /// x86 AVX-512 (foundation).
    Avx512,
    /// AArch64 NEON.
    Neon,
}

/// A snapshot of useful CPU features.
#[derive(Debug, Clone, Copy)]
pub struct CpuFeatures {
    /// Best SIMD instruction set available.
    pub simd: SimdLevel,
    /// Number of logical CPUs (for sizing worker pools).
    pub num_logical_cpus: usize,
}

static FEATURES: OnceLock<CpuFeatures> = OnceLock::new();

/// Return cached CPU features, detecting them on first call.
pub fn cpu_features() -> CpuFeatures {
    *FEATURES.get_or_init(detect)
}

/// Convenience accessor for the best SIMD level.
pub fn simd_level() -> SimdLevel {
    cpu_features().simd
}

fn detect() -> CpuFeatures {
    CpuFeatures {
        simd: detect_simd(),
        num_logical_cpus: std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1),
    }
}

#[cfg(target_arch = "x86_64")]
fn detect_simd() -> SimdLevel {
    if std::is_x86_feature_detected!("avx512f") {
        SimdLevel::Avx512
    } else if std::is_x86_feature_detected!("avx2") {
        SimdLevel::Avx2
    } else if std::is_x86_feature_detected!("sse4.2") {
        SimdLevel::Sse42
    } else {
        SimdLevel::Scalar
    }
}

#[cfg(target_arch = "aarch64")]
fn detect_simd() -> SimdLevel {
    // NEON is mandatory on AArch64.
    SimdLevel::Neon
}

#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
fn detect_simd() -> SimdLevel {
    SimdLevel::Scalar
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detection_runs_and_caches() {
        let a = cpu_features();
        let b = cpu_features();
        assert!(a.num_logical_cpus >= 1);
        // Same cached value.
        assert_eq!(a.simd, b.simd);
    }
}
