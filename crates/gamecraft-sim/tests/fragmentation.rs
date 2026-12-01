//! A round that breaks up in a body (`docs/design/ballistics.md`, *Bodies*): a launcher's
//! `fragmentation` block. A fast round breaks after so much tissue and its base spreads
//! through the zones round about, each piece leaving its energy as a round does; a slow one
//! holds together; between the two the chance rises with the speed; nothing is lost and
//! nothing double-counted; the same shot is the same every time.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_sim::{Event, EventKind, Sim};
use gamecraft_world::{
    Character, Component, EntityDraft, EntityId, Fragmentation, Health, HitZones, Launcher, World,
};

/// The numbers of a 5.56 M193 in gelatin (Fackler): point-forward for 12 cm, then the break.
fn m193_block() -> Fragmentation {
    Fragmentation {
        reliable_above_mps: 823.0,
        none_below_mps: 762.0,
        after_depth_m: 0.12,
        fragments: 4,
        point_share: 0.6,
        spread_m: 0.07,
        fragment_depth_m: 0.08,
    }
}

/// An M193: 55 gr, no spread, 25 cm of depth in tissue, that breaks up when `block` is given;
/// `muzzle` metres per second.
fn m193(muzzle: f64, block: Option<Fragmentation>) -> Launcher {
    Launcher {
        muzzle_velocity_mps: muzzle,
        mass_kg: 0.00356,
        ballistic_coefficient: 107.0,
        dispersion_mrad: 0.0,
        rate_s: 0.1,
        magazine: 30,
        reload_s: 2.5,
        damage_per_joule: 0.05,
        muzzle_height_m: 1.5,
        max_flight_s: 10.0,
        sound_range_m: 0.0,
        diameter_mm: Some(5.7),
        tissue_depth_m: Some(0.25),
        fragmentation: block,
        ..Launcher::default()
    }
}

/// A big flat world (1024 m) without wind.
fn range(seed: u64) -> World {
    let mut w = World::new("range", seed);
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

/// Someone with hit zones at `position`, facing north.
fn add_body(w: &mut World, position: [f64; 3]) -> EntityId {
    w.add_entity(EntityDraft {
        name: "Target".into(),
        position,
        components: vec![
            Component::Character(Character::default()),
            Component::Health(Health::default()),
            Component::HitZones(HitZones::default()),
        ],
        ..EntityDraft::default()
    })
    .unwrap()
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

fn health(sim: &Sim, id: EntityId) -> f64 {
    sim.world().entity(id).unwrap().health().unwrap().current
}

fn close(a: f64, b: f64, within: f64) -> bool {
    (a - b).abs() <= within
}

/// The thorax is a sphere 37.8 cm wide, centred 1.404 m over the feet and on the body's axis.
const THORAX_M: f64 = 1.404;

#[test]
fn a_fast_round_breaks_in_the_thorax_after_12_cm_and_leaves_all_it_has_there() {
    let mut w = range(11);
    let gun = add_gun(
        &mut w,
        [0.0, 0.0, 0.0],
        m193(900.0, Some(m193_block())),
        THORAX_M,
    );
    let target = add_body(&mut w, [0.0, 0.0, -10.0]);
    let (sim, events) = shoot(w, gun, 0.0, 0.0);
    let EventKind::Fragment {
        target: broke,
        shooter,
        zone,
        point,
        fragments,
        entry_speed_mps,
        speed_mps,
        zones,
        ..
    } = one(&events, "fragment")
    else {
        panic!("{:?}", names(&events))
    };
    assert_eq!(broke, target);
    assert_eq!(shooter, gun);
    assert_eq!(zone, "thorax");
    // 12 cm behind the thorax's front surface, 18.9 cm before the body's axis.
    assert!(
        close(point[2], -10.0 + 0.189 - 0.12, 1e-5) && close(point[1], THORAX_M, 0.01),
        "{point:?}"
    );
    assert_eq!(fragments, 4);
    // Every fragment stayed in the thorax: 8 cm of path at most, 7 cm wide at the end of it.
    assert_eq!(zones, vec![vec!["thorax".to_string()]; 4]);
    // It went in at about 880 m/s (ten metres of air) and had 48 % of its energy left at the
    // break.
    assert!(
        entry_speed_mps > 860.0 && entry_speed_mps < 900.0,
        "{entry_speed_mps}"
    );
    assert!(
        close(speed_mps / entry_speed_mps, 0.52f64.sqrt(), 1e-9),
        "{speed_mps} {entry_speed_mps}"
    );
    // The point went on with 60 % of that and its 13 cm of depth left, and stopped there.
    let EventKind::Hit {
        target: hit,
        zone: hit_zone,
        depth_m,
        point: at,
        energy_j,
        ..
    } = one(&events, "hit")
    else {
        panic!("{:?}", names(&events))
    };
    assert_eq!(hit, Some(target));
    assert_eq!(hit_zone.as_deref(), Some("thorax"));
    assert!(
        depth_m.is_some_and(|d| close(d, 0.13, 0.002)),
        "{depth_m:?}"
    );
    // (A `hit` is where the round entered the zone it stopped in, and how far it went in:
    // for the point that is the break itself.)
    assert!(close(at[2], point[2], 1e-5), "{at:?}");
    let at_break = 0.5 * 0.00356 * speed_mps * speed_mps;
    assert!(
        close(energy_j, 0.6 * at_break, 1e-6),
        "{energy_j} {at_break}"
    );
    assert_eq!(names(&events), ["fragment", "hit"]);
    assert!(sim.projectiles().is_empty());
    // Nothing left the body: the thorax (damage 1) took everything the round came in with.
    let e_entry = 0.5 * 0.00356 * entry_speed_mps * entry_speed_mps;
    let h = health(&sim, target);
    assert!(h > 20.0 && h < 40.0, "{h}");
    assert!(
        close(h, 100.0 - e_entry * 0.05, 1e-6),
        "{h} against {}",
        100.0 - e_entry * 0.05
    );
}

#[test]
fn the_point_goes_on_through_a_leg_with_what_is_left_and_the_fragments_stay_in_it() {
    let mut w = range(11);
    // Along the line of the right leg, 24 cm wide: the break is at its middle.
    let gun = add_gun(
        &mut w,
        [0.105, 0.0, 0.0],
        m193(900.0, Some(m193_block())),
        0.4,
    );
    let target = add_body(&mut w, [0.0, 0.0, -10.0]);
    let (sim, events) = shoot(w, gun, 0.0, 0.0);
    assert_eq!(names(&events), ["fragment", "penetrate", "hit"]);
    let EventKind::Fragment {
        target: broke,
        zone,
        point,
        fragments,
        entry_speed_mps,
        speed_mps,
        zones,
        ..
    } = one(&events, "fragment")
    else {
        panic!("{:?}", names(&events))
    };
    assert_eq!(broke, target);
    assert_eq!(zone, "leg_right");
    assert!(
        close(point[2], -10.0, 0.003) && close(point[0], 0.105, 0.003),
        "{point:?}"
    );
    assert_eq!(fragments, 4);
    assert_eq!(zones, vec![vec!["leg_right".to_string()]; 4]);
    // The point went on through the other 12 cm of the leg, from where it broke.
    let EventKind::Penetrate {
        target: through,
        zone: on,
        material,
        point: from,
        exit,
        thickness_m,
        entry_speed_mps: in_speed,
        entry_energy_j,
        speed_mps: out_speed,
        energy_j: out_energy,
        ..
    } = one(&events, "penetrate")
    else {
        panic!("{:?}", names(&events))
    };
    assert_eq!(through, target);
    assert_eq!(on.as_deref(), Some("leg_right"));
    assert_eq!(material, None);
    assert!(close(from[2], point[2], 1e-5), "{from:?}");
    assert!(close(exit[2], -10.12, 0.003), "{exit:?}");
    assert!(close(thickness_m, 0.12, 0.003), "{thickness_m}");
    let at_break = 0.5 * 0.00356 * speed_mps * speed_mps;
    assert!(
        close(entry_energy_j, 0.6 * at_break, 1e-6),
        "{entry_energy_j}"
    );
    assert!(
        close(in_speed, 0.6f64.sqrt() * speed_mps, 1e-6),
        "{in_speed}"
    );
    // Of the point's energy it left the share of its path: 12 cm of the 13 it had left.
    let kept = 1.0 - thickness_m / 0.13;
    assert!(
        close(out_energy / entry_energy_j, kept, 1e-6),
        "{out_energy} of {entry_energy_j} through {thickness_m} (speed {speed_mps}, entry \
         {entry_speed_mps}, in {in_speed}, out {out_speed})"
    );
    assert!(
        close(out_speed / in_speed, kept.sqrt(), 1e-6),
        "{out_speed}"
    );
    // The rest flew on into the ground.
    let EventKind::Hit { target: hit, .. } = one(&events, "hit") else {
        panic!("{:?}", names(&events))
    };
    assert_eq!(hit, None);
    // The leg: the 48 % of its depth before the break, the point's 12 cm and four fragments
    // that each spent their whole depth in it: it is disabled.
    let limbs = sim.body(target).unwrap().limbs;
    assert_eq!(
        (
            limbs.leg_right,
            limbs.leg_left,
            limbs.arm_left,
            limbs.arm_right
        ),
        (0.0, 1.0, 1.0, 1.0)
    );
    // Energy: what the leg took (0.6 of the damage) and what left is what came in.
    let e_entry = 0.5 * 0.00356 * entry_speed_mps * entry_speed_mps;
    let h = health(&sim, target);
    let taken = (100.0 - h) / 0.05 / 0.6;
    assert!(
        close(taken + out_energy, e_entry, 1e-6),
        "{taken} + {out_energy} against {e_entry}"
    );
    // A little under a quarter of the round stayed in the leg's fragments.
    assert!(h > 50.0 && h < 65.0, "{h}");
}

#[test]
fn a_slow_round_holds_together_and_between_the_two_speeds_the_chance_rises() {
    // The body half a metre from the muzzle, so the round enters at about its muzzle speed.
    let breaks = |seed: u64, muzzle: f64| {
        let mut w = range(seed);
        let gun = add_gun(
            &mut w,
            [0.0, 0.0, 0.0],
            m193(muzzle, Some(m193_block())),
            THORAX_M,
        );
        add_body(&mut w, [0.0, 0.0, -0.5]);
        let (sim, events) = shoot(w, gun, 0.0, 0.0);
        assert!(sim.projectiles().is_empty());
        assert!(of_kind(&events, "hit").len() == 1, "{events:?}");
        events.iter().any(|e| e.kind.name() == "fragment")
    };
    for seed in 0..300 {
        assert!(!breaks(seed, 700.0), "seed {seed}: 700 m/s never breaks");
    }
    for seed in 0..300 {
        assert!(
            breaks(seed, 990.0),
            "seed {seed}: the muzzle speed always breaks"
        );
    }
    // 790 m/s: the ramp from 762 to 823 says 0.46. Over a thousand seeds the count is within
    // four standard deviations of that (the draws are seeded, so this is a fixed number).
    let p: f64 = (790.0 - 762.0) / (823.0 - 762.0);
    let n = (0..1000u64).filter(|s| breaks(*s, 790.0)).count();
    let sd = (1000.0 * p * (1.0 - p)).sqrt();
    assert!(
        (n as f64 - 1000.0 * p).abs() <= 4.0 * sd,
        "{n} of 1000 broke at 790 m/s; the ramp says {} +- {}",
        1000.0 * p,
        4.0 * sd
    );
}

#[test]
fn the_same_shot_twice_gives_the_same_events_and_hash() {
    let play = || {
        let mut w = range(23);
        let gun = add_gun(
            &mut w,
            [0.105, 0.0, 0.0],
            m193(900.0, Some(m193_block())),
            0.4,
        );
        let target = add_body(&mut w, [0.0, 0.0, -10.0]);
        let mut sim = Sim::new(w).unwrap();
        let mut hashes = Vec::new();
        let mut all = Vec::new();
        sim.fire(gun, Some(0.0), Some(0.0)).unwrap();
        for _ in 0..660 {
            sim.step(1);
            all.extend(sim.take_events());
            hashes.push(sim.state_hash());
            if sim.projectiles().is_empty() && sim.tick() > 1 {
                break;
            }
        }
        (
            hashes,
            serde_json::to_string(&all).unwrap(),
            health(&sim, target),
            sim.body(target).unwrap().limbs,
        )
    };
    let (a, events_a, health_a, limbs_a) = play();
    let (b, events_b, health_b, limbs_b) = play();
    assert_eq!(a, b);
    assert_eq!(events_a, events_b);
    assert_eq!((health_a, limbs_a), (health_b, limbs_b));
    // The point flew on for some ticks after the break, hashed with the mark of a broken round.
    assert!(a.len() > 4, "{}", a.len());
    assert!(events_a.contains("\"fragment\""), "{events_a}");
}

#[test]
fn a_round_of_a_launcher_without_the_block_is_the_round_it_always_was() {
    let run = |block: Option<Fragmentation>, speed: f64| {
        let mut w = range(11);
        let gun = add_gun(&mut w, [0.0, 0.0, 0.0], m193(speed, block), THORAX_M);
        let target = add_body(&mut w, [0.0, 0.0, -10.0]);
        let (sim, events) = shoot(w, gun, 0.0, 0.0);
        (
            names(&events),
            health(&sim, target).to_bits(),
            serde_json::to_string(&events).unwrap(),
        )
    };
    let plain = run(None, 150.0);
    let quiet = run(Some(m193_block()), 150.0);
    // A round far below `none_below_mps` with the block is the round without it, event for
    // event.
    assert_eq!(plain, quiet);
    assert_eq!(plain.0, vec!["hit"]);
}
