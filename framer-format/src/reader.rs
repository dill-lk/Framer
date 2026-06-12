//! A bounds-checked, big-endian byte cursor.
//!
//! ISO-BMFF (MP4) is entirely big-endian. Every read is bounds-checked and
//! returns [`FramerError::InvalidData`] on truncation, so a malformed file can
//! never cause a panic or out-of-bounds read — this is the headline safety win
//! over the C parser.

use framer_util::{FramerError, Result};

/// A read cursor over an immutable byte slice.
#[derive(Clone)]
pub struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    /// Wrap a byte slice.
    pub fn new(data: &'a [u8]) -> Self {
        Reader { data, pos: 0 }
    }

    /// Current absolute position.
    pub fn pos(&self) -> usize {
        self.pos
    }

    /// Total length of the underlying slice.
    pub fn len(&self) -> usize {
        self.data.len()
    }

    /// True if there is nothing left to read.
    pub fn is_empty(&self) -> bool {
        self.pos >= self.data.len()
    }

    /// Bytes remaining from the current position.
    pub fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }

    /// Move the cursor to an absolute offset.
    pub fn seek(&mut self, pos: usize) -> Result<()> {
        if pos > self.data.len() {
            return Err(FramerError::invalid_data(format!(
                "seek to {pos} beyond len {}",
                self.data.len()
            )));
        }
        self.pos = pos;
        Ok(())
    }

    /// Advance the cursor by `n` bytes.
    pub fn skip(&mut self, n: usize) -> Result<()> {
        self.seek(
            self.pos
                .checked_add(n)
                .ok_or_else(|| FramerError::invalid_data("skip overflow"))?,
        )
    }

    /// Borrow the next `n` bytes and advance.
    pub fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self
            .pos
            .checked_add(n)
            .ok_or_else(|| FramerError::invalid_data("read overflow"))?;
        let slice = self
            .data
            .get(self.pos..end)
            .ok_or_else(|| FramerError::invalid_data("unexpected end of data"))?;
        self.pos = end;
        Ok(slice)
    }

    /// Read one byte.
    pub fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }

    /// Read a big-endian u16.
    pub fn u16(&mut self) -> Result<u16> {
        let b = self.take(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }

    /// Read a big-endian u24 (returned as u32).
    pub fn u24(&mut self) -> Result<u32> {
        let b = self.take(3)?;
        Ok(u32::from_be_bytes([0, b[0], b[1], b[2]]))
    }

    /// Read a big-endian u32.
    pub fn u32(&mut self) -> Result<u32> {
        let b = self.take(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// Read a little-endian u16 (RIFF/WAV).
    pub fn u16_le(&mut self) -> Result<u16> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    /// Read a little-endian u32 (RIFF/WAV).
    pub fn u32_le(&mut self) -> Result<u32> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// Read a big-endian u64.
    pub fn u64(&mut self) -> Result<u64> {
        let b = self.take(8)?;
        let mut a = [0u8; 8];
        a.copy_from_slice(b);
        Ok(u64::from_be_bytes(a))
    }

    /// Read a big-endian i32.
    pub fn i32(&mut self) -> Result<i32> {
        Ok(self.u32()? as i32)
    }

    /// Read a 4-byte "fourcc" tag as a [`FourCc`].
    pub fn fourcc(&mut self) -> Result<FourCc> {
        let b = self.take(4)?;
        Ok(FourCc([b[0], b[1], b[2], b[3]]))
    }

    /// Read a box's version (1 byte) and flags (3 bytes) — the "full box" header.
    pub fn version_flags(&mut self) -> Result<(u8, u32)> {
        let version = self.u8()?;
        let flags = self.u24()?;
        Ok((version, flags))
    }
}

/// A four-character code (box type, codec id, handler, etc.).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct FourCc(pub [u8; 4]);

impl FourCc {
    /// Build from a 4-byte ASCII literal.
    pub const fn new(s: &[u8; 4]) -> Self {
        FourCc([s[0], s[1], s[2], s[3]])
    }

    /// The raw bytes.
    pub fn bytes(self) -> [u8; 4] {
        self.0
    }
}

impl PartialEq<&[u8; 4]> for FourCc {
    fn eq(&self, other: &&[u8; 4]) -> bool {
        &self.0 == *other
    }
}

impl std::fmt::Debug for FourCc {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Print as ASCII when printable, else as hex.
        if self.0.iter().all(|&c| c.is_ascii_graphic() || c == b' ') {
            write!(f, "'{}'", String::from_utf8_lossy(&self.0))
        } else {
            write!(f, "{:02x?}", self.0)
        }
    }
}

impl std::fmt::Display for FourCc {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", String::from_utf8_lossy(&self.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_big_endian() {
        let data = [0x00, 0x01, 0x02, 0x03, 0x04, 0x05];
        let mut r = Reader::new(&data);
        assert_eq!(r.u16().unwrap(), 0x0001);
        assert_eq!(r.u8().unwrap(), 0x02);
        assert_eq!(r.u24().unwrap(), 0x030405);
        assert!(r.is_empty());
    }

    #[test]
    fn truncation_errors_not_panics() {
        let data = [0x00, 0x01];
        let mut r = Reader::new(&data);
        assert!(r.u32().is_err()); // needs 4 bytes, only 2 present
                                   // cursor unmoved on failure
        assert_eq!(r.pos(), 0);
    }

    #[test]
    fn fourcc_roundtrip() {
        let mut r = Reader::new(b"ftypmoov");
        let a = r.fourcc().unwrap();
        assert_eq!(a, b"ftyp");
        assert_eq!(format!("{a:?}"), "'ftyp'");
        let b = r.fourcc().unwrap();
        assert_eq!(b, b"moov");
    }

    #[test]
    fn seek_bounds() {
        let mut r = Reader::new(&[0u8; 4]);
        assert!(r.seek(4).is_ok());
        assert!(r.seek(5).is_err());
    }
}
