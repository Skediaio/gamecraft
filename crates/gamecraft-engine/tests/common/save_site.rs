//! A worked site for the saves of a running world (`docs/design/save.md`, *A site that is
//! saved mid-job*): a small quarry and building site made of data alone, with everything a
//! save must lose nothing of. It is built once here and shared by the engine's tests, the
//! automation's tests (the slots) and the `save-site` scene of `gamecraft-wasmcheck`, so the
//! three prove the same site.
//!
//! The site holds:
//!
//! - a soil layer with loose soil: a heap of sand poured at a point, a hollow taken out of
//!   the firm ground, and sand under everything (the tool dig's sand: a repose of 32
//!   degrees, loose enough for a bucket to cut);
//! - water: a pond in the hollow, its surface below the ground round it, so
//!   `query.ground_height` reads water and its depth there, and the rain's water on the
//!   ground is read by `query.water_depth` with its ledger (`design/run-water.md`);
//! - an excavator, a bucket on a hinge chain (the tool dig's digger, its arm raised so a
//!   bucket that opens clears the ground), its bucket holding half a cubic metre; the ring
//!   is ordered to swing while the site plays;
//! - a dumper: a chassis on four tyred wheels and a body with a load, standing on soft
//!   ground;
//! - ruts: the ground is the engine's mud, so the dumper's wheels sink into it and press the
//!   layer's cells;
//! - rain from the first tick, and a heavier shower from the sixtieth (a game master's
//!   change of the weather), so the ground wets on from where it stood and a tyre finds it
//!   wetter tick by tick;
//! - a spill in progress: a body hinged to the world, carrying a cubic metre above what its
//!   walls hold, tipped from the first tick with its front wall down; past its sand's angle
//!   of repose (at about the sixtieth tick) its surplus goes over that wall over half a
//!   second.
//!
//! Nothing here panics, and every including crate leaves some of it out.
#![allow(dead_code)]

use gamecraft_engine::Session;
use gamecraft_world::joint::{Joint, JointKind, Revolute, RotaryActuator};
use gamecraft_world::sculpt::TerrainLayer;
use gamecraft_world::{
    Body, Collision, Component, DEFAULT_LAYER, EntityDraft, EntityId, Layers, Material, Shape,
    ShapeKind, SoilLayer, SoilLoad, Terrain, TerrainSource, Tool, Vehicle, Wheel, World,
};
use serde_json::{Value, json};

/// The seed of the site.
pub const SEED: u64 = 0x5A17_5E51_7431_0001;
/// The site's ground, metres square, and its cell.
pub const SIZE_M: f64 = 48.0;
pub const CELL_M: f64 = 0.25;
/// The ground's material: the engine's mud, a soft ground a wheel sinks into.
pub const GROUND: &str = "mud";
/// The sand of the site: its angle of repose, its density and how loosely it lies.
pub const REPOSE_DEG: f64 = 32.0;
pub const SAND_KG_M3: f64 = 1600.0;
/// The loose sand of a site nobody compacted, megapascals: the tool dig's.
pub const LOOSE_SAND_MPA: f64 = 0.3;
/// The heap on the ground and the hollow in it: where, and how much.
pub const HEAP_M3: f64 = 3.0;
pub const HEAP_AT: [f64; 2] = [-6.0, -10.0];
pub const HOLLOW_M: f64 = 0.4;
pub const HOLLOW_RADIUS_M: f64 = 2.0;
pub const HOLLOW_AT: [f64; 2] = [6.0, -10.0];
/// The pond in the hollow: the height of its surface, and the half side of its square
/// outline round the hollow's centre.
pub const POND_LEVEL_M: f64 = -0.15;
pub const POND_HALF_SIDE_M: f64 = 1.5;
/// The rain on the site, 0 to 1, and the heavier shower the run orders on tick
/// [`RING_SECOND_AT`]: the ground, as wet as the first rain, wets on towards the second, so
/// the run holds a wetness apart from the rain (kept by the document, replayed by a
/// checkpoint).
pub const RAIN: f64 = 0.6;
pub const RAIN_HEAVIER: f64 = 0.9;
/// What the dumper's body holds, cubic metres.
pub const BED_LOAD_M3: f64 = 1.2;
/// What the bucket holds, cubic metres.
pub const BUCKET_LOAD_M3: f64 = 0.5;
/// The body that spills: its load and what its walls hold, cubic metres, where it stands
/// (level, until the run tips it) and how far the run tips it, its front wall down, past
/// the sand's repose of 32.
pub const HEAPED_LOAD_M3: f64 = 2.0;
pub const HEAPED_STRUCK_M3: f64 = 1.0;
pub const HEAPED_AT: [f64; 3] = [-10.0, 3.0, 8.0];
pub const HEAPED_TIP_DEG: f64 = -35.0;
/// Where the dumper stands, facing -z, its wheels just touching the ground.
pub const TRUCK_AT: [f64; 3] = [10.0, 0.8, 8.0];
/// The rain's and the machines' orders: the ring of the excavator (15 degrees a second) is
/// ordered to 60 degrees from the first tick and to [`RING_SECOND_DEG`] on tick
/// [`RING_SECOND_AT`], before it has come far: it is on its way up at the save tick, and
/// comes to its 20 degrees a third of a second after it. The body that spills is tipped from
/// the first tick. On the same tick the rain grows to [`RAIN_HEAVIER`].
pub const RING_FIRST_DEG: f64 = 60.0;
pub const RING_SECOND_AT: u64 = 60;
pub const RING_SECOND_DEG: f64 = 20.0;
/// The tick the site is saved at: the ring mid-swing, the body's spill half done, the
/// wheels in their ruts and the ground wetting (a second and a third into the run).
pub const SAVE_TICK: u64 = 80;
/// How many ticks after the save a run and its loaded copy play on, one tick at a time:
/// the bucket opens a second after the save and lets its load go under itself, the ring
/// comes to its 20 degrees, the heap of the spill and of the dump settle.
pub const PLAY_ON_TICKS: u64 = 420;
/// After the save, the tick both are given the bucket's order on.
pub const OPEN_BUCKET_AFTER: u64 = 60;
/// The sand of the site: the heap, and what the bucket, the dumper's body and the spilling
/// body carry at the start. It lies loose on the ground, is carried by a tool, or was dug
/// out of the firm ground by one, at every tick; anything else is sand lost or made.
pub const SAND_M3: f64 = HEAP_M3 + BED_LOAD_M3 + BUCKET_LOAD_M3 + HEAPED_LOAD_M3;

/// The collision layer of a machine's parts: they meet `default` (the ground) and not each
/// other.
const MACHINE_LAYER: &str = "machine";

/// A part of a machine: a box body of `size` and `mass_kg`, its base at `at`, with the
/// joints given.
fn machine_part(
    world: &mut World,
    name: &str,
    size: [f64; 3],
    at: [f64; 3],
    mass_kg: f64,
    joints: Vec<Joint>,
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
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position: at,
            components,
            ..EntityDraft::default()
        })
        .map_err(|e| format!("{name} is not a valid entity: {e}"))
}

/// A hinge about z of the part to `other`: `anchor` in the part's own frame meets
/// `other_anchor` in `other`'s; an actuator of `speed_dps` and `max_torque_nm` within
/// `limits_deg`.
fn hydraulic_hinge(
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

/// A slewing ring about y of the part to `other`: an actuator as [`hydraulic_hinge`]'s.
fn hydraulic_ring(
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

/// The site as a session built it: the session, not playing yet, and the entities a test
/// or a scene reads.
#[derive(Clone)]
pub struct Site {
    /// The session of the site's document.
    pub session: Session,
    /// The excavator: its undercarriage (whose input drives the arm), its upper on the
    /// slewing ring, its boom, its stick and its bucket.
    pub slew: EntityId,
    pub upper: EntityId,
    pub boom: EntityId,
    pub stick: EntityId,
    pub bucket: EntityId,
    /// The dumper: its chassis and its body.
    pub truck: EntityId,
    pub bed: EntityId,
    /// The body that spills.
    pub heaped: EntityId,
    /// What the hollow took out of the firm ground when the site was built, cubic metres:
    /// the layer's cut minus this is what a tool dug since.
    pub cut0_m3: f64,
}

impl Site {
    /// Starts the site's simulation and gives it its first orders ([`start_orders`]): the
    /// site plays, its actuators in motion from the first tick.
    pub fn start(&mut self) -> Result<(), String> {
        run(&mut self.session, "sim.start", &json!({}))?;
        let ids = (self.slew, self.upper, self.heaped);
        start_orders(&mut self.session, ids)
    }

    /// Plays a started site on to its save tick ([`play_to_the_save_tick`]).
    pub fn play_to_the_save_tick(&mut self) -> Result<(), String> {
        play_to_the_save_tick(&mut self.session, (self.slew, self.upper))
    }
}

/// Orders the actuator `part` to `deg` with the input of the entity `driven`: the entity
/// whose assembly holds the part (the undercarriage of the excavator, the part itself when
/// the world holds it).
pub fn order(
    session: &mut Session,
    driven: EntityId,
    part: EntityId,
    deg: f64,
) -> Result<Value, String> {
    run(
        session,
        "sim.input",
        &json!({"entity": driven, "targets": {part.to_string(): deg}}),
    )
}

/// The orders a site gets as it starts: the excavator's ring (the upper, on the
/// undercarriage) to [`RING_FIRST_DEG`], and the body that spills tipped to
/// [`HEAPED_TIP_DEG`]. `(slew, upper, heaped)`.
pub fn start_orders(
    session: &mut Session,
    (slew, upper, heaped): (EntityId, EntityId, EntityId),
) -> Result<(), String> {
    order(session, slew, upper, RING_FIRST_DEG)?;
    order(session, heaped, heaped, HEAPED_TIP_DEG)?;
    Ok(())
}

/// Plays a started site to its save tick: on tick [`RING_SECOND_AT`] the ring's (the
/// upper's, on the undercarriage) order to [`RING_SECOND_DEG`] and the heavier shower, then
/// on to [`SAVE_TICK`], in one command a leg. `(slew, upper)`.
pub fn play_to_the_save_tick(
    session: &mut Session,
    (slew, upper): (EntityId, EntityId),
) -> Result<(), String> {
    step(session, RING_SECOND_AT, false)?;
    order(session, slew, upper, RING_SECOND_DEG)?;
    run(session, "environment.set", &json!({"rain": RAIN_HEAVIER}))?;
    step(session, SAVE_TICK - RING_SECOND_AT, false)
}

/// The wetness of the ground of a running session: what the world says, else as wet as it
/// rains.
pub fn wetness(session: &Session) -> Result<f64, String> {
    session
        .live()
        .map(|sim| sim.world().environment.ground_wetness())
        .ok_or_else(|| "the simulation is not playing".to_owned())
}

/// The bucket opens to -120: tilted past its dump angle it lets its load go.
pub fn bucket_opening(session: &mut Session, site: &Site) -> Result<Value, String> {
    order(session, site.slew, site.bucket, -120.0)
}

/// Runs one command, its error as a sentence that names the command.
pub fn run(session: &mut Session, command: &str, params: &Value) -> Result<Value, String> {
    session
        .run(command, params)
        .map_err(|e| format!("`{command}` with {params} failed: {e}"))
}

/// The site's document: the flat ground of `ground` (a material of the world: the surface
/// a tyre finds under the name is the engine's; `mud` by default) over sand, the machines
/// and the rain.
pub fn world_on(ground: &str) -> Result<World, String> {
    let mut world = World::new("save-site", SEED);
    world.physics = Some(Layers {
        layers: vec![MACHINE_LAYER.to_owned()],
        ..Layers::default()
    });
    // The ground's material is one of the world's: the surface a tyre finds under that
    // name is the engine's.
    world.materials.insert(
        ground.to_owned(),
        Material {
            spall: None,
            effect: None,
            resistance_mpa: 2.0,
            hard: false,
            ricochet_deg: 0.0,
            deflect_mrad_per_m: 0.0,
            density_kg_m3: Some(SAND_KG_M3),
            wear: None,
        },
    );
    world.terrain = Some(Terrain {
        size_m: SIZE_M,
        cell_m: CELL_M,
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
        material: Some(ground.to_owned()),
    });
    world.soils.insert(
        "sand".into(),
        gamecraft_world::SoilEntry {
            density_kg_m3: Some(SAND_KG_M3),
            repose_deg: Some(REPOSE_DEG),
            cut_resistance_mpa: Some(LOOSE_SAND_MPA),
            layer: Some("sand".into()),
            soft: Default::default(),
            packed_volume_share: None,
            falls: None,
            dust: None,
        },
    );
    world.environment.rain = RAIN;
    Ok(world)
}

/// The excavator of the tool dig with its arm 0.6 m higher: a 4 t undercarriage, an upper
/// of 1200 kg on a slewing ring, a boom, a stick and a bucket of 1 m whose cutting edge
/// runs along its front bottom. The bucket hangs 0.95 m above the ground, so a bucket that
/// opens to -120 degrees clears it (its lowest corner comes within 0.7 m of it) and digs
/// nothing. `[slew, upper, boom, stick, bucket]`.
fn digger(world: &mut World) -> Result<[EntityId; 5], String> {
    let slew = machine_part(
        world,
        "Undercarriage",
        [2.6, 0.8, 2.0],
        [0.0, 0.0, 0.0],
        4000.0,
        Vec::new(),
    )?;
    let upper = machine_part(
        world,
        "Upper",
        [1.8, 1.2, 1.6],
        [0.0, 0.8, 0.0],
        1200.0,
        vec![hydraulic_ring(
            slew,
            [0.0, 0.0, 0.0],
            [0.0, 0.8, 0.0],
            [-180.0, 180.0],
            15.0,
            20_000.0,
        )],
    )?;
    let boom = machine_part(
        world,
        "Boom",
        [3.0, 0.3, 0.3],
        [1.9, 2.4, 0.0],
        300.0,
        vec![hydraulic_hinge(
            upper,
            [-1.5, 0.15, 0.0],
            [0.4, 1.75, 0.0],
            [-80.0, 60.0],
            30.0,
            300_000.0,
        )],
    )?;
    let stick = machine_part(
        world,
        "Stick",
        [1.5, 0.3, 0.3],
        [4.1, 2.4, 0.0],
        150.0,
        vec![hydraulic_hinge(
            boom,
            [-0.75, 0.15, 0.0],
            [1.45, 0.15, 0.0],
            [-150.0, 120.0],
            30.0,
            150_000.0,
        )],
    )?;
    let bucket = world
        .add_entity(EntityDraft {
            name: "Bucket".into(),
            position: [5.3, 1.55, 0.0],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [1.0; 3],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(150.0)),
                Component::Collision(Collision {
                    layer: Some(MACHINE_LAYER.to_owned()),
                    collides_with: Some(vec![DEFAULT_LAYER.to_owned()]),
                }),
                Component::Joint(hydraulic_hinge(
                    stick,
                    [-0.5, 1.0, 0.0],
                    [0.7, 0.15, 0.0],
                    [-150.0, 90.0],
                    30.0,
                    120_000.0,
                )),
                Component::Tool(Tool::bucket([[0.5, 0.0, -0.5], [0.5, 0.0, 0.5]])),
                Component::Load(SoilLoad::new(BUCKET_LOAD_M3, "sand", None)),
            ],
            ..EntityDraft::default()
        })
        .map_err(|e| format!("the bucket is not a valid entity: {e}"))?;
    Ok([slew, upper, boom, stick, bucket])
}

/// The dumper: a chassis of 6 t on four tyred wheels, and a body of 2.4 by 5.6 m that carries
/// soil, a plate hinged at its tail to the chassis and tipped by an actuator, holding its
/// load. The chassis at `at`, facing -z. `(chassis, body)`.
fn truck(world: &mut World, at: [f64; 3]) -> Result<(EntityId, EntityId), String> {
    let front = |x: f64| Wheel {
        steer: true,
        radius_m: 0.5,
        tyre_pressure_kpa: Some(220.0),
        ..Wheel::at([x, 0.0, -1.6])
    };
    let rear = |x: f64| Wheel {
        drive: true,
        radius_m: 0.5,
        tyre_pressure_kpa: Some(220.0),
        ..Wheel::at([x, 0.0, 1.6])
    };
    let mut vehicle = Vehicle::on(vec![front(-1.0), front(1.0), rear(-1.0), rear(1.0)]);
    vehicle.engine_force_n = 15_000.0;
    vehicle.brake_force_n = 40_000.0;
    let chassis = machine_part(
        world,
        "TruckChassis",
        [2.4, 0.8, 5.0],
        at,
        6000.0,
        Vec::new(),
    )?;
    let chassis_entity = world
        .entity_mut(chassis)
        .ok_or_else(|| "the truck's chassis is not in the world".to_owned())?;
    chassis_entity.set_component(Component::Vehicle(vehicle));
    let bed = machine_part(
        world,
        "TruckBed",
        [2.4, 0.2, 5.6],
        [at[0], at[1] + 0.8, at[2] + 0.6],
        800.0,
        vec![Joint {
            anchor: [0.0, 0.1, 2.75],
            other_anchor: Some([0.0, 0.9, 3.35]),
            ..Joint::to_entity(
                JointKind::Revolute(Revolute {
                    axis: [1.0, 0.0, 0.0],
                    limits_deg: Some([0.0, 60.0]),
                    motor: None,
                    actuator: Some(RotaryActuator {
                        speed_dps: 15.0,
                        max_torque_nm: 200_000.0,
                        accel_dps2: None,
                    }),
                }),
                chassis,
            )
        }],
    )?;
    let bed_entity = world
        .entity_mut(bed)
        .ok_or_else(|| "the truck's body is not in the world".to_owned())?;
    let mut tool = Tool::body([[-1.2, 0.1, 2.8], [1.2, 0.1, 2.8]]);
    tool.capacity_m3 = Some(4.0);
    bed_entity.set_component(Component::Tool(tool));
    bed_entity.set_component(Component::Load(SoilLoad::new(BED_LOAD_M3, "sand", None)));
    Ok((chassis, bed))
}

/// The body that spills: a box of 2.4 by 0.2 by 5.6 m of 800 kg, level at `HEAPED_AT` on
/// a hinge to the world about x (an actuator tips it, its front wall down, to
/// [`HEAPED_TIP_DEG`] at most), carrying `HEAPED_LOAD_M3` over walls that hold
/// `HEAPED_STRUCK_M3` level. Its ramp is short, so it passes the sand's repose at about the
/// sixtieth tick of the run that tips it.
fn heaped_body(world: &mut World) -> Result<EntityId, String> {
    let mut tool = Tool::body([[-1.2, 0.1, 2.8], [1.2, 0.1, 2.8]]);
    tool.capacity_m3 = Some(HEAPED_STRUCK_M3);
    world
        .add_entity(EntityDraft {
            name: "Heaped".into(),
            position: HEAPED_AT,
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [2.4, 0.2, 5.6],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(800.0)),
                Component::Collision(Collision {
                    layer: Some(MACHINE_LAYER.to_owned()),
                    collides_with: Some(vec![DEFAULT_LAYER.to_owned()]),
                }),
                Component::Joint(Joint::to_world(JointKind::Revolute(Revolute {
                    axis: [1.0, 0.0, 0.0],
                    limits_deg: Some([HEAPED_TIP_DEG - 10.0, 0.0]),
                    motor: None,
                    actuator: Some(RotaryActuator {
                        speed_dps: 30.0,
                        max_torque_nm: 200_000.0,
                        accel_dps2: Some(600.0),
                    }),
                }))),
                Component::Tool(tool),
                Component::Load(SoilLoad::new(HEAPED_LOAD_M3, "sand", None)),
            ],
            ..EntityDraft::default()
        })
        .map_err(|e| format!("the heaped body is not a valid entity: {e}"))
}

/// The site, built and not playing: the document with the heap, the hollow and the pond in
/// it, in a session. [`Site::start`] starts it.
pub fn site() -> Result<Site, String> {
    site_on(GROUND)
}

/// [`site`] on the ground `ground`.
pub fn site_on(ground: &str) -> Result<Site, String> {
    let mut document = world_on(ground)?;
    let [slew, upper, boom, stick, bucket] = digger(&mut document)?;
    let (truck, bed) = truck(&mut document, TRUCK_AT)?;
    let heaped = heaped_body(&mut document)?;
    document
        .validate()
        .map_err(|e| format!("the site is not a valid world: {e}"))?;
    let mut session = Session::new(document);
    run(
        &mut session,
        "soil.put",
        &json!({"at": HEAP_AT, "volume_m3": HEAP_M3, "soil": "sand"}),
    )?;
    run(
        &mut session,
        "soil.take",
        &json!({"at": HOLLOW_AT, "radius_m": HOLLOW_RADIUS_M, "depth_m": HOLLOW_M}),
    )?;
    // The pond in the hollow, its surface a quarter of a metre under the ground round it.
    let [x, z] = HOLLOW_AT;
    let (a, b) = (x - POND_HALF_SIDE_M, x + POND_HALF_SIDE_M);
    let (c, d) = (z - POND_HALF_SIDE_M, z + POND_HALF_SIDE_M);
    run(
        &mut session,
        "water.add",
        &json!({"name": "Pond", "level_m": POND_LEVEL_M, "outline": [[a, c], [b, c], [b, d], [a, d]]}),
    )?;
    let (cut0_m3, _, _) = session
        .document()
        .soil_volumes()
        .map_err(|e| format!("the site's soil does not add up: {e}"))?;
    Ok(Site {
        session,
        slew,
        upper,
        boom,
        stick,
        bucket,
        truck,
        bed,
        heaped,
        cut0_m3,
    })
}

/// Whether the session plays.
pub fn playing(session: &Session) -> Result<(), String> {
    if session.is_playing() {
        Ok(())
    } else {
        Err("the simulation is not playing".to_owned())
    }
}

/// The tick and the state hash of the session's running simulation.
pub fn state(session: &Session) -> Result<(u64, u64), String> {
    session
        .live()
        .map(|sim| (sim.tick(), sim.state_hash()))
        .ok_or_else(|| "the simulation stopped during the play".to_owned())
}

/// Steps `ticks`, one command per tick when `each` is set (so every tick's hash can be
/// compared), else in one command.
pub fn step(session: &mut Session, ticks: u64, each: bool) -> Result<(), String> {
    if each {
        let one = json!({"ticks": 1, "hash": false});
        for _ in 0..ticks {
            run(session, "sim.step", &one)?;
        }
    } else {
        run(session, "sim.step", &json!({"ticks": ticks, "hash": false}))?;
    }
    Ok(())
}

/// What the site reads of a running session, as one JSON object: `sim.state`, every tool's
/// `tool.inspect`, `soil.inspect`, the soil under the heap, the hollow, the spilling body
/// and the bucket, the ground under the dumper's rear-left wheel (its rut), the pond in
/// the hollow (its depth) and the water on the ground at the hollow, the heap and the
/// dumper with the layer's ledger (`query.water_depth`). `sim.state` carries the tick and
/// the hash, so this reads the same only of runs at the same tick.
pub fn reads(session: &mut Session, site: &Site) -> Result<Value, String> {
    let mut out = serde_json::Map::new();
    let mut put = |name: &str, command: &str, params: Value| -> Result<(), String> {
        let answer = run(session, command, &params)?;
        out.insert(name.to_owned(), answer);
        Ok(())
    };
    put("state", "sim.state", json!({}))?;
    for (name, id) in [
        ("bucket", site.bucket),
        ("bed", site.bed),
        ("heaped", site.heaped),
    ] {
        put(name, "tool.inspect", json!({"entity": id}))?;
    }
    put("soil", "soil.inspect", json!({}))?;
    for (name, at) in [
        ("heap", HEAP_AT),
        ("hollow", HOLLOW_AT),
        ("beside the heap", [HEAP_AT[0] + 1.5, HEAP_AT[1]]),
        (
            "under the spilling body",
            [HEAPED_AT[0], HEAPED_AT[2] - 4.0],
        ),
        ("under the bucket", [5.3, 0.0]),
        ("under the ring", [3.0, -3.0]),
    ] {
        put(
            &format!("soil at {name}"),
            "query.soil",
            json!({"x": at[0], "z": at[1]}),
        )?;
    }
    put(
        "ground under the dumper",
        "query.ground_height",
        json!({"x": TRUCK_AT[0] + 1.0, "z": TRUCK_AT[2] + 1.6}),
    )?;
    put(
        "the pond",
        "query.ground_height",
        json!({"x": HOLLOW_AT[0], "z": HOLLOW_AT[1]}),
    )?;
    put(
        "the water on the ground",
        "query.water_depth",
        json!({"points": [HOLLOW_AT, HEAP_AT, [TRUCK_AT[0], TRUCK_AT[2]]], "ledger": true}),
    )?;
    Ok(Value::Object(out))
}

/// The soil layer of the running world, or of the document where nobody plays.
pub fn layer(session: &Session) -> Option<SoilLayer> {
    session
        .live()
        .map(|sim| sim.world().soil.clone())
        .unwrap_or_else(|| session.document().soil.clone())
}

/// The cells of the running world's ruts with how deep each is at its tick, in the order
/// of their index: `(cell, depth_m, pressure_pa)`.
pub fn ruts(session: &Session) -> Vec<([i64; 2], f64, f64)> {
    session
        .live()
        .map(|sim| {
            sim.ruts()
                .read(sim.tick())
                .map(|read| (read.cell, read.depth_m, read.pressure_pa))
                .collect()
        })
        .unwrap_or_default()
}

/// The site's sand, cubic metres, as `(on the ground, carried)`: what lies loose on the
/// ground less what a tool dug out of the firm ground since the site was built, and what
/// the tools carry. Both together are [`SAND_M3`] at every tick.
pub fn sand(session: &Session, site: &Site) -> Result<(f64, f64), String> {
    let sim = session
        .live()
        .ok_or_else(|| "the simulation is not playing".to_owned())?;
    let (cut, fill, _) = sim
        .world()
        .soil_volumes()
        .map_err(|e| format!("the soil does not add up: {e}"))?;
    let carried: f64 = loads(session, site).iter().sum();
    Ok((fill - (cut - site.cut0_m3), carried))
}

/// The loads the tools of the site carry, cubic metres, as `(the bucket's, the body's, the
/// spilling body's)`, read of the running world.
pub fn loads(session: &Session, site: &Site) -> [f64; 3] {
    let load = |id: EntityId| -> f64 {
        session
            .live()
            .and_then(|sim| sim.world().entity(id))
            .and_then(|e| e.load())
            .map_or(0.0, |load| load.volume_m3)
    };
    [load(site.bucket), load(site.bed), load(site.heaped)]
}
