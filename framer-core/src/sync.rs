//! A/V clock synchronization and drift correction.
//!
//! Video frames are presented relative to a *master clock* (usually the audio
//! clock). For each frame we decide: present now, wait, drop (too late), or
//! duplicate (a gap opened up). All math happens in nanoseconds in a single time
//! domain converted from each stream's `time_base`.

use framer_util::Rational;

/// What to do with a video frame given the current master clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncDecision {
    /// Present immediately.
    Present,
    /// The frame is early; wait this many nanoseconds before presenting.
    Wait(i64),
    /// The frame is too late by more than the threshold; drop it.
    Drop,
    /// A gap opened (frame far ahead of clock); duplicate the previous frame.
    Duplicate,
}

/// Clock synchronizer.
pub struct ClockSync {
    /// Current master clock position in nanoseconds.
    master_ns: i64,
    /// If a frame is later than this, drop it.
    drop_threshold_ns: i64,
    /// If a frame is earlier than the clock by more than this, suggest duplicate.
    dup_threshold_ns: i64,
}

impl ClockSync {
    /// Create a synchronizer.
    ///
    /// Typical thresholds: drop if > ~40ms late, duplicate if > ~80ms early.
    pub fn new(drop_threshold_ns: i64, dup_threshold_ns: i64) -> Self {
        ClockSync {
            master_ns: 0,
            drop_threshold_ns,
            dup_threshold_ns,
        }
    }

    /// Sensible defaults for typical playback (40ms drop, 80ms duplicate window).
    pub fn defaults() -> Self {
        ClockSync::new(40_000_000, 80_000_000)
    }

    /// Advance the master clock from an audio timestamp.
    pub fn update_master(&mut self, audio_pts: i64, audio_tb: Rational) {
        self.master_ns = to_ns(audio_pts, audio_tb);
    }

    /// Set the master clock directly in nanoseconds (e.g. an external clock).
    pub fn set_master_ns(&mut self, ns: i64) {
        self.master_ns = ns;
    }

    /// Current master clock in nanoseconds.
    pub fn master_ns(&self) -> i64 {
        self.master_ns
    }

    /// Decide what to do with a video frame at `video_pts` in `video_tb`.
    pub fn decide(&self, video_pts: i64, video_tb: Rational) -> SyncDecision {
        let frame_ns = to_ns(video_pts, video_tb);
        let diff = frame_ns - self.master_ns; // >0 => frame is ahead/early

        if diff < -self.drop_threshold_ns {
            // Frame's presentation time already passed by a lot.
            SyncDecision::Drop
        } else if diff > self.dup_threshold_ns {
            // Frame is far in the future; the clock needs filler now.
            SyncDecision::Duplicate
        } else if diff > 0 {
            SyncDecision::Wait(diff)
        } else {
            SyncDecision::Present
        }
    }
}

/// Convert a timestamp in `tb` units to nanoseconds.
fn to_ns(ts: i64, tb: Rational) -> i64 {
    // ns = ts * tb.num / tb.den * 1e9
    let ns_tb = Rational::new(1, 1_000_000_000);
    tb.rescale(ts, ns_tb)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn present_when_aligned() {
        let mut s = ClockSync::defaults();
        let tb = Rational::new(1, 1000); // ms
        s.update_master(1000, tb); // master at 1.000s
        assert_eq!(s.decide(1000, tb), SyncDecision::Present);
    }

    #[test]
    fn wait_when_early() {
        let mut s = ClockSync::defaults();
        let tb = Rational::new(1, 1000);
        s.update_master(1000, tb);
        // frame at 1.010s -> 10ms early -> wait 10_000_000 ns
        assert_eq!(s.decide(1010, tb), SyncDecision::Wait(10_000_000));
    }

    #[test]
    fn drop_when_very_late() {
        let mut s = ClockSync::defaults();
        let tb = Rational::new(1, 1000);
        s.update_master(2000, tb);
        // frame at 1.900s -> 100ms late > 40ms -> drop
        assert_eq!(s.decide(1900, tb), SyncDecision::Drop);
    }

    #[test]
    fn duplicate_when_far_ahead() {
        let mut s = ClockSync::defaults();
        let tb = Rational::new(1, 1000);
        s.update_master(1000, tb);
        // frame at 1.200s -> 200ms early > 80ms -> duplicate
        assert_eq!(s.decide(1200, tb), SyncDecision::Duplicate);
    }
}
