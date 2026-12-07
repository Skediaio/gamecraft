//! Vaulting over a wall and climbing onto a block (`docs/design/vault.md`): what a press
//! finds along the facing, the ticks a move takes, where it lands, what is refused, that
//! nothing fires on the way, that the same input gives the same hash, that a world without
//! vaulting keeps its hash, and that a jump while crouched or prone stands the character up.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{add_character, add_shape, flat_world, pos, settle};
use gamecraft_sim::stance::EYE_CLEARANCE_M;
use gamecraft_sim::vault::{MAX_HEIGHT_M, REACH_M, ROOM_BEYOND_M};
use gamecraft_sim::{DT, Event, EventKind, Input, Sim, Stance, VaultKind};
use gamecraft_world::{Character, Component, EntityDraft, EntityId, Launcher, ShapeKind, World};

const TOL: f64 = 1e-9;

/// A standing character at `position` facing north, settled on the ground, with a launcher.
fn armed(world: &mut World, position: [f64; 3]) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: "soldier".to_string(),
            position,
            components: vec![
                Component::Character(Character::default()),
                Component::Launcher(Launcher {
                    muzzle_velocity_mps: 800.0,
                    mass_kg: 0.0109,
                    ballistic_coefficient: 200.0,
                    dispersion_mrad: 1.0,
                    rate_s: 0.1,
                    magazine: 30,
                    reload_s: 2.0,
                    damage_per_joule: 0.05,
                    muzzle_height_m: 1.5,
                    max_flight_s: 60.0,
                    sound_range_m: 400.0,
                    diameter_mm: None,
                    penetrator: 1.0,
                    tissue_depth_m: None,
                    parts: None,
                    ejects: None,
                    drops: None,
                    sound_db: None,
                    fragmentation: None,
                    sound_event: None,
                    sight_height_m: None,
                    zero_m: None,

                    ..Launcher::default()
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// A solid box of `size` (x, y, z) standing on the ground with its centre at (`x`, `z`).
fn block(world: &mut World, x: f64, z: f64, size: [f64; 3]) -> EntityId {
    block_on(world, 0.0, x, z, size)
}

/// A solid box of `size` (x, y, z) standing with its base at `base` and its centre at
/// (`x`, `z`).
fn block_on(world: &mut World, base: f64, x: f64, z: f64, size: [f64; 3]) -> EntityId {
    add_shape(world, ShapeKind::Box, size, [x, base, z], 0.0, true)
}

/// A character with a health of 100 at `position`.
fn add_character_with_health(world: &mut World, position: [f64; 3]) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: "target".to_string(),
            position,
            components: vec![
                Component::Character(Character::default()),
                Component::Health(gamecraft_world::Health::default()),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// Whether two points are within `tolerance` of each other on every axis.
fn near(a: [f64; 3], b: [f64; 3], tolerance: f64) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() <= tolerance)
}

fn press() -> Input {
    Input {
        vault: true,
        ..Input::default()
    }
}

/// Steps one tick at a time until `ready` holds, at most `max` ticks; the ticks it took.
fn until(sim: &mut Sim, max: u32, mut ready: impl FnMut(&mut Sim) -> bool) -> u32 {
    for n in 0..max {
        if ready(sim) {
            return n;
        }
        sim.step(1);
    }
    assert!(ready(sim), "not ready after {max} ticks");
    max
}

fn vaults(events: &[Event]) -> Vec<(u64, EntityId, EntityId, VaultKind, f64)> {
    events
        .iter()
        .filter_map(|e| match e.kind {
            EventKind::Vault {
                who,
                target,
                kind,
                height_m,
            } => Some((e.tick, who, target, kind, height_m)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_one_metre_wall_with_room_beyond_is_vaulted_over_in_the_expected_ticks() {
    let mut world = flat_world(0.0);
    // A wall 1 m high and 0.2 m thick, its near face 0.6 m ahead of the character.
    let wall = block(&mut world, 0.0, -0.7, [4.0, 1.0, 0.2]);
    let a = add_character(&mut world, [0.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    assert_eq!(sim.vault(a), None);
    sim.set_input(a, press()).unwrap();
    assert!(
        sim.input(a).unwrap().vault,
        "stored until the tick tries it"
    );
    sim.step(1);
    let events = sim.take_events();
    assert_eq!(
        vaults(&events),
        vec![(2, a, wall, VaultKind::Over, 1.0)],
        "{events:?}"
    );
    assert_eq!(events[0].kind.name(), "vault");
    assert_eq!(events[0].kind.who(), Some(a));
    assert_eq!(events[0].kind.target(), Some(wall));
    assert!(!sim.input(a).unwrap().vault, "the press is spent");
    let vault = sim.vault(a).unwrap();
    assert_eq!(vault.kind, VaultKind::Over);
    assert_eq!((vault.ticks, vault.done), (61, 1), "1.0 m takes 1.01 s");
    assert!(near(vault.from, [0.0, 0.0, 0.0], TOL));
    // The take-off: the feet rise while the body goes as far as the near side.
    let takeoff = vault.point_at(vault.takeoff_ticks).unwrap();
    assert!(
        (takeoff[1] - vault.peak_y).abs() < TOL && takeoff[2] >= -0.3 - TOL,
        "{takeoff:?}"
    );
    // Half way the body is over the wall, its feet above its top, off the ground.
    until(&mut sim, 40, |s| s.vault(a).unwrap().done == 31);
    let p = pos(&sim, a);
    assert!(!sim.body(a).unwrap().grounded);
    assert!(p[2] < -0.5 && p[2] > -0.9, "over the wall: {p:?}");
    assert!(p[1] >= 1.0 + TOL, "the feet clear the top: {p:?}");
    // While it lasts a second press does nothing: it is dropped, not kept for the landing.
    sim.set_input(a, press()).unwrap();
    sim.step(1);
    assert!(vaults(&sim.take_events()).is_empty());
    assert!(!sim.input(a).unwrap().vault, "spent on its tick");
    assert_eq!(sim.vault(a).unwrap().ticks, 61);
    // It lands whole on the ground beyond: a circle's radius behind the far face, after
    // exactly the ticks the move takes.
    until(&mut sim, 40, |s| s.vault(a).is_none());
    assert_eq!(
        sim.tick(),
        1 + 61,
        "the move's 61 ticks, the press tick included"
    );
    assert!(
        near(pos(&sim, a), [0.0, 0.0, -1.4], TOL),
        "{:?}",
        pos(&sim, a)
    );
    assert!(sim.body(a).unwrap().grounded);
    assert!(sim.take_events().is_empty(), "one event per vault");
    // And it walks on from there.
    sim.set_input(
        a,
        Input {
            forward: 1.0,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(30);
    assert!(pos(&sim, a)[2] < -1.4 - 0.5);
}

#[test]
fn a_block_with_a_walkable_top_and_a_wall_behind_is_climbed_onto() {
    let mut world = flat_world(0.0);
    // A block 1 m high and 2 m deep, its near face 0.6 m ahead, and a 3 m wall right behind
    // it: no room beyond.
    let crate_top = block(&mut world, 0.0, -1.6, [4.0, 1.0, 2.0]);
    block(&mut world, 0.0, -3.2, [4.0, 3.0, 0.2]);
    let a = add_character(&mut world, [0.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    sim.set_input(a, press()).unwrap();
    sim.step(1);
    assert_eq!(
        vaults(&sim.take_events()),
        vec![(2, a, crate_top, VaultKind::Onto, 1.0)]
    );
    let vault = sim.vault(a).unwrap();
    assert_eq!(vault.ticks, 61);
    assert!(
        near(vault.to, [0.0, 1.0, -0.7], TOL),
        "a circle's radius and a clearance in: {:?}",
        vault.to
    );
    // Over the block's top the feet come down onto it, not through it, and never below it.
    let landed = until(&mut sim, 70, |s| s.vault(a).is_none());
    assert_eq!(landed, 61 - 1, "the move's 61 ticks after the press tick");
    assert!(
        near(pos(&sim, a), [0.0, 1.0, -0.7], TOL),
        "{:?}",
        pos(&sim, a)
    );
    assert!(sim.body(a).unwrap().grounded, "standing on the block");
    // Standing on it: the ground is the block's top, and it stays there.
    sim.step(30);
    assert!(near(pos(&sim, a), [0.0, 1.0, -0.7], TOL));
}

#[test]
fn a_wall_too_high_is_refused_and_nothing_moves() {
    for height in [MAX_HEIGHT_M + 0.01, 2.0] {
        let mut world = flat_world(0.0);
        block(&mut world, 0.0, -0.7, [4.0, height, 0.2]);
        let a = add_character(&mut world, [0.0, 0.0, 0.0]);
        let mut sim = Sim::new(world).unwrap();
        settle(&mut sim);
        let before = (pos(&sim, a), sim.state_hash());
        sim.set_input(a, press()).unwrap();
        sim.step(90);
        assert_eq!(sim.vault(a), None, "{height} m is too high");
        assert_eq!(pos(&sim, a), before.0, "nothing moves");
        assert!(vaults(&sim.take_events()).is_empty());
    }
}

#[test]
fn a_higher_wall_in_front_of_a_low_one_is_refused_too() {
    let mut world = flat_world(0.0);
    // A 2 m wall 0.5 m ahead, and a 1 m wall just beyond it.
    block(&mut world, 0.0, -0.9, [4.0, 2.0, 0.2]);
    block(&mut world, 0.0, -1.5, [4.0, 1.0, 0.2]);
    let a = add_character(&mut world, [0.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    sim.set_input(a, press()).unwrap();
    sim.step(5);
    assert_eq!(
        sim.vault(a),
        None,
        "the way to the low wall is through the high one"
    );
    assert!(vaults(&sim.take_events()).is_empty());
}

#[test]
fn a_wall_out_of_reach_is_refused() {
    let mut world = flat_world(0.0);
    // The near face 1.2 m ahead of the character: 0.9 m ahead of its circle, more than a
    // reach.
    block(&mut world, 0.0, -1.3, [4.0, 1.0, 0.2]);
    let a = add_character(&mut world, [0.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    sim.set_input(a, press()).unwrap();
    sim.step(3);
    assert!(vaults(&sim.take_events()).is_empty());
    // A hand's width nearer (1.0 m ahead: 0.7 m ahead of the circle), it is found.
    let mut world = flat_world(0.0);
    block(&mut world, 0.0, -1.1, [4.0, 1.0, 0.2]);
    let a = add_character(&mut world, [0.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    sim.set_input(a, press()).unwrap();
    sim.step(1);
    assert_eq!(vaults(&sim.take_events()).len(), 1);
}

#[test]
fn the_obstacle_is_looked_for_along_the_facing_not_the_side() {
    let mut world = flat_world(0.0);
    // A wall to the east (the character's right), none ahead.
    block(&mut world, 0.7, 0.0, [0.2, 1.0, 4.0]);
    let a = add_character(&mut world, [0.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    sim.set_input(a, press()).unwrap();
    sim.step(3);
    assert!(vaults(&sim.take_events()).is_empty());
    // Turned east (the input's facing counts on the tick of the press), it is found.
    let mut world = flat_world(0.0);
    block(&mut world, 0.7, 0.0, [0.2, 1.0, 4.0]);
    let a = add_character(&mut world, [0.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    sim.set_input(
        a,
        Input {
            yaw_deg: 270.0,
            ..press()
        },
    )
    .unwrap();
    sim.step(1);
    let found = vaults(&sim.take_events());
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].3, VaultKind::Over);
    assert_eq!(sim.vault(a).unwrap().along[0], 1.0, "east");
    assert!(near(sim.vault(a).unwrap().to, [1.4, 0.0, 0.0], TOL));
}

#[test]
fn prone_is_refused_and_in_the_air_too() {
    let mut world = flat_world(0.0);
    block(&mut world, 0.0, -0.7, [4.0, 1.0, 0.2]);
    let a = add_character(&mut world, [0.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    // In the air, after a jump away from the wall (a jump towards it takes the wall): refused.
    sim.set_input(
        a,
        Input {
            jump: true,
            yaw_deg: 180.0,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(1);
    sim.set_input(a, Input::default()).unwrap();
    assert!(!sim.body(a).unwrap().grounded);
    assert!(vaults(&sim.take_events()).is_empty());
    sim.set_input(a, press()).unwrap();
    sim.step(1);
    assert!(vaults(&sim.take_events()).is_empty(), "in the air: refused");
    assert_eq!(sim.vault(a), None);
    until(&mut sim, 120, |s| s.body(a).unwrap().grounded);
    // Prone (lying down facing away from the wall: a body lies down only as far as its head
    // has room, and the wall is too near to lie facing it): refused until the body is out of
    // the prone stance, turned to the wall or not.
    sim.set_input(
        a,
        Input {
            stance: Stance::Prone,
            stance_height: Stance::Prone.default_height(),
            yaw_deg: 180.0,
            ..Input::default()
        },
    )
    .unwrap();
    until(&mut sim, 240, |s| {
        s.posture(a).unwrap().upright == Stance::Prone.upright_at(Stance::Prone.default_height())
    });
    sim.set_input(
        a,
        Input {
            stance: Stance::Prone,
            stance_height: Stance::Prone.default_height(),
            yaw_deg: 180.0,
            ..press()
        },
    )
    .unwrap();
    sim.step(1);
    assert!(
        vaults(&sim.take_events()).is_empty(),
        "prone, facing away: nothing ahead"
    );
    // Turned to the wall (the body lies where it is): prone refuses all the same.
    sim.set_input(a, press()).unwrap();
    sim.step(3);
    assert!(vaults(&sim.take_events()).is_empty(), "prone: refused");
    assert_eq!(sim.vault(a), None);
    assert_eq!(sim.posture(a).unwrap().stance(), Stance::Prone);
}

#[test]
fn a_crouched_character_stands_up_as_it_vaults() {
    let mut world = flat_world(0.0);
    block(&mut world, 0.0, -0.7, [4.0, 1.0, 0.2]);
    let a = add_character(&mut world, [0.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    let crouch = Input {
        stance: Stance::Crouch,
        stance_height: Stance::Crouch.default_height(),
        ..Input::default()
    };
    sim.set_input(a, crouch.clone()).unwrap();
    until(&mut sim, 60, |s| {
        s.posture(a).unwrap().upright == Stance::Crouch.upright_at(Stance::Crouch.default_height())
    });
    assert_eq!(sim.posture(a).unwrap().stance(), Stance::Crouch);
    sim.set_input(
        a,
        Input {
            vault: true,
            ..crouch.clone()
        },
    )
    .unwrap();
    sim.step(1);
    assert_eq!(vaults(&sim.take_events()).len(), 1, "a crouch may vault");
    // The body rises while it goes, whatever stance it is asked for, and is standing well
    // before it lands.
    until(&mut sim, 40, |s| s.posture(a).unwrap().upright == 1.0);
    assert!(sim.vault(a).is_some(), "still on its way");
    until(&mut sim, 40, |s| s.vault(a).is_none());
    assert!(near(pos(&sim, a), [0.0, 0.0, -1.4], TOL));
    // Asked for a crouch all along, it crouches again after it lands.
    assert_eq!(sim.input(a).unwrap().stance, Stance::Crouch);
    until(&mut sim, 60, |s| {
        s.posture(a).unwrap().stance() == Stance::Crouch
    });
}

#[test]
fn nothing_fires_on_a_vault() {
    let mut world = flat_world(0.0);
    block(&mut world, 0.0, -0.7, [4.0, 1.0, 0.2]);
    let a = armed(&mut world, [0.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    sim.set_input(
        a,
        Input {
            fire: true,
            aiming: true,
            ..press()
        },
    )
    .unwrap();
    let before = sim.magazine(a).unwrap().left;
    sim.step(60);
    assert_eq!(sim.vault(a).unwrap().done, 60, "the press tick and 59 more");
    assert!(
        sim.take_fired().is_empty(),
        "no shot, no pull, while it vaults"
    );
    assert!(sim.projectiles().is_empty());
    assert_eq!(sim.magazine(a).unwrap().left, before);
    assert!(sim.input(a).unwrap().fire, "the trigger is held all along");
    // It fires again on the tick it lands, feet on the ground.
    let mut fired = Vec::new();
    until(&mut sim, 30, |s| {
        fired = s.take_fired();
        !fired.is_empty()
    });
    assert_eq!(sim.magazine(a).unwrap().left, before - 1);
}

#[test]
fn a_character_down_mid_vault_ends_its_move_where_it_stands() {
    let mut world = flat_world(0.0);
    block(&mut world, 0.0, -0.7, [4.0, 1.0, 0.2]);
    let a = add_character_with_health(&mut world, [0.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    sim.set_input(a, press()).unwrap();
    sim.step(1);
    assert_eq!(vaults(&sim.take_events()).len(), 1);
    sim.step(20);
    assert_eq!(sim.vault(a).unwrap().done, 21, "at the top of its take-off");
    let top = pos(&sim, a);
    // The game master's hand uses its health: it is down, and the move ends where it stands.
    let mut changed = sim.world().clone();
    if let Some(entity) = changed.entity_mut(a)
        && let Some(Component::Health(health)) = entity
            .components
            .iter_mut()
            .find(|c| matches!(c, Component::Health(_)))
    {
        health.current = 0.0;
    }
    sim.replace_world(changed).unwrap();
    sim.step(1);
    assert_eq!(sim.vault(a), None, "no vault for a body that is down");
    assert!(!sim.body(a).unwrap().grounded, "it falls from where it was");
    assert!(
        (pos(&sim, a)[1] - top[1]).abs() < 0.1,
        "{:?} from {top:?}",
        pos(&sim, a)
    );
    until(&mut sim, 120, |s| s.body(a).unwrap().grounded);
    let p = pos(&sim, a);
    assert!(
        (p[1] - 0.0).abs() < TOL && p[2] > -0.6,
        "on the ground before the wall: {p:?}"
    );
    assert!(sim.take_events().is_empty());
}

#[test]
fn the_same_input_twice_gives_the_same_hash_every_tick() {
    let run = |press_on: Option<usize>| -> Vec<u64> {
        let mut world = flat_world(0.0);
        block(&mut world, 0.0, -0.7, [4.0, 1.0, 0.2]);
        let a = add_character(&mut world, [0.0, 0.0, 0.0]);
        let mut sim = Sim::new(world).unwrap();
        settle(&mut sim);
        let mut hashes = Vec::new();
        for i in 0..120 {
            let input = if press_on == Some(i) {
                press()
            } else {
                Input::default()
            };
            sim.set_input(a, input).unwrap();
            sim.step(1);
            hashes.push(sim.state_hash());
        }
        hashes
    };
    let first = run(Some(4));
    let again = run(Some(4));
    assert_eq!(
        first, again,
        "the same history, the same hash at every tick"
    );
    // Without the press the hashes part where the vault began.
    let plain = run(None);
    assert_eq!(
        &first[..4],
        &plain[..4],
        "nothing happened before the press"
    );
    assert_ne!(first[4], plain[4], "the vault in progress is hashed");
    assert_ne!(first[119], plain[119], "and it ended somewhere else");
    // After it lands the position differs, so they never meet again here.
    assert_ne!(first[119], plain[119]);
}

#[test]
fn a_world_without_vaulting_keeps_its_hash() {
    let mut world = flat_world(0.0);
    block(&mut world, 0.0, -0.7, [4.0, 2.0, 0.2]);
    let a = add_character(&mut world, [0.0, 0.0, 0.0]);
    let mut plain = Sim::new(world.clone()).unwrap();
    let mut refused = Sim::new(world).unwrap();
    settle(&mut plain);
    settle(&mut refused);
    for tick in 0..90u32 {
        if tick == 5 {
            // A refused press (a 2 m wall) leaves no trace in the hash.
            refused.set_input(a, press()).unwrap();
            plain.set_input(a, Input::default()).unwrap();
        }
        plain.step(1);
        refused.step(1);
        assert_eq!(
            plain.state_hash(),
            refused.state_hash(),
            "tick {}",
            tick + 2
        );
    }
}

#[test]
fn a_vault_never_passes_through_a_wall_behind_the_obstacle() {
    let mut world = flat_world(0.0);
    // A 0.5 m wall, and 0.4 m behind it a 3 m wall: no standing room, and the block is too
    // thin to stand on with a whole circle, so its middle is taken.
    let low = block(&mut world, 0.0, -0.6, [4.0, 0.5, 0.2]);
    block(&mut world, 0.0, -1.2, [4.0, 3.0, 0.2]);
    let a = add_character(&mut world, [0.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    sim.set_input(a, press()).unwrap();
    sim.step(1);
    let found = vaults(&sim.take_events());
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!((found[0].2, found[0].3), (low, VaultKind::Onto));
    let vault = sim.vault(a).unwrap();
    assert!(
        near(vault.to, [0.0, 0.5, -0.6], TOL),
        "the middle of the thin wall's top: {:?}",
        vault.to
    );
    assert_eq!(vault.ticks, 42, "0.5 m: 0.69 s");
}

#[test]
fn a_drop_beyond_the_obstacle_is_no_room_but_a_low_one_is() {
    // A 1 m wall on the edge of a terrace 2 m up: the ground beyond is 2 m down, more than
    // the room it looks for, so there is no room beyond and the wall's top is climbed onto.
    let mut world = flat_world(0.0);
    block_on(&mut world, 0.0, 0.0, -0.2, [8.0, 2.0, 1.2]);
    block_on(&mut world, 2.0, 0.0, -0.7, [4.0, 1.0, 0.2]);
    let a = add_character(&mut world, [0.0, 2.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    assert!(
        near(pos(&sim, a), [0.0, 2.0, 0.0], TOL),
        "on the terrace: {:?}",
        pos(&sim, a)
    );
    sim.set_input(a, press()).unwrap();
    sim.step(1);
    let found = vaults(&sim.take_events());
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].3, VaultKind::Onto, "no room 2 m down");
    assert!(
        near(sim.vault(a).unwrap().to, [0.0, 3.0, -0.7], TOL),
        "{:?}",
        sim.vault(a).unwrap().to
    );
    // The same wall on a terrace 1 m up: the drop is within the room, and it goes over.
    let mut world = flat_world(0.0);
    block_on(&mut world, 0.0, 0.0, -0.2, [8.0, 1.0, 1.2]);
    block_on(&mut world, 1.0, 0.0, -0.7, [4.0, 1.0, 0.2]);
    let a = add_character(&mut world, [0.0, 1.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    sim.set_input(a, press()).unwrap();
    sim.step(1);
    let found = vaults(&sim.take_events());
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].3, VaultKind::Over);
    assert!(
        near(sim.vault(a).unwrap().to, [0.0, 0.0, -1.4], TOL),
        "{:?}",
        sim.vault(a).unwrap().to
    );
    until(&mut sim, 70, |s| s.vault(a).is_none());
    assert!(
        near(pos(&sim, a), [0.0, 0.0, -1.4], TOL),
        "down on the ground beyond"
    );
}

#[test]
fn jump_while_crouched_or_prone_stands_up_instead() {
    for stance in [Stance::Crouch, Stance::Prone] {
        let mut world = flat_world(0.0);
        let a = add_character(&mut world, [0.0, 0.0, 0.0]);
        let mut sim = Sim::new(world).unwrap();
        settle(&mut sim);
        let asked = Input {
            stance,
            stance_height: stance.default_height(),
            ..Input::default()
        };
        sim.set_input(a, asked.clone()).unwrap();
        until(&mut sim, 240, |s| {
            s.posture(a).unwrap().upright == stance.upright_at(stance.default_height())
        });
        sim.set_input(
            a,
            Input {
                jump: true,
                ..asked.clone()
            },
        )
        .unwrap();
        sim.step(1);
        let body = *sim.body(a).unwrap();
        assert!(
            body.grounded && body.velocity[1] == 0.0,
            "{stance:?}: no jump"
        );
        let stored = sim.input(a).unwrap().clone();
        assert_eq!(
            (stored.stance, stored.stance_height),
            (Stance::Stand, 1.0),
            "{stance:?}: the stance asked for is standing tall, as `stance: \"stand\"` asks"
        );
        assert!(stored.jump, "the jump is left as it was asked");
        // It rises at its own pace, and Space held on jumps once the body stands.
        let rise = until(&mut sim, 240, |s| !s.body(a).unwrap().grounded);
        assert!(
            rise > 3,
            "{stance:?}: it straightens up first ({rise} ticks)"
        );
        sim.set_input(a, Input::default()).unwrap();
        until(&mut sim, 240, |s| {
            let b = s.body(a).unwrap();
            b.grounded && s.posture(a).unwrap().upright == 1.0
        });
        // A tap while standing: a jump at once.
        sim.set_input(
            a,
            Input {
                jump: true,
                ..Input::default()
            },
        )
        .unwrap();
        sim.step(1);
        assert!(
            !sim.body(a).unwrap().grounded,
            "{stance:?}: a press while standing jumps"
        );
    }
}

#[test]
fn a_lean_into_a_wall_stops_short_of_it() {
    let mut world = flat_world(0.0);
    // A wall 0.3 m to the character's right (east), so its circle touches it.
    add_shape(
        &mut world,
        ShapeKind::Box,
        [2.0, 2.5, 4.0],
        [1.3, 0.0, 0.0],
        0.0,
        true,
    );
    let a = add_character(&mut world, [0.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    sim.set_input(
        a,
        Input {
            lean: 1.0,
            ..Input::default()
        },
    )
    .unwrap();
    let mut closest = f64::MAX;
    for _ in 0..120 {
        sim.step(1);
        let eye = sim.eye(a).unwrap();
        closest = closest.min(0.3 - eye[0]);
        assert!(
            eye[0] <= 0.3 - EYE_CLEARANCE_M + TOL,
            "the eye keeps its margin: {eye:?}"
        );
    }
    let posture = *sim.posture(a).unwrap();
    assert!(
        posture.lean > 0.3 && posture.lean <= 0.6,
        "it leans, and stops: {}",
        posture.lean
    );
    assert!(closest >= EYE_CLEARANCE_M - TOL, "{closest}");
    assert!(
        closest < EYE_CLEARANCE_M + 0.02,
        "within a lean's step of the wall: {closest}"
    );
    assert_eq!(pos(&sim, a), [0.0, 0.0, 0.0], "the feet stay");
    // Away from the wall the same lean is the whole of it.
    let mut open = flat_world(0.0);
    let b = add_character(&mut open, [0.0, 0.0, 0.0]);
    let mut sim_open = Sim::new(open).unwrap();
    settle(&mut sim_open);
    sim_open
        .set_input(
            b,
            Input {
                lean: 1.0,
                ..Input::default()
            },
        )
        .unwrap();
    sim_open.step(120);
    assert_eq!(sim_open.posture(b).unwrap().lean, 1.0);
    assert_eq!(sim_open.eye(b).unwrap(), [0.35, 1.65, 0.0]);
}

#[test]
fn a_rise_stops_where_the_leaning_head_would_enter_a_shelf() {
    let mut world = flat_world(0.0);
    // A shelf from 0.38 to 0.98 m east of the character, 1.1 to 1.2 m up: outside its
    // circle, above a crouched leaning eye (0.9 m), below a standing one (1.65 m).
    add_shape(
        &mut world,
        ShapeKind::Box,
        [0.6, 0.1, 2.0],
        [0.68, 1.1, 0.0],
        0.0,
        true,
    );
    let a = add_character(&mut world, [0.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    let crouched = Input {
        stance: Stance::Crouch,
        stance_height: Stance::Crouch.default_height(),
        lean: 1.0,
        ..Input::default()
    };
    sim.set_input(a, crouched).unwrap();
    until(&mut sim, 120, |s| {
        s.posture(a).unwrap().upright == Stance::Crouch.upright_at(Stance::Crouch.default_height())
            && s.posture(a).unwrap().lean == 1.0
    });
    let eye = sim.eye(a).unwrap();
    assert!(
        (eye[0] - 0.35).abs() < TOL,
        "the lean is whole under the shelf: {eye:?}"
    );
    // Stand up: the head stops under the shelf, a margin below it.
    sim.set_input(
        a,
        Input {
            stance: Stance::Stand,
            lean: 1.0,
            ..Input::default()
        },
    )
    .unwrap();
    for _ in 0..120 {
        sim.step(1);
        let eye = sim.eye(a).unwrap();
        assert!(eye[1] <= 1.1 - EYE_CLEARANCE_M + TOL, "{eye:?}");
    }
    let upright = sim.posture(a).unwrap().upright;
    assert!(
        upright > 0.55 && upright < 0.6,
        "risen as far as the shelf allows: {upright}"
    );
    // Let go of the lean and it stands tall.
    sim.set_input(a, Input::default()).unwrap();
    until(&mut sim, 120, |s| s.posture(a).unwrap().upright == 1.0);
}

#[test]
fn a_low_crate_beyond_the_wall_is_no_wall_and_is_landed_on() {
    let mut world = flat_world(0.0);
    // A 1 m wall, and 0.5 m beyond it a crate 0.3 m high: the nearest free place is behind
    // the crate.
    block(&mut world, 0.0, -0.7, [4.0, 1.0, 0.2]);
    block(&mut world, 0.0, -1.5, [4.0, 0.3, 0.4]);
    let a = add_character(&mut world, [0.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    sim.set_input(a, press()).unwrap();
    sim.step(1);
    assert_eq!(vaults(&sim.take_events())[0].3, VaultKind::Over);
    // The crate is a step (its top 0.3 m is within a step), so it is no wall on the way on
    // at the obstacle's top: the landing is the usual place, on the crate.
    assert!(
        near(sim.vault(a).unwrap().to, [0.0, 0.3, -1.4], TOL),
        "{:?}",
        sim.vault(a).unwrap().to
    );
    until(&mut sim, 70, |s| s.vault(a).is_none());
    assert!(near(pos(&sim, a), [0.0, 0.3, -1.4], TOL));
}

#[test]
fn the_numbers_are_the_designs() {
    let radius = Character::default().radius_m;
    assert!(ROOM_BEYOND_M > radius + 0.5);
    assert!(REACH_M > radius);
    assert_eq!(gamecraft_sim::vault::MIN_TIME_S, 0.6);
    assert_eq!(gamecraft_sim::vault::MAX_TIME_S, 1.2);
    let _ = DT;
}
