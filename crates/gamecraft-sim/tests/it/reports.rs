//! What was seen, in words (`docs/design/ai.md`, *Teams*, *Reporting what was seen*): the
//! tick a member of a team, or a behaviour on its own, first sees an enemy it has noticed
//! that nobody of its team reported in this contact, it says once what it sees as a `report`
//! event: who, which enemy and where it sees it, how many it sees, the bearing and the
//! distance, and the named zone the enemy stands in. Each enemy is reported once a contact; a
//! lost contact arms the reports again; a member that is only told reports nothing. And a
//! contact is **reported again when it changed** (2026-12-11): an enemy that moved farther
//! than the team's `report_moved_m` from where it was reported, a count of enemies seen that
//! differs from the last report's, and an enemy that went down (`report_down`), each at most
//! once every `report_every_s` of the team, so the reader is not flooded; the event then says
//! `again` is `moved`, `count` or `down`.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::f64::consts::PI;

use gamecraft_math::Portable;
use gamecraft_sim::ai::REACT_KNOWLEDGE;
use gamecraft_sim::{Again, BrainState, Event, EventKind, Sim};
use gamecraft_world::{
    Behaviour, BehaviourMode, Character, Component, EntityDraft, EntityId, Health, Tags, Team,
    Terrain, TerrainSource, World, Zone, ZoneShape,
};

/// The horizontal distance between two points.
fn flat(a: [f64; 3], b: [f64; 3]) -> f64 {
    let (dx, dz) = (a[0] - b[0], a[2] - b[2]);
    (dx * dx + dz * dz).sqrt()
}

/// Whether two points are within a centimetre of each other, horizontally.
fn near(a: [f64; 3], b: [f64; 3]) -> bool {
    flat(a, b) < 0.01
}

/// A flat range of 1 km in daylight, without wind.
fn range() -> World {
    let mut w = World::new("reports", 23);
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

/// A guard of `side` that sees 100 m and reacts at once, gives up the search for a lost
/// enemy at once (`search_s` 0), and knows an enemy as `spot_time_s` says. It uses the AI
/// numbers (`precision` is not the default), so it knows its enemies gradually: with a spot
/// time of 0, at first sight.
fn guard(side_name: &str, spot_time_s: f64) -> Component {
    Component::Behaviour(Behaviour {
        mode: BehaviourMode::Guard,
        team: side_name.into(),
        reaction_s: 0.0,
        search_s: 0.0,
        view_range_m: 100.0,
        engage_range_m: 200.0,
        spot_time_s,
        precision: 0.5,
        ..Behaviour::default()
    })
}

/// A team entity named `name` for `members`, with the numbers `tune` gives.
fn squad_by(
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

/// A named circular zone of `radius_m` at `at` (`name` empty for one without a name).
fn place(w: &mut World, name: &str, at: [f64; 3], radius_m: f64) -> EntityId {
    w.add_entity(EntityDraft {
        name: name.into(),
        position: at,
        components: vec![Component::Zone(Zone {
            shape: ZoneShape::Circle,
            radius_m,
            ..Zone::default()
        })],
        ..EntityDraft::default()
    })
    .unwrap()
}

/// Steps `sim` one tick at a time to the tick `to`.
fn step_to(sim: &mut Sim, to: u64) {
    while sim.tick() < to {
        sim.step(1);
    }
}

/// A report as the tests read it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Said {
    tick: u64,
    team: Option<EntityId>,
    entity: EntityId,
    enemy: EntityId,
    position: [f64; 3],
    count: u32,
    bearing_deg: f64,
    distance_m: f64,
    place: Option<EntityId>,
    /// Said again because the enemy moved, the count changed or it went down; `None` for a
    /// first sighting.
    again: Option<Again>,
}

fn reports(events: &[Event]) -> Vec<Said> {
    events
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::Report {
                team,
                entity,
                enemy,
                position,
                count,
                bearing_deg,
                distance_m,
                place,
                again,
            } => Some(Said {
                tick: e.tick,
                team: *team,
                entity: *entity,
                enemy: *enemy,
                position: *position,
                count: *count,
                bearing_deg: *bearing_deg,
                distance_m: *distance_m,
                place: *place,
                again: *again,
            }),
            _ => None,
        })
        .collect()
}

/// The ticks of the `contact` and `contact_lost` events among `events`.
fn contacts(events: &[Event]) -> Vec<(&'static str, u64)> {
    events
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::Contact { .. } => Some(("contact", e.tick)),
            EventKind::ContactLost { .. } => Some(("contact_lost", e.tick)),
            _ => None,
        })
        .collect()
}

/// Two red guards with the numbers at the origin and 4 m east, facing north, in a team with
/// the numbers `tune` gives, and two blue characters 40 m north that carry nothing: in view
/// from the first tick.
fn meeting_by(
    spot_time_s: f64,
    tune: impl FnOnce(Team) -> Team,
) -> (World, EntityId, [EntityId; 2], [EntityId; 2]) {
    let mut w = range();
    let mut red = [EntityId(0); 2];
    for (i, at) in [[0.0, 0.0, 0.0], [4.0, 0.0, 0.0]].into_iter().enumerate() {
        red[i] = soldier(
            &mut w,
            &format!("red {i}"),
            at,
            0.0,
            vec![guard("red", spot_time_s)],
        );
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
    let team = squad_by(&mut w, "red", red.to_vec(), tune);
    (w, team, red, blue)
}

/// The same with the team's numbers as by default.
fn meeting(spot_time_s: f64) -> (World, EntityId, [EntityId; 2], [EntityId; 2]) {
    meeting_by(spot_time_s, |t| t)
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

#[test]
fn a_member_reports_once_what_it_sees_by_a_bearing_and_a_distance() {
    let (w, team, red, blue) = meeting(0.0);
    let mut sim = Sim::new(w).unwrap();
    sim.step(3);
    let events = sim.take_events();
    let said = reports(&events);
    assert_eq!(said.len(), 1, "said once, by the lower id: {events:?}");
    let r = said[0];
    let said_contact = contacts(&events);
    assert_eq!(
        said_contact.len(),
        1,
        "the contact is said once, as before: {events:?}"
    );
    assert_eq!(
        (r.tick, r.team, r.entity),
        (said_contact[0].1, Some(team), red[0]),
        "the tick the team first reacts, by the first member by id"
    );
    // The nearest of the enemies it is the first to tell of, where it sees it (its chest).
    assert_eq!(r.enemy, blue[0]);
    assert!(
        (r.position[0] - 4.0).abs() < 1e-9 && (r.position[2] + 40.0).abs() < 1e-9,
        "where it sees the enemy: {:?}",
        r.position
    );
    assert!(
        r.position[1] > 0.5 && r.position[1] < 2.0,
        "its chest: {:?}",
        r.position
    );
    assert_eq!(r.count, 2, "how many enemies it sees");
    // From the reporter at the origin to a chest 4 m east and 40 m north: a compass bearing
    // (clockwise from north) and the horizontal distance.
    let bearing = (4.0f64).patan2(40.0) * 180.0 / PI;
    assert!((r.bearing_deg - bearing).abs() < 1e-9, "{:?}", r);
    let distance = (16.0 + 1600.0f64).sqrt();
    assert!((r.distance_m - distance).abs() < 1e-9, "{:?}", r);
    assert_eq!(r.place, None, "in the open");
    // In contact, the same enemies in view: nothing more is said.
    assert_eq!(r.again, None, "a first sighting");
    step_to(&mut sim, 600);
    assert!(reports(&sim.take_events()).is_empty(), "once per enemy");
    // A third enemy comes into view: reported once, by the lower id that sees it first of
    // the two, with how many it sees now.
    let mut world = sim.world().clone();
    let third = world
        .add_entity(EntityDraft {
            name: "blue 2".into(),
            position: [2.0, 0.0, -30.0],
            rotation_y_deg: 180.0,
            components: vec![
                Component::Character(Character::default()),
                Component::Health(Health::default()),
                side("blue"),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    sim.replace_world(world).unwrap();
    step_to(&mut sim, 610);
    let said = reports(&sim.take_events());
    assert_eq!(said.len(), 1, "the new enemy, once: {said:?}");
    assert_eq!(
        (said[0].entity, said[0].enemy, said[0].count),
        (red[0], third, 3)
    );
    assert_eq!(said[0].team, Some(team));
    assert!(
        (602..=605).contains(&said[0].tick),
        "the tick after it first saw it: {said:?}"
    );
    // The enemies leave, the search is given up and ten seconds on the contact is lost;
    // when they come back it is a new contact, and every enemy is reported again.
    let blues: Vec<EntityId> = sim
        .world()
        .entities()
        .filter(|e| e.name.starts_with("blue"))
        .map(|e| e.id)
        .collect();
    assert_eq!(blues.len(), 3);
    blues_leave(&mut sim, &blues);
    let quiet = settled(&mut sim, &red);
    assert!(reports(&sim.take_events()).is_empty());
    step_to(&mut sim, quiet + 602);
    let lost = contacts(&sim.take_events());
    assert_eq!(lost.len(), 1, "the contact lost once: {lost:?}");
    assert_eq!(lost[0].0, "contact_lost");
    let back = blues_return(&mut sim);
    step_to(&mut sim, quiet + 610);
    let events = sim.take_events();
    let said = reports(&events);
    assert_eq!(said.len(), 1, "a new contact reports again: {said:?}");
    // As news: the book of what was said went with the lost contact (`again` says nothing).
    assert_eq!(
        (said[0].entity, said[0].enemy, said[0].count, said[0].again),
        (red[0], back[0], 2, None)
    );
    let again = contacts(&events);
    assert_eq!(again.len(), 1, "{again:?}");
    assert_eq!((again[0].0, again[0].1), ("contact", said[0].tick));
    step_to(&mut sim, quiet + 1200);
    assert!(reports(&sim.take_events()).is_empty(), "and no more");
}

#[test]
fn a_report_waits_until_the_enemy_is_noticed() {
    // Known in 2 s in plain view at half the range; at 40 m of 100 m, 1.25 times as fast:
    // noticed (knowledge 0.25) about four seconds after it came in view, and not before.
    let (w, team, red, blue) = meeting(2.0);
    let mut sim = Sim::new(w).unwrap();
    let mut noticed_at = None;
    let mut said_at = Vec::new();
    let mut contact_at = Vec::new();
    for _ in 0..60 {
        sim.step(1);
        for e in sim.take_events() {
            match e.kind {
                EventKind::Report { entity, .. } => said_at.push((e.tick, entity)),
                EventKind::Contact { .. } => contact_at.push(e.tick),
                _ => {}
            }
        }
        let known = sim.ai(red[0]).unwrap().knows(blue[0]);
        if noticed_at.is_none() && known >= REACT_KNOWLEDGE {
            noticed_at = Some(sim.tick());
        }
    }
    let noticed = noticed_at.expect("it notices the enemy within a second");
    assert_eq!(
        said_at,
        vec![(noticed + 1, red[0])],
        "reported the tick after it first noticed the enemy, by the lower id"
    );
    assert_eq!(contact_at, vec![noticed + 1], "the contact, the same tick");
    let _ = team;
}

/// A lone red guard with the numbers at the origin and a blue character 30 m north, with
/// the zones `zones` (name, at, radius).
fn standing_in(zones: &[(&str, [f64; 3], f64)]) -> (Sim, EntityId, EntityId, Vec<EntityId>) {
    let mut w = range();
    let red = soldier(
        &mut w,
        "red 0",
        [0.0, 0.0, 0.0],
        0.0,
        vec![guard("red", 0.0)],
    );
    let blue = soldier(
        &mut w,
        "blue 0",
        [0.0, 0.0, -30.0],
        180.0,
        vec![side("blue"), Component::Health(Health::default())],
    );
    let zones: Vec<EntityId> = zones
        .iter()
        .map(|&(name, at, radius_m)| place(&mut w, name, at, radius_m))
        .collect();
    let sim = Sim::new(w).unwrap();
    (sim, red, blue, zones)
}

#[test]
fn a_report_names_the_smallest_named_zone_the_enemy_stands_in() {
    // A named zone as large as the range, a named yard of 10 m around the enemy, an unnamed
    // ring of 5 m within it (no name: no place) and a named porch of 3 m that holds the
    // enemy's chest too: the smallest named one wins.
    let (mut sim, red, blue, zones) = standing_in(&[
        ("Range", [0.0, 0.0, 0.0], 200.0),
        ("Yard", [0.0, 0.0, -30.0], 10.0),
        ("", [0.0, 0.0, -30.0], 5.0),
        ("Porch", [0.0, 0.0, -29.0], 3.0),
    ]);
    sim.step(3);
    let said = reports(&sim.take_events());
    assert_eq!(said.len(), 1, "{said:?}");
    assert_eq!((said[0].entity, said[0].enemy), (red, blue));
    assert_eq!(said[0].team, None, "a behaviour on its own");
    assert_eq!(said[0].place, Some(zones[3]), "the porch");
    assert!((said[0].bearing_deg - 0.0).abs() < 1e-9, "{:?}", said[0]);
    assert!((said[0].distance_m - 30.0).abs() < 1e-9, "{:?}", said[0]);
    assert_eq!(said[0].count, 1);
    // A zone without a name is no place: in the open.
    let (mut sim, _red, _blue, zones) = standing_in(&[
        ("", [0.0, 0.0, -30.0], 5.0),
        ("Range", [0.0, 0.0, 0.0], 12.0),
    ]);
    assert!(zones.len() == 2);
    sim.step(3);
    let said = reports(&sim.take_events());
    assert_eq!(said.len(), 1, "{said:?}");
    assert_eq!(said[0].place, None);
}

#[test]
fn a_member_that_is_only_told_reports_nothing_and_one_without_the_numbers_never_does() {
    // Red 1 stands 150 m east, out of range of the blue (100 m), facing it: it is told of
    // the enemy after the delay, knows it, and never reports it.
    let (mut w, _team, red, blue) = meeting(0.0);
    let far = w.entity_mut(red[1]).expect("the second member of the team");
    far.position = [150.0, 0.0, 0.0];
    far.rotation_y_deg = 90.0;
    let mut sim = Sim::new(w).unwrap();
    step_to(&mut sim, 600);
    let said = reports(&sim.take_events());
    assert_eq!(said.len(), 1, "only the one that sees it: {said:?}");
    assert_eq!((said[0].entity, said[0].enemy), (red[0], blue[0]));
    let told = sim
        .ai(red[1])
        .unwrap()
        .knowledge
        .get(&blue[0])
        .cloned()
        .unwrap();
    assert_eq!(told.from, Some(red[0]), "told by the one that sees it");
    assert!(!told.seen, "and it does not see the enemy itself");
    // Without the numbers a behaviour knows an enemy only while it sees one: no report.
    let mut w = range();
    let red = soldier(
        &mut w,
        "red 0",
        [0.0, 0.0, 0.0],
        0.0,
        vec![Component::Behaviour(Behaviour {
            mode: BehaviourMode::Guard,
            team: "red".into(),
            reaction_s: 0.0,
            search_s: 0.0,
            view_range_m: 100.0,
            engage_range_m: 200.0,
            ..Behaviour::default()
        })],
    );
    let _blue = soldier(
        &mut w,
        "blue 0",
        [0.0, 0.0, -30.0],
        180.0,
        vec![side("blue"), Component::Health(Health::default())],
    );
    let mut sim = Sim::new(w).unwrap();
    step_to(&mut sim, 120);
    assert_ne!(
        sim.brain(red).unwrap().state,
        BrainState::Guard,
        "it reacts"
    );
    let events = sim.take_events();
    assert_eq!(contacts(&events).len(), 1, "the contact is said");
    assert!(reports(&events).is_empty(), "and nothing is reported");
}

/// Puts `entity` of the running world at `at`, between two ticks.
fn move_to(sim: &mut Sim, entity: EntityId, at: [f64; 3]) {
    let mut world = sim.world().clone();
    let Some(e) = world.entity_mut(entity) else {
        panic!("no entity {entity}");
    };
    e.position = at;
    sim.replace_world(world).unwrap();
}

/// Sets the health of `entity` of the running world to `current`, between two ticks.
fn hurt(sim: &mut Sim, entity: EntityId, current: f64) {
    let mut world = sim.world().clone();
    let Some(e) = world.entity_mut(entity) else {
        panic!("no entity {entity}");
    };
    let Component::Health(h) = e
        .components
        .iter_mut()
        .find(|c| matches!(c, Component::Health(_)))
        .unwrap()
    else {
        panic!("no health on {entity}");
    };
    h.current = current;
    sim.replace_world(world).unwrap();
}

/// Steps one tick at a time until the member `who` sees `enemy` within a centimetre of `at`
/// (its knowledge of it says so), giving the tick it first did and the reports said meanwhile;
/// at most 120 ticks.
fn step_until_seen_at(
    sim: &mut Sim,
    who: EntityId,
    enemy: EntityId,
    at: [f64; 3],
) -> (u64, Vec<Said>) {
    let mut said = Vec::new();
    for _ in 0..120 {
        sim.step(1);
        said.extend(reports(&sim.take_events()));
        let seen_there = sim
            .ai(who)
            .and_then(|a| a.knowledge.get(&enemy))
            .is_some_and(|k| k.seen && near(k.last_known, at));
        if seen_there {
            return (sim.tick(), said);
        }
    }
    panic!("entity {who} never saw {enemy} at {at:?}");
}

/// A lone red guard with the numbers at the origin, facing north, that sees `view_range_m`,
/// and a blue character 30 m north: it uses the engine's defaults for its reports (50 m, 5 s,
/// down on).
fn lone(view_range_m: f64) -> (Sim, EntityId, EntityId) {
    let blue_at = [0.0, 0.0, -30.0];
    let mut w = range();
    let red = soldier(
        &mut w,
        "red 0",
        [0.0, 0.0, 0.0],
        // Facing the enemy: north, where it stands.
        0.0,
        vec![Component::Behaviour(Behaviour {
            mode: BehaviourMode::Guard,
            team: "red".into(),
            reaction_s: 0.0,
            search_s: 0.0,
            view_range_m,
            engage_range_m: 300.0,
            spot_time_s: 0.0,
            precision: 0.5,
            ..Behaviour::default()
        })],
    );
    let blue = soldier(
        &mut w,
        "blue 0",
        blue_at,
        180.0,
        vec![side("blue"), Component::Health(Health::default())],
    );
    (Sim::new(w).unwrap(), red, blue)
}

#[test]
fn a_report_is_said_again_when_the_enemy_moved_farther_than_the_team_says() {
    // The team says a move of 20 m; the clock is the default, 5 s.
    let (w, team, red, blue) = meeting_by(0.0, |t| Team {
        report_moved_m: 20.0,
        ..t
    });
    let mut sim = Sim::new(w).unwrap();
    step_to(&mut sim, 3);
    let said = reports(&sim.take_events());
    assert_eq!(said.len(), 1, "{said:?}");
    let first = said[0];
    assert_eq!(
        (first.tick, first.enemy, first.count, first.again),
        (2, blue[0], 2, None)
    );
    // Ten seconds with the same enemies where they were: nothing more.
    step_to(&mut sim, 600);
    assert!(reports(&sim.take_events()).is_empty(), "nothing moved");
    // The enemy wanders 15 m: under the team's 20 m, nothing is said for ten seconds.
    move_to(&mut sim, blue[0], [4.0, 0.0, -55.0]);
    let (_seen, said) = step_until_seen_at(&mut sim, red[0], blue[0], [4.0, 0.0, -55.0]);
    assert!(said.is_empty(), "{said:?}");
    step_to(&mut sim, 1200);
    assert!(
        reports(&sim.take_events()).is_empty(),
        "15 m is not far enough"
    );
    // From 15 m on it moves 6 m more: 21 m from where it was reported, in view: said again,
    // the tick after the guard first sees it there, as a move, with where it is now, the
    // bearing and the distance from the reporter, how many it sees and no place.
    let far = [4.0, 0.0, -61.0];
    move_to(&mut sim, blue[0], far);
    let (seen, said) = step_until_seen_at(&mut sim, red[0], blue[0], far);
    step_to(&mut sim, seen + 2);
    let said = said
        .into_iter()
        .chain(reports(&sim.take_events()))
        .collect::<Vec<_>>();
    assert_eq!(said.len(), 1, "said again once: {said:?}");
    let r = said[0];
    assert_eq!(
        (r.tick, r.team, r.entity, r.enemy),
        (seen + 1, Some(team), red[0], blue[0])
    );
    assert_eq!(r.again, Some(Again::Moved));
    assert!(near(r.position, far), "where it is now: {:?}", r.position);
    let bearing = (4.0f64).patan2(61.0) * 180.0 / PI;
    assert!((r.bearing_deg - bearing).abs() < 1e-9, "{r:?}");
    assert!(
        (r.distance_m - (16.0 + 61.0 * 61.0f64).sqrt()).abs() < 1e-9,
        "{r:?}"
    );
    assert_eq!((r.count, r.place), (2, None));
    // It stays there: nothing more.
    step_to(&mut sim, seen + 600);
    assert!(
        reports(&sim.take_events()).is_empty(),
        "said once for that place"
    );
    // A move is measured from where the enemy was reported last, never from the first place:
    // 20 m west of the first place is 27 m from the second one, so it is news; it comes at
    // least `report_every_s` after the report before it (the clock was long due here).
    let west = [-15.0, 0.0, -40.0];
    move_to(&mut sim, blue[0], west);
    let (seen, said) = step_until_seen_at(&mut sim, red[0], blue[0], west);
    step_to(&mut sim, seen + 2);
    let said = said
        .into_iter()
        .chain(reports(&sim.take_events()))
        .collect::<Vec<_>>();
    assert_eq!(
        said.len(),
        1,
        "a move from the last place reported: {said:?}"
    );
    assert_eq!(said[0].tick, seen + 1, "{said:?}");
    assert_eq!(
        (said[0].again, said[0].enemy),
        (Some(Again::Moved), blue[0])
    );
    assert!(near(said[0].position, west));
    // Once more from there to the first place: 19 m, under the 20 m; nothing.
    move_to(&mut sim, blue[0], [4.0, 0.0, -42.0]);
    let (_seen, said) = step_until_seen_at(&mut sim, red[0], blue[0], [4.0, 0.0, -42.0]);
    assert!(said.is_empty(), "{said:?}");
    step_to(&mut sim, 3600);
    assert!(
        reports(&sim.take_events()).is_empty(),
        "19 m from the last place reported"
    );
}

#[test]
fn a_repeat_waits_for_the_team_s_report_every_s_and_news_does_not_wait() {
    // The team says a move of 20 m and a report at most every 2 s.
    let (w, _team, red, blue) = meeting_by(0.0, |t| Team {
        report_moved_m: 20.0,
        report_every_s: 2.0,
        ..t
    });
    let mut sim = Sim::new(w).unwrap();
    step_to(&mut sim, 600);
    let _ = reports(&sim.take_events());
    // Both enemies move 21 m. The first is reported the tick after it is seen there.
    let a = [4.0, 0.0, -61.0];
    let b = [8.0, 0.0, -61.0];
    move_to(&mut sim, blue[0], a);
    let (seen, said) = step_until_seen_at(&mut sim, red[0], blue[0], a);
    step_to(&mut sim, seen + 2);
    let said = said
        .into_iter()
        .chain(reports(&sim.take_events()))
        .collect::<Vec<_>>();
    assert_eq!(said.len(), 1, "{said:?}");
    let first = said[0];
    assert_eq!(
        (first.tick, first.enemy, first.again),
        (seen + 1, blue[0], Some(Again::Moved))
    );
    // The second moves three ticks later: said once the two seconds are up, not before.
    move_to(&mut sim, blue[1], b);
    let (seen_b, mut said) = step_until_seen_at(&mut sim, red[0], blue[1], b);
    assert!(said.is_empty(), "not at once: {said:?}");
    assert!(
        seen_b < first.tick + 120,
        "the enemy was seen there long before the clock"
    );
    step_to(&mut sim, first.tick + 118);
    assert!(
        reports(&sim.take_events()).is_empty(),
        "not before the two seconds"
    );
    step_to(&mut sim, first.tick + 125);
    said.extend(reports(&sim.take_events()));
    assert_eq!(said.len(), 1, "once the two seconds are up: {said:?}");
    let second = said[0];
    assert_eq!(
        (second.enemy, second.again, second.entity),
        (blue[1], Some(Again::Moved), red[0])
    );
    assert!(
        (second.tick - first.tick) < 124 && (second.tick - first.tick) >= 120,
        "two seconds after the report before: {} then {}",
        first.tick,
        second.tick
    );
    // A third move right after waits for the clock again; a new enemy does not: it is said
    // at once, and what moved is said two seconds after that.
    let c = [4.0, 0.0, -82.0];
    move_to(&mut sim, blue[0], c);
    let (seen_c, mut said) = step_until_seen_at(&mut sim, red[0], blue[0], c);
    assert!(seen_c < second.tick + 120, "seen long before the clock");
    let mut world = sim.world().clone();
    let third = world
        .add_entity(EntityDraft {
            name: "blue 2".into(),
            position: [2.0, 0.0, -30.0],
            rotation_y_deg: 180.0,
            components: vec![
                Component::Character(Character::default()),
                Component::Health(Health::default()),
                side("blue"),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    sim.replace_world(world).unwrap();
    step_to(&mut sim, seen_c + 6);
    said.extend(reports(&sim.take_events()));
    assert_eq!(said.len(), 1, "the new enemy, at once: {said:?}");
    let news = said[0];
    assert_eq!((news.enemy, news.again, news.count), (third, None, 3));
    assert!(news.tick <= seen_c + 5, "{news:?}");
    step_to(&mut sim, news.tick + 118);
    assert!(
        reports(&sim.take_events()).is_empty(),
        "the move waits for the clock"
    );
    step_to(&mut sim, news.tick + 125);
    let said = reports(&sim.take_events());
    assert_eq!(said.len(), 1, "then the move: {said:?}");
    assert_eq!(
        (said[0].enemy, said[0].again),
        (blue[0], Some(Again::Moved))
    );
    assert!(near(said[0].position, c));
}

#[test]
fn a_count_of_enemies_seen_that_changed_is_said_once_the_clock_is_up_if_it_still_holds() {
    let (w, _team, red, blue) = meeting(0.0);
    let mut sim = Sim::new(w).unwrap();
    step_to(&mut sim, 600);
    let _ = reports(&sim.take_events());
    // A third enemy comes into view: news, said at once, counting three.
    let mut world = sim.world().clone();
    let third = world
        .add_entity(EntityDraft {
            name: "blue 2".into(),
            position: [2.0, 0.0, -30.0],
            rotation_y_deg: 180.0,
            components: vec![
                Component::Character(Character::default()),
                Component::Health(Health::default()),
                side("blue"),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    sim.replace_world(world).unwrap();
    step_to(&mut sim, 610);
    let said = reports(&sim.take_events());
    assert_eq!(said.len(), 1, "{said:?}");
    assert_eq!(
        (said[0].enemy, said[0].again, said[0].count),
        (third, None, 3)
    );
    let news = said[0].tick;
    // One of the three leaves the world: the count is 2 again, said once, five seconds after
    // the report before, about an enemy the reporter sees now, with how many it sees.
    let mut world = sim.world().clone();
    world.remove_entity(blue[1]);
    sim.replace_world(world).unwrap();
    step_to(&mut sim, news + 298);
    assert!(
        reports(&sim.take_events()).is_empty(),
        "not before five seconds"
    );
    step_to(&mut sim, news + 305);
    let said = reports(&sim.take_events());
    assert_eq!(said.len(), 1, "{said:?}");
    let r = said[0];
    assert_eq!(
        (r.again, r.count, r.entity),
        (Some(Again::Count), 2, red[0])
    );
    assert!(
        r.enemy == blue[0] || r.enemy == third,
        "one it sees now: {r:?}"
    );
    assert!(
        (r.tick - news) < 305 && (r.tick - news) >= 299,
        "{} then {}",
        news,
        r.tick
    );
    let count_said = r.tick;
    step_to(&mut sim, count_said + 100);
    assert!(reports(&sim.take_events()).is_empty(), "said once");
    // A count that changes and changes back before the clock is up says nothing: the third
    // enemy steps out of view for a second and a half and comes back to its place.
    let home = sim.world().entity(third).unwrap().position;
    move_to(&mut sim, third, [150.0, 0.0, 0.0]);
    step_to(&mut sim, count_said + 200);
    assert!(reports(&sim.take_events()).is_empty());
    move_to(&mut sim, third, home);
    step_to(&mut sim, count_said + 800);
    assert!(
        reports(&sim.take_events()).is_empty(),
        "2, 1 and back to 2: nothing to say"
    );
}

#[test]
fn two_members_with_a_different_view_do_not_answer_each_other_for_ever() {
    // Red 0 sees 100 m and so all three blues; red 1 sees 35 m and so the one at 20 m. The
    // first report is red 0's, of three; red 1 never has news. Five seconds on red 1 says it
    // sees one (the team's last report said three), once: then each is judged against what it
    // said itself, and the two counts do not alternate for ever.
    let mut w = range();
    let mut red = [EntityId(0); 2];
    for (i, (at, view)) in [[0.0, 0.0, 0.0], [4.0, 0.0, 0.0]]
        .into_iter()
        .zip([100.0, 35.0])
        .enumerate()
    {
        let Component::Behaviour(mut b) = guard("red", 0.0) else {
            panic!("a behaviour");
        };
        b.view_range_m = view;
        red[i] = soldier(
            &mut w,
            &format!("red {i}"),
            at,
            0.0,
            vec![Component::Behaviour(b)],
        );
    }
    let mut blue = [EntityId(0); 3];
    for (i, at) in [[2.0, 0.0, -20.0], [4.0, 0.0, -40.0], [8.0, 0.0, -40.0]]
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
    squad_by(&mut w, "red", red.to_vec(), |t| t);
    let mut sim = Sim::new(w).unwrap();
    step_to(&mut sim, 5);
    let news = reports(&sim.take_events());
    assert_eq!(news.len(), 1, "{news:?}");
    assert_eq!((news[0].entity, news[0].count), (red[0], 3));
    step_to(&mut sim, 400);
    let said = reports(&sim.take_events());
    assert_eq!(said.len(), 1, "{said:?}");
    assert_eq!(
        (said[0].entity, said[0].count, said[0].again),
        (red[1], 1, Some(Again::Count))
    );
    assert!(blue.contains(&said[0].enemy), "{said:?}");
    step_to(&mut sim, 400 + 60 * 60);
    assert!(
        reports(&sim.take_events()).is_empty(),
        "each against its own last count: no seesaw"
    );
}

#[test]
fn a_member_reports_that_a_reported_enemy_went_down_once_unless_the_team_says_not_to() {
    let (w, team, red, blue) = meeting(0.0);
    let mut sim = Sim::new(w).unwrap();
    step_to(&mut sim, 600);
    let _ = reports(&sim.take_events());
    // The enemy nearest the reporter goes down where it stood: said once, the tick after, by
    // the first member by id that saw it, naming the enemy, where it lies and how many it
    // sees now; nothing more about it.
    hurt(&mut sim, blue[0], 0.0);
    step_to(&mut sim, 605);
    let said = reports(&sim.take_events());
    assert_eq!(said.len(), 1, "{said:?}");
    let r = said[0];
    assert_eq!(
        (r.tick, r.team, r.entity, r.enemy, r.again, r.count),
        (601, Some(team), red[0], blue[0], Some(Again::Down), 1)
    );
    let lying = sim.world().entity(blue[0]).unwrap().position;
    assert!(near(r.position, lying), "{:?} vs {lying:?}", r.position);
    assert!((r.distance_m - 40.2).abs() < 0.1, "{r:?}");
    step_to(&mut sim, r.tick + 600);
    assert!(
        reports(&sim.take_events()).is_empty(),
        "once, and the count was said with it"
    );
    // The same with the team's `report_down` off: nothing names the enemy that went down; the
    // count, which changed, is said as a count.
    let (w, _team, red, blue) = meeting_by(0.0, |t| Team {
        report_down: false,
        ..t
    });
    let mut sim = Sim::new(w).unwrap();
    step_to(&mut sim, 600);
    let _ = reports(&sim.take_events());
    hurt(&mut sim, blue[0], 0.0);
    step_to(&mut sim, 610);
    let said = reports(&sim.take_events());
    assert_eq!(said.len(), 1, "{said:?}");
    assert_eq!(
        (said[0].again, said[0].count, said[0].entity),
        (Some(Again::Count), 1, red[0])
    );
    assert_ne!(
        said[0].enemy, blue[0],
        "the one that went down is not named: {said:?}"
    );
}

#[test]
fn a_behaviour_on_its_own_reports_a_move_by_the_defaults() {
    // A guard that sees 300 m, 30 m from a blue: the first report says one at 30 m.
    let (mut sim, red, blue) = lone(300.0);
    step_to(&mut sim, 3);
    let said = reports(&sim.take_events());
    assert_eq!((said.len(), said[0].enemy, said[0].count), (1, blue, 1));
    assert_eq!(said[0].team, None);
    step_to(&mut sim, 600);
    assert!(reports(&sim.take_events()).is_empty());
    // 47 m from where it was reported: under the default 50 m, nothing.
    let wander = [28.0, 0.0, -68.0];
    assert!(flat(wander, [0.0, 0.0, -30.0]) < 50.0);
    move_to(&mut sim, blue, wander);
    let (_seen, said) = step_until_seen_at(&mut sim, red, blue, wander);
    assert!(said.is_empty(), "{said:?}");
    step_to(&mut sim, 1200);
    assert!(
        reports(&sim.take_events()).is_empty(),
        "47 m is not far enough"
    );
    // 57 m from where it was reported (still the first place: nothing was said since), though
    // only 10 m from where it wandered: said again, as a move, by the defaults; and five
    // seconds at least before anything more.
    let far = [34.0, 0.0, -76.0];
    assert!(flat(far, [0.0, 0.0, -30.0]) > 50.0 && flat(far, wander) < 50.0);
    move_to(&mut sim, blue, far);
    let (seen, said) = step_until_seen_at(&mut sim, red, blue, far);
    step_to(&mut sim, seen + 2);
    let said = said
        .into_iter()
        .chain(reports(&sim.take_events()))
        .collect::<Vec<_>>();
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(
        (seen + 1..=seen + 2).contains(&said[0].tick),
        "{} not the tick after it was seen, {seen}",
        said[0].tick
    );
    assert_eq!(
        (said[0].enemy, said[0].again, said[0].team),
        (blue, Some(Again::Moved), None)
    );
    assert!((said[0].distance_m - flat(far, [0.0, 0.0, 0.0])).abs() < 1e-9);
    // It moves again at once: said only after the default five seconds.
    let again = [-10.0, 0.0, -110.0];
    assert!(
        flat(again, far) > 50.0,
        "farther than 50 m from the last report"
    );
    move_to(&mut sim, blue, again);
    let (seen, mut said) = step_until_seen_at(&mut sim, red, blue, again);
    step_to(&mut sim, seen + 290);
    said.extend(reports(&sim.take_events()));
    assert!(said.is_empty(), "not before five seconds: {said:?}");
    step_to(&mut sim, seen + 310);
    let said = reports(&sim.take_events());
    assert_eq!(said.len(), 1, "{said:?}");
    assert_eq!((said[0].enemy, said[0].again), (blue, Some(Again::Moved)));
}
