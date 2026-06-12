//! Audio sample formats and channel layouts.

/// Raw audio sample formats. `P` suffix denotes *planar* (one buffer per
/// channel); otherwise samples are interleaved (LRLRLR…).
#[allow(missing_docs)] // names follow FFmpeg (S16 == s16, F32P == fltp)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SampleFormat {
    U8,
    S16,
    S32,
    F32,
    F64,
    U8P,
    S16P,
    S32P,
    F32P,
    F64P,
}

impl SampleFormat {
    /// Bytes per single sample of one channel.
    pub fn bytes_per_sample(self) -> usize {
        match self {
            SampleFormat::U8 | SampleFormat::U8P => 1,
            SampleFormat::S16 | SampleFormat::S16P => 2,
            SampleFormat::S32 | SampleFormat::F32 | SampleFormat::S32P | SampleFormat::F32P => 4,
            SampleFormat::F64 | SampleFormat::F64P => 8,
        }
    }

    /// True if the format is planar (separate buffer per channel).
    pub fn is_planar(self) -> bool {
        matches!(
            self,
            SampleFormat::U8P
                | SampleFormat::S16P
                | SampleFormat::S32P
                | SampleFormat::F32P
                | SampleFormat::F64P
        )
    }

    /// True if the samples are floating point.
    pub fn is_float(self) -> bool {
        matches!(
            self,
            SampleFormat::F32 | SampleFormat::F64 | SampleFormat::F32P | SampleFormat::F64P
        )
    }

    /// Total bytes required to hold `samples` per channel across `channels`.
    pub fn buffer_size(self, samples: usize, channels: u16) -> usize {
        self.bytes_per_sample() * samples * channels as usize
    }
}

/// A channel layout described by a bit mask of [`Channel`] positions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ChannelLayout(pub u32);

/// Individual speaker positions (bit indices used by [`ChannelLayout`]).
#[repr(u32)]
#[allow(missing_docs)]
#[derive(Debug, Clone, Copy)]
pub enum Channel {
    FrontLeft = 1 << 0,
    FrontRight = 1 << 1,
    FrontCenter = 1 << 2,
    LowFrequency = 1 << 3,
    BackLeft = 1 << 4,
    BackRight = 1 << 5,
    SideLeft = 1 << 6,
    SideRight = 1 << 7,
}

impl ChannelLayout {
    /// Single front-center channel.
    pub const MONO: ChannelLayout = ChannelLayout(Channel::FrontCenter as u32);
    /// Front left + front right.
    pub const STEREO: ChannelLayout =
        ChannelLayout(Channel::FrontLeft as u32 | Channel::FrontRight as u32);
    /// 5.1 surround (L, R, C, LFE, BL, BR).
    pub const SURROUND_5_1: ChannelLayout = ChannelLayout(
        Channel::FrontLeft as u32
            | Channel::FrontRight as u32
            | Channel::FrontCenter as u32
            | Channel::LowFrequency as u32
            | Channel::BackLeft as u32
            | Channel::BackRight as u32,
    );

    /// Build a layout that simply uses the first `n` channels (default fallback).
    pub fn default_for(channels: u16) -> ChannelLayout {
        match channels {
            1 => ChannelLayout::MONO,
            2 => ChannelLayout::STEREO,
            6 => ChannelLayout::SURROUND_5_1,
            n => ChannelLayout((1u32 << n.min(31)) - 1),
        }
    }

    /// Number of channels (popcount of the mask).
    pub fn count(self) -> u16 {
        self.0.count_ones() as u16
    }

    /// True if a given speaker position is present.
    pub fn contains(self, ch: Channel) -> bool {
        self.0 & ch as u32 != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_sizes() {
        assert_eq!(SampleFormat::S16.bytes_per_sample(), 2);
        assert_eq!(SampleFormat::F32P.bytes_per_sample(), 4);
        assert!(SampleFormat::F32P.is_planar());
        assert!(!SampleFormat::S16.is_planar());
    }

    #[test]
    fn buffer_size_math() {
        // 1024 stereo s16 samples = 1024 * 2ch * 2 bytes
        assert_eq!(SampleFormat::S16.buffer_size(1024, 2), 4096);
    }

    #[test]
    fn layouts() {
        assert_eq!(ChannelLayout::STEREO.count(), 2);
        assert_eq!(ChannelLayout::SURROUND_5_1.count(), 6);
        assert!(ChannelLayout::STEREO.contains(Channel::FrontLeft));
        assert!(!ChannelLayout::STEREO.contains(Channel::LowFrequency));
        assert_eq!(ChannelLayout::default_for(2), ChannelLayout::STEREO);
    }
}
