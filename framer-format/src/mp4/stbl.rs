//! Sample-table (`stbl`) parsing and sample geometry computation.
//!
//! The sample table is the heart of MP4 random access. From the sub-boxes we
//! reconstruct, for every sample: its file offset, size, decode time, and
//! whether it's a sync (key) sample. This is exactly what a demuxer needs to
//! turn a `trak` into a stream of `Packet`s.

use framer_util::{FramerError, Result};

use crate::reader::Reader;

/// One entry of the time-to-sample table: `count` samples each of `delta` ticks.
#[derive(Debug, Clone, Copy)]
pub struct SttsEntry {
    /// Number of consecutive samples with this delta.
    pub count: u32,
    /// Decode-time delta (in media time base units) per sample.
    pub delta: u32,
}

/// One entry of the sample-to-chunk table.
#[derive(Debug, Clone, Copy)]
pub struct StscEntry {
    /// 1-based index of the first chunk that uses this layout.
    pub first_chunk: u32,
    /// Number of samples in each such chunk.
    pub samples_per_chunk: u32,
    /// Index into the sample-description table (usually 1).
    pub sample_description_index: u32,
}

/// Raw sample-table contents (lightly parsed).
#[derive(Debug, Default)]
pub struct SampleTable {
    /// `stts` — time-to-sample.
    pub stts: Vec<SttsEntry>,
    /// `stsc` — sample-to-chunk.
    pub stsc: Vec<StscEntry>,
    /// `stsz` — per-sample sizes; if `stsz_uniform > 0`, all samples share it.
    pub stsz: Vec<u32>,
    /// Uniform sample size (0 means "use the `stsz` vector").
    pub stsz_uniform: u32,
    /// Total sample count declared by `stsz`.
    pub sample_count: u32,
    /// `stco`/`co64` — chunk file offsets.
    pub chunk_offsets: Vec<u64>,
    /// `stss` — 1-based indices of sync (key) samples; empty == all are sync.
    pub sync_samples: Vec<u32>,
}

/// A fully-resolved sample ready to be emitted as a packet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sample {
    /// Absolute byte offset of the sample in the file.
    pub offset: u64,
    /// Size in bytes.
    pub size: u32,
    /// Decode time in media time-base units.
    pub dts: u64,
    /// True if this is a sync/key sample.
    pub keyframe: bool,
}

impl SampleTable {
    /// Parse the children of an `stbl` box.
    pub fn parse(data: &[u8], start: usize, end: usize) -> Result<SampleTable> {
        let mut table = SampleTable::default();
        crate::mp4::boxes::for_each_child(data, start, end, |h, r| {
            match h.kind.bytes() {
                k if &k == b"stts" => table.stts = parse_stts(r)?,
                k if &k == b"stsc" => table.stsc = parse_stsc(r)?,
                k if &k == b"stsz" => {
                    let (uniform, sizes, count) = parse_stsz(r)?;
                    table.stsz_uniform = uniform;
                    table.stsz = sizes;
                    table.sample_count = count;
                }
                k if &k == b"stco" => table.chunk_offsets = parse_stco(r)?,
                k if &k == b"co64" => table.chunk_offsets = parse_co64(r)?,
                k if &k == b"stss" => table.sync_samples = parse_stss(r)?,
                _ => {}
            }
            Ok(())
        })?;
        Ok(table)
    }

    /// Size of sample `idx` (0-based).
    fn sample_size(&self, idx: usize) -> Result<u32> {
        if self.stsz_uniform != 0 {
            Ok(self.stsz_uniform)
        } else {
            self.stsz
                .get(idx)
                .copied()
                .ok_or_else(|| FramerError::invalid_data("stsz index out of range"))
        }
    }

    /// Total number of samples.
    pub fn total_samples(&self) -> usize {
        if self.stsz_uniform != 0 {
            self.sample_count as usize
        } else {
            self.stsz.len()
        }
    }

    /// Reconstruct the absolute offset, size, dts, and keyframe flag of every
    /// sample by walking the chunk/sample tables together.
    pub fn resolve_samples(&self) -> Result<Vec<Sample>> {
        let total = self.total_samples();
        let mut samples = Vec::with_capacity(total);

        // Precompute sync-sample lookup (1-based indices).
        let all_sync = self.sync_samples.is_empty();

        // Walk chunks using the run-length stsc table.
        if self.stsc.is_empty() || self.chunk_offsets.is_empty() {
            return Ok(samples); // nothing to do (e.g. empty track)
        }

        let mut sample_idx: usize = 0; // 0-based global sample counter
        let num_chunks = self.chunk_offsets.len();

        for (i, entry) in self.stsc.iter().enumerate() {
            let first_chunk = entry.first_chunk.max(1) as usize; // 1-based
                                                                 // The next stsc entry (if any) defines where this run ends.
            let last_chunk = if i + 1 < self.stsc.len() {
                self.stsc[i + 1].first_chunk.max(1) as usize
            } else {
                num_chunks + 1
            };

            for chunk in first_chunk..last_chunk {
                let chunk_off = *self
                    .chunk_offsets
                    .get(chunk - 1)
                    .ok_or_else(|| FramerError::invalid_data("chunk offset out of range"))?;
                let mut offset_in_chunk: u64 = 0;
                for _ in 0..entry.samples_per_chunk {
                    if sample_idx >= total {
                        break;
                    }
                    let size = self.sample_size(sample_idx)?;
                    let keyframe = all_sync
                        || self
                            .sync_samples
                            .binary_search(&((sample_idx + 1) as u32))
                            .is_ok();
                    samples.push(Sample {
                        offset: chunk_off + offset_in_chunk,
                        size,
                        dts: 0, // filled in below
                        keyframe,
                    });
                    offset_in_chunk += size as u64;
                    sample_idx += 1;
                }
            }
        }

        // Fill decode timestamps from the stts run-length table.
        let mut dts: u64 = 0;
        let mut s = 0usize;
        for entry in &self.stts {
            for _ in 0..entry.count {
                if s >= samples.len() {
                    break;
                }
                samples[s].dts = dts;
                dts += entry.delta as u64;
                s += 1;
            }
        }

        Ok(samples)
    }
}

fn parse_stts(r: &mut Reader) -> Result<Vec<SttsEntry>> {
    let (_v, _f) = r.version_flags()?;
    let count = r.u32()? as usize;
    guard_count(count, r.remaining(), 8)?;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        out.push(SttsEntry {
            count: r.u32()?,
            delta: r.u32()?,
        });
    }
    Ok(out)
}

fn parse_stsc(r: &mut Reader) -> Result<Vec<StscEntry>> {
    let (_v, _f) = r.version_flags()?;
    let count = r.u32()? as usize;
    guard_count(count, r.remaining(), 12)?;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        out.push(StscEntry {
            first_chunk: r.u32()?,
            samples_per_chunk: r.u32()?,
            sample_description_index: r.u32()?,
        });
    }
    Ok(out)
}

/// Returns `(uniform_size, per_sample_sizes, sample_count)`.
fn parse_stsz(r: &mut Reader) -> Result<(u32, Vec<u32>, u32)> {
    let (_v, _f) = r.version_flags()?;
    let uniform = r.u32()?;
    let count = r.u32()?;
    if uniform != 0 {
        return Ok((uniform, Vec::new(), count));
    }
    guard_count(count as usize, r.remaining(), 4)?;
    let mut sizes = Vec::with_capacity(count as usize);
    for _ in 0..count {
        sizes.push(r.u32()?);
    }
    Ok((0, sizes, count))
}

fn parse_stco(r: &mut Reader) -> Result<Vec<u64>> {
    let (_v, _f) = r.version_flags()?;
    let count = r.u32()? as usize;
    guard_count(count, r.remaining(), 4)?;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        out.push(r.u32()? as u64);
    }
    Ok(out)
}

fn parse_co64(r: &mut Reader) -> Result<Vec<u64>> {
    let (_v, _f) = r.version_flags()?;
    let count = r.u32()? as usize;
    guard_count(count, r.remaining(), 8)?;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        out.push(r.u64()?);
    }
    Ok(out)
}

fn parse_stss(r: &mut Reader) -> Result<Vec<u32>> {
    let (_v, _f) = r.version_flags()?;
    let count = r.u32()? as usize;
    guard_count(count, r.remaining(), 4)?;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        out.push(r.u32()?);
    }
    Ok(out)
}

/// Reject absurd entry counts that would over-allocate before we even read them.
fn guard_count(count: usize, remaining: usize, entry_bytes: usize) -> Result<()> {
    if count
        .checked_mul(entry_bytes)
        .map(|n| n > remaining)
        .unwrap_or(true)
    {
        return Err(FramerError::invalid_data(format!(
            "declared {count} entries exceed {remaining} remaining bytes"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_simple_track() {
        // 4 samples, one chunk, uniform size 100, offset 1000, every sample sync.
        let table = SampleTable {
            stts: vec![SttsEntry {
                count: 4,
                delta: 512,
            }],
            stsc: vec![StscEntry {
                first_chunk: 1,
                samples_per_chunk: 4,
                sample_description_index: 1,
            }],
            stsz: vec![],
            stsz_uniform: 100,
            sample_count: 4,
            chunk_offsets: vec![1000],
            sync_samples: vec![],
        };
        let samples = table.resolve_samples().unwrap();
        assert_eq!(samples.len(), 4);
        assert_eq!(
            samples[0],
            Sample {
                offset: 1000,
                size: 100,
                dts: 0,
                keyframe: true
            }
        );
        assert_eq!(samples[1].offset, 1100);
        assert_eq!(samples[2].offset, 1200);
        assert_eq!(samples[3].dts, 512 * 3);
    }

    #[test]
    fn keyframe_from_stss() {
        let table = SampleTable {
            stts: vec![SttsEntry { count: 3, delta: 1 }],
            stsc: vec![StscEntry {
                first_chunk: 1,
                samples_per_chunk: 3,
                sample_description_index: 1,
            }],
            stsz: vec![10, 20, 30],
            stsz_uniform: 0,
            sample_count: 3,
            chunk_offsets: vec![0],
            sync_samples: vec![1, 3], // samples 1 and 3 are keyframes
        };
        let s = table.resolve_samples().unwrap();
        assert!(s[0].keyframe);
        assert!(!s[1].keyframe);
        assert!(s[2].keyframe);
        assert_eq!(s[1].size, 20);
        assert_eq!(s[2].offset, 30); // 10+20
    }

    #[test]
    fn guard_rejects_bogus_count() {
        // stsz claiming 1 billion entries with tiny buffer must error, not OOM.
        let mut buf = Vec::new();
        buf.extend_from_slice(&[0, 0, 0, 0]); // version+flags
        buf.extend_from_slice(&0u32.to_be_bytes()); // uniform=0
        buf.extend_from_slice(&1_000_000_000u32.to_be_bytes()); // count
        let mut r = Reader::new(&buf);
        assert!(parse_stsz(&mut r).is_err());
    }
}
