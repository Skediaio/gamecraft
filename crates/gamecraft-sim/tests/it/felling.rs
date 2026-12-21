//! Felling in the simulation (`docs/design/physics.md`, *Felling and breaking*): a plant that
//! is cut keeps its recipe and records the felling, its stump stays a solid and its trunk
//! becomes a body hinged to the stump's edge, which falls the way it was felled to fall, in
//! the time its own equation of motion gives, and lies along that way a trunk's length from
//! the stump; from then on a character or a machine moves it; a saved world keeps it all; a
//! plant a hit brought down falls the way it faces; what cannot be felled is refused by name;
//! a round stops at the trunk of every standing tree, health or no health (a tree without
//! `health` takes the hit and nothing else, and the one that uses a `health` up fells it), at a
//! felled tree's stump as at any shape, and passes through the crown, a shrub and a felled
//! tree's trunk column that is no more.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;
use gamecraft_math::{Portable, deg_to_rad, yaw_forward};
use gamecraft_sim::felling::START_LEAN_DEG;
use gamecraft_sim::felling::{
    BASE_CLEARANCE_M, RELEASE_DEG, STUMP_ABOVE_RADIUS_M, lean_deg, start_lean_deg, stump_height_m,
    trunk_of,
};
use gamecraft_sim::{DT, GRAVITY_MPS2, PlantSpecies, Sim, SimError, Trunkless};
use gamecraft_world::{
    Component, EntityDraft, EntityId, Felled, Health, Plant, ShapeKind, WOOD_DENSITY_DEFAULT_KG_M3,
    World,
};
use std::collections::BTreeMap;
use std::sync::Arc;

const GROUND: f64 = 0.0;

/// A test tree: its trunk.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Tree {
    /// The species of the table.
    species: &'static str,
    /// How long its trunk is, metres (its crown starts there).
    length_m: f64,
    /// How wide its trunk is at the base, metres.
    radius_m: f64,
}

/// A tree of 10 m of trunk 0.3 m wide: about 2 t of green wood, too heavy for a character.
const OAK: Tree = Tree {
    species: "test-oak",
    length_m: 10.0,
    radius_m: 0.3,
};
/// A sapling of 3 m of trunk 8 cm wide: about 42 kg, light enough for a character to push.
const SAPLING: Tree = Tree {
    species: "test-sapling",
    length_m: 3.0,
    radius_m: 0.08,
};
/// A pine of 10 m of trunk 0.25 m wide: a conifer, evergreen.
const PINE: Tree = Tree {
    species: "test-pine",
    length_m: 10.0,
    radius_m: 0.25,
};

/// The species of these tests: the three trees, and a bush without a trunk.
fn species() -> Arc<BTreeMap<String, PlantSpecies>> {
    let of = |tree: &Tree, deciduous: bool| PlantSpecies {
        size_m: [tree.length_m * 0.8, tree.length_m + 2.0],
        crown_base_m: tree.length_m,
        trunk_radius_m: Some(tree.radius_m),
        density_per_m: 1.0,
        deciduous,
        hedge: false,
    };
    Arc::new(BTreeMap::from([
        (OAK.species.to_string(), of(&OAK, true)),
        (SAPLING.species.to_string(), of(&SAPLING, true)),
        (PINE.species.to_string(), of(&PINE, false)),
        (
            "test-bush".to_string(),
            PlantSpecies {
                size_m: [3.0, 3.0],
                crown_base_m: 0.0,
                trunk_radius_m: None,
                density_per_m: 4.0,
                deciduous: true,
                hedge: false,
            },
        ),
    ]))
}

/// A flat field, 256 m square.
fn field() -> World {
    common::flat_world(GROUND)
}

/// A plant of `species` standing at `position`, turned by `yaw_deg`.
fn plant(world: &mut World, species: &str, position: [f64; 3], yaw_deg: f64) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: species.to_string(),
            position,
            rotation_y_deg: yaw_deg,
            components: vec![Component::Plant(Plant {
                species: species.to_string(),
                seed: 0,
                growth: 1.0,
                leaf_density_per_m: None,
                felled: None,
            })],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// A simulation of `world` that knows the test species.
fn simulation(world: World) -> Sim {
    Sim::with_plants(world, None, species()).unwrap()
}

/// The felling record of the plant `plant`.
fn felled(sim: &Sim, plant: EntityId) -> Felled {
    sim.world()
        .entity(plant)
        .unwrap()
        .plant()
        .unwrap()
        .felled
        .unwrap()
}

/// The entity `id`'s own +Y in the world: the way its top points.
fn axis(sim: &Sim, id: EntityId) -> [f64; 3] {
    sim.world()
        .entity(id)
        .unwrap()
        .orientation()
        .turn([0.0, 1.0, 0.0])
}

/// Where the entity `id`'s top is, `length_m` up its own axis.
fn top(sim: &Sim, id: EntityId, length_m: f64) -> [f64; 3] {
    let e = sim.world().entity(id).unwrap();
    let a = axis(sim, id);
    [
        e.position[0] + a[0] * length_m,
        e.position[1] + a[1] * length_m,
        e.position[2] + a[2] * length_m,
    ]
}

fn close(a: f64, b: f64, tolerance: f64) -> bool {
    (a - b).abs() <= tolerance
}

/// The lean, degrees from upright, that a felling makes the trunk of `tree` with: the cut's
/// lean, or past its balance when that is more.
fn start_lean(tree: &Tree) -> f64 {
    start_lean_deg(&gamecraft_sim::Trunk {
        radius_m: tree.radius_m,
        length_m: tree.length_m,
    })
}

/// The time, seconds, a solid cylinder `length_m` long and `radius_m` wide takes to fall
/// from `lean_deg` to horizontal about the rim of its base on the side it falls to, where
/// the cut left it hanging: its equation of motion is `theta'' = g ((L/2) sin theta - r cos
/// theta) / (L^2/3 + 5 r^2/4)` (its inertia about a transverse axis through a point of its
/// base's rim; in balance up to `atan(2 r / L)`), and by energy `theta' = sqrt(2 g ((L/2)
/// (cos theta0 - cos theta) - r (sin theta - sin theta0)) / I)`, so the time is the integral
/// of `d theta / theta'`: here by the midpoint rule on `theta = theta0 + u^2`, which takes
/// the start's square-root singularity out.
fn rod_fall_s(length_m: f64, radius_m: f64, lean_deg: f64) -> f64 {
    let theta0 = deg_to_rad(lean_deg);
    let inertia = length_m * length_m / 3.0 + 1.25 * radius_m * radius_m;
    let rate = |theta: f64| {
        let energy = (length_m / 2.0) * (theta0.pcos() - theta.pcos())
            - radius_m * (theta.psin() - theta0.psin());
        assert!(energy >= 0.0, "the oracle past its balance: {energy}");
        (2.0 * GRAVITY_MPS2 * energy / inertia).sqrt()
    };
    let steps = 20_000;
    let end = (std::f64::consts::FRAC_PI_2 - theta0).sqrt();
    let h = end / f64::from(steps);
    (0..steps)
        .map(|at| {
            let u = (f64::from(at) + 0.5) * h;
            2.0 * u / rate(theta0 + u * u)
        })
        .sum::<f64>()
        * h
}

/// Steps until `done` says so, and says how many ticks it took.
fn until(sim: &mut Sim, mut done: impl FnMut(&Sim) -> bool, most: u32) -> u32 {
    let mut ticks = 0;
    while !done(sim) && ticks < most {
        sim.step(1);
        ticks += 1;
    }
    ticks
}

#[test]
fn a_felled_tree_keeps_its_recipe_and_gets_a_stump_and_a_trunk_that_hangs_on_it() {
    let mut world = field();
    let oak = plant(&mut world, OAK.species, [0.0, GROUND, 0.0], 0.0);
    let mut sim = simulation(world);
    let trunk = sim.fell(oak, 90.0).unwrap();
    let record = felled(&sim, oak);
    assert_eq!(record, Felled::hinged_to(90.0, trunk));
    assert_ne!(trunk, oak);
    // The stump: the plant's own entity, its recipe kept, with a solid cylinder of the
    // trunk's width for its shape.
    let stump = sim.world().entity(oak).unwrap();
    assert_eq!(stump.name, OAK.species);
    let recipe = stump.plant().unwrap();
    assert_eq!(recipe.species, OAK.species);
    assert_eq!((recipe.seed, recipe.growth), (0, 1.0));
    let shape = stump.shape().unwrap();
    assert_eq!(shape.kind, ShapeKind::Cylinder);
    let stump_m = stump_height_m(OAK.radius_m);
    assert_eq!(stump_m, OAK.radius_m + STUMP_ABOVE_RADIUS_M);
    assert!(shape.solid && shape.visible, "{shape:?}");
    assert_eq!(
        shape.size,
        [2.0 * OAK.radius_m, stump_m, 2.0 * OAK.radius_m]
    );
    assert_eq!(stump.position, [0.0, GROUND, 0.0]);
    // The trunk: a cylinder as long and as wide as the trunk was, weighing its volume at the
    // world's wood density, on the stump's top, leaning the way it falls: towards -x for a
    // direction of 90 degrees.
    let body = sim.world().entity(trunk).unwrap();
    assert_eq!(body.name, format!("{} trunk", OAK.species));
    assert_eq!(body.layer, stump.layer);
    let shape = body.shape().unwrap();
    assert_eq!(shape.kind, ShapeKind::Cylinder);
    assert_eq!(
        shape.size,
        [2.0 * OAK.radius_m, OAK.length_m, 2.0 * OAK.radius_m]
    );
    let volume_m3 = std::f64::consts::PI * OAK.radius_m * OAK.radius_m * OAK.length_m;
    assert_eq!(
        body.body().unwrap().mass_kg,
        Some(volume_m3 * WOOD_DENSITY_DEFAULT_KG_M3)
    );
    // On the stump, lifted by what its lean raises the middle of its base over the rim it
    // hinges on, and a clearance besides: that rim stands clear of the stump's top.
    let start = start_lean(&OAK);
    assert_eq!(
        start, START_LEAN_DEG,
        "the oak balances below the cut's lean"
    );
    let lift = OAK.radius_m * deg_to_rad(start).psin() + BASE_CLEARANCE_M;
    assert!(lift > 0.03 && lift < 0.06, "{lift}");
    assert!(
        close(body.position[0], 0.0, 1e-12)
            && close(body.position[1], GROUND + stump_m + lift, 1e-12)
            && close(body.position[2], 0.0, 1e-12),
        "{:?}",
        body.position
    );
    let a = axis(&sim, trunk);
    let lean = deg_to_rad(start);
    assert!(close(lean_deg(&body.orientation()), start, 1e-6), "{a:?}");
    assert!(close(a[0], -lean.psin(), 1e-6), "{a:?}");
    assert!(close(a[1], lean.pcos(), 1e-6), "{a:?}");
    assert!(a[2].abs() < 1e-9, "{a:?}");
    // A felled plant has no crown any more: a stump hides nobody.
    assert!(gamecraft_sim::vegetation::crown(stump, &species()[OAK.species]).is_none());
    // The simulation lists it as hinged, leaning its start lean.
    let listed = sim.fellings();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].plant, oak);
    assert_eq!(listed[0].trunk, trunk);
    assert_eq!(listed[0].direction_deg, 90.0);
    assert!(close(listed[0].lean_deg, start, 1e-6), "{listed:?}");
    assert!(listed[0].hinged);
    assert_eq!(trunk_of(stump, &species()), Err(Trunkless::Felled));
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
}

#[test]
fn a_hinged_trunk_falls_in_the_time_its_equation_gives_and_lies_a_trunk_length_from_the_stump() {
    for direction_deg in [90.0, 0.0, 210.0] {
        let mut world = field();
        let oak = plant(&mut world, OAK.species, [0.0, GROUND, 0.0], 0.0);
        let mut sim = simulation(world);
        let trunk = sim.fell(oak, direction_deg).unwrap();
        let way = yaw_forward(direction_deg);
        assert!(close(way[1], 0.0, 1e-12) && close(way[0].phypot(way[2]), 1.0, 1e-12));
        // It is kept awake while it hangs: a body leaning a few degrees moves slower than
        // the library's sleep threshold for its first ticks, and would else never fall.
        sim.step(1);
        assert!(!sim.rigid_body(trunk).unwrap().sleeping);
        let start = start_lean(&OAK);
        // It falls in the vertical plane through the way it was felled to fall, hinged, and
        // is released once it lies horizontal: in the time its equation gives.
        let ticks = until(
            &mut sim,
            |sim| {
                let entity = sim.world().entity(trunk).unwrap();
                let lean = lean_deg(&entity.orientation());
                if felled(sim, oak).hinged {
                    assert!(lean >= start - 1e-3, "{lean}");
                    // It falls in the plane, towards the way it was felled to fall: its top
                    // leans that way, more and more.
                    let a = axis(sim, trunk);
                    assert!(
                        (a[0] * way[2] - a[2] * way[0]).abs() < 1e-6,
                        "{a:?} {way:?}"
                    );
                    assert!(
                        a[0] * way[0] + a[2] * way[2] > 0.0,
                        "the trunk leans the other way: {a:?} against {way:?}"
                    );
                    // The base stays over its stump, within a radius of the rim it hinges on
                    // (the stump's edge on the side it falls to), and never under the
                    // stump's top.
                    let base = entity.position;
                    let low = base[1] - OAK.radius_m * deg_to_rad(lean).psin();
                    assert!(
                        low >= GROUND + stump_height_m(OAK.radius_m) - 1e-3,
                        "{base:?} leaning {lean}"
                    );
                    let over = [
                        base[0] - way[0] * OAK.radius_m,
                        base[2] - way[2] * OAK.radius_m,
                    ];
                    assert!(
                        over[0].phypot(over[1]) <= OAK.radius_m + 0.01,
                        "{base:?} {way:?}"
                    );
                } else {
                    // Released as it lies horizontal, read once a tick.
                    assert!((RELEASE_DEG..RELEASE_DEG + 4.0).contains(&lean), "{lean}");
                }
                !felled(sim, oak).hinged
            },
            600,
        );
        let fell_s = f64::from(ticks) * DT;
        let closed_form_s = rod_fall_s(OAK.length_m, OAK.radius_m, start);
        assert!(
            close(fell_s, closed_form_s, 0.05 * closed_form_s),
            "direction {direction_deg}: the trunk reached horizontal after {ticks} ticks \
             ({fell_s:.3} s); its equation of motion gives {closed_form_s:.3} s"
        );
        // Released: the trunk is a body like any other, and goes on flying.
        assert!(sim.fellings().is_empty(), "{:?}", sim.fellings());
        let record = felled(&sim, oak);
        assert_eq!(record, Felled::hinged_to(direction_deg, trunk).released());
        assert!(!sim.rigid_body(trunk).unwrap().sleeping);
        // It lands and lies still, its length along the way it fell, its top a trunk's length
        // from the stump (the hinge is the stump's edge, which costs the trunk's radius), its
        // side on the ground; let to sleep again, it sleeps.
        let settling = until(&mut sim, |sim| sim.rigid_body(trunk).unwrap().sleeping, 600);
        assert!(settling < 600, "the trunk never came to rest");
        let entity = sim.world().entity(trunk).unwrap();
        let a = axis(&sim, trunk);
        assert!(a[1].abs() < 0.01, "not lying: {a:?}");
        assert!(
            close(a[0], way[0], 0.01) && close(a[2], way[2], 0.01),
            "not along the way it fell: {a:?} against {way:?}"
        );
        assert!(
            close(entity.position[1], GROUND + OAK.radius_m, 0.02),
            "{a:?}"
        );
        let the_top = top(&sim, trunk, OAK.length_m);
        let reach = the_top[0].phypot(the_top[2]);
        assert!(
            close(reach, OAK.length_m, 0.5),
            "the top is {reach:.3} m from the stump, a trunk is {}",
            OAK.length_m
        );
        assert!(
            close(the_top[1], GROUND + OAK.radius_m, 0.02),
            "{the_top:?}"
        );
        let from = the_top[0] * way[0] + the_top[2] * way[2];
        assert!(from > 0.0, "the top lies the other way: {the_top:?}");
        // It lies where it fell: its bark and stubs took its roll, so its base ended within
        // a metre of the stump's edge, not rolling off across the ground.
        let base = entity.position;
        let rolled = base[0].phypot(base[2]) - OAK.radius_m;
        assert!(
            rolled < 1.0,
            "the trunk rolled {rolled:.2} m from its stump"
        );
        assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    }
}

#[test]
fn the_time_a_trunk_takes_scales_with_its_length_as_the_equation_says() {
    // A longer trunk falls slower: a rod's time grows with the square root of its length.
    for tree in [SAPLING, OAK] {
        let mut world = field();
        let at = plant(&mut world, tree.species, [0.0, GROUND, 0.0], 0.0);
        let mut sim = simulation(world);
        sim.fell(at, 0.0).unwrap();
        let ticks = until(&mut sim, |sim| !felled(sim, at).hinged, 1200);
        let fell_s = f64::from(ticks) * DT;
        let closed_form_s = rod_fall_s(tree.length_m, tree.radius_m, start_lean(&tree));
        assert!(
            close(fell_s, closed_form_s, 0.05 * closed_form_s),
            "{}: {ticks} ticks ({fell_s:.3} s) against {closed_form_s:.3} s",
            tree.species
        );
    }
}

#[test]
fn a_character_moves_a_light_trunk_and_a_push_moves_a_heavy_one() {
    // A sapling once it lies towards -z: a character walking east into its side pushes it.
    let mut world = field();
    let sapling = plant(&mut world, SAPLING.species, [0.0, GROUND, 0.0], 0.0);
    let hero = common::add_character(&mut world, [-1.5, GROUND, -1.5]);
    let mut sim = simulation(world);
    let trunk = sim.fell(sapling, 0.0).unwrap();
    until(&mut sim, |sim| sim.rigid_body(trunk).unwrap().sleeping, 600);
    let rest = sim.world().entity(trunk).unwrap().position;
    assert!(top(&sim, trunk, SAPLING.length_m)[2] < -2.5, "{rest:?}");
    assert!(sim.rigid_body(trunk).unwrap().mass_kg < 100.0);
    sim.set_input(hero, common::walk(270.0)).unwrap();
    sim.step(240);
    let pushed = sim.world().entity(trunk).unwrap().position;
    assert!(
        pushed[0] - rest[0] > 0.05,
        "the character did not move the trunk: {rest:?} then {pushed:?}"
    );
    assert!(!sim.rigid_body(trunk).unwrap().sleeping);
    // The oak, too heavy for a character (a machine pushes it): an impulse moves it.
    let mut world = field();
    let oak = plant(&mut world, OAK.species, [0.0, GROUND, 0.0], 0.0);
    let mut sim = simulation(world);
    let trunk = sim.fell(oak, 90.0).unwrap();
    until(&mut sim, |sim| sim.rigid_body(trunk).unwrap().sleeping, 600);
    let rest = sim.world().entity(trunk).unwrap().position;
    let before = sim.state_hash();
    sim.impulse_body(trunk, [0.0, 0.0, 2000.0], [0.0; 3], None)
        .unwrap();
    assert_ne!(sim.state_hash(), before);
    sim.step(60);
    let moved = sim.world().entity(trunk).unwrap().position;
    assert!(
        (moved[2] - rest[2]).abs() > 0.05,
        "the push did not move the trunk: {rest:?} then {moved:?}"
    );
}

#[test]
fn a_felled_tree_stays_felled_through_save_and_load() {
    let mut world = field();
    let oak = plant(&mut world, OAK.species, [0.0, GROUND, 0.0], 0.0);
    let mut sim = simulation(world);
    let trunk = sim.fell(oak, 45.0).unwrap();
    until(&mut sim, |sim| sim.rigid_body(trunk).unwrap().sleeping, 900);
    let lay = sim.world().entity(trunk).unwrap().position;
    let text = sim.world().to_json().unwrap();
    assert!(text.contains("\"felled\""), "the record is in the document");
    // Read back: the plant is felled, released, and its trunk lies where it lay; a simulation
    // of the saved world does not hinge it again.
    let loaded = World::from_json(&text).unwrap();
    let record = loaded.entity(oak).unwrap().plant().unwrap().felled.unwrap();
    assert_eq!(record, Felled::hinged_to(45.0, trunk).released());
    assert_eq!(loaded.entity(trunk).unwrap().position, lay);
    let mut again = simulation(loaded.clone());
    assert!(again.fellings().is_empty());
    let mut twin = simulation(loaded);
    again.step(180);
    twin.step(180);
    assert_eq!(
        again.state_hash(),
        twin.state_hash(),
        "two loads of one saved world step to the same state"
    );
    assert!(again.fellings().is_empty(), "hinged again after a load");
    let now = again.world().entity(trunk).unwrap().position;
    assert!(
        close(now[0], lay[0], 0.01) && close(now[1], lay[1], 0.01) && close(now[2], lay[2], 0.01),
        "the trunk moved on load: {lay:?} then {now:?}"
    );
    assert!(sim.problems().is_empty() && again.problems().is_empty());
}

#[test]
fn the_take_over_of_a_felling_is_the_whole_take_over_to_the_bit() {
    let mut world = field();
    let oak = plant(&mut world, OAK.species, [0.0, GROUND, 0.0], 0.0);
    let mut listed = simulation(world.clone());
    let mut whole = simulation(world);
    let trunk = listed.fell(oak, 120.0).unwrap();
    let mut next = whole.world().clone();
    let other = gamecraft_sim::felling::fell(&mut next, oak, 120.0, &species()).unwrap();
    whole.replace_world_whole(next).unwrap();
    assert_eq!(trunk, other);
    let agree = |listed: &Sim, whole: &Sim, what: &str| {
        assert_eq!(listed.state_hash(), whole.state_hash(), "{what}");
        assert_eq!(listed.world(), whole.world(), "{what}");
        assert_eq!(listed.fellings(), whole.fellings(), "{what}");
        assert_eq!(listed.problems(), whole.problems(), "{what}");
    };
    agree(&listed, &whole, "at the felling");
    listed.step(400);
    whole.step(400);
    agree(&listed, &whole, "after the fall");
}

#[test]
fn a_trunk_removed_while_it_hangs_is_forgotten_and_the_stump_stays_felled() {
    let mut world = field();
    let oak = plant(&mut world, OAK.species, [0.0, GROUND, 0.0], 0.0);
    let mut sim = simulation(world);
    let trunk = sim.fell(oak, 0.0).unwrap();
    sim.step(20);
    assert_eq!(sim.fellings().len(), 1);
    let mut next = sim.world().clone();
    next.remove_entity(trunk).unwrap();
    sim.replace_world(next).unwrap();
    assert!(sim.fellings().is_empty(), "{:?}", sim.fellings());
    assert_eq!(felled(&sim, oak).trunk, None);
    assert!(!felled(&sim, oak).hinged || felled(&sim, oak).trunk.is_none());
    sim.step(30);
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    // A document that names a trunk that is not in the world is refused: the running world
    // goes on as it was.
    let mut world = field();
    let oak = plant(&mut world, OAK.species, [0.0, GROUND, 0.0], 0.0);
    let mut sim = simulation(world);
    let trunk = sim.fell(oak, 0.0).unwrap();
    let mut next = sim.world().clone();
    let record = next
        .entity_mut(oak)
        .unwrap()
        .plant_mut()
        .unwrap()
        .felled
        .take();
    next.remove_entity(trunk).unwrap();
    next.entity_mut(oak).unwrap().plant_mut().unwrap().felled = record;
    let error = sim.replace_world(next).unwrap_err().to_string();
    assert!(error.contains("plant.felled.trunk"), "{error}");
    assert_eq!(sim.fellings().len(), 1);
    assert!(sim.world().entity(trunk).is_some());
}

#[test]
fn a_plant_a_hit_brought_down_falls_the_way_it_faces() {
    let mut world = field();
    let oak = plant(&mut world, OAK.species, [0.0, GROUND, 0.0], 45.0);
    world
        .entity_mut(oak)
        .unwrap()
        .set_component(Component::Health(Health::default()));
    let bush = plant(&mut world, "test-bush", [20.0, GROUND, 0.0], 0.0);
    world
        .entity_mut(bush)
        .unwrap()
        .set_component(Component::Health(Health {
            current: 0.0,
            ..Health::default()
        }));
    let mut sim = simulation(world);
    // The oak is not down: nothing falls.
    sim.step(5);
    assert!(
        sim.world()
            .entity(oak)
            .unwrap()
            .plant()
            .unwrap()
            .felled
            .is_none()
    );
    world = sim.world().clone();
    world
        .entity_mut(oak)
        .unwrap()
        .set_component(Component::Health(Health {
            current: 0.0,
            ..Health::default()
        }));
    sim.replace_world(world).unwrap();
    sim.step(1);
    let record = felled(&sim, oak);
    assert!(record.hinged, "{record:?}");
    assert_eq!(record.direction_deg, 45.0);
    assert_eq!(sim.fellings().len(), 1);
    // A bush has no trunk to fall: it stays as it is, and nothing is said.
    assert!(
        sim.world()
            .entity(bush)
            .unwrap()
            .plant()
            .unwrap()
            .felled
            .is_none()
    );
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    sim.step(400);
    assert!(!felled(&sim, oak).hinged);
}

#[test]
fn what_cannot_be_felled_is_refused_by_name_and_changes_nothing() {
    let mut world = field();
    let oak = plant(&mut world, OAK.species, [0.0, GROUND, 0.0], 0.0);
    let bush = plant(&mut world, "test-bush", [20.0, GROUND, 0.0], 0.0);
    let unknown = plant(&mut world, "test-elm", [40.0, GROUND, 0.0], 0.0);
    let crate_ = common::add_shape(
        &mut world,
        ShapeKind::Box,
        [1.0; 3],
        [60.0, GROUND, 0.0],
        0.0,
        true,
    );
    let mut sim = simulation(world);
    let before = sim.state_hash();
    let sentence = |why: SimError| why.to_string();
    // An id nothing has.
    let error = sim.fell(EntityId(9999), 90.0).unwrap_err();
    assert!(
        matches!(error, SimError::NoEntity(EntityId(9999))),
        "{error}"
    );
    // Not a plant.
    let error = sentence(sim.fell(crate_, 90.0).unwrap_err());
    assert!(error.contains("no plant"), "{error}");
    // A plant without a trunk.
    let error = sentence(sim.fell(bush, 90.0).unwrap_err());
    assert!(error.contains("no trunk to fell"), "{error}");
    // A species the simulation was not handed.
    let error = sentence(sim.fell(unknown, 90.0).unwrap_err());
    assert!(error.contains("not handed"), "{error}");
    // A direction that is not a number: the parameter is named.
    for bad in [f64::NAN, f64::INFINITY] {
        let error = sentence(sim.fell(oak, bad).unwrap_err());
        assert!(error.contains("`direction_deg`"), "{error}");
        assert!(
            sim.world()
                .entity(oak)
                .unwrap()
                .plant()
                .unwrap()
                .felled
                .is_none()
        );
    }
    assert_eq!(sim.state_hash(), before);
    assert_eq!(sim.world().entity_count(), 4);
    // Felled: a second felling is refused.
    let trunk = sim.fell(oak, 90.0).unwrap();
    let error = sentence(sim.fell(oak, 90.0).unwrap_err());
    assert!(error.contains("felled already"), "{error}");
    assert_eq!(sim.world().entity_count(), 5);
    assert_eq!(felled(&sim, oak).trunk, Some(trunk));
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
}

#[test]
fn a_stump_is_a_solid_a_character_stops_at() {
    let at = [40.0, GROUND, 0.0];
    let mut world = field();
    let oak = plant(&mut world, OAK.species, at, 0.0);
    // The character stands north of the tree; the trunk is felled to fall west.
    let hero = common::add_character(&mut world, [at[0], GROUND, at[2] + 3.0]);
    let mut sim = simulation(world);
    let trunk = sim.fell(oak, 90.0).unwrap();
    until(&mut sim, |sim| sim.rigid_body(trunk).unwrap().sleeping, 600);
    // The stump stands where the tree stood.
    assert_eq!(sim.world().entity(oak).unwrap().position, at);
    sim.set_input(hero, common::walk(0.0)).unwrap();
    sim.step(600);
    let stopped = common::pos(&sim, hero);
    assert!(
        stopped[2] > at[2] + OAK.radius_m + 0.2,
        "the character walked into the stump: {stopped:?}"
    );
    assert!(stopped[2] < at[2] + OAK.radius_m + 0.5, "{stopped:?}");
    // The stump, the trunk and the character.
    assert_eq!(sim.world().entity_count(), 3);
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
}

/// The events of the kinds `kinds` in `events`, as (tick, kind), in order.
fn said(events: &[gamecraft_sim::Event], kinds: &[&str]) -> Vec<(u64, &'static str)> {
    events
        .iter()
        .filter(|e| kinds.contains(&e.kind.name()))
        .map(|e| (e.tick, e.kind.name()))
        .collect()
}

/// The one event of the kind `name` in `events`.
fn one(events: &[gamecraft_sim::Event], name: &str) -> gamecraft_sim::EventKind {
    let found: Vec<&gamecraft_sim::Event> =
        events.iter().filter(|e| e.kind.name() == name).collect();
    assert_eq!(
        found.len(),
        1,
        "{name}: {:?}",
        said(events, &["plant_felled", "trunk_landed", "hit"])
    );
    found[0].kind.clone()
}

/// A launcher on a post 20 m south of the origin, firing a pistol-class round north along -z
/// from `height` metres up: 8 g at 360 m/s, no spread, and `damage_per_joule` the launcher's.
fn gun(world: &mut World, height: f64, damage_per_joule: f64) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: "gun".into(),
            position: [0.0, GROUND, 20.0],
            components: vec![Component::Launcher(gamecraft_world::Launcher {
                muzzle_velocity_mps: 360.0,
                mass_kg: 0.008,
                ballistic_coefficient: 70.0,
                dispersion_mrad: 0.0,
                rate_s: 0.1,
                magazine: 17,
                reload_s: 2.0,
                damage_per_joule,
                muzzle_height_m: height,
                max_flight_s: 10.0,
                sound_range_m: 0.0,
                ..gamecraft_world::Launcher::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap()
}

#[test]
fn a_felled_plant_is_said_once_on_the_tick_of_the_cut_and_its_trunk_once_when_it_lies() {
    let mut world = field();
    let oak = plant(&mut world, OAK.species, [0.0, GROUND, 0.0], 0.0);
    let mut sim = simulation(world);
    assert!(sim.take_events().is_empty());
    // The cut: said at once, on the tick it was made (the tick the simulation stands on),
    // with the plant, the trunk it made and the way it falls; nobody did it.
    let trunk = sim.fell(oak, 90.0).unwrap();
    let events = sim.take_events();
    let gamecraft_sim::EventKind::PlantFelled {
        target,
        trunk: made,
        direction_deg,
        who,
    } = one(&events, "plant_felled")
    else {
        panic!("a plant_felled: {events:?}")
    };
    assert_eq!((target, made, direction_deg, who), (oak, trunk, 90.0, None));
    assert_eq!(events[0].tick, sim.tick(), "{events:?}");
    // Tick by tick: the trunk is said to land exactly once, on the tick it first sleeps,
    // after its release, and nothing is said again.
    let mut landed: Option<(u64, gamecraft_sim::EventKind)> = None;
    let mut cuts = 0;
    let mut awake_before = true;
    for _ in 0..1200 {
        awake_before = !sim.rigid_body(trunk).unwrap().sleeping;
        sim.step(1);
        for event in sim.take_events() {
            match event.kind {
                gamecraft_sim::EventKind::PlantFelled { .. } => cuts += 1,
                gamecraft_sim::EventKind::TrunkLanded { .. } => {
                    assert!(landed.is_none(), "said twice: {landed:?}");
                    landed = Some((event.tick, event.kind));
                }
                _ => {}
            }
        }
        if landed.is_some() {
            break;
        }
    }
    assert_eq!(cuts, 0, "the cut was said again while the trunk fell");
    let (tick, kind) = landed.expect("the trunk never landed");
    let gamecraft_sim::EventKind::TrunkLanded {
        target,
        trunk: lying,
    } = kind
    else {
        panic!("a trunk_landed")
    };
    assert_eq!((target, lying), (oak, trunk));
    assert_eq!(tick, sim.tick(), "said on the tick it first sleeps");
    assert!(sim.rigid_body(trunk).unwrap().sleeping);
    assert!(
        awake_before,
        "the trunk was asleep the tick before it landed"
    );
    assert!(!felled(&sim, oak).hinged, "said to land before its release");
    // Nothing more while it lies, and nothing when it is pushed and comes to rest again.
    sim.step(120);
    assert!(said(&sim.take_events(), &["plant_felled", "trunk_landed"]).is_empty());
    sim.impulse_body(trunk, [0.0, 0.0, 2000.0], [0.0; 3], None)
        .unwrap();
    until(&mut sim, |sim| sim.rigid_body(trunk).unwrap().sleeping, 600);
    sim.step(60);
    assert!(
        said(&sim.take_events(), &["plant_felled", "trunk_landed"]).is_empty(),
        "a trunk that is pushed and lies again is said to land again"
    );
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
}

#[test]
fn a_trunk_a_document_brings_says_only_what_happens_in_the_run_that_opens_it() {
    // A saved world whose trunk lies: neither the cut nor the landing is its run's.
    let mut world = field();
    let oak = plant(&mut world, OAK.species, [0.0, GROUND, 0.0], 0.0);
    let mut sim = simulation(world);
    let trunk = sim.fell(oak, 45.0).unwrap();
    until(&mut sim, |sim| sim.rigid_body(trunk).unwrap().sleeping, 900);
    let mut again = simulation(sim.world().clone());
    again.step(120);
    assert!(
        said(&again.take_events(), &["plant_felled", "trunk_landed"]).is_empty(),
        "a trunk that lies in the document is said"
    );
    // A saved world whose trunk still hangs on its stump: the cut was another run's, but the
    // trunk falls and lands in this one, and that is said once.
    let mut world = field();
    let oak = plant(&mut world, OAK.species, [0.0, GROUND, 0.0], 0.0);
    let mut sim = simulation(world);
    let trunk = sim.fell(oak, 0.0).unwrap();
    sim.step(20);
    assert!(felled(&sim, oak).hinged);
    let mut again = simulation(sim.world().clone());
    again.take_events();
    let (mut cuts, mut landings) = (0, 0);
    for _ in 0..900 {
        again.step(1);
        for (_, kind) in said(&again.take_events(), &["plant_felled", "trunk_landed"]) {
            if kind == "trunk_landed" {
                landings += 1;
            } else {
                cuts += 1;
            }
        }
        if again.rigid_body(trunk).is_some_and(|body| body.sleeping) {
            break;
        }
    }
    assert!(
        again.rigid_body(trunk).unwrap().sleeping,
        "the trunk never landed"
    );
    assert_eq!(cuts, 0, "the cut of another run is said");
    assert_eq!(
        landings, 1,
        "the hanging trunk's landing in the run that opens it"
    );
    assert!(again.problems().is_empty(), "{:?}", again.problems());
}

#[test]
fn a_trunk_that_goes_before_it_lies_is_said_by_nobody() {
    let mut world = field();
    let oak = plant(&mut world, OAK.species, [0.0, GROUND, 0.0], 0.0);
    let mut sim = simulation(world);
    let trunk = sim.fell(oak, 0.0).unwrap();
    until(&mut sim, |sim| !felled(sim, oak).hinged, 600);
    sim.take_events();
    let mut next = sim.world().clone();
    next.remove_entity(trunk).unwrap();
    sim.replace_world(next).unwrap();
    sim.step(120);
    assert!(
        said(&sim.take_events(), &["trunk_landed"]).is_empty(),
        "a trunk that is gone landed"
    );
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    // A stump that goes before its trunk lands: the trunk lies unsaid, a body like any other.
    let mut world = field();
    let oak = plant(&mut world, OAK.species, [0.0, GROUND, 0.0], 0.0);
    let mut sim = simulation(world);
    let trunk = sim.fell(oak, 0.0).unwrap();
    until(&mut sim, |sim| !felled(sim, oak).hinged, 600);
    sim.take_events();
    let mut next = sim.world().clone();
    next.remove_entity(oak).unwrap();
    sim.replace_world(next).unwrap();
    until(&mut sim, |sim| sim.rigid_body(trunk).unwrap().sleeping, 600);
    sim.step(60);
    assert!(said(&sim.take_events(), &["trunk_landed"]).is_empty());
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
}

#[test]
fn a_plant_a_round_brought_down_is_said_on_the_tick_of_the_hit_by_the_shooter() {
    let mut world = field();
    let oak = plant(&mut world, OAK.species, [0.0, GROUND, 0.0], 0.0);
    world
        .entity_mut(oak)
        .unwrap()
        .set_component(Component::Health(Health::default()));
    // The oak's trunk as a shape of its own, as this test gave it one before a round met any
    // trunk column; the column is met too, at the same place, and the shape wins the tie.
    world
        .entity_mut(oak)
        .unwrap()
        .set_component(Component::Shape(gamecraft_world::Shape {
            kind: ShapeKind::Cylinder,
            size: [2.0 * OAK.radius_m, OAK.length_m, 2.0 * OAK.radius_m],
            solid: true,
            ..gamecraft_world::Shape::default()
        }));
    let gun = gun(&mut world, 1.0, 1.0);
    let mut sim = simulation(world);
    sim.step(5);
    sim.take_events();
    sim.fire(gun, Some(0.0), Some(0.0)).unwrap();
    let mut all = Vec::new();
    let mut at = None;
    for _ in 0..120 {
        sim.step(1);
        all.extend(sim.take_events());
        if at.is_none() {
            at = all.iter().position(|e| e.kind.name() == "hit");
        }
        if at.is_some() {
            break;
        }
    }
    let at = at.expect("the round never hit");
    assert!(
        matches!(all[at].kind, gamecraft_sim::EventKind::Hit { target: Some(t), .. } if t == oak)
    );
    // Said once, in the tick of the hit, after the round's `hit`, by the shooter, falling the
    // way the round was going: away from the gun, towards -z.
    let gamecraft_sim::EventKind::PlantFelled {
        target,
        trunk,
        direction_deg,
        who,
    } = one(&all, "plant_felled")
    else {
        panic!("a plant_felled: {all:?}")
    };
    assert_eq!((target, who), (oak, Some(gun)));
    // The way the round was going: -z, 0 degrees to within the hit's own angle.
    assert!(
        (direction_deg - 360.0).abs() < 0.2 || direction_deg.abs() < 0.2,
        "{direction_deg}"
    );
    let after = all
        .iter()
        .position(|e| matches!(e.kind, gamecraft_sim::EventKind::PlantFelled { .. }))
        .unwrap();
    assert!(after > at, "the felling comes before its hit: {all:?}");
    assert_eq!(all[after].tick, all[at].tick, "{all:?}");
    assert_eq!(felled(&sim, oak).trunk, Some(trunk));
    // Not said again while it falls and lands.
    sim.take_events();
    let mut again = 0;
    for _ in 0..900 {
        sim.step(1);
        again += said(&sim.take_events(), &["plant_felled"]).len();
    }
    assert_eq!(again, 0);
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
}

/// A rifle on a post at `[x, GROUND, range_m]`, firing north along -z from `height` metres up
/// with no spread: 4 g at 800 m/s (1280 J), and `damage_per_joule` the launcher's.
fn rifle(world: &mut World, x: f64, range_m: f64, height: f64, damage_per_joule: f64) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: "rifle".into(),
            position: [x, GROUND, range_m],
            components: vec![Component::Launcher(gamecraft_world::Launcher {
                muzzle_velocity_mps: 800.0,
                mass_kg: 0.004,
                ballistic_coefficient: 400.0,
                dispersion_mrad: 0.0,
                rate_s: 0.1,
                magazine: 10,
                reload_s: 2.0,
                damage_per_joule,
                muzzle_height_m: height,
                max_flight_s: 10.0,
                sound_range_m: 0.0,
                ..gamecraft_world::Launcher::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// A solid wall across the rifle's way, 6 m wide and 3 m high, standing 10 m north of the
/// origin: what a round that passes a plant meets.
fn wall(world: &mut World) -> EntityId {
    common::add_shape(
        world,
        ShapeKind::Box,
        [6.0, 3.0, 0.5],
        [0.0, GROUND, -10.0],
        0.0,
        true,
    )
}

/// The `target` of an event, as a trigger reads it; `None` for an event without one or for the
/// terrain.
fn target_of(event: &gamecraft_sim::Event) -> Option<EntityId> {
    let value = serde_json::to_value(&event.kind).unwrap_or(serde_json::Value::Null);
    value
        .get("target")
        .and_then(serde_json::Value::as_u64)
        .map(EntityId)
}

#[test]
fn a_round_stopped_by_the_trunk_of_a_tree_with_health_takes_its_health_down_and_the_last_one_fells_it()
 {
    const RANGE_M: f64 = 50.0;
    const HEALTH: f64 = 30.0;
    const PER_JOULE: f64 = 0.01;
    let mut world = field();
    // No shape of its own: the tree as the flora draws it.
    let oak = plant(&mut world, OAK.species, [0.0, GROUND, 0.0], 0.0);
    world
        .entity_mut(oak)
        .unwrap()
        .set_component(Component::Health(Health {
            max: HEALTH,
            current: HEALTH,
            ..Health::default()
        }));
    let rifle = rifle(&mut world, 0.0, RANGE_M, 1.5, PER_JOULE);
    let mut sim = simulation(world);
    sim.step(5);
    assert!(sim.take_events().is_empty());
    assert!(
        sim.world()
            .entity(oak)
            .unwrap()
            .plant()
            .unwrap()
            .felled
            .is_none()
    );
    let mut left = HEALTH;
    let mut all: Vec<gamecraft_sim::Event> = Vec::new();
    let mut rounds = 0;
    let (mut cut, mut last_hit) = (None, 0);
    while cut.is_none() {
        rounds += 1;
        assert!(
            rounds <= 6,
            "six rounds did not fell a tree of {HEALTH} health: {all:?}"
        );
        sim.fire(rifle, Some(0.0), Some(0.0))
            .expect("the rifle is ready");
        // The round is in flight for a few ticks: step until it hits something.
        let mut hit_at = None;
        for _ in 0..120 {
            sim.step(1);
            let before = all.len();
            let events = sim.take_events();
            let hit = events
                .iter()
                .position(|e| e.kind.name() == "hit")
                .map(|at| before + at);
            all.extend(events);
            if let Some(at) = hit {
                hit_at = Some(at);
                break;
            }
        }
        let at = hit_at.unwrap_or_else(|| panic!("round {rounds} never hit: {all:?}"));
        last_hit = at;
        // The round stops in the trunk: a hit against the tree, where the trunk column is
        // (its near side, 0.3 m from its axis, at the muzzle's height), in no material and
        // at no depth.
        let gamecraft_sim::EventKind::Hit {
            shooter,
            target,
            point,
            normal,
            energy_j,
            material,
            depth_m,
            ..
        } = all[at].kind.clone()
        else {
            panic!("a hit: {:?}", all[at])
        };
        assert_eq!((shooter, target), (rifle, Some(oak)));
        assert!(material.is_none() && depth_m.is_none(), "{:?}", all[at]);
        let off_axis = (point[0] * point[0] + point[2] * point[2]).sqrt();
        assert!(
            (off_axis - OAK.radius_m).abs() < 1e-6,
            "{point:?} is not on the trunk"
        );
        assert!(point[1] > 1.45 && point[1] < 1.5, "{point:?}");
        // (Over 50 m the round drifts a hair east: the spin of the Earth.)
        assert!(
            normal[0].abs() < 0.01 && normal[1].abs() < 1e-3,
            "{normal:?}"
        );
        assert!((normal[2] - 1.0).abs() < 1e-4, "{normal:?}");
        // By the same rule as any hit: the round's energy times the launcher's per joule off
        // the health.
        let expected = (left - energy_j * PER_JOULE).max(0.0);
        let health = sim.world().entity(oak).unwrap().health().unwrap().current;
        assert!(
            (health - expected).abs() < 1e-9,
            "round {rounds}: {health} against {expected}"
        );
        // The tree falls on the round that reaches zero, and only then: a round that leaves
        // health says nothing.
        cut = all[at + 1..]
            .iter()
            .position(|e| matches!(e.kind, gamecraft_sim::EventKind::PlantFelled { .. }))
            .map(|i| at + 1 + i);
        assert!(
            (cut.is_none() && expected > 0.0) || (cut.is_some() && expected == 0.0),
            "round {rounds}: {health} left, cut {:?}",
            cut.is_some()
        );
        left = expected;
        if cut.is_none() {
            // Nothing fell, and nothing is said while the rifle gets ready again.
            sim.step(8);
            let idle = sim.take_events();
            assert!(
                said(&idle, &["plant_felled", "down"]).is_empty(),
                "{idle:?}"
            );
            all.extend(idle);
            assert!(
                sim.world()
                    .entity(oak)
                    .unwrap()
                    .plant()
                    .unwrap()
                    .felled
                    .is_none()
            );
        }
    }
    // 30 health at about 12.6 a round: the third round reaches zero.
    assert_eq!(rounds, 3, "{all:?}");
    let cut = cut.expect("felled");
    assert_eq!(left, 0.0);
    assert!(sim.world().entity(oak).unwrap().health().unwrap().is_down());
    // The tree falls on the round that reaches zero: the cut is said in the tick of that
    // round's hit, after it, by the shooter; between the two, nothing but what any entity at
    // no health says (`down`).
    assert_eq!(
        all[cut].tick,
        all[last_hit].tick,
        "{:?}",
        &all[last_hit..=cut]
    );
    assert!(
        all[last_hit + 1..cut]
            .iter()
            .all(|e| e.kind.name() == "down"),
        "{:?}",
        &all[last_hit..=cut]
    );
    let gamecraft_sim::EventKind::PlantFelled {
        target,
        trunk,
        direction_deg,
        who,
    } = all[cut].kind.clone()
    else {
        panic!("a plant_felled: {:?}", all[cut])
    };
    assert_eq!((target, who), (oak, Some(rifle)));
    // The way the round was going: -z, which is 0 degrees.
    assert!(
        direction_deg.abs() < 0.2 || (direction_deg - 360.0).abs() < 0.2,
        "{direction_deg}"
    );
    let record = felled(&sim, oak);
    assert_eq!(record.trunk, Some(trunk));
    assert!(record.hinged, "{record:?}");
    // Not said again while it falls; and it lies along the way the rounds went.
    until(&mut sim, |sim| sim.rigid_body(trunk).unwrap().sleeping, 900);
    assert!(
        said(&sim.take_events(), &["plant_felled"]).is_empty(),
        "the cut was said again"
    );
    assert!(
        sim.rigid_body(trunk).unwrap().sleeping,
        "the trunk never lay still"
    );
    assert!(
        top(&sim, trunk, OAK.length_m)[2] < -5.0,
        "the trunk did not fall the way the rounds went"
    );
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
}

#[test]
fn a_round_at_a_pine_without_health_ends_on_its_trunk_and_the_pine_takes_nothing() {
    // Every tree of every example has no `health`, and its trunk is cover all the same
    // (`decisions.md`, 2026-12-21). The pine stops the round and takes nothing: it has no
    // health to take from, it is not felled and nothing is said of it. A shrub with a
    // `health` and no trunk of its own still lets the round through, and keeps its health.
    let fire_at = |pine: bool, bush: bool| {
        let mut world = field();
        let mut pine_id = None;
        if pine {
            pine_id = Some(plant(&mut world, PINE.species, [0.0, GROUND, 0.0], 0.0));
        }
        let mut bush_id = None;
        if bush {
            let it = plant(&mut world, "test-bush", [0.0, GROUND, -5.0], 0.0);
            world
                .entity_mut(it)
                .unwrap()
                .set_component(Component::Health(Health::default()));
            bush_id = Some(it);
        }
        let wall = wall(&mut world);
        let rifle = rifle(&mut world, 0.0, 50.0, 1.5, 1.0);
        let mut sim = simulation(world);
        let events = shoot(&mut sim, rifle, 0.0);
        (sim, pine_id, bush_id, wall, events)
    };
    let (sim, pine, bush, _wall, events) = fire_at(true, true);
    let pine = pine.expect("the pine");
    let (target, point, _) = the_hit(&events);
    assert_eq!(target, Some(pine), "{events:?}");
    // The trunk's near side, a radius short of its axis, at the muzzle's height; in no
    // material and at no depth, as in the ground.
    // (Over 50 m the round drifts a hair east: the spin of the Earth.)
    assert!((off_axis(point) - PINE.radius_m).abs() < 1e-6, "{point:?}");
    assert!(point[1] > 1.45 && point[1] < 1.5, "{point:?}");
    let hit = events
        .iter()
        .find(|e| e.kind.name() == "hit")
        .expect("the hit");
    assert!(
        matches!(
            &hit.kind,
            gamecraft_sim::EventKind::Hit {
                material: None,
                depth_m: None,
                ..
            }
        ),
        "{hit:?}"
    );
    // The pine stands as it stood: no `health`, no felling, nothing said of it.
    let tree = sim.world().entity(pine).unwrap();
    assert!(tree.health().is_none());
    assert!(tree.plant().unwrap().felled.is_none());
    assert!(sim.fellings().is_empty());
    assert!(
        said(&events, &["plant_felled", "down"]).is_empty(),
        "{events:?}"
    );
    // The shrub was passed through and keeps its health.
    let bush = bush.expect("the bush");
    assert!(
        events
            .iter()
            .all(|e| target_of(e).is_none_or(|t| t != bush)),
        "an event names the shrub: {events:?}"
    );
    let shrub = sim.world().entity(bush).unwrap();
    assert_eq!(shrub.health().unwrap().current, 100.0);
    assert!(shrub.plant().unwrap().felled.is_none());
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    // With the pine gone and the shrub still there, the same round ends in the wall behind,
    // where it always did: it was the pine's trunk that stopped it.
    let (sim, _, bush, wall, events) = fire_at(false, true);
    let (target, point, _) = the_hit(&events);
    assert_eq!(target, Some(wall), "{events:?}");
    assert!((point[2] + 9.75).abs() < 1e-6, "{point:?}");
    let shrub = sim.world().entity(bush.expect("the bush")).unwrap();
    assert_eq!(shrub.health().unwrap().current, 100.0);
    assert!(shrub.plant().unwrap().felled.is_none());
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
}

#[test]
fn a_round_through_the_crown_above_a_trunks_top_passes() {
    // The crown is no wall to a round, as it never was: the trunk ends where the crown
    // begins, 10 m up for the pine. A round 9 m up stops in the trunk; one from 16 m up,
    // 6 degrees down, passes over the trunk's top, over the wall behind and into the ground
    // beyond, and names no plant.
    let mut world = field();
    let pine = plant(&mut world, PINE.species, [0.0, GROUND, 0.0], 0.0);
    let low = rifle(&mut world, 0.0, 50.0, 9.0, 1.0);
    let mut sim = simulation(world.clone());
    let events = shoot(&mut sim, low, 0.0);
    let (target, point, _) = the_hit(&events);
    assert_eq!(target, Some(pine), "{events:?}");
    assert!((off_axis(point) - PINE.radius_m).abs() < 1e-6, "{point:?}");
    assert!((point[1] - 9.0).abs() < 0.05, "{point:?}");
    let high = rifle(&mut world, 0.0, 50.0, 16.0, 1.0);
    let mut sim = simulation(world);
    let events = shoot(&mut sim, high, -6.0);
    let (target, point, _) = the_hit(&events);
    assert_eq!(target, None, "the terrain: {events:?}");
    assert!(point[2] < -70.0 && point[2] > -125.0, "{events:?}");
    assert!(
        events
            .iter()
            .all(|e| target_of(e).is_none_or(|t| t != pine)),
        "an event names the pine: {events:?}"
    );
    assert!(
        sim.world()
            .entity(pine)
            .unwrap()
            .plant()
            .unwrap()
            .felled
            .is_none()
    );
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
}

#[test]
fn a_felled_trees_stump_stops_a_round_as_its_shape_as_before() {
    // Felled, the pine is a stump: a solid cylinder as wide as its trunk and 0.35 m high
    // (`stump_height_m`), met as any shape, and no trunk column any more. Its trunk fell
    // west and lies out of the way of rounds that come from the south.
    let mut world = field();
    let pine = plant(&mut world, PINE.species, [0.0, GROUND, 0.0], 0.0);
    let wall = wall(&mut world);
    let low = rifle(&mut world, 0.0, 50.0, 0.2, 1.0);
    let high = rifle(&mut world, 0.0, 50.0, 1.5, 1.0);
    let mut sim = simulation(world);
    let trunk = sim.fell(pine, 90.0).unwrap();
    until(&mut sim, |sim| sim.rigid_body(trunk).unwrap().sleeping, 900);
    assert!(
        sim.rigid_body(trunk).unwrap().sleeping,
        "the trunk never lay"
    );
    sim.take_events();
    assert_eq!(felled(&sim, pine).trunk, Some(trunk));
    assert!(
        (stump_height_m(PINE.radius_m) - 0.35).abs() < 1e-9,
        "the stump of this test"
    );
    // Low: the stump's near side, at the muzzle's height.
    let events = shoot(&mut sim, low, 0.0);
    let (target, point, _) = the_hit(&events);
    assert_eq!(target, Some(pine), "{events:?}");
    assert!((off_axis(point) - PINE.radius_m).abs() < 1e-6, "{point:?}");
    assert!((point[1] - 0.2).abs() < 0.05, "{point:?}");
    // High, through where the trunk column stood: on into the wall behind.
    let events = shoot(&mut sim, high, 0.0);
    let (target, point, _) = the_hit(&events);
    assert_eq!(
        target,
        Some(wall),
        "a felled tree still has its trunk column: {events:?}"
    );
    assert!((point[2] + 9.75).abs() < 1e-6, "{point:?}");
    assert!(
        said(&events, &["plant_felled", "down"]).is_empty(),
        "{events:?}"
    );
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
}

/// Fires the rifle `rifle` along its bore and gives the simulation's events until its round
/// hit something or flew for two seconds.
fn shoot(sim: &mut Sim, rifle: EntityId, pitch_deg: f64) -> Vec<gamecraft_sim::Event> {
    sim.step(5);
    sim.take_events();
    sim.fire(rifle, Some(0.0), Some(pitch_deg)).unwrap();
    let mut events = Vec::new();
    for _ in 0..120 {
        sim.step(1);
        let hit = sim.take_events();
        let found = hit.iter().any(|e| e.kind.name() == "hit");
        events.extend(hit);
        if found {
            break;
        }
    }
    events
}

/// How far `point` is from a tree's axis at the origin, metres: the trunk's radius where a
/// round met its side.
fn off_axis(point: [f64; 3]) -> f64 {
    (point[0] * point[0] + point[2] * point[2]).sqrt()
}

/// The one `hit` of `events`: whom it hit (`None` for the terrain), where, and with what
/// energy, joules.
fn the_hit(events: &[gamecraft_sim::Event]) -> (Option<EntityId>, [f64; 3], f64) {
    let hits: Vec<&gamecraft_sim::Event> =
        events.iter().filter(|e| e.kind.name() == "hit").collect();
    assert_eq!(hits.len(), 1, "{events:?}");
    match &hits[0].kind {
        gamecraft_sim::EventKind::Hit {
            target,
            point,
            energy_j,
            ..
        } => (*target, *point, *energy_j),
        _ => panic!("a hit: {:?}", hits[0]),
    }
}

#[test]
fn the_trunk_a_round_meets_is_the_species_own_by_the_plant_s_growth() {
    // The column is the one `query.raycast` reports with `plants: true` and the one a felling
    // makes a body of: as wide as the species' trunk, by growth, and no wider; above it a
    // round passes as it always did.
    let mut world = field();
    let oak = plant(&mut world, OAK.species, [0.0, GROUND, 0.0], 0.0);
    world
        .entity_mut(oak)
        .unwrap()
        .set_component(Component::Health(Health::default()));
    world.entity_mut(oak).unwrap().plant_mut().unwrap().growth = 0.5;
    let wall = wall(&mut world);
    // Half grown: the trunk is 0.15 m wide and 5 m long. A round 0.1 m off its axis stops in
    // it, on its near side.
    let near = rifle(&mut world, 0.1, 50.0, 1.0, 0.01);
    let mut sim = simulation(world.clone());
    let events = shoot(&mut sim, near, 0.0);
    let (target, point, energy_j) = the_hit(&events);
    assert_eq!(target, Some(oak), "{events:?}");
    let off_axis = (point[0] * point[0] + point[2] * point[2]).sqrt();
    assert!((off_axis - 0.5 * OAK.radius_m).abs() < 1e-6, "{point:?}");
    assert!(
        (sim.world().entity(oak).unwrap().health().unwrap().current - (100.0 - energy_j * 0.01))
            .abs()
            < 1e-9,
        "{events:?}"
    );
    // Beside it, 0.2 m off the axis: through, into the wall.
    let beside = rifle(&mut world, 0.2, 50.0, 1.0, 0.01);
    let mut sim = simulation(world.clone());
    let events = shoot(&mut sim, beside, 0.0);
    assert_eq!(
        the_hit(&events).0,
        Some(wall),
        "a 0.15 m trunk met at 0.2 m: {events:?}"
    );
    assert_eq!(
        sim.world().entity(oak).unwrap().health().unwrap().current,
        100.0
    );
    // Above the trunk (5 m when half grown), a round passes as it always did: a shot through
    // the canopy. From 11 m up, 5.75 m over the trunk's top, it comes down 6 degrees, over
    // the wall (3 m high, 60 m on, at 4.7 m) and into the ground behind.
    let high = rifle(&mut world, 0.0, 50.0, 11.0, 0.01);
    let mut sim = simulation(world);
    let events = shoot(&mut sim, high, -6.0);
    let (target, point, _) = the_hit(&events);
    assert_eq!(target, None, "the terrain: {events:?}");
    assert!(point[2] < -30.0 && point[2] > -70.0, "{events:?}");
    assert!(
        sim.world()
            .entity(oak)
            .unwrap()
            .plant()
            .unwrap()
            .felled
            .is_none()
    );
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
}
