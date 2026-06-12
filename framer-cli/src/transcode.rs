//! `framer transcode` — the full pipeline:
//!
//!   demux → decode → [filter chain] → encode → mux
//!
//! Today this runs end-to-end for **rawvideo** MP4s (the native codec we have).
//! Compressed inputs (H.264) will work once the FFI/native decoders land — the
//! pipeline itself is codec-agnostic. The `-vf` option exercises the filter
//! chain (`scale`, `crop`, …).

use std::fs;
use std::path::Path;

use framer_codec::{make_decoder, make_rawvideo_encoder, CodecParams};
use framer_core::Frame;
use framer_filter::FilterChain;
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
    /// Optional `-vf` filter chain (e.g. `scale=1280:720,crop=640:480:0:0`).
    pub vf: Option<&'a str>,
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

    // --- decoder ---
    let dec_params = CodecParams {
        codec: vstream.codec,
        width: vstream.width,
        height: vstream.height,
        pixel_format: Some(framer_util::PixelFormat::Yuv420p),
        time_base: vstream.time_base,
        ..Default::default()
    };
    let mut decoder = make_decoder(&dec_params)?;

    // --- filter chain (optional) ---
    let mut chain: Option<FilterChain> = match opts.vf {
        Some(spec) => Some(FilterChain::parse(spec)?),
        None => None,
    };

    // We must know the output geometry to size the muxer's stream. The simplest
    // robust approach: decode + filter the FIRST frame, inspect its dimensions,
    // then build the encoder/muxer and re-run the first frame through encode.
    let mut encoder = make_rawvideo_encoder(0);
    let mut mux: Option<Box<Mp4Muxer>> = None;
    let mut out_idx = 0u32;
    let mut out_dims = (vstream.width, vstream.height);

    let mut frames_in = 0u64;
    let mut frames_out = 0u64;

    // helper closure can't borrow many things; inline the loop instead.
    let mut handle_frame = |frame: Frame,
                            chain: &mut Option<FilterChain>,
                            mux: &mut Option<Box<Mp4Muxer>>,
                            frames_out: &mut u64,
                            out_idx: &mut u32,
                            out_dims: &mut (u32, u32)|
     -> Result<()> {
        let mut filtered = Vec::new();
        match chain {
            Some(c) => c.run(frame, &mut filtered)?,
            None => filtered.push(frame),
        }
        for f in filtered {
            // Lazily create the muxer once we know the post-filter dimensions.
            if mux.is_none() {
                if let Frame::Video(v) = &f {
                    *out_dims = (v.width(), v.height());
                }
                let mut m = Box::new(Mp4Muxer::new());
                *out_idx = m.add_stream(OutputStream::video(
                    CodecId::RawVideo,
                    out_dims.0,
                    out_dims.1,
                    vstream.time_base,
                ))?;
                m.write_header()?;
                *mux = Some(m);
            }
            encoder.send_frame(&f)?;
            while let Some(mut pkt) = encoder.receive_packet()? {
                pkt.stream_idx = *out_idx;
                mux.as_mut().unwrap().write_packet(&pkt)?;
                *frames_out += 1;
            }
        }
        Ok(())
    };

    while let Some(pkt) = dem.next_packet()? {
        if pkt.stream_idx as usize != video_idx {
            continue;
        }
        decoder.send_packet(&pkt)?;
        while let Some(frame) = decoder.receive_frame()? {
            frames_in += 1;
            handle_frame(
                frame,
                &mut chain,
                &mut mux,
                &mut frames_out,
                &mut out_idx,
                &mut out_dims,
            )?;
        }
    }
    decoder.flush()?;
    while let Some(frame) = decoder.receive_frame()? {
        frames_in += 1;
        handle_frame(
            frame,
            &mut chain,
            &mut mux,
            &mut frames_out,
            &mut out_idx,
            &mut out_dims,
        )?;
    }

    let mux = mux.ok_or_else(|| FramerError::invalid_data("no frames produced"))?;
    let out_data = mux.finish()?;
    let out_len = out_data.len();
    fs::write(opts.output, out_data)?;

    println!(
        "Transcoded {} -> {}",
        opts.input.display(),
        opts.output.display()
    );
    if let Some(c) = &chain {
        println!(
            "  Filters   : {} -> {}x{}",
            c.names().join(","),
            out_dims.0,
            out_dims.1
        );
    }
    println!("  Frames    : {frames_in} decoded, {frames_out} encoded");
    println!("  Output    : {out_len} bytes");
    Ok(())
}
