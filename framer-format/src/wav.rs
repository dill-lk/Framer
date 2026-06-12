//! Pure-Rust WAV (RIFF/PCM) demuxer and muxer.
//!
//! WAV is the simplest real audio container: a `RIFF` header, a `fmt ` chunk
//! describing the PCM format, and a `data` chunk of interleaved samples. It's
//! the perfect first audio container and pairs with the native PCM codec.

use framer_core::Packet;
use framer_util::{FramerError, Rational, Result};

use crate::demux::{CodecId, Demuxer, MediaKind, StreamInfo};
use crate::mux::{Muxer, OutputStream};
use crate::reader::Reader;

/// Samples-per-packet when chunking the `data` region into packets.
const SAMPLES_PER_PACKET: usize = 1024;

/// A WAV demuxer over an in-memory file.
pub struct WavDemuxer {
    data: Vec<u8>,
    streams: Vec<StreamInfo>,
    /// Byte range of the `data` chunk.
    data_start: usize,
    data_end: usize,
    /// Bytes for one sample across all channels.
    block_align: usize,
    sample_rate: u32,
    cursor: usize,
}

impl WavDemuxer {
    /// Parse a WAV file from memory.
    pub fn open(data: Vec<u8>) -> Result<Self> {
        let mut r = Reader::new(&data);
        // RIFF header
        if r.fourcc()? != b"RIFF" {
            return Err(FramerError::invalid_data("not a RIFF file"));
        }
        let _riff_size = r.u32_le()?;
        if r.fourcc()? != b"WAVE" {
            return Err(FramerError::invalid_data("not a WAVE file"));
        }

        let mut channels = 0u16;
        let mut sample_rate = 0u32;
        let mut bits = 0u16;
        let mut audio_format = 0u16;
        let mut data_start = 0usize;
        let mut data_end = 0usize;

        // Walk chunks: id(4) + size(4 LE) + payload (padded to even).
        while r.remaining() >= 8 {
            let id = r.fourcc()?;
            let size = r.u32_le()? as usize;
            let payload_start = r.pos();
            let payload_end = payload_start
                .checked_add(size)
                .filter(|&e| e <= data.len())
                .ok_or_else(|| FramerError::invalid_data("wav chunk exceeds file"))?;

            match &id.bytes() {
                b"fmt " => {
                    let mut fr = Reader::new(&data);
                    fr.seek(payload_start)?;
                    audio_format = fr.u16_le()?;
                    channels = fr.u16_le()?;
                    sample_rate = fr.u32_le()?;
                    let _byte_rate = fr.u32_le()?;
                    let _block_align = fr.u16_le()?;
                    bits = fr.u16_le()?;
                }
                b"data" => {
                    data_start = payload_start;
                    data_end = payload_end;
                }
                _ => {}
            }

            // advance to next chunk (chunks are word-aligned)
            let padded = payload_start + size + (size & 1);
            r.seek(padded.min(data.len()))?;
        }

        if channels == 0 || sample_rate == 0 || data_end == 0 {
            return Err(FramerError::invalid_data("wav missing fmt or data chunk"));
        }
        // PCM = 1, IEEE float = 3. We support integer PCM here.
        if audio_format != 1 && audio_format != 3 {
            return Err(FramerError::unsupported(format!(
                "wav audio format {audio_format} (only integer/float PCM supported)"
            )));
        }

        let block_align = (bits as usize / 8) * channels as usize;
        if block_align == 0 {
            return Err(FramerError::invalid_data("wav block_align is zero"));
        }

        let mut info = StreamInfo::new(0);
        info.kind = MediaKind::Audio;
        info.codec = CodecId::Pcm;
        info.time_base = Rational::new(1, sample_rate as i64);
        info.sample_rate = sample_rate;
        info.channels = channels;
        info.duration = ((data_end - data_start) / block_align) as u64;
        // store bits-per-sample in extradata[0] so the decoder can pick a format
        info.extradata = vec![bits as u8];

        Ok(WavDemuxer {
            data,
            streams: vec![info],
            data_start,
            data_end,
            block_align,
            sample_rate,
            cursor: data_start,
        })
    }

    /// Bits per sample of the audio stream.
    pub fn bits_per_sample(&self) -> u8 {
        self.streams[0].extradata.first().copied().unwrap_or(16)
    }
}

impl Demuxer for WavDemuxer {
    fn streams(&self) -> &[StreamInfo] {
        &self.streams
    }

    fn next_packet(&mut self) -> Result<Option<Packet>> {
        if self.cursor >= self.data_end {
            return Ok(None);
        }
        let chunk_bytes = (SAMPLES_PER_PACKET * self.block_align).min(self.data_end - self.cursor);
        let bytes = self.data[self.cursor..self.cursor + chunk_bytes].to_vec();

        // pts in samples = (cursor offset / block_align)
        let sample_index = (self.cursor - self.data_start) / self.block_align;
        let pkt = Packet::new(bytes, 0, Rational::new(1, self.sample_rate as i64))
            .with_pts(sample_index as i64)
            .with_dts(sample_index as i64)
            .with_keyframe(true);
        self.cursor += chunk_bytes;
        Ok(Some(pkt))
    }
}

/// A WAV muxer that buffers PCM packets and writes a complete file on finish.
pub struct WavMuxer {
    channels: u16,
    sample_rate: u32,
    bits: u16,
    data: Vec<u8>,
    header_written: bool,
}

impl WavMuxer {
    /// Create a WAV muxer for the given audio parameters.
    pub fn new(channels: u16, sample_rate: u32, bits: u16) -> Self {
        WavMuxer {
            channels,
            sample_rate,
            bits,
            data: Vec::new(),
            header_written: false,
        }
    }
}

impl Muxer for WavMuxer {
    fn add_stream(&mut self, stream: OutputStream) -> Result<u32> {
        if stream.kind != MediaKind::Audio {
            return Err(FramerError::invalid_argument("WAV only carries audio"));
        }
        if stream.channels > 0 {
            self.channels = stream.channels;
        }
        if stream.sample_rate > 0 {
            self.sample_rate = stream.sample_rate;
        }
        Ok(0)
    }

    fn write_header(&mut self) -> Result<()> {
        self.header_written = true;
        Ok(())
    }

    fn write_packet(&mut self, packet: &Packet) -> Result<()> {
        if !self.header_written {
            return Err(FramerError::invalid_argument("write_header before packets"));
        }
        self.data.extend_from_slice(packet.data());
        Ok(())
    }

    fn finish(self: Box<Self>) -> Result<Vec<u8>> {
        let block_align = (self.bits / 8) * self.channels;
        let byte_rate = self.sample_rate * block_align as u32;
        let data_len = self.data.len() as u32;
        let riff_size = 36 + data_len;

        let mut out = Vec::with_capacity(44 + self.data.len());
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&riff_size.to_le_bytes());
        out.extend_from_slice(b"WAVE");
        // fmt chunk
        out.extend_from_slice(b"fmt ");
        out.extend_from_slice(&16u32.to_le_bytes()); // PCM fmt size
        out.extend_from_slice(&1u16.to_le_bytes()); // audio_format = PCM
        out.extend_from_slice(&self.channels.to_le_bytes());
        out.extend_from_slice(&self.sample_rate.to_le_bytes());
        out.extend_from_slice(&byte_rate.to_le_bytes());
        out.extend_from_slice(&block_align.to_le_bytes());
        out.extend_from_slice(&self.bits.to_le_bytes());
        // data chunk
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data_len.to_le_bytes());
        out.extend_from_slice(&self.data);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a tiny valid WAV: 2ch, 16-bit, 8 frames of silence-ish data.
    fn build_wav() -> Vec<u8> {
        let mut mux = Box::new(WavMuxer::new(2, 48_000, 16));
        mux.add_stream(OutputStream {
            kind: MediaKind::Audio,
            codec: CodecId::Pcm,
            time_base: Rational::new(1, 48_000),
            width: 0,
            height: 0,
            sample_rate: 48_000,
            channels: 2,
            extradata: vec![],
        })
        .unwrap();
        mux.write_header().unwrap();
        // 8 stereo s16 samples = 8*2*2 = 32 bytes
        let pkt = Packet::new((0..32u8).collect(), 0, Rational::new(1, 48_000));
        mux.write_packet(&pkt).unwrap();
        mux.finish().unwrap()
    }

    #[test]
    fn mux_then_demux_roundtrip() {
        let wav = build_wav();
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");

        let mut dem = WavDemuxer::open(wav).unwrap();
        let s = &dem.streams()[0];
        assert_eq!(s.kind, MediaKind::Audio);
        assert_eq!(s.codec, CodecId::Pcm);
        assert_eq!(s.channels, 2);
        assert_eq!(s.sample_rate, 48_000);
        assert_eq!(dem.bits_per_sample(), 16);

        let mut total = 0;
        while let Some(p) = dem.next_packet().unwrap() {
            total += p.len();
        }
        assert_eq!(total, 32);
    }

    #[test]
    fn rejects_non_riff() {
        assert!(WavDemuxer::open(vec![0u8; 64]).is_err());
    }
}
