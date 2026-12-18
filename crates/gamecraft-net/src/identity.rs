//! Who this build is and where a server is: the engine's name as a hello states it, a world's
//! fingerprint, and the address of a server (`ws://HOST:PORT/`) as every host of the protocol
//! reads it, so the command line, the window and the page refuse one alike.

use crate::NetError;
use gamecraft_world::World;

/// The engine's name in a hello: the build that must match on both sides.
pub fn engine() -> String {
    format!("gamecraft {}", env!("CARGO_PKG_VERSION"))
}

/// The fingerprint of the project both sides opened: FNV-1a over the document's JSON.
pub fn fingerprint(world: &World) -> u64 {
    let text = world.to_json_unchecked().unwrap_or_default().into_bytes();
    text.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// Where a server is: `ws://HOST:PORT/PATH`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Address {
    /// The host, as given.
    pub host: String,
    /// The port.
    pub port: u16,
    /// The path, starting with a slash.
    pub path: String,
}

impl Address {
    /// The host and the port as a URL names them, and as a WebSocket handshake's `Host`
    /// header must.
    pub fn authority(&self) -> String {
        format!("{}:{}", self.host, self.port)
    }
}

impl std::fmt::Display for Address {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ws://{}{}", self.authority(), self.path)
    }
}

/// `ws://HOST:PORT/PATH` as the address to connect to. The port must be given: a server
/// prints the address it listens on, and a default port is one nobody chose. `wss://` (TLS)
/// is not spoken: a server is put behind a proxy that ends TLS.
pub fn parse_url(url: &str) -> Result<Address, NetError> {
    let invalid = |detail: String| NetError::Config {
        field: "url",
        detail: format!("`{url}`: {detail}"),
    };
    if url.starts_with("wss://") {
        return Err(invalid(
            "wss:// (TLS) is not spoken by this build; join the server's ws:// address, or end \
             TLS in a proxy in front of it"
                .to_string(),
        ));
    }
    let Some(rest) = url.strip_prefix("ws://") else {
        return Err(invalid(
            "a server's address is ws://HOST:PORT/, as `serve --net` and `net.host` print it"
                .to_string(),
        ));
    };
    let (authority, path) = match rest.split_once('/') {
        Some((authority, path)) => (authority, format!("/{path}")),
        None => (rest, "/".to_string()),
    };
    let Some((host, port)) = authority.rsplit_once(':') else {
        return Err(invalid(
            "give the port, as in ws://127.0.0.1:7000/".to_string(),
        ));
    };
    if host.is_empty() || port.is_empty() {
        return Err(invalid(
            "give the host and the port, as in ws://127.0.0.1:7000/".to_string(),
        ));
    }
    let port = port
        .parse::<u16>()
        .map_err(|_| invalid(format!("the port `{port}` is not one from 0 to 65535")))?;
    Ok(Address {
        host: host.to_string(),
        port,
        path,
    })
}

/// The name a seat says in its hello: the application it runs from, for `net.state`.
pub fn target() -> &'static str {
    if cfg!(target_arch = "wasm32") {
        "browser"
    } else {
        "native"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_names_its_host_its_port_and_its_path() {
        let address = parse_url("ws://127.0.0.1:7000").expect("an address");
        assert_eq!(address.to_string(), "ws://127.0.0.1:7000/");
        assert_eq!(address.authority(), "127.0.0.1:7000");
        assert_eq!(address.path, "/");
        let address = parse_url("ws://school.example:7000/play").expect("an address");
        assert_eq!(address.to_string(), "ws://school.example:7000/play");
        assert_eq!(address.host, "school.example");
        assert_eq!(address.port, 7000);
        // A host name may have a colon (IPv6): the port is what follows the last one.
        let address = parse_url("ws://[::1]:7000/").expect("an address");
        assert_eq!(address.host, "[::1]");
        assert_eq!(address.port, 7000);
        assert_eq!(parse_url("ws://[::1]:0/").map(|a| a.port), Ok(0));
    }

    #[test]
    fn an_address_that_is_not_one_is_refused_with_what_to_give() {
        for (url, word) in [
            ("", "ws://HOST:PORT/"),
            ("http://127.0.0.1:7000/", "ws://HOST:PORT/"),
            ("wss://127.0.0.1:7000/", "TLS"),
            ("ws://127.0.0.1", "port"),
            ("ws://", "port"),
            ("ws://:7000/", "host"),
            ("ws://127.0.0.1:/", "host"),
            ("ws://127.0.0.1:word/", "port"),
            ("ws://127.0.0.1:70000/", "65535"),
        ] {
            let error = parse_url(url).expect_err(url);
            assert!(error.to_string().contains(word), "{url}: {error}");
        }
    }

    #[test]
    fn the_engine_names_the_build_and_a_world_its_content() {
        assert!(engine().starts_with("gamecraft "));
        assert_eq!(target(), "native");
        let world = gamecraft_world::World::new("Fingerprint", 7);
        let before = fingerprint(&world);
        assert_ne!(before, 0);
        assert_eq!(fingerprint(&world.clone()), before);
        let other = gamecraft_world::World::new("Fingerprint", 8);
        assert_ne!(fingerprint(&other), before);
        // The CLI and the window used to work it out each: the same number.
        let text = world.to_json_unchecked().unwrap_or_default().into_bytes();
        let hand = text.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
            (h ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3)
        });
        assert_eq!(hand, before);
    }
}
