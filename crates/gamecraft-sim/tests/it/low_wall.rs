//! Crouching behind a low wall (`docs/design/ai.md`, *Cover*, 2026-12-11): a wall lower than
//! a character's standing eyes but higher than its crouched ones is cover for a crouched
//! body. The cover query weighs the places around a solid again with the character's own
//! crouched body wherever a standing one is seen, and offers the place with the stance it
//! needs; a behaviour that takes it goes down into the crouch to hide, out of the threat's
//! sight, and stands up at the same place to fire.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{add_shape, settle};
use gamecraft_sim::cover::{
    self, CoverAsk, CoverPoint, CoverSource, DEFAULT_CONCEALMENT_WEIGHT, Threat,
};
use gamecraft_sim::{BrainState, CoverPhase, EventKind, Sim, Stance};
use gamecraft_world::{
    Behaviour, BehaviourMode, Character, Component, EntityDraft, EntityId, Health, Launcher,
    ShapeKind, Tags, Terrain, TerrainSource, World,
};
use std::collections::BTreeMap;

/// A flat field of 300 m square at height 0, by day, without wind.
fn field() -> World {
    let mut world = World::new("field", 17);
    world.terrain = Some(Terrain {
        size_m: 300.0,
        cell_m: 300.0 / 64.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    world.environment.time_of_day_h = 12.0;
    world.environment.wind_speed_mps = 0.0;
    world
}

fn threat_at(point: [f64; 3]) -> Threat {
    Threat {
        point,
        entity: None,
    }
}

/// Asks for the cover of a standing character at `feet`, searched `search_m` around.
fn ask(feet: [f64; 3], search_m: f64, threats: &[Threat]) -> CoverAsk<'_> {
    CoverAsk {
        me: None,
        feet,
        height_m: 1.8,
        chest_m: 1.17,
        eye_m: 1.6,
        radius_m: 0.3,
        search_m,
        threats,
        friends: &[],
        concealment_weight: DEFAULT_CONCEALMENT_WEIGHT,
        towards: None,
        upright: 1.0,
        seated: None,
    }
}

fn horizontal(a: [f64; 3], b: [f64; 3]) -> f64 {
    let (dx, dz) = (b[0] - a[0], b[2] - a[2]);
    (dx * dx + dz * dz).sqrt()
}

fn team(name: &str) -> Component {
    Component::Tags(Tags {
        tags: vec![format!("team:{name}")],
    })
}

/// A rifle that fires a round a second, without spread, heard 400 m around.
fn rifle() -> Component {
    Component::Launcher(Launcher {
        muzzle_velocity_mps: 800.0,
        mass_kg: 0.0109,
        ballistic_coefficient: 200.0,
        dispersion_mrad: 0.0,
        rate_s: 1.0,
        magazine: 250,
        reload_s: 2.0,
        damage_per_joule: 0.05,
        muzzle_height_m: 1.5,
        max_flight_s: 60.0,
        sound_range_m: 400.0,
        ..Launcher::default()
    })
}

/// A character that takes a thousand hits, facing `yaw_deg`, with `extra` components.
fn soldier(
    w: &mut World,
    name: &str,
    at: [f64; 3],
    yaw_deg: f64,
    extra: Vec<Component>,
) -> EntityId {
    let mut components = vec![Component::Character(Character::default()), tough()];
    components.extend(extra);
    w.add_entity(EntityDraft {
        name: name.into(),
        position: at,
        rotation_y_deg: yaw_deg,
        components,
        ..EntityDraft::default()
    })
    .unwrap()
}

fn tough() -> Component {
    Component::Health(Health {
        max: 1e6,
        current: 1e6,
        ..Health::default()
    })
}

/// A red guard at `at` facing north with the AI numbers, a 12 m search for cover and no
/// reaction time, its behaviour tuned by `tune`, with `extra` components.
fn hider(
    w: &mut World,
    at: [f64; 3],
    tune: impl FnOnce(Behaviour) -> Behaviour,
    extra: Vec<Component>,
) -> EntityId {
    soldier(
        w,
        "guard",
        at,
        0.0,
        vec![
            Component::Behaviour(tune(Behaviour {
                mode: BehaviourMode::Guard,
                team: "red".into(),
                reaction_s: 0.0,
                spot_time_s: 0.5,
                cover_search_m: 12.0,
                engage_range_m: 200.0,
                view_range_m: 100.0,
                ..Behaviour::default()
            })),
            team("red"),
        ]
        .into_iter()
        .chain(extra)
        .collect(),
    )
}

/// A blue soldier with a rifle and no behaviour of its own: it fires only when told, but it
/// sees.
fn armed(w: &mut World, name: &str, at: [f64; 3], yaw_deg: f64) -> EntityId {
    soldier(w, name, at, yaw_deg, vec![rifle(), team("blue")])
}

/// The first tick at which `f` holds, stepping up to `until`; `None` when it never does.
fn first_tick(sim: &mut Sim, until: u64, mut f: impl FnMut(&Sim) -> bool) -> Option<u64> {
    while sim.tick() < until {
        if f(sim) {
            return Some(sim.tick());
        }
        sim.step(1);
    }
    f(sim).then_some(sim.tick())
}

#[test]
fn a_low_wall_is_cover_for_a_crouched_body_by_the_character_s_own_heights() {
    let none = BTreeMap::new();
    // The threat 30 m north, at the height of its eyes.
    let threats = [threat_at([0.0, 1.6, -30.0])];
    // Asked 3 m south of where the wall stands.
    let ask = ask([0.0, 0.0, 0.0], 10.0, &threats);
    // A wall 6 m long and 1 m high: a standing character is seen over it (its chest at
    // 1.17 m already), a crouched one (eyes at 0.88 m) is hidden. The place straight behind
    // it is offered for a crouched body, protected by the wall, and with the peek at the
    // place itself: it stands up there to fire.
    let mut w = field();
    let wall = add_shape(
        &mut w,
        ShapeKind::Box,
        [6.0, 1.0, 0.5],
        [0.0, 0.0, -3.0],
        0.0,
        true,
    );
    let found = cover::evaluate_world(&w, None, &none, &ask);
    let best = found.first().unwrap();
    assert_eq!(
        (best.source, best.stance, best.protected_by, best.protection),
        (CoverSource::Solid, Stance::Crouch, Some(wall), 1.0),
        "{best:?}"
    );
    assert!(
        best.point[0].abs() < 1e-6 && (best.point[2] + 2.15).abs() < 1e-6,
        "0.6 m behind the wall, straight ahead: {best:?}"
    );
    assert_eq!(best.reachable, Some(true));
    assert_eq!(best.peek, Some(best.point), "it stands up there to fire");
    // The places beside the ends of the wall are seen around them, crouched or standing: the
    // crouched place is the one.
    let crouched: Vec<&CoverPoint> = found
        .iter()
        .filter(|c| c.stance == Stance::Crouch)
        .collect();
    assert_eq!(crouched.len(), 1, "{crouched:?}");
    assert!(
        found
            .iter()
            .filter(|c| c.stance == Stance::Stand && c.source == CoverSource::Solid)
            .all(|c| c.protection == 0.0),
        "nothing else around the wall is cover: {found:?}"
    );
    // Where the character stands, 3 m behind the wall, it is seen.
    let here = found
        .iter()
        .find(|c| c.source == CoverSource::Here)
        .unwrap();
    assert_eq!((here.protection, here.stance), (0.0, Stance::Stand));
    // Standing at the crouched place it is seen as well: it is the crouch that hides it.
    let standing = CoverAsk {
        feet: best.point,
        ..ask
    };
    let here = cover::evaluate_world(&w, None, &none, &standing)
        .into_iter()
        .find(|c| c.source == CoverSource::Here)
        .unwrap();
    assert_eq!((here.protection, here.stance), (0.0, Stance::Stand));
    // The running world agrees with the document.
    let sim = Sim::new(w.clone()).unwrap();
    assert_eq!(sim.cover(&ask), found);
    // Asked with its body on its way down (a character is asked with the posture it has),
    // the place is the same: cover crouched, to stand up over it from, not a standing body's
    // cover for a body that happens to be low.
    let down = CoverAsk {
        height_m: 0.8 * 1.8,
        chest_m: 0.8 * 1.17,
        eye_m: 0.8 * 1.6,
        upright: 0.8,
        ..ask
    };
    let found = cover::evaluate_world(&w, None, &none, &down);
    let best = found.first().unwrap();
    assert_eq!(
        (
            best.source,
            best.stance,
            best.protection,
            best.protected_by,
            best.peek
        ),
        (
            CoverSource::Solid,
            Stance::Crouch,
            1.0,
            Some(wall),
            Some(best.point)
        ),
        "{best:?}"
    );
    // A wall taller than a standing character's eyes is cover standing, as it always was:
    // nothing makes it crouch. (The best of the list may be a ring point farther back in its
    // shade, which steps sideways to see round the wall's end: a place is sought by score.)
    w.remove_entity(wall);
    let tall = add_shape(
        &mut w,
        ShapeKind::Box,
        [6.0, 2.2, 0.5],
        [0.0, 0.0, -3.0],
        0.0,
        true,
    );
    let found = cover::evaluate_world(&w, None, &none, &ask);
    assert!(found.iter().all(|c| c.stance == Stance::Stand), "{found:?}");
    let behind = found
        .iter()
        .find(|c| c.source == CoverSource::Solid && c.protected_by == Some(tall))
        .unwrap();
    assert_eq!(
        (behind.stance, behind.protection),
        (Stance::Stand, 1.0),
        "{behind:?}"
    );
    assert!(
        behind.point[0].abs() < 1e-6 && (behind.point[2] + 2.15).abs() < 1e-6,
        "straight behind it, where it was offered the crouch: {behind:?}"
    );
    // Asked with its body all the way down, it is cover standing still: whoever asks.
    let crouched = CoverAsk {
        height_m: 0.55 * 1.8,
        chest_m: 0.55 * 1.17,
        eye_m: 0.55 * 1.6,
        upright: 0.55,
        ..ask
    };
    let found = cover::evaluate_world(&w, None, &none, &crouched);
    let behind = found
        .iter()
        .find(|c| c.source == CoverSource::Solid && c.protected_by == Some(tall))
        .unwrap();
    assert_eq!(
        (behind.stance, behind.protection),
        (Stance::Stand, 1.0),
        "{behind:?}"
    );
    // The heights are the character's own. One 2.2 m tall, its eyes at 2 m, has its crouched
    // eyes at 1.1 m: over the wall of 1 m, and seen there. For it the wall is no cover.
    w.remove_entity(tall);
    let low = add_shape(
        &mut w,
        ShapeKind::Box,
        [6.0, 1.0, 0.5],
        [0.0, 0.0, -3.0],
        0.0,
        true,
    );
    let big = CoverAsk {
        height_m: 2.2,
        chest_m: 1.43,
        eye_m: 2.0,
        ..ask
    };
    let found = cover::evaluate_world(&w, None, &none, &big);
    assert!(
        found
            .iter()
            .all(|c| c.stance == Stance::Stand && c.protection == 0.0),
        "{found:?}"
    );
    // A wall lower than a crouched body hides nobody: no cover is offered, and none prone (a
    // wall is not a fallen trunk).
    w.remove_entity(low);
    add_shape(
        &mut w,
        ShapeKind::Box,
        [6.0, 0.5, 0.5],
        [0.0, 0.0, -3.0],
        0.0,
        true,
    );
    let found = cover::evaluate_world(&w, None, &none, &ask);
    assert!(
        found
            .iter()
            .all(|c| c.stance == Stance::Stand && c.protection == 0.0),
        "{found:?}"
    );
}

#[test]
fn a_soldier_crouches_behind_a_low_wall_out_of_sight_and_stands_up_to_fire() {
    // A wall 8 m long and 1 m high 3 m north of the guard; a blue soldier 30 m north of it,
    // which fires only when told.
    let mut w = field();
    let wall = add_shape(
        &mut w,
        ShapeKind::Box,
        [8.0, 1.0, 0.5],
        [12.0, 0.0, -3.0],
        0.0,
        true,
    );
    let guard = hider(
        &mut w,
        [12.0, 0.0, 0.0],
        |b| Behaviour { calm_s: 600.0, ..b },
        vec![rifle()],
    );
    let blue = armed(&mut w, "blue", [12.0, 0.0, -30.0], 180.0);
    let fight = || {
        let mut sim = Sim::new(w.clone()).unwrap();
        settle(&mut sim);
        (sim, guard, blue, wall)
    };
    let (mut sim, guard, blue, wall) = fight();
    // In the open it is seen. It knows the enemy soon enough to react to it (knowledge 0.25,
    // `design/ai.md`, *Knowledge*) and takes the wall from the alert: the place straight
    // ahead, for a crouched body.
    assert!(sim.sees(blue, guard), "in the open, it is seen");
    let chosen = first_tick(&mut sim, 120, |s| {
        s.ai(guard).is_some_and(|a| {
            a.cover
                .is_some_and(|c| c.at.stance == Stance::Crouch && c.at.source == CoverSource::Solid)
        })
    })
    .expect("it takes the wall");
    assert!(chosen < 60, "at once: tick {chosen}");
    let c = sim.ai(guard).unwrap().cover.unwrap();
    assert_eq!(
        (c.at.protected_by, c.at.protection, c.at.peek),
        (Some(wall), 1.0, Some(c.at.point)),
        "it stands up where it hides to fire: {c:?}"
    );
    assert!(
        (c.at.point[0] - 12.0).abs() < 1e-6 && (c.at.point[2] + 2.15).abs() < 1e-6,
        "{c:?}"
    );
    // It goes there and crouches behind the wall: out of the blue soldier's sight while it
    // is down, standing up at the same place to fire, and down again: every tick counted.
    let mut down_since = None;
    let mut up_since = None;
    let (mut hidden, mut exposed) = (0, 0);
    let mut first_shot = None;
    let mut hits = 0;
    let end = chosen + 60 * 20;
    while sim.tick() < end {
        sim.step(1);
        hits += sim
            .take_events()
            .iter()
            .filter(|e| matches!(&e.kind, EventKind::Hit { target: Some(t), .. } if *t == blue))
            .count();
        if first_shot.is_none()
            && sim
                .take_fired()
                .iter()
                .any(|s| s.entity == guard && s.fired.fires())
        {
            first_shot = Some((sim.tick(), sim.posture(guard).unwrap().upright));
        } else {
            sim.take_fired();
        }
        let ai = sim.ai(guard).unwrap();
        let cover = ai.cover.expect("it keeps its cover");
        assert_eq!(
            (cover.at.source, cover.at.stance, cover.at.protected_by),
            (CoverSource::Solid, Stance::Crouch, Some(wall)),
            "{cover:?}"
        );
        let p = sim.world().entity(guard).unwrap().position;
        let upright = sim.posture(guard).unwrap().upright;
        if horizontal(p, cover.at.point) > 0.35 {
            assert!(
                matches!(cover.phase, CoverPhase::Move { .. }),
                "{cover:?} at {p:?}"
            );
            assert!(sim.sees(blue, guard), "on its way, in the open, it is seen");
            down_since = None;
            up_since = None;
            continue;
        }
        match cover.phase {
            CoverPhase::Hide { .. } => {
                up_since = None;
                let since = *down_since.get_or_insert(sim.tick());
                // Half a second after it began to hide (the time a body takes to crouch), it
                // is down and out of sight.
                if sim.tick() >= since + 30 {
                    assert!(upright <= 0.56, "crouched: {upright}");
                    assert!(!sim.sees(blue, guard), "hidden behind the wall");
                    hidden += 1;
                }
            }
            CoverPhase::Peek { .. } => {
                down_since = None;
                let since = *up_since.get_or_insert(sim.tick());
                if sim.tick() >= since + 30 {
                    assert!(upright >= 0.9, "up to fire: {upright}");
                    assert!(sim.sees(blue, guard), "standing at its peek, it is seen");
                    exposed += 1;
                }
            }
            CoverPhase::Move { .. } => {}
        }
    }
    assert!(
        hidden >= 120,
        "down and hidden for two seconds at least: {hidden}"
    );
    assert!(exposed >= 60, "up to fire for a second at least: {exposed}");
    first_shot.expect("it fires within 20 s");
    assert!(hits >= 1, "a round of the guard reached the blue soldier");
    // The same fight, the same hash.
    let hash = sim.state_hash();
    drop(sim);
    let (mut again, _, _, _) = fight();
    while again.tick() < end {
        again.step(1);
        again.take_events();
        again.take_fired();
    }
    assert_eq!(again.state_hash(), hash);
    // Behind a wall taller than its standing eyes it hides standing: nothing makes it crouch.
    // The guard stands past the wall's end, where it sees the enemy, and the place hidden
    // from the enemy is behind the wall.
    let mut w = field();
    let wall = add_shape(
        &mut w,
        ShapeKind::Box,
        [8.0, 2.2, 0.5],
        [12.0, 0.0, -3.0],
        0.0,
        true,
    );
    let guard = hider(
        &mut w,
        [17.0, 0.0, 0.0],
        |b| Behaviour { calm_s: 600.0, ..b },
        vec![rifle()],
    );
    let _blue = armed(&mut w, "blue", [12.0, 0.0, -30.0], 180.0);
    let mut sim = Sim::new(w).unwrap();
    settle(&mut sim);
    let chosen = first_tick(&mut sim, 120, |s| {
        s.ai(guard).is_some_and(|a| a.cover.is_some())
    })
    .expect("it takes the wall");
    assert!(chosen < 60, "at once: tick {chosen}");
    let c = sim.ai(guard).unwrap().cover.unwrap();
    assert_eq!(
        (c.at.stance, c.at.protected_by, c.at.protection),
        (Stance::Stand, Some(wall), 1.0),
        "{c:?}"
    );
    // Twelve seconds, every tick: it asks to stand and it stands.
    let end = chosen + 60 * 12;
    while sim.tick() < end {
        sim.step(1);
        sim.take_events();
        sim.take_fired();
        assert_eq!(sim.input(guard).unwrap().stance, Stance::Stand);
        assert!(sim.posture(guard).unwrap().upright >= 0.99);
        let cover = sim.ai(guard).unwrap().cover.expect("it keeps its cover");
        assert_eq!(cover.at.stance, Stance::Stand, "{cover:?}");
        assert!(
            matches!(
                sim.brain(guard).unwrap().state,
                BrainState::Search { .. } | BrainState::Engage { .. } | BrainState::Alert { .. }
            ),
            "it is still in a fight"
        );
    }
}
