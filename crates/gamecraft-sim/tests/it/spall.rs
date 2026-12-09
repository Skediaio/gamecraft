//! Spall of a plate (`docs/design/ballistics.md`, *Spall*): a plate of a material that says it
//! spalls throws fragments off its back face into the zone behind it when a round stops in it
//! or goes through it, by the fragment path of a round that breaks up; a plate whose material
//! says nothing throws none; the fragments never carry more in all than the round left in the
//! plate; the same shots give the same hash; and the bad numbers of the block are refused.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_sim::{Event, Sim};
use gamecraft_world::{
    Character, Component, EntityDraft, EntityId, Health, Launcher, Material, Plate, PlateFacing,
    Plates, Spall, World,
};
use serde_json::{Value, json};

/// Eight fragments of half a gram at 150 m/s, in a cone of 20 degrees about the round's way,
/// each going 5 cm through tissue: 5.625 J apiece, 45 J in all.
fn a_spall() -> Spall {
    Spall {
        fragments: 8,
        mass_kg: 0.0005,
        speed_mps: 150.0,
        cone_deg: 20.0,
        depth_m: 0.05,
    }
}

/// The energy of one fragment of `spall`, as the simulation computes it.
fn each_j(spall: &Spall) -> f64 {
    0.5 * spall.mass_kg * spall.speed_mps * spall.speed_mps
}

/// Sheet steel: it stops an M855 in 7.3 mm, and spalls when `spall` says so.
fn steel(spall: Option<Spall>) -> Material {
    Material {
        effect: None,
        resistance_mpa: 5400.0,
        hard: true,
        ricochet_deg: 0.0,
        deflect_mrad_per_m: 0.0,
        density_kg_m3: None,
        wear: None,
        spall,
    }
}

/// A big flat world (1024 m) without wind: steel that spalls, steel and ceramic that do not.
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
        .insert("spalling_steel".into(), steel(Some(a_spall())));
    w.materials.insert("sheet_steel".into(), steel(None));
    w.materials.insert(
        "ceramic".into(),
        Material {
            effect: None,
            resistance_mpa: 5000.0,
            hard: true,
            ricochet_deg: 0.0,
            deflect_mrad_per_m: 0.0,
            density_kg_m3: None,
            wear: None,
            spall: None,
        },
    );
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

/// A gun post at `at`, its bore 1.4 m high over it, that fires north.
fn add_gun(w: &mut World, at: [f64; 3]) -> EntityId {
    w.add_entity(EntityDraft {
        name: "gun".into(),
        position: at,
        components: vec![Component::Launcher(m855())],
        ..EntityDraft::default()
    })
    .unwrap()
}

/// A soldier at `at` facing `facing_deg` who wears `plates`.
fn add_body(w: &mut World, at: [f64; 3], facing_deg: f64, plates: Plates) -> EntityId {
    w.add_entity(EntityDraft {
        name: "Target".into(),
        position: at,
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

/// A soldier 10 m north of the origin facing the gun, a plate of `material` `thickness_m`
/// thick over the front of the thorax.
fn add_target(w: &mut World, material: &str, thickness_m: f64) -> EntityId {
    add_body(
        w,
        [0.0, 0.0, -10.0],
        180.0,
        Plates {
            plates: vec![Plate {
                zone: "thorax".into(),
                facing: PlateFacing::Front.into(),
                material: material.into(),
                thickness_m,
                ..Plate::default()
            }],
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

fn names(events: &[Event]) -> Vec<&'static str> {
    events.iter().map(|e| e.kind.name()).collect()
}

/// The one event named `name`, as JSON.
fn one(events: &[Event], name: &str) -> Value {
    let found: Vec<&Event> = events.iter().filter(|e| e.kind.name() == name).collect();
    assert_eq!(found.len(), 1, "{name}: {:?}", names(events));
    serde_json::to_value(&found[0].kind).unwrap()
}

fn f(v: &Value, field: &str) -> f64 {
    v[field].as_f64().unwrap()
}

fn health(sim: &Sim, id: EntityId) -> f64 {
    sim.world().entity(id).unwrap().health().unwrap().current
}

fn close(a: f64, b: f64, within: f64) -> bool {
    (a - b).abs() <= within
}

/// From `a` to `b`, both `[x, y, z]`.
fn way(a: &Value, b: &Value) -> [f64; 3] {
    let (a, b) = (a.as_array().unwrap(), b.as_array().unwrap());
    [
        b[0].as_f64().unwrap() - a[0].as_f64().unwrap(),
        b[1].as_f64().unwrap() - a[1].as_f64().unwrap(),
        b[2].as_f64().unwrap() - a[2].as_f64().unwrap(),
    ]
}

/// `zones` as the event writes it when every one of `n` fragments went through `zone` alone.
fn all_in(zone: &str, n: usize) -> Value {
    Value::Array(vec![json!([zone]); n])
}

/// `exit_j` as the event writes it when no fragment left a zone with energy to spare.
fn zeros(n: usize) -> Value {
    Value::Array(vec![json!(0.0); n])
}

#[test]
fn a_steel_plate_that_spalls_wounds_the_zone_behind_it_when_a_round_stops_in_it() {
    let mut w = range();
    let gun = add_gun(&mut w, [0.0, 0.0, 0.0]);
    let target = add_target(&mut w, "spalling_steel", 0.02);
    let mut sim = Sim::new(w).unwrap();

    let events = shoot(&mut sim, gun);
    assert_eq!(names(&events), ["spall", "hit"], "{events:?}");
    let spall = one(&events, "spall");
    let hit = one(&events, "hit");
    // The round stopped in the plate, as it does in steel that does not spall.
    assert_eq!(hit["plate"], "spalling_steel");
    assert_eq!(hit["zone"], "thorax");
    assert_eq!(hit["target"], target.0);
    let energy_j = f(&hit, "energy_j");
    assert!(energy_j > 1650.0 && energy_j < 1690.0, "{energy_j}");
    assert!(hit.get("plate_wear").is_none(), "{hit}");
    // Said before the round's own hit: what happened in the body comes first.
    assert_eq!(spall["event"], "spall");
    assert_eq!(spall["target"], target.0);
    assert_eq!(spall["shooter"], gun.0);
    assert_eq!(spall["projectile"], hit["projectile"]);
    assert_eq!(
        (spall["zone"].as_str(), spall["plate"].as_str()),
        (Some("thorax"), Some("spalling_steel"))
    );
    assert_eq!(spall["stopped"], true);
    assert_eq!(spall["fragments"], 8);
    assert!(close(f(&spall, "mass_kg"), 0.0005, 1e-15), "{spall}");
    assert_eq!(f(&spall, "speed_mps"), 150.0);
    assert_eq!(f(&spall, "energy_j"), each_j(&a_spall()));
    // Off the back of the plate, 20 mm behind where the round went in, on its way north.
    let d = way(&hit["point"], &spall["point"]);
    assert!(close(d[0], 0.0, 1e-9) && close(d[1], 0.0, 1e-5), "{d:?}");
    assert!(
        close(-d[2], 0.02, 1e-4),
        "{d:?} {} {}",
        hit["point"],
        spall["point"]
    );
    // Each fragment went 5 cm into the thorax and left all it had there: none left a zone
    // with energy to spare.
    assert_eq!(spall["zones"], all_in("thorax", 8), "{spall}");
    assert_eq!(spall["exit_j"], zeros(8), "{spall}");
    // The body took the blow of the stopped round and what the fragments left: 8 times 5.625 J.
    let h = health(&sim, target);
    assert!(
        close(
            h,
            100.0
                - energy_j * gamecraft_sim::zones::BLUNT_SHARE * 0.05
                - 8.0 * each_j(&a_spall()) * 0.05,
            1e-9
        ),
        "{h}"
    );
    assert!(
        h < 100.0 - energy_j * 0.1 * 0.05 - 2.0,
        "the spall cost: {h}"
    );
}

#[test]
fn a_plate_whose_material_says_nothing_throws_no_spall() {
    let mut w = range();
    let gun = add_gun(&mut w, [0.0, 0.0, 0.0]);
    let steel = add_target(&mut w, "sheet_steel", 0.02);
    let mut sim = Sim::new(w).unwrap();
    let events = shoot(&mut sim, gun);
    assert_eq!(names(&events), ["hit"], "{events:?}");
    let hit = one(&events, "hit");
    assert_eq!(hit["plate"], "sheet_steel");
    // Only the blow of the stopped round.
    assert!(
        close(
            health(&sim, steel),
            100.0 - f(&hit, "energy_j") * 0.1 * 0.05,
            1e-9
        ),
        "{}",
        health(&sim, steel)
    );

    // A ceramic plate, which never spalls.
    let mut w = range();
    let gun = add_gun(&mut w, [0.0, 0.0, 0.0]);
    let ceramic = add_target(&mut w, "ceramic", 0.02);
    let mut sim = Sim::new(w).unwrap();
    let events = shoot(&mut sim, gun);
    assert_eq!(names(&events), ["hit"], "{events:?}");
    let hit = one(&events, "hit");
    assert_eq!(hit["plate"], "ceramic");
    assert!(
        close(
            health(&sim, ceramic),
            100.0 - f(&hit, "energy_j") * 0.1 * 0.05,
            1e-9
        ),
        "{}",
        health(&sim, ceramic)
    );
}

#[test]
fn a_round_that_goes_through_a_spalling_plate_throws_spall_from_where_it_came_out() {
    let mut w = range();
    let gun = add_gun(&mut w, [0.0, 0.0, 0.0]);
    let target = add_target(&mut w, "spalling_steel", 0.003);
    let mut sim = Sim::new(w).unwrap();

    let events = shoot(&mut sim, gun);
    assert_eq!(names(&events), ["penetrate", "spall", "hit"], "{events:?}");
    let through = one(&events, "penetrate");
    let spall = one(&events, "spall");
    let hit = one(&events, "hit");
    assert_eq!(through["material"], "spalling_steel");
    assert_eq!(spall["stopped"], false);
    // From where the round came out of the plate, the same point.
    assert_eq!(spall["point"], through["exit"], "{spall} {through}");
    assert_eq!(spall["zones"], all_in("thorax", 8), "{spall}");
    assert_eq!(spall["exit_j"], zeros(8), "{spall}");
    let stated = each_j(&a_spall());
    // The round lost 16.2 J/mm2 of its 39 in the 3 mm: far more than the spall carries, so
    // the cap did not bind and each fragment has the energy of the block.
    let lost = f(&through, "entry_energy_j") - f(&through, "energy_j");
    assert!(lost > 600.0, "{lost}");
    assert_eq!(f(&spall, "energy_j"), stated);
    assert_eq!(f(&spall, "speed_mps"), 150.0);
    // The round went on into the thorax and stopped there, its whole depth in.
    assert_eq!(hit["zone"], "thorax");
    assert!(hit.get("plate").is_none(), "{hit}");
    // The body took the round's 25 cm and the eight fragments.
    let h = health(&sim, target);
    assert!(
        close(
            h,
            100.0 - f(&through, "energy_j") * 0.05 - 8.0 * stated * 0.05,
            1e-9
        ),
        "{h}"
    );
}

#[test]
fn the_spall_never_carries_more_than_the_round_left_in_the_plate() {
    let mut w = range();
    let gun = add_gun(&mut w, [0.0, 0.0, 0.0]);
    let target = add_target(&mut w, "spalling_steel", 0.0001);
    let mut sim = Sim::new(w).unwrap();

    let events = shoot(&mut sim, gun);
    assert_eq!(names(&events), ["penetrate", "spall", "hit"], "{events:?}");
    let through = one(&events, "penetrate");
    let spall = one(&events, "spall");
    // A tenth of a millimetre takes about 1 J/mm2 of the round's 39: about 23 J, less than
    // the 45 J eight fragments of the block would carry. They share what the plate took.
    let lost = f(&through, "entry_energy_j") - f(&through, "energy_j");
    assert!(lost > 15.0 && lost < 40.0, "{lost}");
    let each = lost / 8.0;
    assert!(each < each_j(&a_spall()), "{each}");
    assert_eq!(f(&spall, "energy_j"), each);
    // Slower fragments, of the same mass.
    assert_eq!(f(&spall, "speed_mps"), (2.0 * each / 0.0005).sqrt());
    assert_eq!(f(&spall, "mass_kg"), 0.0005);
    assert_eq!(spall["zones"], all_in("thorax", 8), "{spall}");
    let h = health(&sim, target);
    assert!(
        close(
            h,
            100.0 - f(&through, "energy_j") * 0.05 - lost * 0.05,
            1e-9
        ),
        "{h}"
    );
}

#[test]
fn the_same_shots_give_the_same_hash_and_the_spall_is_in_it_through_the_body() {
    let play = |spall: bool| {
        let mut w = range();
        let gun = add_gun(&mut w, [0.0, 0.0, 0.0]);
        let target = add_target(
            &mut w,
            if spall {
                "spalling_steel"
            } else {
                "sheet_steel"
            },
            0.02,
        );
        let mut sim = Sim::new(w).unwrap();
        let mut hashes = Vec::new();
        for i in 0..60u64 {
            if i == 3 || i == 40 {
                sim.fire(gun, Some(0.0), Some(0.0)).unwrap();
            }
            sim.step(1);
            hashes.push(sim.state_hash());
        }
        (hashes, health(&sim, target))
    };
    let (plain, plain_health) = play(false);
    let (spall, spall_health) = play(true);
    // A second run of the same play is the same, tick for tick.
    assert_eq!(play(true).0, spall);
    assert_eq!(play(false).0, plain);
    // The spall costs the body more than the blow alone, so the hash parts where it does.
    assert!(spall_health < plain_health, "{spall_health} {plain_health}");
    assert_ne!(spall[4], plain[4]);
    assert_eq!(plain.len(), spall.len());
}

#[test]
fn a_bad_block_is_refused_by_name() {
    let mut w = range();
    w.materials.insert(
        "bad".into(),
        steel(Some(Spall {
            fragments: 0,
            ..a_spall()
        })),
    );
    let e = Sim::new(w).unwrap_err().to_string();
    assert!(e.contains("materials.bad.spall.fragments"), "{e}");

    let mut w = range();
    w.materials.insert(
        "bad".into(),
        steel(Some(Spall {
            mass_kg: f64::NAN,
            ..a_spall()
        })),
    );
    let e = Sim::new(w).unwrap_err().to_string();
    assert!(e.contains("materials.bad.spall.mass_kg"), "{e}");
}

/// Nothing of a round without a `diameter_mm` is one that goes through materials: it stops at
/// the plate as it always did, and throws nothing.
#[test]
fn a_round_not_described_for_materials_stops_at_a_spalling_plate_and_throws_nothing() {
    let mut w = range();
    let gun = w
        .add_entity(EntityDraft {
            name: "gun".into(),
            position: [0.0, 0.0, 0.0],
            components: vec![Component::Launcher(Launcher {
                diameter_mm: None,
                ..m855()
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    let target = add_target(&mut w, "spalling_steel", 0.02);
    let mut sim = Sim::new(w).unwrap();
    let events = shoot(&mut sim, gun);
    assert_eq!(names(&events), ["hit"], "{events:?}");
    let hit = one(&events, "hit");
    assert_eq!(hit["plate"], "spalling_steel");
    assert!(hit.get("depth_m").is_none(), "{hit}");
    assert!(
        close(
            health(&sim, target),
            100.0 - f(&hit, "energy_j") * 0.1 * 0.05,
            1e-9
        ),
        "{}",
        health(&sim, target)
    );
}
