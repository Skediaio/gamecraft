//! What was seen, in words (`docs/design/ai.md`, *Teams*, *Reporting what was seen*): the
//! tick a member of a team, or a behaviour on its own, first sees an enemy it has noticed
//! that nobody of its team reported in this contact, it says once what it sees as a `report`
//! event: who, which enemy and where it sees it, how many it sees, the bearing and the
//! distance, and the named zone the enemy stands in. Each enemy is reported once a contact; a
//! lost contact arms the reports again; a member that is only told reports nothing.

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
use gamecraft_sim::{BrainState, Event, EventKind, Sim};
use gamecraft_world::{
    Behaviour, BehaviourMode, Character, Component, EntityDraft, EntityId, Health, Tags, Team,
    Terrain, TerrainSource, World, Zone, ZoneShape,
};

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

/// A team entity named `name` for `members`.
fn squad(w: &mut World, name: &str, members: Vec<EntityId>) -> EntityId {
    w.add_entity(EntityDraft {
        name: name.into(),
        position: [0.0; 3],
        components: vec![Component::Team(Team::of(members))],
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

/// Two red guards with the numbers at the origin and 4 m east, facing north, in a team, and
/// two blue characters 40 m north that carry nothing: in view from the first tick.
fn meeting(spot_time_s: f64) -> (World, EntityId, [EntityId; 2], [EntityId; 2]) {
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
    let team = squad(&mut w, "red", red.to_vec());
    (w, team, red, blue)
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
    assert_eq!(
        (said[0].entity, said[0].enemy, said[0].count),
        (red[0], back[0], 2)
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
