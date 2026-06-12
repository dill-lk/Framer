//! Video cropping.
//!
//! Extracts a `w`x`h` rectangle at offset `(x, y)` from each frame, respecting
//! per-plane chroma subsampling (chroma offsets/sizes are divided by the
//! subsampling factor) and strides. Zero-copy isn't possible across a crop that
//! changes plane geometry, so we copy the cropped region into a fresh frame.

use framer_core::frame::VideoFrame;
use framer_core::Frame;
use framer_util::{FramerError, Result};

/// A crop filter to a fixed rectangle.
pub struct CropFilter {
    w: u32,
    h: u32,
    x: u32,
    y: u32,
}

impl CropFilter {
    /// Create a crop of `w`x`h` at top-left `(x, y)`.
    pub fn new(w: u32, h: u32, x: u32, y: u32) -> Result<Self> {
        if w == 0 || h == 0 {
            return Err(FramerError::invalid_argument("crop size must be non-zero"));
        }
        Ok(CropFilter { w, h, x, y })
    }

    /// Parse an ffmpeg-style `crop=W:H:X:Y` (X/Y optional, default centered? we
    /// default to 0:0 to keep it predictable).
    pub fn parse(arg: &str) -> Result<Self> {
        let parts: Vec<&str> = arg.split(':').collect();
        if parts.len() < 2 {
            return Err(FramerError::invalid_argument("crop expects at least W:H"));
        }
        let parse = |s: &str| -> Result<u32> {
            s.trim()
                .parse()
                .map_err(|_| FramerError::invalid_argument("crop value not a number"))
        };
        let w = parse(parts[0])?;
        let h = parse(parts[1])?;
        let x = if parts.len() > 2 { parse(parts[2])? } else { 0 };
        let y = if parts.len() > 3 { parse(parts[3])? } else { 0 };
        CropFilter::new(w, h, x, y)
    }
}

impl crate::filter::Filter for CropFilter {
    fn name(&self) -> &str {
        "crop"
    }

    fn filter(&mut self, input: Frame, out: &mut Vec<Frame>) -> Result<()> {
        let Frame::Video(src) = input else {
            return Err(FramerError::invalid_argument("crop needs a video frame"));
        };
        let format = src.format();

        // Validate the crop rectangle lies within the source.
        if self.x + self.w > src.width() || self.y + self.h > src.height() {
            return Err(FramerError::invalid_argument(format!(
                "crop {}x{}+{}+{} exceeds source {}x{}",
                self.w,
                self.h,
                self.x,
                self.y,
                src.width(),
                src.height()
            )));
        }

        let mut dst = VideoFrame::alloc(format, self.w, self.h, 64);
        dst.pts = src.pts;
        dst.time_base = src.time_base;
        dst.color = src.color;

        let (csx, csy) = format.chroma_subsampling();
        for i in 0..format.plane_count() {
            let sp = *src.plane(i).expect("src plane");
            let dp = *dst.plane(i).expect("dst plane");
            let src_data = src.plane_data(i).expect("src data");
            let dst_data = dst.plane_data_mut(i).expect("dst data");

            // Chroma planes use subsampled offsets/sizes.
            let (ox, oy) = if i == 0 {
                (self.x as usize, self.y as usize)
            } else {
                ((self.x / csx) as usize, (self.y / csy) as usize)
            };
            let row_bytes = dp.width as usize; // 1 byte/sample for supported formats

            for row in 0..dp.height as usize {
                let src_off = (oy + row) * sp.stride + ox;
                let dst_off = row * dp.stride;
                dst_data[dst_off..dst_off + row_bytes]
                    .copy_from_slice(&src_data[src_off..src_off + row_bytes]);
            }
        }

        out.push(Frame::Video(dst));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filter::Filter;
    use framer_util::PixelFormat;

    #[test]
    fn parse_variants() {
        assert!(CropFilter::parse("100:50").is_ok());
        assert!(CropFilter::parse("100:50:10:20").is_ok());
        assert!(CropFilter::parse("bad").is_err());
    }

    #[test]
    fn crop_extracts_correct_region() {
        // 4x4 gray ramp; crop a 2x2 at (1,1).
        let mut src = VideoFrame::alloc(PixelFormat::Gray8, 4, 4, 64);
        let s = src.plane(0).unwrap().stride;
        for y in 0..4 {
            for x in 0..4 {
                src.plane_data_mut(0).unwrap()[y * s + x] = (y * 4 + x) as u8;
            }
        }
        let mut f = CropFilter::new(2, 2, 1, 1).unwrap();
        let mut out = Vec::new();
        f.filter(Frame::Video(src), &mut out).unwrap();
        let Frame::Video(d) = &out[0] else { panic!() };
        let ds = d.plane(0).unwrap().stride;
        // expected values: rows 1..3, cols 1..3 => (1,1)=5 (1,2)=6 (2,1)=9 (2,2)=10
        assert_eq!(d.plane_data(0).unwrap()[0], 5);
        assert_eq!(d.plane_data(0).unwrap()[1], 6);
        assert_eq!(d.plane_data(0).unwrap()[ds], 9);
        assert_eq!(d.plane_data(0).unwrap()[ds + 1], 10);
    }

    #[test]
    fn crop_out_of_bounds_errors() {
        let src = VideoFrame::alloc(PixelFormat::Gray8, 4, 4, 64);
        let mut f = CropFilter::new(4, 4, 2, 2).unwrap(); // 2+4 > 4
        let mut out = Vec::new();
        assert!(f.filter(Frame::Video(src), &mut out).is_err());
    }
}
