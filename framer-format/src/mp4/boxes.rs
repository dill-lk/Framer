//! ISO-BMFF box header parsing.
//!
//! Every box is: `size:u32, type:fourcc, [largesize:u64 if size==1], payload`.
//! `size == 0` means the box runs to the end of the file. We resolve all of
//! these into an absolute payload range so traversal is uniform.

use framer_util::{FramerError, Result};

use crate::reader::{FourCc, Reader};

/// A parsed box header with its resolved payload location.
#[derive(Debug, Clone, Copy)]
pub struct BoxHeader {
    /// The four-character box type, e.g. `moov`.
    pub kind: FourCc,
    /// Absolute offset where the box (its size field) begins.
    pub start: usize,
    /// Absolute offset where the payload begins (after size/type/largesize).
    pub payload_start: usize,
    /// Absolute offset one past the end of the box.
    pub end: usize,
}

impl BoxHeader {
    /// Payload length in bytes.
    pub fn payload_len(&self) -> usize {
        self.end.saturating_sub(self.payload_start)
    }
}

/// Read one box header at the reader's current position. The reader is left
/// positioned at the box payload start.
pub fn read_header(r: &mut Reader, container_end: usize) -> Result<BoxHeader> {
    let start = r.pos();
    let size32 = r.u32()? as u64;
    let kind = r.fourcc()?;

    let (payload_start, end) = match size32 {
        // 64-bit extended size.
        1 => {
            let largesize = r.u64()?;
            let payload_start = r.pos();
            let end = start
                .checked_add(usize_from_u64(largesize)?)
                .ok_or_else(|| FramerError::invalid_data("box size overflow"))?;
            (payload_start, end)
        }
        // Runs to the end of the enclosing container.
        0 => (r.pos(), container_end),
        // Normal 32-bit size.
        n => {
            let payload_start = r.pos();
            let end = start
                .checked_add(usize_from_u64(n)?)
                .ok_or_else(|| FramerError::invalid_data("box size overflow"))?;
            (payload_start, end)
        }
    };

    if end > container_end || end < payload_start {
        return Err(FramerError::invalid_data(format!(
            "box {kind:?} extends to {end} beyond container {container_end}"
        )));
    }

    Ok(BoxHeader {
        kind,
        start,
        payload_start,
        end,
    })
}

/// Iterate the child boxes inside `[start, end)`, calling `f` for each header.
///
/// `f` receives the header and a fresh sub-reader scoped to that box's payload.
/// Unknown boxes are simply skipped, mirroring how robust demuxers tolerate new
/// box types.
pub fn for_each_child<F>(data: &[u8], start: usize, end: usize, mut f: F) -> Result<()>
where
    F: FnMut(&BoxHeader, &mut Reader) -> Result<()>,
{
    let mut r = Reader::new(data);
    r.seek(start)?;
    while r.pos() < end {
        // Need at least 8 bytes for a minimal header.
        if end - r.pos() < 8 {
            break;
        }
        let header = read_header(&mut r, end)?;
        let mut payload = Reader::new(data);
        payload.seek(header.payload_start)?;
        // Restrict by only reading up to end; the callee must respect payload_len.
        f(&header, &mut payload)?;
        // Advance to the next sibling regardless of how much the callee read.
        r.seek(header.end)?;
    }
    Ok(())
}

fn usize_from_u64(v: u64) -> Result<usize> {
    usize::try_from(v).map_err(|_| FramerError::invalid_data("size exceeds usize"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn be32(n: u32) -> [u8; 4] {
        n.to_be_bytes()
    }

    #[test]
    fn parse_simple_box() {
        // size=16, type='ftyp', 8 bytes payload
        let mut data = Vec::new();
        data.extend_from_slice(&be32(16));
        data.extend_from_slice(b"ftyp");
        data.extend_from_slice(&[0xAA; 8]);

        let mut r = Reader::new(&data);
        let h = read_header(&mut r, data.len()).unwrap();
        assert_eq!(h.kind, b"ftyp");
        assert_eq!(h.payload_start, 8);
        assert_eq!(h.end, 16);
        assert_eq!(h.payload_len(), 8);
    }

    #[test]
    fn iterate_children() {
        let mut data = Vec::new();
        for tag in [b"aaaa", b"bbbb"] {
            data.extend_from_slice(&be32(12));
            data.extend_from_slice(tag);
            data.extend_from_slice(&[0; 4]);
        }
        let mut seen = Vec::new();
        for_each_child(&data, 0, data.len(), |h, _| {
            seen.push(h.kind.bytes());
            Ok(())
        })
        .unwrap();
        assert_eq!(seen, vec![*b"aaaa", *b"bbbb"]);
    }

    #[test]
    fn rejects_oversized_box() {
        let mut data = Vec::new();
        data.extend_from_slice(&be32(999)); // claims 999 bytes
        data.extend_from_slice(b"ftyp");
        data.extend_from_slice(&[0; 4]);
        let mut r = Reader::new(&data);
        assert!(read_header(&mut r, data.len()).is_err());
    }
}
