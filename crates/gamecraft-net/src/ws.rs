//! WebSocket framing (RFC 6455), pure: the opening handshake of both sides and the frames, as
//! bytes in and bytes out (`docs/design/networking.md`, *Transport*, step 5). No socket, no
//! thread: a host reads from its stream into a [`FrameReader`] and writes what [`frame`]
//! returns. A protocol packet is one binary message.
//!
//! What it refuses, with an error that says why: a request that is not a WebSocket upgrade of
//! version 13, a header block over [`MAX_HANDSHAKE_BYTES`], a message over
//! [`MAX_MESSAGE_BYTES`], a frame from a client that is not masked (or from a server that is),
//! a fragmented message, a text message, an unknown opcode and reserved bits set.
//!
//! SHA-1 (FIPS 180-4) and base64 (RFC 4648) are written here: the handshake's accept key is
//! their only use, and neither guards a secret.

use crate::NetError;

/// The key every accept key is made with (RFC 6455, section 1.3).
pub const ACCEPT_GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

/// The most bytes of an opening handshake's header block.
pub const MAX_HANDSHAKE_BYTES: usize = 8 * 1024;

/// The most bytes of one message: a protocol packet, with room to spare.
pub const MAX_MESSAGE_BYTES: usize = 64 * 1024;

/// The opcodes this side speaks.
const OP_BINARY: u8 = 0x2;
const OP_TEXT: u8 = 0x1;
const OP_CONTINUATION: u8 = 0x0;
const OP_CLOSE: u8 = 0x8;
const OP_PING: u8 = 0x9;
const OP_PONG: u8 = 0xA;

fn bad(what: &'static str, detail: impl Into<String>) -> NetError {
    NetError::Malformed {
        what,
        detail: detail.into(),
    }
}

/// SHA-1 of `data` (FIPS 180-4).
pub fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [
        0x6745_2301,
        0xEFCD_AB89,
        0x98BA_DCFE,
        0x1032_5476,
        0xC3D2_E1F0,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut message = data.to_vec();
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&bit_len.to_be_bytes());
    for block in message.as_chunks::<64>().0 {
        let mut w = [0u32; 80];
        for (slot, word) in w.iter_mut().zip(block.as_chunks::<4>().0) {
            *slot = u32::from_be_bytes(*word);
        }
        for i in 16..80 {
            let x = w.get(i - 3).copied().unwrap_or(0)
                ^ w.get(i - 8).copied().unwrap_or(0)
                ^ w.get(i - 14).copied().unwrap_or(0)
                ^ w.get(i - 16).copied().unwrap_or(0);
            if let Some(slot) = w.get_mut(i) {
                *slot = x.rotate_left(1);
            }
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, word) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | (!b & d), 0x5A82_7999),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6),
            };
            let t = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(*word);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = t;
        }
        for (slot, v) in h.iter_mut().zip([a, b, c, d, e]) {
            *slot = slot.wrapping_add(v);
        }
    }
    let mut out = [0u8; 20];
    for (chunk, v) in out.as_chunks_mut::<4>().0.iter_mut().zip(h) {
        chunk.copy_from_slice(&v.to_be_bytes());
    }
    out
}

/// Base64 of `data`, with padding (RFC 4648, section 4).
pub fn base64(data: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk.first().copied().unwrap_or(0),
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                let index = ((n >> (18 - 6 * i)) & 63) as usize;
                out.push(char::from(ALPHABET.get(index).copied().unwrap_or(b'A')));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// The accept key a server answers the client's key with.
pub fn accept_key(key: &str) -> String {
    base64(&sha1(format!("{}{ACCEPT_GUID}", key.trim()).as_bytes()))
}

/// Where a header block ends: the bytes up to and with the blank line, once they are all
/// there; an error when there are more than [`MAX_HANDSHAKE_BYTES`] without one.
pub fn header_end(buffer: &[u8]) -> Result<Option<usize>, NetError> {
    let found = buffer
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .map(|at| at + 4);
    match found {
        Some(end) if end <= MAX_HANDSHAKE_BYTES => Ok(Some(end)),
        Some(_) => Err(bad("handshake", "the header block is over 8 KiB")),
        None if buffer.len() > MAX_HANDSHAKE_BYTES => {
            Err(bad("handshake", "the header block is over 8 KiB"))
        }
        None => Ok(None),
    }
}

/// The value of the header `name` (any case) in a header block.
fn header<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    text.split("\r\n").skip(1).find_map(|line| {
        let (key, value) = line.split_once(':')?;
        key.trim().eq_ignore_ascii_case(name).then(|| value.trim())
    })
}

/// A client's opening request, read: its path and its key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Upgrade {
    /// The path asked for.
    pub path: String,
    /// The client's key.
    pub key: String,
}

/// Reads a client's opening request (the bytes up to [`header_end`]).
pub fn read_upgrade(request: &[u8]) -> Result<Upgrade, NetError> {
    let text = std::str::from_utf8(request).map_err(|_| bad("handshake", "not text"))?;
    let first = text.split("\r\n").next().unwrap_or("");
    let mut parts = first.split(' ');
    let (Some("GET"), Some(path), Some(version)) = (parts.next(), parts.next(), parts.next())
    else {
        return Err(bad(
            "handshake",
            format!("the request line is {first:?}; a WebSocket opens with GET <path> HTTP/1.1"),
        ));
    };
    if !version.starts_with("HTTP/1.") {
        return Err(bad("handshake", format!("{version}; HTTP/1.1 is spoken")));
    }
    let upgrade = header(text, "upgrade").unwrap_or("");
    if !upgrade.eq_ignore_ascii_case("websocket") {
        return Err(bad(
            "handshake",
            "no `Upgrade: websocket`: this port speaks the GameCraft protocol over WebSocket only",
        ));
    }
    if header(text, "sec-websocket-version") != Some("13") {
        return Err(bad("handshake", "the WebSocket version is not 13"));
    }
    let key = header(text, "sec-websocket-key")
        .filter(|key| !key.is_empty() && key.len() <= 64)
        .ok_or_else(|| bad("handshake", "no Sec-WebSocket-Key"))?;
    Ok(Upgrade {
        path: path.to_string(),
        key: key.to_string(),
    })
}

/// The server's answer that opens the connection.
pub fn accept_response(key: &str) -> Vec<u8> {
    format!(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
         Sec-WebSocket-Accept: {}\r\n\r\n",
        accept_key(key)
    )
    .into_bytes()
}

/// The server's answer that refuses: a status and a sentence.
pub fn refuse_response(reason: &str) -> Vec<u8> {
    format!(
        "HTTP/1.1 400 Bad Request\r\nContent-Type: text/plain\r\nContent-Length: {}\r\n\
         Connection: close\r\n\r\n{reason}",
        reason.len()
    )
    .into_bytes()
}

/// A client's opening request for `path` on `host`, with the 16 bytes of its key.
pub fn upgrade_request(host: &str, path: &str, key: [u8; 16]) -> (Vec<u8>, String) {
    let key = base64(&key);
    let request = format!(
        "GET {path} HTTP/1.1\r\nHost: {host}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
         Sec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n"
    );
    (request.into_bytes(), key)
}

/// Checks the server's answer (the bytes up to [`header_end`]) to a request with `key`.
pub fn check_response(response: &[u8], key: &str) -> Result<(), NetError> {
    let text = std::str::from_utf8(response).map_err(|_| bad("handshake", "not text"))?;
    let first = text.split("\r\n").next().unwrap_or("");
    if !first.starts_with("HTTP/1.1 101") {
        return Err(bad(
            "handshake",
            format!("the server answered {first:?}, not 101 Switching Protocols"),
        ));
    }
    if header(text, "sec-websocket-accept") != Some(accept_key(key).as_str()) {
        return Err(bad(
            "handshake",
            "the server's accept key is not the one asked for",
        ));
    }
    Ok(())
}

/// One binary message as a frame: masked with `mask` (a client must mask, a server must not).
pub fn frame(payload: &[u8], mask: Option<[u8; 4]>) -> Vec<u8> {
    control(OP_BINARY, payload, mask)
}

/// A close frame.
pub fn close_frame(mask: Option<[u8; 4]>) -> Vec<u8> {
    control(OP_CLOSE, &[], mask)
}

/// A close frame that says why (RFC 6455, 5.5.1 and 7.4.1): the status `code` and a `reason`
/// in UTF-8, cut at a character's end where a control frame's 125 bytes do not hold it.
pub fn close_frame_with(mask: Option<[u8; 4]>, code: u16, reason: &str) -> Vec<u8> {
    const MAX: usize = 123;
    let mut payload = code.to_be_bytes().to_vec();
    let mut end = reason.len().min(MAX);
    while !reason.is_char_boundary(end) {
        end = end.saturating_sub(1);
    }
    if let Some(kept) = reason.get(..end) {
        payload.extend_from_slice(kept.as_bytes());
    }
    control(OP_CLOSE, &payload, mask)
}

fn control(op: u8, payload: &[u8], mask: Option<[u8; 4]>) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len() + 14);
    out.push(0x80 | op);
    let masked = if mask.is_some() { 0x80 } else { 0 };
    let len = payload.len();
    if len < 126 {
        out.push(masked | len as u8);
    } else if let Ok(short) = u16::try_from(len) {
        out.push(masked | 126);
        out.extend_from_slice(&short.to_be_bytes());
    } else {
        out.push(masked | 127);
        out.extend_from_slice(&(len as u64).to_be_bytes());
    }
    match mask {
        Some(key) => {
            out.extend_from_slice(&key);
            out.extend(
                payload
                    .iter()
                    .zip(key.iter().cycle())
                    .map(|(byte, k)| byte ^ k),
            );
        }
        None => out.extend_from_slice(payload),
    }
    out
}

/// What a frame brought.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Incoming {
    /// A binary message: a packet.
    Message(Vec<u8>),
    /// A ping, with its payload: answer with [`pong`].
    Ping(Vec<u8>),
    /// A pong: nothing to do.
    Pong,
    /// The other side closes, with the status code and the reason its frame carried (RFC
    /// 6455, 5.5.1) when it did: `None` for a close frame without them.
    Close(Option<(u16, String)>),
}

/// The status code and the reason of a close frame's payload, `None` without them.
fn close_said(payload: &[u8]) -> Option<(u16, String)> {
    let code = u16::from_be_bytes([*payload.first()?, *payload.get(1)?]);
    let reason = String::from_utf8_lossy(payload.get(2..).unwrap_or_default()).into_owned();
    Some((code, reason))
}

/// A pong answering a ping's payload.
pub fn pong(payload: &[u8], mask: Option<[u8; 4]>) -> Vec<u8> {
    control(OP_PONG, payload, mask)
}

/// Reads frames out of the bytes of a stream as they come.
#[derive(Clone, Debug, Default)]
pub struct FrameReader {
    buffer: Vec<u8>,
    /// Whether frames must be masked (a server reading a client) or must not.
    masked: bool,
}

impl FrameReader {
    /// A reader of a client's frames (masked) when `from_client`, else of a server's.
    pub fn new(from_client: bool) -> FrameReader {
        FrameReader {
            buffer: Vec::new(),
            masked: from_client,
        }
    }

    /// Takes the bytes read from the stream.
    pub fn push(&mut self, bytes: &[u8]) {
        self.buffer.extend_from_slice(bytes);
    }

    /// The next whole frame, `None` until its bytes are all there; an error for a frame this
    /// side does not take (after which the connection is closed).
    pub fn next_frame(&mut self) -> Result<Option<Incoming>, NetError> {
        let (Some(&b0), Some(&b1)) = (self.buffer.first(), self.buffer.get(1)) else {
            return Ok(None);
        };
        if b0 & 0x70 != 0 {
            return Err(bad(
                "frame",
                "reserved bits are set; no extension was agreed",
            ));
        }
        let fin = b0 & 0x80 != 0;
        let op = b0 & 0x0F;
        let masked = b1 & 0x80 != 0;
        if masked != self.masked {
            return Err(bad(
                "frame",
                if self.masked {
                    "a client's frame is not masked"
                } else {
                    "a server's frame is masked"
                },
            ));
        }
        let (len, mut at) = match b1 & 0x7F {
            126 => {
                let Some(bytes) = self.buffer.get(2..4) else {
                    return Ok(None);
                };
                let raw: [u8; 2] = bytes.try_into().unwrap_or_default();
                (usize::from(u16::from_be_bytes(raw)), 4)
            }
            127 => {
                let Some(bytes) = self.buffer.get(2..10) else {
                    return Ok(None);
                };
                let mut raw = [0u8; 8];
                raw.copy_from_slice(bytes);
                let len = u64::from_be_bytes(raw);
                (usize::try_from(len).unwrap_or(usize::MAX), 10)
            }
            short => (usize::from(short), 2),
        };
        if len > MAX_MESSAGE_BYTES {
            return Err(NetError::TooLarge {
                what: "a WebSocket message, in bytes,",
                size: len,
                max: MAX_MESSAGE_BYTES,
            });
        }
        let mut key = [0u8; 4];
        if masked {
            let Some(bytes) = self.buffer.get(at..at + 4) else {
                return Ok(None);
            };
            key.copy_from_slice(bytes);
            at += 4;
        }
        let Some(raw) = self.buffer.get(at..at + len) else {
            return Ok(None);
        };
        let payload: Vec<u8> = if masked {
            raw.iter()
                .zip(key.iter().cycle())
                .map(|(byte, k)| byte ^ k)
                .collect()
        } else {
            raw.to_vec()
        };
        self.buffer.drain(..at + len);
        if !fin || op == OP_CONTINUATION {
            return Err(bad("frame", "a fragmented message; send each packet whole"));
        }
        match op {
            OP_BINARY => Ok(Some(Incoming::Message(payload))),
            OP_PING => Ok(Some(Incoming::Ping(payload))),
            OP_PONG => Ok(Some(Incoming::Pong)),
            OP_CLOSE => Ok(Some(Incoming::Close(close_said(&payload)))),
            OP_TEXT => Err(bad("frame", "a text message; packets are binary")),
            other => Err(bad("frame", format!("opcode {other:#x} is not known"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha1_and_base64_give_the_published_values() {
        // FIPS 180-4's examples and RFC 4648's.
        let hex = |d: [u8; 20]| d.iter().map(|b| format!("{b:02x}")).collect::<String>();
        assert_eq!(
            hex(sha1(b"abc")),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
        assert_eq!(hex(sha1(b"")), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
        assert_eq!(
            hex(sha1(
                b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"
            )),
            "84983e441c3bd26ebaae4aa1f95129e5e54670f1"
        );
        for (plain, coded) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64(plain.as_bytes()), coded);
        }
        // RFC 6455, section 1.3.
        assert_eq!(
            accept_key("dGhlIHNhbXBsZSBub25jZQ=="),
            "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
        );
    }

    #[test]
    fn a_client_and_a_server_open_and_trade_frames() {
        let (request, key) = upgrade_request("127.0.0.1:7000", "/net", [7; 16]);
        let end = header_end(&request).unwrap().unwrap();
        let upgrade = read_upgrade(&request[..end]).unwrap();
        assert_eq!(upgrade.path, "/net");
        let response = accept_response(&upgrade.key);
        check_response(&response, &key).unwrap();
        assert!(check_response(&response, "another").is_err());

        let mut server = FrameReader::new(true);
        let mut client = FrameReader::new(false);
        for len in [0, 1, 125, 126, 1000, 65_535, 65_536] {
            let payload: Vec<u8> = (0..len).map(|i| i as u8).collect();
            let bytes = frame(&payload, Some([1, 2, 3, 4]));
            // In pieces, as a stream brings it.
            for piece in bytes.chunks(97) {
                assert_eq!(server.next_frame().unwrap(), None);
                server.push(piece);
            }
            assert_eq!(
                server.next_frame().unwrap(),
                Some(Incoming::Message(payload.clone()))
            );
            client.push(&frame(&payload, None));
            assert_eq!(
                client.next_frame().unwrap(),
                Some(Incoming::Message(payload))
            );
        }
        server.push(&control(OP_PING, b"hi", Some([9; 4])));
        assert_eq!(
            server.next_frame().unwrap(),
            Some(Incoming::Ping(b"hi".to_vec()))
        );
        server.push(&close_frame(Some([5; 4])));
        assert_eq!(server.next_frame().unwrap(), Some(Incoming::Close(None)));
        // A close that says why is read as it was sent, masked or not.
        server.push(&close_frame_with(
            Some([5; 4]),
            1000,
            "the server let this seat go",
        ));
        assert_eq!(
            server.next_frame().unwrap(),
            Some(Incoming::Close(Some((
                1000,
                "the server let this seat go".to_string()
            ))))
        );
        // A code without a reason, a reason that is not UTF-8, and a body too short for a
        // code.
        server.push(&close_frame_with(Some([5; 4]), 1001, ""));
        assert_eq!(
            server.next_frame().unwrap(),
            Some(Incoming::Close(Some((1001, String::new()))))
        );
        server.push(&control(OP_CLOSE, &[0x03, 0xE8, 0xFF], Some([5; 4])));
        assert_eq!(
            server.next_frame().unwrap(),
            Some(Incoming::Close(Some((1000, "\u{fffd}".to_string()))))
        );
        server.push(&control(OP_CLOSE, &[0x03], Some([5; 4])));
        assert_eq!(server.next_frame().unwrap(), Some(Incoming::Close(None)));
    }

    #[test]
    fn a_close_frame_carries_a_code_and_a_reason_within_a_control_frame() {
        // RFC 6455, 5.5.1 and 7.4.1: the payload is a two-byte status code and a reason
        // that is UTF-8; a control frame's payload is at most 125 bytes.
        let payload = |bytes: &[u8]| {
            assert_eq!(bytes[0], 0x88, "FIN and the close opcode");
            let (masked, len, rest) = match bytes[1] {
                len if len & 0x80 == 0 => (None, usize::from(len), &bytes[2..]),
                masked => (
                    Some([bytes[2], bytes[3], bytes[4], bytes[5]]),
                    usize::from(masked & 0x7F),
                    &bytes[6..],
                ),
            };
            let mut payload = rest[..len].to_vec();
            if let Some(key) = masked {
                for (i, byte) in payload.iter_mut().enumerate() {
                    *byte ^= key[i % 4];
                }
            }
            payload
        };
        let bytes = close_frame_with(None, 1000, "not heard from for 600 ticks");
        let body = payload(&bytes);
        assert_eq!(&body[..2], &1000u16.to_be_bytes());
        assert_eq!(
            std::str::from_utf8(&body[2..]).unwrap(),
            "not heard from for 600 ticks"
        );
        // From a client, masked, as a browser sends it.
        let bytes = close_frame_with(Some([7; 4]), 1000, "bye");
        assert_eq!(payload(&bytes), [0x03, 0xE8, b'b', b'y', b'e']);
        // A reason too long for a control frame is cut at a character's end: 61 two-byte
        // characters fit beside the code, and the half character after them does not.
        let long = "é".repeat(200);
        let body = payload(&close_frame_with(None, 1000, &long));
        assert!(body.len() <= 125, "{}", body.len());
        assert_eq!(&body[..2], &1000u16.to_be_bytes());
        let kept = std::str::from_utf8(&body[2..]).unwrap();
        assert_eq!(
            kept,
            "é".repeat(61),
            "{} of {} bytes",
            kept.len(),
            long.len()
        );
        // The plain close frame is the one without a code or a reason.
        assert_eq!(payload(&close_frame(None)), Vec::<u8>::new());
    }

    #[test]
    fn what_this_side_does_not_take_is_an_error_never_a_panic() {
        let refused = |bytes: Vec<u8>, from_client: bool| {
            let mut r = FrameReader::new(from_client);
            r.push(&bytes);
            r.next_frame().is_err()
        };
        assert!(refused(frame(b"x", None), true), "unmasked from a client");
        assert!(
            refused(frame(b"x", Some([1; 4])), false),
            "masked from a server"
        );
        assert!(refused(control(OP_TEXT, b"x", None), false));
        assert!(refused(control(0x3, b"x", None), false));
        let mut fragment = frame(b"x", None);
        fragment[0] &= 0x7F;
        assert!(refused(fragment, false));
        let mut reserved = frame(b"x", None);
        reserved[0] |= 0x40;
        assert!(refused(reserved, false));
        let mut huge = vec![0x82, 127];
        huge.extend_from_slice(&u64::MAX.to_be_bytes());
        assert!(refused(huge, false));
        // Random bytes: frames or errors.
        let mut rng = gamecraft_math::Rng::new(5);
        for _ in 0..2000 {
            let len = (rng.next_u64() % 40) as usize;
            let bytes: Vec<u8> = (0..len).map(|_| rng.next_u64() as u8).collect();
            let mut r = FrameReader::new(rng.next_u64().is_multiple_of(2));
            r.push(&bytes);
            for _ in 0..4 {
                if !matches!(r.next_frame(), Ok(Some(_))) {
                    break;
                }
            }
            let _ = read_upgrade(&bytes);
            let _ = header_end(&bytes);
        }
        for bad_request in [
            "POST / HTTP/1.1\r\n\r\n",
            "GET / HTTP/1.1\r\nUpgrade: websocket\r\n\r\n",
            "GET / HTTP/1.1\r\nUpgrade: h2c\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: a\r\n\r\n",
            "GET /\r\n\r\n",
        ] {
            assert!(
                read_upgrade(bad_request.as_bytes()).is_err(),
                "{bad_request}"
            );
        }
        assert!(header_end(&vec![b'a'; MAX_HANDSHAKE_BYTES + 1]).is_err());
    }
}
