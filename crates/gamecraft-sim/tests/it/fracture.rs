//! A bone in a limb's zone (`docs/design/ballistics.md`, *Bodies*): a round whose way through
//! the zone passes within the bone, and reaches it with enough energy left, breaks it; the
//! limb's function is gone at once, a broken leg puts the body on the ground and keeps it
//! there, a broken arm takes the aim; a round outside the bone, or too slow when it reaches
//! it, leaves the bone whole and only costs the limb its share of depth, as before.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_sim::{Event, EventKind, Input, Limbs, Sim, Stance};
use gamecraft_world::{
    Character, Component, EntityDraft, EntityId, Fragmentation, Health, HitZone, HitZones,
    Launcher, Limb, World,
};

/// An M855: 62 gr at 922 m/s, G7 0.151 lb/in2, with a steel tip (a penetrator of 0.6), no
/// spread, going `depth` metres through tissue.
fn m855(depth: f64) -> Launcher {
    Launcher {
        muzzle_velocity_mps: 922.0,
        mass_kg: 0.00402,
        ballistic_coefficient: 135.0,
        dispersion_mrad: 0.0,
        rate_s: 0.1,
        magazine: 30,
        reload_s: 2.5,
        damage_per_joule: 0.05,
        muzzle_height_m: 1.5,
        max_flight_s: 10.0,
        sound_range_m: 0.0,
        sight_height_m: None,
        zero_m: None,
        diameter_mm: Some(5.7),
        penetrator: 0.6,
        tissue_depth_m: Some(depth),
        parts: None,
        ejects: None,
        drops: None,
        sound_db: None,
        fragmentation: None,
        sound_event: None,
        ..Launcher::default()
    }
}

/// A big flat world (1024 m) without wind.
fn range() -> World {
    let mut w = World::new("range", 11);
    w.terrain = Some(gamecraft_world::Terrain {
        size_m: 1024.0,
        cell_m: 4.0,
        source: gamecraft_world::TerrainSource::Flat { height_m: 0.0 },
        ..gamecraft_world::Terrain::default()
    });
    w.environment.wind_speed_mps = 0.0;
    w
}

/// A launcher on a post (not a character) that fires from `muzzle_height_m`.
fn add_gun(w: &mut World, at: [f64; 3], mut launcher: Launcher, muzzle_height_m: f64) -> EntityId {
    launcher.muzzle_height_m = muzzle_height_m;
    w.add_entity(EntityDraft {
        name: "gun".into(),
        position: at,
        components: vec![Component::Launcher(launcher)],
        ..EntityDraft::default()
    })
    .unwrap()
}

/// Someone at `position`, facing north, with hit zones when `zones` is given.
fn add_body(w: &mut World, position: [f64; 3], zones: Option<HitZones>) -> EntityId {
    let mut components = vec![
        Component::Character(crate::common::at_rest(Character::default())),
        Component::Health(Health::default()),
    ];
    components.extend(zones.map(Component::HitZones));
    w.add_entity(EntityDraft {
        name: "Target".into(),
        position,
        components,
        ..EntityDraft::default()
    })
    .unwrap()
}

/// The defaults, with a bone in each thigh and each upper arm: a quarter of the zone wide
/// (a femur 3 cm across in a thigh 12 cm wide), broken by a round that reaches it with at
/// least `above_j` joules left.
fn bones(above_j: f64) -> HitZones {
    let limb = |name: &str, from: f64, to: f64, radius: f64, offset: f64, limb: Limb| HitZone {
        name: name.into(),
        from,
        to,
        radius,
        offset,
        damage: 0.6,
        limb: Some(limb),
        bone_radius: Some(0.25),
        fracture_above_j: Some(above_j),
        ..HitZone::default()
    };
    HitZones {
        zones: vec![
            limb("leg_right", 0.05, 0.47, 0.40, 0.35, Limb::LegRight),
            limb("leg_left", 0.05, 0.47, 0.40, -0.35, Limb::LegLeft),
            limb("arm_right", 0.44, 0.80, 0.18, 0.72, Limb::ArmRight),
            limb("arm_left", 0.44, 0.80, 0.18, -0.72, Limb::ArmLeft),
        ],
    }
}

/// The defaults, with a bone in each thigh and each upper arm and no threshold: any round
/// that reaches the bone breaks it.
fn bones_any() -> HitZones {
    HitZones {
        zones: bones(0.0)
            .zones
            .into_iter()
            .map(|z| HitZone {
                fracture_above_j: None,
                ..z
            })
            .collect(),
    }
}

/// Starts, fires one round from `gun`, steps until its flight ends: every event, in order.
fn shoot(w: World, gun: EntityId, yaw_deg: f64, pitch_deg: f64) -> (Sim, Vec<Event>) {
    let mut sim = Sim::new(w).unwrap();
    sim.fire(gun, Some(yaw_deg), Some(pitch_deg)).unwrap();
    let mut all = Vec::new();
    for _ in 0..660 {
        sim.step(1);
        all.extend(sim.take_events());
        if sim.projectiles().is_empty() && sim.tick() > 1 {
            break;
        }
    }
    (sim, all)
}

fn of_kind<'e>(events: &'e [Event], name: &str) -> Vec<&'e Event> {
    events.iter().filter(|e| e.kind.name() == name).collect()
}

fn one(events: &[Event], name: &str) -> EventKind {
    let found = of_kind(events, name);
    assert_eq!(found.len(), 1, "{name}: {:?}", names(events));
    found[0].kind.clone()
}

fn names(events: &[Event]) -> Vec<&'static str> {
    events.iter().map(|e| e.kind.name()).collect()
}

fn close(a: f64, b: f64, within: f64) -> bool {
    (a - b).abs() <= within
}

/// The posture's upright share and whether the character is on the ground.
fn upright(sim: &Sim, id: EntityId) -> (f64, bool) {
    let body = sim.body(id).unwrap();
    (body.posture.upright, body.grounded)
}

#[test]
fn a_round_through_the_axis_of_a_thigh_breaks_the_leg_and_the_body_drops_to_prone() {
    // Along the right leg's axis, 0.4 m up: the round enters the thigh 12 cm before its
    // axis and meets the femur (3 cm wide) 9 cm in, with 55 % of its depth of 20 cm to go
    // and so 55 % of its energy: about 920 J, far over 50. It stops 20 cm in.
    let mut w = range();
    let gun = add_gun(&mut w, [0.105, 0.0, 0.0], m855(0.2), 0.4);
    let target = add_body(&mut w, [0.0, 0.0, -10.0], Some(bones(50.0)));
    let mut sim = Sim::new(w).unwrap();
    for _ in 0..10 {
        sim.step(1);
    }
    sim.take_events();
    assert_eq!(upright(&sim, target), (1.0, true));
    sim.fire(gun, Some(0.0), Some(0.0)).unwrap();
    sim.step(1);
    let events = sim.take_events();
    assert_eq!(names(&events), ["fracture", "hit"], "{events:?}");
    let EventKind::Fracture {
        target: broken,
        limb,
        zone,
        point,
    } = one(&events, "fracture")
    else {
        panic!("{:?}", names(&events))
    };
    assert_eq!(broken, target);
    assert_eq!(limb, Limb::LegRight);
    assert_eq!(zone, "leg_right");
    assert!(
        close(point[0], 0.105, 1e-3) && close(point[1], 0.4, 0.01),
        "{point:?}"
    );
    // The thigh's front is 12 cm before its axis, the bone's 3 cm: 9 cm in.
    assert!(close(point[2], -10.0 + 0.03, 0.006), "{point:?}");
    let EventKind::Hit {
        target: hit,
        zone: hit_zone,
        depth_m,
        ..
    } = one(&events, "hit")
    else {
        panic!("{:?}", names(&events))
    };
    assert_eq!(hit, Some(target));
    assert_eq!(hit_zone.as_deref(), Some("leg_right"));
    assert!(depth_m.is_some_and(|d| close(d, 0.2, 0.004)), "{depth_m:?}");
    // In that tick: the leg's function is gone at once and the body is on the ground, at
    // the prone notch (up on the elbows, where `stance: "prone"` goes), as a fall would
    // put it, not at the stance's own pace.
    let limbs: Limbs = sim.body(target).unwrap().limbs;
    assert_eq!(
        (limbs.leg_right, limbs.leg_left, limbs.arms()),
        (0.0, 1.0, 1.0)
    );
    assert!(limbs.is_broken(Limb::LegRight));
    assert!(!limbs.is_broken(Limb::LegLeft));
    assert_eq!(limbs.broken(), vec![Limb::LegRight]);
    assert_eq!(limbs.rise_ceiling(), Some(0.2));
    assert_eq!(upright(&sim, target), (0.2, true));
    assert_eq!(sim.body(target).unwrap().posture.stance(), Stance::Prone);
    assert_eq!(sim.body(target).unwrap().posture.speed_share(), 0.25);
    // The health lost what the round left in the thigh, 0.6 of the thorax's share: 1710 J
    // at the muzzle's energy less the 10 m of flight, times 0.05 times 0.6.
    let h = sim
        .world()
        .entity(target)
        .unwrap()
        .health()
        .unwrap()
        .current;
    assert!(h > 48.0 && h < 50.0, "{h}");

    // It cannot stand up again: asked to stand, to jump and to climb the ladder, it stays
    // where it is, and it crawls at the leg-wound rule: a quarter of the walking speed for
    // the prone notch, a quarter of that for the leg with no function left.
    // (A press of `jump` while prone asks for standing tall, as `stance: "stand"` does.)
    sim.set_input(
        target,
        Input {
            stance: Stance::Prone,
            stance_adjust: 1,
            jump: true,
            forward: 1.0,
            run: true,
            ..Input::default()
        },
    )
    .unwrap();
    let start = sim.world().entity(target).unwrap().position;
    for _ in 0..180 {
        sim.step(1);
        assert_eq!(
            upright(&sim, target),
            (0.2, true),
            "it stays on the ground at the prone notch"
        );
    }
    sim.take_events();
    // The stored input climbed the ladder as it was asked; the body did not follow.
    let asked = sim.input(target).unwrap();
    assert_eq!((asked.stance, asked.stance_height), (Stance::Stand, 1.0));
    let v = sim.body(target).unwrap().velocity;
    let speed = (v[0] * v[0] + v[2] * v[2]).sqrt();
    assert!(close(speed, 1.6 * 0.25 * 0.25, 1e-6), "{speed}");
    let end = sim.world().entity(target).unwrap().position;
    let (dx, dz) = (end[0] - start[0], end[2] - start[2]);
    let gone = (dx * dx + dz * dz).sqrt();
    assert!(
        close(gone, 180.0 * (1.0 / 60.0) * 0.1, 0.02),
        "{gone} from {start:?}"
    );
    assert_eq!(end[1], 0.0, "it crawls on the ground");
}

#[test]
fn a_round_through_the_thigh_outside_the_bone_costs_the_limb_its_share_only() {
    // 7 cm off the leg's axis: inside the thigh (12 cm wide), 4 cm outside the femur (3 cm).
    // The chord is 19.5 cm; a round with 25 cm of depth goes through and leaves 78 % of it.
    let mut w = range();
    let gun = add_gun(&mut w, [0.105 + 0.07, 0.0, 0.0], m855(0.25), 0.4);
    let target = add_body(&mut w, [0.0, 0.0, -10.0], Some(bones(50.0)));
    let (sim, events) = shoot(w, gun, 0.0, 0.0);
    assert_eq!(names(&events), ["penetrate", "hit"], "{events:?}");
    let EventKind::Penetrate {
        target: through,
        zone,
        thickness_m,
        ..
    } = one(&events, "penetrate")
    else {
        panic!("{:?}", names(&events))
    };
    assert_eq!(through, target);
    assert_eq!(zone.as_deref(), Some("leg_right"));
    assert!(close(thickness_m, 0.195, 0.004), "{thickness_m}");
    let limbs = sim.body(target).unwrap().limbs;
    assert!(
        close(limbs.leg_right, 1.0 - 0.195 / 0.25, 0.01),
        "{limbs:?}"
    );
    assert!(!limbs.any_broken(), "the bone is whole");
    assert_eq!(limbs.rise_ceiling(), None);
    assert_eq!(upright(&sim, target), (1.0, true), "still standing");
}

#[test]
fn a_round_below_the_threshold_leaves_the_bone_whole_however_much_function_it_costs() {
    // A 45 J round (150 m/s) along the femur reaches it with 25 J left: under 50. It stops
    // in the thigh, so the leg loses all it had by the depth rule, as a round without a
    // bone ever did: but nothing is broken, and the character stands on its spent leg.
    let mut slow = m855(0.2);
    slow.muzzle_velocity_mps = 150.0;
    let mut w = range();
    let gun = add_gun(&mut w, [0.105, 0.0, 0.0], slow.clone(), 0.4);
    let target = add_body(&mut w, [0.0, 0.0, -10.0], Some(bones(50.0)));
    let (sim, events) = shoot(w, gun, 0.0, 0.0);
    assert_eq!(names(&events), ["hit"], "{events:?}");
    let EventKind::Hit {
        target: hit,
        zone,
        depth_m,
        ..
    } = one(&events, "hit")
    else {
        panic!("{:?}", names(&events))
    };
    assert_eq!(hit, Some(target));
    assert_eq!(zone.as_deref(), Some("leg_right"));
    assert!(depth_m.is_some_and(|d| close(d, 0.2, 0.004)), "{depth_m:?}");
    let limbs = sim.body(target).unwrap().limbs;
    assert_eq!(limbs.leg_right, 0.0, "all of its depth spent there");
    assert!(!limbs.is_broken(Limb::LegRight), "but the bone is whole");
    assert_eq!(limbs.broken(), Vec::<Limb>::new());
    assert_eq!(limbs.rise_ceiling(), None);
    assert_eq!(
        upright(&sim, target),
        (1.0, true),
        "a spent leg is not a broken one"
    );
    assert_eq!(sim.body(target).unwrap().posture.stance(), Stance::Stand);
    // The same slow round where the zone has no threshold: any round that reaches the bone.
    let mut w = range();
    let gun = add_gun(&mut w, [0.105, 0.0, 0.0], slow, 0.4);
    let target = add_body(&mut w, [0.0, 0.0, -10.0], Some(bones_any()));
    let (sim, events) = shoot(w, gun, 0.0, 0.0);
    assert_eq!(names(&events), ["fracture", "hit"], "{events:?}");
    let limbs = sim.body(target).unwrap().limbs;
    assert_eq!(limbs.leg_right, 0.0);
    assert!(limbs.is_broken(Limb::LegRight));
    assert_eq!(upright(&sim, target), (0.2, true));
}

/// A character with a rifle (1 mrad of dispersion) and hit zones at the origin, facing north,
/// in a running simulation; the post's gun east of it can wound its right arm (a round west
/// along the arm, 1.1 m up).
fn shooter(zones: HitZones) -> (Sim, EntityId, EntityId) {
    let mut w = range();
    let id = w
        .add_entity(EntityDraft {
            name: "Shooter".into(),
            components: vec![
                Component::Character(crate::common::at_rest(Character::default())),
                Component::Health(Health::default()),
                Component::HitZones(zones),
                Component::Launcher(Launcher {
                    dispersion_mrad: 1.0,
                    rate_s: 0.1,
                    magazine: 30,
                    sound_range_m: 0.0,
                    ..Launcher::default()
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let arm_gun = add_gun(&mut w, [3.216, 0.0, 0.0], m855(0.05), 1.1);
    let mut sim = Sim::new(w).unwrap();
    for _ in 0..10 {
        sim.step(1);
    }
    sim.take_events();
    (sim, id, arm_gun)
}

/// Fires `gun` at the shooter and lets the round arrive; the events, without the shot's own.
fn wound(sim: &mut Sim, gun: EntityId) -> Vec<Event> {
    sim.fire(gun, Some(90.0), Some(0.0)).unwrap();
    for _ in 0..60 {
        sim.step(1);
    }
    sim.take_events()
}

#[test]
fn a_broken_arm_takes_the_aim_and_widens_the_shots_as_a_disabled_arm_does() {
    // A round west along the right arm's axis: into the upper arm (5.4 cm wide) at its
    // surface, it meets the humerus (1.35 cm wide) 4 cm in with a fifth of its 5 cm of depth
    // left, so about 320 J: broken. The body stands: an arm carries no weight.
    let (mut sim, id, arm_gun) = shooter(bones(50.0));
    let events = wound(&mut sim, arm_gun);
    assert_eq!(names(&events), ["fracture", "hit"], "{events:?}");
    let EventKind::Fracture { limb, zone, .. } = one(&events, "fracture") else {
        panic!("{:?}", names(&events))
    };
    assert_eq!((limb, zone.as_str()), (Limb::ArmRight, "arm_right"));
    let limbs = sim.body(id).unwrap().limbs;
    assert_eq!((limbs.arm_right, limbs.arms()), (0.0, 0.0));
    assert!(limbs.is_broken(Limb::ArmRight));
    assert!(!limbs.may_aim(), "the aim is taken");
    assert_eq!(limbs.spread_share(), 3.0, "twice as wide more");
    assert_eq!(limbs.speed_share(), 1.0, "the legs are sound");
    assert_eq!(
        upright(&sim, id),
        (1.0, true),
        "a broken arm does not drop the body"
    );
    assert_eq!(limbs.rise_ceiling(), None);

    // The same shot by a sound shooter and by this one, both holding `aiming`: the same draw
    // in a cone twelve times as wide, as for an arm a round disabled without a bone.
    let shot = |sim: &mut Sim, shooter: EntityId| {
        sim.set_input(
            shooter,
            Input {
                fire: true,
                aiming: true,
                ..Input::default()
            },
        )
        .unwrap();
        sim.step(1);
        sim.take_events();
        let p = sim.projectiles().first().unwrap();
        let [vx, _, vz] = p.velocity;
        vx / vz.abs() * 1000.0
    };
    let (mut sound, id, _) = shooter(HitZones::default());
    let sound_mrad = shot(&mut sound, id);
    assert!(
        sound_mrad.abs() > 1e-3 && sound_mrad.abs() < 0.25,
        "the draw's yaw part is within a cone of 0.25 mrad: {sound_mrad}"
    );
    let wounded_mrad = shot(&mut sim, id);
    let ratio = wounded_mrad / sound_mrad;
    assert!(
        ratio > 11.9 && ratio < 12.1,
        "{ratio} ({sound_mrad}, {wounded_mrad})"
    );
}

#[test]
fn the_same_shots_give_the_same_hash_at_every_tick_and_the_bone_is_part_of_it() {
    /// A shooter lying down (prone by input) whose right thigh takes the round at tick 3.
    fn play() -> (Sim, EntityId, Vec<u64>) {
        let mut w = range();
        // The thigh of a body lying face down: 6.3 cm to the right of its axis, 18 cm up.
        let gun = add_gun(&mut w, [0.063, 0.0, 0.0], m855(0.2), 0.18);
        let target = add_body(&mut w, [0.0, 0.0, -10.0], Some(bones(50.0)));
        let mut sim = Sim::new(w).unwrap();
        sim.set_input(
            target,
            Input {
                stance: Stance::Prone,
                ..Input::default()
            },
        )
        .unwrap();
        for _ in 0..200 {
            sim.step(1);
        }
        sim.take_events();
        assert_eq!(upright(&sim, target), (0.2, true));
        let mut hashes = Vec::new();
        for i in 0..120u64 {
            if i == 3 {
                sim.fire(gun, Some(0.0), Some(0.0)).unwrap();
            }
            sim.step(1);
            hashes.push(sim.state_hash());
        }
        (sim, target, hashes)
    }
    let (a, id_a, hashes_a) = play();
    let (b, id_b, hashes_b) = play();
    assert_eq!(hashes_a, hashes_b, "the same shots, the same bits");
    assert_eq!(
        (
            a.body(id_a).unwrap().limbs,
            a.body(id_a).unwrap().posture,
            a.world().entity(id_a).unwrap().health().unwrap().current
        ),
        (
            b.body(id_b).unwrap().limbs,
            b.body(id_b).unwrap().posture,
            b.world().entity(id_b).unwrap().health().unwrap().current
        )
    );
    assert!(a.body(id_a).unwrap().limbs.is_broken(Limb::LegRight));
    // The hash moved from the tick before the round arrived to the tick after it.
    assert_ne!(hashes_a[3], hashes_a[2]);
}

#[test]
fn a_round_that_breaks_up_in_a_thigh_goes_on_and_breaks_its_bone() {
    // Where fragmentation (2026-12-01) and bones (the same day) meet: the same shot as
    // above, by a launcher whose round breaks up after 12 cm of tissue (the recommended
    // block of an M855). At 10 m the round is faster than 823 m/s, so it always breaks:
    // 12 cm in, at the thigh's axis, which is inside the femur. Up to the break it leaves
    // its energy as ever; the point goes on from there as the round it was, with 60 % of
    // what is left, and its way from the break lies in the bone: it breaks it, with a
    // `fracture` event, and the leg is gone and the body prone as above.
    let block = Fragmentation {
        reliable_above_mps: 823.0,
        none_below_mps: 762.0,
        after_depth_m: 0.12,
        fragments: 4,
        point_share: 0.6,
        spread_m: 0.07,
        fragment_depth_m: 0.08,
    };
    let play = || {
        let mut launcher = m855(0.2);
        launcher.fragmentation = Some(block.clone());
        let mut w = range();
        let gun = add_gun(&mut w, [0.105, 0.0, 0.0], launcher, 0.4);
        let target = add_body(&mut w, [0.0, 0.0, -10.0], Some(bones(50.0)));
        let (sim, events) = shoot(w, gun, 0.0, 0.0);
        (sim, events, target)
    };
    let (sim, events, target) = play();
    let mut sorted = names(&events);
    sorted.sort_unstable();
    assert_eq!(sorted, vec!["fracture", "fragment", "hit"], "{events:?}");
    assert_eq!(names(&events).last(), Some(&"hit"), "{events:?}");
    let EventKind::Fragment {
        target: broken_in,
        zone,
        point: break_point,
        fragments,
        zones,
        ..
    } = one(&events, "fragment")
    else {
        panic!("{:?}", names(&events))
    };
    assert_eq!(broken_in, target);
    assert_eq!(zone, "leg_right");
    assert_eq!(fragments, 4);
    // The thigh's front is 12 cm before its axis, so the break is at the axis.
    assert!(close(break_point[2], -10.0, 1e-3), "{break_point:?}");
    assert_eq!(zones.len(), 4);
    for gone in &zones {
        assert_eq!(
            gone.first().map(String::as_str),
            Some("leg_right"),
            "{gone:?}"
        );
    }
    let EventKind::Fracture {
        target: broken,
        limb,
        point,
        ..
    } = one(&events, "fracture")
    else {
        panic!("{:?}", names(&events))
    };
    assert_eq!((broken, limb), (target, Limb::LegRight));
    assert!(
        close(point[0], 0.105, 1e-3)
            && close(point[1], 0.4, 0.01)
            && close(point[2], break_point[2], 1e-3),
        "the bone is broken where the round broke: {point:?}"
    );
    let EventKind::Hit {
        target: hit,
        zone: hit_zone,
        depth_m,
        ..
    } = one(&events, "hit")
    else {
        panic!("{:?}", names(&events))
    };
    assert_eq!(
        (hit, hit_zone.as_deref()),
        (Some(target), Some("leg_right"))
    );
    assert!(
        depth_m.is_some_and(|d| close(d, 0.08, 0.004)),
        "{depth_m:?}"
    );
    let limbs = sim.body(target).unwrap().limbs;
    assert_eq!(
        (limbs.leg_right, limbs.broken()),
        (0.0, vec![Limb::LegRight])
    );
    assert_eq!(upright(&sim, target), (0.2, true));
    let h = sim
        .world()
        .entity(target)
        .unwrap()
        .health()
        .unwrap()
        .current;
    assert!(h > 40.0 && h < 52.0, "{h}");
    // The same shot twice: the same events and the same hash.
    let (again, events_b, _) = play();
    assert_eq!(names(&events_b), names(&events));
    assert_eq!(again.state_hash(), sim.state_hash());
}
