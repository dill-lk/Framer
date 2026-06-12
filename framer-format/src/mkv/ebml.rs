//! EBML primitives — the binary syntax under Matroska / WebM.
//!
//! EBML encodes a tree of elements, each `(id, size, payload)`. Both the element
//! **ID** and the **size** use a variable-length integer (VINT): the first byte's
//! leading-zero count gives the total length, and a marker bit is stripped.
//!
//! All reads are bounds-checked, so a malformed `.webm` returns an error rather
//! than panicking — the same safety guarantee as the MP4 parser.

use framer_util::{FramerError, Result};

use crate::reader::Reader;

/// A parsed EBML element header.
#[derive(Debug, Clone, Copy)]
pub struct Element {
    /// Element ID (with its VINT marker bits retained, as Matroska IDs are
    /// defined including those bits, e.g. `0x1A45DFA3` for EBML header).
    pub id: u64,
    /// Absolute offset where the payload begins.
    pub payload_start: usize,
    /// Absolute offset one past the payload (== file end for "unknown size").
    pub end: usize,
    /// True if the element declared an "unknown" size (all-ones VINT).
    pub unknown_size: bool,
}

impl Element {
    /// Payload length in bytes.
    pub fn len(&self) -> usize {
        self.end.saturating_sub(self.payload_start)
    }

    /// True if the payload is empty.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Read a VINT used for **element IDs**: the marker bit is *kept* (IDs are
/// canonically written with it). Returns `(value_with_marker, byte_length)`.
pub fn read_id(r: &mut Reader) -> Result<u64> {
    let first = r.u8()?;
    let len = vint_len(first)?;
    let mut value = first as u64;
    for _ in 1..len {
        value = (value << 8) | r.u8()? as u64;
    }
    Ok(value)
}

/// Read a VINT used for **sizes**: the marker bit is *stripped*. Returns the
/// data size, and whether it was the special "unknown size" form.
pub fn read_size(r: &mut Reader) -> Result<(u64, bool)> {
    let first = r.u8()?;
    let len = vint_len(first)?;
    // Clear the marker bit (the highest set bit in the first byte).
    let marker = 1u8 << (8 - len);
    let mut value = (first & (marker - 1)) as u64;
    // Track whether all value bits are 1 (unknown size).
    let mut all_ones = (first & (marker - 1)) == (marker - 1);
    for _ in 1..len {
        let b = r.u8()?;
        value = (value << 8) | b as u64;
        if b != 0xFF {
            all_ones = false;
        }
    }
    Ok((value, all_ones))
}

/// Read one full element header (id + size) and resolve its payload range.
pub fn read_element(r: &mut Reader, container_end: usize) -> Result<Element> {
    let id = read_id(r)?;
    let (size, unknown) = read_size(r)?;
    let payload_start = r.pos();
    let end = if unknown {
        container_end
    } else {
        payload_start
            .checked_add(
                usize::try_from(size)
                    .map_err(|_| FramerError::invalid_data("ebml size exceeds usize"))?,
            )
            .ok_or_else(|| FramerError::invalid_data("ebml element size overflow"))?
    };
    if end > container_end {
        return Err(FramerError::invalid_data(format!(
            "ebml element 0x{id:X} extends to {end} beyond container {container_end}"
        )));
    }
    Ok(Element {
        id,
        payload_start,
        end,
        unknown_size: unknown,
    })
}

/// Iterate child elements within `[start, end)`, invoking `f` per element.
pub fn for_each<F>(data: &[u8], start: usize, end: usize, mut f: F) -> Result<()>
where
    F: FnMut(&Element, &[u8]) -> Result<()>,
{
    let mut r = Reader::new(data);
    r.seek(start)?;
    while r.pos() < end {
        if end - r.pos() < 2 {
            break; // not enough for even a minimal id+size
        }
        let el = read_element(&mut r, end)?;
        f(&el, data)?;
        // Advance past this element; guard against zero-progress on bad data.
        if el.end <= r.pos() && !el.unknown_size {
            // empty element: continue from payload_start
            r.seek(el.payload_start)?;
            if r.pos() >= end {
                break;
            }
        }
        r.seek(el.end.min(end))?;
        if el.unknown_size {
            break; // can't reliably skip an unknown-size sibling chain here
        }
    }
    Ok(())
}

/// Read an EBML unsigned integer from a payload slice (big-endian, 1..8 bytes).
pub fn read_uint(payload: &[u8]) -> u64 {
    let mut v = 0u64;
    for &b in payload.iter().take(8) {
        v = (v << 8) | b as u64;
    }
    v
}

/// Read an EBML float (4 or 8 bytes big-endian).
pub fn read_float(payload: &[u8]) -> f64 {
    match payload.len() {
        4 => {
            let mut a = [0u8; 4];
            a.copy_from_slice(&payload[..4]);
            f32::from_be_bytes(a) as f64
        }
        8 => {
            let mut a = [0u8; 8];
            a.copy_from_slice(&payload[..8]);
            f64::from_be_bytes(a)
        }
        _ => 0.0,
    }
}

/// Read an EBML ASCII/UTF-8 string (trailing NULs trimmed).
pub fn read_string(payload: &[u8]) -> String {
    let end = payload
        .iter()
        .position(|&b| b == 0)
        .unwrap_or(payload.len());
    String::from_utf8_lossy(&payload[..end]).into_owned()
}

/// Number of bytes a VINT occupies, from its first byte (the count of leading
/// zeros + 1). Errors if the first byte is 0 (length > 8, unsupported).
fn vint_len(first: u8) -> Result<usize> {
    if first == 0 {
        return Err(FramerError::invalid_data(
            "ebml vint length > 8 unsupported",
        ));
    }
    Ok((first.leading_zeros() + 1) as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vint_lengths() {
        assert_eq!(vint_len(0x80).unwrap(), 1); // 1xxxxxxx
        assert_eq!(vint_len(0x40).unwrap(), 2); // 01xxxxxx
        assert_eq!(vint_len(0x20).unwrap(), 3);
        assert_eq!(vint_len(0x1A).unwrap(), 4); // EBML header id first byte
        assert!(vint_len(0x00).is_err());
    }

    #[test]
    fn read_size_strips_marker() {
        // 0x81 => 1-byte size, value 1
        let mut r = Reader::new(&[0x81]);
        let (v, unk) = read_size(&mut r).unwrap();
        assert_eq!(v, 1);
        assert!(!unk);

        // 0x40 0x02 => 2-byte size, value 2
        let mut r = Reader::new(&[0x40, 0x02]);
        let (v, _) = read_size(&mut r).unwrap();
        assert_eq!(v, 2);
    }

    #[test]
    fn read_size_unknown() {
        // 0xFF => 1-byte all-ones => unknown size
        let mut r = Reader::new(&[0xFF]);
        let (_, unk) = read_size(&mut r).unwrap();
        assert!(unk);
    }

    #[test]
    fn read_ebml_header_id() {
        // The EBML header element ID is 0x1A45DFA3 (4 bytes).
        let mut r = Reader::new(&[0x1A, 0x45, 0xDF, 0xA3]);
        assert_eq!(read_id(&mut r).unwrap(), 0x1A45DFA3);
    }

    #[test]
    fn uint_and_string() {
        assert_eq!(read_uint(&[0x01, 0x00]), 256);
        assert_eq!(read_string(b"webm\0\0"), "webm");
    }
}
