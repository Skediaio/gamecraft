//! What a sync costs once a scene stands: with one character walking in a large world, work in
//! proportion to the characters, not to the entities. Counted with `entity_walks` (the calls of
//! `World::entities`), not by the clock. Skips without a GPU adapter (and fails with
//! `GAMECRAFT_REQUIRE_GPU=1`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_render::{WorldRenderer, headless_gpu};
use gamecraft_world::{
    Character, Component, Container, EntityDraft, EntityId, Item, Launcher, Light, Model, Shape,
    Slot, Water, World, entity_walks,
};
use std::sync::{Mutex, MutexGuard, OnceLock};

static SERIAL: Mutex<()> = Mutex::new(());

fn renderer() -> Option<(MutexGuard<'static, ()>, WorldRenderer)> {
    static GPU: OnceLock<Result<(wgpu::Device, wgpu::Queue), String>> = OnceLock::new();
    let guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    match GPU.get_or_init(|| headless_gpu().map_err(|e| e.to_string())) {
        Ok((device, queue)) => Some((
            guard,
            WorldRenderer::new_for_stills(device.clone(), queue.clone()),
        )),
        Err(e) => {
            if std::env::var("GAMECRAFT_REQUIRE_GPU").as_deref() == Ok("1") {
                panic!("GAMECRAFT_REQUIRE_GPU=1 but there is no GPU: {e}");
            }
            println!("skipping GPU test: {e}");
            None
        }
    }
}

/// `statics` boxes in a grid and one character with a lantern.
fn town(statics: usize) -> (World, EntityId) {
    let mut world = World::new("town", 1);
    for i in 0..statics {
        world
            .add_entity(EntityDraft {
                position: [(i % 100) as f64 * 2.0, 0.0, (i / 100) as f64 * 2.0],
                components: vec![Component::Shape(Shape::default())],
                ..EntityDraft::default()
            })
            .unwrap();
    }
    let walker = world
        .add_entity(EntityDraft {
            name: "Walker".into(),
            position: [-20.0, 0.0, 0.0],
            components: vec![
                Component::Character(Character::default()),
                Component::Light(Light::default()),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    (world, walker)
}

#[test]
fn a_walking_character_costs_a_sync_no_walk_of_the_world() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    for statics in [60, 3_000] {
        let (mut world, walker) = town(statics);
        let _ = r.sync(&world, None);
        let built = r.rebuild_count();
        for step in 1..=5 {
            world.entity_mut(walker).unwrap().position = [-20.0 + f64::from(step), 0.0, 1.0];
            let before = entity_walks();
            let _ = r.sync(&world, None);
            assert_eq!(
                entity_walks() - before,
                0,
                "{statics} statics, step {step}: a sync walked the world"
            );
        }
        assert_eq!(r.rebuild_count(), built, "walking rebuilds nothing");
        // An unchanged world is as cheap.
        let before = entity_walks();
        let _ = r.sync(&world, None);
        assert_eq!(entity_walks() - before, 0);
    }
}

#[test]
fn stowed_items_add_no_walk_of_the_world_and_no_rebuild() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    // A large world in which many items sit in slots: the scene is made of the world without
    // them, and that must stay as cheap as a world without stowed items.
    let (mut world, walker) = town(3_000);
    let crate_id = world
        .add_entity(EntityDraft {
            name: "Crate".into(),
            position: [-30.0, 0.0, 0.0],
            components: vec![Component::Container(Container {
                slots: vec![Slot::named("in")],
                ..Container::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    for i in 0..500 {
        let item = world
            .add_entity(EntityDraft {
                position: [-40.0 - f64::from(i), 0.0, 5.0],
                components: vec![
                    Component::Item(Item::default()),
                    Component::Shape(Shape::default()),
                ],
                ..EntityDraft::default()
            })
            .unwrap();
        world.stow(item, crate_id, "in").unwrap();
    }
    assert_eq!(world.stowed_ids().len(), 500);
    let _ = r.sync(&world, None);
    let built = r.rebuild_count();
    for step in 1..=5 {
        world.entity_mut(walker).unwrap().position = [-20.0 + f64::from(step), 0.0, 1.0];
        let before = entity_walks();
        let _ = r.sync(&world, None);
        assert_eq!(
            entity_walks() - before,
            0,
            "step {step}: a sync with stowed items walked the world"
        );
    }
    assert_eq!(r.rebuild_count(), built, "walking rebuilds nothing");
}

#[test]
fn a_character_holding_an_item_adds_no_walk_of_the_world_and_no_rebuild() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    // A rifleman with weapon slots walks among 3000 statics with a rifle in its hands and a
    // pistol in its holster: its held item is found through its container, by id.
    let (mut world, _) = town(3_000);
    let slot = |name: &str, key: u8| Slot {
        weapon_key: Some(key),
        ..Slot::named(name)
    };
    let rifleman = world
        .add_entity(EntityDraft {
            name: "Rifleman".into(),
            position: [-20.0, 0.0, 0.0],
            components: vec![
                Component::Character(Character::default()),
                Component::Model(Model::of("models/body.glb")),
                Component::Container(Container {
                    held: Some("primary".into()),
                    slots: vec![slot("primary", 1), slot("sidearm", 3)],
                    ..Container::default()
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    for (asset, into) in [
        ("models/rifle.glb", "primary"),
        ("models/pistol.glb", "sidearm"),
    ] {
        let item = world
            .add_entity(EntityDraft {
                components: vec![
                    Component::Item(Item::default()),
                    Component::Launcher(Launcher::default()),
                    Component::Model(Model::of(asset)),
                ],
                ..EntityDraft::default()
            })
            .unwrap();
        world.stow(item, rifleman, into).unwrap();
    }
    let _ = r.sync(&world, None);
    let built = r.rebuild_count();
    for step in 1..=5 {
        world.entity_mut(rifleman).unwrap().position = [-20.0 + f64::from(step), 0.0, 1.0];
        let before = entity_walks();
        let _ = r.sync(&world, None);
        assert_eq!(
            entity_walks() - before,
            0,
            "step {step}: a sync with a held item walked the world"
        );
    }
    assert_eq!(r.rebuild_count(), built, "walking rebuilds nothing");
    // A switch is noticed: the pistol in the hands is another model, built once.
    world
        .entity_mut(rifleman)
        .unwrap()
        .container_mut()
        .unwrap()
        .held = Some("sidearm".into());
    let _ = r.sync(&world, None);
    assert_eq!(r.rebuild_count(), built + 1, "the switch rebuilds once");
}

#[test]
fn what_changes_is_still_noticed() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    let (mut world, walker) = town(40);
    let _ = r.sync(&world, None);
    let built = r.rebuild_count();
    // A box recoloured is other geometry.
    let first = world.entities().next().unwrap().id;
    world
        .entity_mut(first)
        .unwrap()
        .set_component(Component::Shape(Shape {
            color: [0.9, 0.1, 0.1],
            ..Shape::default()
        }));
    let _ = r.sync(&world, None);
    assert_eq!(r.rebuild_count(), built + 1);
    // A pond added, then taken out: reported while it is two (the second is not drawn).
    let pond = |at: f64| EntityDraft {
        position: [at, 0.0, 0.0],
        components: vec![Component::Water(Water::default())],
        ..EntityDraft::default()
    };
    let _ = world.add_entity(pond(0.0)).unwrap();
    let second = world.add_entity(pond(50.0)).unwrap();
    let problems = r.sync(&world, None);
    assert!(
        problems.iter().any(|p| p.contains("not drawn")),
        "{problems:?}"
    );
    world.remove_entity(second).unwrap();
    let problems = r.sync(&world, None);
    assert!(
        !problems.iter().any(|p| p.contains("not drawn")),
        "{problems:?}"
    );
    // The lantern's light follows the character and goes with it.
    world.entity_mut(walker).unwrap().position = [3.0, 0.0, 3.0];
    let _ = r.sync(&world, None);
    world.remove_entity(walker).unwrap();
    let _ = r.sync(&world, None);
    // Closing the world lets go of it; the next sync starts afresh and builds the scene.
    let built = r.rebuild_count();
    r.release_world();
    let _ = r.sync(&world, None);
    assert_eq!(r.rebuild_count(), built + 1);
}
