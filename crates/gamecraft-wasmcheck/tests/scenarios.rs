//! The scenarios natively: every one runs without error, records the checkpoints it promises,
//! and a second run gives the same hashes (the native half of `cargo xtask wasm-hash`).
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_wasmcheck::{Outcome, SCENARIOS, report, report_json, run_scenario};
use serde_json::Value;
use std::fmt::Write as _;

fn outcome(name: &str) -> Outcome {
    let scenario = SCENARIOS
        .iter()
        .find(|s| s.name == name)
        .unwrap_or_else(|| panic!("no scenario {name}"));
    let outcome = run_scenario(scenario);
    assert_eq!(outcome.error, None, "{name}");
    outcome
}

fn labels(outcome: &Outcome) -> Vec<&str> {
    outcome.hashes.iter().map(|(l, _)| l.as_str()).collect()
}

/// `tick N` for the checkpoints of a play, by N / 60.
const TICK_LABELS: [&str; 28] = [
    "tick 0",
    "tick 60",
    "tick 120",
    "tick 180",
    "tick 240",
    "tick 300",
    "tick 360",
    "tick 420",
    "tick 480",
    "tick 540",
    "tick 600",
    "tick 660",
    "tick 720",
    "tick 780",
    "tick 840",
    "tick 900",
    "tick 960",
    "tick 1020",
    "tick 1080",
    "tick 1140",
    "tick 1200",
    "tick 1260",
    "tick 1320",
    "tick 1380",
    "tick 1440",
    "tick 1500",
    "tick 1560",
    "tick 1620",
];

#[test]
fn the_scenarios_are_the_ones_the_brief_names() {
    let names: Vec<&str> = SCENARIOS.iter().map(|s| s.name).collect();
    assert_eq!(
        names,
        [
            "example-600-ticks",
            "lantern-playthrough",
            "skirmish-playthrough",
            "hollow-bell-playthrough",
            "courier-playthrough",
            "tumble-playthrough",
            "tumble-person",
            "kindle-isle-round",
            "stackfall-playthrough",
            "skyllop-playthrough",
            "burrow-keeper-playthrough",
            "burrow-keeper-lost",
            "mirror-garden-playthrough",
            "mirror-garden-24-levels",
            "mirror-garden-undo",
            "lamplighter-playthrough",
            "lamplighter-crash",
            "ridgeback-run-playthrough",
            "ridgeback-run-roofed",
            "spoilbank-haul",
            "query-aim",
            "terrain-4km",
            "scatter",
            "road-flatten",
            "road-junctions",
            "soil-dig-dump",
            "navigation",
            "walk-the-mesh",
            "held-back",
            "steer-the-mesh",
            "steer-offmesh",
            "loot-and-load",
            "drag-body",
            "item-tumble",
            "physics-600-ticks",
            "physics-pile",
            "scatter-slope",
            "zeroed-shot",
            "penetration-burst",
            "hit-zones",
            "sound-heard",
            "bodies-600-ticks",
            "joints-hinge-rope-chain",
            "rollback-seesaw",
            "vehicles-straight-turn-stop",
            "vehicle-suspension-drop",
            "vehicle-seats",
            "vehicle-slope",
            "ring-mount",
            "ring-zones",
            "hydraulics",
            "tool-dig",
            "vehicle-drivetrain",
            "vehicle-soft-ground",
            "vehicle-loose-soil",
            "vehicle-compaction",
            "vehicle-damage",
            "vehicle-wear",
            "handbrake-turn",
            "character-body-lanes",
            "vault-wall",
            "recoil-and-sway",
            "door-patrol",
            "door-close",
            "corpse-falls",
            "corpse-pile",
            "dead-pile",
            "hurting-fall",
            "swim-across",
            "expressions",
            "tick-scripts",
            "sound-crack",
            "actions-pressed",
            "weapon-switched",
            "weapon-kit",
            "weapon-kit-chamber",
            "weapon-downed",
            "plate-worn",
            "material-live",
            "ai-skill",
            "treat-wounds",
            "ai-teams",
            "ai-bound-depth",
            "ai-vegetation",
            "leaves-and-season",
            "revive-downed",
            "behaviour-graph",
            "prism-footprint",
            "prism-body",
            "convex-hulls",
            "trimesh-walls",
            "decomposed-crate",
            "save-resume",
            "barrel-velocity",
            "attachment-body",
            "water-flow",
            "ai-hedge-trunk",
            "river-carry",
            "river-narrows",
            "river-bed",
            "fall-into-water",
            "drowned-float",
            "sight-water",
            "plate-width",
            "centre-of-mass",
            "surface-dries",
            "run-water",
            "wet-dig",
            "ai-low-wall",
            "ai-relief-bound",
            "ai-report",
            "limb-ischaemia",
            "limb-reperfusion",
            "felling-and-breaking",
            "dump-body",
            "dig-coarse",
            "save-site",
            "tracked-turn",
            "arrivals",
            "burst-between",
        ]
    );
}

/// The `sight-water` scenario (`docs/design/water.md`, *Sight under water*): the two lines
/// from the shore, what `gm.sight` says of the guard, tick 0 and every second for 10 s, and
/// what the guard sees and knows at the end.
#[test]
fn the_sight_water_scenario_hashes_its_lines_its_sight_its_ticks_and_its_knowledge() {
    let o = outcome("sight-water");
    let mut expected: Vec<String> = ["lines", "sight"].iter().map(|s| (*s).to_owned()).collect();
    expected.extend((0..=10).map(|i| format!("tick {}", i * 60)));
    expected.push("knowledge".to_owned());
    assert_eq!(labels(&o), expected);
    assert!(o.hashes.iter().all(|(_, h)| h.len() == 16));
}

/// A hedge as a wall and a fallen trunk as cover (`ai-hedge-trunk`) hashes the document's
/// answers (the hedge's places and concealment, the trunk's places, stance and place), every
/// 30 ticks for 15 s with both stances after the checkpoint of tick 360 and of the last, and
/// at the end the ticks the covers were taken and kept to, the rounds that hit home and the
/// blue soldier's best knowledge of the hider.
#[test]
fn the_ai_hedge_trunk_scenario_hashes_the_document_the_ticks_and_the_stances() {
    let o = outcome("ai-hedge-trunk");
    let labels = labels(&o);
    let mut expected: Vec<String> = [
        "hedge places on the document",
        "the hedge's concealment on the document",
        "trunk places on the document",
        "the trunk's stance on the document",
        "where the trunk's place lies on the document",
    ]
    .iter()
    .map(|label| (*label).to_owned())
    .collect();
    expected.extend((0..=30).map(|i| format!("tick {}", i * 30)));
    // The stances at 6 s come after the checkpoint of tick 360, the 13th tick: the 14th
    // entry after the document's five.
    expected.splice(
        5 + 13..5 + 13,
        [
            "the hider's stance at tick 360",
            "the lier's stance at tick 360",
        ]
        .iter()
        .map(|label| (*label).to_owned()),
    );
    expected.extend(
        [
            "the hider's stance at tick 900",
            "the lier's stance at tick 900",
        ]
        .iter()
        .map(|label| (*label).to_owned()),
    );
    expected.extend(
        [
            "the hider took the hedge at tick",
            "the hider was hidden behind the hedge at tick",
            "the lier took the trunk at tick",
            "the lier lay behind the log at tick",
            "the lier's rounds that reached its blue",
            "the hider's rounds that hit home",
            "blue's best knowledge of the hider",
        ]
        .iter()
        .map(|label| (*label).to_owned()),
    );
    assert_eq!(labels, expected);
}

/// The `river-carry` scenario (`docs/design/water.md`, *Rivers*) hashes what the ground says
/// at three places, every second for 30 s, and where two swimmers carried by a river ended.
#[test]
fn the_river_carry_scenario_hashes_the_ground_each_second_and_where_they_ended() {
    let o = outcome("river-carry");
    let mut expected: Vec<String> = vec!["the ground".to_owned()];
    for tick in 0..=30 {
        expected.push(format!("tick {}", tick * 60));
    }
    expected.push("where they ended".to_owned());
    assert_eq!(labels(&o), expected);
}

/// The `river-narrows` scenario (`docs/design/water.md`, *Rivers*) hashes what the ground says
/// at five places of a river that narrows, every second for 15 s, and where two swimmers ended.
#[test]
fn the_river_narrows_scenario_hashes_the_ground_each_second_and_where_they_ended() {
    let o = outcome("river-narrows");
    let mut expected: Vec<String> = vec!["the ground".to_owned()];
    for tick in 0..=15 {
        expected.push(format!("tick {}", tick * 60));
    }
    expected.push("where they ended".to_owned());
    assert_eq!(labels(&o), expected);
}

/// The native checkpoints of `river-bed`: the ground across a river that cuts its bed, the ways
/// the navigation mesh finds from bank to bank, every second of 25 s of a walker stopped at
/// the wading depth and a swimmer crossing, then where they ended. `cargo xtask wasm-hash` and
/// CI's `wasm-hash` job compare them with wasm. Pinned from the native run on the build server
/// on 2026-12-10 (a test that finds other values prints the pins to paste here).
const RIVER_BED_HASHES: [&str; 26] = [
    "a780e3111b84aa62",
    "c3df8bcf90c5559a",
    "2a1c4f70141becea",
    "48561779166c386e",
    "3cafb4813626127e",
    "071b1db5b62e4e03",
    "db436bc68782f0c7",
    "4b029e04b2a4ce1a",
    "85f3ea93bff9d02c",
    "dac2a87e0e71eba0",
    "8a1b20b9ec1f1466",
    "5a8bc3ffbd21582a",
    "bbfbb11c00b9670d",
    "3985cb7970e5e851",
    "826018b59eb269f5",
    "335926f32cae6d77",
    "5b07bb38fcadb3c6",
    "2cfdd951aadea026",
    "94c3abd4fd526ba8",
    "12ac72a9ec5f81d5",
    "7bd6f952d0012f54",
    "c9a8bdca74d434bb",
    "16159035161cab33",
    "5da4beb41f1a3009",
    "c9ba978ea825e843",
    "86cbd550b980ebb4",
];

/// The `river-bed` scenario (`docs/design/water.md`, *A river cuts its bed*) hashes what the
/// ground says at seven places across the river, the two ways over it, every second for 25 s,
/// and where a walker and a swimmer ended.
#[test]
fn the_river_bed_scenario_hashes_the_ground_the_ways_each_second_and_where_they_ended() {
    let o = outcome("river-bed");
    let mut labels = labels(&o);
    assert_eq!(labels.split_off(28), ["where they ended"], "{labels:?}");
    assert_eq!(labels.remove(1), "ways", "{labels:?}");
    assert_eq!(labels.remove(0), "the ground", "{labels:?}");
    let expected: Vec<String> = (0..=25).map(|i| format!("tick {}", i * 60)).collect();
    assert_eq!(labels, expected);
    let got: Vec<&str> = o
        .hashes
        .iter()
        .filter(|(label, _)| label.starts_with("tick "))
        .map(|(_, h)| h.as_str())
        .collect();
    if got != RIVER_BED_HASHES || RIVER_BED_HASHES[0].is_empty() {
        let mut pins = String::new();
        for h in &got {
            writeln!(&mut pins, "    \"{h}\",").unwrap();
        }
        panic!("golden hash changed; pins: [\n{pins}]");
    }
}

/// The barrel scenario (`barrel-velocity`) hashes tick 0, four `query.aim` answers with the
/// hits of the shots fired as they say, a character's next shot and its shot, the two
/// refusals, and the tick a second after them.
#[test]
fn the_barrel_scenario_hashes_the_answers_the_hits_and_the_refusals() {
    let o = outcome("barrel-velocity");
    let mut expected: Vec<String> = [
        "query.aim Rifle",
        "the Rifle's hit",
        "query.aim Carbine",
        "the Carbine's hit",
        "query.aim Plain",
        "the Plain's hit",
        "query.aim Own",
        "the Own's hit",
        "Scout's next shot",
        "Scout's shot",
        "query.aim refused",
        "sim.fire refused",
    ]
    .iter()
    .map(|label| (*label).to_owned())
    .collect();
    expected.insert(0, "tick 0".to_owned());
    let labels = labels(&o);
    assert_eq!(labels.len(), expected.len() + 1, "{labels:?}");
    for (label, want) in labels.iter().zip(&expected) {
        assert_eq!(label, want);
    }
    let last = labels.last().unwrap();
    assert!(last.starts_with("tick "), "{last}");
}

/// The attachment with a collider and a mass (`attachment-body`, 2026-12-07) hashes every
/// second for 10 s and then what its rays, its bodies and its three actors say. The hashes
/// are those of the day the scenario was written, natively and as wasm; when the commands,
/// the colliders or the physics change on purpose, re-pin them then, natively and in CI's
/// `wasm-hash` job.
const ATTACHMENT_BODY_HASHES: [&str; 15] = [
    "75a821a953221674",
    "12d63c1dbe4c4e94",
    "b57b40c3a0f5fdc2",
    "55665b776f1d1729",
    "806341824e89cb95",
    "1cebc16a6353b267",
    "12c83f82ed2a236f",
    "a86cbd84ca11ceba",
    "803ed6916fd65a68",
    "0bfb73abbe50de07",
    "b3cf93c6e4b33b33",
    "b6c15b588e966176",
    "ac24a83cb05e7a02",
    "8d21f09c81b9c485",
    "a257dca205619189",
];

#[test]
fn the_attachment_body_scenario_hashes_its_ticks_and_names_its_mount() {
    let o = outcome("attachment-body");
    let labels = labels(&o);
    let mut expected: Vec<String> = (0..=8).map(|i| format!("tick {}", i * 60)).collect();
    expected.extend(["the ray at the bayonet", "the ray without the collider"].map(String::from));
    expected.extend((9..=10).map(|i| format!("tick {}", i * 60)));
    expected.extend(["the bodies", "where they ended"].map(String::from));
    assert_eq!(labels, expected);
    let got: Vec<&str> = o.hashes.iter().map(|(_, h)| h.as_str()).collect();
    assert_eq!(got, ATTACHMENT_BODY_HASHES, "golden hash changed");
}

/// The prism scenario (`prism-footprint`) hashes every second for ten seconds, then where
/// its four walkers stopped and its three rays hit, each checked against the outlines.
#[test]
fn the_prism_scenario_hashes_each_second_the_stops_and_the_rays() {
    let mut expected: Vec<String> = (0..=10).map(|i| format!("tick {}", i * 60)).collect();
    expected.extend(["where they stopped".to_owned(), "the rays".to_owned()]);
    assert_eq!(labels(&outcome("prism-footprint")), expected);
}

/// The prism with a body (`prism-body`) hashes every second for ten seconds, five after the
/// push and three after the ground changed, then where the walker and the tall prism ended
/// before and after, and the ray.
#[test]
fn the_prism_body_scenario_hashes_each_second_the_ends_and_the_ray() {
    let mut expected: Vec<String> = (0..=18).map(|i| format!("tick {}", i * 60)).collect();
    expected.extend(["where they ended".to_owned(), "the ray".to_owned()]);
    assert_eq!(labels(&outcome("prism-body")), expected);
}

/// The native checkpoints of `convex-hulls`, pinned on 2026-12-07: a wedge and a ramp met at
/// the hulls of their meshes, two walkers stopped at a face of the wedge, a ball rolled off
/// the ramp. `cargo xtask wasm-hash` and CI's `wasm-hash` job compare them with wasm.
const CONVEX_HASHES: [&str; 11] = [
    "13d3fb96162a12f0",
    "2004e38fd5657e04",
    "d86a152d6bad411a",
    "a51b791f12f0528f",
    "385203e4ba1124b7",
    "d468235053a50df5",
    "f148edf5a2fc5d4c",
    "f27eb22da9b1a5b7",
    "a7f3092eb9669a59",
    "c654707b847bbe81",
    "28db7e4946d84660",
];

/// The hulls (`convex-hulls`) hash every second for ten seconds, then where its two walkers
/// stopped, the ball and the three rays, each checked against the faces by the scenario.
#[test]
fn the_convex_scenario_hashes_each_second_the_stops_the_ball_and_the_rays() {
    let o = outcome("convex-hulls");
    let mut labels = labels(&o);
    assert_eq!(
        labels.split_off(11),
        ["where they stopped", "the ball", "the rays"],
        "{labels:?}"
    );
    let expected: Vec<String> = (0..=10).map(|i| format!("tick {}", i * 60)).collect();
    assert_eq!(labels, expected);
    let got: Vec<&str> = o.hashes[..11].iter().map(|(_, h)| h.as_str()).collect();
    assert_eq!(got, CONVEX_HASHES, "golden hash changed");
}

/// The native checkpoints of `trimesh-walls`: an L-shaped wall and an arch met at the
/// triangles of their meshes, three walkers, a ball held by the wall of a second L, two rounds
/// and four rays. `cargo xtask wasm-hash` and CI's `wasm-hash` job compare them with wasm.
/// Pinned from the native run in CI on 2026-12-08 (the draft's `quick-tests`, job 147809578007
/// of run 48159973227), and again from the native run on the build server on 2026-12-21: from
/// the third second the two that walk into the L's walls on their input are held back by the
/// Ruin (`nav.held`; a test that finds other values prints the pins to paste here).
const TRIMESH_HASHES: [&str; 11] = [
    "3a88eb6c9de6bd10",
    "802989a611ac7ada",
    "87683245a73ffb5b",
    "e21f3903a9453c04",
    "98c21d05efa3038f",
    "4adaee7cdcd486ad",
    "979f76fa42d522d1",
    "4f9dc92346a05a75",
    "f890fa742120e475",
    "6f647243db844d88",
    "ce3439b0ef68ddb4",
];

/// The triangles (`trimesh-walls`) hash every second for ten seconds, then where its three
/// walkers stopped, the ball, the rounds and the rays, each checked against the triangles by
/// the scenario.
#[test]
fn the_trimesh_scenario_hashes_each_second_the_stops_the_ball_the_rounds_and_the_rays() {
    let o = outcome("trimesh-walls");
    let mut labels = labels(&o);
    assert_eq!(
        labels.split_off(11),
        ["where they stopped", "the ball", "the rounds", "the rays"],
        "{labels:?}"
    );
    let expected: Vec<String> = (0..=10).map(|i| format!("tick {}", i * 60)).collect();
    assert_eq!(labels, expected);
    let got: Vec<&str> = o.hashes[..11].iter().map(|(_, h)| h.as_str()).collect();
    if got != TRIMESH_HASHES {
        let mut pins = String::new();
        for h in got {
            writeln!(&mut pins, "    \"{h}\",").unwrap();
        }
        panic!("golden hash changed; pins: [\n{pins}]");
    }
}

/// The native checkpoints of `decomposed-crate`: a crate open on top met at the convex parts
/// of its mesh, a ball at rest on its floor, a character stopped a radius from a second,
/// turned crate's wall, and two rays. `cargo xtask wasm-hash` and CI's `wasm-hash` job
/// compare them with wasm. Pinned from the native run in CI on 2026-12-09, with the
/// eigensolver of the body's inertia through libm (`vendor/glamx/GAMECRAFT.md`; before that
/// the native run took glibc's `acos` and gave `97b18f4b99bcbb44` at tick 60 where wasm gave
/// `dd7134108e9b74f9`). A test that finds other values prints the pins to paste here.
const DECOMPOSED_HASHES: [&str; 11] = [
    "4a03d8d7568ec225",
    "dd7134108e9b74f9",
    "b6592766c93e0f76",
    "cdd7c3182ee4880e",
    "e4016c2c6d8c184a",
    "1f89980918059f65",
    "8e943cb4bef01071",
    "989f248c3bf64b7d",
    "6f7e65d3464b5ce9",
    "66352ffa687edfc0",
    "98330a2f76c6c76c",
];

/// The convex parts (`decomposed-crate`) hash every second for ten seconds, then the parts
/// each crate says it has, the ball, where the character stopped and the rays, each checked
/// against the crate by the scenario.
#[test]
fn the_decomposed_scenario_hashes_each_second_the_parts_the_ball_the_stop_and_the_rays() {
    let o = outcome("decomposed-crate");
    let mut labels = labels(&o);
    assert_eq!(
        labels.split_off(12),
        ["the parts", "the ball", "where it stopped", "the rays"],
        "{labels:?}"
    );
    // The parts' corners come second, after tick 0, and say which parts every platform made.
    assert_eq!(labels.remove(1), "the parts' corners", "{labels:?}");
    let expected: Vec<String> = (0..=10).map(|i| format!("tick {}", i * 60)).collect();
    assert_eq!(labels, expected);
    let got: Vec<&str> = o
        .hashes
        .iter()
        .filter(|(label, _)| label.starts_with("tick "))
        .map(|(_, h)| h.as_str())
        .collect();
    if got != DECOMPOSED_HASHES {
        let mut pins = String::new();
        for h in got {
            writeln!(&mut pins, "    \"{h}\",").unwrap();
        }
        panic!("golden hash changed; pins: [\n{pins}]");
    }
}

/// The two teams of four (`ai-teams`) hash every 30 ticks for 50 s, each follower's distance
/// to its leader at tick 150, both teams' overwatch and told members at tick 840, and at the
/// end when each came in contact, each team's first hit and who leads.
#[test]
fn the_ai_teams_scenario_hashes_the_file_the_overwatch_and_the_telling() {
    let outcome = outcome("ai-teams");
    let labels = labels(&outcome);
    let mut expected: Vec<String> = (0..=50).map(|i| format!("tick {}", i * 30)).collect();
    // The distances come after the checkpoint of tick 150; they carry the follower's id.
    let behind: Vec<String> = labels
        .iter()
        .skip(6)
        .take_while(|l| l.ends_with("behind its leader"))
        .map(|l| l.to_string())
        .collect();
    assert_eq!(behind.len(), 6, "{behind:?}: {labels:?}");
    expected.splice(6..6, behind);
    expected.splice(
        35..35,
        [
            "red overwatch at tick 840".to_owned(),
            "red members told by tick 840".to_owned(),
            "blue overwatch at tick 840".to_owned(),
            "blue members told by tick 840".to_owned(),
        ],
    );
    expected.extend([
        "red in contact at tick".to_owned(),
        "red team's first hit tick".to_owned(),
        "red led by at the end".to_owned(),
        "blue in contact at tick".to_owned(),
        "blue team's first hit tick".to_owned(),
        "blue led by at the end".to_owned(),
    ]);
    assert_eq!(labels, expected);
}

/// A team bounds through three rows of cover (`ai-bound-depth`): the hash every 30 ticks for
/// 50 s, then for each soldier the rows it was down behind and the tick it first was down
/// behind the last one, and that no round of a friend hit home.
#[test]
fn the_ai_bound_depth_scenario_hashes_each_bound_and_the_last_row() {
    let mut expected: Vec<String> = (0..=100).map(|i| format!("tick {}", i * 30)).collect();
    for i in 0..4 {
        expected.push(format!("red {i} down behind the rows"));
        expected.push(format!("red {i} behind the last row at tick"));
    }
    expected.push("no round of a friend hit home".to_owned());
    assert_eq!(labels(&outcome("ai-bound-depth")), expected);
}

/// Concealment and a patrol's alertness (`ai-vegetation`) hash every 30 ticks for 15 s; the
/// patrol's mode, shot and pause come after the checkpoint of tick 60, the hider's cover after
/// that of tick 300, the patrol's mode again after that of tick 660, and the blue soldiers'
/// knowledge at the end.
#[test]
fn the_ai_vegetation_scenario_hashes_each_thirty_ticks_the_patrol_the_cover_and_the_knowledge() {
    let mut expected: Vec<String> = (0..=30).map(|i| format!("tick {}", i * 30)).collect();
    expected.splice(
        3..3,
        [
            "patrol mode at tick 60".to_owned(),
            "patrol's shot at tick 60".to_owned(),
            "patrol pause left at tick 60".to_owned(),
        ],
    );
    // After the three labels above, the checkpoint of tick 300 is the 14th entry.
    expected.splice(14..14, ["hider's cover at tick 300".to_owned()]);
    // After four more labels, the checkpoint of tick 660 is the 27th entry.
    expected.splice(27..27, ["patrol mode at tick 660".to_owned()]);
    expected.extend([
        "blue's best knowledge of the hider".to_owned(),
        "the tick blue reacted to the exposed guard".to_owned(),
    ]);
    assert_eq!(labels(&outcome("ai-vegetation")), expected);
}

/// The leaves and the season (`leaves-and-season`): the answers of a line of sight and of a ray
/// through a bush of its species' density, one of its own and an evergreen yew, in leaf, bare
/// and at half; then every 30 ticks of eight seconds in which the leaves fall after four, the
/// guard's state at tick 120 (guard) and at tick 180 (engage), its state and its sight at the
/// end.
#[test]
fn the_leaves_and_season_scenario_hashes_the_answers_the_ticks_and_the_guard() {
    let o = outcome("leaves-and-season");
    let mut expected: Vec<String> = ["in leaf", "bare", "half"]
        .iter()
        .flat_map(|season| {
            [
                format!("{season}: through the dogwoods"),
                format!("{season}: through the yew"),
                format!("{season}: the ray's leaves"),
            ]
        })
        .collect();
    expected.extend((0..=4).map(|i| format!("tick {}", i * 30)));
    expected.push("guard at tick 120".to_owned());
    expected.extend((5..=6).map(|i| format!("tick {}", i * 30)));
    expected.push("guard at tick 180".to_owned());
    expected.extend((7..=16).map(|i| format!("tick {}", i * 30)));
    expected.extend([
        "guard at tick 480".to_owned(),
        "the guard's sight at tick 480".to_owned(),
    ]);
    assert_eq!(labels(&o), expected, "{o:?}");
    // In leaf the character in the bush is hidden; once the leaves are gone the guard engages.
    let at = |label: &str| {
        o.hashes
            .iter()
            .find(|(l, _)| l == label)
            .map(|(_, h)| h.as_str())
            .unwrap_or_default()
    };
    assert_eq!(at("guard at tick 120"), "guard", "{o:?}");
    assert_eq!(at("guard at tick 180"), "engage", "{o:?}");
}

/// The skilled and the unskilled team (`ai-skill`) hash every 10 ticks for ten seconds, what
/// the first guard of each knew at tick 30, the cover the third red guard chose by then, and
/// the tick of each team's first hit (the skilled team hits first, or the scenario stops).
#[test]
fn the_ai_skill_scenario_hashes_each_ten_ticks_knowledge_cover_and_the_first_hits() {
    let mut expected: Vec<String> = (0..=60).map(|i| format!("tick {}", i * 10)).collect();
    // The knowledge and the cover come after the checkpoint of tick 30.
    expected.splice(
        4..4,
        [
            "red's knowledge".to_owned(),
            "blue's knowledge".to_owned(),
            "cover at tick 30".to_owned(),
        ],
    );
    expected.extend([
        "skilled team's first hit tick".to_owned(),
        "unskilled team's first hit tick".to_owned(),
    ]);
    assert_eq!(labels(&outcome("ai-skill")), expected);
}

/// The patrol over the off-mesh links ( `steer-offmesh`) hashes the three paths, the links
/// listed and counted, the order, the state every second for 24 s and the overview at the end.
#[test]
fn the_offmesh_scenario_hashes_the_paths_the_links_and_the_patrol() {
    let mut expected: Vec<String> = [
        "path from the top",
        "path onto the top",
        "the walker's path",
        "links listed",
        "links counted",
        "tick 0",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    expected.push("patrol ordered".to_owned());
    expected.extend((1..=24).map(|i| format!("tick {}", i * 60)));
    expected.push("overview".to_owned());
    assert_eq!(labels(&outcome("steer-offmesh")), expected);
}

/// The two plays with weapons as items hash what they say: the ticks every second, the burst,
/// the reload, each switch (the trigger held through it fires nothing until it is pressed
/// again), and the state at the end; the chambered one the chamber fed and kept over a reload.
#[test]
fn the_kit_scenarios_hash_each_switch_each_press_and_the_chamber() {
    assert_eq!(
        labels(&outcome("weapon-kit")),
        [
            "tick 0",
            "burst fired",
            "tick 60",
            "reload under way",
            "tick 120",
            "reloaded",
            "tick 180",
            "pistol coming up",
            "pistol in hands, the trigger held through it",
            "tick 240",
            "pistol fired",
            "tick 300",
            "tick 360",
            "rifle in hands",
            "tick 420",
            "tick 480",
            "tick 540",
            "tick 600",
            "tick 660",
            "tick 720",
            "tick 780",
            "tick 840",
            "tick 900",
            "tick 960",
            "rifle emptied and reloaded",
            "kit state"
        ]
    );
    assert_eq!(
        labels(&outcome("weapon-kit-chamber")),
        [
            "tick 0",
            "five shots, the chamber fed",
            "tick 60",
            "reload under way",
            "tick 120",
            "reloaded, the chambered round kept",
            "five more shots",
            "tick 180",
            "pistol coming up, the trigger held through it",
            "pistol in hands, nothing fired",
            "tick 240",
            "pistol fired",
            "tick 300",
            "tick 360",
            "rifle in hands, the trigger held through it",
            "tick 420",
            "rifle firing from the press",
            "chambered kit state"
        ]
    );
}

/// The scenarios whose plates are of materials that do not wear, hashed as they were before
/// a plate could wear (2026-12-03, at `d5f0290`): a material without `wear` stops every
/// round the way it did, bit for bit, and the plate wear writes nothing into the state hash
/// of a world that has none. Pinned again on 2026-12-06, with the sway of the sight line
/// (`docs/design/ballistics.md`, *The sway of the sight line*): in the hit-zones play the
/// shooter's rounds are at other places in the air at ticks 180 and 240 (the events are the
/// same thirteen), and in the zeroed-shot play every hit is at another place of its screen
/// (the elevation and `query.aim` are the look's, as they were). Re-pinned 2026-12-07: only
/// the zeroed-shot `query.aim` moved, its answer saying `muzzle_velocity_mps` since the
/// barrel (`decisions.md`, 2026-12-07); every state hash and every hit stands. Re-pinned
/// 2026-12-08: the zeroed-shot play builds its screens on the ground, one at a time while it
/// plays (`docs/design/ballistics.md`, *As checked: the drag*), so its `tick 0` (no screen in
/// the world yet), its four hits (each shot's own, on its screen, the farthest first) and its
/// three state hashes (80 ticks of flight: `tick 140`, `tick 200`, `tick 260`) moved, and its
/// `guard's first hit` is the guard's first hit now, where before the checkpoint held the
/// first hit on the enemy after the shots. Its elevation and `query.aim` stand, no hash of
/// `hit-zones` or `penetration-burst` moved, and no law, drag or step changed. The table
/// while the world plays (`material-live`) is pinned on 2026-12-07, natively: the hash moves
/// with each change of the table and comes back when a material that came goes again.
///
/// Pinned again on 2026-12-07, for the events of the penetration-burst play only: a
/// `ricochet` event says the direction the round took afterwards
/// (`docs/design/effects.md`, *What starts an effect*), so its seventeen events hash to
/// another value (`635219330c480a37`; it was `b4c1074f275aa38d`); the state at ticks 0, 60
/// and 120 hashes as it did. The same holds for the seven events of the `material-live` play,
/// whose last is a bounce (`dc8c960f67843e37`; it was `f70ddfef92381898`), merged from the
/// other branch on 2026-12-08: every state hash of that play stands.
/// Pinned again on 2026-12-23, for the rounds a surface turned: they are turned by a draw of
/// their shooter and shot number, no longer of their id (`docs/decisions.md`). In
/// `penetration-burst` ticks 60 and 120 and the events (the round that skips off the plate now
/// comes down on the ground at tick 60: 18 events, not 17); in `material-live` the hashes with a
/// turned round in flight and the events; in `hit-zones` the events alone (its states stand).
/// Pinned again on 2026-12-25: a character that is down is met where it lies on its side, no
/// longer as if it stood (`docs/decisions.md`). In `zeroed-shot` tick 200 alone: a round of the
/// guard's at the enemy that is down flies on where it stopped at the upright body. In
/// `hit-zones` the events alone, by their order (its states stand): the round at the plate goes
/// before the one that downs its wearer, for after it the plate lies on the ground with him.
#[test]
fn materials_without_wear_hash_as_they_did() {
    let pinned: [(&str, &[&str]); 4] = [
        (
            "hit-zones",
            &[
                "tick 0",
                "f69696edb2be3199",
                "tick 60",
                "bc396bd805ed3a82",
                "tick 120",
                "b8a4440f8fb8b185",
                "tick 180",
                "fe2806ec7012a925",
                "tick 240",
                "06bc7e23724b84ff",
                "13 events",
                "9f9c7f5d4ae5f55e",
                "limbs",
                "11bc027cfafc60d1",
            ],
        ),
        (
            "penetration-burst",
            &[
                "tick 0",
                "d168b697d9be592f",
                "tick 60",
                "ae77d3ab962fe322",
                "tick 120",
                "5c8161e4a15d6e7e",
                "18 events",
                "ca9e60afe1573933",
            ],
        ),
        (
            "zeroed-shot",
            &[
                "tick 0",
                "e5e78b7e6837c3b6",
                "elevation",
                "69659aa12c4cd51b",
                "query.aim",
                "2db393ebd35cc198",
                "hit at 400 m",
                "2e7ae42a0867ec9a",
                "hit at 300 m",
                "856c750bddede42b",
                "hit at 200 m",
                "c1f0e27938f8651e",
                "hit at 100 m",
                "280c7b14d53c7633",
                "tick 140",
                "b38182991f6d0d25",
                "tick 200",
                "485e4f3c4d5f910e",
                "tick 260",
                "e829303242ca1f29",
                "guard's first hit",
                "4ba2a3e6f7e25722",
            ],
        ),
        (
            "material-live",
            &[
                "tick 0",
                "11c5431b71a18432",
                "board through",
                "c97ae15acefda72a",
                "board set",
                "58bc1b4db96df230",
                "board stopped",
                "41a39adc420ae8f8",
                "plate stopped",
                "1d25640322143249",
                "plate set",
                "550fdf79dbd0202d",
                "plate through",
                "d9cf0c00c88727bd",
                "ground hit",
                "390a9750aea84693",
                "ground set",
                "2cabf708778ceedd",
                "ground ricochet",
                "0d8946071abf1ae7",
                "removal refused",
                "6890d422f8428898",
                "wood added",
                "ae6e3bd8236d89b8",
                "wood removed",
                "0d8946071abf1ae7",
                "materials",
                "1b5b4c920a8a0dea",
                "7 events",
                "96e8acd5006fa4fd",
            ],
        ),
    ];
    for (name, pinned) in pinned {
        let o = outcome(name);
        let got: Vec<&str> = o
            .hashes
            .iter()
            .flat_map(|(l, h)| [l.as_str(), h.as_str()])
            .collect();
        assert_eq!(
            got, pinned,
            "{name}: a material without wear hashes as it did"
        );
    }
}

#[test]
fn the_actions_scenario_hashes_each_press_and_the_settings_and_vars_at_the_end() {
    let o = outcome("actions-pressed");
    assert_eq!(o.error, None, "{o:?}");
    let labels: Vec<&str> = o.hashes.iter().map(|(l, _)| l.as_str()).collect();
    for wanted in [
        "tick 0",
        "mode semi",
        "mode auto",
        "zero 300",
        "zero 200",
        "breath steady",
        "tick 60",
        "breath spent",
        "breath recovering",
        "breath back",
        "lamp on",
        "lamp off",
        "radio on",
        "radio off",
        "settings and vars",
    ] {
        assert!(labels.contains(&wanted), "{wanted} is not among {labels:?}");
    }
    // A press is state: the hash after each differs from the one before it.
    let after = |label: &str| {
        o.hashes
            .iter()
            .position(|(l, _)| l == label)
            .and_then(|i| o.hashes.get(i + 1))
            .map(|(_, h)| h.clone())
            .unwrap_or_default()
    };
    let at = |label: &str| {
        o.hashes
            .iter()
            .find(|(l, _)| l == label)
            .map(|(_, h)| h.clone())
            .unwrap_or_default()
    };
    assert_ne!(at("mode semi"), at("tick 0"));
    assert_ne!(at("mode auto"), at("mode semi"));
    assert_ne!(at("lamp on"), at("breath back"));
    assert_ne!(at("radio on"), at("lamp off"));
    assert_ne!(after("radio on"), at("radio on"));
}

/// The native hashes of the rigid-body scene, pinned on 2026-11-29: fourteen bodies thrown
/// onto a noise terrain beside a wall, with the body commands between ticks, through the
/// simulation itself (Rapier 0.36.1 in f64 with `enhanced-determinism`, behind the adapter).
/// They move only when the Rapier version moves (the root `Cargo.toml`) or when the body
/// commands, the colliders or the tick change on purpose: re-pin them then, natively and in
/// CI's `wasm-hash` job.
const BODIES_HASHES: [&str; 11] = [
    "964367a272101e20",
    "730922ede7c0366a",
    "62ddb0d9e5d9ace0",
    "d6084580100a6778",
    "c9423d229d1a2eb2",
    "6890accbcef800f5",
    "84b06f445bfd3094",
    "9773a98d49185dbc",
    "0cebdbf6c6b7e192",
    "2c66bdea9cb935be",
    "8cd0a31253f0c4c8",
];

#[test]
fn the_rigid_body_scene_hashes_are_pinned_and_every_body_came_to_rest() {
    let o = outcome("bodies-600-ticks");
    let mut labels = labels(&o);
    assert_eq!(
        labels.split_off(11),
        ["bodies at the end", "still awake", "problems"],
        "{labels:?}"
    );
    assert_eq!(o.hashes[13].1, "", "nothing went wrong: {:?}", o.hashes[13]);
    let expected: Vec<String> = (0..=10).map(|i| format!("tick {}", i * 60)).collect();
    assert_eq!(labels, expected);
    let got: Vec<&str> = o.hashes[..11].iter().map(|(_, h)| h.as_str()).collect();
    assert_eq!(got, BODIES_HASHES, "golden hash changed");
    // Thrown minus one removed, plus the barrel. How many still roll after ten seconds is
    // part of the hashes the targets compare (spheres and cylinders roll down a slope).
    assert_eq!(o.hashes[11].1, "14", "{:?}", o.hashes[11]);
}

/// Repinned 2026-12-30 for the resting rule (`decisions.md`, a circle resting on a body is
/// not in it): only Walker 4, which pushes the light crate, and that crate differ. Traced
/// tick by tick against the base (`entity.get` after every tick): identical until the tick
/// Walker 4's circle first rests against the crate, where the base's pass after the bodies
/// moved moved it a micron otherwise than the step did; the crate's contacts carry the
/// difference on (19 µm after sixty ticks), and the hashes of tick 180 and 240 with it.
/// Walker 0 boarding its crate, Walker 8 against the heavy one and that crate are the same
/// to the bit, and so are the hashes up to tick 120.
#[test]
fn characters_walk_onto_push_and_stop_against_dynamic_crates() {
    let o = outcome("character-body-lanes");
    let checkpoints: Vec<_> = o
        .hashes
        .iter()
        .map(|(label, hash)| (label.as_str(), hash.as_str()))
        .collect();
    assert_eq!(
        checkpoints,
        [
            ("tick 0", "394bd5ea6fa2383d"),
            ("tick 60", "a929fce07b9bca95"),
            ("tick 120", "941c0ac0f10e86d9"),
            ("tick 180", "6201dba11d2820cb"),
            ("tick 240", "3d87f7e242909c77"),
        ]
    );
}

#[test]
fn the_vault_scenario_hashes_its_presses_its_ticks_and_its_landings() {
    let o = outcome("vault-wall");
    let expected: Vec<String> = ["Scout", "Climber", "Refused"]
        .iter()
        .map(|name| format!("press {name}"))
        .chain((0..8).map(|step| format!("tick {}", 12 + step * 10)))
        .chain(["kinds".to_owned(), "landed".to_owned()])
        .collect();
    assert_eq!(labels(&o), expected);
}

/// The doors (`door-patrol`) hash the door at rest, each swing every ten ticks and as
/// `door.inspect` reads it at each end, the refusal of a locked gate and the event of the try,
/// the refusal of a closing on a character, the orders of a patrol through the locked and the
/// unlocked gate, the patrol every ten ticks, the door it opened, where it arrived and every
/// door at the end.
#[test]
fn the_door_scenario_hashes_its_swings_its_events_its_refusals_and_the_patrol() {
    let o = outcome("door-patrol");
    let expected: Vec<String> = ["Door at rest"]
        .iter()
        .map(|s| (*s).to_owned())
        .chain((0..4).map(|i| format!("open {i} tick {}", 11 + i * 10)))
        .chain(["Door open".to_owned()])
        .chain((0..4).map(|i| format!("close {i} tick {}", 51 + i * 10)))
        .chain([
            "Door closed".to_owned(),
            "refused".to_owned(),
            "locked tried".to_owned(),
        ])
        .chain((0..4).map(|i| format!("gate {i} tick {}", 92 + i * 10)))
        .chain(["Gate open".to_owned(), "blocked".to_owned()])
        .chain((0..4).map(|i| format!("shut {i} tick {}", 133 + i * 10)))
        .chain([
            "Gate closed".to_owned(),
            "locked: round through the door".to_owned(),
            "unlocked: through the gate".to_owned(),
        ])
        .chain((0..30).map(|i| format!("patrol {i} tick {}", 174 + i * 10)))
        .chain([
            "patrol opened".to_owned(),
            "Keeper arrived".to_owned(),
            "doors".to_owned(),
        ])
        .collect();
    assert_eq!(labels(&o), expected);
    // The locked gate is no way on the mesh: the order goes round through the door; the
    // unlocked gate is the way.
    let hash_of = |label: &str| {
        o.hashes
            .iter()
            .find(|(l, _)| l == label)
            .map(|(_, h)| h.as_str())
            .unwrap_or_default()
    };
    assert_ne!(
        hash_of("locked: round through the door"),
        hash_of("unlocked: through the gate")
    );
}

/// The doors that close (`door-close`): the doors at rest; the self-closing door's opening
/// every ten ticks and as `door.inspect` reads it open; every ten ticks until it closed by
/// itself, two seconds and a swing after it stood open (at tick 31 and at 181); the same door
/// held by a character in its sweep when due, and its closing once the character left; the
/// patrol with `close_behind` until the hatch closed behind it; and the key holder's order
/// through the locked gate, unlocked 18 ticks before it stood open. The labels carry the
/// ticks of the events: the closed forms, checked natively; the hashes are the same bits in
/// wasm.
#[test]
fn the_door_close_scenario_hashes_its_closings_its_holds_and_its_key_holder() {
    let o = outcome("door-close");
    let labels = labels(&o);
    let at = |needle: &str| {
        labels
            .iter()
            .copied()
            .find(|l| l.starts_with(needle))
            .unwrap_or_else(|| panic!("no label starts with {needle:?}: {labels:?}"))
    };
    assert_eq!(labels[0], "doors at rest");
    assert_eq!(labels[1], "open 0 tick 11");
    assert_eq!(labels[5], "Door open");
    assert_eq!(labels[6], "self 0 tick 51");
    assert_eq!(labels[20], "self 14 tick 191");
    assert_eq!(
        labels[21], "Door closed by itself at tick 181",
        "open at 31, due at 151, the swing back 30 ticks after"
    );
    assert_eq!(labels[22], "Door closed");
    let held = at("held 0 ");
    // Four swings of ten ticks after the door closed by itself, the opening asked at 191.
    assert_eq!(held, "held 0 tick 241");
    let held_count = labels.iter().filter(|l| l.starts_with("held ")).count();
    assert_eq!(held_count, 12);
    let i = labels.iter().position(|l| *l == "Door held").unwrap();
    assert_eq!(labels[i + 1], "shut 0 tick 361");
    // Held from tick 342 (open at 221, due at 341); Blocker gone at 351; shut 30 ticks after.
    assert_eq!(
        labels[i + 5],
        "Door shut at tick 381",
        "due at 341, the character gone by 351, the swing back from 352"
    );
    assert_eq!(labels[i + 6], "Door shut");
    let behind = at("Hatch opened at ");
    let numbers: Vec<u64> = behind
        .trim_start_matches("Hatch opened at ")
        .split(" and closed behind the patrol at ")
        .map(|n| n.parse().unwrap())
        .collect();
    assert_eq!(numbers.len(), 2);
    // One swing of 30 ticks from the ask; closed once the patrol is through and clear.
    assert!(numbers[1] > numbers[0] + 29, "{behind}");
    assert_eq!(*labels.last().unwrap(), "Gate unlocked");
    let gate = at("Gate unlocked at ");
    let numbers: Vec<u64> = gate
        .trim_start_matches("Gate unlocked at ")
        .split([',', ' '])
        .filter_map(|n| n.parse().ok())
        .collect();
    assert_eq!(numbers.len(), 3, "{gate}");
    // The ask, the unlock and the first turn are one tick; the gate stands open 18 ticks
    // later (open_s 0.3).
    assert_eq!(numbers[1], numbers[0] + 17, "{gate}");
    assert!(numbers[2] > numbers[1], "{gate}");
    assert!(o.hashes.iter().all(|(_, h)| h.len() == 16));
}

#[test]
fn the_hurting_fall_scenario_hashes_its_ticks_its_landings_and_its_health() {
    let o = outcome("hurting-fall");
    assert_eq!(
        labels(&o),
        [
            "tick 0", "tick 60", "tick 120", "tick 180", "landings", "health"
        ]
    );
    assert!(o.hashes.iter().all(|(_, h)| h.len() == 16));
}

/// The `fall-into-water` scenario (`docs/design/falls.md`, *In water*): tick 0 and every
/// second for 5 s, then the landings and where their health and legs ended.
#[test]
fn the_fall_into_water_scenario_hashes_its_ticks_its_landings_and_their_health() {
    let o = outcome("fall-into-water");
    let mut expected: Vec<String> = (0..=5).map(|i| format!("tick {}", i * 60)).collect();
    expected.extend(["landings", "health and legs"].map(String::from));
    assert_eq!(labels(&o), expected);
    assert!(o.hashes.iter().all(|(_, h)| h.len() == 16));
}

/// The `swim-across` scenario (`docs/design/water.md`, *Swimming*): the three ways over the
/// pond, tick 0 and every second for 20 s, and where the two ended.
#[test]
fn the_swim_across_scenario_hashes_its_ways_its_ticks_and_its_end() {
    let o = outcome("swim-across");
    let mut expected: Vec<String> = vec!["ways".to_owned()];
    expected.extend((0..=20).map(|i| format!("tick {}", i * 60)));
    expected.push("ended".to_owned());
    assert_eq!(labels(&o), expected);
    assert!(o.hashes.iter().all(|(_, h)| h.len() == 16));
}

/// The `drowned-float` scenario (`docs/design/water.md`, *Diving and breath*): tick 0 and
/// every second for 20 s, and where the four ended.
#[test]
fn the_drowned_float_scenario_hashes_its_ticks_and_its_end() {
    let o = outcome("drowned-float");
    let mut expected: Vec<String> = (0..=20).map(|i| format!("tick {}", i * 60)).collect();
    expected.push("where they ended".to_owned());
    assert_eq!(labels(&o), expected);
    assert!(o.hashes.iter().all(|(_, h)| h.len() == 16));
}

/// The `centre-of-mass` scenario (`docs/design/physics.md`, *The centre of mass*): tick 0
/// and every second for 4 s, the offsets changed while the world runs, 3 s more, then the
/// bodies as `sim.state` lists them.
#[test]
fn the_centre_of_mass_scenario_hashes_its_ticks_the_change_and_the_bodies() {
    let o = outcome("centre-of-mass");
    let mut expected: Vec<String> = (0..=4).map(|i| format!("tick {}", i * 60)).collect();
    expected.push("the offsets changed".to_owned());
    expected.extend((5..=7).map(|i| format!("tick {}", i * 60)));
    expected.push("the bodies".to_owned());
    assert_eq!(labels(&o), expected);
    assert!(o.hashes.iter().all(|(_, h)| h.len() == 16));
}

/// The native hashes of `ai-low-wall` (`docs/design/ai.md`, *A low wall*), pinned on
/// 2026-12-23: the place on the document, 20 s of the cover cycle every half second, the
/// cycle's stance at each checkpoint, and the cover queries' work. They move when the
/// simulation changes on purpose (`docs/decisions.md`): re-pin them then, natively and in
/// CI's `wasm-hash` job.
const AI_LOW_WALL_HASHES: [&str; 51] = [
    "db4d593ddd73c2df",
    "529a1ddc8ff51a2f",
    "e4b2768105b1de70",
    "9ddfb1057e1742e3",
    "365f9f9bddfe3d94",
    "2b81467a220d2b32",
    "977e14686bf39501",
    "49a627dd2e000843",
    "531acf884978fa46",
    "05654a8dbb896c34",
    "f348d3a22a41def9",
    "b02680cddc78b30d",
    "3d3df8e75bcd1cbb",
    "e677a34aee892b4b",
    "ebf60fe08d3037e5",
    "615ab1a8de34ec20",
    "32bd9427a7d1ac4c",
    "e336acdca7343979",
    "3bd719b7e5b4e9e7",
    "08c66243951a9fec",
    "e5ec0be28593edf8",
    "14ad56344593c399",
    "10987e16dd779a53",
    "8443b2c58c501cd4",
    "ca7eacf41d532309",
    "72f4932031f62e9c",
    "ea17c2cf294d4ce4",
    "73b560ea80dd0b24",
    "caf91d6a7e654830",
    "a5eb4c333ed7137b",
    "5b6407fa61b4c298",
    "93f5b14a676ecc85",
    "6ffdc205319c36a3",
    "6ea9d4ef3c46b098",
    "b9e372637a1df572",
    "82b60b8781a7aa0e",
    "89b25a456e36d13d",
    "5749bbc0a36691f0",
    "3b7798bebfa0a5f8",
    "aa70494df3117a8e",
    "6facb3252461a2fb",
    "f039e23d352a32c2",
    "98f6a1edffbc63d4",
    "dd8901995e987aa5",
    "9bb647d328193d84",
    "9bbd38d3281f42b5",
    "9bbd38d3281f42b5",
    "529a1cdc8ff5187c",
    "9bbd32d3281f3883",
    "8c6a5a0b162ee1f2",
    "bc4b28d40225e1a2",
];

/// The native hashes of `ai-relief-bound` (`docs/design/ai.md`, *Teams*), pinned on
/// 2026-12-23: 150 s of a bound over three crests every half second, the folds of every
/// soldier, and the cover queries' work. They move when the simulation changes on purpose
/// (`docs/decisions.md`): re-pin them then, natively and in CI's `wasm-hash` job.
const AI_RELIEF_BOUND_HASHES: [&str; 314] = [
    "61b9c7c304a03df9",
    "f8920ed63cdcf1b9",
    "0cedb9dba36b0056",
    "ef7c93db3c6e4693",
    "961cc07e947b329d",
    "13d546349ed578aa",
    "ade71f006c5e6ca5",
    "f5b4653b59049018",
    "42ec1c79ca5391c3",
    "5e001879d857f53a",
    "41b4e38d07b19a18",
    "1ea12dabc4d211a9",
    "41d86eea23cf86e1",
    "e2fce46e882f82a4",
    "c298489e90a8363f",
    "c82c949de996435c",
    "efb1613e712ebc89",
    "21ca4af1a1dd7fdf",
    "53139ee7c87f4b48",
    "813aaaf967d8e833",
    "9719851aa7c630df",
    "3795bdb1519d646c",
    "5e5982a738094959",
    "1fbb857d2c5d717a",
    "6e4eb68afbc3a1c5",
    "68ce8ad0171b0a76",
    "2b8074851d952aec",
    "17acda38bdc42601",
    "91e480c37d9644a1",
    "e1d859565acea4a8",
    "67d5f7801cd1e56d",
    "cda524fc68b3e3fa",
    "3a6b1e819f1c9054",
    "5c1573f15f5b684f",
    "1d4ecc8419325c6b",
    "60eb37712f014924",
    "00bbcaa6b216b0de",
    "8d221639761a4c7e",
    "6b75109247cdfcf5",
    "390d6757d1009117",
    "ffb054279e7847fe",
    "1383ee972495fd85",
    "fbcbbcad5a3130ad",
    "ed2d9e6edc4bceba",
    "c418c6d37148d037",
    "eb170554a8af24d8",
    "150b9d7b57b8878c",
    "6ca142b869fbf143",
    "bc8ea64175ebdc3d",
    "479471b8f20839f4",
    "138535ebebb2121b",
    "e24287e7efad6326",
    "1452279ee6c9cb46",
    "882a9b4d35753f3b",
    "3ba0ccc0e16e01db",
    "c2978d97bdc778a8",
    "10445c78eb81d010",
    "470ead6e2effe709",
    "8e5cbe6fa6990b92",
    "25d1ac9dbe258a8a",
    "803b5e32908cd972",
    "710a3598e54ff2c1",
    "84ceaabc70cc0a56",
    "e3dc6f3b1080427f",
    "91935a87a7a1c637",
    "92c2bdb6279c0248",
    "50db3551580cefe7",
    "1b7006f27825dcca",
    "23af4754c5f25c85",
    "848111e426458957",
    "51af66eda134728d",
    "f519704f43a95347",
    "c87e5198278e2ca6",
    "6ae2fd37f20aa11d",
    "751cafac4776427e",
    "ac3cfca36944852d",
    "4294337e393f277f",
    "469a7010410a09a1",
    "860a7746837aa32c",
    "5ba7e7b9f794a2af",
    "552b9e4ba45a6250",
    "81a17f1b3f89b772",
    "f61c7d2fa65b5e66",
    "bed13400e3f42f97",
    "23d39704caa8394f",
    "168b0780dfc7d60b",
    "67b9014b8ca757df",
    "afbd904c584b5bec",
    "e40a6ea51a40efef",
    "0aefed53bc85a40f",
    "937de771f7874534",
    "ea4f6f5e3804c00c",
    "822ef78e82758b41",
    "957f281dbdbe5712",
    "ad2dfd98d838716a",
    "4bd00c119e7bc5b0",
    "019f51cb4f3cd5a2",
    "133af352b37dd47f",
    "12044f34b0e17200",
    "76549c9fcf2994d0",
    "f15021047454493f",
    "68d92bb3d2c35cfa",
    "02bd4027b8974a01",
    "cf2408f734f457df",
    "00ded3fa29d87484",
    "0060aa7f7f0aa291",
    "23b4f92c304b10d6",
    "31bb29f4318c7627",
    "5ac056c18e9bd257",
    "961d97578440668d",
    "ccd08db9c52cfe3f",
    "b18992d83d3e3b48",
    "5e97d49b9a99520a",
    "53d49f7d4706dcc0",
    "8b8108bafca69cca",
    "88ea839c13aa7293",
    "e02885b780732ef4",
    "a7615c72a83fc316",
    "027a070c04a34e5e",
    "d92d015e9b5dff94",
    "8f9c5ef42a517c70",
    "80f012fe5cde1701",
    "60b4a17338d127fe",
    "4a5babac999a85e3",
    "01aedbf491dd4122",
    "3b117eca0ef02fcd",
    "27f670d14f295a60",
    "698b19a57c1fc64c",
    "9d8fec31749267ab",
    "4dd33e5bf54e6ad3",
    "eb391290ec15f7e5",
    "80eeca77414214fa",
    "fb5f4ad733565a59",
    "65133b51c81399ab",
    "0655bd5524f7c95a",
    "06e8eb2376429493",
    "5661811824062df4",
    "a73e99a205523eb9",
    "17f62559e7b7a1ac",
    "14ebc098d38409b0",
    "a28b5ff6943498e5",
    "cf0d77c861669ae0",
    "ce3f86a6c0663d5a",
    "4ab09566f332bdcc",
    "ad56a8bda52a5b90",
    "046d173d8500d0d6",
    "7080861aaa7b60a7",
    "5485b8a1b2128474",
    "d427b66b904abf77",
    "a78895f8d5f82528",
    "d7163865649ba85d",
    "4b21a7fc6b440dfd",
    "d5ec611dfe626ebc",
    "92f40ed2c2791833",
    "88e7393a5e3f231c",
    "d91045d38bc38c1c",
    "8e1f4cdcd3611d9c",
    "5d97e821d78fff47",
    "ef642072df777e9e",
    "3bc10ccb4a152e4f",
    "f1e0f57b41c73358",
    "167db5c95633d1c8",
    "7ff7366ea318debb",
    "5ce791e62c004c29",
    "f5ef8be7468393a3",
    "eea2f5a452e379af",
    "2a6b6ea129335dde",
    "035823e03432b918",
    "4ed9894c16e229a9",
    "3657c0b9a58dd2de",
    "22fbbd3e5c26b04e",
    "4a2d0e948084792c",
    "0309fc0f5eef7a09",
    "d61285a2322a4f9d",
    "fb0724a2c9385f09",
    "3f25c05e29291ec9",
    "04b76ac394e4659b",
    "bbebfe4adf67e99c",
    "3fb0469622654f19",
    "20fa7cd6f79496e3",
    "80c0667d119c8ead",
    "b7359616a23fc8a7",
    "a806de7ee435e281",
    "588cb324538eea4f",
    "f5962708d7a1d243",
    "6decc1b097a8f720",
    "c04b86a6e10abea9",
    "8d1469034c7229d0",
    "d6755536b7ad57a7",
    "f2ac4fe51d3628ea",
    "40865897ba822d91",
    "affae59ef4d04138",
    "9af1f04e482966f1",
    "95a1d64020dc5171",
    "35dcafb40a07e747",
    "9acf5af5a71faac3",
    "837d94f195333cc1",
    "27d253e2bfce6a45",
    "c898467068ae74e8",
    "35be5d2cef14c00a",
    "d4336af1289837cf",
    "f9509e7cc5cc536d",
    "725149c8abf409c5",
    "2833eb7a8de926fd",
    "cd2f2e24baaec8b6",
    "f1e1bd80149310a7",
    "e1eea941cfc59d29",
    "08166f7f2d315de4",
    "248a8e2f43683e82",
    "4e7cd073b1c4d35d",
    "4dc3c7f1ca9e0656",
    "ec8f499a1631e686",
    "1b5442c4daa6ab55",
    "c6fb6f363258a5a1",
    "32ad91fbbe014514",
    "f77504738b8ab1e2",
    "292d72cd8681c2c1",
    "6cc02d9679719829",
    "f4b33b6e32e1e739",
    "2f33440f79a51a24",
    "d4bd2ad318df145f",
    "bc4b97e66b5bbbe5",
    "917ed5af011528c8",
    "9c8891786d464ffe",
    "c7fcc8bc0db027cb",
    "d6f3ed5e94266ba3",
    "91e3e824d879961d",
    "9cd7e16d6d221864",
    "89887036580e8df2",
    "519ef94691d83ee4",
    "bf6e7e2bd50cc977",
    "674606fa89307428",
    "1c7684725ae95336",
    "ad9eb07b4ce1a6f8",
    "3296561794748c19",
    "3e8b6bcb104510dc",
    "e26bd807a4ad619a",
    "48607273804420ab",
    "323a704215ff6f0a",
    "2e1ddbf2c69ba589",
    "436769268660b799",
    "97504fda9d956a9f",
    "48c1ca09ca1bf94b",
    "99a6a40f95edfd6a",
    "1353f2e180b74446",
    "6d7d51953a55932b",
    "245e15aa93296b8a",
    "ded854bedf424865",
    "f754d8513e9e6783",
    "1465c1eb21c238b4",
    "e29805d332389d1a",
    "9742f8f38a2674eb",
    "d97085757f70cda8",
    "76f07cb9ec35fef9",
    "dd384ade120cbbdb",
    "27a551560c44d3f6",
    "e30d5c7317ff3def",
    "81c36a2b822d78cc",
    "266de28d12a6cbd9",
    "edb6ccbc7b6b5f99",
    "efa3066f06b21e3a",
    "b5443f6590fab325",
    "f9a74049073a549e",
    "1c4ba13dd25ca7e2",
    "6b1606e85d26dc5f",
    "1ecfdaaaff48330e",
    "9622107b3ab1447d",
    "5f2fab5f9e4457bf",
    "9648ed9c181a701d",
    "151c9a58d27008aa",
    "7c965bd1853c47a7",
    "ca39550dface11ec",
    "5890985a1983615d",
    "795ce1e2ff3d150c",
    "a5e2ab619c1be489",
    "fdc1c4e49595fabd",
    "bc6dd7dc93ec62e1",
    "1aa166e49d998db3",
    "22ad6a4a4198e6dc",
    "946fcf7c3862f698",
    "d8f42e69d96f74e5",
    "e949f006f8cd3889",
    "bc968826c6180aef",
    "8c94fa8f1aeb344e",
    "d42e3f456c6ce7b4",
    "7d778f255de8fd65",
    "095138cd63fd9f14",
    "957e21da68d9c290",
    "9149d11a87d638b0",
    "99a093d1b6a4b07a",
    "17c0061711b9a7ef",
    "b72f334a254b6299",
    "75d501fb618e43f2",
    "1c42b935c740fe6b",
    "d854e0553881e939",
    "56e95312ad699193",
    "7f072713990d1824",
    "49fcfdbff11e0e48",
    "ce2939d8a719e118",
    "80925ee16e8964c3",
    "7fa744a0aee2fd5a",
    "37410ac5eededfb2",
    "7b0bc3e0dea9ee27",
    "37410ac5eededfb2",
    "3c1978f93e817631",
    "37410ac5eededfb2",
    "7b0bc3e0dea9ee27",
    "37410ac5eededfb2",
    "570067f94e00ac3f",
    "529a24dc8ff52614",
    "529a1cdc8ff5187c",
    "ca0251c1ce08e1f7",
    "0cdcc289ae2be31c",
    "e06e8d0228524c79",
];

/// The native hashes of `ai-report` (`docs/design/ai.md`, *Telling the others*), pinned on
/// 2026-12-11. They move when the simulation or the words change on purpose
/// (`docs/decisions.md`): re-pin them then, natively and in CI's `wasm-hash` job.
const AI_REPORT_HASHES: [&str; 18] = [
    "74daa5339ba2a755",
    "a8a5791d5ab922a6",
    "7d4f47c5e9856f26",
    "a8c89f0e7d16ff2f",
    "60d087c93c7a0d85",
    "e28d90bb4b794225",
    "78c02711f64c286a",
    "9a602c987d09bca0",
    "9bf91f90d128a01e",
    "14913e9d1a08e36b",
    "700236ca9c25a402",
    "de0084c3c2f4b93e",
    "de0084c3c2f4b93e",
    "4d32f12573100c5b",
    "4d32f12573100c5b",
    "529a1edc8ff51be2",
    "1d95001f8062509b",
    "d3d979fef049cb41",
];

/// A guard behind a low wall (`ai-low-wall`): the place on the document and the crouched
/// places, the hash every 30 ticks for 20 s, then the guard's stance at every checkpoint, the
/// checkpoint it had the wall by, the half-seconds down and hidden, up at its peek and on its
/// way, its rounds that reached its enemy, and the cover queries' rays and weighs.
#[test]
fn the_ai_low_wall_scenario_hashes_the_place_the_cycle_and_the_cover_work() {
    let o = outcome("ai-low-wall");
    let mut expected: Vec<String> = [
        "the low wall's place on the document",
        "the crouched places on the document",
    ]
    .iter()
    .map(|label| (*label).to_owned())
    .collect();
    expected.extend((0..=40).map(|i| format!("tick {}", i * 30)));
    expected.extend(
        [
            "the guard's stance every half second",
            "the guard has the wall by tick",
            "the half-seconds down and hidden behind the wall",
            "the half-seconds up at its peek and seen",
            "the half-seconds on its way",
            "the guard's rounds that reached its blue",
            "the cover queries' rays",
            "the places they weighed",
        ]
        .iter()
        .map(|label| (*label).to_owned()),
    );
    assert_eq!(labels(&o), expected);
    let got: Vec<&str> = o.hashes.iter().map(|(_, h)| h.as_str()).collect();
    assert_eq!(got, AI_LOW_WALL_HASHES, "golden hash changed: {o:?}");
}

/// A team bounds along the relief (`ai-relief-bound`): the hash every 30 ticks for 150 s,
/// then for every soldier the folds it was down behind and the checkpoint it was down behind
/// the last one by, the steps of the bound, that nobody was seen at its cover and that no
/// round of a friend hit home, and the cover queries' rays and weighs.
#[test]
fn the_ai_relief_bound_scenario_hashes_the_folds_the_steps_and_the_cover_work() {
    let o = outcome("ai-relief-bound");
    let mut expected: Vec<String> = (0..=300).map(|i| format!("tick {}", i * 30)).collect();
    for i in 0..4 {
        expected.push(format!("red {i} down behind the folds"));
        expected.push(format!("red {i} behind the last fold by tick"));
    }
    expected.extend(
        [
            "the bounds' steps",
            "the times a soldier was seen at its cover",
            "no round of a friend hit home",
            "the cover queries' rays",
            "the places they weighed",
        ]
        .iter()
        .map(|label| (*label).to_owned()),
    );
    assert_eq!(labels(&o), expected);
    let got: Vec<&str> = o.hashes.iter().map(|(_, h)| h.as_str()).collect();
    assert_eq!(got, AI_RELIEF_BOUND_HASHES, "golden hash changed: {o:?}");
}

/// A report in words (`ai-report`): the hash at ticks 0 to 3, the first report and its
/// words, ticks 4 to 6, the second report and its words, the reports and the radio's notices
/// in Flemish and in English, the trigger's count, and ticks 30 and 60. The reports' labels
/// name the tick each came at.
#[test]
fn the_ai_report_scenario_hashes_the_reports_their_words_and_the_notices() {
    let o = outcome("ai-report");
    let got: Vec<&str> = o.hashes.iter().map(|(_, h)| h.as_str()).collect();
    assert_eq!(got, AI_REPORT_HASHES, "golden hash changed: {o:?}");
    // The reports' labels name the ticks they came at: the second and the fifth.
    assert_eq!(labels(&o)[4], "the report at tick 2");
    assert_eq!(labels(&o)[9], "the second report at tick 5");
    let mut expected: Vec<String> = (0..=3).map(|i| format!("tick {i}")).collect();
    expected.extend(
        [
            "the report at tick 2",
            "the report's words in English",
            "tick 4",
            "tick 5",
            "tick 6",
            "the second report at tick 5",
            "the second report's words in English",
            "the reports in Flemish",
            "the radio's notices in Flemish",
            "the reports in English",
            "the radio's notices in English",
            "the trigger's count",
            "tick 30",
            "tick 60",
        ]
        .iter()
        .map(|label| (*label).to_owned()),
    );
    assert_eq!(labels(&o), expected);
}

#[test]
fn the_physics_scene_records_a_hash_every_60_ticks() {
    let o = outcome("physics-600-ticks");
    let expected: Vec<String> = (0..=10).map(|i| format!("tick {}", i * 60)).collect();
    assert_eq!(labels(&o), expected);
}

/// The native hashes of the physics scene, pinned on 2026-11-28: 200 rigid bodies through the
/// simulation's physics adapter (Rapier 0.36.1 in f64 with `enhanced-determinism`). The bodies
/// this scenario steps are the spike's, bit for bit: with the spike's own hash computed over
/// them, all 11 checkpoints equal its recorded runs of that day, native x86_64 and wasm32 in
/// Node. These hashes move only when the Rapier version moves (the root `Cargo.toml`):
/// re-pin them then, natively and in CI's `wasm-hash` job.
const PHYSICS_HASHES: [&str; 11] = [
    "1a7bbf77ed174692",
    "4e79525ddce4fca3",
    "4380217e2a17979a",
    "ceea97f7d8e40479",
    "07a7a506449976c7",
    "215c7b74243c4cc6",
    "e8c9642ffe89b057",
    "9a9f598d3cd5213d",
    "d4037a636137ac4e",
    "f091b8365ca62c42",
    "c5f5937c730be850",
];

#[test]
fn the_physics_scene_hashes_are_pinned() {
    let o = outcome("physics-600-ticks");
    let got: Vec<&str> = o.hashes.iter().map(|(_, h)| h.as_str()).collect();
    assert_eq!(got, PHYSICS_HASHES, "golden hash changed");
}

/// The native hashes of the pile of the budget (`physics-pile`: 1,000 rigid bodies through the
/// simulation on flat ground, five seconds, every second a checkpoint), pinned on 2026-12-04
/// with Rapier 0.36.1. Each label after the first carries the work of its tick, so the targets
/// compare the counts too. They move when the Rapier version moves, or when the physics of a
/// body changes on purpose (`docs/decisions.md`): re-pin them then, natively and in CI's
/// `wasm-hash` job.
const PILE_HASHES: [&str; 6] = [
    "c4a6b87a1a561ea4",
    "1c024f392928b890",
    "7d7c9a833fe5c14f",
    "c02bc80eaab6a7a2",
    "05ce415386aade74",
    "723980cd87ad63b3",
];

#[test]
fn the_pile_scenario_hashes_are_pinned_and_the_pile_slept_within_five_seconds() {
    let o = outcome("physics-pile");
    assert_eq!(o.hashes.len(), 6, "{o:?}");
    assert_eq!(o.hashes[0].0, "tick 0");
    // After its first second every box is still awake: nothing sleeps before half a second
    // under what it moved.
    assert!(
        o.hashes[1].0.starts_with("tick 60: 1000 awake, 0 asleep, "),
        "{:?}",
        o.hashes[1].0
    );
    // By the fifth the pile has landed, settled and gone to sleep.
    assert!(
        o.hashes[5]
            .0
            .starts_with("tick 300: 0 awake, 1000 asleep, "),
        "{:?}",
        o.hashes[5].0
    );
    let got: Vec<&str> = o.hashes.iter().map(|(_, h)| h.as_str()).collect();
    assert_eq!(got, PILE_HASHES, "golden hash changed: {o:?}");
}

#[test]
fn the_zeroed_shot_scenario_hashes_its_elevation_its_hits_and_its_ticks() {
    let o = outcome("zeroed-shot");
    assert_eq!(
        labels(&o),
        [
            "tick 0",
            "elevation",
            "query.aim",
            // The farthest screen first: a level look always flies the same path.
            "hit at 400 m",
            "hit at 300 m",
            "hit at 200 m",
            "hit at 100 m",
            // 80 ticks after the start: the four shots flew to their screens first (34, 24,
            // 15 and 7).
            "tick 140",
            "tick 200",
            "tick 260",
            "guard's first hit",
        ]
    );
    assert!(o.hashes.iter().all(|(_, h)| h.len() == 16));
}

/// The native hashes of the expressions scenario, pinned on 2026-11-29: the facade's
/// transcendental functions through `gamecraft_math::Portable` (libm), the host functions
/// over the running world, and the error of a bad expression with its place. They move only
/// when a function of the facade, the world's numbers or Rhai's messages change: re-pin them
/// then, natively and in CI's `wasm-hash` job. From tick 540 on they were pinned again on
/// 2026-12-06: the round the design's example fires at the target (tick 480) leaves along a
/// sight line that wanders and hits at another place, so the target's wounds are another
/// state (`docs/design/ballistics.md`, *The sway of the sight line*); the walk before it, the
/// rule it tripped and the hit the trigger was warned with are as they were.
const EXPR_HASHES: [&str; 23] = [
    "08422aeb23d2c257", // check hard
    "6733471b2bc2ecd1", // check angles
    "191ae216a42ba094", // check logs
    "5e1bce942a8123e9", // check whole
    "a18f4127d0d77c0f", // check mixed
    "6ea35d547a794bef", // check host
    "9e88c271b26c3af9", // check bad
    "81bda7d872bae675", // tick 0
    "d212d624f0079d6f", // broken's error
    "085688d67b0bfd41", // probes
    "a9d179096be1cfa6", // tick 60
    "dd56fab3a4c8e105", // tick 120
    "0b5f255f2167f001", // tick 180
    "f0c5990f4e5f1929", // tick 240
    "90ce16b2384642f0", // tick 300
    "da45fdabfe9962d3", // tick 360
    "edc8fb69a7365511", // tick 420
    "ece021408caf92a9", // tick 480
    "36bdd7eb2f6c86d7", // entered
    "c3bdfb28b39764c7", // tick 540
    "f9ab7d77f7cdb4c3", // tick 600
    "1797badf3f23ccfc", // warned
    "3ae72cd7c7395789", // vars and messages
];

#[test]
fn the_expressions_scenario_hashes_its_probes_rules_and_errors() {
    let o = outcome("expressions");
    assert_eq!(
        labels(&o),
        [
            "check hard",
            "check angles",
            "check logs",
            "check whole",
            "check mixed",
            "check host",
            "check bad",
            "tick 0",
            "broken's error",
            "probes",
            "tick 60",
            "tick 120",
            "tick 180",
            "tick 240",
            "tick 300",
            "tick 360",
            "tick 420",
            "tick 480",
            "entered",
            "tick 540",
            "tick 600",
            "warned",
            "vars and messages",
        ]
    );
    let got: Vec<&str> = o.hashes.iter().map(|(_, h)| h.as_str()).collect();
    assert_eq!(got, EXPR_HASHES, "golden hash changed");
}

#[test]
fn the_example_play_records_a_hash_every_60_ticks() {
    let o = outcome("example-600-ticks");
    let expected: Vec<String> = (0..=10).map(|i| format!("tick {}", i * 60)).collect();
    assert_eq!(labels(&o), expected);
}

#[test]
fn the_lantern_playthrough_is_won_and_hashed_every_second() {
    let o = outcome("lantern-playthrough");
    // 125 s at 60 ticks per second, a hash every 60 ticks from tick 0, plus the outcome.
    assert_eq!(o.hashes.len(), 125 + 1 + 1, "{:?}", labels(&o));
    assert_eq!(o.hashes[1].0, "tick 60");
    assert_eq!(o.hashes[125].0, "tick 7500");
    let (label, won) = o.hashes.last().unwrap();
    assert_eq!(label, "objective light-all");
    assert_eq!(won, "done");
}

#[test]
fn the_skirmish_playthrough_is_won() {
    let o = outcome("skirmish-playthrough");
    assert_eq!(o.hashes.len(), 60 + 1 + 1, "{:?}", labels(&o));
    let (label, won) = o.hashes.last().unwrap();
    assert_eq!(label, "objective clear");
    assert_eq!(won, "done");
}

/// The state hash after the Tumble playthrough and 30 s in all, as the CLI test of the
/// example pins it (`apps/gamecraft-cli/tests/tumble.rs`): both hosts step the same world.
const TUMBLE_END_HASH: &str = "bd4d9db471420654";

#[test]
fn the_tumble_playthrough_is_won() {
    let o = outcome("tumble-playthrough");
    assert_eq!(o.hashes.len(), 30 + 1 + 1, "{:?}", labels(&o));
    assert_eq!(o.hashes[30].0, "tick 1800");
    assert_eq!(o.hashes[30].1, TUMBLE_END_HASH, "golden hash changed");
    let (label, won) = o.hashes.last().unwrap();
    assert_eq!(label, "objective clear");
    assert_eq!(won, "done");
}

/// The state hash after the Kindle Isle round (Senne's middle brazier, Liese's three) and 24 s in
/// all, as the CLI test of the example pins it (`apps/gamecraft-cli/tests/kindle_isle.rs`), and
/// its two peers over the relay with it: both hosts step the same world. It moved on
/// 2026-12-20, from `b669103ba0c9cfae`, when the lantern prefab said it is carried in one hand
/// (a word of the document, which the hash is taken over; the round is the same tick for tick).
const KINDLE_ISLE_END_HASH: &str = "ffc5f1ef97436f5b";

#[test]
fn the_kindle_isle_round_is_won() {
    let o = outcome("kindle-isle-round");
    assert_eq!(o.hashes.len(), 24 + 1 + 1, "{:?}", labels(&o));
    assert_eq!(o.hashes[24].0, "tick 1440");
    assert_eq!(o.hashes[24].1, KINDLE_ISLE_END_HASH, "golden hash changed");
    let (label, won) = o.hashes.last().unwrap();
    assert_eq!(label, "objective match");
    assert_eq!(won, "done");
}

/// The state hash after the person's Tumble playthrough (two balls taken and thrown) and
/// 30 s in all, as the CLI test of the example pins it. Re-pinned on 2026-12-19
/// (`24f3d7e1fc62b76e` before): a held body hangs where the arms hold it
/// (`gamecraft_sim::HOLD_AHEAD_M` 0.25 to 0.10 m, and ahead by its reach towards the
/// character instead of its bounding radius; `design/characters.md`, *Carrying a body*), so
/// the throws leave from another point. The item-tumble scenario lets items go at arm's
/// length as before (`LET_GO_AHEAD_M`), and its pins did not move.
const TUMBLE_PERSON_END_HASH: &str = "1af3104fe5794b3f";

#[test]
fn the_tumble_person_playthrough_is_won() {
    let o = outcome("tumble-person");
    assert_eq!(o.hashes.len(), 30 + 1 + 1, "{:?}", labels(&o));
    assert_eq!(o.hashes[30].0, "tick 1800");
    assert_eq!(
        o.hashes[30].1, TUMBLE_PERSON_END_HASH,
        "golden hash changed"
    );
    let (label, won) = o.hashes.last().unwrap();
    assert_eq!(label, "objective clear");
    assert_eq!(won, "done");
}

/// The state hash after the Skyllop playthrough and 35 s in all, as the CLI test of the
/// example pins it (`apps/gamecraft-cli/tests/prototypes.rs`): both hosts step the same world.
const SKYLLOP_END_HASH: &str = "01c5e01a243f0687";

#[test]
fn the_skyllop_playthrough_is_won() {
    let o = outcome("skyllop-playthrough");
    assert_eq!(o.hashes.len(), 35 + 1 + 1, "{:?}", labels(&o));
    assert_eq!(o.hashes[35].0, "tick 2100");
    assert_eq!(o.hashes[35].1, SKYLLOP_END_HASH, "golden hash changed");
    let (label, won) = o.hashes.last().unwrap();
    assert_eq!(label, "objective run");
    assert_eq!(won, "done");
}

/// The state hashes after the two Burrow Keeper plays, as the CLI test of the example pins
/// them (`apps/gamecraft-cli/tests/prototypes.rs`): both hosts step the same world. The
/// play moves when a worker held by one that stands says so and is got round it
/// (`design/navigation.md`, *Held back by what the mesh does not know*; last 2026-12-06).
const BURROW_KEEPER_END_HASH: &str = "a1436b7b88982d48";
const BURROW_KEEPER_LOST_HASH: &str = "30b32beefffbc56d";

#[test]
fn the_burrow_keeper_playthrough_is_won() {
    let o = outcome("burrow-keeper-playthrough");
    assert_eq!(o.hashes.len(), 160 + 1 + 1, "{:?}", labels(&o));
    assert_eq!(o.hashes[160].0, "tick 9600");
    assert_eq!(
        o.hashes[160].1, BURROW_KEEPER_END_HASH,
        "golden hash changed"
    );
    let (label, won) = o.hashes.last().unwrap();
    assert_eq!(label, "objective year");
    assert_eq!(won, "done");
}

#[test]
fn the_burrow_keeper_colony_left_alone_is_lost() {
    let o = outcome("burrow-keeper-lost");
    assert_eq!(o.hashes.len(), 165 + 1 + 1, "{:?}", labels(&o));
    assert_eq!(o.hashes[165].0, "tick 9900");
    assert_eq!(
        o.hashes[165].1, BURROW_KEEPER_LOST_HASH,
        "golden hash changed"
    );
    let (label, lost) = o.hashes.last().unwrap();
    assert_eq!(label, "objective year");
    assert_eq!(lost, "failed");
}

/// The state hash after the Lamplighter Drift playthrough and 40 s in all, as the CLI test of
/// the example pins it (`apps/gamecraft-cli/tests/prototypes.rs`): both hosts step the same
/// world, scripts and all.
const LAMPLIGHTER_END_HASH: &str = "63e5856c6a225f37";

#[test]
fn the_lamplighter_playthrough_is_won() {
    let o = outcome("lamplighter-playthrough");
    assert_eq!(o.hashes.len(), 40 + 1 + 1, "{:?}", labels(&o));
    assert_eq!(o.hashes[40].0, "tick 2400");
    assert_eq!(o.hashes[40].1, LAMPLIGHTER_END_HASH, "golden hash changed");
    let (label, won) = o.hashes.last().unwrap();
    assert_eq!(label, "objective light");
    assert_eq!(won, "done");
}

/// The state hash after the script that crashes the glider three times and 40 s in all, as the
/// CLI test of the example pins it (`apps/gamecraft-cli/tests/prototypes.rs`).
const LAMPLIGHTER_CRASHED_HASH: &str = "c3dfbce453dab9cc";

#[test]
fn the_lamplighter_crash_script_loses() {
    let o = outcome("lamplighter-crash");
    assert_eq!(o.hashes.len(), 40 + 1 + 1, "{:?}", labels(&o));
    assert_eq!(o.hashes[40].0, "tick 2400");
    assert_eq!(
        o.hashes[40].1, LAMPLIGHTER_CRASHED_HASH,
        "golden hash changed"
    );
    let (label, lost) = o.hashes.last().unwrap();
    assert_eq!(label, "objective light");
    assert_eq!(lost, "failed");
}

/// The state hash after the Ridgeback Run playthrough (94.0 s) and 97 s in all, as the CLI test
/// of the example pins it (`apps/gamecraft-cli/tests/prototypes.rs`): both hosts step the same
/// world, the same 923 inputs, the scripts and the seconds after them.
/// Re-pinned 2026-12-23, first moved where a brake brings a vehicle to a stand or holds one
/// there: a braked tyre holds its place (`docs/design/vehicle-dynamics.md`). What it does at
/// speed is as before, to the bit.
/// Re-pinned 2026-12-25: its trees are of sixteen seeds a species (`entity.scatter`'s
/// `variants`), and a plant's seed is hashed; the run is the same to the bit but for the seeds.
const RIDGEBACK_END_HASH: &str = "020705993ae48b08";
/// After the script that puts the car on its roof, which runs to 14 s (the CLI test plays it
/// to 13 s and the script's own steps go on to tick 840).
/// Re-pinned 2026-12-25: its trees are of sixteen seeds a species (`entity.scatter`'s
/// `variants`), and a plant's seed is hashed; the run is the same to the bit but for the seeds.
const RIDGEBACK_ROOFED_HASH: &str = "c593c760918cfbdc";

#[test]
fn the_ridgeback_run_playthrough_is_won() {
    let o = outcome("ridgeback-run-playthrough");
    assert_eq!(o.hashes.len(), 97 + 1 + 1, "{:?}", labels(&o));
    assert_eq!(o.hashes[97].0, "tick 5820");
    assert_eq!(o.hashes[97].1, RIDGEBACK_END_HASH, "golden hash changed");
    let (label, won) = o.hashes.last().unwrap();
    assert_eq!(label, "objective course");
    assert_eq!(won, "done");
}

#[test]
fn the_ridgeback_run_roofed_script_loses() {
    let o = outcome("ridgeback-run-roofed");
    assert_eq!(o.hashes.len(), 14 + 1 + 1, "{:?}", labels(&o));
    assert_eq!(o.hashes[14].0, "tick 840");
    assert_eq!(o.hashes[14].1, RIDGEBACK_ROOFED_HASH, "golden hash changed");
    let (label, lost) = o.hashes.last().unwrap();
    assert_eq!(label, "objective course");
    assert_eq!(lost, "failed");
}

/// The state hash after Spoilbank's first job is hauled and paid (six buckets dug into the
/// dumper, driven up out of the pit and tipped at the crusher) and 185 s in all, as the CLI
/// test of the example pins the playthrough's end (`apps/gamecraft-cli/tests/spoilbank.rs`);
/// its `haul.json` steps go on to tick 12803. (2026-12-25, from `92ae6a7c1acc2599`: the boxes
/// the tracks are drawn as cover their wheels; not solid, so every body ends as before and only
/// the document's part of the hash moved.)
/// Re-pinned 2026-12-25, from `0fcdcfe0f62e20a8`: its trees are of sixteen seeds a species
/// (`entity.scatter`'s `variants`), and a plant's seed is hashed; the run is the same to the bit
/// but for the seeds.
const SPOILBANK_HAUL_HASH: &str = "cff76c3dd7c8e6dd";

#[test]
fn the_spoilbank_haul_is_paid() {
    let o = outcome("spoilbank-haul");
    assert_eq!(o.hashes.len(), 215 + 1 + 1, "{:?}", labels(&o));
    assert_eq!(o.hashes[215].0, "tick 12900");
    assert_eq!(o.hashes[215].1, SPOILBANK_HAUL_HASH, "golden hash changed");
    let (label, won) = o.hashes.last().unwrap();
    assert_eq!(label, "objective haul");
    assert_eq!(won, "done");
}

#[test]
fn the_hollow_bell_playthrough_is_won() {
    let o = outcome("hollow-bell-playthrough");
    assert_eq!(o.hashes.len(), 50 + 1 + 1, "{:?}", labels(&o));
    assert_eq!(o.hashes[48].0, "tick 2880");
    let (label, won) = o.hashes.last().unwrap();
    assert_eq!(label, "objective escape");
    assert_eq!(won, "done");
}

#[test]
fn the_stackfall_playthrough_is_won() {
    let o = outcome("stackfall-playthrough");
    assert_eq!(o.hashes.len(), 10 + 1 + 1, "{:?}", labels(&o));
    assert_eq!(o.hashes[10].0, "tick 600");
    let (label, won) = o.hashes.last().unwrap();
    assert_eq!(label, "objective five");
    assert_eq!(won, "done");
}

#[test]
fn the_mirror_garden_playthrough_is_won() {
    // Its end, the last of its 24 turns, is hashed: a world that steps on its input is not
    // played on by the clock. The hash is the one `apps/gamecraft-cli` pins for the same
    // playthrough (moved 2026-12-07 with the world's scripts, for the reason given there).
    let o = outcome("mirror-garden-playthrough");
    assert_eq!(o.hashes.len(), 1 + 1 + 1, "{:?}", labels(&o));
    assert_eq!(o.hashes[0].0, "tick 0");
    assert_eq!(
        o.hashes[1],
        ("tick 24".to_string(), "44e244fa8c26a72a".to_string())
    );
    let (label, won) = o.hashes.last().unwrap();
    assert_eq!(label, "objective light");
    assert_eq!(won, "done");
}

#[test]
fn the_mirror_garden_playthrough_of_24_levels_is_won() {
    // The hash of every level's end, its won screen, and the one of the whole play: the
    // hashes `apps/gamecraft-cli` pins for the same playthrough.
    let o = outcome("mirror-garden-24-levels");
    assert_eq!(o.hashes.len(), 1 + 3 + 24 + 1 + 1, "{:?}", labels(&o));
    assert_eq!(o.hashes[0].0, "tick 0");
    assert_eq!(
        o.hashes
            .iter()
            .filter(|(label, _)| label.starts_with("level "))
            .count(),
        24
    );
    assert_eq!(
        o.hashes[o.hashes.len() - 2],
        ("tick 215".to_string(), "c6f1af019c6bff76".to_string())
    );
    let (label, won) = o.hashes.last().unwrap();
    assert_eq!(label, "objective light");
    assert_eq!(won, "done");
}

#[test]
fn the_mirror_garden_undo_gives_the_first_move_back() {
    let o = outcome("mirror-garden-undo");
    let get = |label: &str| {
        o.hashes
            .iter()
            .find(|(l, _)| l == label)
            .map(|(_, h)| h.clone())
            .unwrap_or_else(|| panic!("{label} is missing: {:?}", labels(&o)))
    };
    assert_eq!(get("after the first move"), get("after sim.undo"));
    assert_ne!(get("after the first move"), get("after the second move"));
}

#[test]
fn every_aim_answer_is_hashed() {
    let o = outcome("query-aim");
    assert!(o.hashes.len() >= 6, "{:?}", labels(&o));
    assert!(o.hashes.iter().all(|(_, h)| h.len() == 16));
}

#[test]
fn the_4km_terrain_is_hashed_in_bands_of_rows() {
    let o = outcome("terrain-4km");
    // 2049 rows in bands of 128: 17 bands, the last one row; then the samples and the weights.
    let bands = o
        .hashes
        .iter()
        .filter(|(l, _)| l.starts_with("rows "))
        .count();
    assert_eq!(bands, 17, "{:?}", labels(&o));
    assert_eq!(o.hashes[0].0, "rows 0-127");
    assert!(labels(&o).contains(&"rows 2048-2048"));
    assert!(labels(&o).contains(&"weights"));
    assert!(labels(&o).contains(&"height_at and normal_at"));
}

/// The sound scenario: the tick 0, 30, 60, 90, 210 and 270 (three shots half a second apart,
/// then the runner for three seconds), then every `heard` event with its level, `sound.audible` behind the wall and the
/// runner's overview.
#[test]
fn the_sound_scenario_hashes_its_ticks_its_heard_events_and_what_is_audible() {
    let o = outcome("sound-heard");
    assert_eq!(
        labels(&o),
        [
            "tick 0",
            "tick 30",
            "tick 60",
            "tick 90",
            "tick 210",
            "tick 270",
            "heard events",
            "sound.audible",
            "runner",
        ]
    );
    assert!(o.hashes.iter().all(|(_, h)| h.len() == 16));
}

/// The crack scenario: the tick 1 and every 30 ticks to 181, then the `heard` events of the
/// shot (the character's and the ear's crack, then the blasts), the steps the character
/// beside the walker heard and how many.
#[test]
fn the_crack_scenario_hears_the_crack_before_the_blast_at_the_ear_too() {
    let o = outcome("sound-crack");
    assert_eq!(o.hashes[0].0, "tick 1");
    assert_eq!(o.hashes[6].0, "tick 181", "{:?}", labels(&o));
    let tail: Vec<&str> = labels(&o)[7..].to_vec();
    assert_eq!(tail, ["shots heard", "half pace steps", "steps heard"]);
    // Steps were heard beside the walker, and the shot was heard: a crack and a blast for
    // the character and for the host's ear.
    assert!(
        o.hashes[9].1.parse::<usize>().unwrap() > 0,
        "steps were heard: {:?}",
        o.hashes[9]
    );
    assert_ne!(o.hashes[7].1, o.hashes[8].1, "the shot and the steps");
}

#[test]
fn the_scatter_places_copies_and_hashes_the_document() {
    let o = outcome("scatter");
    assert!(labels(&o).contains(&"document"), "{:?}", labels(&o));
}

#[test]
fn the_navigation_scenario_hashes_its_tiles_and_its_paths() {
    let o = outcome("navigation");
    // A world of 128 m in tiles of 16 m; the paths round a wall, up stairs, over deep water,
    // for another agent, and onto a crate.
    assert_eq!(
        labels(&o),
        [
            "built",
            "64 tiles",
            "round the wall",
            "up the stairs",
            "over the pond, refused",
            "round the wall, a wide agent",
            "onto the crate",
        ]
    );
    assert!(o.hashes.iter().all(|(_, h)| h.len() == 16));
}

#[test]
fn the_walk_scenario_hashes_every_order_and_every_second() {
    let o = outcome("walk-the-mesh");
    // 143 seconds of play, a hash at every second from tick 0, and the three orders.
    assert_eq!(o.hashes.len(), 144 + 3, "{:?}", labels(&o)[..8].to_vec());
    assert_eq!(
        labels(&o)[..4],
        ["tick 0", "squad ordered", "tick 60", "tick 120"]
    );
    assert_eq!(
        labels(&o)[42],
        "scout ordered",
        "{:?}",
        labels(&o)[40..46].to_vec()
    );
    assert_eq!(
        labels(&o)[86],
        "patrol ordered",
        "{:?}",
        labels(&o)[84..90].to_vec()
    );
    assert_eq!(o.hashes.last().unwrap().0, "tick 8580");
    assert!(o.hashes.iter().all(|(_, h)| h.len() == 16));
}

/// Repinned 2026-12-08: since the first body of a running world meets every fixed solid (the
/// item-tumble merge), the crate is held by every wall, and the scout arrives a little otherwise.
/// Repinned again 2026-12-08 for the attachment's collider and mass: `sim.state` lists each
/// body with what it weighs with everything mounted on its model and where that weighs
/// (`mass_kg`, `centre_of_mass`), and the crate is a body, so the text of the answer changed;
/// the state hash at every second is what it was. Repinned 2026-12-09 for the `decomposed`
/// collider: `sim.state` lists each body with how many colliders its own shape is made of
/// (`parts`), so the text of the answer changed once more; the state hash at every second is
/// what it was. Repinned 2026-12-11: `work` in `sim.state` counts the cover queries of the
/// tick (`cover_rays`, `cover_weighs`), so the text of the answer changed once more; the state
/// hash at every second is what it was, and of the 92 scenarios of before this is the only
/// hash that moved.
/// Repinned 2026-12-30 for the resting rule (`decisions.md`): the arrival moved. The scout
/// stands against the crate, a body, and then slides along it on its way round; until then
/// the pass after the bodies moved read its resting circle as in the crate by a rounding,
/// tick by tick, and took the way out by the crate's box: put back to the crate's west
/// side while it slid over the corner, so its way round differed by 7 cm there and its
/// arrival by 1 cm (its twin in the engine, `held.rs`, shows the trace).
/// The failure moved with it, and with nothing else: at the failure the Second
/// (40.3943276591227, -0.45), the Guard (40, 0) and the Crate are the same to the bit, the
/// failure is at the seventh second with the same reason and two tries, nobody rests on a
/// body at the gate; but the hash is the state's, which holds the scout too, who went on
/// drifting after it arrived (9.76927, -0.15548 before, 9.77292, -0.15488 now: 3.6 mm).
/// The hash of `sim.state`'s answer when the scout is got round the crate and has arrived,
/// and the state hash when the second one's order failed at the gate: the finding, the tries
/// and the failure are the same on every target (the browser's half is `cargo xtask
/// wasm-hash`).
const HELD_BACK_ARRIVED: &str = "2651a00a2f4da04d";
const HELD_BACK_FAILED: &str = "f49e26e06cc0e93b";

#[test]
fn the_held_back_scenario_is_got_round_the_crate_and_fails_at_the_gate() {
    let o = outcome("held-back");
    // 32 seconds of play, a hash at every second from tick 0, the two orders, the arrival
    // and the failure.
    assert_eq!(o.hashes.len(), 33 + 5, "{:?}", labels(&o)[..8].to_vec());
    let labels = labels(&o);
    for (index, label) in [
        (0, "tick 0"),
        (1, "scout ordered"),
        (2, "tick 60"),
        (5, "crate dropped"),
        (19, "scout arrived"),
        (20, "second ordered"),
        (36, "tick 1920"),
        (37, "second failed"),
    ] {
        assert_eq!(labels[index], label, "{labels:?}");
    }
    assert_eq!(o.hashes[19].1, HELD_BACK_ARRIVED, "the arrival changed");
    assert_eq!(o.hashes[37].1, HELD_BACK_FAILED, "the failure changed");
    assert!(o.hashes.iter().all(|(_, h)| h.len() == 16));
}

#[test]
fn the_penetration_burst_is_hashed_every_second_and_its_events_are_listed() {
    let o = outcome("penetration-burst");
    assert_eq!(
        labels(&o),
        ["tick 0", "tick 60", "tick 120", "18 events"],
        "{:?}",
        labels(&o)
    );
    assert!(o.hashes.iter().all(|(_, h)| h.len() == 16));
}

#[test]
fn the_steer_scenario_hashes_every_second_of_its_fight() {
    let o = outcome("steer-the-mesh");
    // 20 seconds of play, a hash at every second from tick 0.
    assert_eq!(o.hashes.len(), 21, "{:?}", labels(&o));
    assert_eq!(labels(&o)[0], "tick 0");
    assert_eq!(o.hashes.last().unwrap().0, "tick 1200");
    assert!(o.hashes.iter().all(|(_, h)| h.len() == 16));
}

#[test]
fn a_flattening_road_is_levelled_the_same_way_in_two_sessions() {
    let o = outcome("road-flatten");
    assert_eq!(
        labels(&o),
        [
            "ground after the edits",
            "height_at on the bed",
            "ground built in one go",
            "tick 0",
            "tick 60",
            "tick 0",
            "tick 60",
            "walker on the bed, tick 60",
        ]
    );
    // Ground rebuilt edit by edit, and built in one go from the saved document.
    assert_eq!(
        o.hashes[0].1, o.hashes[2].1,
        "a rebuild in place is not the whole build"
    );
    assert_eq!(o.hashes[4].1, o.hashes[6].1, "the two sessions part");
}

#[test]
fn roads_that_meet_are_levelled_the_same_way_in_two_sessions_and_the_wall_holds() {
    let o = outcome("road-junctions");
    assert_eq!(
        labels(&o),
        [
            "ground after the edits",
            "height_at in and around the junction",
            "query.road_junctions {}",
            "query.road_walls {}",
            "query.road_profile {\"id\":\"north\"}",
            "query.road_profile {\"id\":\"main\"}",
            "ground built in one go",
            "tick 0",
            "tick 60",
            "tick 120",
            "tick 180",
            "tick 0",
            "tick 60",
            "tick 120",
            "tick 180",
            "crate over the wall, tick 180",
        ]
    );
    // Ground rebuilt edit by edit, and built in one go from the saved document: the same
    // bits; the two sessions play the same (the scenario says so, or it would have been an
    // error, as it says that the crate lies in the cut).
    assert_eq!(
        o.hashes[0].1, o.hashes[6].1,
        "a rebuild in place is not the whole build"
    );
    for tick in 0..4 {
        assert_eq!(
            o.hashes[7 + tick].1,
            o.hashes[11 + tick].1,
            "the two sessions part at tick {}",
            60 * tick
        );
    }
    assert!(o.hashes.iter().all(|(_, h)| h.len() == 16));
}

#[test]
fn the_scatter_on_a_slope_tilts_its_copies_and_flat_ground_does_not() {
    let o = outcome("scatter-slope");
    assert_eq!(
        labels(&o),
        [
            "scatter 1",
            "scatter 2",
            "scatter 3",
            "copies with a tilt",
            "angles on the slope",
            "document",
            "document read back",
            "scatter on flat ground",
            "copies with a tilt",
            "angles on flat ground",
        ]
    );
    // Flush, capped and half: two of the three scatters lean; the upright one does not.
    assert_eq!(o.hashes[3].1, "300", "{:?}", o.hashes[3]);
    assert_ne!(o.hashes[4].1, o.hashes[9].1);
    // On flat ground nothing leans, so the count is what it was.
    assert_eq!(o.hashes[8].1, "300", "{:?}", o.hashes[8]);
    // A document read from its text is written the same.
    assert_eq!(o.hashes[5].1, o.hashes[6].1);
}

#[test]
fn the_hit_zones_are_hashed_every_second_and_their_events_are_listed() {
    let o = outcome("hit-zones");
    let labels = labels(&o);
    assert_eq!(
        &labels[..5],
        ["tick 0", "tick 60", "tick 120", "tick 180", "tick 240"]
    );
    assert_eq!(labels.len(), 7, "{labels:?}");
    assert!(labels[5].ends_with(" events"), "{labels:?}");
    assert_eq!(labels[6], "limbs");
    assert!(o.hashes.iter().all(|(_, h)| h.len() == 16));
}

/// The golden hashes of `item-tumble` while three items fall, tumble and lie still: its
/// checkpoint at tick 0 and every second to 21 s.
const ITEM_TUMBLE_TICKS: [&str; 22] = [
    "0a7be2a9b81da0bc",
    "e9cecb8aeecbae04",
    "9041781ae37e7c79",
    "2bb761000726f0cd",
    "3cbc969136b63531",
    "47ee92fe94e38356",
    "5c2356a15e264512",
    "937bd9dbc79472b3",
    "9dd27346ce4b3ae9",
    "781c1a3b648af1a4",
    "005fa1f46953f228",
    "fad826f561c4f98c",
    "d8564392ea00e2b0",
    "0ac2565a0e22a23c",
    "3f53e722b11523a6",
    "abd749db607f85e8",
    "ce7fe9b182837d44",
    "dcbd0f151f089610",
    "cd71207525461ec5",
    "e99a9dcd4d012f79",
    "afb15992adf6b4cd",
    "b961dd5601ba2ea1",
];
/// The hash of its events, and of where each item lies still.
const ITEM_TUMBLE_EVENTS: &str = "4e14a43d998d2227";
const ITEM_TUMBLE_AT_REST: &str = "f23bf0e6b27c3b3b";

/// The dropped, thrown and sliding items of `item-tumble` tell their story in order: a hash
/// every second for 21 seconds, the events and where each lies still, then readings in
/// thousandths an agent can check: the dropped magazine on the table (0.800 m), the thrown one
/// 10.677 m over it, the crate off the ramp on the ground past its end, everything flat on a
/// face and asleep, nothing loose and nothing gone wrong.
#[test]
fn the_item_tumble_scenario_hashes_as_pinned_and_every_item_lies_still() {
    let o = outcome("item-tumble");
    let mut labels = labels(&o);
    assert_eq!(
        labels.split_off(22),
        [
            "events",
            "loose items at the end",
            "item_dropped events",
            "item_thrown events",
            "item_landed events",
            "at rest",
            "height of the dropped magazine at rest, thousandths of a metre",
            "tilt of the dropped magazine at rest, thousandths of a degree",
            "distance the thrown magazine flew, thousandths of a metre",
            "tilt of the thrown magazine at rest, thousandths of a degree",
            "height of the crate at rest, thousandths of a metre",
            "crate past the ramp's north end at rest, thousandths of a metre",
            "tilt of the crate at rest, thousandths of a degree",
            "problems",
        ],
        "{labels:?}"
    );
    assert_eq!(labels, TICK_LABELS[..22], "{labels:?}");
    let got: Vec<&str> = o.hashes[..22].iter().map(|(_, h)| h.as_str()).collect();
    assert_eq!(
        got, ITEM_TUMBLE_TICKS,
        "golden hash changed: {:#?}",
        o.hashes
    );
    assert_eq!(o.hashes[22].1, ITEM_TUMBLE_EVENTS, "golden hash changed");
    assert_eq!(o.hashes[27].1, ITEM_TUMBLE_AT_REST, "golden hash changed");
    let read = |i: usize| o.hashes[i].1.parse::<i64>().unwrap();
    // Nothing is loose at the end: two drops, one throw, three landings.
    assert_eq!(read(23), 0);
    assert_eq!(read(24), 2);
    assert_eq!(read(25), 1);
    assert_eq!(read(26), 3);
    // On the table (its top at 0.8 m), flat on a face.
    let height = read(28);
    assert!((785..=815).contains(&height), "{height}");
    assert!(
        read(29) < 1_000,
        "{} thousandths of a degree off a face",
        read(29)
    );
    // Level at 10 m/s from the hand: 5 m of flight (10.677 m with the slide after it), flat
    // on the ground.
    let flew = read(30);
    assert!((4_000..=20_000).contains(&flew), "{flew}");
    assert!(
        read(31) < 1_000,
        "{} thousandths of a degree off a face",
        read(31)
    );
    // Off the ramp: on the ground, past its north end (0.25 m: it tumbled over the edge),
    // flat. A cube on a side has its centre where its base was: 0.136 m.
    let height = read(32);
    assert!((-15..=150).contains(&height), "{height}");
    assert!(read(33) >= 100, "{} past the end of the ramp", read(33));
    assert!(
        read(34) < 1_000,
        "{} thousandths of a degree off a face",
        read(34)
    );
    assert_eq!(read(35), 0, "problems");
}

#[test]
fn two_runs_give_the_same_report_and_its_json_lists_every_scenario() {
    let first = report();
    let second = report();
    assert_eq!(first, second);
    let json: Value = serde_json::from_str(&report_json()).unwrap();
    let scenarios = json["scenarios"].as_array().unwrap();
    assert_eq!(scenarios.len(), SCENARIOS.len());
    for s in scenarios {
        assert_eq!(s["error"], Value::Null, "{s}");
        assert!(!s["hashes"].as_array().unwrap().is_empty(), "{s}");
    }
}

/// The plate that wears (`plate-worn`) tells its story in order, and hashes after each shot
/// and the state at the end.
#[test]
fn the_plate_worn_scenario_stops_wears_fails_and_leaves_the_zone_open() {
    let o = outcome("plate-worn");
    assert_eq!(
        labels(&o),
        [
            "tick 0",
            "first stopped",
            "second through",
            "third failed",
            "fourth unprotected",
            "7 events",
            "plates",
        ]
    );
}

/// The materials table while the world plays (`material-live`): a hash after each shot and
/// each change of the table and at the end, the refusal in between; the story is the one told
/// above, and the hashes are the pinned ones (`materials_without_wear_hash_as_they_did`); its
/// seven events were pinned again on 2026-12-08, the bounced round's `ricochet` event saying
/// its `direction` (`docs/design/effects.md`).
#[test]
fn the_material_live_scenario_changes_what_a_round_meets_between_two_shots() {
    let o = outcome("material-live");
    let mut all: Vec<&str> = o
        .hashes
        .iter()
        .flat_map(|(l, h)| [l.as_str(), h.as_str()])
        .collect();
    let events = all.split_off(all.len() - 2).to_vec();
    assert_eq!(
        events,
        ["7 events", "96e8acd5006fa4fd"],
        "seven events: through, stopped, stopped, through, hit, hit and bounced"
    );
    assert_eq!(
        labels(&o),
        [
            "tick 0",
            "board through",
            "board set",
            "board stopped",
            "plate stopped",
            "plate set",
            "plate through",
            "ground hit",
            "ground set",
            "ground ricochet",
            "removal refused",
            "wood added",
            "wood removed",
            "materials",
            "7 events",
        ]
    );
}

#[test]
fn tick_scripts_checkpoint_each_tick() {
    assert_eq!(
        labels(&outcome("tick-scripts")),
        [
            "tick 0", "tick 1", "tick 2", "tick 3", "tick 4", "tick 5", "tick 6", "tick 7"
        ]
    );
}

/// The treatments (`treat-wounds`) tell their story in order: a hash after each one, the
/// checkpoints before and after, then the events and the wounds.
#[test]
fn the_treat_wounds_scenario_dresses_splints_heals_ties_and_unties_and_is_interrupted() {
    let o = outcome("treat-wounds");
    let labels = labels(&o);
    let mut told: Vec<&str> = (0..=10)
        .map(|i| match i {
            0 => "tick 0",
            1 => "tick 60",
            2 => "tick 120",
            3 => "tick 180",
            4 => "tick 240",
            5 => "tick 300",
            6 => "tick 360",
            7 => "tick 420",
            8 => "tick 480",
            9 => "tick 540",
            _ => "tick 600",
        })
        .collect();
    told.extend([
        "dressing on",
        "leg splinted",
        "healed",
        "tourniquet on",
        "tourniquet off",
        "interrupted",
        "tick 2340",
        "tick 2400",
        "tick 2460",
        "tick 2520",
        "tick 2580",
        "tick 2640",
        "tick 2700",
        "tick 2760",
        "tick 2820",
        "tick 2880",
        "12 events",
        "wounds",
    ]);
    assert_eq!(labels, told, "{o:?}");
    assert!(o.hashes.iter().all(|(_, h)| h.len() == 16), "{o:?}");
}

/// The hashes of the treatments are pinned: what a dressing, a splint, a heal and a removal
/// do, and what is hashed of them, moves them on purpose, natively and in wasm alike.
#[test]
fn the_treat_wounds_scenario_hashes_as_pinned() {
    let o = outcome("treat-wounds");
    let got: Vec<(&str, &str)> = o
        .hashes
        .iter()
        .filter(|(l, _)| !l.starts_with("tick ") || l == "tick 600")
        .map(|(l, h)| (l.as_str(), h.as_str()))
        .collect();
    let pinned: [(&str, &str); 9] = [
        ("tick 600", "f81a885dc67b29ec"),
        ("dressing on", "f18a28e00c518e81"),
        ("leg splinted", "f63bc52ed3b99f37"),
        ("healed", "c9e7cf1e181a32af"),
        ("tourniquet on", "0893bbc78adbdcf9"),
        ("tourniquet off", "d2e60a96beb54ee0"),
        ("interrupted", "6e04a223c32b97bd"),
        ("12 events", "7da8ceea4fd95df5"),
        ("wounds", "2fd0161a57fd1bb4"),
    ];
    assert_eq!(got, pinned, "{got:?}");
}

/// Ischaemia (`limb-ischaemia`) tells its story in order: tick 0, the tourniquet on, the
/// checkpoints of every second with a mark at the ones that matter (a second short of what
/// the limb bears, half, lost, the tourniquet off), then the events and the limb's count.
#[test]
fn the_limb_ischaemia_scenario_starves_a_leg_by_a_line_and_loses_it() {
    let o = outcome("limb-ischaemia");
    let labels = labels(&o);
    let mut told: Vec<String> = vec!["tick 0".to_owned(), "tourniquet on".to_owned()];
    told.extend((1..=60).map(|i| format!("tick {}", i * 60)));
    told.push("sixty seconds".to_owned());
    told.extend((61..=120).map(|i| format!("tick {}", i * 60)));
    told.push("half".to_owned());
    told.extend((121..=180).map(|i| format!("tick {}", i * 60)));
    told.extend(
        [
            "lost",
            "tourniquet off",
            "tick 10860",
            "5 events",
            "ischaemia",
        ]
        .iter()
        .map(|s| (*s).to_owned()),
    );
    assert_eq!(labels, told, "{labels:?}");
    assert!(o.hashes.iter().all(|(_, h)| h.len() == 16), "{o:?}");
}

/// The hashes of the ischaemia are pinned: what a tourniquet left on costs the limb, and what
/// is hashed of it (the count before it costs anything, the function on the line, the loss),
/// moves them on purpose, natively and in wasm alike. The last is the text of the target's
/// state, not a state hash: it lists the count and the limb lost.
#[test]
fn the_limb_ischaemia_scenario_hashes_as_pinned() {
    let o = outcome("limb-ischaemia");
    let got: Vec<(&str, &str)> = o
        .hashes
        .iter()
        .filter(|(l, _)| !l.starts_with("tick ") || l == "tick 10860")
        .map(|(l, h)| (l.as_str(), h.as_str()))
        .collect();
    let pinned: [(&str, &str); 8] = [
        ("tourniquet on", "da5a7e6f39d01a55"),
        ("sixty seconds", "706514d48c2e946b"),
        ("half", "0e4460a10aeb82cf"),
        ("lost", "6bb91a4a02086c71"),
        ("tourniquet off", "99924379fb845bc0"),
        ("tick 10860", "6d2d57264530a306"),
        ("5 events", "96ae7c96509b8023"),
        ("ischaemia", "1fc723dbc610c60e"),
    ];
    assert_eq!(got, pinned, "{got:?}");
}

/// Reperfusion (`limb-reperfusion`) tells its story in order: tick 0, the tourniquet on, the
/// checkpoints of every second with a mark at the ones that matter (forty-five seconds, the
/// load listed, released, ten seconds on with a load that costs nothing, released for
/// nothing, released for half), then the events and the soldier.
#[test]
fn the_limb_reperfusion_scenario_charges_the_body_what_the_zone_says_at_each_release() {
    let o = outcome("limb-reperfusion");
    let labels = labels(&o);
    let mut told: Vec<String> = vec!["tick 0".to_owned(), "tourniquet on".to_owned()];
    told.extend((1..=45).map(|i| format!("tick {}", i * 60)));
    told.extend(
        ["forty-five seconds", "the load", "released"]
            .iter()
            .map(|s| (*s).to_owned()),
    );
    told.extend((46..=55).map(|i| format!("tick {}", i * 60)));
    told.extend(
        ["ten seconds on", "released for nothing"]
            .iter()
            .map(|s| (*s).to_owned()),
    );
    told.extend((56..=145).map(|i| format!("tick {}", i * 60)));
    told.extend(
        ["released for half", "tick 8760", "14 events", "the soldier"]
            .iter()
            .map(|s| (*s).to_owned()),
    );
    assert_eq!(labels, told, "{labels:?}");
    assert!(o.hashes.iter().all(|(_, h)| h.len() == 16), "{o:?}");
}

/// The hashes of the reperfusion are pinned: what the blood coming back costs the body at
/// each release, and what is hashed of it (the load before it costs anything, the health
/// paid, the load that started over), moves them on purpose, natively and in wasm alike. The
/// texts (the two loads and the soldier's state) are hashed as texts, not state hashes.
#[test]
fn the_limb_reperfusion_scenario_hashes_as_pinned() {
    let o = outcome("limb-reperfusion");
    let got: Vec<(&str, &str)> = o
        .hashes
        .iter()
        .filter(|(l, _)| !l.starts_with("tick ") || l == "tick 8760")
        .map(|(l, h)| (l.as_str(), h.as_str()))
        .collect();
    let pinned: [(&str, &str); 10] = [
        ("tourniquet on", "88a5f39d733d1ec9"),
        ("forty-five seconds", "7b4f755d04321294"),
        ("the load", "21be65b8ff3c29af"),
        ("released", "ad3f1328b4cd497c"),
        ("ten seconds on", "cf35a3b0f0e1e5d7"),
        ("released for nothing", "b6fbc3e149e88917"),
        ("released for half", "e4963b662d9102b4"),
        ("tick 8760", "5837782baf3f038c"),
        ("14 events", "e99d90dd1117d2bb"),
        // The soldier's state at the end: 25 of 100 left, no load, 145 s counted.
        ("the soldier", "8fcfd404fe08c277"),
    ];
    assert_eq!(got, pinned, "{got:?}");
}

/// Down, revive and die (`revive-downed`) tell their story in order: down and alive at once,
/// a hash after each treatment and after the second died, with the checkpoints of the last
/// ten seconds, then the events and the state of the revived and the dead.
#[test]
fn the_revive_downed_scenario_stabilises_unstabilises_heals_revives_and_lets_one_die() {
    let o = outcome("revive-downed");
    let labels = labels(&o);
    let mut told: Vec<&str> = [
        "tick 0",
        "down and alive",
        "tourniquet on",
        "tourniquet off",
        "healed",
        "revived",
    ]
    .to_vec();
    told.extend((14..=23).map(|i| TICK_LABELS[i]));
    told.extend(["the second died", "17 events", "the revived and the dead"]);
    assert_eq!(labels, told, "{o:?}");
    assert!(o.hashes.iter().all(|(_, h)| h.len() == 16), "{o:?}");
}

/// The hashes of the incapacitation are pinned: what a tourniquet, its removal, a heal and
/// a revive do to a character down and alive, and what is hashed of them, moves them on
/// purpose, natively and in wasm alike. The last is the text of the revived and the dead
/// characters' state, not a state hash: it lists `up_since_tick` of the revived for half a
/// minute (a record for a picture, in no hash: 2026-12-09, `design/animation.md`, *Down and
/// alive, and getting up*), and moved for that alone; and the `eye` of a body that is down,
/// which is where its head lies since 2026-12-28 (it moved for that alone). The state hashes
/// and the events are those of 2026-12-05.
#[test]
fn the_revive_downed_scenario_hashes_as_pinned() {
    let o = outcome("revive-downed");
    let got: Vec<(&str, &str)> = o
        .hashes
        .iter()
        .filter(|(l, _)| !l.starts_with("tick ") || l == "tick 1380")
        .map(|(l, h)| (l.as_str(), h.as_str()))
        .collect();
    let pinned: [(&str, &str); 9] = [
        ("down and alive", "27ec38eb008d5806"),
        ("tourniquet on", "19041003eb297950"),
        ("tourniquet off", "fc562e06e3baebf6"),
        ("healed", "2cfd332a74ff7d06"),
        ("revived", "4b1274763012d7e2"),
        ("tick 1380", "bdcd8d3ba61c1a77"),
        ("the second died", "d5dee39a2ace67d2"),
        ("17 events", "21aec0c2c6f7e363"),
        ("the revived and the dead", "f06818c689c4d20a"),
    ];
    assert_eq!(got, pinned, "{got:?}");
}

/// The joints scene's checkpoints, every 60 ticks for ten seconds. They move only when the
/// Rapier version moves (the root `Cargo.toml`) or when joints, the body commands or the tick
/// change on purpose: re-pin them then, natively and in CI's `wasm-hash` job.
const JOINTS_HASHES: [&str; 11] = [
    "6defb18156c884d5",
    "3bf26e3d23cc8100",
    "91e647e9307d220e",
    "8f98cc87d239de80",
    "a152a74488d65b0e",
    "4772b1d586ec4aad",
    "fe2010c09b93a9a9",
    "16e9f202f43882b8",
    "437aa7504b4d8163",
    "e643a6cf54e7d3b9",
    "daf250d433bb9edd",
];

#[test]
fn the_joints_scene_hashes_are_pinned_and_each_joint_did_what_it_says() {
    let o = outcome("joints-hinge-rope-chain");
    let mut labels = labels(&o);
    assert_eq!(
        labels.split_off(11),
        [
            "widest door angle, thousandths of a degree",
            "longest rope, thousandths of a metre",
            "widest chain swing, thousandths of a metre",
            "door angle at the end, thousandths of a degree",
            "problems"
        ],
        "{labels:?}"
    );
    let expected: Vec<String> = (0..=10).map(|i| format!("tick {}", i * 60)).collect();
    assert_eq!(labels, expected);
    let got: Vec<&str> = o.hashes[..11].iter().map(|(_, h)| h.as_str()).collect();
    assert_eq!(got, JOINTS_HASHES, "golden hash changed");
    // The door slammed to its limit (a little past it) and stayed open; the rope never
    // passed its length; the chain swung; nothing went wrong.
    let widest: i64 = o.hashes[11].1.parse().unwrap();
    let end: i64 = o.hashes[14].1.parse().unwrap();
    assert!((85_000..=91_500).contains(&widest), "{widest}");
    assert!(end >= 85_000, "{end}");
    let rope: i64 = o.hashes[12].1.parse().unwrap();
    assert!(rope <= 2_030, "{rope}");
    let swing: i64 = o.hashes[13].1.parse().unwrap();
    assert!(swing >= 30, "{swing}");
    assert_eq!(o.hashes[15].1, "", "{:?}", o.hashes[15]);
}

/// The vehicles scene's checkpoints, every 60 ticks for twelve seconds and after each command.
/// They move only when the Rapier version moves (the root `Cargo.toml`) or when vehicles, the
/// tick or the commands change on purpose: re-pin them then, natively and in CI's `wasm-hash`
/// job. Last re-pinned 2026-12-04 for the tyre forces of step 2 (`docs/design/vehicle-dynamics.md`):
/// the library's grip was retired for forces from each tyre's slip, the wheels keep a spin and
/// a stored slip, and a car gains its wheels' spin as it speeds up (7.0 m/s after three
/// seconds where the closed form without that spin says 7.3).
/// Re-pinned 2026-12-23, first moved where a brake brings a vehicle to a stand or holds one
/// there: a braked tyre holds its place (`docs/design/vehicle-dynamics.md`). What it does at
/// speed is as before, to the bit.
const VEHICLES_HASHES: [&str; 18] = [
    "b4b8fd7e49f1d0ab",
    "a0a85dc77cd0405b",
    "7558de60eb28079f",
    "ed229f7d95ef3d61",
    "30ec4ba9c9b7cf86",
    "370672068ed4aada",
    "6588b8cbd4f71e8e",
    "a9e403535d076aba",
    "b86049bc0f0a2c40",
    "94ab95e75fb4592c",
    "9a4885a865307790",
    "149a2cb6eabb0f10",
    "b1cb4dd287a7a85d",
    "c2991cee2b74a119",
    "ccdf12ae0cfed61f",
    "6df138211668fd8b",
    "aa9c205ca3e33913",
    "99d9d6772eceb349",
];

/// The seats scene's checkpoints: tick 0 and tick 60, the commands, every 60 until the order
/// arrives (tick 720), the exit, and two seconds more.
/// They move only when the Rapier version moves (the root `Cargo.toml`) or when seats, the
/// order that drives, the tick or the commands change on purpose: re-pin them then, natively
/// and in CI's `wasm-hash` job. Last re-pinned 2026-12-04 with the tyre forces of step 2: the
/// order's car gains its wheels' spin as it speeds up, a twentieth of its acceleration, and
/// arrives a checkpoint later.
/// Re-pinned 2026-12-23, first moved where a brake brings a vehicle to a stand or holds one
/// there: a braked tyre holds its place (`docs/design/vehicle-dynamics.md`). What it does at
/// speed is as before, to the bit.
const SEATS_HASHES: [&str; 20] = [
    "2af6f1eae3da28d5",
    "6ec6e5569f715e7d",
    "7b0800222d7b69d3",
    "786534f0da16eefa",
    "c096a09bc8374c69",
    "78abbdc31d8bf673",
    "c3767343b5b130a8",
    "a5ce3811152d55e8",
    "c6fae5c1957857d3",
    "7bac0381002a3197",
    "ba933d42e119d9cf",
    "01378209d498bb0e",
    "04d89794611b1c42",
    "d232707210ebe9ef",
    "ed4457ef4a2d5f6e",
    "6c7a19569f2ed141",
    "9bb16abd90002595",
    "361caa8ea93f2fd5",
    "783a2038c29d1fb3",
    "924025010de605b6",
];

#[test]
fn the_seats_scene_hashes_are_pinned_and_the_order_did_what_it_says() {
    let o = outcome("vehicle-seats");
    let mut labels = labels(&o);
    assert_eq!(
        labels.split_off(SEATS_HASHES.len()),
        [
            "speed after three seconds of the driver's throttle, thousandths of a metre per second",
            "distance driven straight in three seconds, thousandths of a metre",
            "tick the order arrived at",
            "distance left at the arrival, thousandths of a metre",
            "exit point error, thousandths of a metre",
            "exit height, thousandths of a metre",
            "problems"
        ],
        "{labels:?}"
    );
    let tick_labels: Vec<&str> = TICK_LABELS.to_vec();
    assert_eq!(
        labels,
        [
            "tick 0",
            "tick 60",
            "driver seated",
            "passenger seated",
            "driver's throttle",
            "tick 120",
            "tick 180",
            "tick 240",
            "order to drive",
            "tick 300",
            "tick 360",
            "tick 420",
            "tick 480",
            "tick 540",
            "tick 600",
            "tick 660",
            "tick 720",
            "driver out",
            "tick 780",
            "tick 840"
        ],
        "{labels:?} (tick labels {tick_labels:?})"
    );
    let got: Vec<&str> = o.hashes[..SEATS_HASHES.len()]
        .iter()
        .map(|(_, h)| h.as_str())
        .collect();
    assert_eq!(got, SEATS_HASHES, "golden hash changed");
    let straight: i64 = o.hashes[SEATS_HASHES.len()].1.parse().unwrap();
    assert!((6_600..=7_400).contains(&straight), "{straight}");
    let driven: i64 = o.hashes[SEATS_HASHES.len() + 1].1.parse().unwrap();
    assert!((8_000..=14_000).contains(&driven), "{driven}");
    let left: i64 = o.hashes[SEATS_HASHES.len() + 3].1.parse().unwrap();
    assert!(left <= 2_000, "{left}");
    let exit_err: i64 = o.hashes[SEATS_HASHES.len() + 4].1.parse().unwrap();
    assert!(exit_err <= 50, "{exit_err}");
}

/// The native checkpoints of `ring-mount`, pinned on 2026-12-07: a gunner seated at a mount,
/// the ring turned 90 degrees to the left at half a degree a tick, an order beyond the sector
/// refused by name, an order at a character 100 m ahead that brings the ring back, the
/// cradle's limit refused by name, and a burst that hits the character. They move only when
/// the Rapier version moves (the root `Cargo.toml`) or when the mount, the tick or the
/// commands change on purpose: re-pin them then, natively and in CI's `wasm-hash` job. The last
/// three moved on 2026-12-25: the rounds of the burst after the one that downs the character fly
/// over it where it lies, and no longer stop at an upright body.
const RING_HASHES: [&str; 18] = [
    "c49a7f7f5af0b258",
    "beb04643c36070fc",
    "a4cada694bbda7a2",
    "38ad770446ae1dba",
    "960dd6b884082a67",
    "dff40a1b67c063a3",
    "a7abeff71f2cde31",
    "a7abeff71f2cde31",
    "4eb3c00cf005a980",
    "8dccdb8093333742",
    "5e15a9752121c18b",
    "f63731200cbfe747",
    "aad8abf5c5ef9cc9",
    "aad8abf5c5ef9cc9",
    "49cc9d9d29818894",
    "fe4c0c27a8665f5d",
    "87f41d5a3fa52503",
    "c7587f69efbb003b",
];

/// The ring mount (`ring-mount`) hashes tick 0, the tick the gunner sat and the tick it
/// looked, every second while the ring turns, its arrival, each refusal, each order, and the
/// tick after the burst; the scenario itself checks the bearing after each step, the two
/// refusals and the hit.
#[test]
fn the_ring_mount_scenario_hashes_are_pinned_and_the_mount_did_what_it_says() {
    let o = outcome("ring-mount");
    assert_eq!(
        labels(&o),
        [
            "tick 0",
            "gunner seated",
            "look 90 left",
            "tick 60",
            "tick 120",
            "tick 180",
            "ring at 90",
            "150 refused",
            "order at the target",
            "tick 240",
            "tick 300",
            "tick 360",
            "aimed",
            "80 up refused",
            "trigger held",
            "tick 420",
            "after the burst",
            "tick 480",
        ]
    );
    let got: Vec<&str> = o.hashes.iter().map(|(_, h)| h.as_str()).collect();
    assert_eq!(got, RING_HASHES, "golden hash changed");
}

/// The native checkpoints of `ring-zones`, pinned on 2026-12-26: the gunner seated, the front
/// gun's round stopped in the shield at rest, the order that turns the ring half way round, the
/// rear gun's round stopped where the shield stands and the front gun's through its bare back,
/// the engine met where it was, and the kept document's text. They move only when the Rapier
/// version moves (the root `Cargo.toml`) or when the mount, the zones, the tick or the commands
/// change on purpose: re-pin them then, natively and in CI's `wasm-hash` job.
const RING_ZONES_HASHES: [&str; 19] = [
    "d47071c2ae8b1859",
    "ce7b3420e85671c5",
    "0921e7ec12a5ac43",
    "ad6b317e29d13af6",
    "064a3424e567f5ae",
    "72788109948eb50a",
    "0be149315a63877e",
    "fa907f700073ed56",
    "b6d6c678cc8f2f0d",
    "56293e184583e0dd",
    "07031f98a25f7dc9",
    "d341d1f6cc91ba1d",
    "15303c2d994bfa83",
    "2a186b56b6cdc619",
    "9d8777a71dfefee7",
    "eb9fc606b6c7b2c6",
    "9540c17de7b7c753",
    "93cb960395837811",
    "1bbfd252be2179e7",
];

/// The zones under a mount (`ring-zones`) hash tick 0, the tick the gunner sat, each shot, the
/// order, every second while the ring turns, and the kept document's text; the scenario itself
/// checks what each round met.
#[test]
fn the_ring_zones_scenario_hashes_are_pinned_and_the_rounds_met_the_turned_shield() {
    let o = outcome("ring-zones");
    assert_eq!(
        labels(&o),
        [
            "tick 0",
            "gunner seated",
            "tick 60",
            "front at rest",
            "order back",
            "tick 120",
            "tick 180",
            "tick 240",
            "tick 300",
            "tick 360",
            "tick 420",
            "tick 480",
            "tick 540",
            "behind, ring at 180",
            "tick 600",
            "front, ring at 180",
            "tick 660",
            "engine from the front",
            "kept document",
        ]
    );
    let got: Vec<&str> = o.hashes.iter().map(|(_, h)| h.as_str()).collect();
    assert_eq!(got, RING_ZONES_HASHES, "golden hash changed");
}

/// The suspension scene's checkpoints: tick 0 and every 60 for fourteen seconds, and after each
/// command. They move only when the Rapier version moves (the root `Cargo.toml`) or when the
/// wheel model, the tick or the commands change on purpose: re-pin them then, natively and in
/// CI's `wasm-hash` job. Last re-pinned 2026-12-04 for the tyre forces of step 2: its car's
/// tyres grip from their slip now (the library's grip is retired), and it reaches 6.9 m/s in
/// three seconds where 7.3 was the closed form without the wheels' spin.
/// Re-pinned 2026-12-10: a wheel's strut is stepped once the tyres' grip is known, so its
/// mount takes the body's true acceleration (before, a car that turned or braked seemed to
/// roll or to pitch where it did not, and the two struts of an axle shared their load
/// wrongly: `gamecraft-sim`'s `tests/it/limit_circle.rs`); only the pin of tick 0 is that of
/// before.
/// Re-pinned 2026-12-23, first moved where a brake brings a vehicle to a stand or holds one
/// there: a braked tyre holds its place (`docs/design/vehicle-dynamics.md`). What it does at
/// speed is as before, to the bit.
const SUSPENSION_HASHES: [&str; 21] = [
    "3e9676477599b77d",
    "82cea33bf69fceba",
    "b6a57685d1e21464",
    "65baf616015a7420",
    "fe1b4feb6d9deea4",
    "d3fa210e8cff9120",
    "d2e0b269a193e07c",
    "64ff22ad73fe8214",
    "b2607f9efb64fef6",
    "fb3484c092a743ea",
    "6b9956cffd2f6061",
    "8503e9d283ded16c",
    "b41e4dba988375fb",
    "33048e6a14a6a581",
    "a92ef9ba1e9420e9",
    "fbfbd9266373219a",
    "7d0ea1ad51a6b9ce",
    "94616df8d94d07d2",
    "c0ca3c23aa6d32b6",
    "136d72c33bf364a5",
    "221d22e7dc8da99f",
];

#[test]
fn the_suspension_scene_hashes_are_pinned_and_the_car_did_what_it_says() {
    let o = outcome("vehicle-suspension-drop");
    let mut labels = labels(&o);
    assert_eq!(
        labels.split_off(21),
        [
            "first spring's compression at rest, thousandths of a metre",
            "first tyre's squash at rest at 220 kPa, thousandths of a metre",
            "first tyre's squash at rest at 55 kPa, thousandths of a metre",
            "rim strikes of the first wheel after the softer tyres took the load at rest",
            "rim strikes of the first wheel after a metre's drop at 55 kPa",
            "first wheel on its rim after that drop (1) or not (0)",
            "first spring's compression a second after the pressure came back, thousandths of a metre",
            "speed after three seconds, thousandths of a metre per second",
            "greatest upward speed of the body over the strip, thousandths of a metre per second",
            "least upward speed of the body over the strip, thousandths of a metre per second",
            "speed at the end of the braking, thousandths of a metre per second",
            "problems",
        ],
        "{labels:?}"
    );
    assert_eq!(
        labels,
        [
            "tick 0",
            "tick 60",
            "tick 120",
            "tick 180",
            "quarter pressure",
            "tick 240",
            "lifted",
            "tick 300",
            "tick 360",
            "tick 420",
            "pressure back",
            "tick 480",
            "full throttle",
            "tick 540",
            "tick 600",
            "tick 660",
            "steering",
            "tick 720",
            "braking",
            "tick 780",
            "tick 840",
        ],
        "{labels:?}"
    );
    let got: Vec<&str> = o.hashes[..21].iter().map(|(_, h)| h.as_str()).collect();
    assert_eq!(got, SUSPENSION_HASHES, "golden hash changed");
    // The springs carry the car (a quarter of 1200 kg on 36000 newtons per metre: 82 mm), the
    // tyres their load, nearly three times as much at a quarter of the pressure and no rim
    // strike for it; the metre's drop at that pressure strikes the rim once and the wheel is
    // off it again at rest; the pressure coming back leaves the spring where it was; the car
    // drives at the speed its forces predict, is thrown up by the strip and settles again,
    // and stops.
    let compression: i64 = o.hashes[21].1.parse().unwrap();
    assert!((81..=84).contains(&compression), "{compression}");
    let squash: i64 = o.hashes[22].1.parse().unwrap();
    assert!((13..=15).contains(&squash), "{squash}");
    let soft: i64 = o.hashes[23].1.parse().unwrap();
    assert!((36..=42).contains(&soft), "{soft}");
    assert_eq!(o.hashes[24].1, "0", "{:?}", o.hashes[24]);
    assert_eq!(o.hashes[25].1, "1", "{:?}", o.hashes[25]);
    assert_eq!(o.hashes[26].1, "0", "{:?}", o.hashes[26]);
    let back: i64 = o.hashes[27].1.parse().unwrap();
    assert!((back - compression).abs() <= 3, "{back} vs {compression}");
    // Less than the closed form's 7.0 m/s (7.3 without the spin its wheels gain): over the
    // strip the car is airborne twice for half a second, without the engine's thrust and
    // under a drag of 40 N per (m/s)^2.
    let speed: i64 = o.hashes[28].1.parse().unwrap();
    assert!((6_600..=7_100).contains(&speed), "{speed}");
    let up: i64 = o.hashes[29].1.parse().unwrap();
    assert!((50..=1_500).contains(&up), "{up}");
    let down: i64 = o.hashes[30].1.parse().unwrap();
    assert!((-1_000..=0).contains(&down), "{down}");
    let stopped: i64 = o.hashes[31].1.parse().unwrap();
    assert!(stopped.abs() <= 50, "{stopped}");
    assert_eq!(o.hashes[32].1, "", "{:?}", o.hashes[32]);
}

#[test]
fn the_vehicles_scene_hashes_are_pinned_and_the_car_did_what_it_says() {
    let o = outcome("vehicles-straight-turn-stop");
    let mut labels = labels(&o);
    assert_eq!(
        labels.split_off(18),
        [
            "speed after three seconds, thousandths of a metre per second",
            "heading after the turn, thousandths of a degree",
            "steer of the first wheel at half the narrowed lock, thousandths of a degree",
            "speed at the end of the braking, thousandths of a metre per second",
            "base height at the end, thousandths of a metre",
            "problems"
        ],
        "{labels:?}"
    );
    // Ticks 0 and 60, the command at tick 60, then every 60 with a command between, and the
    // removal at 660 before the last checkpoint.
    assert_eq!(
        labels,
        [
            "tick 0",
            "tick 60",
            "full throttle",
            "tick 120",
            "tick 180",
            "tick 240",
            "steering",
            "tick 300",
            "lock narrowed",
            "tick 360",
            "braking",
            "tick 420",
            "tick 480",
            "tick 540",
            "tick 600",
            "tick 660",
            "vehicle removed",
            "tick 720",
        ],
        "{labels:?}"
    );
    let got: Vec<&str> = o.hashes[..18].iter().map(|(_, h)| h.as_str()).collect();
    assert_eq!(got, VEHICLES_HASHES, "golden hash changed");
    // The closed form after three seconds (7.0 m/s with the wheels' spin, within a tenth), a
    // left turn, half the narrowed lock, a standstill, the body on its collider, and nothing
    // gone wrong.
    let straight: i64 = o.hashes[18].1.parse().unwrap();
    assert!((6_600..=7_400).contains(&straight), "{straight}");
    let turned: i64 = o.hashes[19].1.parse().unwrap();
    assert!((20_000..=80_000).contains(&turned), "{turned}");
    let steer: i64 = o.hashes[20].1.parse().unwrap();
    assert!((14_990..=15_010).contains(&steer), "{steer}");
    let stopped: i64 = o.hashes[21].1.parse().unwrap();
    assert!(stopped.abs() <= 50, "{stopped}");
    let base: i64 = o.hashes[22].1.parse().unwrap();
    assert!(base.abs() <= 20, "{base}");
    assert_eq!(o.hashes[23].1, "", "{:?}", o.hashes[23]);
}

/// The tracked scene's checkpoints: tick 0, tick 60, and every 60 of the ten seconds with
/// each command between. They move only when the Rapier version moves (the root `Cargo.toml`)
/// or when vehicles, the tick or the commands change on purpose: re-pin them then, natively
/// and in CI's `wasm-hash` job. Pinned 2026-12-22, when the scene came with the tracks of
/// `docs/design/vehicle-dynamics.md`, *Tracks*.
const TRACKED_HASHES: [&str; 16] = [
    "3ac94900bccdcbdf",
    "a5c027fc94fe7bc1",
    "973b7a49f0cb720c",
    "72a9f519b0d93d1d",
    "f83249cce792ede6",
    "e39955d54f6abf38",
    "c855ece06551b5aa",
    "ddad789628fbcf3e",
    "34dcd07ec4a673e4",
    "c128987a59289acc",
    "589ff67cd84dfb6b",
    "21d8dac899c7e404",
    "e29d510f12512f09",
    "5c56c4906a462c1b",
    "b37ae49fe57b71fe",
    "1166aff03c2a66ce",
];

#[test]
fn the_tracked_scene_hashes_are_pinned_and_the_machine_did_what_it_says() {
    let o = outcome("tracked-turn");
    let mut labels = labels(&o);
    assert_eq!(
        labels.split_off(16),
        [
            "heading after the pivot, thousandths of a degree",
            "speed after two seconds straight, thousandths of a metre per second",
            "left band's sprocket after two seconds, thousandths of a metre per second",
            "right band's sprocket after two seconds, thousandths of a metre per second",
            "heading turned at half a steer, thousandths of a degree",
            "speed at the end of the braking, thousandths of a metre per second",
            "problems"
        ],
        "{labels:?}"
    );
    assert_eq!(
        labels,
        [
            "tick 0",
            "tick 60",
            "pivot",
            "tick 120",
            "braking",
            "tick 180",
            "full throttle",
            "tick 240",
            "tick 300",
            "half steer",
            "tick 360",
            "tick 420",
            "braking",
            "tick 480",
            "tick 540",
            "tick 600",
        ],
        "{labels:?}"
    );
    let got: Vec<&str> = o.hashes[..16].iter().map(|(_, h)| h.as_str()).collect();
    assert_eq!(got, TRACKED_HASHES, "golden hash changed");
    // A pivot of 33.5 degrees, 10.7 m/s with both bands laying 10.9, a turn towards the
    // slowed band, a standstill, and nothing gone wrong.
    let pivoted: i64 = o.hashes[16].1.parse().unwrap();
    assert!((15_000..=60_000).contains(&pivoted), "{pivoted}");
    let straight: i64 = o.hashes[17].1.parse().unwrap();
    assert!((10_500..=12_500).contains(&straight), "{straight}");
    let left: i64 = o.hashes[18].1.parse().unwrap();
    assert!((left - straight).abs() <= straight / 10, "{left}");
    let right: i64 = o.hashes[19].1.parse().unwrap();
    assert!((right - straight).abs() <= straight / 10, "{right}");
    let turned: i64 = o.hashes[20].1.parse().unwrap();
    assert!((1_000..=40_000).contains(&turned), "{turned}");
    let stopped: i64 = o.hashes[21].1.parse().unwrap();
    assert!(stopped.abs() <= 50, "{stopped}");
    assert_eq!(o.hashes[22].1, "", "{:?}", o.hashes[22]);
}

/// The slope scene's checkpoints: each car's tick 0, tick 60, the throttle, and every 60 of
/// the twelve seconds it drives (the climb, then the fail). They move only when the Rapier
/// version moves (the root `Cargo.toml`) or when vehicles, the terrain's height field, the
/// tick or the commands change on purpose: re-pin them then, natively and in CI's
/// `wasm-hash` job. Re-pinned on 2026-12-05, when the scene came onto the wheel model of
/// step 1, and on 2026-12-04 for the tyre forces of step 2: its car's tyres grip from their
/// slip (a peak of about the friction over their load: no limit here, the engine's force is,
/// at 18.95 degrees), and it still climbs the 12-degree ramp and stands on the 25-degree one.
/// Re-pinned 2026-12-23, first moved where a brake brings a vehicle to a stand or holds one
/// there: a braked tyre holds its place (`docs/design/vehicle-dynamics.md`). What it does at
/// speed is as before, to the bit.
const SLOPE_HASHES: [&str; 30] = [
    "a1d7da827f897534",
    "e93ab1726dfc32a5",
    "d0a2aa31a71ccde5",
    "047d28dd96adbc79",
    "664049f9105ca44d",
    "5e3cee9e9ed6b00d",
    "ef3d8ab9fd7081e6",
    "fe01ccab9dce680c",
    "a5b5e014fb8593ca",
    "3cc9ef3e63d8adfc",
    "981c77be4fc03f6f",
    "9a6f0a101598d3b1",
    "174a869879ab3876",
    "09e9f9870bbf1e5a",
    "bfbeb1045d416730",
    "078cdd598de94342",
    "ee1fd7eef5d25d79",
    "1649eaaab9a1aab9",
    "0a43b09838eafcc7",
    "df4f1b1d413ea94b",
    "58b4137a4fe6b91f",
    "59b06e7efda061f1",
    "d54304f4c1707774",
    "201b2b3ec1ffb60b",
    "5f47b4f7cc8928fc",
    "ea492d5df86514b9",
    "4e4ac226d8d483d8",
    "5c08ef02537b9cc6",
    "ea7e3566fe702d5f",
    "107f68791466fda5",
];

/// The soft-ground scene's (`vehicle-soft-ground`) hashes: tick 0, tick 60, the throttle,
/// every 60 of the drive to tick 600 with a mark after each command, and the second run's
/// tick 60.
const SOFT_GROUND_HASHES: usize = 15;

/// The native hashes of the soft-ground scene (`vehicle-soft-ground`).
/// Re-pinned 2026-12-10: a wheel's strut is stepped once the tyres' grip is known, so its
/// mount takes the body's true acceleration (before, a car that turned or braked seemed to
/// roll or to pitch where it did not, and the two struts of an axle shared their load
/// wrongly: `gamecraft-sim`'s `tests/it/limit_circle.rs`); only the pin of tick 0 is that of
/// before.
/// Re-pinned 2026-12-23, first moved where a brake brings a vehicle to a stand or holds one
/// there: a braked tyre holds its place (`docs/design/vehicle-dynamics.md`). What it does at
/// speed is as before, to the bit.
const SOFT_GROUND_PINS: [&str; SOFT_GROUND_HASHES] = [
    "ed4da7649ee26569",
    "c13c765cabc7517a",
    "b3b9b7cba3b4e146",
    "509456b5a333048c",
    "aec8cce8b00836ae",
    "41688bb33c4afbc5",
    "4abfde5c4892f6f9",
    "e5d7d85d5de9f8ab",
    "5381491e18aa3e46",
    "e4e3745cb8404a02",
    "df13fff733871a38",
    "3f6ca4dc69891ff2",
    "d313a2ef5ec449a1",
    "0cc3a5b840d818bf",
    "18aa35379ff27fe4",
];

/// The soft-ground scene (`vehicle-soft-ground`, `docs/design/vehicle-dynamics.md`, *Step
/// 4*): the car sinks 3 cm into mud standing still, drives slower than on a road while
/// its wheels compact their ruts, reads a self-aligning moment out of its turn, stops in its
/// own ruts compacting nothing, and the kept document has the layer for the next run.
#[test]
fn the_soft_ground_scene_hashes_are_pinned_and_the_car_sinks_drives_and_keeps_its_ruts() {
    let o = outcome("vehicle-soft-ground");
    let mut labels = labels(&o);
    let readings = labels.split_off(SOFT_GROUND_HASHES);
    assert_eq!(
        readings,
        [
            "the sinkage of the third wheel after a second standing, thousandths of a metre",
            "the pressure the third wheel puts on the mud, pascals",
            "what the mud leaves of the third wheel's grip, thousandths",
            "speed after three seconds at full throttle, thousandths of a metre per second",
            "the self-aligning moment of the outer front wheel a second into the turn, thousandths of a newton-metre",
            "the sinkage of the fourth wheel a second into the turn, thousandths of a metre",
            "speed at the end of the braking, thousandths of a metre per second",
            "the compaction of the third wheel standing in its rut, thousandths of a newton",
            "the rut under the fourth wheel where it stopped, thousandths of a metre",
            "the cells of the layer where the car stopped",
            "the cells the kept document has",
            "the rut under the ground where the car started, thousandths of a metre",
            "the cells of the second run after a second",
            "problems",
        ],
        "{readings:?}"
    );
    let expected: Vec<String> = [
        "tick 0",
        "tick 60",
        "full throttle",
        "tick 120",
        "tick 180",
        "tick 240",
        "turning",
        "tick 300",
        "tick 360",
        "braking",
        "tick 420",
        "tick 480",
        "tick 540",
        "tick 600",
        "the kept document's second run, tick 60",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    assert_eq!(labels, expected, "{labels:?}");
    let got: Vec<&str> = o.hashes[..SOFT_GROUND_HASHES]
        .iter()
        .map(|(_, h)| h.as_str())
        .collect();
    assert_eq!(got, SOFT_GROUND_PINS, "golden hash changed: {got:#?}");
    let values: Vec<&str> = o.hashes[SOFT_GROUND_HASHES..]
        .iter()
        .map(|(_, v)| v.as_str())
        .collect();
    assert_eq!(values[0], "30", "{}", values[0]);
    assert_eq!(values[1], "130516", "{}", values[1]);
    assert_eq!(values[2], "567", "{}", values[2]);
    // Re-pinned 2026-12-10 with the hashes: a millimetre more of rut, the turn and the stop
    // having put the loads where the closed form says.
    assert_eq!(values[8], "30", "{}", values[8]);
    // The kept document has the layer the run left, and the next run starts from it.
    assert_eq!(values[9], values[10], "the kept document lost cells");
    assert_eq!(values[12], values[10], "the second run lost cells");
    assert_eq!(values[11], "30", "{}", values[11]);
    assert_eq!(values[13], "", "{}", values[13]);
}

/// The loose-soil scene's (`vehicle-loose-soil`) hashes: tick 0, tick 60, the throttle and
/// every 60 of the drive to tick 660.
const LOOSE_SOIL_HASHES: usize = 13;

/// The native hashes of the loose-soil scene (`vehicle-loose-soil`), pinned 2026-12-21,
/// the day the scene was written. Re-pinned the same day: a wheel packs the loose soil its
/// rut goes through, and the ruts noted and not written are state of the running world, in
/// its hash (`docs/design/soil.md`, *Fewer writes*). Tick 0, tick 60 and the order are those
/// of before (the truck is on the road); from tick 120 it is in the heap, and what its wheels
/// packed is in the hash. The scene's readings did not move.
/// Re-pinned 2026-12-23 from the seventh on: a tyre that rests on the ground reads the face
/// under its centre (`docs/design/vehicle-dynamics.md`, step 1).
const LOOSE_SOIL_PINS: [&str; LOOSE_SOIL_HASHES] = [
    "bc0178509cf9d8cc",
    "fefa412bcddf677b",
    "493fe3848f312dbf",
    "fd46bce3c3273371",
    "eeb6540f004be664",
    "4703fd47aac4d8bc",
    "ce72adfb6f588d09",
    "aa632456027859be",
    "392ad1a4d4d792f3",
    "4d5d32fc9cac9d4b",
    "660ff5f76a466dce",
    "5f1b6c046ee8ce17",
    "09a8908940cfb06f",
];

/// The loose-soil scene (`vehicle-loose-soil`, `docs/design/soil.md`, *Loose soil under a
/// wheel*): a metre of loose earth lies over 120 m of a road, a loaded dump truck sinks
/// nothing into the road, reaches the heap, sinks into it to its tyres' bottoms and more,
/// and goes on along it, leaving ruts.
#[test]
fn the_loose_soil_scene_hashes_are_pinned_and_the_truck_sinks_into_the_heap_and_crosses_it() {
    let o = outcome("vehicle-loose-soil");
    let mut labels = labels(&o);
    let readings = labels.split_off(LOOSE_SOIL_HASHES);
    assert_eq!(
        readings,
        [
            "how deep the earth lies at the heap's centre, thousandths of a metre",
            "the soil of the heap",
            "the ground's height at the heap's centre before the run, thousandths of a metre",
            "how soft loose earth is, as soil.inspect says",
            "the deepest sinkage of the truck's wheels on the road after a second, thousandths of a metre",
            "where the truck is after four seconds, north of its start, thousandths of a metre",
            "the deepest sinkage of the truck's wheels in the heap after four seconds, thousandths of a metre",
            "the truck's speed after ten seconds, thousandths of a metre per second",
            "the deepest sinkage of the truck's wheels in the heap after ten seconds, thousandths of a metre",
            "how far the truck went in ten seconds, thousandths of a metre",
            "the rut the truck left in the heap 6 m in, thousandths of a metre",
            "the cells of the layer where the truck drove",
            "problems",
        ],
        "{readings:?}"
    );
    let expected: Vec<String> = [
        "tick 0",
        "tick 60",
        "full throttle",
        "tick 120",
        "tick 180",
        "tick 240",
        "tick 300",
        "tick 360",
        "tick 420",
        "tick 480",
        "tick 540",
        "tick 600",
        "tick 660",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    assert_eq!(labels, expected, "{labels:?}");
    let values: Vec<&str> = o.hashes[LOOSE_SOIL_HASHES..]
        .iter()
        .map(|(_, v)| v.as_str())
        .collect();
    // A metre of earth, a metre high; nothing into the road; into the heap to the tyres'
    // bottoms and more; across it; ruts; no problems. (The scenario says so too, or it would
    // have been an error: these are the numbers it read.)
    assert!(
        (950..=1100).contains(&values[0].parse::<i64>().unwrap()),
        "{}",
        values[0]
    );
    assert_eq!(values[1], "earth", "{}", values[1]);
    assert_eq!(
        values[2], values[0],
        "the ground is as high as the earth lies"
    );
    assert_eq!(values[4], "0", "{}", values[4]);
    assert!(values[5].parse::<i64>().unwrap() > 6000, "{}", values[5]);
    assert!(values[6].parse::<i64>().unwrap() >= 50, "{}", values[6]);
    assert!(values[6].parse::<i64>().unwrap() <= 300, "{}", values[6]);
    assert!(values[7].parse::<i64>().unwrap() > 5000, "{}", values[7]);
    assert!(values[8].parse::<i64>().unwrap() >= 50, "{}", values[8]);
    assert!(values[8].parse::<i64>().unwrap() <= 300, "{}", values[8]);
    assert!(values[9].parse::<i64>().unwrap() > 60000, "{}", values[9]);
    assert!(values[10].parse::<i64>().unwrap() >= 20, "{}", values[10]);
    assert!(values[11].parse::<u64>().unwrap() >= 6, "{}", values[11]);
    assert_eq!(values[12], "", "{}", values[12]);
    let got: Vec<&str> = o.hashes[..LOOSE_SOIL_HASHES]
        .iter()
        .map(|(_, h)| h.as_str())
        .collect();
    if got != LOOSE_SOIL_PINS || LOOSE_SOIL_PINS[0] == "0000000000000000" {
        let mut pins = String::new();
        for h in &got {
            writeln!(&mut pins, "    \"{h}\",").unwrap();
        }
        panic!("golden hash changed; pins: [\n{pins}]");
    }
}

/// The compaction scene's (`vehicle-compaction`) hashes: tick 0 and the end of each of its
/// ten passes.
const COMPACTION_HASHES: usize = 11;

/// The native hashes of the compaction scene (`vehicle-compaction`), pinned 2026-12-21,
/// the day the scene was written.
const COMPACTION_PINS: [&str; COMPACTION_HASHES] = [
    "417c5493a0c9b072",
    "844902d2a69c6f67",
    "7b2b01e923c84127",
    "1f0716414ff2abfa",
    "db411f3020657c0e",
    "8e6f71f67b66d028",
    "abca7b0beb0d031c",
    "2869a43cfdee43af",
    "16970521c11c662f",
    "43a71ae558fd01c7",
    "17f0b6a59f8763cf",
];

/// The compaction scene (`vehicle-compaction`, `docs/design/soil.md`, *Compaction by
/// wheels*): the first pass of the car packs the depth of its ruts, the second a small part
/// of it, the tenth next to nothing; the run wrote its notes into the document and had no
/// problems.
#[test]
fn the_compaction_scene_hashes_are_pinned_and_each_pass_packs_less_than_the_one_before() {
    let o = outcome("vehicle-compaction");
    let mut labels = labels(&o);
    let readings = labels.split_off(COMPACTION_HASHES);
    let passes: Vec<String> = (1..=10)
        .map(|pass| format!("how deep pass {pass} packed the heap's centre, micrometres"))
        .collect();
    let mut expected_readings = passes;
    expected_readings.extend(
        [
            "the packed volume of the heap after ten passes, thousandths of a cubic metre",
            "the writes the run made",
            "the samples they changed",
            "the ground they settled, thousandths of a cubic metre",
            "problems",
        ]
        .map(str::to_owned),
    );
    assert_eq!(readings, expected_readings, "{readings:?}");
    let expected: Vec<String> = ["tick 0"]
        .into_iter()
        .map(str::to_owned)
        .chain((1..=10).map(|pass| format!("pass {pass}")))
        .collect();
    assert_eq!(labels, expected, "{labels:?}");
    let values: Vec<&str> = o.hashes[COMPACTION_HASHES..]
        .iter()
        .map(|(_, v)| v.as_str())
        .collect();
    // The first pass packs centimetres, the second at most a quarter of it and more than a
    // tenth of a millimetre, the third less than the second, the tenth next to nothing; the
    // document keeps a packed volume; no problems. (The scenario says so too, or it would
    // have been an error: these are the numbers it read.)
    let depth = |k: usize| values[k].parse::<i64>().unwrap();
    assert!((30_000..=300_000).contains(&depth(0)), "{}", values[0]);
    assert!(
        depth(1) >= 100 && depth(1) * 4 <= depth(0),
        "{} {}",
        values[0],
        values[1]
    );
    assert!(depth(2) < depth(1), "{} {}", values[1], values[2]);
    assert!(depth(9) * 20 < depth(1), "{} {}", values[1], values[9]);
    assert!(values[10].parse::<i64>().unwrap() > 1000, "{}", values[10]);
    assert!(values[11].parse::<u64>().unwrap() >= 10, "{}", values[11]);
    assert!(values[12].parse::<u64>().unwrap() >= 10, "{}", values[12]);
    assert!(values[13].parse::<i64>().unwrap() > 100, "{}", values[13]);
    assert_eq!(values[14], "", "{}", values[14]);
    let got: Vec<&str> = o.hashes[..COMPACTION_HASHES]
        .iter()
        .map(|(_, h)| h.as_str())
        .collect();
    if got != COMPACTION_PINS || COMPACTION_PINS[0] == "0000000000000000" {
        let mut pins = String::new();
        for h in &got {
            writeln!(&mut pins, "    \"{h}\",").unwrap();
        }
        panic!("golden hash changed; pins: [\n{pins}]");
    }
}

/// The drivetrain scene's (`vehicle-drivetrain`) checkpoints: each car's tick 0, tick 60,
/// the throttle and every 60 of eight seconds of driving, a tick at a time.
const DRIVETRAIN_HASHES: usize = 22;

/// The native hashes of the drivetrain scene (`vehicle-drivetrain`), two cars of eleven.
/// Re-pinned 2026-12-08: since the launch (the clutch is open until the engine reaches its
/// launch speed, then passes what the engine gives, never more than its capacity) the small
/// car starts more gently than when a slipping clutch passed its whole capacity; the pins
/// of the settle and of the first tick under the throttle are those of before.
/// Re-pinned 2026-12-10: a wheel's strut is stepped once the tyres' grip is known, so its
/// mount takes the body's true acceleration (before, a car that turned or braked seemed to
/// roll or to pitch where it did not, and the two struts of an axle shared their load
/// wrongly: `gamecraft-sim`'s `tests/it/limit_circle.rs`); only the pin of tick 0 is that of
/// before.
const DRIVETRAIN_PINS: [&str; DRIVETRAIN_HASHES] = [
    "e8351fa2f132ca1b",
    "5cee99e54c5cb765",
    "14552c5b55fa946d",
    "4c1ba6446a20a16c",
    "18ef5de728979e71",
    "88b638a94e736fce",
    "486c2d1fdd4ce570",
    "9ac74700cad9a853",
    "47d533aaa9f14253",
    "9d9fddc10c0d1a4b",
    "25c7fc4d0d7f6f5f",
    "af86c1099818cfba",
    "b4b3f198f52f0f09",
    "c22233668a7e2d49",
    "4ec356399259a9fa",
    "0af4056b0a800dbe",
    "7b61e8963b291dbe",
    "e7ad06a4a262919e",
    "42c9f4b354ae5b5b",
    "c72d948eda61353b",
    "1b4a7018473de602",
    "69dc9f6a72562c06",
];

/// The drivetrain scene (`vehicle-drivetrain`, `docs/design/vehicle-dynamics.md`, *Step 3*)
/// hashes each car's settle and eight seconds at full throttle beside a ditch, and reads each
/// at the end: with the axle open the wheel in the air spins and the car barely moves; with
/// it locked the car climbs out of the ditch.
#[test]
fn the_drivetrain_scene_hashes_are_pinned_and_the_locked_axle_climbs_out_and_the_open_one_stays() {
    let o = outcome("vehicle-drivetrain");
    let mut labels = labels(&o);
    let readings = labels.split_off(DRIVETRAIN_HASHES);
    assert_eq!(
        readings,
        [
            "open: the metres the base went in two seconds, thousandths",
            "open: the metres the base went in eight seconds, thousandths",
            "open: the tick the wheel that hung was on the ground again, from the throttle",
            "open: the engine's speed at the end, whole rpm",
            "open: the gear at the end",
            "open: the drive torque of the wheel that stood at the end, thousandths of a newton-metre",
            "open: problems",
            "locked: the metres the base went in two seconds, thousandths",
            "locked: the metres the base went in eight seconds, thousandths",
            "locked: the tick the wheel that hung was on the ground again, from the throttle",
            "locked: the engine's speed at the end, whole rpm",
            "locked: the gear at the end",
            "locked: the drive torque of the wheel that stood at the end, thousandths of a newton-metre",
            "locked: problems"
        ],
        "{readings:?}"
    );
    let mut expected: Vec<String> = Vec::new();
    for name in ["open", "locked"] {
        expected.push(format!("{name}: tick 0"));
        expected.push(format!("{name}: tick 60"));
        expected.push(format!("{name}: full throttle"));
        for tick in (120..=540).step_by(60) {
            expected.push(format!("{name}: tick {tick}"));
        }
    }
    assert_eq!(labels, expected, "{labels:?}");
    let got: Vec<&str> = o.hashes[..DRIVETRAIN_HASHES]
        .iter()
        .map(|(_, h)| h.as_str())
        .collect();
    assert_eq!(got, DRIVETRAIN_PINS, "golden hash changed: {got:#?}");
    let values: Vec<&str> = o.hashes[DRIVETRAIN_HASHES..]
        .iter()
        .map(|(_, v)| v.as_str())
        .collect();
    // Open: the wheel in the air takes the engine's torque and the car barely moves; the
    // wheel finds the ramp out of the ditch only after the two seconds (four, pinned).
    let open_slow: i64 = values[0].parse().unwrap();
    assert!(open_slow.abs() < 1500, "{open_slow}");
    let open_out: i64 = values[2].parse().unwrap();
    assert!(open_out > 120, "{open_out}");
    let open_gone: i64 = values[1].parse().unwrap();
    assert!(
        open_gone < 0,
        "it drives on, once the wheel has ground: {open_gone}"
    );
    assert_eq!(values[6], "", "{values:?}");
    // Locked: the wheel on the ground pulls, the car went more than twice as far as the
    // other one in two seconds, is out of the ditch within three and far on its way in
    // eight.
    let locked_slow: i64 = values[7].parse().unwrap();
    assert!(locked_slow < -2000, "{locked_slow}");
    assert!(
        locked_slow.abs() > 2 * open_slow.abs(),
        "{locked_slow} {open_slow}"
    );
    let locked_gone: i64 = values[8].parse().unwrap();
    assert!(locked_gone < -10_000, "{locked_gone}");
    let locked_out: i64 = values[9].parse().unwrap();
    assert!((30..=180).contains(&locked_out), "{locked_out}");
    assert_eq!(values[13], "", "{values:?}");
}

/// The slope scene (`vehicle-slope`) hashes each car's settle, the throttle and twelve
/// seconds of driving, and reads each at the end: the climb comes past the top edge and
/// rests on the plateau, the fail never comes near the top. The closed form of the limit
/// is written out in the scene ([`gamecraft_wasmcheck::slope_limit_deg`]).
#[test]
fn the_slope_scene_hashes_are_pinned_and_the_car_climbed_the_one_and_not_the_other() {
    let o = outcome("vehicle-slope");
    let mut labels = labels(&o);
    let readings = labels.split_off(SLOPE_HASHES.len());
    assert_eq!(
        readings,
        [
            "climb: the furthest the base came up the ramp, thousandths of a metre in z",
            "climb: the tick the base passed the top edge by 4 m, from the throttle",
            "climb: the base's z at the end, thousandths of a metre",
            "climb: the base's height at the end, thousandths of a metre",
            "climb: the speed at the end, thousandths of a metre per second",
            "climb: problems",
            "fail: the furthest the base came up the ramp, thousandths of a metre in z",
            "fail: the tick the base passed the top edge by 4 m, from the throttle",
            "fail: the base's z at the end, thousandths of a metre",
            "fail: the base's height at the end, thousandths of a metre",
            "fail: the speed at the end, thousandths of a metre per second",
            "fail: problems"
        ],
        "{readings:?}"
    );
    let mut expected: Vec<String> = Vec::new();
    for name in ["climb", "fail"] {
        expected.extend(
            [
                "tick 0",
                "tick 60",
                "full throttle",
                "tick 120",
                "tick 180",
                "tick 240",
                "tick 300",
                "tick 360",
                "tick 420",
                "tick 480",
                "tick 540",
                "tick 600",
                "tick 660",
                "tick 720",
                "tick 780",
            ]
            .iter()
            .map(|label| format!("{name}: {label}")),
        );
    }
    assert_eq!(labels, expected, "{labels:?}");
    let got: Vec<&str> = o.hashes[..SLOPE_HASHES.len()]
        .iter()
        .map(|(_, h)| h.as_str())
        .collect();
    assert_eq!(got, SLOPE_HASHES, "golden hash changed: {got:#?}");
    // The limit in closed form: the engine's 4000 N against 1200 kg, g, the rolling
    // resistance 0.015 and a grip that holds it, which is no limit here (18.95 degrees: `sin
    // theta` = 4000 / (1200 x 9.81) - 0.015 = 0.32479; a driven tyre holds its peak, the
    // friction over the rear axle's load, well over the engine's share); the two ramps are
    // 12 and 25 degrees.
    let limit = gamecraft_wasmcheck::slope_limit_deg();
    assert!((18.9..=19.0).contains(&limit), "{limit}");
    let climb: i64 = o.hashes[30].1.parse().unwrap();
    // Past the top edge (z -20) by 4 m or more, and on the plateau at the end.
    assert!(climb <= -24_000, "{climb}");
    assert_ne!(o.hashes[31].1, "never", "{:?}", o.hashes[31]);
    let climb_tick: i64 = o.hashes[31].1.parse().unwrap();
    assert!((300..=660).contains(&climb_tick), "{climb_tick}");
    let climb_end: i64 = o.hashes[32].1.parse().unwrap();
    assert!(climb_end <= -24_000, "{climb_end}");
    let climb_height: i64 = o.hashes[33].1.parse().unwrap();
    // 40 m of run at 12 degrees rise 8.51 m; the base a wheel's reach over it, less the sag.
    assert!((8_990..=9_160).contains(&climb_height), "{climb_height}");
    let climb_speed: i64 = o.hashes[34].1.parse().unwrap();
    assert!(climb_speed > 1_000, "{climb_speed}");
    assert_eq!(o.hashes[35].1, "", "{:?}", o.hashes[35]);
    let fail: i64 = o.hashes[36].1.parse().unwrap();
    // Never within 4 m of the top edge.
    assert!(fail >= -16_000, "{fail}");
    assert_eq!(o.hashes[37].1, "never", "{:?}", o.hashes[37]);
    let fail_end: i64 = o.hashes[38].1.parse().unwrap();
    assert!(fail_end >= -16_000, "{fail_end}");
    let fail_height: i64 = o.hashes[39].1.parse().unwrap();
    // The plateau rises 18.65 m at 25 degrees: the car is far below it.
    assert!(fail_height <= 9_000, "{fail_height}");
    assert_eq!(o.hashes[41].1, "", "{:?}", o.hashes[41]);
}

/// The guards on their graphs (`behaviour-graph`) hash the problems of the start, every ten
/// ticks for six seconds, and at tick 30 what `ai.inspect` says of each one's graph.
#[test]
fn the_behaviour_graph_scenario_hashes_the_start_the_ticks_and_the_graphs() {
    let mut expected = vec!["problems at start".to_owned(), "tick 0".to_owned()];
    expected.extend((1..=6).map(|i| format!("tick {}", i * 10)));
    // What `ai.inspect` says comes after the checkpoint of tick 30.
    expected.splice(
        5..5,
        [
            "own's graph".to_owned(),
            "twin's graph".to_owned(),
            "sentry's graph".to_owned(),
            "nobody's graph".to_owned(),
        ],
    );
    assert_eq!(labels(&outcome("behaviour-graph")), expected);
}

#[test]
fn the_courier_playthrough_wins_and_hashes_every_second_to_280_s() {
    let o = outcome("courier-playthrough");
    assert_eq!(o.hashes.len(), 280 + 1 + 1, "{:?}", labels(&o));
    assert_eq!(o.hashes[279].0, "tick 16740");
    let (label, won) = o.hashes.last().unwrap();
    assert_eq!(label, "objective parcels");
    assert_eq!(won, "done");
}

#[test]
fn the_save_resume_scenario_compares_each_tick() {
    let save_resume = outcome("save-resume");
    assert_eq!(save_resume.hashes.len(), 121);
    assert_eq!(save_resume.hashes.first().unwrap().0, "saved at tick 15");
    assert_eq!(save_resume.hashes.last().unwrap().0, "tick 135");
}

/// The checkpoints of `recoil-and-sway`, pinned natively on 2026-12-06 (`docs/design/
/// ballistics.md`, *Recoil*, *The sway of the sight line*): a burst of fifteen rounds with a
/// kick of 2 mrad a shot, the trigger let go, and the breath held and let go. They move only
/// when the recoil, the wander, the breath, the commands or the maths they are made of change:
/// re-pin them then, natively and in CI's `wasm-hash` job. Re-pinned 2026-12-07: every state
/// hash stands; the hashes of the shooter's `sim.state` entry moved because it says
/// `muzzle_velocity_mps` since the barrel (`decisions.md`, 2026-12-07).
#[test]
fn recoil_and_sway_hashes_as_pinned() {
    let o = outcome("recoil-and-sway");
    let pinned = [
        ("tick 16", "7d3808fc81a11331"),
        ("kick and sway at tick 16", "4fea161d69495a28"),
        ("tick 31", "42b47dce822b5e50"),
        ("kick and sway at tick 31", "ea8b9af239bc96fd"),
        ("tick 46", "89c92754748d3a21"),
        ("kick and sway at tick 46", "6b6756003b53cbdc"),
        ("tick 61", "390b6c0235dd788f"),
        ("kick and sway at tick 61", "3c03a1b54b3e6399"),
        ("tick 76", "5d196db38e4016d8"),
        ("kick and sway at tick 76", "73f1650b35022cf0"),
        ("tick 91", "ff617a5710bbc1c0"),
        ("kick and sway at tick 91", "81a25c50ebed23f4"),
        ("shots", "370f926972297284"),
        ("kicks", "1bd08a2778430d52"),
        ("tick 106", "f04b62e6eaa50e9f"),
        ("breath held, tick 136", "0329e11dabc90560"),
        ("held", "be3565cd5f29afbb"),
        ("breath let go, tick 196", "f041de492eadec3d"),
        ("let go", "d4d9f7d124463b3f"),
    ];
    let got: Vec<(&str, &str)> = o
        .hashes
        .iter()
        .map(|(label, hash)| (label.as_str(), hash.as_str()))
        .collect();
    assert_eq!(
        got,
        pinned,
        "{}",
        o.hashes
            .iter()
            .map(|(label, hash)| format!("        (\"{label}\", \"{hash}\"),"))
            .collect::<Vec<_>>()
            .join("\n")
    );
}

/// The handbrake-turn scene's (`handbrake-turn`) hashes: tick 0, tick 60, the throttle, every
/// 60 of the drive to tick 300, the turn, ticks 360 and 420, the release, every 60 of it to
/// tick 600, the brake and every 60 to tick 840.
const HANDBRAKE_TURN_HASHES: usize = 19;

/// The native hashes of the handbrake-turn scene (`handbrake-turn`).
/// Re-pinned 2026-12-10: a wheel's strut is stepped once the tyres' grip is known, so its
/// mount takes the body's true acceleration (before, a car that turned or braked seemed to
/// roll or to pitch where it did not, and the two struts of an axle shared their load
/// wrongly: `gamecraft-sim`'s `tests/it/limit_circle.rs`); only the pin of tick 0 is that of
/// before.
/// Re-pinned 2026-12-23, first moved where a brake brings a vehicle to a stand or holds one
/// there: a braked tyre holds its place (`docs/design/vehicle-dynamics.md`). What it does at
/// speed is as before, to the bit.
const HANDBRAKE_TURN_PINS: [&str; HANDBRAKE_TURN_HASHES] = [
    "898e8da9e32a8719",
    "48a958c49aea0a65",
    "c4893523761d810e",
    "743504c20609a2cb",
    "81439b24587c7493",
    "04e472c9788e945b",
    "743b4451bc51a5a5",
    "15e342a3dc5294ea",
    "40e2dc7eedf70108",
    "e280b374b0bc7a75",
    "cbfb832f653034ac",
    "99f2f635bba89bf5",
    "2ae96c3b5b6a1777",
    "d99c889fcc13ef90",
    "9bc08ff47b21127c",
    "43f4f9f4e7801f1f",
    "cd11d448439bb729",
    "713d39dfb6a73bc7",
    "457d94f2a9d20b45",
];

/// The handbrake-turn scene (`handbrake-turn`, `docs/design/vehicle-dynamics.md`, *Step 8*):
/// two cars turn, the one on the handbrake further; the plain car's steering comes home when
/// let go; both stop; the hashes are those of the day the scene was written.
#[test]
fn the_handbrake_turn_scene_hashes_are_pinned_and_the_tail_swings() {
    let o = outcome("handbrake-turn");
    let mut labels = labels(&o);
    let readings = labels.split_off(HANDBRAKE_TURN_HASHES);
    assert_eq!(
        readings,
        [
            "speed after four and a half seconds at full throttle, thousandths of a metre per second",
            "heading the plain car turned in the second and a half of the handbrake, thousandths of a degree",
            "heading the handbrake car turned in its second and a half, thousandths of a degree",
            "steer of the plain car three seconds after it was let go, thousandths of a degree",
            "steer of the handbrake car three seconds after it was let go, thousandths of a degree",
            "speed of the plain car at the end of the braking, thousandths of a metre per second",
            "speed of the handbrake car at the end of the braking, thousandths of a metre per second",
            "problems",
        ],
        "{readings:?}"
    );
    let expected: Vec<String> = [
        "tick 0",
        "tick 60",
        "full throttle",
        "tick 120",
        "tick 180",
        "tick 240",
        "tick 300",
        "turning",
        "tick 360",
        "tick 420",
        "let go",
        "tick 480",
        "tick 540",
        "tick 600",
        "braking",
        "tick 660",
        "tick 720",
        "tick 780",
        "tick 840",
    ]
    .iter()
    .map(|label| (*label).to_owned())
    .collect();
    assert_eq!(labels, expected);
    let got: Vec<&str> = o.hashes.iter().map(|(_, h)| h.as_str()).collect();
    assert_eq!(
        &got[..HANDBRAKE_TURN_HASHES],
        &HANDBRAKE_TURN_PINS,
        "{got:?}"
    );
}

/// The vehicle damage scene's (`vehicle-damage`) checkpoints: tick 0, after each command and
/// every second to the seventh.
const VEHICLE_DAMAGE_HASHES: usize = 14;

/// The native hashes of the vehicle damage scene (`vehicle-damage`).
const VEHICLE_DAMAGE_PINS: [&str; VEHICLE_DAMAGE_HASHES] = [
    "dbae0def9ccbce03",
    "2838ab726925b9a0",
    "171ab64725ecfefa",
    "8e01f2e38d0bbe7b",
    "6f8347ada86c00ba",
    "c0159a10df275775",
    "6f7e90042e26f85e",
    "2efe530b12edd791",
    "446dd06c58bdbd8c",
    "1e68f5d3bdf869a3",
    "88184441d4b6c85e",
    "aec0d8e715cc07ec",
    "2c5061c3b737728e",
    "0b23f3e58e185e37",
];

/// The vehicle damage scene (`vehicle-damage`, `docs/design/physics.md`, *Vehicle damage*):
/// a heavy round kills the engine and the car stays under an open throttle, a pistol-class
/// round flattens the rear-left tyre, the engine mended the car drives and pulls to the left,
/// and every zone mended it brakes.
#[test]
fn the_vehicle_damage_scene_hashes_are_pinned_a_dead_engine_stays_and_a_flat_tyre_pulls() {
    let o = outcome("vehicle-damage");
    let mut labels = labels(&o);
    let readings = labels.split_off(VEHICLE_DAMAGE_HASHES);
    assert_eq!(
        readings,
        [
            "the metres the base went with a dead engine under an open throttle, thousandths",
            "the metres the base went left in four seconds on a flat rear-left tyre, thousandths",
            "the metres the base went in four seconds on a flat rear-left tyre, thousandths",
            "whether the engine ran again once mended, with the tyre still flat",
            "the speed at the end of the drive, thousandths of a metre per second",
            "6 events",
        ],
        "{readings:?}"
    );
    assert_eq!(
        labels,
        [
            "tick 0",
            "driver seated",
            "tick 1",
            "the heavy round fired, the throttle open",
            "tick 60",
            "the pistol round fired",
            "tick 120",
            "engine mended",
            "tick 180",
            "tick 240",
            "tick 300",
            "tick 360",
            "every zone mended",
            "tick 420",
        ],
        "{labels:?}"
    );
    let got: Vec<&str> = o.hashes[..VEHICLE_DAMAGE_HASHES]
        .iter()
        .map(|(_, h)| h.as_str())
        .collect();
    assert_eq!(got, VEHICLE_DAMAGE_PINS, "golden hash changed: {got:#?}");
    let values: Vec<&str> = o.hashes[VEHICLE_DAMAGE_HASHES..]
        .iter()
        .map(|(_, v)| v.as_str())
        .collect();
    let dead: i64 = values[0].parse().unwrap();
    assert!(
        dead.abs() < 100,
        "a dead engine: {dead} thousandths of a metre"
    );
    let left: i64 = values[1].parse().unwrap();
    assert!(left < -5, "a flat rear-left tyre pulls to the left: {left}");
    let went: i64 = values[2].parse().unwrap();
    assert!(went < -1000, "it drives once the engine is mended: {went}");
    assert_eq!(values[3], "true", "{}", values[3]);
}

/// The vehicle wear scene's (`vehicle-wear`) checkpoints: tick 0, after each command and
/// every second of the first run to the second, the kept document, and every second of the
/// kept world's run to the tenth. Twenty until 2026-12-20, when a kept world began to keep its
/// seats: the driver is no longer seated again by hand after the keep.
const VEHICLE_WEAR_HASHES: usize = 19;

/// The native hashes of the vehicle wear scene (`vehicle-wear`), written on 2026-12-20 on
/// the step as it was then, and written again the same day for the kept seats
/// (`docs/decisions.md`, 2026-12-20: a kept world keeps who sits in which seat). Of the pins,
/// the kept document's is another (its text has the driver's seat), that of the kept world
/// started again is what the driver's getting in again used to give (the same state, to the
/// bit), and that mark is gone with the event it raised; every pin of the kept world's run
/// after it stands.
const VEHICLE_WEAR_PINS: [&str; VEHICLE_WEAR_HASHES] = [
    "bed4813db0db713f",
    "e5794befbe2171cc",
    "815d40b064f9d228",
    "d49f11814f4de2b3",
    "a5f556cbf7989d79",
    "53e3894573848051",
    "de1b4b722e207e73",
    "1fde350fc653fc8a",
    "ff51be7fc23eb4f2",
    "c294ffd337695106",
    "5ed13b2cdf57ae75",
    "fd45bec8211e6042",
    "ee2f1760563a0515",
    "bae8a9caf3cc4ecc",
    "09eec2248b600776",
    "f3f2782f2c2abfd2",
    "ac8579fb7a547b62",
    "bac66510815cdeeb",
    "86247c7ea402b2a2",
];

/// The vehicle wear scene (`vehicle-wear`, `docs/design/physics.md`, *Partial damage*): an
/// engine hurt to the share its curve says and a punctured tyre are kept by `sim.stop`, the
/// kept world reads them to the bit and drives on, and its tyre runs out of air once, on the
/// tick the closed form names.
#[test]
fn the_vehicle_wear_scene_hashes_are_pinned_and_the_kept_tyre_runs_out_once() {
    let o = outcome("vehicle-wear");
    let mut labels = labels(&o);
    let mut readings = labels.split_off(VEHICLE_WEAR_HASHES);
    let events = readings.pop().expect("the events of the kept world");
    assert!(events.ends_with(" events of the kept world"), "{events}");
    assert_eq!(
        readings,
        [
            "the engine's torque left after the heavy round, thousandths",
            "the rear-left tyre's air when the run was kept, thousandths of a kilopascal",
            "the tick the rear-left tyre ran out of air in the kept world",
            "the metres the base went in ten seconds of the kept world, thousandths",
            "the speed at the end of the kept world's run, thousandths of a metre per second",
            "the seat the kept world starts its driver in",
        ],
        "{readings:?}"
    );
    assert_eq!(
        labels,
        [
            "tick 0",
            "driver seated",
            "tick 1",
            "the rounds fired, the throttle open",
            "run: tick 60",
            "run: tick 120",
            "the kept document",
            "the kept world, started again",
            "the throttle open again",
            "kept: tick 60",
            "kept: tick 120",
            "kept: tick 180",
            "kept: tick 240",
            "kept: tick 300",
            "kept: tick 360",
            "kept: tick 420",
            "kept: tick 480",
            "kept: tick 540",
            "kept: tick 600",
        ],
        "{labels:?}"
    );
    let got: Vec<&str> = o.hashes[..VEHICLE_WEAR_HASHES]
        .iter()
        .map(|(_, h)| h.as_str())
        .collect();
    if got != VEHICLE_WEAR_PINS {
        let mut pins = String::new();
        for h in &got {
            writeln!(&mut pins, "    \"{h}\",").unwrap();
        }
        panic!("golden hash changed; pins: [\n{pins}]");
    }
    let values: Vec<&str> = o.hashes[VEHICLE_WEAR_HASHES..]
        .iter()
        .map(|(_, v)| v.as_str())
        .collect();
    let torque: i64 = values[0].parse().unwrap();
    assert!(
        (600..1000).contains(&torque),
        "the engine keeps some of its torque: {torque}"
    );
    let air: i64 = values[1].parse().unwrap();
    assert!(
        (100_000..220_000).contains(&air),
        "the tyre still has air when the run is kept: {air}"
    );
    // The closed form: the air the document kept at 20 kPa/s, in ticks of a sixtieth.
    let ticks = (air as f64 / 1000.0 / (20.0 / 60.0)).ceil() as i64;
    assert_eq!(values[2].parse::<i64>().unwrap(), ticks, "{}", values[2]);
    let went: i64 = values[3].parse().unwrap();
    assert!(went < -5000, "it drives on in the kept world: {went}");
    let speed: i64 = values[4].parse().unwrap();
    assert!(speed > 1000, "still moving on its flat tyre: {speed}");
    // The seat is the document's since 2026-12-20: the kept world starts its driver in it.
    assert_eq!(values[5], "driver", "{}", values[5]);
}

/// A plate's width and a band per side (`plate-width`): a hash after each of the four shots
/// and the events at the end; the story (stopped, beside, stopped, under) is checked by the
/// scenario itself.
#[test]
fn the_plate_width_scenario_stops_on_the_plate_and_the_brow_and_not_beside_them() {
    let o = outcome("plate-width");
    let mut found = labels(&o);
    let events = found.pop();
    assert_eq!(
        found,
        [
            "tick 0",
            "plate stopped",
            "thorax beside the plate",
            "helmet stopped",
            "temple open",
        ]
    );
    assert!(
        events.is_some_and(|l| l.ends_with(" events")),
        "{:?}",
        labels(&o)
    );
}

/// The surface-dries scene's (`surface-dries`) hashes: tick 0, tick 60, the rain, tick 120,
/// tick 180, the first braking, every second to tick 360, the second braking, every second to
/// tick 660, the end of the rain, every second to tick 960, tick 1020, the third braking,
/// every second to tick 1320, tick 1380, the fourth braking and every second to tick 1500.
const SURFACE_DRIES_HASHES: usize = 32;

/// The native hashes of the surface-dries scene (`surface-dries`), written on 2026-12-09 on the
/// step as it was then.
/// Re-pinned 2026-12-10: a wheel's strut is stepped once the tyres' grip is known, so its
/// mount takes the body's true acceleration (before, a car that turned or braked seemed to
/// roll or to pitch where it did not, and the two struts of an axle shared their load
/// wrongly: `gamecraft-sim`'s `tests/it/limit_circle.rs`); only the pin of tick 0 is that of
/// before.
/// Re-pinned 2026-12-20 with the water layer (`design/run-water.md`): the shower's water
/// stands in the layer's cells from the tick the rain comes on and is in the hash while it
/// does, so the pins move from the fourth on; the tyre's grip is the wetness's alone within
/// the film a cell holds, so the stops are as before.
/// Re-pinned 2026-12-23, first moved where a brake brings a vehicle to a stand or holds one
/// there: a braked tyre holds its place (`docs/design/vehicle-dynamics.md`). What it does at
/// speed is as before, to the bit.
const SURFACE_DRIES_PINS: [&str; SURFACE_DRIES_HASHES] = [
    "a0d23bc2e3d98126",
    "a142627327c0acb8",
    "08abaff13ed73563",
    "00cce3d3ec9c5429",
    "5b2976efa8f2759a",
    "69a138f6776123a4",
    "0f958bc7f473d417",
    "646ebbb414cca636",
    "46a6bbcb217266e9",
    "bec9d38aaf6c945e",
    "c950a4dbc0cfc28d",
    "737894078dea7e67",
    "71ddf9d68959c5ba",
    "2161e743ad92b170",
    "a25e37fc9876d69c",
    "a89129248c4d683c",
    "44239fb9ac7a13b8",
    "dbe997aff49a277f",
    "b4ae985c0f2481a5",
    "3d3f5264168aca56",
    "0dd73a3a361f7087",
    "2c050d8a5ae6fe52",
    "4b59925eaaecec78",
    "86979b830cc91994",
    "19bcfbb1aaef7b7d",
    "d24fbabdfad8cc70",
    "d0ed33df1ac5ee60",
    "2d4a81998df85ed5",
    "6ef9c1f237f183e1",
    "f523f8814a6ffa97",
    "2925ad86f66ffb6c",
    "209234a94a206863",
];

/// The surface-dries scene (`surface-dries`, `docs/design/vehicle-dynamics.md`, *Step 2*): the
/// ground wets by a fifth in a second, is soaked in five and dries in ten, the car stops
/// furthest on soaked ground and least on dry ground; the wetness and the grips it reads are
/// those of the day the scene was written (2026-12-09), and its hashes and its stops were
/// re-pinned on 2026-12-10, when a wheel's strut came to be stepped after the tyres' grip.
#[test]
fn the_surface_dries_scene_hashes_are_pinned_and_a_tyre_reads_the_wetness() {
    let o = outcome("surface-dries");
    let mut labels = labels(&o);
    let readings = labels.split_off(SURFACE_DRIES_HASHES);
    assert_eq!(
        readings,
        [
            "wetness of the ground a second after the rain came on, thousandths",
            "wetness in sim.state at tick 120, when the brakes came on soaked, and at ticks 960 and 1320, thousandths or absent",
            "grip of the car's front-left tyre at the start of the stop while it wets, thousandths",
            "distance of the stop while it wets, thousandths of a metre",
            "grip of the car's front-left tyre at the start of the stop soaked, thousandths",
            "distance of the stop soaked, thousandths of a metre",
            "grip of the car's front-left tyre at the start of the stop half dry, thousandths",
            "distance of the stop half dry, thousandths of a metre",
            "grip of the car's front-left tyre at the start of the stop dry, thousandths",
            "distance of the stop dry, thousandths of a metre",
            "problems",
        ],
        "{readings:?}"
    );
    let expected: Vec<String> = [
        "tick 0",
        "tick 60",
        "rain on",
        "tick 120",
        "tick 180",
        "braking while it wets",
        "tick 240",
        "tick 300",
        "tick 360",
        "tick 420",
        "braking soaked",
        "tick 480",
        "tick 540",
        "tick 600",
        "tick 660",
        "rain off",
        "tick 720",
        "tick 780",
        "tick 840",
        "tick 900",
        "tick 960",
        "tick 1020",
        "braking half dry",
        "tick 1080",
        "tick 1140",
        "tick 1200",
        "tick 1260",
        "tick 1320",
        "tick 1380",
        "braking dry",
        "tick 1440",
        "tick 1500",
    ]
    .iter()
    .map(|label| (*label).to_owned())
    .collect();
    assert_eq!(labels, expected);
    let got: Vec<&str> = o.hashes.iter().map(|(_, h)| h.as_str()).collect();
    assert_eq!(&got[..SURFACE_DRIES_HASHES], &SURFACE_DRIES_PINS, "{got:?}");
    // What the scene read: the ground a fifth wet after a second, listed only where it was
    // not as wet as the rain; the tyre's grip 0.851 when the brakes came on while it wet
    // (0.497 wet, a tick behind), 0.7 soaked, 0.895 half dry (0.352 wet by then) and 1 on
    // dry ground; and the stops 1.642 m, 1.935 m, 1.532 m and 1.391 m on 2026-12-09.
    // Re-pinned 2026-12-10 with the hashes, the struts now stepped after the grip: 1.639 m,
    // 1.932 m, 1.529 m and 1.387 m, each three or four millimetres shorter; the soaked stop
    // is 1.393 times the dry one (1.391 before), still furthest, the dry one still least.
    // Re-pinned 2026-12-20 with the water layer (design/run-water.md): its hashes, the
    // shower's water standing in the layer's cells and in the hash from the tick the rain
    // comes on; the readings are those of 2026-12-10 again, to the digit: within the film a
    // cell holds the tyre's grip is the wetness's alone, so the car stops as it did.
    assert_eq!(
        &got[SURFACE_DRIES_HASHES..],
        [
            "200",
            "200 | absent | 500 | absent",
            "851",
            "1639",
            "700",
            "1932",
            "895",
            "1529",
            "1000",
            "1387",
            "",
        ],
        "{got:?}"
    );
}

/// The rollback scene's checkpoints (`rollback_scene.rs`): every 60 ticks of peer `a`.
const ROLLBACK_HASHES: [&str; 3] = ["7b128e694a24401b", "56a29b8084282867", "11598db2d9b559ed"];

#[test]
fn the_rollback_scene_hashes_are_pinned_and_both_peers_agree_after_the_rollbacks() {
    let o = outcome("rollback-seesaw");
    let labels = labels(&o);
    assert_eq!(
        labels,
        [
            "tick 60",
            "tick 120",
            "tick 180",
            "peer a tick 180",
            "peer b tick 180",
            "one session tick 180",
            "plank angle at the end, thousandths of a degree",
            "rollbacks of a",
            "rollbacks of b",
            "resimulated ticks of a",
            "problems",
        ]
    );
    let got: Vec<&str> = o.hashes.iter().map(|(_, h)| h.as_str()).collect();
    assert_eq!(&got[..3], &ROLLBACK_HASHES, "golden hash changed");
    // The oracle: both peers, one of them after stepping again from snapshots with the
    // ball on the plank, and one session playing both characters, end on one hash (the
    // `tick 180` checkpoint is peer `a`'s the moment it stepped it, its last ticks on a
    // prediction; the settle brings the late records and the rollback corrects them).
    assert_eq!(got[4], got[3], "{got:?}");
    assert_eq!(got[5], got[3], "{got:?}");
    // The seesaw moved: the plank is off level at the end (the ball fell on its far end).
    let angle: i64 = got[6].parse().unwrap();
    assert!(angle.abs() >= 1_000, "{angle}");
    // `a` stepped on a prediction every frame (three frames of link against two of delay)
    // and again from a snapshot most frames; `b` too, less: its records are the late ones.
    let a: u64 = got[7].parse().unwrap();
    let b: u64 = got[8].parse().unwrap();
    let again: u64 = got[9].parse().unwrap();
    assert!(a > 100, "{a}");
    assert!(b >= 10, "{b}");
    assert!(again > 200, "{again}");
    assert_eq!(got[10], "", "{got:?}");
}

/// The checkpoints of `burst-between` (`rollback_scene.rs`), pinned on 2026-12-31: a charge
/// whose fuze runs and a round that flies armed while a peer steps again from a snapshot and
/// while a session is saved.
const BURST_HASHES: [&str; 14] = [
    "1fcfdb249786c01b",
    "b1eaf853cedc4af2",
    "dd2afd059a53f4ca",
    "e80fed5593dd00e2",
    "b58d68f7ae8639f1",
    "b5c2b42b1fd7b54a",
    "00c4648b24b9b399",
    "250114d51f4ac0ea",
    "57fd7fe3eed7f851",
    "9f6d281fe1f013ab",
    "a7ca2a8652f5cfa2",
    "58e2b17ad4a1b84a",
    "e50419caa6932d14",
    "b55a5c5984865d90",
];

#[test]
fn a_burst_comes_the_same_after_a_rollback_and_a_resumed_save() {
    let o = outcome("burst-between");
    let mut expected: Vec<String> = (5..=18).map(|i| format!("tick {}", i * 10)).collect();
    expected.push("bursts".to_owned());
    expected.extend((4..=9).map(|i| format!("resumed, tick {}", i * 20)));
    assert_eq!(labels(&o), expected);
    let got: Vec<&str> = o.hashes.iter().map(|(_, h)| h.as_str()).collect();
    assert_eq!(&got[..14], &BURST_HASHES, "golden hash changed");
    assert_eq!(got[14], "2", "the charge's and the shell's");
}

/// The native checkpoints of `soil-dig-dump`, pinned on 2026-12-20: three bites out of flat
/// ground (a trench, two cuts a wagon carries), the dump over a disc, a heap of clay beside
/// the trench, the answers of the soil queries, the document and the document read back, the
/// ground built in one go, and two crates that come to rest on the heap and in the trench in
/// two sessions. `cargo xtask wasm-hash` and CI's `wasm-hash` job compare them with wasm. (A
/// test that finds other values prints the pins to paste here.)
/// Re-pinned 2026-12-21 for the compaction by wheels (`docs/design/soil.md`, *Compaction by
/// wheels*): `query.soil` says of a sample its `packed_m`, `covered_m`, `compacted_m` and
/// `unwritten_m`, and `soil.inspect` its `packed_m3`, so the text of those six answers
/// changed; the ground, the document, the settle, the state hash at every tick and where the
/// crates lie are what they were.
/// The eighth, `query.ground_height`'s answer, was re-pinned the same day (batch25):
/// run-water's `runoff_depth_m` and `runoff_wetness` joined every point of that answer.
/// The ninth, `soil.inspect`'s answer, was re-pinned the same day for a soil's
/// `packed_volume_share` (`docs/design/soil.md`, *The share is the soil's own*): every soil
/// of `soils` says the share it keeps. The other pins, the state hashes among them, are what
/// they were: every soil keeps the engine's 0.8 unless a world says another.
/// The tenth, the answer of a `soil.settle` that moves nothing, was re-pinned on 2026-12-24
/// (`docs/decisions.md`, *One ground*): it said the ground lay between 0 and 0 m, without the
/// moved soil; it lies between -1 m (the wagon's first bite) and 1.056 m (the dump).
const SOIL_DIG_DUMP_HASHES: [&str; 23] = [
    "b0a232df6e302635",
    "ca6a8b16c4f699df",
    "6239f9ec0968d1ae",
    "e2d1b9b82d5145fa",
    "7e949a4548d13071",
    "d67372222ce6e91d",
    "6f27820e11ee90a8",
    "3902dcc78b220656",
    "bf516c58357766fa",
    "e9574c108e483fd4",
    "4781d95430bf5e65",
    "4781d95430bf5e65",
    "b0a232df6e302635",
    "565190421f4f8591",
    "5bf14e1c728f06f3",
    "b22fb5a7a760ef31",
    "3948abc5bf050d2b",
    "78354673939a59f3",
    "565190421f4f8591",
    "5bf14e1c728f06f3",
    "b22fb5a7a760ef31",
    "3948abc5bf050d2b",
    "78354673939a59f3",
];

/// The soil scenario (`soil-dig-dump`) hashes the ground after the edits, `height_at` round
/// what moved, eight answers, the document, the document read back and the whole build; then
/// every second of two sessions for three seconds and where their crates lie.
#[test]
fn the_soil_scenario_hashes_the_moved_ground_the_answers_the_document_and_the_crates() {
    let o = outcome("soil-dig-dump");
    let mut all = labels(&o);
    assert_eq!(
        all.split_off(13),
        [
            "tick 0",
            "tick 60",
            "tick 120",
            "tick 180",
            "crates on the heap and in the trench, tick 180",
            "tick 0",
            "tick 60",
            "tick 120",
            "tick 180",
            "crates from the saved document, tick 180",
        ],
        "{all:?}"
    );
    assert_eq!(
        all,
        [
            "ground after the edits",
            "height_at round the trench and the heaps",
            "query.soil {\"x\":8,\"z\":-10}",
            "query.soil {\"x\":4,\"z\":-10}",
            "query.soil {\"x\":-30,\"z\":20}",
            "query.soil {\"x\":40,\"z\":40}",
            "query.soil {\"x\":60,\"z\":60}",
            "query.ground_height {\"x\":-30,\"z\":20}",
            "soil.inspect {}",
            "soil.settle {\"at\":[40,40],\"radius_m\":12}",
            "document",
            "document read back",
            "ground built in one go",
        ],
        "{all:?}"
    );
    // Ground rebuilt edit by edit, and built in one go from the saved document: the same
    // bits; a document read from its text is written the same; the two sessions play the
    // same and their crates lie alike (the scenario says so, or it would have been an
    // error, as it says that they rest on the moved ground).
    assert_eq!(
        o.hashes[0].1, o.hashes[12].1,
        "a rebuild in place is not the whole build"
    );
    assert_eq!(
        o.hashes[10].1, o.hashes[11].1,
        "the document read back differs"
    );
    for tick in 0..4 {
        assert_eq!(
            o.hashes[13 + tick].1,
            o.hashes[18 + tick].1,
            "the two sessions part at tick {}",
            60 * tick
        );
    }
    assert_eq!(o.hashes[17].1, o.hashes[22].1, "the crates stand apart");
    let got: Vec<&str> = o.hashes.iter().map(|(_, h)| h.as_str()).collect();
    if got != SOIL_DIG_DUMP_HASHES || SOIL_DIG_DUMP_HASHES[0] == "0000000000000000" {
        let mut pins = String::new();
        for h in &got {
            writeln!(&mut pins, "    \"{h}\",").unwrap();
        }
        panic!("golden hash changed; pins: [\n{pins}]");
    }
}

/// The run-water scene's hashes (`scenarios::run_water`): tick 0, the spring placed, every
/// second to tick 600, the pour, every second to tick 1200, the re-grid, tick 1260, the rain
/// on and every second to tick 1560. Re-pinned 2026-12-21 for the flow over every face
/// (`design/run-water.md`, *The flow*; `decisions.md`): from tick 60 on, the first checkpoint
/// after a step of the layer; tick 0 and the spring placed are before any.
const RUN_WATER_HASHES: usize = 32;
const RUN_WATER_PINS: [&str; RUN_WATER_HASHES] = [
    "fc6935767842792c",
    "934ed2ace336a875",
    "30602c7c5fef14d0",
    "7626f8c00fdb254e",
    "d10380cb0000ccd5",
    "9a796f5f62e553e2",
    "51d9b9e40aed4efc",
    "3d17fe0e5d632394",
    "b2b86423a9e4b870",
    "e8c0b7b1bbf7b041",
    "8cbffd53e3178633",
    "e723a655d9061c4e",
    "078dce957ade9913",
    "d8588e332c6c3f63",
    "de25da6e303b7e12",
    "dfaac877aea85a8e",
    "d88d5f1a5fd6e88a",
    "12a7df19188b68a8",
    "e60ec6a2eccc0852",
    "897b876579325f59",
    "bbaa1168cdc7ba65",
    "9c62bd43aad8e72f",
    "f1b0b05e0cfd5c23",
    "bf6f0d96087a5cb3",
    "3b39c2c782b76fc7",
    "d68800dc99030bc3",
    "2f216d8e2c531212",
    "de780e8fed25d7b7",
    "2dd7b83e6e4ee5ac",
    "e8fb4d48357967ae",
    "9d64ca3d2aefdb85",
    "06a84e1e4bc82a1d",
];

#[test]
fn the_run_water_scene_hashes_are_pinned_and_the_ledger_balances() {
    let o = outcome("run-water");
    let labels = labels(&o);
    let mut expected: Vec<String> = Vec::new();
    expected.push("tick 0".to_owned());
    expected.push("spring placed".to_owned());
    for tick in (60..=600).step_by(60) {
        expected.push(format!("tick {tick}"));
    }
    expected.push("spring removed".to_owned());
    expected.push("poured".to_owned());
    for tick in (660..=1200).step_by(60) {
        expected.push(format!("tick {tick}"));
    }
    expected.push("re-gridded".to_owned());
    expected.push("tick 1260".to_owned());
    expected.push("rain on".to_owned());
    for tick in (1320..=1560).step_by(60) {
        expected.push(format!("tick {tick}"));
    }
    let readings: Vec<String> = labels[RUN_WATER_HASHES..]
        .iter()
        .map(|s| s.to_string())
        .collect();
    assert_eq!(&labels[..RUN_WATER_HASHES], &expected[..], "{labels:?}");
    assert_eq!(
        readings,
        [
            "cells with water on the ground at tick 1560, under the rain",
            "cubic metres given after the spring's ten seconds and at tick 1560, thousandths",
            "cubic metres on the ground at tick 1560, thousandths",
            "the ledger's remainder at tick 1560 (given less all it became), thousandths of a \
             cubic metre",
            "cells the kept document hands on, and the cubic metres the next run takes over at \
             tick 0, thousandths",
        ],
        "{readings:?}"
    );
    let got: Vec<&str> = o.hashes.iter().map(|(_, h)| h.as_str()).collect();
    assert_eq!(&got[..RUN_WATER_HASHES], &RUN_WATER_PINS, "{got:?}");
    // What the scene read, pinned natively on 2026-12-20: 256 cells under the rain (16 by 16
    // of 8 m), 10.000 m³ from the spring in its ten seconds and 15.638 m³ given by tick 1560
    // (the spring's ten, the pour's four and 1.638 m³ of five seconds of rain over 128 m
    // square), 15.151 m³ on the ground (half a cubic metre dried in the twenty-one seconds
    // without rain), the ledger's remainder 0, and the kept document handing its 256 cells
    // and the next run taking over the same 15.151 m³. `cargo xtask wasm-hash` compares
    // the hashes with wasm's. Re-pinned 2026-12-21 for the flow over every face
    // (`design/run-water.md`, *The flow*): the spring's water and the pour spread west and
    // north too and run off every edge of the terrain, so 14.676 m³ stands on the ground at
    // tick 1560 where 15.151 stood, and the kept document hands on the same 14.676; the rain
    // lies at one depth over all 256 cells and does not flow, so what was given is as before.
    assert_eq!(
        &got[RUN_WATER_HASHES..],
        ["256", "10000 | 15638", "14676", "0", "256 | 14676"],
        "{got:?}"
    );
}

/// The wet-dig scene's hashes (`scenarios::wet_dig`): tick 0, every second to tick 600, the
/// pit dug, every second to tick 1200. Re-pinned 2026-12-21 for the flow over every face
/// (`design/run-water.md`, *The flow*; `decisions.md`): from tick 120 on, when the rain's
/// water is over the film and first flows between cells the sweep visited one visit apart;
/// tick 0 and tick 60 are as before.
const WET_DIG_HASHES: usize = 22;
const WET_DIG_PINS: [&str; WET_DIG_HASHES] = [
    "d03f2345edfcbf80",
    "465b8218ef9cbdb7",
    "c913b24b85e6b111",
    "d165bbb03380cd28",
    "9c5aafd91294719f",
    "a3745e8692360e23",
    "d6c9de51b8abf036",
    "1ead356d33b66ee3",
    "308e041a0ddf781f",
    "4cbbed4e2b952017",
    "27143b6c70ebe273",
    "30b38f57f190f0ed",
    "090ab5f92339cd50",
    "82b69479535a7b31",
    "47f5f5707741db77",
    "06d31dcb939c22ad",
    "93a69a997320d3d5",
    "be4d0952fc1810ef",
    "9822a59d4cc1e597",
    "ec6f086ec6e5dd8d",
    "96bca8844b2de3d8",
    "39d4b3e8cd78a70d",
];
/// What the wet-dig scene read at the end, pinned natively on 2026-12-21: the pit's west cell
/// 10 mm deep with its surface at 10 mm before the dig and the same 10 mm with its surface at
/// -0.990 right after it (the same water, a metre lower); 4.676 m³ in the pit ten seconds on,
/// its level within a millimetre, its surface 87 mm higher (the rain alone gives 20 mm: the
/// rest ran in from round about, from the west and the north as from the east and the south
/// since the flow goes over every face; 2.625 m³, flat to the bit, and 45 mm until that, when
/// the pit was fed from two sides); all 1 024 cells of the terrain under water, 291.826 m³ on
/// the ground (what ran off the edges is spilt, and counted: 17.522 m³ more than before, for
/// the west and the north edge spill too); the ledger's remainder 0; the ground read again
/// under no cell before the dig and under the three the rain stood on for it.
/// `cargo xtask wasm-hash` compares the hashes with wasm's.
const WET_DIG_READINGS: [&str; 7] = [
    "10 | 10",
    "10 | -990",
    "4676 | 1",
    "87",
    "1024 | 291826",
    "0",
    "0 | 3",
];

#[test]
fn the_wet_dig_scene_hashes_are_pinned_the_rain_stood_on_the_new_floor_and_the_pit_fills() {
    let o = outcome("wet-dig");
    let labels = labels(&o);
    let mut expected: Vec<String> = vec!["tick 0".to_owned()];
    expected.extend((1..=10).map(|i| format!("tick {}", i * 60)));
    expected.push("pit dug".to_owned());
    expected.extend((11..=20).map(|i| format!("tick {}", i * 60)));
    assert_eq!(&labels[..WET_DIG_HASHES], &expected[..], "{labels:?}");
    let readings: Vec<String> = labels[WET_DIG_HASHES..]
        .iter()
        .map(|s| s.to_string())
        .collect();
    assert_eq!(
        readings,
        [
            "the pit's west cell before the dig, thousandths of a metre deep and its surface at, thousandths of a metre",
            "the same cell right after the dig, thousandths of a metre deep and its surface at, thousandths of a metre",
            "cubic metres in the pit at tick 1200, thousandths, and the spread of its level, thousandths of a metre",
            "how far the pit's surface rose from right after the dig to tick 1200, thousandths of a metre",
            "cells with water on the ground at tick 1200, and the cubic metres on it, thousandths",
            "the ledger's remainder at tick 1200 (given less all it became), thousandths of a cubic metre",
            "times the ground was read again under the water by tick 600, and by tick 1200",
        ],
        "{readings:?}"
    );
    let got: Vec<&str> = o.hashes.iter().map(|(_, h)| h.as_str()).collect();
    if got[..WET_DIG_HASHES] != WET_DIG_PINS || WET_DIG_PINS[0].is_empty() {
        let mut pins = String::new();
        for h in &got[..WET_DIG_HASHES] {
            writeln!(&mut pins, "    \"{h}\",").unwrap();
        }
        panic!("golden hash changed; pins: [\n{pins}]");
    }
    assert_eq!(&got[WET_DIG_HASHES..], WET_DIG_READINGS, "{got:?}");
}

/// The felling and breaking scene's events, each `tick event`, in order (since 2026-12-20):
/// the cut on the tick of `plant.fell`, the trunk at rest on the tick the physics puts it to
/// sleep, the breaking on the tick of `entity.break`. The landing moves only when the Rapier
/// version moves (the root `Cargo.toml`) or when the trunk's fall or settling changes on
/// purpose: re-pin it then, natively and in CI's `wasm-hash` job, with its reason.
const FELLING_EVENTS: &str = "0 plant_felled | 185 trunk_landed | 720 entity_broken";

/// The felling and breaking scene's checkpoints: tick 0, every 60 ticks to the break at tick
/// 720, the tick after `entity.break`, then every 60 ticks to tick 1500. They move only when
/// the Rapier version moves (the root `Cargo.toml`) or when felling, breaking, the tick or the
/// commands change on purpose: re-pin them then, natively and in CI's `wasm-hash` job.
const FELLING_HASHES: [&str; 28] = [
    "393c69d9c09d1de9",
    "c07ecefc91be7de1",
    "0be34400f6312c85",
    "7167c2765dff9d3c",
    "e110e94dff09c93d",
    "d739a7f48b978bcc",
    "0a85115a106bd8c0",
    "171b92e0a7dfd8c4",
    "e392d1d1979180f8",
    "c08672a3ed3e9dc3",
    "c81b5dfcad301cc7",
    "7df65058562ef7bb",
    "3abc6b477ece49ff",
    "ab2e8569a077ebeb",
    "900e3924e17fac6e",
    "227ca3c02e839b42",
    "e2a44fdb9aef0d8c",
    "8a6c4d3632a3bf17",
    "2fb47d0ad9f27b8b",
    "9a61f3bfcb697f7f",
    "e7d13e3f140124ec",
    "4feaa71fa78c2c68",
    "e7dd9dfec57d8ff4",
    "5023ef5c4717ee10",
    "014836a0d975c2b5",
    "a97b8d72436af611",
    "3858eb76f6f8639d",
    "17e8ca7f2f9ddb59",
];

#[test]
fn the_felling_scene_hashes_are_pinned_the_trunk_fell_and_the_boulder_broke() {
    let o = outcome("felling-and-breaking");
    let mut labels = labels(&o);
    assert_eq!(
        labels.split_off(28),
        [
            "ticks the trunk hung on its stump",
            "widest lean while it hung, thousandths of a degree",
            "its top from its stump at the end, thousandths of a metre",
            "its top above the ground at the end, thousandths of a metre",
            "pieces",
            "their volume added up, thousandths of a cubic metre",
            "pieces lying still at the end",
            "problems",
            "the felling events, each `tick event`, in order"
        ],
        "{labels:?}"
    );
    let mut expected: Vec<String> = vec!["tick 0".to_owned()];
    expected.extend((1..=12).map(|i| format!("tick {}", i * 60)));
    expected.push("after entity.break".to_owned());
    expected.push(
        "the pieces entity.break made, with the velocity and the spin each was given".to_owned(),
    );
    expected.extend((13..=25).map(|i| format!("tick {}", i * 60)));
    assert_eq!(labels, expected);
    let got: Vec<&str> = o.hashes[..28].iter().map(|(_, h)| h.as_str()).collect();
    assert_eq!(got, FELLING_HASHES, "golden hash changed");
    // The trunk hung a while and went past horizontal; it lies a trunk length and its radius
    // from its stump, its top a radius above the ground; the boulder is eight pieces of its
    // 1.2 m3, all lying still; nothing went wrong.
    let hung: i64 = o.hashes[28].1.parse().unwrap();
    assert!((30..=600).contains(&hung), "{hung}");
    let widest: i64 = o.hashes[29].1.parse().unwrap();
    assert!((80_000..=100_000).contains(&widest), "{widest}");
    let from_stump: i64 = o.hashes[30].1.parse().unwrap();
    assert!((2_900..=4_700).contains(&from_stump), "{from_stump}");
    let top: i64 = o.hashes[31].1.parse().unwrap();
    assert!((350..=1_060).contains(&top), "{top}");
    assert_eq!(o.hashes[32].1, "8", "{:?}", o.hashes[32]);
    assert_eq!(o.hashes[33].1, "1200", "{:?}", o.hashes[33]);
    assert_eq!(o.hashes[34].1, "8", "{:?}", o.hashes[34]);
    assert_eq!(o.hashes[35].1, "", "{:?}", o.hashes[35]);
    // The cut, the landing and the breaking, each once, in order; the trunk at rest after the
    // ticks it hung and before the break at tick 720.
    assert_eq!(o.hashes[36].1, FELLING_EVENTS, "the felling events moved");
    let landed: i64 = o.hashes[36]
        .1
        .split(" | ")
        .nth(1)
        .and_then(|s| s.split(' ').next())
        .and_then(|t| t.parse().ok())
        .unwrap();
    assert!(
        landed > hung && landed < 720,
        "landed at {landed}, hung {hung}"
    );
}

/// The hydraulics scene's (`hydraulics`) checkpoints: tick 0, every 60 ticks and every
/// mark of its orders.
const HYDRAULICS_HASHES: usize = 45;

/// The native hashes of the hydraulics scene (`hydraulics`), pinned 2026-12-21 with the
/// scene: an excavator's slewing ring, boom, stick and bucket, a dumper's bed, a loader's
/// arms and shovel, a dozer's blade arm and a crane's jib, driven by `sim.input`'s `targets`
/// on joints whose actuators ramp their speed (half a second to it).
/// Re-pinned 2026-12-24, first moved at `excavator ordered`: an actuator plans its stop from its
/// limit and what it drives (`docs/design/physics.md`, *Actuators*). Nothing in the scene
/// stands on wheels.
const HYDRAULICS_PINS: [&str; HYDRAULICS_HASHES] = [
    "69bc48b374f96927",
    "d77aeb08d7f58ba4",
    "cdd13b232e82e583",
    "69b81cbf1f9ef471",
    "54bd1e183c36c06a",
    "42a7c0f8e1b1256c",
    "4dbaeb069f19a4e9",
    "bf509a7d13c347ad",
    "4696f153d005682e",
    "004586beab407e85",
    "b6c2a57b50f7f904",
    "d4f029a8c539f73c",
    "bb4122c8fa6773ea",
    "081fe4082a3bc9c7",
    "bff64e126b81be51",
    "074c78a91a93c514",
    "074c78a91a93c514",
    "f4e23d889209431a",
    "7c5ef6391a2da432",
    "7c5ef6391a2da432",
    "9b727318cd3656be",
    "197016b9405251c5",
    "6d5482e4f22087af",
    "94e7fea85de0c8db",
    "94e7fea85de0c8db",
    "95d7ff9ebf90c9ab",
    "4041e826752ab3fe",
    "28ca5152550c82c7",
    "a1bef08d5ce81177",
    "8d2815aa50570ec3",
    "8d2815aa50570ec3",
    "981105100a9526c3",
    "0e3f872be4a6040f",
    "4406ceb519f6fe06",
    "f95b1d9d123f5c24",
    "f95b1d9d123f5c24",
    "e8b48d711cd0ace9",
    "b9857dc7f16e72b7",
    "06f072174a30f946",
    "69c347524d2dff4e",
    "69c347524d2dff4e",
    "69688e6b944b888a",
    "d7fcdb07e3501d69",
    "d7fcdb07e3501d69",
    "e2bb755d0406fc27",
];

/// The hydraulics scene (`hydraulics`, `docs/design/physics.md`, *Actuators*). The scenario
/// itself checks that every actuator reached its target, that the dumper's crate stays at 20
/// degrees and slides off at 40, that the crane stalls and that each assembly weighs what it
/// should (a failure there is `outcome`'s); here the bits are pinned.
#[test]
fn the_hydraulics_scene_hashes_are_pinned() {
    let o = outcome("hydraulics");
    assert_eq!(
        labels(&o),
        [
            "tick 0",
            "excavator ordered",
            "tick 60",
            "tick 120",
            "tick 180",
            "tick 240",
            "ring swung",
            "boom ordered",
            "tick 300",
            "tick 360",
            "tick 420",
            "boom raised",
            "stick ordered",
            "tick 480",
            "tick 540",
            "tick 600",
            "excavator raised",
            "tick 660",
            "tick 720",
            "excavator held",
            "dumper to 20",
            "tick 780",
            "tick 840",
            "tick 900",
            "dumper at 20",
            "dumper to 40",
            "tick 960",
            "tick 1020",
            "tick 1080",
            "tick 1140",
            "dumper tipped",
            "loader ordered",
            "tick 1200",
            "tick 1260",
            "tick 1320",
            "loader raised",
            "dozer ordered",
            "tick 1380",
            "tick 1440",
            "tick 1500",
            "blade lifted",
            "crane ordered",
            "tick 1560",
            "crane stalled",
            "tick 1620",
        ]
    );
    let got: Vec<&str> = o.hashes.iter().map(|(_, h)| h.as_str()).collect();
    assert_eq!(got.len(), HYDRAULICS_HASHES, "{got:#?}");
    assert_eq!(got, HYDRAULICS_PINS, "golden hash changed: {got:#?}");
}

/// The tool dig (`tool-dig`, `docs/design/soil.md`, *Tools*). The scenario itself checks
/// that nothing is cut on the way down, that the dig fills the bucket without a stall, that
/// the boom's hinge reads the load, that the lift and the swing keep it and that the dump
/// sets down what was carried, with the layer in balance and a heap where the bucket let go
/// (a failure there is `outcome`'s); here the bits are pinned.
/// Re-pinned 2026-12-24, first moved at `tick 180`: an actuator plans its stop from its
/// limit and what it drives (`docs/design/physics.md`, *Actuators*). Nothing in the scene
/// stands on wheels.
#[test]
fn the_tool_dig_scene_hashes_are_pinned() {
    let o = outcome("tool-dig");
    assert_eq!(
        labels(&o),
        [
            "tick 0",
            "stick in",
            "tick 60",
            "tick 120",
            "tick 180",
            "tick 240",
            "boom down",
            "tick 300",
            "tick 360",
            "tick 420",
            "the bucket over the ground",
            "bucket curling",
            "tick 480",
            "tick 540",
            "tick 600",
            "tick 660",
            "tick 720",
            "tick 780",
            "the bucket full, the boom laden",
            "bucket full",
            "boom lifting",
            "tick 840",
            "tick 900",
            "tick 960",
            "tick 1020",
            "arm raised",
            "ring swinging",
            "tick 1080",
            "tick 1140",
            "tick 1200",
            "tick 1260",
            "tick 1320",
            "tick 1380",
            "tick 1440",
            "tick 1500",
            "ring swung",
            "bucket opening",
            "tick 1560",
            "tick 1620",
            "tick 1680",
            "tick 1740",
            "tick 1800",
            "tick 1860",
            "tick 1920",
            "tick 1980",
            "the heap where the bucket let go",
            "load dumped",
            "tick 2040",
            "tick 2100",
            "heap settled",
        ]
    );
    let got: Vec<&str> = o.hashes.iter().map(|(_, h)| h.as_str()).collect();
    assert_eq!(
        got,
        [
            "6a67309468916758",
            "857b70823c237646",
            "26295f4f067965c5",
            "b51cf00072ef8c35",
            "cde94520dc168be4",
            "47d9b0aeedf9048c",
            "0de49b2577b1741e",
            "6d30541e958788e3",
            "f9beef9ba241a296",
            "e3a937fbf73eedd1",
            "ee1ae3d3c0200b5c",
            "67112189bd47ef07",
            "601b65194e8a8bfb",
            "417a17b73d4c21ba",
            "285695ddeabe2e91",
            "7159654dbdcfa7ae",
            "184ada2f09eb086c",
            "fd61f0913ffcb1ba",
            "8518a25209a2802c",
            "cc93f9a0236291e2",
            "0c35ce1ad4b69c62",
            "55424a31461e3c3c",
            "66e17b0958e0c158",
            "c9e9498d445c450d",
            "29bf32226c0dea55",
            "29bf32226c0dea55",
            "1bf768098b657bdb",
            "8c983e10c07dcdd5",
            "044b09dea31aeaf5",
            "55781c14ad8c79f1",
            "102cc8348d3f0859",
            "a24be49bb8d67b40",
            "4bc97f1f83e41568",
            "9e68183464eaff68",
            "882819788167d8ad",
            "882819788167d8ad",
            "10e7d277d133c003",
            "419cb433ba6c1078",
            "086bfc8dcd41b3d6",
            "40b904a8da329c2b",
            "44aa95bcd7f9647d",
            "23cc7b97119b7a9c",
            "c31ab51e5f64a242",
            "1c8c74fddbf22fc6",
            "1e6118e2e30c3274",
            "c52c7aec3d242f2a",
            "1e6118e2e30c3274",
            "303dfd1dcd1795c9",
            "6d40c2055de7a01e",
            "6d40c2055de7a01e",
        ],
        "golden hash changed: {got:#?}"
    );
}

/// The labels of the dump-body scene's hashes (`dump-body`, `docs/design/soil.md`, *Bodies
/// that carry*), in order: the tick every second, each order, and the readings of its own.
const DUMP_BODY_LABELS: &[&str] = &[
    "tick 0",
    "stick in",
    "tick 60",
    "tick 120",
    "tick 180",
    "tick 240",
    "tick 300",
    "boom down",
    "tick 360",
    "tick 420",
    "tick 480",
    "tick 540",
    "bucket curling",
    "tick 600",
    "tick 660",
    "tick 720",
    "tick 780",
    "tick 840",
    "tick 900",
    "bucket full",
    "boom lifting",
    "tick 960",
    "tick 1020",
    "tick 1080",
    "tick 1140",
    "tick 1200",
    "tick 1260",
    "arm raised",
    "ring swinging",
    "tick 1320",
    "tick 1380",
    "tick 1440",
    "tick 1500",
    "tick 1560",
    "tick 1620",
    "tick 1680",
    "tick 1740",
    "tick 1800",
    "tick 1860",
    "ring over the truck",
    "bucket opening",
    "tick 1920",
    "tick 1980",
    "tick 2040",
    "tick 2100",
    "tick 2160",
    "tick 2220",
    "tick 2280",
    "tick 2340",
    "load received",
    "ring to the dig again",
    "tick 2400",
    "tick 2460",
    "tick 2520",
    "tick 2580",
    "tick 2640",
    "tick 2700",
    "tick 2760",
    "tick 2820",
    "tick 2880",
    "tick 2940",
    "tick 3000",
    "bucket closing again",
    "tick 3060",
    "tick 3120",
    "tick 3180",
    "tick 3240",
    "tick 3300",
    "boom down again",
    "tick 3360",
    "tick 3420",
    "tick 3480",
    "tick 3540",
    "bucket curling again",
    "tick 3600",
    "tick 3660",
    "tick 3720",
    "tick 3780",
    "tick 3840",
    "tick 3900",
    "bucket full again",
    "boom lifting again",
    "tick 3960",
    "tick 4020",
    "tick 4080",
    "tick 4140",
    "tick 4200",
    "tick 4260",
    "arm raised again",
    "ring swinging again",
    "tick 4320",
    "tick 4380",
    "tick 4440",
    "tick 4500",
    "tick 4560",
    "tick 4620",
    "tick 4680",
    "tick 4740",
    "tick 4800",
    "tick 4860",
    "ring over the truck again",
    "bucket opening again",
    "tick 4920",
    "tick 4980",
    "tick 5040",
    "tick 5100",
    "tick 5160",
    "tick 5220",
    "tick 5280",
    "tick 5340",
    "load received again",
    "the truck laden",
    "ring home",
    "tick 5400",
    "tick 5460",
    "tick 5520",
    "tick 5580",
    "tick 5640",
    "tick 5700",
    "tick 5760",
    "tick 5820",
    "tick 5880",
    "tick 5940",
    "driving",
    "tick 6000",
    "tick 6060",
    "tick 6120",
    "tick 6180",
    "braking",
    "tick 6240",
    "tick 6300",
    "tick 6360",
    "tick 6420",
    "tick 6480",
    "the truck stopped",
    "tipping",
    "tick 6540",
    "tick 6600",
    "tick 6660",
    "tick 6720",
    "load tipped",
    "tick 6780",
    "tick 6840",
    "tick 6900",
    "tick 6960",
    "the heap behind the truck",
    "heap settled",
];

/// The native hashes of the dump-body scene, pinned 2026-12-21 with the scene: the tool
/// dig's excavator loads a truck with two bucketfuls, the truck drives 20 m off and tips
/// its load out behind itself. Re-pinned the same day, with cause: a vehicle's wheel model
/// now carries the bodies jointed to its chassis (`design/vehicle-dynamics.md`, *A vehicle's
/// jointed bodies*), here the excavator's arm and the truck's bed with its load. 143 of the
/// 146 moved, from the first tick the arm moves; `tick 0`, `stick in` and the numbers of
/// `the truck laden` stand.
/// Nobody drives in it and no parking brake comes on: every state hash is as it was.
/// Re-pinned 2026-12-22 and 2026-12-23 at *the truck stopped* alone, a note whose text is
/// `vehicle.inspect`'s answer, which shows `parking_brake` and `has_parking_brake` since the
/// first of those dates (`design/vehicle-dynamics.md`, *The parking brake*).
/// Re-pinned 2026-12-23, first moved where a brake brings a vehicle to a stand or holds one
/// there: a braked tyre holds its place (`docs/design/vehicle-dynamics.md`). What it does at
/// speed is as before, to the bit.
/// Re-pinned 2026-12-24, first moved at `tick 3720`: the ground holds a full bucket back
/// (`docs/design/physics.md`, *Tools on bodies*, what the ground gives back). It does so on
/// one tick of the scene, 3718, in the second curl.
/// Re-pinned 2026-12-24, first moved at `tick 60`: a vehicle's tyres reckon with
/// what a push on its chassis moves (`docs/design/vehicle-dynamics.md`, *What a push
/// moves*), here the truck's bed, whose last step is
/// state now. From `tick 180` also: an actuator plans its stop from its
/// limit and what it drives (`docs/design/physics.md`, *Actuators*),
/// so the bucket takes a little other ground and `the truck laden` moves with it.
const DUMP_BODY_PINS: &[&str] = &[
    "d1fc198aa8823e9c",
    "6ccf0f21b1ae9a42",
    "cfd0de2483a40095",
    "b63daee74eb0baa5",
    "ea3fdb394744b5e8",
    "95d6ecbd2addba18",
    "5ad42e19829a624a",
    "df00ef12cfd54c1c",
    "bc12677843c7ee81",
    "0f3cbf4ba37077af",
    "b2c557a92d3f34eb",
    "4f9562cde49494a0",
    "c84bd0d5662216d6",
    "ce6a8fd6e949362d",
    "03ebc6fc5202f9f3",
    "855dc5f11516bef0",
    "0c27682f37876efa",
    "79e89d8b49c9cd8b",
    "a90df197ea35942e",
    "a90df197ea35942e",
    "6ccb66636b68ddae",
    "c72061b3f2e0c034",
    "c0398d01266f22d4",
    "0efa11bcba09ed1b",
    "34d2a3b1094c2b3e",
    "6afb54242ae81b55",
    "ce08d6ab10bf3fba",
    "ce08d6ab10bf3fba",
    "78f6d39a178ca74c",
    "5ee56de9b1de5032",
    "1b511d2b6289c7c6",
    "ff6cc6be344f1ebc",
    "8b28f9a45d27c49b",
    "d5158a737952fe0e",
    "739a624054e2ed43",
    "d40d613625588f3f",
    "640926dc12d88a51",
    "47a0d44280c24968",
    "333869cffdc47423",
    "333869cffdc47423",
    "833205e6011cebd9",
    "b1be61d95d627e22",
    "c52010faf75e3b42",
    "d00c129b476b664f",
    "0634785f9b394870",
    "8174f7f25e43cd58",
    "1c649f0affd50f6e",
    "144c4ee53b4ea2e1",
    "ca841c3e83f7c8b1",
    "ca841c3e83f7c8b1",
    "86ea9696843e2c79",
    "3a65b9d3d0d70af5",
    "b3b24ab67899a6d0",
    "abe21214fa46fec5",
    "df6b008d629a22c1",
    "514eabe82d929ba6",
    "4246ebac6ea154fc",
    "6df9e5cecc6eae42",
    "daf7c1b2bc882737",
    "f051a3767332e58b",
    "9ca5ab966fb46306",
    "15888f5138aa45ea",
    "f13e08d71c6bfa2e",
    "c42c50d27854f6ee",
    "fd001d8e7072c698",
    "3af2d962ada8734b",
    "17d20399794f501b",
    "f130e71a2b4507bf",
    "4d145fe8b574823f",
    "8298b54b54ac1436",
    "8f53c87f38a14550",
    "f7baed0c8f4d5360",
    "af29f75ae9b8b234",
    "f9700896c14aa3ae",
    "73ca23e6579985a7",
    "66786ba444f6ad66",
    "79a30c31622e9e9a",
    "bd9cfbcf6f37a319",
    "78d3204417d0a83d",
    "6a4e8188d4149a91",
    "6a4e8188d4149a91",
    "d3967d4c73d52d11",
    "deb569c155bf6c23",
    "ff7d5d8f84756146",
    "3d0ad8f3e1b7e0ef",
    "c07bfc564c73b79a",
    "fce1cc3640c9b1ca",
    "c783a40e0eaa3dd2",
    "c783a40e0eaa3dd2",
    "d326909fba816c0a",
    "554e0be632b80e32",
    "66e77d987de9bf75",
    "2f6c228994d68af3",
    "cf2aee65a10f9bab",
    "ab38a27f05148992",
    "90662bfba20ba034",
    "02033db38ce9bad2",
    "021e6eb010e66d8c",
    "0342e54cee6e7dfa",
    "017c0fcf5c1d4d56",
    "017c0fcf5c1d4d56",
    "4657b0c5002233e0",
    "8c4ac03fe99fd74c",
    "b75db2558e192456",
    "2decee72accfe2d7",
    "279fe659b2b2fe96",
    "8f54e03ebbd9ae62",
    "e572e08e27a209bc",
    "ba9720be142d35e7",
    "e4a14dd1d090e114",
    "e4a14dd1d090e114",
    "8b68af4051a31905",
    "5c2e0f57ff5f78b2",
    "ceafa60903e6c54d",
    "f8c3a110e96e58db",
    "eecba05930464edd",
    "a6d0884e5a093e78",
    "a1dbbeea0b2ef1d6",
    "719c2fa7f7b864a1",
    "bf757852b688b94f",
    "60f2e5f953987c6e",
    "8804515f10f36d37",
    "31d7f2f7bcce97fe",
    "82bf0ada7ebd37df",
    "fc98e5bd6cd27c7b",
    "b2835510d1b800a3",
    "58b9967d22dca578",
    "e8fe14baf4206d3a",
    "c16bc11cac079311",
    "a9cba157f77927ae",
    "0e563e43654eccb0",
    "c36ecf126d196a57",
    "5d30d1392130ddb0",
    "4e842c70b4a5e5f3",
    "31bbe61a81d2efc9",
    "9e911daf5605c6e0",
    "88de9217569a3655",
    "698ba1eacc1bb78e",
    "30e26acff64ec242",
    "80a9ae5e6d42c21c",
    "b371ac168693b9a6",
    "1bf80f6cdd2bc4a0",
    "32e4851e7dfa4e72",
    "dcb88d00b233842f",
    "e650a70065a1c574",
    "843b24f42259273b",
    "42458f2a4b2f566d",
];

/// The dump body (`dump-body`, `docs/design/soil.md`, *Bodies that carry*). The scenario
/// itself checks that the body takes both bucketfuls whole, that the truck weighs them,
/// that the drive keeps them and that the tip leaves a heap of what was loaded, the body
/// empty and the layer in balance (a failure there is `outcome`'s); here the bits are
/// pinned.
#[test]
fn the_dump_body_scene_hashes_are_pinned() {
    let o = outcome("dump-body");
    let got: Vec<&str> = o.hashes.iter().map(|(_, h)| h.as_str()).collect();
    assert_eq!(labels(&o), DUMP_BODY_LABELS, "labels: {:#?}", labels(&o));
    assert_eq!(got, DUMP_BODY_PINS, "golden hash changed: {got:#?}");
}

/// The coarse dig (`dig-coarse`, `docs/design/soil.md`, *Tools*). The scenario itself checks
/// every tick that the undercarriage and the parked truck stay where they rested, that no
/// joint outruns its drive and that the ground's volume is what the bucket and the truck
/// hold (a failure there is `outcome`'s); here the bits are pinned.
#[test]
fn the_dig_coarse_scene_hashes_are_pinned() {
    let o = outcome("dig-coarse");
    let got: Vec<&str> = o.hashes.iter().map(|(_, h)| h.as_str()).collect();
    assert_eq!(labels(&o), DIG_COARSE_LABELS, "labels: {:#?}", labels(&o));
    assert_eq!(got, DIG_COARSE_PINS, "golden hash changed: {got:#?}");
}

/// The labels of the coarse dig's hashes (`dig-coarse`), in order: the tick every second,
/// each order, and what the oracles saw.
const DIG_COARSE_LABELS: &[&str] = &[
    "tick 0",
    "tick 60",
    "tick 120",
    "stick in 1",
    "tick 180",
    "tick 240",
    "tick 300",
    "tick 360",
    "boom down 1",
    "tick 420",
    "tick 480",
    "tick 540",
    "tick 600",
    "bucket curling 1",
    "tick 660",
    "tick 720",
    "tick 780",
    "tick 840",
    "tick 900",
    "tick 960",
    "boom lifting 1",
    "tick 1020",
    "tick 1080",
    "tick 1140",
    "tick 1200",
    "tick 1260",
    "tick 1320",
    "ring to the truck 1",
    "tick 1380",
    "tick 1440",
    "tick 1500",
    "tick 1560",
    "tick 1620",
    "tick 1680",
    "tick 1740",
    "tick 1800",
    "tick 1860",
    "tick 1920",
    "bucket opening 1",
    "tick 1980",
    "tick 2040",
    "tick 2100",
    "tick 2160",
    "tick 2220",
    "tick 2280",
    "tick 2340",
    "tick 2400",
    "ring home 1",
    "tick 2460",
    "tick 2520",
    "tick 2580",
    "tick 2640",
    "tick 2700",
    "tick 2760",
    "tick 2820",
    "tick 2880",
    "tick 2940",
    "tick 3000",
    "bucket closing 1",
    "tick 3060",
    "tick 3120",
    "tick 3180",
    "tick 3240",
    "tick 3300",
    "what the oracles saw",
];
/// The native hashes of the coarse dig, pinned 2026-12-21 with the scene: one bucket on 2 m
/// cells, loaded into the truck parked beside the excavator. Re-pinned 2026-12-23, all but
/// `tick 0`: the truck's wheels carry the bed jointed to its chassis
/// (`design/vehicle-dynamics.md`, *A vehicle's jointed bodies*).
/// Re-pinned 2026-12-24, first moved at `tick 60`: a vehicle's tyres reckon with
/// what a push on its chassis moves (`docs/design/vehicle-dynamics.md`, *What a push
/// moves*), here the truck's bed, whose last step is
/// state now; and an actuator plans its stop from its
/// limit and what it drives (`docs/design/physics.md`, *Actuators*).
const DIG_COARSE_PINS: &[&str] = &[
    "ad973fcc4417779d",
    "808f7837af7645f1",
    "2c3d906abfa06b22",
    "ffc9047b6e519aa4",
    "05ab9b496890072e",
    "3d5d43722239434d",
    "ca844a40570f0203",
    "3af9bb8247ac26ad",
    "f87531993e13e76f",
    "abf1ded20025f9b6",
    "6d957be88fe3a860",
    "6aee7f3cd10c9427",
    "a87a5bf99ecb05c3",
    "3fb1af5054dd187d",
    "cb3fcbc227221f42",
    "cfc292813699142b",
    "2cc2185539ad6b52",
    "b32c778eee937aab",
    "5f8c691f0c15a02d",
    "00c415193b38a56b",
    "6388ca911e0055eb",
    "86bf07bf5ef20135",
    "77abb16ef4e7585b",
    "c78344cc1d7c882c",
    "ce29f276c334322b",
    "d40cb9601ce8d673",
    "59562275e2619b12",
    "689c11fb2abf0110",
    "73907b295a38614e",
    "c8d0ef256fa8dd1e",
    "bd0f049e622c55bf",
    "37f29e1079427dd2",
    "4e5ce8db5573eb42",
    "257e599822ff9025",
    "03217c791bb2bb26",
    "d434df025a90a553",
    "de92b7e6d157b71d",
    "6eef67a37e30c368",
    "af366b093f1294ca",
    "85301f01dce5041b",
    "14299f786f92eea3",
    "46b468e86c60f2ea",
    "ee65996daa23958e",
    "a0c46040d949d328",
    "3bd13c1b5e95a3df",
    "85dd960273b38342",
    "7668ec4d8f8e69a9",
    "eea4d1cf7bf553a7",
    "58bb87564358817e",
    "8d2c01749ea44d6a",
    "81040fe797c4e98b",
    "7f838b00f923d75b",
    "e570b9076e965bc5",
    "656f1acf174f1244",
    "e819143ceefbd709",
    "46793800c7590ba5",
    "f53fa945c0643e61",
    "eb04fc2945c7fded",
    "410cfeb5069f9099",
    "1fb5ef98309e1f96",
    "d291c62709884eba",
    "c05c04aa7d9b9f89",
    "d8fd606586a5c46c",
    "34b803397ba95320",
    "c3c80e9d4199b8c5",
];

/// The labels of the save-site scene's hashes (`save-site`, `docs/design/save.md`, *A site
/// that is saved mid-job*), in order: the tick it is saved at, the loaded copy at that tick,
/// and every second of the play on to its end, with the reads of the end.
const SAVE_SITE_LABELS: &[&str] = &[
    "tick 80",
    "loaded at tick 80",
    "tick 140",
    "tick 200",
    "tick 260",
    "tick 320",
    "tick 380",
    "tick 440",
    "tick 500",
    "the reads at the end",
];

/// The native hashes of the save-site scene, pinned 2026-12-21 with the scene: a site with a
/// soil layer, a bucket in motion, a laden dumper in its ruts, rain and a spill in progress,
/// saved by `sim.save` at tick 80, loaded into a fresh session, both played on to 500. The
/// first two are one: the loaded copy is the run at the tick it was saved at. Re-pinned
/// 2026-12-23, when the scene met the rest of its line: the dumper's wheels carry its bed, a
/// resting tyre reads the face under its centre, and the reads at the end hold the water on
/// the ground and the push on a load over a tenth of a second.
/// Re-pinned 2026-12-24, first moved at `tick 80`: a vehicle's tyres reckon with
/// what a push on its chassis moves (`docs/design/vehicle-dynamics.md`, *What a push
/// moves*), here the dumper's bed, whose last step is
/// state now and is made again by the load; and an actuator plans its stop from its
/// limit and what it drives (`docs/design/physics.md`, *Actuators*).
const SAVE_SITE_PINS: &[&str] = &[
    "2aec8a20b158fc5e",
    "2aec8a20b158fc5e",
    "641c9ba5780ea56a",
    "e5db5e0b632f0621",
    "47dbf2133b7a298c",
    "70636c3e3d00d137",
    "656a222df24a3813",
    "13179cc3287dce31",
    "1903447a94f7c1d6",
    "02d293c676307bd2",
];

/// A site saved mid-job (`save-site`). The scenario itself checks that no tick of the play on
/// differs, that a save of the loaded copy is the save byte for byte, and that the reads at
/// the end are the same (a failure there is `outcome`'s); here the bits are pinned.
#[test]
fn the_save_site_scene_hashes_are_pinned() {
    let o = outcome("save-site");
    let got: Vec<&str> = o.hashes.iter().map(|(_, h)| h.as_str()).collect();
    assert_eq!(labels(&o), SAVE_SITE_LABELS, "labels: {:#?}", labels(&o));
    assert_eq!(got, SAVE_SITE_PINS, "golden hash changed: {got:#?}");
}

/// The bodies that fall (`corpse-falls`): four ways to be hit for each of four, the falls every
/// ten ticks, and all four at rest at the end.
#[test]
fn the_corpse_falls_scenario_ends_with_every_body_at_rest() {
    let o = outcome("corpse-falls");
    let labels = labels(&o);
    assert_eq!(labels.len(), 16 + 62 + 4, "{labels:?}");
    assert_eq!(
        labels[78..],
        [
            "Ledge resting",
            "Slope resting",
            "Door man resting",
            "Open resting"
        ]
    );
}

/// The native hashes of the pile of the dead (`corpse-pile`), pinned on 2026-12-27: sixty-five
/// bodies fall from one tick and settle, a checkpoint every ten ticks.
const CORPSE_PILE_HASHES: [&str; 31] = [
    "bea7407d5f6676c9",
    "8371eda5e26ad5d8",
    "3aaea9301918c86e",
    "1200ef8b9908dbaa",
    "a07c1aad1ba662e8",
    "6fc77636512aaef6",
    "46802517995a2ce4",
    "55cc80bb71f63722",
    "72270d106a10a07f",
    "0726e7282a7f27ad",
    "282cf71079b3013b",
    "6765cea286e99dc9",
    "63f18c35f2d69797",
    "f7920e5edd18eda5",
    "148493f7dca60fd3",
    "cff2b113ad7bc601",
    "5c14e77243dc2ccf",
    "2b42db212f958658",
    "47e54afaea86aa62",
    "f7221cfd81bb9d94",
    "9ac860173651120e",
    "24556942e7287a50",
    "b6985af24a26607a",
    "c60898a3a4a32a8c",
    "a62fb2b4f4443806",
    "7555e96b2755f6c7",
    "8937e8bf27742d41",
    "213cf858b8939283",
    "d8b8f82804148d7d",
    "969caa943f715cff",
    "a55f41a18e6bfa19",
];

/// The pile of the dead (`corpse-pile`, `dead-pile`): sixty-five bodies fall from one tick, the
/// caps hold, and all rest within six seconds; the same deaths without the block lie at once
/// and are no fallen bodies.
#[test]
fn the_pile_of_the_dead_falls_from_one_tick_and_rests() {
    let o = outcome("corpse-pile");
    let of_the_fallen = labels(&o);
    assert_eq!(of_the_fallen.len(), 1 + 30, "{of_the_fallen:?}");
    assert_eq!(of_the_fallen[0], "tick 0");
    assert_eq!(
        of_the_fallen[1], "tick 60: 65 falling, 0 settling, 0 resting",
        "{of_the_fallen:?}"
    );
    // Every count is of all sixty-five.
    for label in &of_the_fallen[1..] {
        let counts: Vec<usize> = label
            .split(": ")
            .nth(1)
            .unwrap()
            .split(", ")
            .map(|count| count.split(' ').next().unwrap().parse().unwrap())
            .collect();
        assert_eq!(counts.iter().sum::<usize>(), 65, "{of_the_fallen:?}");
    }
    let rest = "0 falling, 0 settling, 65 resting";
    assert!(
        of_the_fallen[12].ends_with(rest),
        "at rest within six seconds: {of_the_fallen:?}"
    );
    assert!(of_the_fallen[30].ends_with(rest), "{of_the_fallen:?}");
    // Pinned (2026-12-27): the state hash at every checkpoint of the pile, tick 0 to 300.
    // The tick a settling body began to settle at is in the state hash while it settles
    // (`Fallen::settling_since`, `docs/decisions.md` 2026-12-27, *a settling is bounded*),
    // so the checkpoints with bodies settling differ from the pins of before that day (tick 20
    // was `b5e2c7c9221d9e66`); the bodies fall and rest on the same ticks as they did. Re-pin
    // them when the physics of a body changes on purpose, natively and in CI's `wasm-hash` job.
    let got: Vec<&str> = o.hashes.iter().map(|(_, h)| h.as_str()).collect();
    assert_eq!(got, CORPSE_PILE_HASHES, "golden hash changed: {got:#?}");
    // Without the block nobody falls: the same dead lie on their sides at once, and count for
    // nothing here.
    let of_the_dead = outcome("dead-pile");
    let dead = labels(&of_the_dead);
    assert_eq!(dead.len(), 31, "{dead:?}");
    assert!(
        dead[1..]
            .iter()
            .all(|l| l.ends_with("0 falling, 0 settling, 0 resting")),
        "{dead:?}"
    );
}

/// The hashes of `drag-body` (`scenarios::drag_body`: a body taken out of a car by a press of
/// `grab` and dragged three seconds, then a body on the ground taken and let go by the
/// commands): its checkpoint at tick 0, the driver taken, every second to 3 s, the two
/// answers, every second to 5 s, and where the two bodies lie at the end. Pinned natively on
/// 2026-12-29, on 2026-12-30 after the drag was finished, and again on 2026-12-30 after a
/// body taken out of a seat came to lie at the holder's hands (`Sim::lying_taken`), on the
/// surface under it. Per pin: `tick 0`, the tick before the press, and the two answers
/// (`casualty taken`, `casualty released`: the text of `body.take`'s and `body.release`'s
/// answer) are what they were, to the bit. The other seven moved with the driver alone: it
/// lies elsewhere from the tick after the press (on the exit ground under the holder before,
/// its chest a metre and a half behind it; along the car's side at the hands now), it is in
/// every hash after that, and the casualty lies at the same place to every digit (measured
/// both ways: `[5.953, 0, -2.976]`). The 119 other scenarios did not move. Compared with
/// wasm by `cargo xtask wasm-hash`.
#[test]
fn the_drag_body_scenario_hashes_as_pinned() {
    let o = outcome("drag-body");
    let got: Vec<(&str, &str)> = o
        .hashes
        .iter()
        .map(|(l, h)| (l.as_str(), h.as_str()))
        .collect();
    assert_eq!(
        got,
        [
            ("tick 0", "169f72e6b14534e8"),
            ("driver taken", "f1efd2465298cc80"),
            ("tick 60", "472643f1281ad662"),
            ("tick 120", "b42a628ab5b684d8"),
            ("tick 180", "d58a879404388416"),
            ("casualty taken", "0cd8628bc08df4e7"),
            ("tick 240", "acf8015af5608458"),
            ("casualty released", "fccde88d7bb8f9d8"),
            ("tick 300", "92e2ef8b977be251"),
            ("bodies at the end", "a11ec68a745a756d"),
        ],
        "{got:?}"
    );
}

/// The hashes of `arrivals` (`docs/design/scenarios.md`, *What arrives*): the tick at which the
/// crate is placed, the one that answers it, the end, how many things arrived (the crate, its
/// grenade, the trigger's marker and one marker of each deeper answer of the script) and the text
/// of their events. Pinned natively on 2026-12-31; compared with wasm by `cargo xtask
/// wasm-hash`.
#[test]
fn the_arrivals_scenario_hashes_as_pinned() {
    let o = outcome("arrivals");
    let got: Vec<(&str, &str)> = o
        .hashes
        .iter()
        .map(|(l, h)| (l.as_str(), h.as_str()))
        .collect();
    assert_eq!(
        got,
        [
            ("tick 30", "eea8dd8c8fa90342"),
            ("tick 31", "a9fbe787754658e1"),
            ("tick 90", "680b534518f482e9"),
            ("arrivals", "34"),
            ("what was said of them", "407bb2d6feb59b3e"),
        ],
        "{got:?}"
    );
}
