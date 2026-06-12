//! The filter abstraction.
//!
//! A filter transforms one [`Frame`] into zero or more output frames. Most are
//! 1-in-1-out (scale, crop, format convert); some buffer (fps), some fan out.
//! Filters compose into a graph, but the trait stays minimal.

use framer_core::Frame;
use framer_util::Result;

/// A single processing stage over frames.
pub trait Filter: Send {
    /// A short name, e.g. `"scale"`.
    fn name(&self) -> &str;

    /// Process one input frame, pushing any produced frames into `out`.
    fn filter(&mut self, input: Frame, out: &mut Vec<Frame>) -> Result<()>;

    /// Flush buffered frames at end-of-stream (default: nothing buffered).
    fn flush(&mut self, _out: &mut Vec<Frame>) -> Result<()> {
        Ok(())
    }
}
