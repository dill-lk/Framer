//! A fade filter that blends each frame toward a solid color using the
//! SIMD-accelerated [`alpha_blend`](crate::simd::alpha_blend) kernel.
//!
//! This is the smallest real filter that exercises the SIMD path end-to-end:
//! `out = blend(frame, solid_color, alpha)`. With `alpha = 255` it's a no-op;
//! lower alpha fades toward the color.

use framer_core::frame::VideoFrame;
use framer_core::Frame;
use framer_util::{FramerError, Result};

use crate::filter::Filter;
use crate::simd::alpha_blend;

/// Blend each frame toward a constant luma/level by `alpha` (255 = unchanged).
pub struct FadeFilter {
    alpha: u8,
    color: u8,
}

impl FadeFilter {
    /// Create a fade with blend factor `alpha` toward grayscale `color`.
    pub fn new(alpha: u8, color: u8) -> Self {
        FadeFilter { alpha, color }
    }

    /// Parse `fade=ALPHA:COLOR` (both 0..=255). `COLOR` defaults to 0 (black).
    pub fn parse(arg: &str) -> Result<Self> {
        let parts: Vec<&str> = arg.split(':').collect();
        let alpha: u8 = parts
            .first()
            .and_then(|s| s.trim().parse().ok())
            .ok_or_else(|| FramerError::invalid_argument("fade expects ALPHA[:COLOR]"))?;
        let color: u8 = parts
            .get(1)
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(0);
        Ok(FadeFilter::new(alpha, color))
    }
}

impl Filter for FadeFilter {
    fn name(&self) -> &str {
        "fade"
    }

    fn filter(&mut self, input: Frame, out: &mut Vec<Frame>) -> Result<()> {
        let Frame::Video(src) = input else {
            return Err(FramerError::invalid_argument("fade needs a video frame"));
        };
        let format = src.format();
        let mut dst = VideoFrame::alloc(format, src.width(), src.height(), 64);
        dst.pts = src.pts;
        dst.time_base = src.time_base;
        dst.color = src.color;

        let solid_row_color = self.color;
        for i in 0..format.plane_count() {
            let sp = *src.plane(i).expect("src plane");
            let dp = *dst.plane(i).expect("dst plane");
            let src_data = src.plane_data(i).expect("src");
            let dst_data = dst.plane_data_mut(i).expect("dst");
            let row_bytes = dp.width as usize;
            let solid = vec![solid_row_color; row_bytes];
            for row in 0..dp.height as usize {
                let s = &src_data[row * sp.stride..row * sp.stride + row_bytes];
                let d = &mut dst_data[row * dp.stride..row * dp.stride + row_bytes];
                alpha_blend(d, s, &solid, self.alpha);
            }
        }

        out.push(Frame::Video(dst));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use framer_util::PixelFormat;

    #[test]
    fn parse_args() {
        let f = FadeFilter::parse("128:16").unwrap();
        assert_eq!(f.alpha, 128);
        assert_eq!(f.color, 16);
        assert!(FadeFilter::parse("nope").is_err());
    }

    #[test]
    fn full_alpha_is_identity() {
        let mut src = VideoFrame::alloc(PixelFormat::Gray8, 8, 8, 64);
        for (i, b) in src.plane_data_mut(0).unwrap().iter_mut().enumerate() {
            *b = (i % 256) as u8;
        }
        let mut f = FadeFilter::new(255, 0);
        let mut out = Vec::new();
        f.filter(Frame::Video(src.clone()), &mut out).unwrap();
        let Frame::Video(d) = &out[0] else { panic!() };
        let ss = src.plane(0).unwrap().stride;
        let ds = d.plane(0).unwrap().stride;
        for y in 0..8 {
            for x in 0..8 {
                assert_eq!(
                    src.plane_data(0).unwrap()[y * ss + x],
                    d.plane_data(0).unwrap()[y * ds + x]
                );
            }
        }
    }

    #[test]
    fn zero_alpha_is_solid_color() {
        let src = VideoFrame::alloc(PixelFormat::Gray8, 8, 8, 64); // all zeros
        let mut f = FadeFilter::new(0, 99);
        let mut out = Vec::new();
        f.filter(Frame::Video(src), &mut out).unwrap();
        let Frame::Video(d) = &out[0] else { panic!() };
        let ds = d.plane(0).unwrap().stride;
        for x in 0..8 {
            assert_eq!(d.plane_data(0).unwrap()[x], 99);
            assert_eq!(d.plane_data(0).unwrap()[ds + x], 99);
        }
    }
}
