//! The error of this crate: a sentence whoever sent the bytes, or whoever configured the
//! server, can act on. Nothing here panics on input (AGENTS.md, *Never crash*).

use std::fmt;

/// What went wrong with a packet, a link or a configuration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NetError {
    /// The bytes end before the value named by `what` is complete.
    Truncated {
        /// The value that was being read.
        what: &'static str,
        /// The offset at which more bytes were needed.
        at: usize,
        /// How many bytes there are.
        len: usize,
    },
    /// The bytes do not describe a packet of this protocol.
    Malformed {
        /// The value that was being read.
        what: &'static str,
        /// What is wrong with it, and what would be right.
        detail: String,
    },
    /// A size or a count is above its cap.
    TooLarge {
        /// What is too large.
        what: &'static str,
        /// Its size.
        size: usize,
        /// The cap.
        max: usize,
    },
    /// The packet is of another protocol version.
    Version {
        /// The version the packet states.
        got: u8,
        /// The version this build speaks.
        want: u8,
    },
    /// No client with this id is connected.
    UnknownClient(u32),
    /// A client with this id is connected already.
    ClientExists(u32),
    /// A field of a configuration is outside what it may be.
    Config {
        /// The field.
        field: &'static str,
        /// What it is, and what it may be.
        detail: String,
    },
    /// The client's prediction could not go on: why, as a sentence.
    Predict(String),
    /// No seat has this number.
    UnknownSeat(u32),
    /// A peer's script (`script::Script`) is not one: the sentence says which record and what
    /// is wrong with it.
    Script(String),
    /// The session cannot do what was asked: the sentence says why and what to do.
    Session(String),
}

impl fmt::Display for NetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NetError::Truncated { what, at, len } => write!(
                f,
                "the packet ends in the middle of {what}: {len} bytes, and more were needed at \
                 byte {at}; it was cut on the way or is not a packet of this protocol"
            ),
            NetError::Malformed { what, detail } => {
                write!(f, "the packet's {what} is malformed: {detail}")
            }
            NetError::TooLarge { what, size, max } => {
                write!(f, "{what} is {size}, above the cap of {max}")
            }
            NetError::Version { got, want } => write!(
                f,
                "the packet is of protocol version {got}; this build speaks version {want}: \
                 run the same engine version on the server and on the client"
            ),
            NetError::UnknownClient(id) => write!(
                f,
                "no client {id} is connected; add it with Server::add_client first"
            ),
            NetError::ClientExists(id) => write!(
                f,
                "client {id} is connected already; remove it with Server::remove_client first, \
                 or give the new client another id"
            ),
            NetError::Config { field, detail } => {
                write!(f, "the configuration's `{field}` is invalid: {detail}")
            }
            NetError::Predict(why) => write!(f, "the prediction cannot go on: {why}"),
            NetError::UnknownSeat(seat) => {
                write!(
                    f,
                    "no seat {seat}; net.state lists the seats of the session"
                )
            }
            NetError::Script(why) => write!(f, "{why}"),
            NetError::Session(why) => write!(f, "{why}"),
        }
    }
}

impl std::error::Error for NetError {}
