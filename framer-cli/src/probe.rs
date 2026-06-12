//! `framer probe` — inspect a media file and print its streams (an ffprobe-like
//! tool built on the pure-Rust demuxer).

use std::fs;
use std::path::Path;

use framer_format::demux::{CodecId, Demuxer, MediaKind};
use framer_format::{MkvDemuxer, Mp4Demuxer, WavDemuxer};
use framer_util::{FramerError, Result};

/// How to format the probe output.
#[derive(Clone, Copy)]
pub enum Format {
    /// Human-readable text.
    Text,
    /// Machine-readable JSON.
    Json,
}

/// Run a probe over `path`, writing the report to stdout.
pub fn run(path: &Path, format: Format, count_packets: bool) -> Result<()> {
    let data = fs::read(path)?;
    let size_bytes = data.len();

    // Format detection by signature: MP4/ISO-BMFF or RIFF/WAV.
    let container;
    let mut dem: Box<dyn Demuxer> = if looks_like_mp4(&data) {
        container = "MP4 / ISO-BMFF";
        Box::new(Mp4Demuxer::open(data)?)
    } else if looks_like_wav(&data) {
        container = "WAV / RIFF";
        Box::new(WavDemuxer::open(data)?)
    } else if looks_like_mkv(&data) {
        container = "Matroska / WebM";
        Box::new(MkvDemuxer::open(data)?)
    } else {
        return Err(FramerError::unsupported(format!(
            "{}: unrecognized container (supported: MP4/ISO-BMFF, WAV, Matroska/WebM)",
            path.display()
        )));
    };
    let streams: Vec<_> = dem.streams().to_vec();

    // Optionally walk the whole file to count packets per stream.
    let mut packet_counts = vec![0u64; streams.len()];
    let mut packet_bytes = vec![0u64; streams.len()];
    if count_packets {
        while let Some(pkt) = dem.next_packet()? {
            let idx = pkt.stream_idx as usize;
            if idx < packet_counts.len() {
                packet_counts[idx] += 1;
                packet_bytes[idx] += pkt.len() as u64;
            }
        }
    }

    match format {
        Format::Text => print_text(
            path,
            container,
            size_bytes,
            &streams,
            count_packets,
            &packet_counts,
        ),
        Format::Json => print_json(
            path,
            container,
            size_bytes,
            &streams,
            count_packets,
            &packet_counts,
        ),
    }
    Ok(())
}

fn looks_like_wav(data: &[u8]) -> bool {
    data.len() >= 12 && &data[0..4] == b"RIFF" && &data[8..12] == b"WAVE"
}

fn looks_like_mkv(data: &[u8]) -> bool {
    // EBML header magic: 0x1A 0x45 0xDF 0xA3 (Matroska / WebM).
    data.len() >= 4 && data[0..4] == [0x1A, 0x45, 0xDF, 0xA3]
}

fn looks_like_mp4(data: &[u8]) -> bool {
    // A real MP4 starts with a box whose type is one of these near the front.
    data.len() >= 12 && (&data[4..8] == b"ftyp" || &data[4..8] == b"moov" || &data[4..8] == b"styp")
}

fn print_text(
    path: &Path,
    container: &str,
    size: usize,
    streams: &[framer_format::StreamInfo],
    counted: bool,
    counts: &[u64],
) {
    println!("Input: {}", path.display());
    println!("  Container : {container}");
    println!("  Size      : {} ({} bytes)", human_size(size as u64), size);
    println!("  Streams   : {}", streams.len());
    for s in streams {
        println!();
        println!("  Stream #{} [{}]", s.index, kind_str(s.kind));
        println!("    Codec     : {}", codec_str(s.codec));
        println!("    Time base : {}/{}", s.time_base.num, s.time_base.den);
        if s.duration > 0 {
            let secs = s.duration as f64 * s.time_base.as_f64();
            println!("    Duration  : {secs:.3} s ({} tb units)", s.duration);
        }
        match s.kind {
            MediaKind::Video => {
                println!("    Resolution: {}x{}", s.width, s.height);
            }
            MediaKind::Audio => {
                if s.sample_rate > 0 {
                    println!("    Sample rate: {} Hz", s.sample_rate);
                }
                if s.channels > 0 {
                    println!("    Channels  : {}", s.channels);
                }
            }
            _ => {}
        }
        if !s.extradata.is_empty() {
            println!("    Extradata : {} bytes", s.extradata.len());
        }
        if counted {
            println!("    Packets   : {}", counts[s.index as usize]);
        }
    }
}

fn print_json(
    path: &Path,
    container: &str,
    size: usize,
    streams: &[framer_format::StreamInfo],
    counted: bool,
    counts: &[u64],
) {
    // Hand-rolled JSON to avoid a serde dependency for one command.
    let mut out = String::new();
    out.push_str("{\n");
    out.push_str(&format!(
        "  \"file\": {},\n",
        json_str(&path.display().to_string())
    ));
    out.push_str(&format!("  \"container\": {},\n", json_str(container)));
    out.push_str(&format!("  \"size_bytes\": {size},\n"));
    out.push_str("  \"streams\": [\n");
    for (i, s) in streams.iter().enumerate() {
        out.push_str("    {\n");
        out.push_str(&format!("      \"index\": {},\n", s.index));
        out.push_str(&format!(
            "      \"kind\": {},\n",
            json_str(kind_str(s.kind))
        ));
        out.push_str(&format!(
            "      \"codec\": {},\n",
            json_str(codec_str(s.codec))
        ));
        out.push_str(&format!(
            "      \"time_base\": \"{}/{}\",\n",
            s.time_base.num, s.time_base.den
        ));
        out.push_str(&format!("      \"duration_ts\": {},\n", s.duration));
        out.push_str(&format!("      \"width\": {},\n", s.width));
        out.push_str(&format!("      \"height\": {},\n", s.height));
        out.push_str(&format!("      \"sample_rate\": {},\n", s.sample_rate));
        out.push_str(&format!("      \"channels\": {},\n", s.channels));
        out.push_str(&format!("      \"extradata_bytes\": {}", s.extradata.len()));
        if counted {
            out.push_str(&format!(
                ",\n      \"packets\": {}\n",
                counts[s.index as usize]
            ));
        } else {
            out.push('\n');
        }
        out.push_str("    }");
        out.push_str(if i + 1 < streams.len() { ",\n" } else { "\n" });
    }
    out.push_str("  ]\n");
    out.push_str("}\n");
    print!("{out}");
}

fn kind_str(k: MediaKind) -> &'static str {
    match k {
        MediaKind::Video => "video",
        MediaKind::Audio => "audio",
        MediaKind::Subtitle => "subtitle",
        MediaKind::Other => "other",
    }
}

fn codec_str(c: CodecId) -> &'static str {
    match c {
        CodecId::H264 => "h264",
        CodecId::H265 => "hevc",
        CodecId::Av1 => "av1",
        CodecId::Vp9 => "vp9",
        CodecId::Vp8 => "vp8",
        CodecId::Aac => "aac",
        CodecId::Opus => "opus",
        CodecId::Mp3 => "mp3",
        CodecId::Pcm => "pcm",
        CodecId::RawVideo => "rawvideo",
        CodecId::Unknown => "unknown",
    }
}

fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut v = bytes as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 {
        format!("{bytes} B")
    } else {
        format!("{v:.2} {}", UNITS[u])
    }
}

/// Minimal JSON string escaping.
fn json_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn human_size_formats() {
        assert_eq!(human_size(512), "512 B");
        assert_eq!(human_size(2048), "2.00 KiB");
    }

    #[test]
    fn json_escaping() {
        assert_eq!(json_str("a\"b"), "\"a\\\"b\"");
    }

    #[test]
    fn mp4_detection() {
        let mut buf = vec![0u8; 12];
        buf[4..8].copy_from_slice(b"ftyp");
        assert!(looks_like_mp4(&buf));
        assert!(!looks_like_mp4(&[0u8; 12]));
    }
}
