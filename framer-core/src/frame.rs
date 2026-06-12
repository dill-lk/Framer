//! Zero-copy raw frames.
//!
//! A frame shares a single reference-counted [`AlignedBuf`] across the pipeline.
//! "Zero-copy" means passing a frame downstream clones an `Arc`, not the pixels.
//! Each plane is described by an offset + stride into that shared buffer, so we
//! correctly model the row alignment real decoders emit (`stride >= width`).

use std::sync::Arc;

use framer_util::{
    audio::SampleFormat, color::ColorInfo, pixel::PixelFormat, AlignedBuf, ChannelLayout, Rational,
};
use smallvec::SmallVec;

/// Description of one image plane inside the shared backing buffer.
#[derive(Debug, Clone, Copy)]
pub struct Plane {
    /// Byte offset of the plane's first row within the backing buffer.
    pub offset: usize,
    /// Bytes between the start of consecutive rows (row stride/linesize).
    pub stride: usize,
    /// Logical sample width of the plane.
    pub width: u32,
    /// Number of rows in the plane.
    pub height: u32,
}

/// A decoded video frame with shared, strided plane storage.
#[derive(Clone)]
pub struct VideoFrame {
    buf: Arc<AlignedBuf>,
    planes: SmallVec<[Plane; 4]>,
    format: PixelFormat,
    width: u32,
    height: u32,
    /// Presentation timestamp in `time_base` units.
    pub pts: i64,
    /// Time base for `pts`.
    pub time_base: Rational,
    /// Color metadata (HDR-ready).
    pub color: ColorInfo,
}

impl VideoFrame {
    /// Allocate a fresh frame with tightly-but-aligned-packed planes.
    ///
    /// Each plane row is padded up to a multiple of `row_align` bytes so SIMD
    /// kernels can over-read/write a row safely.
    pub fn alloc(format: PixelFormat, width: u32, height: u32, row_align: usize) -> Self {
        let mut planes: SmallVec<[Plane; 4]> = SmallVec::new();
        let mut offset = 0usize;
        for i in 0..format.plane_count() {
            let (pw, ph) = format
                .plane_dimensions(i, width, height)
                .expect("plane index in range");
            let min = format.min_stride(i, width).unwrap_or(pw as usize);
            let stride = round_up(min, row_align.max(1));
            planes.push(Plane {
                offset,
                stride,
                width: pw,
                height: ph,
            });
            offset += stride * ph as usize;
        }
        let buf = Arc::new(AlignedBuf::new(offset));
        VideoFrame {
            buf,
            planes,
            format,
            width,
            height,
            pts: 0,
            time_base: Rational::new(1, 1),
            color: ColorInfo::default(),
        }
    }

    /// Pixel format.
    pub fn format(&self) -> PixelFormat {
        self.format
    }
    /// Frame width in pixels.
    pub fn width(&self) -> u32 {
        self.width
    }
    /// Frame height in pixels.
    pub fn height(&self) -> u32 {
        self.height
    }
    /// Number of planes.
    pub fn plane_count(&self) -> usize {
        self.planes.len()
    }
    /// Geometry of plane `idx`.
    pub fn plane(&self, idx: usize) -> Option<&Plane> {
        self.planes.get(idx)
    }

    /// Immutable byte view of plane `idx` (the full plane region including stride
    /// padding on the last row's tail is excluded).
    pub fn plane_data(&self, idx: usize) -> Option<&[u8]> {
        let p = self.planes.get(idx)?;
        let len = p.stride * p.height as usize;
        self.buf.as_slice().get(p.offset..p.offset + len)
    }

    /// Mutable byte view of plane `idx`. Requires unique ownership of the buffer;
    /// if the buffer is shared this performs a copy-on-write clone first.
    pub fn plane_data_mut(&mut self, idx: usize) -> Option<&mut [u8]> {
        let (offset, len) = {
            let p = self.planes.get(idx)?;
            (p.offset, p.stride * p.height as usize)
        };
        let buf = Arc::make_mut_aligned(&mut self.buf);
        buf.as_mut_slice().get_mut(offset..offset + len)
    }

    /// Total bytes of the backing buffer.
    pub fn byte_len(&self) -> usize {
        self.buf.len()
    }

    /// Number of strong references to the underlying buffer (for pool accounting).
    pub fn ref_count(&self) -> usize {
        Arc::strong_count(&self.buf)
    }
}

impl std::fmt::Debug for VideoFrame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VideoFrame")
            .field("format", &self.format)
            .field("width", &self.width)
            .field("height", &self.height)
            .field("planes", &self.planes.len())
            .field("pts", &self.pts)
            .finish()
    }
}

/// A decoded audio frame sharing a single backing buffer across the pipeline.
#[derive(Clone)]
pub struct AudioFrame {
    buf: Arc<AlignedBuf>,
    format: SampleFormat,
    channels: ChannelLayout,
    sample_rate: u32,
    /// Samples per channel.
    samples: usize,
    /// Presentation timestamp in `time_base` units.
    pub pts: i64,
    /// Time base for `pts`.
    pub time_base: Rational,
}

impl AudioFrame {
    /// Allocate an audio frame buffer sized for `samples` per channel.
    pub fn alloc(
        format: SampleFormat,
        channels: ChannelLayout,
        sample_rate: u32,
        samples: usize,
    ) -> Self {
        let bytes = format.buffer_size(samples, channels.count());
        AudioFrame {
            buf: Arc::new(AlignedBuf::new(bytes)),
            format,
            channels,
            sample_rate,
            samples,
            pts: 0,
            time_base: Rational::new(1, sample_rate.max(1) as i64),
        }
    }

    /// Sample format.
    pub fn format(&self) -> SampleFormat {
        self.format
    }
    /// Channel layout.
    pub fn channels(&self) -> ChannelLayout {
        self.channels
    }
    /// Sample rate in Hz.
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }
    /// Samples per channel in this frame.
    pub fn samples(&self) -> usize {
        self.samples
    }

    /// Immutable view of the raw sample bytes.
    pub fn data(&self) -> &[u8] {
        self.buf.as_slice()
    }

    /// Mutable view of the raw sample bytes (copy-on-write if shared).
    pub fn data_mut(&mut self) -> &mut [u8] {
        Arc::make_mut_aligned(&mut self.buf).as_mut_slice()
    }
}

impl std::fmt::Debug for AudioFrame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AudioFrame")
            .field("format", &self.format)
            .field("channels", &self.channels.count())
            .field("sample_rate", &self.sample_rate)
            .field("samples", &self.samples)
            .field("pts", &self.pts)
            .finish()
    }
}

/// A raw (decoded) frame: either video or audio.
#[derive(Debug, Clone)]
pub enum Frame {
    /// A video frame.
    Video(VideoFrame),
    /// An audio frame.
    Audio(AudioFrame),
}

impl Frame {
    /// The presentation timestamp regardless of media type.
    pub fn pts(&self) -> i64 {
        match self {
            Frame::Video(v) => v.pts,
            Frame::Audio(a) => a.pts,
        }
    }
}

#[inline]
fn round_up(value: usize, align: usize) -> usize {
    if align <= 1 {
        value
    } else {
        value.div_ceil(align) * align
    }
}

/// Extension trait providing copy-on-write for `Arc<AlignedBuf>`, since
/// `AlignedBuf` does not implement `Clone` in a way `Arc::make_mut` can use.
trait ArcAlignedExt {
    fn make_mut_aligned(this: &mut Arc<AlignedBuf>) -> &mut AlignedBuf;
}

impl ArcAlignedExt for Arc<AlignedBuf> {
    fn make_mut_aligned(this: &mut Arc<AlignedBuf>) -> &mut AlignedBuf {
        if Arc::strong_count(this) != 1 || Arc::weak_count(this) != 0 {
            // Shared: clone the bytes into a fresh exclusive buffer.
            let src = this.as_slice();
            let mut fresh = AlignedBuf::with_align(src.len(), this.align());
            fresh.as_mut_slice().copy_from_slice(src);
            *this = Arc::new(fresh);
        }
        // SAFETY: now uniquely owned.
        Arc::get_mut(this).expect("unique after CoW")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn video_planes_layout_yuv420p() {
        let f = VideoFrame::alloc(PixelFormat::Yuv420p, 1920, 1080, 64);
        assert_eq!(f.plane_count(), 3);
        let y = f.plane(0).unwrap();
        assert_eq!(y.width, 1920);
        assert_eq!(y.height, 1080);
        assert!(y.stride >= 1920);
        assert_eq!(y.stride % 64, 0);
        let u = f.plane(1).unwrap();
        assert_eq!(u.width, 960);
        assert_eq!(u.height, 540);
    }

    #[test]
    fn copy_on_write_does_not_disturb_clones() {
        let mut a = VideoFrame::alloc(PixelFormat::Gray8, 4, 4, 1);
        a.plane_data_mut(0).unwrap()[0] = 7;
        let b = a.clone(); // shares buffer
        assert_eq!(a.ref_count(), 2);
        // Mutating `a` must CoW and leave `b` untouched.
        a.plane_data_mut(0).unwrap()[0] = 9;
        assert_eq!(a.plane_data(0).unwrap()[0], 9);
        assert_eq!(b.plane_data(0).unwrap()[0], 7);
    }

    #[test]
    fn audio_alloc_sizing() {
        let f = AudioFrame::alloc(SampleFormat::S16, ChannelLayout::STEREO, 48_000, 1024);
        assert_eq!(f.data().len(), 1024 * 2 * 2);
        assert_eq!(f.samples(), 1024);
    }
}
