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

use crate::common;

use common::{add_shape, settle};
use gamecraft_math::{Portable, rad_to_deg};
use gamecraft_sim::sound::{
    MAX_SOURCES_PER_TICK, SOUND_SPEED_MPS, crack_level_db, flyby_level_db, level_db_at,
};
use gamecraft_sim::{
    BrainState, DT, DistanceBand, Event, EventKind, Input, Sim, SoundKind, Stance,
};
use gamecraft_world::{
    Attachment, Behaviour, BehaviourMode, Component, EntityDraft, EntityId, Launcher, MadeOf,
    Material, Model, ShapeKind, Sound, Terrain, TerrainSource, World,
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

/// The furthest a rifle is noticed, 4.7 km, takes 13.7 s to be heard: this many ticks cover
/// the arrival of every sound of these worlds.
const UNTIL_HEARD: u32 = 900;

/// Steps `ticks` ticks and hands out every `heard` event of them.
fn listen(sim: &mut Sim, ticks: u32) -> Vec<Event> {
    let mut events = Vec::new();
    for _ in 0..ticks {
        sim.step(1);
        events.extend(
            sim.take_events()
                .into_iter()
                .filter(|e| matches!(e.kind, EventKind::Heard { .. })),
        );
    }
    events
}

/// Fires the gun east, straight up a little so nothing is hit, and steps until every ear
/// that hears the shot has: the `heard` events of the shot.
fn shoot_east(sim: &mut Sim, gun: EntityId) -> Vec<Event> {
    sim.take_events();
    sim.fire(gun, Some(90.0), Some(80.0)).unwrap();
    listen(sim, UNTIL_HEARD)
}

/// What `listener` heard, first things first.
fn heard_of(events: &[Event], listener: EntityId) -> Option<(SoundKind, f64, [f64; 3])> {
    events.iter().find_map(|e| match e.kind {
        EventKind::Heard {
            who: Some(who),
            kind: Some(kind),
            level_db: Some(level_db),
            point,
            ..
        } if who == listener => Some((kind, level_db, point)),
        _ => None,
    })
}

/// What `listener` heard of the kind, in the order it reached the ear.
fn heard_kinds(events: &[Event], listener: EntityId) -> Vec<SoundKind> {
    events
        .iter()
        .filter_map(|e| match e.kind {
            EventKind::Heard {
                who: Some(who),
                kind: Some(kind),
                ..
            } if who == listener => Some(kind),
            _ => None,
        })
        .collect()
}

/// A launcher whose round flies 900 m/s and keeps it (no drag to speak of), without
/// dispersion, for the cracks.
fn fast_round() -> Launcher {
    Launcher {
        muzzle_velocity_mps: 900.0,
        ballistic_coefficient: 100_000.0,
        dispersion_mrad: 0.0,
        diameter_mm: Some(5.56),
        rate_s: 1000.0,
        max_flight_s: 3.0,
        ..Launcher::default()
    }
}

/// A world with `sound` settings and a post at the origin whose launcher is `launcher`, from
/// which a round goes north and passes the ears of listeners `off_x` metres east of its path,
/// 600 m downrange, at the height of their eyes (the shot is raised for the drop).
fn downrange(
    launcher: Launcher,
    off_x: &[f64],
    ear: Option<[f64; 3]>,
) -> (Sim, EntityId, Vec<EntityId>) {
    downrange_with(launcher, off_x, ear, Sound::default())
}

/// [`downrange`] with the sound settings `sound`.
fn downrange_with(
    launcher: Launcher,
    off_x: &[f64],
    ear: Option<[f64; 3]>,
    sound: Sound,
) -> (Sim, EntityId, Vec<EntityId>) {
    let mut w = sounding(2048.0, sound);
    let speed = launcher.muzzle_velocity_mps;
    let gun = add_gun(&mut w, [0.0, 0.0, 0.0], launcher);
    let listeners = off_x
        .iter()
        .map(|&x| add_soldier(&mut w, "listener", [x, 0.0, -600.0], vec![]))
        .collect();
    let mut sim = Sim::new(w).unwrap();
    settle(&mut sim);
    sim.take_events();
    // The bore is 1.5 m up, the eyes 1.65: over 600 m a round of 900 m/s drops 2.18 m in
    // 2/3 s, so the shot is raised by (2.18 + 0.15) m over 600 m; a slower round drops
    // more over its longer flight and is raised for its own.
    let flight = 600.0 / speed;
    let rise = 0.5 * 9.81 * flight * flight + 0.15;
    let pitch = rad_to_deg((rise / 600.0).patan());
    sim.listen(ear).unwrap();
    sim.fire(gun, Some(0.0), Some(pitch)).unwrap();
    (sim, gun, listeners)
}

#[test]
fn a_shot_is_heard_at_100_m_and_not_at_6_km() {
    let mut w = sounding(16_384.0, Sound::default());
    let gun = add_gun(&mut w, [0.0, 0.0, 0.0], one_shot(Launcher::default()));
    let near = add_soldier(&mut w, "near", [0.0, 0.0, -100.0], vec![]);
    let far = add_soldier(&mut w, "far", [0.0, 0.0, -6000.0], vec![]);
    let mut sim = Sim::new(w).unwrap();
    settle(&mut sim);
    let shot_tick = sim.tick();
    let events = shoot_east(&mut sim, gun);
    let (kind, level, point) = heard_of(&events, near).unwrap();
    assert_eq!(kind, SoundKind::Blast, "a shot reaches an ear as its blast");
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
    // It comes 0.29 s later, when the blast reaches the ear: in the 18th tick after the
    // shot's, half way into it, saying from how far and from where.
    let EventKind::Heard {
        arrive_tick,
        arrive_offset_s,
        distance_m,
        direction_deg,
        distance_band,
        ..
    } = &events[0].kind
    else {
        panic!("a heard event");
    };
    assert_eq!(events[0].tick, shot_tick + 18);
    assert_eq!(*arrive_tick, Some(shot_tick + 18));
    assert!((arrive_offset_s.unwrap() / DT - 0.4927).abs() < 1e-3);
    assert!((distance_m.unwrap() - 100.0001).abs() < 1e-3);
    assert_eq!(
        *direction_deg,
        Some(180.0),
        "the gun is south of the listener"
    );
    assert_eq!(*distance_band, Some(DistanceBand::Middle));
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
        EventKind::Heard { who, .. } => who != Some(_far),
        _ => false,
    }));
    let mine = events
        .iter()
        .find(|e| matches!(e.kind, EventKind::Heard { who, .. } if who == Some(near)))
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
    let world = || {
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
        (sim, gun, behind)
    };
    let (mut sim, gun, behind) = world();
    // The impact reaches the ear 0.06 s after the hit (a quarter of a second after the
    // shot), the blast 0.64 s after the shot: both are heard, the impact first, as it is.
    let events = listen(&mut sim, 60);
    let shot_level = events
        .iter()
        .find_map(|e| match e.kind {
            EventKind::Heard {
                who: Some(who),
                target,
                kind: Some(SoundKind::Blast),
                level_db: Some(level),
                ..
            } if who == behind && target == gun => Some(level),
            _ => None,
        })
        .expect("the shot is heard");
    assert_eq!(
        heard_kinds(&events, behind),
        vec![SoundKind::Impact, SoundKind::Blast],
        "the impact of 20 m, then the blast of 220 m"
    );
    let defaults = Sound::default();
    let (mut sim, gun, _behind) = world();
    let mut impact = None;
    for _ in 0..60 {
        sim.step(1);
        for e in sim.take_events() {
            if let EventKind::Hit { point, .. } = e.kind {
                impact = Some(point);
            }
        }
        if impact.is_some() {
            break;
        }
    }
    let impact = impact.expect("the shot hits the wall");
    assert!((impact[2] + 199.75).abs() < 0.01, "{impact:?}");
    // The shot: 160 dB, 220 m away, through the wall.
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
            if who != Some(listener) {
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
    // The volley of the first tick only: the triggers come up before a second one.
    sim.step(1);
    for &id in &soldiers {
        sim.set_input(id, Input::default()).unwrap();
    }
    let mut events = sim.take_events();
    events.extend(listen(&mut sim, 120));
    // The blasts: the rounds go straight up beside each other, and crack for their neighbours.
    let heard = events
        .iter()
        .filter(|e| {
            matches!(
                e.kind,
                EventKind::Heard {
                    kind: Some(SoundKind::Blast),
                    ..
                }
            )
        })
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
        EventKind::Heard {
            target,
            kind: Some(SoundKind::Blast),
            ..
        } if target == first
    )));
    assert!(
        !events.iter().any(|e| matches!(
            e.kind,
            EventKind::Heard {
                target,
                kind: Some(SoundKind::Blast),
                ..
            } if target == last
        )),
        "the last shot is one of the two left out (its round still cracks)"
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

#[test]
fn a_blast_reaches_an_ear_686_m_away_two_seconds_later() {
    let mut w = sounding(4096.0, Sound::default());
    // The bore at the height of the listener's eyes: exactly 686 m between them.
    let gun = add_gun(
        &mut w,
        [0.0, 0.0, 0.0],
        one_shot(Launcher {
            muzzle_height_m: 1.65,
            ..Launcher::default()
        }),
    );
    let listener = add_soldier(&mut w, "listener", [0.0, 0.0, -686.0], vec![]);
    let mut sim = Sim::new(w).unwrap();
    settle(&mut sim);
    sim.take_events();
    let shot_tick = sim.tick();
    sim.fire(gun, Some(90.0), Some(80.0)).unwrap();
    assert!(
        sim.take_events().is_empty(),
        "the blast is not heard as the shot is made"
    );
    assert_eq!(sim.pending(), 1, "one blast is on its way");
    // Two ticks short of two seconds: nothing yet.
    assert!(listen(&mut sim, 119).is_empty());
    let events = listen(&mut sim, 1);
    assert_eq!(events.len(), 1, "{events:?}");
    let EventKind::Heard {
        who,
        kind,
        arrive_tick,
        arrive_offset_s,
        distance_m,
        distance_band,
        level_db,
        ..
    } = &events[0].kind
    else {
        panic!("a heard event");
    };
    assert_eq!((*who, *kind), (Some(listener), Some(SoundKind::Blast)));
    assert_eq!(events[0].tick, shot_tick + 120, "686 m is two seconds");
    assert_eq!(*arrive_tick, Some(shot_tick + 120));
    assert!(
        (arrive_offset_s.unwrap() - DT).abs() < 1e-12,
        "at the end of that tick"
    );
    assert!((distance_m.unwrap() - 686.0).abs() < 1e-6);
    assert_eq!(*distance_band, Some(DistanceBand::Far));
    let level = level_db.unwrap();
    assert!((level - level_db_at(160.0, 686.0, 0, &Sound::default())).abs() < 1e-9);
    assert_eq!(sim.pending(), 0);
}

#[test]
fn a_supersonic_round_cracks_before_its_blast() {
    let (mut sim, gun, listeners) = downrange(fast_round(), &[5.0], None);
    let listener = listeners[0];
    let shot_tick = sim.tick();
    let events = listen(&mut sim, 200);
    assert_eq!(
        heard_kinds(&events, listener),
        vec![SoundKind::Crack, SoundKind::Flyby, SoundKind::Blast],
        "the crack, then the flyby, then the blast"
    );
    let (crack, blast) = (&events[0], &events[2]);
    assert_eq!(crack.tick, shot_tick + 41, "as the round passes, 0.68 s");
    assert_eq!(blast.tick, shot_tick + 105, "600 m of air, 1.75 s");
    assert!(crack.tick < blast.tick);
    let EventKind::Heard {
        target,
        miss_m,
        level_db,
        distance_m,
        point,
        kind,
        ..
    } = &crack.kind
    else {
        panic!("a heard event");
    };
    assert_eq!((*target, *kind), (gun, Some(SoundKind::Crack)));
    assert!((miss_m.unwrap() - 5.0).abs() < 0.05, "{}", miss_m.unwrap());
    // 2.06 m before the closest approach, 5.41 m from the ear: 140 dB at 1 m, 10.5 less
    // at 5 m, 0.05 by the air.
    assert!((point[2] + 597.94).abs() < 0.05, "{point:?}");
    assert!((distance_m.unwrap() - 5.41).abs() < 0.05);
    assert!(
        (level_db.unwrap() - 129.5).abs() < 0.3,
        "{}",
        level_db.unwrap()
    );
    // The blast comes from the muzzle, with its band.
    let EventKind::Heard {
        point: muzzle,
        distance_band,
        kind,
        ..
    } = &blast.kind
    else {
        panic!("a heard event");
    };
    assert_eq!(*kind, Some(SoundKind::Blast));
    assert_eq!(muzzle, &[0.0, 1.5, 0.0]);
    assert_eq!(*distance_band, Some(DistanceBand::Far));
    // The shooter hears neither: nobody hears their own shot.
    assert!(heard_of(&events, gun).is_none());
}

#[test]
fn a_subsonic_round_gives_no_crack_but_a_flyby() {
    let slow = Launcher {
        muzzle_velocity_mps: 300.0,
        max_flight_s: 4.0,
        ..fast_round()
    };
    let (mut sim, _gun, listeners) = downrange(slow, &[5.0], None);
    let events = listen(&mut sim, 400);
    // No crack below the speed of sound, but the hiss of its going by: after the blast,
    // as a round slower than sound is outrun by its own muzzle report, and before the
    // impact of the round, which falls to the ground beyond.
    assert_eq!(
        heard_kinds(&events, listeners[0]),
        vec![SoundKind::Blast, SoundKind::Flyby, SoundKind::Impact]
    );
    let EventKind::Heard {
        kind: Some(SoundKind::Flyby),
        speed_mps,
        miss_m,
        ..
    } = &events[1].kind
    else {
        panic!("a flyby");
    };
    assert!((speed_mps.unwrap() - 300.0).abs() < 1.0, "{speed_mps:?}");
    assert!((miss_m.unwrap() - 5.0).abs() < 0.01, "{miss_m:?}");
}

/// The flyby a listener heard, if any.
fn flyby_of(events: &[Event], listener: EntityId) -> Option<Event> {
    events
        .iter()
        .find(|e| matches!(e.kind, EventKind::Heard { who: Some(who), kind: Some(SoundKind::Flyby), .. } if who == listener))
        .cloned()
}

#[test]
fn a_round_passing_3_m_away_raises_one_flyby_and_one_at_30_m_none() {
    let (mut sim, gun, listeners) = downrange(fast_round(), &[3.0, 30.0], None);
    let shot_tick = sim.tick();
    let events = listen(&mut sim, 200);
    // Within the 10 m of the settings: the crack, the flyby, the blast, once each.
    let near = listeners[0];
    assert_eq!(
        heard_kinds(&events, near),
        vec![SoundKind::Crack, SoundKind::Flyby, SoundKind::Blast]
    );
    let Some(Event {
        kind:
            EventKind::Heard {
                point,
                miss_m,
                speed_mps,
                level_db,
                distance_m,
                ..
            },
        tick,
    }) = flyby_of(&events, near)
    else {
        panic!("a flyby for the listener 3 m from the path");
    };
    // The closed form: a straight path along x = 0, the ear 3 m east of it.
    assert!((miss_m.unwrap() - 3.0).abs() < 0.01, "{}", miss_m.unwrap());
    assert!((distance_m.unwrap() - 3.0).abs() < 0.01);
    // Nearest where the ear is, 600 m downrange, at the tick the round passes it.
    assert!((point[2] + 600.0).abs() < 0.02, "{point:?}");
    assert_eq!(tick, shot_tick + 41);
    assert!((speed_mps.unwrap() - 899.0).abs() < 1.0, "{speed_mps:?}");
    // 100 dB at 1 m for the reference round, 10 less at 3 m, and 0.02 for the speed.
    let expected = flyby_level_db(5.56, speed_mps.unwrap()) - 10.0 * 3.0.plog10();
    assert!(
        (level_db.unwrap() - expected).abs() < 0.1,
        "{level_db:?} vs {expected}"
    );
    // At 30 m the crack is still heard (within its 50 m), but no flyby.
    assert_eq!(
        heard_kinds(&events, listeners[1]),
        vec![SoundKind::Crack, SoundKind::Blast],
        "beyond the flyby distance"
    );
    // The shooter hears nothing of its own round.
    assert!(heard_of(&events, gun).is_none());
}

#[test]
fn a_flyby_is_in_the_hash_only_while_its_round_flies_on() {
    // The same play twice, with the flyby distance set to 0 at the same tick: once before
    // the round passes the listener (no flyby) and once after it (the flyby was raised). The
    // hashes are the same until then, differ while the round flies on with the flyby it
    // raised, and are the same again once the round is gone and the flyby is forgotten.
    let hashes = |off_at: u32| {
        let (mut sim, _, _) = downrange_with(fast_round(), &[3.0], None, Sound::default());
        let mut out = Vec::new();
        for tick in 1..=200 {
            if tick == off_at {
                let mut world = sim.world().clone();
                world.sound.as_mut().unwrap().flyby_m = 0.0;
                sim.replace_world_whole(world).unwrap();
            }
            listen(&mut sim, 1);
            if [19u32, 47, 200].contains(&tick) {
                out.push(sim.state_hash());
            }
        }
        out
    };
    let (none, raised) = (hashes(20), hashes(46));
    assert_eq!(none[0], raised[0], "before the round passed");
    assert_ne!(
        none[1], raised[1],
        "the flyby raised for the listener is hashed"
    );
    assert_eq!(none[2], raised[2], "the round is gone, and so is its flyby");
    // The host's ear's flyby is nobody's: an ear where the listener stands moves no hash.
    let hashes = |ear: Option<[f64; 3]>| {
        let (mut sim, _, _) = downrange_with(fast_round(), &[], ear, Sound::default());
        listen(&mut sim, 47);
        sim.state_hash()
    };
    assert_eq!(
        hashes(Some([3.0, 1.65, -600.0])),
        hashes(None),
        "the ear is in no state hash"
    );
}

#[test]
fn the_crack_level_falls_with_the_miss_distance() {
    let (mut sim, gun, listeners) = downrange(fast_round(), &[1.0, 5.0, 20.0, 49.0, 60.0], None);
    let events = listen(&mut sim, 200);
    let cracks: Vec<(f64, f64, f64)> = listeners
        .iter()
        .filter_map(|&l| {
            let (index, _) = events.iter().enumerate().find(|(_, e)| match e.kind {
                EventKind::Heard {
                    who: Some(who),
                    kind: Some(SoundKind::Crack),
                    ..
                } => who == l,
                _ => false,
            })?;
            let EventKind::Heard {
                miss_m,
                level_db,
                distance_m,
                ..
            } = &events[index].kind
            else {
                return None;
            };
            Some(((*miss_m)?, (*level_db)?, (*distance_m)?))
        })
        .collect();
    // The four within the cutoff hear it, at 1, 5, 20 and 49 m; the fifth does not.
    assert_eq!(cracks.len(), 4, "{cracks:?}");
    for ((miss, level, travel), want) in cracks.iter().copied().zip([1.0, 5.0, 20.0, 49.0]) {
        assert!((miss - want).abs() < 0.1, "{miss}");
        assert!(travel > miss && travel < miss * 1.1, "a cone of Mach 2.6");
        let _ = level;
    }
    assert!(
        cracks.windows(2).all(|w| w[0].1 > w[1].1),
        "softer the farther it passed: {cracks:?}"
    );
    // At 1 m the reference round's 140 dB, less what the air takes of a metre.
    let near = cracks[0].1;
    assert!(
        (near - (crack_level_db(5.56, 899.0) - 10.0 * 1.04 / 1000.0)).abs() < 0.5,
        "{near}"
    );
    assert!(
        cracks[3].1 < near - 24.0,
        "49 m is a decade and a half: {cracks:?}"
    );
    assert_eq!(
        heard_kinds(&events, listeners[4]),
        vec![SoundKind::Blast],
        "beyond the cutoff only the blast is heard"
    );
    assert!(heard_of(&events, gun).is_none(), "not the shooter's own");
}

#[test]
fn the_hosts_ear_hears_what_a_character_there_would() {
    let (mut sim, _gun, _listeners) = downrange(fast_round(), &[], Some([5.0, 1.65, -600.0]));
    let mut heard = Vec::new();
    for _ in 0..200 {
        sim.step(1);
        for e in sim.take_events() {
            let EventKind::Heard { who, kind, .. } = &e.kind else {
                continue;
            };
            assert_eq!(who, &None, "the ear is nobody's");
            heard.push(*kind);
        }
    }
    assert_eq!(
        heard,
        vec![
            Some(SoundKind::Crack),
            Some(SoundKind::Flyby),
            Some(SoundKind::Blast)
        ]
    );
    // Taken away, it hears nothing more; a point that is not one is refused.
    sim.listen(None).unwrap();
    sim.listen(Some([f64::NAN, 0.0, 0.0])).unwrap_err();
    assert_eq!(sim.ear(), None);
}

#[test]
fn a_step_eight_metres_away_is_heard_two_ticks_later() {
    let mut w = sounding(1024.0, Sound::default());
    let listener = add_soldier(&mut w, "listener", [0.0, 0.0, 8.0], vec![]);
    let runner = add_soldier(&mut w, "runner", [0.0, 0.0, 0.0], vec![]);
    let mut sim = Sim::new(w).unwrap();
    settle(&mut sim);
    sim.set_input(
        runner,
        Input {
            forward: 1.0,
            yaw_deg: 270.0,
            ..Input::default()
        },
    )
    .unwrap();
    sim.take_events();
    let mut steps = 0;
    for _ in 0..120 {
        sim.step(1);
        for e in sim.take_events() {
            let EventKind::Heard {
                who: Some(who),
                kind: Some(SoundKind::Footstep),
                distance_m,
                arrive_tick,
                arrive_offset_s,
                ..
            } = e.kind
            else {
                continue;
            };
            assert_eq!(who, listener);
            let distance_m = distance_m.unwrap();
            assert!((8.0..9.0).contains(&distance_m), "{distance_m}");
            // It started at the end of a tick and travelled 8 m (0.023 s): heard in the
            // second tick after, two fifths of the way into it.
            let started = arrive_tick.unwrap() - 2;
            let arrival = (arrive_tick.unwrap() - 1) as f64 * DT + arrive_offset_s.unwrap();
            assert!((arrival - (started as f64 * DT + distance_m / SOUND_SPEED_MPS)).abs() < 1e-9);
            assert!(e.tick >= 10, "the first step comes after 0.75 m, 0.15 s");
            steps += 1;
        }
    }
    assert!(steps >= 3, "{steps} steps heard");
}

#[test]
fn the_same_shot_is_heard_the_same_twice() {
    let play = || {
        let (mut sim, _gun, _listeners) = downrange(fast_round(), &[5.0], None);
        let events = listen(&mut sim, 200);
        let text = events
            .iter()
            .map(|e| serde_json::to_string(e).unwrap_or_default())
            .collect::<Vec<_>>();
        (text, sim.state_hash())
    };
    let (a, hash_a) = play();
    let (b, hash_b) = play();
    assert_eq!(a, b);
    assert_eq!(hash_a, hash_b);
    assert!(a[0].contains("\"kind\":\"crack\""), "{}", a[0]);
    assert!(a[0].contains("\"miss_m\""), "{}", a[0]);
    assert!(a[1].contains("\"kind\":\"flyby\""), "{}", a[1]);
    assert!(a[1].contains("\"speed_mps\""), "{}", a[1]);
    assert!(a[1].contains("\"miss_m\""), "{}", a[1]);
    assert!(!a[2].contains("\"miss_m\""), "{}", a[2]);
    assert!(a[2].contains("\"distance_band\":\"far\""), "{}", a[2]);
}

/// The steps of a walker going `pace` of its walking speed, in the stance `stance`, as a
/// listener in the same stance on its way hears them (characters walk through each other; a
/// crouched step at half pace is too soft for an ear 1.65 m up): each at the stance's level
/// less `20 log10(pace)` at 1 m, by the distance from the feet to the ear ([`level_db_at`]).
fn check_steps_at_pace(pace: f64, stance: Stance, stance_db: f64) {
    let mut w = sounding(1024.0, Sound::default());
    let listener = add_soldier(&mut w, "listener", [0.75, 0.0, 0.0], vec![]);
    let walker = add_soldier(&mut w, "walker", [0.0, 0.0, 0.0], vec![]);
    let mut sim = Sim::new(w).unwrap();
    settle(&mut sim);
    // The stance first, standing still until the bodies are in it.
    for id in [listener, walker] {
        sim.set_input(
            id,
            Input {
                stance,
                ..Input::default()
            },
        )
        .unwrap();
    }
    sim.step(90);
    sim.set_input(
        walker,
        Input {
            forward: 1.0,
            yaw_deg: 270.0,
            pace,
            stance,
            ..Input::default()
        },
    )
    .unwrap();
    sim.take_events();
    let mut heard = 0;
    for _ in 0..150 {
        sim.step(1);
        for e in sim.take_events() {
            let EventKind::Heard {
                who: Some(who),
                kind: Some(SoundKind::Footstep),
                level_db: Some(level),
                distance_m: Some(distance_m),
                ..
            } = e.kind
            else {
                continue;
            };
            assert_eq!(who, listener);
            let at_1m = stance_db + 20.0 * pace.plog10();
            let want = level_db_at(at_1m, distance_m, 0, &Sound::default());
            assert!(
                (level - want).abs() < 1e-9,
                "{pace}: {level} against {want}"
            );
            heard += 1;
        }
    }
    assert!(heard >= 1, "a step is heard at pace {pace}");
}

#[test]
fn the_whole_walk_steps_at_60_db() {
    check_steps_at_pace(1.0, Stance::Stand, 60.0);
    check_steps_at_pace(1.0, Stance::Crouch, 50.0);
}

#[test]
fn half_pace_steps_six_decibels_softer() {
    check_steps_at_pace(0.5, Stance::Stand, 60.0);
    check_steps_at_pace(0.5, Stance::Crouch, 50.0);
}

#[test]
fn quarter_pace_steps_twelve_decibels_softer() {
    check_steps_at_pace(0.25, Stance::Stand, 60.0);
}

#[test]
fn three_quarters_pace_steps_two_and_a_half_decibels_softer() {
    check_steps_at_pace(0.75, Stance::Stand, 60.0);
}

/// A material of `resistance_mpa` that does nothing else.
fn soft_material(resistance_mpa: f64) -> Material {
    Material {
        spall: None,
        effect: None,
        resistance_mpa,
        hard: false,
        ricochet_deg: 0.0,
        deflect_mrad_per_m: 0.0,
        density_kg_m3: None,
        wear: None,
    }
}

#[test]
fn a_step_names_the_surface_under_the_foot() {
    // A walker goes north over grass, onto a stone pavement 4 m deep, and off it again; a
    // listener beside the way hears its steps, each with the surface under the foot.
    let mut w = sounding(256.0, Sound::default());
    w.materials.insert("grass".into(), soft_material(100.0));
    w.materials.insert("stone".into(), soft_material(450.0));
    w.terrain.as_mut().unwrap().material = Some("grass".into());
    let slab = add_shape(
        &mut w,
        ShapeKind::Box,
        [4.0, 0.1, 4.0],
        [0.0, 0.05, -4.0],
        0.0,
        true,
    );
    w.entity_mut(slab)
        .unwrap()
        .set_component(Component::Material(MadeOf {
            material: "stone".into(),
        }));
    let walker = add_soldier(&mut w, "walker", [0.0, 0.0, 0.0], vec![]);
    let listener = add_soldier(&mut w, "listener", [2.5, 0.0, -4.0], vec![]);
    let mut sim = Sim::new(w).unwrap();
    settle(&mut sim);
    sim.set_input(
        walker,
        Input {
            forward: 1.0,
            yaw_deg: 0.0,
            ..Input::default()
        },
    )
    .unwrap();
    sim.take_events();
    let mut steps: Vec<([f64; 3], Option<String>)> = Vec::new();
    for _ in 0..260 {
        sim.step(1);
        for e in sim.take_events() {
            if let EventKind::Heard {
                who: Some(who),
                kind: Some(SoundKind::Footstep),
                point,
                surface,
                ..
            } = e.kind
                && who == listener
            {
                steps.push((point, surface));
            }
        }
    }
    // The pavement lies from 2 m to 6 m along the way (z from -2 to -6): every step before
    // it is on grass, those on it on stone, and the change is at its edge.
    assert!(steps.len() >= 8, "{steps:?}");
    let on_stone = |p: [f64; 3]| p[2] <= -2.0 && p[2] >= -6.0;
    for (point, surface) in &steps {
        let want = if on_stone(*point) { "stone" } else { "grass" };
        assert_eq!(
            surface.as_deref(),
            Some(want),
            "a step at {point:?} is on {want}: {steps:?}"
        );
    }
    let stones = steps.iter().filter(|(p, _)| on_stone(*p)).count();
    assert!(
        (3..=6).contains(&stones),
        "{stones} steps on the pavement: {steps:?}"
    );
    // The surface is only on a step's events, and only where the surface names a material:
    // a world without materials names none.
    let mut plain = sounding(256.0, Sound::default());
    let walker = add_soldier(&mut plain, "walker", [0.0, 0.0, 0.0], vec![]);
    let mut sim = Sim::new(plain).unwrap();
    settle(&mut sim);
    sim.set_input(
        walker,
        Input {
            forward: 1.0,
            yaw_deg: 0.0,
            ..Input::default()
        },
    )
    .unwrap();
    sim.take_events();
    assert!(
        sim.surface_under(walker, [0.0, 0.0, 0.0]).is_none(),
        "the ground names no material"
    );
}
