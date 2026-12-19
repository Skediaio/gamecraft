//! How the sides stand to each other decides who fights whom (`gamecraft_world::sides`): two
//! guards whose sides are friends stand at their posts; made enemies while the world runs, each
//! reacts from the next tick; made neutral, neither fights; made friends again, what they knew
//! of each other is gone at once.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_sim::{BrainState, Sim};
use gamecraft_world::{
    Behaviour, BehaviourMode, Character, Component, EntityDraft, EntityId, Health, Launcher,
    Relation, Terrain, TerrainSource, World,
};

/// A guard of `team` at `[x, z]` facing `yaw_deg`, a launcher with no spread and no damage,
/// that knows its enemies gradually when `spot_time_s` is above 0.
fn guard(team: &str, at: [f64; 2], yaw_deg: f64, spot_time_s: f64) -> EntityDraft {
    EntityDraft {
        name: team.into(),
        position: [at[0], 0.0, at[1]],
        rotation_y_deg: yaw_deg,
        components: vec![
            Component::Character(Character::default()),
            // Nothing a hit takes: they fight as long as the test needs them to.
            Component::Health(Health {
                armor: 1.0e9,
                ..Health::default()
            }),
            Component::Launcher(Launcher {
                muzzle_velocity_mps: 800.0,
                dispersion_mrad: 0.0,
                rate_s: 1.0,
                magazine: 5,
                reload_s: 2.0,
                damage_per_joule: 0.0,
                muzzle_height_m: 1.5,
                ..Launcher::default()
            }),
            Component::Behaviour(Behaviour {
                mode: BehaviourMode::Guard,
                team: team.into(),
                reaction_s: 0.5,
                spot_time_s,
                ..Behaviour::default()
            }),
        ],
        ..EntityDraft::default()
    }
}

/// A flat field at noon with a blue guard at [0, 10] facing north and a green one at [0, -10]
/// facing south, 20 m apart in each other's view; how their sides stand is `relation`.
fn field(relation: Relation, spot_time_s: f64) -> World {
    let mut world = World::new("field", 3);
    world.terrain = Some(Terrain {
        size_m: 256.0,
        cell_m: 4.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    world.environment.time_of_day_h = 12.0;
    world.sides.set("blue", "green", relation);
    let blue = world
        .add_entity(guard("blue", [0.0, 10.0], 0.0, spot_time_s))
        .unwrap();
    let green = world
        .add_entity(guard("green", [0.0, -10.0], 180.0, spot_time_s))
        .unwrap();
    assert!(blue < green);
    world
}

/// The world of `sim` with blue and green standing as `relation`.
fn standing(sim: &Sim, relation: Relation) -> World {
    let mut world = sim.world().clone();
    world.sides.set("blue", "green", relation);
    world
}

fn fighting(state: &BrainState) -> bool {
    matches!(state, BrainState::Alert { .. } | BrainState::Engage { .. })
}

/// The state of the character `id`, as a word.
fn state(sim: &Sim, id: EntityId) -> String {
    sim.brain(id).unwrap().state.name().to_string()
}

/// How many shots wait for the host.
fn shots(sim: &mut Sim) -> usize {
    sim.shots_pending().count()
}

#[test]
fn two_sides_made_enemies_while_the_world_runs_react_from_the_next_tick() {
    let mut sim = Sim::new(field(Relation::Friend, 0.0)).unwrap();
    let (blue, green) = (EntityId(1), EntityId(2));
    sim.step(120);
    assert_eq!(state(&sim, blue), "guard", "friends: nobody reacts");
    assert_eq!(state(&sim, green), "guard");
    assert_eq!(shots(&mut sim), 0, "friends: nobody fires");
    // Enemies: each sees the other from the next tick and turns to it, then engages.
    sim.replace_world(standing(&sim, Relation::Enemy)).unwrap();
    sim.step(1);
    assert_eq!(state(&sim, blue), "alert");
    assert_eq!(state(&sim, green), "alert");
    assert!(matches!(
        sim.brain(blue).unwrap().state,
        BrainState::Alert { target, .. } if target == green
    ));
    sim.step(60);
    assert_eq!(state(&sim, blue), "engage");
    assert_eq!(state(&sim, green), "engage");
    let fired = shots(&mut sim);
    assert!(fired > 0, "both fire: {fired} shots wait");
    // Neutral: neither fires any more; each searches where the other was, as after any lost
    // enemy, and returns to its post.
    sim.replace_world(standing(&sim, Relation::Neutral))
        .unwrap();
    sim.step(1);
    assert!(!fighting(&sim.brain(blue).unwrap().state));
    assert_eq!(state(&sim, blue), "search");
    sim.step(60 * 45);
    assert_eq!(shots(&mut sim), fired, "no shot at a neutral");
    assert_eq!(state(&sim, blue), "guard");
    assert_eq!(state(&sim, green), "guard");
}

#[test]
fn a_neutral_side_is_not_fought_and_a_friends_side_is_not_either() {
    for relation in [Relation::Neutral, Relation::Friend] {
        let mut sim = Sim::new(field(relation, 0.0)).unwrap();
        sim.step(60 * 10);
        assert_eq!(state(&sim, EntityId(1)), "guard", "{relation}");
        assert_eq!(state(&sim, EntityId(2)), "guard", "{relation}");
        assert_eq!(shots(&mut sim), 0, "{relation}");
    }
}

#[test]
fn what_a_behaviour_knew_of_a_side_it_no_longer_fights_is_gone_at_once() {
    let mut sim = Sim::new(field(Relation::Friend, 0.2)).unwrap();
    let (blue, green) = (EntityId(1), EntityId(2));
    sim.step(60);
    assert!(
        sim.brain(blue)
            .unwrap()
            .ai
            .as_ref()
            .unwrap()
            .knowledge
            .is_empty()
    );
    // Enemies: each knows the other and fights.
    sim.replace_world(standing(&sim, Relation::Enemy)).unwrap();
    sim.step(60 * 3);
    let ai = sim.brain(blue).unwrap().ai.as_ref().unwrap();
    assert!(ai.knowledge.get(&green).is_some_and(|k| k.knowledge > 0.9));
    assert_eq!(state(&sim, blue), "engage");
    // Friends again: from the next tick the other is nobody it knows, and nothing it aims at.
    sim.replace_world(standing(&sim, Relation::Friend)).unwrap();
    sim.step(1);
    let brain = sim.brain(blue).unwrap();
    let ai = brain.ai.as_ref().unwrap();
    assert!(ai.knowledge.is_empty(), "{ai:?}");
    assert_eq!(ai.aim_target, None);
    assert!(!fighting(&brain.state));
    assert_eq!(ai.best_known(), 0.0);
    // It calms: a minute without contact it is no longer in combat.
    sim.step(60 * 60);
    let ai = sim.brain(blue).unwrap().ai.as_ref().unwrap();
    assert_ne!(ai.alertness.name(), "combat", "{ai:?}");
}

#[test]
fn a_world_that_says_nothing_keeps_the_rule_every_world_had() {
    // Two sides are enemies, a side is its own friend, and no side is nobody's.
    let world = World::new("w", 1);
    assert_eq!(world.relation("blue", "green"), Relation::Enemy);
    assert_eq!(world.relation("blue", "blue"), Relation::Friend);
    let mut sim = Sim::new(field(Relation::Enemy, 0.0)).unwrap();
    sim.step(60 * 2);
    assert_eq!(state(&sim, EntityId(1)), "engage");
    assert_eq!(state(&sim, EntityId(2)), "engage");
}
