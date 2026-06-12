//! Integration test: write a real .mp4 to disk, read it back, demux it.

use std::fs;

use framer_format::mp4::test_fixture::build_minimal_mp4;
use framer_format::{Demuxer, MediaKind, Mp4Demuxer};

#[test]
fn demux_a_real_file_on_disk() {
    let dir = std::env::temp_dir();
    let path = dir.join("framer_sample.mp4");

    // Write a genuine MP4 file.
    let bytes = build_minimal_mp4();
    fs::write(&path, &bytes).expect("write sample mp4");

    // Read it back from disk and demux.
    let data = fs::read(&path).expect("read sample mp4");
    let mut dem = Mp4Demuxer::open(data).expect("open mp4");

    assert_eq!(dem.streams().len(), 1);
    assert_eq!(dem.streams()[0].kind, MediaKind::Video);

    let mut total_payload = 0usize;
    let mut n = 0;
    while let Some(pkt) = dem.next_packet().expect("packet") {
        total_payload += pkt.len();
        n += 1;
    }
    assert_eq!(n, 3);
    assert_eq!(total_payload, 4 + 5 + 6); // our three sample sizes

    let _ = fs::remove_file(&path);
}
