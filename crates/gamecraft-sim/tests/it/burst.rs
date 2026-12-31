//! What goes off at a point (`docs/design/burst.md`), against figures worked out beside the
//! engine: the pressure's damage by distance in closed form and by the share of a body that is
//! seen, the hits of the fragments against the solid angle of a body, the push against the
//! impulse, a round that bursts once and only beyond its arming distance, and the caps, whose
//! work is counted and whose losses are said. Every number of a burst here is made up.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::f64::consts::PI;
use std::sync::Arc;

use gamecraft_math::Portable;
use gamecraft_sim::burst::{
    Hurt, MAX_BURSTS_PER_TICK, MAX_LIVE_FRAGMENTS, MAX_WAITING_BURSTS, SetOff, SetOffBy,
};
use gamecraft_sim::{Event, EventKind, Input, Sim, Stance};
use gamecraft_world::{
    Ammo, Body, Burst, Character, Component, EntityDraft, EntityId, Health, HitZones, Launcher,
    Material, Plate, PlateFacing, Plates, Pressure, Shape, World,
};
use serde_json::json;

/// A flat world without wind.
fn field(seed: u64) -> World {
    let mut w = World::new("field", seed);
    w.terrain = Some(gamecraft_world::Terrain {
        size_m: 512.0,
        cell_m: 4.0,
        source: gamecraft_world::TerrainSource::Flat { height_m: 0.0 },
        ..gamecraft_world::Terrain::default()
    });
    w.environment.wind_speed_mps = 0.0;
    w
}

fn man(w: &mut World, position: [f64; 3], facing_deg: f64, more: Vec<Component>) -> EntityId {
    let mut components = vec![
        Component::Character(crate::common::at_rest(Character::default())),
        Component::Health(Health::default()),
    ];
    components.extend(more);
    w.add_entity(EntityDraft {
        name: "Man".into(),
        position,
        rotation_y_deg: facing_deg,
        components,
        ..EntityDraft::default()
    })
    .unwrap()
}

fn wall(w: &mut World, position: [f64; 3], size: [f64; 3]) -> EntityId {
    let shape: Shape =
        serde_json::from_value(json!({"kind": "box", "size": size, "solid": true})).unwrap();
    w.add_entity(EntityDraft {
        name: "Wall".into(),
        position,
        components: vec![Component::Shape(shape)],
        ..EntityDraft::default()
    })
    .unwrap()
}

fn burst(of: serde_json::Value) -> Arc<Burst> {
    let burst: Burst = serde_json::from_value(of).unwrap();
    burst.validate("burst").unwrap();
    Arc::new(burst)
}

/// Chips that fly 15 m in a straight line and hurt nobody: what is counted is who they hit.
fn chips(count: u32) -> Arc<Burst> {
    burst(
        json!({"fragments": {"count": count, "mass_kg": 0.0005, "speed_mps": 1000,
        "ballistic_coefficient": 100_000, "damage_per_joule": 0, "max_flight_s": 0.1}}),
    )
}

fn pressure(charge_kg: f64, end_m: f64) -> Pressure {
    serde_json::from_value(json!({"charge_kg": charge_kg, "end_m": end_m})).unwrap()
}

fn set_off(sim: &mut Sim, burst: &Arc<Burst>, point: [f64; 3], who: EntityId) {
    sim.set_off_burst(SetOff {
        point,
        burst: Arc::clone(burst),
        round: None,
        who,
        at: None,
    })
    .unwrap();
}

fn steps(sim: &mut Sim, ticks: u32) -> Vec<Event> {
    let mut all = Vec::new();
    for _ in 0..ticks {
        sim.step(1);
        all.extend(sim.take_events());
    }
    all
}

fn health(sim: &Sim, id: EntityId) -> f64 {
    sim.world().entity(id).unwrap().health().unwrap().current
}

fn bursts(events: &[Event]) -> Vec<&Event> {
    events.iter().filter(|e| e.kind.name() == "burst").collect()
}

/// What the only burst of `events` did, in id order.
fn hurt(events: &[Event]) -> Vec<Hurt> {
    let said = bursts(events);
    assert_eq!(said.len(), 1, "{events:?}");
    let EventKind::Burst { hurt, .. } = &said[0].kind else {
        panic!("{said:?}")
    };
    hurt.clone()
}

/// The entities the fragments of `events` hit, one entry a hit.
fn struck(events: &[Event]) -> Vec<Option<EntityId>> {
    events
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::Hit {
                target,
                burst: Some(_),
                ..
            } => Some(*target),
            _ => None,
        })
        .collect()
}

#[test]
fn the_pressure_costs_what_the_law_says_at_each_distance() {
    // One kilogram; men on three sides, their skin 0.5, 1.3 and 2 m from it at half height, a
    // fourth beyond the end. Nobody is in the way of another: a body is no wall.
    let law = pressure(1.0, 4.0);
    let mut w = field(1);
    let near = man(&mut w, [0.8, 0.0, 0.0], 0.0, vec![]);
    let middle = man(&mut w, [0.0, 0.0, -1.6], 0.0, vec![]);
    let far = man(&mut w, [-1.95, 0.0, 0.0], 0.0, vec![]);
    let behind = man(&mut w, [2.0, 0.0, 0.0], 0.0, vec![]);
    let beyond = man(&mut w, [0.0, 0.0, 4.4], 0.0, vec![]);
    let mut sim = Sim::new(w).unwrap();
    let it = burst(json!({"pressure": {"charge_kg": 1, "end_m": 4}}));
    set_off(&mut sim, &it, [0.0, 0.9, 0.0], EntityId::NOBODY);
    let events = steps(&mut sim, 1);
    let hurt = hurt(&events);
    for (id, distance) in [(near, 0.5), (middle, 1.3), (far, 1.65), (behind, 1.7)] {
        let one = hurt.iter().find(|h| h.target == id).unwrap();
        let expected = law.damage_at(distance);
        assert!((one.distance_m - distance).abs() < 1e-9, "{one:?}");
        assert_eq!(one.exposed, 1.0);
        assert!((one.damage - expected).abs() < 1e-6, "{one:?} {expected}");
        assert!((one.pressure_kpa - law.peak_kpa(distance)).abs() < 1e-6);
        assert!((health(&sim, id) - (100.0 - expected).max(0.0)).abs() < 1e-6);
    }
    // At half a metre it is deadly; 1.65 m is 0.27 of the way from 207 to 1379 kPa or less.
    assert_eq!(health(&sim, near), 0.0);
    assert!(health(&sim, far) > 70.0 && health(&sim, far) < 100.0);
    assert!(!hurt.iter().any(|h| h.target == beyond));
    assert_eq!(health(&sim, beyond), 100.0);
    // The one it downed is said once, by nobody.
    let downs: Vec<_> = events
        .iter()
        .filter(|e| e.kind.name() == "down")
        .map(|e| serde_json::to_value(e).unwrap())
        .collect();
    assert_eq!(downs.len(), 1, "{downs:?}");
    assert_eq!(downs[0]["target"], near.0);
    assert_eq!(downs[0]["who"], serde_json::Value::Null);
}

#[test]
fn nothing_goes_behind_a_solid_and_a_head_over_a_low_wall_gets_its_share() {
    // Ten kilograms just over the ground, a man three metres off.
    let it = burst(json!({"pressure": {"charge_kg": 10, "end_m": 20}}));
    let law = pressure(10.0, 20.0);
    let at = [0.0, 0.05, 0.0];
    let share = |wall_height: Option<f64>| {
        let mut w = field(2);
        let id = man(&mut w, [3.0, 0.0, 0.0], 0.0, vec![]);
        if let Some(height) = wall_height {
            wall(&mut w, [1.5, 0.0, 0.0], [0.2, height, 6.0]);
        }
        let mut sim = Sim::new(w).unwrap();
        set_off(&mut sim, &it, at, EntityId::NOBODY);
        let events = steps(&mut sim, 1);
        let one = hurt(&events).first().copied();
        (one, 100.0 - health(&sim, id))
    };
    // His nearest point is the front of his shins, 2.7 m away level with his lower end.
    let distance = (9.0f64 + 0.25 * 0.25).sqrt() - 0.3;
    let whole = law.damage_at(distance);
    assert!(whole > 20.0 && whole < 100.0, "{whole}");
    let (open, lost) = share(None);
    let open = open.unwrap();
    assert_eq!(open.exposed, 1.0);
    assert!((open.distance_m - distance).abs() < 1e-9, "{open:?}");
    assert!((lost - whole).abs() < 1e-6, "{lost} {whole}");
    // A wall higher than he is: nothing at all.
    assert_eq!(share(Some(2.5)), (None, 0.0));
    // A wall of 0.8 m halfway: the line to his crown (1.77 m) passes it at 0.85 m, the one to
    // the next point (1.335 m) meets it at 0.74: he gets one part in five.
    let (one, lost) = share(Some(0.8));
    assert_eq!(one.unwrap().exposed, 0.2);
    assert!((lost - 0.2 * whole).abs() < 1e-6, "{lost} {whole}");
}

/// Twenty-four men in a ring 15 m from a burst at half their height, over 40 worlds: how often
/// they were hit, and how many of them at least once.
fn ring(stance: Stance, count: u32) -> (usize, usize) {
    let (men, radius) = (24, 15.0f64);
    let it = chips(count);
    let (mut hits, mut hit) = (0, 0);
    for seed in 0..40 {
        let mut w = field(1000 + seed);
        let ids: Vec<EntityId> = (0..men)
            .map(|i| {
                let turn = 2.0 * PI * f64::from(i) / f64::from(men);
                let at = [radius * turn.pcos(), 0.0, radius * turn.psin()];
                // Facing the middle: an entity's yaw is counter-clockwise from -z.
                let yaw = at[0].patan2(at[2]).to_degrees();
                man(&mut w, at, yaw, vec![])
            })
            .collect();
        let mut sim = Sim::new(w).unwrap();
        for id in &ids {
            let input = Input {
                stance,
                ..Input::default()
            };
            sim.set_input(*id, input).unwrap();
        }
        // Down on the ground by then.
        steps(&mut sim, 150);
        set_off(&mut sim, &it, [0.0, 0.9, 0.0], EntityId::NOBODY);
        let found = struck(&steps(&mut sim, 8));
        hits += found.iter().filter(|t| t.is_some()).count();
        hit += ids.iter().filter(|id| found.contains(&Some(**id))).count();
    }
    (hits, hit)
}

#[test]
fn the_fragments_hit_a_ring_of_men_by_their_solid_angle() {
    // A standing man is a capsule of 0.3 m by 1.8 m: 0.6 x 1.2 + pi 0.09 = 1.0027 m2 of front.
    // At 15 m that is p = 1.0027 / (4 pi 225) = 3.546e-4 of the sphere. Of 512 fragments he
    // takes 0.1816 on average, and at least one with 1 - (1 - p)^512 = 0.1660. Over 24 x 40 men:
    // 174 hits (13 the standard deviation) and 159 men (12).
    let p: f64 = (0.6 * 1.2 + PI * 0.09) / (4.0 * PI * 225.0);
    let trials = 960.0;
    let (hits, men) = ring(Stance::Stand, 512);
    let mean = trials * 512.0 * p;
    assert!(
        (hits as f64 - mean).abs() < 3.0 * mean.sqrt(),
        "{hits} {mean}"
    );
    let share = 1.0 - (0..512).fold(1.0, |missed, _| missed * (1.0 - p));
    let deviation = (trials * share * (1.0 - share)).sqrt();
    assert!(
        (men as f64 - trials * share).abs() < 3.0 * deviation,
        "{men} {}",
        trials * share
    );
    // Lying with the head towards it he shows about a circle of 0.3 m, under a third.
    let (lying, _) = ring(Stance::Prone, 512);
    assert!(lying * 2 < hits, "{lying} lying against {hits} standing");
    println!("standing {hits} hits on {men} men (mean {mean:.0}), lying {lying}");
}

#[test]
fn a_plate_and_a_wall_stop_fragments_and_a_bare_chest_does_not() {
    // Chips with a front, that go through a body's tissue but not through six millimetres of
    // steel: all around the thorax, against the same man without.
    let it = burst(
        json!({"fragments": {"count": 512, "mass_kg": 0.0005, "speed_mps": 600,
        "ballistic_coefficient": 1000, "diameter_mm": 5, "tissue_depth_m": 0.05,
        "damage_per_joule": 0.05, "max_flight_s": 0.1}}),
    );
    let one = |seed: u64, plated: bool, walled: bool| {
        let mut w = field(seed);
        w.materials.insert(
            "steel".into(),
            serde_json::from_value::<Material>(json!({"resistance_mpa": 5400, "hard": true}))
                .unwrap(),
        );
        let mut more = vec![Component::HitZones(HitZones::default())];
        if plated {
            more.push(Component::Plates(Plates {
                plates: vec![Plate {
                    zone: "thorax".into(),
                    facing: PlateFacing::All.into(),
                    material: "steel".into(),
                    thickness_m: 0.006,
                    ..Plate::default()
                }],
            }));
        }
        let id = man(&mut w, [0.0, 0.0, -1.5], 180.0, more);
        if walled {
            wall(&mut w, [0.0, 0.0, -0.6], [4.0, 2.5, 0.2]);
        }
        let mut sim = Sim::new(w).unwrap();
        set_off(&mut sim, &it, [0.0, 1.3, 0.0], EntityId::NOBODY);
        let events = steps(&mut sim, 8);
        let (mut in_plate, mut in_thorax, mut any) = (0, 0, 0);
        for e in &events {
            if let EventKind::Hit {
                target,
                zone,
                plate,
                ..
            } = &e.kind
                && *target == Some(id)
            {
                any += 1;
                in_plate += usize::from(plate.is_some());
                in_thorax += usize::from(plate.is_none() && zone.as_deref() == Some("thorax"));
            }
        }
        (in_plate, in_thorax, any)
    };
    // Over eight worlds, for a man is down after a few: a thorax of about 0.1 m2 at 1.5 m takes
    // two or three of 512.
    let by_zone = |plated: bool, walled: bool| {
        (3..11).fold((0, 0, 0), |sum, seed| {
            let (plate, thorax, any) = one(seed, plated, walled);
            (sum.0 + plate, sum.1 + thorax, sum.2 + any)
        })
    };
    let (in_plate, in_thorax, any) = by_zone(false, false);
    assert!(
        in_plate == 0 && in_thorax >= 3,
        "{in_plate} {in_thorax} {any}"
    );
    let (in_plate, behind, _) = by_zone(true, false);
    assert!(in_plate >= 3, "{in_plate}");
    assert_eq!(behind, 0, "the plate stopped every one");
    assert_eq!(by_zone(false, true).2, 0, "the wall stopped every one");
}

#[test]
fn a_burst_pushes_what_is_loose_by_its_impulse_over_the_front() {
    // A ball of half a metre and 200 kg with its middle 3 m away, and one behind a wall.
    let law = pressure(1.0, 20.0);
    let mut w = field(4);
    let ball = |w: &mut World, at: [f64; 3]| {
        let shape: Shape = serde_json::from_value(
            json!({"kind": "sphere", "size": [1.0, 1.0, 1.0], "solid": true}),
        )
        .unwrap();
        w.add_entity(EntityDraft {
            name: "Ball".into(),
            position: at,
            components: vec![
                Component::Shape(shape),
                Component::Body(Body {
                    mass_kg: Some(200.0),
                    ..Body::default()
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
    };
    let free = ball(&mut w, [3.0, 0.0, 0.0]);
    let sheltered = ball(&mut w, [-3.0, 0.0, 0.0]);
    wall(&mut w, [-1.5, 0.0, 0.0], [0.2, 3.0, 6.0]);
    let mut sim = Sim::new(w).unwrap();
    let it = burst(json!({"pressure": {"charge_kg": 1, "end_m": 20}}));
    set_off(&mut sim, &it, [0.0, 0.5, 0.0], EntityId::NOBODY);
    let _ = steps(&mut sim, 1);
    let velocity = |id| sim.rigid_body(id).unwrap().velocity_mps;
    let expected = law.impulse_pa_s(2.5) * PI * 0.25 / 200.0;
    let got = velocity(free);
    assert!(expected > 0.1, "{expected}");
    assert!(
        (got[0] - expected).abs() < 0.02 * expected,
        "{got:?} {expected}"
    );
    assert!(got[2].abs() < 1e-6);
    assert!(velocity(sheltered)[0].abs() < 1e-3);
}

/// A round that bursts, armed from `arm_m` on.
fn shell(arm_m: Option<[f64; 2]>) -> Ammo {
    let mut card = json!({
        "id": "shell", "name": "a shell", "calibre": "wide", "muzzle_velocity_mps": 100,
        "mass_kg": 0.2, "ballistic_coefficient": 5000, "diameter_mm": 30,
        "burst": {
            "pressure": {"charge_kg": 0.05, "end_m": 5},
            "fragments": {"count": 40, "mass_kg": 0.0005, "speed_mps": 800,
                          "ballistic_coefficient": 50, "max_flight_s": 0.2},
            "effect": "dust",
            "by_surface": {"plank": {"effect": "none"}, "body": {"effect": "sparks"}},
        }
    });
    if let Some(arm_m) = arm_m {
        card["arm_m"] = json!(arm_m);
    }
    let ammo: Ammo = serde_json::from_value(card).unwrap();
    ammo.validate().unwrap();
    ammo
}

fn gun(w: &mut World) -> EntityId {
    w.add_entity(EntityDraft {
        name: "Gun".into(),
        position: [0.0; 3],
        components: vec![Component::Launcher(Launcher {
            dispersion_mrad: 0.0,
            muzzle_height_m: 1.2,
            magazine: 5,
            max_flight_s: 10.0,
            ammo: Some("shell".into()),
            sound_range_m: 0.0,
            ..Launcher::default()
        })],
        ..EntityDraft::default()
    })
    .unwrap()
}

/// Two planks a round goes through, the first at `first_m`, north of the gun.
fn planks(w: &mut World, first_m: f64) -> [EntityId; 2] {
    w.materials.insert(
        "plank".into(),
        serde_json::from_value::<Material>(json!({"resistance_mpa": 5, "hard": false})).unwrap(),
    );
    [first_m, first_m + 5.0].map(|z| {
        let shape: Shape =
            serde_json::from_value(json!({"kind": "box", "size": [6, 3, 0.02], "solid": true}))
                .unwrap();
        let made_of: Component =
            serde_json::from_value(json!({"type": "material", "material": "plank"})).unwrap();
        w.add_entity(EntityDraft {
            name: format!("Plank {z}"),
            position: [0.0, 0.0, -z],
            components: vec![Component::Shape(shape), made_of],
            ..EntityDraft::default()
        })
        .unwrap()
    })
}

#[test]
fn a_round_bursts_once_on_its_first_contact_and_flies_no_further() {
    let mut w = field(5);
    w.set_ammo_catalog(vec![shell(Some([10.0, 10.0]))]);
    let gun = gun(&mut w);
    let [first, _] = planks(&mut w, 30.0);
    let mut sim = Sim::new(w).unwrap();
    let round = sim.fire(gun, Some(0.0), Some(0.0)).unwrap().unwrap();
    let events = steps(&mut sim, 60);
    let of_round: Vec<serde_json::Value> = events
        .iter()
        .map(|e| serde_json::to_value(e).unwrap())
        .filter(|e| e["projectile"] == round)
        .collect();
    // It would have gone through the plank: a hit, and the burst in the same tick, no more.
    let names: Vec<&str> = of_round
        .iter()
        .map(|e| e["event"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["hit", "burst"], "{of_round:?}");
    let [hit, it] = [&of_round[0], &of_round[1]];
    assert_eq!(hit["target"], first.0);
    assert_eq!(hit["bursts"], true);
    assert_eq!(hit["round"], "shell");
    assert_eq!(hit["tick"], it["tick"]);
    assert_eq!(it["by"], "round");
    assert_eq!(it["who"], gun.0);
    assert_eq!(it["target"], first.0);
    assert_eq!(it["round"], "shell");
    assert_eq!(it["surface"], "plank");
    assert_eq!(it["effect"], "none", "what the card says of that surface");
    assert_eq!(it["fragments"], 40);
    // A centimetre before the plank, on the gun's side.
    let z = it["point"][2].as_f64().unwrap();
    assert!((z - (-30.0 + 0.01 + 0.01)).abs() < 1e-6, "{z}");
    assert_eq!(bursts(&events).len(), 1);
    // Its fragments fly from there, are the gun's, and name the burst.
    let chips: Vec<_> = events
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::Hit {
                burst: Some(b),
                shooter,
                ..
            } => Some((*b, *shooter)),
            _ => None,
        })
        .collect();
    assert!(chips.len() > 10, "{}", chips.len());
    assert!(chips.iter().all(|c| *c == (1, gun)));
}

#[test]
fn a_round_that_meets_something_before_it_is_armed_is_an_ordinary_round() {
    // The first plank stands within the arming distance, the second beyond it: it goes through
    // both, and does not burst in the ground either.
    let mut w = field(5);
    w.set_ammo_catalog(vec![shell(Some([12.0, 12.0]))]);
    let gun = gun(&mut w);
    let [first, second] = planks(&mut w, 8.0);
    let mut sim = Sim::new(w).unwrap();
    sim.fire(gun, Some(0.0), Some(0.0)).unwrap();
    let events = steps(&mut sim, 300);
    let through: Vec<_> = events
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::Penetrate { target, .. } => Some(*target),
            _ => None,
        })
        .collect();
    assert_eq!(through, [first, second]);
    assert!(bursts(&events).is_empty());
    let last = events.iter().find(|e| e.kind.name() == "hit").unwrap();
    assert!(serde_json::to_value(last).unwrap().get("bursts").is_none());

    // A man right before the muzzle takes the hit of an ordinary round.
    let mut w = field(5);
    w.set_ammo_catalog(vec![shell(Some([12.0, 12.0]))]);
    let gun = self::gun(&mut w);
    let near = man(&mut w, [0.0, 0.0, -5.0], 0.0, vec![]);
    let mut sim = Sim::new(w).unwrap();
    sim.fire(gun, Some(0.0), Some(0.0)).unwrap();
    let events = steps(&mut sim, 60);
    assert!(bursts(&events).is_empty());
    assert!(health(&sim, near) < 100.0);

    // Beyond it he is what it bursts on: of the surface `body`.
    let mut w = field(5);
    w.set_ammo_catalog(vec![shell(None)]);
    let gun = self::gun(&mut w);
    let near = man(&mut w, [0.0, 0.0, -5.0], 0.0, vec![]);
    let mut sim = Sim::new(w).unwrap();
    sim.fire(gun, Some(0.0), Some(0.0)).unwrap();
    let events = steps(&mut sim, 60);
    let said = serde_json::to_value(bursts(&events)[0]).unwrap();
    assert_eq!(said["surface"], "body");
    assert_eq!(said["effect"], "sparks");
    assert_eq!(said["target"], near.0);
}

#[test]
fn an_arming_distance_is_drawn_between_its_ends_for_each_shot() {
    // Armed somewhere between 5 and 25 m with a plank at 15 m: over many shots about half burst
    // there, and the same worlds give the same.
    let count = |seeds: std::ops::Range<u64>| -> usize {
        seeds
            .filter(|seed| {
                let mut w = field(*seed);
                w.set_ammo_catalog(vec![shell(Some([5.0, 25.0]))]);
                let gun = gun(&mut w);
                let [first, _] = planks(&mut w, 15.0);
                let mut sim = Sim::new(w).unwrap();
                sim.fire(gun, Some(0.0), Some(0.0)).unwrap();
                let events = steps(&mut sim, 30);
                bursts(&events)
                    .iter()
                    .any(|e| e.kind.target() == Some(first))
            })
            .count()
    };
    let burst = count(0..100);
    // 50, and 5 the standard deviation.
    assert!((35..=65).contains(&burst), "{burst}");
    assert_eq!(burst, count(0..100));
}

#[test]
fn a_tick_sets_off_sixteen_and_the_queue_is_bounded_and_says_so() {
    let mut w = field(6);
    w.set_ammo_catalog(vec![shell(None)]);
    let gun = gun(&mut w);
    planks(&mut w, 1.0);
    let mut sim = Sim::new(w).unwrap();
    let quiet = burst(json!({}));
    for _ in 0..MAX_WAITING_BURSTS {
        set_off(&mut sim, &quiet, [50.0, 1.0, 50.0], EntityId::NOBODY);
    }
    let full = SetOff {
        point: [50.0, 1.0, 50.0],
        burst: Arc::clone(&quiet),
        round: None,
        who: EntityId::NOBODY,
        at: None,
    };
    let refused = sim.set_off_burst(full).unwrap_err().to_string();
    assert!(refused.contains("256"), "{refused}");
    // A round that strikes in that tick finds the queue full: counted, and said.
    sim.fire(gun, Some(0.0), Some(0.0)).unwrap();
    let mut per_tick = Vec::new();
    let mut all = Vec::new();
    for _ in 0..17 {
        let events = steps(&mut sim, 1);
        per_tick.push(bursts(&events).len());
        all.extend(events);
    }
    assert_eq!(per_tick[..16], [MAX_BURSTS_PER_TICK; 16]);
    assert_eq!(per_tick[16], 0);
    assert_eq!(sim.bursts_dropped(), 1);
    assert!(sim.problems().iter().any(|p| p.contains("did not burst")));
    // In the order they came, each numbered once.
    let numbers: Vec<u64> = bursts(&all)
        .iter()
        .map(|e| match e.kind {
            EventKind::Burst { burst, by, .. } => {
                assert_eq!(by, SetOffBy::Command);
                burst
            }
            _ => 0,
        })
        .collect();
    assert_eq!(numbers, (1..=256).collect::<Vec<_>>());
}

#[test]
fn what_flies_is_bounded_and_what_was_not_thrown_is_said() {
    let mut sim = Sim::new(field(7)).unwrap();
    let it = chips(512);
    for _ in 0..8 {
        set_off(&mut sim, &it, [0.0, 50.0, 0.0], EntityId::NOBODY);
    }
    let events = steps(&mut sim, 1);
    assert_eq!(sim.live_fragments(), MAX_LIVE_FRAGMENTS);
    let said: Vec<(u32, u32)> = events
        .iter()
        .filter_map(|e| match e.kind {
            EventKind::Burst {
                fragments,
                fragments_dropped,
                ..
            } => Some((fragments, fragments_dropped)),
            _ => None,
        })
        .collect();
    let full = MAX_LIVE_FRAGMENTS / 512;
    let expected: Vec<(u32, u32)> = (0..8)
        .map(|i| if i < full { (512, 0) } else { (0, 512) })
        .collect();
    assert_eq!(said, expected);
}

#[test]
fn the_same_world_goes_off_alike_and_a_copy_goes_on_alike() {
    let start = || {
        let mut w = field(8);
        w.set_ammo_catalog(vec![shell(Some([5.0, 25.0]))]);
        let gun = gun(&mut w);
        planks(&mut w, 40.0);
        man(&mut w, [2.0, 0.0, -38.0], 0.0, vec![]);
        let mut sim = Sim::new(w).unwrap();
        sim.fire(gun, Some(0.0), Some(0.0)).unwrap();
        sim
    };
    // Of every tick its hash, its events in full (the number of the burst, of each round and
    // of each fragment among them) and the ids of what flies: a rollback steps them again.
    let run = |mut sim: Sim, ticks: u32| {
        sim.take_events();
        let mut told = Vec::new();
        for _ in 0..ticks {
            sim.step(1);
            let flying: Vec<u64> = sim.projectiles().iter().map(|p| p.id).collect();
            let events = serde_json::to_string(&sim.take_events()).unwrap();
            told.push((sim.state_hash(), events, flying));
        }
        (sim, told)
    };
    let (_, whole) = run(start(), 60);
    let gone_off = whole.iter().position(|(_, e, _)| e.contains("\"burst\""));
    assert!(gone_off.is_some_and(|at| at > 12 && whole[at].2.len() > 1));
    assert_eq!(run(start(), 60).1, whole);
    // A copy taken while the armed round flies, as a rollback keeps one.
    let (sim, _) = run(start(), 12);
    assert_eq!(sim.projectiles().len(), 1);
    assert_eq!(run(sim.clone(), 48).1, whole[12..]);
    // And one taken while the fragments fly.
    let (mut sim, mut at) = (start(), 0);
    while sim.live_fragments() == 0 {
        sim.step(1);
        at += 1;
        assert!(at < 60);
    }
    let left = u32::try_from(60 - at).unwrap();
    assert_eq!(run(sim.clone(), left).1, whole[at..]);
    // The arming distance is in the hash: another card, another state.
    let mut other = field(8);
    other.set_ammo_catalog(vec![shell(Some([6.0, 25.0]))]);
    let gun = gun(&mut other);
    planks(&mut other, 40.0);
    man(&mut other, [2.0, 0.0, -38.0], 0.0, vec![]);
    let mut sim = Sim::new(other).unwrap();
    sim.fire(gun, Some(0.0), Some(0.0)).unwrap();
    assert_ne!(run(sim, 1).1[0].0, whole[0].0);
}

#[test]
fn the_items_of_a_tick_leave_the_world_in_one_take_over() {
    let mut w = field(12);
    let fuzed: Component = serde_json::from_value(json!({"type": "item", "mass_kg": 0.4,
        "volume_l": 0.4, "fuze": {"after_s": [1, 1], "burst": {"effect": "none"}}}))
    .unwrap();
    let items: Vec<EntityId> = (0..20)
        .map(|i| {
            w.add_entity(EntityDraft {
                name: format!("Charge {i}"),
                position: [f64::from(i), 0.0, 0.0],
                components: vec![fuzed.clone()],
                ..EntityDraft::default()
            })
            .unwrap()
        })
        .collect();
    let mut sim = Sim::new(w).unwrap();
    for item in &items {
        sim.end_fuze(*item, EntityId::NOBODY).unwrap();
    }
    let mut went = Vec::new();
    for (take_overs, left) in [(1, 4), (2, 0), (2, 0)] {
        for e in bursts(&steps(&mut sim, 1)) {
            went.push(serde_json::to_value(e).unwrap()["item"].clone());
        }
        assert_eq!(sim.burst_take_overs(), take_overs);
        let there = |id: &&EntityId| sim.world().entity(**id).is_some();
        assert_eq!(items.iter().filter(there).count(), left);
    }
    let ids: Vec<_> = items.iter().map(|id| json!(id.0)).collect();
    assert_eq!(went, ids, "each once, in the order of their ids");
}

#[test]
fn what_waits_is_in_the_hash_with_what_it_goes_off_in_and_what_it_is() {
    let of = |kg: f64, at: Option<usize>| {
        let mut w = field(13);
        let crates = [
            wall(&mut w, [3.0, 0.0, 0.0], [1.0; 3]),
            wall(&mut w, [6.0, 0.0, 0.0], [1.0; 3]),
        ];
        let mut sim = Sim::new(w).unwrap();
        sim.set_off_burst(SetOff {
            point: [0.0, 1.0, 0.0],
            burst: burst(json!({"pressure": {"charge_kg": kg, "end_m": 5}})),
            round: None,
            who: EntityId::NOBODY,
            at: at.map(|i| crates[i]),
        })
        .unwrap();
        sim.state_hash()
    };
    assert_eq!(of(1.0, Some(0)), of(1.0, Some(0)));
    assert_ne!(of(1.0, Some(0)), of(1.0, Some(1)), "another crate");
    assert_ne!(of(1.0, Some(0)), of(1.0, None), "in nothing");
    assert_ne!(of(1.0, None), of(1.5, None), "a bigger charge");
}

#[test]
fn an_effect_the_world_does_not_have_is_said_once() {
    let mut sim = Sim::new(field(14)).unwrap();
    for effect in ["none", "dust", "no_such", "no_such"] {
        let it = burst(json!({"effect": effect}));
        set_off(&mut sim, &it, [0.0, 1.0, 0.0], EntityId::NOBODY);
        steps(&mut sim, 1);
    }
    let said = sim.problems();
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].contains("`no_such`"), "{said:?}");
}

#[test]
fn a_burst_is_heard_as_a_burst_and_its_fragments_make_no_sound() {
    let heard = |ai_hears: bool| {
        let mut w = field(9);
        w.sound = Some(gamecraft_world::Sound::default());
        let ear = man(&mut w, [30.0, 0.0, 0.0], 0.0, vec![]);
        let mut sim = Sim::new(w).unwrap();
        let it = burst(json!({
            "fragments": {"count": 200, "mass_kg": 0.0005, "speed_mps": 900,
                "ballistic_coefficient": 50, "max_flight_s": 0.5},
            "sound": {"level_db": 170, "event": "big.bang", "ai_hears": ai_hears}}));
        set_off(&mut sim, &it, [0.0, 1.0, 0.0], EntityId::NOBODY);
        let events = steps(&mut sim, 30);
        assert!(!struck(&events).is_empty());
        events
            .iter()
            .filter(|e| e.kind.name() == "heard")
            .map(|e| serde_json::to_value(e).unwrap())
            .inspect(|e| assert_eq!(e["who"], ear.0))
            .collect::<Vec<_>>()
    };
    let one = heard(true);
    assert_eq!(one.len(), 1, "{one:?}");
    assert_eq!(one[0]["kind"], "burst");
    assert_eq!(one[0]["sound_event"], "big.bang");
    assert_eq!(one[0]["target"], serde_json::Value::Null);
    // It is a player's ear, without a behaviour: it hears what the AI does not.
    assert_eq!(heard(false).len(), 1);
}

/// The work of the ticks after a burst of 500 fragments (forty of them, one after the other)
/// and while the most goes off that can (the queue kept full with bursts of 512), among 100 men
/// and 100 walls, measured over hundreds of ticks after a warm-up: in release, on one core
/// (`round_cost.rs` says how).
#[test]
#[ignore = "a measurement, not a check"]
fn the_worst_tick_of_bursts() {
    let work = |sim: &Sim| {
        [
            sim.solid_tests(),
            sim.character_tests(),
            sim.round_entity_tests(),
        ]
    };
    for (what, fragments, flight_s) in [("one at a time", 500, 0.4), ("the queue full", 512, 2.0)] {
        let mut w = field(10);
        for i in 0..100u32 {
            let at = [
                f64::from(i % 10) * 4.0 - 18.0,
                0.0,
                f64::from(i / 10) * 4.0 - 18.0,
            ];
            let zones = vec![Component::HitZones(HitZones::default())];
            man(&mut w, at, 0.0, zones);
            wall(&mut w, [at[0] + 1.5, 0.0, at[2]], [0.3, 1.2, 2.0]);
        }
        let mut sim = Sim::new(w).unwrap();
        steps(&mut sim, 10);
        let it = burst(json!({
            "pressure": {"charge_kg": 5, "damage": 0.001, "end_m": 60},
            "fragments": {"count": fragments, "mass_kg": 0.0005, "speed_mps": 300,
                "diameter_mm": 4, "ballistic_coefficient": 200, "damage_per_joule": 0,
                "max_flight_s": flight_s}}));
        // By how many ticks after a burst: 0 is the tick it goes off in.
        let (mut by_age, mut all) = (vec![Vec::new(); 30], Vec::new());
        let mut most = [0u64; 4];
        let mut quiet = Vec::new();
        for tick in 0..1260usize {
            if tick < 60 {
                // Warming up, and what a tick costs without any.
            } else if fragments == 512 {
                while sim.bursts_waiting() < MAX_WAITING_BURSTS {
                    let i = sim.bursts_waiting() as u32;
                    let at = [f64::from(i % 16), 1.0, f64::from(i / 16)];
                    let at = [at[0] * 2.0 - 15.0, 1.0, at[2] * 2.0 - 15.0];
                    set_off(&mut sim, &it, at, EntityId::NOBODY);
                }
            } else if tick % 30 == 0 {
                set_off(&mut sim, &it, [0.0, 1.0, 0.0], EntityId::NOBODY);
            }
            let (before, flying) = (work(&sim), sim.live_fragments());
            let from = std::time::Instant::now();
            sim.step(1);
            let ms = from.elapsed().as_secs_f64() * 1000.0;
            sim.take_events();
            let after = work(&sim);
            if tick < 60 {
                quiet.push(ms);
            } else if tick >= 120 {
                all.push(ms);
                by_age[tick % 30].push(ms);
                let counts = [0, 1, 2].map(|i| after[i] - before[i]);
                for (m, n) in most
                    .iter_mut()
                    .zip(counts.into_iter().chain([flying as u64]))
                {
                    *m = (*m).max(n);
                }
            }
        }
        let said = |ms: &[f64]| {
            let mut ms = ms.to_vec();
            ms.sort_by(f64::total_cmp);
            format!(
                "median {:.3}, worst {:.3} ms",
                ms[ms.len() / 2],
                ms[ms.len() - 1]
            )
        };
        println!(
            "{what}, {fragments} fragments a burst: {} over {} ticks; without any {}",
            said(&all),
            all.len(),
            said(&quiet)
        );
        println!(
            "  at most in a tick: {} solids by steps and sight lines, {} men and {} entities by \
             fragments, {} flying",
            most[0], most[1], most[2], most[3]
        );
        if fragments == 500 {
            for (age, ms) in by_age.iter().enumerate().take(6) {
                println!("  {age} ticks after the burst: {}", said(ms));
            }
        }
    }
}
