//! `cargo xtask gpu-tests --shard N/M [--dry-run] [-- <test harness args>]`: the integration
//! test binaries that draw pictures, split over M shards, and the rest of the workspace's tests
//! without them (`cargo xtask ci --no-gpu-tests`).
//!
//! The pictures run on a software Vulkan adapter and are nearly all of the time of the gate, so
//! CI runs them as parallel jobs (docs/releasing.md). The two lists below decide where every
//! integration test file runs: [`GPU`] or [`CPU`]. A unit test fails for a test file under the
//! three packages' `tests/` directories that is in neither list (or in both), so a new test is
//! never silently skipped: every test binary runs in exactly one place.

use crate::{cargo, run_cargo, run_tests};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// A package with integration tests, as cargo names it, and what its unit tests are made of.
struct Package {
    name: &'static str,
    dir: &'static str,
    has_lib: bool,
    has_bins: bool,
}

const PACKAGES: [Package; 3] = [
    Package {
        name: "gamecraft-render",
        dir: "crates/gamecraft-render",
        has_lib: true,
        has_bins: false,
    },
    Package {
        name: "gamecraft",
        dir: "apps/gamecraft",
        has_lib: true,
        has_bins: true,
    },
    Package {
        name: "gamecraft-cli",
        dir: "apps/gamecraft-cli",
        has_lib: false,
        has_bins: true,
    },
];

/// An integration test file that creates a renderer or a wgpu adapter (it honours
/// `GAMECRAFT_REQUIRE_GPU`), and its weight: the seconds its tests take on a typical hosted
/// runner ([`GPU`]).
#[derive(Debug)]
struct Gpu {
    package: &'static str,
    file: &'static str,
    weight: u32,
}

const fn gpu(package: &'static str, file: &'static str, weight: u32) -> Gpu {
    Gpu {
        package,
        file,
        weight,
    }
}

/// The number of `gpu-tests` jobs of `ci.yml`, and the `M` of its `--shard N/M` (a test keeps the
/// two equal). Sixteen since 2026-12-07 (twelve before): the hosted runners of that day took
/// some 40 000 s of tests, an hour per shard of twelve. The shards start when `gpu-build` ends,
/// some twenty minutes in, when the short gate jobs are done, so sixteen of the twenty jobs a
/// free plan runs at once are free for them; in a release run `build` and `export-games` may
/// hold two, and the last shards then wait for the first gate jobs to end. Until 2026-12-06
/// three binaries filled a shard each (`skinned`, `pose_gear` and `first_person_arms`; split by
/// subject since), until 2026-12-07 `skinned_clips` too (a picture a frame to run the renderer's
/// clock; it uses `WorldRenderer::advance` now). The binaries over 25 minutes by weight are the
/// floor of the gate: they are named, with why, in the test that keeps that list. In the evening
/// of 2026-12-07 the weights of the picture tests were counted after their renderers were made
/// for stills, and their total went from 46 037 s to 14 873 s. The count stays at sixteen until
/// a gate has timed the counted weights: a shard that is too short costs runners, not time.
pub const SHARD_COUNT: usize = 16;

/// The GPU-heavy test files with their weight: the seconds the binary's tests take on a typical
/// hosted runner with the GPU job's two test threads. On 2026-12-07 the weights were the
/// `finished in Ns` times of the ci runs 47785629405 and 47790062849 (the larger of the two
/// where a binary ran in both): the runners of that day (image ubuntu-26.04) took about 1.7
/// times the weights of 2026-12-05 for most binaries, and far more for a few that had grown.
/// In the evening of that day the weights of the binaries whose renderers are made for stills
/// became counts (every file of `gamecraft-render` but those that change the quality or draw a
/// live frame, every file of `gamecraft-cli`, and the window's `offscreen`): a picture of such
/// a renderer is about a second where one of a renderer made with `new` compiled the pipelines
/// again, which was nearly all of the time of the gate (`docs/decisions.md`). From what
/// `GAMECRAFT_PICTURE_LOG` says a binary does (`docs/development.md`): 20 s a renderer (its one
/// set of pipelines, with two test threads compiling beside each other), 1 s a picture, 8 s a
/// sync with models uploaded and 0.1 s one without, 0.3 s a live frame of the window, and 30 s
/// a binary for the rest. The next gate replaces the counts by its own times. Hosted runners
/// differ in speed, so a weight balances rather than precisely predicting a job. A new file
/// that draws goes here with the seconds its first gate reports, until then counted that way.
/// Old notes beside a weight say how it was first estimated; the number is the measured or the
/// counted one.
const GPU: &[Gpu] = &[
    gpu("gamecraft-render", "anim_play", 85),
    gpu("gamecraft-render", "animation", 539),
    gpu("gamecraft-render", "attachment_lod", 105),
    gpu("gamecraft-render", "attachments", 275),
    // An estimate until its first gate reports: five stills of 320x240 and 640x360 (two through
    // a narrow lens at a far level with and without a mount, one near, and two of a cell with a
    // plant and the mounts), 40 s on the build server's software adapter for the first three,
    // times the 1.7 of the hosted runners of 2026-12-07, and half as much again for the last two.
    gpu("gamecraft-render", "attachment_far", 105),
    // An estimate until its first gate reports: seven stills of 960x540 (40 s each on the
    // build server's software adapter).
    gpu("gamecraft-render", "body_marks", 165),
    gpu("gamecraft-render", "cables", 75),
    gpu("gamecraft-render", "cameras", 55),
    // Measured 2026-12-20 on the build server's software adapter: 127 s for three renderers
    // made for stills, 182 syncs with the mannequin uploaded and eight stills of 960x540,
    // times the 1.7 of the hosted runners.
    gpu("gamecraft-render", "carry_picture", 215),
    // Measured 2026-12-23 on the build server's software adapter: five tests with a renderer
    // each, 337 s.
    gpu("gamecraft-render", "case_model", 337),
    gpu("gamecraft-render", "clips", 60),
    gpu("gamecraft-render", "colliders", 105),
    // An estimate until its first gate reports: two tests with a renderer each, five stills
    // of 960x540 (40 s each on the build server's software adapter).
    gpu("gamecraft-render", "drag_picture", 230),
    // An estimate until its first gate reports: the example's world, two stills of 960x540.
    gpu("gamecraft-render", "dumper_seat", 120),
    // An estimate until its first gate reports: the compaction scene's ten passes through the
    // engine, headless, two whole builds of a 128 m road and three pictures of 640x480 from
    // above.
    gpu("gamecraft-render", "compacted_track", 150),
    // An estimate until its first gate reports: 40 for the six moments, and since 2026-12-31 two
    // renderers more made for stills (40 s), their syncs with models uploaded (30 s) and three
    // pictures of 960x540.
    gpu("gamecraft-render", "collapse_fall", 113),
    gpu("gamecraft-render", "collapse_picture", 110),
    // An estimate until its first gate reports: one renderer made for stills (20 s), three
    // syncs with the mannequin uploaded (25 s) and nine pictures of 960x540 (40 s each).
    gpu("gamecraft-render", "slump_picture", 420),
    gpu("gamecraft-render", "decals", 195),
    // An estimate until its first gate reports: seven renderers made for stills (140 s), seven
    // syncs with a model, a road material and a layer uploaded (50 s), seventeen pictures of
    // 480x320 (15 s), and 30 s for the rest.
    gpu("gamecraft-render", "decode_ahead", 235),
    gpu("gamecraft-render", "depth", 155),
    // Counted until its first gate reports: two renderers made for stills (40 s), four syncs
    // with models uploaded (32 s), five pictures of 1280x720 (10 s), and 30 s for the rest.
    gpu("gamecraft-render", "crew", 112),
    // Counted until its first gate reports: two renderers made for stills (40 s), two syncs with
    // the mannequin uploaded (16 s), nine pictures of 960x540 (9 s), and 30 s for the rest.
    gpu("gamecraft-render", "down_pose", 96),
    // Counted until its first gate reports: two renderers made for stills (40 s), four syncs
    // with the mannequin and its gear uploaded (32 s), four pictures of 1280x720 (8 s), and
    // 30 s for the rest.
    gpu("gamecraft-render", "dressed_ahead", 110),
    gpu("gamecraft-render", "echo", 55),
    gpu("gamecraft-render", "emissive", 80),
    gpu("gamecraft-render", "far_band", 100),
    gpu("gamecraft-render", "far_cache", 482),
    gpu("gamecraft-render", "far_cells", 147),
    gpu("gamecraft-render", "far_cells_bench", 0),
    gpu("gamecraft-render", "far_items", 51),
    gpu("gamecraft-render", "far_shadows", 60),
    gpu("gamecraft-render", "flashlight", 55),
    gpu("gamecraft-render", "first_person_body", 330),
    gpu("gamecraft-render", "first_person_place", 175),
    gpu("gamecraft-render", "first_person_stills", 240),
    gpu("gamecraft-render", "first_person_view", 205),
    // Lying in the first person: an id picture of every moment (640x360), eight stills and
    // four from the side: an estimate.
    gpu("gamecraft-render", "prone_forearm_picture", 360),
    gpu("gamecraft-render", "fp_loose", 115),
    // Counted until its first gate reports: 90 for the slope and the step, and 40 more for
    // the crouched mannequin on the slope (2026-12-17): a renderer made for stills, two
    // syncs with the mannequin, three pictures of 1280x720, and the rest.
    gpu("gamecraft-render", "foot_ik", 130),
    // Counted until its first gate reports: one renderer made for stills (20 s), two syncs with
    // two models uploaded (16 s), eight pictures of 960x540 (8 s), and 30 s for the rest.
    gpu("gamecraft-render", "get_up", 74),
    gpu("gamecraft-render", "glow", 175),
    gpu("gamecraft-render", "gpu", 976),
    gpu("gamecraft-render", "ground_bounce", 105),
    gpu("gamecraft-render", "held", 325),
    gpu("gamecraft-render", "held_item", 80),
    gpu("gamecraft-render", "held_view", 115),
    // An estimate (300 s on 2026-12-05 by its picture count, times the 1.7 of the runners of
    // 2026-12-07) until its first gate reports.
    gpu("gamecraft-render", "hlod_plants", 510),
    gpu("gamecraft-render", "horizon_blocks", 220),
    gpu("gamecraft-render", "impact_marks", 155),
    gpu("gamecraft-render", "import", 100),
    gpu("gamecraft-render", "lamp_metering", 55),
    gpu("gamecraft-render", "lens_lod", 105),
    // Measured on llvmpipe on 2026-12-21: five pictures of 640x360 and two small scenes.
    gpu("gamecraft-render", "load_drawn", 290),
    gpu("gamecraft-render", "lod", 878),
    gpu("gamecraft-render", "lod_twins", 75),
    gpu("gamecraft-render", "map", 180),
    // Some 130 frames of 640x360 of an empty scene with a map over it, and thirteen pictures
    // (2026-12-25, an estimate).
    gpu("gamecraft-render", "map_open", 150),
    gpu("gamecraft-render", "map_tiles", 80),
    gpu("gamecraft-render", "map_vector", 80),
    gpu("gamecraft-render", "markings", 105),
    // An estimate until its first gate reports: four stills and some 120 small pictures.
    // An estimate: until 2026-12-07 it drew a picture a frame to run the clock (2468 s); it
    // now advances the clock without drawing (438 s on the build server's software adapter).
    gpu("gamecraft-render", "mocap", 70),
    gpu("gamecraft-render", "models", 215),
    // Three pictures of 480 x 320: an estimate at the wheels' (its first gate replaces it).
    gpu("gamecraft-render", "mounts", 60),
    gpu("gamecraft-render", "night", 55),
    gpu("gamecraft-render", "orientation", 55),
    gpu("gamecraft-render", "parts", 85),
    gpu("gamecraft-render", "particles", 145),
    // An estimate until its first gate reports.
    gpu("gamecraft-render", "prism_slope", 40),
    gpu("gamecraft-render", "weapon_looks", 200),
    gpu("gamecraft-render", "weapon_pose", 65),
    gpu("gamecraft-render", "weapon_pose_switch", 290),
    gpu("gamecraft-render", "picture_state_hash", 55),
    // `gear_worn` was split by subject on 2026-12-07, at 4965 s the floor of the gate. Counted
    // the same day, on renderers made for stills: 19, 24 and 26 pictures of 1280x720, with
    // four, one and three renderers.
    gpu("gamecraft-render", "gear_worn", 265),
    gpu("gamecraft-render", "gear_poses", 215),
    gpu("gamecraft-render", "helmet_look", 170),
    gpu("gamecraft-render", "reticle", 106),
    gpu("gamecraft-render", "rig_check", 17),
    // Counted until its first gate reports: one renderer made for stills (20 s), one sync
    // without models (0.1 s), eleven pictures of 640x480 (11 s), and 30 s for the rest.
    gpu("gamecraft-render", "road_bend", 62),
    gpu("gamecraft-render", "ruts", 55),
    // Three renderers of live frames through 1800 ticks each without a frame drawn, two
    // of stills with 14 pictures, eight live frames: 295 s on the build server's software
    // adapter (2026-12-25), where `runoff` takes 80 against its 60.
    gpu("gamecraft-render", "rain_cost", 240),
    gpu("gamecraft-render", "runoff", 60),
    // Four maps of 2 and 8 km through 600 s of rain (the 8 km ones some 40 s a step-run on
    // the build server), sixteen pictures of 960x540 in eight renderers of stills: an
    // estimate until its first gate reports.
    gpu("gamecraft-render", "rain_sheet", 600),
    // A bowl of 400 x 400 twice, from above: about 20 s on a software adapter (2026-12-20).
    gpu("gamecraft-render", "shoreline", 20),
    gpu("gamecraft-render", "shadow_in_the_air", 55),
    // Seven pictures of 640x480 over a 400 m site and four whole builds of it: 722 s measured
    // on a software adapter, the file's tests one at a time (2026-12-22).
    gpu("gamecraft-render", "soil_chunks", 722),
    // Six pictures of 640x480 over the same site and two whole builds of it, in four
    // renderers: counted as `soil_chunks`' (a sync without models, a picture, a whole build of
    // a site with three prisms, 30 s a binary): an estimate until its first gate reports.
    gpu("gamecraft-render", "prism_dig", 110),
    // Two pictures of 320x180 and five whole builds of six trees, a shed and two boxes: 127 s
    // measured on a software adapter with two tests at a time (2026-12-22).
    gpu("gamecraft-render", "plant_cache", 127),
    // Four renderers on two devices, no picture: three sets of pipelines compiled
    // (2026-12-25, an estimate).
    gpu("gamecraft-render", "pipeline_share_devices", 60),
    // Eight pictures of 320x180 and nine first builds of twelve plants of four recipes and a
    // shed, each on a renderer of its own: 951 s measured on a software adapter that other
    // work loaded heavily, with the far-level and plant tests beside it (2026-12-22).
    gpu("gamecraft-render", "plant_files", 480),
    // Four pictures of 320x180 and 640x360 and two whole builds of eighteen plants, one of
    // them prepared in slices: an estimate at `plant_cache`'s (2026-12-22).
    gpu("gamecraft-render", "loading_screen", 120),
    // Four pictures of 320x180 and five whole builds of two boxes, a wall and a chimney, half
    // of them with cells streamed: 254 s measured the same way (2026-12-22).
    gpu("gamecraft-render", "body_shapes", 254),
    // An estimate until its first gate reports: three renderers made for stills, a town of
    // 400 houses built once and 300 syncs of it without a picture, then twenty-two pictures of
    // 480x270 and eleven whole builds of a yard, the last four with cells streamed.
    gpu("gamecraft-render", "body_models", 600),
    // A measurement: its one test is ignored.
    gpu("gamecraft-render", "moving_models_bench", 0),
    // An estimate until its first gate reports: three renderers made for stills, crowds of 1,
    // 20 and 60 soldiers followed for 35 frames without a picture, and seven pictures of
    // 640x360 of four soldiers.
    gpu("gamecraft-render", "char_move", 400),
    // A measurement: its one test is ignored.
    gpu("gamecraft-render", "walkers_bench", 0),
    // Two machines of Spoilbank on flat earth, 25 live frames of 320x180: moving, asleep and
    // woken (2026-12-22).
    gpu("gamecraft-render", "body_rest", 1046),
    // Nine pictures of 960x540 and two live frames: 364 s measured on a software adapter with
    // two tests at a time (2026-12-06).
    gpu("gamecraft-render", "ssao", 308),
    gpu("gamecraft-render", "skinned_poses", 395),
    gpu("gamecraft-render", "skinned_gear", 175),
    // An estimate since 2026-12-07: it drew a picture a frame to run the clock (5001 s
    // measured); it now advances the clock without drawing and draws its four stills only
    // (515 s on a software adapter of the build server, about three times that on a hosted
    // runner).
    gpu("gamecraft-render", "skinned_clips", 70),
    gpu("gamecraft-render", "skinned_lod", 285),
    gpu("gamecraft-render", "slots", 345),
    gpu("gamecraft-render", "stowed_items", 55),
    // A renderer and four stills more since the footprint of a camera that looks steeply
    // down (2026-12-21), counted as the rule above says.
    gpu("gamecraft-render", "streaming", 190),
    // Five tests of a 256 m yard built in parts, 239 s with two test threads on a software
    // adapter of the build server (2026-12-21), where `streaming` takes 354 against its 165
    // and `soil_chunks` 139 against its 120: counted at 200 until its first gate reports.
    gpu("gamecraft-render", "whole_shapes", 200),
    // Two stills of 640x360 (the pond and the same bodies without the water) and three of
    // 320x240 from the side, each after a sync of the scene: an estimate at the others'.
    gpu("gamecraft-render", "swim_pose", 180),
    gpu("gamecraft-render", "sync_cost", 115),
    // Nine pictures of 960x540, two live frames and, since the merge with the markings (three
    // pictures of a lane's lines in its ruts), three more: the first nine and the frames were
    // measured on a software adapter, the three are estimated at the others' 40 s.
    gpu("gamecraft-render", "terrain_detail", 160),
    gpu("gamecraft-render", "top_round", 55),
    // A renderer, one sync and twelve pictures (six of 2560x1440) of a plain: counted at a
    // second a 720p picture and four a 1440p one, until its first gate reports.
    gpu("gamecraft-render", "tracer_side", 240),
    gpu("gamecraft-render", "tracers", 85),
    gpu("gamecraft-render", "vault_picture", 50),
    // Three more stills of 320x240 since 2026-12-10 (a river buried under a meadow, the valley
    // its bed cut, and the deeper one): the weight counts two of them, an estimate at the
    // others'.
    gpu("gamecraft-render", "water", 110),
    // Sixty poses of two weapons in both persons and the stills of three stances: an estimate
    // at `weapon_states`; its first gate replaces it with what it reports.
    gpu("gamecraft-render", "reload_anim", 445),
    gpu("gamecraft-render", "weapon_states", 445),
    gpu("gamecraft-render", "wheels", 115),
    // Thirteen small pictures, two of them with a 70 x 70 map: an estimate; its first gate
    // replaces it with what it reports.
    gpu("gamecraft-render", "sprites2d", 230),
    // Two renderers (a window's and one made for stills), their syncs with the models, and
    // four pictures of 1280x720 that must be the same to the byte: counted.
    gpu("gamecraft-render", "stills_first", 90),
    // Four pictures of 640x360 with two shots: 110 to 145 seconds on a software adapter
    // (2026-12-08); its first gate in CI replaces it with what it reports.
    gpu("gamecraft", "effect_pictures", 110),
    // Counted until its first gate reports: a renderer made live (20 s), a project made and
    // opened three times with the mannequin and its gear uploaded (12 s), and 30 s for the
    // rest. No picture is drawn.
    gpu("gamecraft", "dressed_ahead", 62),
    gpu("gamecraft", "far_levels", 78),
    // A window opening 48 plants a slice at a time, and a join that fails: one whole build,
    // no picture (2026-12-22, an estimate).
    gpu("gamecraft", "loading_window", 90),
    // A first start whose pipelines are all compiled under the loading screen, and what comes
    // into the game after one: a renderer and a few pictures of 320x180 each (2026-12-26,
    // estimates).
    gpu("gamecraft", "cold_start", 60),
    gpu("gamecraft", "cold_play", 80),
    // The demo pack's world loaded and two small frames of it (2026-12-25, an estimate).
    gpu("gamecraft", "map_window", 60),
    // The start of a game a slice at a time, two pictures of 640x360 of its loading screen
    // (2026-12-24, an estimate).
    gpu("gamecraft", "start_window", 120),
    // A window whose game is still being read: seven renderers made with `new` over four tests
    // (140 s), four pictures of 640x360 of its loading screen (4 s), and 30 s for the rest:
    // counted (2026-12-26), until its first gate reports.
    gpu("gamecraft", "window_first", 175),
    gpu("gamecraft", "frame_bench", 0),
    gpu("gamecraft", "sbframe_bench", 0),
    gpu("gamecraft", "frameasks_bench", 0),
    gpu("gamecraft", "gmview_bench", 0),
    // Three pictures of 960x540 of the game master's badges (near, far, and the same frame
    // without them) in one test, each drawn twice with 125 frames of the world between: 48 to
    // 90 s on the build server's software adapter. An estimate at that; its first gate in CI
    // replaces it with what it reports.
    gpu("gamecraft", "gm_badges_pictures", 90),
    // Five stills of 960x540 of the game master's controls (the inspector with its ring, a
    // slider held, a field typed into, the world panel with its dial, nl-BE): an estimate
    // until its first gate in CI.
    gpu("gamecraft", "gm_controls_pictures", 30),
    // Five pictures of 960x540 of the game master's steering (two groups, their waypoints, the
    // inspector and the world panel) in one test: 100 s on the build server's software adapter,
    // beside `gm_pictures`' 210 s for its 53 s. An estimate at that; its first gate in CI
    // replaces it with what it reports.
    gpu("gamecraft", "gm_direct_pictures", 25),
    // Five stills of 960x540 of the game master's screen (nothing selected, a selection, an
    // order's journal line, the keys panel, nl-BE): an estimate until its first gate in CI.
    gpu("gamecraft", "gm_frame_pictures", 20),
    // Five stills of 960x540 of the game master's orders (the preview, the order bar, a
    // refusal with its cursor card, numbered waypoints, the bar in nl-BE): an estimate until
    // its first gate in CI.
    gpu("gamecraft", "gm_orders_pictures", 60),
    // Seven stills of 960x540 of the game master's left panel (the head, the selection's
    // queue, the sides panel, the quick moves and the storm, nl-BE, the keys panel at 200 %)
    // in four tests: an estimate until its first gate in CI replaces it with what it reports.
    gpu("gamecraft", "gm_panels_pictures", 60),
    // Four stills of 960x540 of the game master's placing (the catalog with its tiles'
    // pictures, a ghost turned a quarter, a refusal at the cursor, nl-BE) and as many small
    // pictures of prefabs alone: an estimate until its first gate in CI.
    gpu("gamecraft", "gm_placing_pictures", 40),
    gpu("gamecraft", "gm_pictures", 53),
    // Two joined-window pictures, and a fall drawn by the server and two clients alike at four
    // moments (four stills of 2880x540, three windows): about 50 s on the build server's
    // software adapter (2026-12-27).
    gpu("gamecraft", "net_pictures", 150),
    gpu("gamecraft", "offscreen", 470),
    gpu("gamecraft-cli", "attachment_textures", 80),
    gpu("gamecraft-cli", "courier_pictures", 125),
    gpu("gamecraft-cli", "debug_draw", 50),
    // Eight stills of 640x360 of a doorway, a door that stands open while editing, playing
    // and streamed, and closed again: 92 s on a software rasteriser.
    gpu("gamecraft-cli", "door_pictures", 100),
    gpu("gamecraft-cli", "geodata_picture", 115),
    gpu("gamecraft-cli", "gpu", 810),
    gpu("gamecraft-cli", "guide", 90),
    // Counted (2026-12-25): a renderer and a handful of pictures.
    gpu("gamecraft-cli", "head_stats", 55),
    gpu("gamecraft-cli", "mirror_garden_pictures", 60),
    gpu("gamecraft-cli", "lamplighter_pictures", 55),
    // One still of 960x540 of a client's world: an estimate.
    gpu("gamecraft-cli", "net_view", 30),
    gpu("gamecraft-cli", "reimport", 55),
    // Seven stills of 1280x720, menus and a whole playthrough over `serve`: an estimate; its
    // first gate replaces it with what it reports.
    gpu("gamecraft-cli", "ridgeback_pictures", 400),
    gpu("gamecraft-cli", "skyllop_pictures", 120),
    // Four stills of 1280x720 of the HUD demo's score card, the menu with the text fields: an
    // estimate; its first gate replaces it with what it reports.
    gpu("gamecraft-cli", "scorecard_pictures", 40),
    gpu("gamecraft-cli", "sights", 105),
    gpu("gamecraft-cli", "stackfall_pictures", 55),
    gpu("gamecraft-cli", "tumble_pictures", 75),
    // Three stills of 1280x720 of the HUD of the wounds and of a treatment: an estimate.
    gpu("gamecraft-cli", "wounds_pictures", 45),
    // Thirteen stills of 1280x720 in four tests: six with the HUD over a whole round through
    // `serve` and a menu, and seven of the start menu's Host and Join screens (2026-12-20: the
    // host's typed name, typed address and Flemish Dutch at 100 % and 150 %): an estimate at
    // tumble_pictures' plus the screens; its first gate replaces it with what it reports.
    gpu("gamecraft-cli", "kindle_isle_pictures", 170),
    // Ten stills of 1280x720 with the HUD, the menus, a whole playthrough over `serve` and a
    // save in between: an estimate at ridgeback_pictures'; its first gate replaces it with
    // what it reports.
    gpu("gamecraft-cli", "spoilbank_pictures", 900),
    gpu("gamecraft-cli", "world_file_pack", 135),
];

pub fn nextest_filter() -> String {
    GPU.iter()
        .map(|g| format!("binary_id(={}::{})", g.package, g.file))
        .collect::<Vec<_>>()
        .join(" | ")
}

fn select_gpu(args: impl Iterator<Item = String>) -> Result<Vec<&'static Gpu>, String> {
    let usage = "usage: cargo xtask ci-gpu [--only <binary>...]";
    let mut only = Vec::new();
    let mut accepting_names = false;
    for arg in args {
        if arg == "--only" {
            if accepting_names {
                return Err(format!("Missing binary after --only. {usage}"));
            }
            accepting_names = true;
        } else if arg.starts_with('-') || (!accepting_names && only.is_empty()) {
            return Err(format!("Unknown argument `{arg}`. {usage}"));
        } else {
            accepting_names = false;
            only.push(arg);
        }
    }
    if accepting_names {
        return Err(format!("Missing binary after --only. {usage}"));
    }
    if only.is_empty() {
        return Ok(GPU.iter().collect());
    }
    for name in &only {
        if !GPU
            .iter()
            .any(|g| name == g.file || *name == format!("{}::{}", g.package, g.file))
        {
            let valid = GPU
                .iter()
                .map(|g| format!("{}::{}", g.package, g.file))
                .collect::<Vec<_>>()
                .join(", ");
            return Err(format!(
                "Unknown GPU binary `{name}`. Valid names: {valid}. {usage}"
            ));
        }
    }
    Ok(GPU
        .iter()
        .filter(|g| {
            only.iter()
                .any(|name| name == g.file || *name == format!("{}::{}", g.package, g.file))
        })
        .collect())
}

pub fn ci_gpu(args: impl Iterator<Item = String>) -> Result<(), String> {
    let selected = select_gpu(args)?;
    run_gpu(&selected, &[]).map_err(|e| format!("ci-gpu failed.\n{e}"))
}

/// The test files that need no GPU, as (package, file): they run with the rest of the tests.
const CPU: &[(&str, &str)] = &[
    ("gamecraft-render", "base_body"),
    ("gamecraft-render", "carry_pose"),
    ("gamecraft-render", "clip_loop"),
    ("gamecraft-render", "cube_winding"),
    ("gamecraft-render", "drag_pose"),
    ("gamecraft-render", "graphs"),
    ("gamecraft-render", "locomotion"),
    ("gamecraft-render", "locomotion_equiv"),
    ("gamecraft-render", "prone_forearm"),
    ("gamecraft-render", "roads"),
    ("gamecraft-render", "seated"),
    ("gamecraft-render", "skinned_parse"),
    ("gamecraft-render", "stance_pose"),
    ("gamecraft-render", "weapon_hold"),
    ("gamecraft", "control_socket"),
    ("gamecraft", "gm"),
    ("gamecraft", "hearthward_pages"),
    ("gamecraft", "join_again"),
    ("gamecraft", "kindle_isle_peers"),
    ("gamecraft", "kindle_late"),
    ("gamecraft", "late_model"),
    ("gamecraft", "held"),
    ("gamecraft", "held_view"),
    // A measurement without a GPU, ignored unless it is asked for.
    ("gamecraft", "idletick_bench"),
    ("gamecraft", "net"),
    ("gamecraft", "obstruct"),
    ("gamecraft", "peer_warning"),
    ("gamecraft", "play_again"),
    ("gamecraft", "relay_page"),
    ("gamecraft", "start_order"),
    ("gamecraft", "stderr_pipe"),
    ("gamecraft-cli", "bake"),
    ("gamecraft-cli", "bake_terrain"),
    ("gamecraft-cli", "bridge"),
    ("gamecraft-cli", "cli"),
    ("gamecraft-cli", "expressions"),
    ("gamecraft-cli", "game_master"),
    ("gamecraft-cli", "geodata"),
    ("gamecraft-cli", "ground"),
    ("gamecraft-cli", "hearthward"),
    ("gamecraft-cli", "journal"),
    ("gamecraft-cli", "kindle_isle"),
    ("gamecraft-cli", "kindle_isle_late"),
    ("gamecraft-cli", "m0_scenario"),
    ("gamecraft-cli", "m2_done"),
    ("gamecraft-cli", "net_hearthward"),
    ("gamecraft-cli", "net_mcp"),
    ("gamecraft-cli", "net_play"),
    ("gamecraft-cli", "net_relay"),
    ("gamecraft-cli", "projects"),
    ("gamecraft-cli", "spoilbank"),
    ("gamecraft-cli", "spoilbank_machines"),
    ("gamecraft-cli", "prototypes"),
    ("gamecraft-cli", "terrain"),
    ("gamecraft-cli", "tumble"),
    ("gamecraft-cli", "world_file_heightmap"),
];

/// The GPU files split over `count` shards: heaviest first, each to the lightest shard so far
/// (the first on a tie), so the same lists come out every time.
/// Every picture binary, as `package::file`: what the proof's picture steps must run, each once.
#[cfg(test)]
pub(crate) fn all() -> Vec<String> {
    GPU.iter()
        .map(|g| format!("{}::{}", g.package, g.file))
        .collect()
}

/// The picture binaries of each of `count` shards, as `package::file`: how `--shard N/M`
/// divides them, for the proof's steps.
#[cfg(test)]
pub(crate) fn shard_names(count: usize) -> Vec<Vec<String>> {
    shards(count)
        .iter()
        .map(|shard| {
            shard
                .iter()
                .map(|g| format!("{}::{}", g.package, g.file))
                .collect()
        })
        .collect()
}

fn shards(count: usize) -> Vec<Vec<&'static Gpu>> {
    let mut sorted: Vec<&Gpu> = GPU.iter().collect();
    sorted.sort_by(|a, b| {
        b.weight
            .cmp(&a.weight)
            .then(a.package.cmp(b.package))
            .then(a.file.cmp(b.file))
    });
    let mut result: Vec<Vec<&Gpu>> = vec![Vec::new(); count];
    for item in sorted {
        let lightest = result
            .iter()
            .enumerate()
            .min_by_key(|(index, shard)| (shard.iter().map(|g| g.weight).sum::<u32>(), *index))
            .map(|(index, _)| index);
        if let Some(shard) = lightest.and_then(|index| result.get_mut(index)) {
            shard.push(item);
        }
    }
    for shard in &mut result {
        shard.sort_by(|a, b| a.package.cmp(b.package).then(a.file.cmp(b.file)));
    }
    result
}

/// `N/M` with 1 <= N <= M.
fn parse_shard(text: &str) -> Result<(usize, usize), String> {
    let usage = format!(
        "`--shard {text}` is not N/M with 1 <= N <= M (for example 2/{SHARD_COUNT}; ci.yml runs {SHARD_COUNT})."
    );
    let (n, m) = text.split_once('/').ok_or_else(|| usage.clone())?;
    let n: usize = n.parse().map_err(|_| usage.clone())?;
    let m: usize = m.parse().map_err(|_| usage.clone())?;
    if n == 0 || n > m {
        return Err(usage);
    }
    Ok((n, m))
}

struct Options {
    shard: (usize, usize),
    dry_run: bool,
    prebuilt: Option<PathBuf>,
    harness: Vec<String>,
}

fn parse_options(args: impl Iterator<Item = String>) -> Result<Options, String> {
    let usage = "usage: cargo xtask gpu-tests --shard N/M [--dry-run] [--prebuilt <dir>] [-- <test harness args>]";
    let mut shard = None;
    let mut dry_run = false;
    let mut prebuilt = None;
    let mut harness: Vec<String> = Vec::new();
    let mut args = args;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--shard" => shard = Some(args.next().ok_or_else(|| usage.to_owned())?),
            "--dry-run" => dry_run = true,
            "--prebuilt" => {
                let dir = args
                    .next()
                    .filter(|s| !s.starts_with('-'))
                    .ok_or_else(|| usage.to_owned())?;
                let path = PathBuf::from(dir);
                if !path.is_dir() {
                    return Err(format!(
                        "Prebuilt directory `{}` does not exist. {usage}",
                        path.display()
                    ));
                }
                prebuilt = Some(
                    path.canonicalize()
                        .map_err(|e| format!("Cannot resolve prebuilt directory: {e}"))?,
                );
            }
            "--" => {
                harness.extend(args.by_ref());
            }
            _ => return Err(format!("Unknown argument `{arg}`. {usage}")),
        }
    }
    let shard = shard.ok_or_else(|| usage.to_owned())?;
    Ok(Options {
        shard: parse_shard(&shard)?,
        dry_run,
        prebuilt,
        harness,
    })
}

/// `cargo xtask gpu-tests --shard N/M [--dry-run] [--prebuilt <dir>] [-- <harness args>]`.
pub fn main(args: impl Iterator<Item = String>) -> Result<(), String> {
    let options = parse_options(args)?;
    let (n, m) = options.shard;
    let all = shards(m);
    let mine = all.get(n - 1).cloned().unwrap_or_default();
    print!("{}", shard_plan(&all, n, m, options.dry_run));
    if options.dry_run {
        return Ok(());
    }
    let result = if let Some(dir) = options.prebuilt {
        run_prebuilt(&mine, &options.harness, &dir)
    } else {
        run_gpu(&mine, &options.harness)
    };
    result.map_err(|e| format!("gpu-tests: shard {n}/{m} failed.\n{e}"))
}

fn shard_plan(all: &[Vec<&Gpu>], n: usize, m: usize, dry_run: bool) -> String {
    let mine = all.get(n - 1).map_or(&[][..], Vec::as_slice);
    let seconds: u32 = mine.iter().map(|g| g.weight).sum();
    let mut output = format!(
        "gpu-tests: shard {n}/{m}, {} test binaries, expected {seconds} s of tests (about {} min)\n",
        mine.len(),
        seconds.div_ceil(60)
    );
    for g in mine {
        output.push_str(&format!("  {}::{} ({} s)\n", g.package, g.file, g.weight));
    }
    if dry_run {
        let plan: Vec<String> = all
            .iter()
            .enumerate()
            .map(|(index, shard)| {
                let seconds: u32 = shard.iter().map(|g| g.weight).sum();
                format!("{}: {seconds} s", index + 1)
            })
            .collect();
        output.push_str(&format!(
            "gpu-tests: the plan for {m} shards: {}\n",
            plan.join(", ")
        ));
        if m != SHARD_COUNT {
            output.push_str(&format!(
                "gpu-tests: ci.yml runs {SHARD_COUNT} shards, not {m}; the plan above is not what CI runs\n"
            ));
        }
    }
    output
}

fn package_dir(name: &str) -> Result<&'static str, String> {
    PACKAGES
        .iter()
        .find(|p| p.name == name)
        .map(|p| p.dir)
        .ok_or_else(|| format!("Unknown GPU package `{name}`."))
}

fn workspace() -> Result<PathBuf, String> {
    std::env::current_dir().map_err(|e| format!("Cannot find the workspace directory: {e}"))
}

fn binary_path(dir: &Path, g: &Gpu) -> PathBuf {
    dir.join("tests").join(g.package).join(g.file)
}

fn copy_file(from: &Path, to: &Path) -> Result<(), String> {
    let parent = to
        .parent()
        .ok_or_else(|| format!("Invalid path `{}`.", to.display()))?;
    std::fs::create_dir_all(parent)
        .map_err(|e| format!("Cannot create `{}`: {e}", parent.display()))?;
    std::fs::copy(from, to).map_err(|e| {
        format!(
            "Cannot copy `{}` to `{}`: {e}",
            from.display(),
            to.display()
        )
    })?;
    Ok(())
}

/// Puts the built program `from` at `to` without a second copy of it on the disk: a hard link,
/// or a copy where there can be none (another file system). The programs of the GPU list were
/// some 47 GB with their debug sections ([`compile`] leaves those out); copied beside the
/// target directory they filled a hosted runner's disk (the release of showcase.47 failed here,
/// 2026-12-25). Cargo's linker makes a new file where it builds a program again, so a link
/// keeps the one it was made of.
fn link_or_copy(from: &Path, to: &Path) -> Result<(), String> {
    let parent = to
        .parent()
        .ok_or_else(|| format!("Invalid path `{}`.", to.display()))?;
    std::fs::create_dir_all(parent)
        .map_err(|e| format!("Cannot create `{}`: {e}", parent.display()))?;
    // A link is not made over a file, as a copy is: cargo names a program again when the next
    // package needs it too.
    if to.exists() {
        std::fs::remove_file(to).map_err(|e| format!("Cannot replace `{}`: {e}", to.display()))?;
    }
    if std::fs::hard_link(from, to).is_ok() {
        return Ok(());
    }
    copy_file(from, to)
}

/// The cargo run that builds the GPU list of `package`, without running it and without debug
/// information. Its line tables are nine tenths of a test program (47 GB of the list's, 4.9 GB
/// without, showcase.46), and here nobody reads them: a panic names its file and line without
/// them, only a backtrace is shorter. Cargo leaves the debug sections of the standard library
/// out too where a profile asks for none, so no program is ever on the disk with them. The
/// setting is a profile of its own to cargo: beside an ordinary build in one target directory
/// it compiles everything once more.
fn compile(package: &Package) -> Command {
    let mut command = Command::new(cargo());
    command.env("CARGO_PROFILE_DEV_DEBUG", "0").args([
        "test",
        "-p",
        package.name,
        "--no-run",
        "--message-format=json",
    ]);
    for g in GPU.iter().filter(|g| g.package == package.name) {
        command.args(["--test", g.file]);
    }
    command
}

/// Compile the GPU list once. Cargo's JSON identifies the exact hashed executables.
pub fn build(args: impl Iterator<Item = String>) -> Result<(), String> {
    let args: Vec<_> = args.collect();
    let [dir] = args.as_slice() else {
        return Err("usage: cargo xtask gpu-build <empty-dir>".to_owned());
    };
    let dir = Path::new(dir);
    if dir.exists() {
        return Err(format!(
            "Build directory `{}` already exists; choose a new directory.",
            dir.display()
        ));
    }
    let root = workspace()?;
    std::fs::create_dir_all(dir).map_err(|e| format!("Cannot create `{}`: {e}", dir.display()))?;
    std::fs::write(dir.join("workspace"), root.to_string_lossy().as_bytes())
        .map_err(|e| format!("Cannot write workspace path: {e}"))?;
    copy_file(
        &std::env::current_exe().map_err(|e| format!("Cannot find xtask: {e}"))?,
        &dir.join("xtask"),
    )?;
    for package in &PACKAGES {
        let mut child = compile(package)
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| format!("Cannot start cargo for {}: {e}", package.name))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "Cannot read cargo output.".to_owned())?;
        for line in BufReader::new(stdout).lines() {
            let line = line.map_err(|e| format!("Cannot read cargo output: {e}"))?;
            let Ok(value) = serde_json::from_str::<serde_json::Value>(&line) else {
                continue;
            };
            if value.get("reason").and_then(serde_json::Value::as_str) != Some("compiler-artifact")
            {
                continue;
            }
            let (Some(name), Some(exe)) = (
                value
                    .get("target")
                    .and_then(|v| v.get("name"))
                    .and_then(serde_json::Value::as_str),
                value.get("executable").and_then(serde_json::Value::as_str),
            ) else {
                continue;
            };
            let kinds = value
                .get("target")
                .and_then(|v| v.get("kind"))
                .and_then(serde_json::Value::as_array);
            if kinds.is_some_and(|k| k.iter().any(|v| v == "test")) {
                if let Some(g) = GPU
                    .iter()
                    .find(|g| g.package == package.name && g.file == name)
                {
                    link_or_copy(Path::new(exe), &binary_path(dir, g))?;
                }
            } else if kinds.is_some_and(|k| k.iter().any(|v| v == "bin"))
                && value
                    .get("profile")
                    .and_then(|v| v.get("test"))
                    .and_then(serde_json::Value::as_bool)
                    == Some(false)
            {
                let path = Path::new(exe);
                let relative = path.strip_prefix(&root).map_err(|_| format!("Executable `{exe}` is outside the workspace; use a target directory within it."))?;
                link_or_copy(path, &dir.join("support").join(relative))?;
            }
        }
        let status = child
            .wait()
            .map_err(|e| format!("Cannot wait for cargo: {e}"))?;
        if !status.success() {
            return Err(format!(
                "Building GPU tests for {} failed ({status}).",
                package.name
            ));
        }
    }
    for g in GPU {
        require_binary(dir, g)?;
    }
    Ok(())
}

fn require_binary(dir: &Path, g: &Gpu) -> Result<PathBuf, String> {
    let path = binary_path(dir, g);
    if !path.is_file() {
        return Err(format!(
            "Missing prebuilt GPU binary `{}::{}` at `{}`.",
            g.package,
            g.file,
            path.display()
        ));
    }
    Ok(path)
}

/// Whether `a` and `b` are one file: the same file, or a link to it. Where nothing says so,
/// never: the file is put there whole then, which is right as well.
#[cfg(unix)]
fn same_file(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (std::fs::metadata(a), std::fs::metadata(b)) {
        (Ok(a), Ok(b)) => a.dev() == b.dev() && a.ino() == b.ino(),
        _ => false,
    }
}

#[cfg(not(unix))]
fn same_file(_a: &Path, _b: &Path) -> bool {
    false
}

/// Puts the file `from` at `to`, whole. One file is left alone: a file copied onto itself is
/// emptied. Else `from` is copied to a temporary file beside `to` and renamed over it, so `to`
/// is never a truncated or a half file whatever ends the copy (an error, a full disk), and a
/// program that is running `to` goes on with the file it started from. The temporary file's
/// name has this process and the try in it, and is made as new: two restores at once never
/// write one file.
fn put_file(from: &Path, to: &Path) -> Result<(), String> {
    if same_file(from, to) {
        return Ok(());
    }
    let parent = to
        .parent()
        .ok_or_else(|| format!("Invalid path `{}`.", to.display()))?;
    std::fs::create_dir_all(parent)
        .map_err(|e| format!("Cannot create `{}`: {e}", parent.display()))?;
    let name = to.file_name().unwrap_or_default();
    let mut temp = None;
    for attempt in 0..100u32 {
        let beside = parent.join(format!(
            ".{}.{}.{}.restore",
            name.to_string_lossy(),
            std::process::id(),
            attempt
        ));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&beside)
        {
            Ok(_) => {
                temp = Some(beside);
                break;
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(format!("Cannot write beside `{}`: {error}", to.display())),
        }
    }
    let Some(temp) = temp else {
        return Err(format!(
            "Cannot find a name beside `{}` to put it there whole: a hundred are taken.",
            to.display()
        ));
    };
    let put = std::fs::copy(from, &temp).and_then(|_| std::fs::rename(&temp, to));
    if put.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    put.map_err(|e| format!("Cannot put `{}` at `{}`: {e}", from.display(), to.display()))
}

/// Puts what the build kept in `support/` of `dir` where cargo builds it in `root`, by the path
/// it has from the workspace: the programs that tests start by their path
/// (`CARGO_BIN_EXE_gamecraft-cli`) are not among the picture binaries, and a machine that only
/// downloads them has none. The build linked them ([`link_or_copy`]), so where they were built
/// the support file is the program itself: it is left alone there. Else it is put there whole
/// and at once ([`put_file`]): the picture steps restore at the same time, and one of them may
/// be running the program. A copy onto its own link emptied the programs of the first real
/// proof run (2026-12-27): every picture test that runs the command line ended in 0.00 s with
/// `Exec format error`.
fn restore_support(dir: &Path, root: &Path, relative: &Path) -> Result<(), String> {
    let source = dir.join("support").join(relative);
    if !source.exists() {
        return Ok(());
    }
    for entry in std::fs::read_dir(&source)
        .map_err(|e| format!("Cannot read `{}`: {e}", source.display()))?
    {
        let entry = entry.map_err(|e| format!("Cannot read support entry: {e}"))?;
        let path = relative.join(entry.file_name());
        if entry
            .file_type()
            .map_err(|e| format!("Cannot inspect support entry: {e}"))?
            .is_dir()
        {
            restore_support(dir, root, &path)?;
        } else {
            put_file(&entry.path(), &root.join(path))?;
        }
    }
    Ok(())
}

fn run_prebuilt(mine: &[&Gpu], harness: &[String], dir: &Path) -> Result<(), String> {
    let binaries = mine
        .iter()
        .map(|g| require_binary(dir, g))
        .collect::<Result<Vec<_>, _>>()?;
    let root = workspace()?;
    let recorded = std::fs::read_to_string(dir.join("workspace"))
        .map_err(|e| format!("Cannot read prebuilt workspace: {e}"))?;
    if Path::new(&recorded) != root {
        return Err(format!(
            "Prebuilt binaries require workspace `{recorded}`, not `{}`.",
            root.display()
        ));
    }
    restore_support(dir, &root, Path::new(""))?;
    let mut failed = Vec::new();
    for (g, binary) in mine.iter().zip(binaries) {
        let manifest = root.join(package_dir(g.package)?);
        println!("Running {}::{}", g.package, g.file);
        let status = Command::new(binary)
            .args(harness)
            .current_dir(&manifest)
            .env("CARGO_MANIFEST_DIR", &manifest)
            .status();
        match status {
            Ok(status) if status.success() => {}
            Ok(status) => failed.push(format!("{}::{} failed ({status}).", g.package, g.file)),
            Err(e) => failed.push(format!("Cannot run {}::{}: {e}", g.package, g.file)),
        }
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(failed.join("\n"))
    }
}

fn run_gpu(mine: &[&Gpu], harness: &[String]) -> Result<(), String> {
    // One cargo run per package; every package runs even when an earlier one failed.
    let mut failed = Vec::new();
    for package in &PACKAGES {
        let files: Vec<&str> = mine
            .iter()
            .filter(|g| g.package == package.name)
            .map(|g| g.file)
            .collect();
        if files.is_empty() {
            continue;
        }
        let mut cargo = vec!["test", "-p", package.name, "--no-fail-fast"];
        for file in files {
            cargo.push("--test");
            cargo.push(file);
        }
        if !harness.is_empty() {
            cargo.push("--");
            cargo.extend(harness.iter().map(String::as_str));
        }
        if let Err(e) = run_cargo(&cargo) {
            failed.push(e);
        }
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(failed.join("\n"))
    }
}

/// The tests of `cargo test --workspace` without the [`GPU`] binaries: every other package
/// whole, then the unit tests, the CPU-only test files and the doc tests of the three packages
/// that have GPU files.
pub fn run_without_gpu() -> Result<(), String> {
    // The debug CLI first: the tests of xtask open the example games with the engine, as an
    // export does before it copies anything (`export::list`), and the packages' tests below
    // build the same binary for their integration tests anyway. The tests run with
    // `GAMECRAFT_REQUIRE_CLI=1` (`run_tests`): a CLI missing or older than the tree fails them.
    run_cargo(&["build", "--locked", "-p", "gamecraft-cli"])?;
    let mut workspace = vec!["test", "--workspace"];
    for package in &PACKAGES {
        workspace.push("--exclude");
        workspace.push(package.name);
    }
    run_tests(&workspace)?;
    for package in &PACKAGES {
        let mut cargo = vec!["test", "-p", package.name];
        if package.has_lib {
            cargo.push("--lib");
        }
        if package.has_bins {
            cargo.push("--bins");
        }
        for (_, file) in CPU.iter().filter(|(p, _)| *p == package.name) {
            cargo.push("--test");
            cargo.push(file);
        }
        run_tests(&cargo)?;
        if package.has_lib {
            run_cargo(&["test", "-p", package.name, "--doc"])?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use std::path::Path;

    /// The name of the variable that makes [`a_helper_that_reads_its_input_to_the_end`] read:
    /// its value says so. Without it the helper does nothing, so that a whole run of xtask's
    /// tests passes it by.
    const READ_INPUT: &str = "GAMECRAFT_XTASK_TEST_READ_INPUT";

    /// A helper for the tests that run a program of ours: started with `--exact` and
    /// [`READ_INPUT`] set, it reads its standard input to the end (so it runs until the pipe
    /// is closed) and ends well; without the variable it does nothing and ends well at once.
    /// Nothing else runs it.
    #[test]
    fn a_helper_that_reads_its_input_to_the_end() {
        if std::env::var_os(READ_INPUT).is_none() {
            return;
        }
        let mut input = Vec::new();
        std::io::Read::read_to_end(&mut std::io::stdin(), &mut input).unwrap();
    }

    /// A program is linked, not copied, also over the one a package before it left there, and
    /// it stays what it was when the build puts a new file in its first place.
    #[test]
    fn a_built_program_is_linked_and_not_copied() {
        let dir = std::env::temp_dir().join(format!("gamecraft-xtask-link-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (from, to) = (dir.join("built"), dir.join("kept/tests/program"));
        for text in ["first", "second"] {
            let _ = std::fs::remove_file(&from);
            std::fs::write(&from, text).unwrap();
            link_or_copy(&from, &to).unwrap();
            assert_eq!(std::fs::read_to_string(&to).unwrap(), text);
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            assert_eq!(std::fs::metadata(&to).unwrap().nlink(), 2, "one file");
        }
        std::fs::remove_file(&from).unwrap();
        std::fs::write(&from, "third").unwrap();
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "second");
        assert!(link_or_copy(&dir.join("none"), &to).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A scratch folder of this process, with what a build and a picture step see of one program:
    /// the support folder of the build, the checkout it restores into, and the program's path
    /// from the workspace, in the target directory of the picture steps.
    struct Restored {
        dir: PathBuf,
        gpu: PathBuf,
        root: PathBuf,
        relative: PathBuf,
    }

    impl Restored {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "gamecraft-xtask-restore-{}-{name}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("gpu/support")).unwrap();
            std::fs::create_dir_all(dir.join("checkout")).unwrap();
            Self {
                gpu: dir.join("gpu"),
                root: dir.join("checkout"),
                relative: PathBuf::from("target/gpu/debug/program"),
                dir,
            }
        }

        /// The program where a picture test starts it: cargo's path in the step's target directory.
        fn built(&self) -> PathBuf {
            self.root.join(&self.relative)
        }

        /// The same program in the support folder of the build.
        fn support(&self) -> PathBuf {
            self.gpu.join("support").join(&self.relative)
        }

        /// What a picture step does before its first test.
        fn restore(&self) -> Result<(), String> {
            restore_support(&self.gpu, &self.root, Path::new(""))
        }
    }

    impl Drop for Restored {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// A program of the build is linked into the support folder, so on the machine that built
    /// it the support file is the program of the target directory itself. A picture step there
    /// restores it onto its own link, and the program must keep its bytes: a file copied onto
    /// itself is emptied. The first real proof run (2026-12-27) started every picture test that
    /// runs the command line with `Exec format error` in 0.00 s, and its programs stood at
    /// 0 bytes.
    #[test]
    fn a_program_restored_onto_its_own_link_keeps_its_bytes() {
        let restored = Restored::new("own-link");
        let bytes: Vec<u8> = (0..1 << 20).map(|n| (n % 251) as u8).collect();
        std::fs::create_dir_all(restored.built().parent().unwrap()).unwrap();
        std::fs::write(restored.built(), &bytes).unwrap();
        link_or_copy(&restored.built(), &restored.support()).unwrap();
        restored.restore().unwrap();
        let kept = std::fs::read(restored.built()).unwrap();
        assert!(
            !kept.is_empty(),
            "the program was emptied by the restore of its own link"
        );
        assert_eq!(kept, bytes);
    }

    /// The picture steps restore at the same time, and a test of one reads the program while
    /// another step puts it there (a machine that got the programs from the build's archive
    /// holds them as files of their own, as a hosted runner does). The program is put there
    /// whole and at once: a reader meets the old file or the new one, never a half one, and two
    /// restores never write one file.
    #[test]
    fn two_restores_at_once_over_a_program_that_is_being_read_put_it_there_whole() {
        use std::sync::Barrier;
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::thread;
        let restored = Restored::new("at-once");
        let size = 32 << 20;
        let (old, new) = (vec![0xa5u8; size], vec![0x5au8; size]);
        for (path, bytes) in [(restored.built(), &old), (restored.support(), &new)] {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        }
        let stop = AtomicBool::new(false);
        // Three rounds of two restores at once: a barrier a round, started together. What the
        // threads borrow lives as long as the scope, so outside it.
        let barriers: Vec<Barrier> = (0..3).map(|_| Barrier::new(2)).collect();
        let (to, gpu, root) = (restored.built(), &restored.gpu, &restored.root);
        thread::scope(|scope| {
            let reader = scope.spawn(|| {
                let mut reads = 0usize;
                while !stop.load(Ordering::Relaxed) {
                    let len = std::fs::metadata(&to).map(|meta| meta.len()).unwrap_or(0);
                    assert_eq!(
                        len as usize, size,
                        "the program is {len} bytes long while it is restored: a half file"
                    );
                    let read = std::fs::read(&to).unwrap();
                    assert!(
                        read == old || read == new,
                        "{} bytes read while it is restored: neither the old nor the new program",
                        read.len()
                    );
                    reads += 1;
                }
                reads
            });
            for barrier in &barriers {
                let both: Vec<_> = (0..2)
                    .map(|_| {
                        scope.spawn(|| {
                            barrier.wait();
                            restore_support(gpu, root, Path::new(""))
                        })
                    })
                    .collect();
                for one in both {
                    one.join().unwrap().unwrap();
                }
            }
            stop.store(true, Ordering::Relaxed);
            assert!(reader.join().unwrap() > 0);
        });
        assert_eq!(std::fs::read(restored.built()).unwrap(), new);
        let left = std::fs::read_dir(restored.built().parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .any(|name| name.starts_with('.'));
        assert!(
            !left,
            "a temporary file of a restore was left beside the program"
        );
    }

    /// A picture test of one step runs the program while another step restores it: the new file
    /// is written beside the running one and renamed over it, so the running one goes on (a
    /// copy written over a running program fails with "Text file busy") and the next test starts
    /// the new one. The program is this test binary itself, copied under another name and
    /// started with `--exact` for the helper that reads its input to the end: a program of our
    /// own, whose behaviour depends on nothing off `PATH`. (Until 2026-12-27 it was `cat`,
    /// copied under another name: Ubuntu 26.04's coreutils is one program that looks at the
    /// name it is started by, so the copy was no `cat` and ended with 1.)
    #[cfg(unix)]
    #[test]
    fn a_program_that_is_running_is_replaced_without_disturbing_it() {
        let own = std::env::current_exe().expect("the path of this test binary");
        let restored = Restored::new("running");
        let new = vec![0x5au8; 1 << 16];
        std::fs::create_dir_all(restored.built().parent().unwrap()).unwrap();
        std::fs::create_dir_all(restored.support().parent().unwrap()).unwrap();
        std::fs::copy(&own, restored.built()).unwrap();
        std::fs::write(restored.support(), &new).unwrap();
        // The helper reads a pipe nobody writes to: it runs until the pipe is closed. Started
        // right after the copy, the spawn can meet "Text file busy" while a fork of another
        // test still holds the write handle of a copy of its own: tried again, a few times,
        // on that error alone.
        let mut tries = 0;
        let mut child = loop {
            let started = Command::new(restored.built())
                .args([
                    "--exact",
                    "gpu_tests::tests::a_helper_that_reads_its_input_to_the_end",
                ])
                .env(READ_INPUT, "1")
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .spawn();
            match started {
                Ok(child) => break child,
                Err(error) if error.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                    tries += 1;
                    assert!(
                        tries < 20,
                        "{} still busy after {tries} tries: {error}",
                        restored.built().display()
                    );
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                Err(error) => panic!("cannot start the copy: {error}"),
            }
        };
        // It runs: a wrong `--exact` name would run no test and end at once, and the rest
        // would prove nothing about a running program.
        assert!(
            matches!(child.try_wait(), Ok(None)),
            "the program is not running: {:?}",
            child.try_wait()
        );
        let restored_error = restored.restore();
        assert!(
            matches!(child.try_wait(), Ok(None)),
            "the program ended while it was replaced: {:?}",
            child.try_wait()
        );
        drop(child.stdin.take());
        let status = child.wait().unwrap();
        restored_error.expect("the restore of a program that runs failed");
        assert!(status.success(), "the program that ran ended with {status}");
        assert_eq!(std::fs::read(restored.built()).unwrap(), new);
    }

    /// The helper the test above runs reads its input only when the variable names it: started
    /// without it, the binary ends well at once and reads nothing, so a whole run of the suite
    /// passes it by.
    #[test]
    fn the_helper_reads_its_input_only_when_asked() {
        let own = std::env::current_exe().expect("the path of this test binary");
        let mut child = Command::new(own)
            .args([
                "--exact",
                "gpu_tests::tests::a_helper_that_reads_its_input_to_the_end",
            ])
            .env_remove(READ_INPUT)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let _ = child.stdin.take();
        let status = child.wait().unwrap();
        assert!(
            status.success(),
            "the helper ends well without the variable: {status}"
        );
    }

    /// The programs of the shards are built without debug information, every one of the list and
    /// no other: with it they are ten times as large, and a hosted runner's disk is not.
    #[test]
    fn the_programs_of_the_shards_are_built_without_debug_information() {
        let mut files = 0;
        for package in &PACKAGES {
            let command = compile(package);
            assert!(
                command
                    .get_envs()
                    .any(|(name, value)| name == "CARGO_PROFILE_DEV_DEBUG"
                        && value.is_some_and(|value| value == "0")),
                "{}",
                package.name
            );
            let args: Vec<_> = command.get_args().collect();
            assert!(args.contains(&"--no-run".as_ref()));
            files += args.iter().filter(|arg| **arg == "--test").count();
        }
        assert_eq!(files, GPU.len());
    }

    #[test]
    fn nextest_gpu_filter_matches_list() {
        let config = include_str!("../../.config/nextest.toml");
        let expected = format!(
            "[test-groups.gpu]\nmax-threads = 2\n\n[profile.gate]\n\n[[profile.gate.overrides]]\nfilter = '''\n{}\n'''\ntest-group = 'gpu'\n",
            nextest_filter().replace(" | ", " |\n")
        );
        assert_eq!(config, expected);
    }

    #[test]
    fn ci_gpu_arguments() {
        let parse = |args: &[&str]| select_gpu(args.iter().map(|s| (*s).to_owned()));
        assert_eq!(parse(&[]).unwrap().len(), GPU.len());
        let selected = parse(&[
            "--only",
            "gamecraft-render::gpu",
            "night",
            "--only",
            "gamecraft-cli::gpu",
        ])
        .unwrap();
        assert_eq!(selected.len(), 3);
        assert_eq!(parse(&["--only", "gpu"]).unwrap().len(), 2);
        assert!(
            parse(&["--only", "missing"])
                .unwrap_err()
                .contains("gamecraft-render::gpu")
        );
        for args in [
            &["--wat"][..],
            &["--only"][..],
            &["--only", "--only"][..],
            &["night"][..],
        ] {
            assert!(
                parse(args)
                    .unwrap_err()
                    .contains("usage: cargo xtask ci-gpu")
            );
        }
    }

    /// The `*.rs` files directly in a package's `tests/` directory.
    fn test_files(dir: &str) -> BTreeSet<String> {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join(dir)
            .join("tests");
        std::fs::read_dir(&path)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|p| p.is_file() && p.extension().is_some_and(|e| e == "rs"))
            .filter_map(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
            .collect()
    }

    #[test]
    fn every_test_file_is_in_exactly_one_list() {
        for package in &PACKAGES {
            let gpu: BTreeSet<String> = GPU
                .iter()
                .filter(|g| g.package == package.name)
                .map(|g| g.file.to_owned())
                .collect();
            let cpu: BTreeSet<String> = CPU
                .iter()
                .filter(|(p, _)| *p == package.name)
                .map(|(_, f)| (*f).to_owned())
                .collect();
            let files = test_files(package_dir(package.name).unwrap());
            let both: Vec<_> = gpu.intersection(&cpu).collect();
            assert!(both.is_empty(), "{}: in both lists: {both:?}", package.name);
            let listed: BTreeSet<String> = gpu.union(&cpu).cloned().collect();
            let missing: Vec<_> = files.difference(&listed).collect();
            assert!(
                missing.is_empty(),
                "{}: test files in neither GPU nor CPU of xtask/src/gpu_tests.rs: {missing:?}",
                package.name
            );
            let stale: Vec<_> = listed.difference(&files).collect();
            assert!(
                stale.is_empty(),
                "{}: listed but no such test file: {stale:?}",
                package.name
            );
        }
    }

    #[test]
    fn lists_name_known_packages_without_duplicates() {
        let names: BTreeSet<&str> = PACKAGES.iter().map(|p| p.name).collect();
        let mut seen = BTreeSet::new();
        for (package, file) in GPU
            .iter()
            .map(|g| (g.package, g.file))
            .chain(CPU.iter().copied())
        {
            assert!(names.contains(package), "unknown package {package}");
            assert!(seen.insert((package, file)), "{package}::{file} twice");
        }
    }

    #[test]
    fn shards_hold_every_gpu_file_once_and_are_balanced() {
        for count in 1..=SHARD_COUNT {
            let all = shards(count);
            assert_eq!(all.len(), count);
            let total: usize = all.iter().map(Vec::len).sum();
            assert_eq!(total, GPU.len());
            let mut seen = BTreeSet::new();
            for g in all.iter().flatten() {
                assert!(seen.insert((g.package, g.file)));
            }
            let weights: Vec<u32> = all
                .iter()
                .map(|s| s.iter().map(|g| g.weight).sum())
                .collect();
            let max_item = GPU.iter().map(|g| g.weight).max().unwrap();
            let spread = weights.iter().max().unwrap() - weights.iter().min().unwrap();
            assert!(spread <= max_item, "{count} shards: weights {weights:?}");
        }
    }

    /// The seconds a picture binary may take on its own: with twelve shards, a binary under it
    /// leaves the longest shard room to end near 25 minutes (docs/releasing.md). A binary is the
    /// smallest unit a shard holds, so one over it is the floor of the gate until it is split or
    /// its tests render fewer pictures.
    const TARGET_S: u32 = 1500;

    /// The GPU binaries over [`TARGET_S`], each with why it stays one binary: they are the floor
    /// of the gate, and nothing shorter can be promised while they are. None since the evening
    /// of 2026-12-07, when the weights of the picture tests were counted after their renderers
    /// were made for stills; that morning five were over it (`gear_worn`, split in three that
    /// day, the command line's `gpu`, `first_person_stills`, `skinned_poses` and the window's
    /// `offscreen`).
    const OVER_TARGET: &[(&str, &str)] = &[];

    /// No picture binary weighs more than [`TARGET_S`] on its own, but those said why: split a
    /// heavier file by subject (`skinned`, `pose_gear` and `first_person_arms` were, on
    /// 2026-12-06), or name it in [`OVER_TARGET`] with the reason.
    #[test]
    fn no_gpu_binary_weighs_more_than_the_target_unless_said() {
        for g in GPU.iter().filter(|g| g.weight > TARGET_S) {
            assert!(
                OVER_TARGET.iter().any(|(file, _)| *file == g.file),
                "{}::{} weighs {} s, over {TARGET_S} s: split it by subject, or say why in OVER_TARGET",
                g.package,
                g.file,
                g.weight
            );
        }
        for (file, _) in OVER_TARGET {
            assert!(
                GPU.iter().any(|g| g.file == *file && g.weight > TARGET_S),
                "`{file}` is said to be over {TARGET_S} s but is not: take it out of OVER_TARGET"
            );
        }
    }

    /// The shards CI runs: none over 1.5 times the mean by weight, unless one binary of it is
    /// over that on its own (a binary is the smallest unit a shard can hold).
    #[test]
    fn the_shards_of_ci_are_balanced() {
        let all = shards(SHARD_COUNT);
        let total: u64 = GPU.iter().map(|g| u64::from(g.weight)).sum();
        let mean = total / SHARD_COUNT as u64;
        for (index, shard) in all.iter().enumerate() {
            let weight: u64 = shard.iter().map(|g| u64::from(g.weight)).sum();
            let heaviest = shard.iter().map(|g| u64::from(g.weight)).max().unwrap_or(0);
            assert!(
                weight * 2 <= mean * 3 || heaviest * 2 > mean * 3,
                "shard {} of {SHARD_COUNT} weighs {weight} s with a heaviest binary of {heaviest} s: \
                 over 1.5 times the mean ({mean} s) while its binaries could be spread",
                index + 1
            );
        }
    }

    #[test]
    fn shards_are_deterministic() {
        let names = |count| -> Vec<Vec<&str>> {
            shards(count)
                .iter()
                .map(|s| s.iter().map(|g| g.file).collect())
                .collect()
        };
        assert_eq!(names(4), names(4));
    }

    #[test]
    fn the_two_heaviest_binaries_are_in_different_shards() {
        let mut heaviest: Vec<&Gpu> = GPU.iter().collect();
        heaviest.sort_by_key(|g| std::cmp::Reverse(g.weight));
        let (Some(first), Some(second)) = (heaviest.first(), heaviest.get(1)) else {
            return;
        };
        for count in 2..=SHARD_COUNT {
            let all = shards(count);
            let shard_of = |g: &Gpu| {
                all.iter().position(|shard| {
                    shard
                        .iter()
                        .any(|x| x.package == g.package && x.file == g.file)
                })
            };
            assert_ne!(
                shard_of(first),
                shard_of(second),
                "{count} shards: {} ({} s) and {} ({} s) together",
                first.file,
                first.weight,
                second.file,
                second.weight
            );
        }
    }

    #[test]
    fn shard_argument() {
        assert_eq!(parse_shard("2/4"), Ok((2, 4)));
        assert!(parse_shard("0/4").is_err());
        assert!(parse_shard("5/4").is_err());
        assert!(parse_shard("x").is_err());
    }

    #[test]
    fn prebuilt_arguments_and_shards() {
        let parse = |args: &[&str]| parse_options(args.iter().map(|s| (*s).to_owned()));
        let plain = parse(&["--shard", "1/6", "--dry-run"]).unwrap();
        let prebuilt = parse(&["--shard", "1/6", "--dry-run", "--prebuilt", "."]).unwrap();
        assert!(prebuilt.prebuilt.is_some());
        assert_eq!(plain.shard, prebuilt.shard);
        // What follows `--` is the harness's, whole, for every program of the step: the proof's
        // picture steps hand `--show-output` so that the adapter their tests name reaches the
        // step's log (`gate_proof::SHOW_OUTPUT`).
        assert_eq!(
            parse(&["--shard", "1/6", "--prebuilt", ".", "--", "--show-output"])
                .unwrap()
                .harness,
            ["--show-output"]
        );
        assert_eq!(
            shard_plan(
                &shards(plain.shard.1),
                plain.shard.0,
                plain.shard.1,
                plain.dry_run
            ),
            shard_plan(
                &shards(prebuilt.shard.1),
                prebuilt.shard.0,
                prebuilt.shard.1,
                prebuilt.dry_run
            )
        );
        for args in [
            &["--shard", "1/6", "--prebuilt"][..],
            &["--shard", "1/6", "--prebuilt", "--dry-run"][..],
            &["--shard", "1/6", "--unknown"][..],
            &["--shard", "1/6", "--prebuilt", "no-such-prebuilt-directory"][..],
        ] {
            assert!(parse(args).is_err());
        }
        let animation = GPU.iter().find(|g| g.file == "animation").unwrap();
        let error = require_binary(Path::new("no-such-prebuilt-directory"), animation).unwrap_err();
        assert!(error.contains("gamecraft-render::animation"));
    }

    #[test]
    fn package_directories() {
        assert_eq!(
            package_dir("gamecraft-render").unwrap(),
            "crates/gamecraft-render"
        );
        assert_eq!(package_dir("gamecraft").unwrap(), "apps/gamecraft");
        assert_eq!(package_dir("gamecraft-cli").unwrap(), "apps/gamecraft-cli");
        assert!(package_dir("unknown").is_err());
    }
}
