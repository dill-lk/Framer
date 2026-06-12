//! Pure-Rust MP4 / ISO-BMFF muxer (non-fragmented).
//!
//! Strategy: buffer each track's packets, then on [`finish`](Mp4Muxer::finish)
//! write `ftyp`, an `mdat` holding all sample payloads, and a `moov` whose
//! sample tables (`stts/stsc/stsz/stco/stss`) point at the mdat data. This is
//! how every "fast-start"-able MP4 is produced.

use framer_core::Packet;
use framer_util::{FramerError, Result};

use crate::demux::{CodecId, MediaKind};
use crate::mux::{Muxer, OutputStream};

/// One in-progress output track.
struct OutTrack {
    info: OutputStream,
    /// Per-sample payloads in write order.
    samples: Vec<Vec<u8>>,
    /// Per-sample decode timestamps in the track time base.
    dts: Vec<i64>,
    /// 1-based indices of keyframes (for `stss`).
    sync: Vec<u32>,
    timescale: u32,
}

/// MP4 muxer that buffers in memory and emits a complete file on finish.
pub struct Mp4Muxer {
    tracks: Vec<OutTrack>,
    header_written: bool,
}

impl Default for Mp4Muxer {
    fn default() -> Self {
        Self::new()
    }
}

impl Mp4Muxer {
    /// Create an empty muxer.
    pub fn new() -> Self {
        Mp4Muxer {
            tracks: Vec::new(),
            header_written: false,
        }
    }
}

impl Muxer for Mp4Muxer {
    fn add_stream(&mut self, stream: OutputStream) -> Result<u32> {
        if self.header_written {
            return Err(FramerError::invalid_argument(
                "cannot add streams after write_header",
            ));
        }
        // MP4 timescale = the time-base denominator (e.g. 1/1000 → 1000).
        let timescale = stream.time_base.den.max(1) as u32;
        let idx = self.tracks.len() as u32;
        self.tracks.push(OutTrack {
            info: stream,
            samples: Vec::new(),
            dts: Vec::new(),
            sync: Vec::new(),
            timescale,
        });
        Ok(idx)
    }

    fn write_header(&mut self) -> Result<()> {
        if self.tracks.is_empty() {
            return Err(FramerError::invalid_argument("no streams to mux"));
        }
        self.header_written = true;
        Ok(())
    }

    fn write_packet(&mut self, packet: &Packet) -> Result<()> {
        if !self.header_written {
            return Err(FramerError::invalid_argument(
                "write_header must be called before write_packet",
            ));
        }
        let t = self
            .tracks
            .get_mut(packet.stream_idx as usize)
            .ok_or_else(|| FramerError::invalid_argument("packet for unknown stream"))?;
        let sample_no = t.samples.len() as u32 + 1;
        t.samples.push(packet.data().to_vec());
        t.dts.push(packet.dts);
        if packet.keyframe {
            t.sync.push(sample_no);
        }
        Ok(())
    }

    fn finish(self: Box<Self>) -> Result<Vec<u8>> {
        if !self.header_written {
            return Err(FramerError::invalid_argument("finish before write_header"));
        }

        // --- ftyp ---
        let mut ftyp_payload = Vec::new();
        ftyp_payload.extend_from_slice(b"isom");
        ftyp_payload.extend_from_slice(&0u32.to_be_bytes());
        ftyp_payload.extend_from_slice(b"isomavc1");
        let ftyp = boxed(b"ftyp", &ftyp_payload);

        // --- mdat: concatenate every track's samples, recording chunk offsets ---
        // We give each track exactly one chunk for simplicity, placed back-to-back
        // inside a single mdat. Offsets are absolute (ftyp + mdat header + prior).
        let mdat_header_len = 8usize;
        let mut mdat_payload = Vec::new();
        // Absolute offset where mdat payload starts.
        let mdat_payload_abs = ftyp.len() + mdat_header_len;

        // Per-track absolute chunk offset (start of that track's first sample).
        let mut chunk_offsets: Vec<u64> = Vec::with_capacity(self.tracks.len());
        for t in &self.tracks {
            chunk_offsets.push((mdat_payload_abs + mdat_payload.len()) as u64);
            for s in &t.samples {
                mdat_payload.extend_from_slice(s);
            }
        }
        let mdat = boxed(b"mdat", &mdat_payload);

        // --- moov ---
        let max_timescale = self
            .tracks
            .iter()
            .map(|t| t.timescale)
            .max()
            .unwrap_or(1000);
        let mvhd = build_mvhd(max_timescale, movie_duration(&self.tracks));

        let mut moov_payload = mvhd;
        for (i, t) in self.tracks.iter().enumerate() {
            moov_payload.extend_from_slice(&build_trak(
                (i + 1) as u32,
                t,
                chunk_offsets[i],
            )?);
        }
        let moov = boxed(b"moov", &moov_payload);

        // --- assemble ---
        let mut file = Vec::with_capacity(ftyp.len() + mdat.len() + moov.len());
        file.extend_from_slice(&ftyp);
        file.extend_from_slice(&mdat);
        file.extend_from_slice(&moov);
        Ok(file)
    }
}

/// Movie duration in the max timescale (best-effort: longest track).
fn movie_duration(tracks: &[OutTrack]) -> u64 {
    tracks.iter().map(track_duration).max().unwrap_or(0)
}

/// Track duration in its own timescale = sum of per-sample deltas.
fn track_duration(t: &OutTrack) -> u64 {
    if t.dts.len() < 2 {
        // single sample: assume one frame's delta of 0 (unknown) -> count as samples
        return t.samples.len() as u64;
    }
    let last = *t.dts.last().unwrap();
    // add the final delta = previous delta (approx)
    let last_delta = (t.dts[t.dts.len() - 1] - t.dts[t.dts.len() - 2]).max(0);
    (last + last_delta).max(0) as u64
}

fn build_mvhd(timescale: u32, duration: u64) -> Vec<u8> {
    let mut p = Vec::new();
    p.extend_from_slice(&0u32.to_be_bytes()); // creation
    p.extend_from_slice(&0u32.to_be_bytes()); // modification
    p.extend_from_slice(&timescale.to_be_bytes());
    p.extend_from_slice(&(duration as u32).to_be_bytes());
    p.extend_from_slice(&0x0001_0000u32.to_be_bytes()); // rate 1.0
    p.extend_from_slice(&0x0100u16.to_be_bytes()); // volume
    p.extend_from_slice(&0u16.to_be_bytes()); // reserved
    p.extend_from_slice(&[0u8; 8]); // reserved
    for m in UNITY_MATRIX {
        p.extend_from_slice(&m.to_be_bytes());
    }
    p.extend_from_slice(&[0u8; 24]); // pre_defined
    p.extend_from_slice(&u32::MAX.to_be_bytes()); // next_track_id (0xffffffff = none)
    full_box(b"mvhd", 0, 0, &p)
}

fn build_trak(track_id: u32, t: &OutTrack, chunk_offset: u64) -> Result<Vec<u8>> {
    let tkhd = build_tkhd(track_id, t);
    let mdia = build_mdia(t, chunk_offset)?;
    let mut payload = Vec::new();
    payload.extend_from_slice(&tkhd);
    payload.extend_from_slice(&mdia);
    Ok(boxed(b"trak", &payload))
}

fn build_tkhd(track_id: u32, t: &OutTrack) -> Vec<u8> {
    let mut p = Vec::new();
    p.extend_from_slice(&0u32.to_be_bytes()); // creation
    p.extend_from_slice(&0u32.to_be_bytes()); // modification
    p.extend_from_slice(&track_id.to_be_bytes());
    p.extend_from_slice(&0u32.to_be_bytes()); // reserved
    p.extend_from_slice(&(track_duration(t) as u32).to_be_bytes());
    p.extend_from_slice(&[0u8; 8]); // reserved
    p.extend_from_slice(&0u16.to_be_bytes()); // layer
    p.extend_from_slice(&0u16.to_be_bytes()); // alternate_group
    let volume: u16 = if t.info.kind == MediaKind::Audio { 0x0100 } else { 0 };
    p.extend_from_slice(&volume.to_be_bytes());
    p.extend_from_slice(&0u16.to_be_bytes()); // reserved
    for m in UNITY_MATRIX {
        p.extend_from_slice(&m.to_be_bytes());
    }
    p.extend_from_slice(&(t.info.width << 16).to_be_bytes());
    p.extend_from_slice(&(t.info.height << 16).to_be_bytes());
    full_box(b"tkhd", 0, 7, &p) // enabled + in movie + in preview
}

fn build_mdia(t: &OutTrack, chunk_offset: u64) -> Result<Vec<u8>> {
    let mdhd = build_mdhd(t.timescale, track_duration(t));
    let hdlr = build_hdlr(t.info.kind);
    let minf = build_minf(t, chunk_offset)?;
    let mut p = Vec::new();
    p.extend_from_slice(&mdhd);
    p.extend_from_slice(&hdlr);
    p.extend_from_slice(&minf);
    Ok(boxed(b"mdia", &p))
}

fn build_mdhd(timescale: u32, duration: u64) -> Vec<u8> {
    let mut p = Vec::new();
    p.extend_from_slice(&0u32.to_be_bytes()); // creation
    p.extend_from_slice(&0u32.to_be_bytes()); // modification
    p.extend_from_slice(&timescale.to_be_bytes());
    p.extend_from_slice(&(duration as u32).to_be_bytes());
    p.extend_from_slice(&0x55c4u16.to_be_bytes()); // language 'und'
    p.extend_from_slice(&0u16.to_be_bytes()); // pre_defined
    full_box(b"mdhd", 0, 0, &p)
}

fn build_hdlr(kind: MediaKind) -> Vec<u8> {
    let (handler, name): (&[u8; 4], &[u8]) = match kind {
        MediaKind::Video => (b"vide", b"VideoHandler\0"),
        MediaKind::Audio => (b"soun", b"SoundHandler\0"),
        MediaKind::Subtitle => (b"sbtl", b"SubtitleHandler\0"),
        MediaKind::Other => (b"data", b"DataHandler\0"),
    };
    let mut p = Vec::new();
    p.extend_from_slice(&0u32.to_be_bytes()); // pre_defined
    p.extend_from_slice(handler);
    p.extend_from_slice(&[0u8; 12]); // reserved
    p.extend_from_slice(name);
    full_box(b"hdlr", 0, 0, &p)
}

fn build_minf(t: &OutTrack, chunk_offset: u64) -> Result<Vec<u8>> {
    // media-specific header
    let mhd = match t.info.kind {
        MediaKind::Video => {
            // vmhd: graphicsmode(2) + opcolor(6)
            full_box(b"vmhd", 0, 1, &[0u8; 8])
        }
        MediaKind::Audio => {
            // smhd: balance(2) + reserved(2)
            full_box(b"smhd", 0, 0, &[0u8; 4])
        }
        _ => full_box(b"nmhd", 0, 0, &[]),
    };
    // dinf/dref: one self-contained data reference (url with flags=1)
    let url = full_box(b"url ", 0, 1, &[]);
    let mut dref_p = Vec::new();
    dref_p.extend_from_slice(&1u32.to_be_bytes()); // entry_count
    dref_p.extend_from_slice(&url);
    let dref = full_box(b"dref", 0, 0, &dref_p);
    let dinf = boxed(b"dinf", &dref);

    let stbl = build_stbl(t, chunk_offset)?;

    let mut p = Vec::new();
    p.extend_from_slice(&mhd);
    p.extend_from_slice(&dinf);
    p.extend_from_slice(&stbl);
    Ok(boxed(b"minf", &p))
}

fn build_stbl(t: &OutTrack, chunk_offset: u64) -> Result<Vec<u8>> {
    let stsd = build_stsd(t)?;
    let stts = build_stts(t);
    let stsc = build_stsc(t.samples.len() as u32);
    let stsz = build_stsz(&t.samples);
    let stco = build_stco(chunk_offset);
    let mut p = Vec::new();
    for b in [&stsd, &stts, &stsc, &stsz, &stco] {
        p.extend_from_slice(b);
    }
    // stss only for video with explicit sync samples (omit if all sync).
    if t.info.kind == MediaKind::Video
        && !t.sync.is_empty()
        && t.sync.len() != t.samples.len()
    {
        p.extend_from_slice(&build_stss(&t.sync));
    }
    Ok(boxed(b"stbl", &p))
}

fn build_stsd(t: &OutTrack) -> Result<Vec<u8>> {
    let entry = match t.info.kind {
        MediaKind::Video => build_visual_entry(t)?,
        MediaKind::Audio => build_audio_entry(t),
        _ => return Err(FramerError::unsupported("muxing non-AV streams")),
    };
    let mut p = Vec::new();
    p.extend_from_slice(&1u32.to_be_bytes()); // entry_count
    p.extend_from_slice(&entry);
    Ok(full_box(b"stsd", 0, 0, &p))
}

fn build_visual_entry(t: &OutTrack) -> Result<Vec<u8>> {
    let fourcc: &[u8; 4] = match t.info.codec {
        CodecId::H264 => b"avc1",
        CodecId::H265 => b"hvc1",
        CodecId::Av1 => b"av01",
        CodecId::RawVideo => b"raw ",
        other => {
            return Err(FramerError::unsupported(format!(
                "video codec {other:?} not muxable yet"
            )))
        }
    };
    let mut e = Vec::new();
    e.extend_from_slice(&[0u8; 6]); // reserved
    e.extend_from_slice(&1u16.to_be_bytes()); // data_reference_index
    e.extend_from_slice(&0u16.to_be_bytes()); // pre_defined
    e.extend_from_slice(&0u16.to_be_bytes()); // reserved
    e.extend_from_slice(&[0u8; 12]); // pre_defined[3]
    e.extend_from_slice(&(t.info.width as u16).to_be_bytes());
    e.extend_from_slice(&(t.info.height as u16).to_be_bytes());
    e.extend_from_slice(&0x0048_0000u32.to_be_bytes()); // hres 72dpi
    e.extend_from_slice(&0x0048_0000u32.to_be_bytes()); // vres
    e.extend_from_slice(&0u32.to_be_bytes()); // reserved
    e.extend_from_slice(&1u16.to_be_bytes()); // frame_count
    e.extend_from_slice(&[0u8; 32]); // compressorname
    e.extend_from_slice(&0x0018u16.to_be_bytes()); // depth
    e.extend_from_slice(&0xFFFFu16.to_be_bytes()); // pre_defined
    if !t.info.extradata.is_empty() {
        let config: &[u8; 4] = match t.info.codec {
            CodecId::H264 => b"avcC",
            CodecId::H265 => b"hvcC",
            CodecId::Av1 => b"av1C",
            _ => b"avcC",
        };
        e.extend_from_slice(&boxed(config, &t.info.extradata));
    }
    Ok(boxed(b"avc1", &e).splice_fourcc(fourcc))
}

fn build_audio_entry(t: &OutTrack) -> Vec<u8> {
    let mut e = Vec::new();
    e.extend_from_slice(&[0u8; 6]); // reserved
    e.extend_from_slice(&1u16.to_be_bytes()); // data_reference_index
    e.extend_from_slice(&[0u8; 8]); // reserved
    e.extend_from_slice(&t.info.channels.to_be_bytes());
    e.extend_from_slice(&16u16.to_be_bytes()); // sample_size
    e.extend_from_slice(&0u16.to_be_bytes()); // pre_defined
    e.extend_from_slice(&0u16.to_be_bytes()); // reserved
    e.extend_from_slice(&(t.info.sample_rate << 16).to_be_bytes()); // 16.16
    if !t.info.extradata.is_empty() {
        e.extend_from_slice(&boxed(b"esds", &t.info.extradata));
    }
    let fourcc: &[u8; 4] = match t.info.codec {
        CodecId::Opus => b"Opus",
        _ => b"mp4a",
    };
    boxed(b"mp4a", &e).splice_fourcc(fourcc)
}

fn build_stts(t: &OutTrack) -> Vec<u8> {
    // Compute per-sample deltas and run-length encode them.
    let mut deltas: Vec<u32> = Vec::with_capacity(t.dts.len());
    for i in 0..t.dts.len() {
        let d = if i + 1 < t.dts.len() {
            (t.dts[i + 1] - t.dts[i]).max(0) as u32
        } else if t.dts.len() >= 2 {
            // repeat the last known delta for the final sample
            (t.dts[i] - t.dts[i - 1]).max(0) as u32
        } else {
            0
        };
        deltas.push(d);
    }
    // RLE
    let mut entries: Vec<(u32, u32)> = Vec::new(); // (count, delta)
    for d in deltas {
        if let Some(last) = entries.last_mut() {
            if last.1 == d {
                last.0 += 1;
                continue;
            }
        }
        entries.push((1, d));
    }
    let mut p = Vec::new();
    p.extend_from_slice(&(entries.len() as u32).to_be_bytes());
    for (count, delta) in entries {
        p.extend_from_slice(&count.to_be_bytes());
        p.extend_from_slice(&delta.to_be_bytes());
    }
    full_box(b"stts", 0, 0, &p)
}

fn build_stsc(sample_count: u32) -> Vec<u8> {
    // One chunk containing all samples.
    let mut p = Vec::new();
    p.extend_from_slice(&1u32.to_be_bytes()); // entry_count
    p.extend_from_slice(&1u32.to_be_bytes()); // first_chunk
    p.extend_from_slice(&sample_count.max(1).to_be_bytes()); // samples_per_chunk
    p.extend_from_slice(&1u32.to_be_bytes()); // sample_description_index
    full_box(b"stsc", 0, 0, &p)
}

fn build_stsz(samples: &[Vec<u8>]) -> Vec<u8> {
    let mut p = Vec::new();
    p.extend_from_slice(&0u32.to_be_bytes()); // sample_size = 0 -> table follows
    p.extend_from_slice(&(samples.len() as u32).to_be_bytes());
    for s in samples {
        p.extend_from_slice(&(s.len() as u32).to_be_bytes());
    }
    full_box(b"stsz", 0, 0, &p)
}

fn build_stco(chunk_offset: u64) -> Vec<u8> {
    let mut p = Vec::new();
    p.extend_from_slice(&1u32.to_be_bytes()); // entry_count
    p.extend_from_slice(&(chunk_offset as u32).to_be_bytes());
    full_box(b"stco", 0, 0, &p)
}

fn build_stss(sync: &[u32]) -> Vec<u8> {
    let mut p = Vec::new();
    p.extend_from_slice(&(sync.len() as u32).to_be_bytes());
    for s in sync {
        p.extend_from_slice(&s.to_be_bytes());
    }
    full_box(b"stss", 0, 0, &p)
}

// ---- box helpers ----

const UNITY_MATRIX: [u32; 9] = [0x10000, 0, 0, 0, 0x10000, 0, 0, 0, 0x4000_0000];

fn boxed(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let size = (8 + payload.len()) as u32;
    let mut v = Vec::with_capacity(size as usize);
    v.extend_from_slice(&size.to_be_bytes());
    v.extend_from_slice(kind);
    v.extend_from_slice(payload);
    v
}

fn full_box(kind: &[u8; 4], version: u8, flags: u32, payload: &[u8]) -> Vec<u8> {
    let mut p = Vec::with_capacity(4 + payload.len());
    p.push(version);
    p.extend_from_slice(&flags.to_be_bytes()[1..]); // 3-byte flags
    p.extend_from_slice(payload);
    boxed(kind, &p)
}

/// Tiny helper to swap the 4-byte type of an already-built box (so we can reuse
/// the same builder for avc1/hev1 or mp4a/Opus without duplication).
trait SpliceFourCc {
    fn splice_fourcc(self, fourcc: &[u8; 4]) -> Vec<u8>;
}
impl SpliceFourCc for Vec<u8> {
    fn splice_fourcc(mut self, fourcc: &[u8; 4]) -> Vec<u8> {
        if self.len() >= 8 {
            self[4..8].copy_from_slice(fourcc);
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demux::Demuxer;
    use crate::mp4::Mp4Demuxer;
    use framer_util::Rational;

    fn rat(den: i64) -> Rational {
        Rational::new(1, den)
    }

    #[test]
    fn mux_produces_valid_file_we_can_demux() {
        let tb = rat(1000);
        let mut mux = Box::new(Mp4Muxer::new());
        let sidx = mux
            .add_stream(OutputStream::video(CodecId::H264, 320, 240, tb))
            .unwrap();
        mux.write_header().unwrap();

        let payloads: [&[u8]; 3] = [&[1, 2, 3, 4], &[5, 6, 7, 8, 9], &[10; 6]];
        for (i, pl) in payloads.iter().enumerate() {
            let pkt = Packet::new(pl.to_vec(), sidx, tb)
                .with_dts(i as i64 * 512)
                .with_pts(i as i64 * 512)
                .with_keyframe(i == 0);
            mux.write_packet(&pkt).unwrap();
        }
        let file = mux.finish().unwrap();
        assert_eq!(&file[4..8], b"ftyp");

        // Now demux what we just wrote.
        let mut dem = Mp4Demuxer::open(file).unwrap();
        assert_eq!(dem.streams().len(), 1);
        let s = &dem.streams()[0];
        assert_eq!(s.codec, CodecId::H264);
        assert_eq!(s.width, 320);
        assert_eq!(s.height, 240);

        let mut got = Vec::new();
        while let Some(p) = dem.next_packet().unwrap() {
            got.push((p.dts, p.len(), p.keyframe));
        }
        assert_eq!(
            got,
            vec![(0, 4, true), (512, 5, false), (1024, 6, false)]
        );
    }

    #[test]
    fn rejects_packet_before_header() {
        let mut mux = Box::new(Mp4Muxer::new());
        mux.add_stream(OutputStream::video(CodecId::H264, 16, 16, rat(1000)))
            .unwrap();
        let pkt = Packet::new(vec![0u8; 4], 0, rat(1000));
        assert!(mux.write_packet(&pkt).is_err());
    }
}
