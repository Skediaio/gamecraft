//! LZW as TIFF 6.0, section 13, codes it: codes of 9 to 12 bits, most significant bit first,
//! beginning with Clear and ending with EOI. Decoded from the specification alone, into a
//! buffer of exactly the size the caller expects. No table, code or length is trusted.

/// The next code to add at which the codes grow a bit. TIFF widens them one code early, as
/// GIF does: the decoder, one entry behind the encoder, reads ten-bit codes once the entry it
/// added is 510 (so its next free code is 511), then eleven-bit codes from 1023 and twelve-bit
/// ones from 2047; the encoder that stays in step emits its first ten-bit code after adding
/// entry 511. Verified both ways against the `tiff` crate's LZW (weezl), which interoperates
/// with libtiff and GDAL.
const GROWS: [usize; 3] = [511, 1023, 2047];
const CLEAR: u16 = 256;
const EOI: u16 = 257;
/// The first code the table gets.
const FIRST: usize = 258;
/// The table's entries: codes 0 to 4095.
const TABLE: usize = 4096;
const WIDTH_MIN: u32 = 9;
const WIDTH_MAX: u32 = 12;

/// The bytes the LZW codes of `data` stand for: exactly `expected`, or an error that says
/// what is wrong.
pub(crate) fn decode(data: &[u8], expected: usize) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(expected.min(16 << 20));
    // Bits still unread: the most significant bit of a byte comes first.
    let (mut held, mut bits, mut at) = (0u32, 0u32, 0usize);
    let (mut next, mut width) = (FIRST, WIDTH_MIN);
    // The table: the code each entry extends (`prefix`) and the byte it adds (`suffix`). A
    // root (0 to 255) adds itself.
    let mut prefix = vec![0u16; TABLE];
    let mut suffix = vec![0u8; TABLE];
    for (i, slot) in suffix.iter_mut().enumerate().take(256) {
        *slot = i as u8;
    }
    // The string of the code before: none right after Clear.
    let mut old: Option<u16> = None;
    // A string is written to this stack from its last byte back to its first.
    let mut stack = vec![0u8; TABLE];
    loop {
        while bits < width {
            match data.get(at) {
                Some(&byte) => {
                    held = (held << 8) | u32::from(byte);
                    bits += 8;
                    at += 1;
                }
                None => break,
            }
        }
        // The stream ends without EOI: taken as the end when the output is complete.
        if bits < width {
            break;
        }
        let code = u16::try_from((held >> (bits - width)) & ((1 << width) - 1))
            .map_err(|_| "holds an LZW code too large for its width".to_string())?;
        bits -= width;
        held &= (1 << bits) - 1;
        if code == CLEAR {
            next = FIRST;
            width = WIDTH_MIN;
            old = None;
            continue;
        }
        if code == EOI {
            break;
        }
        // The code the table is about to get stands for the last string and its first byte.
        let repeated = usize::from(code) == next && old.is_some();
        let mut walk = usize::from(code);
        if walk > next || (usize::from(code) == next && old.is_none()) {
            return Err(format!("holds LZW code {code}, which is not in its table"));
        }
        if repeated {
            walk = usize::from(old.ok_or("holds an LZW code with no string before it")?);
        }
        let mut len = 0usize;
        while walk >= FIRST {
            let (Some(&p), Some(&s), Some(slot)) =
                (prefix.get(walk), suffix.get(walk), stack.get_mut(len))
            else {
                return Err("holds an LZW string longer than the table allows".to_string());
            };
            *slot = s;
            len += 1;
            walk = usize::from(p);
        }
        let first = *suffix
            .get(walk)
            .ok_or("holds an LZW code that is no byte")?;
        *stack
            .get_mut(len)
            .ok_or("holds an LZW string longer than the table allows")? = first;
        if out.len() + len + 1 + usize::from(repeated) > expected {
            return Err(format!(
                "holds more than the {expected} bytes its shape says"
            ));
        }
        for i in (0..=len).rev() {
            out.push(*stack.get(i).ok_or("the LZW stack is cut short")?);
        }
        if repeated {
            out.push(first);
        }
        // Every code but the first after Clear adds the last string and this one's first byte.
        if let Some(old) = old
            && let Some(slot) = prefix.get_mut(next)
        {
            *slot = old;
            if let Some(slot) = suffix.get_mut(next) {
                *slot = first;
            }
            next += 1;
            if GROWS.contains(&next) && width < WIDTH_MAX {
                width += 1;
            }
        }
        old = Some(code);
    }
    if out.len() != expected {
        return Err(format!(
            "holds {} bytes where its shape says {expected}",
            out.len()
        ));
    }
    Ok(out)
}
