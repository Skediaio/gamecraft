//! What the mounts of a weapon change about it (`docs/design/attachments.md`, *What an
//! attachment changes about its weapon*): a share of the kick of its shots (`recoil_scale`), of
//! the sway of its sight line (`sway_scale`) and a magnification of the aim (`aim_zoom`), the
//! factors of every mount of the weapon's tree multiplied in the order of the tree; a weapon
//! whose mounts declare nothing, or a factor of one, shoots as it did, bit for bit; two runs of
//! a world with such mounts end on the same hash; and a mount taken off while the world plays is
//! let go from the next tick.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helpers.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{add_character, flat_world, settle};
use gamecraft_math::Portable;
use gamecraft_sim::combat::aim_direction;
use gamecraft_sim::{DT, Input, Sim, Stance, weapon::BREATH_STEADY};
use gamecraft_world::attachments::Attachment;
use gamecraft_world::{
    Character, Component, EntityDraft, EntityId, Factors, Health, Launcher, Model, Recoil, Rest,
    RestStance, Sway, World,
};

const TOL: f64 = 1e-9;

/// A kick of exactly 2 mrad up and a seeded one sideways within 0.6 mrad, back over 0.25 s.
const RECOIL: Recoil = Recoil {
    up_min_mrad: 2.0,
    up_max_mrad: 2.0,
    side_mrad: 0.6,
    recovery_s: 0.25,
};

/// A rifle without spread, zero or sound, firing a shot every 0.1 s.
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

/// A character whose sight line does not wander.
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

/// A character whose sight line wanders 3 mrad standing.
fn swaying() -> Character {
    Character {
        sway: Some(Sway {
            stand_mrad: 3.0,
            ..Sway::default()
        }),
        ..Character::default()
    }
}

/// A weapon's model with `mounts` on it, the rifle of every test here (`models/launcher.glb`,
/// with the sockets the example measured: `rail_top` and `rail_left`).
fn weapon(mounts: Vec<Attachment>) -> Component {
    Component::Model(Model {
        attachments: mounts,
        ..Model::of("models/launcher.glb")
    })
}

/// A mount on the rifle's `rail_top` (the example's sight, `models/sight.glb`, whose model
/// has the socket `top` for what is mounted on it) declaring the factors given.
fn sight(
    recoil_scale: Option<f64>,
    sway_scale: Option<f64>,
    aim_zoom: Option<f64>,
    below: Vec<Attachment>,
) -> Attachment {
    Attachment {
        recoil_scale,
        sway_scale,
        aim_zoom,
        attachments: below,
        ..Attachment::new("rail_top", "models/sight.glb")
    }
}

/// The adapter on the rifle's `rail_left` (a socket holds one attachment), declaring nothing.
fn left_rail() -> Attachment {
    Attachment::new("rail_left", "models/adapter.glb")
}

/// A standing character at the origin facing north with `character`, `launcher` and `extra`.
fn armed(
    world: &mut World,
    character: Character,
    launcher: Launcher,
    extra: Vec<Component>,
) -> EntityId {
    let mut components = vec![
        Component::Character(character),
        Component::Health(Health::default()),
        Component::Launcher(launcher),
    ];
    components.extend(extra);
    world
        .add_entity(EntityDraft {
            name: "shooter".to_string(),
            position: [0.0, 0.0, 0.0],
            components,
            ..EntityDraft::default()
        })
        .unwrap()
}

fn fire(on: bool) -> Input {
    Input {
        fire: on,
        ..Input::default()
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

/// The kick of `a` as it stands, `[up, side]` in milliradians, nothing while nothing is kicked.
fn kick_of(sim: &Sim, a: EntityId) -> [f64; 2] {
    sim.kick(a).map_or([0.0; 2], |k| [k.up_mrad, k.side_mrad])
}

/// The world of a rifleman with `character` and `mounts` on its rifle, playing and settled.
fn playing(character: Character, launcher: Launcher, mounts: Vec<Attachment>) -> (Sim, EntityId) {
    let mut world = flat_world(0.0);
    let a = armed(&mut world, character, launcher, vec![weapon(mounts)]);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    (sim, a)
}

#[test]
fn a_mount_leaves_its_share_of_the_kick_of_every_shot_and_two_mounts_multiply() {
    // Twelve command shots, each recovered from before the next, then a burst with the
    // trigger held: the kick before each tick of the burst.
    let runs = |mounts: Vec<Attachment>| {
        let (mut sim, a) = playing(at_rest(), gun(Some(RECOIL)), mounts);
        let mut alone = Vec::new();
        for _ in 0..12 {
            sim.fire(a, Some(0.0), Some(0.0)).unwrap().unwrap();
            alone.push(kick_of(&sim, a));
            sim.step(15);
            assert_eq!(sim.kick(a), None, "back within recovery_s");
        }
        sim.set_input(a, fire(true)).unwrap();
        let mut burst = Vec::new();
        for _ in 0..60 {
            burst.push(kick_of(&sim, a));
            sim.step(1);
        }
        sim.set_input(a, fire(false)).unwrap();
        sim.step(30);
        (sim, a, alone, burst)
    };
    let (bare, a, bare_alone, bare_burst) = runs(vec![]);
    let (sighted, _, sight_alone, sight_burst) = runs(vec![sight(Some(0.7), None, None, vec![])]);
    let (twice, _, twice_alone, _) = runs(vec![
        sight(
            Some(0.8),
            None,
            None,
            vec![sight(Some(0.5), None, None, vec![])],
        ),
        left_rail(),
    ]);
    // What the simulation says of each weapon.
    assert_eq!(bare.weapon_factors(a), Factors::NONE);
    assert_eq!(bare.aim_zoom(a), 1.0);
    let factors = Factors {
        recoil_scale: 0.7,
        sway_scale: 1.0,
        aim_zoom: 1.0,
        declared: true,
    };
    assert_eq!(sighted.weapon_factors(a), factors);
    assert_eq!(
        sighted.aim_zoom(a),
        1.0,
        "a mount that says no zoom magnifies nothing"
    );
    // The tree: the first mount's 0.8 and, mounted on it, 0.5, in that order; the adapter on
    // the left rail, which declares nothing, counts for one.
    let twice_factors = twice.weapon_factors(a);
    assert_eq!(twice_factors.recoil_scale, (1.0 * 0.8) * 0.5);
    assert_eq!(twice_factors.recoil_scale, 0.4);
    assert_eq!(
        (
            twice_factors.sway_scale,
            twice_factors.aim_zoom,
            twice_factors.declared
        ),
        (1.0, 1.0, true)
    );
    // A shot alone kicks its share of the bare weapon's shot, up and sideways, to the bit: the
    // kick drawn is the same (the same world, shooter and shot number) and the factor is
    // multiplied in where the kick is.
    assert!(
        bare_alone.iter().any(|k| k[1] != 0.0),
        "the sideways kick was drawn: the check was not empty"
    );
    for (n, (bare_kick, sight_kick)) in bare_alone.iter().zip(&sight_alone).enumerate() {
        assert_eq!(bare_kick[0], 2.0, "shot {n}: the declared kick, whole");
        assert!(bare_kick[1].abs() <= 0.6);
        assert_eq!(sight_kick[0], bare_kick[0] * 0.7, "shot {n}, up");
        assert_eq!(sight_kick[1], bare_kick[1] * 0.7, "shot {n}, side");
    }
    for (bare_kick, twice_kick) in bare_alone.iter().zip(&twice_alone) {
        assert_eq!(
            twice_kick[0],
            bare_kick[0] * twice_factors.recoil_scale,
            "0.8 and 0.5: two fifths of the kick"
        );
        assert_eq!(twice_kick[1], bare_kick[1] * twice_factors.recoil_scale);
        assert!((twice_kick[0] - 0.4 * 2.0).abs() < TOL);
    }
    // The burst: every tick's kick is the share of the bare weapon's, and so climbs by the
    // closed form K(n) = 0.6 K(n-1) + 1.4 (as the bare one does with 2: `recoil.rs`): a
    // shot every six ticks, six of the fifteen ticks of the recovery gone when the next is
    // added.
    for (tick, (bare_kick, sight_kick)) in bare_burst.iter().zip(&sight_burst).enumerate() {
        assert!(
            (sight_kick[0] - 0.7 * bare_kick[0]).abs() < TOL,
            "tick {tick}: {} against {}",
            sight_kick[0],
            bare_kick[0]
        );
        assert!((sight_kick[1] - 0.7 * bare_kick[1]).abs() < TOL);
    }
    let mut expected = Vec::new();
    for n in 0..10_usize {
        let left = if n == 0 {
            0.0
        } else {
            0.6 * expected[2 * n - 1]
        };
        expected.push(left);
        expected.push(left + 2.0 * 0.7);
    }
    for n in 0..10_usize {
        let seen = sight_burst[6 * n][0];
        let before = if n == 0 {
            0.0
        } else {
            expected[2 * n - 1] * (2.0 / 3.0)
        };
        assert!(
            (seen - before).abs() < TOL,
            "shot {n} reads {seen}, not {before}"
        );
    }
    // The first entry is read before the tick of the first shot (nothing is kicked yet) and
    // the second right after it: the recovery of a tick comes before the shots of that tick,
    // so there lies the whole kick, 2 mrad bare and exactly 70 % of it through the mount.
    assert_eq!(bare_burst[0], [0.0; 2]);
    assert_eq!(sight_burst[0], [0.0; 2]);
    assert_eq!(bare_burst[1][0], 2.0);
    assert_eq!(sight_burst[1][0], 2.0 * 0.7);
    // A world with such a mount runs twice to the same hash.
    let (again, _, again_alone, again_burst) = runs(vec![sight(Some(0.7), None, None, vec![])]);
    assert_eq!(sighted.state_hash(), again.state_hash());
    assert_eq!(sight_alone, again_alone);
    assert_eq!(sight_burst, again_burst);
    // A burst through such a mount is another burst than the bare one.
    assert_ne!(sighted.state_hash(), bare.state_hash());
}

#[test]
fn a_mount_narrows_the_wander_of_the_sight_line_by_its_factor() {
    let offsets = |mounts: Vec<Attachment>| {
        let (mut sim, a) = playing(swaying(), gun(None), mounts);
        let mut out = Vec::new();
        for _ in 0..240 {
            out.push(sim.sway_mrad(a));
            sim.step(1);
        }
        (sim, a, out)
    };
    let (bare, a, bare_offsets) = offsets(vec![]);
    let (half, _, half_offsets) = offsets(vec![sight(None, Some(0.5), None, vec![])]);
    let (twice, _, twice_offsets) = offsets(vec![
        sight(
            None,
            Some(0.8),
            None,
            vec![sight(None, Some(0.5), None, vec![])],
        ),
        left_rail(),
    ]);
    assert!((bare.sway_amplitude_mrad(a) - 3.0).abs() < TOL);
    assert!(
        (half.sway_amplitude_mrad(a) - 1.5).abs() < TOL,
        "half of 3 mrad: {}",
        half.sway_amplitude_mrad(a)
    );
    assert!(
        (twice.sway_amplitude_mrad(a) - 1.2).abs() < TOL,
        "0.8 x 0.5 of 3 mrad"
    );
    let mut moved: f64 = 0.0;
    for (bare_offset, half_offset, twice_offset) in bare_offsets
        .iter()
        .zip(&half_offsets)
        .zip(&twice_offsets)
        .map(|((b, h), t)| (b, h, t))
    {
        // Half the sway is half the offset, to the bit: the amplitude is halved before the
        // wander is scaled by it, and halving is exact.
        assert_eq!(half_offset[0], bare_offset[0] * 0.5);
        assert_eq!(half_offset[1], bare_offset[1] * 0.5);
        assert!(
            (twice_offset[0] - bare_offset[0] * twice.weapon_factors(a).sway_scale).abs() < TOL
        );
        moved = moved.max(bare_offset[0].abs() + bare_offset[1].abs());
    }
    assert!(
        moved > 1.0,
        "the bare sight line wanders: the check was not empty"
    );
    // The same function of the time between ticks, as the window reads it.
    let now = half.sway_mrad(a);
    assert_eq!(now, half.sway_at(a, half.tick() as f64 * DT));
    assert_ne!(now, [0.0; 2]);
    // A round leaves along the narrowed sight line of its tick.
    let (mut sim, a) = playing(
        swaying(),
        gun(None),
        vec![sight(None, Some(0.5), None, vec![])],
    );
    for wait in [0u32, 7, 13, 29] {
        sim.step(wait);
        let [pitch, yaw] = sim.sway_mrad(a);
        let round = sim.fire(a, Some(0.0), Some(0.0)).unwrap().unwrap();
        let direction = unit(
            sim.projectiles()
                .iter()
                .rev()
                .find(|p| p.id == round)
                .unwrap()
                .velocity,
        );
        let expected = aim_direction(turn_deg(yaw), turn_deg(pitch));
        assert!(
            direction
                .iter()
                .zip(expected)
                .all(|(x, y)| (x - y).abs() < 1e-12),
            "{direction:?} is not along the swayed sight line {expected:?}"
        );
        assert!((pitch.abs() <= 1.5 && yaw.abs() <= 1.5), "{pitch} {yaw}");
        sim.step(10);
    }
    // What the breath leaves is multiplied too: held and aimed, the sway steadies to 0.4 of
    // the halved amplitude.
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
    let held = sim.sway_amplitude_mrad(a);
    assert!((held - 3.0 * 0.5 * BREATH_STEADY).abs() < TOL, "{held}");
    assert!(sim.sway_mrad(a)[0].abs() <= held);
    // With no such mount the sway is what it was: the engine's own, by stance.
    let (plain, b) = playing(at_rest(), gun(None), vec![left_rail()]);
    assert_eq!(plain.weapon_factors(b), Factors::NONE);
    assert_eq!(plain.sway_mrad(b), [0.0; 2]);
}

#[test]
fn the_aim_zoom_of_every_mount_of_the_weapon_multiplies_and_is_one_without_one() {
    let scope = |aim_zoom: Option<f64>, below: Vec<Attachment>| sight(None, None, aim_zoom, below);
    let (bare, a) = playing(at_rest(), gun(None), vec![]);
    assert_eq!(bare.aim_zoom(a), 1.0);
    assert!(!bare.weapon_factors(a).declared);
    let (four, a) = playing(at_rest(), gun(None), vec![scope(Some(4.0), vec![])]);
    assert_eq!(four.aim_zoom(a), 4.0);
    // Two mounts of 2 on the same tree, one on the other: 4.
    let (twice, a) = playing(
        at_rest(),
        gun(None),
        vec![scope(Some(2.0), vec![scope(Some(2.0), vec![])])],
    );
    assert_eq!(twice.aim_zoom(a), 2.0 * 2.0);
    assert_eq!(
        twice.weapon_factors(a),
        Factors {
            recoil_scale: 1.0,
            sway_scale: 1.0,
            aim_zoom: 4.0,
            declared: true,
        }
    );
    // A mount that says something else magnifies nothing.
    let (steadied, a) = playing(
        at_rest(),
        gun(None),
        vec![sight(Some(0.7), Some(0.5), None, vec![])],
    );
    assert_eq!(steadied.aim_zoom(a), 1.0);
    // The window's field of view through it, the tangent of half the aimed field divided by
    // the zoom (the formula `gamecraft_render::held::fov_zoomed_deg` applies): a quarter of the
    // tangent of half of 61.6 degrees, which is 16.95 degrees, not a quarter of the degrees.
    let aimed = 70.0f64 * 0.88;
    let tangent = |field: f64| (field / 2.0).to_radians().ptan();
    let narrowed = 2.0 * (tangent(aimed) / 4.0).patan().to_degrees();
    assert!(
        (tangent(narrowed) - tangent(aimed) / 4.0).abs() < 1e-12,
        "{narrowed}"
    );
    assert!((narrowed - 16.9528).abs() < 1e-3, "{narrowed}");
    assert!(
        narrowed > aimed / 4.0,
        "an object is four times as many pixels, not more"
    );
    // Nothing that carries no weapon magnifies: a character without a launcher, and an id
    // nothing has.
    let mut world = flat_world(0.0);
    let unarmed = add_character(&mut world, [5.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    assert_eq!(sim.aim_zoom(unarmed), 1.0);
    assert_eq!(sim.weapon_factors(unarmed), Factors::NONE);
    assert_eq!(sim.aim_zoom(EntityId(999)), 1.0);
    assert_eq!(sim.weapon_factors(EntityId(999)), Factors::NONE);
}

#[test]
fn a_weapon_whose_mounts_declare_a_factor_of_one_shoots_as_it_did_bit_for_bit() {
    // The bare rifle, and the same rifle with mounts on it that declare a factor of one for
    // everything: recoil, the sway of the sight line, the rounds in flight, tick by tick.
    let runs = |mounts: Vec<Attachment>| {
        let (mut sim, a) = playing(swaying(), gun(Some(RECOIL)), mounts);
        sim.set_input(a, fire(true)).unwrap();
        let mut trace = Vec::new();
        for _ in 0..120 {
            let kicks = kick_of(&sim, a);
            let sway = sim.sway_mrad(a);
            let rounds: Vec<(u64, [f64; 3])> = sim
                .projectiles()
                .iter()
                .map(|p| (p.id, p.velocity))
                .collect();
            trace.push((kicks, sway, rounds));
            sim.step(1);
        }
        sim.set_input(a, fire(false)).unwrap();
        sim.step(60);
        (sim, a, trace)
    };
    let (_, a, bare_trace) = runs(vec![]);
    let (ones, _, one_trace) = runs(vec![sight(
        Some(1.0),
        Some(1.0),
        Some(1.0),
        vec![sight(Some(1.0), None, None, vec![])],
    )]);
    assert!(ones.weapon_factors(a).declared);
    assert!(ones.weapon_factors(a).changes_nothing());
    assert_eq!(bare_trace.len(), one_trace.len());
    for (tick, (bare_tick, one_tick)) in bare_trace.iter().zip(&one_trace).enumerate() {
        assert_eq!(
            bare_tick.0[0].to_bits(),
            one_tick.0[0].to_bits(),
            "kick up, tick {tick}"
        );
        assert_eq!(
            bare_tick.0[1].to_bits(),
            one_tick.0[1].to_bits(),
            "kick side, tick {tick}"
        );
        assert_eq!(
            bare_tick.1[0].to_bits(),
            one_tick.1[0].to_bits(),
            "sway, tick {tick}"
        );
        assert_eq!(
            bare_tick.1[1].to_bits(),
            one_tick.1[1].to_bits(),
            "sway, tick {tick}"
        );
        assert_eq!(bare_tick.2.len(), one_tick.2.len(), "tick {tick}");
        for ((bare_id, bare_velocity), (one_id, one_velocity)) in
            bare_tick.2.iter().zip(&one_tick.2)
        {
            assert_eq!(bare_id, one_id);
            for (axis, (bare, one)) in bare_velocity.iter().zip(one_velocity).enumerate() {
                assert_eq!(
                    bare.to_bits(),
                    one.to_bits(),
                    "round {bare_id}, axis {axis}, tick {tick}"
                );
            }
        }
    }
    assert!(bare_trace.iter().any(|t| t.0[0] != 0.0), "the rifle kicked");
    assert!(
        bare_trace.iter().any(|t| t.1[0] != 0.0),
        "the sight line wandered"
    );
    assert!(bare_trace.iter().any(|t| !t.2.is_empty()), "rounds flew");
    // Two runs of the world with the mount end on the same hash, and on the hash of the first.
    let (again, _, again_trace) = runs(vec![sight(
        Some(1.0),
        Some(1.0),
        Some(1.0),
        vec![sight(Some(1.0), None, None, vec![])],
    )]);
    assert_eq!(ones.state_hash(), again.state_hash());
    assert_eq!(one_trace, again_trace);
}

#[test]
fn a_mount_taken_off_while_the_world_plays_is_let_go_from_the_next_tick() {
    let (mut sim, a) = playing(
        swaying(),
        gun(Some(RECOIL)),
        vec![sight(
            Some(0.7),
            Some(0.5),
            Some(4.0),
            vec![sight(Some(0.8), None, Some(2.0), vec![])],
        )],
    );
    let factors = sim.weapon_factors(a);
    assert_eq!(
        (factors.recoil_scale, factors.sway_scale, factors.aim_zoom),
        (0.7 * 0.8, 0.5, 8.0)
    );
    assert_eq!(sim.aim_zoom(a), 8.0);
    assert!((sim.sway_amplitude_mrad(a) - 1.5).abs() < TOL);
    // Aimed, on the sights, the optic is taken off between two ticks: the document of the
    // running world changes under the simulation's feet, as `attachment.remove` does.
    sim.set_input(
        a,
        Input {
            aiming: true,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(10);
    let mut world = sim.world().clone();
    let id = a;
    let model = world.entity_mut(id).unwrap().model().unwrap().clone();
    let mut mounts = model.attachments;
    let sight_mount = mounts.first_mut().unwrap();
    sight_mount.attachments.clear();
    let model = Model {
        attachments: mounts,
        ..model
    };
    world
        .entity_mut(id)
        .unwrap()
        .set_component(Component::Model(model));
    sim.replace_world(world).unwrap();
    // From the next tick on: the optic's zoom is gone, the sight's own factors stay.
    assert_eq!(sim.aim_zoom(a), 4.0, "the optic's 2 is gone");
    assert_eq!(sim.weapon_factors(a).recoil_scale, 0.7);
    sim.step(1);
    // The whole mount off: the bare rifle again, and the world goes on.
    let mut world = sim.world().clone();
    world
        .entity_mut(id)
        .unwrap()
        .set_component(Component::Model(Model::of("models/launcher.glb")));
    sim.replace_world(world).unwrap();
    assert_eq!(sim.weapon_factors(a), Factors::NONE);
    assert_eq!(sim.aim_zoom(a), 1.0);
    assert!((sim.sway_amplitude_mrad(a) - 3.0).abs() < TOL);
    sim.set_input(a, fire(true)).unwrap();
    sim.step(30);
    sim.set_input(a, fire(false)).unwrap();
    sim.step(1);
    // The shots kicked: something is left of the whole kicks, finite, and it comes back.
    let kick = kick_of(&sim, a);
    assert!(kick[0].is_finite() && kick[0] > 0.0, "{kick:?}");
    assert!(
        kick[1].is_finite() && kick[1].abs() <= kick[0] * 0.3 + TOL,
        "{kick:?}"
    );
    let before = sim.state_hash();
    sim.step(60);
    assert_ne!(sim.state_hash(), before, "the world goes on");
    assert_eq!(sim.kick(a), None);
}

#[test]
fn a_rest_multiplies_with_the_mounts_no_less_than_a_tenth_and_only_while_still() {
    let crouched = Input {
        stance: Stance::Crouch,
        ..Input::default()
    };
    // The kick of a shot and the amplitude of the sway, crouched and still, by the mounts'
    // share and the rest's.
    let run = |mount: Option<f64>, rest: Option<f64>| {
        let launcher = Launcher {
            rest: rest.map(|share| {
                Box::new(Rest {
                    stances: vec![RestStance::Crouch],
                    recoil_scale: share,
                    sway_scale: share,
                })
            }),
            ..gun(Some(RECOIL))
        };
        let character = Character {
            sway: Some(Sway {
                stand_mrad: 3.0,
                crouch_mrad: 2.0,
                ..Sway::default()
            }),
            ..Character::default()
        };
        let (mut sim, a) = playing(character, launcher, vec![sight(mount, mount, None, vec![])]);
        assert!(
            sim.rested(a).is_none(),
            "standing is not one of its stances"
        );
        sim.set_input(a, crouched.clone()).unwrap();
        sim.step(120);
        assert_eq!(sim.rested(a).is_some(), rest.is_some());
        let sway = sim.sway_amplitude_mrad(a);
        sim.fire(a, Some(0.0), Some(0.0)).unwrap().unwrap();
        let kick = kick_of(&sim, a)[0];
        sim.step(30);
        (kick, sway, sim, a)
    };
    for (mount, rest, share) in [
        (None, None, 1.0),
        (None, Some(0.4), 0.4),
        (Some(0.8), Some(0.4), 0.8 * 0.4),
        // The product stops at a tenth.
        (Some(0.2), Some(0.2), 0.1),
        // A mount that worsens it is still helped by the rest.
        (Some(2.0), Some(0.5), 1.0),
    ] {
        let (kick, sway, sim, a) = run(mount, rest);
        assert!(
            (kick - 2.0 * share).abs() < TOL && (sway - 2.0 * share).abs() < TOL,
            "{mount:?} and {rest:?}: {kick} mrad of kick, {sway} mrad of sway"
        );
        // The mounts' own factors are not touched, and a second run ends on the same hash.
        assert_eq!(sim.weapon_factors(a).recoil_scale, mount.unwrap_or(1.0));
        assert_eq!(run(mount, rest).2.state_hash(), sim.state_hash());
    }
    // A rest never leaves more than the mounts do alone, whatever they leave.
    assert_eq!(Rest::share(0.05, 0.5), 0.05);
    assert_eq!(Rest::share(0.5, f64::NAN), 0.5);
    // Walking, it is not rested; still again, it is.
    let (_, _, mut sim, a) = run(None, Some(0.4));
    sim.set_input(
        a,
        Input {
            forward: 1.0,
            ..crouched.clone()
        },
    )
    .unwrap();
    sim.step(30);
    assert!(sim.rested(a).is_none(), "on the move");
    sim.set_input(a, crouched).unwrap();
    sim.step(60);
    assert!(sim.rested(a).is_some());
}
