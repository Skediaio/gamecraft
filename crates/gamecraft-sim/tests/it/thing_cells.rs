//! The things of a simulation by cell ([`Sim::things_near`]): what a question of who sees what
//! looks at instead of every thing. Whatever the eye and the reach, the things it gets
//! include every thing of the list ([`Sim::things`]) whose middle lies within the reach, in
//! id order, so the question finds what it found when it measured them all: after a whole
//! take-over, while the ticks move bodies, and after listed take-overs that move things, add
//! and remove them, and make an entity a thing or stop it being one. And a question with a
//! short reach looks at the few things around it.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_math::Rng;
use gamecraft_sim::Sim;
use gamecraft_sim::aim::aim_point;
use gamecraft_sim::perception::{thing_kind, things_visited};
use gamecraft_world::{
    Body, Character, Component, EntityDraft, EntityId, Interactable, Light, Shape, ShapeKind, Tags,
    Terrain, TerrainSource, World, Zone,
};

/// Half the side of the square the things stand in, metres.
const HALF_M: f64 = 900.0;

/// The distance a question measures: from the eye to a thing's middle.
fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    let (dx, dy, dz) = (b[0] - a[0], b[1] - a[1], b[2] - a[2]);
    (dx * dx + dy * dy + dz * dz).sqrt()
}

fn shape() -> Component {
    Component::Shape(Shape {
        kind: ShapeKind::Box,
        size: [1.0, 1.0, 1.0],
        ..Shape::default()
    })
}

/// One component of a kind a looker sees, by `kind` (0 to 3).
fn seen(kind: u64) -> Component {
    match kind {
        0 => shape(),
        1 => Component::Zone(Zone::default()),
        2 => Component::Interactable(Interactable::default()),
        _ => Component::Light(Light::default()),
    }
}

fn add(world: &mut World, name: &str, at: [f64; 3], components: Vec<Component>) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position: at,
            components,
            ..EntityDraft::default()
        })
        .unwrap()
}

fn somewhere(rng: &mut Rng) -> [f64; 3] {
    [
        rng.range(-HALF_M, HALF_M),
        rng.range(0.0, 3.0),
        rng.range(-HALF_M, HALF_M),
    ]
}

/// A generated world on flat ground: `things` things of the four kinds scattered over the
/// square, some of them in a cluster around the origin, a tenth of them entities a looker
/// does not see (tagged only), a few characters, and `bodies` cubes with a body in the air
/// (things that the ticks move). The bodies' ids.
fn generated(seed: u64, things: usize, bodies: usize) -> (World, Vec<EntityId>) {
    let mut world = World::new("thing cells", seed);
    world.terrain = Some(Terrain {
        size_m: 2048.0,
        cell_m: 8.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    let mut rng = Rng::new(seed);
    for i in 0..things {
        let at = if i % 5 == 0 {
            [rng.range(-40.0, 40.0), 0.0, rng.range(-40.0, 40.0)]
        } else {
            somewhere(&mut rng)
        };
        match rng.below(10) {
            0 => add(
                &mut world,
                "sign",
                at,
                vec![Component::Tags(Tags {
                    tags: vec!["sign".into()],
                })],
            ),
            k => add(&mut world, "thing", at, vec![seen(k % 4)]),
        };
    }
    for _ in 0..4 {
        let at = somewhere(&mut rng);
        add(
            &mut world,
            "character",
            [at[0], 0.0, at[2]],
            vec![Component::Character(Character::default())],
        );
    }
    let bodies = (0..bodies)
        .map(|_| {
            let at = somewhere(&mut rng);
            add(
                &mut world,
                "cube",
                [at[0], rng.range(2.0, 20.0), at[2]],
                vec![shape(), Component::Body(Body::of_mass(10.0))],
            )
        })
        .collect();
    (world, bodies)
}

/// The eyes and reaches of `count` questions: eyes over the square and beyond it, reaches from
/// nothing to more than the world, and a few hostile ones.
fn questions(rng: &mut Rng, count: usize) -> Vec<([f64; 3], f64)> {
    let mut out: Vec<([f64; 3], f64)> = (0..count)
        .map(|_| {
            let eye = [
                rng.range(-1.2 * HALF_M, 1.2 * HALF_M),
                rng.range(0.0, 30.0),
                rng.range(-1.2 * HALF_M, 1.2 * HALF_M),
            ];
            let reach = match rng.below(8) {
                0 => 0.0,
                1 => rng.range(0.0, 2.0),
                2 | 3 => rng.range(2.0, 60.0),
                4 | 5 => rng.range(60.0, 400.0),
                6 => rng.range(400.0, 3000.0),
                _ => 1.0e7,
            };
            (eye, reach)
        })
        .collect();
    out.extend([
        ([0.0, 0.0, 0.0], f64::NAN),
        ([0.0, 0.0, 0.0], f64::INFINITY),
        ([0.0, 0.0, 0.0], -5.0),
        ([f64::NAN, 0.0, 0.0], 50.0),
        ([0.0, f64::NAN, 0.0], 50.0),
        ([0.0, 0.0, f64::NEG_INFINITY], 50.0),
        ([1.0e300, 0.0, 0.0], 50.0),
        ([3.0e9, 0.0, 0.0], 50.0),
        // On the edges of cells.
        ([32.0, 0.0, -64.0], 32.0),
        ([-0.0, 0.0, 0.0], 0.0),
    ]);
    out
}

/// For every question: what the cells give is a part of the list, in id order, each once,
/// and holds every thing of the list within the reach; so the things within the reach among
/// them are those among the whole list, in the same order. How many questions.
fn every_thing_within_reach_is_given(sim: &Sim, rng: &mut Rng, count: usize, what: &str) -> usize {
    let list: Vec<EntityId> = sim.things().map(|e| e.id).collect();
    let asked = questions(rng, count);
    for (eye, reach) in &asked {
        let within = |ids: &[EntityId]| -> Vec<EntityId> {
            ids.iter()
                .copied()
                .filter(|id| {
                    let d = distance(*eye, aim_point(sim.world().entity(*id).unwrap()));
                    d.is_finite() && d <= *reach
                })
                .collect()
        };
        let near: Vec<EntityId> = sim.things_near(*eye, *reach).map(|e| e.id).collect();
        assert!(
            near.windows(2).all(|pair| pair[0] < pair[1]),
            "{what}: from {eye:?} within {reach} m: not in id order, each once"
        );
        assert!(
            near.iter().all(|id| list.binary_search(id).is_ok()),
            "{what}: from {eye:?} within {reach} m: something that is not in the list"
        );
        assert_eq!(
            within(&near),
            within(&list),
            "{what}: from {eye:?} within {reach} m: the things within the reach"
        );
    }
    asked.len()
}

/// The list is what a search of the running world gives (as `things.rs` asserts), and the
/// cells of the two simulations hold the same.
fn agree(listed: &Sim, whole: &Sim, what: &str) {
    let searched: Vec<EntityId> = listed
        .world()
        .entities()
        .filter(|e| thing_kind(e).is_some())
        .map(|e| e.id)
        .collect();
    assert_eq!(
        listed.things().map(|e| e.id).collect::<Vec<_>>(),
        searched,
        "{what}: the list"
    );
    assert_eq!(
        listed.things_by_cell(),
        whole.things_by_cell(),
        "{what}: the cells after a listed and after a whole take-over"
    );
}

/// Every thing is in the cells once, where its middle is.
fn the_cells_are_the_list(sim: &Sim, what: &str) {
    let mut held: Vec<EntityId> = Vec::new();
    for (cell, members) in sim.things_by_cell() {
        for id in members {
            held.push(id);
            if let Some([cx, cz]) = cell {
                let [x, _, z] = aim_point(sim.world().entity(id).unwrap());
                let side = gamecraft_sim::index::CELL_M;
                assert_eq!(
                    [(x / side).floor() as i64, (z / side).floor() as i64],
                    [cx, cz],
                    "{what}: entity {id} is not in the cell of its middle"
                );
            }
        }
    }
    held.sort_unstable();
    let list: Vec<EntityId> = sim.things().map(|e| e.id).collect();
    assert_eq!(
        held, list,
        "{what}: the cells hold the list, each thing once"
    );
}

/// After a whole take-over: for a few hundred eyes and reaches, the cells give every thing
/// within the reach, and the cells are the list by place.
#[test]
fn the_cells_give_every_thing_within_the_reach() {
    for seed in [1, 2, 3] {
        let (world, _) = generated(seed, 1_500, 0);
        let sim = Sim::new(world).unwrap();
        the_cells_are_the_list(&sim, "built");
        let mut rng = Rng::new(seed ^ 0xC0FFEE);
        let asked = every_thing_within_reach_is_given(&sim, &mut rng, 300, "built");
        assert_eq!(asked, 310);
    }
}

/// The work: a question with a short reach looks at the things of the cells around it, not at
/// the list; one that covers the world looks at the list, once.
#[test]
fn a_short_reach_looks_at_few_things() {
    let (world, _) = generated(4, 4_000, 0);
    let sim = Sim::new(world).unwrap();
    let list = sim.things().count() as u64;
    assert!(list > 3_000, "{list}");
    // Far from the cluster at the origin: 30 m around the eye touch nine cells at most, of
    // some 3 200 over the square: a dozen things, not thousands.
    let before = things_visited();
    let near = sim.things_near([600.0, 1.7, -600.0], 30.0).count() as u64;
    let visited = things_visited() - before;
    assert_eq!(visited, near);
    assert!(
        visited <= 60,
        "30 m around the eye looked at {visited} of {list}"
    );
    // The whole world: every thing, once.
    let before = things_visited();
    let all = sim.things_near([0.0, 1.7, 0.0], 1.0e7).count() as u64;
    assert_eq!((all, things_visited() - before), (list, list));
}

/// While the ticks move things: cubes thrown across the square fall, slide and cross cells
/// with no take-over in between, and every question still gets every thing within its
/// reach, the thrown ones where they are now.
#[test]
fn things_the_ticks_move_are_found_where_they_are() {
    let (world, bodies) = generated(5, 800, 40);
    let mut sim = Sim::new(world).unwrap();
    let mut rng = Rng::new(55);
    let start: Vec<[f64; 3]> = bodies
        .iter()
        .map(|id| sim.world().entity(*id).unwrap().position)
        .collect();
    for id in &bodies {
        // 10 kg at up to 40 m/s along the ground, and upwards.
        sim.impulse_body(
            *id,
            [
                rng.range(-400.0, 400.0),
                rng.range(0.0, 100.0),
                rng.range(-400.0, 400.0),
            ],
            [0.0; 3],
            None,
        )
        .unwrap();
    }
    let side = gamecraft_sim::index::CELL_M;
    let cell_of = |p: [f64; 3]| [(p[0] / side).floor() as i64, (p[2] / side).floor() as i64];
    let mut crossed = 0;
    for round in 0..6 {
        sim.step(30);
        every_thing_within_reach_is_given(&sim, &mut rng, 60, &format!("after {round} rounds"));
        // Asked right where each cube is now, with a reach that holds only what is close.
        crossed = 0;
        for (id, from) in bodies.iter().zip(&start) {
            let entity = sim.world().entity(*id).unwrap();
            let now = aim_point(entity);
            crossed += usize::from(cell_of(*from) != cell_of(entity.position));
            assert!(
                sim.things_near(now, 0.5).any(|e| e.id == *id),
                "cube {id} is not found where it is after {round} rounds"
            );
        }
    }
    assert!(
        crossed >= 20,
        "the cubes were thrown to cross cells: {crossed} of {} did",
        bodies.len()
    );
    // A take-over of the running world as it is brings the cells to where everything stands:
    // what a simulation that takes it over whole holds.
    let running = sim.world().clone();
    let mut whole = sim.clone();
    sim.replace_world(running.clone()).unwrap();
    whole.replace_world_whole(running).unwrap();
    agree(&sim, &whole, "the running world taken over");
    the_cells_are_the_list(&sim, "the running world taken over");
    every_thing_within_reach_is_given(&sim, &mut rng, 60, "the running world taken over");
}

/// Listed take-overs, each a few random changes, with ticks in between: things moved, removed
/// and added, an entity that becomes a thing (a sign given a zone, a character that stops
/// being one and keeps its shape) and one that stops being a thing (a thing stripped of what
/// is seen, a thing made a character). After each the cells are those of a whole take-over
/// and give every thing within every reach.
#[test]
fn listed_take_overs_keep_the_cells() {
    let (world, bodies) = generated(6, 600, 12);
    let mut listed = Sim::new(world.clone()).unwrap();
    let mut whole = Sim::new(world).unwrap();
    agree(&listed, &whole, "the start");
    let mut rng = Rng::new(66);
    let mut became = 0;
    let mut stopped = 0;
    for round in 0..40 {
        let what = format!("round {round}");
        let mut next = listed.world().clone();
        let ids: Vec<EntityId> = next
            .entities()
            .map(|e| e.id)
            .filter(|id| !bodies.contains(id))
            .collect();
        for _ in 0..1 + rng.below(4) {
            let id = ids[rng.below(ids.len() as u64) as usize];
            let Some(entity) = next.entity(id) else {
                continue;
            };
            let (thing, character) = (thing_kind(entity).is_some(), entity.character().is_some());
            match rng.below(6) {
                // Moved, whatever it is: across the square, or by a step.
                0 | 1 => {
                    let to = if rng.below(2) == 0 {
                        somewhere(&mut rng)
                    } else {
                        let p = entity.position;
                        [
                            p[0] + rng.range(-40.0, 40.0),
                            p[1],
                            p[2] + rng.range(-40.0, 40.0),
                        ]
                    };
                    next.entity_mut(id).unwrap().position = to;
                }
                // Removed.
                2 if !character => {
                    next.remove_entity(id).unwrap();
                }
                // Added.
                3 => {
                    let at = somewhere(&mut rng);
                    add(&mut next, "new", at, vec![seen(rng.below(4))]);
                }
                // What is not a thing becomes one; what is one stops.
                4 if !thing && !character => {
                    next.entity_mut(id)
                        .unwrap()
                        .set_component(seen(1 + rng.below(3)));
                    became += 1;
                }
                4 if thing => {
                    let entity = next.entity_mut(id).unwrap();
                    entity.components.clear();
                    entity.set_component(Component::Tags(Tags {
                        tags: vec!["was".into()],
                    }));
                    stopped += 1;
                }
                // A thing made a character (it keeps what it had), a character with a shape
                // that stops being a character.
                5 if thing => {
                    next.entity_mut(id)
                        .unwrap()
                        .set_component(Component::Character(Character::default()));
                    stopped += 1;
                }
                5 if character => {
                    let entity = next.entity_mut(id).unwrap();
                    entity.components.clear();
                    entity.set_component(shape());
                    became += 1;
                }
                _ => {}
            }
        }
        listed
            .replace_world(next.clone())
            .unwrap_or_else(|e| panic!("{what}: {e}"));
        whole
            .replace_world_whole(next)
            .unwrap_or_else(|e| panic!("{what}, whole: {e}"));
        agree(&listed, &whole, &what);
        the_cells_are_the_list(&listed, &what);
        every_thing_within_reach_is_given(&listed, &mut rng, 30, &what);
        // Ticks in between: the cubes fall, the characters stand.
        listed.step(7);
        whole.step(7);
        every_thing_within_reach_is_given(&listed, &mut rng, 30, &format!("{what}, after ticks"));
    }
    assert!(
        became >= 3 && stopped >= 3,
        "the rounds made {became} entities things and stopped {stopped} being one"
    );
}
