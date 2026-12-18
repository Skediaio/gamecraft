//! Contact as an event, a leader that waits and formations (`docs/design/ai.md`, *Teams*):
//! `contact` is said once when a team, or a behaviour on its own, first reacts to an enemy,
//! and `contact_lost` once after nobody knows an enemy for a time; a contact that returns
//! within the time is the same contact. Out of contact a leader waits for a follower that
//! falls behind its place until it is near it, for at most a time, so a wall that holds the
//! follower never freezes the team; and a wedge and a line put the followers at their places.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{add_shape, pos};
use gamecraft_sim::behaviour::{ARRIVE_M, FOLLOW_RUN_M};
use gamecraft_sim::{BrainState, Event, EventKind, Input, Sim, Stance};
use gamecraft_world::{
    Behaviour, BehaviourMode, Character, Component, EntityDraft, EntityId, Formation, Health,
    Launcher, ShapeKind, Tags, Team, Terrain, TerrainSource, World,
};

/// A flat range of 1 km in daylight, without wind.
fn range() -> World {
    let mut w = World::new("contact", 17);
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

/// A guard of `side` that sees far and reacts at once, without the AI numbers, and gives
/// up the search for a lost enemy at once (`search_s` 0): it knows an enemy while it sees
/// one, and that is all.
fn guard(side_name: &str) -> Component {
    Component::Behaviour(Behaviour {
        mode: BehaviourMode::Guard,
        team: side_name.into(),
        reaction_s: 0.0,
        search_s: 0.0,
        view_range_m: 100.0,
        engage_range_m: 200.0,
        ..Behaviour::default()
    })
}

/// Steps until every character of `watch` is back on guard after its enemy went: the tick
/// the last one stopped knowing it.
fn settled(sim: &mut Sim, watch: &[EntityId]) -> u64 {
    for _ in 0..120 {
        sim.step(1);
        if watch
            .iter()
            .all(|&w| sim.brain(w).unwrap().state == BrainState::Guard)
        {
            return sim.tick();
        }
    }
    panic!("the guards settle on their posts");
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

/// The horizontal distance between two points.
fn flat(a: [f64; 3], b: [f64; 3]) -> f64 {
    let (dx, dz) = (a[0] - b[0], a[2] - b[2]);
    (dx * dx + dz * dz).sqrt()
}

/// A red team of two guards at the origin and 4 m east, and two blue characters 40 m north
/// that carry nothing: in view of each other from the first tick, so nobody fires.
fn meeting() -> (World, EntityId, [EntityId; 2], [EntityId; 2]) {
    let mut w = range();
    let mut red = [EntityId(0); 2];
    for (i, at) in [[0.0, 0.0, 0.0], [4.0, 0.0, 0.0]].into_iter().enumerate() {
        red[i] = soldier(&mut w, &format!("red {i}"), at, 0.0, vec![guard("red")]);
    }
    let mut blue = [EntityId(0); 2];
    for (i, at) in [[4.0, 0.0, -40.0], [8.0, 0.0, -40.0]]
        .into_iter()
        .enumerate()
    {
        blue[i] = soldier(
            &mut w,
            &format!("blue {i}"),
            at,
            180.0,
            vec![side("blue"), Component::Health(Health::default())],
        );
    }
    let team = squad(&mut w, "red", red.to_vec(), |t| t);
    (w, team, red, blue)
}

/// Takes away every blue character of the running world.
fn blues_leave(sim: &mut Sim, blue: &[EntityId]) {
    let mut world = sim.world().clone();
    for &b in blue {
        world.remove_entity(b);
    }
    sim.replace_world(world).unwrap();
}

/// Puts two blue characters back 40 m north of the origin.
fn blues_return(sim: &mut Sim) -> [EntityId; 2] {
    let mut world = sim.world().clone();
    let mut blue = [EntityId(0); 2];
    for (i, at) in [[4.0, 0.0, -40.0], [8.0, 0.0, -40.0]]
        .into_iter()
        .enumerate()
    {
        blue[i] = world
            .add_entity(EntityDraft {
                name: format!("blue again {i}"),
                position: at,
                rotation_y_deg: 180.0,
                components: vec![
                    Component::Character(Character::default()),
                    Component::Health(Health::default()),
                    side("blue"),
                ],
                ..EntityDraft::default()
            })
            .unwrap();
    }
    sim.replace_world(world).unwrap();
    blue
}

/// Steps `sim` to the tick `to`.
fn step_to(sim: &mut Sim, to: u64) {
    sim.step(u32::try_from(to.saturating_sub(sim.tick())).unwrap_or(0));
}

/// The `contact` and `contact_lost` events among `events`.
fn contacts(events: &[Event]) -> Vec<(&'static str, u64, Option<EntityId>, EntityId, EntityId)> {
    events
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::Contact {
                team,
                entity,
                enemy,
                ..
            } => Some(("contact", e.tick, *team, *entity, *enemy)),
            EventKind::ContactLost {
                team,
                entity,
                enemy,
                ..
            } => Some(("contact_lost", e.tick, *team, *entity, *enemy)),
            _ => None,
        })
        .collect()
}

/// Where a contact event says the enemy was last known.
fn known_at(events: &[Event]) -> Vec<[f64; 3]> {
    events
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::Contact { position, .. } | EventKind::ContactLost { position, .. } => {
                Some(*position)
            }
            _ => None,
        })
        .collect()
}

#[test]
fn a_team_says_contact_once_when_it_first_knows_an_enemy_and_lost_once_after_a_time() {
    let (w, team, red, blue) = meeting();
    let mut sim = Sim::new(w).unwrap();
    sim.step(3);
    let events = sim.take_events();
    let said = contacts(&events);
    assert_eq!(
        said.len(),
        1,
        "said once, by the member that reacts first: {events:?}"
    );
    assert_eq!(
        (said[0].0, said[0].2, said[0].3, said[0].4),
        ("contact", Some(team), red[0], blue[0])
    );
    assert!(
        said[0].1 <= 3,
        "the tick the team first reacts: {:?}",
        said[0].1
    );
    let known = known_at(&events);
    assert_eq!(known.len(), 1);
    assert!(
        (known[0][0] - 4.0).abs() < 1e-6 && (known[0][2] + 40.0).abs() < 1e-6,
        "where it last knew the enemy: {known:?}"
    );
    // In contact all along: nothing more is said while the enemy stays known.
    step_to(&mut sim, 600);
    assert!(contacts(&sim.take_events()).is_empty());
    // The enemy leaves: known for a while (the state's target and the last place it saw),
    // then for ten seconds nobody knows an enemy, and that is said once.
    blues_leave(&mut sim, &blue);
    let quiet = settled(&mut sim, &red);
    assert!(
        contacts(&sim.take_events()).is_empty(),
        "while they gave up the search"
    );
    step_to(&mut sim, quiet + 599);
    assert!(
        contacts(&sim.take_events()).is_empty(),
        "not before 10 s without an enemy"
    );
    step_to(&mut sim, quiet + 602);
    let lost = contacts(&sim.take_events());
    assert_eq!(lost.len(), 1, "once: {lost:?}");
    assert_eq!(
        (lost[0].0, lost[0].2, lost[0].3, lost[0].4),
        ("contact_lost", Some(team), red[0], blue[0])
    );
    assert!(
        (quiet + 600..=quiet + 601).contains(&lost[0].1),
        "ten seconds after the last one stopped knowing it: {:?}",
        lost[0].1
    );
    step_to(&mut sim, quiet + 900);
    assert!(contacts(&sim.take_events()).is_empty(), "once");
    // A new enemy is a new contact.
    let blue = blues_return(&mut sim);
    sim.step(3);
    let again = contacts(&sim.take_events());
    assert_eq!(again.len(), 1, "a new contact: {again:?}");
    assert_eq!(
        (again[0].0, again[0].2, again[0].3, again[0].4),
        ("contact", Some(team), red[0], blue[0])
    );
}

#[test]
fn a_contact_that_returns_within_the_time_is_the_same_contact() {
    let (w, _team, red, blue) = meeting();
    let mut sim = Sim::new(w).unwrap();
    sim.step(3);
    assert_eq!(contacts(&sim.take_events()).len(), 1);
    blues_leave(&mut sim, &blue);
    let quiet = settled(&mut sim, &red);
    assert!(contacts(&sim.take_events()).is_empty());
    step_to(&mut sim, quiet + 300);
    blues_return(&mut sim);
    sim.step(5);
    assert!(
        sim.brain(red[0]).unwrap().state != BrainState::Guard,
        "it reacts to the enemy again"
    );
    assert!(
        contacts(&sim.take_events()).is_empty(),
        "back within the time: nothing is said"
    );
    step_to(&mut sim, quiet + 1200);
    assert!(contacts(&sim.take_events()).is_empty());
    // And when it leaves for good, the loss is counted from that leaving.
    let world = sim.world().clone();
    let blue: Vec<EntityId> = world
        .entities()
        .filter(|e| e.name.starts_with("blue"))
        .map(|e| e.id)
        .collect();
    blues_leave(&mut sim, &blue);
    let quiet = settled(&mut sim, &red);
    step_to(&mut sim, quiet + 599);
    assert!(contacts(&sim.take_events()).is_empty());
    step_to(&mut sim, quiet + 602);
    let said = contacts(&sim.take_events());
    assert_eq!(said.len(), 1, "{said:?}");
    assert_eq!(said[0].0, "contact_lost");
}

#[test]
fn a_behaviour_on_its_own_says_contact_too_and_a_team_without_one_does_not() {
    let mut w = range();
    let lone = soldier(&mut w, "lone", [0.0, 0.0, 0.0], 0.0, vec![guard("red")]);
    let far = soldier(&mut w, "far", [0.0, 0.0, -40.0], 180.0, vec![side("blue")]);
    // A guard of a team whose leader is driven by its own input, far away: it sees nobody.
    let driven = soldier(&mut w, "driven", [0.0, 0.0, 500.0], 0.0, vec![side("red")]);
    let member = soldier(&mut w, "member", [0.0, 0.0, 503.0], 0.0, vec![guard("red")]);
    let team = squad(&mut w, "far away", vec![driven, member], |t| t);
    let mut sim = Sim::new(w).unwrap();
    sim.step(3);
    let said = contacts(&sim.take_events());
    assert_eq!(said.len(), 1, "{said:?}");
    assert_eq!(
        (said[0].0, said[0].2, said[0].3, said[0].4),
        ("contact", None, lone, far),
        "a behaviour in no team says it without one"
    );
    sim.step(60);
    assert_eq!(sim.overwatch(team), Some(gamecraft_sim::Overwatch::None));
    assert!(
        contacts(&sim.take_events()).is_empty(),
        "nothing else sees anybody"
    );
    // The enemy goes: the one on its own says it lost.
    let mut world = sim.world().clone();
    world.remove_entity(far);
    sim.replace_world(world).unwrap();
    let quiet = settled(&mut sim, &[lone]);
    step_to(&mut sim, quiet + 599);
    assert!(contacts(&sim.take_events()).is_empty());
    step_to(&mut sim, quiet + 602);
    let lost = contacts(&sim.take_events());
    assert_eq!(lost.len(), 1, "{lost:?}");
    assert_eq!(
        (lost[0].0, lost[0].2, lost[0].3, lost[0].4),
        ("contact_lost", None, lone, far)
    );
}

/// A leader patrolling north from the origin with one follower 25 m behind its place, and
/// a wall 60 m wide between them: the follower walks straight into it and is held there.
fn behind_a_wall(with_wall: bool) -> (World, EntityId, EntityId, EntityId) {
    let mut w = range();
    let leader = soldier(
        &mut w,
        "leader",
        [0.0, 0.0, 0.0],
        0.0,
        vec![Component::Behaviour(Behaviour {
            mode: BehaviourMode::Patrol,
            route: vec![[0.0, 0.0], [0.0, -400.0]],
            ..Behaviour::default()
        })],
    );
    let laggard = soldier(
        &mut w,
        "laggard",
        [0.0, 0.0, 28.0],
        0.0,
        vec![Component::Behaviour(Behaviour {
            mode: BehaviourMode::Idle,
            ..Behaviour::default()
        })],
    );
    if with_wall {
        add_shape(
            &mut w,
            ShapeKind::Box,
            [60.0, 3.0, 1.0],
            [0.0, 0.0, 12.0],
            0.0,
            true,
        );
    }
    let team = squad(&mut w, "file", vec![leader, laggard], |t| t);
    (w, team, leader, laggard)
}

#[test]
fn a_leader_waits_for_a_follower_a_wall_holds_back_and_goes_on_after_the_time() {
    let (w, team, leader, laggard) = behind_a_wall(true);
    let mut sim = Sim::new(w).unwrap();
    sim.step(1);
    let waiting = sim
        .waiting_for(team)
        .expect("25 m behind its place: the leader waits");
    assert_eq!(waiting.who, laggard);
    let since = waiting.since;
    assert!(since <= 1, "from the first tick: {since}");
    let start = pos(&sim, leader);
    // Half a second on: the leader stood (a body that never walked has no way to go).
    step_to(&mut sim, since + 30);
    assert!(flat(pos(&sim, leader), start) < 0.05, "it stands");
    // The follower reached the wall and is held by it: south of it, more than 5 m behind
    // its place (3 m behind the leader).
    step_to(&mut sim, since + 300);
    let held = pos(&sim, laggard);
    assert!(
        (11.5..13.5).contains(&held[2]) && held[0].abs() < 0.5,
        "held by the wall: {held:?}"
    );
    assert_eq!(sim.waiting_for(team).map(|w| w.since), Some(since));
    // The leader stands still the whole time, up to the last tick of it.
    step_to(&mut sim, since + 1799);
    assert!(sim.waiting_for(team).is_some(), "30 s: it waits to the end");
    assert!(flat(pos(&sim, leader), start) < 0.05, "it stood for 30 s");
    // The time is up: the leader goes on, and waits for that follower no more.
    step_to(&mut sim, since + 1800);
    assert!(
        sim.waiting_for(team).is_some(),
        "to the last tick of the 30 s"
    );
    step_to(&mut sim, since + 1801);
    assert_eq!(sim.waiting_for(team), None, "the leader goes on");
    step_to(&mut sim, since + 2400);
    let at = pos(&sim, leader);
    assert!(at[2] < -8.0, "the leader walked on: {at:?}");
    assert_eq!(sim.waiting_for(team), None, "it does not wait for it again");
    // The same run, the same hash: what the leader waits for is simulation state.
    let (w, team, _, _) = behind_a_wall(true);
    let mut again = Sim::new(w).unwrap();
    for to in [3000_u64, 3600, 4200, 4800] {
        step_to(&mut sim, to);
        step_to(&mut again, to);
        assert_eq!(sim.state_hash(), again.state_hash(), "tick {to}");
        assert_eq!(sim.waiting_for(team), again.waiting_for(team));
    }
}

#[test]
fn the_leader_goes_on_once_the_follower_is_near_its_place() {
    let (w, team, leader, laggard) = behind_a_wall(false);
    let mut sim = Sim::new(w).unwrap();
    sim.step(1);
    assert_eq!(sim.waiting_for(team).map(|w| w.who), Some(laggard));
    let start = pos(&sim, leader);
    // The follower runs to its place: within 5 m behind it the leader goes on.
    let mut went_on_at = None;
    for tick in 2..=600_u64 {
        sim.step(1);
        if sim.waiting_for(team).is_none() {
            went_on_at = Some(tick);
            break;
        }
    }
    let went_on_at = went_on_at.expect("the leader goes on within 10 s");
    assert!(
        went_on_at >= 100,
        "not before the follower closed in: {went_on_at}"
    );
    let behind = {
        let leader_at = pos(&sim, leader);
        let follower_at = pos(&sim, laggard);
        (leader_at[2] - 3.0) - follower_at[2]
    };
    assert!(
        behind <= 5.0 + 1.0,
        "the follower within 5 m of its place (a tick on): {behind}"
    );
    // The leader stood until then, and walked on after.
    assert!(
        flat(pos(&sim, leader), start) < 0.05,
        "it stood: tick {went_on_at}"
    );
    step_to(&mut sim, went_on_at + 600);
    assert!(pos(&sim, leader)[2] < start[2] - 10.0, "it walks on");
    assert_eq!(sim.waiting_for(team), None);
    // The file holds again.
    step_to(&mut sim, 1800);
    let d = flat(pos(&sim, laggard), pos(&sim, leader));
    assert!(
        (d - 3.0).abs() <= FOLLOW_RUN_M + ARRIVE_M,
        "the follower is {d:.2} m from the leader"
    );
}

#[test]
fn a_leader_does_not_wait_for_a_follower_that_is_near_its_place_or_on_a_post_or_driven() {
    // A follower 10 m behind its place: under the 15 m, no waiting.
    let (w, team, _leader, laggard) = behind_a_wall(false);
    let mut world = w;
    world.entity_mut(laggard).unwrap().position = [0.0, 0.0, 13.0];
    let mut sim = Sim::new(world).unwrap();
    for _ in 0..120 {
        sim.step(1);
        assert_eq!(sim.waiting_for(team), None);
    }
    // A guard on a post 20 m south of the leader keeps it: the leader does not wait.
    let (mut w, team, _, _) = behind_a_wall(false);
    w.entity_mut(laggard)
        .unwrap()
        .set_component(Component::Behaviour(Behaviour {
            mode: BehaviourMode::Guard,
            ..Behaviour::default()
        }));
    let mut sim = Sim::new(w).unwrap();
    for _ in 0..120 {
        sim.step(1);
        assert_eq!(sim.waiting_for(team), None, "a guard keeps its post");
    }
    let at = pos(&sim, laggard);
    assert!((at[2] - 28.0).abs() < 1.0, "it stayed on its post: {at:?}");
    // A follower an agent drives is nobody to wait for.
    let (w, team, _, laggard) = behind_a_wall(false);
    let mut sim = Sim::new(w).unwrap();
    sim.set_input(
        laggard,
        Input {
            forward: 0.0,
            yaw_deg: 0.0,
            ..Input::default()
        },
    )
    .unwrap();
    for _ in 0..120 {
        sim.step(1);
        assert_eq!(sim.waiting_for(team), None, "driven by its own input");
    }
    // A team of one waits for nobody, and the leader removed while it waits loses nothing.
    let (w, team, leader, laggard) = behind_a_wall(true);
    let mut sim = Sim::new(w).unwrap();
    sim.step(60);
    assert!(sim.waiting_for(team).is_some());
    let mut world = sim.world().clone();
    world.remove_entity(leader);
    sim.replace_world(world).unwrap();
    sim.step(600);
    assert_eq!(
        sim.waiting_for(team),
        None,
        "the laggard leads now: nothing behind it"
    );
    assert_eq!(sim.team_members(team).unwrap().1, laggard);
    let mut world = sim.world().clone();
    world.remove_entity(laggard);
    sim.replace_world(world).unwrap();
    sim.step(1);
    assert_eq!(sim.waiting_for(team), None);
    assert_eq!(sim.overwatch(team), None, "no member that acts");
}

/// A leader patrolling north from the origin with two followers behind it, in a team of the
/// default spacing and the `formation`.
fn formed(formation: Formation) -> (World, EntityId, EntityId, [EntityId; 2]) {
    let mut w = range();
    let leader = soldier(
        &mut w,
        "leader",
        [0.0, 0.0, 0.0],
        0.0,
        vec![Component::Behaviour(Behaviour {
            mode: BehaviourMode::Patrol,
            route: vec![[0.0, 0.0], [0.0, -400.0]],
            ..Behaviour::default()
        })],
    );
    let mut followers = [EntityId(0); 2];
    for (i, at) in [[0.0, 0.0, 3.0], [6.0, 0.0, 9.0]].into_iter().enumerate() {
        followers[i] = soldier(
            &mut w,
            &format!("follower {i}"),
            at,
            0.0,
            vec![Component::Behaviour(Behaviour {
                mode: BehaviourMode::Idle,
                ..Behaviour::default()
            })],
        );
    }
    let mut members = vec![leader];
    members.extend(followers);
    let team = squad(&mut w, "shape", members, |t| Team { formation, ..t });
    (w, team, leader, followers)
}

#[test]
fn a_wedge_and_a_line_put_the_followers_at_their_places() {
    for (formation, places) in [
        (Formation::Wedge, [(3.0, 3.0), (3.0, -3.0)]),
        (Formation::Line, [(0.0, 3.0), (0.0, -3.0)]),
        (Formation::File, [(3.0, 0.0), (6.0, 0.0)]),
    ] {
        let (w, team, leader, followers) = formed(formation);
        assert_eq!(
            sim_formation(&w, team),
            formation,
            "the team's formation is data"
        );
        let mut sim = Sim::new(w).unwrap();
        // From their places in the file to those of the formation: five seconds is plenty.
        sim.step(300);
        for tick in 310..=900_u64 {
            sim.step(10);
            let l = sim.world().entity(leader).unwrap();
            let f = gamecraft_math::yaw_forward(l.rotation_y_deg);
            // Right of the facing: the forward turned a quarter clockwise seen from above.
            let (rx, rz) = (-f.z, f.x);
            for (i, &follower) in followers.iter().enumerate() {
                let (back, side) = places[i];
                let place = [
                    l.position[0] - f.x * back + rx * side,
                    l.position[1],
                    l.position[2] - f.z * back + rz * side,
                ];
                let d = flat(pos(&sim, follower), place);
                assert!(
                    d <= FOLLOW_RUN_M + ARRIVE_M,
                    "tick {tick} {formation:?}: follower {i} is {d:.2} m from its place"
                );
            }
        }
    }
}

/// The formation of the team `team` in the world.
fn sim_formation(w: &World, team: EntityId) -> Formation {
    w.entity(team).unwrap().team().unwrap().formation
}

/// A rifle whose shot is heard 400 m away.
fn loud_rifle() -> Launcher {
    Launcher {
        muzzle_velocity_mps: 800.0,
        mass_kg: 0.0109,
        ballistic_coefficient: 200.0,
        dispersion_mrad: 0.0,
        rate_s: 1.0,
        magazine: 50,
        reload_s: 2.0,
        damage_per_joule: 0.05,
        muzzle_height_m: 1.5,
        max_flight_s: 60.0,
        sound_range_m: 400.0,
        ..Launcher::default()
    }
}

/// A red patrol at the origin facing north, walking to and fro over 6 m, with `flag`, and a
/// gun 60 m east whose shot it hears.
fn crouching(flag: bool, ordered: Option<Stance>) -> (World, EntityId) {
    let mut w = range();
    let mut components = vec![Component::Behaviour(Behaviour {
        mode: BehaviourMode::Patrol,
        route: vec![[0.0, 0.0], [0.0, -6.0]],
        team: "red".into(),
        crouch_when_wary: flag,
        ..Behaviour::default()
    })];
    if let Some(stance) = ordered {
        components.push(Component::Tags(Tags {
            tags: vec![format!("stance:{}", stance.name())],
        }));
    }
    let patrol = soldier(&mut w, "patrol", [0.0, 0.0, 0.0], 0.0, components);
    // Not a character, so nobody fights it; its shot is heard.
    w.add_entity(EntityDraft {
        name: "gun".into(),
        position: [60.0, 0.0, 10.0],
        rotation_y_deg: 0.0,
        components: vec![Component::Launcher(loud_rifle())],
        ..EntityDraft::default()
    })
    .unwrap();
    (w, patrol)
}

/// The stance the patrol asks for this tick.
fn asks(sim: &Sim, patrol: EntityId) -> Stance {
    sim.input(patrol).unwrap().stance
}

#[test]
fn a_patrol_with_crouch_when_wary_crouches_while_it_is_wary_or_alert() {
    let (w, patrol) = crouching(true, None);
    let mut sim = Sim::new(w).unwrap();
    let gun = sim.world().entities().find(|e| e.name == "gun").unwrap().id;
    step_to(&mut sim, 10);
    assert_eq!(asks(&sim, patrol), Stance::Stand, "calm: it stands");
    sim.fire(gun, Some(0.0), Some(0.0)).unwrap();
    step_to(&mut sim, 12);
    assert_eq!(
        sim.ai(patrol).unwrap().alertness.name(),
        "aware",
        "wary from the shot"
    );
    assert_eq!(asks(&sim, patrol), Stance::Crouch, "wary: it crouches");
    // Walking and looking, crouched, while the shot is remembered (15 s)...
    step_to(&mut sim, 870);
    assert_eq!(asks(&sim, patrol), Stance::Crouch);
    // ... and standing again once it is calm.
    step_to(&mut sim, 1000);
    assert_eq!(asks(&sim, patrol), Stance::Stand, "calm again: it stands");
    assert_eq!(
        sim.brain(patrol).unwrap().state,
        BrainState::Patrol,
        "it stayed a patrol on its route"
    );
    // Without the flag the same patrol keeps its stance; an order to stand wins over the flag.
    let (w, patrol) = crouching(false, None);
    let mut plain = Sim::new(w).unwrap();
    let gun = plain
        .world()
        .entities()
        .find(|e| e.name == "gun")
        .unwrap()
        .id;
    step_to(&mut plain, 10);
    plain.fire(gun, Some(0.0), Some(0.0)).unwrap();
    step_to(&mut plain, 12);
    assert_eq!(asks(&plain, patrol), Stance::Stand, "no flag: no crouch");
    let (w, patrol) = crouching(true, Some(Stance::Stand));
    let mut ordered = Sim::new(w).unwrap();
    let gun = ordered
        .world()
        .entities()
        .find(|e| e.name == "gun")
        .unwrap()
        .id;
    step_to(&mut ordered, 10);
    ordered.fire(gun, Some(0.0), Some(0.0)).unwrap();
    step_to(&mut ordered, 12);
    assert_eq!(asks(&ordered, patrol), Stance::Stand, "ordered to stand");
    // The same run gives the same hash.
    let (w, patrol) = crouching(true, None);
    let mut again = Sim::new(w).unwrap();
    let gun = again
        .world()
        .entities()
        .find(|e| e.name == "gun")
        .unwrap()
        .id;
    step_to(&mut again, 10);
    again.fire(gun, Some(0.0), Some(0.0)).unwrap();
    for to in [1000_u64, 1200, 1500] {
        step_to(&mut sim, to);
        step_to(&mut again, to);
        assert_eq!(sim.state_hash(), again.state_hash(), "tick {to}");
        assert_eq!(asks(&sim, patrol), asks(&again, patrol));
    }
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

/// A red guard on its post at the origin facing north, with `flag` and `ordered` as
/// `gm.order` leaves a stance (`stance:<name>`), with a rifle when `rifle`. It reacts at once
/// and knows an enemy at first sight. A gun 60 m east, nobody's, whose shot it hears.
fn guarding(flag: bool, ordered: Option<Stance>, rifle: bool) -> (World, EntityId) {
    let mut w = range();
    let mut components = vec![Component::Behaviour(Behaviour {
        mode: BehaviourMode::Guard,
        team: "red".into(),
        crouch_when_wary: flag,
        reaction_s: 0.0,
        spot_time_s: 0.0,
        ..Behaviour::default()
    })];
    if rifle {
        components.push(Component::Launcher(loud_rifle()));
    }
    if let Some(stance) = ordered {
        components.push(Component::Tags(Tags {
            tags: vec![format!("stance:{}", stance.name())],
        }));
    }
    let guard = soldier(&mut w, "guard", [0.0, 0.0, 0.0], 0.0, components);
    w.add_entity(EntityDraft {
        name: "gun".into(),
        position: [60.0, 0.0, 10.0],
        rotation_y_deg: 0.0,
        components: vec![Component::Launcher(loud_rifle())],
        ..EntityDraft::default()
    })
    .unwrap();
    (w, guard)
}

/// A red guard ([`guarding`]) on its post with a rifle, and a blue character 40 m north that
/// carries nothing and takes a thousand hits: it sees the enemy from the first tick.
fn firefight(flag: bool, ordered: Option<Stance>) -> (World, EntityId, EntityId) {
    let (mut w, guard) = guarding(flag, ordered, true);
    let blue = soldier(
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
    (w, guard, blue)
}

/// The tick the guard `guard` first engages `blue` in `sim`, within `until` ticks.
fn engages(sim: &mut Sim, guard: EntityId, blue: EntityId, until: u64) -> u64 {
    first_tick(sim, until, |s| {
        matches!(
            s.brain(guard).unwrap().state,
            BrainState::Engage { target } if target == blue
        )
    })
    .expect("it engages at once: no reaction time, no spot time")
}

/// Steps `sim` on to `to`, the guard asking for `stance` on every tick.
fn asks_all_the_way(sim: &mut Sim, guard: EntityId, to: u64, stance: Stance) {
    while sim.tick() < to {
        sim.step(1);
        assert_eq!(asks(sim, guard), stance, "tick {}", sim.tick());
    }
}

#[test]
fn a_guard_with_crouch_when_wary_crouches_while_it_is_wary_or_alert() {
    // A guard with the flag that heard the gun at tick 10, and is wary at tick 12.
    fn wary() -> (Sim, EntityId) {
        let (w, guard) = guarding(true, None, false);
        let mut sim = Sim::new(w).unwrap();
        let gun = sim.world().entities().find(|e| e.name == "gun").unwrap().id;
        step_to(&mut sim, 10);
        assert_eq!(
            asks(&sim, guard),
            Stance::Stand,
            "calm at its post: it stands"
        );
        sim.fire(gun, Some(0.0), Some(0.0)).unwrap();
        step_to(&mut sim, 12);
        (sim, guard)
    }
    // Wary: it hears a shot and searches towards it, as a guard always did, and crouches
    // from the shot until the search is over: standing on its way back and at its post. The
    // same run gives the same hash.
    let (mut sim, guard) = wary();
    assert_eq!(
        sim.ai(guard).unwrap().alertness.name(),
        "aware",
        "wary from the shot"
    );
    assert_eq!(asks(&sim, guard), Stance::Crouch, "wary: it crouches");
    assert!(
        matches!(sim.brain(guard).unwrap().state, BrainState::Search { .. }),
        "it searches towards the shot, as a guard always did"
    );
    let (mut again, _) = wary();
    for (to, stance) in [
        (600_u64, Stance::Crouch),
        (1000, Stance::Stand),
        (4000, Stance::Stand),
    ] {
        step_to(&mut sim, to);
        step_to(&mut again, to);
        assert_eq!(sim.state_hash(), again.state_hash(), "tick {to}");
        assert_eq!(asks(&sim, guard), stance, "tick {to}");
    }
    assert_eq!(
        sim.brain(guard).unwrap().state,
        BrainState::Guard,
        "back on its post"
    );
    assert_eq!(
        sim.posture(guard).unwrap().stance(),
        Stance::Stand,
        "standing tall at its post"
    );
    // Alert: an enemy in view that it engages: crouched from the tick it engages on, for as
    // long as it fights.
    let (w, guard, blue) = firefight(true, None);
    let mut sim = Sim::new(w).unwrap();
    let engaged = engages(&mut sim, guard, blue, 30);
    assert!(engaged <= 5, "at once: tick {engaged}");
    assert_eq!(sim.ai(guard).unwrap().alertness.name(), "combat");
    assert_eq!(asks(&sim, guard), Stance::Crouch, "alert: it crouches");
    asks_all_the_way(&mut sim, guard, engaged + 180, Stance::Crouch);
    assert!(
        matches!(
            sim.brain(guard).unwrap().state,
            BrainState::Engage { target } if target == blue
        ),
        "still in the fight"
    );
    // Without the flag the same guard stands and fights as it always did; an order to stand
    // wins over the flag.
    let (w, guard, blue) = firefight(false, None);
    let mut plain = Sim::new(w).unwrap();
    let engaged = engages(&mut plain, guard, blue, 30);
    assert_eq!(asks(&plain, guard), Stance::Stand, "no flag: no crouch");
    asks_all_the_way(&mut plain, guard, engaged + 180, Stance::Stand);
    let (w, guard, blue) = firefight(true, Some(Stance::Stand));
    let mut ordered = Sim::new(w).unwrap();
    let engaged = engages(&mut ordered, guard, blue, 30);
    assert_eq!(asks(&ordered, guard), Stance::Stand, "ordered to stand");
    asks_all_the_way(&mut ordered, guard, engaged + 180, Stance::Stand);
}
