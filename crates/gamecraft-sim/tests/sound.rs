//! Sound as simulation data (`docs/design/sound.md`): a world with `sound` settings hears by
//! level, a world without it keeps the rule of the launcher's `sound_range_m`.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;

use common::{add_shape, settle};
use gamecraft_sim::sound::{MAX_SOURCES_PER_TICK, level_db_at};
use gamecraft_sim::{BrainState, Event, EventKind, Input, Sim, SoundKind, Stance};
use gamecraft_world::{
    Attachment, Behaviour, BehaviourMode, Component, EntityDraft, EntityId, Launcher, Model, Sound,
    Terrain, TerrainSource, World,
};

/// A flat world `size_m` square with `sound` settings (the defaults unless `sound` says
/// otherwise), without wind.
fn sounding(size_m: f64, sound: Sound) -> World {
    let mut w = World::new("sound", 3);
    w.terrain = Some(Terrain {
        size_m,
        cell_m: size_m / 256.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    w.environment.wind_speed_mps = 0.0;
    w.sound = Some(sound);
    w
}

/// The defaults without the air's absorption, so distances are exact.
fn clear_air() -> Sound {
    Sound {
        air_db_per_km: 0.0,
        ..Sound::default()
    }
}

/// A launcher on a post at `at`, as given (most tests give a flight so short that nothing is
/// hit and a rate so slow that one shot is all).
fn add_gun(w: &mut World, at: [f64; 3], launcher: Launcher) -> EntityId {
    w.add_entity(EntityDraft {
        name: "gun".into(),
        position: at,
        components: vec![Component::Launcher(launcher)],
        ..EntityDraft::default()
    })
    .unwrap()
}

/// A launcher that fires once and whose projectile flies for a tenth of a tick: nothing is hit.
fn one_shot(launcher: Launcher) -> Launcher {
    Launcher {
        max_flight_s: 0.01,
        rate_s: 1000.0,
        ..launcher
    }
}

fn add_soldier(w: &mut World, name: &str, at: [f64; 3], more: Vec<Component>) -> EntityId {
    w.add_entity(EntityDraft {
        name: name.into(),
        position: at,
        components: [vec![Component::Character(Default::default())], more].concat(),
        ..EntityDraft::default()
    })
    .unwrap()
}

/// A solid wall across the north: `width` metres wide, 6 m tall, half a metre thick, standing
/// `range_m` north of the origin.
fn add_wall(w: &mut World, range_m: f64, width: f64) -> EntityId {
    add_shape(
        w,
        gamecraft_world::ShapeKind::Box,
        [width, 6.0, 0.5],
        [0.0, 0.0, -range_m],
        0.0,
        true,
    )
}

/// Fires the gun east, straight up a little so nothing is hit, and steps one tick: the events
/// of the shot.
fn shoot_east(sim: &mut Sim, gun: EntityId) -> Vec<Event> {
    sim.take_events();
    sim.fire(gun, Some(90.0), Some(80.0)).unwrap();
    sim.step(1);
    let mut events = sim.take_events();
    events.retain(|e| matches!(e.kind, EventKind::Heard { .. }));
    events
}

fn heard_of(events: &[Event], listener: EntityId) -> Option<(SoundKind, f64, [f64; 3])> {
    events.iter().find_map(|e| match e.kind {
        EventKind::Heard {
            who,
            kind: Some(kind),
            level_db: Some(level_db),
            point,
            ..
        } if who == listener => Some((kind, level_db, point)),
        _ => None,
    })
}

#[test]
fn a_shot_is_heard_at_100_m_and_not_at_6_km() {
    let mut w = sounding(16_384.0, Sound::default());
    let gun = add_gun(&mut w, [0.0, 0.0, 0.0], one_shot(Launcher::default()));
    let near = add_soldier(&mut w, "near", [0.0, 0.0, -100.0], vec![]);
    let far = add_soldier(&mut w, "far", [0.0, 0.0, -6000.0], vec![]);
    let mut sim = Sim::new(w).unwrap();
    settle(&mut sim);
    let events = shoot_east(&mut sim, gun);
    let (kind, level, point) = heard_of(&events, near).unwrap();
    assert_eq!(kind, SoundKind::Shot);
    assert_eq!(point, [0.0, 1.5, 0.0], "the muzzle of a post");
    // 160 dB at 1 m, 100 m away: 40 dB less by spreading, 1 by the air.
    assert!((level - 119.0).abs() < 0.01, "{level}");
    let ear = [0.0, 1.65, -100.0];
    assert!(
        (level - level_db_at(160.0, point_dist(point, ear), 0, &Sound::default())).abs() < 1e-9,
        "{level}"
    );
    assert!(heard_of(&events, far).is_none(), "{events:?}");
    assert_eq!(events.len(), 1);
}

#[test]
fn without_sound_settings_a_shot_is_heard_by_range_exactly_as_before() {
    let mut w = sounding(1024.0, Sound::default());
    w.sound = None;
    let gun = add_gun(
        &mut w,
        [0.0, 0.0, 0.0],
        one_shot(Launcher {
            sound_range_m: 400.0,
            sound_db: Some(1.0),
            ..Launcher::default()
        }),
    );
    let near = add_soldier(&mut w, "near", [0.0, 0.0, -300.0], vec![]);
    let _far = add_soldier(&mut w, "far", [0.0, 0.0, -450.0], vec![]);
    let runner = add_soldier(&mut w, "runner", [2.0, 0.0, 0.0], vec![]);
    let _listener = add_soldier(&mut w, "listener", [3.0, 0.0, 0.0], vec![]);
    let mut sim = Sim::new(w.clone()).unwrap();
    settle(&mut sim);
    let events = shoot_east(&mut sim, gun);
    // The two at 2 and 3 m of the second half of this test hear it too: three events, the far
    // one not among them.
    assert_eq!(events.len(), 3);
    assert!(events.iter().all(|e| match e.kind {
        EventKind::Heard { who, .. } => who != _far,
        _ => false,
    }));
    let mine = events
        .iter()
        .find(|e| matches!(e.kind, EventKind::Heard { who, .. } if who == near))
        .unwrap();
    let json = serde_json::to_value(mine).unwrap();
    assert_eq!(
        json,
        serde_json::json!({
            "tick": 1,
            "event": "heard",
            "who": near.0,
            "target": gun.0,
            "point": [0.0, 1.5, 0.0],
        }),
        "no kind and no level: the event of a world without sound, as it always was"
    );
    match &mine.kind {
        EventKind::Heard { kind, level_db, .. } => {
            assert_eq!((kind, level_db), (&None, &None));
        }
        other => panic!("{other:?}"),
    }
    // And no step sounds: a runner right next to a listener is not heard.
    let mut sim = Sim::new(w).unwrap();
    settle(&mut sim);
    sim.set_input(
        runner,
        Input {
            forward: 1.0,
            run: true,
            yaw_deg: 0.0,
            ..Input::default()
        },
    )
    .unwrap();
    sim.take_events();
    sim.step(120);
    assert!(
        sim.take_events().is_empty(),
        "nothing sounds without `sound`"
    );
    assert!(sim.audible([3.0, 1.65, 0.0], None).is_empty());
    assert_eq!(sim.sounds_dropped(), 0);
}

#[test]
fn a_suppressed_shot_is_not_heard_where_the_plain_one_is() {
    let plain = Launcher::default();
    let mut hushed = Model::of("models/launcher.glb");
    hushed.attachments.push(Attachment {
        silences_db: Some(25.0),
        ..Attachment::new("muzzle", "models/suppressor.glb")
    });
    let levels = |suppressed: bool| {
        let mut w = sounding(16_384.0, Sound::default());
        let extra = if suppressed {
            vec![Component::Model(hushed.clone())]
        } else {
            vec![]
        };
        let gun = w
            .add_entity(EntityDraft {
                name: "gun".into(),
                components: [vec![Component::Launcher(one_shot(plain.clone()))], extra].concat(),
                ..EntityDraft::default()
            })
            .unwrap();
        let close = add_soldier(&mut w, "close", [0.0, 0.0, -500.0], vec![]);
        let far = add_soldier(&mut w, "far", [0.0, 0.0, -3000.0], vec![]);
        let mut sim = Sim::new(w).unwrap();
        settle(&mut sim);
        let events = shoot_east(&mut sim, gun);
        (
            heard_of(&events, close).map(|(_, l, _)| l),
            heard_of(&events, far).is_some(),
        )
    };
    let (loud_close, loud_far) = levels(false);
    let (hushed_close, hushed_far) = levels(true);
    assert!(loud_far, "a rifle is noticed at 3 km");
    assert!(!hushed_far, "the same rifle with a suppressor is not");
    let (loud_close, hushed_close) = (loud_close.unwrap(), hushed_close.unwrap());
    let s = Sound::default();
    assert!((loud_close - 101.0).abs() < 0.05, "{loud_close}");
    assert!((hushed_close - 76.0).abs() < 0.05, "{hushed_close}");
    assert!(
        (loud_close - hushed_close - 25.0).abs() < 1e-9,
        "25 dB less"
    );
    assert!(
        (loud_close - level_db_at(160.0, 500.0, 0, &s)).abs() < 0.01,
        "{loud_close}"
    );
    assert!(
        (hushed_close - level_db_at(135.0, 500.0, 0, &s)).abs() < 0.01,
        "{hushed_close}"
    );
}

#[test]
fn a_wall_between_halves_the_audible_distance() {
    // 100 dB at 1 m against a threshold of 40 dB, in air that takes nothing: heard to
    // exactly 1000 m. One wall takes 6 dB: 10^(6/20) = 1.995 times nearer (a doubling of the
    // distance is 6.02 dB).
    let walled = |wall: bool, range_m: f64| {
        let mut w = sounding(4096.0, clear_air());
        if wall {
            add_wall(&mut w, 250.0, 600.0);
        }
        let gun = add_gun(
            &mut w,
            [0.0, 0.0, 0.0],
            one_shot(Launcher {
                sound_db: Some(100.0),
                ..Launcher::default()
            }),
        );
        let listener = add_soldier(&mut w, "listener", [0.0, 0.0, -range_m], vec![]);
        let mut sim = Sim::new(w).unwrap();
        settle(&mut sim);
        let events = shoot_east(&mut sim, gun);
        heard_of(&events, listener)
    };
    let just_in = walled(false, 999.0).unwrap();
    assert!(just_in.1 > 40.0 && just_in.1 < 40.01, "{just_in:?}");
    assert!(walled(false, 1001.0).is_none(), "just beyond 1000 m");
    // 6 dB is a hair short of 6.02: the wall leaves 501.19 m (half the distance, and 0.12 %
    // of it).
    let just_in = walled(true, 499.0).unwrap();
    assert!(just_in.1 > 40.0 && just_in.1 < 40.05, "{just_in:?}");
    assert!(
        walled(true, 503.0).is_none(),
        "the wall halves the distance"
    );
    assert!(walled(true, 999.0).is_none());
    // Two solids: twice the loss.
    let s = clear_air();
    assert!((level_db_at(100.0, 10.0, 2, &s) - (100.0 - 20.0 - 12.0)).abs() < 1e-12);
    // The same in the air of the defaults, with a rifle: noticed to about 4660 m in the open.
    // The wall's 6 dB are 6 dB less at every distance; how much distance they take depends on
    // how fast the level falls there: with the air's 10 dB per kilometre it falls 0.012 dB per
    // metre at 4.6 km, so a wall takes about 500 m of the range, not half of it.
    let noticed = |wall: bool, range_m: f64| {
        let mut w = sounding(16_384.0, Sound::default());
        if wall {
            add_wall(&mut w, 1000.0, 8000.0);
        }
        let gun = add_gun(&mut w, [0.0, 0.0, 0.0], one_shot(Launcher::default()));
        let listener = add_soldier(&mut w, "listener", [0.0, 0.0, -range_m], vec![]);
        let mut sim = Sim::new(w).unwrap();
        settle(&mut sim);
        let events = shoot_east(&mut sim, gun);
        heard_of(&events, listener).is_some()
    };
    assert!(noticed(false, 4600.0), "a rifle is noticed at 4600 m");
    assert!(!noticed(false, 4700.0), "and not at 4700 m");
    assert!(noticed(true, 4100.0), "behind a wall still at 4100 m");
    assert!(!noticed(true, 4200.0), "and behind a wall not at 4200 m");
}

#[test]
fn an_impact_is_a_sound_too() {
    let mut w = sounding(1024.0, Sound::default());
    let gun = add_gun(
        &mut w,
        [0.0, 0.0, 0.0],
        Launcher {
            max_flight_s: 10.0,
            rate_s: 1000.0,
            dispersion_mrad: 0.0,
            ..Launcher::default()
        },
    );
    // A wall 200 m north; a listener 20 m behind it, on the far side.
    add_wall(&mut w, 200.0, 100.0);
    let behind = add_soldier(&mut w, "behind", [0.0, 0.0, -220.0], vec![]);
    let mut sim = Sim::new(w).unwrap();
    settle(&mut sim);
    sim.take_events();
    sim.fire(gun, Some(0.0), Some(0.0)).unwrap();
    let mut impact = None;
    let mut shot_level = None;
    let defaults = Sound::default();
    for _ in 0..60 {
        sim.step(1);
        for e in sim.take_events() {
            match e.kind {
                EventKind::Hit { point, .. } => impact = Some(point),
                EventKind::Heard {
                    who,
                    target,
                    kind: Some(SoundKind::Shot),
                    level_db: Some(level),
                    ..
                } if who == behind && target == gun => shot_level = Some(level),
                _ => {}
            }
        }
        if impact.is_some() {
            break;
        }
    }
    let impact = impact.expect("the shot hits the wall");
    assert!((impact[2] + 199.75).abs() < 0.01, "{impact:?}");
    // The shot: 160 dB, 220 m away, through the wall.
    let shot_level = shot_level.expect("the shot is heard");
    assert!(
        (shot_level - level_db_at(160.0, 220.0, 1, &defaults)).abs() < 0.05,
        "{shot_level}"
    );
    // The impact, 20 m away through the wall it struck.
    let audible = sim.audible([0.0, 1.65, -220.0], None);
    let hit = audible
        .iter()
        .find(|a| a.kind == SoundKind::Impact)
        .expect("the impact is listed");
    assert_eq!(hit.source, gun, "the shooter caused it");
    assert_eq!(hit.solids, 1);
    assert!((hit.distance_m - 20.26).abs() < 0.01, "{}", hit.distance_m);
    assert!((hit.level_db - 52.66).abs() < 0.05, "{}", hit.level_db);
    assert!(
        (hit.level_db - level_db_at(85.0, hit.distance_m, 1, &defaults)).abs() < 1e-9,
        "{}",
        hit.level_db
    );
    assert_eq!(hit.direction_deg, Some(180.0), "south, where the wall is");
    assert_eq!(hit.tick, sim.tick(), "it is of the tick that just ended");
    assert!(
        audible
            .iter()
            .any(|a| a.kind == SoundKind::Shot && a.solids == 1),
        "the shot through the wall is listed too"
    );
}

#[test]
fn a_prone_crawl_is_not_heard_at_10_m_where_running_is() {
    let mut w = sounding(1024.0, Sound::default());
    let listener = add_soldier(&mut w, "listener", [0.0, 0.0, 0.0], vec![]);
    let runner = add_soldier(&mut w, "runner", [0.0, 0.0, -5.0], vec![]);
    let crawler = add_soldier(&mut w, "crawler", [5.0, 0.0, 0.0], vec![]);
    let mut sim = Sim::new(w).unwrap();
    settle(&mut sim);
    // The crawler gets down first, where it stands.
    sim.set_input(
        crawler,
        Input {
            stance: Stance::Prone,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(150);
    sim.take_events();
    sim.set_input(
        runner,
        Input {
            forward: 1.0,
            run: true,
            yaw_deg: 180.0,
            ..Input::default()
        },
    )
    .unwrap();
    // East is a yaw of 270 degrees (yaw_forward: (-sin, 0, -cos)): away from the listener.
    sim.set_input(
        crawler,
        Input {
            forward: 1.0,
            yaw_deg: 270.0,
            stance: Stance::Prone,
            ..Input::default()
        },
    )
    .unwrap();
    let mut heard_runner = 0;
    let mut lowest = f64::MAX;
    for _ in 0..240 {
        sim.step(1);
        for e in sim.take_events() {
            // Only what the listener hears (the runner and the crawler hear each other too).
            let EventKind::Heard {
                who,
                target,
                kind: Some(SoundKind::Footstep),
                level_db: Some(level),
                ..
            } = e.kind
            else {
                continue;
            };
            if who != listener {
                continue;
            }
            if target == runner {
                heard_runner += 1;
                lowest = lowest.min(level);
            } else {
                panic!("the crawl at 10 m is heard: {e:?}");
            }
        }
    }
    assert!(
        heard_runner >= 25,
        "{heard_runner} steps of the runner heard"
    );
    // Running is 75 dB at 1 m: a step at 10 m is 55 dB at the listener, one at most 15 m
    // (the farthest the runner got) 51.4.
    assert!(lowest > 51.0 && lowest < 52.5, "{lowest}");
    assert!(level_db_at(75.0, 10.0, 0, &clear_air()) > 55.0 - 1e-9);
    assert!(level_db_at(45.0, 10.0, 0, &Sound::default()) < 40.0);
    assert!(pos_x(&sim, crawler) > 5.5, "the crawler crawls east");
    assert!(
        sim.audible([0.0, 1.65, 0.0], Some(10.0))
            .iter()
            .all(|a| a.source == runner)
    );
}

fn point_dist(a: [f64; 3], b: [f64; 3]) -> f64 {
    let (dx, dy, dz) = (a[0] - b[0], a[1] - b[1], a[2] - b[2]);
    (dx * dx + dy * dy + dz * dz).sqrt()
}

fn pos_x(sim: &Sim, id: EntityId) -> f64 {
    sim.world().entity(id).unwrap().position[0]
}

#[test]
fn what_is_audible_at_a_point_lists_the_last_second() {
    let mut w = sounding(1024.0, Sound::default());
    let gun = add_gun(&mut w, [0.0, 0.0, 0.0], one_shot(Launcher::default()));
    let mut sim = Sim::new(w).unwrap();
    settle(&mut sim);
    sim.take_events();
    assert!(sim.audible([0.0, 1.65, -100.0], None).is_empty());
    sim.fire(gun, Some(90.0), Some(80.0)).unwrap();
    let at = [0.0, 1.65, -100.0];
    let sounds = sim.audible(at, None);
    assert_eq!(sounds.len(), 1);
    let s = &sounds[0];
    assert_eq!((s.kind, s.source, s.tick), (SoundKind::Shot, gun, 1));
    assert_eq!(s.point, [0.0, 1.5, 0.0]);
    assert_eq!(s.solids, 0);
    assert!((s.distance_m - 100.0001).abs() < 1e-3, "{}", s.distance_m);
    assert_eq!(
        s.direction_deg,
        Some(180.0),
        "the gun is south of the point"
    );
    assert!((s.level_db - 119.0).abs() < 0.01, "{}", s.level_db);
    assert!(
        sim.audible(at, Some(50.0)).is_empty(),
        "within 50 m: nothing"
    );
    assert_eq!(sim.audible(at, Some(101.0)).len(), 1);
    assert!(
        sim.audible([f64::NAN, 0.0, 0.0], None).is_empty(),
        "nowhere"
    );
    sim.step(59);
    assert_eq!(sim.audible(at, None).len(), 1, "still in the last second");
    sim.step(1);
    assert!(
        sim.audible(at, None).is_empty(),
        "a second later it is gone"
    );
}

#[test]
fn at_most_so_many_sounds_start_in_a_tick() {
    let mut w = sounding(4096.0, Sound::default());
    let mut soldiers = Vec::new();
    for i in 0..=MAX_SOURCES_PER_TICK as i64 {
        let x = 4.0 * (i - 64) as f64;
        let id = w
            .add_entity(EntityDraft {
                name: format!("soldier {i}"),
                position: [x, 0.0, 0.0],
                components: vec![
                    Component::Character(Default::default()),
                    Component::Launcher(one_shot(Launcher::default())),
                ],
                ..EntityDraft::default()
            })
            .unwrap();
        soldiers.push(id);
    }
    let mut sim = Sim::new(w).unwrap();
    settle(&mut sim);
    sim.take_events();
    for &id in &soldiers {
        sim.set_input(
            id,
            Input {
                fire: true,
                yaw_deg: 0.0,
                pitch_deg: 80.0,
                ..Input::default()
            },
        )
        .unwrap();
    }
    sim.step(1);
    let events = sim.take_events();
    let heard = events
        .iter()
        .filter(|e| matches!(e.kind, EventKind::Heard { .. }))
        .count();
    assert_eq!(sim.sounds_dropped(), 1, "one shot too many");
    assert_eq!(
        heard,
        MAX_SOURCES_PER_TICK * MAX_SOURCES_PER_TICK,
        "each kept shot is heard by every other character"
    );
    let first = soldiers[0];
    let last = *soldiers.last().unwrap();
    assert!(events.iter().any(|e| matches!(
        e.kind,
        EventKind::Heard { target, .. } if target == first
    )));
    assert!(
        !events.iter().any(|e| matches!(
            e.kind,
            EventKind::Heard { target, .. } if target == last
        )),
        "the last shot is one of the two left out"
    );
}

#[test]
fn an_enemy_step_sends_a_guard_searching_and_a_teammate_step_does_not() {
    let run = |team: &str| {
        let mut w = sounding(1024.0, Sound::default());
        let guard = add_soldier(
            &mut w,
            "guard",
            [0.0, 0.0, 0.0],
            vec![Component::Behaviour(Behaviour {
                mode: BehaviourMode::Guard,
                team: "red".into(),
                search_s: 5.0,
                ..Behaviour::default()
            })],
        );
        // A wall between them: the steps are heard through it, the runner is not seen.
        add_shape(
            &mut w,
            gamecraft_world::ShapeKind::Box,
            [40.0, 6.0, 0.5],
            [0.0, 0.0, 8.0],
            0.0,
            true,
        );
        let runner = w
            .add_entity(EntityDraft {
                name: "runner".into(),
                position: [0.0, 0.0, 12.0],
                components: vec![
                    Component::Character(Default::default()),
                    Component::Tags(gamecraft_world::Tags {
                        tags: vec![format!("team:{team}")],
                    }),
                ],
                ..EntityDraft::default()
            })
            .unwrap();
        let mut sim = Sim::new(w).unwrap();
        settle(&mut sim);
        sim.set_input(
            runner,
            Input {
                forward: 1.0,
                run: true,
                yaw_deg: 180.0,
                ..Input::default()
            },
        )
        .unwrap();
        (sim, guard, runner)
    };
    let (mut sim, guard, _runner) = run("blue");
    sim.step(60);
    let state = sim.brain(guard).unwrap().state;
    assert!(
        matches!(state, BrainState::Search { .. }),
        "the guard looks for the enemy it hears: {state:?}"
    );
    let (mut sim, guard, _runner) = run("red");
    sim.step(60);
    let state = sim.brain(guard).unwrap().state;
    assert_eq!(
        state,
        BrainState::Guard,
        "its own team's steps it lets pass"
    );
}

#[test]
fn the_same_sounds_give_the_same_hash() {
    let world = || {
        let mut w = sounding(1024.0, Sound::default());
        let gun = add_gun(&mut w, [0.0, 0.0, 0.0], one_shot(Launcher::default()));
        add_soldier(&mut w, "listener", [0.0, 0.0, 0.0], vec![]);
        let runner = add_soldier(&mut w, "runner", [5.0, 0.0, 5.0], vec![]);
        (w, gun, runner)
    };
    let (w, gun, runner) = world();
    let mut a = Sim::new(w).unwrap();
    let (w, gun_b, runner_b) = world();
    let mut b = Sim::new(w).unwrap();
    settle(&mut a);
    settle(&mut b);
    a.set_input(
        runner,
        Input {
            forward: 1.0,
            run: true,
            yaw_deg: 90.0,
            ..Input::default()
        },
    )
    .unwrap();
    b.set_input(
        runner_b,
        Input {
            forward: 1.0,
            run: true,
            yaw_deg: 90.0,
            ..Input::default()
        },
    )
    .unwrap();
    a.fire(gun, Some(90.0), Some(80.0)).unwrap();
    b.fire(gun_b, Some(90.0), Some(80.0)).unwrap();
    let mut steps = 0;
    for _ in 0..300 {
        a.step(1);
        b.step(1);
        assert_eq!(a.state_hash(), b.state_hash());
        steps += a
            .take_events()
            .iter()
            .filter(|e| {
                matches!(
                    e.kind,
                    EventKind::Heard {
                        kind: Some(SoundKind::Footstep),
                        ..
                    }
                )
            })
            .count();
        b.take_events();
    }
    assert!(steps > 0, "steps were taken and heard");
    // The same world without `sound` settings: how far anyone has gone towards a next step
    // is not kept, so nothing of it is hashed.
    let (mut w, gun, runner) = world();
    w.sound = None;
    let mut legacy = Sim::new(w).unwrap();
    settle(&mut legacy);
    legacy
        .set_input(
            runner,
            Input {
                forward: 1.0,
                run: true,
                yaw_deg: 90.0,
                ..Input::default()
            },
        )
        .unwrap();
    legacy.fire(gun, Some(90.0), Some(80.0)).unwrap();
    legacy.step(300);
    assert_ne!(legacy.state_hash(), a.state_hash());
}
