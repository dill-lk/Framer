//! Matroska / WebM element IDs we care about (values include VINT marker bits).
//!
//! These constants are self-describing by name and map 1:1 to the Matroska spec.
#![allow(missing_docs)]

// Top level
pub const EBML_HEADER: u64 = 0x1A45_DFA3;
pub const SEGMENT: u64 = 0x1853_8067;

// Segment children
pub const INFO: u64 = 0x1549_A966;
pub const TRACKS: u64 = 0x1654_AE6B;
pub const CLUSTER: u64 = 0x1F43_B675;

// Info children
pub const TIMESTAMP_SCALE: u64 = 0x2A_D7B1; // ns per tick (default 1_000_000)
pub const DURATION: u64 = 0x4489;

// Tracks children
pub const TRACK_ENTRY: u64 = 0xAE;

// TrackEntry children
pub const TRACK_NUMBER: u64 = 0xD7;
pub const TRACK_TYPE: u64 = 0x83; // 1=video 2=audio 17=subtitle
pub const CODEC_ID: u64 = 0x86;
pub const CODEC_PRIVATE: u64 = 0x63A2;
pub const VIDEO: u64 = 0xE0;
pub const AUDIO: u64 = 0xE1;

// Video children
pub const PIXEL_WIDTH: u64 = 0xB0;
pub const PIXEL_HEIGHT: u64 = 0xBA;

// Audio children
pub const SAMPLING_FREQUENCY: u64 = 0xB5;
pub const CHANNELS: u64 = 0x9F;

// Cluster children
pub const CLUSTER_TIMESTAMP: u64 = 0xE7;
pub const SIMPLE_BLOCK: u64 = 0xA3;
pub const BLOCK_GROUP: u64 = 0xA0;
pub const BLOCK: u64 = 0xA1; // inside BlockGroup
