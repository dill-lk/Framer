//! Matroska / WebM (EBML) container support.

pub mod demuxer;
pub mod ebml;
pub mod ids;
pub mod test_fixture;

pub use demuxer::MkvDemuxer;
