//! Plates that wear (`docs/design/ballistics.md`, *Plates wear*): a plate of a material that
//! declares `wear` keeps the damage of the hits it took as state of the simulation, a later hit
//! inside the damaged area meets what is left of it, a plate that absorbed the energy its
//! material names fails, and a plate whose material does not wear stops every round as it did.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_sim::{Event, EventKind, Sim, WornPlate};
use gamecraft_world::{
    Character, Component, EntityDraft, EntityId, Health, Launcher, Material, Plate, PlateFacing,
    Plates, Wear, World,
};

/// A ceramic tile that wears: a hit takes a hundredth of a millimetre of effective thickness
/// off per joule within 25 mm of where it landed (a rifle round at 10 m, about 1670 J, takes
/// 16.7 mm off a 20 mm plate), and it never fails as a whole.
fn ceramic_wear() -> Wear {
    Wear {
        radius_m: 0.025,
        loss_m_per_j: 1e-5,
        fails_after_j: None,
    }
}

fn material(resistance_mpa: f64, wear: Option<Wear>) -> Material {
    Material {
        spall: None,
        effect: None,
        resistance_mpa,
        hard: true,
        ricochet_deg: 0.0,
        deflect_mrad_per_m: 0.0,
        density_kg_m3: None,
        wear,
    }
}

/// A big flat world (1024 m) without wind: ceramic that wears, the same ceramic that fails
/// after 2500 J in all, and steel that does not wear.
fn range() -> World {
    let mut w = World::new("range", 11);
    w.terrain = Some(gamecraft_world::Terrain {
        size_m: 1024.0,
        cell_m: 4.0,
        source: gamecraft_world::TerrainSource::Flat { height_m: 0.0 },
        ..gamecraft_world::Terrain::default()
    });
    w.environment.wind_speed_mps = 0.0;
    w.materials
        .insert("ceramic".into(), material(5000.0, Some(ceramic_wear())));
    w.materials.insert(
        "ceramic_fails".into(),
        material(
            5000.0,
            Some(Wear {
                fails_after_j: Some(2500.0),
                ..ceramic_wear()
            }),
        ),
    );
    w.materials
        .insert("sheet_steel".into(), material(5400.0, None));
    w
}

/// An M855: 62 gr at 922 m/s, with a steel tip (a penetrator of 0.6), no spread, going 25 cm
/// through tissue.
fn m855() -> Launcher {
    Launcher {
        muzzle_velocity_mps: 922.0,
        mass_kg: 0.00402,
        ballistic_coefficient: 135.0,
        dispersion_mrad: 0.0,
        rate_s: 0.1,
        magazine: 30,
        reload_s: 2.5,
        damage_per_joule: 0.05,
        muzzle_height_m: 1.4,
        max_flight_s: 10.0,
        sound_range_m: 0.0,
        diameter_mm: Some(5.7),
        penetrator: 0.6,
        tissue_depth_m: Some(0.25),
        ..Launcher::default()
    }
}

/// A gun post at `at`, its bore 1.4 m high over it, that fires north at the thorax of a
/// soldier 10 m away.
fn add_gun(w: &mut World, at: [f64; 3]) -> EntityId {
    w.add_entity(EntityDraft {
        name: "gun".into(),
        position: at,
        components: vec![Component::Launcher(m855())],
        ..EntityDraft::default()
    })
    .unwrap()
}

/// Someone at `position` facing `facing_deg` who wears `plates`.
fn add_body(w: &mut World, position: [f64; 3], facing_deg: f64, plates: Plates) -> EntityId {
    w.add_entity(EntityDraft {
        name: "Target".into(),
        position,
        rotation_y_deg: facing_deg,
        components: vec![
            Component::Character(Character::default()),
            Component::Health(Health::default()),
            Component::Plates(plates),
        ],
        ..EntityDraft::default()
    })
    .unwrap()
}

fn a_plate(zone: &str, facing: PlateFacing, material: &str, thickness_m: f64) -> Plate {
    Plate {
        zone: zone.into(),
        facing: facing.into(),
        material: material.into(),
        thickness_m,
        ..Plate::default()
    }
}

/// A soldier 10 m north of the origin facing the gun, a 20 mm plate of `material` over the
/// front of the thorax.
fn add_target(w: &mut World, material: &str) -> EntityId {
    add_body(
        w,
        [0.0, 0.0, -10.0],
        180.0,
        Plates {
            plates: vec![a_plate("thorax", PlateFacing::Front, material, 0.02)],
        },
    )
}

/// Fires one round from `gun`, steps until its flight ended and the launcher is ready again
/// for the next shot (its `rate_s`): every event, in order.
fn shoot(sim: &mut Sim, gun: EntityId) -> Vec<Event> {
    let from = sim.tick();
    sim.fire(gun, Some(0.0), Some(0.0)).unwrap();
    let mut all = Vec::new();
    loop {
        sim.step(1);
        all.extend(sim.take_events());
        if sim.projectiles().is_empty() && sim.tick() >= from + 7 {
            break;
        }
    }
    all
}

/// Whether `a` is `b` to within a quarter of a percent: the chord through a plate a
/// centimetre off the body's axis runs 0.15 percent longer than its thickness (the shell is
/// round), so what is left of the round is known to that share, not to the bit.
fn about(a: f64, b: f64) -> bool {
    (a - b).abs() <= 2.5e-3 * b.abs()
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

struct Hit {
    plate: Option<String>,
    wear: Option<f64>,
    failed: Option<bool>,
    energy_j: f64,
    depth_m: Option<f64>,
    zone: Option<String>,
}

/// The `hit` of `events`: the plate it stopped in, if any, with that plate's wear after the
/// hit and whether it failed.
fn the_hit(events: &[Event]) -> Hit {
    let EventKind::Hit {
        plate,
        plate_wear,
        plate_failed,
        energy_j,
        depth_m,
        zone,
        ..
    } = one(events, "hit")
    else {
        panic!("{:?}", names(events))
    };
    Hit {
        plate,
        wear: plate_wear,
        failed: plate_failed,
        energy_j,
        depth_m,
        zone,
    }
}

/// The one plate of the target as the simulation keeps it.
fn the_plate(sim: &Sim, target: EntityId) -> WornPlate<'_> {
    let plates = sim.worn_plates(target);
    assert_eq!(plates.len(), 1, "{plates:?}");
    plates.into_iter().next().unwrap()
}

fn front_mm2() -> f64 {
    gamecraft_sim::penetrate::front_mm2(5.7)
}

/// The specific energy of a round of `energy_j` at the plate, J/mm2: the rule of *Materials*.
fn specific(energy_j: f64) -> f64 {
    energy_j * 0.6 / front_mm2()
}

/// The depth a round of `energy_j` stops at in 5000 MPa: its specific energy over `R`.
fn depth_in_ceramic(energy_j: f64) -> f64 {
    specific(energy_j) / 5000.0
}

fn close(a: f64, b: f64, within: f64) -> bool {
    (a - b).abs() <= within
}

#[test]
fn a_plate_wears_where_it_is_hit_and_the_second_hit_at_that_spot_goes_through() {
    let mut w = range();
    let gun = add_gun(&mut w, [0.0, 0.0, 0.0]);
    let target = add_target(&mut w, "ceramic");
    let mut sim = Sim::new(w).unwrap();
    assert!(
        sim.worn_plates(target).is_empty(),
        "a fresh plate keeps no record"
    );

    // The first round: stopped by the whole thickness, and it leaves all it has in the plate.
    let events = shoot(&mut sim, gun);
    assert_eq!(names(&events), ["hit"], "{events:?}");
    let hit = the_hit(&events);
    assert_eq!(hit.plate.as_deref(), Some("ceramic"));
    assert_eq!(hit.failed, Some(false));
    let first_j = hit.energy_j;
    assert!(first_j > 1650.0 && first_j < 1690.0, "{first_j}");
    // About 39 J/mm2 against 5000 MPa: 7.9 mm into the plate.
    assert!(
        hit.depth_m
            .is_some_and(|d| close(d, depth_in_ceramic(first_j), 1e-15)),
        "{:?}",
        hit.depth_m
    );
    // It lost what its material says per joule, and nothing else.
    let lost = first_j * 1e-5;
    assert_eq!(hit.wear, Some(lost / 0.02), "{:?}", hit.wear);
    let worn = the_plate(&sim, target);
    assert_eq!(
        (worn.index, worn.zone, worn.material, worn.thickness_m),
        (0, "thorax", "ceramic", 0.02)
    );
    assert_eq!((worn.hits, worn.failed, worn.uniform), (1, false, 0.0));
    // The energy the plate absorbed is the round's loss: all of it.
    assert_eq!(worn.absorbed_j, first_j);
    assert_eq!(worn.wear, lost / 0.02);
    assert_eq!(worn.spots.len(), 1, "{:?}", worn.spots);
    let spot = worn.spots[0];
    assert_eq!(spot.lost_m, lost);
    // Where it landed: 1.4 m up a 1.8 m body, on its axis, 19 cm towards its front.
    assert!(close(spot.along, 1.4 / 1.8, 0.01), "{spot:?}");
    assert!(close(spot.right, 0.0, 1e-3), "{spot:?}");
    assert!(spot.front > 0.18, "{spot:?}");
    let h = health(&sim, target);
    assert!(close(h, 100.0 - first_j * 0.1 * 0.05, 1e-9), "{h}");

    // The second round, the same spot: 16.7 mm of the plate are gone, and it goes through the
    // 3.3 mm that are left with most of its energy, into the thorax, where it stops.
    let events = shoot(&mut sim, gun);
    assert_eq!(names(&events), ["penetrate", "hit"], "{events:?}");
    let EventKind::Penetrate {
        target: through,
        material,
        zone,
        entry_energy_j,
        energy_j: out_j,
        ..
    } = one(&events, "penetrate")
    else {
        panic!("{:?}", names(&events))
    };
    assert_eq!(through, target);
    assert_eq!(material.as_deref(), Some("ceramic"));
    assert_eq!(zone.as_deref(), Some("thorax"));
    // The rule of *Materials* on what is left of the plate: 20 mm less what the first round
    // took.
    let left_m = 0.02 - lost;
    let cost = 5000.0 * left_m;
    assert!(specific(entry_energy_j) > cost);
    let expected = entry_energy_j * (1.0 - cost / specific(entry_energy_j));
    assert!(about(out_j, expected), "{out_j} against {expected}");
    let hit = the_hit(&events);
    assert_eq!(
        hit.plate, None,
        "it stopped in the thorax, not in the plate"
    );
    assert_eq!((hit.wear, hit.failed), (None, None));
    assert_eq!(hit.zone.as_deref(), Some("thorax"));
    // It went its whole depth into the thorax.
    assert!(
        hit.depth_m.is_some_and(|d| close(d, 0.25, 1e-9)),
        "{:?}",
        hit.depth_m
    );
    let worn = the_plate(&sim, target);
    assert_eq!((worn.hits, worn.failed), (2, false));
    // What the plate took of the second round is what that round lost in it, and the total
    // is the sum of both.
    assert_eq!(worn.absorbed_j, first_j + (entry_energy_j - out_j));
    assert_eq!(worn.spots.len(), 2, "{:?}", worn.spots);
    assert_eq!(worn.spots[1].lost_m, (entry_energy_j - out_j) * 1e-5);
    // Through at that spot: the plate has nothing left there.
    assert_eq!(worn.wear, 1.0);
    let h = health(&sim, target);
    let into_thorax = out_j;
    assert!(
        close(h, 100.0 - first_j * 0.1 * 0.05 - into_thorax * 0.05, 1e-9),
        "{h}"
    );
}

#[test]
fn a_hit_outside_the_radius_meets_the_whole_thickness_and_one_inside_meets_what_is_left() {
    let mut w = range();
    let centre = add_gun(&mut w, [0.0, 0.0, 0.0]);
    let beside = add_gun(&mut w, [0.04, 0.0, 0.0]);
    let near = add_gun(&mut w, [0.01, 0.0, 0.0]);
    let target = add_target(&mut w, "ceramic");
    let mut sim = Sim::new(w).unwrap();

    // The centre of the plate.
    let events = shoot(&mut sim, centre);
    let first = the_hit(&events);
    assert_eq!(first.plate.as_deref(), Some("ceramic"));

    // 4 cm to the right: outside the 25 mm the first hit damaged, so it meets the whole
    // thickness and stops at the same depth as the first, by the same rule.
    let events = shoot(&mut sim, beside);
    assert_eq!(names(&events), ["hit"], "{events:?}");
    let hit = the_hit(&events);
    assert_eq!(hit.plate.as_deref(), Some("ceramic"));
    assert!(
        hit.depth_m
            .is_some_and(|d| close(d, depth_in_ceramic(hit.energy_j), 1e-15)),
        "{:?}",
        hit.depth_m
    );
    assert!(hit.wear.is_some_and(|v| v < 0.9), "{:?}", hit.wear);
    let worn = the_plate(&sim, target);
    assert_eq!(worn.spots.len(), 2, "{:?}", worn.spots);
    assert!(
        close(worn.spots[1].right.abs(), 0.04, 0.002),
        "{:?}",
        worn.spots[1]
    );
    // The plate's wear is the worst of its spots: both lost about the same.
    assert!(
        close(worn.wear, hit.energy_j * 1e-5 / 0.02, 1e-3),
        "{}",
        worn.wear
    );

    // 1 cm to the right: inside the first hit's 25 mm and outside the second's, so it meets
    // the 3.3 mm the first hit left there, and goes through.
    let events = shoot(&mut sim, near);
    assert_eq!(names(&events), ["penetrate", "hit"], "{events:?}");
    let EventKind::Penetrate {
        material,
        entry_energy_j,
        energy_j: out_j,
        ..
    } = one(&events, "penetrate")
    else {
        panic!("{:?}", names(&events))
    };
    assert_eq!(material.as_deref(), Some("ceramic"));
    let left_m = 0.02 - first.energy_j * 1e-5;
    let cost = 5000.0 * left_m;
    assert!(about(
        out_j,
        entry_energy_j * (1.0 - cost / specific(entry_energy_j))
    ));
    let worn = the_plate(&sim, target);
    assert_eq!(worn.hits, 3);
    assert_eq!(worn.spots.len(), 3);
    assert!(
        close(worn.spots[2].right.abs(), 0.01, 0.002),
        "{:?}",
        worn.spots[2]
    );
    assert_eq!(worn.spots[2].right.signum(), worn.spots[1].right.signum());
    assert_eq!(worn.wear, 1.0);
}

#[test]
fn a_plate_fails_after_the_energy_its_material_names_and_protects_no_more() {
    let mut w = range();
    let centre = add_gun(&mut w, [0.0, 0.0, 0.0]);
    let beside = add_gun(&mut w, [0.04, 0.0, 0.0]);
    let further = add_gun(&mut w, [0.08, 0.0, 0.0]);
    let target = add_target(&mut w, "ceramic_fails");
    let mut sim = Sim::new(w).unwrap();

    // 1670 J: under the 2500 J it takes to fail.
    let events = shoot(&mut sim, centre);
    let hit = the_hit(&events);
    assert_eq!(hit.plate.as_deref(), Some("ceramic_fails"));
    assert_eq!(hit.failed, Some(false));
    let first_j = hit.energy_j;

    // A second hit outside the first one's area: the whole thickness again, and the plate
    // has now taken 3340 J: it fails.
    let events = shoot(&mut sim, beside);
    assert_eq!(names(&events), ["plate_failed", "hit"], "{events:?}");
    let EventKind::PlateFailed {
        target: failed,
        zone,
        plate,
        absorbed_j,
        ..
    } = one(&events, "plate_failed")
    else {
        panic!("{:?}", names(&events))
    };
    assert_eq!(failed, target);
    assert_eq!(zone, "thorax");
    assert_eq!(plate, "ceramic_fails");
    let hit = the_hit(&events);
    assert_eq!(absorbed_j, first_j + hit.energy_j, "both hits, to the bit");
    assert!(absorbed_j >= 2500.0, "{absorbed_j}");
    assert_eq!(hit.plate.as_deref(), Some("ceramic_fails"));
    assert_eq!(hit.failed, Some(true));
    let worn = the_plate(&sim, target);
    assert!(worn.failed);

    // The third round meets the thorax as if the soldier wore nothing there: the whole of it
    // goes into the zone.
    let h_before = health(&sim, target);
    let events = shoot(&mut sim, further);
    let hit = the_hit(&events);
    assert_eq!(
        (hit.plate.as_deref(), hit.zone.as_deref()),
        (None, Some("thorax"))
    );
    assert_eq!((hit.wear, hit.failed), (None, None));
    assert!(
        close(
            health(&sim, target),
            (h_before - hit.energy_j * 0.05).max(0.0),
            1e-9
        ),
        "{}",
        health(&sim, target)
    );
    assert_eq!(
        of_kind(&events, "down").len(),
        usize::from(health(&sim, target) == 0.0),
        "{:?}",
        names(&events)
    );
    assert!(the_plate(&sim, target).failed);
}

#[test]
fn a_plate_whose_material_does_not_wear_keeps_no_record_and_its_hits_say_no_wear() {
    let mut w = range();
    let gun = add_gun(&mut w, [0.0, 0.0, 0.0]);
    let target = add_target(&mut w, "sheet_steel");
    let mut sim = Sim::new(w).unwrap();
    for _ in 0..3 {
        let events = shoot(&mut sim, gun);
        let hit = the_hit(&events);
        assert_eq!(hit.plate.as_deref(), Some("sheet_steel"));
        assert_eq!((hit.wear, hit.failed), (None, None));
        // The event's JSON is what it was: no key for the wear.
        let EventKind::Hit { .. } = one(&events, "hit") else {
            panic!()
        };
        let json = serde_json::to_value(&events[0].kind).unwrap();
        assert!(
            json.get("plate_wear").is_none() && json.get("plate_failed").is_none(),
            "{json}"
        );
    }
    assert!(sim.worn_plates(target).is_empty());
    // Nor can a game master set the wear of a plate that does not wear.
    let refused = sim.set_plate_wear(target, "thorax", 0, 0.5).unwrap_err();
    assert!(
        refused.contains("sheet_steel") && refused.contains("wear"),
        "{refused}"
    );
}

#[test]
fn the_same_shots_give_the_same_hash_and_the_wear_is_in_the_hash() {
    let play = |set: bool| {
        let mut w = range();
        let gun = add_gun(&mut w, [0.0, 0.0, 0.0]);
        let target = add_target(&mut w, "ceramic");
        let mut sim = Sim::new(w).unwrap();
        let mut hashes = Vec::new();
        let mut between = (0, 0);
        for i in 0..60u64 {
            if i == 3 {
                sim.fire(gun, Some(0.0), Some(0.0)).unwrap();
            }
            if i == 40 && set {
                // The wear set between two ticks, with nothing else changed.
                let before = sim.state_hash();
                sim.set_plate_wear(target, "thorax", 0, 0.5).unwrap();
                between = (before, sim.state_hash());
            }
            sim.step(1);
            hashes.push(sim.state_hash());
        }
        (hashes, between)
    };
    let (plain, _) = play(false);
    let (set, between) = play(true);
    assert_eq!(plain.len(), set.len());
    // The same shots give the same hashes, tick for tick, up to the game master's change.
    assert_eq!(&plain[..40], &set[..40]);
    assert_ne!(
        between.0, between.1,
        "the wear set between two ticks is hashed"
    );
    assert_ne!(plain[40], set[40]);
    // The hash moved from the tick before the hit to the tick after it.
    assert_ne!(plain[4], plain[3]);
    assert_eq!(play(false).0, plain, "a second run of the same play");
}

#[test]
fn a_game_master_sets_the_wear_and_replaces_a_plate() {
    let mut w = range();
    let gun = add_gun(&mut w, [0.0, 0.0, 0.0]);
    let target = add_target(&mut w, "ceramic");
    let mut sim = Sim::new(w).unwrap();
    let events = shoot(&mut sim, gun);
    assert_eq!(the_hit(&events).plate.as_deref(), Some("ceramic"));

    // Three quarters of the thickness gone everywhere, and what the hits left forgotten.
    sim.set_plate_wear(target, "thorax", 0, 0.75).unwrap();
    let worn = the_plate(&sim, target);
    assert_eq!(
        (worn.uniform, worn.hits, worn.absorbed_j, worn.spots.len()),
        (0.75, 0, 0.0, 0)
    );
    assert_eq!(worn.wear, 0.75);
    // The next round at the same spot meets the 5 mm that are left (half the plate would
    // still stop it: it went 7.9 mm into the whole one): it goes through.
    let events = shoot(&mut sim, gun);
    assert_eq!(names(&events), ["penetrate", "hit"], "{events:?}");
    let worn = the_plate(&sim, target);
    assert_eq!(worn.hits, 1);
    assert!(worn.wear > 0.75);

    // A fresh plate: nothing is kept of it, the next round is stopped again, and replacing
    // one that is fresh already changes nothing.
    sim.replace_plate(target, "thorax", 0).unwrap();
    assert!(sim.worn_plates(target).is_empty());
    sim.replace_plate(target, "thorax", 0).unwrap();
    assert!(sim.worn_plates(target).is_empty());
    let events = shoot(&mut sim, gun);
    let hit = the_hit(&events);
    assert_eq!(hit.plate.as_deref(), Some("ceramic"));
    assert_eq!(hit.wear, Some(hit.energy_j * 1e-5 / 0.02));

    // What is not there is refused, naming the parameter.
    let e = sim.set_plate_wear(target, "head", 0, 0.5).unwrap_err();
    assert!(e.contains("head") && e.contains("thorax"), "{e}");
    let e = sim.set_plate_wear(target, "thorax", 1, 0.5).unwrap_err();
    assert!(e.contains("plate") && e.contains('0'), "{e}");
    let e = sim.set_plate_wear(target, "thorax", 0, 1.5).unwrap_err();
    assert!(e.contains("wear") && e.contains("1.5"), "{e}");
}
