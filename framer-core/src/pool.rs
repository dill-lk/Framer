//! Buffer pool that recycles backing allocations to avoid hot-path `malloc`s.
//!
//! The pool hands out [`AlignedBuf`]s of a fixed size. When a buffer is returned
//! it is zeroed and parked for reuse. This is the single biggest perf win after
//! zero-copy framing, because a 60fps 4K pipeline would otherwise allocate and
//! free megabytes per frame.

use std::sync::Mutex;

use framer_util::AlignedBuf;

/// A fixed-size buffer pool.
///
/// Thread-safe via a short-held mutex around a free list. (A lock-free stack is
/// a future optimization; correctness first.)
pub struct BufferPool {
    free: Mutex<Vec<AlignedBuf>>,
    buf_size: usize,
    align: usize,
    max_idle: usize,
}

impl BufferPool {
    /// Create a pool of `buf_size`-byte buffers aligned to `align`, keeping at
    /// most `max_idle` recycled buffers parked (extras are dropped on return).
    pub fn new(buf_size: usize, align: usize, max_idle: usize) -> Self {
        BufferPool {
            free: Mutex::new(Vec::new()),
            buf_size,
            align,
            max_idle,
        }
    }

    /// Pre-allocate `n` buffers up front (e.g. to warm the pipeline).
    pub fn preallocate(&self, n: usize) {
        let mut free = self.free.lock().unwrap();
        for _ in 0..n.min(self.max_idle) {
            free.push(AlignedBuf::with_align(self.buf_size, self.align));
        }
    }

    /// Take a zeroed buffer from the pool, allocating a new one if empty.
    pub fn take(&self) -> AlignedBuf {
        if let Some(mut buf) = self.free.lock().unwrap().pop() {
            buf.zero();
            buf
        } else {
            AlignedBuf::with_align(self.buf_size, self.align)
        }
    }

    /// Return a buffer to the pool for reuse. Wrong-sized buffers are dropped.
    pub fn give(&self, buf: AlignedBuf) {
        if buf.len() != self.buf_size || buf.align() != self.align {
            return; // not ours / wrong shape: let it drop
        }
        let mut free = self.free.lock().unwrap();
        if free.len() < self.max_idle {
            free.push(buf);
        }
    }

    /// Number of buffers currently parked for reuse.
    pub fn idle_count(&self) -> usize {
        self.free.lock().unwrap().len()
    }

    /// The buffer size this pool manages.
    pub fn buf_size(&self) -> usize {
        self.buf_size
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recycles_buffers() {
        let pool = BufferPool::new(4096, 64, 8);
        pool.preallocate(2);
        assert_eq!(pool.idle_count(), 2);

        let mut b = pool.take();
        assert_eq!(pool.idle_count(), 1);
        b.as_mut_slice()[0] = 5;
        pool.give(b);
        assert_eq!(pool.idle_count(), 2);

        // taken buffer must be re-zeroed
        let b2 = pool.take();
        assert_eq!(b2.as_slice()[0], 0);
    }

    #[test]
    fn rejects_wrong_size() {
        let pool = BufferPool::new(4096, 64, 8);
        pool.give(AlignedBuf::with_align(2048, 64)); // wrong size -> dropped
        assert_eq!(pool.idle_count(), 0);
    }

    #[test]
    fn caps_idle() {
        let pool = BufferPool::new(16, 16, 1);
        pool.give(AlignedBuf::with_align(16, 16));
        pool.give(AlignedBuf::with_align(16, 16));
        assert_eq!(pool.idle_count(), 1); // capped at max_idle
    }
}
