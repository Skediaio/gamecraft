//! Recoil, the sway of the sight line, the breath let go, a fractional cyclic rate, a
//! reload of a plain launcher, a jump that asks for a vault, and a behaviour that selects its
//! fire mode (`docs/design/ballistics.md`, *Recoil*, *The sway of the sight line*, *Hold
//! breath*, *A reload*; `docs/design/vault.md`; `docs/design/ai.md`, *The fire mode by
//! range*).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{add_character, add_shape, flat_world, pos, settle, walk};
use gamecraft_math::Portable;
use gamecraft_sim::combat::aim_direction;
use gamecraft_sim::weapon::{BREATH_LIMIT_S, BREATH_PAUSE_S, BREATH_RECOVER_S, BREATH_STEADY};
use gamecraft_sim::{DT, EventKind, Input, Sim, Stance, VaultKind, weapon::kick_of};
use gamecraft_world::{
    Behaviour, BehaviourMode, Character, Component, EntityDraft, EntityId, FireMode, Health,
    Launcher, Recoil, Select, ShapeKind, Sway, Vault, World,
};

const TOL: f64 = 1e-9;

/// A rifle without spread or zero: every round leaves exactly along the look, the kick and
/// the sway, so a direction can be checked in a closed form.
fn gun(recoil: Option<Recoil>) -> Launcher {
    Launcher {
        muzzle_velocity_mps: 800.0,
        mass_kg: 0.0109,
        ballistic_coefficient: 200.0,
        dispersion_mrad: 0.0,
        rate_s: 0.1,
        magazine: 1000,
        reload_s: 2.0,
        damage_per_joule: 0.05,
        muzzle_height_m: 1.5,
        max_flight_s: 60.0,
        sound_range_m: 0.0,
        recoil: recoil.map(Box::new),
        ..Launcher::default()
    }
}

/// A standing character at the origin facing north with `character` and `launcher`.
fn armed(world: &mut World, character: Character, launcher: Launcher) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: "shooter".to_string(),
            position: [0.0, 0.0, 0.0],
            components: vec![
                Component::Character(character),
                Component::Health(Health::default()),
                Component::Launcher(launcher),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// A solid box of `size` (x, y, z) standing on the ground with its centre at (`x`, `z`).
fn block(world: &mut World, x: f64, z: f64, size: [f64; 3]) -> EntityId {
    add_shape(world, ShapeKind::Box, size, [x, 0.0, z], 0.0, true)
}

/// A character whose sight line does not wander: a rifle fixed in a rest, for the checks in
/// a closed form.
fn at_rest() -> Character {
    Character {
        sway: Some(Sway {
            stand_mrad: 0.0,
            crouch_mrad: 0.0,
            prone_mrad: 0.0,
            ..Sway::default()
        }),
        ..Character::default()
    }
}

/// Milliradians as degrees, as the simulation turns a look.
fn turn_deg(mrad: f64) -> f64 {
    (mrad * 1e-3).to_degrees()
}

/// A velocity as a unit vector.
fn unit(v: [f64; 3]) -> [f64; 3] {
    let n = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    [v[0] / n, v[1] / n, v[2] / n]
}

fn fire(on: bool) -> Input {
    Input {
        fire: on,
        ..Input::default()
    }
}

/// The round of a command shot, by the id `Sim::fire` gave it.
fn round_of(sim: &Sim, round: u64) -> &gamecraft_sim::Projectile {
    sim.projectiles()
        .iter()
        .rev()
        .find(|p| p.id == round)
        .unwrap()
}

/// `jump` held.
fn jump() -> Input {
    Input {
        jump: true,
        ..Input::default()
    }
}

#[test]
fn a_bursts_rounds_climb_by_the_closed_form_of_the_stacking_kicks_and_come_back() {
    // A kick of exactly 2 mrad a shot, back over 0.25 s, a shot every 0.1 s: the shot before
    // a round leaves 0.6 of its kick (six of the fifteen ticks of the recovery gone), the one
    // before that 0.2, the rest nothing.
    let recoil = Recoil {
        up_min_mrad: 2.0,
        up_max_mrad: 2.0,
        side_mrad: 0.0,
        recovery_s: 0.25,
    };
    let burst = |through: u32| {
        let mut world = flat_world(0.0);
        let a = armed(&mut world, at_rest(), gun(Some(recoil)));
        let mut sim = Sim::new(world).unwrap();
        settle(&mut sim);
        assert_eq!(sim.kick(a), None, "nothing kicked anything yet");
        sim.set_input(a, fire(true)).unwrap();
        // The kick before each tick of a second, and the rounds that left in it.
        let mut kicks = Vec::new();
        let mut pitches = Vec::new();
        let mut last = 0;
        for _ in 0..60 {
            kicks.push(sim.kick(a).map_or(0.0, |kick| kick.up_mrad));
            sim.step(1);
            for round in sim.projectiles() {
                if round.id > last {
                    last = round.id;
                    pitches.push(unit(round.velocity)[1].pasin().to_degrees());
                }
            }
        }
        sim.set_input(a, fire(false)).unwrap();
        sim.step(through);
        (sim, a, kicks, pitches)
    };
    let (_, _, kicks, pitches) = burst(0);
    assert_eq!(pitches.len(), 10, "a shot every 6 ticks for a second");
    // The kicks stack. A shot adds its kick to what is left, and the whole comes back over
    // the recovery from there: the shot after it reads 0.6 of the stacked kick (six of the
    // fifteen ticks gone), so K(n) = 0.6 K(n-1) + 2 climbs to 5 and what a shot reads to
    // 3 mrad, 1.5 kicks: `after` is the kick stacked by shot n, `seen` what shot n read.
    let mut after = Vec::new();
    let mut seen = Vec::new();
    for n in 0..pitches.len() {
        let left = match n {
            0 => 0.0,
            _ => 0.6 * after[n - 1],
        };
        seen.push(left);
        after.push(left + 2.0);
    }
    for (n, pitch_deg) in pitches.iter().enumerate() {
        let expected = seen[n];
        // Read before the tick of the shot: five of its six ticks of recovery gone.
        let before = match n {
            0 => 0.0,
            _ => after[n - 1] * (2.0 / 3.0),
        };
        let kick = kicks[6 * n];
        assert!(
            (kick - before).abs() < TOL,
            "shot {n}: kick {kick}, not {before}"
        );
        // The round has flown the rest of its tick when it is read: the drop of that, the
        // same for every round, is the only thing off the kicked aim.
        assert!(
            (pitch_deg - pitches[0] - turn_deg(expected)).abs() < 1e-4,
            "shot {n} leaves {pitch_deg} degrees, the first {}",
            pitches[0]
        );
    }
    // Exactly along the kicked aim, before anything flew: a command shot between two ticks,
    // when the kick of a shot six ticks back is what the next shot would read.
    let mut world = flat_world(0.0);
    let a = armed(&mut world, at_rest(), gun(Some(recoil)));
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    sim.set_input(a, fire(true)).unwrap();
    sim.step(1);
    sim.set_input(a, fire(false)).unwrap();
    sim.step(6);
    let kick = sim.kick(a).unwrap().up_mrad;
    assert!((kick - 2.0 * (1.0 - 6.0 * DT / 0.25)).abs() < TOL, "{kick}");
    let round = sim.fire(a, Some(0.0), Some(0.0)).unwrap().unwrap();
    let direction = unit(round_of(&sim, round).velocity);
    let expected = aim_direction(0.0, turn_deg(kick));
    assert!(
        direction
            .iter()
            .zip(expected)
            .all(|(x, y)| (x - y).abs() < 1e-12),
        "{direction:?} is not {expected:?}"
    );
    // The command shot kicked again: the kick is nothing 0.25 s later, and a round then
    // leaves along the look again.
    sim.step(15);
    assert_eq!(sim.kick(a), None, "back within recovery_s of the last shot");
    let round = sim.fire(a, Some(0.0), Some(0.0)).unwrap().unwrap();
    let again = unit(round_of(&sim, round).velocity);
    assert_eq!(again, [0.0, 0.0, -1.0]);
    // The same burst, the same hash: the kick is in it, and the same seed draws the same.
    let (first, a_first, kicks_first, _) = burst(0);
    let (second, _, kicks_second, _) = burst(0);
    assert_eq!(first.state_hash(), second.state_hash());
    assert_eq!(first.kick(a_first), second.kick(a_first));
    assert_eq!(kicks_first, kicks_second);
    assert_ne!(kicks_first[6], 0.0);
    let mut plain = flat_world(0.0);
    let b = armed(&mut plain, at_rest(), gun(None));
    let mut without = Sim::new(plain).unwrap();
    settle(&mut without);
    without.set_input(b, fire(true)).unwrap();
    without.step(60);
    assert_ne!(
        without.state_hash(),
        first.state_hash(),
        "a burst without recoil is another burst"
    );
}

#[test]
fn the_kick_is_drawn_in_its_bounds_from_a_stream_of_its_shooter_and_shot() {
    let recoil = Recoil {
        up_min_mrad: 1.0,
        up_max_mrad: 2.0,
        side_mrad: 0.6,
        recovery_s: 0.25,
    };
    let first = kick_of(11, EntityId(1), 0, &recoil);
    assert_eq!(first, kick_of(11, EntityId(1), 0, &recoil));
    assert_ne!(first, kick_of(11, EntityId(2), 0, &recoil));
    assert_ne!(first, kick_of(11, EntityId(1), 1, &recoil));
    assert_ne!(first, kick_of(12, EntityId(1), 0, &recoil));
    for shooter in 1..=4u64 {
        for number in 0..200u64 {
            let [up, side] = kick_of(11, EntityId(shooter), number, &recoil);
            assert!((1.0..=2.0).contains(&up), "up {up}");
            assert!(side.abs() <= 0.6, "side {side}");
        }
    }
    // In the simulation: the same shots of the same world kick the same sideways, and the
    // shooter's hash holds them.
    let sides = |seed: u64| {
        let mut world = flat_world(0.0);
        world.seed = seed;
        let a = armed(
            &mut world,
            at_rest(),
            gun(Some(Recoil {
                up_min_mrad: 0.0,
                up_max_mrad: 0.0,
                side_mrad: 0.6,
                recovery_s: 0.25,
            })),
        );
        let mut sim = Sim::new(world).unwrap();
        settle(&mut sim);
        let mut sides = Vec::new();
        for _ in 0..20 {
            sim.set_input(a, fire(true)).unwrap();
            sim.step(1);
            sim.set_input(a, fire(false)).unwrap();
            let kick = sim.kick(a).unwrap();
            assert!(kick.up_mrad == 0.0, "no kick up declared");
            assert!(
                kick.side_mrad.abs() <= 0.6,
                "within the radius: {}",
                kick.side_mrad
            );
            sides.push(kick.side_mrad);
            sim.step(15);
            assert_eq!(sim.kick(a), None);
        }
        (sides, sim.state_hash())
    };
    let (first, hash) = sides(7);
    let (again, same) = sides(7);
    assert_eq!(first, again);
    assert_eq!(hash, same);
    assert!(first.iter().any(|s| *s > 0.0) && first.iter().any(|s| *s < 0.0));
    assert_ne!(hash, sides(8).1, "another world draws another kick");
}

#[test]
fn a_round_leaves_along_the_swayed_sight_line_of_its_tick() {
    let mut world = flat_world(0.0);
    let a = armed(
        &mut world,
        Character {
            sway: Some(Sway {
                stand_mrad: 3.0,
                crouch_mrad: 0.0,
                ..Sway::default()
            }),
            ..Character::default()
        },
        gun(None),
    );
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    let mut moved: f64 = 0.0;
    for wait in [0u32, 7, 13, 29, 41, 6] {
        sim.step(wait);
        // A command shot between two ticks leaves along the swayed sight line of that tick,
        // before anything flies.
        let [pitch, yaw] = sim.sway_mrad(a);
        moved = moved.max(pitch.abs() + yaw.abs());
        let round = sim.fire(a, Some(0.0), Some(0.0)).unwrap().unwrap();
        let direction = unit(round_of(&sim, round).velocity);
        let expected = aim_direction(turn_deg(yaw), turn_deg(pitch));
        assert!(
            direction
                .iter()
                .zip(expected)
                .all(|(x, y)| (x - y).abs() < 1e-12),
            "the round {:?} is not along the swayed sight line {expected:?} ({pitch}, {yaw} mrad)",
            direction
        );
    }
    assert!(
        moved > 0.5,
        "the sway was {moved} mrad at most: the check was empty"
    );
    // The window's sample between two ticks is the same function of the time.
    let at = sim.sway_at(a, sim.tick() as f64 * DT);
    assert_eq!(at, sim.sway_mrad(a));
    // Crouched it sways by the crouched number: a block that gives none there sways nothing.
    sim.set_input(
        a,
        Input {
            stance: Stance::Crouch,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(60);
    assert_eq!(sim.sway_mrad(a), [0.0, 0.0]);
    sim.step(6);
    let round = sim.fire(a, Some(0.0), Some(0.0)).unwrap().unwrap();
    assert_eq!(unit(round_of(&sim, round).velocity), [0.0, 0.0, -1.0]);
}

#[test]
fn the_sway_is_greater_after_a_run_and_wears_off_over_fade_s() {
    let mut world = flat_world(0.0);
    let a = armed(
        &mut world,
        Character {
            sway: Some(Sway {
                after_run: 2.5,
                fade_s: 1.0,
                ..Sway::default()
            }),
            ..Character::default()
        },
        gun(None),
    );
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    let amplitude = |sim: &Sim| sim.sway_amplitude_mrad(a);
    assert_eq!(sim.after_run(a), 0.0);
    assert!(
        (amplitude(&sim) - 2.0).abs() < TOL,
        "the engine's standing sway"
    );
    // A walk is no run.
    sim.set_input(a, walk(0.0)).unwrap();
    sim.step(90);
    assert_eq!(sim.after_run(a), 0.0, "a walk leaves no mark");
    // Running builds the share up over `fade_s`, at most to a whole run.
    sim.set_input(
        a,
        Input {
            run: true,
            ..walk(0.0)
        },
    )
    .unwrap();
    sim.step(30);
    let half = sim.after_run(a);
    assert!(
        (0.45..=0.55).contains(&half),
        "about half after half a second of running: {half}"
    );
    sim.step(210);
    assert!((sim.after_run(a) - 1.0).abs() < TOL, "a whole run at most");
    assert!((amplitude(&sim) - 5.0).abs() < TOL, "2 mrad times 2.5");
    // Stopped, it wears off by the same rate; the sway follows.
    sim.set_input(a, Input::default()).unwrap();
    let mut before = sim.after_run(a);
    assert!(before > 0.0);
    for _ in 0..90 {
        sim.step(1);
        let now = sim.after_run(a);
        assert!(now <= before + 1e-12, "it only wears off");
        assert!((amplitude(&sim) - 2.0 * (1.0 + 1.5 * now)).abs() < TOL);
        before = now;
    }
    assert_eq!(before, 0.0, "nothing left after `fade_s` and a little");
    assert!((amplitude(&sim) - 2.0).abs() < TOL);
    // A character whose block gives no run sways as it did.
    let mut world = flat_world(0.0);
    let b = armed(
        &mut world,
        Character {
            sway: Some(Sway {
                after_run: 1.0,
                ..Sway::default()
            }),
            ..Character::default()
        },
        gun(None),
    );
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    sim.set_input(
        b,
        Input {
            run: true,
            ..walk(0.0)
        },
    )
    .unwrap();
    sim.step(120);
    assert!(
        (sim.sway_amplitude_mrad(b) - 2.0).abs() < TOL,
        "a factor of 1 adds nothing"
    );
}

#[test]
fn a_cyclic_rate_keeps_the_fraction_of_a_tick() {
    for rpm in [650.0, 800.0, 950.0] {
        let rate_s = 60.0 / rpm;
        let mut world = flat_world(0.0);
        let a = armed(
            &mut world,
            Character::default(),
            Launcher {
                rate_s,
                ..gun(None)
            },
        );
        let mut sim = Sim::new(world).unwrap();
        settle(&mut sim);
        sim.set_input(a, fire(true)).unwrap();
        let mut gaps = Vec::new();
        let mut last_shot = None;
        for tick in 0..600 {
            sim.step(1);
            let shots = sim.take_fired();
            if shots.iter().any(|s| s.entity == a && s.fired.fires()) {
                if let Some(at) = last_shot {
                    gaps.push(tick - at);
                }
                last_shot = Some(tick);
            }
        }
        let shots = sim.magazine(a).unwrap().shots;
        assert!(
            (shots as f64 - (1.0 + 600.0 * DT / rate_s)).abs() <= 1.0,
            "{rpm} rounds a minute: {shots} shots in 10 s"
        );
        // Whole ticks, the stated interval rounded down or up, but the mean is the stated rate.
        let mean_ticks = rate_s / DT;
        assert!(
            gaps.iter().all(|g| {
                f64::from(*g) >= (mean_ticks - 0.01).floor()
                    && f64::from(*g) <= (mean_ticks + 0.01).ceil()
            }),
            "{rpm} rpm: {mean_ticks} ticks a shot, got {gaps:?}"
        );
        let mean_s = 600.0 * DT / (shots - 1) as f64;
        assert!(
            (mean_s - rate_s).abs() < rate_s * 0.02,
            "{rpm} rpm: a shot every {mean_s} s"
        );
    }
}

#[test]
fn a_press_of_reload_refills_a_plain_launcher_with_rounds_left_and_when_it_is_empty() {
    let mut world = flat_world(0.0);
    let a = armed(
        &mut world,
        Character::default(),
        Launcher {
            magazine: 10,
            reload_s: 2.0,
            reload_empty_s: Some(3.5),
            ..gun(None)
        },
    );
    let b = add_character(&mut world, [5.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    assert!(sim.reload_of(a).is_none());
    // An entity without a launcher is refused, naming the field.
    let err = sim
        .set_input(
            b,
            Input {
                reload: true,
                ..Input::default()
            },
        )
        .unwrap_err();
    assert!(err.to_string().contains("`reload`"), "{err}");
    // A press on a full magazine starts nothing, and is spent.
    sim.set_input(
        a,
        Input {
            reload: true,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(1);
    assert!(sim.reload_of(a).is_none());
    assert!(!sim.input(a).unwrap().reload);
    // Four shots: six rounds left. A press refills them over `reload_s`.
    sim.set_input(a, fire(true)).unwrap();
    sim.step(19);
    sim.set_input(a, fire(false)).unwrap();
    assert_eq!(sim.magazine(a).unwrap().shots, 4);
    assert_eq!(sim.magazine(a).unwrap().left, 6);
    sim.set_input(
        a,
        Input {
            reload: true,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(1);
    let reload = sim.reload_of(a).unwrap();
    assert!(
        (reload.total_s - 2.0).abs() < TOL && !reload.empty,
        "{reload:?}"
    );
    assert!(reload.left_s > 2.0 - 2.0 * DT && reload.left_s <= 2.0);
    assert!(reload.done < 2.0 * DT / 2.0 + 1e-12);
    assert!(sim.magazine(a).unwrap().reloading);
    // Nothing fires while it reloads, and another press changes nothing.
    sim.set_input(a, fire(true)).unwrap();
    sim.step(100);
    assert_eq!(
        sim.magazine(a).unwrap().shots,
        4,
        "nothing fires while it reloads"
    );
    sim.set_input(
        a,
        Input {
            fire: true,
            reload: true,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(1);
    assert!((sim.reload_of(a).unwrap().total_s - 2.0).abs() < TOL);
    sim.set_input(a, fire(false)).unwrap();
    sim.step(20);
    assert!(sim.reload_of(a).is_none(), "done after 2 s");
    assert_eq!(sim.magazine(a).unwrap().left, 10);
    // Emptied: the reload by itself takes `reload_empty_s`, and says the weapon was empty.
    sim.set_input(a, fire(true)).unwrap();
    sim.step(55);
    assert_eq!(sim.magazine(a).unwrap().shots, 14);
    let reload = sim.reload_of(a).unwrap();
    assert!(
        reload.empty && (reload.total_s - 3.5).abs() < TOL,
        "{reload:?}"
    );
    sim.set_input(a, fire(false)).unwrap();
    sim.step(210);
    assert_eq!(sim.magazine(a).unwrap().left, 10);
    assert!(sim.reload_of(a).is_none());
    // A press on the empty magazine: the same time.
    sim.set_input(a, fire(true)).unwrap();
    sim.step(60);
    sim.set_input(a, fire(false)).unwrap();
    assert_eq!(sim.magazine(a).unwrap().left, 0);
    assert!(sim.reload_of(a).unwrap().empty);
}

#[test]
fn a_jump_asks_for_a_vault_and_jumps_where_there_is_none_to_take() {
    let vaults = |sim: &mut Sim| -> Vec<(u64, EntityId, EntityId, VaultKind, f64)> {
        sim.take_events()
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
    };
    /// A standing character at the origin of `world`, `jump` pressed for one tick.
    fn start(mut world: World) -> (Sim, EntityId) {
        let a = add_character(&mut world, [0.0, 0.0, 0.0]);
        let mut sim = Sim::new(world).unwrap();
        settle(&mut sim);
        sim.set_input(a, jump()).unwrap();
        sim.step(1);
        (sim, a)
    }
    // Never inside the wall (x -2 to 2, z -0.8 to -0.6, a metre high): the capsule's bottom
    // sphere, a radius over the feet, stays a radius clear of the box.
    let in_wall = |p: [f64; 3]| {
        let dx = if p[0] < -2.0 {
            -2.0 - p[0]
        } else if p[0] > 2.0 {
            p[0] - 2.0
        } else {
            0.0
        };
        let dz = if p[2] > -0.6 {
            p[2] + 0.6
        } else if p[2] < -0.8 {
            -0.8 - p[2]
        } else {
            0.0
        };
        let up = (p[1] + 0.3 - 1.0).max(0.0);
        (dx * dx + dz * dz + up * up).sqrt() < 0.3 - 1e-6
    };
    // A wall a metre high with room beyond is vaulted over on the press of jump alone.
    let mut world = flat_world(0.0);
    let wall = block(&mut world, 0.0, -0.7, [4.0, 1.0, 0.2]);
    let (mut sim, a) = start(world);
    assert_eq!(vaults(&mut sim), vec![(2, a, wall, VaultKind::Over, 1.0)]);
    assert!(sim.vault(a).is_some());
    // Never inside the wall.
    while sim.vault(a).is_some() {
        let p = pos(&sim, a);
        assert!(!in_wall(p), "inside the wall: {p:?}");
        sim.step(1);
    }
    assert!(pos(&sim, a)[2] < -1.0, "landed beyond: {:?}", pos(&sim, a));
    assert!(sim.take_events().is_empty(), "one event a vault");
    // A block with a walkable top and a wall behind is climbed onto.
    let mut world = flat_world(0.0);
    let top = block(&mut world, 0.0, -1.6, [4.0, 1.0, 2.0]);
    block(&mut world, 0.0, -3.2, [4.0, 3.0, 0.2]);
    let (mut sim, a) = start(world);
    assert_eq!(
        vaults(&mut sim)
            .into_iter()
            .map(|(tick, who, target, kind, _)| (tick, who, target, kind))
            .collect::<Vec<_>>(),
        vec![(2, a, top, VaultKind::Onto)]
    );
    // A wall on a terrace a metre up: the ground beyond is a metre down, within the room the
    // engine looks for, so it goes over; a character that looks for 0.3 m of room finds none
    // and climbs onto the wall's top.
    for (room_beyond_m, kind) in [(None, VaultKind::Over), (Some(0.3), VaultKind::Onto)] {
        let mut world = flat_world(0.0);
        add_shape(
            &mut world,
            ShapeKind::Box,
            [8.0, 1.0, 1.2],
            [0.0, 0.0, -0.2],
            0.0,
            true,
        );
        let wall = add_shape(
            &mut world,
            ShapeKind::Box,
            [4.0, 1.0, 0.2],
            [0.0, 1.0, -0.7],
            0.0,
            true,
        );
        let b = world
            .add_entity(EntityDraft {
                name: "hero".to_string(),
                position: [0.0, 1.0, 0.0],
                components: vec![Component::Character(Character {
                    vault: room_beyond_m.map(|room_beyond_m| Vault {
                        room_beyond_m,
                        ..Vault::default()
                    }),
                    ..Character::default()
                })],
                ..EntityDraft::default()
            })
            .unwrap();
        let mut sim = Sim::new(world).unwrap();
        settle(&mut sim);
        sim.set_input(b, jump()).unwrap();
        sim.step(1);
        assert_eq!(
            vaults(&mut sim)
                .into_iter()
                .map(|(_, who, target, found, _)| (who, target, found))
                .collect::<Vec<_>>(),
            vec![(b, wall, kind)],
            "room beyond: {room_beyond_m:?}"
        );
    }
    // Open ground: a jump.
    let (mut sim, a) = start(flat_world(0.0));
    assert!(vaults(&mut sim).is_empty());
    assert!(sim.vault(a).is_none());
    sim.step(4);
    assert!(!sim.body(a).unwrap().grounded, "it jumps");
    // A wall too high: refused, and it jumps.
    let mut world = flat_world(0.0);
    block(&mut world, 0.0, -0.7, [4.0, 2.0, 0.2]);
    let (mut sim, a) = start(world);
    assert!(vaults(&mut sim).is_empty());
    sim.step(4);
    assert!(!sim.body(a).unwrap().grounded, "a wall too high: a jump");
    // The character's numbers say what it may take: half a metre is not a metre, and a reach
    // of 0.3 m does not reach a wall 0.6 m ahead.
    for vault in [
        Vault {
            max_height_m: 0.5,
            ..Vault::default()
        },
        Vault {
            reach_m: 0.2,
            ..Vault::default()
        },
    ] {
        let mut world = flat_world(0.0);
        block(&mut world, 0.0, -0.7, [4.0, 1.0, 0.2]);
        let b = world
            .add_entity(EntityDraft {
                name: "hero".to_string(),
                position: [0.0, 0.0, 0.0],
                components: vec![Component::Character(Character {
                    vault: Some(vault),
                    ..Character::default()
                })],
                ..EntityDraft::default()
            })
            .unwrap();
        let mut sim = Sim::new(world).unwrap();
        settle(&mut sim);
        sim.set_input(b, jump()).unwrap();
        sim.step(5);
        assert!(vaults(&mut sim).is_empty(), "{vault:?}");
        assert!(sim.vault(b).is_none());
        assert!(!sim.body(b).unwrap().grounded, "{vault:?}: a jump");
    }
}

#[test]
fn a_breath_let_go_before_the_limit_costs_nothing_and_the_sway_does_not_jump() {
    let mut world = flat_world(0.0);
    let a = armed(
        &mut world,
        Character {
            sway: Some(Sway {
                stand_mrad: 3.0,
                ..Sway::default()
            }),
            ..Character::default()
        },
        gun(None),
    );
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    // How far the free sight line moves in a tick, at its widest stance.
    let mut free: f64 = 0.0;
    let mut last = sim.sway_mrad(a);
    for _ in 0..120 {
        sim.step(1);
        let now = sim.sway_mrad(a);
        for axis in 0..2 {
            free = free.max((now[axis] - last[axis]).abs());
        }
        last = now;
    }
    let pause_step = 3.0 * (1.0 - BREATH_STEADY) * DT / BREATH_PAUSE_S;
    assert!(free > 0.0, "the free sight line wanders");
    // Held and aimed for two seconds: steady to 0.4, the sway at 0.4 of its amplitude.
    sim.set_input(
        a,
        Input {
            aiming: true,
            hold_breath: true,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(120);
    let held = sim.breath(a).unwrap();
    assert!(held.recover_s == 0.0 && (held.spread() - BREATH_STEADY).abs() < TOL);
    assert!((sim.sway_amplitude_mrad(a) - 1.2).abs() < TOL);
    // Let go: nothing is penalised, the steadiness stays this tick, and eases out one tick's
    // share at a time: the sight line moves no further in a tick than it does free, plus
    // that share.
    sim.set_input(
        a,
        Input {
            aiming: true,
            ..Input::default()
        },
    )
    .unwrap();
    let mut last = sim.sway_mrad(a);
    for n in 0..40 {
        sim.step(1);
        let now = sim.sway_mrad(a);
        for axis in 0..2 {
            let moved = (now[axis] - last[axis]).abs();
            assert!(
                moved <= free + pause_step + TOL,
                "tick {n} of the pause moves {moved} mrad"
            );
        }
        last = now;
        match sim.breath(a) {
            Some(breath) => {
                assert_eq!(
                    breath.recover_s, 0.0,
                    "no penalty for a breath let go in time"
                );
                assert!(breath.spread() >= BREATH_STEADY - TOL && breath.spread() <= 1.0);
                if n == 0 {
                    assert!(
                        (breath.spread() - BREATH_STEADY).abs() < TOL,
                        "nothing jumps at the release"
                    );
                }
            }
            None => assert!(n >= 28, "the pause lasts {BREATH_PAUSE_S} s"),
        }
    }
    assert!(sim.breath(a).is_none());
    assert!((sim.sway_amplitude_mrad(a) - 3.0).abs() < TOL);
    // Taken again while the pause eases out, the hold starts from where the steadiness is:
    // nothing jumps there either.
    let hold = || Input {
        aiming: true,
        hold_breath: true,
        ..Input::default()
    };
    sim.set_input(a, hold()).unwrap();
    sim.step(120);
    sim.set_input(
        a,
        Input {
            aiming: true,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(10);
    let before = sim.sway_amplitude_mrad(a);
    assert!(
        before > 1.2 + TOL && before < 3.0 - TOL,
        "in the pause: {before}"
    );
    sim.set_input(a, hold()).unwrap();
    sim.step(1);
    let after = sim.sway_amplitude_mrad(a);
    assert!(after <= before + TOL, "{before} then {after}");
    assert!(
        before - after <= 3.0 * (1.0 - BREATH_STEADY) * DT / 0.3 + TOL,
        "one tick's share steadier: {before} then {after}"
    );
    // Held to its end and let go: the breath is spent and comes back over `recover_s`.
    sim.step(u32::try_from((BREATH_LIMIT_S / DT) as u64).unwrap() + 60);
    let spent = sim.breath(a).unwrap();
    assert!(spent.held_s > BREATH_LIMIT_S, "{}", spent.held_s);
    assert!(spent.spread() > 1.0);
    sim.set_input(
        a,
        Input {
            aiming: true,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(1);
    let recover = sim.breath(a).unwrap();
    assert!(
        recover.recover_s > 0.0 && recover.spread() > 1.0,
        "{recover:?}"
    );
    sim.step(u32::try_from((BREATH_RECOVER_S / DT) as u64).unwrap() + 2);
    assert!(sim.breath(a).is_none(), "the breath is back");
    assert!((sim.sway_amplitude_mrad(a) - 3.0).abs() < TOL);
}

fn range() -> World {
    let mut w = World::new("range", 11);
    w.terrain = Some(gamecraft_world::Terrain {
        size_m: 1024.0,
        cell_m: 4.0,
        source: gamecraft_world::TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    w.environment.wind_speed_mps = 0.0;
    w
}

/// A character with a health of 100 at `at`, facing north, with `extra` components.
fn soldier(w: &mut World, name: &str, at: [f64; 3], extra: Vec<Component>) -> EntityId {
    let mut components = vec![
        Component::Character(Character::default()),
        Component::Health(Health::default()),
    ];
    components.extend(extra);
    w.add_entity(EntityDraft {
        name: name.into(),
        position: at,
        components,
        ..EntityDraft::default()
    })
    .unwrap()
}

/// A red guard at the origin facing north, with `behaviour` and a launcher, and a blue
/// character `range_m` to the north: still, unarmed, in plain view.
fn post(behaviour: Behaviour, launcher: Launcher, range_m: f64) -> (World, EntityId, EntityId) {
    let mut w = range();
    let guard = soldier(
        &mut w,
        "guard",
        [0.0, 0.0, 0.0],
        vec![
            Component::Launcher(launcher),
            Component::Behaviour(Behaviour {
                mode: BehaviourMode::Guard,
                team: "red".into(),
                view_range_m: 2.0 * range_m,
                reaction_s: 0.0,
                ..behaviour
            }),
        ],
    );
    let blue = soldier(
        &mut w,
        "blue",
        [0.0, 0.0, -range_m],
        vec![Component::Tags(gamecraft_world::Tags {
            tags: vec!["team:blue".into()],
        })],
    );
    (w, guard, blue)
}

/// Steps `ticks` and returns the ticks the guard's shots went off at.
fn shot_ticks(sim: &mut Sim, guard: EntityId, ticks: u32) -> Vec<u64> {
    let mut at = Vec::new();
    for _ in 0..ticks {
        sim.step(1);
        if sim
            .take_fired()
            .iter()
            .any(|s| s.entity == guard && s.fired.fires())
        {
            at.push(sim.tick());
        }
    }
    at
}

#[test]
fn a_launcher_starts_on_the_mode_it_names_else_on_the_first() {
    let modes = || {
        Some(vec![
            FireMode::Safe,
            FireMode::Semi,
            FireMode::Burst,
            FireMode::Auto,
        ])
    };
    let start = |start_mode: Option<FireMode>| {
        let mut world = flat_world(0.0);
        let a = armed(
            &mut world,
            Character::default(),
            Launcher {
                fire_modes: modes(),
                start_mode,
                ..gun(None)
            },
        );
        let mut sim = Sim::new(world).unwrap();
        settle(&mut sim);
        // A press of fire on the first mode of the list, safe, fires nothing.
        sim.set_input(a, fire(true)).unwrap();
        sim.step(30);
        (sim.fire_mode(a), sim.magazine(a).unwrap().shots)
    };
    assert_eq!(start(None), (Some(FireMode::Safe), 0));
    assert_eq!(start(Some(FireMode::Semi)).0, Some(FireMode::Semi));
    let (mode, shots) = start(Some(FireMode::Auto));
    assert_eq!((mode, shots), (Some(FireMode::Auto), 5));
}

#[test]
fn a_behaviour_puts_its_launcher_on_the_mode_its_rules_choose_and_fires_as_it_asks() {
    // Rules by range: bursts within 50 m, semi within 200 m, automatic beyond. When the
    // behaviour presses the trigger itself it does so every shot_interval_s.
    let behaviour = Behaviour {
        select: vec![
            Select {
                mode: FireMode::Burst,
                within_m: Some(50.0),
            },
            Select {
                mode: FireMode::Semi,
                within_m: Some(200.0),
            },
            Select {
                mode: FireMode::Auto,
                within_m: None,
            },
        ],
        shot_interval_s: Some(0.5),
        engage_range_m: 400.0,
        ..Behaviour::default()
    };
    let modes = || {
        Some(vec![
            FireMode::Safe,
            FireMode::Semi,
            FireMode::Burst,
            FireMode::Auto,
        ])
    };
    // Beyond 200 m: the rule names automatic, the mode it started on: no press, and it fires
    // at the launcher's rate. Harmless rounds: the target stays up.
    let (w, guard, _) = post(
        behaviour.clone(),
        Launcher {
            fire_modes: modes(),
            start_mode: Some(FireMode::Auto),
            damage_per_joule: 0.0,
            ..gun(None)
        },
        240.0,
    );
    let mut sim = Sim::new(w).unwrap();
    let at = shot_ticks(&mut sim, guard, 120);
    assert_eq!(sim.fire_mode(guard), Some(FireMode::Auto));
    assert!(
        at.len() >= 18,
        "automatic fire at the launcher's rate: {} shots in 2 s: {at:?}",
        at.len()
    );
    // Within 200 m, started on automatic: it steps the selector to semi (over safe) before
    // it fires anything, then presses the trigger itself, half a second apart.
    let (w, guard, _) = post(
        behaviour.clone(),
        Launcher {
            fire_modes: modes(),
            start_mode: Some(FireMode::Auto),
            damage_per_joule: 0.0,
            ..gun(None)
        },
        100.0,
    );
    let mut sim = Sim::new(w).unwrap();
    assert_eq!(sim.fire_mode(guard), Some(FireMode::Auto));
    let at = shot_ticks(&mut sim, guard, 180);
    assert_eq!(sim.fire_mode(guard), Some(FireMode::Semi));
    assert!(
        at.iter().all(|&t| t >= 3),
        "nothing fires before the selector is on semi: {at:?}"
    );
    assert!(
        (5..=8).contains(&at.len()),
        "aimed shots, one every shot_interval_s, in 3 s: {at:?}"
    );
    assert!(
        at.windows(2).all(|w| w[1] - w[0] >= 29),
        "a press, a release, the next press half a second later: {at:?}"
    );
    // Within 50 m, started on semi: one press puts the selector on burst (the next of its
    // modes), then bursts of three, one burst every shot_interval_s.
    let (w, guard, _) = post(
        behaviour,
        Launcher {
            fire_modes: modes(),
            burst_shots: Some(3),
            start_mode: Some(FireMode::Semi),
            damage_per_joule: 0.0,
            ..gun(None)
        },
        30.0,
    );
    let mut sim = Sim::new(w).unwrap();
    let at = shot_ticks(&mut sim, guard, 180);
    assert_eq!(sim.fire_mode(guard), Some(FireMode::Burst));
    assert!(
        at.iter().all(|&t| t >= 2),
        "nothing fires before the selector is on burst: {at:?}"
    );
    // 5 to 8 bursts of three: the shots of a burst are rate_s apart, the bursts half a second.
    assert!(
        (15..=24).contains(&at.len()),
        "bursts of three every shot_interval_s, in 3 s: {at:?}"
    );
}
