//! A body that falls beside a triangle mesh of 65,000 triangles costs what it answers and not
//! what stands beside it.
//!
//! A shape test against a mesh asked the library's contact test of every triangle whose bounds
//! met the probe's, and kept the deepest contact, because that is how the library gathers a
//! contact with a composite shape. A choice of a fall needs a yes or a no. So the walk of the
//! mesh's tree stops at the first triangle that overlaps, and a triangle the probe cannot
//! reach, by its bounds or by the separating axes of a box and a triangle, is not asked at all
//! (`physics::mesh_overlaps`). These tests hold it to that:
//!
//! - a death beside a great wall asks the library a counted few triangles
//!   ([`a_death_beside_a_great_mesh_asks_a_few_triangles`]): a count, not a time;
//! - the answer of a box test is the same the old way and the new, to the bit, over seeded
//!   places beside every kind of mesh ([`the_box_test_answers_the_same_the_old_way`]);
//! - the fall chosen for a body, its record and the state after it has rested are the same the
//!   old way and the new, over seeded places ([`the_fall_chosen_is_the_same_the_old_way`]).
//!
//! The old way is kept for these tests only: `physics::ask_every_triangle(true)` asks a mesh
//! as every test did before 2026-12-27 (the `profile` feature builds it in).

#[cfg(feature = "profile")]
use gamecraft_math::{Portable, Rng};
use gamecraft_sim::Sim;
#[cfg(feature = "profile")]
use gamecraft_sim::collapse::{FallStage, Plan};
#[cfg(feature = "profile")]
use gamecraft_sim::physics::{self, Physics, Probe};
use gamecraft_sim::physics::{mesh_triangles_asked, mesh_triangles_looked};
#[cfg(feature = "profile")]
use gamecraft_sim::{Groups, Material, Pose};
#[cfg(feature = "profile")]
use gamecraft_world::EntityId;
use gamecraft_world::{Component, Health, ModelCollider, TriMesh};

use crate::common::{self, MeshKind};

/// A material for the meshes: nothing of it matters to a shape test.
#[cfg(feature = "profile")]
const MATERIAL: Material = Material {
    friction: 0.8,
    restitution: 0.1,
};

/// Most triangles a mesh may have (`gamecraft_world::MAX_MESH_TRIANGLES`), as the tests here
/// build them: the most a `trimesh` collider ever holds.
const GREAT: u32 = 65_000;

/// Most triangles the library's contact test may be asked of, for the whole choice of one
/// death beside great walls: one a probe that meets the mesh, and some for a probe whose bounds
/// hold a triangle within rounding of another. Before, every triangle of the wall's bounds was
/// asked: 1,470 microseconds a box test, and 440 asks for 65 deaths between two great walls.
pub const FALL_MESH_ASKS_A_DEATH_MAX: u64 = 8;

/// Most triangles of the walls the choice of one death may look at (whose bounds meet a
/// probe's): a quarter of one wall. Before, 14,784 for the tick one man went down in.
pub const FALL_MESH_LOOKED_A_DEATH_MAX: u64 = 65_522 / 4;

/// One death beside two great walls: the choice asks the library at most
/// [`FALL_MESH_ASKS_A_DEATH_MAX`] triangles and looks at a quarter of one wall at most.
#[test]
fn a_death_beside_a_great_mesh_asks_a_few_triangles() {
    let (mut world, men) = common::corridors(1, 1);
    world.seed = 7;
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    let (man, gun) = men[0];
    let (asked_before, looked_before) = (mesh_triangles_asked(), mesh_triangles_looked());
    let yaw_deg = sim.world().entity(man).map_or(0.0, |e| e.rotation_y_deg);
    sim.fire(gun, Some(yaw_deg), Some(0.0)).unwrap();
    sim.step(1);
    assert!(sim.fallen(man).is_some(), "the man went down");
    let asked = mesh_triangles_asked() - asked_before;
    let looked = mesh_triangles_looked() - looked_before;
    println!(
        "one death beside two great walls: {} probes, {looked} triangles looked at, {asked} \
         asked of the library",
        sim.tick_work().fall_probes
    );
    assert!(
        asked <= FALL_MESH_ASKS_A_DEATH_MAX,
        "the death asked the library {asked} triangles, at most {FALL_MESH_ASKS_A_DEATH_MAX}"
    );
    assert!(
        looked <= FALL_MESH_LOOKED_A_DEATH_MAX,
        "the death looked at {looked} triangles, at most {FALL_MESH_LOOKED_A_DEATH_MAX}"
    );
}

/// The box of a fall, less its skin (`gamecraft_sim::collapse`): across, sole to crown, back
/// to chest.
#[cfg(feature = "profile")]
const FALL_HALF: [f64; 3] = [0.27, 0.87, 0.095];

/// Where the men stand beside a mesh of `kind`, over `seeds` seeds: a seeded point of the
/// ground plane around the mesh, within a metre of something of it, facing a seeded way. The
/// places the choice of a fall is made at.
#[cfg(feature = "profile")]
fn seeded_places(kind: MeshKind, seeds: u64) -> Vec<[f64; 3]> {
    // The box around the mesh on the ground plane.
    let mesh = kind.mesh(1_000);
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for corner in mesh.triangles().flatten() {
        for ((l, h), v) in lo.iter_mut().zip(hi.iter_mut()).zip([corner[0], corner[2]]) {
            *l = l.min(v);
            *h = h.max(v);
        }
    }
    let mut places = Vec::new();
    for seed in 0..seeds {
        let mut rng = Rng::new(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x5DEE_CE66);
        for _ in 0..4 {
            let x = rng.range(lo[0] - 1.0, hi[0] + 1.0);
            let z = rng.range(lo[1] - 1.0, hi[1] + 1.0);
            // Within the mesh's box on the ground, or within a metre of it: where a fall
            // meets it. The height is the mesh's own under the place, else the ground.
            places.push([x, height_of(kind, x, z), z]);
        }
    }
    places
}

/// The height of the surface of the mesh `kind` over `(x, z)`, where it has one; the ground
/// elsewhere.
#[cfg(feature = "profile")]
fn height_of(kind: MeshKind, x: f64, z: f64) -> f64 {
    match kind {
        MeshKind::Floor if (-3.0..=3.0).contains(&x) && (-3.0..=3.0).contains(&z) => 0.0,
        MeshKind::House if (-3.0..=3.0).contains(&x) && (-2.5..=2.5).contains(&z) => 0.0,
        MeshKind::Stairs if (-1.0..=1.0).contains(&x) && (0.0..=2.4).contains(&z) => {
            0.3 * ((z / 0.3).floor() + 1.0)
        }
        _ => 0.0,
    }
}

/// The yaw a man faces for seed `n`: eight ways.
#[cfg(feature = "profile")]
fn yaw_of(n: u64) -> f64 {
    45.0 * (n % 8) as f64
}

/// The answer of a box test against a great mesh is the same the old way (every triangle
/// asked, the deepest contact kept) and the new way (the first that overlaps): to the bit,
/// over seeded places beside every kind of mesh, with the box of a fall turned as the choice
/// turns it.
#[cfg(feature = "profile")]
#[test]
fn the_box_test_answers_the_same_the_old_way() {
    let probe = Probe::Box { half: FALL_HALF };
    let mut compared = 0u64;
    let mut met = 0u64;
    for kind in [
        MeshKind::Floor,
        MeshKind::Wall,
        MeshKind::House,
        MeshKind::Stairs,
        MeshKind::Statue,
    ] {
        let mesh = kind.mesh(GREAT);
        let mut physics = Physics::new();
        physics
            .add_fixed_meshes(EntityId(1), std::slice::from_ref(&mesh), &[], MATERIAL)
            .unwrap();
        for (n, at) in seeded_places(kind, 64).into_iter().enumerate() {
            for heading in [0.0, 30.0, 60.0, 90.0, 150.0] {
                for share in [0.2, 0.4, 0.6, 0.8, 1.0] {
                    // The box of a fall `share` of its way down, turned about the axis it
                    // falls along, then by the heading about y.
                    let (down, upright) = gamecraft_math::deg_to_rad(90.0 * share).psin_cos();
                    let (sin, cos) = gamecraft_math::deg_to_rad(heading).psin_cos();
                    let rotation = [down * cos, 0.0, down * sin, upright];
                    for off in [-0.02, 0.005, 0.12] {
                        let pose = Pose {
                            position: [at[0] + off, at[1] + 0.125 + 0.8 * share, at[2]],
                            rotation,
                        };
                        physics::ask_every_triangle(true);
                        let old = physics
                            .overlaps(EntityId(1), &probe, pose, Groups::EVERYWHERE)
                            .unwrap();
                        physics::ask_every_triangle(false);
                        let new = physics
                            .overlaps(EntityId(1), &probe, pose, Groups::EVERYWHERE)
                            .unwrap();
                        compared += 1;
                        met += u64::from(new);
                        assert_eq!(
                            old,
                            new,
                            "{} at {:?}, heading {heading}, share {share}, off {off} (place \
                             {n}): the old way says {old}, the new {new}",
                            kind.name(),
                            pose.position
                        );
                    }
                }
            }
        }
    }
    println!("{compared} box tests, the old way and the new alike; {met} met the mesh");
    assert!(compared >= 1_000, "{compared} places compared");
    assert!(
        met >= 50,
        "only {met} of {compared} met a mesh: the sweep says nothing"
    );
}

/// The fall chosen for a body beside a great mesh, its record, and the state after it has
/// rested are the same the old way and the new: over seeded places beside every kind of
/// mesh, each facing eight ways.
#[cfg(feature = "profile")]
#[test]
fn the_fall_chosen_is_the_same_the_old_way() {
    let mut compared = 0u64;
    let mut met = 0u64;
    for kind in [
        MeshKind::Wall,
        MeshKind::House,
        MeshKind::Stairs,
        MeshKind::Statue,
        MeshKind::Floor,
    ] {
        for (n, at) in seeded_places(kind, 8).into_iter().enumerate() {
            let yaw_deg = yaw_of(n as u64);
            let seed = n as u64;
            let old = a_fall(kind, at, yaw_deg, seed, true);
            let new = a_fall(kind, at, yaw_deg, seed, false);
            compared += 1;
            met += u64::from(old.looked);
            assert_eq!(
                old.plan,
                new.plan,
                "{} at {at:?}, yaw {yaw_deg}: the choice",
                kind.name()
            );
            assert_eq!(
                old.record,
                new.record,
                "{} at {at:?}: the fall's record",
                kind.name()
            );
            assert_eq!(
                old.rest,
                new.rest,
                "{} at {at:?}: the state after resting",
                kind.name()
            );
        }
    }
    println!("{compared} deaths, the old way and the new alike; {met} beside the mesh");
    assert!(compared >= 160, "{compared} deaths compared");
    assert!(
        met >= 20,
        "only {met} of {compared} looked at the mesh: the sweep says nothing"
    );
}

/// What a death beside a mesh comes to: the plan of its choice, its record after it rested,
/// the state hash then, and whether the choice looked at the mesh at all.
#[cfg(feature = "profile")]
struct Outcome {
    plan: Plan,
    record: String,
    rest: u64,
    looked: bool,
}

/// The death of the man at `at`, facing `yaw_deg`, in a world beside the mesh `kind`: shot
/// from behind, then stepped until he rests (at most five seconds). The mesh is asked the old
/// way when `old` is set.
#[cfg(feature = "profile")]
fn a_fall(kind: MeshKind, at: [f64; 3], yaw_deg: f64, seed: u64, old: bool) -> Outcome {
    physics::ask_every_triangle(old);
    let (mut world, men) = common::beside_a_mesh(kind, GREAT, at, yaw_deg);
    let [pair] = [men[0]];
    let (man, gun) = pair;
    world.seed = seed;
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    let plan = sim
        .inspect_collapse(man, Some(yaw_deg + 180.0))
        .unwrap_or_else(|| empty_plan());
    let looked_before = mesh_triangles_looked();
    sim.fire(gun, Some(yaw_deg), Some(0.0)).unwrap();
    sim.step(1);
    let looked = mesh_triangles_looked() > looked_before;
    let stage = rest(&mut sim, man);
    let record = format!("{:?} {stage:?}", sim.fallen(man));
    let rest = sim.state_hash();
    physics::ask_every_triangle(false);
    Outcome {
        plan,
        record,
        rest,
        looked,
    }
}

/// Steps `sim` until the man `man` rests (at most five seconds): his stage then.
#[cfg(feature = "profile")]
fn rest(sim: &mut Sim, man: EntityId) -> Option<FallStage> {
    for _ in 0..300 {
        if sim
            .fallen(man)
            .is_some_and(|f| f.stage == FallStage::Resting)
        {
            break;
        }
        sim.step(1);
    }
    sim.fallen(man).map(|f| f.stage)
}

/// A plan for a man who is no character on his feet: nothing looked at.
#[cfg(feature = "profile")]
fn empty_plan() -> Plan {
    Plan {
        from: None,
        moving: false,
        stance: gamecraft_world::FallStance::Stand,
        falls: Vec::new(),
        fall: String::new(),
        own: false,
        to_deg: 0.0,
        probes: 0,
    }
}

/// The mesh of a kind at its most is a mesh the world takes as a `trimesh` collider: its
/// bounds are its own.
#[test]
fn the_meshes_of_the_sweep_are_taken_by_the_world() {
    for kind in [
        MeshKind::Floor,
        MeshKind::Wall,
        MeshKind::House,
        MeshKind::Stairs,
        MeshKind::Statue,
    ] {
        let mesh: TriMesh = kind.mesh(GREAT);
        assert!(
            mesh.is_valid(),
            "{}: {}",
            kind.name(),
            mesh.triangle_count()
        );
        assert!(mesh.triangle_count() <= 65_536);
        let (world, men) = common::beside_a_mesh(kind, GREAT, [3.0, 0.0, 3.0], 0.0);
        let man = men[0].0;
        let collider = world.model_collider(world.entity(man).unwrap());
        let _ = (collider, ModelCollider::Trimesh);
        let entity = world.entities().find(|e| e.name == "the mesh");
        assert!(
            entity.is_some_and(|e| {
                world.model_mesh_trouble(e).is_none()
                    && world.model_collider(e) == Some(&ModelCollider::Trimesh)
            }),
            "{}: the world takes the mesh as its trimesh collider",
            kind.name()
        );
    }
    // A man with health 0 is down.
    let (mut world, men) = common::beside_a_mesh(MeshKind::Wall, 1_000, [0.0, 0.0, 0.5], 0.0);
    let man = men[0].0;
    let gone = Health {
        max: 100.0,
        current: 0.0,
        armor: 0.0,
        blood_volume_ml: None,
        bleed_down_share: None,
        incapacitation: None,
    };
    if let Some(e) = world.entity_mut(man) {
        e.set_component(Component::Health(gone));
    }
    let mut sim = Sim::new(world).unwrap();
    sim.step(2);
    assert!(sim.fallen(man).is_some());
}
