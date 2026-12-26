//! Soil seen falling (`docs/design/effects.md`, *Falling soil*): what leaves a body, a
//! bucket, a wall or a blade's ridge is a run of clods from the line it leaves over, in the
//! soil's colour, and a fall later a run of dust where it lands; both end with the fall; a
//! soil says how it falls or that nothing is seen; many machines at once stay within the
//! share soil has; and none of it moves the simulation.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_engine::Session;
use gamecraft_engine::effects::EffectRun;
use gamecraft_engine::soil_falls::{SOIL_PARTICLES_MAX, SOIL_RUNS_MAX};
use gamecraft_world::joint::{Fixed, Joint, JointKind, LinearActuator, Prismatic};
use gamecraft_world::sculpt::TerrainLayer;
use gamecraft_world::{
    Body, Component, Emission, EntityDraft, Shape, ShapeKind, SoilLoad, Terrain, TerrainSource,
    Tool, World,
};
use serde_json::{Value, json};

/// The colour of the ground the sand is.
const SAND: [f64; 3] = [0.76, 0.68, 0.5];
/// A truck's body and its tail, at its +z end.
const BED: [f64; 3] = [2.4, 0.2, 5.6];
const TAIL: [[f64; 3]; 2] = [[-1.2, 0.1, 2.8], [1.2, 0.1, 2.8]];

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

/// Flat sand, 64 m square.
fn sand() -> World {
    let mut world = World::new("soil-falls", 3);
    world.terrain = Some(Terrain {
        size_m: 64.0,
        cell_m: 0.5,
        source: TerrainSource::Flat { height_m: 0.0 },
        layers: vec![TerrainLayer {
            name: "sand".into(),
            color: SAND,
            roughness: 0.9,
            material: None,
            made_of: None,
        }]
        .into(),
        paint_rules: Vec::new().into(),
        edits: Vec::new().into(),
        material: None,
    });
    world
}

/// A box with a tool, held to the world by `joint` where it stands.
struct Part {
    name: &'static str,
    at: [f64; 3],
    pitch_deg: f64,
    roll_deg: f64,
    size: [f64; 3],
    tool: Tool,
    load_m3: f64,
    joint: JointKind,
}

impl Default for Part {
    fn default() -> Self {
        Part {
            name: "Body",
            at: [0.0, 3.5, 0.0],
            pitch_deg: 0.0,
            roll_deg: 0.0,
            size: BED,
            tool: tool(Tool::body(TAIL), 4.0),
            load_m3: 0.0,
            joint: JointKind::Fixed(Fixed {}),
        }
    }
}

fn tool(mut tool: Tool, capacity_m3: f64) -> Tool {
    tool.capacity_m3 = Some(capacity_m3);
    tool
}

fn put(world: &mut World, part: Part) {
    let mut components = vec![
        Component::Shape(Shape {
            kind: ShapeKind::Box,
            size: part.size,
            ..Shape::default()
        }),
        Component::Body(Body::of_mass(800.0)),
        Component::Joint(Joint::to_world(part.joint)),
        Component::Tool(part.tool),
    ];
    if part.load_m3 > 0.0 {
        components.push(Component::Load(SoilLoad::new(part.load_m3, "sand", None)));
    }
    world
        .add_entity(EntityDraft {
            name: part.name.into(),
            position: part.at,
            pitch_deg: part.pitch_deg,
            roll_deg: part.roll_deg,
            components,
            ..EntityDraft::default()
        })
        .unwrap_or_else(|e| panic!("{}: {e}", part.name));
}

/// A body tipped 50 degrees over its tail, laden with `load_m3`.
fn tipped(load_m3: f64) -> World {
    let mut world = sand();
    put(
        &mut world,
        Part {
            pitch_deg: 50.0,
            load_m3,
            ..Part::default()
        },
    );
    world
}

/// The runs `query.particles` lists of a source.
fn runs_of(s: &mut Session, source: &str) -> Vec<Value> {
    run(s, "query.particles", json!({}))["runs"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["source"] == source)
        .cloned()
        .collect()
}

/// The run as a host draws it.
fn drawn(s: &Session, listed: &Value) -> EffectRun {
    let id = listed["id"].as_u64().unwrap();
    s.effect_runs().into_iter().find(|r| r.id == id).unwrap()
}

fn step(s: &mut Session, ticks: u32) {
    run(s, "sim.step", json!({"ticks": ticks}));
}

#[test]
fn a_body_that_tips_lets_clods_fall_from_its_tail_and_dust_rise_where_they_land() {
    let mut s = Session::new(tipped(3.0));
    run(&mut s, "sim.start", json!({}));
    step(&mut s, 5);
    let clods = runs_of(&mut s, "soil");
    assert_eq!(clods.len(), 1, "one fall, one run: {clods:?}");
    assert_eq!(clods[0]["entity"], 1);
    assert_eq!(clods[0]["emitting"], true);
    // What the simulation says of the same tick.
    let falls = run(&mut s, "tool.inspect", json!({"entity": "Body"}))["falls"].clone();
    assert_eq!(falls[0]["how"], "dump", "{falls}");
    assert_eq!(falls[0]["soil"], "sand");
    assert!(
        (falls[0]["volume_m3"].as_f64().unwrap() - 3.0 / 60.0).abs() < 1e-6,
        "a sixtieth of the load a tick: {falls}"
    );
    // From the middle of the tail, as wide as it, out and down, in the sand's colour.
    let shown = drawn(&s, &clods[0]);
    let at = shown.origins[0].position;
    for (axis, at) in at.iter().enumerate() {
        let ends = [0, 1].map(|end| falls[0]["line"][end][axis].as_f64().unwrap());
        assert!(
            (at - (ends[0] + ends[1]) / 2.0).abs() < 0.02,
            "{at} of {falls}"
        );
    }
    assert!((shown.emitter.box_m[0] - 2.4).abs() < 1e-6);
    assert!(shown.emitter.direction[1] < 0.0 && shown.emitter.direction[2] < 0.0);
    let turn = gamecraft_math::DQuat::from_array(shown.origins[0].rotation);
    let out = turn * gamecraft_math::DVec3::from_array(shown.emitter.direction);
    assert!(out.z > 0.1 && out.y < 0.0, "out over the tail (+z): {out}");
    // (a clod is a shade darker than the ground).
    let [r, g, b, a] = shown.emitter.color[0];
    let shade = f64::from(r) / SAND[0];
    assert!(
        (0.5..1.0).contains(&shade) && a == 1.0,
        "{shade} of the sand's"
    );
    assert!((f64::from(g) - SAND[1] * shade).abs() < 1e-6);
    assert!((f64::from(b) - SAND[2] * shade).abs() < 1e-6);
    // It lives about as long as the fall takes: the tail is some 1.3 m up.
    let fall_s = (2.0 * at[1] / 9.81).sqrt();
    let [from, to] = shown.emitter.lifetime_s;
    assert!(
        from > 0.5 * fall_s && to < 1.3 * fall_s,
        "{from} to {to}, a fall is {fall_s}"
    );
    // The dust waits for the first of it to land.
    assert!(
        runs_of(&mut s, "soil_dust").is_empty(),
        "nothing has landed"
    );
    step(&mut s, 40);
    let dust = runs_of(&mut s, "soil_dust");
    assert_eq!(dust.len(), 1, "{dust:?}");
    let lands = dust[0]["at"].clone();
    let height = lands[1].as_f64().unwrap();
    assert!((0.0..1.5).contains(&height), "on the ground: {lands}");
    assert!(lands[2].as_f64().unwrap() > at[2], "beyond the tail");
    // The load is out: both end.
    step(&mut s, 90);
    for source in ["soil", "soil_dust"] {
        assert!(
            runs_of(&mut s, source)
                .iter()
                .all(|r| r["emitting"] == false),
            "{source} ends with the fall"
        );
    }
    step(&mut s, 180);
    assert!(runs_of(&mut s, "soil").is_empty() && runs_of(&mut s, "soil_dust").is_empty());
    let after = run(&mut s, "tool.inspect", json!({"entity": "Body"}));
    assert!(after.get("falls").is_none(), "{after}");
}

#[test]
fn a_bucket_over_a_body_lets_its_load_fall_into_it() {
    let mut world = sand();
    put(
        &mut world,
        Part {
            at: [0.0, 1.0, 0.0],
            ..Part::default()
        },
    );
    put(
        &mut world,
        Part {
            name: "Bucket",
            at: [0.0, 4.0, 0.0],
            roll_deg: 180.0,
            size: [1.0; 3],
            tool: tool(Tool::bucket([[-0.5, 0.0, -0.5], [0.5, 0.0, -0.5]]), 1.0),
            load_m3: 1.0,
            ..Part::default()
        },
    );
    let mut s = Session::new(world);
    run(&mut s, "sim.start", json!({}));
    step(&mut s, 5);
    let falls = run(&mut s, "tool.inspect", json!({"entity": "Bucket"}))["falls"].clone();
    assert_eq!(falls[0]["onto"], 1, "into the body: {falls}");
    assert!(
        (falls[0]["lands"][1].as_f64().unwrap() - 1.2).abs() < 0.05,
        "{falls}"
    );
    let clods = runs_of(&mut s, "soil");
    assert_eq!(clods.len(), 1, "{clods:?}");
    assert_eq!(clods[0]["entity"], 2, "the bucket's");
}

#[test]
fn a_heap_over_a_wall_and_the_ridge_before_a_blade_are_seen_too() {
    let mut world = sand();
    // A wall that holds little: the heap above it goes over the low side.
    let mut low = tool(Tool::body(TAIL), 4.0);
    low.wall_m = Some(0.05);
    put(
        &mut world,
        Part {
            name: "Spiller",
            at: [12.0, 3.0, 0.0],
            roll_deg: 34.5,
            tool: low,
            load_m3: 3.0,
            ..Part::default()
        },
    );
    put(
        &mut world,
        Part {
            name: "Blade",
            at: [0.0, -0.05, 0.0],
            size: [2.0, 0.8, 0.3],
            tool: Tool::blade([[-1.0, 0.0, -0.15], [1.0, 0.0, -0.15]]),
            joint: JointKind::Prismatic(Prismatic {
                axis: [0.0, 0.0, -1.0],
                limits_m: None,
                actuator: Some(LinearActuator {
                    speed_mps: 1.0,
                    max_force_n: 400_000.0,
                    accel_mps2: None,
                }),
            }),
            ..Part::default()
        },
    );
    let mut s = Session::new(world);
    run(&mut s, "sim.start", json!({}));
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Blade", "targets": {"Blade": 6.0}}),
    );
    let mut seen = std::collections::BTreeSet::new();
    for _ in 0..120 {
        step(&mut s, 1);
        for name in ["Spiller", "Blade"] {
            let read = run(&mut s, "tool.inspect", json!({"entity": name}));
            for fall in read["falls"].as_array().into_iter().flatten() {
                seen.insert(fall["how"].as_str().unwrap().to_owned());
            }
        }
        for clods in runs_of(&mut s, "soil") {
            seen.insert(format!("run of {}", clods["entity"]));
            // The fall's own emitter, however low the fall and however much falls.
            let [least, most] = drawn(&s, &clods).emitter.size_m;
            assert!(
                least >= 0.06 && most <= 0.25,
                "clods of {least} to {most} m"
            );
        }
    }
    for what in ["spill", "push", "run of 1", "run of 2"] {
        assert!(seen.contains(what), "{what} is not in {seen:?}");
    }
}

#[test]
fn a_soil_says_how_it_falls_and_what_is_off_is_not_seen() {
    let mut s = Session::new(tipped(3.0));
    let soil = json!({"name": "sand", "falls": {"preset": "none"},
        "dust": {"preset": "smoke", "per_s": 9.0}});
    let answer = run(&mut s, "soil.define", soil);
    assert_eq!(answer["soil"]["falls"]["preset"], "none", "{answer}");
    run(&mut s, "sim.start", json!({}));
    step(&mut s, 50);
    assert!(runs_of(&mut s, "soil").is_empty(), "turned off");
    let dust = runs_of(&mut s, "soil_dust");
    assert_eq!(dust[0]["emitter"]["emission"]["params"]["per_s"], 9.0);
    let smoke = gamecraft_world::preset("smoke").unwrap();
    assert_eq!(
        drawn(&s, &dust[0]).emitter.color,
        smoke.color,
        "the preset's look"
    );

    // And while the world runs, for what falls from then on.
    let mut s = Session::new(tipped(3.0));
    run(&mut s, "sim.start", json!({}));
    let smoky = json!({"name": "sand", "falls": {"preset": "smoke"}});
    run(&mut s, "soil.define", smoky);
    step(&mut s, 5);
    let clods = runs_of(&mut s, "soil");
    assert_eq!(drawn(&s, &clods[0]).emitter.color, smoke.color);

    let mut s = Session::new(tipped(3.0));
    for (field, wrong) in [
        ("falls", json!({"preset": "gravle"})),
        ("dust", json!({"preset": "dust", "size_m": [0.0, 9999.0]})),
        ("falls", json!({"presets": "dust"})),
        ("dust", json!(3)),
    ] {
        let why = s
            .run("soil.define", &json!({"name": "sand", field: wrong}))
            .unwrap_err()
            .to_string();
        assert!(why.contains(field), "{why}");
    }
}

#[test]
fn many_machines_at_once_stay_within_the_share_soil_has() {
    let mut world = sand();
    for i in 0..24 {
        let (col, row) = (f64::from(i % 6), f64::from(i / 6));
        put(
            &mut world,
            Part {
                name: ["A", "B", "C", "D"][i as usize / 6],
                at: [-20.0 + 8.0 * col, 3.5, -22.0 + 13.0 * row],
                pitch_deg: 50.0,
                load_m3: 4.0,
                ..Part::default()
            },
        );
    }
    let mut s = Session::new(world);
    run(&mut s, "sim.start", json!({}));
    let mut most = 0;
    for _ in 0..30 {
        step(&mut s, 4);
        let soil: Vec<EffectRun> = s
            .effect_runs()
            .into_iter()
            .filter(|r| matches!(r.emitter.emission, Emission::Rate { .. }))
            .collect();
        let asked: usize = ["soil", "soil_dust"]
            .iter()
            .flat_map(|source| runs_of(&mut s, source))
            .map(|r| r["particles"].as_u64().unwrap() as usize)
            .sum();
        assert!(soil.len() <= SOIL_RUNS_MAX, "{} runs", soil.len());
        assert!(asked <= SOIL_PARTICLES_MAX, "{asked} particles");
        most = most.max(asked);
    }
    assert!(most > SOIL_PARTICLES_MAX / 2, "the share is used: {most}");
}

#[test]
fn what_is_shown_moves_no_simulation() {
    // The ground, the loads and the poses of a tipped body, with the soil seen and not.
    let end = |seen: bool| {
        let mut world = tipped(3.0);
        if !seen {
            let none = gamecraft_world::Effect::new("none");
            world.soils.insert(
                "sand".into(),
                gamecraft_world::SoilEntry {
                    falls: Some(none.clone()),
                    dust: Some(none),
                    ..Default::default()
                },
            );
        }
        let mut s = Session::new(world);
        run(&mut s, "sim.start", json!({}));
        step(&mut s, 45);
        assert_eq!(seen, !s.effect_runs().is_empty());
        let world = s.live().unwrap().world();
        (
            world.soil.clone(),
            world.entities().cloned().collect::<Vec<_>>(),
        )
    };
    assert!(end(true) == end(false), "the same ground, load and pose");
}
