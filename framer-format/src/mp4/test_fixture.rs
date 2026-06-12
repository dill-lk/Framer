//! Hand-built minimal MP4 for tests (no external tools needed).
//!
//! Produces a tiny but structurally valid ISO-BMFF file with one H.264 video
//! track containing 3 samples. It exercises ftyp, moov, mvhd, trak, tkhd, mdia,
//! mdhd, hdlr, minf, stbl and all the sample tables the demuxer reads.

/// Build a 4-byte big-endian length-prefixed box.
fn boxed(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let size = (8 + payload.len()) as u32;
    let mut v = Vec::with_capacity(size as usize);
    v.extend_from_slice(&size.to_be_bytes());
    v.extend_from_slice(kind);
    v.extend_from_slice(payload);
    v
}

fn full_box(kind: &[u8; 4], version: u8, flags: u32, payload: &[u8]) -> Vec<u8> {
    let mut p = Vec::new();
    p.push(version);
    p.extend_from_slice(&flags.to_be_bytes()[1..]); // 3-byte flags
    p.extend_from_slice(payload);
    boxed(kind, &p)
}

/// Build a minimal valid MP4 with one 3-sample H.264 video track.
///
/// Layout:
/// - ftyp
/// - mdat (3 samples: 4, 5, 6 bytes)
/// - moov { mvhd, trak { tkhd, mdia { mdhd, hdlr, minf { stbl {...} } } } }
pub fn build_minimal_mp4() -> Vec<u8> {
    let timescale = 1000u32;

    // --- sample payloads (placeholder "encoded" bytes) ---
    let samples: [&[u8]; 3] = [&[1, 2, 3, 4], &[5, 6, 7, 8, 9], &[10, 11, 12, 13, 14, 15]];
    let sizes: Vec<u32> = samples.iter().map(|s| s.len() as u32).collect();

    // mdat payload begins after its own 8-byte header.
    let mut mdat_payload = Vec::new();
    for s in &samples {
        mdat_payload.extend_from_slice(s);
    }

    // --- ftyp ---
    let mut ftyp_payload = Vec::new();
    ftyp_payload.extend_from_slice(b"isom"); // major brand
    ftyp_payload.extend_from_slice(&0u32.to_be_bytes()); // minor version
    ftyp_payload.extend_from_slice(b"isomavc1"); // compatible brands
    let ftyp = boxed(b"ftyp", &ftyp_payload);

    // mdat header is 8 bytes; the file starts with ftyp then mdat.
    let mdat = boxed(b"mdat", &mdat_payload);

    // The first sample's absolute offset = len(ftyp) + 8 (mdat header).
    let chunk_offset = (ftyp.len() + 8) as u32;

    // --- stsd (one avc1 visual entry, 320x240) ---
    let mut avc1 = Vec::new();
    avc1.extend_from_slice(&[0u8; 6]); // reserved
    avc1.extend_from_slice(&1u16.to_be_bytes()); // data_reference_index
    avc1.extend_from_slice(&0u16.to_be_bytes()); // pre_defined
    avc1.extend_from_slice(&0u16.to_be_bytes()); // reserved
    avc1.extend_from_slice(&[0u8; 12]); // pre_defined[3]
    avc1.extend_from_slice(&320u16.to_be_bytes()); // width
    avc1.extend_from_slice(&240u16.to_be_bytes()); // height
    avc1.extend_from_slice(&0x0048_0000u32.to_be_bytes()); // horizresolution
    avc1.extend_from_slice(&0x0048_0000u32.to_be_bytes()); // vertresolution
    avc1.extend_from_slice(&0u32.to_be_bytes()); // reserved
    avc1.extend_from_slice(&1u16.to_be_bytes()); // frame_count
    avc1.extend_from_slice(&[0u8; 32]); // compressorname
    avc1.extend_from_slice(&0x0018u16.to_be_bytes()); // depth
    avc1.extend_from_slice(&0xFFFFu16.to_be_bytes()); // pre_defined
                                                      // avcC config record (a small, recognizable placeholder).
    let avcc_payload: &[u8] = &[
        0x01, // configurationVersion
        0x42, // AVCProfileIndication (Baseline)
        0x00, // profile_compatibility
        0x1e, // AVCLevelIndication (3.0)
        0xff, // 6 bits reserved + lengthSizeMinusOne=3
        0xe1, // 3 bits reserved + numOfSPS=1
    ];
    avc1.extend_from_slice(&boxed(b"avcC", avcc_payload));
    let avc1_box = boxed(b"avc1", &avc1);

    let mut stsd_payload = Vec::new();
    stsd_payload.extend_from_slice(&1u32.to_be_bytes()); // entry_count
    stsd_payload.extend_from_slice(&avc1_box);
    let stsd = full_box(b"stsd", 0, 0, &stsd_payload);

    // --- stts: 3 samples, delta 512 ---
    let mut stts = Vec::new();
    stts.extend_from_slice(&1u32.to_be_bytes()); // entry_count
    stts.extend_from_slice(&3u32.to_be_bytes()); // sample_count
    stts.extend_from_slice(&512u32.to_be_bytes()); // delta
    let stts = full_box(b"stts", 0, 0, &stts);

    // --- stsc: one chunk holding all 3 samples ---
    let mut stsc = Vec::new();
    stsc.extend_from_slice(&1u32.to_be_bytes()); // entry_count
    stsc.extend_from_slice(&1u32.to_be_bytes()); // first_chunk
    stsc.extend_from_slice(&3u32.to_be_bytes()); // samples_per_chunk
    stsc.extend_from_slice(&1u32.to_be_bytes()); // sample_description_index
    let stsc = full_box(b"stsc", 0, 0, &stsc);

    // --- stsz: explicit sizes ---
    let mut stsz = Vec::new();
    stsz.extend_from_slice(&0u32.to_be_bytes()); // sample_size = 0 → use table
    stsz.extend_from_slice(&(sizes.len() as u32).to_be_bytes()); // sample_count
    for s in &sizes {
        stsz.extend_from_slice(&s.to_be_bytes());
    }
    let stsz = full_box(b"stsz", 0, 0, &stsz);

    // --- stco: single chunk offset ---
    let mut stco = Vec::new();
    stco.extend_from_slice(&1u32.to_be_bytes()); // entry_count
    stco.extend_from_slice(&chunk_offset.to_be_bytes());
    let stco = full_box(b"stco", 0, 0, &stco);

    // --- stss: sample 1 is sync ---
    let mut stss = Vec::new();
    stss.extend_from_slice(&1u32.to_be_bytes()); // entry_count
    stss.extend_from_slice(&1u32.to_be_bytes()); // sample 1
    let stss = full_box(b"stss", 0, 0, &stss);

    let mut stbl_payload = Vec::new();
    for b in [&stsd, &stts, &stsc, &stsz, &stco, &stss] {
        stbl_payload.extend_from_slice(b);
    }
    let stbl = boxed(b"stbl", &stbl_payload);

    // --- minf (just stbl; real files add vmhd/dinf, optional for us) ---
    let minf = boxed(b"minf", &stbl);

    // --- hdlr (vide) ---
    let mut hdlr = Vec::new();
    hdlr.extend_from_slice(&0u32.to_be_bytes()); // pre_defined
    hdlr.extend_from_slice(b"vide"); // handler_type
    hdlr.extend_from_slice(&[0u8; 12]); // reserved
    hdlr.extend_from_slice(b"VideoHandler\0"); // name
    let hdlr = full_box(b"hdlr", 0, 0, &hdlr);

    // --- mdhd (v0) ---
    let mut mdhd = Vec::new();
    mdhd.extend_from_slice(&0u32.to_be_bytes()); // creation
    mdhd.extend_from_slice(&0u32.to_be_bytes()); // modification
    mdhd.extend_from_slice(&timescale.to_be_bytes()); // timescale
    mdhd.extend_from_slice(&1536u32.to_be_bytes()); // duration (3*512)
    mdhd.extend_from_slice(&0x55c4u16.to_be_bytes()); // language (und)
    mdhd.extend_from_slice(&0u16.to_be_bytes()); // pre_defined
    let mdhd = full_box(b"mdhd", 0, 0, &mdhd);

    let mut mdia_payload = Vec::new();
    for b in [&mdhd, &hdlr, &minf] {
        mdia_payload.extend_from_slice(b);
    }
    let mdia = boxed(b"mdia", &mdia_payload);

    // --- tkhd (v0) ---
    let mut tkhd = Vec::new();
    tkhd.extend_from_slice(&0u32.to_be_bytes()); // creation
    tkhd.extend_from_slice(&0u32.to_be_bytes()); // modification
    tkhd.extend_from_slice(&1u32.to_be_bytes()); // track_id
    tkhd.extend_from_slice(&0u32.to_be_bytes()); // reserved
    tkhd.extend_from_slice(&1536u32.to_be_bytes()); // duration
    tkhd.extend_from_slice(&[0u8; 8]); // reserved
    tkhd.extend_from_slice(&0u16.to_be_bytes()); // layer
    tkhd.extend_from_slice(&0u16.to_be_bytes()); // alternate_group
    tkhd.extend_from_slice(&0u16.to_be_bytes()); // volume
    tkhd.extend_from_slice(&0u16.to_be_bytes()); // reserved
                                                 // unity matrix (9 x 32-bit)
    let matrix: [u32; 9] = [0x10000, 0, 0, 0, 0x10000, 0, 0, 0, 0x4000_0000];
    for m in matrix {
        tkhd.extend_from_slice(&m.to_be_bytes());
    }
    tkhd.extend_from_slice(&(320u32 << 16).to_be_bytes()); // width 16.16
    tkhd.extend_from_slice(&(240u32 << 16).to_be_bytes()); // height 16.16
    let tkhd = full_box(b"tkhd", 0, 7, &tkhd); // flags: enabled+in_movie

    let mut trak_payload = Vec::new();
    trak_payload.extend_from_slice(&tkhd);
    trak_payload.extend_from_slice(&mdia);
    let trak = boxed(b"trak", &trak_payload);

    // --- mvhd (v0) ---
    let mut mvhd = Vec::new();
    mvhd.extend_from_slice(&0u32.to_be_bytes()); // creation
    mvhd.extend_from_slice(&0u32.to_be_bytes()); // modification
    mvhd.extend_from_slice(&timescale.to_be_bytes()); // timescale
    mvhd.extend_from_slice(&1536u32.to_be_bytes()); // duration
    mvhd.extend_from_slice(&0x0001_0000u32.to_be_bytes()); // rate 1.0
    mvhd.extend_from_slice(&0x0100u16.to_be_bytes()); // volume 1.0
    mvhd.extend_from_slice(&0u16.to_be_bytes()); // reserved
    mvhd.extend_from_slice(&[0u8; 8]); // reserved
    for m in matrix {
        mvhd.extend_from_slice(&m.to_be_bytes());
    }
    mvhd.extend_from_slice(&[0u8; 24]); // pre_defined
    mvhd.extend_from_slice(&2u32.to_be_bytes()); // next_track_id
    let mvhd = full_box(b"mvhd", 0, 0, &mvhd);

    let mut moov_payload = Vec::new();
    moov_payload.extend_from_slice(&mvhd);
    moov_payload.extend_from_slice(&trak);
    let moov = boxed(b"moov", &moov_payload);

    // --- assemble: ftyp, mdat, moov ---
    let mut file = Vec::new();
    file.extend_from_slice(&ftyp);
    file.extend_from_slice(&mdat);
    file.extend_from_slice(&moov);
    file
}

/// Build a minimal rawvideo MP4: `n` frames of `w`x`h` YUV420p, each frame's
/// raw pixel bytes a single sample. Useful for exercising the full
/// demux→decode→filter→encode→mux pipeline without an external codec.
pub fn build_rawvideo_mp4(w: u32, h: u32, n: u32) -> Vec<u8> {
    let timescale = 1000u32;
    let frame_bytes = (w * h + 2 * (w.div_ceil(2) * h.div_ceil(2))) as usize; // yuv420p

    // mdat payload: n frames, frame f filled with value (f*10) for visibility.
    let mut mdat_payload = Vec::new();
    for f in 0..n {
        mdat_payload.extend(std::iter::repeat((f * 10) as u8).take(frame_bytes));
    }

    let mut ftyp_payload = Vec::new();
    ftyp_payload.extend_from_slice(b"isom");
    ftyp_payload.extend_from_slice(&0u32.to_be_bytes());
    ftyp_payload.extend_from_slice(b"isomavc1");
    let ftyp = boxed(b"ftyp", &ftyp_payload);
    let mdat = boxed(b"mdat", &mdat_payload);
    let chunk_offset = (ftyp.len() + 8) as u32;

    // raw video sample entry
    let mut raw = Vec::new();
    raw.extend_from_slice(&[0u8; 6]);
    raw.extend_from_slice(&1u16.to_be_bytes()); // data_reference_index
    raw.extend_from_slice(&0u16.to_be_bytes());
    raw.extend_from_slice(&0u16.to_be_bytes());
    raw.extend_from_slice(&[0u8; 12]);
    raw.extend_from_slice(&(w as u16).to_be_bytes());
    raw.extend_from_slice(&(h as u16).to_be_bytes());
    raw.extend_from_slice(&0x0048_0000u32.to_be_bytes());
    raw.extend_from_slice(&0x0048_0000u32.to_be_bytes());
    raw.extend_from_slice(&0u32.to_be_bytes());
    raw.extend_from_slice(&1u16.to_be_bytes());
    raw.extend_from_slice(&[0u8; 32]);
    raw.extend_from_slice(&0x0018u16.to_be_bytes());
    raw.extend_from_slice(&0xFFFFu16.to_be_bytes());
    let raw_box = boxed(b"raw ", &raw);

    let mut stsd_payload = Vec::new();
    stsd_payload.extend_from_slice(&1u32.to_be_bytes());
    stsd_payload.extend_from_slice(&raw_box);
    let stsd = full_box(b"stsd", 0, 0, &stsd_payload);

    let mut stts = Vec::new();
    stts.extend_from_slice(&1u32.to_be_bytes());
    stts.extend_from_slice(&n.to_be_bytes());
    stts.extend_from_slice(&33u32.to_be_bytes()); // ~30fps in ms
    let stts = full_box(b"stts", 0, 0, &stts);

    let mut stsc = Vec::new();
    stsc.extend_from_slice(&1u32.to_be_bytes());
    stsc.extend_from_slice(&1u32.to_be_bytes());
    stsc.extend_from_slice(&n.to_be_bytes());
    stsc.extend_from_slice(&1u32.to_be_bytes());
    let stsc = full_box(b"stsc", 0, 0, &stsc);

    let mut stsz = Vec::new();
    stsz.extend_from_slice(&(frame_bytes as u32).to_be_bytes()); // uniform size
    stsz.extend_from_slice(&n.to_be_bytes());
    let stsz = full_box(b"stsz", 0, 0, &stsz);

    let mut stco = Vec::new();
    stco.extend_from_slice(&1u32.to_be_bytes());
    stco.extend_from_slice(&chunk_offset.to_be_bytes());
    let stco = full_box(b"stco", 0, 0, &stco);

    let mut stbl_payload = Vec::new();
    for b in [&stsd, &stts, &stsc, &stsz, &stco] {
        stbl_payload.extend_from_slice(b);
    }
    let stbl = boxed(b"stbl", &stbl_payload);
    let minf = boxed(b"minf", &stbl);

    let mut hdlr = Vec::new();
    hdlr.extend_from_slice(&0u32.to_be_bytes());
    hdlr.extend_from_slice(b"vide");
    hdlr.extend_from_slice(&[0u8; 12]);
    hdlr.extend_from_slice(b"VideoHandler\0");
    let hdlr = full_box(b"hdlr", 0, 0, &hdlr);

    let dur = n * 33;
    let mut mdhd = Vec::new();
    mdhd.extend_from_slice(&0u32.to_be_bytes());
    mdhd.extend_from_slice(&0u32.to_be_bytes());
    mdhd.extend_from_slice(&timescale.to_be_bytes());
    mdhd.extend_from_slice(&dur.to_be_bytes());
    mdhd.extend_from_slice(&0x55c4u16.to_be_bytes());
    mdhd.extend_from_slice(&0u16.to_be_bytes());
    let mdhd = full_box(b"mdhd", 0, 0, &mdhd);

    let mut mdia_payload = Vec::new();
    for b in [&mdhd, &hdlr, &minf] {
        mdia_payload.extend_from_slice(b);
    }
    let mdia = boxed(b"mdia", &mdia_payload);

    let matrix: [u32; 9] = [0x10000, 0, 0, 0, 0x10000, 0, 0, 0, 0x4000_0000];
    let mut tkhd = Vec::new();
    tkhd.extend_from_slice(&0u32.to_be_bytes());
    tkhd.extend_from_slice(&0u32.to_be_bytes());
    tkhd.extend_from_slice(&1u32.to_be_bytes());
    tkhd.extend_from_slice(&0u32.to_be_bytes());
    tkhd.extend_from_slice(&dur.to_be_bytes());
    tkhd.extend_from_slice(&[0u8; 8]);
    tkhd.extend_from_slice(&0u16.to_be_bytes());
    tkhd.extend_from_slice(&0u16.to_be_bytes());
    tkhd.extend_from_slice(&0u16.to_be_bytes());
    tkhd.extend_from_slice(&0u16.to_be_bytes());
    for m in matrix {
        tkhd.extend_from_slice(&m.to_be_bytes());
    }
    tkhd.extend_from_slice(&(w << 16).to_be_bytes());
    tkhd.extend_from_slice(&(h << 16).to_be_bytes());
    let tkhd = full_box(b"tkhd", 0, 7, &tkhd);

    let mut trak_payload = Vec::new();
    trak_payload.extend_from_slice(&tkhd);
    trak_payload.extend_from_slice(&mdia);
    let trak = boxed(b"trak", &trak_payload);

    let mut mvhd = Vec::new();
    mvhd.extend_from_slice(&0u32.to_be_bytes());
    mvhd.extend_from_slice(&0u32.to_be_bytes());
    mvhd.extend_from_slice(&timescale.to_be_bytes());
    mvhd.extend_from_slice(&dur.to_be_bytes());
    mvhd.extend_from_slice(&0x0001_0000u32.to_be_bytes());
    mvhd.extend_from_slice(&0x0100u16.to_be_bytes());
    mvhd.extend_from_slice(&0u16.to_be_bytes());
    mvhd.extend_from_slice(&[0u8; 8]);
    for m in matrix {
        mvhd.extend_from_slice(&m.to_be_bytes());
    }
    mvhd.extend_from_slice(&[0u8; 24]);
    mvhd.extend_from_slice(&2u32.to_be_bytes());
    let mvhd = full_box(b"mvhd", 0, 0, &mvhd);

    let mut moov_payload = Vec::new();
    moov_payload.extend_from_slice(&mvhd);
    moov_payload.extend_from_slice(&trak);
    let moov = boxed(b"moov", &moov_payload);

    let mut file = Vec::new();
    file.extend_from_slice(&ftyp);
    file.extend_from_slice(&mdat);
    file.extend_from_slice(&moov);
    file
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixture_is_nonempty_and_has_signatures() {
        let mp4 = build_minimal_mp4();
        assert!(mp4.len() > 200);
        // ftyp appears at offset 4 (after the size field).
        assert_eq!(&mp4[4..8], b"ftyp");
    }
}
