#![allow(dead_code)]

//! The digging machine of the soil tests (`docs/design/soil.md`, *Tools*): the excavator of
//! the wasmcheck scene `tool-dig`, on loose sand at cells of 25 cm, made drivable from a seat
//! so that a player drives it where an input is a record (`docs/design/rollback.md`): its
//! undercarriage is a vehicle with a driver's seat whose `controls` drive the ring, the boom,
//! the stick and the bucket through the driver's `actions`, and the driver sits there from the
//! start (`seated`). A vehicle needs a wheel: the undercarriage's four are tyre-less rays of
//! 65 cm hung inside its box that end 5 cm over the ground and never meet it, so the machine
//! stands on its box as the scene's does and its dig is the scene's.
//!
//! Beside it stand four characters: the `Driver`, in the seat from the start; the `Watcher`,
//! five metres from the machine, to whom all of it is relevant and whose cells hold the dig;
//! the `Late` one, at [-24, 24], whose cells do not hold it; and the `Joiner`, for a client
//! that joins after the dig. [`script`] is the dig, from the frame [`START`]: the arm comes
//! down, the bucket curls through the ground, lifts and lets its load go.

use gamecraft_engine::Session;
use gamecraft_world::joint::{Revolute, RotaryActuator};
use gamecraft_world::sculpt::TerrainLayer;
use gamecraft_world::{
    Body, Character, Collision, Component, DEFAULT_LAYER, EntityDraft, EntityId, Joint, JointKind,
    Layers, Seat, SeatControl, SeatTaken, Shape, ShapeKind, SoilEntry, Terrain, TerrainSource,
    Tool, Vehicle, Wheel, World,
};
use serde_json::{Value, json};

/// The seed of the world.
pub const SEED: u64 = 0x5011_0000_0000_0001;
/// The loose sand of the scene, megapascals: a penetrometer's reading for sand that lies
/// loose, so that the bucket goes through it within its actuators' limits.
pub const LOOSE_SAND_MPA: f64 = 0.3;
/// What the bucket holds, cubic metres.
pub const BUCKET_CAPACITY_M3: f64 = 0.6;
/// The ids of the machine and of the characters beside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Machine {
    /// The undercarriage: the vehicle, and the body the arm hangs from.
    pub undercarriage: EntityId,
    /// The upper, on the slewing ring.
    pub upper: EntityId,
    /// The boom.
    pub boom: EntityId,
    /// The stick.
    pub stick: EntityId,
    /// The bucket: the tool.
    pub bucket: EntityId,
    /// The character in the driver's seat.
    pub driver: EntityId,
    /// A character on foot behind the machine.
    pub watcher: EntityId,
    /// A character on foot further off, whose cells do not hold the dig.
    pub late: EntityId,
    /// A character on foot nobody plays, for a client that joins after the dig.
    pub joiner: EntityId,
}

/// The collision layer of the parts of the machine: they meet `default` (the ground, the
/// characters) and not each other.
const MACHINE_LAYER: &str = "machine";

/// A part of the machine: a box body of `size` and `mass_kg`, its base at `at`, with the
/// joints given, as the scene's.
fn part(
    world: &mut World,
    name: &str,
    size: [f64; 3],
    at: [f64; 3],
    mass_kg: f64,
    joints: Vec<Joint>,
    more: Vec<Component>,
) -> Result<EntityId, String> {
    let mut components = vec![
        Component::Shape(Shape {
            kind: ShapeKind::Box,
            size,
            ..Shape::default()
        }),
        Component::Body(Body::of_mass(mass_kg)),
        Component::Collision(Collision {
            layer: Some(MACHINE_LAYER.to_owned()),
            collides_with: Some(vec![DEFAULT_LAYER.to_owned()]),
        }),
    ];
    components.extend(joints.into_iter().map(Component::Joint));
    components.extend(more);
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position: at,
            components,
            ..EntityDraft::default()
        })
        .map_err(|e| format!("{name} is not a valid entity: {e}"))
}

/// A hinge about z of the part to `other`, with an actuator of `speed_dps` and
/// `max_torque_nm` within `limits_deg`.
fn hinge(
    other: EntityId,
    anchor: [f64; 3],
    other_anchor: [f64; 3],
    limits_deg: [f64; 2],
    speed_dps: f64,
    max_torque_nm: f64,
) -> Joint {
    Joint {
        anchor,
        other_anchor: Some(other_anchor),
        ..Joint::to_entity(
            JointKind::Revolute(Revolute {
                axis: [0.0, 0.0, 1.0],
                limits_deg: Some(limits_deg),
                motor: None,
                actuator: Some(RotaryActuator {
                    speed_dps,
                    max_torque_nm,
                    accel_dps2: None,
                }),
            }),
            other,
        )
    }
}

/// A slewing ring about y of the part to `other`.
fn ring(
    other: EntityId,
    anchor: [f64; 3],
    other_anchor: [f64; 3],
    limits_deg: [f64; 2],
    speed_dps: f64,
    max_torque_nm: f64,
) -> Joint {
    Joint {
        anchor,
        other_anchor: Some(other_anchor),
        ..Joint::to_entity(
            JointKind::Revolute(Revolute {
                axis: [0.0, 1.0, 0.0],
                limits_deg: Some(limits_deg),
                motor: None,
                actuator: Some(RotaryActuator {
                    speed_dps,
                    max_torque_nm,
                    accel_dps2: None,
                }),
            }),
            other,
        )
    }
}

/// A character on foot, or seated where `seated` says.
fn person(
    world: &mut World,
    name: &str,
    at: [f64; 3],
    seated: Option<SeatTaken>,
) -> Result<EntityId, String> {
    let character = Character {
        seated,
        ..Character::default()
    };
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position: at,
            components: vec![Component::Character(character)],
            ..EntityDraft::default()
        })
        .map_err(|e| format!("{name} is not a valid entity: {e}"))
}

/// The world: flat loose sand of 64 m at cells of 25 cm (the scene's ground, wider so that a
/// character can stand out of reach of the dig's cells), the machine at the origin with its
/// arm along +x, and the characters. Valid, and the same on every run.
pub fn world() -> Result<World, String> {
    let mut world = World::new("soil-digger", SEED);
    world.physics = Some(Layers {
        layers: vec![MACHINE_LAYER.to_owned()],
        ..Layers::default()
    });
    world.terrain = Some(Terrain {
        size_m: 64.0,
        cell_m: 0.25,
        source: TerrainSource::Flat { height_m: 0.0 },
        layers: vec![TerrainLayer {
            name: "sand".into(),
            color: [0.76, 0.68, 0.5],
            roughness: 0.9,
            material: None,
            made_of: None,
        }]
        .into(),
        paint_rules: Vec::new().into(),
        edits: Vec::new().into(),
        material: None,
    });
    world.soils.insert(
        "sand".into(),
        SoilEntry {
            density_kg_m3: Some(1600.0),
            repose_deg: Some(32.0),
            cut_resistance_mpa: Some(LOOSE_SAND_MPA),
            layer: Some("sand".into()),
            soft: Default::default(),
            packed_volume_share: None,
            falls: None,
            dust: None,
        },
    );
    // The undercarriage: the scene's box, and a vehicle with a driver's seat on the upper's
    // roof and four wheels that never reach the ground (a ray of the spring at rest and the
    // radius, 65 cm from a mount 70 cm up, inside the box).
    let mut vehicle = Vehicle::on(vec![
        Wheel::at([-1.2, 0.7, -0.9]),
        Wheel::at([1.2, 0.7, -0.9]),
        Wheel::at([-1.2, 0.7, 0.9]),
        Wheel::at([1.2, 0.7, 0.9]),
    ]);
    vehicle.seats = vec![
        Seat::at("driver", [0.0, 1.85, 0.0], [-3.0, 0.0, 0.5])
            .with_role("driver")
            .with_weapons(false),
    ];
    let undercarriage = part(
        &mut world,
        "Undercarriage",
        [2.6, 0.8, 2.0],
        [0.0, 0.0, 0.0],
        4000.0,
        Vec::new(),
        vec![Component::Vehicle(vehicle)],
    )?;
    let upper = part(
        &mut world,
        "Upper",
        [1.8, 1.0, 1.6],
        [0.0, 0.8, 0.0],
        1200.0,
        vec![ring(
            undercarriage,
            [0.0, 0.0, 0.0],
            [0.0, 0.8, 0.0],
            [-180.0, 180.0],
            15.0,
            20_000.0,
        )],
        Vec::new(),
    )?;
    let boom = part(
        &mut world,
        "Boom",
        [3.0, 0.3, 0.3],
        [1.9, 1.8, 0.0],
        300.0,
        vec![hinge(
            upper,
            [-1.5, 0.15, 0.0],
            [0.4, 1.15, 0.0],
            [-80.0, 60.0],
            30.0,
            300_000.0,
        )],
        Vec::new(),
    )?;
    let stick = part(
        &mut world,
        "Stick",
        [1.5, 0.3, 0.3],
        [4.1, 1.8, 0.0],
        150.0,
        vec![hinge(
            boom,
            [-0.75, 0.15, 0.0],
            [1.45, 0.15, 0.0],
            [-150.0, 120.0],
            30.0,
            150_000.0,
        )],
        Vec::new(),
    )?;
    let mut tool = Tool::bucket([[0.5, 0.0, -0.5], [0.5, 0.0, 0.5]]);
    tool.capacity_m3 = Some(BUCKET_CAPACITY_M3);
    let bucket = part(
        &mut world,
        "Bucket",
        [1.0, 1.0, 1.0],
        [5.3, 0.95, 0.0],
        150.0,
        vec![hinge(
            stick,
            [-0.5, 1.0, 0.0],
            [0.7, 0.15, 0.0],
            [-150.0, 90.0],
            30.0,
            120_000.0,
        )],
        vec![Component::Tool(tool)],
    )?;
    // The seat's controls: the driver's actions drive the four actuators, at their speeds.
    let seat = &mut world
        .entity_mut(undercarriage)
        .and_then(|entity| entity.vehicle_mut())
        .ok_or("the undercarriage has no vehicle")?
        .seats;
    seat[0].controls = vec![
        SeatControl {
            actuator: upper,
            axis: "slew".into(),
        },
        SeatControl {
            actuator: boom,
            axis: "boom".into(),
        },
        SeatControl {
            actuator: stick,
            axis: "stick".into(),
        },
        SeatControl {
            actuator: bucket,
            axis: "bucket".into(),
        },
    ];
    person(
        &mut world,
        "Driver",
        [0.0, 1.85, 0.0],
        Some(SeatTaken {
            vehicle: undercarriage,
            seat: "driver".into(),
        }),
    )?;
    person(&mut world, "Watcher", [-3.0, 0.0, -4.0], None)?;
    person(&mut world, "Late", [-24.0, 0.0, 24.0], None)?;
    person(&mut world, "Joiner", [-5.0, 0.0, 8.0], None)?;
    world
        .validate()
        .map_err(|e| format!("the digger's world is not valid: {e}"))?;
    Ok(world)
}

/// A session playing the world from tick 0.
pub fn playing(world: &World) -> Result<Session, String> {
    let mut session = Session::new(world.clone());
    session
        .run("sim.start", &Value::Null)
        .map_err(|e| format!("sim.start: {e}"))?;
    Ok(session)
}

/// The ticks every dig runs to, from [`START`]: twenty-eight seconds, the load let go at
/// about the twenty-fourth.
pub const END_TICKS: u64 = 1700;

/// The frame the bucket starts to curl: the dig.
pub const DIG_FROM: u64 = 420;
/// The frame the heap lies and the ground is at rest: the bucket let its load go, at about
/// 1480.
pub const DIG_UNTIL: u64 = 1500;

/// The dig, as the records the driver gives: at each frame `at` from [`START`], the actions
/// held from then until the next record (`actions` of `sim.input`: what the seat's controls
/// are driven by). An action moves an actuator's *target* at its speed, exactly (a target
/// moves 30 degrees a second), so each is held for the angle the scene orders: the stick
/// comes in to 60 and the boom goes down to -30 (the bucket's edge then stands 0.8 m over
/// the ground, and nothing is cut on the way), the bucket curls to -90 through the ground
/// (it is full, 0.6 m³, at about -60, and what its edge goes on making room for is a ridge
/// before it), the boom lifts the arm to +30, the ring swings 90 degrees with the load, and
/// the bucket opens to +80: tilted past 100 it lets its load go under itself.
pub fn script() -> Vec<(u64, Value)> {
    vec![
        (30, json!({"actions": {"stick": 1}})),
        (150, json!({"actions": {"stick": 0}})),
        (270, json!({"actions": {"boom": -1}})),
        (330, json!({"actions": {"boom": 0}})),
        (DIG_FROM, json!({"actions": {"bucket": -1}})),
        (600, json!({"actions": {"bucket": 0}})),
        (690, json!({"actions": {"boom": 1}})),
        (810, json!({"actions": {"boom": 0}})),
        (840, json!({"actions": {"slew": 1}})),
        (1200, json!({"actions": {"slew": 0}})),
        (1230, json!({"actions": {"bucket": 1}})),
        (LAST_FRAME, json!({"actions": {"bucket": 0}})),
    ]
}

/// The record the script gives at its frame `at`, from [`START`]: `None` at a frame it gives
/// none.
pub fn record_at(at: u64) -> Option<Value> {
    script()
        .into_iter()
        .find(|(frame, _)| *frame == at)
        .map(|(_, actions)| actions)
}

/// The actions the script holds at its frame `at`: the record given at the frame `at` holds
/// until the next one, and before the first nothing is held.
pub fn actions_at(at: u64) -> Option<Value> {
    let mut held = None;
    for (frame, actions) in script() {
        if frame > at {
            break;
        }
        held = Some(actions);
    }
    held
}

/// The actions the script holds at the frame `frame` of a run, [`START`] ticks in.
pub fn held_at(frame: u64) -> Option<Value> {
    actions_at(frame.checked_sub(START)?)
}

/// The tick the record of the script's frame `at` is for: given at the frame
/// `START + at + 1` ([`frame_of`]), it is `1 + delay` ticks further, the tick a peer at
/// that frame queues it for (`Rollback::input_tick`).
pub fn tick_of(delay: u64, at: u64) -> u64 {
    START + at + 1 + delay
}

/// The frame a peer gives the record of the script's frame `at` on, so that it is for the
/// tick [`tick_of`].
pub fn frame_of(at: u64) -> u64 {
    START + at + 1
}

/// A session alone that plays the script on the machine's driver: at the frame
/// `START + at + 1 + delay` the record of the script's frame `at` is given, just before the
/// tick it is for is stepped ([`tick_of`]), as a peer's is. Give 2 for the delay the peers
/// run, or 0 where no peer delays a record.
pub fn alone(world: &World, delay: u64, ticks: u64) -> Result<Session, String> {
    let mut session = playing(world)?;
    let driver = find(&session, "Driver")?;
    for frame in 1..=ticks {
        let given_from = START + 1 + delay;
        if frame >= given_from
            && let Some(mut input) = record_at(frame - given_from)
        {
            input["entity"] = json!(driver.0);
            session
                .run("sim.input", &input)
                .map_err(|e| format!("sim.input at frame {frame}: {e}"))?;
        }
        session
            .run("sim.step", &json!({"ticks": 1}))
            .map_err(|e| format!("sim.step at frame {frame}: {e}"))?;
    }
    Ok(session)
}

/// A session alone that steps the records a peer's log holds (`Rollback::log_since`): what
/// the peer stepped each confirmed tick with, at the tick it stepped them. Peers that
/// stepped the same records end on this hash, whatever link they sat on.
pub fn replay(
    log: &[gamecraft_engine::rollback::TickInputs],
    world: &World,
    ticks: u64,
) -> Session {
    let mut session = playing(world).unwrap();
    for tick in 1..=ticks {
        for changes in log.iter().filter(|changes| changes.tick == tick) {
            for record in &changes.records {
                // The record's fields that this world's records hold: the movement and the
                // actions (`sim.input` takes no `stance_height` and the like).
                let all = serde_json::to_value(&record.input).unwrap();
                let mut input = serde_json::Map::new();
                for field in [
                    "forward",
                    "right",
                    "yaw_deg",
                    "run",
                    "jump",
                    "interact",
                    "pitch_deg",
                    "fire",
                    "aiming",
                    "actions",
                ] {
                    input.insert(field.into(), all[field].clone());
                }
                input.insert("entity".into(), json!(record.entity.0));
                session.run("sim.input", &Value::Object(input)).unwrap();
            }
        }
        session.run("sim.step", &json!({"ticks": 1})).unwrap();
    }
    session
}

/// What was cut and set down on a session, cubic metres, through `soil.inspect`.
pub fn dug(session: &mut Session) -> (f64, f64) {
    let inspect = session.run("soil.inspect", &json!({})).unwrap();
    (
        number(&inspect, "cut_m3").unwrap(),
        number(&inspect, "fill_m3").unwrap(),
    )
}

/// The state hash of a session, through `sim.state`.
pub fn hash_of(session: &mut Session) -> String {
    session
        .run("sim.state", &Value::Null)
        .unwrap()
        .get("hash")
        .unwrap()
        .as_str()
        .unwrap()
        .to_owned()
}

/// The frame the script begins at, in ticks: after every peer joined.
pub const START: u64 = 60;

/// The last frame of the script, from [`START`]: the bucket stops opening.
pub const LAST_FRAME: u64 = 1570;

/// The id of the entity named `name` in the document of `session`.
pub fn find(session: &Session, name: &str) -> Result<EntityId, String> {
    session
        .document()
        .find(name)
        .map_err(|e| format!("no entity named {name}: {e}"))
}

/// The machine and its characters in the document of `session`.
pub fn machine(session: &Session) -> Result<Machine, String> {
    Ok(Machine {
        undercarriage: find(session, "Undercarriage")?,
        upper: find(session, "Upper")?,
        boom: find(session, "Boom")?,
        stick: find(session, "Stick")?,
        bucket: find(session, "Bucket")?,
        driver: find(session, "Driver")?,
        watcher: find(session, "Watcher")?,
        late: find(session, "Late")?,
        joiner: find(session, "Joiner")?,
    })
}

/// The reading of `query.soil` at a point, run on `session`.
pub fn soil_at(session: &mut Session, x: f64, z: f64) -> Result<Value, String> {
    session
        .run("query.soil", &json!({"x": x, "z": z}))
        .map_err(|e| format!("query.soil at [{x}, {z}]: {e}"))
}

/// What the bucket reads through `tool.inspect`.
pub fn tool(session: &mut Session, bucket: EntityId) -> Result<Value, String> {
    session
        .run("tool.inspect", &json!({"entity": bucket}))
        .map_err(|e| format!("tool.inspect: {e}"))
}

/// A number of a reading.
pub fn number(value: &Value, field: &str) -> Result<f64, String> {
    value
        .get(field)
        .and_then(Value::as_f64)
        .ok_or_else(|| format!("no number `{field}` in {value}"))
}
