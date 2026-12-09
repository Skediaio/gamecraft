//! Bytes on the wire: a writer and a reader of bytes and variable-length integers.
//!
//! An unsigned integer is written seven bits at a time, lowest first, with the high bit of a
//! byte saying that another follows (LEB128); a signed one is folded first so that small
//! magnitudes of either sign stay short (zigzag). Both are public techniques; see
//! `docs/design/networking.md`, *Sources*. A reader never indexes: every byte is asked for
//! with `get`, and a packet that ends early or says nonsense is a [`NetError`].

use crate::NetError;

/// The most bytes a 64-bit integer takes on the wire.
pub const MAX_VARINT_BYTES: u32 = 10;

/// Folds a signed integer so that -1, 1, -2, 2, ... become 1, 2, 3, 4, ...
pub fn zigzag(v: i64) -> u64 {
    ((v << 1) ^ (v >> 63)) as u64
}

/// The inverse of [`zigzag`].
pub fn unzigzag(v: u64) -> i64 {
    ((v >> 1) as i64) ^ -((v & 1) as i64)
}

/// Collects the bytes of a packet.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Writer {
    bytes: Vec<u8>,
}

impl Writer {
    /// An empty writer.
    pub fn new() -> Writer {
        Writer::default()
    }

    /// How many bytes were written.
    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    /// Whether nothing was written.
    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    /// One byte.
    pub fn u8(&mut self, v: u8) {
        self.bytes.push(v);
    }

    /// An unsigned integer, one to ten bytes.
    pub fn var_u64(&mut self, mut v: u64) {
        while v >= 0x80 {
            self.bytes.push((v & 0x7f) as u8 | 0x80);
            v >>= 7;
        }
        self.bytes.push(v as u8);
    }

    /// A signed integer, folded ([`zigzag`]).
    pub fn var_i64(&mut self, v: i64) {
        self.var_u64(zigzag(v));
    }

    /// Bytes as they are.
    pub fn raw(&mut self, bytes: &[u8]) {
        self.bytes.extend_from_slice(bytes);
    }

    /// What was written.
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// What was written, as its own vector.
    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }
}

/// Reads the bytes of a packet, in order.
#[derive(Clone, Debug)]
pub struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    /// A reader at the start of `bytes`.
    pub fn new(bytes: &'a [u8]) -> Reader<'a> {
        Reader { bytes, at: 0 }
    }

    /// How many bytes are left.
    pub fn remaining(&self) -> usize {
        self.bytes.len().saturating_sub(self.at)
    }

    /// One byte; `what` names the value for the error.
    pub fn u8(&mut self, what: &'static str) -> Result<u8, NetError> {
        let byte = *self.bytes.get(self.at).ok_or(NetError::Truncated {
            what,
            at: self.at,
            len: self.bytes.len(),
        })?;
        self.at = self.at.saturating_add(1);
        Ok(byte)
    }

    /// An unsigned integer as [`Writer::var_u64`] writes it. More than ten bytes, or bits
    /// beyond the 64th, are an error.
    pub fn var_u64(&mut self, what: &'static str) -> Result<u64, NetError> {
        let mut value = 0u64;
        for i in 0..MAX_VARINT_BYTES {
            let byte = self.u8(what)?;
            if i == MAX_VARINT_BYTES - 1 && byte > 1 {
                return Err(NetError::Malformed {
                    what,
                    detail: "an integer of more than 64 bits; the tenth byte of an integer is 0 \
                             or 1"
                        .to_string(),
                });
            }
            value |= u64::from(byte & 0x7f) << (7 * i);
            if byte & 0x80 == 0 {
                return Ok(value);
            }
        }
        Err(NetError::Malformed {
            what,
            detail: "an integer of more than ten bytes".to_string(),
        })
    }

    /// A signed integer as [`Writer::var_i64`] writes it.
    pub fn var_i64(&mut self, what: &'static str) -> Result<i64, NetError> {
        Ok(unzigzag(self.var_u64(what)?))
    }

    /// A count that must not be above `max`, nor above the bytes that are left (every counted
    /// thing takes at least one byte): what sizes an allocation is never the sender's word alone.
    pub fn count(&mut self, what: &'static str, max: usize) -> Result<usize, NetError> {
        let stated = self.var_u64(what)?;
        let count = usize::try_from(stated).unwrap_or(usize::MAX);
        if count > max {
            return Err(NetError::TooLarge {
                what,
                size: count,
                max,
            });
        }
        if count > self.remaining() {
            return Err(NetError::Truncated {
                what,
                at: self.bytes.len(),
                len: self.bytes.len(),
            });
        }
        Ok(count)
    }

    /// The next `n` bytes.
    pub fn take(&mut self, n: usize, what: &'static str) -> Result<&'a [u8], NetError> {
        let truncated = NetError::Truncated {
            what,
            at: self.bytes.len(),
            len: self.bytes.len(),
        };
        let end = self.at.checked_add(n).ok_or(truncated.clone())?;
        let slice = self.bytes.get(self.at..end).ok_or(truncated)?;
        self.at = end;
        Ok(slice)
    }

    /// The packet must end here: bytes left over are an error.
    pub fn finish(&self, what: &'static str) -> Result<(), NetError> {
        if self.remaining() == 0 {
            return Ok(());
        }
        Err(NetError::Malformed {
            what,
            detail: format!(
                "{} bytes follow the end of the packet; a packet is exactly its fields",
                self.remaining()
            ),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integers_come_back_as_they_went() {
        let values = [
            0u64,
            1,
            127,
            128,
            300,
            16_383,
            16_384,
            u64::from(u32::MAX),
            u64::MAX - 1,
            u64::MAX,
        ];
        let mut w = Writer::new();
        for v in values {
            w.var_u64(v);
        }
        let signed = [0i64, -1, 1, -64, 64, i64::MIN, i64::MAX];
        for v in signed {
            w.var_i64(v);
        }
        let bytes = w.into_bytes();
        let mut r = Reader::new(&bytes);
        for v in values {
            assert_eq!(r.var_u64("value").unwrap(), v);
        }
        for v in signed {
            assert_eq!(r.var_i64("value").unwrap(), v);
        }
        r.finish("packet").unwrap();
    }

    #[test]
    fn small_magnitudes_are_one_byte() {
        for v in [-64i64, -1, 0, 1, 63] {
            let mut w = Writer::new();
            w.var_i64(v);
            assert_eq!(w.len(), 1, "{v}");
        }
        let mut w = Writer::new();
        w.var_i64(64);
        assert_eq!(w.len(), 2);
    }

    #[test]
    fn a_cut_integer_is_an_error() {
        let mut w = Writer::new();
        w.var_u64(u64::MAX);
        let bytes = w.into_bytes();
        assert_eq!(bytes.len(), 10);
        for cut in 0..bytes.len() {
            let mut r = Reader::new(&bytes[..cut]);
            assert!(
                matches!(r.var_u64("value"), Err(NetError::Truncated { .. })),
                "cut at {cut}"
            );
        }
    }

    #[test]
    fn an_integer_of_more_than_64_bits_is_an_error() {
        let eleven = [0xffu8; 11];
        let mut r = Reader::new(&eleven);
        assert!(matches!(
            r.var_u64("value"),
            Err(NetError::Malformed { .. })
        ));
        // Ten bytes whose last carries a second bit: 65 bits.
        let mut ten = [0xffu8; 10];
        ten[9] = 0x02;
        let mut r = Reader::new(&ten);
        assert!(matches!(
            r.var_u64("value"),
            Err(NetError::Malformed { .. })
        ));
    }

    #[test]
    fn a_count_is_capped_by_its_maximum_and_by_the_bytes_left() {
        let mut w = Writer::new();
        w.var_u64(1 << 60);
        let bytes = w.into_bytes();
        assert!(matches!(
            Reader::new(&bytes).count("records", 4096),
            Err(NetError::TooLarge { .. })
        ));
        let mut w = Writer::new();
        w.var_u64(100);
        w.raw(&[0; 5]);
        let bytes = w.into_bytes();
        assert!(matches!(
            Reader::new(&bytes).count("records", 4096),
            Err(NetError::Truncated { .. })
        ));
        let mut w = Writer::new();
        w.var_u64(5);
        w.raw(&[0; 5]);
        let bytes = w.into_bytes();
        assert_eq!(Reader::new(&bytes).count("records", 4096).unwrap(), 5);
    }

    #[test]
    fn bytes_left_over_are_an_error() {
        let bytes = [1u8, 2];
        let mut r = Reader::new(&bytes);
        r.u8("first").unwrap();
        assert!(matches!(
            r.finish("packet"),
            Err(NetError::Malformed { .. })
        ));
        assert!(matches!(
            r.take(2, "payload"),
            Err(NetError::Truncated { .. })
        ));
        assert_eq!(r.take(1, "payload").unwrap(), &[2]);
        r.finish("packet").unwrap();
    }
}
