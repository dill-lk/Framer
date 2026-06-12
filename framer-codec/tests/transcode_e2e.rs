//! Full pipeline integration test:
//!
//!   rawvideo MP4 -> demux -> decode -> scale filter -> encode -> mux -> MP4
//!
//! Then demux the output and verify the scaled dimensions + frame count made it
//! all the way through every crate.

use framer_codec::{make_decoder, make_rawvideo_encoder, CodecParams};
use framer_core::Frame;
use framer_filter::{Filter, ScaleFilter};
use framer_format::demux::Demuxer;
use framer_format::mp4::test_fixture::build_rawvideo_mp4;
use framer_format::mux::{Muxer, OutputStream};
use framer_format::{CodecId, Mp4Demuxer, Mp4Muxer};
use framer_util::PixelFormat;

#[test]
fn transcode_rawvideo_with_scale() {
    // Source: 16x16 yuv420p, 4 frames.
    let src = build_rawvideo_mp4(16, 16, 4);
    let mut dem = Mp4Demuxer::open(src).unwrap();
    let s = dem.streams()[0].clone();
    assert_eq!(s.codec, CodecId::RawVideo);
    assert_eq!((s.width, s.height), (16, 16));

    // Decoder.
    let params = CodecParams {
        codec: CodecId::RawVideo,
        width: 16,
        height: 16,
        pixel_format: Some(PixelFormat::Yuv420p),
        time_base: s.time_base,
        ..Default::default()
    };
    let mut dec = make_decoder(&params).unwrap();

    // Scale 16x16 -> 8x8.
    let mut scale = ScaleFilter::new(8, 8).unwrap();

    // Encoder + muxer for an 8x8 output.
    let mut enc = make_rawvideo_encoder(0);
    let mut mux = Box::new(Mp4Muxer::new());
    let oidx = mux
        .add_stream(OutputStream::video(CodecId::RawVideo, 8, 8, s.time_base))
        .unwrap();
    mux.write_header().unwrap();

    let mut decoded = 0;
    let mut encoded = 0;
    while let Some(pkt) = dem.next_packet().unwrap() {
        dec.send_packet(&pkt).unwrap();
        while let Some(frame) = dec.receive_frame().unwrap() {
            decoded += 1;
            let mut filtered = Vec::new();
            scale.filter(frame, &mut filtered).unwrap();
            for f in filtered {
                if let Frame::Video(v) = &f {
                    assert_eq!((v.width(), v.height()), (8, 8));
                }
                enc.send_frame(&f).unwrap();
                while let Some(mut p) = enc.receive_packet().unwrap() {
                    p.stream_idx = oidx;
                    mux.write_packet(&p).unwrap();
                    encoded += 1;
                }
            }
        }
    }
    assert_eq!(decoded, 4);
    assert_eq!(encoded, 4);

    let out = mux.finish().unwrap();

    // Verify the output is a valid 8x8 rawvideo MP4 with 4 frames.
    let mut dem2 = Mp4Demuxer::open(out).unwrap();
    let s2 = dem2.streams()[0].clone();
    assert_eq!(s2.codec, CodecId::RawVideo);
    assert_eq!((s2.width, s2.height), (8, 8));
    let mut n = 0;
    while let Some(p) = dem2.next_packet().unwrap() {
        // each 8x8 yuv420p frame = 64 + 2*16 = 96 bytes
        assert_eq!(p.len(), 96);
        n += 1;
    }
    assert_eq!(n, 4);
}
