//! SIMD-accelerated pixel blending kernels with runtime dispatch.
//!
//! The hot operation here is **alpha blend**:
//! `dst[i] = (a[i] * alpha + b[i] * (255 - alpha) + 127) / 255` for 8-bit pixels.
//! This is the core of `overlay`, `blend`, and cross-fades.
//!
//! Dispatch strategy (the FRAMER way):
//! 1. Detect the CPU's best SIMD level once ([`framer_util::cpu`]).
//! 2. Call the widest safe kernel; fall back to scalar on unsupported CPUs.
//!
//! The scalar kernel is always correct and is what the SIMD kernels are tested
//! against (bit-exact), so adding a new architecture can never change output.

use framer_util::cpu::{simd_level, SimdLevel};

/// Alpha-blend `a` over `b` into `dst`, all the same length.
///
/// `alpha` is 0..=255 (255 = fully `a`). Picks the best available kernel at
/// runtime. Output is bit-identical to [`blend_scalar`] regardless of SIMD.
pub fn alpha_blend(dst: &mut [u8], a: &[u8], b: &[u8], alpha: u8) {
    let n = dst.len().min(a.len()).min(b.len());
    let (dst, a, b) = (&mut dst[..n], &a[..n], &b[..n]);

    match simd_level() {
        #[cfg(target_arch = "x86_64")]
        SimdLevel::Avx2 | SimdLevel::Avx512 => {
            // SAFETY: dispatched only when the CPU reports AVX2 support.
            unsafe { blend_avx2(dst, a, b, alpha) }
        }
        _ => blend_scalar(dst, a, b, alpha),
    }
}

/// Portable, always-correct scalar reference implementation.
pub fn blend_scalar(dst: &mut [u8], a: &[u8], b: &[u8], alpha: u8) {
    let af = alpha as u16;
    let bf = 255 - af;
    for ((d, &x), &y) in dst.iter_mut().zip(a).zip(b) {
        // Rounded fixed-point: (x*af + y*bf + 127) / 255
        let v = x as u16 * af + y as u16 * bf + 127;
        // Fast /255 approximation that is exact for this range:
        *d = (((v + (v >> 8)) >> 8) & 0xff) as u8;
    }
}

/// AVX2 kernel: 16 bytes/iteration via 16-bit lanes.
///
/// # Safety
/// Caller must ensure the CPU supports AVX2 (guaranteed by [`alpha_blend`]'s
/// dispatch). Slices are assumed equal length.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn blend_avx2(dst: &mut [u8], a: &[u8], b: &[u8], alpha: u8) {
    use std::arch::x86_64::*;

    let n = dst.len();
    let af = _mm256_set1_epi16(alpha as i16);
    let bf = _mm256_set1_epi16((255 - alpha as u16) as i16);
    let bias = _mm256_set1_epi16(127);

    let mut i = 0;
    // Process 16 bytes per iteration (widened to 16x u16 lanes).
    while i + 16 <= n {
        // Load 16 bytes from each source, zero-extend to 16-bit lanes.
        let xa = _mm256_cvtepu8_epi16(_mm_loadu_si128(a.as_ptr().add(i) as *const __m128i));
        let xb = _mm256_cvtepu8_epi16(_mm_loadu_si128(b.as_ptr().add(i) as *const __m128i));

        // v = xa*af + xb*bf + 127
        let mut v = _mm256_mullo_epi16(xa, af);
        v = _mm256_add_epi16(v, _mm256_mullo_epi16(xb, bf));
        v = _mm256_add_epi16(v, bias);

        // /255 via (v + (v>>8)) >> 8
        let v2 = _mm256_add_epi16(v, _mm256_srli_epi16(v, 8));
        let res16 = _mm256_srli_epi16(v2, 8);

        // Pack 16x u16 -> 16x u8. _mm256_packus_epi16 interleaves the two 128-bit
        // lanes, so permute back into order.
        let packed = _mm256_packus_epi16(res16, res16);
        let permuted = _mm256_permute4x64_epi64(packed, 0b1101_1000);
        let low = _mm256_castsi256_si128(permuted);
        _mm_storeu_si128(dst.as_mut_ptr().add(i) as *mut __m128i, low);

        i += 16;
    }

    // Scalar tail for the remaining < 16 bytes.
    if i < n {
        blend_scalar(&mut dst[i..], &a[i..], &b[i..], alpha);
    }
}

/// Report which kernel `alpha_blend` will use on this machine (for diagnostics).
pub fn active_kernel() -> &'static str {
    match simd_level() {
        #[cfg(target_arch = "x86_64")]
        SimdLevel::Avx2 | SimdLevel::Avx512 => "avx2",
        SimdLevel::Neon => "neon(scalar-fallback)",
        _ => "scalar",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blend_extremes() {
        let a = [200u8; 64];
        let b = [10u8; 64];
        let mut d = [0u8; 64];

        alpha_blend(&mut d, &a, &b, 255); // full a
        assert!(d.iter().all(|&v| v == 200));

        alpha_blend(&mut d, &a, &b, 0); // full b
        assert!(d.iter().all(|&v| v == 10));
    }

    #[test]
    fn blend_midpoint() {
        let a = [100u8; 33]; // odd length to exercise the tail
        let b = [200u8; 33];
        let mut d = [0u8; 33];
        alpha_blend(&mut d, &a, &b, 128);
        // ~ halfway between 100 and 200 = ~150
        assert!(
            d.iter().all(|&v| (149..=151).contains(&v)),
            "got {:?}",
            d[0]
        );
    }

    #[test]
    fn simd_matches_scalar_bit_exact() {
        // Pseudo-random data; SIMD output MUST equal scalar output everywhere.
        let mut a = vec![0u8; 1000];
        let mut b = vec![0u8; 1000];
        for i in 0..1000 {
            a[i] = ((i * 37 + 11) % 256) as u8;
            b[i] = ((i * 91 + 7) % 256) as u8;
        }
        for &alpha in &[0u8, 1, 64, 127, 128, 200, 254, 255] {
            let mut got = vec![0u8; 1000];
            let mut want = vec![0u8; 1000];
            alpha_blend(&mut got, &a, &b, alpha);
            blend_scalar(&mut want, &a, &b, alpha);
            assert_eq!(got, want, "mismatch at alpha={alpha}");
        }
    }

    #[test]
    fn kernel_name_nonempty() {
        assert!(!active_kernel().is_empty());
    }
}
