//! Pixel formats and per-plane geometry helpers.

/// Supported raw pixel formats. Extend as filters/codecs need them.
///
/// Variant names follow the FFmpeg convention (e.g. `Yuv420p` == `yuv420p`).
#[allow(missing_docs)] // variant names are self-describing
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PixelFormat {
    /// Planar Y'CbCr 4:2:0, 8-bit. The workhorse for H.264/AAC video.
    Yuv420p,
    /// Planar Y'CbCr 4:2:2, 8-bit.
    Yuv422p,
    /// Planar Y'CbCr 4:4:4, 8-bit.
    Yuv444p,
    /// Semi-planar 4:2:0 (Y plane + interleaved UV). Common from HW decoders.
    Nv12,
    /// Packed RGB, 8 bits per channel, no alpha.
    Rgb24,
    /// Packed RGBA, 8 bits per channel.
    Rgba,
    /// Packed BGRA, 8 bits per channel.
    Bgra,
    /// Single 8-bit grayscale plane.
    Gray8,
}

impl PixelFormat {
    /// Number of planes for this format.
    pub fn plane_count(self) -> usize {
        match self {
            PixelFormat::Yuv420p | PixelFormat::Yuv422p | PixelFormat::Yuv444p => 3,
            PixelFormat::Nv12 => 2,
            PixelFormat::Rgb24 | PixelFormat::Rgba | PixelFormat::Bgra | PixelFormat::Gray8 => 1,
        }
    }

    /// Bytes-per-pixel for *packed* formats; meaningless for planar (returns the
    /// luma byte width = 1). Use [`plane_dimensions`] for planar layout.
    pub fn bytes_per_pixel(self) -> usize {
        match self {
            PixelFormat::Rgb24 => 3,
            PixelFormat::Rgba | PixelFormat::Bgra => 4,
            PixelFormat::Gray8
            | PixelFormat::Yuv420p
            | PixelFormat::Yuv422p
            | PixelFormat::Yuv444p
            | PixelFormat::Nv12 => 1,
        }
    }

    /// True if the format carries an alpha channel.
    pub fn has_alpha(self) -> bool {
        matches!(self, PixelFormat::Rgba | PixelFormat::Bgra)
    }

    /// Logical width/height (in samples) of plane `idx` for a frame of
    /// `width`×`height`. Returns `None` if `idx` is out of range.
    ///
    /// For NV12, plane 1 is the interleaved UV plane: its width counts *pairs*
    /// expressed as full-width chroma (width/2 samples × 2 bytes handled by the
    /// caller's stride).
    pub fn plane_dimensions(self, idx: usize, width: u32, height: u32) -> Option<(u32, u32)> {
        if idx >= self.plane_count() {
            return None;
        }
        let (cw, ch) = self.chroma_subsampling();
        Some(match (self, idx) {
            // Luma / single plane / packed
            (_, 0) => (width, height),
            // Chroma planes for planar YUV
            (PixelFormat::Yuv420p | PixelFormat::Yuv422p | PixelFormat::Yuv444p, _) => {
                (div_ceil(width, cw), div_ceil(height, ch))
            }
            // NV12 interleaved UV plane: half height, full width of paired samples
            (PixelFormat::Nv12, 1) => (div_ceil(width, 1), div_ceil(height, 2)),
            _ => return None,
        })
    }

    /// Chroma subsampling factors `(horizontal, vertical)`.
    /// e.g. 4:2:0 → (2, 2); 4:2:2 → (2, 1); 4:4:4 → (1, 1).
    pub fn chroma_subsampling(self) -> (u32, u32) {
        match self {
            PixelFormat::Yuv420p | PixelFormat::Nv12 => (2, 2),
            PixelFormat::Yuv422p => (2, 1),
            _ => (1, 1),
        }
    }

    /// Minimum tightly-packed stride (bytes per row) for plane `idx`.
    pub fn min_stride(self, idx: usize, width: u32) -> Option<usize> {
        let (pw, _) = self.plane_dimensions(idx, width, 1)?;
        let bytes = match (self, idx) {
            (PixelFormat::Nv12, 1) => 2,                // interleaved UV: 2 bytes/sample-pair
            _ => self.per_plane_bytes(idx),
        };
        Some(pw as usize * bytes)
    }

    fn per_plane_bytes(self, idx: usize) -> usize {
        match self {
            PixelFormat::Rgb24 if idx == 0 => 3,
            PixelFormat::Rgba | PixelFormat::Bgra if idx == 0 => 4,
            _ => 1,
        }
    }
}

#[inline]
fn div_ceil(a: u32, b: u32) -> u32 {
    if b == 0 {
        a
    } else {
        a.div_ceil(b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yuv420p_planes() {
        let f = PixelFormat::Yuv420p;
        assert_eq!(f.plane_count(), 3);
        assert_eq!(f.plane_dimensions(0, 1920, 1080), Some((1920, 1080)));
        assert_eq!(f.plane_dimensions(1, 1920, 1080), Some((960, 540)));
        assert_eq!(f.plane_dimensions(2, 1920, 1080), Some((960, 540)));
        assert_eq!(f.plane_dimensions(3, 1920, 1080), None);
    }

    #[test]
    fn odd_dimensions_round_up() {
        let f = PixelFormat::Yuv420p;
        assert_eq!(f.plane_dimensions(1, 1921, 1081), Some((961, 541)));
    }

    #[test]
    fn packed_strides() {
        assert_eq!(PixelFormat::Rgba.min_stride(0, 100), Some(400));
        assert_eq!(PixelFormat::Rgb24.min_stride(0, 100), Some(300));
    }
}
