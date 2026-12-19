//! Sockets, natively: WebSocket over TCP ([`crate::ws`] frames the packets). A
//! [`SocketLink`] is one end of a connection and a [`Link`], as the loopback of the tests is;
//! a [`Listener`] takes connections for a server and hands it each one's end with a
//! connection id ([`crate::serve`]). One thread accepts, and one thread reads each
//! connection; both only hand the host's own thread packets through a bounded channel, and
//! the host's thread writes. Nothing here reads a clock: time is the tick the caller hands
//! in.
//!
//! The handshake and the frames are those a browser opens too (the `?net=` of the window's
//! page), so one server serves both. `wss://` (TLS) is not spoken: a server is put behind a
//! proxy that ends TLS.

use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel};
use std::time::Duration;

use gamecraft_math::Rng;

use crate::identity::{Address, parse_url};
use crate::link::{Counters, Link};
use crate::server::ClientId;
use crate::ws::{self, FrameReader, Incoming};
use crate::{MAX_PACKET_BYTES, NetError};

/// The most connections a server takes in one run; one more is refused at the handshake.
pub const MAX_CONNECTIONS: u32 = 256;

/// The most packets a connection's reader holds for the host: a host that stops reading
/// makes the reader wait, and the connection back up, instead of memory growing.
const QUEUE_PACKETS: usize = 128;

/// The most connections whose handshake completed and that wait to be taken.
const ACCEPT_QUEUE: usize = 16;

/// How long a handshake may take.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);

/// How long a write may block before the other side is given up.
const WRITE_TIMEOUT: Duration = Duration::from_millis(500);

/// How long a closed connection keeps reading after its close frame: until the other side
/// takes the close, so that it reads the frame and not a reset.
const CLOSE_GRACE: Duration = Duration::from_secs(2);

/// How long a close frame may wait to be written. A peer that reads takes it at once (a
/// browser's network process reads while the page itself is busy in a frame); one that
/// reads nothing has a full window, and the host's thread does not wait on it.
const CLOSE_WRITE: Duration = Duration::from_millis(100);

/// A named thread; one that cannot be started is an error, not a panic.
fn spawn(name: String, body: impl FnOnce() + Send + 'static) -> Result<(), NetError> {
    std::thread::Builder::new()
        .name(name)
        .spawn(body)
        .map(|_| ())
        .map_err(|e| NetError::Session(format!("a thread for a socket cannot start: {e}")))
}

/// The mask of the next frame this side sends, from `rng` when it masks (a client), else
/// none (a server).
fn mask(rng: &mut Rng, masks: bool) -> Option<[u8; 4]> {
    if !masks {
        return None;
    }
    let key = rng.next_u64().to_le_bytes();
    Some([key[0], key[1], key[2], key[3]])
}

/// What a connection's reader thread hands the host.
enum Brought {
    /// A packet.
    Packet(Vec<u8>),
    /// The connection ended, as the reader saw it end.
    Closed(Ending),
}

/// How a connection ended, as its reader saw it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ending {
    /// The other side sent a close frame, with the status code and the reason it carried when
    /// it did (RFC 6455, 5.5.1): `None` for one without them (1005, no status received).
    Closed(Option<(u16, String)>),
    /// The stream ended or failed without a close frame.
    Lost,
}

/// One end of a WebSocket connection: a [`Link`] over TCP.
pub struct SocketLink {
    /// The stream packets are written to; `None` once closed.
    writer: Option<TcpStream>,
    /// What the reader thread brought.
    inbox: Receiver<Brought>,
    /// Whether this side masks the frames it sends (a client must, a server must not).
    masks: bool,
    /// Where the masks follow from.
    rng: Rng,
    counters: Counters,
    /// The reader thread ended, or the connection was closed here.
    ended: bool,
    /// How the connection ended, once it did ([`SocketLink::ending`]).
    ending: Option<Ending>,
}

impl std::fmt::Debug for SocketLink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SocketLink")
            .field("open", &!self.closed())
            .field("counters", &self.counters)
            .finish()
    }
}

impl SocketLink {
    /// Opens a connection to the server at `url` (`ws://HOST:PORT/`) and does the
    /// handshake. `seed` is where the handshake's key and the frames' masks follow from.
    pub fn connect(url: &str, seed: u64) -> Result<SocketLink, NetError> {
        let address: Address = parse_url(url)?;
        let mut stream = TcpStream::connect(address.authority())
            .map_err(|e| NetError::Session(format!("cannot connect to {address}: {e}")))?;
        let first = handshake(&mut stream, &address, seed)?;
        // Nothing is read before the stream when the answer came alone.
        let first = (!first.is_empty()).then_some(first);
        let reader = stream.try_clone().map_err(|e| {
            NetError::Session(format!("the connection to {address} cannot be read: {e}"))
        })?;
        let (notes, inbox) = sync_channel(QUEUE_PACKETS);
        let name = format!("gamecraft-net: reading {address}");
        let pong_rng = Rng::new(seed.rotate_left(23));
        spawn(name, move || {
            read_connection(reader, false, pong_rng, notes, first)
        })?;
        Ok(SocketLink {
            writer: Some(stream),
            inbox,
            masks: true,
            rng: Rng::new(seed.rotate_left(17)),
            counters: Counters::default(),
            ended: false,
            ending: None,
        })
    }

    /// What was counted, packets and bytes both ways.
    pub fn counters(&self) -> &Counters {
        &self.counters
    }
}

impl Link for SocketLink {
    /// Writes a packet as one frame. An error means the connection is gone.
    fn send(&mut self, _now: u64, frame: Vec<u8>) -> Result<(), NetError> {
        if frame.len() > MAX_PACKET_BYTES {
            return Err(NetError::TooLarge {
                what: "a packet on a socket, in bytes,",
                size: frame.len(),
                max: MAX_PACKET_BYTES,
            });
        }
        let Some(writer) = self.writer.as_mut() else {
            return Err(NetError::Session(
                "the connection is closed; connect again".to_string(),
            ));
        };
        let masking = mask(&mut self.rng, self.masks);
        match writer.write_all(&ws::frame(&frame, masking)) {
            Ok(()) => {
                self.counters.sent(frame.len());
                Ok(())
            }
            Err(e) => {
                self.close();
                Err(NetError::Session(format!(
                    "the connection was lost on a write: {e}"
                )))
            }
        }
    }

    /// A packet that arrived, `None` when none has. A frame that is not a packet (too
    /// large, or one this side does not take) ends the connection, and is counted.
    fn receive(&mut self, _now: u64) -> Option<Vec<u8>> {
        match self.inbox.try_recv() {
            Ok(Brought::Packet(packet)) => {
                self.counters.received(packet.len());
                Some(packet)
            }
            Ok(Brought::Closed(ending)) => {
                self.ending = Some(ending);
                self.ended = true;
                None
            }
            Err(TryRecvError::Disconnected) => {
                self.ending.get_or_insert(Ending::Lost);
                self.ended = true;
                None
            }
            Err(TryRecvError::Empty) => None,
        }
    }
}

impl SocketLink {
    /// Whether the connection ended: the other side closed it, it failed, or it was closed
    /// here, and its last packet was taken.
    pub fn closed(&self) -> bool {
        self.ended || self.writer.is_none()
    }

    /// How the connection ended, once it did: a close frame with its status code and reason
    /// when the other side sent them (as a server that lets a seat go does), a close frame
    /// without them, or a stream that gave way; `None` while the connection stands.
    pub fn ending(&self) -> Option<Ending> {
        self.ending.clone()
    }

    /// Closes the connection: a close frame, then the stream.
    pub fn close(&mut self) {
        self.close_saying(None);
    }

    /// Closes the connection with a close frame that carries `code` and `reason` (RFC 6455,
    /// 7.4.1: 1000, a normal closure, for a server that lets a seat go), so the other side is
    /// told why; a plain close frame when both are `None`.
    pub fn close_saying(&mut self, said: Option<(u16, String)>) {
        if let Some(mut writer) = self.writer.take() {
            let masking = mask(&mut self.rng, self.masks);
            let frame = match &said {
                Some((code, reason)) => ws::close_frame_with(masking, *code, reason),
                None => ws::close_frame(masking),
            };
            let _ = writer.set_write_timeout(Some(CLOSE_WRITE));
            let _ = writer.write_all(&frame);
            // The write side ends here; the read side goes on a moment in a thread of its
            // own. A socket dropped with data it did not read sends a reset, and the other
            // side then loses the close frame for an error, and a reason with it.
            let _ = writer.shutdown(Shutdown::Write);
            let _ = spawn(
                "gamecraft-net: closing a connection".to_string(),
                move || {
                    let _ = writer.set_read_timeout(Some(CLOSE_GRACE));
                    let mut chunk = [0u8; 4096];
                    while let Ok(n) = writer.read(&mut chunk) {
                        if n == 0 {
                            break;
                        }
                    }
                },
            );
        }
        self.ended = true;
    }
}

impl Drop for SocketLink {
    fn drop(&mut self) {
        self.close();
    }
}

/// Reads a client's opening handshake off `stream` and answers it; a request that is not
/// one is refused with an HTTP error that says why. Ok holds the frames the reads took with
/// the request, if the client wrote them before its answer came: they are the reader's
/// first bytes ([`read_connection`]).
fn answer_handshake(stream: &mut TcpStream) -> Result<Vec<u8>, String> {
    stream
        .set_read_timeout(Some(HANDSHAKE_TIMEOUT))
        .map_err(|e| e.to_string())?;
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 1024];
    let end = loop {
        let n = stream.read(&mut chunk).map_err(|e| e.to_string())?;
        if n == 0 {
            return Err("the connection closed during the handshake".to_string());
        }
        buffer.extend_from_slice(chunk.get(..n).unwrap_or_default());
        if let Some(end) = ws::header_end(&buffer).map_err(|e| e.to_string())? {
            break end;
        }
    };
    let request = buffer.get(..end).unwrap_or_default();
    match ws::read_upgrade(request) {
        Ok(upgrade) => stream
            .write_all(&ws::accept_response(&upgrade.key))
            .map_err(|e| e.to_string())
            .map(|()| buffer.get(end..).unwrap_or_default().to_vec()),
        Err(error) => {
            let _ = stream.write_all(&ws::refuse_response(&error.to_string()));
            Err(error.to_string())
        }
    }
}

/// Does a client's handshake with the server at `address`. Ok holds the frames the reads
/// took with the server's answer, when the server wrote them before this side read it (a
/// relay tells its card at once): they are the reader's first bytes ([`read_connection`]).
/// They were dropped here, and a peer on a machine too busy to read the answer the moment
/// it came lost the relay's card, never said its hello and was refused after 300 ticks
/// (2026-12-19).
fn handshake(stream: &mut TcpStream, address: &Address, seed: u64) -> Result<Vec<u8>, NetError> {
    let failed = |what: &str, e: std::io::Error| {
        NetError::Session(format!(
            "the handshake with {address} failed on {what}: {e}"
        ))
    };
    stream
        .set_read_timeout(Some(HANDSHAKE_TIMEOUT))
        .map_err(|e| failed("a read", e))?;
    let key = Rng::new(seed).next_u64();
    let mut bytes = [0u8; 16];
    bytes
        .iter_mut()
        .zip(key.to_le_bytes().iter().cycle())
        .enumerate()
        .for_each(|(i, (slot, b))| *slot = b ^ (i as u8));
    let (request, key) = ws::upgrade_request(&address.authority(), &address.path, bytes);
    stream
        .write_all(&request)
        .map_err(|e| failed("a write", e))?;
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 1024];
    let end = loop {
        let n = stream.read(&mut chunk).map_err(|e| failed("a read", e))?;
        if n == 0 {
            return Err(NetError::Session(format!(
                "{address} closed the connection during the handshake"
            )));
        }
        buffer.extend_from_slice(chunk.get(..n).unwrap_or_default());
        if let Some(end) = ws::header_end(&buffer)? {
            break end;
        }
    };
    ws::check_response(buffer.get(..end).unwrap_or_default(), &key)
        .map_err(|e| NetError::Session(format!("the handshake with {address} failed: {e}")))?;
    stream
        .set_nodelay(true)
        .map_err(|e| failed("turning Nagle off", e))?;
    stream
        .set_write_timeout(Some(WRITE_TIMEOUT))
        .map_err(|e| failed("a write", e))?;
    Ok(buffer.get(end..).unwrap_or_default().to_vec())
}

/// Reads frames off a connection until it closes, handing the packets to the host through
/// `notes`. `from_client`: the frames must be masked, else they must not be. `first`: what
/// the handshake read past the end of the header, when it read anything (the start of the
/// frames the other side wrote with its handshake); it is read before the stream. A ping is
/// answered with a pong, masked from `pongs` when this side is a client.
fn read_connection(
    mut stream: TcpStream,
    from_client: bool,
    mut pongs: Rng,
    notes: SyncSender<Brought>,
    first: Option<Vec<u8>>,
) {
    let _ = stream.set_read_timeout(None);
    let _ = stream.set_write_timeout(Some(WRITE_TIMEOUT));
    let mut frames = FrameReader::new(from_client);
    let mut chunk = vec![0u8; 16 * 1024];
    let mut first = first;
    let said = 'reading: loop {
        if let Some(bytes) = first.take() {
            frames.push(&bytes);
        } else {
            let n = match stream.read(&mut chunk) {
                Ok(0) | Err(_) => break None,
                Ok(n) => n,
            };
            frames.push(chunk.get(..n).unwrap_or_default());
        }
        loop {
            match frames.next_frame() {
                Ok(None) => break,
                Ok(Some(Incoming::Message(packet))) => {
                    if notes.send(Brought::Packet(packet)).is_err() {
                        return;
                    }
                }
                Ok(Some(Incoming::Ping(payload))) => {
                    let _ = stream.write_all(&ws::pong(&payload, mask(&mut pongs, !from_client)));
                }
                Ok(Some(Incoming::Pong)) => {}
                Ok(Some(Incoming::Close(said))) => break 'reading said,
                Err(_) => break 'reading None,
            }
        }
    };
    let ending = said.map_or(Ending::Lost, |said| Ending::Closed(Some(said)));
    let _ = notes.send(Brought::Closed(ending));
}

/// A connection the accepting thread took.
struct Accepted {
    id: ClientId,
    link: SocketLink,
}

/// A server's listening socket: one thread accepts connections and does their handshakes,
/// one thread reads each, and the host's thread takes them with [`Listener::accept`].
pub struct Listener {
    /// Kept so the address stays this listener's until it is dropped.
    listener: Option<TcpListener>,
    /// The connections whose handshake completed and that wait to be taken.
    accepted: Receiver<Accepted>,
    local: SocketAddr,
    /// Set when the listener is dropped: the accepting thread ends with it.
    stopping: Arc<AtomicBool>,
}

impl std::fmt::Debug for Listener {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Listener")
            .field("local", &self.local)
            .finish()
    }
}

impl Listener {
    /// Listens on `addr` (`127.0.0.1:7000`; `127.0.0.1:0` for any free port, then
    /// [`Listener::url`] names it).
    pub fn bind(addr: &str) -> Result<Listener, NetError> {
        let listener = TcpListener::bind(addr)
            .map_err(|e| NetError::Session(format!("cannot listen on {addr}: {e}")))?;
        let local = listener
            .local_addr()
            .map_err(|e| NetError::Session(format!("cannot read the address listened on: {e}")))?;
        let taken = listener
            .try_clone()
            .map_err(|e| NetError::Session(format!("cannot share the listening socket: {e}")))?;
        let (ready, accepted) = sync_channel(ACCEPT_QUEUE);
        let stopping = Arc::new(AtomicBool::new(false));
        let stop = stopping.clone();
        let name = format!("gamecraft-net: accepting on {local}");
        spawn(name, move || accept(taken, stop, ready))?;
        Ok(Listener {
            listener: Some(listener),
            accepted,
            local,
            stopping,
        })
    }

    /// The address listened on: with port 0 asked for, the one the system gave.
    pub fn local_addr(&self) -> SocketAddr {
        self.local
    }

    /// `ws://HOST:PORT/`: the address a client joins.
    pub fn url(&self) -> String {
        format!("ws://{}/", self.local)
    }

    /// A connection whose handshake completed since the last call, with its id; `None`
    /// when none did. Its packets are read off the [`SocketLink`].
    pub fn accept(&mut self) -> Option<(ClientId, SocketLink)> {
        let Accepted { id, link } = self.accepted.try_recv().ok()?;
        Some((id, link))
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::SeqCst);
        // The accepting thread waits in `accept`: one connection of this process wakes it,
        // and it sees it must stop. The listening socket stays its own until then.
        let _ = TcpStream::connect(self.local);
        self.listener.take();
        // A connection that completed its handshake and was never taken closes with it.
        while self.accepted.try_recv().is_ok() {}
    }
}

/// Accepts connections on `listener` until it is stopped ([`Listener`]'s drop).
fn accept(listener: TcpListener, stopping: Arc<AtomicBool>, ready: SyncSender<Accepted>) {
    let mut next = 1_u32;
    for stream in listener.incoming() {
        if stopping.load(Ordering::SeqCst) {
            break;
        }
        let Ok(mut stream) = stream else {
            continue;
        };
        if next > MAX_CONNECTIONS {
            let _ = stream.write_all(&ws::refuse_response("the server is full"));
            continue;
        }
        let id = ClientId(next);
        next = next.saturating_add(1);
        let ready = ready.clone();
        let stopping = stopping.clone();
        let name = format!("gamecraft-net: connection {id:?}");
        let spawned = std::thread::Builder::new().name(name).spawn(move || {
            if stopping.load(Ordering::SeqCst) {
                return;
            }
            let Ok(first) = answer_handshake(&mut stream) else {
                return;
            };
            let first = (!first.is_empty()).then_some(first);
            let _ = stream.set_nodelay(true);
            let _ = stream.set_write_timeout(Some(WRITE_TIMEOUT));
            let Ok(reader) = stream.try_clone() else {
                return;
            };
            let (notes, inbox) = sync_channel(QUEUE_PACKETS);
            let name = format!("gamecraft-net: reading {id:?}");
            let reading = std::thread::Builder::new()
                .name(name)
                .spawn(move || read_connection(reader, true, Rng::new(0), notes, first));
            if reading.is_err() {
                return;
            }
            let link = SocketLink {
                writer: Some(stream),
                inbox,
                masks: false,
                rng: Rng::new(u64::from(id.0)),
                counters: Counters::default(),
                ended: false,
                ending: None,
            };
            let _ = ready.send(Accepted { id, link });
        });
        if spawned.is_err() {
            continue;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_listener_names_its_address_and_ends_with_it() {
        let mut listener = Listener::bind("127.0.0.1:0").expect("a listener");
        let url = listener.url();
        assert!(url.starts_with("ws://127.0.0.1:"), "{url}");
        assert!(listener.accept().is_none());
        drop(listener);
        // The port is free again: another listener can take it (the accepting thread ended).
        let again = Listener::bind("127.0.0.1:0").expect("a listener");
        drop(again);
    }

    #[test]
    fn an_address_nobody_listens_on_is_an_error_not_a_panic() {
        // Port 1 on the loopback: reserved, and nothing of this test listens there.
        let error = SocketLink::connect("ws://127.0.0.1:1/", 1).expect_err("nothing listens");
        assert!(error.to_string().contains("cannot connect to"), "{error}");
    }

    /// Reads a header block off `stream`: the bytes up to and with its blank line.
    fn read_header(stream: &mut TcpStream) -> Vec<u8> {
        let mut buffer = Vec::new();
        let mut chunk = [0u8; 1024];
        loop {
            let n = stream.read(&mut chunk).expect("a read");
            assert!(n > 0, "the connection closed during the handshake");
            buffer.extend_from_slice(&chunk[..n]);
            if let Some(end) = ws::header_end(&buffer).expect("a header block") {
                return buffer[..end].to_vec();
            }
        }
    }

    /// The first packet a link read within `polls` polls five milliseconds apart.
    fn first_packet(link: &mut SocketLink, polls: usize) -> Option<Vec<u8>> {
        (0..polls).find_map(|_| {
            let got = link.receive(0);
            if got.is_none() {
                std::thread::sleep(Duration::from_millis(5));
            }
            got
        })
    }

    /// The bytes a handshake reads past the end of the header are the first frames, not
    /// something to drop. A relay tells its card at once, so on a machine too busy to read
    /// the answer the moment it came the answer and the card are read together. Dropped, the
    /// card never reached the peer, it never said its hello, and the relay refused it after
    /// 300 ticks (`no hello came within 300 ticks`: the socket suites under load, 2026-12-19).
    #[test]
    fn a_frame_the_server_wrote_with_its_answer_is_read_as_the_first_packet() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a listener");
        let url = format!("ws://{}/", listener.local_addr().expect("an address"));
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("a client");
            let upgrade = ws::read_upgrade(&read_header(&mut stream)).expect("an upgrade");
            let mut written = ws::accept_response(&upgrade.key);
            written.extend_from_slice(&ws::frame(b"the card", None));
            stream
                .write_all(&written)
                .expect("the answer and the frame in one write");
            stream
        });
        let mut link = SocketLink::connect(&url, 7).expect("connected");
        // The server's end stays open while the client reads.
        let stream = server.join().expect("the server's thread");
        let got = first_packet(&mut link, 400);
        assert_eq!(
            got.as_deref(),
            Some(&b"the card"[..]),
            "the frame the server wrote with its answer was lost"
        );
        drop(stream);
    }

    /// The same from the other side: a client may write its first frame with its request,
    /// and the server's handshake must not drop it.
    #[test]
    fn a_frame_the_client_wrote_with_its_request_is_read_as_the_first_packet() {
        let mut listener = Listener::bind("127.0.0.1:0").expect("a listener");
        let url = listener.url();
        let client = std::thread::spawn(move || {
            let address = parse_url(&url).expect("an address");
            let mut stream = TcpStream::connect(address.authority()).expect("connected");
            let (request, _) = ws::upgrade_request(&address.authority(), &address.path, [3u8; 16]);
            let mut written = request;
            written.extend_from_slice(&ws::frame(b"the hello", Some([1, 2, 3, 4])));
            stream
                .write_all(&written)
                .expect("the request and the frame in one write");
            stream
        });
        let (_, mut link) = (0..400)
            .find_map(|_| match listener.accept() {
                Some(accepted) => Some(accepted),
                None => {
                    std::thread::sleep(Duration::from_millis(5));
                    None
                }
            })
            .expect("the connection is accepted");
        // The client's end stays open while the server reads.
        let stream = client.join().expect("the client's thread");
        let got = first_packet(&mut link, 400);
        assert_eq!(
            got.as_deref(),
            Some(&b"the hello"[..]),
            "the frame the client wrote with its request was lost"
        );
        drop(stream);
    }
}
