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
                "6dfd42093bd63b84",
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
                "f9262678bec508fe",
                "tick 120",
                "97820607121c8857",
                "17 events",
                "635219330c480a37",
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
                "aad88b5ea6bdb0eb",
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
                "2f52ed289f0dced5",
                "board set",
                "434969e07231412b",
                "board stopped",
                "fc5b0fe61d0e8314",
                "plate stopped",
                "804dfc8bfde8b62b",
                "plate set",
                "cdc335c28d308457",
                "plate through",
                "cd4d77f73834c327",
                "ground hit",
                "390a9750aea84693",
                "ground set",
                "2cabf708778ceedd",
                "ground ricochet",
                "90775fdbdf43ce44",
                "removal refused",
                "6890d422f8428898",
                "wood added",
                "edda00954b44dd6b",
                "wood removed",
                "90775fdbdf43ce44",
                "materials",
                "1b5b4c920a8a0dea",
                "7 events",
                "dc8c960f67843e37",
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
            ("tick 180", "c1155abb91313f02"),
            ("tick 240", "3a2ab8117d8b4622"),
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
/// 2026-12-11: the place on the document, 20 s of the cover cycle every half second, the
/// cycle's stance at each checkpoint, and the cover queries' work. They move when the
/// simulation changes on purpose (`docs/decisions.md`): re-pin them then, natively and in
/// CI's `wasm-hash` job.
const AI_LOW_WALL_HASHES: [&str; 51] = [
    "db4d593ddd73c2df",
    "529a1ddc8ff51a2f",
    "e4b2768105b1de70",
    "ec423971f91d768d",
    "b47a7074e00e0b91",
    "11bd3a9115ed3c73",
    "dcc23c8877409605",
    "42910c5c0bd66e79",
    "a725d60599ba75ac",
    "d77e99a28ed0ae94",
    "e6e9f8692dddcbd0",
    "7b61f5ea143af6c9",
    "86ffd6f75a57fdca",
    "9921906df9f47c20",
    "65121e5dd199cfeb",
    "e12c0f5d1b7b401c",
    "aa1901b18a22112c",
    "20414df79cdf97f5",
    "084c4c7d65a0b9b5",
    "bb2861887816bd43",
    "9835c0b2125dc752",
    "25ea813371bc0afa",
    "67bcf1bd76d23c26",
    "19a555fac3fa6f76",
    "2a675442d27461ba",
    "5a5656575867994c",
    "78db91450f9c1e16",
    "0d21fa6b7be6e7e7",
    "72676e593f15f3ce",
    "8518b5e034772454",
    "df33ed73042b8f8e",
    "4f421c3285fe6778",
    "184518cf10ed5400",
    "0dcfb8c37ad8d72e",
    "b88e6607e617b139",
    "b250c0c4589b196e",
    "f9380bfdad0b52a2",
    "dc40751b0607c0ad",
    "1e048a9855aa759c",
    "6899e1d00d7566f5",
    "c399a143c92a1e9d",
    "0bf2488cbb59aa1c",
    "111a7dc5009f2a6d",
    "4a49de9280148805",
    "9bb647d328193d84",
    "9bbd38d3281f42b5",
    "9bbd38d3281f42b5",
    "529a1cdc8ff5187c",
    "9bbd34d3281f3be9",
    "f0d0590231557fd0",
    "bc4b28d40225e1a2",
];

/// The native hashes of `ai-relief-bound` (`docs/design/ai.md`, *Teams*), pinned on
/// 2026-12-11: 150 s of a bound over three crests every half second, the folds of every
/// soldier, and the cover queries' work. They move when the simulation changes on purpose
/// (`docs/decisions.md`): re-pin them then, natively and in CI's `wasm-hash` job.
const AI_RELIEF_BOUND_HASHES: [&str; 314] = [
    "61b9c7c304a03df9",
    "f8920ed63cdcf1b9",
    "068983c0eb5869ae",
    "ca41215789a82fb5",
    "696ed3ba86d2f871",
    "b1cacde2116464e6",
    "2c18efe259da1a59",
    "eb4cab64335f9c74",
    "ecc9c2532171e0d4",
    "9baa53de36b554bb",
    "d1a3343541cb4b31",
    "5c7ec82685192c85",
    "f9647feb4a60e025",
    "5624223e4b90035e",
    "1c5b8a5e2d0f6899",
    "167b28febb32e806",
    "e2899e9f84c27f83",
    "f17a1c02baa91fb1",
    "617eb90ba4938b5f",
    "de2b9b7458242031",
    "a23fff604a52622e",
    "988006a85d9fc974",
    "15971cb20f329ae2",
    "109931b95dc4eaa5",
    "833376666ca5de16",
    "92b40a54f7d58a69",
    "df46c9d897e2ec0b",
    "67927dcacfdaea26",
    "c60ec7117f76104d",
    "305329354aee336a",
    "1c0fb7832955b3cc",
    "b1e386cd26410742",
    "8811bf7f8a9db2dd",
    "730b1540c367d4a7",
    "b87c8f2876ea2e8b",
    "78b63a7ceba6d848",
    "056e24c076401d1e",
    "ca5b9eed6c3022a5",
    "fff1c36d5568c534",
    "73949efd6eca3ae4",
    "010a314bd79dc45e",
    "b080dc427c645fba",
    "a290e747717de97a",
    "19c06f3052d609bd",
    "6c12f189dbc1ccab",
    "99331b2646782fe0",
    "819f6820299b0218",
    "365506b769e102e3",
    "fedf28afe9888199",
    "fe31ce9af1abb8db",
    "8268a840b5011cf0",
    "8ce33ae93554e5b3",
    "66c1ddcf56c17e67",
    "188504e4f5d971a0",
    "6b22953c5f2d1af2",
    "c2d72458b024463b",
    "e2d4956e1b04cff4",
    "8c9ed05c6a11705b",
    "60e5f606e6d35316",
    "e9a741c5c02a9563",
    "61132d6671fee0b7",
    "39d456b7c5908a32",
    "91f01848bdd7bf3b",
    "8af039acfc776564",
    "37867d7adfe46a65",
    "949da55dca688662",
    "0f45201c06edb7c1",
    "34807bb2182c0139",
    "00b2943890c7fb97",
    "98f73da43945db03",
    "f3a57236b39ca9a3",
    "31d2650c35fbc13c",
    "ab3fe1f67467c0bf",
    "33331859b54ce35d",
    "3e07576d5dca6c41",
    "08828942d47a0ec1",
    "b170e14524ac101d",
    "bd667ff198452a5a",
    "3f3b248479e5f3e6",
    "3b443139cf2ba06b",
    "50deca037c54cd85",
    "4bee84ec56530064",
    "6595407369e92a33",
    "ecaf971c1d031185",
    "ee1d8c75402f7cc9",
    "daff92fa42a5d26a",
    "c6462ecace1b02c5",
    "938fb16f7f22c922",
    "e49b328b2684a949",
    "3731d4909122f03b",
    "8b083928d3c80ec5",
    "2fa6a8afb26b8874",
    "bc494a242cf88d37",
    "5ae6fc9a9e826a7c",
    "2f7d610a18fa9827",
    "bbaad5ff29a9d18d",
    "4e5a5a86bcc9e471",
    "f779fdaa3785b749",
    "e610607a4cf2dad7",
    "a2e2797e4c3b0ede",
    "e8e3b1055af481a3",
    "1d554aa9adb0fda3",
    "53d9c5251dc3f78b",
    "c1dba39c9ab255f6",
    "4528631a1a803d10",
    "f77558a111a00b6e",
    "8bcd57bbd68bccfe",
    "3b5d917840fe310a",
    "f3f7492e52818e4a",
    "aab8f7c73319ebe7",
    "763818cffcf79ef8",
    "0241aba16c779780",
    "e4a7cec741c9a6ce",
    "a9f2600a55815f3f",
    "8e6f0481f2fa2cfc",
    "365ccc16fe57c7ea",
    "5344e1ff9352db01",
    "fcc40c23aad41894",
    "8fc02744af4d4753",
    "c205e0dd2b78567c",
    "22cfcf32f5ccc9dc",
    "6a3ed8ba4391a268",
    "2a6f6bdb4028cea3",
    "49ae1983ea120edc",
    "bb92f7b8020887fb",
    "39727c036cd73da1",
    "b3e0c3325a184a8f",
    "add1e4a678cf84b7",
    "9edd89affc9868da",
    "d8d9ba26df54fe03",
    "c0a5109f1da5aab8",
    "cf260f4c131f003c",
    "2b182679dbc33127",
    "0d4f81f0e7a0a44b",
    "39f5877f2f338799",
    "f324941e1ffdcff2",
    "181ffe580951574d",
    "d22d450b4fcca675",
    "2815cab89e9b0640",
    "b54026afdd71aacc",
    "7ea866355adb1cfd",
    "9ddc032a25d31dff",
    "8634320b80eaa593",
    "bc5c7010c1dbb275",
    "72165d5b101c0af5",
    "cc1c737c5e783cae",
    "1e734179f6fc501c",
    "c128da67ec347e72",
    "8d262925be91e81d",
    "334673ee1f911a46",
    "3cce4996adfc252a",
    "68f654cf8b282296",
    "7dac051dc691b005",
    "514a020276e0c6cf",
    "0617cd53734ca1a8",
    "31c1e05b3777b792",
    "10859b0072b5e658",
    "d3264b2c8292a078",
    "3100caab2c6f3eb8",
    "088e0c42235931ea",
    "3e5a165192b3c7c3",
    "023ec9c82e8d3054",
    "c4e23fbba68d8512",
    "30ae7650f4fd5501",
    "4d3adc5f3735eaff",
    "0bca2f31c404b26b",
    "7fc90630b83f1698",
    "05cff3a9359c5109",
    "60246f43ae91c096",
    "931575c61459d6e2",
    "4bcf217214ffbf5e",
    "f4aa2d24cc2e2ad2",
    "861620e061c60cb9",
    "6e02afe051c45559",
    "ca14f91f5f6b0da7",
    "ff9b7b35be923176",
    "1340d1885e5f1bdc",
    "cdf9ff066ddec352",
    "6d49da1bd733afbf",
    "e0062738b9ac1479",
    "da966ea4c109582b",
    "13707063da721875",
    "9627bb0732278515",
    "cc89efa0cfb3e07a",
    "25998cfa122a4d18",
    "c840621984242be6",
    "2a53d1dd90b92d6f",
    "496838c7f6b2cd42",
    "e6ad36c0e2a6837f",
    "1cf9aa300036b16c",
    "eb7aaecab1f1e9c3",
    "0fd9c651521e0159",
    "30f08e772b14d2e4",
    "656314ee7f91b531",
    "b4f274b1b4efa745",
    "2033df7520c002ad",
    "d9b4397a3f4fe145",
    "eca23ecb864abaeb",
    "99c399766da592ce",
    "128ca3389394fca1",
    "42f3a45a72d3bb1a",
    "04bc1ffa98321782",
    "e1ace5285ecbeb8a",
    "ee6c5440a33d2069",
    "c4f0e26c8e478898",
    "fd65d5bbcc935431",
    "c6e390b8b7d1d858",
    "e37e95f781e6e3a1",
    "51f9e09b2d8b6139",
    "162382482d392ed4",
    "915232c0dae6cf5e",
    "87b12429badfd4bd",
    "867bcb96b7bb7a45",
    "38dc6d32dcf32f62",
    "c0716480c4c2a2fa",
    "8c0aa5eb70ffdded",
    "772ddbd0403eeeae",
    "6521b88cbab06ffd",
    "5818e3142857e6e0",
    "1cc13a6680f1dc63",
    "02f701e2833d290d",
    "d0b8b773ca9117a6",
    "1047d029ce633759",
    "d23358b7b56859f6",
    "54d277a9c7336548",
    "c5e1633b805f8b2a",
    "da32e2f03693d271",
    "76d7ea257feb236f",
    "7b206fc13a08899a",
    "24b00485a022d49a",
    "c80b401ac57fff99",
    "f92fdfc175b29bf1",
    "bdb36d2caa9c5a9d",
    "066aebfe00ed02d5",
    "b6c1c3b92083e427",
    "d10bd81178a85bf6",
    "931a99f23d3406c4",
    "4ba3348a51803309",
    "b3b4ddc95031cb20",
    "89921a20546797c7",
    "6c9f995dc033a042",
    "6349df98c9399d22",
    "6055ac9cd5946f0d",
    "f82b635bdb70549e",
    "5e83314849be35b2",
    "a429d0769ba923c3",
    "adea4f8b1ed1cc86",
    "6d596fede7ea3d4f",
    "d1e62665c28d790e",
    "a04c384157231f6b",
    "1eb92ead2b259e5a",
    "2c2d823928441c10",
    "4e64141d3b04f878",
    "1efc9e6645c5a21d",
    "a8efb7cde9aa3edf",
    "b2cf091ffe0886c9",
    "a48ba05aea220f3a",
    "a06d7476e9a48c43",
    "45288006edf633c3",
    "a7e39355faa4b759",
    "52e211b62782042a",
    "42b150eb99bc4505",
    "84dd210c85a35541",
    "c803eddc730011b5",
    "9c4b1db0e34e8c64",
    "4d2a0980b3b15805",
    "904b7a8502bd56d9",
    "5b79b8289d8fe292",
    "11cdf3de70e40b9f",
    "d3c703b257c40a3e",
    "44fb7921ae66b1b7",
    "86389b1f72ce9f13",
    "72a433a111b278fc",
    "54e2cffa1454268b",
    "d4669dfaf0ff014d",
    "5ee418bd242a45b9",
    "853674f65b9c6045",
    "98d23ef4cc41bf7d",
    "dc91cf7f3412aa97",
    "edf4f0a0afce6e7e",
    "5bff9b628203fb44",
    "ae45c6d3b1f52200",
    "99b1f66b7a637459",
    "45321401c027f141",
    "271591ab278732ec",
    "cc5a6a769d7786af",
    "304ee4a425d39222",
    "67aa333d678afab8",
    "01851c37a25e80cf",
    "f2a44dee9f91b719",
    "a42af5e28a84cdc1",
    "0e3817d25b020a13",
    "db835c9934deaf50",
    "89891eac41c75739",
    "37e499298657f44f",
    "8bfac4bec9a4fce3",
    "68a44f2d272e536b",
    "8a417f0e6195e6f7",
    "71f7c4d0b0000c82",
    "9b71cc0527a101f5",
    "27bc944cab7b6602",
    "37410ac5eededfb2",
    "7b0bc3e0dea9ee27",
    "37410ac5eededfb2",
    "3c1978f93e817631",
    "37410ac5eededfb2",
    "7b0bc3e0dea9ee27",
    "37410ac5eededfb2",
    "3c1978f93e817631",
    "529a24dc8ff52614",
    "529a1cdc8ff5187c",
    "ca0251c1ce08e1f7",
    "2f677889c1b4ba4e",
    "d7bae0022361a453",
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
const RIDGEBACK_END_HASH: &str = "84d277212fe98a06";
/// After the script that puts the car on its roof, which runs to 14 s (the CLI test plays it
/// to 13 s and the script's own steps go on to tick 840).
const RIDGEBACK_ROOFED_HASH: &str = "9a42cba4bae4abb4";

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

/// The state hash after Spoilbank's first job is hauled and paid (two loads of 3 m³ up the
/// ring road) and 253 s in all, as the CLI test of the example pins the playthrough's end
/// (`apps/gamecraft-cli/tests/spoilbank.rs`); its `haul.json` steps go on to tick 15170.
const SPOILBANK_HAUL_HASH: &str = "3cc85d818be40263";

#[test]
fn the_spoilbank_haul_is_paid() {
    let o = outcome("spoilbank-haul");
    assert_eq!(o.hashes.len(), 253 + 1 + 1, "{:?}", labels(&o));
    assert_eq!(o.hashes[253].0, "tick 15180");
    assert_eq!(o.hashes[253].1, SPOILBANK_HAUL_HASH, "golden hash changed");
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
/// The hash of `sim.state`'s answer when the scout is got round the crate and has arrived,
/// and the state hash when the second one's order failed at the gate: the finding, the tries
/// and the failure are the same on every target (the browser's half is `cargo xtask
/// wasm-hash`).
const HELD_BACK_ARRIVED: &str = "f4d760dfcd9938cf";
const HELD_BACK_FAILED: &str = "e6d78a77e898760a";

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
        ["tick 0", "tick 60", "tick 120", "17 events"],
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
        ["7 events", "dc8c960f67843e37"],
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
/// alive, and getting up*), and moved for that alone; the state hashes and the events are
/// those of 2026-12-05.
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
        ("the revived and the dead", "7193a0248729ba19"),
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
    "a7ecd0864fecacb6",
    "d6f9d4b65bc9e4a8",
    "2e7491f471666754",
    "d137ec8574a4a1cd",
    "4aa6a154ed86a1a4",
    "ac6ae2d46e69e623",
    "e821fdd218505d12",
];

/// The seats scene's checkpoints: tick 0 and tick 60, the commands, every 60 until the order
/// arrives (tick 720), the exit, and two seconds more.
/// They move only when the Rapier version moves (the root `Cargo.toml`) or when seats, the
/// order that drives, the tick or the commands change on purpose: re-pin them then, natively
/// and in CI's `wasm-hash` job. Last re-pinned 2026-12-04 with the tyre forces of step 2: the
/// order's car gains its wheels' spin as it speeds up, a twentieth of its acceleration, and
/// arrives a checkpoint later.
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
    "93a7061765e375eb",
    "b63df51d8b8473cb",
    "e88ccc3d49579913",
    "cbecf43dcf466027",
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
/// commands change on purpose: re-pin them then, natively and in CI's `wasm-hash` job.
const RING_HASHES: [&str; 18] = [
    "c49a7f7f5af0b258",
    "beb04643c36070fc",
    "a4cada694bbda7a2",
    "38ad770446ae1dba",
    "238123913556c3ee",
    "2df98dc387840d8a",
    "24b59b45145a2af8",
    "24b59b45145a2af8",
    "98a744285552852f",
    "df61b0a3be2bbc29",
    "73e259e44957ad74",
    "70846406e735ef10",
    "71b40f4e538ab606",
    "71b40f4e538ab606",
    "951980f095b860d7",
    "1ba1117d2a9e0ec7",
    "db5112009d42bb81",
    "5b5e2a7164eeaaa2",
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
const SUSPENSION_HASHES: [&str; 21] = [
    "3e9676477599b77d",
    "82cea33bf69fceba",
    "e7fec6388b17b66b",
    "99c6693ff68389d7",
    "fe1b4feb6d9deea4",
    "d3fa210e8cff9120",
    "d2e0b269a193e07c",
    "64ff22ad73fe8214",
    "b2607f9efb64fef6",
    "e29444c466c4cd0b",
    "b8afd8bd38866471",
    "8ab21972e1545597",
    "f1a9f8f6f8e2c084",
    "d6a86b6fb01c2ada",
    "563c1b49f19692df",
    "3fa24a83739c5799",
    "a000cb7a58967b85",
    "aa3a3b4b0b416f0d",
    "7705234931b25bf1",
    "af65ce4a9ba231d7",
    "42239fc34209c05c",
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

/// The slope scene's checkpoints: each car's tick 0, tick 60, the throttle, and every 60 of
/// the twelve seconds it drives (the climb, then the fail). They move only when the Rapier
/// version moves (the root `Cargo.toml`) or when vehicles, the terrain's height field, the
/// tick or the commands change on purpose: re-pin them then, natively and in CI's
/// `wasm-hash` job. Re-pinned on 2026-12-05, when the scene came onto the wheel model of
/// step 1, and on 2026-12-04 for the tyre forces of step 2: its car's tyres grip from their
/// slip (a peak of about the friction over their load: no limit here, the engine's force is,
/// at 18.95 degrees), and it still climbs the 12-degree ramp and stands on the 25-degree one.
const SLOPE_HASHES: [&str; 30] = [
    "a1d7da827f897534",
    "668c9dcc2040d07d",
    "406b2100590e2fbd",
    "0cdd55f590a47e56",
    "db683770005ab7a1",
    "14ff57799cad40bc",
    "9e167820859c50d6",
    "a192bc5c27148aa1",
    "df9d38a4e61b4baa",
    "ee2a577b437bf1c0",
    "6adde6a61d674a7e",
    "70a4417878820bfe",
    "9123416c8ac9c189",
    "af3d7ef6e8e39cee",
    "e47c88ad147ee4a8",
    "078cdd598de94342",
    "f2272112651ae506",
    "7dd64ab248fc7e46",
    "b11e762f06340a0d",
    "313359f3addafc47",
    "daf8d90b3e205f2f",
    "e4d7433f2f56d937",
    "3bed2fec3c3333d7",
    "d7b040008b9963fd",
    "2e8403d8089b7abe",
    "6a1c2e1b21e5ebcc",
    "e66ab75f3daebc0b",
    "a12b6607f7616928",
    "1a953e182f4b2d32",
    "a7da46b353cb52bb",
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
    "83bba6f6c34eafcd",
    "80320c8646336e41",
    "c40634ada310fa8b",
    "0650b43361c03fee",
    "1b5ddd8b9e8386df",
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
const LOOSE_SOIL_PINS: [&str; LOOSE_SOIL_HASHES] = [
    "bc0178509cf9d8cc",
    "fefa412bcddf677b",
    "493fe3848f312dbf",
    "fd46bce3c3273371",
    "eeb6540f004be664",
    "4703fd47aac4d8bc",
    "e711e385541a90de",
    "b2465ddd14462174",
    "67dfb27e227d7911",
    "c8d60d290afa909d",
    "e400cf9b6c19bd6e",
    "54377a0f1d10b549",
    "a7a93b11415d4710",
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
    "a68ddd963944a042",
    "b2e7b0d3ab8f71ec",
    "8b775af28453e374",
    "10aa59af0f977358",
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
const SURFACE_DRIES_PINS: [&str; SURFACE_DRIES_HASHES] = [
    "a0d23bc2e3d98126",
    "a142627327c0acb8",
    "08abaff13ed73563",
    "00cce3d3ec9c5429",
    "5b2976efa8f2759a",
    "69a138f6776123a4",
    "0f958bc7f473d417",
    "5388beb63fcd3571",
    "d5e38d3708706db7",
    "3a1ea2a598136356",
    "a0f2f640cae1c343",
    "0aeef225d06dde97",
    "eb5ef102005de24c",
    "f6ca7c23fbc663cd",
    "7a2a4d4591dfbd41",
    "370973fb87d112a1",
    "93388f98161249b5",
    "d1f5a65899309fda",
    "5b0eede239ccbcf8",
    "622eedadf838e8e3",
    "d33c9e3488f66d76",
    "704e881446775396",
    "8d0b9907381a7964",
    "4cd4e4b6ae929bdb",
    "98d2ce23d997e4b5",
    "184fdb32ac92f44c",
    "c7663144aa27219c",
    "c44e6c969be8233d",
    "5a87ec62649f83cf",
    "a23cfa1f42f9b853",
    "260edb4fa3f35166",
    "95150470e4959a24",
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
    "f885dc6454841b94",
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
/// on joints whose actuators ramp their speed (half a second to it). Re-pinned the same day
/// for the actuator hold (`docs/design/physics.md`, *Actuators*, the motor): every joint now
/// scales its motor's speed by the chain it drives and asks the chain's weight and what it
/// lacks on top, so every pose after the first order is another by a fraction of a degree;
/// the scene's oracles (the crate tipped, lifted, raised, the blade lifted, the jib stalled)
/// all stand.
const HYDRAULICS_PINS: [&str; HYDRAULICS_HASHES] = [
    "69bc48b374f96927",
    "b95883afc91ec09d",
    "f57b94a73adb90b0",
    "059e8aac99378f29",
    "bf9fb9d782b63038",
    "7236d86075ab1a0c",
    "9b629e709b4aa8b1",
    "9b310ac4dfa56ae1",
    "f80e97a446dd50b9",
    "20d7454d83b18e2d",
    "b029a67c2143d63a",
    "00835494ce430300",
    "ab4bf6f1b4b42aaa",
    "45f3e1cbb569c9fb",
    "f1bcbe57739a7b10",
    "f08bcb89db3beddf",
    "f08bcb89db3beddf",
    "7908fef73221515b",
    "fc4129e4098ee4db",
    "fc4129e4098ee4db",
    "585ffe9e3c5c29df",
    "332ecebb18fa7ec7",
    "83b1c2fc15f03766",
    "9c9c261e44b4ad7b",
    "9c9c261e44b4ad7b",
    "b8f4819477f6bbab",
    "17ffa1bed85d4da4",
    "eb2b2da74ba2efbe",
    "3c94bef7b5958680",
    "bffeb52096e92720",
    "bffeb52096e92720",
    "bd445faeefcdf928",
    "5631cad79aa2e6de",
    "19421eb6e3a545c5",
    "5fd010dfaabc4e16",
    "5fd010dfaabc4e16",
    "659694166ad08a13",
    "af9d5484607db42e",
    "33348f478185e3ab",
    "42cd35f8c5fc9c70",
    "42cd35f8c5fc9c70",
    "76df1fae837a87e4",
    "d24b6dee3b5941c6",
    "d24b6dee3b5941c6",
    "ef6b9c9a5d7a9f7d",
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
/// (a failure there is `outcome`'s); here the bits are pinned. Re-pinned 2026-12-21 for the
/// actuator hold (`docs/design/physics.md`, *Actuators*, the motor): the stick now holds its
/// angle under the laden bucket within half a degree where it crept short, so every pose
/// after the dig is another by a fraction of a degree; the outcome's oracles all stand.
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
            "e60c004eb11cc1f5",
            "1c2c67b68c3e5f85",
            "ceda7acd9348c101",
            "90159d7b710dfc8d",
            "3dd94fe5eb90e28b",
            "93216074bf38c34a",
            "a557c653e6b798c1",
            "d6832395c3c9854c",
            "ac528b1cb6fa24b0",
            "e349b1c1154d69d5",
            "7ec6fae0c55ab2f8",
            "453808f6a586652e",
            "cc6078b77f0d2bd8",
            "b9649bcf3af28133",
            "01d656cf9d1ed083",
            "f7a91c9c773bc68d",
            "32377dc30d653431",
            "8993fd0107fe066f",
            "e1cdac9bac5942ef",
            "5793f508bdadf8c5",
            "ef6135ab58b9201f",
            "19becf558bc084fe",
            "a662630b07e26c57",
            "a662630b07e26c57",
            "13def3ec5d187fad",
            "098fed7edde4909a",
            "03dd28c0e71320ef",
            "fe77d9cf0b1989ad",
            "139fe7671ff4b39b",
            "54e40e34fc744b69",
            "1159027058b5c182",
            "190477ebce715bb1",
            "7b2b1848ddf76cd7",
            "7b2b1848ddf76cd7",
            "8a3f53dba53aa119",
            "901d6e1d4b2b1f21",
            "9b75f18f7a459e0e",
            "353c7d4a77f62c3d",
            "0b2e1156dfe7556d",
            "e6da9bfe6e1745bc",
            "7612bd8f28c6f14f",
            "1699916d9cfcc56d",
            "6ec75df53c96daae",
            "8b2424c9862d0474",
            "6ec75df53c96daae",
            "ba4e72013ea4352c",
            "ff19410c58f420d9",
            "ff19410c58f420d9",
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
/// Nobody drives in it and no parking brake comes on: every
/// state hash is as it was. Re-pinned 2026-12-22 at *the truck stopped* alone, a note whose
/// text is `vehicle.inspect`'s answer, which shows `parking_brake` and `has_parking_brake`
/// since that date (`design/vehicle-dynamics.md`, *The parking brake*).
const DUMP_BODY_PINS: &[&str] = &[
    "d1fc198aa8823e9c",
    "6ccf0f21b1ae9a42",
    "53deec0f2d1f33da",
    "6cab8ddf90c0836c",
    "4679a24b9313d703",
    "ed42f601339f4d62",
    "75da225eb71d7e55",
    "e83ba8f1f8a6732b",
    "efc18c84661d4cd0",
    "5273f297c0784bcf",
    "07bfc02dfd278a33",
    "dfd75dbda257e26c",
    "81802b3337f547a2",
    "e1ec8c238152084c",
    "62cffa07bfc17efc",
    "e0fd3ee1a758ce32",
    "7f1af512fa900b02",
    "3357717bba178e55",
    "617cc2fe6d58d35e",
    "617cc2fe6d58d35e",
    "944d49d1aef53bde",
    "853cf4e8d0fdef86",
    "d5a127a5ad8e6666",
    "ef840443957fc25c",
    "9403c2e6b4766560",
    "891106de63b17993",
    "8429950a6436ee5b",
    "8429950a6436ee5b",
    "8bb4cb21f1fe51f9",
    "1af5dbb5cdc915e4",
    "af71b0fb96079eac",
    "efa681640894c917",
    "deebf3d0a9bca705",
    "45790f2c4d66715c",
    "9b024a64b34ec82e",
    "91867d8281854fd0",
    "4991585b54af6ba6",
    "46c754a49c84d068",
    "159abd492aab8338",
    "159abd492aab8338",
    "16843b75ef538c4e",
    "0f301808f69fa39e",
    "84bd8d8a7fe9fb20",
    "f9f61e3093db837a",
    "f4896cd1691577c3",
    "92ef1c50bbc9281c",
    "a383f59831111030",
    "1c8887ccd4f3e50e",
    "c662a128a983276e",
    "c662a128a983276e",
    "b62838e50ab2cb76",
    "870bd9ef74caa991",
    "5645f914a83c2134",
    "62f76a3e6736c7f4",
    "fb5b9933e1b327c6",
    "71cd59e3201541ba",
    "bbf9fc5464fa23a7",
    "ed8087805159906f",
    "b1f8a3259e968800",
    "37d1b763299c8816",
    "67d2e14d14ecf211",
    "17a43cc86c41f769",
    "047cc43b4f91e2f5",
    "460194f9c0cb55ff",
    "23cda8129c0ef3ee",
    "d94f3adbe6a3588d",
    "e64961fea8dbf024",
    "3c3a8e7086ce1a8a",
    "a12623e455fb2f0a",
    "725c779b9e9455bb",
    "d2908b4db99294d6",
    "4508cbba8e1e7726",
    "1260551f8e518ea0",
    "b36da0d7c2ccf266",
    "459cf36cc806ea51",
    "eaf4d27eb8db6a46",
    "f6aed2132ab2782e",
    "b28e6639993ec955",
    "8ea4e8029bba9c31",
    "baed7b1831e2b856",
    "baed7b1831e2b856",
    "d66a425ca713add6",
    "5a2811c26c8edd95",
    "afcf648d40bbc03d",
    "749bb4de9be626da",
    "d49dba971fe00e8c",
    "7ea8fdccd47257d6",
    "b5de4011048992f3",
    "b5de4011048992f3",
    "2eb8df4c83a8b34b",
    "4a81a25220b2fefe",
    "93c312200f017731",
    "46ba6128e6c5bdff",
    "17b2baa54c80e35d",
    "7fd6b8d5a2f72d2c",
    "367868cf93781165",
    "ecbf31ba33094ea7",
    "16c5481d74627b22",
    "1a3363ce35a8e8df",
    "f3706235d83069ef",
    "f3706235d83069ef",
    "5fe34d62fa5fa6a9",
    "43e0b5bcb0fae67e",
    "fdb3b075a3b3e479",
    "45e48b018bbb1353",
    "530be4e55c8a285f",
    "0ed6d03ef01ec89f",
    "0975b8cdbe93e6f1",
    "9efe14ecbc8ca4b2",
    "4204cb140fe4fbc4",
    "4204cb140fe4fbc4",
    "c764f6b012c5f135",
    "38abc9945efcb26a",
    "d644d066db652343",
    "8f0628ebf88287db",
    "8ec35d33da425f11",
    "741edc3674aefe83",
    "83a6b3b878a71620",
    "b0e3b05104e1f21b",
    "5226c853bb10ef09",
    "8dcf5beef4be704c",
    "02633da65fe24c5a",
    "e1f8089c38d8108a",
    "de3ecc346ab9d6d1",
    "6cf6b9c1df591028",
    "1899c800eedc9a99",
    "586362c12cf5ecbc",
    "532d4a1152ffaef0",
    "ecb95838f488723b",
    "38ad67e5821116bf",
    "5043222da54d8da6",
    "66994ac687d0bc8a",
    "003c0a085917f652",
    "b3eb689e215a5b2e",
    "1d8d982316673e52",
    "3a80b03a709339c5",
    "bc2b19210809cef0",
    "ec5745eca3e609f1",
    "9010c0c63c186d84",
    "f7fcbadf3a84b28d",
    "9e8deb145b74bf81",
    "d6f25cf54d5263bf",
    "2287d4ebeb5dfafc",
    "946a095b9c6c1a2a",
    "4e2fd74edae898bc",
    "ea86d88b3038c91f",
    "f90844b9d1c737c1",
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
    "stick in 2",
    "tick 3360",
    "tick 3420",
    "tick 3480",
    "tick 3540",
    "boom down 2",
    "tick 3600",
    "tick 3660",
    "tick 3720",
    "tick 3780",
    "bucket curling 2",
    "tick 3840",
    "tick 3900",
    "tick 3960",
    "tick 4020",
    "tick 4080",
    "tick 4140",
    "boom lifting 2",
    "tick 4200",
    "tick 4260",
    "tick 4320",
    "tick 4380",
    "tick 4440",
    "tick 4500",
    "ring to the truck 2",
    "tick 4560",
    "tick 4620",
    "tick 4680",
    "tick 4740",
    "tick 4800",
    "tick 4860",
    "tick 4920",
    "tick 4980",
    "tick 5040",
    "tick 5100",
    "bucket opening 2",
    "tick 5160",
    "tick 5220",
    "tick 5280",
    "tick 5340",
    "tick 5400",
    "tick 5460",
    "tick 5520",
    "tick 5580",
    "ring home 2",
    "tick 5640",
    "tick 5700",
    "tick 5760",
    "tick 5820",
    "tick 5880",
    "tick 5940",
    "tick 6000",
    "tick 6060",
    "tick 6120",
    "tick 6180",
    "bucket closing 2",
    "tick 6240",
    "tick 6300",
    "tick 6360",
    "tick 6420",
    "tick 6480",
    "stick in 3",
    "tick 6540",
    "tick 6600",
    "tick 6660",
    "tick 6720",
    "boom down 3",
    "tick 6780",
    "tick 6840",
    "tick 6900",
    "tick 6960",
    "bucket curling 3",
    "tick 7020",
    "tick 7080",
    "tick 7140",
    "tick 7200",
    "tick 7260",
    "tick 7320",
    "boom lifting 3",
    "tick 7380",
    "tick 7440",
    "tick 7500",
    "tick 7560",
    "tick 7620",
    "tick 7680",
    "ring to the truck 3",
    "tick 7740",
    "tick 7800",
    "tick 7860",
    "tick 7920",
    "tick 7980",
    "tick 8040",
    "tick 8100",
    "tick 8160",
    "tick 8220",
    "tick 8280",
    "bucket opening 3",
    "tick 8340",
    "tick 8400",
    "tick 8460",
    "tick 8520",
    "tick 8580",
    "tick 8640",
    "tick 8700",
    "tick 8760",
    "ring home 3",
    "tick 8820",
    "tick 8880",
    "tick 8940",
    "tick 9000",
    "tick 9060",
    "tick 9120",
    "tick 9180",
    "tick 9240",
    "tick 9300",
    "tick 9360",
    "bucket closing 3",
    "tick 9420",
    "tick 9480",
    "tick 9540",
    "tick 9600",
    "tick 9660",
    "stick in 4",
    "tick 9720",
    "tick 9780",
    "tick 9840",
    "tick 9900",
    "boom down 4",
    "tick 9960",
    "tick 10020",
    "tick 10080",
    "tick 10140",
    "bucket curling 4",
    "tick 10200",
    "tick 10260",
    "tick 10320",
    "tick 10380",
    "tick 10440",
    "tick 10500",
    "boom lifting 4",
    "tick 10560",
    "tick 10620",
    "tick 10680",
    "tick 10740",
    "tick 10800",
    "tick 10860",
    "ring to the truck 4",
    "tick 10920",
    "tick 10980",
    "tick 11040",
    "tick 11100",
    "tick 11160",
    "tick 11220",
    "tick 11280",
    "tick 11340",
    "tick 11400",
    "tick 11460",
    "bucket opening 4",
    "tick 11520",
    "tick 11580",
    "tick 11640",
    "tick 11700",
    "tick 11760",
    "tick 11820",
    "tick 11880",
    "tick 11940",
    "ring home 4",
    "tick 12000",
    "tick 12060",
    "tick 12120",
    "tick 12180",
    "tick 12240",
    "tick 12300",
    "tick 12360",
    "tick 12420",
    "tick 12480",
    "tick 12540",
    "bucket closing 4",
    "tick 12600",
    "tick 12660",
    "tick 12720",
    "tick 12780",
    "tick 12840",
    "stick in 5",
    "tick 12900",
    "tick 12960",
    "tick 13020",
    "tick 13080",
    "boom down 5",
    "tick 13140",
    "tick 13200",
    "tick 13260",
    "tick 13320",
    "bucket curling 5",
    "tick 13380",
    "tick 13440",
    "tick 13500",
    "tick 13560",
    "tick 13620",
    "tick 13680",
    "boom lifting 5",
    "tick 13740",
    "tick 13800",
    "tick 13860",
    "tick 13920",
    "tick 13980",
    "tick 14040",
    "ring to the truck 5",
    "tick 14100",
    "tick 14160",
    "tick 14220",
    "tick 14280",
    "tick 14340",
    "tick 14400",
    "tick 14460",
    "tick 14520",
    "tick 14580",
    "tick 14640",
    "bucket opening 5",
    "tick 14700",
    "tick 14760",
    "tick 14820",
    "tick 14880",
    "tick 14940",
    "tick 15000",
    "tick 15060",
    "tick 15120",
    "ring home 5",
    "tick 15180",
    "tick 15240",
    "tick 15300",
    "tick 15360",
    "tick 15420",
    "tick 15480",
    "tick 15540",
    "tick 15600",
    "tick 15660",
    "tick 15720",
    "bucket closing 5",
    "tick 15780",
    "tick 15840",
    "tick 15900",
    "tick 15960",
    "tick 16020",
    "what the oracles saw",
];
/// The native hashes of the coarse dig, pinned 2026-12-21 with the scene: five buckets on 2 m
/// cells, loaded into the truck parked beside the excavator.
const DIG_COARSE_PINS: &[&str] = &[
    "e321a624d068f291",
    "311bd0376e21590d",
    "fd1506f78246dd30",
    "72688a92a79d0e8a",
    "5cc8d9fca40e9964",
    "ef068f5243a7e6a8",
    "be1cc30fcc9d65f6",
    "a91c97cdfe8ee87a",
    "d65b42d3e8b15fa8",
    "40f31f1091daf571",
    "3bcda64b31a9c1be",
    "30417bf76ca9177a",
    "88bdc0046e2067c8",
    "a8298df3dabd372e",
    "33c2690b6102edb2",
    "9b18b303ea1d6f42",
    "ede671bbc12979d2",
    "2b2813f55215a052",
    "f607fc70bdcec547",
    "87a478bf17fc8077",
    "da2fe7cf60af55f7",
    "d96aaf4e91651381",
    "e79c447f8e6f6799",
    "da02c4f5112416d3",
    "6b70a8a40e3096ab",
    "60e6b0048ea681b3",
    "aa1329017b297d86",
    "8b44332e2e813a08",
    "93c8972e6bbf9bea",
    "4fc28e47c560fa35",
    "480c317da821e0d7",
    "1341a5d2b9251c81",
    "fc0c3cf86917ec29",
    "e726bc48b007680b",
    "c1418eed7bcc7748",
    "0f47b414b0c6d46f",
    "c991c3dd0c4097bf",
    "dc054bdca4e5ad62",
    "103ee3aec2d52118",
    "e04adb4c65dafa58",
    "5bdcf2737eb30046",
    "6f35ec233fd5abdb",
    "c9b32d5faa6a4a20",
    "f61486efaa3aed54",
    "99f4b32a73de5c6d",
    "1e0275a42f3ae638",
    "1eb9b5a779db28d8",
    "046d02f3bbb889d2",
    "5ce7d07c19add417",
    "13b0234ae4a84f63",
    "dea387dbcdb2b215",
    "c30df688253f1a5f",
    "91cae7b8705bc9e9",
    "b8abcae6221736cd",
    "41811610af721cd1",
    "56b099be20336e78",
    "d502f99bc33fe0f4",
    "c795c912d4a52ff0",
    "edbea0acd1cc7a04",
    "fd2794a4dbcc250e",
    "b962922c34c58ad9",
    "78f96f7b3693bc2f",
    "35f7b5ecc63fd607",
    "cafcb7086fcf22a1",
    "cafcb7086fcf22a1",
    "0b046ae9d60ba1e3",
    "b3cc9d43056567e5",
    "4e2a750749546944",
    "3df02fd236d70d13",
    "1513a910b918fef0",
    "8d27906795e36f2f",
    "e10f57395f586215",
    "c9959d9bfcf003fb",
    "76feef042046c8ff",
    "01aa67d9f0323f95",
    "c73d544c88d321e2",
    "e2ff7db247a3a4ee",
    "eead4c9f04eae7ea",
    "442552c0ed093f79",
    "7ef099631dec93cb",
    "2b650067fba23c37",
    "221bb5a1a33e24be",
    "b9daa977b00c6c3e",
    "d5421e1c86253449",
    "1bff145b788a2e99",
    "cbf85ce30d1f1e5a",
    "91118be71ee299ac",
    "6b6b13c16ce213de",
    "76f933f99ff3387c",
    "155dd7dd6fcfb9f0",
    "c055e666259c69b0",
    "3bc181d7589d381d",
    "265acf36005609e5",
    "d52a63d688538186",
    "acbc4f90aaf64890",
    "b221abd165a6cec4",
    "30e3c3cfd571e600",
    "8f98542e381b84b1",
    "ca39eb2414fffb62",
    "21ea6ae73beeffc0",
    "b3c096aba5f4c1c5",
    "670451adf73e3489",
    "fb737339d8022fa9",
    "b06ac80aea0f3459",
    "d9932d72ecc65618",
    "d0975ce04a5420fc",
    "83f8221b2dcaf179",
    "fa2bdb9c7aead570",
    "ffd048a42968309a",
    "c393bdd9403bd127",
    "44461c50038920a6",
    "0c70d5870057eaae",
    "fc6c991b30cb6b6e",
    "43645b315cd346f2",
    "3f0d5e63dfc29b98",
    "6cb51be0772bd5fe",
    "32580cb6f958d362",
    "e1b70d30b9a45236",
    "b426f18de335a30d",
    "3036c32dc6fee699",
    "f28e5d309363b834",
    "2eb1a8950b01e6b3",
    "f466a027fe286568",
    "c28bb7c7feab5b3c",
    "38d6d7eea4d3809c",
    "38d6d7eea4d3809c",
    "8fb515b79fe62839",
    "304f69247b3cd685",
    "ea14ebde5b110f3c",
    "6b9978ba1a76b363",
    "7cd1b31b4a1711dc",
    "a2096726dfaa1b93",
    "8287ccd6f0a7b446",
    "798112f87547d698",
    "cd2303d995af2b21",
    "e0af9ebcdab7cf2b",
    "622aa705924f6f67",
    "7bc0d466aa7b2042",
    "b9c5f3dd65b6d9c5",
    "7f673a417e31edcd",
    "8fa1c62d61b78826",
    "7b87e6c39f3423f1",
    "8f629b0413c443be",
    "d693a72f96fa62f0",
    "ef7260dea22dd5a7",
    "26955f44041590da",
    "51a735dbd9969e2e",
    "de34163428241c67",
    "55048f66dad3f0d3",
    "c500064f3faf71fd",
    "b41da32fa274b636",
    "872e8e98883dc6cc",
    "9dd3b553ca854adf",
    "08379edd267d1674",
    "42387d2b55882ae4",
    "622ed5e895046048",
    "8001055da0753561",
    "5b002f3e0c1fdb0e",
    "e54581d8fb218c6c",
    "b20e9e7af73f7e51",
    "5ba96ea98fede46f",
    "59d912c41d5ead2d",
    "4299129bac1cbf8d",
    "97e1f063d26ce3b6",
    "73f253d0dfe0ca0e",
    "0186c667f99625d0",
    "e9c2bd6de1ed7204",
    "7923716cd4b45d00",
    "1b84b635598c2ea8",
    "270c578359b9b596",
    "48624286a3728dd9",
    "b69ac428aebc3a4f",
    "b78e5556402bcbd5",
    "345af8fdabe13a8f",
    "28f68a169f60ebd8",
    "29bcb971f5da4199",
    "80cf6a78cef8da3d",
    "5e47417e5a4f7bf0",
    "c348ee00e2e23490",
    "1a67238a0687f675",
    "ab67389bdae5d3d9",
    "d04bd1a5d77a65b6",
    "8d36dcc28818503d",
    "7d74abd70b6c7607",
    "2b1991667c2ad288",
    "d9c1d8886161237e",
    "d9c1d8886161237e",
    "da0e76c2328bf0f3",
    "01b31b9890542433",
    "59636445678b1b37",
    "806dc9d1f2f11d88",
    "73b20125b7a17f05",
    "180d253da949d412",
    "7c62b60a25a68854",
    "eadd708e019da15f",
    "e54c0544da131f1e",
    "c954550aafce9638",
    "35576166c5b173cb",
    "0f6e252f8a342b73",
    "b353c267f54a3a7e",
    "60b1e1810c06c2ff",
    "8002f49a54ea67d4",
    "c8207951fcb82ecb",
    "dff5d6262b12b6f2",
    "0c73a4917404d909",
    "29fc4d30ca6ed33a",
    "c4b6ef32865c9f1f",
    "cac41934804f4c1c",
    "62a0b4012a5833db",
    "e7bbf7d90838635d",
    "14013c750e57a483",
    "d705e01b3335f1f1",
    "ebbf29ee387559b3",
    "385ddf422656a0ec",
    "a03befdd798fd54d",
    "d5c1ee65d9636819",
    "2983426115634326",
    "c4b8cef463ee8744",
    "b3854aaba22c24ac",
    "3fd2b7fc13ead4d7",
    "de07908f93e9dad1",
    "04702efe2445899b",
    "fd68f1f832ab6ec8",
    "dff69e18bb77749c",
    "58e6a184d94d95c9",
    "aacab7090d5c551b",
    "24c88bfa97fe4a97",
    "f3ea79718ac0fedc",
    "c843702cf8cc7b09",
    "af132472e2071fa7",
    "5cfc6d968016aecd",
    "fe9840c5e0be1318",
    "fae4531c39a6292d",
    "a87a5d1087b47567",
    "2426fce370760844",
    "433156808e4043b0",
    "c56f971fc6e4dd93",
    "e22a911c299dbe7c",
    "d49afdffad29dfdb",
    "ffd1c4548955b5f4",
    "5a3ac5f645da9f1f",
    "ced50f0b8aa34b3b",
    "9741958672d57a6c",
    "02e377148817d583",
    "ccdf1e5fcc351dfd",
    "da4cef6b918d0d0d",
    "dba2b5322559615d",
    "dba2b5322559615d",
    "686d6b71840dc6c3",
    "537811ec46884d1d",
    "565855dd6c422e88",
    "73d586e86c0e3854",
    "37ff3751fbd6081f",
    "f4a2393fb6f55ee7",
    "af7ab7d7f42c8aa1",
    "26620bab00174fad",
    "f3dd5b6a15ee50ae",
    "36517e6628213efc",
    "1216f9fd3504e44d",
    "118e7ad9f5dda216",
    "f6f078199184ecdc",
    "5412e588d34b2f9e",
    "c1f38a16c5685d5d",
    "52f521b207b664fb",
    "7ecd41ebf9671724",
    "16e7e164f81740d2",
    "64dfe0ec6711e7dd",
    "d64120db24b0f75d",
    "e8472b85419e18fa",
    "fafa07dfd00b92e3",
    "a2f0655add58dba2",
    "265d8ca27fa001d0",
    "e503204eacdc3d3d",
    "a9637f403cac75fc",
    "ca628db68eee3c19",
    "839e1580a5fd6bf5",
    "b67a88ca991dbeaa",
    "09b1fe5304e4346f",
    "907258d43358ad38",
    "32c0f5893dd86b01",
    "7ee6a603c2e70567",
    "374bb19c9ff65a0d",
    "75e377f749c253c7",
    "b829f173d8a42ea0",
    "a4bbf640dec01b83",
    "8fcaad72065f23d7",
    "a0bf8e9b51a9f315",
    "091d29c149524e6d",
    "a3e8e55979aa347e",
    "c14e586a9f0881ab",
    "d32063ed2de3a9e7",
    "c7be1706a985d7e5",
    "7e004e1a5b198cd0",
    "9687b3814a3c2157",
    "f895ef5081aa75a8",
    "1ff42dfd57d545d8",
    "62fb5e25ffa459cd",
    "a474dd342284ac00",
    "5001b50b76aefc28",
    "332966c0591d2dc9",
    "0eded2a1b0e3012c",
    "6ccaf528d53d6cc8",
    "d206e06c3958f57c",
    "eec8c6b5528513b2",
    "8478b64fd8eac170",
    "6dfcfc5670828b0f",
    "e6ce196e80b1f5bf",
    "78ff36554b307ebf",
    "0676a8a32faf0263",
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
/// first two are one: the loaded copy is the run at the tick it was saved at.
const SAVE_SITE_PINS: &[&str] = &[
    "1ba18563d6058131",
    "1ba18563d6058131",
    "74d334df7b86a5fe",
    "bed9f5cae1068c3a",
    "3001beeca309de03",
    "c49ca5b34bb811fc",
    "f6222a0952615028",
    "f5f0401331428c53",
    "bf6b550582da518d",
    "78cebca4dcd11d7b",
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
