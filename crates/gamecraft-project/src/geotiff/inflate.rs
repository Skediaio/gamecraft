//! DEFLATE (RFC 1951) in a zlib wrapper (RFC 1950), decoded from the specifications alone
//! into a buffer of exactly the size the caller expects, with the stream's Adler-32 checked.
//! No code length, distance or block length is trusted.

/// The longest Huffman code.
const MAX_BITS: usize = 15;
/// Length codes 257 to 285: the base length and the extra bits.
const LENGTH_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LENGTH_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
/// Distance codes 0 to 29: the base distance and the extra bits.
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];
/// The order in which the code lengths of the code-length alphabet come.
const CLEN_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

/// The bytes the zlib stream `data` holds: exactly `expected`, or an error that says what is
/// wrong. The sentences continue "the GeoTIFF's strip N (Deflate) ...".
pub(crate) fn zlib(data: &[u8], expected: usize) -> Result<Vec<u8>, String> {
    let header = data.get(..2).ok_or("is cut short before its zlib header")?;
    let (Some(&cmf), Some(&flg)) = (header.first(), header.get(1)) else {
        return Err("is cut short before its zlib header".into());
    };
    if cmf & 0x0f != 8 {
        return Err(format!(
            "is not a zlib stream: its compression method is {}, not 8",
            cmf & 0x0f
        ));
    }
    if cmf >> 4 > 7 {
        return Err("is not a zlib stream: it claims a window wider than 32 KiB".into());
    }
    if (u16::from(cmf) << 8 | u16::from(flg)) % 31 != 0 {
        return Err("is not a zlib stream: the check bits of its header do not match".into());
    }
    if flg & 0x20 != 0 {
        return Err("is not a zlib stream a strip can hold: it needs a preset dictionary".into());
    }
    let body = data.get(2..).ok_or("is cut short before its blocks")?;
    let mut out = Vec::with_capacity(expected.min(16 << 20));
    let mut bits = Bits {
        data: body,
        at: 0,
        held: 0,
        count: 0,
    };
    inflate(&mut bits, &mut out, expected)?;
    // Whole unread bytes are still in `held`; the stream ends at the next byte boundary.
    let end = bits.at - (bits.count / 8) as usize;
    let tail = body.get(end..).ok_or("ends without its checksum")?;
    let sum: [u8; 4] = tail
        .get(..4)
        .ok_or("ends without its checksum (Adler-32)")?
        .try_into()
        .map_err(|_| "ends without its checksum (Adler-32)".to_string())?;
    let want = u32::from_be_bytes(sum);
    let got = adler32(&out);
    if want != got {
        return Err(format!(
            "is corrupt: its Adler-32 checksum is {want}, not {got}"
        ));
    }
    Ok(out)
}

/// A reader of bits, least significant bit first.
struct Bits<'a> {
    data: &'a [u8],
    at: usize,
    held: u32,
    count: u32,
}

impl Bits<'_> {
    /// The next `n` bits (at most 16).
    fn take(&mut self, n: u32) -> Result<u32, String> {
        while self.count < n {
            let Some(&byte) = self.data.get(self.at) else {
                return Err("is cut short inside its Deflate blocks".into());
            };
            self.at += 1;
            self.held |= u32::from(byte) << self.count;
            self.count += 8;
        }
        let value = self.held & ((1 << n) - 1);
        self.held >>= n;
        self.count -= n;
        Ok(value)
    }

    /// Drops the bits of the byte being read, up to its end.
    fn align(&mut self) {
        let drop = self.count % 8;
        self.held >>= drop;
        self.count -= drop;
    }
}

/// A canonical Huffman code (RFC 1951, section 3.2.2): per length the number of codes, and
/// the symbols in the order the codes count them.
struct Huffman {
    count: [u16; MAX_BITS + 1],
    symbol: Vec<u16>,
    /// Complete, or the one exception the format allows: a single code of one bit.
    sound: bool,
}

impl Huffman {
    /// The code of `lengths` (a length of 0: the symbol is not used). An over-subscribed set
    /// of lengths is an error.
    fn new(lengths: &[u8]) -> Result<Huffman, String> {
        let mut count = [0u16; MAX_BITS + 1];
        for &length in lengths {
            if usize::from(length) > MAX_BITS {
                return Err("holds a Huffman code longer than 15 bits".into());
            }
            if let Some(slot) = count.get_mut(usize::from(length)) {
                *slot += 1;
            }
        }
        // Kraft's sum, counted as codes left at every length.
        let mut left = 1i32;
        let mut used = 0usize;
        for len in 1..=MAX_BITS {
            let codes = i32::from(count.get(len).copied().unwrap_or(0));
            used += codes as usize;
            left = (left << 1) - codes;
            if left < 0 {
                return Err("holds an over-subscribed Huffman code".into());
            }
        }
        let mut offsets = [0u16; MAX_BITS + 2];
        for len in 1..=MAX_BITS {
            let at = usize::from(offsets.get(len).copied().unwrap_or(0))
                + usize::from(count.get(len).copied().unwrap_or(0));
            if let Some(slot) = offsets.get_mut(len + 1) {
                *slot = at as u16;
            }
        }
        let mut symbol = vec![0u16; lengths.len()];
        for (symbol_of, &length) in lengths.iter().enumerate() {
            if length == 0 {
                continue;
            }
            let first = offsets
                .get_mut(usize::from(length))
                .ok_or("a Huffman code is broken")?;
            if let Some(slot) = symbol.get_mut(usize::from(*first)) {
                *slot = symbol_of as u16;
            }
            *first += 1;
        }
        // Complete (nothing left), or every length 0 but one of a single bit.
        let sound = left == 0 || (used == 1 && count.get(1).copied().unwrap_or(0) == 1);
        Ok(Huffman {
            count,
            symbol,
            sound,
        })
    }

    /// The code, when the format allows it as it is.
    fn usable(self, what: &str) -> Result<Huffman, String> {
        if self.sound {
            Ok(self)
        } else {
            Err(format!("holds an incomplete {what} code"))
        }
    }

    /// The next symbol: bit by bit, counting the codes of every length.
    fn decode(&self, bits: &mut Bits) -> Result<u16, String> {
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for len in 1..=MAX_BITS {
            code |= bits.take(1)? as i32;
            let count = i32::from(self.count.get(len).copied().unwrap_or(0));
            if code - first < count {
                return self
                    .symbol
                    .get((index + code - first) as usize)
                    .copied()
                    .ok_or_else(|| "holds a Huffman code that is not in its table".to_string());
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err("holds a Huffman code longer than 15 bits".into())
    }
}

fn inflate(bits: &mut Bits, out: &mut Vec<u8>, cap: usize) -> Result<(), String> {
    loop {
        let last = bits.take(1)? == 1;
        match bits.take(2)? {
            0 => stored(bits, out, cap)?,
            1 => {
                let (lit, dist) = fixed()?;
                codes(bits, out, cap, &lit, &dist)?;
            }
            2 => {
                let (lit, dist) = dynamic(bits)?;
                codes(bits, out, cap, &lit, &dist)?;
            }
            _ => return Err("holds a block of type 3, which the format reserves".into()),
        }
        if last {
            return Ok(());
        }
    }
}

fn more(cap: usize) -> String {
    format!("holds more than the {cap} bytes its shape says")
}

/// A stored block: byte-aligned, LEN and its complement, then LEN bytes as they are.
fn stored(bits: &mut Bits, out: &mut Vec<u8>, cap: usize) -> Result<(), String> {
    bits.align();
    let len = bits.take(16)?;
    let complement = bits.take(16)?;
    if len ^ 0xffff != complement {
        return Err("holds a stored block whose two lengths disagree".into());
    }
    let end = bits.at + len as usize;
    let block = bits
        .data
        .get(bits.at..end)
        .ok_or("is cut short inside a stored block")?;
    if out.len() + block.len() > cap {
        return Err(more(cap));
    }
    out.extend_from_slice(block);
    bits.at = end;
    Ok(())
}

/// The fixed codes of RFC 1951, section 3.2.6. The distance code counts 32 five-bit codes,
/// two more than the format uses: a decoder that meets one says so.
fn fixed() -> Result<(Huffman, Huffman), String> {
    let mut lengths = vec![0u8; 288];
    for (symbols, length) in [
        (0..144usize, 8u8),
        (144..256, 9),
        (256..280, 7),
        (280..288, 8),
    ] {
        for slot in lengths.iter_mut().take(symbols.end).skip(symbols.start) {
            *slot = length;
        }
    }
    Ok((
        Huffman::new(&lengths)?.usable("fixed literal/length")?,
        Huffman::new(&[5u8; 32])?.usable("fixed distance")?,
    ))
}

/// The codes a block announces for itself (RFC 1951, section 3.2.7).
fn dynamic(bits: &mut Bits) -> Result<(Huffman, Huffman), String> {
    let hlit = bits.take(5)? as usize + 257;
    let hdist = bits.take(5)? as usize + 1;
    let hclen = bits.take(4)? as usize + 4;
    if hlit > 286 || hdist > 30 {
        return Err(format!(
            "holds a block header with {hlit} literal codes and {hdist} distance codes, more \
             than the format has"
        ));
    }
    let mut clen = [0u8; 19];
    for &symbol in CLEN_ORDER.iter().take(hclen) {
        if let Some(slot) = clen.get_mut(symbol) {
            *slot = bits.take(3)? as u8;
        }
    }
    let lengths_of_lengths = Huffman::new(&clen)?.usable("code-length")?;
    let mut lengths = vec![0u8; hlit + hdist];
    let mut i = 0usize;
    while i < lengths.len() {
        let symbol = lengths_of_lengths.decode(bits)?;
        let repeat = |bits: &mut Bits, base: usize, extra: u32| -> Result<usize, String> {
            Ok(base + bits.take(extra)? as usize)
        };
        match symbol {
            0..=15 => {
                if let Some(slot) = lengths.get_mut(i) {
                    *slot = symbol as u8;
                }
                i += 1;
            }
            16 => {
                let previous = lengths
                    .get(i.wrapping_sub(1))
                    .copied()
                    .filter(|_| i > 0)
                    .ok_or("holds a repeated code length before the first one")?;
                let n = repeat(bits, 3, 2)?;
                if i + n > lengths.len() {
                    return Err("holds a repeated code length past the end of the table".into());
                }
                for slot in lengths.iter_mut().skip(i).take(n) {
                    *slot = previous;
                }
                i += n;
            }
            17 | 18 => {
                let n = if symbol == 17 {
                    repeat(bits, 3, 3)?
                } else {
                    repeat(bits, 11, 7)?
                };
                // The lengths are 0 already.
                if i + n > lengths.len() {
                    return Err(
                        "holds a run of empty code lengths past the end of the table".into(),
                    );
                }
                i += n;
            }
            _ => return Err("holds a code length symbol that does not exist".into()),
        }
    }
    let lit = Huffman::new(lengths.get(..hlit).ok_or("a Huffman table is broken")?)?
        .usable("literal/length")?;
    let dist = Huffman::new(lengths.get(hlit..).ok_or("a Huffman table is broken")?)?
        .usable("distance")?;
    Ok((lit, dist))
}

/// Literals and matches until the end-of-block symbol.
fn codes(
    bits: &mut Bits,
    out: &mut Vec<u8>,
    cap: usize,
    lit: &Huffman,
    dist: &Huffman,
) -> Result<(), String> {
    loop {
        let symbol = lit.decode(bits)?;
        match symbol {
            0..=255 => {
                if out.len() >= cap {
                    return Err(more(cap));
                }
                out.push(symbol as u8);
            }
            256 => return Ok(()),
            257..=285 => {
                let at = usize::from(symbol - 257);
                let base = usize::from(*LENGTH_BASE.get(at).ok_or("a length table is broken")?);
                let extra = u32::from(LENGTH_EXTRA.get(at).copied().unwrap_or(0));
                let length = base + bits.take(extra)? as usize;
                let code = usize::from(dist.decode(bits)?);
                let base = usize::from(
                    *DIST_BASE
                        .get(code)
                        .ok_or("holds a distance code that does not exist")?,
                );
                let extra = u32::from(DIST_EXTRA.get(code).copied().unwrap_or(0));
                let distance = base + bits.take(extra)? as usize;
                if distance > out.len() {
                    return Err(format!(
                        "holds a match {distance} bytes back, before the start of the data"
                    ));
                }
                if out.len() + length > cap {
                    return Err(more(cap));
                }
                for _ in 0..length {
                    let byte = *out
                        .get(out.len() - distance)
                        .ok_or("a match points before the start of the data")?;
                    out.push(byte);
                }
            }
            _ => return Err("holds a length code that does not exist".into()),
        }
    }
}

/// Adler-32 (RFC 1950): two sums modulo 65521, the second over the first.
fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in data {
        a = (a + u32::from(byte)) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}
