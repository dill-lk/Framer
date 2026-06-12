//! `framer transcode` — the full pipeline:
//!
//!   demux → decode → [scale filter] → encode → mux
//!
//! Today this runs end-to-end for **rawvideo** MP4s (the native codec we have).
//! Compressed inputs (H.264) will work once the FFI/native decoders land — the
//! pipeline itself is codec-agnostic. The `-vf scale=W:H` option exercises the
//! filter graph.

use std::fs;
use std::path::Path;

use framer_codec::{make_decoder, make_rawvideo_encoder, CodecParams};
use framer_core::Frame;
use framer_filter::{Filter, ScaleFilter};
use framer_format::demux::{Demuxer, MediaKind};
use framer_format::mux::{Muxer, OutputStream};
use framer_format::{CodecId, Mp4Demuxer, Mp4Muxer};
use framer_util::{FramerError, Result};

/// Options for a transcode run.
pub struct Options<'a> {
    /// Input file path.
    pub input: &'a Path,
    /// Output file path.
    pub output: &'a Path,
    /// Optional `scale=W:H` video filter spec.
    pub scale: Option<&'a str>,
}

/// Run a transcode.
pub fn run(opts: Options) -> Result<()> {
    let data = fs::read(opts.input)?;
    if data.len() < 12 || (&data[4..8] != b"ftyp" && &data[4..8] != b"moov") {
        return Err(FramerError::unsupported(format!(
            "{}: not a recognized MP4 file",
            opts.input.display()
        )));
    }

    let mut dem = Mp4Demuxer::open(data)?;
    let streams: Vec<_> = dem.streams().to_vec();

    // Find the first video stream to transcode; copy everything else verbatim.
    let video_idx = streams
        .iter()
        .position(|s| s.kind == MediaKind::Video)
        .ok_or_else(|| FramerError::unsupported("no video stream to transcode"))?;
    let vstream = &streams[video_idx];

    if vstream.codec != CodecId::RawVideo {
        return Err(FramerError::unsupported(format!(
            "transcode currently supports rawvideo input only (got {:?}); \
             FFI/native decoders for compressed codecs are on the roadmap",
            vstream.codec
        )));
    }

    // --- build decoder ---
    let dec_params = CodecParams {
        codec: vstream.codec,
        width: vstream.width,
        height: vstream.height,
        pixel_format: Some(framer_util::PixelFormat::Yuv420p),
        time_base: vstream.time_base,
        ..Default::default()
    };
    let mut decoder = make_decoder(&dec_params)?;

    // --- build optional scale filter ---
    let mut scale_filter: Option<ScaleFilter> = match opts.scale {
        Some(spec) => {
            let spec = spec.strip_prefix("scale=").unwrap_or(spec);
            Some(ScaleFilter::parse(spec)?)
        }
        None => None,
    };

    // Output dimensions after filtering.
    let (out_w, out_h) = match &scale_filter {
        Some(_) => {
            let spec = opts.scale.unwrap().strip_prefix("scale=").unwrap_or(opts.scale.unwrap());
            let (w, h) = spec.split_once(':').unwrap();
            (w.trim().parse().unwrap(), h.trim().parse().unwrap())
        }
        None => (vstream.width, vstream.height),
    };

    // --- build encoder + muxer ---
    let mut encoder = make_rawvideo_encoder(0);
    let mut mux = Box::new(Mp4Muxer::new());
    let out_idx = mux.add_stream(OutputStream::video(
        CodecId::RawVideo,
        out_w,
        out_h,
        vstream.time_base,
    ))?;
    mux.write_header()?;

    // --- run the pipeline ---
    let mut frames_in = 0u64;
    let mut frames_out = 0u64;

    while let Some(pkt) = dem.next_packet()? {
        if pkt.stream_idx as usize != video_idx {
            continue; // (only video for now)
        }
        decoder.send_packet(&pkt)?;
        while let Some(frame) = decoder.receive_frame()? {
            frames_in += 1;
            process_frame(frame, &mut scale_filter, &mut encoder, &mut *mux, out_idx, &mut frames_out)?;
        }
    }
    // drain decoder
    decoder.flush()?;
    while let Some(frame) = decoder.receive_frame()? {
        frames_in += 1;
        process_frame(frame, &mut scale_filter, &mut encoder, &mut *mux, out_idx, &mut frames_out)?;
    }

    let out_data = mux.finish()?;
    let out_len = out_data.len();
    fs::write(opts.output, out_data)?;

    println!("Transcoded {} -> {}", opts.input.display(), opts.output.display());
    if let Some(_f) = &scale_filter {
        println!("  Filter    : scale -> {out_w}x{out_h}");
    }
    println!("  Frames    : {frames_in} decoded, {frames_out} encoded");
    println!("  Output    : {out_len} bytes");
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn process_frame(
    frame: Frame,
    scale: &mut Option<ScaleFilter>,
    encoder: &mut Box<dyn framer_codec::Encoder>,
    mux: &mut dyn Muxer,
    out_idx: u32,
    frames_out: &mut u64,
) -> Result<()> {
    // Run the filter (if any), then encode + mux every resulting frame.
    let mut filtered = Vec::new();
    match scale {
        Some(f) => f.filter(frame, &mut filtered)?,
        None => filtered.push(frame),
    }
    for f in filtered {
        encoder.send_frame(&f)?;
        while let Some(mut pkt) = encoder.receive_packet()? {
            pkt.stream_idx = out_idx;
            mux.write_packet(&pkt)?;
            *frames_out += 1;
        }
    }
    Ok(())
}
