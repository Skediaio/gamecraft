//! Automation for GameCraft (layer L4): the JSON-lines protocol and the MCP server over one
//! [`Host`] (a session, the open file, the folders it may touch and optional pictures), so
//! scripts and AI agents drive everything the engine can do (`docs/control-protocol.md`,
//! `docs/agent.md`).
//!
//! Ported from VisionCraft's `crates/visioncraft-automation/src/lib.rs` (MIT), itself modelled
//! on 3DCraft's automation crate: the same envelope, method names, tool names, limits and error
//! conventions. Each ported file names its origin at the top.
//!
//! - [`rpc`]: `{"id", "method", "params"}` in, `{"id", "ok", "result" | "error"}` out.
//! - [`mcp`]: the Model Context Protocol (JSON-RPC 2.0, one message per line).
//! - [`controls`]: the host's action map (controls as data: actions, bindings, layered as the
//!   defaults, a pack's `controls.json` and the user's own overrides) and the `input.*`
//!   commands that read and change it (`docs/design/controls.md`).
//! - [`Host`]: what both run: the engine's commands plus the host's own (`file.*`,
//!   `project.*`, `pack.*`, `asset.*`, `terrain.import`, `edit.*`, `view.render`, `input.*`),
//!   one namespace and one listing
//!   ([`Host::command_docs`]), and batches. A world file finds the pack its models come from
//!   ([`find_pack_above`]: the nearest `pack.json` above it, the pack `file.open` names, the
//!   host's [`Host::with_pack`], or last the `assets/` folder an export wrote beside it with
//!   `project.export {with_assets: true}`).
//!
//! Each server is a function from one input line to at most one reply line (`handle_line`),
//! plus a loop over a reader and a writer (`serve`). No line, however malformed, makes a server
//! panic or stop. The window's control socket ([`socket`], native and Unix only) carries the
//! same JSON lines to a running window, and `mcp::serve_bridge` runs the MCP tools on that
//! window's session (`gamecraft-cli mcp --bridge PATH`). The file system is used only outside the browser: on `wasm32` there are no
//! `file.*`, `project.*`, `pack.*` or `asset.*` commands (but `project.query`, which says the
//! index is native only), and `view.render` cannot write a file.

#[cfg(not(target_arch = "wasm32"))]
mod anim;
#[cfg(not(target_arch = "wasm32"))]
mod asset_page;
#[cfg(not(target_arch = "wasm32"))]
mod assets;
mod commands;
pub mod controls;
#[cfg(not(target_arch = "wasm32"))]
pub mod cover;
#[cfg(not(target_arch = "wasm32"))]
mod detached;
pub mod docs;
#[cfg(not(target_arch = "wasm32"))]
pub mod far_cache;
mod fields;
#[cfg(not(target_arch = "wasm32"))]
mod files;
#[cfg(not(target_arch = "wasm32"))]
mod geodata;
#[cfg(not(target_arch = "wasm32"))]
mod heightmap;
mod host;
mod lines;
mod loading;
#[cfg(not(target_arch = "wasm32"))]
mod map;
pub mod mcp;
mod menu;
pub use menu::{PressBegun, Preview as MenuPreview, opens_peers};
#[cfg(not(target_arch = "wasm32"))]
mod menu_files;
#[cfg(not(target_arch = "wasm32"))]
mod model_check;
#[cfg(not(target_arch = "wasm32"))]
mod named_files;
#[cfg(not(target_arch = "wasm32"))]
mod projects;
pub mod records;
#[cfg(not(target_arch = "wasm32"))]
mod reimport;
pub mod rpc;
#[cfg(unix)]
pub mod socket;
#[cfg(not(target_arch = "wasm32"))]
mod terrain_cache;

#[cfg(not(target_arch = "wasm32"))]
pub use assets::{AssetSource, AssetWant, SoundFiles, prefab_asset_reads, prefab_assets_of};
#[cfg(not(target_arch = "wasm32"))]
pub use controls::{config_dir, user_controls_file};
/// A game's saves: the save root every save lies in and the slots a host keeps
/// (`docs/design/save.md`).
pub mod saves;
#[cfg(not(target_arch = "wasm32"))]
pub use saves::{data_dir, key as save_key};
mod settings;
pub use commands::{BatchOptions, ListQuery, Step};
#[cfg(not(target_arch = "wasm32"))]
pub use detached::Detached;
pub use docs::{CommandDoc, ParamDoc};
#[cfg(not(target_arch = "wasm32"))]
pub use files::{read_save_json, write_save_json};
pub use host::{
    Access, BodyState, CameraRequest, CycleState, DEFAULT_MAX_WORLD_BYTES, DownState, Eye, Frame,
    HandsState, Host, Indexer, LoadingRequest, MapRequest, NetBackend, PictureShadowFilter,
    Pictures, PoseAnswer, PoseRequest, ProjectIndex, Remote, RenderRequest, Rendered, SeatState,
    ShotKind, ShotState, SocketFrame, StreakState, StreamingAsk, empty_handed, hidden_body,
    streaming_json, streaming_off_json,
};
pub use lines::{Line, read_line};
#[cfg(not(target_arch = "wasm32"))]
pub use projects::{common_ancestor, find_pack_above};
#[cfg(not(target_arch = "wasm32"))]
pub use settings::user_settings_file;
#[cfg(unix)]
pub use socket::{Bridge, ControlSocket, SocketRequest};

/// Longest request line a server reads, in bytes (as 3DCraft and VisionCraft).
pub const MAX_REQUEST_BYTES: usize = 1 << 20;
/// Longest reply line a server writes, in bytes (and a reply of the control socket).
pub const MAX_REPLY_BYTES: usize = 8 << 20;
/// Most steps in one batch.
pub const MAX_BATCH_STEPS: usize = 256;

/// Standard base64 with padding (RFC 4648), for PNGs in replies.
pub fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let byte = |i: usize| u32::from(chunk.get(i).copied().unwrap_or(0));
        let n = (byte(0) << 16) | (byte(1) << 8) | byte(2);
        for (i, shift) in [18u32, 12, 6, 0].into_iter().enumerate() {
            if i <= chunk.len() {
                let index = ((n >> shift) & 63) as usize;
                out.push(char::from(ALPHABET.get(index).copied().unwrap_or(b'=')));
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn base64_matches_rfc_4648() {
        for (raw, coded) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(super::base64(raw.as_bytes()), coded);
        }
    }
}
