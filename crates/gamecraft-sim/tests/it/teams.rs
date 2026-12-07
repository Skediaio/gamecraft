//! Teams that act together (`docs/design/ai.md`, *Teams*): a follower keeps its place in the
//! file behind the leader while the team is out of contact, in a straight line and asking for
//! its way over the mesh; what one member knows is told to the others after the delay and not
//! before, with the loss, and a member that is down tells no more; a leader that is removed
//! is replaced by the next member by id; in contact the team takes cover and then bounds, one
//! half at a time, and both halves fire.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::add_shape;
use gamecraft_sim::behaviour::{ARRIVE_M, FOLLOW_RUN_M};
use gamecraft_sim::{BrainState, DT, Input, Overwatch, Sim};
use gamecraft_world::limits::{
    TEAM_SHARE_DELAY_DEFAULT_S, TEAM_SHARE_LOSS_DEFAULT, TEAM_SPACING_DEFAULT_M,
};
use gamecraft_world::{
    Behaviour, BehaviourMode, Character, Component, DEFAULT_CALM_S, EntityDraft, EntityId, Health,
    Launcher, ShapeKind, Tags, Team, Terrain, TerrainSource, WalkStyle, World,
};

/// What a member is told of an enemy the other knows fully, once its own tick has faded it:
/// the telling less the loss, less a tick of calm.
fn told_level() -> f64 {
    (1.0 - TEAM_SHARE_LOSS_DEFAULT) - DT / DEFAULT_CALM_S
}

/// Whether two numbers are the same to within what a tick's fade moves them.
fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

/// A flat range of 1 km in daylight, without wind.
fn range() -> World {
    let mut w = World::new("teams", 17);
    w.terrain = Some(Terrain {
        size_m: 1024.0,
        cell_m: 4.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    w.environment.time_of_day_h = 12.0;
    w.environment.wind_speed_mps = 0.0;
    w
}

/// A rifle that fires `rate_s` rounds a second, without spread.
fn rifle(rate_s: f64) -> Launcher {
    Launcher {
        muzzle_velocity_mps: 800.0,
        mass_kg: 0.0109,
        ballistic_coefficient: 200.0,
        dispersion_mrad: 0.0,
        rate_s,
        magazine: 250,
        reload_s: 2.0,
        damage_per_joule: 0.05,
        muzzle_height_m: 1.5,
        max_flight_s: 60.0,
        sound_range_m: 400.0,
        ..Launcher::default()
    }
}

/// A character with a health of 100 at `at`, facing `yaw_deg`, with `extra` components.
fn soldier(
    w: &mut World,
    name: &str,
    at: [f64; 3],
    yaw_deg: f64,
    extra: Vec<Component>,
) -> EntityId {
    let mut components = vec![Component::Character(Character::default())];
    if !extra.iter().any(|c| matches!(c, Component::Health(_))) {
        components.push(Component::Health(Health::default()));
    }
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

fn side(name: &str) -> Component {
    Component::Tags(Tags {
        tags: vec![format!("team:{name}")],
    })
}

/// A team entity named `name` for `members`, with the numbers `tune` gives.
fn squad(
    w: &mut World,
    name: &str,
    members: Vec<EntityId>,
    tune: impl FnOnce(Team) -> Team,
) -> EntityId {
    w.add_entity(EntityDraft {
        name: name.into(),
        position: [0.0; 3],
        components: vec![Component::Team(tune(Team::of(members)))],
        ..EntityDraft::default()
    })
    .unwrap()
}

/// The horizontal distance between two characters.
fn between(w: &World, a: EntityId, b: EntityId) -> f64 {
    let (a, b) = (w.entity(a).unwrap().position, w.entity(b).unwrap().position);
    let (dx, dz) = (a[0] - b[0], a[2] - b[2]);
    (dx * dx + dz * dz).sqrt()
}

/// A leader patrolling north from the origin with three followers behind it, in a team of the
/// default spacing, walking `path`.
fn file(path: WalkStyle) -> (World, EntityId, EntityId, [EntityId; 3]) {
    let mut w = range();
    let leader = soldier(
        &mut w,
        "leader",
        [0.0, 0.0, 0.0],
        0.0,
        vec![Component::Behaviour(Behaviour {
            mode: BehaviourMode::Patrol,
            route: vec![[0.0, 0.0], [0.0, -400.0]],
            path,
            ..Behaviour::default()
        })],
    );
    let mut followers = [EntityId(0); 3];
    for (i, at) in [[0.0, 0.0, 3.0], [0.0, 0.0, 6.0], [0.0, 0.0, 9.0]]
        .into_iter()
        .enumerate()
    {
        followers[i] = soldier(
            &mut w,
            &format!("follower {i}"),
            at,
            0.0,
            vec![Component::Behaviour(Behaviour {
                mode: BehaviourMode::Idle,
                path,
                ..Behaviour::default()
            })],
        );
    }
    let mut members = vec![leader];
    members.extend(followers);
    let team = squad(&mut w, "file", members, |t| t);
    (w, team, leader, followers)
}

#[test]
fn followers_keep_their_place_in_the_file_behind_a_patrolling_leader() {
    let (w, team, leader, followers) = file(WalkStyle::Straight);
    let mut sim = Sim::new(w).unwrap();
    let spacing = TEAM_SPACING_DEFAULT_M;
    // A follower walks within two metres of its place and stops within one; the leader walks
    // on a tenth of a metre more while it decides.
    let tolerance = FOLLOW_RUN_M + ARRIVE_M;
    let mut widest = 0.0_f64;
    for tick in 1..=900_u64 {
        sim.step(10);
        let overwatch = sim.overwatch(team);
        assert_eq!(
            overwatch,
            Some(Overwatch::None),
            "no enemy: the team is never in contact (tick {tick})"
        );
        assert_eq!(sim.team_members(team).unwrap().1, leader);
        for (i, &f) in followers.iter().enumerate() {
            let rank = (i + 1) as f64;
            let d = between(sim.world(), f, leader);
            widest = widest.max(d - rank * spacing);
            assert!(
                d <= rank * spacing + tolerance,
                "tick {}: follower {} is {d:.2} m from the leader, more than {} m",
                tick * 10,
                i,
                rank * spacing + tolerance
            );
            let leader_entity = sim.world().entity(leader).unwrap();
            let ahead = gamecraft_math::yaw_forward(leader_entity.rotation_y_deg);
            let f_at = sim.world().entity(f).unwrap().position;
            let along = ahead.x * (f_at[0] - leader_entity.position[0])
                + ahead.z * (f_at[2] - leader_entity.position[2]);
            assert!(
                along <= 0.5,
                "tick {}: follower {} is {along:.2} m ahead of the leader",
                tick * 10,
                i
            );
            // It decided nothing on its own: still idle, no enemy, no cover.
            assert_eq!(sim.brain(f).unwrap().state, BrainState::Idle);
        }
    }
    // The leader walked on: 150 s at walking speed is 240 m of the 400 m route.
    let l_at = sim.world().entity(leader).unwrap().position;
    assert!((-242.0..-238.0).contains(&l_at[2]), "{l_at:?}");
    // The farthest any follower was beyond its place: a metre and a half at most.
    assert!(
        widest <= 1.5,
        "a follower drifted {widest:.2} m beyond its place"
    );
}

#[test]
fn a_follower_on_the_mesh_asks_for_a_way_to_its_place_and_gives_way() {
    let (w, _team, leader, followers) = file(WalkStyle::Nav);
    let mut sim = Sim::new(w).unwrap();
    sim.step(90);
    let l_at = sim.world().entity(leader).unwrap().position;
    let wanted: Vec<(EntityId, [f64; 3])> = sim.wanted().collect();
    // The goal is where the leader stood when they decided, a tick before it was read.
    assert!(
        wanted.iter().any(|(id, goal)| {
            *id == followers[2]
                && (goal[0] - l_at[0]).abs() < 1e-9
                && (goal[2] - (l_at[2] + 3.0 * TEAM_SPACING_DEFAULT_M)).abs() < 0.1
        }),
        "the last follower asks for a way to 3 spacings behind the leader at {l_at:?}: {wanted:?}"
    );
    assert_eq!(wanted.len(), 3, "every follower asks: {wanted:?}");
    assert!(
        sim.wanted().all(|(id, _)| followers.contains(&id)),
        "only followers ask"
    );
    // Without a planner the way is a straight line: the file still holds.
    sim.step(600);
    for (i, &f) in followers.iter().enumerate() {
        let d = between(sim.world(), f, leader);
        assert!(
            d <= (i + 1) as f64 * TEAM_SPACING_DEFAULT_M + ARRIVE_M + 1.0,
            "follower {i} is {d:.2} m from the leader"
        );
    }
}

/// A follower that was set to watch from its post keeps it when the team forms up
/// (2026-12-06): a guard's place is its post, not the file. A leader patrols north with two
/// followers: a guard on a post 8 m east of its route and an idle one farther out. The idle
/// one falls in behind the leader as any follower does; the guard stays where it was put, is
/// still a member that acts (rank 1, behind the leader) and still fights an enemy it sees.
/// Ordered otherwise, its mode set to idle, it joins the file like the other.
#[test]
fn a_follower_with_a_post_keeps_it_when_the_team_forms_up() {
    let mut w = range();
    let leader = soldier(
        &mut w,
        "leader",
        [0.0, 0.0, 0.0],
        0.0,
        vec![
            side("red"),
            Component::Behaviour(Behaviour {
                mode: BehaviourMode::Patrol,
                route: vec![[0.0, 0.0], [0.0, -400.0]],
                ..Behaviour::default()
            }),
        ],
    );
    let post = [8.0, 0.0, 4.0];
    let watcher = soldier(
        &mut w,
        "watcher",
        post,
        0.0,
        vec![
            side("red"),
            Component::Behaviour(Behaviour {
                mode: BehaviourMode::Guard,
                ..Behaviour::default()
            }),
        ],
    );
    let idle = soldier(
        &mut w,
        "idle",
        [12.0, 0.0, 6.0],
        0.0,
        vec![
            side("red"),
            Component::Behaviour(Behaviour {
                mode: BehaviourMode::Idle,
                ..Behaviour::default()
            }),
        ],
    );
    let team = squad(&mut w, "posts", vec![leader, watcher, idle], |t| t);
    let mut sim = Sim::new(w).unwrap();
    sim.step(600);
    let at_post = |sim: &Sim| {
        let at = sim.world().entity(watcher).unwrap().position;
        let (dx, dz) = (at[0] - post[0], at[2] - post[2]);
        (dx * dx + dz * dz).sqrt()
    };
    assert!(
        at_post(&sim) <= ARRIVE_M,
        "the guard keeps its post: {:.2} m from it",
        at_post(&sim)
    );
    assert_eq!(sim.overwatch(team), Some(Overwatch::None));
    let (acted, leading) = sim.team_members(team).unwrap();
    assert_eq!(leading, leader);
    assert_eq!(acted, vec![leader, watcher, idle], "it still acts");
    assert_eq!(
        sim.world()
            .entity(team)
            .unwrap()
            .team()
            .unwrap()
            .rank(&acted, watcher),
        Some(1),
        "rank 1 behind the leader, wherever it stands"
    );
    // The idle one fell in: within reach of its place, 6 m behind the leader (rank 2).
    let d = between(sim.world(), idle, leader);
    assert!(
        (d - 2.0 * TEAM_SPACING_DEFAULT_M).abs() <= FOLLOW_RUN_M + ARRIVE_M,
        "the idle follower is {d:.2} m from the leader"
    );
    // The leader orders otherwise: the watcher's mode set to idle, it joins the file.
    let mut moved = sim.world().clone();
    let mut b = moved.entity(watcher).unwrap().behaviour().unwrap().clone();
    b.mode = BehaviourMode::Idle;
    moved
        .entity_mut(watcher)
        .unwrap()
        .set_component(Component::Behaviour(b));
    sim.replace_world(moved).unwrap();
    sim.step(600);
    let d = between(sim.world(), watcher, leader);
    assert!(
        (d - TEAM_SPACING_DEFAULT_M).abs() <= FOLLOW_RUN_M + ARRIVE_M,
        "ordered off its post, the watcher keeps a metre less than the spacing: {d:.2} m"
    );
    assert!(at_post(&sim) > 5.0, "it left its post");
    // It still fights: a blue character in view of the file puts the team in contact.
    let mut moved = sim.world().clone();
    let front = moved.entity(leader).unwrap().position;
    moved
        .add_entity(EntityDraft {
            name: "blue".into(),
            position: [front[0], front[1], front[2] - 30.0],
            components: vec![
                Component::Character(Character::default()),
                Component::Health(Health::default()),
                side("blue"),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    sim.replace_world(moved).unwrap();
    sim.step(30);
    assert_ne!(sim.overwatch(team), Some(Overwatch::None), "in contact");
    assert!(
        matches!(
            sim.brain(watcher).unwrap().state,
            BrainState::Alert { .. } | BrainState::Engage { .. }
        ),
        "{:?}",
        sim.brain(watcher).unwrap().state
    );
}

/// A leader without a behaviour leads (2026-12-06): a player's character, driven by a stored
/// input, is still the leader of the file; the followers keep their places behind where its
/// input takes it, and it is still the one who leads when the data names it.
#[test]
fn a_leader_without_a_behaviour_leads_the_file_on_its_input() {
    let mut w = range();
    let leader = soldier(&mut w, "leader", [0.0, 0.0, 0.0], 0.0, vec![side("red")]);
    let mut followers = [EntityId(0); 2];
    for (i, at) in [[0.0, 0.0, 3.0], [0.0, 0.0, 6.0]].into_iter().enumerate() {
        followers[i] = soldier(
            &mut w,
            &format!("follower {i}"),
            at,
            0.0,
            vec![
                side("red"),
                Component::Behaviour(Behaviour {
                    mode: BehaviourMode::Idle,
                    ..Behaviour::default()
                }),
            ],
        );
    }
    let mut members = vec![leader];
    members.extend(followers);
    let team = squad(&mut w, "file", members, |t| t);
    let mut sim = Sim::new(w).unwrap();
    sim.set_input(
        leader,
        Input {
            forward: 1.0,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(600);
    let (acted, leading) = sim.team_members(team).unwrap();
    assert_eq!(leading, leader, "the one the data names leads");
    assert_eq!(acted, vec![leader, followers[0], followers[1]]);
    assert!(
        sim.world().entity(leader).unwrap().position[2] < -8.0,
        "it walked north on its input"
    );
    for (i, &f) in followers.iter().enumerate() {
        let d = between(sim.world(), f, leader);
        assert!(
            (d - (i + 1) as f64 * TEAM_SPACING_DEFAULT_M).abs() <= FOLLOW_RUN_M + ARRIVE_M,
            "follower {i} is {d:.2} m from the leader"
        );
    }
    assert!(
        !sim.is_taken_over(leader),
        "nothing to take over: it has no behaviour"
    );
}

/// A red pair in a team: `a` at the origin facing north sees a blue character 40 m to the
/// north; `b`, 6 m east, never does: a wall stands north of it. Both know an enemy at once.
fn pair(tune: impl FnOnce(Team) -> Team) -> (World, EntityId, EntityId, EntityId, EntityId) {
    let mut w = range();
    let numbers = Behaviour {
        mode: BehaviourMode::Guard,
        team: "red".into(),
        reaction_s: 600.0,
        spot_time_s: 0.0,
        // One of the skill numbers, so the pair keeps knowledge; no near miss here.
        courage: 0.5,
        ..Behaviour::default()
    };
    let a = soldier(
        &mut w,
        "a",
        [0.0, 0.0, 0.0],
        0.0,
        vec![Component::Behaviour(numbers.clone())],
    );
    let b = soldier(
        &mut w,
        "b",
        [6.0, 0.0, 0.0],
        0.0,
        vec![Component::Behaviour(numbers)],
    );
    add_shape(
        &mut w,
        ShapeKind::Box,
        [3.0, 2.2, 1.0],
        [6.0, 0.0, -3.0],
        0.0,
        true,
    );
    let blue = soldier(&mut w, "blue", [0.0, 0.0, -40.0], 0.0, vec![side("blue")]);
    let team = squad(&mut w, "pair", vec![a, b], tune);
    (w, team, a, b, blue)
}

fn knows(sim: &Sim, id: EntityId, enemy: EntityId) -> f64 {
    sim.ai(id).unwrap().knows(enemy)
}

#[test]
fn what_a_member_knows_is_told_after_the_delay_not_before_and_with_the_loss() {
    let delay = TEAM_SHARE_DELAY_DEFAULT_S;
    let (w, team, a, b, blue) = pair(|t| t);
    let mut sim = Sim::new(w).unwrap();
    let told = told_level();
    let ticks = (delay / DT).round() as u64;
    sim.step(1);
    assert_eq!(knows(&sim, a, blue), 1.0, "seen: known at once");
    assert_eq!(knows(&sim, b, blue), 0.0);
    // Up to the delay (counted from the tick `a` first knew it): nothing.
    sim.step(u32::try_from(ticks - 1).unwrap_or(1));
    assert_eq!(sim.tick(), ticks);
    assert_eq!(
        knows(&sim, b, blue),
        0.0,
        "told before the delay of {delay} s"
    );
    assert_eq!(
        sim.ai(b).unwrap().alertness,
        gamecraft_world::Alertness::Safe
    );
    // One tick more: told, at the loss, with where `a` last knew it, and by whom.
    sim.step(1);
    let k = sim.ai(b).unwrap().knowledge.get(&blue).copied().unwrap();
    assert!((k.knowledge - told).abs() < 1e-9, "{k:?}");
    assert_eq!(k.from, Some(a));
    assert!(!k.seen, "told, not seen");
    let chest = sim.world().entity(blue).unwrap().position;
    assert!((k.last_known[0] - chest[0]).abs() < 1e-9 && (k.last_known[2] - chest[2]).abs() < 1e-9);
    assert_eq!(
        sim.ai(b).unwrap().alertness,
        gamecraft_world::Alertness::Aware
    );
    // Told knowledge raises no state: `b` still stands at its post.
    assert_eq!(sim.brain(b).unwrap().state, BrainState::Guard);
    // But the team is in contact: it takes cover (neither has the cover numbers, so both
    // hold where they are).
    assert!(matches!(
        sim.overwatch(team),
        Some(Overwatch::TakeCover { .. }) | Some(Overwatch::Bound { .. })
    ));
    // The telling goes on: `a` keeps seeing, `b` keeps being told at the same level (the wall
    // keeps it from seeing, whichever way it turns).
    sim.step(300);
    assert!(near(knows(&sim, b, blue), told));
    assert_eq!(
        sim.ai(b).unwrap().knowledge.get(&blue).unwrap().from,
        Some(a)
    );
    assert_eq!(sim.ai(a).unwrap().knowledge.get(&blue).unwrap().from, None);
    assert!(sim.overwatch(team).unwrap().in_contact());
    // `a` never told itself anything.
    assert_eq!(sim.ai(a).unwrap().knows(blue), 1.0);
}

#[test]
fn a_delay_of_zero_tells_at_once_and_a_loss_of_one_tells_nothing() {
    let (w, _team, _a, b, blue) = pair(|t| Team {
        share_delay_s: 0.0,
        ..t
    });
    let mut sim = Sim::new(w).unwrap();
    sim.step(1);
    assert_eq!(
        knows(&sim, b, blue),
        0.0,
        "`a` knows it only from its first tick on"
    );
    sim.step(1);
    assert!(
        near(knows(&sim, b, blue), told_level()),
        "told at the tick after",
    );
    let (w, _team, _a, b, blue) = pair(|t| Team {
        share_loss: 1.0,
        ..t
    });
    let mut sim = Sim::new(w).unwrap();
    sim.step(600);
    assert_eq!(knows(&sim, b, blue), 0.0, "nothing gets through");
}

#[test]
fn a_member_that_is_down_tells_no_more() {
    let (w, team, a, b, blue) = pair(|t| Team {
        share_delay_s: 0.5,
        ..t
    });
    let mut sim = Sim::new(w).unwrap();
    sim.step(120);
    assert!(near(knows(&sim, b, blue), told_level()));
    // `a` goes down; the blue character moves 20 m east, out of `a`'s telling for good.
    let mut world = sim.world().clone();
    world.entity_mut(a).unwrap().health_mut().unwrap().current = 0.0;
    let moved = [20.0, 0.0, -40.0];
    world.entity_mut(blue).unwrap().position = moved;
    sim.replace_world(world).unwrap();
    sim.step(1);
    let frozen = sim.brain(a).unwrap().state;
    assert!(matches!(frozen, BrainState::Alert { .. }));
    let told = sim.ai(b).unwrap().knowledge.get(&blue).copied().unwrap();
    assert!(
        (told.last_known[0] - 0.0).abs() < 1e-9,
        "what `b` was told stays where `a` last knew it: {told:?}"
    );
    assert!(told.knowledge <= 1.0 - TEAM_SHARE_LOSS_DEFAULT, "{told:?}");
    // Nothing tells `b` the new place: what it was told fades, as `b` does not see it.
    sim.step(600);
    assert!(
        knows(&sim, b, blue) < told.knowledge,
        "the told knowledge fades with nobody to refresh it"
    );
    assert_eq!(
        sim.ai(b)
            .unwrap()
            .knowledge
            .get(&blue)
            .map(|k| k.last_known),
        Some(told.last_known)
    );
    // The team is out of contact once that is forgotten, and `a` decided nothing meanwhile.
    sim.step(2400);
    assert_eq!(knows(&sim, b, blue), 0.0);
    assert_eq!(sim.overwatch(team), Some(Overwatch::None));
    assert_eq!(
        sim.brain(a).unwrap().state,
        frozen,
        "a down member decides nothing"
    );
}

#[test]
fn a_leader_that_is_removed_is_replaced_by_the_next_member_by_id() {
    let mut w = range();
    let leader = soldier(
        &mut w,
        "leader",
        [0.0, 0.0, 0.0],
        0.0,
        vec![Component::Behaviour(Behaviour::default())],
    );
    let second = soldier(
        &mut w,
        "second",
        [30.0, 0.0, 0.0],
        0.0,
        vec![Component::Behaviour(Behaviour {
            mode: BehaviourMode::Guard,
            ..Behaviour::default()
        })],
    );
    let third = soldier(
        &mut w,
        "third",
        [30.0, 0.0, 20.0],
        0.0,
        vec![Component::Behaviour(Behaviour::default())],
    );
    let team = squad(&mut w, "team", vec![leader, second, third], |t| t);
    assert_eq!(w.entity(team).unwrap().team().unwrap().leader, Some(leader));
    let mut sim = Sim::new(w).unwrap();
    sim.step(1);
    assert_eq!(sim.team_members(team).unwrap().1, leader);
    // The leader is removed: the next member by id leads, and the third follows it.
    let mut world = sim.world().clone();
    world.remove_entity(leader);
    assert_eq!(
        world.entity(team).unwrap().team().unwrap().leader,
        Some(leader)
    );
    sim.replace_world(world).unwrap();
    assert_eq!(
        sim.team_members(team).unwrap().1,
        leader,
        "as the last tick left it"
    );
    sim.step(1);
    let (members, leading) = sim.team_members(team).unwrap();
    assert_eq!(leading, second);
    assert_eq!(members, [second, third]);
    sim.step(600);
    let d = between(sim.world(), third, second);
    assert!(
        d <= TEAM_SPACING_DEFAULT_M + ARRIVE_M + 1.0,
        "the third keeps the default spacing behind the second: {d:.2} m"
    );
    let (t, s) = (
        sim.world().entity(third).unwrap().position,
        sim.world().entity(second).unwrap().position,
    );
    assert!(
        (t[0] - s[0]).abs() < 0.5 && t[2] > s[2],
        "behind: {t:?} / {s:?}"
    );
    // The leader named gone from the document too: the first member by id leads, just the same.
    let mut world = sim.world().clone();
    world.entity_mut(team).unwrap().team_mut().unwrap().leader = None;
    sim.replace_world(world).unwrap();
    sim.step(1);
    assert_eq!(sim.team_members(team).unwrap().1, second);
    // The whole team removed: nothing is kept of it.
    let mut world = sim.world().clone();
    world.remove_entity(team);
    sim.replace_world(world).unwrap();
    sim.step(1);
    assert_eq!(sim.overwatch(team), None);
    assert!(sim.teams().next().is_none());
}

/// Four red soldiers with the cover numbers behind walls, 40 m from two blue characters that
/// carry nothing and take a thousand hits (so that the fight lasts): cover to bound between,
/// and the health of a soldier (100): nobody of the team may be hit by a friend.
fn firefight(tune: impl FnOnce(Team) -> Team) -> (World, EntityId, [EntityId; 4], [EntityId; 2]) {
    let mut w = range();
    let behaviour = Behaviour {
        mode: BehaviourMode::Guard,
        team: "red".into(),
        reaction_s: 0.0,
        spot_time_s: 0.0,
        cover_search_m: 8.0,
        view_range_m: 100.0,
        engage_range_m: 200.0,
        calm_s: 600.0,
        ..Behaviour::default()
    };
    let mut red = [EntityId(0); 4];
    for (i, at) in [
        [0.0, 0.0, 0.0],
        [4.0, 0.0, 0.0],
        [8.0, 0.0, 0.0],
        [12.0, 0.0, 0.0],
    ]
    .into_iter()
    .enumerate()
    {
        red[i] = soldier(
            &mut w,
            &format!("red {i}"),
            at,
            0.0,
            vec![
                Component::Launcher(rifle(1.0)),
                Component::Behaviour(behaviour.clone()),
            ],
        );
        // A wall 2 m north of it and 2 m east, 3 m wide and 2.2 m high: cover for a soldier
        // that stands, since a place is cover only where the threats see neither its eyes
        // nor its chest (2026-12-06: a wall of 1.5 m straight ahead was called cover while
        // the enemy saw the soldier over the top). The soldier starts in the open, west of
        // it, seen by the enemy.
        add_shape(
            &mut w,
            ShapeKind::Box,
            [3.0, 2.2, 1.0],
            [at[0] + 2.0, 0.0, -2.0],
            0.0,
            true,
        );
    }
    let mut blue = [EntityId(0); 2];
    for (i, x) in [4.0, 8.0].into_iter().enumerate() {
        blue[i] = soldier(
            &mut w,
            &format!("blue {i}"),
            [x, 0.0, -40.0],
            180.0,
            vec![
                side("blue"),
                Component::Health(Health {
                    max: 1e6,
                    current: 1e6,
                    ..Health::default()
                }),
            ],
        );
    }
    let team = squad(&mut w, "red", red.to_vec(), tune);
    (w, team, red, blue)
}

/// Whether `events` hold a round of a red soldier that hit a red soldier.
fn friendly_hit(events: &[gamecraft_sim::Event], red: &[EntityId]) -> bool {
    events.iter().any(|e| {
        matches!(
            &e.kind,
            gamecraft_sim::EventKind::Hit {
                shooter,
                target: Some(target),
                ..
            } if red.contains(shooter) && red.contains(target)
        )
    })
}

#[test]
fn in_contact_the_team_takes_cover_then_bounds_one_half_at_a_time_and_both_halves_fire() {
    let (w, team, red, _blue) = firefight(|t| Team { bound_s: 4.0, ..t });
    let mut sim = Sim::new(w).unwrap();
    let mut last: Vec<[f64; 3]> = red
        .iter()
        .map(|&r| sim.world().entity(r).unwrap().position)
        .collect();
    let mut fired = [false; 2];
    let mut steps_seen = Vec::new();
    let mut moving_ticks = [0usize; 2];
    let mut both_moved_at: Option<u64> = None;
    for tick in 1..=1500_u64 {
        sim.step(1);
        let events = sim.take_events();
        assert!(
            !friendly_hit(&events, &red),
            "tick {tick}: a red soldier hit a friend: {events:?}"
        );
        let overwatch = sim.overwatch(team).unwrap_or(Overwatch::None);
        let members = sim.team_members(team).map_or_else(Vec::new, |(m, _)| m);
        assert_eq!(
            members, red,
            "nobody goes down: no round of a friend hits home"
        );
        if let Overwatch::Bound { step, .. } = overwatch
            && steps_seen.last() != Some(&step)
        {
            steps_seen.push(step);
        }
        let half = |id: EntityId| members.iter().position(|&m| m == id).unwrap_or(0) % 2;
        // Who fired this tick, by half.
        for shots in sim.take_fired() {
            if shots.fired.fires() {
                fired[half(shots.entity)] = true;
            }
        }
        // Who moved this tick, by half, and who left its cover: a holder steps out to the
        // peek of its cover and back (as out of a team, 2026-12-06), which is holding;
        // farther than its peek lies from its cover, it is on its way to another.
        let mut moved = [false; 2];
        let mut left = [false; 2];
        for (i, &r) in red.iter().enumerate() {
            let at = sim.world().entity(r).unwrap().position;
            let (dx, dz) = (at[0] - last[i][0], at[2] - last[i][2]);
            let d = (dx * dx + dz * dz).sqrt();
            moved[i % 2] |= d > 1e-3;
            let away = sim
                .brain(r)
                .and_then(|b| b.ai.as_ref())
                .and_then(|a| a.cover.as_ref())
                .is_none_or(|c| {
                    let peek = c.at.peek.unwrap_or(c.at.point);
                    let (px, pz) = (at[0] - c.at.point[0], at[2] - c.at.point[2]);
                    let (qx, qz) = (peek[0] - c.at.point[0], peek[2] - c.at.point[2]);
                    (px * px + pz * pz).sqrt() > (qx * qx + qz * qz).sqrt() + 1.0
                });
            left[i % 2] |= d > 1e-3 && away;
            last[i] = at;
        }
        if overwatch.in_contact() && !matches!(overwatch, Overwatch::TakeCover { .. }) {
            let moving_half = overwatch.moving_half().unwrap();
            let moving_half_idx = usize::from(moving_half);
            if moved[moving_half_idx] {
                moving_ticks[moving_half_idx] += 1;
            }
            if moved[moving_half_idx] && left[1 - moving_half_idx] && both_moved_at.is_none() {
                both_moved_at = Some(tick);
            }
            assert!(
                !left[1 - moving_half_idx],
                "tick {tick}: the holding half leaves its cover while half {moving_half} bounds ({overwatch:?})"
            );
        }
    }
    assert_eq!(both_moved_at, None, "both halves moved in one tick");
    assert!(steps_seen.len() >= 3, "the steps go on: {steps_seen:?}");
    assert!(
        steps_seen.iter().any(|s| s % 2 == 1),
        "the halves swap: {steps_seen:?}"
    );
    assert!(
        moving_ticks[0] > 30 && moving_ticks[1] > 30,
        "{moving_ticks:?}"
    );
    assert!(
        fired[0] && fired[1],
        "both halves fire at some point: {fired:?}"
    );
}

#[test]
fn a_team_without_the_cover_numbers_holds_where_it_is_in_contact() {
    let (w, team, red, _blue) = firefight(|t| t);
    let mut world = w;
    for &r in &red {
        let e = world.entity_mut(r).unwrap();
        let mut b = e.behaviour().unwrap().clone();
        b.cover_search_m = 0.0;
        e.set_component(Component::Behaviour(b));
    }
    let start: Vec<[f64; 3]> = red
        .iter()
        .map(|&r| world.entity(r).unwrap().position)
        .collect();
    let mut sim = Sim::new(world).unwrap();
    let mut fired = false;
    for _ in 0..600 {
        sim.step(1);
        if sim.take_fired().iter().any(|s| s.fired.fires()) {
            fired = true;
        }
    }
    assert!(sim.overwatch(team).unwrap().in_contact());
    assert!(fired, "they fire at what they see");
    for (i, &r) in red.iter().enumerate() {
        let at = sim.world().entity(r).unwrap().position;
        assert_eq!(at, start[i], "red {i} holds where it is");
    }
}

/// The rows of `rows`: where each row of walls stands (the walls' centres, z), south to north.
const ROW_Z: [f64; 3] = [0.0, -10.0, -20.0];
/// Where each red soldier of `rows` starts, and where the wall of each row that is 2 m east
/// of it stands.
const ROW_XS: [f64; 4] = [0.0, 4.0, 8.0, 12.0];

/// Three rows of cover between a red team of four and two blue characters 60 m north, that
/// carry nothing and take a thousand hits (the fight lasts): a wall per soldier per row, 3 m
/// wide, 2.2 m high and 1 m deep, 2 m east of its soldier, at z = 0, -10 and -20; the
/// soldiers stand in the open 4 m south of the first row, seen by the enemy. The team bounds
/// in steps of `bound_s`.
fn rows(bound_s: f64) -> (World, EntityId, [EntityId; 4], [EntityId; 2]) {
    let mut w = range();
    let behaviour = Behaviour {
        mode: BehaviourMode::Guard,
        team: "red".into(),
        reaction_s: 0.0,
        spot_time_s: 0.0,
        cover_search_m: 15.0,
        view_range_m: 100.0,
        engage_range_m: 200.0,
        calm_s: 600.0,
        ..Behaviour::default()
    };
    let mut red = [EntityId(0); 4];
    for (i, &x) in ROW_XS.iter().enumerate() {
        red[i] = soldier(
            &mut w,
            &format!("red {i}"),
            [x, 0.0, 4.0],
            0.0,
            vec![
                Component::Launcher(rifle(1.0)),
                Component::Behaviour(behaviour.clone()),
            ],
        );
        for &z in &ROW_Z {
            add_shape(
                &mut w,
                ShapeKind::Box,
                [3.0, 2.2, 1.0],
                [x + 2.0, 0.0, z],
                0.0,
                true,
            );
        }
    }
    let mut blue = [EntityId(0); 2];
    for (i, x) in [4.0, 8.0].into_iter().enumerate() {
        blue[i] = soldier(
            &mut w,
            &format!("blue {i}"),
            [x, 0.0, -60.0],
            180.0,
            vec![
                side("blue"),
                Component::Health(Health {
                    max: 1e6,
                    current: 1e6,
                    ..Health::default()
                }),
            ],
        );
    }
    let team = squad(&mut w, "red", red.to_vec(), |t| Team { bound_s, ..t });
    (w, team, red, blue)
}

/// The row of `rows` a cover point lies behind (the strip south of one of its rows of walls),
/// from 0 (the first) to 2 (the last); `None` elsewhere.
fn row_behind(point: [f64; 3]) -> Option<usize> {
    ROW_Z
        .iter()
        .position(|&z| point[2] >= z + 0.5 && point[2] <= z + 2.0)
}

/// What the test watches in `rows`: for every soldier the rows it was down behind (in order,
/// a row once), the tick it first was down behind the last row, whether a round of a friend
/// hit home, and who is a member at the end.
#[derive(Default)]
struct Bounds {
    rows: [Vec<usize>; 4],
    last_row_at: [Option<u64>; 4],
    friendly_hit: bool,
    members: Vec<EntityId>,
}

fn watch(sim: &mut Sim, team: EntityId, red: &[EntityId; 4], tick: u64, seen: &mut Bounds) {
    seen.friendly_hit |= friendly_hit(&sim.take_events(), red);
    seen.members = sim.team_members(team).map_or_else(Vec::new, |(m, _)| m);
    for (i, &r) in red.iter().enumerate() {
        let down_behind = sim
            .brain(r)
            .and_then(|b| b.ai.as_ref())
            .and_then(|a| a.cover.as_ref())
            .filter(|c| {
                matches!(
                    c.phase,
                    gamecraft_sim::CoverPhase::Hide { .. } | gamecraft_sim::CoverPhase::Peek { .. }
                )
            })
            .and_then(|c| row_behind(c.at.point));
        let Some(row) = down_behind else {
            continue;
        };
        if seen.rows[i].last() != Some(&row) {
            seen.rows[i].push(row);
        }
        if row == ROW_Z.len() - 1 && seen.last_row_at[i].is_none() {
            seen.last_row_at[i] = Some(tick);
        }
    }
}

/// The seconds within which the team of `rows` must be behind the last row: two steps of
/// 20 s, one for each half, each enough for the two bounds (hide 2 s, a peek, the way).
const ROWS_WITHIN_S: f64 = 50.0;

/// A team bounds through cover in depth (2026-12-07): three rows of walls between it and the
/// enemy, a step of 20 s. The team takes cover behind the first row, then each half bounds
/// from cover to cover, row by row: every soldier is down behind a wall of the first row,
/// then of the second, then of the last, each from the cover of the row before it (the rows
/// it is down behind, in order, are the three rows), and all four are behind the last row
/// within [`ROWS_WITHIN_S`]. Nobody goes down and no round of a friend hits home. The same
/// world gives the same hash.
#[test]
fn a_team_bounds_through_three_rows_of_cover_to_the_last_row() {
    let (w, team, red, _blue) = rows(20.0);
    let mut sim = Sim::new(w).unwrap();
    let mut seen = Bounds::default();
    for tick in 1..=(ROWS_WITHIN_S / DT) as u64 {
        sim.step(1);
        watch(&mut sim, team, &red, tick, &mut seen);
    }
    for (i, rows) in seen.rows.iter().enumerate() {
        assert_eq!(
            rows,
            &[0, 1, 2],
            "red {i} was down behind these rows, in order: {rows:?}"
        );
        let at = seen.last_row_at[i]
            .unwrap_or_else(|| panic!("red {i} never was down behind the last row"));
        assert!(
            at <= (ROWS_WITHIN_S / DT) as u64,
            "red {i} reached the last row at tick {at}"
        );
    }
    assert_eq!(seen.members, red, "nobody goes down");
    assert!(!seen.friendly_hit, "a round of a friend hit home");
    let hash = sim.state_hash();
    let (w, team, red, _blue) = rows(20.0);
    let mut again = Sim::new(w).unwrap();
    let mut seen_again = Bounds::default();
    for tick in 1..=(ROWS_WITHIN_S / DT) as u64 {
        again.step(1);
        watch(&mut again, team, &red, tick, &mut seen_again);
    }
    assert_eq!(again.state_hash(), hash, "the same run gives the same hash");
    assert_eq!(seen_again.last_row_at, seen.last_row_at);
}

/// A soldier holds its fire while a team mate crosses its line (2026-12-07): `a`, a red
/// guard at the origin with a rifle, engages a blue character 40 m north; `b`, red by its
/// tag and driven by a stored input, walks west across `a`'s line 10 m ahead of it (from
/// 6 m east of the line to 6 m west); `c`, red,
/// stands 0.3 m off the line beyond the target, which is no reason to hold. `a` fires before
/// `b` reaches the line, holds its fire (aiming on) while `b` is within
/// [`gamecraft_sim::teams::HOLD_FIRE_ANGLE_DEG`] of the line, and fires again once `b` is
/// past it.
#[test]
fn a_soldier_holds_its_fire_while_a_team_mate_crosses_its_line() {
    use gamecraft_math::Portable;
    let mut w = range();
    let a = soldier(
        &mut w,
        "a",
        [0.0, 0.0, 0.0],
        0.0,
        vec![
            Component::Behaviour(Behaviour {
                mode: BehaviourMode::Guard,
                team: "red".into(),
                reaction_s: 0.0,
                ..Behaviour::default()
            }),
            Component::Launcher(rifle(1.0)),
        ],
    );
    let _blue = soldier(
        &mut w,
        "blue",
        [0.0, 0.0, -40.0],
        180.0,
        vec![
            side("blue"),
            Component::Health(Health {
                max: 1e6,
                current: 1e6,
                ..Health::default()
            }),
        ],
    );
    let b = soldier(&mut w, "b", [6.0, 0.0, -10.0], 90.0, vec![side("red")]);
    let _c = soldier(&mut w, "c", [0.3, 0.0, -50.0], 0.0, vec![side("red")]);
    let mut sim = Sim::new(w).unwrap();
    sim.set_input(
        b,
        Input {
            forward: 1.0,
            yaw_deg: 90.0,
            ..Input::default()
        },
    )
    .unwrap();
    // The half-width of the cone `along` metres from the bore: the tangent of the angle,
    // through the engine's own portable tangent.
    let cone = |along: f64| {
        (gamecraft_sim::teams::HOLD_FIRE_ANGLE_DEG * std::f64::consts::PI / 180.0).ptan() * along
    };
    let (mut fired_before, mut held, mut fired_after) = (0, 0, 0);
    let mut widest_held = 0.0_f64;
    for _ in 0..600 {
        sim.step(1);
        assert!(
            matches!(sim.brain(a).unwrap().state, BrainState::Engage { .. }),
            "it engages the enemy all along: {:?}",
            sim.brain(a).unwrap().state
        );
        let fire = sim.input(a).unwrap().fire;
        let x = sim.world().entity(b).unwrap().position[0];
        if x < -cone(10.0) {
            fired_before += usize::from(fire);
        } else if x <= cone(10.0) {
            held += usize::from(!fire);
            widest_held = widest_held.max(x);
        } else {
            fired_after += usize::from(fire);
        }
    }
    assert!(
        fired_before > 100,
        "it fires before the friend reaches its line: {fired_before}"
    );
    assert!(
        held > 50,
        "it holds its fire while the friend crosses: {held}"
    );
    assert!(
        widest_held <= gamecraft_sim::teams::HOLD_FIRE_CLEARANCE_M.max(cone(10.0)) + 1e-9,
        "it held its fire with the friend {widest_held} m off the line"
    );
    assert!(
        fired_after > 100,
        "it fires again once the friend is past: {fired_after}"
    );
}
