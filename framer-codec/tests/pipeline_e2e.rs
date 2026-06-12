//! End-to-end pipeline test using the real graph executor:
//!
//!   Source(generates packets) -> Transform(decode) -> Sink(collect frames)
//!
//! This is the first time demux→decode→sink runs through the lock-free,
//! backpressured, multi-threaded executor with a real codec.

use std::sync::mpsc;

use framer_codec::Encoder;
use framer_codec::{Decoder, RawVideoDecoder, RawVideoEncoder};
use framer_core::frame::VideoFrame;
use framer_core::graph::{
    spawn_sink, spawn_source, spawn_transform, Sink, Source, Status, Transform,
};
use framer_core::{Frame, Packet, DEFAULT_CAPACITY};
use framer_util::{PixelFormat, Rational, Result};

/// A source that yields N pre-built rawvideo packets.
struct PacketSource {
    packets: std::vec::IntoIter<Packet>,
}
impl Source for PacketSource {
    type Out = Packet;
    fn next(&mut self) -> Result<Option<Packet>> {
        Ok(self.packets.next())
    }
}

/// A transform wrapping a Decoder.
struct DecodeStage {
    dec: Box<dyn Decoder>,
}
impl Transform for DecodeStage {
    type In = Packet;
    type Out = Frame;
    fn process(&mut self, input: Option<Packet>, out: &mut Vec<Frame>) -> Result<Status> {
        match input {
            Some(pkt) => {
                self.dec.send_packet(&pkt)?;
                while let Some(f) = self.dec.receive_frame()? {
                    out.push(f);
                }
                Ok(Status::Produced)
            }
            None => {
                // flush
                self.dec.flush()?;
                while let Some(f) = self.dec.receive_frame()? {
                    out.push(f);
                }
                Ok(Status::Eof)
            }
        }
    }
}

/// A sink that records the pts of every frame it receives.
struct FrameSink {
    tx: mpsc::Sender<i64>,
}
impl Sink for FrameSink {
    type In = Frame;
    fn consume(&mut self, item: Frame) -> Result<()> {
        let _ = self.tx.send(item.pts());
        Ok(())
    }
}

#[test]
fn full_demux_decode_sink_pipeline() {
    let tb = Rational::new(1, 30);
    let (w, h) = (8u32, 8u32);

    // Build 5 frames, encode each to a rawvideo packet (stand-in for "demux").
    let mut enc = RawVideoEncoder::new(0);
    let mut packets = Vec::new();
    for i in 0..5 {
        let mut frame = VideoFrame::alloc(PixelFormat::Gray8, w, h, 64);
        for b in frame.plane_data_mut(0).unwrap().iter_mut() {
            *b = i as u8;
        }
        frame.pts = i as i64;
        frame.time_base = tb;
        enc.send_frame(&Frame::Video(frame)).unwrap();
        packets.push(enc.receive_packet().unwrap().unwrap());
    }

    // Wire the pipeline through the executor.
    let (result_tx, result_rx) = mpsc::channel::<i64>();
    let dec: Box<dyn Decoder> = Box::new(RawVideoDecoder::new(PixelFormat::Gray8, w, h, tb));

    let (src_rx, src_join) = spawn_source(
        PacketSource {
            packets: packets.into_iter(),
        },
        DEFAULT_CAPACITY,
    );
    let (frame_rx, tr_join) = spawn_transform(DecodeStage { dec }, src_rx, DEFAULT_CAPACITY);
    let sink_join = spawn_sink(FrameSink { tx: result_tx }, frame_rx);

    src_join.join().unwrap();
    tr_join.join().unwrap();
    sink_join.join().unwrap();

    let mut pts: Vec<i64> = result_rx.try_iter().collect();
    pts.sort_unstable();
    assert_eq!(
        pts,
        vec![0, 1, 2, 3, 4],
        "all 5 frames decoded through the graph"
    );
}
