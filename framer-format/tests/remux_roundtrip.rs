//! Round-trip test: demux a real MP4, mux a *new* MP4 from its packets, then
//! demux that and verify the streams + packets survived intact. This is exactly
//! the `framer remux` (`-c copy`) code path.

use framer_format::demux::Demuxer;
use framer_format::mp4::test_fixture::build_minimal_mp4;
use framer_format::mux::{Muxer, OutputStream};
use framer_format::{Mp4Demuxer, Mp4Muxer};

#[test]
fn demux_then_mux_then_demux_is_lossless() {
    // 1. Demux the source file.
    let src = build_minimal_mp4();
    let mut dem = Mp4Demuxer::open(src).expect("open source");
    let in_streams: Vec<_> = dem.streams().to_vec();
    assert_eq!(in_streams.len(), 1);

    // 2. Set up a muxer mirroring the input streams.
    let mut mux = Box::new(Mp4Muxer::new());
    let mut idx_map = Vec::new();
    for s in &in_streams {
        let out = OutputStream {
            kind: s.kind,
            codec: s.codec,
            time_base: s.time_base,
            width: s.width,
            height: s.height,
            sample_rate: s.sample_rate,
            channels: s.channels,
            extradata: s.extradata.clone(),
        };
        idx_map.push(mux.add_stream(out).unwrap());
    }
    mux.write_header().unwrap();

    // 3. Copy every packet through (this is "-c copy" remuxing).
    let mut original = Vec::new();
    while let Some(pkt) = dem.next_packet().unwrap() {
        original.push((pkt.dts, pkt.data().to_vec(), pkt.keyframe));
        mux.write_packet(&pkt).unwrap();
    }
    let remuxed = mux.finish().unwrap();
    assert_eq!(&remuxed[4..8], b"ftyp");

    // 4. Demux the remuxed file and compare.
    let mut dem2 = Mp4Demuxer::open(remuxed).expect("open remuxed");
    assert_eq!(dem2.streams().len(), in_streams.len());
    let s2 = &dem2.streams()[0];
    assert_eq!(s2.codec, in_streams[0].codec);
    assert_eq!(s2.width, in_streams[0].width);
    assert_eq!(s2.height, in_streams[0].height);

    let mut roundtripped = Vec::new();
    while let Some(pkt) = dem2.next_packet().unwrap() {
        roundtripped.push((pkt.dts, pkt.data().to_vec(), pkt.keyframe));
    }

    assert_eq!(
        original, roundtripped,
        "packets must survive demux -> mux -> demux unchanged"
    );
}
