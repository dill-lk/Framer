//! Parse and run an ffmpeg-style filter chain string, e.g.
//! `scale=1280:720,crop=640:480:0:0`.

use framer_core::Frame;
use framer_util::{FramerError, Result};

use crate::filter::Filter;
use crate::video::{CropFilter, FadeFilter, ScaleFilter};

/// An ordered list of filters applied left-to-right.
pub struct FilterChain {
    filters: Vec<Box<dyn Filter>>,
}

impl FilterChain {
    /// Build a chain from a comma-separated `name=args` spec.
    ///
    /// Supported filters: `scale`, `crop`.
    pub fn parse(spec: &str) -> Result<Self> {
        let mut filters: Vec<Box<dyn Filter>> = Vec::new();
        for stage in spec.split(',') {
            let stage = stage.trim();
            if stage.is_empty() {
                continue;
            }
            let (name, args) = stage.split_once('=').unwrap_or((stage, ""));
            let f: Box<dyn Filter> = match name.trim() {
                "scale" => Box::new(ScaleFilter::parse(args)?),
                "crop" => Box::new(CropFilter::parse(args)?),
                "fade" => Box::new(FadeFilter::parse(args)?),
                other => {
                    return Err(FramerError::unsupported(format!(
                        "unknown filter '{other}' (supported: scale, crop, fade)"
                    )))
                }
            };
            filters.push(f);
        }
        if filters.is_empty() {
            return Err(FramerError::invalid_argument("empty filter chain"));
        }
        Ok(FilterChain { filters })
    }

    /// Number of stages.
    pub fn len(&self) -> usize {
        self.filters.len()
    }

    /// True if the chain has no stages.
    pub fn is_empty(&self) -> bool {
        self.filters.is_empty()
    }

    /// Names of the stages in order (for diagnostics/UI).
    pub fn names(&self) -> Vec<&str> {
        self.filters.iter().map(|f| f.name()).collect()
    }

    /// Run one input frame through every stage in order, collecting the final
    /// outputs. Each stage may produce multiple frames; all are carried forward.
    pub fn run(&mut self, input: Frame, out: &mut Vec<Frame>) -> Result<()> {
        let mut current = vec![input];
        for filter in &mut self.filters {
            let mut next = Vec::new();
            for frame in current.drain(..) {
                filter.filter(frame, &mut next)?;
            }
            current = next;
        }
        out.extend(current);
        Ok(())
    }

    /// Flush all stages at end-of-stream.
    pub fn flush(&mut self, out: &mut Vec<Frame>) -> Result<()> {
        for filter in &mut self.filters {
            filter.flush(out)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use framer_core::frame::VideoFrame;
    use framer_util::PixelFormat;

    #[test]
    fn parse_multi_stage() {
        let c = FilterChain::parse("scale=16:16,crop=8:8:0:0").unwrap();
        assert_eq!(c.len(), 2);
        assert_eq!(c.names(), vec!["scale", "crop"]);
    }

    #[test]
    fn unknown_filter_errors() {
        assert!(FilterChain::parse("flobnicate=1:2").is_err());
    }

    #[test]
    fn chain_scale_then_crop() {
        // 4x4 -> scale to 8x8 -> crop 4x4 at (0,0)
        let src = VideoFrame::alloc(PixelFormat::Gray8, 4, 4, 64);
        let mut c = FilterChain::parse("scale=8:8,crop=4:4:0:0").unwrap();
        let mut out = Vec::new();
        c.run(Frame::Video(src), &mut out).unwrap();
        assert_eq!(out.len(), 1);
        let Frame::Video(d) = &out[0] else { panic!() };
        assert_eq!((d.width(), d.height()), (4, 4));
    }
}
