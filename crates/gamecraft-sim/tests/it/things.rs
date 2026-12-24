//! The things a looker sees besides the characters ([`Sim::things`]): the entities with a
//! shape, a zone, an interactable or a light and no `character` component
//! ([`gamecraft_sim::perception::thing_kind`]), in id order. A list of the simulation, made
//! when the world is taken over as its bodies are: what a question of who sees what reads
//! without walking the world, the same as a search gives after a whole take-over and after
//! every change.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{add_character, add_shape, flat_world};
use gamecraft_sim::Sim;
use gamecraft_sim::perception::thing_kind;
use gamecraft_world::{
    Character, Component, Container, EntityDraft, EntityId, Interactable, Item, Light, Prefab,
    PrefabChild, Road, Shape, ShapeKind, Slot, Spawn, Tags, Water, World, Zone,
};

/// A world with everything a looker can see and what it leaves out: a character; a solid
/// wall; a shape that blocks nothing (a marker); a round zone; a switch; a lamp; a sign that
/// is only tagged; an entity without a component; a statue that is a character with a shape (a
/// character); a road; a pond; an instance of a crate whose lid is a shape; a torch, an item
/// with a shape; and the chest it goes into.
struct Everything {
    world: World,
    character: EntityId,
    wall: EntityId,
    marker: EntityId,
    zone: EntityId,
    switch: EntityId,
    lamp: EntityId,
    sign: EntityId,
    bare: EntityId,
    statue: EntityId,
    road: EntityId,
    pond: EntityId,
    instance: EntityId,
    lid: EntityId,
    torch: EntityId,
    chest: EntityId,
}

/// Adds an entity of its own with these components.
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

fn everything() -> Everything {
    let mut world = flat_world(0.0);
    let character = add_character(&mut world, [0.0, 0.0, 0.0]);
    let wall = add_shape(
        &mut world,
        ShapeKind::Box,
        [4.0, 3.0, 1.0],
        [0.0, 0.0, -6.0],
        0.0,
        true,
    );
    let marker = add_shape(
        &mut world,
        ShapeKind::Sphere,
        [1.0; 3],
        [3.0, 0.5, 0.0],
        0.0,
        false,
    );
    let zone = add(
        &mut world,
        "zone",
        [10.0, 0.0, 0.0],
        vec![Component::Zone(Zone {
            radius_m: 3.0,
            ..Zone::default()
        })],
    );
    let switch = add(
        &mut world,
        "switch",
        [0.0, 0.0, 0.5],
        vec![Component::Interactable(Interactable::default())],
    );
    let lamp = add(
        &mut world,
        "lamp",
        [20.0, 3.0, 0.0],
        vec![Component::Light(Light::default())],
    );
    let sign = add(
        &mut world,
        "sign",
        [30.0, 0.0, 0.0],
        vec![Component::Tags(Tags {
            tags: vec!["sign".into()],
        })],
    );
    let bare = add(&mut world, "bare", [40.0, 0.0, 0.0], Vec::new());
    let statue = add(
        &mut world,
        "statue",
        [-10.0, 0.0, 0.0],
        vec![
            Component::Character(Character::default()),
            Component::Shape(Shape {
                kind: ShapeKind::Box,
                size: [1.0, 2.0, 1.0],
                ..Shape::default()
            }),
        ],
    );
    let road = add(
        &mut world,
        "road",
        [0.0, 0.0, 8.0],
        vec![Component::Road(Road::new(vec![[-5.0, 0.0], [5.0, 0.0]]))],
    );
    let pond = add(
        &mut world,
        "pond",
        [30.0, 0.0, 30.0],
        vec![Component::Water(Water {
            level_m: 0.3,
            outline: vec![[-5.0, -5.0], [5.0, -5.0], [5.0, 5.0], [-5.0, 5.0]],
            flow: [0.0; 2],
            visibility_m: gamecraft_world::limits::WATER_VISIBILITY_DEFAULT_M,
            river: None,
        })],
    );
    world
        .put_prefab(Prefab {
            id: "crate".into(),
            name: "Crate".into(),
            components: Vec::new(),
            children: vec![PrefabChild {
                name: "lid".into(),
                offset: [0.0, 1.0, 0.0],
                rotation_y_deg: 0.0,
                prefab: None,
                components: vec![Component::Shape(Shape {
                    visible: true,
                    kind: ShapeKind::Box,
                    size: [1.0, 0.1, 1.0],
                    color: [0.5; 3],
                    solid: true,
                    ..Shape::default()
                })],
            }],
        })
        .unwrap();
    let placed = world
        .spawn_prefab(
            "crate",
            Spawn {
                position: [20.0, 0.0, 20.0],
                ..Spawn::default()
            },
        )
        .unwrap();
    let instance = placed.id;
    let lid = placed.children[0];
    let torch = add(
        &mut world,
        "torch",
        [-20.0, 0.0, 0.0],
        vec![
            Component::Shape(Shape {
                kind: ShapeKind::Cylinder,
                size: [0.1, 0.4, 0.1],
                ..Shape::default()
            }),
            Component::Item(Item::default()),
        ],
    );
    let chest = add(
        &mut world,
        "chest",
        [-30.0, 0.0, 0.0],
        vec![Component::Container(Container {
            slots: vec![Slot::named("in")],
            ..Container::default()
        })],
    );
    world.validate().unwrap();
    Everything {
        world,
        character,
        wall,
        marker,
        zone,
        switch,
        lamp,
        sign,
        bare,
        statue,
        road,
        pond,
        instance,
        lid,
        torch,
        chest,
    }
}

/// What a search of the running world gives: the entities [`thing_kind`] names, in id order.
fn searched(sim: &Sim) -> Vec<EntityId> {
    sim.world()
        .entities()
        .filter(|e| thing_kind(e).is_some())
        .map(|e| e.id)
        .collect()
}

/// What the simulation lists.
fn listed(sim: &Sim) -> Vec<EntityId> {
    sim.things().map(|e| e.id).collect()
}

/// The things of two simulations agree with each other and with a search of the world.
fn agree(listed_sim: &Sim, whole: &Sim, what: &str) {
    assert_eq!(listed(listed_sim), listed(whole), "{what}: the things");
    assert_eq!(
        listed(listed_sim),
        searched(listed_sim),
        "{what}: the things are not what a search gives"
    );
}

/// Both take `next` over (the one as the change it is, the other whole), and the things
/// follow.
fn both(listed_sim: &mut Sim, whole: &mut Sim, change: impl FnOnce(&mut World), what: &str) {
    let mut next = listed_sim.world().clone();
    change(&mut next);
    listed_sim
        .replace_world(next.clone())
        .unwrap_or_else(|e| panic!("{what}: {e}"));
    whole
        .replace_world_whole(next)
        .unwrap_or_else(|e| panic!("{what}, whole: {e}"));
    agree(listed_sim, whole, what);
    listed_sim.step(3);
    whole.step(3);
    agree(listed_sim, whole, &format!("{what}, after ticks"));
}

/// The list is what a search of the world gives, with every kind once and nothing else, and
/// reading it walks the world never.
#[test]
fn the_things_are_what_a_search_gives_and_reading_them_walks_nothing() {
    let mut w = everything();
    w.world.stow(w.torch, w.chest, "in").unwrap();
    let sim = Sim::new(w.world).unwrap();
    assert_eq!(
        listed(&sim),
        vec![w.wall, w.marker, w.zone, w.switch, w.lamp, w.lid, w.torch],
        "the things in id order: a stowed item among them (a question asks the world \
         whether it is stowed), and none of the character, the sign, the bare entity, the \
         statue, the road, the pond, the instance or the chest"
    );
    assert_eq!(listed(&sim), searched(&sim));
    let kinds: Vec<(&str, &str)> = sim
        .things()
        .map(|e| (e.name.as_str(), thing_kind(e).unwrap_or("none")))
        .collect();
    assert_eq!(
        kinds,
        vec![
            ("box", "shape"),
            ("sphere", "shape"),
            ("zone", "zone"),
            ("switch", "interactable"),
            ("lamp", "light"),
            ("lid", "shape"),
            ("torch", "shape"),
        ]
    );
    let before = gamecraft_world::entity_walks();
    let count = sim.things().count();
    let walked = gamecraft_world::entity_walks() - before;
    assert_eq!(
        walked, 0,
        "reading the things walked the world {walked} times"
    );
    assert_eq!(count, 7);
    // An empty world has none.
    let empty = Sim::new(flat_world(0.0)).unwrap();
    assert_eq!(listed(&empty), Vec::<EntityId>::new());
}

/// The things follow what a change does to the entities it touched, and a change taken over
/// whole gives the same list.
#[test]
fn the_things_follow_the_changes_of_the_world() {
    let e = everything();
    let mut listed_sim = Sim::new(e.world.clone()).unwrap();
    let mut whole = Sim::new(e.world.clone()).unwrap();
    agree(&listed_sim, &whole, "the start");

    both(
        &mut listed_sim,
        &mut whole,
        |w| {
            w.entity_mut(e.wall).unwrap().position = [1.0, 0.0, -4.0];
        },
        "a wall moved",
    );
    let mut added = EntityId(0);
    both(
        &mut listed_sim,
        &mut whole,
        |w| {
            added = add_shape(
                w,
                ShapeKind::Cylinder,
                [2.0; 3],
                [0.5, 0.0, -2.0],
                0.0,
                true,
            );
        },
        "a shape added",
    );
    assert!(listed(&listed_sim).contains(&added));
    both(
        &mut listed_sim,
        &mut whole,
        |w| {
            w.remove_entity(e.zone).unwrap();
        },
        "a zone removed",
    );
    assert!(!listed(&listed_sim).contains(&e.zone));
    // An entity that was nothing to see becomes a thing when it gets a shape.
    both(
        &mut listed_sim,
        &mut whole,
        |w| {
            w.entity_mut(e.sign)
                .unwrap()
                .set_component(Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [1.0, 1.0, 0.1],
                    ..Shape::default()
                }));
        },
        "a sign that became a shape",
    );
    assert!(listed(&listed_sim).contains(&e.sign));
    // A character with a shape is no thing; without its character it is one.
    both(
        &mut listed_sim,
        &mut whole,
        |w| {
            w.entity_mut(e.statue)
                .unwrap()
                .remove_component("character");
        },
        "the statue is no character any more",
    );
    assert!(listed(&listed_sim).contains(&e.statue));
    both(
        &mut listed_sim,
        &mut whole,
        |w| {
            w.entity_mut(e.marker)
                .unwrap()
                .set_component(Component::Character(Character::default()));
        },
        "the marker became a character",
    );
    assert!(!listed(&listed_sim).contains(&e.marker));
    // A lamp without its light, a road with a zone, an entity with everything at once.
    both(
        &mut listed_sim,
        &mut whole,
        |w| {
            w.entity_mut(e.lamp).unwrap().remove_component("light");
        },
        "the lamp lost its light",
    );
    assert!(!listed(&listed_sim).contains(&e.lamp));
    both(
        &mut listed_sim,
        &mut whole,
        |w| {
            w.entity_mut(e.road)
                .unwrap()
                .set_component(Component::Zone(Zone::default()));
        },
        "a road with a zone",
    );
    assert!(listed(&listed_sim).contains(&e.road));
    assert_eq!(
        listed_sim.world().entity(e.road).and_then(thing_kind),
        Some("zone")
    );
    // Stowed and taken out again: the list keeps the item either way.
    both(
        &mut listed_sim,
        &mut whole,
        |w| {
            w.stow(e.torch, e.chest, "in").unwrap();
        },
        "the torch stowed",
    );
    assert!(listed(&listed_sim).contains(&e.torch));
    assert!(listed_sim.world().is_stowed(e.torch));
    both(
        &mut listed_sim,
        &mut whole,
        |w| {
            assert!(w.unstow(e.torch));
        },
        "the torch taken out",
    );
    assert!(listed(&listed_sim).contains(&e.torch));
    assert!(!listed_sim.world().is_stowed(e.torch));
    // The instance goes, and its lid with it; what is not an entity.
    both(
        &mut listed_sim,
        &mut whole,
        |w| {
            w.remove_entity(e.instance).unwrap();
        },
        "the instance removed",
    );
    assert!(!listed(&listed_sim).contains(&e.lid));
    both(
        &mut listed_sim,
        &mut whole,
        |w| {
            w.name = "renamed".into();
        },
        "the world renamed",
    );
    // The same world taken over whole again: the same list.
    whole.replace_world_whole(whole.world().clone()).unwrap();
    agree(&listed_sim, &whole, "the same world, whole");
    // What was never a thing, or stopped being one, is not.
    for left_out in [
        e.character,
        e.bare,
        e.pond,
        e.instance,
        e.chest,
        e.marker,
        e.lamp,
        e.zone,
        e.lid,
    ] {
        assert!(
            !listed(&listed_sim).contains(&left_out),
            "{left_out} is no thing"
        );
    }
    // In id order: the wall (2), the switch (5), the sign (7), the statue (9), the road
    // (10), the torch (14) and the shape added last (16).
    assert_eq!(
        listed(&listed_sim),
        vec![e.wall, e.switch, e.sign, e.statue, e.road, e.torch, added]
    );
}
