//! `gamecraft-cli` beside the window's own binary, for the window's tests that play a relay
//! or a peer of the command line against the window (`kindle_isle_peers.rs`,
//! `relay_page.rs`).
//!
//! `cargo test -p gamecraft` builds the window's binaries only, never the command line's, so
//! those tests find whatever `gamecraft-cli` an earlier build left beside the window's binary
//! (the pool of a build machine is shared by every worktree). A stale one speaks another
//! protocol: a window and a command line of other versions were both seated at a relay once,
//! sent their packets for ever and received none, and the tests looked like a hang
//! (2026-12-30). So [`cli`] refuses one, with a sentence, before a test begins.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::SystemTime;

/// `gamecraft-cli`, built beside the window's own binary (`cargo test --workspace` builds it
/// for the command line's tests; alone, `cargo build --locked -p gamecraft-cli` first), or
/// where `GAMECRAFT_CLI` said at compile time.
///
/// Refused, with a sentence, when it speaks another protocol than this build
/// ([`gamecraft_net::PROTOCOL_VERSION`], as `gamecraft-cli --version` says it), and when it is
/// stale: older than one of the files cargo built it from, as cargo wrote them down beside
/// the binary ([`built_from`]). That is cargo's own list, so `cargo build -p gamecraft-cli`
/// always cures it, and a file that is not built into the command line (a `#[cfg(test)]`
/// module, a crate it does not take) never counts. Not "older than the window's binary": in
/// one build the command line is linked long before the window's test binaries, so a fresh
/// one always is, and a tolerance on the age would fail without a cure (a rebuild that
/// changes nothing moves no file). With no list to read, nothing is checked but the protocol.
pub fn cli() -> PathBuf {
    let cli = if let Some(cli) = option_env!("GAMECRAFT_CLI") {
        PathBuf::from(cli)
    } else {
        let cli = Path::new(env!("CARGO_BIN_EXE_gamecraft"))
            .parent()
            .expect("the folder of the window's binary")
            .join("gamecraft-cli");
        assert!(
            cli.is_file(),
            "`{}` is not there: build the command line first (`cargo build --locked -p \
             gamecraft-cli`)",
            cli.display()
        );
        cli
    };
    let said = Command::new(&cli)
        .arg("--version")
        .output()
        .unwrap_or_else(|e| panic!("`{} --version` could not run: {e}", cli.display()));
    let text = String::from_utf8_lossy(&said.stdout);
    let protocol = text
        .trim()
        .rsplit_once("(protocol ")
        .and_then(|(_, said)| said.strip_suffix(')'))
        .and_then(|said| said.parse::<u8>().ok());
    assert_eq!(
        protocol,
        Some(gamecraft_net::PROTOCOL_VERSION),
        "`{}` speaks protocol {:?} and the window's binary {:?} (`{}` said `{}`): rebuild it \
         (`cargo build --locked -p gamecraft-cli`); a stale command line speaks another \
         protocol, and the window's tests wait for a peer that never comes",
        cli.display(),
        protocol,
        gamecraft_net::PROTOCOL_VERSION,
        cli.display(),
        text.trim()
    );
    if let Some(built) = modified(&cli) {
        let stale = built_from(&cli)
            .into_iter()
            .filter(|source| {
                matches!(
                    modified(source),
                    Some(changed) if changed > built
                )
            })
            .map(|source| source.display().to_string())
            .collect::<Vec<String>>();
        if let Some(first) = stale.first() {
            panic!(
                "`{}` was built before `{}` changed ({} of the files cargo built it from are \
                 newer): rebuild it (`cargo build --locked -p gamecraft-cli`); a stale \
                 command line speaks another protocol, and the window's tests wait for a peer \
                 that never comes",
                cli.display(),
                first,
                stale.len()
            );
        }
    }
    cli
}

/// When `path` was last written, if the file system says.
fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).ok()?.modified().ok()
}

/// Cargo's own list of the files the command line was built from: the dep-info cargo writes
/// beside the binary (`gamecraft-cli.d` beside `gamecraft-cli`; make syntax: one rule, the
/// binary, a colon, then every file it was built from by absolute path, a space in a path
/// written `\ `): the sources of the command line and of every workspace crate it takes, and
/// what they include. Compared with the binary's own time by [`cli`]. `None` when there is
/// no such file: then nothing is checked but the protocol.
fn built_from(cli: &Path) -> Vec<PathBuf> {
    let Some(text) = std::fs::read_to_string(cli.with_extension("d")).ok() else {
        return Vec::new();
    };
    let sources = text.split_once(": ").map_or("", |(_, sources)| sources);
    // A path with a space is written with the backslash before the space (`\ `): a token
    // that ends in a backslash goes on with the next, a space between them.
    let mut files = Vec::new();
    let mut pending = String::new();
    for token in sources.split(' ').filter(|token| !token.is_empty()) {
        if let Some(whole) = token.strip_suffix('\\') {
            pending.push_str(whole);
            pending.push(' ');
        } else if pending.is_empty() {
            files.push(token.to_string());
        } else {
            pending.push_str(token);
            files.push(std::mem::take(&mut pending));
        }
    }
    // A list that ends on an escaped space: the path is kept as it was written.
    if !pending.is_empty() {
        files.push(pending);
    }
    files
        .iter()
        .filter(|source| source.starts_with('/'))
        .map(PathBuf::from)
        .collect()
}
