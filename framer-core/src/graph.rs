//! Pipeline graph: nodes connected by bounded channels, run on worker threads.
//!
//! Design goals (from the blueprint):
//! - **Backpressure** — edges are *bounded* channels, so a slow encoder throttles
//!   a fast decoder instead of OOMing.
//! - **Concurrency** — each node runs on its own thread.
//! - **EOF correctness** — end-of-stream is an explicit sentinel propagated and
//!   *drained* through every stage (decoders/encoders must flush their buffers).
//!
//! This module provides the linear-pipeline executor (Source → Transform* →
//! Sink). A general DAG is a future extension; a linear chain covers the v0.1
//! vertical slice (demux → decode → filter → encode → mux).

use std::thread;

use crossbeam_channel::{bounded, Receiver};
use framer_util::{FramerError, Result};

/// A message traveling along an edge between two nodes.
#[derive(Debug)]
pub enum Msg<T> {
    /// A unit of work.
    Item(T),
    /// End of stream sentinel; nodes should flush and forward it once.
    Eof,
}

/// The result of one `process` call.
#[derive(Debug, PartialEq, Eq)]
pub enum Status {
    /// Produced output and may have more.
    Produced,
    /// Needs more input before it can produce.
    NeedInput,
    /// Fully drained; no more output will ever come.
    Eof,
}

/// A source node produces items until it returns [`Status::Eof`].
pub trait Source: Send {
    /// The item type this source emits.
    type Out: Send + 'static;
    /// Produce the next item, or signal EOF.
    fn next(&mut self) -> Result<Option<Self::Out>>;
}

/// A transform consumes input items and produces output items.
///
/// On input `None` (upstream EOF) the transform must *flush* any buffered output
/// — this is how trailing decoder/encoder frames are not lost.
pub trait Transform: Send {
    /// Input item type.
    type In: Send + 'static;
    /// Output item type.
    type Out: Send + 'static;
    /// Feed one input (`None` == upstream EOF / flush request) and drain output
    /// into `out`. Return `Status::Eof` once fully flushed after EOF.
    fn process(&mut self, input: Option<Self::In>, out: &mut Vec<Self::Out>) -> Result<Status>;
}

/// A sink consumes items until EOF.
pub trait Sink: Send {
    /// Input item type.
    type In: Send + 'static;
    /// Consume one item.
    fn consume(&mut self, item: Self::In) -> Result<()>;
    /// Called once after EOF to finalize (e.g. write the MP4 moov box).
    fn finish(&mut self) -> Result<()> {
        Ok(())
    }
}

/// Spawn a source onto a worker thread, returning the receiving end of its
/// bounded output channel and a join handle carrying its final result.
pub fn spawn_source<S>(mut src: S, capacity: usize) -> (Receiver<Msg<S::Out>>, JoinResult)
where
    S: Source + 'static,
{
    let (tx, rx) = bounded::<Msg<S::Out>>(capacity);
    let handle = thread::spawn(move || -> Result<()> {
        loop {
            match src.next()? {
                Some(item) => {
                    if tx.send(Msg::Item(item)).is_err() {
                        break; // downstream gone
                    }
                }
                None => {
                    let _ = tx.send(Msg::Eof);
                    break;
                }
            }
        }
        Ok(())
    });
    (rx, JoinResult(handle))
}

/// Spawn a transform that reads from `rx` and writes to a new bounded channel.
pub fn spawn_transform<T>(
    mut tr: T,
    rx: Receiver<Msg<T::In>>,
    capacity: usize,
) -> (Receiver<Msg<T::Out>>, JoinResult)
where
    T: Transform + 'static,
{
    let (tx, out_rx) = bounded::<Msg<T::Out>>(capacity);
    let handle = thread::spawn(move || -> Result<()> {
        let mut scratch: Vec<T::Out> = Vec::new();
        loop {
            let mut input = match rx.recv() {
                Ok(Msg::Item(it)) => Some(it),
                Ok(Msg::Eof) => None,
                Err(_) => None, // upstream dropped: treat as EOF
            };
            let is_flush = input.is_none();

            // Normal path: feed the single input once.
            // Flush path: feed `None` repeatedly until the transform reports Eof,
            // draining any buffered/trailing output (decoder/encoder flush).
            loop {
                scratch.clear();
                let status = tr.process(input.take(), &mut scratch)?;
                for item in scratch.drain(..) {
                    if tx.send(Msg::Item(item)).is_err() {
                        return Ok(());
                    }
                }
                if !is_flush {
                    break;
                }
                if status == Status::Eof {
                    break;
                }
                // keep draining on flush
            }

            if is_flush {
                let _ = tx.send(Msg::Eof);
                break;
            }
        }
        Ok(())
    });
    (out_rx, JoinResult(handle))
}

/// Spawn a sink that drains `rx` to completion.
pub fn spawn_sink<S>(mut sink: S, rx: Receiver<Msg<S::In>>) -> JoinResult
where
    S: Sink + 'static,
{
    let handle = thread::spawn(move || -> Result<()> {
        loop {
            match rx.recv() {
                Ok(Msg::Item(it)) => sink.consume(it)?,
                Ok(Msg::Eof) | Err(_) => {
                    sink.finish()?;
                    break;
                }
            }
        }
        Ok(())
    });
    JoinResult(handle)
}

/// A join handle for a spawned node worker.
pub struct JoinResult(thread::JoinHandle<Result<()>>);

impl JoinResult {
    /// Wait for the worker to finish and surface its result.
    pub fn join(self) -> Result<()> {
        match self.0.join() {
            Ok(r) => r,
            Err(_) => Err(FramerError::Internal("worker thread panicked".into())),
        }
    }
}

/// Default channel depth for edges; small enough to bound memory, large enough
/// to keep pipelines busy.
pub const DEFAULT_CAPACITY: usize = 16;

#[cfg(test)]
mod tests {
    use super::*;
    use crossbeam_channel::Sender;

    struct Counter {
        n: u32,
        max: u32,
    }
    impl Source for Counter {
        type Out = u32;
        fn next(&mut self) -> Result<Option<u32>> {
            if self.n < self.max {
                self.n += 1;
                Ok(Some(self.n))
            } else {
                Ok(None)
            }
        }
    }

    // Doubles each value, and on flush emits one extra "sentinel" (999) to prove
    // trailing/flush output is delivered.
    struct DoublerWithFlush {
        flushed: bool,
    }
    impl Transform for DoublerWithFlush {
        type In = u32;
        type Out = u32;
        fn process(&mut self, input: Option<u32>, out: &mut Vec<u32>) -> Result<Status> {
            match input {
                Some(v) => {
                    out.push(v * 2);
                    Ok(Status::Produced)
                }
                None => {
                    if !self.flushed {
                        self.flushed = true;
                        out.push(999);
                        Ok(Status::Produced) // ask to be called again during flush
                    } else {
                        Ok(Status::Eof)
                    }
                }
            }
        }
    }

    struct Collector {
        sink_tx: Sender<u32>,
    }
    impl Sink for Collector {
        type In = u32;
        fn consume(&mut self, item: u32) -> Result<()> {
            let _ = self.sink_tx.send(item);
            Ok(())
        }
    }

    #[test]
    fn linear_pipeline_runs_and_flushes() {
        let (result_tx, result_rx) = bounded::<u32>(256);

        let (src_rx, src_join) = spawn_source(Counter { n: 0, max: 5 }, DEFAULT_CAPACITY);
        let (tr_rx, tr_join) = spawn_transform(
            DoublerWithFlush { flushed: false },
            src_rx,
            DEFAULT_CAPACITY,
        );
        let sink_join = spawn_sink(Collector { sink_tx: result_tx }, tr_rx);

        src_join.join().unwrap();
        tr_join.join().unwrap();
        sink_join.join().unwrap();

        let mut got: Vec<u32> = result_rx.try_iter().collect();
        got.sort_unstable();
        // 1..5 doubled = 2,4,6,8,10, plus the flush sentinel 999
        assert_eq!(got, vec![2, 4, 6, 8, 10, 999]);
    }
}
