//! # framer-core
//!
//! The FRAMER pipeline core (Phase 1 of the roadmap):
//!
//! - [`frame`] — zero-copy [`VideoFrame`]/[`AudioFrame`] with shared, strided
//!   plane storage and copy-on-write.
//! - [`packet`] — compressed [`Packet`]s with reference-counted payloads.
//! - [`pool`] — [`BufferPool`] that recycles allocations off the hot path.
//! - [`graph`] — [`Source`]/[`Transform`]/[`Sink`] node traits and a bounded,
//!   backpressured, worker-thread executor with correct EOF flush semantics.
//! - [`sync`] — [`ClockSync`] for A/V drift correction.
//!
//! Everything builds on [`framer_util`].

#![warn(missing_docs)]

pub mod frame;
pub mod graph;
pub mod packet;
pub mod pool;
pub mod sync;

pub use frame::{AudioFrame, Frame, Plane, VideoFrame};
pub use graph::{
    spawn_sink, spawn_source, spawn_transform, JoinResult, Msg, Sink, Source, Status, Transform,
    DEFAULT_CAPACITY,
};
pub use packet::Packet;
pub use pool::BufferPool;
pub use sync::{ClockSync, SyncDecision};

// Re-export the foundational crate so downstream code can use one import root.
pub use framer_util;
