//! What a host needs of a connection besides the packets ([`Link`]): why it ended, once it
//! did, and closing it.
//!
//! A window that joined a server and a peer at a relay both ask their connection that
//! ([`crate::rollback::PeerSession`], the window's `game/net.rs`): a connection that ends
//! leaves the session, saying why, and `net.leave` closes it. A socket is one
//! ([`crate::SocketLink`], native), and the window's page is one for the browser's WebSocket
//! (`apps/gamecraft/src/web.rs`, behind this trait as behind `Link`): the same client and the
//! same peer's end run over either.

use crate::NetError;
use crate::link::{Counters, Link};

/// A [`Link`] a host can also ask why it ended, and close.
pub trait Transport: Link {
    /// Why the connection ended, once it did (the other side's close frame with its code and
    /// reason when it sent them, a stream that gave way, a connection that was never made):
    /// `None` while it stands.
    fn ended(&self) -> Option<String>;

    /// Closes the connection; one that is gone already is closed all the same. An error says
    /// why it could not.
    fn close(&mut self) -> Result<(), NetError>;

    /// What the connection counted, packets and bytes both ways (`net.state`'s `counted`).
    fn counters(&self) -> Counters {
        Counters::default()
    }

    /// Says the hello of a peer at a relay for the host, `hello`, as soon as the connection
    /// stands and the relay's card came, without waiting for a frame of the host's: a page's
    /// frames are the clock it pumps its link with, and a page on a software adapter draws
    /// one every few seconds, longer than a relay waits for a hello
    /// ([`crate::relay::HELLO_WAIT_TICKS`]). Whether the link took it: a socket did not, and
    /// the host says the hello itself when it reads the card ([`crate::PeerSession`]).
    fn greet(&mut self, hello: Vec<u8>) -> bool {
        let _ = hello;
        false
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Transport for crate::socket::SocketLink {
    fn ended(&self) -> Option<String> {
        if !self.closed() {
            return None;
        }
        Some(match self.ending() {
            Some(crate::socket::Ending::Closed(Some((code, reason)))) => {
                format!("the server closed the connection (code {code}, {reason})")
            }
            // As a browser reports a close frame without a status: 1005.
            Some(crate::socket::Ending::Closed(None)) => {
                "the server closed the connection (code 1005, )".to_string()
            }
            Some(crate::socket::Ending::Lost) | None => {
                "the connection to the server was lost".to_string()
            }
        })
    }

    fn close(&mut self) -> Result<(), NetError> {
        crate::socket::SocketLink::close(self);
        Ok(())
    }

    fn counters(&self) -> Counters {
        *crate::socket::SocketLink::counters(self)
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    /// A socket that is open ended nothing; a socket that closed on this side says so.
    #[test]
    fn an_open_socket_ended_nothing_and_a_closed_one_says_how() {
        let listener = crate::socket::Listener::bind("127.0.0.1:0").expect("a listener");
        let mut client = crate::socket::SocketLink::connect(&listener.url(), 7).expect("a socket");
        assert_eq!(client.ended(), None, "the connection stands");
        assert_eq!(Transport::counters(&client), Counters::default());
        Transport::close(&mut client).expect("closed");
        assert!(
            client
                .ended()
                .is_some_and(|why| why.contains("closed") || why.contains("lost")),
            "{}",
            client.ended().unwrap_or_default()
        );
    }
}
