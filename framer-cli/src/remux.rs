//! `framer remux` — copy streams from one MP4 into a new MP4 without
//! re-encoding (the `-c copy` fast path). Demux → mux, packets untouched.

use std::fs;
use std::path::Path;

use framer_format::demux::Demuxer;
use framer_format::mux::{Muxer, OutputStream};
use framer_format::{Mp4Demuxer, Mp4Muxer};
use framer_util::{FramerError, Result};

/// Remux `input` into `output`. Both must be MP4 for now.
pub fn run(input: &Path, output: &Path) -> Result<()> {
    let data = fs::read(input)?;
    if data.len() < 12 || (&data[4..8] != b"ftyp" && &data[4..8] != b"moov") {
        return Err(FramerError::unsupported(format!(
            "{}: not a recognized MP4 file",
            input.display()
        )));
    }

    let mut dem = Mp4Demuxer::open(data)?;
    let streams: Vec<_> = dem.streams().to_vec();

    let mut mux = Box::new(Mp4Muxer::new());
    for s in &streams {
        mux.add_stream(OutputStream {
            kind: s.kind,
            codec: s.codec,
            time_base: s.time_base,
            width: s.width,
            height: s.height,
            sample_rate: s.sample_rate,
            channels: s.channels,
            extradata: s.extradata.clone(),
        })?;
    }
    mux.write_header()?;

    let mut packets = 0u64;
    let mut bytes = 0u64;
    while let Some(pkt) = dem.next_packet()? {
        bytes += pkt.len() as u64;
        packets += 1;
        mux.write_packet(&pkt)?;
    }

    let out_data = mux.finish()?;
    let out_len = out_data.len();
    fs::write(output, out_data)?;

    println!(
        "Remuxed {} -> {}",
        input.display(),
        output.display()
    );
    println!(
        "  {} stream(s), {} packet(s), {} bytes of media, {} bytes written",
        streams.len(),
        packets,
        bytes,
        out_len
    );
    Ok(())
}
