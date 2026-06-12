//! Pure-Rust MP4 / ISO-BMFF demuxer.
//!
//! Parses `moov → trak → mdia → (mdhd, hdlr, minf → stbl)`, resolves every
//! sample's offset/size/dts, then emits them as [`Packet`]s in global decode
//! order (interleaved across tracks by DTS, like a real player expects).

use framer_core::Packet;
use framer_util::{FramerError, Rational, Result};

use crate::demux::{CodecId, Demuxer, MediaKind, StreamInfo};
use crate::mp4::boxes::for_each_child;
use crate::mp4::stbl::{Sample, SampleTable};
use crate::reader::Reader;

/// A demuxed track: stream info plus its fully-resolved sample list.
struct Track {
    info: StreamInfo,
    /// Media time base denominator (timescale) from `mdhd`.
    timescale: u32,
    samples: Vec<Sample>,
    /// Cursor into `samples` for sequential `next_packet`.
    cursor: usize,
}

/// MP4 demuxer over an owned in-memory file.
pub struct Mp4Demuxer {
    data: Vec<u8>,
    streams: Vec<StreamInfo>,
    tracks: Vec<Track>,
}

impl Mp4Demuxer {
    /// Parse an MP4 from an in-memory buffer.
    pub fn open(data: Vec<u8>) -> Result<Self> {
        let mut tracks: Vec<Track> = Vec::new();

        // Find the top-level `moov`.
        let mut moov: Option<(usize, usize)> = None;
        for_each_child(&data, 0, data.len(), |h, _| {
            if h.kind == b"moov" {
                moov = Some((h.payload_start, h.end));
            }
            Ok(())
        })?;
        let (moov_start, moov_end) =
            moov.ok_or_else(|| FramerError::invalid_data("no moov box found"))?;

        // Each `trak` inside `moov`.
        let mut track_index: u32 = 0;
        // We must collect ranges first because the closure can't borrow `tracks`
        // mutably while also borrowing `data` immutably through the helper.
        let mut trak_ranges: Vec<(usize, usize)> = Vec::new();
        for_each_child(&data, moov_start, moov_end, |h, _| {
            if h.kind == b"trak" {
                trak_ranges.push((h.payload_start, h.end));
            }
            Ok(())
        })?;

        for (ts, te) in trak_ranges {
            if let Some(track) = parse_trak(&data, ts, te, track_index)? {
                tracks.push(track);
                track_index += 1;
            }
        }

        if tracks.is_empty() {
            return Err(FramerError::invalid_data("no playable tracks in moov"));
        }

        let streams = tracks.iter().map(|t| t.info.clone()).collect();
        Ok(Mp4Demuxer {
            data,
            streams,
            tracks,
        })
    }

    /// Total samples across all tracks (for diagnostics/tests).
    pub fn total_samples(&self) -> usize {
        self.tracks.iter().map(|t| t.samples.len()).sum()
    }
}

impl Demuxer for Mp4Demuxer {
    fn streams(&self) -> &[StreamInfo] {
        &self.streams
    }

    fn next_packet(&mut self) -> Result<Option<Packet>> {
        // Pick the track whose next sample has the smallest presentation time in
        // seconds, so output is interleaved like a real demuxer.
        let mut best: Option<(usize, f64)> = None;
        for (i, t) in self.tracks.iter().enumerate() {
            if let Some(s) = t.samples.get(t.cursor) {
                let secs = s.dts as f64 / t.timescale.max(1) as f64;
                if best.map(|(_, b)| secs < b).unwrap_or(true) {
                    best = Some((i, secs));
                }
            }
        }

        let Some((ti, _)) = best else {
            return Ok(None); // all tracks exhausted
        };

        let track = &mut self.tracks[ti];
        let sample = track.samples[track.cursor];
        track.cursor += 1;

        let start = usize::try_from(sample.offset)
            .map_err(|_| FramerError::invalid_data("sample offset too large"))?;
        let end = start
            .checked_add(sample.size as usize)
            .ok_or_else(|| FramerError::invalid_data("sample size overflow"))?;
        let bytes = self
            .data
            .get(start..end)
            .ok_or_else(|| FramerError::invalid_data("sample beyond file end"))?
            .to_vec();

        let tb = track.info.time_base;
        let pkt = Packet::new(bytes, track.info.index, tb)
            .with_dts(sample.dts as i64)
            .with_pts(sample.dts as i64) // no ctts yet → pts == dts
            .with_keyframe(sample.keyframe);
        Ok(Some(pkt))
    }
}

/// Parse a single `trak` into a [`Track`].
fn parse_trak(data: &[u8], start: usize, end: usize, index: u32) -> Result<Option<Track>> {
    let mut info = StreamInfo::new(index);
    let mut timescale: u32 = 0;
    let mut stbl_range: Option<(usize, usize)> = None;
    let mut handler: [u8; 4] = *b"    ";
    let mut width = 0u32;
    let mut height = 0u32;

    // trak → mdia
    let mut mdia: Option<(usize, usize)> = None;
    let mut tkhd_dims: Option<(u32, u32)> = None;
    for_each_child(data, start, end, |h, r| {
        match h.kind.bytes() {
            k if &k == b"mdia" => mdia = Some((h.payload_start, h.end)),
            k if &k == b"tkhd" => tkhd_dims = parse_tkhd_dims(r).ok().flatten(),
            _ => {}
        }
        Ok(())
    })?;
    if let Some((w, h)) = tkhd_dims {
        width = w;
        height = h;
    }

    let (mdia_start, mdia_end) =
        mdia.ok_or_else(|| FramerError::invalid_data("trak missing mdia"))?;

    // mdia → mdhd (timescale, duration), hdlr (type), minf
    let mut minf: Option<(usize, usize)> = None;
    for_each_child(data, mdia_start, mdia_end, |h, r| {
        match h.kind.bytes() {
            k if &k == b"mdhd" => {
                let (tscale, dur) = parse_mdhd(r)?;
                timescale = tscale;
                info.duration = dur;
            }
            k if &k == b"hdlr" => handler = parse_hdlr(r)?,
            k if &k == b"minf" => minf = Some((h.payload_start, h.end)),
            _ => {}
        }
        Ok(())
    })?;

    let (minf_start, minf_end) =
        minf.ok_or_else(|| FramerError::invalid_data("mdia missing minf"))?;

    // minf → stbl
    let mut sample_codec = CodecId::Unknown;
    let mut extradata: Vec<u8> = Vec::new();
    for_each_child(data, minf_start, minf_end, |h, _| {
        if h.kind == b"stbl" {
            stbl_range = Some((h.payload_start, h.end));
        }
        Ok(())
    })?;

    let (stbl_start, stbl_end) =
        stbl_range.ok_or_else(|| FramerError::invalid_data("minf missing stbl"))?;

    // Peek the stsd to identify the codec and pull codec-private extradata.
    let mut sample_rate = 0u32;
    let mut channels = 0u16;
    for_each_child(data, stbl_start, stbl_end, |h, r| {
        if h.kind == b"stsd" {
            let p = parse_stsd(r)?;
            sample_codec = p.codec;
            extradata = p.extradata;
            if p.width > 0 {
                width = p.width;
            }
            if p.height > 0 {
                height = p.height;
            }
            sample_rate = p.sample_rate;
            channels = p.channels;
        }
        Ok(())
    })?;

    let table = SampleTable::parse(data, stbl_start, stbl_end)?;
    let samples = table.resolve_samples()?;

    if timescale == 0 {
        timescale = 1;
    }
    info.time_base = Rational::new(1, timescale as i64);
    info.codec = sample_codec;
    info.extradata = extradata;
    info.width = width;
    info.height = height;
    info.sample_rate = sample_rate;
    info.channels = channels;
    info.kind = match &handler {
        b"vide" => MediaKind::Video,
        b"soun" => MediaKind::Audio,
        b"sbtl" | b"text" | b"subt" => MediaKind::Subtitle,
        _ => MediaKind::Other,
    };

    Ok(Some(Track {
        info,
        timescale,
        samples,
        cursor: 0,
    }))
}

/// Parse `mdhd` → `(timescale, duration)`. Supports version 0 and 1.
fn parse_mdhd(r: &mut Reader) -> Result<(u32, u64)> {
    let (version, _flags) = r.version_flags()?;
    if version == 1 {
        let _creation = r.u64()?;
        let _mod = r.u64()?;
        let timescale = r.u32()?;
        let duration = r.u64()?;
        Ok((timescale, duration))
    } else {
        let _creation = r.u32()?;
        let _mod = r.u32()?;
        let timescale = r.u32()?;
        let duration = r.u32()? as u64;
        Ok((timescale, duration))
    }
}

/// Parse `hdlr` and return the 4-byte handler subtype (e.g. `vide`/`soun`).
fn parse_hdlr(r: &mut Reader) -> Result<[u8; 4]> {
    let (_v, _f) = r.version_flags()?;
    let _pre_defined = r.u32()?;
    let h = r.fourcc()?;
    Ok(h.bytes())
}

/// Parse `tkhd` dimensions (16.16 fixed point width/height). v0 and v1.
fn parse_tkhd_dims(r: &mut Reader) -> Result<Option<(u32, u32)>> {
    let (version, _flags) = r.version_flags()?;
    // Skip creation/mod/track_id/reserved/duration which differ by version.
    if version == 1 {
        r.skip(8 + 8 + 4 + 4 + 8)?;
    } else {
        r.skip(4 + 4 + 4 + 4 + 4)?;
    }
    // reserved(8) + layer(2)+alt_group(2) + volume(2)+reserved(2) + matrix(36)
    r.skip(8 + 4 + 4 + 36)?;
    let width = r.u32()? >> 16; // 16.16 fixed
    let height = r.u32()? >> 16;
    Ok(Some((width, height)))
}

/// Result of parsing the first sample entry inside `stsd`.
#[derive(Default)]
struct StsdInfo {
    codec: CodecId,
    extradata: Vec<u8>,
    width: u32,
    height: u32,
    sample_rate: u32,
    channels: u16,
}

/// Parse `stsd` and extract codec id, geometry/audio params, and codec-private
/// extradata (`avcC` for H.264/H.265, `esds` for AAC).
fn parse_stsd(r: &mut Reader) -> Result<StsdInfo> {
    let mut out = StsdInfo::default();
    let (_v, _f) = r.version_flags()?;
    let entry_count = r.u32()?;
    if entry_count == 0 {
        return Ok(out);
    }

    // First sample entry: size(4) + format(4) + ...
    let entry_start = r.pos(); // position of this entry's size field
    let entry_size = r.u32()? as usize;
    let format = r.fourcc()?;
    out.codec = match &format.bytes() {
        b"avc1" | b"avc3" => CodecId::H264,
        b"hev1" | b"hvc1" => CodecId::H265,
        b"av01" => CodecId::Av1,
        b"raw " | b"rawv" => CodecId::RawVideo,
        b"mp4a" => CodecId::Aac,
        b"Opus" | b"opus" => CodecId::Opus,
        b".mp3" | b"mp3 " => CodecId::Mp3,
        _ => CodecId::Unknown,
    };

    // The sub-boxes (avcC/esds) live after the fixed entry header. Compute where
    // they start, then iterate them within this entry's bounds.
    let is_video = matches!(
        out.codec,
        CodecId::H264 | CodecId::H265 | CodecId::Av1 | CodecId::RawVideo
    );
    let is_audio = matches!(out.codec, CodecId::Aac | CodecId::Opus | CodecId::Mp3);

    // Common SampleEntry header: reserved(6) + data_reference_index(2) = 8.
    r.skip(8)?;

    let subboxes_start = if is_video {
        // VisualSampleEntry fixed fields = 70 bytes after the common 8.
        // pre_defined(2)+reserved(2)+pre_defined[3](12) = 16
        // width(2) height(2) hres(4) vres(4) reserved(4) frame_count(2)
        // compressorname(32) depth(2) pre_defined(2) = 54
        r.skip(16)?;
        out.width = r.u16()? as u32;
        out.height = r.u16()? as u32;
        r.skip(54 - 4)?; // already consumed width+height (4) of the 54
        r.pos()
    } else if is_audio {
        // AudioSampleEntry: reserved(8) + channelcount(2) + samplesize(2)
        // + pre_defined(2) + reserved(2) + samplerate(4, 16.16 fixed)
        r.skip(8)?;
        out.channels = r.u16()?;
        let _sample_size = r.u16()?;
        let _pre_defined = r.u16()?;
        let _reserved = r.u16()?;
        out.sample_rate = r.u32()? >> 16; // 16.16 fixed
        r.pos()
    } else {
        r.pos()
    };

    let _ = subboxes_start;
    // The entry box ends at its start + entry_size (size field is inclusive).
    let entry_end = entry_start.saturating_add(entry_size).min(r.len());

    // Scan the sample entry's child boxes sequentially for the config box.
    while r.pos() + 8 <= entry_end {
        let bsize = r.u32()? as usize;
        let btype = r.fourcc()?;
        let payload_len = bsize.saturating_sub(8);
        if r.remaining() < payload_len {
            break;
        }
        let payload = r.take(payload_len)?;
        match &btype.bytes() {
            b"avcC" | b"hvcC" | b"av1C" => {
                out.extradata = payload.to_vec();
            }
            b"esds" => {
                // esds carries the AudioSpecificConfig; keep it verbatim as
                // extradata and best-effort pull sample_rate/channels.
                out.extradata = payload.to_vec();
                if let Some((sr, ch)) = parse_esds_audio(payload) {
                    if sr > 0 {
                        out.sample_rate = sr;
                    }
                    if ch > 0 {
                        out.channels = ch;
                    }
                }
            }
            _ => {}
        }
    }

    Ok(out)
}

/// Best-effort parse of an `esds` payload to recover the AAC AudioSpecificConfig
/// sample rate index and channel configuration. Returns `(sample_rate, channels)`.
fn parse_esds_audio(esds: &[u8]) -> Option<(u32, u16)> {
    // esds = version/flags(4) then an ES_Descriptor (tag 0x03) which contains a
    // DecoderConfigDescriptor (0x04) which contains a DecoderSpecificInfo (0x05)
    // = the 2+ byte AudioSpecificConfig. We scan for tag 0x05.
    const SR_TABLE: [u32; 13] = [
        96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350,
    ];
    let mut i = 0usize;
    while i < esds.len() {
        let tag = esds[i];
        i += 1;
        // Lengths are encoded as a sequence of bytes with the high bit as a
        // continuation flag.
        let mut len = 0usize;
        for _ in 0..4 {
            if i >= esds.len() {
                return None;
            }
            let b = esds[i];
            i += 1;
            len = (len << 7) | (b & 0x7f) as usize;
            if b & 0x80 == 0 {
                break;
            }
        }
        if tag == 0x05 {
            // DecoderSpecificInfo == AudioSpecificConfig
            if len < 2 || i + 2 > esds.len() {
                return None;
            }
            let b0 = esds[i];
            let b1 = esds[i + 1];
            // 5 bits object type, 4 bits sample rate index, 4 bits channel config
            let sr_index = ((b0 & 0x07) << 1) | (b1 >> 7);
            let chan_cfg = (b1 >> 3) & 0x0f;
            let sr = SR_TABLE.get(sr_index as usize).copied().unwrap_or(0);
            return Some((sr, chan_cfg as u16));
        }
        // Descend into container descriptors (ES_Descriptor / DecoderConfig).
        if tag == 0x03 {
            // ES_Descriptor: ES_ID(2) + flags(1) then sub-descriptors.
            i += 3;
        } else if tag == 0x04 {
            // DecoderConfigDescriptor: objType(1)+streamType/bufSize(4)+
            // maxBitrate(4)+avgBitrate(4) = 13, then sub-descriptors.
            i += 13;
        } else {
            // Unknown descriptor: skip its payload.
            i += len;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mp4::test_fixture::build_minimal_mp4;

    #[test]
    fn opens_and_lists_streams() {
        let mp4 = build_minimal_mp4();
        let dem = Mp4Demuxer::open(mp4).unwrap();
        assert_eq!(dem.streams().len(), 1);
        let s = &dem.streams()[0];
        assert_eq!(s.kind, MediaKind::Video);
        assert_eq!(s.codec, CodecId::H264);
        assert_eq!(s.time_base, Rational::new(1, 1000));
        assert_eq!(s.width, 320);
        assert_eq!(s.height, 240);
        // avcC extradata should have been extracted.
        assert!(!s.extradata.is_empty(), "expected avcC extradata");
        assert_eq!(s.extradata[0], 0x01); // configurationVersion
        assert_eq!(s.extradata[1], 0x42); // baseline profile
    }

    #[test]
    fn emits_all_packets_in_order() {
        let mp4 = build_minimal_mp4();
        let mut dem = Mp4Demuxer::open(mp4).unwrap();
        assert_eq!(dem.total_samples(), 3);

        let mut dts_seq = Vec::new();
        let mut count = 0;
        while let Some(pkt) = dem.next_packet().unwrap() {
            dts_seq.push(pkt.dts);
            count += 1;
            assert!(!pkt.is_empty());
        }
        assert_eq!(count, 3);
        // dts increases by 512 per sample
        assert_eq!(dts_seq, vec![0, 512, 1024]);
    }

    #[test]
    fn first_sample_is_keyframe() {
        let mp4 = build_minimal_mp4();
        let mut dem = Mp4Demuxer::open(mp4).unwrap();
        let first = dem.next_packet().unwrap().unwrap();
        assert!(first.keyframe); // sample 1 listed in stss
    }

    #[test]
    fn rejects_garbage() {
        let garbage = vec![0xFFu8; 64];
        assert!(Mp4Demuxer::open(garbage).is_err());
    }
}
