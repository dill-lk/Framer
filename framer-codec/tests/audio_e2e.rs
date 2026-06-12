//! Full audio pipeline: WAV → PCM decode → PCM encode → WAV → demux.
//!
//! Proves the audio path works end-to-end and is sample-accurate (lossless).

use framer_codec::{make_decoder, make_pcm_encoder, CodecParams};
use framer_core::Frame;
use framer_format::demux::Demuxer;
use framer_format::mux::{Muxer, OutputStream};
use framer_format::{CodecId, WavDemuxer, WavMuxer};
use framer_util::{Rational, SampleFormat};

fn build_source_wav() -> Vec<u8> {
    // 2ch, 16-bit, 48kHz, 4096 stereo samples of a ramp pattern.
    let mut mux = Box::new(WavMuxer::new(2, 48_000, 16));
    mux.add_stream(OutputStream {
        kind: framer_format::MediaKind::Audio,
        codec: CodecId::Pcm,
        time_base: Rational::new(1, 48_000),
        width: 0,
        height: 0,
        sample_rate: 48_000,
        channels: 2,
        extradata: vec![],
    })
    .unwrap();
    mux.write_header().unwrap();
    let bytes: Vec<u8> = (0..4096 * 2 * 2).map(|i| (i % 251) as u8).collect();
    mux.write_packet(&framer_core::Packet::new(
        bytes,
        0,
        Rational::new(1, 48_000),
    ))
    .unwrap();
    mux.finish().unwrap()
}

#[test]
fn audio_decode_encode_roundtrip_is_lossless() {
    let src = build_source_wav();

    // Demux source.
    let mut dem = WavDemuxer::open(src).unwrap();
    let s = dem.streams()[0].clone();
    assert_eq!(s.codec, CodecId::Pcm);
    assert_eq!(s.channels, 2);

    // Decoder.
    let params = CodecParams {
        codec: CodecId::Pcm,
        sample_rate: s.sample_rate,
        channels: s.channels,
        sample_format: Some(SampleFormat::S16),
        time_base: s.time_base,
        ..Default::default()
    };
    let mut dec = make_decoder(&params).unwrap();

    // Encoder + output muxer.
    let mut enc = make_pcm_encoder(0);
    let mut out_mux = Box::new(WavMuxer::new(2, 48_000, 16));
    out_mux
        .add_stream(OutputStream {
            kind: framer_format::MediaKind::Audio,
            codec: CodecId::Pcm,
            time_base: s.time_base,
            width: 0,
            height: 0,
            sample_rate: 48_000,
            channels: 2,
            extradata: vec![],
        })
        .unwrap();
    out_mux.write_header().unwrap();

    let mut total_samples = 0;
    while let Some(pkt) = dem.next_packet().unwrap() {
        dec.send_packet(&pkt).unwrap();
        while let Some(frame) = dec.receive_frame().unwrap() {
            if let Frame::Audio(a) = &frame {
                total_samples += a.samples();
            }
            enc.send_frame(&frame).unwrap();
            while let Some(p) = enc.receive_packet().unwrap() {
                out_mux.write_packet(&p).unwrap();
            }
        }
    }
    assert_eq!(total_samples, 4096);

    let out = out_mux.finish().unwrap();

    // Demux the output and check the audio bytes are identical to the source's.
    let mut dem2 = WavDemuxer::open(out).unwrap();
    let mut out_audio = Vec::new();
    while let Some(p) = dem2.next_packet().unwrap() {
        out_audio.extend_from_slice(p.data());
    }

    let mut src_dem = WavDemuxer::open(build_source_wav()).unwrap();
    let mut src_audio = Vec::new();
    while let Some(p) = src_dem.next_packet().unwrap() {
        src_audio.extend_from_slice(p.data());
    }

    assert_eq!(
        out_audio, src_audio,
        "audio must survive decode->encode losslessly"
    );
    assert_eq!(out_audio.len(), 4096 * 2 * 2);
}
