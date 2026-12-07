//! A behaviour decides with a state machine that is data (`docs/design/state-machines.md`,
//! *A behaviour's graph*): the engine's own graph is a valid machine the simulation feeds
//! completely; a pack's graph decides the behaviour that names it and its run is in the state
//! hash; the same graph under another name decides the same; a graph that is not there, or
//! that a behaviour cannot decide with, is refused in a sentence and the engine's own runs; a
//! behaviour put on another graph keeps doing what it did; a fed parameter of the wrong kind
//! is said once; and a search is never given up on the tick it begins.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::sync::Arc;

use crate::common;

use common::pos;

use serde_json::{Value as Json, json};

use gamecraft_sim::behaviour::{
    self, FED_FLAGS, FED_NUMBERS, builtin_graph, builtin_graph_text, check_graph,
};
use gamecraft_sim::{BrainState, DT, Sim};
use gamecraft_world::statemachine::{Instance, Kind, Machine, Params, Value};
use gamecraft_world::{
    Behaviour, BehaviourMode, Character, Component, EntityDraft, EntityId, Health, Launcher, Tags,
    Terrain, TerrainSource, World,
};

/// A flat range of 1 km in daylight, without wind.
fn range() -> World {
    let mut w = World::new("behaviour-graph", 11);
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

/// A rifle without spread that fires a round a second.
fn rifle() -> Launcher {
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

/// A character with a health of 100 at `at`, facing north, with `extra` components: its
/// sight line in a rest, like the rifle is without spread.
fn soldier(w: &mut World, name: &str, at: [f64; 3], extra: Vec<Component>) -> EntityId {
    let mut components = vec![
        Component::Character(crate::common::at_rest(Character::default())),
        Component::Health(Health::default()),
    ];
    components.extend(extra);
    w.add_entity(EntityDraft {
        name: name.into(),
        position: at,
        components,
        ..EntityDraft::default()
    })
    .unwrap()
}

fn team(name: &str) -> Component {
    Component::Tags(Tags {
        tags: vec![format!("team:{name}")],
    })
}

/// A red guard at the origin facing north, with `behaviour` and a rifle, and a blue character
/// 150 m to the north: still, unarmed, in plain view.
fn post(behaviour: Behaviour) -> (World, EntityId, EntityId) {
    let mut w = range();
    let guard = soldier(
        &mut w,
        "guard",
        [0.0, 0.0, 0.0],
        vec![
            Component::Launcher(rifle()),
            Component::Behaviour(Behaviour {
                mode: BehaviourMode::Guard,
                team: "red".into(),
                view_range_m: 300.0,
                ..behaviour
            }),
        ],
    );
    let blue = soldier(&mut w, "blue", [0.0, 0.0, -150.0], vec![team("blue")]);
    (w, guard, blue)
}

/// The state of the guard's brain.
fn state(sim: &Sim, guard: EntityId) -> BrainState {
    sim.brain(guard).unwrap().state
}

/// Whether the guard fired since the events were last taken.
fn fired(sim: &mut Sim, guard: EntityId) -> bool {
    sim.take_fired()
        .iter()
        .any(|s| s.entity == guard && s.fired.fires())
}

/// The built-in graph as JSON, to change and hand over under another name.
fn builtin_json() -> Json {
    serde_json::from_str(builtin_graph_text()).unwrap()
}

/// `json` as a machine with the id `id`, handed over as a pack's graph.
fn machine(json: Json, id: &str) -> Arc<Machine> {
    let mut json = json;
    json["id"] = json!(id);
    Arc::new(Machine::from_value(&json, "test graph").unwrap())
}

#[test]
fn the_builtin_graph_is_a_valid_machine_the_simulation_feeds_completely() {
    // The file beside the code parses: what runs is it, never the machine without transitions
    // that stands in for a broken file.
    let m = builtin_graph();
    let parsed = Machine::parse(builtin_graph_text(), "behaviour.graph.json").unwrap();
    assert_eq!(*m, parsed);
    assert_eq!(m.id, behaviour::GRAPH_ID);
    check_graph(&m).unwrap();
    // Every state names a doing the engine has.
    for s in &m.states {
        assert!(
            behaviour::Doing::parse(s.clip.as_deref().unwrap()).is_some(),
            "{}",
            s.id
        );
    }
    // Every parameter is one the simulation feeds, of the kind it feeds it in: a name the
    // feed and the file spell differently would be fed to nothing, silently.
    assert_eq!(m.parameters.len(), FED_FLAGS.len() + FED_NUMBERS.len());
    for name in FED_FLAGS {
        let p = m
            .parameter(name)
            .unwrap_or_else(|| panic!("no parameter `{name}`"));
        assert_eq!(p.kind, Kind::Bool, "`{name}`");
    }
    for name in FED_NUMBERS {
        let p = m
            .parameter(name)
            .unwrap_or_else(|| panic!("no parameter `{name}`"));
        assert_eq!(p.kind, Kind::Number, "`{name}`");
    }
    // A search is never given up on the tick it begins: the only state with a least time.
    let least: Vec<&str> = m
        .states
        .iter()
        .filter(|s| matches!(s.min_time_s, gamecraft_world::statemachine::MinTime::Tick))
        .map(|s| s.id.as_str())
        .collect();
    assert_eq!(least, ["search"]);
}

#[test]
fn a_search_is_never_given_up_on_the_tick_it_begins() {
    // The alert that loses its enemy goes to the search in one step and stays there that
    // step, however little there is left to search and however home it is; the step after,
    // with the same fed values, it returns.
    let m = builtin_graph();
    let state_of = |id: &str| m.state(id).unwrap().0;
    let mut run = Instance::in_state(state_of("alert"));
    let mut p = Params::defaults(&m);
    for name in ["enemy", "heard", "follows", "overwatch"] {
        p.set_flag(&m, name, false);
    }
    p.set_flag(&m, "at_home", true);
    p.set_number(&m, "search_left_s", 0.0);
    p.set_number(&m, "mode", 2.0);
    let _ = run.step(&m, &(), &p, DT);
    run.collapse();
    assert_eq!(run.current(), Some(state_of("search")), "begun this step");
    // Home already (it searches where it stands): the step after, the search is over and
    // the return is done in the same step.
    let _ = run.step(&m, &(), &p, DT);
    run.collapse();
    assert_eq!(run.current(), Some(state_of("guard")));
    // Away from home, the return takes its own ticks.
    let mut away = Instance::in_state(state_of("alert"));
    p.set_flag(&m, "at_home", false);
    let _ = away.step(&m, &(), &p, DT);
    away.collapse();
    assert_eq!(away.current(), Some(state_of("search")));
    let _ = away.step(&m, &(), &p, DT);
    away.collapse();
    assert_eq!(away.current(), Some(state_of("return")));
    p.set_flag(&m, "at_home", true);
    let _ = away.step(&m, &(), &p, DT);
    away.collapse();
    assert_eq!(away.current(), Some(state_of("guard")), "home, and a guard");
}

/// A sentry that holds its post whatever it sees: one state, held while an enemy is noticed.
fn sentry() -> Arc<Machine> {
    machine(
        json!({
            "gamecraft_graph": 1,
            "id": "sentry",
            "name": "Sentry",
            "start": "guard",
            "parameters": [{"name": "enemy", "kind": "bool"}],
            "states": [{"id": "guard", "clip": "guard"}],
            "transitions": [{
                "from": "guard", "to": "guard",
                "when": [{"param": "enemy", "op": "==", "value": true}]
            }]
        }),
        "sentry",
    )
}

#[test]
fn a_pack_graph_decides_the_behaviour_that_names_it_and_its_run_is_hashed() {
    let (w, guard, blue) = post(Behaviour {
        reaction_s: 0.0,
        graph: "sentry".into(),
        ..Behaviour::default()
    });
    let mut sim = Sim::new(w).unwrap();
    sim.set_behaviour_graphs(vec![("sentry".into(), sentry())])
        .unwrap();
    sim.step(2);
    assert_eq!(state(&sim, guard), BrainState::Guard, "it holds its post");
    assert!(!fired(&mut sim, guard));
    let run = sim.behaviour_graph(guard).unwrap();
    assert_eq!(run.machine.id, "sentry");
    assert!(!run.own);
    assert!(run.refused.is_none());
    assert_eq!(run.instance.current(), Some(0));
    assert_eq!(
        run.fed.get(&run.machine, "enemy"),
        Some(Value::Bool(true)),
        "fed what it sees"
    );

    // The engine's own: known at first sight.
    let (w, own_guard, _) = post(Behaviour {
        reaction_s: 0.0,
        ..Behaviour::default()
    });
    let mut own = Sim::new(w).unwrap();
    own.step(2);
    assert_eq!(state(&own, own_guard), BrainState::Engage { target: blue });
    assert!(own.behaviour_graph(own_guard).unwrap().own);
    assert_eq!(
        own.behaviour_graph(own_guard).unwrap().machine.id,
        "behaviour"
    );

    // The engine's own graph under another name (a pack's `twin`) decides the same, tick by
    // tick; being another graph, what its run keeps is hashed under its own mark.
    let (w, a_guard, _) = post(Behaviour {
        reaction_s: 0.0,
        graph: "twin".into(),
        ..Behaviour::default()
    });
    let (w3, own_run_guard, _) = post(Behaviour {
        reaction_s: 0.0,
        ..Behaviour::default()
    });
    let mut own_run = Sim::new(w3).unwrap();
    let mut a = Sim::new(w).unwrap();
    a.set_behaviour_graphs(vec![("twin".into(), machine(builtin_json(), "twin"))])
        .unwrap();
    assert!(!a.behaviour_graph(a_guard).unwrap().own, "another graph");
    for tick in 1..=40u64 {
        a.step(1);
        own_run.step(1);
        assert_eq!(a.tick(), tick);
        assert_eq!(
            state(&a, a_guard),
            state(&own_run, own_run_guard),
            "tick {tick}"
        );
        assert_eq!(
            a.input(a_guard),
            own_run.input(own_run_guard),
            "tick {tick}"
        );
    }
    assert!(matches!(state(&a, a_guard), BrainState::Engage { .. }));

    // What the mark changes. The same document; a pack's graph with the engine's own name
    // that is the engine's own to the bit is the engine's own (nothing of its run is
    // hashed: as if nothing was handed over); one that differs only in its summary is
    // another graph, decided by the same states, and its run is hashed: the hashes differ.
    let doc = || {
        post(Behaviour {
            reaction_s: 0.0,
            graph: behaviour::GRAPH_ID.into(),
            ..Behaviour::default()
        })
        .0
    };
    let mut told = builtin_json();
    told["summary"] = json!("The engine's own graph, told apart by this sentence.");
    let mut a = Sim::new(doc()).unwrap();
    let mut b = Sim::new(doc()).unwrap();
    let mut d = Sim::new(doc()).unwrap();
    a.set_behaviour_graphs(vec![(
        behaviour::GRAPH_ID.into(),
        machine(builtin_json(), behaviour::GRAPH_ID),
    )])
    .unwrap();
    b.set_behaviour_graphs(vec![(
        behaviour::GRAPH_ID.into(),
        machine(told, behaviour::GRAPH_ID),
    )])
    .unwrap();
    let (a_guard, b_guard, d_guard) = (
        a.brains().next().unwrap().0,
        b.brains().next().unwrap().0,
        d.brains().next().unwrap().0,
    );
    assert!(
        a.behaviour_graph(a_guard).unwrap().own,
        "a copy is the engine's own"
    );
    assert!(
        !b.behaviour_graph(b_guard).unwrap().own,
        "another graph, however little"
    );
    for tick in 1..=40u64 {
        a.step(1);
        b.step(1);
        d.step(1);
        assert_eq!(state(&a, a_guard), state(&b, b_guard), "tick {tick}");
        assert_eq!(a.input(a_guard), b.input(b_guard), "tick {tick}");
    }
    assert_eq!(state(&a, a_guard), state(&d, d_guard));
    assert_eq!(
        a.state_hash(),
        d.state_hash(),
        "as if nothing was handed over"
    );
    assert_ne!(
        a.state_hash(),
        b.state_hash(),
        "the other graph's run is hashed"
    );
}

#[test]
fn a_graph_a_behaviour_cannot_run_is_refused_in_a_sentence_and_the_engine_s_own_runs() {
    // Not there.
    let nobody = || {
        post(Behaviour {
            reaction_s: 0.0,
            graph: "nobody".into(),
            ..Behaviour::default()
        })
    };
    let (w, guard, blue) = nobody();
    let mut sim = Sim::new(w).unwrap();
    assert!(
        sim.problems().is_empty(),
        "not said before the graphs are handed over: {:?}",
        sim.problems()
    );
    let err = sim.set_behaviour_graphs(Vec::new()).unwrap_err();
    assert_eq!(
        err,
        "a behaviour names graph `nobody`, which cannot be run: no graph of that name; the \
         nearest is `behaviour`; the graphs are: behaviour; it runs the engine's own"
    );
    assert!(sim.problems().contains(&err), "{:?}", sim.problems());
    let run = sim.behaviour_graph(guard).unwrap();
    assert!(run.own && run.refused.is_some());
    assert_eq!(
        run.instance.current(),
        Some(2),
        "in its mode's state: guard"
    );
    sim.step(2);
    assert_eq!(
        state(&sim, guard),
        BrainState::Engage { target: blue },
        "the engine's own decides"
    );
    assert_eq!(
        sim.problems().iter().filter(|p| *p == &err).count(),
        1,
        "said once"
    );

    // A simulation nobody handed graphs to says it at its first step, once.
    let mut alone = Sim::new(nobody().0).unwrap();
    assert!(alone.problems().is_empty());
    alone.step(1);
    let said = alone.problems().to_vec();
    assert_eq!(said.as_slice(), std::slice::from_ref(&err), "{said:?}");
    alone.step(5);
    assert_eq!(alone.problems(), [err].as_slice(), "once");

    // A state that names a doing the engine has not: refused with the nearest name, and the
    // engine's own runs from the state that does what it did.
    sim.step(1);
    assert!(matches!(state(&sim, guard), BrainState::Engage { .. }));
    let mut bad = builtin_json();
    bad["states"][0]["clip"] = json!("stand");
    let mut w = sim.world().clone();
    let had = w.entity(guard).unwrap().behaviour().unwrap().clone();
    w.entity_mut(guard)
        .unwrap()
        .set_component(Component::Behaviour(Behaviour {
            graph: "limping".into(),
            ..had
        }));
    sim.replace_world(w).unwrap();
    let err = sim
        .set_behaviour_graphs(vec![("limping".into(), machine(bad, "limping"))])
        .unwrap_err();
    assert!(
        err.starts_with(
            "a behaviour names graph `limping`, which cannot be run: graph `limping`: \
             states[0].clip `stand`: the engine has no doing of that name; the nearest is `"
        ),
        "{err}"
    );
    let run = sim.behaviour_graph(guard).unwrap();
    assert!(run.own && run.refused.is_some());
    assert_eq!(
        state(&sim, guard),
        BrainState::Engage { target: blue },
        "it goes on fighting"
    );
    sim.step(1);
    assert!(fired(&mut sim, guard));
}

#[test]
fn a_behaviour_put_on_another_graph_keeps_doing_what_it_did() {
    let (w, guard, blue) = post(Behaviour {
        reaction_s: 0.0,
        ..Behaviour::default()
    });
    let mut sim = Sim::new(w).unwrap();
    sim.step(2);
    assert_eq!(state(&sim, guard), BrainState::Engage { target: blue });
    // Put on another graph while it fights: it goes on fighting from where it was, on it.
    let mut w = sim.world().clone();
    let had = w.entity(guard).unwrap().behaviour().unwrap().clone();
    w.entity_mut(guard)
        .unwrap()
        .set_component(Component::Behaviour(Behaviour {
            graph: "twin".into(),
            ..had
        }));
    sim.replace_world(w).unwrap();
    sim.set_behaviour_graphs(vec![("twin".into(), machine(builtin_json(), "twin"))])
        .unwrap();
    assert_eq!(state(&sim, guard), BrainState::Engage { target: blue });
    let run = sim.behaviour_graph(guard).unwrap();
    assert!(!run.own && run.refused.is_none());
    assert_eq!(run.machine.id, "twin");
    assert_eq!(
        run.instance.current(),
        run.machine.state("engage").map(|(i, _)| i)
    );
    assert!(
        fired(&mut sim, guard),
        "the step before, on the engine's own"
    );
    // The enemy gone from view: on that graph it searches where it last saw it, and in the
    // end returns to its post, as the engine's own does.
    let mut w = sim.world().clone();
    w.entity_mut(blue).unwrap().position = [400.0, 0.0, 400.0];
    sim.replace_world(w).unwrap();
    sim.step(1);
    assert!(
        matches!(state(&sim, guard), BrainState::Search { .. }),
        "{:?}",
        state(&sim, guard)
    );
    // It ran 75 m north while it searched (fifteen seconds), and walks back at a walk's pace.
    let mut trail: Vec<String> = Vec::new();
    for _ in 0..(200 * 60) {
        sim.step(1);
        let now = format!(
            "{} at z = {:.1}",
            state(&sim, guard).name(),
            pos(&sim, guard)[2]
        );
        let name = now.split(' ').next().unwrap().to_owned();
        if trail.last().and_then(|t| t.split(' ').next()) != Some(name.as_str()) {
            trail.push(now);
        }
        if state(&sim, guard) == BrainState::Guard {
            break;
        }
    }
    assert_eq!(
        state(&sim, guard),
        BrainState::Guard,
        "home again: {trail:?}"
    );
    assert!((pos(&sim, guard)[2]).abs() <= 1.0, "{:?}", pos(&sim, guard));
    assert!(sim.behaviour_graph(guard).unwrap().instance.current() == Some(2));
    assert!(
        sim.problems().is_empty(),
        "the graphs were handed over before anything was said: {:?}",
        sim.problems()
    );
}

#[test]
fn a_fed_parameter_of_the_wrong_kind_is_said_once() {
    // A graph that has `heard` as a number: the simulation feeds a flag, so the parameter
    // keeps its default and the graph never hears a shot; said once, naming the graph.
    let mixed = machine(
        json!({
            "gamecraft_graph": 1,
            "id": "mixed",
            "name": "Mixed",
            "start": "guard",
            "parameters": [
                {"name": "enemy", "kind": "bool"},
                {"name": "heard", "kind": "number"}
            ],
            "states": [{"id": "guard", "clip": "guard"}, {"id": "search", "clip": "search"}],
            "transitions": [
                {"from": "guard", "to": "guard", "when": [{"param": "enemy", "op": "==", "value": true}]},
                {"from": "guard", "to": "search", "when": [{"param": "heard", "op": ">=", "value": 1}]},
                {"from": "search", "to": "search", "when": [{"param": "heard", "op": ">=", "value": 1}]},
                {"from": "search", "to": "guard", "when": [{"param": "heard", "op": "<", "value": 1}]}
            ]
        }),
        "mixed",
    );
    let (w, guard, _) = post(Behaviour {
        graph: "mixed".into(),
        ..Behaviour::default()
    });
    let mut sim = Sim::new(w).unwrap();
    sim.set_behaviour_graphs(vec![("mixed".into(), mixed)])
        .unwrap();
    sim.step(3);
    assert_eq!(
        sim.problems(),
        [format!(
            "the behaviour of entity {guard} found graph `mixed`: the simulation feeds `heard` \
             as a bool and the graph has it as a number; it keeps its default"
        )]
        .as_slice(),
        "{:?}",
        sim.problems()
    );
    sim.step(30);
    assert_eq!(sim.problems().len(), 1, "once");
}
