//! Aligned heap buffers for SIMD-friendly pixel/sample storage.
//!
//! Decoders and SIMD kernels want rows/blocks aligned to 16/32/64 bytes.
//! [`AlignedBuf`] allocates a byte buffer at a chosen power-of-two alignment and
//! exposes safe slice access. It is the building block the buffer pool recycles.

use std::alloc::{self, Layout};
use std::ptr::NonNull;
use std::slice;

/// Default SIMD alignment (AVX2 = 32 bytes; use 64 for AVX-512 / cache lines).
pub const DEFAULT_ALIGN: usize = 64;

/// A heap-allocated, explicitly aligned byte buffer.
///
/// The length is fixed at construction. Contents start zeroed.
pub struct AlignedBuf {
    ptr: NonNull<u8>,
    len: usize,
    align: usize,
}

// Safe: AlignedBuf owns a unique heap allocation of plain bytes.
unsafe impl Send for AlignedBuf {}
unsafe impl Sync for AlignedBuf {}

impl AlignedBuf {
    /// Allocate `len` zeroed bytes aligned to [`DEFAULT_ALIGN`].
    pub fn new(len: usize) -> Self {
        Self::with_align(len, DEFAULT_ALIGN)
    }

    /// Allocate `len` zeroed bytes aligned to `align` (must be a power of two).
    pub fn with_align(len: usize, align: usize) -> Self {
        assert!(align.is_power_of_two(), "align must be a power of two");
        if len == 0 {
            // Use a dangling-but-aligned pointer for zero-length buffers.
            return AlignedBuf {
                ptr: NonNull::new(align as *mut u8).unwrap_or(NonNull::dangling()),
                len: 0,
                align,
            };
        }
        let layout = Layout::from_size_align(len, align).expect("valid layout");
        // SAFETY: layout has non-zero size; alloc_zeroed returns zeroed memory.
        let raw = unsafe { alloc::alloc_zeroed(layout) };
        let ptr = NonNull::new(raw).unwrap_or_else(|| alloc::handle_alloc_error(layout));
        AlignedBuf { ptr, len, align }
    }

    /// Number of bytes in the buffer.
    #[inline]
    pub fn len(&self) -> usize {
        self.len
    }

    /// True if the buffer has zero length.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The alignment this buffer was created with.
    #[inline]
    pub fn align(&self) -> usize {
        self.align
    }

    /// Immutable view of the whole buffer.
    #[inline]
    pub fn as_slice(&self) -> &[u8] {
        if self.len == 0 {
            return &[];
        }
        // SAFETY: ptr is valid for len bytes for the buffer's lifetime.
        unsafe { slice::from_raw_parts(self.ptr.as_ptr(), self.len) }
    }

    /// Mutable view of the whole buffer.
    #[inline]
    pub fn as_mut_slice(&mut self) -> &mut [u8] {
        if self.len == 0 {
            return &mut [];
        }
        // SAFETY: ptr is valid for len bytes; &mut self guarantees exclusivity.
        unsafe { slice::from_raw_parts_mut(self.ptr.as_ptr(), self.len) }
    }

    /// Zero the entire buffer (used when recycling from a pool).
    pub fn zero(&mut self) {
        self.as_mut_slice().fill(0);
    }
}

impl Drop for AlignedBuf {
    fn drop(&mut self) {
        if self.len == 0 {
            return;
        }
        let layout = Layout::from_size_align(self.len, self.align).expect("valid layout");
        // SAFETY: ptr came from alloc_zeroed with this exact layout.
        unsafe { alloc::dealloc(self.ptr.as_ptr(), layout) };
    }
}

impl std::fmt::Debug for AlignedBuf {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AlignedBuf")
            .field("len", &self.len)
            .field("align", &self.align)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alloc_is_aligned_and_zeroed() {
        let buf = AlignedBuf::with_align(1000, 64);
        assert_eq!(buf.len(), 1000);
        assert_eq!(buf.as_ptr_addr() % 64, 0);
        assert!(buf.as_slice().iter().all(|&b| b == 0));
    }

    #[test]
    fn write_then_read() {
        let mut buf = AlignedBuf::new(16);
        buf.as_mut_slice()[0] = 42;
        assert_eq!(buf.as_slice()[0], 42);
        buf.zero();
        assert_eq!(buf.as_slice()[0], 0);
    }

    #[test]
    fn zero_len_is_safe() {
        let buf = AlignedBuf::new(0);
        assert!(buf.is_empty());
        assert_eq!(buf.as_slice().len(), 0);
    }

    // test helper
    impl AlignedBuf {
        fn as_ptr_addr(&self) -> usize {
            self.ptr.as_ptr() as usize
        }
    }
}
