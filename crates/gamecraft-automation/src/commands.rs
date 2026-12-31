//! What both protocols run: every command of the engine's [`Session`] plus the host's own
//! (`file.*`, `view.render`, the network's, the project's), one namespace with one listing,
//! and batches. The history of the document (`edit.undo`, `edit.redo`) is the engine's own
//! since 2026-12-11 (`gamecraft-engine/src/edit_cmds.rs`): the host lists whether it can run,
//! as for every command, and never sends it to a server.
//!
//! Ported from the host-command and batch parts of VisionCraft's
//! `crates/visioncraft-automation/src/commands.rs` (MIT). Adapted: the host's commands are
//! [`CommandSpec`]s like the engine's, so their parameters are checked the same way and listed
//! in the same shape (scope `host`); there is no agent log, catalogue or model geometry.

use crate::docs::{CommandDoc, from_spec};
use crate::fields::{Fields, describe, shorten};
use crate::host::{
    BodyState, CameraRequest, Eye, Host, PictureShadowFilter, PoseRequest, RenderRequest,
    SocketFrame, StreakState, StreamingAsk, streaming_json, streaming_off_json,
};
#[cfg(not(target_arch = "wasm32"))]
use crate::projects::PackAssets;
use crate::{MAX_BATCH_STEPS, base64};
use gamecraft_engine::spec::nearest;
use gamecraft_engine::{CommandError, CommandSpec, ParamType as T, Session, param, spec};
use gamecraft_project::DEFAULT_CELL_SIZE_M;
use gamecraft_project::cells::MAX_AREA_CELLS;
use gamecraft_project::streaming::{
    DEFAULT_BAND_M, DEFAULT_BUDGET_BYTES, DEFAULT_CELLS_PER_FRAME, DEFAULT_RADIUS_M,
    MAX_BUDGET_BYTES, MAX_MEMORY_BYTES,
};
use gamecraft_world::{CameraMode, EntityId, World, WorldCamera, limits::EXPOSURE_STOPS_MAX};
use serde_json::{Map, Value, json};
#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;

/// Smallest and largest side of a picture, pixels.
const PICTURE_MIN_SIDE: u64 = 16;
const PICTURE_MAX_SIDE: u64 = 4096;
/// Default picture size of `view.render`, pixels.
const RENDER_DEFAULT_WIDTH: u64 = 960;
const RENDER_DEFAULT_HEIGHT: u64 = 540;
/// Vertical field of view of a `camera` when it gives none, and its limits, degrees.
const DEFAULT_FOV_Y_DEG: f64 = 60.0;
const MIN_FOV_Y_DEG: f64 = 1.0;
const MAX_FOV_Y_DEG: f64 = 179.0;
/// Distance of a third-person camera when `follow` gives none, and its limits, metres.
const DEFAULT_FOLLOW_DISTANCE_M: f64 = 6.0;
const MIN_FOLLOW_DISTANCE_M: f64 = 0.5;
const MAX_FOLLOW_DISTANCE_M: f64 = 1000.0;

/// Commands that replace the session or step through its history: they cannot be part of an
/// atomic batch.
const NOT_ATOMIC: [&str; 8] = [
    "file.new",
    "file.open",
    "edit.undo",
    "edit.redo",
    "project.new",
    "project.open",
    "pack.add_dependency",
    "sim.load",
];

/// Wall-clock milliseconds to a tenth; `null` where there is no clock (the browser).
pub(crate) struct Stopwatch(#[cfg(not(target_arch = "wasm32"))] std::time::Instant);

impl Stopwatch {
    /// Starts measuring.
    pub fn start() -> Self {
        Self(
            #[cfg(not(target_arch = "wasm32"))]
            std::time::Instant::now(),
        )
    }

    /// Milliseconds since [`Stopwatch::start`], as JSON.
    pub fn ms(&self) -> Value {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let ms = self.0.elapsed().as_secs_f64() * 1000.0;
            json!((ms * 10.0).round() / 10.0)
        }
        #[cfg(target_arch = "wasm32")]
        Value::Null
    }
}

// ----------------------------------------------------------------------------- the specs

/// A host command: not an undo step of its own, scope `host` in the listing.
pub(crate) fn host_spec(
    name: &str,
    label: &str,
    summary: &str,
    params: Vec<gamecraft_engine::ParamSpec>,
    result: &str,
    example: Value,
) -> CommandSpec {
    let mut s = spec(name, label, summary, params, result, example);
    s.undoable = false;
    s
}

/// What makes the answer of the host's command `id` smaller, as a sentence for a reply over the
/// limit: the parameters it lists in parts with. `None` for a command that has no pages.
fn smaller(id: &str) -> Option<String> {
    let spec = host_specs().into_iter().find(|spec| spec.name == id)?;
    let has = |name: &str| spec.params.iter().any(|p| p.name == name);
    if !has("limit") {
        return None;
    }
    const NARROWS: [&str; 7] = ["limit", "after", "short", "pack", "kind", "path", "unused"];
    let names: Vec<String> = NARROWS
        .into_iter()
        .filter(|name| has(name))
        .map(|name| format!("`{name}`"))
        .collect();
    Some(format!(
        "ask {id} for less at a time with {}",
        names.join(", ")
    ))
}

/// How to get a reply that went over the limit: with the parameters of `command`, when it lists
/// in parts.
pub(crate) fn ask_for_less(command: Option<&str>) -> String {
    command.and_then(smaller).unwrap_or_else(|| {
        "ask for less at a time (a filter, a smaller limit, fewer batch steps, a smaller picture, \
         a path)"
            .to_string()
    })
}

/// The host's own commands, in the shape of the engine's specs.
pub(crate) fn host_specs() -> Vec<CommandSpec> {
    let specs = vec![
        host_spec(
            "graph.state",
            "Graph State",
            "Says what the pictures play for the locomotion of a character at their last \
             picture, or what a window's latest frame played, as the renderer has it: the state \
             machine (the engine's own or the one the character's model names), the states still \
             playing with their shares and clocks (the last is the one now), and the parameters \
             it was fed. Needs pictures (the command line's renderer) or a window's own frames, \
             which answer first where a host has both. With `graph: \"behaviour\"` it says, from \
             the simulation and without pictures, what the character's behaviour decides with: \
             the machine (the engine's own or the one the behaviour names), the state it is in \
             (its `clip` is what it does), what the last step was fed and what it found odd; \
             while not playing there is no state. The document does not change.",
            vec![
                param("entity", T::Entity, "The character: its id or name.").required(),
                param(
                    "graph",
                    T::String,
                    "`behaviour`: the character's behaviour machine, from the simulation. Left \
                     out: the locomotion the pictures play.",
                )
                .allowed(&["behaviour"]),
            ],
            "{entity, machine, layers: [{id, name, clip, share, time_s, since_s}], parameters: \
             {name: value}, rate, fading, problems; with graph \"behaviour\": graph, own, \
             refused}",
            json!({"entity": "Scout"}),
        ),
        host_spec(
            "view.render",
            "Render",
            "Draws the current world (the running world while playing) to a PNG: the whole \
             world framed or using its camera settings, with a `camera` override, or following \
             an entity (`follow`); give at most one override. With `path` the \
             picture is written to a .png file inside the write root, otherwise it comes back as \
             base64 (over MCP as an image block). Needs a renderer; the document does not \
             change.",
            vec![
                param(
                    "path",
                    T::String,
                    "A .png file inside the write root; left out, the picture is in the answer.",
                ),
                param("width", T::Integer, "Picture width, 16 to 4096.")
                    .unit("px")
                    .default(json!(RENDER_DEFAULT_WIDTH)),
                param("height", T::Integer, "Picture height, 16 to 4096.")
                    .unit("px")
                    .default(json!(RENDER_DEFAULT_HEIGHT)),
                param(
                    "camera",
                    T::Object,
                    "{\"entity\": id or name}: a camera of the world (an entity with a camera \
                     component: at its position, looking where it faces, with the component's \
                     field of view; entity.find {\"component\": \"camera\"} lists them). Or \
                     {\"position\": [x, y, z], \"target\": [x, y, z], \"fov_y_deg\": 1 to 179 = \
                     60}: a camera at position looking at target, metres and degrees. A camera.set object is also accepted as a \
                     one-picture override. Supply `mode` for fixed, follow or top_down.",
                ),
                param(
                    "follow",
                    T::Object,
                    "{\"entity\": id or name, \"view\": \"first_person\"|\"third_person\" = \
                     \"third_person\", \"distance_m\": 0.5 to 1000 = 6, \"held_view\": \
                     \"raised\", \"focus\": 0 to 1}: through the entity's eyes, or behind it at distance_m \
                     (third_person only); held_view (first_person only) looks through what the \
                     character carries, raised as the window's raise_held key raises it: the \
                     field of view narrowed, the overlay and the compass face over the picture \
                     (design/held-weapon.md, *Held view*). Through the eyes of a running \
                     character the picture looks where its player looks, up and down too \
                     (`pitch_deg` with `head_pitch_deg` of sim.input). Through its eyes the picture is the \
                     aimed one while its stored input holds `aiming`: the field of view \
                     narrowed as the window narrows it, and magnified by the `aim_zoom` of the \
                     mounts of the weapon it holds (attachment.add; design/attachments.md, *What \
                     an attachment changes about its weapon*). Focus (first_person only) sets the \
                     visual focus amount, not simulation input. Or {\"map\": name | {sheet: name, \
                     centre_m: [x, z], zoom: 1 to 8, cursor_px: [x, y], entity: id or name, \
                     compass_at_m: [x, z], notes: {strokes: [[[x, z], ...]], markers: [{at: [x, \
                     z], text}]}, ruler_m: [[x, z], [x, z]], protractor_m: [[x, z], [x, z]]}}: a \
                     picture of the map screen over that sheet of the project's packs (map.list \
                     names them), its grid, the notes and tools given, the compass of what the \
                     entity carries laid where asked, and the grid reference under the cursor in \
                     its font (design/map.md); the world is not seen.",
                ),
                param(
                    "time_s",
                    T::Number,
                    "The animation clock (wind, water), at least 0; the simulation's time while \
                     playing, else 0.",
                )
                .unit("s"),
                param(
                    "shadow_filter",
                    T::String,
                    "How the sun's shadows are filtered in this picture, over the highest \
                     quality's 9 taps: hard is one comparison tap (the sharpest edge); pcf4 and \
                     pcf9 are fixed 2x2 and 3x3 grids a few shadow texels wide; pcf16 spreads 16 \
                     taps (a disk, never narrower than 1.5 shadow texels) over `shadow_radius_m` \
                     metres in the world (0.03 unless given), the same penumbra in every cascade; \
                     pcss (percentage-closer soft shadows) spreads the same 16 taps over a \
                     penumbra that grows with the distance between a receiver and its occluder, \
                     sharp where a caster meets its shadow, at most `shadow_radius_m` metres \
                     (0.15 unless given). A picture with a filter of its own keeps the finest \
                     levels of plants twice as far.",
                )
                .allowed(&["hard", "pcf4", "pcf9", "pcf16", "pcss"]),
                param(
                    "shadow_radius_m",
                    T::Number,
                    "The penumbra's radius in the world for this picture, 0 to 1 metres: only \
                     pcf16 and pcss spread over one, so it needs one of those in `shadow_filter`.",
                )
                .unit("m"),
                param(
                    "hud",
                    T::String,
                    "The id of a HUD profile to draw over the picture (hud.list shows them; \
                     `builtin` is the engine's own): what the profile shows for the character \
                     the picture follows (the first character of the world without `follow`), \
                     as hud.state reports it, drawn in the window's way, and the answer's `hud` \
                     says {profile, for, drawn}. A camera that follows a vehicle shows the HUD \
                     of the character seated in it that the view belongs to, as the window \
                     does: the player's character (the world's first) when it sits in it, else \
                     the driver's, else the first occupied seat's; a vehicle nobody sits in, the \
                     player's on foot (no dashboard). A screen (`ui`) is drawn in its place: \
                     the two are not asked together. Left out: no HUD (design/hud.md).",
                ),
                param(
                    "loading",
                    T::Object,
                    "A loading screen in the picture's place, without loading anything: \
                     {screen?, stage?, done?, total?, fraction?, error?, title?, elapsed_s?}. \
                     `screen` is a loading screen's id (the project's `default` unless given: a \
                     pack's loading/default.json, else the engine's); `stage` one of project, connect, \
                     snapshot, start, files, models, ground, plan, plants, scene, pipelines, done \
                     (plants unless given) with `done` of `total`; `fraction` 0 to 1 (else what a window \
                     opening a world shows at that stage); `error` a sentence, drawn with the \
                     Back button; `title` the game's name (the world's unless given); \
                     `elapsed_s` picks the tip. Nothing of the world is drawn, and the \
                     answer's `loading` says {screen, stage, fraction, error, drawn}. Not with \
                     `hud` or `ui` (design/hud.md, Loading screens).",
                ),
                param(
                    "ui",
                    T::String,
                    "A screen of the window to draw over the picture: \"inventory\", the \
                     inventory screen of the character `for` with the container `other` (or the \
                     ground within reach) as ui.state reports it, drawn in the window's way with \
                     the pack's layout (design/ui.md); or a menu's id as ui.state's `menu` and \
                     menu.list give them (the engine's `pause`, `settings`, `start`, a pack's \
                     own), its first screen with the host's controls as ui.state reports it, \
                     open or not; with `screen`, that screen of it. The answer's `ui` says \
                     {screen, menu, drawn}: the inventory screen's items, a menu's rows (its \
                     buttons, lists, sliders, the controls, the refusal; what fits the picture \
                     is the renderer's). Left out: no screen.",
                ),
                param(
                    "screen",
                    T::String,
                    "The screen of the menu `ui` names, its id as ui.state's `screen` gives \
                     it: a menu of several screens (a game's start menu with a Host screen and \
                     a Join screen) is drawn on the screen a person opened, with what the open \
                     menu remembers when it is that menu on that screen. Left out: the menu's \
                     first screen. It goes with the id of a menu only: the inventory screen has \
                     no screens, and without `ui` there is nothing to name a screen of.",
                ),
                param(
                    "menu_state",
                    T::Object,
                    "With a menu's `ui`: the state to draw it in, for a preview of how it \
                     looks (design/ui.md, Make your own menu): {selected, hover, pressed, busy, \
                     confirm} each a row, an element's id as ui.state lists it or {element, \
                     row}; `result` {element, ok, text}, the line under the item; `notice` \
                     {text, ok}, a notice drawn over the picture. Left out: the menu as it is.",
                ),
                param(
                    "for",
                    T::Entity,
                    "With `ui`: the character whose screen it is, its id or name. Default: the \
                     open screen's, else the character the picture follows, else the first \
                     character of the world.",
                ),
                param(
                    "other",
                    T::Entity,
                    "With `ui`: the container of the other pane, its id or name, within the \
                     character's reach. Default: the open screen's when it is that character's, \
                     else the ground within reach.",
                ),
                param(
                    "exposure",
                    T::Number,
                    "This picture's exposure compensation in stops on top of the automatic \
                     exposure (which follows the sun), -8 to 8: +1 is one stop brighter, -1 one \
                     stop darker, so what is dark in the sun stays dark. It takes the place of \
                     the world's (`environment.set`) for this picture only; left out, the world's.",
                )
                .unit("EV"),
            ],
            "{mime: \"image/png\", base64, width, height, shadow: {filter, radius_m} | null, \
             exposure: stops, held?: {obstructed_m, drawn_back_m, raised_deg, lifted_m?} (first \
             person, while a simulation runs: what keeps the held weapon out of the solid in \
             front of the eye and off the ground, as in the window: how far its muzzle would go \
             past its clearance into the solid, how far it is drawn back and turned up, and how \
             far the ground under its muzzle lifts it; absent when nothing is in its way), \
             ...the renderer's info}, or with path \
             {path, bytes, width, height, shadow, exposure, held?, ...the renderer's info}",
            json!({"width": 320, "height": 180, "follow": {"entity": "Scout", "view": "third_person", "distance_m": 8}}),
        ),
        host_spec(
            "net.state",
            "Network State",
            "Everything the network session this host takes part in knows, as JSON \
             (docs/design/networking.md). On a server: per seat its role (`player`, \
             `spectator`, `game_master`), its state (`connected`, `absent`), the entities it \
             plays, how long it has been silent, its inputs (buffered, applied in their tick, \
             missing when their tick came), its reliable channel (units pending and resent), \
             the edits of the document and the records of moving entities it was sent, and \
             the replication's packets, bytes, relevant entities and the records the byte \
             budget deferred; besides, the journal's length, the hellos refused and the bad \
             packets, how many messages it was sent and how often the host changed its role. \
             Besides, the journal's length, the hellos refused, the bad packets, the messages \
             sent to the seats and those dropped, and the role changes. On a client: its seat \
             and role, the server's clock and how far ahead its inputs are buffered, what it \
             holds, how many messages came and how often its role was changed, and the messages \
             that still show. On a peer of a session of peers (docs/design/rollback.md): its \
             seat, the tick, the characters it plays, what it knows of every peer and whether \
             it waits for one, the confirmed tick, the ticks predicted, stepped again and the \
             rollbacks counted, the hashes checked and matched, the last desync and the packets; \
             `mode` says how the peers meet: `loopback` when the host's own transport carries \
             the packets (net.send, net.receive), `relay` when a relay does (net.open {relay}), \
             and then the phase of the connection, the relay's address, why it ended once it \
             did and what the link counted. A host that takes part in no session refuses it, \
             saying so. The document does not change.",
            vec![],
            "{role: \"server\", tick, engine, fingerprint, seats: [{seat, name, role, state, \
             connection, target, entities, joined_tick, silent_ticks, rtt_ms, inputs, channel, \
             document, requests, bad_packets, bad_messages, replication, notices_sent, \
             role_changes}], connections, journal, document_edits, refused, bad_packets, notices, \
             notices_dropped, role_changes} or {role: \"client\", state, seat, seat_role, \
             entities, server_tick, input_depth, inputs_pending, held, document, channel, \
             replication, bad_packets, bad_messages, role_changes, notices_received, messages}",
            json!({}),
        ),
        host_spec(
            "net.host",
            "Host a Session",
            "Serves the world this host plays to clients over the network \
             (docs/design/networking.md, *Transport*, step 5): from now on clients join it \
             with net.join (a window, a page with `?net=`, `gamecraft-cli join`), each is \
             given a character that is free, and the world goes on being played and edited \
             here, as it was. A host that plays a character of its own (a window's player) \
             keeps it, so no seat is given it; with `play` false the host only serves and \
             watches, and every character is the seats' (the warden's window of a game whose \
             players are all at the seats). \
             The server is the one `gamecraft-cli serve --net` runs. `port` 0 (the default) \
             takes any free port of this machine; the world is served on 127.0.0.1, so only \
             this machine reaches it unless the host says otherwise. A host that serves \
             already, or that joined, refuses it: net.leave first. The answer says where, and \
             whether it plays: `{url, port, play}`. The world does not change; net.state and \
             net.profile tell what the server knows.",
            vec![
                param(
                    "port",
                    T::Integer,
                    "The port to serve on, 0 to 65535. Default 0: any free port.",
                )
                .default(json!(0)),
                param(
                    "play",
                    T::Boolean,
                    "Whether this host plays a character of its own while it serves, as a \
                     window plays its player: that character is kept from the seats. False: it \
                     only serves and watches, and every character is the seats'. Default \
                     true.",
                )
                .default(json!(true)),
            ],
            "{url, port, play}",
            json!({"port": 0}),
        ),
        host_spec(
            "net.open",
            "Open a Session of Peers",
            "Opens a session of peers for the world this host plays (docs/design/rollback.md): \
             from now on this host is seat 0 of `peers` (2 to 4) peers that all simulate the \
             whole world, exchange input records only, predict the records that are late and \
             step again from a snapshot when they differ. This peer plays `entities` (by id or \
             name); left out, it plays the seat's character: the seat-th one in id order that \
             stands on its own. A record sent with sim.input is for the tick `input_delay_ticks` \
             (0 to 8, default 2) ahead, and each peer predicts the others' until theirs arrive. \
             The transport is the host's own: net.send takes the packets to carry to each peer, \
             net.receive hands one in, net.peer.joined and net.peer.left say who is there; or, \
             with `relay`, a relay's: the server process in its relay role \
             (`gamecraft-cli serve --relay`, docs/design/rollback.md, *The relay*) that the \
             peers meet over sockets and that forwards their packets without simulating. Its \
             handshake refuses another world, build, peers count, delay or a taken seat with a \
             sentence, the session starts at an agreed tick once every seat said hello (or a \
             peer that joins late replays the confirmed ticks), and from then on net.send and \
             net.receive are refused: the relay carries the packets. A host without a socket \
             refuses `relay`. The world plays as it did (sim.step steps one tick a frame, \
             sim.input is for this peer's characters only; nothing steps before the relay says \
             start, and a peer that does not run yet says so in net.state's `phase`). sim.step \
             steps one tick a frame, and none while this peer stands more than `pace` ticks \
             ahead of the peer furthest behind: it waits for it, so a slow peer's input is never \
             let go; a host may set its own pace, and a peer that falls behind anyway gives the \
             record with the controls let go for the ticks it steps without input (counted \
             `ungiven_ticks`, and `repeats` per link on the others: net.state's `warning` says \
             it in a sentence); \
             net.state and net.profile tell what the session knows. Nothing playing refuses it: \
             sim.start first. A host already in a session (of peers, serving or joined) refuses \
             it: net.leave first. The answer is this peer's first net.state.",
            vec![
                param(
                    "peers",
                    T::Integer,
                    "How many peers the session has, 2 to 4. Default 2.",
                )
                .default(json!(2)),
                param(
                    "input_delay_ticks",
                    T::Integer,
                    "The ticks a peer's own input is delayed by, 0 to 8: what a peer waits to \
                     hide the latency of the link. Default 2.",
                )
                .default(json!(2)),
                param(
                    "pace",
                    T::Integer,
                    "The pace: how many ticks a peer may stand ahead of the one furthest \
                     behind before it steps nothing for a frame and waits, 0 to 8; 0 is off. \
                     Default 2, the threshold at which a peer that is behind gives no input, so \
                     beside peers that keep the pace no peer falls behind it and every record is \
                     given for its tick; the session then plays at the pace of the slowest, as \
                     rollback engines do with their frame advantage. Peers that keep up are \
                     never behind each other, whatever the link's delay. A peer's pace is its \
                     own: the others are not told, and one that steps on regardless leaves a \
                     slow peer behind, whose input is then let go while it catches up \
                     (net.state says so in `warning`).",
                )
                .default(json!(2)),
                param(
                    "entities",
                    T::Array,
                    "The characters this peer plays, by id or name. Default: the seat's \
                     character, the seat-th one in id order that stands on its own.",
                ),
                param(
                    "relay",
                    T::String,
                    "The relay's address, ws://HOST:PORT/ (gamecraft-cli serve --relay): the \
                     peers meet there over this host's socket. It must seat `peers` peers and \
                     share `input_delay_ticks`, or it refuses this peer, saying what differs. \
                     Left out: the host's own transport carries the packets (net.send, \
                     net.receive).",
                ),
                param(
                    "name",
                    T::String,
                    "This peer's name at the relay, 1 to 64 characters (net.state of every peer \
                     shows it). Default: `peer`.",
                ),
                param(
                    "token",
                    T::Integer,
                    "The token the relay's welcome gave the holder of this seat, when this peer \
                     comes back on the seat it left: a late join on a seat that was used \
                     before. Left out or 0: a new peer (refused for a seat that was taken \
                     before: it is another player's).",
                ),
            ],
            "{role: \"peer\", mode, seat, peers, tick, own, input_delay_ticks, pace_ticks, \
             window_ticks, confirmed_tick, waiting_for, pacing_for, warning, desync, \
             beyond_window, records_beyond_window, asked, last_rollback, frames, \
             predicted_ticks, rollbacks, resimulated_ticks, \
             late_inputs, ungiven_ticks, pace_waits, catch_up_ticks, hash_checks, \
             hash_matched, hash_unverified, packets_sent, packets_received, bad_packets, \
             stale_packets, links: [{seat, joined, left, known_tick, acked_tick, \
             confirmed_tick, seen, behind, repeats, entities}]}",
            json!({"peers": 2}),
        ),
        host_spec(
            "net.join",
            "Join a Session",
            "Joins a session with this host's world: a server's, as a client, or a session of \
             peers' at a seat. With `url`: the server that serves this host's world \
             (docs/design/networking.md, step 5), the same world file or project and the same \
             engine build; the client is seated, is given a character, shows the world as the \
             server has it and plays its character; from then on the world's commands sent to \
             this host go to the server as requests (their answer comes back as a line that \
             names the request), and none runs here: the world is the server's. A seat this \
             client held before it dropped is returned to with `seat`. With `seat` 1 or more: \
             the session of peers net.open describes (docs/design/rollback.md), which that peer \
             opened, at that seat; `peers`, `input_delay_ticks`, `pace` and `entities` are \
             net.open's. \
             With `url` and `peers` the url is a relay's (net.open's `relay`): the peers meet \
             there over this host's socket, and a session that runs already is joined late, by \
             replaying the records of its confirmed ticks to the others' hash; on the seat \
             this peer left, with the `token` of its welcome. With no `url` and no `seat`: \
             back on the seat this host held last at a relay, which is still its player's \
             (the window keeps the relay's address and the token; a host that keeps none \
             refuses, naming both parameters). A host that \
             serves or joined already refuses it: net.leave first. The answer is the first \
             net.state; net.profile shows what the link counted. The world here does not \
             change.",
            vec![
                param(
                    "url",
                    T::String,
                    "The server's address, ws://HOST:PORT/; with `peers`, the relay's. Left \
                     out: a session of peers is joined at `seat`; left out with `seat` too: \
                     back on the seat this host held last (the window's).",
                ),
                param(
                    "seat",
                    T::Integer,
                    "The seat: of a server, the one to return to, as net.state listed it when \
                     this client held it (default: a new seat); of a session of peers, the one \
                     to take, 1 or more (required).",
                ),
                param(
                    "peers",
                    T::Integer,
                    "Of a session of peers: how many peers it has, 2 to 4. Default 2.",
                )
                .default(json!(2)),
                param(
                    "input_delay_ticks",
                    T::Integer,
                    "Of a session of peers: the ticks a peer's own input is delayed by, 0 to 8 \
                     (net.open). Default 2.",
                )
                .default(json!(2)),
                param(
                    "pace",
                    T::Integer,
                    "Of a session of peers: how many ticks this peer may stand ahead of the one \
                     furthest behind before it waits, 0 to 8, 0 off (net.open). Default 2.",
                )
                .default(json!(2)),
                param(
                    "entities",
                    T::Array,
                    "Of a session of peers: the characters this peer plays, by id or name. \
                     Default: the seat's character (net.open).",
                ),
                param(
                    "name",
                    T::String,
                    "Of a peer at a relay: its name there, 1 to 64 characters. Default: `peer`.",
                ),
                param(
                    "token",
                    T::Integer,
                    "Of a peer at a relay: the token its welcome gave the holder of the seat, \
                     to come back on the seat it left as a late joiner. Left out or 0: a new \
                     peer (refused for a seat that was taken before: it is another player's).",
                ),
            ],
            "{role: \"client\", state, seat, url} or {role: \"peer\", mode, seat, peers, tick, ...} \
             (net.open's answer)",
            json!({"url": "ws://127.0.0.1:7000/"}),
        ),
        host_spec(
            "net.leave",
            "Leave the Session",
            "Leaves the network session: a server stops serving and lets its seats go (their \
             clients are told the connection closed), a client closes its connection and its \
             seat goes absent, a peer of a session of peers leaves it (its character keeps \
             its records; at a relay its connection closes and the others are told). The world \
             goes on here as it was: a client's window plays its \
             own again from its document. A host in no session refuses it. The document does \
             not change.",
            vec![],
            "{left: \"server\" | \"client\" | \"peers\"}",
            json!({}),
        ),
        host_spec(
            "net.profile",
            "Link Profile",
            "What the network session's link counted, as JSON, for whoever wants to know how \
             the connection behaves: on a client the packets and bytes both ways, the round \
             trip in milliseconds as the echo packets measure it, how far ahead its inputs \
             are stamped and how far behind the newest state it shows the others, and the \
             prediction (ticks predicted, server states that matched it, corrections and the \
             ticks stepped again after one); on a server the same per seat; on a peer of a \
             session of peers what it counted: frames, ticks predicted, rollbacks, ticks \
             stepped again, late records, hashes checked, matched and unverified, and the \
             packets sent, received, stale and bad; at a relay also its phase and what its \
             link counted. A host in no session refuses it. The \
             document does not change.",
            vec![],
            "{role, url, bytes: {sent, received}, packets: {sent, received}, rtt_ms, ...} on a \
             client with {seat, state, lead_ticks, interp_ticks, render_tick, server_tick, \
             prediction: {predicted, matched, corrected, resimulated, dropped, restarts}, \
             echoes: {sent, measured, answered}}; on a server with {seats: [{seat, state, \
             rtt_ms, bytes, packets}]}",
            json!({}),
        ),
        host_spec(
            "net.peer.joined",
            "Peer Joined",
            "Says of the session of peers this host is in that the peer at `seat` joined, as \
             the host's own transport heard its handshake (docs/design/rollback.md): it plays \
             `entities`, or else the seat's character, as net.open says. From then on its \
             packets are net.receive's and its records count. A host in no session of peers \
             refuses it, and so does one whose transport is a relay's (net.open {relay}): it \
             says who joined itself. The document does not change.",
            vec![
                param("seat", T::Integer, "The seat the peer takes, 1 or more.").required(),
                param(
                    "entities",
                    T::Array,
                    "The characters it plays, by id or name. Default: the seat's character.",
                ),
            ],
            "{seat, entities}",
            json!({"seat": 1, "entities": ["Walker"]}),
        ),
        host_spec(
            "net.peer.left",
            "Peer Left",
            "Says of the session of peers this host is in that the peer at `seat` left, as the \
             host's own transport heard it: its characters keep the records they have, nothing \
             waits for it and its seat is free for a peer that joins again. A host in no \
             session of peers refuses it, and so does one whose transport is a relay's (net.open \
             {relay}): it says who left itself. The document does not change.",
            vec![param("seat", T::Integer, "The seat that left.").required()],
            "{seat, left: true}",
            json!({"seat": 1}),
        ),
        host_spec(
            "net.send",
            "Packets to Send",
            "Takes the packets the session of peers made for its peers since the last call, \
             one per peer per frame (docs/design/rollback.md): the tick this peer stepped to, \
             what it acknowledges of the peer's records, the records the peer is not known to \
             hold, and the hash of the newest confirmed tick. The host's own transport carries \
             each to its peer, that hands it in with net.receive. A host in no session of \
             peers refuses it, and so does one whose transport is a relay's (net.open \
             {relay}): the relay carries the packets. The document does not change.",
            vec![],
            "{packets: [{seat, packet: {tick, ack, inputs: [{tick, records: [{entity, input}]}], \
             confirmed: {tick, hash} | null}}]}",
            json!({}),
        ),
        host_spec(
            "net.receive",
            "Packet Received",
            "Hands the session of peers a packet that came from the peer at `seat`, as the \
             host's transport received it (net.send's shape). It is read before the next step: \
             a packet of a tick a newer one covered is stale, one that is not a peer's packet \
             is bad, both counted in net.state and never a panic; a record for a tick already \
             stepped on a prediction makes this peer step again from its snapshot. A packet \
             that is not one is refused here. A host in no session of peers refuses it, and so \
             does one whose transport is a relay's (net.open {relay}): the relay hands the \
             packets in. The document does not change.",
            vec![
                param("seat", T::Integer, "The seat the packet came from.").required(),
                param(
                    "packet",
                    T::Object,
                    "The packet as the peer sent it: {tick, ack, inputs, confirmed}.",
                )
                .required(),
            ],
            "{seat, queued: true}",
            json!({"seat": 1, "packet": {"tick": 0, "ack": 0, "inputs": [], "confirmed": null}}),
        ),
        host_spec(
            "net.role",
            "Network Role",
            "Gives a seat of the session this host serves a role: what it may send from now \
             on (docs/design/networking.md, *Game masters and rights*; each command's `right` \
             in engine.commands). A `game_master` changes and directs the world with the \
             world's commands, a `player` acts for its own characters, a `spectator` only \
             asks. A seat made a player that plays nothing is given the first free character, \
             or the change is refused. The seat's client is told at once, reliably, and reports \
             the new role in net.state. Only the host that serves the session gives roles; the \
             document does not change.",
            vec![
                param("seat", T::Integer, "The seat, as net.state lists it.").required(),
                param("role", T::String, "The role.")
                    .allowed(&["player", "spectator", "game_master"])
                    .required(),
            ],
            "{seat, role, entities}",
            json!({"seat": 1, "role": "game_master"}),
        ),
        host_spec(
            "net.kick",
            "Send Away",
            "Sends a seat of the session this host serves away: its client is told why, its \
             connection and seat are dropped and its token no longer brings it back. The \
             characters it played stay in the world. Only the host that serves the session \
             sends seats away; the document does not change.",
            vec![
                param("seat", T::Integer, "The seat, as net.state lists it.").required(),
                param(
                    "reason",
                    T::String,
                    "What the client is told, at most 200 characters. Default: none given.",
                ),
            ],
            "{seat, kicked: true}",
            json!({"seat": 1, "reason": "the round is over"}),
        ),
        host_spec(
            "net.save",
            "Save Server",
            "The save of the session this host serves (docs/design/networking.md, *Joining \
             late, dropping, coming back*): ends the journal's epoch and writes it to \
             `epoch-NNNN.json` in `dir`, inside the write root, as journal.epoch does. The \
             epochs of a dir, replayed in order (`gamecraft-cli replay`), are the server's \
             history; no client depends on them. Only a host that serves a session saves it; \
             the world does not change.",
            vec![param("dir", T::String, "A directory inside the write root.").default(json!("."))],
            "{path, bytes, epoch, entries, final: {tick, hash}, next_epoch}",
            json!({"dir": "server-saves"}),
        ),
        host_spec(
            "view.screenshot",
            "Screenshot",
            "The window's latest frame as the person at the window sees it: its camera (first \
             or third person, as the window shows), its crosshair and effects, at the window's \
             own size. Only a window has one (`gamecraft --stdin` or `--control`, and the MCP \
             bridge to it); a host without a window refuses it, and draws the world with \
             view.render instead when it has a renderer. The document does not change.",
            vec![],
            "{mime: \"image/png\", base64, width, height, view, followed, time_s}",
            json!({}),
        ),
        host_spec(
            "view.stats",
            "Frame Stats",
            "What the host's last frames cost and did, measured and not guessed (AGENTS.md \
             rule 18). In a window: the last 240 frames before this line ran, each a stage at \
             a time. \
             `frame_ms` is the whole of a frame (last, average, worst) and `fps` the frames a \
             second over those kept (0 before two); `stages_ms` the average and worst of each \
             stage: `tick` (the simulation's steps of the frame), `world` (the game's frame \
             around them: rules, display, HUD), `sync` (the scene brought level with the \
             world: meshes, instances, vegetation; `build` the part that built geometry), \
             `frame` (what the frame asks of the renderer before drawing), `pose` (animation \
             and skinning), `encode` (recording the frame's commands), `wait` (the surface's \
             next image, where vsync waits) and `present`. `work` is what a frame of those did \
             on average and `work_max` the most any did, by the renderer's counters: \
             {ticks, rebuilds (scene builds), ground_rebuilds, chunks (terrain chunks \
             uploaded), triangles_uploaded, instance_lists (an item's instances given whole: \
             bounds made again and shadow caches dropped), instances, triangles (every pass), \
             shadow_draws, calls, map_quads_built (quads of the map screen worked out: none \
             while it stands still), map_quads (those in the frame), sheet_bytes (of the map's \
             sheet uploaded), water_tiles (of the water on the ground made again), \
             water_heights (asked of the terrain and the roads for them), water_triangles \
             (of them uploaded), water_waiting (tiles that still wait), particles (alive)}. `sheet_images` is how many images of the map's sheet are drawn \
             (`there`) and are still being read or uploaded (`coming`: the map shows paper of \
             one colour in their place). `size` is the frame's `[width, height]`, `scene` the \
             renderer's counters since it was made, `pipelines` the graphics driver's work \
             ({compiled, listed} of those the world can come to need, and `late` how many a frame \
             of the game needed before they were compiled, since the window opened, with the \
             first 16 `late_names`), `passes` the last frame's draw calls by \
             pass group with their draws, and `gpu_ms` the GPU's own time by pass when the \
             device can time it (empty otherwise). With `reset` true the window forgets its \
             frames after answering, so the next view.stats tells of the frames since. The \
             window's F3 says the same in its title bar. A host without a window that draws \
             pictures (`gamecraft-cli serve` and `mcp`) has no frames of its own: there each \
             picture of the world it drew (view.render) is a frame, the last 240 of them, \
             under the same names with the same meaning, so a headless host measures what a \
             scene costs: draw a picture twice and ask (the first builds the scene, the \
             second is a frame of a scene that stands). `frames_are` is then \"pictures\"; \
             `frame_ms` is the processor's time of a picture from its first stage to its \
             last, `stages_ms` has `sync`, `build`, `plants` and `pose` as in a window and \
             `draw`, which only a picture has: its commands recorded, the GPU's work on them \
             and the read of its pixels, which a picture waits for; `work`, `work_max`, \
             `size` (the last picture's), `scene`, `sheet_images` and `passes` are the \
             window's. What a \
             picture does not have is left out, never 0, and `left_out` names it: `fps` (no \
             display paces pictures), the stages `tick`, `world`, `frame`, `encode`, `wait` \
             and `present`, the `ticks` of the work, and `gpu_ms`. Before the first picture, \
             and after a reset until the next one, it is an error that says so. A host \
             with neither a window nor a renderer has the command disabled. The document \
             does not change.",
            vec![
                param(
                    "reset",
                    T::Boolean,
                    "Forget the frames kept after answering: the next view.stats averages the \
                 frames (or the pictures) since.",
                )
                .default(json!(false)),
            ],
            "{frames, since_reset, fps, frame_ms: {last, avg, max}, stages_ms: {tick, world, sync, \
             build, frame, pose, encode, wait, present}, work, work_max, size, scene, \
             sheet_images: {there, coming}, pipelines, passes: \
             [{pass, calls, draws}], gpu_ms: [{pass, ms}]}; without a window {frames, \
             since_reset, frame_ms, stages_ms: {sync, build, plants, pose, draw}, work, \
             work_max, size, scene, sheet_images, passes, frames_are: \"pictures\", \
             left_out: [names]}",
            json!({}),
        ),
        host_spec(
            "menu.reload",
            "Read Menus Again",
            "Reads the menu files, their styles and the language files of the open packs again \
             while the game runs (docs/design/ui.md, See what you write): the open menu is \
             drawn from them at once, on the screen it showed when the new file still has it. A \
             file that cannot be read leaves the last one that could be in its place, and the \
             open menu shows the sentence that says why (ui.state's `file_problem`) until it \
             can. A window does it by itself within half a second of a file being written. \
             What was typed into a menu's fields is forgotten. The document does not change.",
            vec![],
            "{menus: [id], styles: [id], unread: [sentence], problems: [sentence]}; unread are \
             the files that could not be read, problems all that is wrong with the menus, as \
             menu.list says them; without an open pack there is nothing to read and all but the \
             engine's problems are empty",
            json!({}),
        ),
        host_spec(
            "view.loading",
            "Loading",
            "What the window is loading (docs/design/hud.md, Loading screens): while a world \
             opens, a session is joined or the scene is built whole again, the window draws \
             its loading screen and keeps pumping its events, and this says `loading` true \
             with the `stage` (project, connect, snapshot, start, files, models, ground, plan, \
             plants, scene, pipelines), `done` of `total` of the stage, `fraction` of the whole (0 to 1, \
             never moving back), \
             `elapsed_ms`, `error` (a sentence when it failed; the screen then has a Back \
             button), `cause` (open, start, rebuild or join), `shown` (whether the screen is drawn: a \
             rebuild keeps the old picture its first 250 ms), `slices` and `longest_slice_ms` \
             (the frames' work while it loaded), `screen` (the loading screen's id) and \
             `problems` (loading screen files that could not be read: the engine's is shown). \
             After a loading it says the last one's end with `loading` false. With `back` true \
             it first leaves a failed loading, as the Back button does. A host without a \
             window loads nothing and says so with `window` false. view.render's `loading` \
             draws a screen at any progress. The document does not change.",
            vec![
                param(
                    "back",
                    T::Boolean,
                    "Leave a failed loading first, as its Back button does: a join is left, a \
                     build is made at once.",
                )
                .default(json!(false)),
            ],
            "{loading, stage, done, total, fraction, elapsed_ms, error, cause, shown, slices, \
             longest_slice_ms, screen, problems}",
            json!({}),
        ),
        host_spec(
            "view.streaming",
            "Stream cells",
            "Streams the cells of the ground near the viewer, or says how they are streamed \
             (docs/design/streaming.md): with `on` true (or any setting given) the renderer \
             keeps only the entities, plants and terrain chunks of the cells within `radius_m` \
             of the view uploaded, and nothing of the cells beyond `radius_m + band_m`; between \
             the two a cell stays as it was, so one at the edge does not load and unload again \
             and again. Cells come in nearest first; a live frame brings in at most \
             `cells_per_frame` of them and until they upload `budget_bytes` (at least one cell \
             a frame), and a picture every one within the radius. With `memory_bytes` the radius \
             is chosen from that budget at every view (`radius_in_force_m`, `memory`): the \
             largest whose round of cells fits what they are taken to hold, counted by what the \
             host was told of each cell, never timed; a page has far less memory than a native \
             host. With `frustum_far_m` the cells the camera's frustum meets are wanted first \
             and kept longer: of the round, those ahead of the camera come in before those \
             behind it, and after the round the cells the frustum meets beyond the radius, up \
             to that distance, within the same budgets (`frustum`). The frustum is a wedge on \
             the ground for a camera whose picture takes the horizon, and for one that looks \
             steeply down the footprint its picture lands on, over the lowest ground. A cell \
             that enters adds its \
             items to the scene and a cell that leaves drops them; what the last change cost \
             is in `last_change`. The followed \
             character stays drawn wherever it stands, a cable only when both its ends are \
             resident, the environment, the lights, the sea and the endless ground stay the \
             whole world's, and the simulation is unchanged: it \
             stays authoritative over the whole document. With `on` false the whole world is \
             resident again. Without parameters, or with `eye` alone, it only reports. Needs a \
             renderer (the command line's pictures, or a window); the document does not change.",
            vec![
                param(
                    "on",
                    T::Boolean,
                    "Whether to stream cells. Left out with a setting given: on; with nothing \
                     given, nothing changes and the command only reports. False goes with no \
                     setting.",
                ),
                param(
                    "radius_m",
                    T::Number,
                    &format!(
                        "A cell enters when its nearest point is this close to the view, metres, \
                         16 to 20000, measured on the ground from where the view stands (a \
                         camera high above the ground needs a radius that reaches what it \
                         looks at). Default {DEFAULT_RADIUS_M}."
                    ),
                )
                .unit("metres")
                .default(json!(DEFAULT_RADIUS_M)),
                param(
                    "band_m",
                    T::Number,
                    &format!(
                        "A resident cell leaves only beyond radius_m + band_m, metres, 0 to 2000. \
                         Default {DEFAULT_BAND_M}."
                    ),
                )
                .unit("metres")
                .default(json!(DEFAULT_BAND_M)),
                param(
                    "cells_per_frame",
                    T::Integer,
                    &format!(
                        "The most cells a live frame (a window's) brings in; the others wait, \
                         nearest first. A picture brings in every cell within the radius. 1 to \
                         4096, default {DEFAULT_CELLS_PER_FRAME}."
                    ),
                )
                .default(json!(DEFAULT_CELLS_PER_FRAME)),
                param(
                    "budget_bytes",
                    T::Integer,
                    &format!(
                        "The most bytes a live frame uploads for the cells it brings in: the \
                         vertex, index and texture bytes of what they add, counted before they \
                         are uploaded. Cells come in nearest first until the next would go over \
                         it; one cell at the least, whatever it weighs. 1 to {MAX_BUDGET_BYTES}, \
                         default {DEFAULT_BUDGET_BYTES}."
                    ),
                )
                .unit("bytes")
                .default(json!(DEFAULT_BUDGET_BYTES)),
                param(
                    "memory_bytes",
                    T::Integer,
                    &format!(
                        "A memory budget in bytes, 1 to {MAX_MEMORY_BYTES}, 0 for none (the \
                         default). With one, radius_m is the cap: the radius in force is chosen \
                         at every view as the largest whose round of cells, the cells within the \
                         radius and the band, is taken to hold at most the budget. What a cell \
                         holds is counted, never timed: what the host uploaded for it, and for a \
                         cell it was not told of yet the largest it was told of (8 MiB before \
                         any). No update brings a cell in over the budget, the view's own cell \
                         excepted: it comes in whatever it holds. The answer's `memory` says the \
                         choice. A page has far less memory than a native host: the window in the \
                         browser starts with a budget of its own."
                    ),
                )
                .unit("bytes"),
                param(
                    "cell_m",
                    T::Number,
                    &format!(
                        "The side of a cell on the ground, metres, 16 to 16384: a project's \
                         cell_size_m. Default {DEFAULT_CELL_SIZE_M}. With the radii it decides how \
                         many cells the streamer looks at: at most {MAX_AREA_CELLS} at once."
                    ),
                )
                .unit("metres")
                .default(json!(DEFAULT_CELL_SIZE_M)),
                param(
                    "frustum_far_m",
                    T::Number,
                    "How far the cells the camera's frustum meets are wanted, metres, 16 to \
                     20000: the far distance the picture draws; 0 for the round alone (the \
                     default). The renderer says where its camera looks by itself, at every \
                     frame and picture. The frustum is taken on the ground as a wedge from the \
                     view along the look, as wide as the picture's middle row (wider than the \
                     field of view when the camera is pitched, 74 degrees to each side at the \
                     most), for a camera whose picture takes the horizon. A camera that looks \
                     steeply down, by more than half its field of view up the picture, leaves \
                     a footprint instead: what the four sides of its picture cut from the \
                     plane of the lowest ground, round the point under the view and as far as \
                     this distance on the ground (a rectangle round that point for a camera \
                     straight down). Cells of the round the frustum meets come in \
                     first, then the rest of the round, then the cells it meets beyond the \
                     radius, nearest first: the round stays the floor, and under memory_bytes a \
                     cell kept for the frustum alone makes room for it. A resident cell the \
                     frustum meets stays until it is beyond frustum_far_m + band_m or out of a \
                     wedge 15 degrees wider to each side (a footprint of a field of view 15 \
                     degrees wider to each side). An orthographic camera keeps the round alone. \
                     The answer's `frustum` says which form was taken (`form`: wedge or \
                     footprint), the heading, the footprint's corners (`footprint`) and what is \
                     resident for it.",
                )
                .unit("metres"),
                param(
                    "eye",
                    T::Point3,
                    "[x, y, z] in metres: where the view stands from now on. Every cell within the \
                     radius of it is resident from the next picture on (the command line tells \
                     its renderer where a picture is looked from by itself); left out, the \
                     streamer keeps its place. Does nothing while streaming is off.",
                ),
            ],
            "{on, radius_m?, band_m?, cells_per_frame?, budget_bytes?, memory_bytes?, cell_m?, frustum_far_m?, eye, \
frustum: null | {far_m, form: null | \"wedge\" | \"footprint\", heading: null | [x, z], half_deg, \
footprint: null | [[x, z], ...], resident_met, resident_beyond}, \
radius_in_force_m, memory: null | {bytes, radius_m, round_cells, round_bytes, fits, largest_cell_bytes, \
known_cells}, resident: [[x, z]], pending: [[x, z]], resident_bytes, entities: {kept, left_out}, \
terrain_chunks: {kept, left_out}, last_change: null | {cells_added, cells_dropped, cells_bytes, \
scene_bytes, bytes_uploaded, budgeted}}",
            json!({"on": true, "radius_m": 1500}),
        ),
        host_spec(
            "attachment.posed",
            "Posed sockets",
            "Where the sockets of a character's model are now, as a picture drawn now would \
             pose them: by the animation of its body at the simulation's current tick (its \
             stance, the clip playing, its lean and where its head looks) and by the weapon \
             pose of what it holds (the right hand is on the weapon's grip, aimed or at the \
             low ready). Beside each `posed` frame stands the socket's `rest` frame from the \
             document (where attachment.list puts a mount on it), and the `weapon` is the \
             frame of what the character holds, null when nothing. A socket under no joint \
             of the body has its rest frame. Frames are world axes. attachment.list stays the \
             document's view: this one needs a renderer, which poses the body as view.render \
             does and keeps no picture; the document does not change.",
            vec![
                param(
                    "entity",
                    T::Entity,
                    "The character whose model's sockets are asked for: its id as a number, or \
                     its name as a string. It needs a `model` component.",
                )
                .required(),
                param(
                    "sockets",
                    T::Array,
                    "The sockets to report, by the name attachment.list gives them (hand_r); \
                     left out, every socket its model has.",
                ),
            ],
            "{entity, tick, time_s, playing, weapon: {position, rotation} | null, sockets: \
             {socket: {joint, rest: {position, rotation}, posed: {position, rotation}}}}",
            json!({"entity": "Rifle", "sockets": ["rail_top"]}),
        ),
        host_spec(
            "project.query",
            "Query Project",
            "Runs one read-only SQL SELECT on the index of the open project (rebuilt first when \
             the world changed): tables entities(id, key, name, layer, pack, prefab, parent, x, \
             y, z, rotation_y_deg, pitch_deg, roll_deg, scale, tags, components), \
             entity_tags(entity_id, tag), \
             entity_components(entity_id, type, data) and prefabs(id, name, pack, components, \
             instances). Anything but one SELECT is refused. Native only: the browser has no \
             index.",
            vec![
                param("sql", T::String, "One SELECT statement.").required(),
                param("limit", T::Integer, "Most rows returned, 1 to 1000.").default(json!(1000)),
            ],
            "{columns: [names], rows: [[values]], truncated, index}",
            json!({"sql": "SELECT e.name, e.x, e.z FROM entities e JOIN entity_tags t ON t.entity_id = e.id WHERE t.tag = 'enemy'"}),
        ),
    ];
    // The browser has no files.
    #[cfg(not(target_arch = "wasm32"))]
    let specs = {
        let mut specs = specs;
        specs.extend(file_specs());
        specs.extend(crate::projects::project_specs());
        specs.extend(crate::assets::asset_specs());
        specs.extend(crate::reimport::specs());
        specs.extend(crate::map::specs());
        specs.extend(crate::model_check::specs());
        specs.extend(crate::anim::specs());
        specs.extend(crate::geodata::specs());
        specs.push(crate::heightmap::spec());
        specs
    };
    // The controls and the saves are the host's everywhere, in the browser too.
    let mut specs = specs;
    specs.push(crate::saves::saves_spec());
    specs.extend(crate::controls::specs());
    specs
}

#[cfg(not(target_arch = "wasm32"))]
fn file_specs() -> Vec<CommandSpec> {
    vec![
        host_spec(
            "file.new",
            "New World",
            "Starts an empty world (no terrain, the default environment, no entities) with a new \
             history; a running simulation stops and the open file is forgotten.",
            vec![
                param("name", T::String, "The world's name, at most 200 characters.")
                    .default(json!("Untitled")),
                param("seed", T::Integer, "The world seed, 0 to 2^64 - 1.").default(json!(0)),
            ],
            "{name, seed}",
            json!({"name": "Green valley", "seed": 42}),
        ),
        host_spec(
            "file.open",
            "Open",
            "Opens a .gamecraft file inside the read root (at most 512 MB by default): it becomes \
             the document, with a new history; a running simulation stops. The world's models \
             come from a pack: the pack `pack` names, else the host's own (--pack DIR), else \
             the nearest pack.json above the file (searched up to the read root), else the \
             assets/ folder an export wrote beside the file (project.export with with_assets), \
             so a world file inside a pack or beside its exported assets draws its models and \
             its solid models collide; `pack: null` wants none. That pack's assets, sounds and \
             language files are read (each asset through the licence gate: a broken \
             one is an error that names the file): the world's messages by key and its HUD speak the \
             pack's languages, over the engine's own, as a project's do. A world whose terrain is a heightmap \
             finds the samples the file does not keep in terrain/heightmap/ beside it, where \
             project.export with with_assets writes them (read through the same reader as a \
             project's): a missing or bad tile is named in `heightmap.error`, and the world \
             opens without its ground until the tiles are back (nothing stands on it; sim.start \
             says why). A file that cannot be read or is not a valid \
             world is an error, and the session stays as it was.",
            vec![
                param(
                    "path",
                    T::String,
                    "A .gamecraft file inside the read root; relative to it, or absolute inside it.",
                )
                .required(),
                param(
                    "pack",
                    T::Any,
                    "The folder of the pack whose assets/ holds the world's models, inside the \
                     read root (it needs no world); null for none. Left out: the host's pack, \
                     else the nearest pack.json above the file.",
                ),
            ],
            "{path, name, entities, terrain, cache, pack, heightmap}: terrain is whether the world \
             has one; pack is null or {path, id, packs (in load order), found: \"given\" | \"default\" \
             | \"above\" | \"beside\", assets, languages (the tags of the language files the pack's \
             chain gives, sorted), hud ({profiles: the ids of the HUD profiles the chain gives, \
             default}) and menus (the ids of the menus it gives; the session draws both, as a \
             project's), sounds (null, or what the packs' sounds hold: events, \
             ambience, blast, crack, step, impact, files, packs)}; heightmap is null, or {tiles, error} when the \
             terrain is a heightmap: the tiles handed over, and null or the sentence naming the \
             missing or bad tile",
            json!({"path": "valley.gamecraft"}),
        ),
        host_spec(
            "file.save",
            "Save",
            "Writes the document (never the running world) as a .gamecraft file inside the \
             write root, through a temporary file and a rename, so a failed save leaves no half \
             file. Without `path`, the open file. Replacing another existing file needs \
             `overwrite`.",
            vec![
                param(
                    "path",
                    T::String,
                    "A .gamecraft file inside the write root; the open file when left out.",
                ),
                param(
                    "overwrite",
                    T::Boolean,
                    "Replace an existing file that is not the open file.",
                )
                .default(json!(false)),
            ],
            "{path, bytes}",
            json!({"path": "valley.gamecraft"}),
        ),
        host_spec(
            "journal.save",
            "Save Journal",
            "Writes the journal of the running simulation, or of the last one, as a .json file \
             inside the write root: {gamecraft_journal: 1, world: <the document the simulation \
             started from>, entries: [{tick, command, params, end_tick?, hash}], final: {tick, \
             hash}}, one JSON document with the world and each entry on a line of its own. \
             `gamecraft-cli replay FILE --check` runs it again and compares every hash. Written \
             through a temporary file and a rename; replacing an existing file needs \
             `overwrite`.",
            vec![
                param("path", T::String, "A .json file inside the write root.").required(),
                param("overwrite", T::Boolean, "Replace an existing file.")
                    .default(json!(false)),
            ],
            "{path, bytes, entries, final: {tick, hash}}",
            json!({"path": "session.journal.json"}),
        ),
        host_spec(
            "journal.epoch",
            "End Journal Epoch",
            "Ends the running simulation's journal epoch (docs/design/journal.md, *Epochs*): \
             writes the journal as journal.save does, with its epoch, to a .json file inside \
             the write root, and starts the next epoch where the run stands, empty. A run of \
             hours, a server's, cuts its journal this way so that none grows past its cap; \
             `gamecraft-cli replay EPOCH0 EPOCH1 ... --check` replays the epochs in order to the \
             same hash. sim.save is refused from the second epoch on (a save holds the history \
             from tick 0). Refused while nothing plays. The world does not change.",
            vec![
                param("path", T::String, "A .json file inside the write root.").required(),
                param("overwrite", T::Boolean, "Replace an existing file.")
                    .default(json!(false)),
            ],
            "{path, bytes, epoch, entries, final: {tick, hash}, next_epoch}",
            json!({"path": "epoch-0000.json"}),
        ),
    ]
}

/// The inline checkpoint commands as a host takes them: a save or a load by slot
/// (`docs/design/save.md`, `crate::saves`), and on a native host by file too.
fn checkpoint_file_spec(spec: &CommandSpec) -> Option<CommandSpec> {
    let save = match spec.name.as_str() {
        "sim.save" => true,
        "sim.load" => false,
        _ => return None,
    };
    let mut spec = spec.clone();
    spec.params.push(param(
        "slot",
        T::String,
        if save {
            "A slot of this host's saves (a plain name, like \"1\"): the checkpoint is kept \
             there as <slot>.json in the save root, replacing what the slot held. Every host \
             keeps its saves in one folder, the save root (the open project's `saves/<world>/`, \
             else a folder of the user's data for the open world; a page in its local storage): \
             `sim.saves` says which."
        } else {
            "A slot of this host's saves, instead of save: the checkpoint kept there is \
             loaded. An empty slot is refused, naming the slots that hold one."
        },
    ));
    if save {
        spec.summary.push_str(
            " With a slot it is kept among this host's saves, for a menu's Load to pick \
             from (design/save.md).",
        );
        spec.result
            .push_str(" or with slot {slot, tick, hash} or with path {path, bytes, tick, hash}");
    } else {
        spec.summary
            .push_str(" Or by slot, among this host's saves.");
        spec.result.push_str(" The answer is the same by slot.");
        if let Some(inline) = spec.params.iter_mut().find(|p| p.name == "save") {
            inline.required = false;
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        if save {
            spec.summary.push_str(
                " A native host can also write the JSON to a file: a relative `path` lies in \
                 the save root (`sim.saves` says which), an absolute one inside the write root.",
            );
            spec.params.push(param(
                "path",
                T::String,
                "A .json file in the save root (the open project's `saves/<world>/`, else a \
                 folder of the user's data for the open world: `sim.saves` says which), its \
                 folders made when needed; or an absolute path inside the write root. `..`, \
                 which would leave the root, is refused.",
            ));
            spec.params.push(
                param("overwrite", T::Boolean, "Replace an existing save at path.")
                    .default(json!(false)),
            );
        } else {
            spec.summary
                .push_str(" A native host also accepts a file path in place of the inline save.");
            spec.params.push(param(
                "path",
                T::String,
                "A .json file in the save root (as sim.save's `path`), instead of save; or an \
                 absolute path inside the read root. `..` is refused.",
            ));
        }
    }
    Some(spec)
}

pub(crate) fn find_host_spec(id: &str) -> Option<CommandSpec> {
    host_specs().into_iter().find(|s| s.name == id)
}

// ---------------------------------------------------------------------------- the listing

/// What a listing lists.
#[derive(Default)]
pub struct ListQuery<'a> {
    /// Case-insensitive part of an id or label.
    pub filter: Option<&'a str>,
    /// One command by its exact id.
    pub id: Option<&'a str>,
    /// `{id, params, summary, enabled}` only.
    pub brief: bool,
}

impl Host {
    /// Whether a project is open (never in the browser).
    fn has_project(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.project.is_some()
        }
        #[cfg(target_arch = "wasm32")]
        false
    }

    /// The documentation of every command, the engine's and the host's, sorted by id.
    pub fn command_docs(&self) -> Vec<CommandDoc> {
        let mut docs: Vec<CommandDoc> = self
            .session
            .specs()
            .into_iter()
            .map(|spec| match checkpoint_file_spec(spec) {
                Some(spec) => from_spec(&spec),
                None => from_spec(spec),
            })
            .collect();
        docs.extend(host_specs().iter().map(|s| {
            let mut d = from_spec(s);
            d.scope = "host".into();
            d.right = "host".into();
            d
        }));
        docs.sort_by(|a, b| a.id.cmp(&b.id));
        docs
    }

    /// Whether the commands of a hand-carried transport run on this host now: they need a
    /// session of peers, and are the relay's when the host's transport is one (`net.open
    /// {relay}`, `net.join {url, seat, peers}`).
    fn hand_carried(&self, id: &str) -> Result<(), String> {
        if self.session.rollback().is_none() {
            return Err("this host is in no session of peers; net.open first".into());
        }
        if self.net.as_ref().is_some_and(|net| net.linked()) {
            return Err(
                "this host's transport is a relay's (net.open {relay}): the relay says who \
                 joined and left and carries the packets itself; net.send and net.receive are \
                 for a session whose transport is the host's own"
                    .into(),
            );
        }
        let _ = id;
        Ok(())
    }

    /// Whether a command can run now, and why not.
    fn enabled(&self, id: &str) -> Result<(), String> {
        let playing = self.session.is_playing();
        match id {
            // The engine's commands (`edit_cmds.rs`): what they refuse, the listing says.
            "edit.undo" | "edit.redo" if playing => {
                Err("a running world has no history; stop it with sim.stop first".into())
            }
            "edit.undo" if !self.session.can_undo() => Err("nothing to undo".into()),
            "edit.redo" if !self.session.can_redo() => Err("nothing to redo".into()),
            "view.render" | "prefab.picture" if self.pictures.is_none() => {
                Err("this host has no renderer, and a picture needs one".into())
            }
            "view.render"
                if self.pictures.as_ref().is_some_and(|pictures| !pictures.draws_worlds()) =>
            {
                Err("this host's pictures draw no world on request: a window shows its own                      frames (view.screenshot), and draws a prefab alone for its catalog                      (prefab.picture)"
                    .into())
            }
            "attachment.posed"
                if self.pictures.is_none()
                    || self
                        .pictures
                        .as_ref()
                        .is_some_and(|pictures| !pictures.draws_worlds()) =>
            {
                Err("this host has no renderer that poses a body, and posing needs one".into())
            }
            "net.role" | "net.kick" | "net.save" if self.net.is_none() => Err(
                "this host takes part in no network session: it serves no world to clients and \
                 joined none"
                    .into(),
            ),
            "net.state"
                if self.net.is_none() && self.session.rollback().is_none() =>
            {
                Err(
                    "this host takes part in no network session: it serves no world to clients, \
                     joined none and is in no session of peers"
                        .into(),
                )
            }
            "net.open" | "net.peer.joined" | "net.peer.left" | "net.send" | "net.receive"
                if !playing =>
            {
                Err("no simulation is running; start one with sim.start".into())
            }
            "net.open" if self.session.rollback().is_some() => Err(
                "already in a session of peers: net.leave ends it before another opens".into(),
            ),
            "net.peer.joined" | "net.peer.left" | "net.send" | "net.receive" => {
                self.hand_carried(id)
            }
            // A session of peers needs no socket (net.send and net.receive carry the packets
            // when the host's own transport is the relay's neither).
            "net.leave" | "net.profile" if self.session.rollback().is_some() => Ok(()),
            "net.host" | "net.leave" | "net.profile" => match &self.net {
                None => Err(NO_SOCKET.to_string()),
                Some(net) => net.can(id),
            },
            // net.join without a socket joins a session of peers at a seat, which needs a
            // world that plays; with a socket it is the backend's to say.
            "net.join" => match &self.net {
                None if playing => Ok(()),
                None => Err(NO_SOCKET.to_string()),
                Some(net) => net.can(id),
            },
            "view.screenshot" if self.frame.is_none() => Err(
                "this host has no window, so there is no frame to take; over the bridge to a \
                 window (gamecraft-cli mcp --bridge) it is the window's"
                    .into(),
            ),
            "view.stats" if self.frame.is_none() && !self.pictures_stream() => Err(
                "this host has no window and no renderer, so there are no frames to measure; \
                 a host that draws pictures (gamecraft-cli serve or mcp) measures those, and \
                 over the bridge to a window (gamecraft-cli mcp --bridge) it is the window's \
                 frames"
                    .into(),
            ),
            "view.streaming" if !self.pictures_stream() && self.frame.is_none() => Err(
                "this host has no renderer, and streaming cells needs one: the command line's \
                 pictures, or a window"
                    .into(),
            ),
            "file.open" if self.access.read_root.is_none() => {
                Err("no read root is set (--automation-read-root DIR)".into())
            }
            "journal.save" if self.access.write_root.is_none() => {
                Err("no write root is set (--automation-write-root DIR)".into())
            }
            "journal.save" if self.session.journal().is_none() => {
                Err("there is no journal yet; it starts with sim.start".into())
            }
            "journal.epoch" | "net.save" if self.access.write_root.is_none() => {
                Err("no write root is set (--automation-write-root DIR)".into())
            }
            "journal.epoch" | "net.save" if !self.session.is_playing() => {
                Err("nothing plays, so there is no epoch to end; run sim.start".into())
            }
            "file.save"
            | "project.new"
            | "geodata.import"
            | "project.save"
            | "pack.add_dependency"
            | "project.export"
                if self.access.write_root.is_none() =>
            {
                Err("no write root is set (--automation-write-root DIR)".into())
            }
            "project.open" | "terrain.import" | "geodata.import"
                if self.access.read_root.is_none() =>
            {
                Err("no read root is set (--automation-read-root DIR)".into())
            }
            "project.save"
            | "project.info"
            | "project.export"
            | "project.query"
            | "pack.add_dependency"
                if !self.has_project() =>
            {
                Err("no project is open; open one with project.open".into())
            }
            "sim.start" if playing => {
                Err("a simulation is already running; stop it with sim.stop".into())
            }
            "sim.stop" | "sim.step" | "sim.undo" | "sim.input" | "sim.fire" | "sim.release"
            | "sim.save" | "message.show" | "body.set_velocity" | "body.impulse"
            | "body.teleport" | "body.pick_up" | "body.put_down" | "body.throw"
            | "plate.set_wear" | "plate.replace"
                if !playing =>
            {
                Err("no simulation is running; start one with sim.start".into())
            }
            _ => Ok(()),
        }
    }

    /// Opens a session of peers at `seat` (`net.open`, or `net.join` without a url): 0 opens
    /// it, another joins it. The answer is the peer's first `net.state`.
    fn net_open(
        &mut self,
        p: &Fields,
        seat: u64,
    ) -> Result<
        (
            Value,
            gamecraft_engine::rollback::RollbackSettings,
            Option<Vec<EntityId>>,
        ),
        String,
    > {
        if !self.session.is_playing() {
            return Err("nothing plays: sim.start the world first".to_string());
        }
        let peers = match p.raw("peers") {
            None => Some(2_u64),
            Some(peers) => peers.as_u64(),
        }
        .ok_or_else(|| {
            format!(
                "`peers` is {}, and a session has 2 to 4 peers",
                describe(p.raw("peers").unwrap_or(&Value::Null))
            )
        })?;
        let peers = u8::try_from(peers)
            .map_err(|_| format!("`peers` is {peers}, and a session has 2 to 4 peers"))?;
        let delay = match p.raw("input_delay_ticks") {
            None => Some(2_u64),
            Some(delay) => delay.as_u64(),
        }
        .ok_or_else(|| {
            format!(
                "`input_delay_ticks` is {}, and a delay is 0 to 8 ticks",
                describe(p.raw("input_delay_ticks").unwrap_or(&Value::Null))
            )
        })?;
        let delay = u8::try_from(delay)
            .map_err(|_| format!("`input_delay_ticks` is {delay}, and a delay is 0 to 8 ticks"))?;
        let pace = match p.raw("pace") {
            None => Some(u64::from(gamecraft_engine::rollback::PACE_TICKS)),
            Some(pace) => pace.as_u64(),
        }
        .ok_or_else(|| {
            format!(
                "`pace` is {}, and a pace is a whole number of ticks, 0 to {}",
                describe(p.raw("pace").unwrap_or(&Value::Null)),
                gamecraft_engine::rollback::MAX_PACE_TICKS
            )
        })?;
        let pace = u8::try_from(pace).map_err(|_| {
            format!(
                "`pace` is {pace}, and a pace is 0 to {} ticks (0 is off)",
                gamecraft_engine::rollback::MAX_PACE_TICKS
            )
        })?;
        let settings = gamecraft_engine::rollback::RollbackSettings {
            peers,
            input_delay_ticks: delay,
            pace_ticks: pace,
        };
        let entities = self.entities_of(p, "entities")?;
        let seat = usize::try_from(seat)
            .map_err(|_| format!("`seat` is {seat}, and a seat is a number"))?;
        if seat == 0 {
            self.session
                .open_rollback(settings, entities.clone())
                .map_err(|e| e.to_string())?;
        } else {
            self.session
                .join_rollback(settings, seat, entities.clone())
                .map_err(|e| e.to_string())?;
        }
        let mut state = self
            .session
            .rollback_json()
            .ok_or_else(|| "the session of peers did not open".to_string())?;
        if let Some(object) = state.as_object_mut() {
            object.insert("role".into(), json!("peer"));
            object.insert("mode".into(), json!("loopback"));
        }
        Ok((state, settings, entities))
    }

    /// The session of peers net.open (or net.join's) opened is met at the relay `relay`
    /// names, over the host's socket: the backend's from now on ([`NetBackend::peers`]).
    /// `state` is the loopback answer, for a host whose `relay` names nothing.
    /// The peer's name at a relay: `name`, or `peer`; 1 to 64 characters, not blank.
    fn peer_name(&self, p: &Fields) -> Result<String, String> {
        let name = p.str("name")?.unwrap_or("peer");
        if name.trim().is_empty() || name.chars().count() > 64 {
            return Err(format!(
                "`name` is {}, and a peer's name at the relay is 1 to 64 characters",
                describe(p.raw("name").unwrap_or(&Value::Null))
            ));
        }
        Ok(name.to_string())
    }

    /// The `token` of a peer at a relay (`net.open`, `net.join`): the one its welcome gave
    /// the holder of the seat, to come back on it; left out or 0 for a peer that holds none.
    fn peer_token(&self, p: &Fields) -> Result<u64, String> {
        match p.raw("token") {
            None | Some(Value::Null) => Ok(0),
            Some(token) => token.as_u64().ok_or_else(|| {
                format!(
                    "`token` is {}, and a seat's token is a whole number (the one its welcome \
                     gave, as net.join's `token` when the peer comes back)",
                    describe(p.raw("token").unwrap_or(&Value::Null))
                )
            }),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn net_peers(
        &mut self,
        state: Value,
        url: &str,
        settings: &gamecraft_engine::rollback::RollbackSettings,
        seat: u8,
        entities: Option<Vec<EntityId>>,
        name: &str,
        token: u64,
    ) -> Result<Value, String> {
        let _ = state;
        let document = self.session.document().clone();
        self.net
            .as_mut()
            .ok_or_else(|| NO_SOCKET.to_string())?
            .peers(url, settings, seat, entities, name, &document, token)
    }

    /// The entities a command's `entities` names, by id or by name, on the playing world:
    /// `None` when the parameter is left out.
    fn entities_of(&self, p: &Fields, key: &str) -> Result<Option<Vec<EntityId>>, String> {
        let Some(list) = p.array(key)? else {
            return Ok(None);
        };
        let world = self
            .session
            .live()
            .map(gamecraft_sim::Sim::world)
            .ok_or_else(|| "nothing plays: no entity can be named".to_string())?;
        let mut ids = Vec::with_capacity(list.len());
        for item in list {
            let id = match item {
                Value::Number(number) => number
                    .as_u64()
                    .filter(|id| world.entity(EntityId(*id)).is_some())
                    .map(EntityId)
                    .ok_or_else(|| {
                        format!("`{key}` names the entity {number}, and the world has no such one")
                    })?,
                Value::String(name) => world.find(name).map_err(|e| format!("`{key}`: {e}"))?,
                other => {
                    return Err(format!(
                        "`{key}` holds {}, and an entity is an id or a name",
                        describe(other)
                    ));
                }
            };
            ids.push(id);
        }
        Ok(Some(ids))
    }

    /// `{"commands": [...]}`, as `engine.commands` and `command_list` give it. An `id` that
    /// names no command is an error with the nearest id.
    pub(crate) fn command_list(&self, query: &ListQuery) -> Result<Value, String> {
        let docs = self.command_docs();
        if let Some(id) = query.id
            && !docs.iter().any(|d| d.id == id)
        {
            return Err(format!(
                "{}; engine.commands without `id` lists them all",
                unknown_command(id, &docs)
            ));
        }
        let needle = query.filter.map(str::to_lowercase);
        let commands: Vec<Value> = docs
            .iter()
            .filter(|d| query.id.is_none_or(|id| d.id == id))
            .filter(|d| {
                needle.as_deref().is_none_or(|n| {
                    d.id.to_lowercase().contains(n) || d.label.to_lowercase().contains(n)
                })
            })
            .map(|d| d.to_json(query.brief, self.enabled(&d.id)))
            .collect();
        Ok(json!({ "commands": commands }))
    }
}

/// `unknown command `x`; did you mean `y`?`, over the engine's and the host's ids.
fn unknown_command(wrong: &str, docs: &[CommandDoc]) -> String {
    match nearest(wrong, docs.iter().map(|d| d.id.as_str())) {
        Some(id) => format!("unknown command `{}`; did you mean `{id}`?", shorten(wrong)),
        None => format!(
            "unknown command `{}`; engine.commands (or the MCP tool command_list) lists them",
            shorten(wrong)
        ),
    }
}

/// The text of a panic's payload.
pub(crate) fn panic_text(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "a panic".into())
}

// ---------------------------------------------------------------------------- running

impl Host {
    /// Runs one command by id, an engine command or a host command, with JSON parameters (an
    /// object, or null for none). Errors are sentences that start with the command id. A panic
    /// in a command (a bug) is caught and reported as an error.
    pub fn execute(&mut self, command: &str, params: &Value) -> Result<Value, String> {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.dispatch(command, params)
        }))
        .unwrap_or_else(|payload| {
            Err(format!(
                "{}: internal error (a bug): {}",
                shorten(command),
                panic_text(payload.as_ref())
            ))
        })
    }

    fn dispatch(&mut self, command: &str, params: &Value) -> Result<Value, String> {
        // A project opened round a view reads the rest of its cells before any command but a
        // picture, and is whole from then on (`docs/design/streaming.md`, *Opening from the
        // cells' files*). A command that replaces what is open has no use for the rest.
        #[cfg(not(target_arch = "wasm32"))]
        match command {
            "view.render" | "view.screenshot" | "view.streaming" | "view.stats"
            | "view.loading" | "prefab.picture" => {}
            // One that replaces what is open drops the rest when it succeeds; when it fails,
            // what was open stays as it was, rest included.
            "project.open" | "project.new" | "file.open" | "file.new" => {}
            _ => self.finish_open()?,
        }
        // The saved games a menu lists are this host's, like the rows of its controls: they
        // are listed again whenever a save or a load may have changed them.
        if self.saves_listed.is_none() {
            self.sync_menu_saves();
        }
        let by_file = {
            #[cfg(not(target_arch = "wasm32"))]
            {
                params.get("path").is_some() || params.get("overwrite").is_some()
            }
            #[cfg(target_arch = "wasm32")]
            {
                false
            }
        };
        if (by_file || params.get("slot").is_some())
            && let Some(spec) = self.session.spec(command).and_then(checkpoint_file_spec)
        {
            spec.check(params)
                .map_err(|why| format!("{command}: bad parameters: {why}"))?;
            let fields = Fields::new(command, "parameter", Some(params), &spec_keys(&spec))?;
            return self
                .checkpoint_file(command, &fields)
                .map_err(|why| format!("{command}: {why}"));
        }
        if let Some(spec) = find_host_spec(command) {
            spec.check(params)
                .map_err(|why| format!("{command}: bad parameters: {why}"))?;
            let fields = Fields::new(command, "parameter", Some(params), &spec_keys(&spec))?;
            return self
                .run_host(command, &fields)
                .map_err(|why| format!("{command}: {why}"));
        }
        // A picture of a prefab alone: the engine's command, whose shot the host's pictures
        // draw (`Host::prefab_picture`), as they draw `view.render`.
        if self
            .session
            .spec(command)
            .is_some_and(|spec| spec.name == "prefab.picture")
        {
            return self.prefab_picture(command, params);
        }
        // A host that only asks a server sends the world's commands there (AGENTS.md rule 6).
        // The parameters are checked here as well: a bad one is refused at once, not a round
        // trip later.
        if self.forwards(command) {
            let Some(spec) = self.session.spec(command) else {
                return Err(unknown_command(command, &self.command_docs()));
            };
            spec.check(params)
                .map_err(|why| format!("{command}: bad parameters: {why}"))?;
            if let Some(remote) = self.remote.as_mut() {
                // The error is the server's own sentence, which names the command, or the
                // remote's, which does too.
                return remote.request(command, params);
            }
        }
        if self.session.spec(command).is_some() {
            if command.starts_with("hud.") {
                self.sync_hud_keys();
            }
            // A menu's operations need the host's controls: a rebind is `input.bind`.
            if command == "ui.act" && self.session.menu_open() {
                let checked = self.session.spec(command).map(|spec| spec.check(params));
                let params = match checked {
                    Some(Ok(map)) => map.cloned().map_or_else(|| json!({}), Value::Object),
                    Some(Err(why)) => return Err(format!("{command}: bad parameters: {why}")),
                    None => json!({}),
                };
                return crate::menu::act(self, &params).map_err(|why| format!("{command}: {why}"));
            }
            let mut out = self
                .session
                .run(command, params)
                .map_err(|e| e.to_string())?;
            if command == "menu.check" {
                self.check_menu_pictures(params, &mut out);
            }
            // A command may change a variable a menu's `opens` reads (a script's `var.set`
            // ends the game): the menus a condition opens follow the world at once.
            self.session.sync_menus();
            // The rows of the controls and the saved games a menu lists are the host's: the
            // engine's answer leaves them out.
            if matches!(command, "ui.state" | "ui.open") && self.session.menu_open() {
                self.sync_menu_saves();
                let rows = self.session().menu_rows(self.controls());
                out = self.session().ui_state_json(Some(&rows));
            }
            return Ok(out);
        }
        Err(unknown_command(command, &self.command_docs()))
    }

    fn run_host(&mut self, command: &str, p: &Fields) -> Result<Value, String> {
        match command {
            "input.actions" | "input.bind" | "input.unbind" | "input.reset" | "input.conflicts" => {
                crate::controls::run(self, command, p)
            }
            "view.render" => self.view_render(p),
            "view.screenshot" => self.view_screenshot(),
            "view.stats" => self.view_stats(p),
            "view.loading" => self.view_loading(p),
            "view.streaming" => self.view_streaming(p),
            "net.role" | "net.kick" => {
                let seat = p
                    .raw("seat")
                    .and_then(Value::as_u64)
                    .and_then(|seat| u32::try_from(seat).ok())
                    .ok_or_else(|| {
                        format!("{command}: `seat` is not a seat number; net.state lists them")
                    })?;
                let net = self.net.as_mut().ok_or_else(|| {
                    format!("{command}: this host takes part in no network session")
                })?;
                if command == "net.role" {
                    net.set_role(seat, p.required_str("role")?)
                } else {
                    net.kick(seat, p.str("reason")?.unwrap_or("none given"))
                }
            }
            "net.host" => {
                let port = port_of(p)?;
                let play = p.bool("play").map_err(strip_owner)?.unwrap_or(true);
                let document = self.session.document().clone();
                self.net
                    .as_mut()
                    .ok_or_else(|| NO_SOCKET.to_string())?
                    .host(port, play, &document)
                    .map_err(|why| format!("{command}: {why}"))
            }
            "net.open" => {
                // The name is checked before anything is opened: a bad one opens nothing.
                let relay = match p.str("relay")? {
                    Some(url) => Some((url, self.peer_name(p)?)),
                    None => None,
                };
                let (state, settings, entities) = self.net_open(p, 0)?;
                match relay {
                    None => Ok(state),
                    Some((url, name)) => {
                        let token = self.peer_token(p)?;
                        self.net_peers(state, url, &settings, 0, entities, &name, token)
                    }
                }
            }
            "net.join" => match (p.raw("url"), p.raw("peers")) {
                // With neither `url` nor `seat`: back on the seat the host held last, which is
                // still its player's (the relay keeps the token of its welcome, and the host
                // that keeps it hands it over). A host that keeps no seat refuses, naming
                // both parameters.
                _ if p.raw("url").is_none() && p.raw("seat").is_none() => {
                    let missing = || {
                        "`url` and `seat` are missing and this host holds no seat to come back on: give the relay's `url` and `peers`, and a `seat` (1 or more), or net.open a session"
                            .to_string()
                    };
                    // A host without a socket keeps no seat: the sentence names both
                    // parameters, as one that keeps none does.
                    let held = self
                        .net
                        .as_mut()
                        .ok_or_else(missing)?
                        .seat_held()
                        .ok_or_else(missing)?;
                    let (url, seat, token) = held;
                    let name = self.peer_name(p)?;
                    let (state, settings, entities) = self.net_open(p, u64::from(seat))?;
                    self.net_peers(state, &url, &settings, seat as u8, entities, &name, token)
                }
                // Without a server's address, a session of peers is joined at a seat.
                (None, _) => {
                    let seat = p
                        .raw("seat")
                        .and_then(Value::as_u64)
                        .ok_or_else(|| {
                            "`seat` is missing: give the server's `url`, or the seat (1 or more) of a session of peers to join"
                                .to_string()
                        })?;
                    self.net_open(p, seat).map(|(state, ..)| state)
                }
                // A relay's address with `peers`: a session of peers met over the socket.
                (Some(_), Some(_)) => {
                    let seat = peer_seat_of(p)?;
                    if seat == 0 {
                        return Err(
                            "`seat` is 0: a session of peers is opened at seat 0 with net.open, and joined at 1 or more"
                                .to_string(),
                        );
                    }
                    let url = p.required_str("url")?;
                    let name = self.peer_name(p)?;
                    let token = self.peer_token(p)?;
                    let (state, settings, entities) = self.net_open(p, seat as u64)?;
                    self.net_peers(state, url, &settings, seat as u8, entities, &name, token)
                }
                // A server's address.
                (Some(_), None) => {
                    let url = p.required_str("url")?;
                    let seat = seat_of(p)?;
                    let document = self.session.document().clone();
                    self.net
                        .as_mut()
                        .ok_or_else(|| NO_SOCKET.to_string())?
                        .join(url, seat, &document)
                        .map_err(|why| format!("{command}: {why}"))
                }
            },
            "net.peer.joined" | "net.peer.left" | "net.send" | "net.receive"
                if !self.session.is_playing() =>
            {
                Err("no simulation is running; start one with sim.start".to_string())
            }
            "net.peer.joined" | "net.peer.left" => {
                let seat = peer_seat_of(p)?;
                let entities = match command {
                    "net.peer.joined" => Some(self.entities_of(p, "entities")?),
                    _ => None,
                };
                self.hand_carried(command)?;
                if let Some(entities) = entities {
                    let plays = self
                        .session
                        .rollback_peer_joined(seat, entities)
                        .map_err(|why| why.to_string())?;
                    let entities: Vec<Value> = plays.into_iter().map(|id| json!(id.0)).collect();
                    Ok(json!({"seat": seat, "entities": entities}))
                } else {
                    self.session
                        .rollback_peer_left(seat)
                        .map_err(|why| why.to_string())?;
                    Ok(json!({"seat": seat, "left": true}))
                }
            }
            "net.send" => {
                self.hand_carried(command)?;
                let packets: Vec<Value> = self
                    .session
                    .rollback_take_outbox()
                    .into_iter()
                    .map(|(seat, packet)| {
                        json!({"seat": seat, "packet": serde_json::to_value(packet).unwrap_or(Value::Null)})
                    })
                    .collect();
                Ok(json!({"packets": packets}))
            }
            "net.receive" => {
                let seat = peer_seat_of(p)?;
                let packet = p.object("packet")?;
                let packet: gamecraft_engine::rollback::PeerPacket =
                    serde_json::from_value(packet.clone())
                        .map_err(|e| format!("`packet` is not a peer's packet: {e}"))?;
                self.hand_carried(command)?;
                if self.session.rollback().is_none() {
                    return Err("this host is in no session of peers; net.open first".to_string());
                }
                self.session.rollback_deliver(seat, packet);
                Ok(json!({"seat": seat, "queued": true}))
            }
            "net.leave" => {
                if self.session.rollback().is_some() {
                    // A peer at a relay closes its connection first; the engine's session ends
                    // either way.
                    let linked = match self.net.as_mut() {
                        Some(net) if net.linked() => Some(net.leave()),
                        _ => None,
                    }
                    .transpose()?;
                    let _ = self.session.leave_rollback();
                    return Ok(linked.unwrap_or_else(|| json!({"left": "peers"})));
                }
                self.net
                    .as_mut()
                    .ok_or_else(|| NO_SOCKET.to_string())?
                    .leave()
            }
            "net.profile" => {
                if let Some(rollback) = self.session.rollback() {
                    let seat = rollback.seat();
                    let mut profile =
                        serde_json::to_value(rollback.stats()).unwrap_or_else(|_| json!({}));
                    let linked = self.net.as_ref().is_some_and(|net| net.linked());
                    if let Some(object) = profile.as_object_mut() {
                        object.insert("role".into(), json!("peer"));
                        object.insert("seat".into(), json!(seat));
                        object.insert(
                            "mode".into(),
                            json!(if linked { "relay" } else { "loopback" }),
                        );
                    }
                    if linked {
                        let link = self
                            .net
                            .as_mut()
                            .ok_or_else(|| NO_SOCKET.to_string())?
                            .profile()?;
                        merge_objects(&mut profile, link);
                    }
                    return Ok(profile);
                }
                self.net
                    .as_mut()
                    .ok_or_else(|| NO_SOCKET.to_string())?
                    .profile()
            }
            "net.state" => {
                if let Some(mut state) = self.session.rollback_json() {
                    let linked = self.net.as_ref().is_some_and(|net| net.linked());
                    if let Some(object) = state.as_object_mut() {
                        object.insert("role".into(), json!("peer"));
                        object.insert(
                            "mode".into(),
                            json!(if linked { "relay" } else { "loopback" }),
                        );
                    }
                    if linked {
                        let link = self
                            .net
                            .as_mut()
                            .ok_or_else(|| NO_SOCKET.to_string())?
                            .state()?;
                        merge_objects(&mut state, link);
                    }
                    return Ok(state);
                }
                self.net
                    .as_mut()
                    .ok_or_else(|| {
                        "this host takes part in no network session: it serves no world to clients \
                         and joined none"
                            .to_string()
                    })?
                    .state()
            }
            "attachment.posed" => self.attachment_posed(p),
            "graph.state" => self.graph_state(p),
            #[cfg(not(target_arch = "wasm32"))]
            "file.new" => self.file_new(p),
            #[cfg(not(target_arch = "wasm32"))]
            "file.open" => self.file_open(p),
            #[cfg(not(target_arch = "wasm32"))]
            "journal.save" => self.journal_save(p),
            #[cfg(not(target_arch = "wasm32"))]
            "journal.epoch" => {
                let given = p.required_str("path").map_err(strip_owner)?.to_string();
                self.journal_epoch(&given, p)
            }
            #[cfg(not(target_arch = "wasm32"))]
            "net.save" => {
                let serves = self
                    .net
                    .as_mut()
                    .and_then(|net| net.state().ok())
                    .is_some_and(|state| state.get("role") == Some(&json!("server")));
                if !serves {
                    return Err(
                        "net.save: this host serves no session (it takes part in no \
                         network session, or only joined one); the host that serves it saves it"
                            .into(),
                    );
                }
                let dir = p.str("dir").map_err(strip_owner)?.unwrap_or(".");
                // The folder is made inside the write root, as a relative path without `..`;
                // anything else is left to the path's own checks.
                let relative = std::path::Path::new(dir);
                if let Some(root) = &self.access.write_root
                    && relative.is_relative()
                    && relative
                        .components()
                        .all(|c| matches!(c, std::path::Component::Normal(_)))
                {
                    std::fs::create_dir_all(root.join(relative))
                        .map_err(|e| format!("net.save: cannot make the folder `{dir}`: {e}"))?;
                }
                let epoch = self
                    .session
                    .journal()
                    .and_then(|j| j.epoch.as_ref())
                    .map_or(0, |e| e.index);
                let given = format!("{}/epoch-{epoch:04}.json", dir.trim_end_matches('/'));
                self.journal_epoch(&given, p)
            }
            #[cfg(not(target_arch = "wasm32"))]
            "file.save" => self.file_save(p),
            "sim.saves" => self.sim_saves(),
            #[cfg(not(target_arch = "wasm32"))]
            "project.new" => self.project_new(p),
            #[cfg(not(target_arch = "wasm32"))]
            "project.open" => self.project_open(p),
            #[cfg(not(target_arch = "wasm32"))]
            "project.save" => self.project_save(p),
            #[cfg(not(target_arch = "wasm32"))]
            "project.cells" => self.project_cells(p),
            #[cfg(not(target_arch = "wasm32"))]
            "project.export" => self.project_export(p),
            #[cfg(not(target_arch = "wasm32"))]
            "project.info" => self.project_info(),
            #[cfg(not(target_arch = "wasm32"))]
            "pack.add_dependency" => self.add_dependency(p),
            #[cfg(not(target_arch = "wasm32"))]
            "project.query" => self.project_query(p),
            #[cfg(not(target_arch = "wasm32"))]
            "asset.import" => self.asset_import(p),
            #[cfg(not(target_arch = "wasm32"))]
            "asset.reimport" => self.asset_reimport(p),
            #[cfg(not(target_arch = "wasm32"))]
            "asset.list" => self.asset_list(p),
            #[cfg(not(target_arch = "wasm32"))]
            "model.check" => self.model_check(p),
            #[cfg(not(target_arch = "wasm32"))]
            "anim.import" => self.anim_import(p),
            #[cfg(not(target_arch = "wasm32"))]
            "anim.list" => self.anim_list(p),
            #[cfg(not(target_arch = "wasm32"))]
            "anim.get" => self.anim_get(p),
            #[cfg(not(target_arch = "wasm32"))]
            "anim.check" => self.anim_check(p),
            #[cfg(not(target_arch = "wasm32"))]
            "map.list" => self.map_list(),
            #[cfg(not(target_arch = "wasm32"))]
            "asset.credits" => self.asset_credits(),
            #[cfg(not(target_arch = "wasm32"))]
            "menu.reload" => Ok(self.menu_reload()),
            #[cfg(not(target_arch = "wasm32"))]
            "terrain.import" => self.terrain_import(p),
            #[cfg(not(target_arch = "wasm32"))]
            "geodata.import" => self.geodata_import(p),
            #[cfg(not(target_arch = "wasm32"))]
            "geodata.to_world" => self.geodata_to_world(p),
            #[cfg(target_arch = "wasm32")]
            "project.query" => Err(
                "the project index is native only: the browser has no files and no database; \
                 run gamecraft-cli to query a project"
                    .into(),
            ),
            other => Err(format!("`{other}` is not a host command (a bug)")),
        }
    }

    fn configured_camera(&self, settings: WorldCamera) -> Result<CameraRequest, String> {
        let world = self.session.current_world();
        let entity = match settings.mode {
            CameraMode::Fixed => None,
            CameraMode::Follow | CameraMode::TopDown => Some(
                settings
                    .resolve_target(world)
                    .ok_or_else(|| {
                        "`camera.target` does not identify an entity in the world drawn".to_string()
                    })?
                    .id,
            ),
            CameraMode::FirstPerson | CameraMode::ThirdPerson => world
                .entities()
                .find(|entity| entity.character().is_some())
                .map(|e| e.id),
        };
        let eye = entity
            .filter(|_| settings.mode == CameraMode::FirstPerson)
            .and_then(|entity| Eye::of(self.session.live()?, entity));
        Ok(CameraRequest::Configured {
            settings: Box::new(settings),
            entity,
            eye,
        })
    }

    /// `attachment.posed`: the sockets of a character's model as the body is posed now, and
    /// their rest frames from the document ([`Pictures::pose`]).
    fn attachment_posed(&mut self, p: &Fields) -> Result<Value, String> {
        let world = self.session.current_world();
        let value = p
            .get("entity")
            .ok_or("`entity`: give the character whose sockets are asked for")?;
        let entity = entity_of("`entity`", value, world)?;
        let e = world
            .entity(entity)
            .ok_or_else(|| format!("no entity has the id {}", entity.0))?;
        let model = e.model().ok_or_else(|| {
            format!("entity {entity} has no `model` component, so it carries no sockets")
        })?;
        let sockets = world.all_model_sockets();
        let of_model = sockets.get(&model.asset);
        // The sockets asked for by name, as attachment.list names them; all of them when
        // left out.
        let not_measured = || {
            format!(
                "`sockets`: the sockets of model `{}` were not measured (a world opened \
                 alone, without its pack), so none can be posed",
                model.asset
            )
        };
        let asked: Vec<String> = match p.array("sockets")? {
            None => match of_model {
                Some(s) => s.keys().cloned().collect(),
                None => return Err(not_measured()),
            },
            Some(items) => {
                let mut names = Vec::with_capacity(items.len());
                for item in items {
                    let name = item.as_str().ok_or_else(|| {
                        format!("`sockets`: a socket's name, got {}", describe(item))
                    })?;
                    let bare = name.strip_prefix("socket_").unwrap_or(name);
                    if of_model.is_some_and(|s| s.contains_key(bare)) {
                        names.push(bare.to_owned());
                        continue;
                    }
                    let known: Vec<&str> = of_model
                        .map(|s| s.keys().map(String::as_str).collect())
                        .unwrap_or_default();
                    return Err(match known.first() {
                        Some(_) => format!(
                            "`sockets`: model `{}` has no socket `{name}`; its sockets are {}",
                            model.asset,
                            known
                                .iter()
                                .map(|k| format!("`{k}`"))
                                .collect::<Vec<_>>()
                                .join(", ")
                        ),
                        None => not_measured(),
                    });
                }
                names
            }
        };
        // The rest frame of each socket from the document: where a mount on it lands, and
        // the joint of the body it lies under, if any.
        let mut rest: Vec<(String, Option<String>, Option<SocketFrame>)> =
            Vec::with_capacity(asked.len());
        for socket in &asked {
            let placed = gamecraft_world::attachments::socket_place(
                e,
                model,
                sockets,
                std::slice::from_ref(socket),
            );
            let frame = placed.map(|placed| SocketFrame {
                position: placed.position,
                rotation: placed.rotation,
            });
            let joint = of_model
                .and_then(|s| s.get(socket))
                .and_then(|s| s.joint.clone());
            rest.push((socket.clone(), joint, frame));
        }
        let (name, asset, at) = (e.name.clone(), model.asset.clone(), e.position);
        // The picture that is not drawn: the world as view.render would show it now, from
        // beside the character, the smallest picture there is.
        let camera = CameraRequest::LookAt {
            position: [at[0] + 3.0, at[1] + 2.0, at[2] + 3.0],
            target: at,
            fov_y_deg: DEFAULT_FOV_Y_DEG,
        };
        let time_s = self.session.live().map_or(0.0, |sim| sim.time_s());
        let bodies = self.live_bodies();
        let request = RenderRequest {
            width: u32::try_from(PICTURE_MIN_SIDE).unwrap_or(16),
            height: u32::try_from(PICTURE_MIN_SIDE).unwrap_or(16),
            camera,
            time_s,
            natural: self.session.current_ground().and_then(|g| g.natural),
            hidden: None,
            aiming: false,
            playing: self.session.live().is_some(),
            aim_zoom: 1.0,
            focus: 0.0,
            held_view: false,
            #[cfg(not(target_arch = "wasm32"))]
            map: None,
            #[cfg(target_arch = "wasm32")]
            map: None,
            // Nothing is held in the first person here; every character's weapon is posed
            // as a picture poses it: lowered, or tilting in a reload.
            reload: None,
            down: None,
            lying: 0.0,
            shadow_filter: None,
            shadow_radius_m: None,
            exposure: None,
            reloads: self.live_reloads(),
            downs: self.live_downs(),
            plays: self.live_plays(),
            bodies,
            gaits: self.session.gaits(),
            wheels: self.live_wheels(),
            mounts: self.live_mounts(),
            ruts: self.live_ruts(),
            runoff: self.live_runoff(),
            hands: self.live_hands(),
            lamps: std::collections::BTreeMap::new(),
            lamp_look: None,
            reveals: Vec::new(),
            parts: self
                .session
                .live()
                .map(gamecraft_engine::parts_state)
                .unwrap_or_default(),
            tracers: Vec::new(),
            marks: Vec::new(),
            shots: Vec::new(),
            effects: Vec::new(),
            wind: [0.0; 3],
            tick: self.session.live().map_or(0, gamecraft_sim::Sim::tick),
            hud: None,
            debug_shapes: self.session.debug_shapes(),
            ui: None,
            menu: None,
            // Nothing of the interface is drawn here.
            loading: None,
            look: None,
        };
        #[cfg(not(target_arch = "wasm32"))]
        self.provide_assets();
        let Some(pictures) = self.pictures.as_mut() else {
            return Err(
                "this host has no renderer, and a renderer is needed to pose a body; run \
                 gamecraft-cli on a machine with a GPU adapter, which sets one up"
                    .into(),
            );
        };
        let names = asked.clone();
        let answer = pictures.pose(
            self.session.current_world(),
            self.session.current_heights(),
            self.session.view_revision(),
            &request,
            &PoseRequest {
                entity,
                sockets: Some(&names),
            },
        )?;
        let frame = |f: &SocketFrame| json!({"position": f.position, "rotation": f.rotation});
        let mut shown = serde_json::Map::new();
        for (socket, joint, rest) in &rest {
            // Posed by the body; a body that is not posed has the document's frame; a socket
            // the body's pose does not reach is left out.
            let posed = answer
                .sockets
                .get(socket)
                .copied()
                .flatten()
                .or_else(|| (!answer.posed).then_some(rest.as_ref().copied()).flatten());
            if posed.is_none() {
                continue;
            }
            shown.insert(
                socket.clone(),
                json!({
                    "joint": joint,
                    "rest": rest.as_ref().map(frame),
                    "posed": posed.as_ref().map(frame),
                }),
            );
        }
        Ok(json!({
            "entity": entity,
            "name": name,
            "asset": asset,
            "tick": request.tick,
            "time_s": time_s,
            "playing": self.session.is_playing(),
            "weapon": answer.weapon.as_ref().map(frame),
            "sockets": Value::Object(shown),
        }))
    }

    /// What the simulation has of each character's body, for a renderer to pose a model
    /// skinned on the canonical skeleton; nothing when nothing plays.
    /// The ruts the wheels of the run left in soft ground, as the layer stands; `None` when
    /// nothing plays or no wheel sank.
    /// The water on the ground and where it is soaked, as the layer stands; `None` when
    /// nothing plays or nothing stands.
    pub(crate) fn live_runoff(&self) -> Option<std::sync::Arc<gamecraft_sim::RunoffView>> {
        self.session.live().and_then(|sim| sim.runoff_view())
    }

    pub(crate) fn live_ruts(&self) -> Option<gamecraft_sim::Ruts> {
        self.session
            .live()
            .filter(|sim| !sim.ruts().is_empty())
            .map(|sim| sim.ruts().clone())
    }

    /// What the simulation has of each vehicle's wheels, by entity, in the order of its
    /// `vehicle` component ([`gamecraft_sim::Sim::vehicle`]); empty when nothing plays.
    pub(crate) fn live_wheels(&self) -> Vec<(EntityId, Vec<gamecraft_sim::WheelState>)> {
        self.session.live().map_or_else(Vec::new, |sim| {
            sim.vehicles()
                .filter_map(|id| sim.vehicle(id).ok())
                .map(|vehicle| (vehicle.id, vehicle.wheels))
                .collect()
        })
    }

    /// What the simulation has of each vehicle's ring mounts, by entity: the state of each
    /// seat that has a `mount`, in the seats' order ([`gamecraft_sim::Sim::mount`]); empty
    /// when nothing plays.
    pub(crate) fn live_mounts(&self) -> Vec<(EntityId, Vec<gamecraft_sim::MountState>)> {
        self.session.live().map_or_else(Vec::new, |sim| {
            sim.vehicles()
                .filter_map(|id| sim.vehicle(id).ok())
                .map(|vehicle| {
                    let mounts: Vec<_> = vehicle.mounts.into_iter().flatten().collect();
                    (vehicle.id, mounts)
                })
                .filter(|(_, mounts)| !mounts.is_empty())
                .collect()
        })
    }

    fn live_bodies(&self) -> Vec<(EntityId, BodyState)> {
        let world = self.session.current_world();
        self.session
            .live()
            .map(|sim| {
                sim.bodies()
                    .filter_map(|(id, body)| {
                        let entity = world.entity(id)?;
                        let character = entity.character()?;
                        let posture = body.posture;
                        Some((
                            id,
                            BodyState {
                                upright: posture.upright,
                                lean: posture.lean,
                                head_yaw_deg: posture.head_yaw_deg,
                                head_pitch_deg: posture.head_pitch_deg,
                                reach_m: posture.reach(character),
                                velocity_mps: body.velocity,
                                grounded: body.grounded,
                                run: sim.input(id).is_some_and(|i| i.run),
                                aiming: sim.input(id).is_some_and(|i| i.aiming),
                                seat: crate::host::SeatState::of_pose(sim.seat_pose(id)),
                                swimming: sim.swimming(id).unwrap_or_default(),
                                under_water: sim.diving(id).is_some_and(|d| d.under),
                                down_alive: sim.downed(id).is_some_and(|downed| !downed.is_dead()),
                                up_since_tick: sim.up_since_tick(id),
                                carry: sim.carry(id),
                                drag: sim.drag(id),
                                dragged: sim.dragging_of(id).is_some(),
                                dragged_normal: sim.lying_normal(id),
                                place: sim.seat_place(id),
                                fall: sim.fallen(id).cloned(),
                            },
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Each character's selected weapon and its current switch from the simulation; nothing
    /// when nothing plays.
    fn live_hands(&self) -> std::collections::BTreeMap<EntityId, crate::host::HandsState> {
        self.session
            .live()
            .map(crate::host::HandsState::all)
            .unwrap_or_default()
    }

    /// The reloads under way, as the simulation says of them, for a renderer to pose every
    /// character's weapon; nothing when nothing plays.
    fn live_reloads(&self) -> Vec<(EntityId, crate::host::ReloadState)> {
        self.session
            .live()
            .map(|sim| {
                sim.bodies()
                    .filter_map(|(id, _)| {
                        let r = sim.reload_of(id)?;
                        Some((
                            id,
                            crate::host::ReloadState {
                                done: r.done,
                                empty: r.empty,
                                total_s: r.total_s,
                            },
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The weapons that are down (lowered on a toggle, or by a run), as the simulation says
    /// of them, for a renderer to pose them; nothing when nothing plays.
    fn live_downs(&self) -> Vec<(EntityId, crate::host::DownState)> {
        self.session
            .live()
            .map(|sim| {
                sim.bodies()
                    .filter_map(|(id, _)| {
                        Some((id, crate::host::DownState::of(sim.weapon_down(id)?)))
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The clips characters play by name (`anim.play`), as the simulation says of them, for
    /// a renderer to lay over the locomotion; nothing when nobody plays.
    fn live_plays(&self) -> Vec<(EntityId, crate::host::PlayState)> {
        self.session
            .live()
            .map(|sim| {
                sim.clips_playing()
                    .map(|(id, run)| (id, crate::host::PlayState::of(run)))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// What the launchers did in the last second of steps ([`crate::host::ShotState`]), for a
    /// renderer to play what the window plays of them; nothing when nothing plays. With what
    /// the simulation holds that no step reported yet: a shot `sim.fire` fired in the tick the
    /// world stands on, which the next `sim.step` reports, so a picture taken between the two
    /// shows it (the window is told it with the step, from the same list).
    fn live_shots(&self) -> Vec<crate::host::ShotState> {
        let Some(sim) = self.session.live() else {
            return Vec::new();
        };
        self.session
            .shots()
            .iter()
            .chain(sim.shots_pending())
            .flat_map(|shot| crate::host::ShotState::of(shot, |id| sim.launcher_of(id)))
            .collect()
    }

    /// `prefab.picture`: the engine describes the shot ([`gamecraft_engine::Session::prefab_shot`];
    /// its parameters are checked here as every command's are) and the host's pictures draw
    /// it ([`crate::Pictures::prefab`]), after the files of the models the shot shows are
    /// handed over as for any picture. Without pictures that refusal is the one of
    /// `view.render`. The answer is the engine's description with the picture.
    fn prefab_picture(&mut self, command: &str, params: &Value) -> Result<Value, String> {
        self.prefab_picture_of(command, params)
            .map_err(|why| format!("{command}: {why}"))
    }

    /// [`Host::prefab_picture`] without the command id in front of the error.
    fn prefab_picture_of(&mut self, command: &str, params: &Value) -> Result<Value, String> {
        let Some(spec) = self.session.spec(command) else {
            return Err(unknown_command(command, &self.command_docs()));
        };
        spec.check(params)
            .map_err(|why| format!("bad parameters: {why}"))?;
        let bad = |why: String| format!("bad parameters: {why}");
        let fields =
            Fields::new(command, "parameter", Some(params), &spec_keys(spec)).map_err(bad)?;
        let prefab = fields.required_str("prefab").map_err(bad)?;
        let size_px = picture_side(
            &fields,
            "size_px",
            u64::from(gamecraft_engine::PREFAB_PICTURE_PX),
        )
        .map_err(bad)?;
        let yaw_deg = fields
            .number("yaw_deg")
            .map_err(strip_owner)?
            .unwrap_or(0.0);
        let target = match fields.str("path").map_err(bad)? {
            Some(path) => Some(self.picture_path(path)?),
            None => None,
        };
        let shot = self
            .session
            .prefab_shot(prefab, size_px, yaw_deg)
            .map_err(|why| match why {
                gamecraft_engine::CommandError::BadParams(why) => {
                    format!("bad parameters: {why}")
                }
                other => other.to_string(),
            })?;
        #[cfg(not(target_arch = "wasm32"))]
        self.provide_assets();
        let Some(pictures) = self.pictures.as_mut() else {
            return Err("this host has no renderer, and a picture needs one".to_string());
        };
        let rendered = pictures
            .prefab(&shot)
            .map_err(|why| format!("the picture could not be drawn: {why}"))?;
        let Value::Object(mut out) = shot.described() else {
            return Err("internal error (a bug): the shot was not described as an object".into());
        };
        // What the renderer says of the picture, under the engine's own description.
        if let Value::Object(info) = rendered.info {
            for (key, value) in info {
                out.entry(key).or_insert(value);
            }
        }
        out.insert("drawn".into(), Value::Bool(true));
        match &target {
            Some(path) => {
                write_picture(path, &rendered.png)?;
                out.insert("path".into(), json!(path.display().to_string()));
                out.insert("bytes".into(), json!(rendered.png.len()));
            }
            None => {
                out.insert("mime".into(), json!("image/png"));
                out.insert("base64".into(), json!(base64(&rendered.png)));
            }
        }
        out.insert("width".into(), json!(shot.size_px));
        out.insert("height".into(), json!(shot.size_px));
        Ok(Value::Object(out))
    }

    fn view_render(&mut self, p: &Fields) -> Result<Value, String> {
        // A picture from the cells round the view that were read first, the rest unread: the
        // ids of the part are not the whole's (an id is an entity's place in the resolved
        // order, and the cells unread hold places), so no entity is named by id until the
        // rest is read. By name is right, as it always is.
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(opening) = &self.opening {
            let said = |what: &str, value: Option<&Value>| match value {
                Some(Value::Number(n)) => Err(format!(
                    "`{what}`: the project was opened with the cells round the view read first \
                     and {} of its cells are not read yet, so the id {n} is not the whole's; \
                     name the entity by name, or run any other command first, which reads the \
                     rest",
                    opening.rest.len()
                )),
                _ => Ok(()),
            };
            said("follow", p.get("follow").and_then(|f| f.get("entity")))?;
            said(
                "follow.map",
                p.get("follow")
                    .and_then(|f| f.get("map"))
                    .and_then(|m| m.get("entity")),
            )?;
            said("camera", p.get("camera").and_then(|c| c.get("entity")))?;
            said("for", p.get("for"))?;
            said("other", p.get("other"))?;
        }
        let width = picture_side(p, "width", RENDER_DEFAULT_WIDTH)?;
        let height = picture_side(p, "height", RENDER_DEFAULT_HEIGHT)?;
        // Whether the picture looks through the character's eyes raised into what it carries.
        let mut held_view = false;
        let mut focus = 0.0;
        // The map screen over the picture (`follow.map`): the camera is nothing then.
        #[cfg(not(target_arch = "wasm32"))]
        let mut map = None;
        #[cfg(target_arch = "wasm32")]
        let map = None;
        // The world the picture shows: while a world plays, the running world; while nothing
        // plays, the document with every door that stands open where its panel stands, as the
        // running world will show it at its first tick (`Session::picture_world`). The camera
        // and the scene are taken from it, so they cannot disagree.
        let shown = self.session.picture_world();
        let camera = match (p.get("camera"), p.get("follow")) {
            (Some(_), Some(_)) => {
                return Err(
                    "give `camera` or `follow`, not both; give neither to frame the whole world"
                        .into(),
                );
            }
            (Some(camera), None)
                if camera.as_object().is_some_and(|fields| {
                    fields.is_empty()
                        || [
                            "mode",
                            "projection",
                            "fov_deg",
                            "height_m",
                            "near_m",
                            "far_m",
                            "look_at",
                            "yaw_deg",
                            "pitch_deg",
                            "roll_deg",
                            "offset",
                            "follow_height_m",
                            "turn_with_entity",
                            "look",
                        ]
                        .iter()
                        .any(|key| fields.contains_key(*key))
                }) =>
            {
                self.configured_camera(
                    WorldCamera::read(camera).map_err(|why| format!("`camera`: {why}"))?,
                )?
            }
            (Some(camera), None) => camera_request(camera, &shown)?,
            #[cfg(not(target_arch = "wasm32"))]
            (None, Some(follow)) if follow.get("map").is_some() => {
                map = Some(crate::map::request(
                    follow,
                    self,
                    self.session.current_world(),
                )?);
                CameraRequest::Framing
            }
            #[cfg(target_arch = "wasm32")]
            (None, Some(follow)) if follow.get("map").is_some() => {
                return Err(
                    "`follow.map` needs a native host with an open project; run gamecraft-cli"
                        .into(),
                );
            }
            (None, Some(follow)) => {
                let (camera, raised, focused) = follow_camera(follow, &shown)?;
                held_view = raised;
                focus = focused;
                let mut camera = camera;
                // A running character is seen from where its posture puts its eyes, looking
                // where its player looks, up and down too; a standing body in a document from its `eye_height_m`.
                if let CameraRequest::FirstPerson { entity, eye } = &mut camera
                    && let Some(sim) = self.session.live()
                {
                    *eye = Eye::of(sim, *entity);
                }
                camera
            }
            (None, None) => match &self.session.current_world().view.camera {
                Some(settings) => self.configured_camera(settings.clone())?,
                None => CameraRequest::Framing,
            },
        };
        let time_s = match p.number("time_s").map_err(strip_owner)? {
            Some(t) if t < 0.0 => {
                return Err(format!("`time_s` is {t}; it must be at least 0"));
            }
            Some(t) => t,
            None => self.session.live().map_or(0.0, |sim| sim.time_s()),
        };
        let target = match p.str("path").map_err(strip_owner)? {
            Some(path) => Some(self.picture_path(path)?),
            None => None,
        };
        let hidden = camera.hidden_character();
        // The sun's shadow filter of this picture; a radius only spreads a 16-tap filter.
        let shadow_filter = match p.str("shadow_filter").map_err(strip_owner)? {
            Some(name) => Some(PictureShadowFilter::parse(name).map_err(strip_owner)?),
            None => None,
        };
        let shadow_radius_m = p.number("shadow_radius_m").map_err(strip_owner)?;
        if let Some(radius) = shadow_radius_m {
            if !(0.0..=1.0).contains(&radius) {
                return Err(format!(
                    "`shadow_radius_m` {radius} is outside 0 to 1 metres; use for example 0.1"
                ));
            }
            if !shadow_filter.is_some_and(PictureShadowFilter::takes_radius) {
                return Err(
                    "`shadow_radius_m` goes with a 16-tap filter: `shadow_filter` pcf16 or \
                     pcss; name one of those, or leave the radius out"
                        .into(),
                );
            }
        }
        // The picture's own exposure in stops (on top of the automatic one), else the world's.
        let exposure = p.number("exposure").map_err(strip_owner)?;
        if let Some(stops) = exposure
            && !(-EXPOSURE_STOPS_MAX..=EXPOSURE_STOPS_MAX).contains(&stops)
        {
            return Err(format!(
                "`exposure` {stops} is outside -{EXPOSURE_STOPS_MAX} to {EXPOSURE_STOPS_MAX} stops; \
                 use for example -1"
            ));
        }
        // Through a character's eyes, what it holds is aimed when its input says so.
        let aiming = hidden.is_some()
            && self
                .session
                .live()
                .and_then(|sim| camera.followed().and_then(|(id, _)| sim.input(id)))
                .is_some_and(|i| i.aiming);
        // The reloads under way, as the simulation says of them: the followed character's
        // for what it holds in the first person, and every character's for the pose.
        let followed = hidden.and_then(|_| camera.followed().map(|(id, _)| id));
        // What the mounts of the followed character's weapon magnify its aim with, as the
        // simulation says of them: 1 without such a mount, behind nobody, and while nothing
        // plays.
        let aim_zoom = followed
            .filter(|_| hidden.is_some())
            .and_then(|id| self.session.live().map(|sim| sim.aim_zoom(id)))
            .unwrap_or(1.0);
        let reloads = self.live_reloads();
        let reload = self.session.live().and_then(|sim| {
            followed
                .filter(|_| hidden.is_some())
                .and_then(|id| sim.reload_of(id))
                .map(|r| crate::host::ReloadState {
                    done: r.done,
                    empty: r.empty,
                    total_s: r.total_s,
                })
        });
        // The weapons that are down, as the simulation says of them.
        let downs = self.live_downs();
        let down = self.session.live().and_then(|sim| {
            followed
                .filter(|_| hidden.is_some())
                .and_then(|id| sim.weapon_down(id))
                .map(crate::host::DownState::of)
        });
        // How far the followed character's body lies, as the simulation says of its posture:
        // through its eyes what it carries rests at the height of its sight, as the window
        // holds it (the same function, `Posture::lying`).
        let lying = self
            .session
            .live()
            .and_then(|sim| followed.and_then(|id| sim.posture(id)))
            .map_or(0.0, gamecraft_sim::Posture::lying);
        // What the simulation has of each character's body, for the renderer to pose a model
        // skinned on the canonical skeleton; nothing when nothing plays.
        let bodies = self.live_bodies();
        // The lamps the `flashlight` action switched, and where the character seen through
        // looks: its spot points that way.
        let (lamps, lamp_look) = self.session.live().map_or_else(
            || (std::collections::BTreeMap::new(), None),
            |sim| {
                let look = camera
                    .followed()
                    .filter(|(_, in_eyes)| *in_eyes)
                    .and_then(|(id, _)| sim.look(id).map(|v| (id, v)));
                (sim.lamps_switched().clone(), look)
            },
        );
        // The surfaces the echoes of commanded sounds showed, still shown at this tick.
        let reveals = self
            .session
            .live()
            .map_or_else(Vec::new, |sim| sim.reveals().collect());
        // What the simulation has of the launchers' separable parts: held by state, loose in
        // the world, and the nodes of a weapon's model that are out.
        let parts = self
            .session
            .live()
            .map(gamecraft_engine::parts_state)
            .unwrap_or_default();
        // The streaks of the projectiles in flight: what the window draws of them too.
        let tracers = self
            .session
            .live()
            .map(|sim| {
                sim.projectiles()
                    .iter()
                    .filter_map(|p| {
                        Some(StreakState {
                            streak: p.streak(0.0)?,
                            held_by: sim.mount_at(p.shooter).is_none().then_some(p.shooter),
                            launch: p.muzzle,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        // The HUD over the picture: what the profile shows for the character the camera
        // follows, in the camera's view; a vehicle's camera, the character seated in it that
        // the view belongs to (the engine's one rule, which the window draws by too).
        let hud = match p.str("hud").map_err(strip_owner)? {
            Some(id) => {
                self.sync_hud_keys();
                let view = if camera
                    .followed()
                    .is_some_and(|(_, first_person)| first_person)
                {
                    gamecraft_project::hud::ViewKind::First
                } else {
                    gamecraft_project::hud::ViewKind::Third
                };
                let who = camera.followed().map(|(id, _)| id);
                let shown = self
                    .session
                    .hud_shown(Some(id), who, view)
                    .map_err(|why| format!("`hud`: {why}"))?;
                Some(crate::host::HudRequest { shown })
            }
            None => None,
        };
        // The inventory screen over the picture: what the engine says it shows, with the
        // pack's layout; or a menu, with this host's controls: its first screen, or the one
        // `screen` names (a menu of several screens: the one a person opened).
        let screen = p.str("ui").map_err(strip_owner)?;
        let named_screen = p.str("screen").map_err(strip_owner)?;
        let menu = match screen {
            Some(id) if id != "inventory" => {
                if p.get("for").is_some() || p.get("other").is_some() {
                    return Err("`for` and `other` go with `ui`: \"inventory\"".into());
                }
                if hud.is_some() {
                    return Err(
                        "`hud` and `ui` are each drawn over the picture: one of them".into(),
                    );
                }
                // A menu in a state of its own (2026-12-22): a row selected, under the
                // pointer, held, busy, a confirm open, an outcome or a notice, for a preview.
                let preview = crate::menu::Preview::read(p.get("menu_state"))?;
                let view = self
                    .menu_view_preview(id, named_screen, &preview)
                    .map_err(menu_picture_error)?;
                Some(crate::host::MenuRequest {
                    view,
                    pressed: preview.pressed.clone(),
                    notice: preview.notice.is_some(),
                })
            }
            _ => {
                if named_screen.is_some() {
                    return Err(
                        "`screen` names a screen of the menu `ui` names: give `ui` a menu's id \
                         (the inventory screen has no screens of its own)"
                            .into(),
                    );
                }
                None
            }
        };
        let ui = match screen {
            Some(id) if id != "inventory" => None,
            Some("inventory") => {
                let world = self.session.current_world();
                let entity = |key: &str| -> Result<Option<EntityId>, String> {
                    match p.get(key) {
                        None | Some(Value::Null) => Ok(None),
                        Some(Value::Number(n)) => n
                            .as_u64()
                            .map(EntityId)
                            .filter(|id| world.entity(*id).is_some())
                            .map(Some)
                            .ok_or_else(|| format!("`{key}`: no entity has the id {n}")),
                        Some(Value::String(name)) => world
                            .find(name)
                            .map(Some)
                            .map_err(|e| format!("`{key}`: {e}")),
                        Some(_) => Err(format!("`{key}` must be an entity id or name")),
                    }
                };
                let open = self.session.ui_open_for();
                let who = match entity("for")? {
                    Some(id) => id,
                    None => open
                        .map(|(w, _)| w)
                        .or_else(|| camera.followed().map(|(id, _)| id))
                        .or_else(|| self.session.hud_default_player())
                        .ok_or("`for`: the world has no character whose screen to draw")?,
                };
                let other = match entity("other")? {
                    Some(id) => Some(id),
                    None => open.filter(|(w, _)| *w == who).and_then(|(_, o)| o),
                };
                let view = self
                    .session
                    .ui_view_for(who, other)
                    .map_err(|why| format!("`ui`: {why}"))?;
                Some(crate::host::UiRequest {
                    view,
                    layout: self.session.inventory_layout(),
                })
            }
            Some(_) => {
                if p.get("for").is_some() || p.get("other").is_some() {
                    return Err("`for` and `other` go with `ui`: \"inventory\"".into());
                }
                None
            }
            None => {
                if p.get("for").is_some() || p.get("other").is_some() {
                    return Err("`for` and `other` go with `ui`: \"inventory\"".into());
                }
                None
            }
        };
        let ui_info = ui
            .as_ref()
            .map(|u| {
                let items = |pane: &gamecraft_project::inventory_ui::PaneView| {
                    pane.ground.len() + pane.slots.iter().map(|s| s.items.len()).sum::<usize>()
                };
                json!({
                    "screen": u.view.screen,
                    "drawn": items(&u.view.own) + items(&u.view.other) + u.view.moving.len(),
                })
            })
            .or_else(|| {
                menu.as_ref().map(|m| {
                    json!({
                        "screen": m.view.screen,
                        "menu": m.view.menu,
                        "drawn": m.view.rows(),
                    })
                })
            });
        let hud_info = hud.as_ref().map(|h| {
            json!({
                "profile": h.shown.profile.id,
                "for": h.shown.who.map(|id| id.0),
                "drawn": h.shown.shown.iter().filter(|s| s.drawn).count(),
            })
        });
        // A loading screen in the picture's place (`docs/design/hud.md`, *Loading screens*).
        let loading = match p.get("loading").filter(|v| !v.is_null()) {
            Some(value) => {
                if hud.is_some() || ui.is_some() || menu.is_some() {
                    return Err(
                        "`loading` draws a loading screen in the picture's place: not with \
                         `hud` or `ui`"
                            .into(),
                    );
                }
                Some(crate::loading::request(&self.session, value)?)
            }
            None => None,
        };
        let loading_info = loading
            .as_ref()
            .map(|l| crate::loading::info(l, &self.session));
        let look =
            (hud.is_some() || ui.is_some() || menu.is_some() || loading.is_some()).then(|| {
                crate::host::UiLook {
                    settings: self.session().settings().clone(),
                    texts: std::sync::Arc::new(self.session().catalog_texts()),
                }
            });
        let request = RenderRequest {
            width,
            height,
            camera,
            time_s,
            natural: self.session().current_ground().and_then(|g| g.natural),
            hidden,
            plays: self.live_plays(),
            aiming,
            playing: self.session.live().is_some(),
            aim_zoom,
            reload,
            focus,
            held_view,
            map,
            menu,
            shadow_filter,
            shadow_radius_m,
            exposure,
            reloads,
            downs,
            down,
            // Through its eyes a lying body rests what it carries at the height of its sight.
            lying,
            bodies,
            gaits: self.session.gaits(),
            wheels: self.live_wheels(),
            mounts: self.live_mounts(),
            ruts: self.live_ruts(),
            runoff: self.live_runoff(),
            hands: self.live_hands(),
            lamps,
            lamp_look,
            reveals,
            parts,
            tracers,
            // Placed where what each mark stays on stands at the simulation's tick
            // (`Session::placed_marks`): a picture draws them as they are handed over.
            marks: self.session.placed_marks_without(hidden),
            // What the launchers did in the steps: the clips, the kicks and the flashes, as the
            // window hands them over from each step's answer.
            shots: self.live_shots(),
            // The particles of the effects: the runs playing on the simulation's clock, or a
            // document's standing emitters warm at the clock of the picture, where the picture
            // shows what carries them.
            effects: match self.session.live() {
                Some(_) => self.session.effect_runs_without(hidden),
                None => gamecraft_engine::effects::document_effects(
                    &self.session.picture_world(),
                    time_s,
                ),
            },
            wind: self.session.current_world().environment.wind_vector(),
            tick: self.session.live().map_or(0, gamecraft_sim::Sim::tick),
            hud,
            debug_shapes: self.session.debug_shapes(),
            ui,
            loading,
            look,
        };
        #[cfg(not(target_arch = "wasm32"))]
        self.provide_assets();
        let Some(pictures) = self.pictures.as_mut() else {
            return Err(
                "this host has no renderer, and a renderer is needed to draw a picture; run \
                 gamecraft-cli on a machine with a GPU adapter, which sets one up"
                    .into(),
            );
        };
        let rendered = pictures.render(
            &self.session.picture_world(),
            self.session.current_heights(),
            self.session.view_revision(),
            &request,
        )?;
        let mut out = match rendered.info {
            Value::Object(map) => map,
            Value::Null => Map::new(),
            other => {
                let mut map = Map::new();
                map.insert("info".into(), other);
                map
            }
        };
        // The renderer says of each model and decal image it could not draw; the host says
        // which of them no pack provides and what to do, in a sentence each. A renderer that
        // lists its problems keeps the list, empty or not.
        let listed = matches!(out.get("problems"), Some(Value::Array(_)));
        let mut problems = match out.remove("problems") {
            Some(Value::Array(list)) => list,
            _ => Vec::new(),
        };
        problems.extend(self.missing_pack_lines().into_iter().map(Value::String));
        if listed || !problems.is_empty() {
            out.insert("problems".into(), Value::Array(problems));
        }
        match target {
            Some(path) => {
                write_picture(&path, &rendered.png)?;
                out.insert("path".into(), json!(path.display().to_string()));
                out.insert("bytes".into(), json!(rendered.png.len()));
            }
            None => {
                out.insert("mime".into(), json!("image/png"));
                out.insert("base64".into(), json!(base64(&rendered.png)));
            }
        }
        out.insert("width".into(), json!(width));
        out.insert("height".into(), json!(height));
        // Drawn from the cells round the view that were read first, the rest unread: the
        // picture says so, and what it left out is read before any other command.
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(opening) = &self.opening {
            out.insert(
                "near".into(),
                json!({
                    "read_first": opening.parts.near.iter().map(|c| [c.x, c.z]).collect::<Vec<_>>(),
                    "entities": self.session.current_world().entity_count(),
                    "unread": opening.rest.len(),
                }),
            );
        }
        if let Some(info) = hud_info {
            out.insert("hud".into(), info);
        }
        if let Some(info) = ui_info {
            out.insert("ui".into(), info);
        }
        if let Some(info) = loading_info {
            out.insert("loading".into(), info);
        }
        Ok(Value::Object(out))
    }

    /// Tells the session the names of the keys its HUD prompts show, from the host's controls
    /// (the first keyboard binding of each action a profile's prompt names).
    pub fn sync_hud_keys(&mut self) {
        let keys = self
            .session
            .hud_key_actions()
            .into_iter()
            .filter_map(|action| {
                let label = self.controls.key_label(&action)?;
                Some((action, label))
            })
            .collect();
        self.session.set_hud_keys(keys);
    }

    /// `graph.state`: what the pictures played for a character's locomotion
    /// ([`Pictures::locomotion_state`]), or what a window's latest frame played
    /// ([`Frame::locomotion_state`]), which says first where a host is in a window; with
    /// `graph: "behaviour"` what the simulation runs the character's behaviour on, without
    /// pictures ([`Self::behaviour_graph_state`]).
    fn graph_state(&mut self, p: &Fields) -> Result<Value, String> {
        let world = self.session.current_world();
        let Some(value) = p.get("entity") else {
            return Err("`entity` must be given: a character's id or name".into());
        };
        let entity = entity_of("`entity`", value, world)?;
        if world.entity(entity).is_none_or(|e| e.character().is_none()) {
            return Err(format!(
                "`entity` must be a character; {entity} is not one (entity.add with a \
                 `character` component makes one)"
            ));
        }
        // `graph: "behaviour"` (the only other value the spec allows): the simulation says.
        if matches!(p.get("graph"), Some(Value::String(g)) if g == "behaviour") {
            return self.behaviour_graph_state(entity);
        }
        // A window's own frames say first ([`Frame::locomotion_state`]): they are what the
        // person saw, and a picture's renderer poses apart. The pictures
        // ([`Pictures::locomotion_state`]) answer where no window is.
        let (said, by, have) = match (self.frame.as_mut(), self.pictures.as_mut()) {
            (Some(frame), _) => (
                frame.locomotion_state(entity),
                "the window's latest frame",
                "has",
            ),
            (None, Some(pictures)) => (pictures.locomotion_state(entity), "the pictures", "have"),
            (None, None) => {
                return Err(
                    "this host has no pictures, so nothing poses a character: the command \
                     line's renderer has (a GPU or a software adapter), and a window answers \
                     from its own frames (gamecraft-cli mcp --bridge)"
                        .to_string(),
                );
            }
        };
        // Said by name and by id: the name is what the caller gave, the id what the answer holds.
        let named = world.entity(entity).map_or_else(
            || format!("`{entity}`"),
            |e| format!("`{}` ({entity})", e.name),
        );
        said.ok_or_else(|| {
            format!(
                "{by} {have} not posed {named} by a locomotion graph yet: draw first, and its \
                 model must be a character's with locomotion clips (asset.list says what a \
                 model's file holds, and why a clip is not played)"
            )
        })
    }

    /// `graph.state {graph: "behaviour"}`: the state machine the character's behaviour
    /// decides with, from the simulation ([`gamecraft_engine::Session::run`] of
    /// `ai.inspect`), in the shape of the pictures' answer: the machine (the engine's own
    /// or the one the behaviour names; `refused` says why it is not that one), the one
    /// state a behaviour is in, what the last step was fed and what it found odd. While not
    /// playing there is no state.
    fn behaviour_graph_state(&mut self, entity: EntityId) -> Result<Value, String> {
        let v = self
            .session
            .run("ai.inspect", &json!({ "entity": entity.0 }))
            .map_err(|e| e.to_string())?;
        let Some(g) = v.get("graph").filter(|g| g.is_object()) else {
            return Err(format!(
                "`entity` must be a character with a behaviour; {entity} has none (entity.add \
                 or ai.set gives it one)"
            ));
        };
        let playing = g["state"].is_object();
        let layers: Vec<Value> = g["state"]
            .as_object()
            .map(|s| {
                vec![json!({
                    "id": s["id"],
                    "name": s["id"],
                    "clip": s["doing"],
                    "share": 1.0,
                    "time_s": s["time_s"],
                    "since_s": s["since_s"],
                })]
            })
            .unwrap_or_default();
        Ok(json!({
            "entity": entity.0,
            "graph": "behaviour",
            "machine": g["id"],
            "own": g["own"],
            "refused": g["refused"],
            "layers": layers,
            "parameters": if playing { g["fed"].clone() } else { Value::Null },
            "rate": if playing { json!(1.0) } else { Value::Null },
            "fading": Value::Null,
            "problems": if playing { g["problems"].clone() } else { Value::Null },
        }))
    }

    /// The window's latest frame ([`Frame`]), as `view.render` answers a picture without a
    /// path: base64, with the size from the PNG itself and what the window says of it.
    fn view_screenshot(&mut self) -> Result<Value, String> {
        let rendered = self
            .frame
            .as_mut()
            .ok_or_else(|| "this host has no window, so there is no frame to take".to_string())?
            .frame()?;
        let (width, height) = png_size(&rendered.png)?;
        let mut out = match rendered.info {
            Value::Object(map) => map,
            Value::Null => Map::new(),
            other => {
                let mut map = Map::new();
                map.insert("info".into(), other);
                map
            }
        };
        out.insert("mime".into(), json!("image/png"));
        out.insert("base64".into(), json!(base64(&rendered.png)));
        out.insert("width".into(), json!(width));
        out.insert("height".into(), json!(height));
        Ok(Value::Object(out))
    }

    /// `view.stats`: what the window's last frames cost and did, as the window said right
    /// before this line ran ([`Frame::stats`]) and after it forgot them for a `reset` true;
    /// without a window, what the pictures the host drew of a world cost and did
    /// ([`Pictures::stats`]), under the same names.
    fn view_stats(&mut self, p: &Fields) -> Result<Value, String> {
        let reset = p.bool("reset")?.unwrap_or(false);
        if let Some(frame) = self.frame.as_mut() {
            return frame.stats(reset);
        }
        self.pictures
            .as_mut()
            .filter(|pictures| pictures.draws_worlds())
            .ok_or_else(|| {
                "this host has no window and no renderer, so there are no frames to measure"
                    .to_string()
            })?
            .stats(reset)
    }

    /// `view.loading`: what the window is loading, as the window said right before this line
    /// ran ([`Frame::loading`]), after leaving a failed loading for `back` true; a host without
    /// a window loads nothing.
    fn view_loading(&mut self, p: &Fields) -> Result<Value, String> {
        let back = p.bool("back")?.unwrap_or(false);
        match self.frame.as_mut() {
            Some(frame) => frame.loading(back),
            None if back => Err(
                "`back`: this host has no window, so no loading to leave; over the bridge to a \
                 window (gamecraft-cli mcp --bridge) it is the window's"
                    .into(),
            ),
            None => Ok(crate::loading::headless(&self.session)),
        }
    }

    /// Whether the host's pictures stream cells: a renderer that draws a world on request
    /// ([`Pictures::draws_worlds`]). A window's pictures draw a prefab alone for its catalog
    /// and no world, so `view.streaming` is then as for a host without pictures: it asks the
    /// window's frame, and never them.
    fn pictures_stream(&self) -> bool {
        self.pictures
            .as_ref()
            .is_some_and(|pictures| pictures.draws_worlds())
    }

    /// `view.streaming`: streams cells near the viewer, or says how they are, from the
    /// renderer's streamer (`docs/design/streaming.md`). A host with pictures that draw a
    /// world on request sets its renderer's streamer and answers from it; a window, whose
    /// pictures draw none, answers what its control asked the window right before the line
    /// ran, as `view.screenshot` answers its kept frame.
    fn view_streaming(&mut self, p: &Fields) -> Result<Value, String> {
        let ask = StreamingAsk::read_fields(p).map_err(strip_owner)?;
        if let Some(pictures) = self
            .pictures
            .as_mut()
            .filter(|pictures| pictures.draws_worlds())
        {
            let current = pictures.streaming().map(|report| report.settings);
            let settings = ask.resolve(current)?;
            if settings != current {
                pictures.set_streaming(settings)?;
            }
            if let Some(eye) = ask.eye {
                pictures.set_view_point(eye);
            }
            return Ok(match pictures.streaming() {
                Some(report) => streaming_json(&report),
                None => streaming_off_json(),
            });
        }
        match self.frame.as_mut() {
            Some(frame) => frame
                .streaming(ask)
                .map(|report| report.map_or_else(streaming_off_json, |r| streaming_json(&r))),
            None => Err(
                "this host has no renderer, and streaming cells needs one: the command line's \
                 pictures, or a window"
                    .into(),
            ),
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn picture_path(&self, path: &str) -> Result<std::path::PathBuf, String> {
        crate::files::resolve(&self.access, path, crate::files::Direction::Write, "png")
    }

    #[cfg(target_arch = "wasm32")]
    fn picture_path(&self, path: &str) -> Result<std::path::PathBuf, String> {
        Err(format!(
            "`{}`: pictures cannot be written to files in the browser; leave `path` out",
            shorten(path)
        ))
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn write_picture(path: &std::path::Path, png: &[u8]) -> Result<(), String> {
    crate::files::write_whole(path, png)
}

#[cfg(target_arch = "wasm32")]
fn write_picture(_path: &std::path::Path, _png: &[u8]) -> Result<(), String> {
    Err("pictures cannot be written to files in the browser".into())
}

/// The width and height in the header of a PNG; the error says when the bytes are no PNG.
fn png_size(png: &[u8]) -> Result<(u32, u32), String> {
    const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    if png.get(..8) != Some(&SIGNATURE[..]) || png.get(12..16) != Some(b"IHDR") {
        return Err("the frame is not a PNG: its signature is not there".to_string());
    }
    // The first chunk (IHDR) holds the width and the height, four big-endian bytes each.
    let byte = |at: usize| {
        png.get(at)
            .copied()
            .ok_or_else(|| "the frame is not a PNG: it is cut short".to_string())
    };
    let side = |from: usize| -> Result<u32, String> {
        let raw = u32::from_be_bytes([
            byte(from)?,
            byte(from + 1)?,
            byte(from + 2)?,
            byte(from + 3)?,
        ]);
        (raw > 0)
            .then_some(raw)
            .ok_or_else(|| "the frame is not a PNG: a side of it is 0".to_string())
    };
    Ok((side(16)?, side(20)?))
}

/// The keys of a spec, for [`Fields`] (the spec has already refused any other key).
fn spec_keys(spec: &CommandSpec) -> Vec<&str> {
    spec.params.iter().map(|p| p.name.as_str()).collect()
}

/// A [`Fields`] error without the `owner: ` in front (the caller puts the command id there).
/// The engine's error without its owner ("sim.save: start playing before saving" becomes
/// "start playing before saving"): for an engine error the command adds its own name in
/// front again, and for a parameter's, whose owner is "parameter". Never for a sentence of
/// the host's own that may hold a colon ("`slot` is \"../x\"; it is a slot's name: ..."): the
/// part before the first ": " would be lost.
pub(crate) fn strip_owner(message: String) -> String {
    match message.split_once(": ") {
        Some((_, rest)) => rest.to_string(),
        None => message,
    }
}

/// A picture side from `key`, 16 to 4096 pixels.
fn picture_side(p: &Fields, key: &str, default: u64) -> Result<u32, String> {
    let Some(value) = p.get(key) else {
        return u32::try_from(default).map_err(|e| e.to_string());
    };
    value
        .as_u64()
        .filter(|n| (PICTURE_MIN_SIDE..=PICTURE_MAX_SIDE).contains(n))
        .and_then(|n| u32::try_from(n).ok())
        .ok_or_else(|| {
            format!(
                "`{key}` must be a whole number of pixels from {PICTURE_MIN_SIDE} to \
                 {PICTURE_MAX_SIDE}, got {}",
                shorten(&value.to_string())
            )
        })
}

/// The `camera` object of `view.render`: a camera of the world (`entity` alone), or a camera
/// given by its position and target.
fn camera_request(value: &Value, world: &World) -> Result<CameraRequest, String> {
    let c = Fields::new(
        "`camera`",
        "key",
        Some(value),
        &["entity", "position", "target", "fov_y_deg"],
    )?;
    match c.get("entity") {
        Some(entity) => {
            if ["position", "target", "fov_y_deg"]
                .into_iter()
                .any(|key| c.get(key).is_some())
            {
                return Err(
                    "`camera`: give `entity` alone; a camera of the world stands where its \
                     entity stands and looks where it faces, so `position`, `target` and \
                     `fov_y_deg` belong to a camera given by numbers"
                        .into(),
                );
            }
            let id = entity_of("`camera`", entity, world)?;
            match world.entity(id) {
                Some(e) if e.camera().is_some() => Ok(CameraRequest::Stored { entity: id }),
                Some(e) => Err(format!(
                    "`camera`: entity `{}` (id {}) has no camera component; add one with \
                     entity.set_component {{\"component\": {{\"type\": \"camera\"}}}}, or give a \
                     camera as `position` and `target`",
                    e.name, e.id.0
                )),
                None => Err(format!(
                    "`camera`: no entity has the id {}; world.inspect lists them",
                    id.0
                )),
            }
        }
        None => look_at(&c),
    }
}

/// The `camera` object of `view.render` given by numbers: `position`, `target`, `fov_y_deg`.
fn look_at(c: &Fields) -> Result<CameraRequest, String> {
    let position = c.point3("position")?.ok_or_else(|| c.missing("position"))?;
    let target = c.point3("target")?.ok_or_else(|| c.missing("target"))?;
    if position == target {
        return Err(
            "`camera`: `target` is where the camera stands; give a point it looks at".into(),
        );
    }
    let fov_y_deg = c.number("fov_y_deg")?.unwrap_or(DEFAULT_FOV_Y_DEG);
    if !(MIN_FOV_Y_DEG..=MAX_FOV_Y_DEG).contains(&fov_y_deg) {
        return Err(format!(
            "`camera`: `fov_y_deg` is {fov_y_deg}; it must be from {MIN_FOV_Y_DEG} to \
             {MAX_FOV_Y_DEG} degrees"
        ));
    }
    Ok(CameraRequest::LookAt {
        position,
        target,
        fov_y_deg,
    })
}

/// The `follow` object of `view.render`, its entity looked up in `world`.
fn follow_camera(value: &Value, world: &World) -> Result<(CameraRequest, bool, f64), String> {
    let f = Fields::new(
        "`follow`",
        "key",
        Some(value),
        &["entity", "view", "distance_m", "held_view", "focus"],
    )?;
    // Through the character's eyes, raised into what it carries (the second of the pair).
    let raised = match f.str("held_view")? {
        None => false,
        Some("raised") => true,
        Some(other) => {
            return Err(format!(
                "`follow`: `held_view` must be \"raised\" (the picture looks through what the \
                 character carries, as the window's raise_held key raises it) or left out, got \
                 \"{}\"",
                shorten(other)
            ));
        }
    };
    let entity = match f.get("entity") {
        None => return Err(f.missing("entity")),
        Some(v) => entity_of("`follow`", v, world)?,
    };
    let view = f.str("view")?.unwrap_or("third_person");
    let distance = f.number("distance_m")?;
    let focus = f.number("focus")?;
    if focus.is_some_and(|v| !(0.0..=1.0).contains(&v)) {
        return Err("`follow`: `focus` must be from 0 to 1".into());
    }
    match view {
        "first_person" => {
            if distance.is_some() {
                return Err(
                    "`follow`: `distance_m` belongs to view \"third_person\"; leave it out for \
                     \"first_person\""
                        .into(),
                );
            }
            if raised {
                Ok((
                    CameraRequest::FirstPerson { entity, eye: None },
                    true,
                    focus.unwrap_or(0.0),
                ))
            } else {
                Ok((
                    CameraRequest::FirstPerson { entity, eye: None },
                    false,
                    focus.unwrap_or(0.0),
                ))
            }
        }
        "third_person" => {
            if focus.is_some() {
                return Err("`follow`: `focus` belongs to view \"first_person\"".into());
            }
            if raised {
                return Err(
                    "`follow`: `held_view` belongs to view \"first_person\"; leave it out for \
                     \"third_person\""
                        .into(),
                );
            }
            let distance_m = distance.unwrap_or(DEFAULT_FOLLOW_DISTANCE_M);
            if !(MIN_FOLLOW_DISTANCE_M..=MAX_FOLLOW_DISTANCE_M).contains(&distance_m) {
                return Err(format!(
                    "`follow`: `distance_m` is {distance_m}; it must be from \
                     {MIN_FOLLOW_DISTANCE_M} to {MAX_FOLLOW_DISTANCE_M} metres"
                ));
            }
            Ok((
                CameraRequest::ThirdPerson { entity, distance_m },
                false,
                0.0,
            ))
        }
        other => Err(format!(
            "`follow`: `view` must be \"first_person\" or \"third_person\", got \"{}\"",
            shorten(other)
        )),
    }
}

/// An entity of `world` by id (a number) or name (a string), as the engine's commands take it;
/// `owner` names the object it came from in errors (` ``follow`` `).
pub(crate) fn entity_of(owner: &str, value: &Value, world: &World) -> Result<EntityId, String> {
    match value {
        Value::Number(n) => {
            let id = n.as_u64().map(EntityId).ok_or_else(|| {
                format!(
                    "{owner}: `entity` must be an entity id (a whole number from 1) or a name, \
                     got {n}"
                )
            })?;
            match world.entity(id) {
                Some(_) => Ok(id),
                None => Err(format!(
                    "{owner}: no entity has the id {id}; world.inspect lists them"
                )),
            }
        }
        Value::String(name) => world.find(name).map_err(|e| format!("{owner}: {e}")),
        other => Err(format!(
            "{owner}: `entity` must be an entity id or name, got {}",
            describe(other)
        )),
    }
}

// ------------------------------------------------------------------------------ files

#[cfg(not(target_arch = "wasm32"))]
impl Host {
    fn file_new(&mut self, p: &Fields) -> Result<Value, String> {
        let name = p.str("name").map_err(strip_owner)?.unwrap_or("Untitled");
        let seed = match p.get("seed") {
            None => 0,
            Some(v) => v
                .as_u64()
                .ok_or_else(|| "`seed` must be a whole number from 0 to 2^64 - 1".to_string())?,
        };
        let world = World::new(name, seed);
        world.validate().map_err(|e| e.to_string())?;
        self.session.replace_document(world);
        self.path = None;
        self.project = None;
        self.opening = None;
        self.assets.clear();
        self.sounds = None;
        self.provided.clear();
        self.looks.forget();
        self.pack = None;
        self.menu_files = None;
        self.clear_pack_controls();
        self.set_catalogs(gamecraft_project::PackCatalogs::default(), Vec::new());
        self.session.set_ambience(Vec::new());
        self.session.set_locale_tables(&[]);
        self.session
            .set_hud_catalog(gamecraft_project::hud::HudCatalog::default());
        self.session
            .set_menus(gamecraft_project::menu::Catalog::engine());
        self.session
            .set_loading_screens(gamecraft_project::loading::Catalog::engine());
        self.saved_revision = self.session.revision();
        Ok(json!({"name": name, "seed": seed}))
    }

    /// The pack a world file at `path` (resolved) takes its assets from, and how it was
    /// chosen: the `pack` parameter (a folder inside the read root), else the host's own pack,
    /// else the nearest `pack.json` above the file, up to the read root, else the `assets/`
    /// folder an export wrote beside the file (`project.export` with `with_assets`, which
    /// marks the folder). `pack: null` wants none. A folder that is missing or is not a pack
    /// is an error naming it.
    fn pack_of_file(
        &self,
        path: &std::path::Path,
        p: &Fields,
    ) -> Result<Option<(PathBuf, &'static str)>, String> {
        let folder = |given: &str| {
            crate::projects::resolve_dir(&self.access, given, crate::files::Direction::Read, true)
                .map_err(|e| format!("`pack`: {e}"))
        };
        match p.raw("pack") {
            Some(Value::Null) => Ok(None),
            Some(v) => {
                let given = v.as_str().ok_or_else(|| {
                    format!(
                        "`pack` must be the folder of a pack or null, got {}",
                        describe(v)
                    )
                })?;
                folder(given).map(|dir| Some((dir, "given")))
            }
            None => match self.default_pack.as_ref() {
                Some(dir) => folder(&dir.display().to_string()).map(|dir| Some((dir, "default"))),
                None => {
                    let top = self
                        .access
                        .read_root
                        .as_ref()
                        .and_then(|r| std::fs::canonicalize(r).ok());
                    let folder = path.parent().unwrap_or(std::path::Path::new("/"));
                    Ok(crate::projects::find_pack_above(folder, top.as_deref())
                        .map(|dir| (dir, "above"))
                        .or_else(|| {
                            crate::projects::beside_assets(folder).map(|dir| (dir, "beside"))
                        }))
                }
            },
        }
    }

    fn file_open(&mut self, p: &Fields) -> Result<Value, String> {
        use crate::files::{Direction, may_cache, read_world_cached, resolve};
        let given = p.required_str("path").map_err(strip_owner)?;
        let path = resolve(&self.access, given, Direction::Read, "gamecraft")?;
        let (world, cache) = read_world_cached(
            &path,
            given,
            self.access.max_world_bytes(),
            may_cache(&self.access, &path),
        )?;
        // The pack whose assets the world's models come from; its models measured, their
        // bounds handed over with the world, its ambience layers and its languages handed to
        // the session. Nothing is kept until all of it could be read.
        let pack = self.pack_of_file(&path, p)?;
        let mut world = world;
        let mut watched = None;
        let mut catalogs = gamecraft_project::PackCatalogs::default();
        let mut effects = Vec::new();
        let (pack_json, assets, pack_dir, sounds, locale, hud, menus, loading) = match pack {
            Some((dir, found)) => {
                let opened = match found {
                    // The assets an export wrote beside the file stand for a pack.
                    "beside" => crate::projects::open_beside_assets(&self.access, &dir),
                    _ => crate::projects::open_pack_assets(&self.access, &dir),
                };
                let opened = opened.map_err(|e| {
                    format!("{e}; open the world without its pack with `pack: null`")
                })?;
                let PackAssets {
                    catalog,
                    root,
                    ids: packs,
                    controls,
                    warnings,
                    catalogs: given,
                    sounds,
                    presets,
                    locale,
                    hud,
                    menus,
                    loading,
                    folders,
                } = opened;
                watched = Some(folders);
                crate::assets::check_world_fonts(&world, &catalog)?;
                self.controls.set_pack(controls);
                let count = catalog.len();
                let mut languages: Vec<&str> = locale
                    .iter()
                    .flat_map(|pack| pack.keys().map(String::as_str))
                    .collect();
                languages.sort_unstable();
                languages.dedup();
                given.give(&presets, &mut world);
                (catalogs, effects) = (given, presets);
                world.set_model_bounds(crate::assets::bounds(&catalog));
                crate::assets::give_colliders(&mut world, &catalog);
                world.set_model_sockets(crate::assets::sockets(&catalog));
                world.set_model_holds(crate::assets::held(&catalog));
                world.set_model_nodes(crate::assets::nodes(&catalog));
                let clips = crate::assets::clips(&catalog, &|p| self.read_inside(p).ok());
                world.set_model_clips(clips);
                let dir_text = dir.display().to_string();
                // What the pack chain's `sounds` hold, layered (a project's `project.info`
                // says the same of its sounds): what a bundle's check compares.
                let mut described = json!({
                    "path": dir_text, "id": root, "packs": packs, "found": found, "assets": count,
                    "languages": languages,
                    "hud": {
                        "profiles": hud.profiles.iter().map(|e| e.profile.id.as_str()).collect::<Vec<_>>(),
                        "default": hud.default,
                    },
                    "menus": menus.menus.iter().filter(|e| e.pack.is_some() && e.menu.defines.is_none()).map(|e| e.menu.id.as_str()).collect::<Vec<_>>(),
                    "sounds": if sounds.is_empty() { Value::Null } else { sounds.info() },
                });
                if !warnings.is_empty()
                    && let Some(object) = described.as_object_mut()
                {
                    object.insert("controls_warnings".into(), json!(warnings));
                }
                // What is wrong with the pack's menu files: another menu is shown instead, or
                // a colour for an image it lacks.
                let menus = self
                    .with_commands_checked(menus)
                    .with_assets(catalog.keys().cloned().collect());
                if !menus.problems.is_empty()
                    && let Some(object) = described.as_object_mut()
                {
                    object.insert("menu_problems".into(), json!(menus.problems));
                }
                // The style files of the menus folder, when there are any (design/ui.md).
                let styles = menus.style_ids();
                if !styles.is_empty()
                    && let Some(object) = described.as_object_mut()
                {
                    object.insert("menu_styles".into(), json!(styles));
                }
                (
                    described,
                    catalog,
                    Some(dir),
                    sounds,
                    locale,
                    hud,
                    menus,
                    loading,
                )
            }
            None => (
                Value::Null,
                std::collections::BTreeMap::new(),
                None,
                gamecraft_project::SoundCatalog::default(),
                Vec::new(),
                gamecraft_project::hud::HudCatalog::default(),
                gamecraft_project::menu::Catalog::engine(),
                gamecraft_project::loading::Catalog::engine(),
            ),
        };
        // The ground: a world file never keeps the samples of its heightmap. The tiles an
        // export wrote beside the file are read here, for every entry point that opens a
        // file (the window, the command line, a server): one code path. A tile that is
        // missing or bad is said in the answer and the world opens without its ground.
        let heightmap = crate::heightmap::beside(&path, &mut world);
        let mut result = json!({
            "path": path.display().to_string(),
            "name": world.name,
            "entities": world.entity_count(),
            "terrain": world.terrain.is_some(),
            "cache": cache,
            "pack": pack_json,
            "heightmap": heightmap,
        });
        // A part of a model made of what nothing gives stops every round: said, not refused.
        let unknown = crate::projects::unknown_materials(&world);
        if !unknown.is_empty()
            && let Some(object) = result.as_object_mut()
        {
            object.insert("warnings".into(), json!(unknown));
        }
        self.set_catalogs(catalogs, effects);
        self.session.replace_document(world);
        self.path = Some(path);
        self.project = None;
        self.opening = None;
        self.assets = assets;
        // The languages of the pack the file found, over the engine's own (`docs/design/locale.md`):
        // a world file's messages by key and HUD speak them, as a project's do. A file without
        // a pack has the engine's own only.
        self.session.set_locale_tables(&locale);
        // Its interface too (`docs/design/hud.md`, *A bundle*): the HUD profiles and the menus
        // of the pack the file found, as a project's; a file without a pack has the engine's.
        self.session.set_hud_catalog(hud);
        self.session.set_menus(menus);
        self.menu_files = None;
        if let Some(folders) = watched {
            self.watch_menu_files(folders);
        }
        self.session.set_loading_screens(loading);
        // A world without a pack has no sounds; the catalog of one is empty, not failed.
        self.sounds = Some(sounds);
        self.provided.clear();
        self.looks.forget();
        // A world without a pack forgets the pack layer; one with a pack keeps the layer its
        // pack just gave (before 2026-12-21 the *previous* pack was asked, so a host's first
        // file lost its keys and a file without a pack, opened after one with, kept them).
        if pack_dir.is_none() {
            self.clear_pack_controls();
        }
        self.pack = pack_dir;
        // As the window hands its bank's layers to the session: a world without a pack
        // hands none.
        let ambience = self
            .sounds
            .as_ref()
            .map_or_else(Vec::new, |catalog| catalog.sounds().ambience.clone());
        self.session.set_ambience(ambience);
        self.saved_revision = self.session.revision();
        Ok(result)
    }

    /// `sim.save` or `sim.load` by file (a native host): a relative `path` in the save root,
    /// an absolute one inside the write or the read root (`crate::saves::resolve`).
    fn file_checkpoint(&mut self, command: &str, p: &Fields) -> Result<Value, String> {
        use crate::files::{Direction, read_save_json, write_save_json};

        let path = p.required_str("path").map_err(strip_owner)?;
        if command == "sim.load" {
            if p.get("save").is_some() {
                return Err("give either `path` or `save`".into());
            }
            let target = crate::saves::resolve(self, path, Direction::Read)?;
            let save = read_save_json(&target, self.access.max_world_bytes())?;
            self.saves_listed = None;
            return self
                .session
                .run("sim.load", &json!({"save": save}))
                .map_err(|e| format!("`{path}`: {}", strip_owner(e.to_string())));
        }

        let target = crate::saves::resolve(self, path, Direction::Write)?;
        let overwrite = p.bool("overwrite").map_err(strip_owner)?.unwrap_or(false);
        let save = self
            .session
            .run("sim.save", &json!({}))
            .map_err(|e| strip_owner(e.to_string()))?;
        let bytes = write_save_json(&target, &save, overwrite)?;
        self.saves_listed = None;
        Ok(json!({
            "path": target.display().to_string(),
            "bytes": bytes,
            "tick": save.get("tick"),
            "hash": save.get("hash"),
        }))
    }

    fn journal_save(&self, p: &Fields) -> Result<Value, String> {
        use crate::files::{Direction, resolve, write_whole};
        let overwrite = p.bool("overwrite").map_err(strip_owner)?.unwrap_or(false);
        let given = p.required_str("path").map_err(strip_owner)?;
        let journal = self
            .session
            .journal()
            .ok_or("there is no journal yet; it starts with sim.start")?;
        let target = resolve(&self.access, given, Direction::Write, "json")?;
        if target.exists() && !overwrite {
            return Err(format!(
                "`{}` exists; give overwrite: true to replace it",
                target.display()
            ));
        }
        let text = journal.to_json_with_end(self.session.journal_end().as_ref())?;
        write_whole(&target, text.as_bytes())?;
        Ok(json!({
            "path": target.display().to_string(),
            "bytes": text.len(),
            "entries": journal.entries.len(),
            "final": journal.end.as_ref().map(|e| json!({"tick": e.tick, "hash": e.hash})),
        }))
    }

    /// Writes the journal's epoch to `given` and starts the next (`journal.epoch`,
    /// `net.save`): the file first, so that a write that fails loses nothing.
    #[cfg(not(target_arch = "wasm32"))]
    fn journal_epoch(&mut self, given: &str, p: &Fields) -> Result<Value, String> {
        use crate::files::{Direction, resolve, write_whole};
        let overwrite = p.bool("overwrite").map_err(strip_owner)?.unwrap_or(false);
        let journal = self
            .session
            .journal()
            .ok_or("there is no journal yet; it starts with sim.start")?;
        let end = self
            .session
            .journal_end()
            .ok_or("the journal was cut short at its cap, so it cannot end an epoch")?;
        let epoch = journal.epoch.as_ref().map_or(0, |e| e.index);
        let entries = journal.entries.len();
        let target = resolve(&self.access, given, Direction::Write, "json")?;
        if target.exists() && !overwrite {
            return Err(format!(
                "`{}` exists; give overwrite: true to replace it",
                target.display()
            ));
        }
        let text = journal.to_json_with_end(Some(&end))?;
        write_whole(&target, text.as_bytes())?;
        self.session.begin_epoch()?;
        Ok(json!({
            "path": target.display().to_string(),
            "bytes": text.len(),
            "epoch": epoch,
            "entries": entries,
            "final": {"tick": end.tick, "hash": end.hash},
            "next_epoch": epoch.saturating_add(1),
        }))
    }

    fn file_save(&mut self, p: &Fields) -> Result<Value, String> {
        use crate::files::{Direction, resolve, write_whole};
        let overwrite = p.bool("overwrite").map_err(strip_owner)?.unwrap_or(false);
        let given = match p.str("path").map_err(strip_owner)? {
            Some(path) => path.to_string(),
            None => self
                .path
                .as_ref()
                .map(|f| f.to_string_lossy().into_owned())
                .ok_or("the world has no file yet; give `path`")?,
        };
        let target = resolve(&self.access, &given, Direction::Write, "gamecraft")?;
        if target.exists() && self.path.as_ref() != Some(&target) && !overwrite {
            return Err(format!(
                "`{}` exists and is not the open file; give overwrite: true to replace it",
                target.display()
            ));
        }
        // The file is read without the packs that are open now: it holds their materials.
        let document = gamecraft_project::standalone(self.session.document());
        let text = document
            .to_json()
            .map_err(|e| format!("the document cannot be written: {e}"))?;
        write_whole(&target, text.as_bytes())?;
        // The cooked cache of what was just written, so the next open is fast.
        let cache = crate::files::write_cache(
            &target,
            &document,
            gamecraft_world::cooked::source_hash(text.as_bytes()),
        )
        .map_or_else(|e| json!({"error": e}), |n| json!(n));
        let result = json!({
            "path": target.display().to_string(),
            "bytes": text.len(),
            "cache_bytes": cache,
        });
        self.path = Some(target);
        self.saved_revision = self.session.revision();
        Ok(result)
    }
}

// ------------------------------------------------------------------------ saves by slot
//
// On every host: the page keeps a game's saves by slot too, in its local storage
// (`apps/gamecraft/src/game/quick_save.rs`); by file is a native host's, above.

impl Host {
    fn checkpoint_file(&mut self, command: &str, p: &Fields) -> Result<Value, String> {
        let slot = p.str("slot").map_err(strip_owner)?;
        if slot.is_some() && p.get("path").is_some() {
            return Err("give either `slot` or `path`, not both".into());
        }
        match slot {
            Some(slot) => self.slot_file(command, slot, p),
            None => self.file_checkpoint(command, p),
        }
    }

    /// `sim.save` or `sim.load` by slot (`docs/design/save.md`): among this host's saves
    /// ([`crate::saves`]). An empty slot is refused, naming the slots that hold one; a broken
    /// one by its slot and why. The saves the menus list are listed again afterwards.
    fn slot_file(&mut self, command: &str, slot: &str, p: &Fields) -> Result<Value, String> {
        use crate::saves::check_slot;
        check_slot(slot)?;
        let save = command == "sim.save";
        if !save && p.get("save").is_some() {
            return Err("give either `slot` or `save`".into());
        }
        if save {
            let checkpoint = self
                .session
                .run("sim.save", &json!({}))
                .map_err(|e| strip_owner(e.to_string()))?;
            self.saves_listed = None;
            // The host's own store lies in its save root, made now (a project's with what
            // keeps git out of it); a store the host was given makes its own.
            #[cfg(not(target_arch = "wasm32"))]
            if self.saves.is_none() {
                self.make_save_root()?;
            }
            self.slots()?.write(slot, &checkpoint)?;
            return Ok(json!({
                "slot": slot,
                "tick": checkpoint.get("tick"),
                "hash": checkpoint.get("hash"),
            }));
        }
        let found = self.slots()?.read(slot)?;
        self.saves_listed = None;
        if let Some(checkpoint) = &found
            && !checkpoint.get("tick").is_some_and(|v| v.is_u64())
        {
            return Err(format!(
                "the save in slot `{slot}` is broken: it is no checkpoint (it has no tick)"
            ));
        }
        let Some(checkpoint) = found else {
            let others: Vec<String> = self
                .saves()
                .unwrap_or_default()
                .iter()
                .map(|row| format!("`{}`", row.slot))
                .collect();
            return Err(if others.is_empty() {
                format!(
                    "`slot` is \"{slot}\", which holds no save, and no other slot does; \
                     sim.save with {{\"slot\": \"{slot}\"}} saves there"
                )
            } else {
                format!(
                    "`slot` is \"{slot}\", which holds no save (or no whole one); the slots \
                     that hold one are {}",
                    others.join(", ")
                )
            });
        };
        self.session
            .run("sim.load", &json!({"save": checkpoint}))
            .map_err(|e| format!("the save in slot `{slot}`: {}", strip_owner(e.to_string())))
    }
}

#[cfg(target_arch = "wasm32")]
impl Host {
    /// There are no files in the page: a checkpoint goes by its value or by slot.
    fn file_checkpoint(&mut self, _command: &str, _p: &Fields) -> Result<Value, String> {
        Err("this page keeps saves by slot or by value, not by `path`".into())
    }
}

// ---------------------------------------------------------------------------- batches

/// The `failed` count of a batch report.
fn failed_steps(report: &Value) -> u64 {
    report.get("failed").and_then(Value::as_u64).unwrap_or(0)
}

/// Sets `key` of a batch report (an object).
/// The report of an atomic batch refused before any step ran.
fn refused(index: usize, error: &str, terse: bool) -> Value {
    let mut report = json!({"completed": 0, "failed": 1, "rolledBack": true});
    if terse {
        set(
            &mut report,
            "errors",
            json!([{"step": index, "error": error, "ms": Value::Null}]),
        );
        set(&mut report, "last", Value::Null);
    } else {
        set(
            &mut report,
            "results",
            json!([{"ok": false, "error": error, "ms": Value::Null}]),
        );
    }
    report
}

fn set(report: &mut Value, key: &str, value: impl Into<Value>) {
    if let Some(map) = report.as_object_mut() {
        map.insert(key.into(), value.into());
    }
}

/// Why a picture cannot draw the menu `ui` names, or the screen `screen` names of it
/// (`Host::view_render`): a menu that is not is said of `ui`, the parameter its id was given
/// in; a screen the menu lacks is said of `screen`, as the engine names it with the screens
/// there are.
fn menu_picture_error(why: String) -> String {
    if why.starts_with("`menu` is") {
        why.replacen("`menu` is", "`ui` is", 1)
    } else {
        why
    }
}

/// Why a host without a socket refuses `net.host`, `net.join`, `net.leave` and `net.profile`.
const NO_SOCKET: &str =
    "this host has no socket: it can neither serve a world to clients nor join a server";

/// Lays the fields of `over` (the backend's part of a peer's state) over `state`, the
/// engine's: a field both have is the backend's.
fn merge_objects(state: &mut Value, over: Value) {
    if let (Some(state), Some(over)) = (state.as_object_mut(), over.as_object()) {
        for (key, value) in over {
            state.insert(key.clone(), value.clone());
        }
    }
}

/// The `seat` of a peer command: 0 to 4 (a session has at most [`gamecraft_engine::rollback::MAX_PEERS`]).
fn peer_seat_of(p: &Fields) -> Result<usize, String> {
    let max = gamecraft_engine::rollback::MAX_PEERS;
    p.raw("seat")
        .and_then(Value::as_u64)
        .filter(|seat| *seat <= max as u64)
        .and_then(|seat| usize::try_from(seat).ok())
        .ok_or_else(|| {
            format!(
                "`seat` is {}, and a seat of a session of peers is 0 to {max}",
                describe(p.raw("seat").unwrap_or(&Value::Null))
            )
        })
}

/// The `port` of `net.host`: 0 (any free port) to 65535.
fn port_of(p: &Fields) -> Result<u16, String> {
    match p.raw("port") {
        None => Ok(0),
        Some(port) => port
            .as_u64()
            .and_then(|port| u16::try_from(port).ok())
            .ok_or_else(|| {
                format!(
                    "`port` is {}, and a port is 0 to 65535 (0: any free one)",
                    describe(port)
                )
            }),
    }
}

/// The `seat` of `net.join`, when given: a seat number.
fn seat_of(p: &Fields) -> Result<Option<u32>, String> {
    match p.raw("seat") {
        None | Some(Value::Null) => Ok(None),
        Some(seat) => seat
            .as_u64()
            .and_then(|seat| u32::try_from(seat).ok())
            .map(Some)
            .ok_or_else(|| {
                format!(
                    "`seat` is {}, and a seat is a number net.state lists",
                    describe(seat)
                )
            }),
    }
}

/// One step of a batch: a command and its parameters.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    /// The command id.
    pub command: String,
    /// Its parameters (an object).
    pub params: Value,
}

/// Reads and checks every step before any runs. `id_keys` is what the protocol calls the
/// command in a step (`command` in JSON lines; `id` or `command` in MCP); a step names it once.
/// `intent` is checked (a string) and not kept.
pub(crate) fn parse_steps(
    owner: &str,
    noun: &str,
    fields: &Fields,
    id_keys: &[&str],
) -> Result<Vec<Step>, String> {
    let items = fields
        .array("steps")?
        .ok_or_else(|| fields.missing("steps"))?;
    if items.len() > MAX_BATCH_STEPS {
        return Err(format!(
            "{owner}: `steps` has {} steps, and a batch takes at most {MAX_BATCH_STEPS}; split it \
             into several batches",
            items.len()
        ));
    }
    let mut allowed = id_keys.to_vec();
    allowed.extend(["params", "intent"]);
    let mut steps = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        let step_owner = format!("{owner}: steps[{index}]");
        let id_key = id_keys.first().copied().unwrap_or("command");
        if !item.is_object() {
            return Err(format!(
                "{step_owner} must be an object {{\"{id_key}\": string, \"params\": object}}, got {}",
                describe(item)
            ));
        }
        let step = Fields::new(&step_owner, noun, Some(item), &allowed)?;
        let command = command_of(&step, id_keys)?;
        step.str("intent")?;
        steps.push(Step {
            command: command.to_string(),
            params: step.object("params")?,
        });
    }
    Ok(steps)
}

/// The command a request names under one of `keys` (exactly one of them).
pub(crate) fn command_of<'a>(fields: &Fields<'a>, keys: &[&str]) -> Result<&'a str, String> {
    let mut found = None;
    for key in keys {
        if let Some(command) = fields.str(key)? {
            if found.is_some() {
                return Err(format!(
                    "{}: give `{}`, not more than one of them",
                    fields.owner(),
                    keys.join("` or `")
                ));
            }
            found = Some(command);
        }
    }
    found.ok_or_else(|| fields.missing(&keys.join("` or `")))
}

/// How a batch runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BatchOptions {
    /// Stop at the first command that returns an error (default true).
    pub stop_on_error: bool,
    /// Report only the failures and the last result.
    pub terse: bool,
    /// All or nothing: see [`Host::run_batch`].
    pub atomic: bool,
}

/// The outcome of a batch: the report both protocols return, and whether a step failed.
pub(crate) struct BatchOutcome {
    pub report: Value,
    pub failed: bool,
}

impl Host {
    /// Runs the steps in order, as 3DCraft and VisionCraft do: not a transaction, each step its
    /// own undo step; `failed` counts the commands that returned an error, and `stop_on_error`
    /// stops at the first. Report: `{completed, failed, results: [{ok, result | error, ms}],
    /// ms}`, or with `terse` `{completed, failed, errors: [{step, error, ms}], last: {step,
    /// result, ms}, ms}`.
    ///
    /// With `atomic` the steps run inside one [`Session::transaction`]: the first failure stops
    /// the batch and takes back everything it did (the document, the history, the play state
    /// and the open file are as before, `rolledBack: true`); a batch that succeeds is one undo
    /// step. Files a step wrote stay written either way.
    pub(crate) fn run_batch(&mut self, steps: &[Step], options: &BatchOptions) -> BatchOutcome {
        let whole = Stopwatch::start();
        let mut report = if options.atomic {
            self.atomic(steps, options)
        } else {
            self.run_steps(steps, options)
        };
        let failed = failed_steps(&report) > 0;
        if let Some(map) = report.as_object_mut() {
            map.insert("ms".into(), whole.ms());
        }
        BatchOutcome { report, failed }
    }

    fn atomic(&mut self, steps: &[Step], options: &BatchOptions) -> Value {
        if let Some((index, step)) = steps
            .iter()
            .enumerate()
            .find(|(_, s)| NOT_ATOMIC.contains(&s.command.as_str()))
        {
            let error = format!(
                "{}: cannot be part of an atomic batch; run it on its own",
                step.command
            );
            let mut report = json!({"completed": 0, "failed": 1, "rolledBack": true});
            if options.terse {
                set(
                    &mut report,
                    "errors",
                    json!([{"step": index, "error": error, "ms": Value::Null}]),
                );
                set(&mut report, "last", Value::Null);
            } else {
                set(
                    &mut report,
                    "results",
                    json!([{"ok": false, "error": error, "ms": Value::Null}]),
                );
            }
            return report;
        }
        // A step sent to a server is not this host's to take back.
        if let Some((index, step)) = steps
            .iter()
            .enumerate()
            .find(|(_, s)| self.forwards(&s.command))
        {
            let error = format!(
                "{}: cannot be part of an atomic batch on a host that asks a server; send it as \
                 its own request",
                step.command
            );
            return refused(index, &error, options.terse);
        }
        let (path, saved_revision) = (self.path.clone(), self.saved_revision);
        // The session leaves the host for the transaction and comes back inside it, so the
        // steps run on the host as always (host commands included).
        let mut session = std::mem::replace(&mut self.session, Session::new(World::new("", 0)));
        let mut report = Value::Null;
        let inner = BatchOptions {
            stop_on_error: true,
            ..*options
        };
        let outcome = session.transaction(|inside| {
            std::mem::swap(&mut self.session, inside);
            report = self.run_steps(steps, &inner);
            std::mem::swap(&mut self.session, inside);
            if failed_steps(&report) > 0 {
                Err(CommandError::Failed("a step failed; rolled back".into()))
            } else {
                Ok(())
            }
        });
        self.session = session;
        let rolled_back = outcome.is_err();
        if rolled_back {
            self.path = path;
            self.saved_revision = saved_revision;
        }
        set(&mut report, "rolledBack", rolled_back);
        report
    }

    fn run_steps(&mut self, steps: &[Step], options: &BatchOptions) -> Value {
        let (mut results, mut errors, mut last) = (Vec::new(), Vec::new(), Value::Null);
        let (mut completed, mut failed) = (0usize, 0usize);
        for (index, step) in steps.iter().enumerate() {
            let clock = Stopwatch::start();
            let outcome = self.execute(&step.command, &step.params);
            let ms = clock.ms();
            match outcome {
                Ok(result) => {
                    completed += 1;
                    if options.terse {
                        last = json!({"step": index, "result": result, "ms": ms});
                    } else {
                        results.push(json!({"ok": true, "result": result, "ms": ms}));
                    }
                }
                Err(error) => {
                    failed += 1;
                    if options.terse {
                        errors.push(json!({"step": index, "error": error, "ms": ms}));
                    } else {
                        results.push(json!({"ok": false, "error": error, "ms": ms}));
                    }
                    if options.stop_on_error {
                        break;
                    }
                }
            }
        }
        let mut report = json!({"completed": completed, "failed": failed});
        if options.terse {
            set(&mut report, "errors", errors);
            set(&mut report, "last", last);
        } else {
            set(&mut report, "results", results);
        }
        report
    }
}
