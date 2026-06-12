//! Bilinear video scaling.
//!
//! Resizes each plane independently using bilinear interpolation, respecting
//! per-plane dimensions (so YUV chroma planes scale correctly) and row strides.
//! The inner loop is a plain scalar kernel today; it is structured so a
//! `std::simd` kernel can replace [`scale_plane_bilinear`] behind runtime CPU
//! dispatch without touching the filter logic.

use framer_core::frame::VideoFrame;
use framer_core::Frame;
use framer_util::{FramerError, PixelFormat, Result};

use crate::filter::Filter;

/// A bilinear scale filter to a fixed target size.
pub struct ScaleFilter {
    target_w: u32,
    target_h: u32,
}

impl ScaleFilter {
    /// Create a scaler to `width`x`height`.
    pub fn new(width: u32, height: u32) -> Result<Self> {
        if width == 0 || height == 0 {
            return Err(FramerError::invalid_argument(
                "scale target dimensions must be non-zero",
            ));
        }
        Ok(ScaleFilter {
            target_w: width,
            target_h: height,
        })
    }

    /// Parse an ffmpeg-style `scale=W:H` argument (e.g. `"1280:720"`).
    pub fn parse(arg: &str) -> Result<Self> {
        let (w, h) = arg
            .split_once(':')
            .ok_or_else(|| FramerError::invalid_argument("scale expects W:H"))?;
        let w: u32 = w
            .trim()
            .parse()
            .map_err(|_| FramerError::invalid_argument("scale width not a number"))?;
        let h: u32 = h
            .trim()
            .parse()
            .map_err(|_| FramerError::invalid_argument("scale height not a number"))?;
        ScaleFilter::new(w, h)
    }
}

impl Filter for ScaleFilter {
    fn name(&self) -> &str {
        "scale"
    }

    fn filter(&mut self, input: Frame, out: &mut Vec<Frame>) -> Result<()> {
        let Frame::Video(src) = input else {
            return Err(FramerError::invalid_argument("scale needs a video frame"));
        };
        let format = src.format();

        // Allocate the destination at the target size, same format.
        let mut dst = VideoFrame::alloc(format, self.target_w, self.target_h, 64);
        dst.pts = src.pts;
        dst.time_base = src.time_base;
        dst.color = src.color;

        for i in 0..format.plane_count() {
            let sp = *src.plane(i).expect("src plane");
            let dp = *dst.plane(i).expect("dst plane");
            let src_data = src.plane_data(i).expect("src data");
            // Need the dst plane mutably; split borrow by index.
            let dst_data = dst.plane_data_mut(i).expect("dst data");
            scale_plane_bilinear(
                src_data,
                sp.stride,
                sp.width,
                sp.height,
                dst_data,
                dp.stride,
                dp.width,
                dp.height,
                bytes_per_sample(format, i),
            );
        }

        out.push(Frame::Video(dst));
        Ok(())
    }
}

/// Bytes per sample for plane `i` (1 for planar YUV/gray, 3/4 for packed RGB).
fn bytes_per_sample(format: PixelFormat, plane: usize) -> usize {
    format.min_stride(plane, 1).unwrap_or(1)
}

/// Bilinear scale of a single plane.
///
/// `bpp` is bytes per sample (1 for luma/chroma, 3 for rgb24, 4 for rgba). Each
/// channel byte is interpolated independently, which is correct for 8-bit
/// component formats.
#[allow(clippy::too_many_arguments)]
pub fn scale_plane_bilinear(
    src: &[u8],
    src_stride: usize,
    src_w: u32,
    src_h: u32,
    dst: &mut [u8],
    dst_stride: usize,
    dst_w: u32,
    dst_h: u32,
    bpp: usize,
) {
    if dst_w == 0 || dst_h == 0 || src_w == 0 || src_h == 0 {
        return;
    }
    // Map dst pixel center back to src using 16.16 fixed-point ratios.
    // ratio = src / dst; sample at (x+0.5)*ratio - 0.5.
    let x_ratio = ((src_w as u64) << 16) / dst_w as u64;
    let y_ratio = ((src_h as u64) << 16) / dst_h as u64;

    for dy in 0..dst_h as usize {
        // source y position in 16.16
        let sy_fixed = (((dy as u64) << 16) + (1 << 15))
            .saturating_mul(src_h as u64)
            .checked_div(dst_h as u64)
            .unwrap_or(0)
            .saturating_sub(1 << 15);
        let _ = y_ratio;
        let sy = (sy_fixed >> 16) as usize;
        let fy = (sy_fixed & 0xFFFF) as u32;
        let sy1 = (sy + 1).min(src_h as usize - 1);

        let drow = &mut dst[dy * dst_stride..dy * dst_stride + dst_w as usize * bpp];

        for dx in 0..dst_w as usize {
            let sx_fixed = (((dx as u64) << 16) + (1 << 15))
                .saturating_mul(src_w as u64)
                .checked_div(dst_w as u64)
                .unwrap_or(0)
                .saturating_sub(1 << 15);
            let _ = x_ratio;
            let sx = (sx_fixed >> 16) as usize;
            let fx = (sx_fixed & 0xFFFF) as u32;
            let sx1 = (sx + 1).min(src_w as usize - 1);

            for c in 0..bpp {
                let p00 = src[sy * src_stride + sx * bpp + c] as u32;
                let p01 = src[sy * src_stride + sx1 * bpp + c] as u32;
                let p10 = src[sy1 * src_stride + sx * bpp + c] as u32;
                let p11 = src[sy1 * src_stride + sx1 * bpp + c] as u32;

                // bilinear blend in 16.16 fixed point
                let top = p00 * (65536 - fx) + p01 * fx;
                let bot = p10 * (65536 - fx) + p11 * fx;
                let val = ((top >> 16) * (65536 - fy) + (bot >> 16) * fy) >> 16;
                drow[dx * bpp + c] = val.min(255) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use framer_util::Rational;

    #[test]
    fn parse_arg() {
        let f = ScaleFilter::parse("1280:720").unwrap();
        assert_eq!(f.target_w, 1280);
        assert_eq!(f.target_h, 720);
        assert!(ScaleFilter::parse("bad").is_err());
        assert!(ScaleFilter::parse("0:100").is_err());
    }

    #[test]
    fn upscale_preserves_solid_color() {
        // A solid gray frame upscaled stays solid gray (bilinear of equal values).
        let mut src = VideoFrame::alloc(PixelFormat::Gray8, 2, 2, 64);
        for b in src.plane_data_mut(0).unwrap().iter_mut() {
            *b = 128;
        }
        src.time_base = Rational::new(1, 30);

        let mut f = ScaleFilter::new(8, 8).unwrap();
        let mut out = Vec::new();
        f.filter(Frame::Video(src), &mut out).unwrap();
        assert_eq!(out.len(), 1);
        let Frame::Video(d) = &out[0] else { panic!() };
        assert_eq!(d.width(), 8);
        assert_eq!(d.height(), 8);
        let stride = d.plane(0).unwrap().stride;
        for y in 0..8 {
            for x in 0..8 {
                assert_eq!(d.plane_data(0).unwrap()[y * stride + x], 128);
            }
        }
    }

    #[test]
    fn downscale_dimensions_and_corners() {
        // 4x4 ramp -> 2x2; corners should map roughly to source corners.
        let mut src = VideoFrame::alloc(PixelFormat::Gray8, 4, 4, 64);
        let s = src.plane(0).unwrap().stride;
        for y in 0..4 {
            for x in 0..4 {
                src.plane_data_mut(0).unwrap()[y * s + x] = (y * 4 + x) as u8 * 16;
            }
        }
        let mut f = ScaleFilter::new(2, 2).unwrap();
        let mut out = Vec::new();
        f.filter(Frame::Video(src), &mut out).unwrap();
        let Frame::Video(d) = &out[0] else { panic!() };
        assert_eq!(d.width(), 2);
        assert_eq!(d.height(), 2);
        // top-left of output should come from near top-left of source (small value)
        let ds = d.plane(0).unwrap().stride;
        let tl = d.plane_data(0).unwrap()[0];
        let br = d.plane_data(0).unwrap()[ds + 1];
        assert!(
            tl < br,
            "top-left {tl} should be darker than bottom-right {br}"
        );
    }

    #[test]
    fn yuv420p_scales_all_planes() {
        let mut src = VideoFrame::alloc(PixelFormat::Yuv420p, 16, 16, 64);
        // fill planes with distinct constants
        for p in 0..3 {
            let v = (p as u8 + 1) * 50;
            for b in src.plane_data_mut(p).unwrap().iter_mut() {
                *b = v;
            }
        }
        let mut f = ScaleFilter::new(8, 8).unwrap();
        let mut out = Vec::new();
        f.filter(Frame::Video(src), &mut out).unwrap();
        let Frame::Video(d) = &out[0] else { panic!() };
        assert_eq!(d.width(), 8);
        assert_eq!(d.height(), 8);
        // chroma plane is 4x4 for an 8x8 yuv420p frame
        assert_eq!(d.plane(1).unwrap().width, 4);
        assert_eq!(d.plane(1).unwrap().height, 4);
        // constant planes stay constant
        assert_eq!(d.plane_data(1).unwrap()[0], 100);
    }
}
