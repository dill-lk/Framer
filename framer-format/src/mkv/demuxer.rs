//! Pure-Rust Matroska / WebM demuxer.
//!
//! Parses `Segment → (Info, Tracks, Cluster*)`, maps codec strings to
//! [`CodecId`], and emits one [`Packet`] per block frame in file order with
//! timestamps derived from cluster timestamp + block-relative timestamp scaled
//! by `TimestampScale`.

use framer_core::Packet;
use framer_util::{FramerError, Rational, Result};

use crate::demux::{CodecId, Demuxer, MediaKind, StreamInfo};
use crate::mkv::ebml::{self, read_float, read_string, read_uint, Element};
use crate::mkv::ids;
use crate::reader::Reader;

struct Track {
    info: StreamInfo,
    /// Matroska track number (block headers reference this, not the index).
    track_number: u64,
}

/// A demuxed block frame waiting to be emitted.
struct PendingPacket {
    data: Vec<u8>,
    pts: i64,
    stream_idx: u32,
    keyframe: bool,
}

/// Matroska / WebM demuxer over an in-memory file.
pub struct MkvDemuxer {
    streams: Vec<StreamInfo>,
    /// All block frames, pre-parsed in file order.
    packets: std::vec::IntoIter<PendingPacket>,
}

impl MkvDemuxer {
    /// Parse a Matroska / WebM file from memory.
    pub fn open(data: Vec<u8>) -> Result<Self> {
        // Validate the EBML header is present at the very start.
        {
            let mut r = Reader::new(&data);
            let id = ebml::read_id(&mut r)?;
            if id != ids::EBML_HEADER {
                return Err(FramerError::invalid_data("not an EBML/Matroska file"));
            }
        }

        // Find the Segment.
        let mut segment: Option<Element> = None;
        ebml::for_each(&data, 0, data.len(), |el, _| {
            if el.id == ids::SEGMENT {
                segment = Some(*el);
            }
            Ok(())
        })?;
        let segment = segment.ok_or_else(|| FramerError::invalid_data("no Segment element"))?;

        let mut timestamp_scale: u64 = 1_000_000; // ns per tick (Matroska default)
        let mut tracks: Vec<Track> = Vec::new();
        let mut info_seen = false;

        // First pass over Segment children: Info + Tracks.
        ebml::for_each(&data, segment.payload_start, segment.end, |el, d| {
            match el.id {
                ids::INFO => {
                    info_seen = true;
                    ebml::for_each(d, el.payload_start, el.end, |c, cd| {
                        if c.id == ids::TIMESTAMP_SCALE {
                            timestamp_scale = read_uint(&cd[c.payload_start..c.end]);
                        }
                        Ok(())
                    })?;
                }
                ids::TRACKS => {
                    parse_tracks(d, el, &mut tracks)?;
                }
                _ => {}
            }
            Ok(())
        })?;

        let _ = info_seen;
        if tracks.is_empty() {
            return Err(FramerError::invalid_data("no tracks in Matroska Segment"));
        }
        if timestamp_scale == 0 {
            timestamp_scale = 1_000_000;
        }

        // Map track_number -> (stream_idx, time_base) for block emission.
        // We give every stream a nanosecond time base derived from scale so the
        // integer pts is exact: pts_ns = (cluster_ts + block_ts) * scale.
        for (i, t) in tracks.iter_mut().enumerate() {
            t.info.index = i as u32;
            t.info.time_base = Rational::new(1, 1_000_000_000);
        }

        // Second pass: Clusters -> blocks -> packets.
        let mut pending: Vec<PendingPacket> = Vec::new();
        ebml::for_each(&data, segment.payload_start, segment.end, |el, d| {
            if el.id == ids::CLUSTER {
                parse_cluster(d, el, timestamp_scale, &tracks, &mut pending)?;
            }
            Ok(())
        })?;

        let streams = tracks.iter().map(|t| t.info.clone()).collect();
        Ok(MkvDemuxer {
            streams,
            packets: pending.into_iter(),
        })
    }

    /// Number of pre-parsed block frames.
    pub fn packet_count(&self) -> usize {
        self.packets.len()
    }
}

impl Demuxer for MkvDemuxer {
    fn streams(&self) -> &[StreamInfo] {
        &self.streams
    }

    fn next_packet(&mut self) -> Result<Option<Packet>> {
        match self.packets.next() {
            Some(p) => Ok(Some(
                Packet::new(p.data, p.stream_idx, Rational::new(1, 1_000_000_000))
                    .with_pts(p.pts)
                    .with_dts(p.pts)
                    .with_keyframe(p.keyframe),
            )),
            None => Ok(None),
        }
    }
}

fn parse_tracks(data: &[u8], tracks_el: &Element, out: &mut Vec<Track>) -> Result<()> {
    ebml::for_each(data, tracks_el.payload_start, tracks_el.end, |el, d| {
        if el.id == ids::TRACK_ENTRY {
            if let Some(t) = parse_track_entry(d, el)? {
                out.push(t);
            }
        }
        Ok(())
    })
}

fn parse_track_entry(data: &[u8], entry: &Element) -> Result<Option<Track>> {
    let mut info = StreamInfo::new(0);
    let mut track_number = 0u64;
    let mut track_type = 0u64;
    let mut codec_str = String::new();

    ebml::for_each(data, entry.payload_start, entry.end, |c, d| {
        let payload = &d[c.payload_start..c.end];
        match c.id {
            ids::TRACK_NUMBER => track_number = read_uint(payload),
            ids::TRACK_TYPE => track_type = read_uint(payload),
            ids::CODEC_ID => codec_str = read_string(payload),
            ids::CODEC_PRIVATE => info.extradata = payload.to_vec(),
            ids::VIDEO => {
                ebml::for_each(d, c.payload_start, c.end, |v, vd| {
                    let p = &vd[v.payload_start..v.end];
                    match v.id {
                        ids::PIXEL_WIDTH => info.width = read_uint(p) as u32,
                        ids::PIXEL_HEIGHT => info.height = read_uint(p) as u32,
                        _ => {}
                    }
                    Ok(())
                })?;
            }
            ids::AUDIO => {
                ebml::for_each(d, c.payload_start, c.end, |a, ad| {
                    let p = &ad[a.payload_start..a.end];
                    match a.id {
                        ids::SAMPLING_FREQUENCY => info.sample_rate = read_float(p) as u32,
                        ids::CHANNELS => info.channels = read_uint(p) as u16,
                        _ => {}
                    }
                    Ok(())
                })?;
            }
            _ => {}
        }
        Ok(())
    })?;

    info.kind = match track_type {
        1 => MediaKind::Video,
        2 => MediaKind::Audio,
        17 => MediaKind::Subtitle,
        _ => MediaKind::Other,
    };
    info.codec = map_codec(&codec_str);

    Ok(Some(Track { info, track_number }))
}

/// Map a Matroska `CodecID` string to our [`CodecId`].
fn map_codec(s: &str) -> CodecId {
    match s {
        "V_MPEG4/ISO/AVC" => CodecId::H264,
        "V_MPEGH/ISO/HEVC" => CodecId::H265,
        "V_AV1" => CodecId::Av1,
        "V_VP9" => CodecId::Vp9,
        "V_VP8" => CodecId::Vp8,
        "A_AAC" => CodecId::Aac,
        "A_OPUS" => CodecId::Opus,
        "A_MPEG/L3" => CodecId::Mp3,
        s if s.starts_with("A_PCM") => CodecId::Pcm,
        _ => CodecId::Unknown,
    }
}

fn parse_cluster(
    data: &[u8],
    cluster: &Element,
    scale: u64,
    tracks: &[Track],
    out: &mut Vec<PendingPacket>,
) -> Result<()> {
    let mut cluster_ts: i64 = 0;
    ebml::for_each(data, cluster.payload_start, cluster.end, |el, d| {
        match el.id {
            ids::CLUSTER_TIMESTAMP => {
                cluster_ts = read_uint(&d[el.payload_start..el.end]) as i64;
            }
            ids::SIMPLE_BLOCK => {
                parse_block(
                    d, el, cluster_ts, scale, tracks, out, /*from_simple*/ true,
                )?;
            }
            ids::BLOCK_GROUP => {
                // BlockGroup wraps a Block (no keyframe flag in the block itself).
                ebml::for_each(d, el.payload_start, el.end, |b, bd| {
                    if b.id == ids::BLOCK {
                        parse_block(bd, b, cluster_ts, scale, tracks, out, false)?;
                    }
                    Ok(())
                })?;
            }
            _ => {}
        }
        Ok(())
    })
}

#[allow(clippy::too_many_arguments)]
fn parse_block(
    data: &[u8],
    block: &Element,
    cluster_ts: i64,
    scale: u64,
    tracks: &[Track],
    out: &mut Vec<PendingPacket>,
    from_simple: bool,
) -> Result<()> {
    let mut r = Reader::new(data);
    r.seek(block.payload_start)?;

    // Block structure: track-number VINT, int16 relative timestamp, flags byte,
    // then frame data (we handle lacing=none only for now).
    let track_number = ebml::read_size(&mut r)?.0; // track number is a VINT (marker stripped)
    let rel_ts = r.u16()? as i16; // signed relative timestamp
    let flags = r.u8()?;

    let lacing = (flags >> 1) & 0x03;
    if lacing != 0 {
        // Laced blocks pack multiple frames; skip them for now (rare in WebM VOD).
        return Ok(());
    }
    let keyframe = from_simple && (flags & 0x80) != 0;

    // Resolve the stream index from the track number.
    let Some(track) = tracks.iter().find(|t| t.track_number == track_number) else {
        return Ok(()); // unknown track: ignore
    };

    let frame = data
        .get(r.pos()..block.end)
        .ok_or_else(|| FramerError::invalid_data("block frame out of range"))?
        .to_vec();

    let ts_ticks = cluster_ts + rel_ts as i64;
    let pts_ns = ts_ticks.saturating_mul(scale as i64);

    out.push(PendingPacket {
        data: frame,
        pts: pts_ns,
        stream_idx: track.info.index,
        keyframe,
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mkv::test_fixture::build_minimal_webm;

    #[test]
    fn opens_and_reads_streams() {
        let webm = build_minimal_webm();
        let dem = MkvDemuxer::open(webm).unwrap();
        assert_eq!(dem.streams().len(), 1);
        let s = &dem.streams()[0];
        assert_eq!(s.kind, MediaKind::Video);
        assert_eq!(s.width, 320);
        assert_eq!(s.height, 240);
    }

    #[test]
    fn emits_block_frames() {
        let webm = build_minimal_webm();
        let mut dem = MkvDemuxer::open(webm).unwrap();
        let mut n = 0;
        let mut first_key = None;
        while let Some(p) = dem.next_packet().unwrap() {
            if first_key.is_none() {
                first_key = Some(p.keyframe);
            }
            n += 1;
        }
        assert_eq!(n, 2);
        assert_eq!(first_key, Some(true));
    }

    #[test]
    fn rejects_non_ebml() {
        assert!(MkvDemuxer::open(vec![0u8; 32]).is_err());
    }
}
