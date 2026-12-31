//! The `behaviour` state machine: what an enemy decides each tick, written as an [`Input`]
//! record, exactly the record a player's keyboard or an agent writes.
//!
//! Before the characters move, every character with a behaviour that is not down and not taken
//! over by an agent (`sim.input`, until `sim.release`) decides, in id order:
//!
//! - **Enemies.** The characters it [sees](crate::perception) whose side stands to its own as
//!   `enemy`, and that are not down; the nearest counts (the lowest id on a tie). A
//!   character's side is its behaviour's `team`, or the name in a tag `team:<name>`
//!   ([`team_of`]); how two sides stand to each other is the world's `sides` section
//!   ([`stand_of`], `gamecraft_world::World::relation`), and a world that says nothing keeps
//!   the rule every world had: two sides are enemies, a side is its own friend, and a
//!   character without a side is nobody's friend and nobody's enemy.
//! - **Alert.** On first seeing an enemy it stands, turns to it and waits `reaction_s`; then it
//!   **engages**: within `engage_range_m` it stands, aims at the enemy's chest (allowing for
//!   the drop of its launcher's projectile over the distance, as in a vacuum, from its bore,
//!   less the elevation of the launcher's zero, which is that allowance already) with an aim error
//!   drawn per shot from a uniform cone of `aim_error_mrad` (the world's seeded stream forked
//!   by [`LABEL_AIM`], its id and its launcher's shot number) and holds `fire`; farther away it
//!   runs towards it.
//! - **Search.** When it loses sight of its enemy, or hears a shot while not fighting, it runs
//!   to the last place it saw the enemy (or the shot's muzzle), looks around there turning at
//!   [`SEARCH_TURN_DEG_PER_S`], and after `search_s` **returns**: it walks back to its post
//!   (`guard`, `idle`) or to its route (`patrol`).
//! - **Patrol** walks the route point after point (within [`ARRIVE_M`] counts as there) and
//!   starts again at the first; **guard** stands at its post facing the way it faced at the
//!   start; **idle** stands.
//!
//! How a patrol gets from one point of its route to the next is a straight line, unless the
//! engine handed it a route of corners over the navigation mesh ([`crate::walk`]): then it
//! walks the corners and holds at a stretch that has no way. Fighting, searching and returning
//! go in a straight line too, unless the behaviour asks for the mesh (`path: "nav"`, as a
//! patrol does) and the engine handed it a way towards its goal ([`crate::steer`]): then it
//! walks that, round walls and through gates, asks for a new one when the goal moved or it
//! was pushed off the way, holds when there is none, and gives way to other characters as it
//! walks ([`crate::avoid`]).
//!
//! A launcher with a sight and a zero (`aim` docs, *The elevation of a zero*) changes where
//! the allowance is taken from: the bore lies `sight_height_m` under the eye and is raised
//! over the look by the elevation of the zero, so the behaviour aims the bore as it always
//! did and gives that pitch less the elevation.
//!
//! A behaviour keeps standing unless it is told otherwise: a tag `stance:<name>` on the
//! character (`crouch`, `prone`; `gm.order` sets it) is the stance every input it writes asks
//! for, walking, standing and fighting alike. An agent that takes the character over decides
//! itself ([`crate::Sim::set_input`]).
//!
//! A behaviour that sets one of the skill numbers (`skill`, `precision`, `spot_time_s`, ...)
//! also **knows its enemies gradually** ([`crate::ai`]): its knowledge of a seen enemy builds
//! up over about its spot time; it reacts to the enemy from [`crate::ai::REACT_KNOWLEDGE`]
//! (it turns to it and waits its reaction time, both longer at a lower skill) and engages
//! only once the enemy is spotted. Its aim error falls towards `aim_error_floor_mrad` while
//! it keeps the same enemy in view, and is scaled by `precision` and by the stress of near
//! misses that `courage` does not shrug off. Its alertness (`safe`, `aware`, `combat`) is
//! derived every tick from what it knows, what it heard and its state. A behaviour that sets
//! none of these numbers decides exactly as without them and keeps none of that state.
//!
//! A behaviour with `cover_search_m` above 0 and a threat known fights from **cover**
//! ([`crate::cover`], `docs/design/ai.md`): it asks for the best cover every
//! [`ai::COVER_EVAL_TICKS`] ticks (more at a lower skill), runs there round the corners of
//! the solid in the way, stays down [`ai::HIDE_S`], steps to its peek point and fires there
//! for as long as it takes to spot its enemy, to react and to fire ([`ai::peek_s`]: a peek
//! was a fixed 2.5 s until 2026-12-06, too short to spot and react, so a soldier in cover
//! never fired), and goes back to the point itself; from a stress of [`ai::SUPPRESSED_AT`],
//! with an empty launcher or a wound (below its `wounded_below`) it stays down. Down at the point
//! it does not fire. Seen there it looks for a better cover, `cover_tries` times at
//! most, and then fights from where it is, as it does when its enemy is in view within
//! `close_fight_m`. It gives a cover up that it cannot reach in
//! [`ai::COVER_MOVE_MAX_S`]. Hidden in vegetation (concealment, no cover) it does not step out to peek, holds its fire until the
//! enemy is within `concealed_fire_range_m` or engages it, and is not drawn out by a shot it
//! hears or by an enemy it still knows but cannot see; once what it knew of it has faded it
//! searches as anyone does. Behind a fallen trunk, whose place hides only a crouched or lying
//! body, it goes down into that stance to hide and rises at the peek point to fire, where it
//! sees the enemy again; ordered lower (`gm.order` with a `stance`), it stays down.
//!
//! A member of a team, a `team` component that lists it ([`crate::teams`], `docs/design/ai.md`,
//! *Teams*), is one of a squad before it is on its own. Out of contact a follower keeps its
//! place in the file behind the leader: `rank * spacing_m` behind it, the way the leader
//! faces, walked straight or over the mesh as its behaviour asks, giving way as it walks; the
//! leader acts on its own behaviour. A follower that is a **guard** keeps its post instead:
//! where it was set to watch from ([`follows_the_file`], 2026-12-06). In contact (the team's
//! overwatch, [`crate::teams::Overwatch`])
//! it does what its half does: while the team takes cover every member with the cover numbers
//! goes to a cover, the half that will hold to one it can fire from; then one half bounds from
//! cover to cover towards the threat (the next cover of a bound is ranked by what bounding
//! needs: forward progress, protection from the threats known, the length of the way,
//! [`Mind::choose_team_cover`]; behind a solid, or where none is in reach, in the dead ground
//! the relief of the terrain hides, 2026-12-11), hiding [`ai::HIDE_S`] at each, while the
//! other holds where it is and fires at what it sees from there, and they swap every
//! `bound_s`. A member
//! without the cover numbers holds where it is in contact. Nobody of a team fires while a
//! team mate crosses its line of fire ([`teams::HOLD_FIRE_ANGLE_DEG`], 2026-12-07).
//!
//! **Which state a behaviour is in is decided by a state machine that is data**
//! (`docs/design/state-machines.md`, *A behaviour's graph*): the engine's own
//! ([`builtin_graph`], `behaviour.graph.json` beside this file, written to the bit as the code
//! always decided) or, named in the behaviour's `graph`, one of a project's `graphs/<id>.json`.
//! A state of that machine names what it does in `clip`, one of [`DOINGS`], and the code below
//! does it (the actions, the cover, the file and the overwatch stay here); the transitions
//! between the states are the graph's, read from what the simulation feeds each tick (the
//! parameters of the built-in graph: an enemy noticed and whether it is spotted, the wait and
//! the search as the code always kept them, a shot heard, whether it is home, its mode, its
//! team). The state with its data ([`BrainState`]) is kept and hashed as it always was, so a
//! world whose behaviours run the engine's own graph hashes to the bit as it did; a behaviour
//! on a pack's graph has what its machine keeps hashed under its own mark ([`HASH_MARK_GRAPHS`]).
//!
//! A **patrol** with the numbers has a mode from its alertness ([`crate::patrol`]): calm it
//! walks its route as before; wary it walks slowly, pauses at the corners of its route and
//! looks towards the last shot it heard or the enemy it last knew (a shot it hears makes it
//! wary, where a behaviour without the numbers searches towards it); alert it leaves its
//! route to search the last place it knew an enemy, or heard a shot, and returns. A behaviour
//! hidden in vegetation ([`InCover::concealed`]) holds its fire until the enemy is close
//! (`concealed_fire_range_m`) or engages it: a shot shows the shooter.

use gamecraft_math::{Portable, Rng, rad_to_deg, wrap_deg, yaw_of};
use gamecraft_world::limits::BEHAVIOUR_TIME_MAX_S;
use gamecraft_world::statemachine::{self, ClipPlay, Clips, Instance, Machine};
use gamecraft_world::{
    Behaviour, BehaviourMode, Entity, EntityId, FireMode, HeightField, Launcher, LinkKind,
    Relation, WalkStyle, World,
};
use serde::Serialize;

use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

use crate::ai::{self, Ai, CoverPhase, Expected, InCover, Knowledge};
use crate::combat::cone_offset;
use crate::cover::{self, CoverAsk, Threat};
use crate::index::SpatialIndex;
use crate::patrol;
use crate::perception::{self, Looker, sees};
use crate::seats::BodyPlace;
use crate::solid::Solids;
use crate::steer::Steer;
use crate::teams::{self, Overwatch, TeamMind, TeamView};
use crate::vegetation::PlantSpecies;
use crate::walk::{Crossing, LinkStart, Walk, crossing_failed, try_ticks_waiting};
use crate::walk::{LINK_ARRIVE_M, LINK_REACH_M};
use crate::{Body, DT, GRAVITY_MPS2, Input, Posture, Stance};

/// How far above the stance of its cover a body still counts as down in it, as an upright share.
const STANCE_SETTLED: f64 = 0.02;
/// The label of the aim error's random stream (forked from the world seed).
pub const LABEL_AIM: u64 = 0xA1_3E44;
/// Within this horizontal distance of a point of a route, metres, a character is there.
pub const ARRIVE_M: f64 = 1.0;
/// Within this horizontal distance of a corner of a route over the mesh, metres, a character
/// turns to the next one. Small: the corners lie where the mesh kept the character's disc
/// just clear of what is not walkable, so cutting one by more than this would push it into
/// a wall (`crate::walk`).
pub const CORNER_M: f64 = 0.25;
/// How fast a searching character turns to look around, degrees per second.
pub const SEARCH_TURN_DEG_PER_S: f64 = 60.0;
/// How far open a door's panel must be, as a share of its swing, before a character that
/// asked for it walks through (most of the way: the panel is clear of the character's disc).
pub const DOOR_WALK_SHARE: f64 = 0.7;
/// The tag prefix that gives a character without a behaviour its team.
pub const TEAM_TAG_PREFIX: &str = "team:";
/// The tag prefix that orders a character's behaviour into a stance: `stance:crouch`,
/// `stance:prone` (any other name, and no tag, is standing).
pub const STANCE_TAG_PREFIX: &str = "stance:";
/// The tag beside a `stance:<name>` that keeps a character in that stance on its way to cover
/// in contact too. Without it an ordered stance is the one at rest, in cover and on every
/// other way, and the character runs to cover as it would without the order.
pub const STAY_LOW_TAG: &str = "stay_low";
/// A follower of a team runs to its place behind the leader from farther than this, metres,
/// and walks the rest.
pub const FOLLOW_RUN_M: f64 = 2.0;
/// The id of the engine's own behaviour graph, the one a behaviour that names none runs.
pub const GRAPH_ID: &str = gamecraft_world::OWN_BEHAVIOUR_GRAPH;
/// Marks what the behaviours on a pack's graph play, in the state hash, only while any does
/// (a world whose behaviours run the engine's own graph hashes as it did: its state is the
/// doing, which the brain's own state says).
pub const HASH_MARK_GRAPHS: u64 = 0x6A9A_9B4A_6A6B_6A11;

/// The engine's own behaviour graph as a file: what a behaviour's states are and when it
/// changes them, written as the code always decided.
const GRAPH_TEXT: &str = include_str!("behaviour.graph.json");

/// The stance a character's `stance:<name>` tag orders (`gm.order`), `None` when it has none
/// or the name is not a stance: it keeps standing.
pub fn ordered_stance(e: &Entity) -> Option<Stance> {
    e.tags()
        .iter()
        .find_map(|t| t.strip_prefix(STANCE_TAG_PREFIX))
        .and_then(Stance::parse)
}

/// Whether a character ordered into a stance keeps it on its way to cover in contact
/// ([`STAY_LOW_TAG`]).
pub fn stays_low(e: &Entity) -> bool {
    e.tags().iter().any(|t| t == STAY_LOW_TAG)
}

/// The input `input` in `stance` instead of the stance it was written in: the notch a name
/// asks for ([`Stance::default_height`]), as `gm.order` with a `stance` would keep it, and
/// never running below a stand. What a behaviour writes behind a fallen trunk, whose cover
/// hides only a body down in that stance (`docs/design/ai.md`, *Cover*, 2026-12-08); it
/// rises again where it fires.
fn in_stance(mut input: Input, stance: Stance) -> Input {
    input.stance = stance;
    input.stance_height = stance.default_height();
    input.run &= stance == Stance::Stand;
    input
}

/// What a behaviour is doing.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum BrainState {
    /// Stands.
    Idle,
    /// Walks its route.
    Patrol,
    /// Stands at its post.
    Guard,
    /// Has seen `target` and waits `wait_s` more before engaging.
    Alert {
        /// The enemy.
        target: EntityId,
        /// Seconds left of its reaction time.
        wait_s: f64,
    },
    /// Fires at `target`, or runs towards it when it is out of range.
    Engage {
        /// The enemy.
        target: EntityId,
    },
    /// Searches around `point` ([x, z]) for `left_s` more seconds.
    Search {
        /// Where it searches.
        point: [f64; 2],
        /// Seconds left.
        left_s: f64,
    },
    /// Walks back to its post or route.
    Return,
}

impl BrainState {
    /// The state's name, as in JSON.
    pub fn name(&self) -> &'static str {
        match self {
            BrainState::Idle => "idle",
            BrainState::Patrol => "patrol",
            BrainState::Guard => "guard",
            BrainState::Alert { .. } => "alert",
            BrainState::Engage { .. } => "engage",
            BrainState::Search { .. } => "search",
            BrainState::Return => "return",
        }
    }

    fn base(mode: BehaviourMode) -> BrainState {
        match mode {
            BehaviourMode::Idle => BrainState::Idle,
            BehaviourMode::Patrol => BrainState::Patrol,
            BehaviourMode::Guard => BrainState::Guard,
        }
    }

    /// What it does in this state ([`Doing`]).
    pub fn doing(self) -> Doing {
        match self {
            BrainState::Idle => Doing::Idle,
            BrainState::Patrol => Doing::Patrol,
            BrainState::Guard => Doing::Guard,
            BrainState::Alert { .. } => Doing::Alert,
            BrainState::Engage { .. } => Doing::Engage,
            BrainState::Search { .. } => Doing::Search,
            BrainState::Return => Doing::Return,
        }
    }

    /// The enemy the state is about, when it is about one.
    pub(crate) fn target(self) -> Option<EntityId> {
        match self {
            BrainState::Alert { target, .. } | BrainState::Engage { target } => Some(target),
            _ => None,
        }
    }
}

/// What a state of a behaviour machine does: the doings this module has, each named in a
/// state's `clip` as [`DOINGS`] spell it. A state of any other name is refused
/// ([`check_graph`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Doing {
    /// Stands where it is.
    Idle,
    /// Walks its route.
    Patrol,
    /// Stands at its post.
    Guard,
    /// Turns to a noticed enemy and waits its reaction time.
    Alert,
    /// Fires at a spotted enemy, or runs towards it.
    Engage,
    /// Looks around where it last saw an enemy or heard a shot.
    Search,
    /// Walks back to its post or route.
    Return,
}

/// Every doing's name, as a graph writes it.
pub const DOINGS: [&str; 7] = [
    "idle", "patrol", "guard", "alert", "engage", "search", "return",
];

/// The flags the simulation feeds a behaviour's graph every tick, as [`FED_NUMBERS`] the
/// numbers. The built-in graph has each; a pack's graph reads the ones it names in its
/// conditions and may lack the rest (what it lacks is not fed). A pack's graph that has one
/// of them in the other kind is said so ([`Sim::problems`]), once.
pub const FED_FLAGS: [&str; 7] = [
    "enemy",
    "spotted",
    "same_target",
    "heard",
    "at_home",
    "follows",
    "overwatch",
];

/// The numbers the simulation feeds a behaviour's graph every tick ([`FED_FLAGS`]).
pub const FED_NUMBERS: [&str; 9] = [
    "alert_left_s",
    "reaction_s",
    "search_left_s",
    "mode",
    "enemy_distance_m",
    "health",
    "rounds_left",
    "stress",
    "knows",
];

/// The parameters of `machine` the simulation feeds in the other kind than it has them, as
/// sentences.
fn misfed(machine: &Machine) -> Vec<String> {
    let mut said = Vec::new();
    for (names, kind) in [
        (&FED_FLAGS[..], statemachine::Kind::Bool),
        (&FED_NUMBERS[..], statemachine::Kind::Number),
    ] {
        for name in names {
            if let Some(p) = machine.parameters.iter().find(|p| p.name == *name)
                && p.kind != kind
            {
                said.push(format!(
                    "graph `{}`: the simulation feeds `{name}` as a {} and the graph has it as \
                     a {}; it keeps its default",
                    machine.id,
                    kind.name(),
                    p.kind.name()
                ));
            }
        }
    }
    said
}

impl Doing {
    /// Its name, as a graph writes it.
    pub fn name(self) -> &'static str {
        match self {
            Doing::Idle => "idle",
            Doing::Patrol => "patrol",
            Doing::Guard => "guard",
            Doing::Alert => "alert",
            Doing::Engage => "engage",
            Doing::Search => "search",
            Doing::Return => "return",
        }
    }

    /// The doing of a name, `None` for one the engine has not.
    pub fn parse(name: &str) -> Option<Doing> {
        match name {
            "idle" => Some(Doing::Idle),
            "patrol" => Some(Doing::Patrol),
            "guard" => Some(Doing::Guard),
            "alert" => Some(Doing::Alert),
            "engage" => Some(Doing::Engage),
            "search" => Some(Doing::Search),
            "return" => Some(Doing::Return),
            _ => None,
        }
    }

    /// The doing of a behaviour's mode when nothing has its attention.
    pub fn base(mode: BehaviourMode) -> Doing {
        match mode {
            BehaviourMode::Idle => Doing::Idle,
            BehaviourMode::Patrol => Doing::Patrol,
            BehaviourMode::Guard => Doing::Guard,
        }
    }
}

/// The engine's own behaviour graph ([`GRAPH_ID`]), parsed once. If the file beside this
/// module were broken (a test keeps it from being), a machine of the seven doings and no
/// transitions stands in: a behaviour then keeps the state it starts in.
pub fn builtin_graph() -> Arc<Machine> {
    static MACHINE: OnceLock<Arc<Machine>> = OnceLock::new();
    Arc::clone(MACHINE.get_or_init(|| {
        let machine =
            Machine::parse(GRAPH_TEXT, "the built-in behaviour graph").unwrap_or_else(|_| {
                Machine {
                    gamecraft_graph: statemachine::GRAPH_FORMAT,
                    id: GRAPH_ID.to_string(),
                    name: "Behaviour".to_string(),
                    summary: None,
                    fade_s: statemachine::DEFAULT_FADE_S,
                    start: "idle".to_string(),
                    parameters: Vec::new(),
                    states: DOINGS
                        .iter()
                        .map(|id| statemachine::StateDef {
                            id: (*id).to_string(),
                            clip: Some((*id).to_string()),
                            fallback: Vec::new(),
                            last_resort: statemachine::LastResort::Stance,
                            optional: false,
                            rate: statemachine::Rate::Fixed(1.0),
                            play: statemachine::Play::Loop,
                            band: statemachine::Band::Stand,
                            min_time_s: statemachine::MinTime::Seconds(0.0),
                            doc: None,
                        })
                        .collect(),
                    transitions: Vec::new(),
                }
            });
        Arc::new(machine)
    }))
}

/// The built-in behaviour graph as text, for tests and for `graph.get`.
pub fn builtin_graph_text() -> &'static str {
    GRAPH_TEXT
}

/// Whether `machine` can be what a behaviour decides with: every state names a doing the
/// engine has in `clip`, nothing of a locomotion state's is set (clips that stand in, a last
/// resort of `none`: a behaviour's state always does its doing), the machine is valid, and
/// nothing is odd about it that a picture would only warn of (a state no transition reaches,
/// a cycle without conditions or a least time: a behaviour would be stuck in it, or spin on
/// it). Every problem is a sentence naming the state and the field, with the nearest valid
/// name.
pub fn check_graph(machine: &Machine) -> Result<(), Vec<String>> {
    let mut problems = Vec::new();
    let doings = DOINGS.join(", ");
    for (i, s) in machine.states.iter().enumerate() {
        let clip = s.clip.as_deref().unwrap_or("");
        if Doing::parse(clip).is_none() {
            match statemachine::nearest(clip, &DOINGS) {
                Some(near) if !clip.is_empty() => problems.push(format!(
                    "states[{i}].clip `{clip}`: the engine has no doing of that name; the \
                     nearest is `{near}`; the doings are: {doings}"
                )),
                _ => problems.push(format!(
                    "states[{i}] ({}): a behaviour's state names what it does in `clip`; the \
                     doings are: {doings}",
                    s.id
                )),
            }
        }
        if !s.fallback.is_empty() {
            problems.push(format!(
                "states[{i}].fallback: clips that stand in are a locomotion state's, for a file \
                 that lacks its clip; a behaviour's state always does its doing"
            ));
        }
        if s.last_resort == statemachine::LastResort::None {
            problems.push(format!(
                "states[{i}].last_resort: `none` is a locomotion state's whose clip a file may \
                 lack; a behaviour's state always does its doing"
            ));
        }
    }
    match machine.check() {
        Err(invalid) => problems.extend(invalid.sentences()),
        Ok(report) => problems.extend(report.warnings.iter().map(|w| {
            format!(
                "{}; what is only odd about a picture's graph is refused for a behaviour's",
                w.text()
            )
        })),
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems)
    }
}

/// The behaviour machines a simulation may run besides its own: a project's graphs by id,
/// handed over by the engine ([`crate::Sim::set_behaviour_graphs`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Graphs {
    packs: Vec<(String, Arc<Machine>)>,
}

impl Graphs {
    /// The project's graphs, by id.
    pub fn set(&mut self, packs: Vec<(String, Arc<Machine>)>) {
        self.packs = packs;
    }

    /// The ids there are, the engine's own first, each once.
    pub fn ids(&self) -> Vec<&str> {
        let mut ids: Vec<&str> = vec![GRAPH_ID];
        for (id, _) in &self.packs {
            if !ids.contains(&id.as_str()) {
                ids.push(id);
            }
        }
        ids
    }

    /// The run a behaviour naming `graph` starts with, in the state that does `doing` (or the
    /// machine's start): what a host shows for a behaviour while nobody plays yet
    /// ([`GraphRun::refused`] says why it would run the engine's own).
    pub fn run(&self, graph: &str, doing: Doing) -> GraphRun {
        GraphRun::start(self, graph, doing)
    }

    /// The machine a behaviour's `graph` names, and whether it is the engine's own (empty,
    /// or [`GRAPH_ID`], when no pack replaced it). A graph that is not there, or that a
    /// behaviour cannot decide with ([`check_graph`]), is an error saying so, naming the
    /// graphs there are and the one nearest to what was asked.
    pub fn resolve(&self, graph: &str) -> Result<(Arc<Machine>, bool), String> {
        let id = if graph.is_empty() { GRAPH_ID } else { graph };
        match self.packs.iter().find(|(g, _)| g == id) {
            Some((_, machine)) => {
                let own = **machine == *builtin_graph();
                if own {
                    return Ok((builtin_graph(), true));
                }
                check_graph(machine)
                    .map(|()| (Arc::clone(machine), false))
                    .map_err(|problems| format!("graph `{id}`: {}", problems.join("; ")))
            }
            None if id == GRAPH_ID => Ok((builtin_graph(), true)),
            None => {
                let ids = self.ids();
                Err(match statemachine::nearest(id, &ids) {
                    Some(near) => format!(
                        "no graph of that name; the nearest is `{near}`; the graphs are: {}",
                        ids.join(", ")
                    ),
                    None => format!("no graph of that name; the graphs are: {}", ids.join(", ")),
                })
            }
        }
    }
}

/// The machine a behaviour decides with and where it is in it: simulation state, hashed
/// under [`HASH_MARK_GRAPHS`] only for a pack's graph.
#[derive(Clone, Debug, PartialEq)]
pub struct GraphRun {
    /// The machine.
    pub machine: Arc<Machine>,
    /// The engine's own: its state is the doing, which the brain's state already says.
    pub own: bool,
    /// Where it is in the machine: the state now and the values of the step before.
    pub instance: Instance,
    /// What the last step was fed; the defaults before the first.
    pub fed: statemachine::Params,
    /// What the last step found odd, as sentences; empty when nothing.
    pub problems: Vec<String>,
    /// Why the graph the behaviour names could not be run, when it could not: it then runs
    /// the engine's own.
    pub refused: Option<String>,
}

impl GraphRun {
    /// A run for the behaviour that names `graph`, in the state that does `doing` (the first
    /// of the machine), or in the machine's start when it has none: a behaviour starts in the
    /// state of its mode's doing, and one put on another graph keeps doing what it did. A
    /// graph that cannot be run gives the engine's own with the sentence that says why.
    fn start(graphs: &Graphs, graph: &str, doing: Doing) -> GraphRun {
        let (machine, own, refused) = match graphs.resolve(graph) {
            Ok((machine, own)) => (machine, own, None),
            Err(why) => (
                builtin_graph(),
                true,
                Some(format!(
                    "a behaviour names graph `{graph}`, which cannot be run: {why}; it runs \
                     the engine's own"
                )),
            ),
        };
        let instance = Instance::in_state(
            state_doing(&machine, doing).unwrap_or_else(|| machine.start_state()),
        );
        GraphRun {
            own,
            fed: statemachine::Params::defaults(&machine),
            instance,
            machine,
            problems: Vec::new(),
            refused,
        }
    }
}

/// The first state of `machine` that does `doing`.
fn state_doing(machine: &Machine, doing: Doing) -> Option<usize> {
    machine.states.iter().position(|s| {
        s.clip
            .as_deref()
            .is_some_and(|c| Doing::parse(c) == Some(doing))
    })
}

/// The running state of one behaviour (not in the document).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Brain {
    /// What it is doing.
    pub state: BrainState,
    /// The route point it walks to next.
    pub waypoint: usize,
    /// Where it stood when its behaviour started: its post.
    pub post: [f64; 3],
    /// Which way it faced then, degrees.
    pub post_yaw_deg: f64,
    /// Where it last saw an enemy's chest.
    pub last_seen: Option<[f64; 3]>,
    /// What it knows and feels ([`crate::ai`]): kept only while its behaviour sets one of the
    /// skill numbers, so a world that sets none keeps every hash.
    pub ai: Option<Ai>,
    /// The state machine it decides with and where it is in it ([`GraphRun`]). Not
    /// serialized: `ai.inspect` and `graph.state` say it; hashed only for a pack's graph.
    #[serde(skip)]
    pub graph: GraphRun,
    /// When it pressed `fire` last, for a behaviour that selects its fire mode ([`Rhythm`]):
    /// kept only while its behaviour has rules, so a world without them keeps every hash.
    pub rhythm: Option<Rhythm>,
    /// The last voice of its side it heard ([`crate::ai::VoiceHeard`]), while it remembers
    /// one: a friend's cry moves a behaviour not at all, and this is what it keeps of it for
    /// `ai.inspect` and for a behaviour that goes to help. Hashed under its own mark, only
    /// while any behaviour remembers one.
    pub voice: Option<crate::ai::VoiceHeard>,
}

/// The trigger rhythm of a behaviour that selects its fire mode (`docs/design/ai.md`, *The
/// fire mode by range*): in `semi` and `burst` it presses `fire` for one tick and lets go,
/// and presses again when its shot interval has passed and its launcher is ready.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Rhythm {
    /// The tick of its last press of `fire`; `None` before the first and once it stopped
    /// firing.
    pub pressed_tick: Option<u64>,
}

impl Brain {
    /// A behaviour starting at the entity's place, in its mode's base state, on the graph it
    /// names.
    pub(crate) fn new(entity: &Entity, behaviour: &Behaviour, graphs: &Graphs) -> Brain {
        Brain {
            state: BrainState::base(behaviour.mode),
            waypoint: 0,
            post: entity.position,
            post_yaw_deg: entity.rotation_y_deg,
            last_seen: None,
            ai: behaviour.uses_ai_numbers().then(Ai::default),
            graph: GraphRun::start(graphs, &behaviour.graph, Doing::base(behaviour.mode)),
            rhythm: behaviour.selects_mode().then(Rhythm::default),
            voice: None,
        }
    }

    /// The id of the graph it decides with.
    pub fn graph_id(&self) -> &str {
        &self.graph.machine.id
    }

    /// Keeps the brain valid for a changed behaviour: a waypoint beyond the route starts over,
    /// a base state follows the mode, a behaviour that starts setting a skill number keeps
    /// knowledge from now on while one that stops drops what it kept, and a behaviour put on
    /// another graph keeps doing what it did on the new one.
    pub(crate) fn adapt(&mut self, behaviour: &Behaviour, graphs: &Graphs) {
        self.ai = match (self.ai.take(), behaviour.uses_ai_numbers()) {
            (Some(ai), true) => Some(ai),
            (None, true) => Some(Ai::default()),
            _ => None,
        };
        self.rhythm = match (self.rhythm.take(), behaviour.selects_mode()) {
            (Some(rhythm), true) => Some(rhythm),
            (None, true) => Some(Rhythm::default()),
            _ => None,
        };
        if self.waypoint >= behaviour.route.len() {
            self.waypoint = 0;
        }
        if matches!(
            self.state,
            BrainState::Idle | BrainState::Patrol | BrainState::Guard
        ) {
            let base = BrainState::base(behaviour.mode);
            if base != self.state {
                self.state = base;
                self.graph.enter(base.doing());
            }
        }
        // The graph it names, as the graphs there are now: the same machine keeps where it
        // is; another starts in the state that does what it does.
        match graphs.resolve(&behaviour.graph) {
            Ok((machine, own)) => {
                if !Arc::ptr_eq(&machine, &self.graph.machine) {
                    let refused = None;
                    self.graph = GraphRun {
                        machine: Arc::clone(&machine),
                        own,
                        instance: Instance::in_state(
                            state_doing(&machine, self.state.doing())
                                .unwrap_or_else(|| machine.start_state()),
                        ),
                        fed: statemachine::Params::defaults(&machine),
                        problems: Vec::new(),
                        refused,
                    };
                }
                self.graph.refused = None;
            }
            Err(why) => {
                if !self.graph.own {
                    self.graph = GraphRun::start(&Graphs::default(), "", self.state.doing());
                }
                let said = format!(
                    "a behaviour names graph `{}`, which cannot be run: {why}; it runs the \
                     engine's own",
                    behaviour.graph
                );
                self.graph.refused = Some(said);
            }
        }
    }
}

impl GraphRun {
    /// Puts the run in the first state that does `doing`, as if it entered it on the step
    /// before: a base state that follows the mode.
    pub(crate) fn enter(&mut self, doing: Doing) {
        if let Some(state) = state_doing(&self.machine, doing) {
            self.instance = Instance::in_state(state);
            self.fed = statemachine::Params::defaults(&self.machine);
        }
    }
}

/// A character's side, as the simulation always called it: its behaviour's team, else the
/// name of its first `team:` tag; `None` when empty or absent
/// ([`Entity::side`](gamecraft_world::Entity::side)).
pub fn team_of(e: &Entity) -> Option<&str> {
    e.side()
}

/// How two characters stand to each other by their sides: `enemy`, `friend` or neither, as
/// the world says of their sides ([`World::relation`](gamecraft_world::World::relation); a
/// side is its own friend). A character without a side stands to everyone, and everyone to
/// it, as [`Relation::Neutral`].
pub fn stand_of(world: &World, a: &Entity, b: &Entity) -> Relation {
    match (team_of(a), team_of(b)) {
        (Some(mine), Some(theirs)) => world.relation(mine, theirs),
        _ => Relation::Neutral,
    }
}

/// Whether `other` is an enemy of a character of side `mine`: of a side itself, that stands
/// to `mine` as [`Relation::Enemy`].
pub(crate) fn enemy_of(world: &World, mine: &str, other: &Entity) -> bool {
    team_of(other).is_some_and(|theirs| world.relation(mine, theirs) == Relation::Enemy)
}

/// Whether `other` is a friend of a character of side `mine`: of the same side, or of one
/// that stands to it as [`Relation::Friend`].
pub(crate) fn friend_of(world: &World, mine: &str, other: &Entity) -> bool {
    team_of(other).is_some_and(|theirs| world.relation(mine, theirs) == Relation::Friend)
}

/// Whether a near miss of `shooter` has `me` know it: `me` is of a side, and `shooter` is no
/// friend of its side. An enemy is known so, and whoever else fires close (a neutral: known,
/// though never engaged unless an enemy); a friend's shot near a friend is no reason to know
/// it, and a character without a side knows nobody.
pub(crate) fn near_miss_is_known(world: &World, me: &Entity, shooter: &Entity) -> bool {
    team_of(me).is_some() && stand_of(world, me, shooter) != Relation::Friend
}

/// The yaw (degrees, counter-clockwise from north) that faces from `from` to `to`; `None`
/// when they coincide horizontally.
pub(crate) fn yaw_towards(from: [f64; 3], to: [f64; 3]) -> Option<f64> {
    let (dx, dz) = (to[0] - from[0], to[2] - from[2]);
    let d = (dx * dx + dz * dz).sqrt();
    if !(d.is_finite() && d > 1e-9) {
        return None;
    }
    yaw_of(dx, dz)
}

/// The pitch (degrees) that sends a projectile at `speed_mps` from `from` to `to`, allowing for
/// its drop in a vacuum over the flight time `distance / speed`.
pub fn aim_pitch_deg(from: [f64; 3], to: [f64; 3], speed_mps: f64) -> f64 {
    let (dx, dy, dz) = (to[0] - from[0], to[1] - from[1], to[2] - from[2]);
    let d = (dx * dx + dz * dz).sqrt();
    let t = if speed_mps > 0.0 { d / speed_mps } else { 0.0 };
    let drop = 0.5 * GRAVITY_MPS2 * t * t;
    let pitch = rad_to_deg((dy + drop).patan2(d));
    if pitch.is_finite() {
        pitch.clamp(-crate::MAX_PITCH_DEG, crate::MAX_PITCH_DEG)
    } else {
        0.0
    }
}

/// Everything a decision reads besides the brain.
pub(crate) struct Mind<'a> {
    pub(crate) world: &'a World,
    pub(crate) heights: Option<&'a HeightField>,
    /// What a ray can meet, and where from: the index of the running world.
    pub(crate) index: &'a SpatialIndex,
    /// The characters of the running world, in id order.
    pub(crate) characters: &'a [EntityId],
    /// The deciding character.
    pub(crate) me: &'a Entity,
    pub(crate) behaviour: &'a Behaviour,
    /// The muzzle velocity of its launcher, `None` without one.
    pub(crate) muzzle_velocity_mps: Option<f64>,
    /// The launcher in its hands, `None` without one: the fire modes its behaviour may choose
    /// between, and its rate and burst.
    pub(crate) launcher: Option<&'a Launcher>,
    /// The fire mode that launcher is on now (`None`: it declares none).
    pub(crate) mode: Option<FireMode>,
    /// Seconds until that launcher can fire again; 0 when it can.
    pub(crate) ready_in_s: f64,
    /// The height of its launcher's sight line over its bore, metres (0 without a sight): its
    /// bore is that far under its eye.
    pub(crate) sight_height_m: f64,
    /// How far the zero of its launcher raises its bore over the aim, degrees (0 without
    /// one): what its aim for the bore takes back off before it is given as a look.
    pub(crate) elevation_deg: f64,
    /// Its launcher's shot number.
    pub(crate) shots: u64,
    /// The rounds left in the magazine of the launcher in its hands; 0 without one.
    pub(crate) rounds_left: u32,
    /// Whether the launcher in its hands has nothing to fire: empty, and being reloaded or with
    /// nothing to reload it from. False without a launcher.
    pub(crate) out_of_rounds: bool,
    /// The muzzle of the last shot it heard since its last decision.
    pub(crate) heard: Option<[f64; 3]>,
    /// The nearest place it heard an enemy at since its last decision; only for a behaviour
    /// that takes cover.
    pub(crate) heard_enemy: Option<[f64; 3]>,
    /// The bodies of the characters: the posture of each, for eyes, chests and what is seen.
    pub(crate) bodies: &'a BTreeMap<EntityId, Body>,
    /// The plant species the engine handed over: the crowns that hide an enemy.
    pub(crate) plants: &'a BTreeMap<String, PlantSpecies>,
    /// The water areas of the running world: what a line under their surface loses
    /// ([`crate::perception`]).
    pub(crate) water: &'a crate::water::Waters,
    /// The shooters a shot has revealed, each until the tick it is no longer.
    pub(crate) revealed: &'a BTreeMap<EntityId, u64>,
    /// Every character's input: what it decided last tick, or this tick when its id is lower
    /// (it decided first). A seen enemy that holds its trigger is known faster.
    pub(crate) inputs: &'a BTreeMap<EntityId, Input>,
    /// Where the panels of the doors are on their swings ([`crate::doors`]).
    pub(crate) doors: &'a BTreeMap<EntityId, crate::doors::DoorMind>,
    /// The shapes and models of the running world: what a cover query looks around.
    pub(crate) solids: &'a Solids,
    /// Where every character that fights from cover chose to stand, `[x, z]`: what a cover
    /// query keeps its friends apart from.
    pub(crate) covers: &'a [(EntityId, [f64; 2])],
    /// The tick being decided.
    pub(crate) tick: u64,
    /// The teams of the running world with a member that acts, and what the simulation keeps
    /// of them ([`crate::teams`]).
    pub(crate) teams: &'a [TeamView],
    pub(crate) minds: &'a BTreeMap<EntityId, TeamMind>,
    /// What the cover queries of this decision did ([`cover::CoverWork`]): counted where the
    /// query casts and weighs, read by the simulation when the decision is made.
    pub(crate) work: core::cell::Cell<cover::CoverWork>,
    /// The lines the searches for cover may still begin on in this tick, of all behaviours
    /// together ([`ai::COVER_RAYS_PER_TICK`]).
    pub(crate) cover_rays_left: &'a core::cell::Cell<u64>,
    /// Since when it waits its turn to search ([`ai::Ai::cover_waits_since`]), as the tick
    /// before left it.
    pub(crate) waits_since: Option<u64>,
    /// What the looks of this tick's decisions share.
    pub(crate) moment: &'a perception::Moment<'a>,
}

/// The team `me` is a member of this tick: the team as the simulation sees it, its overwatch,
/// `me`'s place among the members that act (its half is the parity) and in the file behind
/// the leader (0 for the leader).
struct TeamRole<'a> {
    view: &'a TeamView,
    mind: &'a TeamMind,
    index: usize,
    rank: usize,
}

impl Mind<'_> {
    /// The running world as its sight tests take it ([`perception::Sight`]).
    fn sight(&self) -> perception::Sight<'_> {
        perception::Sight {
            world: self.world,
            heights: self.heights,
            index: self.index,
            bodies: self.bodies,
            plants: self.plants,
            waters: self.water,
            revealed: self.revealed,
            tick: self.tick,
            moment: Some(self.moment),
            solids: self.solids,
        }
    }

    /// The posture of a character of the running world (the default without a body).
    fn posture(&self, id: EntityId) -> Posture {
        self.bodies
            .get(&id)
            .map_or_else(Posture::default, |b| b.posture)
    }

    /// Where the body of a character of the running world is ([`crate::seats::place_of`]): on
    /// foot, or in a seat, up or down.
    fn place(&self, id: EntityId) -> BodyPlace {
        crate::seats::place_of(self.world, self.bodies, id)
    }

    /// The stance it has been ordered to keep ([`ordered_stance`]).
    fn stance(&self) -> Stance {
        ordered_stance(self.me).unwrap_or_default()
    }

    /// The stance it goes down into at the cover `at`: the one that cover needs
    /// ([`cover::CoverPoint::stance`], a fallen trunk's), unless it was ordered lower still;
    /// the ordered stance for every other cover.
    fn hide_stance(&self, at: &cover::CoverPoint) -> Stance {
        let ordered = self.stance();
        if at.stance.upright() < ordered.upright() {
            at.stance
        } else {
            ordered
        }
    }

    /// An input standing still, facing `yaw_deg`, in `stance` ([`in_stance`]).
    fn stand_at(&self, yaw_deg: f64, stance: Stance) -> Input {
        in_stance(self.stand(yaw_deg), stance)
    }

    /// An input in the ordered stance, facing as it does now; everything else as it is.
    fn base(&self) -> Input {
        let stance = self.stance();
        Input {
            stance,
            stance_height: stance.default_height(),
            yaw_deg: self.me.rotation_y_deg,
            ..Input::default()
        }
    }

    /// The team `me` is a member of this tick ([`TeamRole`]), the first by the id of its
    /// entity.
    fn team(&self) -> Option<TeamRole<'_>> {
        let view = self
            .teams
            .iter()
            .find(|v| v.members.contains(&self.me.id))?;
        let mind = self.minds.get(&view.id)?;
        Some(TeamRole {
            view,
            mind,
            index: view.index_of(self.me.id)?,
            rank: view.rank_of(self.me.id)?,
        })
    }

    /// Where follower `rank` of `view` keeps its place, by the team's formation
    /// ([`crate::teams::place`]): behind `leader` the way it faces, on the leader's height.
    fn formation_point(&self, view: &TeamView, rank: usize, leader: &Entity) -> [f64; 3] {
        crate::teams::place(view, rank, leader.position, leader.rotation_y_deg)
    }
}

impl Mind<'_> {
    /// The nearest enemy it sees.
    fn enemy(&self) -> Option<&Entity> {
        let mine = team_of(self.me)?;
        let mut best: Option<(f64, &Entity)> = None;
        // The characters, few and known: not every entity of the world.
        for &other in self.characters {
            let Some(other) = self.world.entity(other) else {
                continue;
            };
            if other.id == self.me.id || other.is_down() {
                continue;
            }
            if !enemy_of(self.world, mine, other) {
                continue;
            }
            if !sees(&self.sight(), self.me, other) {
                continue;
            }
            let d = horizontal(self.me.position, other.position);
            if best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, other));
            }
        }
        best.map(|(_, e)| e)
    }

    /// The enemies it sees, in id order, each with the visibility of the line it is seen by
    /// ([`perception::sight_of`]): what its knowledge rises from.
    fn perceived(&self) -> Vec<(&Entity, f64)> {
        let Some(mine) = team_of(self.me) else {
            return Vec::new();
        };
        let sight = self.sight();
        let Some(looker) = Looker::of(&sight, self.me) else {
            return Vec::new();
        };
        // The characters, few and known: not every entity of the world.
        self.characters
            .iter()
            .filter_map(|&other| {
                let other = self.world.entity(other)?;
                if other.id == self.me.id || other.is_down() {
                    return None;
                }
                if !enemy_of(self.world, mine, other) {
                    return None;
                }
                looker
                    .sight_of(&sight, other)
                    .map(|visibility| (other, visibility))
            })
            .collect()
    }

    /// The nearest enemy it sees that it knows well enough to react to
    /// ([`ai::REACT_KNOWLEDGE`]); the lowest id on a tie.
    fn noticed<'a>(&self, ai: &Ai, seen: &[(&'a Entity, f64)]) -> Option<&'a Entity> {
        let mut best: Option<(f64, &Entity)> = None;
        for &(other, _) in seen {
            if ai.knows(other.id) < ai::REACT_KNOWLEDGE {
                continue;
            }
            let d = horizontal(self.me.position, other.position);
            if best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, other));
            }
        }
        best.map(|(_, e)| e)
    }

    /// Knowledge rises for the enemies it sees and fades for the others ([`ai`] docs): by the
    /// gain of each over its spot time (scaled by `time_factor`; known at once with a spot
    /// time of 0), and by a tick's share of `calm_s` out of sight.
    fn learn(&self, ai: &mut Ai, seen: &[(&Entity, f64)], time_factor: f64) {
        let b = self.behaviour;
        let range = self.sight().effective_range_m(b.view_range_m);
        let spot_s = b.spot_time_s * time_factor;
        for k in ai.knowledge.values_mut() {
            k.seen = false;
        }
        for &(t, visibility) in seen {
            // A standing body's chest over where the enemy is, as `eye_rise` expects it (it
            // lifts this to the enemy's eyes, seated or not): so the memory is in `last_known`.
            let chest = chest(t, self.posture(t.id), BodyPlace::on_foot(t.is_down()));
            let gain = self.spot_gain(t, range, visibility);
            let k = ai
                .knowledge
                .entry(t.id)
                .or_insert_with(|| Knowledge::first(0.0, chest, self.tick));
            k.seen = true;
            // It knows this one by itself now, whoever told it of it before.
            k.from = None;
            k.last_known = chest;
            let next = if spot_s > 0.0 {
                k.knowledge + gain * DT / spot_s
            } else {
                1.0
            };
            k.knowledge = if next.is_finite() {
                next.clamp(0.0, 1.0)
            } else {
                1.0
            };
        }
        let fade = if b.calm_s.is_finite() && b.calm_s > 0.0 {
            DT / b.calm_s
        } else {
            1.0
        };
        let world = self.world;
        ai.knowledge.retain(|id, k| {
            if !k.seen {
                k.knowledge -= fade;
            }
            k.knowledge > 0.0 && world.entity(*id).is_some_and(|e| !e.is_down())
        });
        ai::cap_known(&mut ai.knowledge);
    }

    /// How much faster than in plain view at half the range, still and silent, `t` is known
    /// ([`ai::spot_gain`]): by its distance within the effective range and the visibility of
    /// the line, while it moves faster than perception's still threshold, and while it holds
    /// its trigger.
    fn spot_gain(&self, t: &Entity, range_m: f64, visibility: f64) -> f64 {
        let d = horizontal(self.me.position, t.position);
        let moving = self.bodies.get(&t.id).is_some_and(|body| {
            (body.velocity[0] * body.velocity[0] + body.velocity[2] * body.velocity[2]).sqrt()
                > perception::MOVING_SPEED_MPS
        });
        let firing = self.inputs.get(&t.id).is_some_and(|i| i.fire);
        ai::spot_gain(range_m, visibility, d, moving, firing)
    }

    /// Where its friends stand, and the covers they chose. A friend's cover that is the
    /// point `mine` (the cover this behaviour has) is left out when the friend's id is the
    /// higher one: two on one point, the higher id is the one that moves. Counted for both,
    /// they would both give the point up at the same look and take the next one together,
    /// for ever.
    fn friends(&self, mine: Option<InCover>) -> Vec<[f64; 2]> {
        let Some(mine) = team_of(self.me).map(|team| (team, mine)) else {
            return Vec::new();
        };
        let (team_of_me, mine) = mine;
        let mut out = Vec::new();
        // The characters, few and known: not every entity of the world.
        for &other in self.characters {
            let Some(e) = self.world.entity(other) else {
                continue;
            };
            if e.id == self.me.id || e.character().is_none() || e.is_down() {
                continue;
            }
            if !friend_of(self.world, team_of_me, e) {
                continue;
            }
            out.push([e.position[0], e.position[2]]);
            if let Some(&(_, at)) = self.covers.iter().find(|(id, _)| *id == e.id) {
                let same = mine.is_some_and(|c| {
                    horizontal(c.at.point, [at[0], c.at.point[1], at[1]]) <= ai::COVER_ARRIVE_M
                });
                if !(same && e.id > self.me.id) {
                    out.push(at);
                }
            }
        }
        out
    }

    /// Whether the enemy `t` engages the character: it fired within the time a shot shows
    /// its shooter ([`perception::REVEAL_S`]), holds its trigger now, or a round just missed
    /// the character close (`stress`, whoever fired it). What makes a behaviour hidden in
    /// vegetation fire back.
    fn engaged_by(&self, t: &Entity, stress: f64) -> bool {
        self.revealed
            .get(&t.id)
            .is_some_and(|until| *until > self.tick)
            || self.inputs.get(&t.id).is_some_and(|i| i.fire)
            || stress > 0.0
    }

    /// Whether a behaviour hidden in vegetation (`concealed`) fires at `t` it sees in range:
    /// only when the enemy is within the behaviour's `concealed_fire_range_m` or engages it
    /// ([`Mind::engaged_by`]); from cover it fires as it always did.
    fn fires_from(&self, t: &Entity, concealed: bool, stress: f64) -> bool {
        !concealed
            || horizontal(self.me.position, t.position) <= self.behaviour.concealed_fire_range_m
            || self.engaged_by(t, stress)
    }

    /// Whether it stays down behind its cover instead of stepping out: rounds pass close
    /// (`stress`), its launcher has nothing to fire, or it is wounded.
    fn stays_down(&self, stress: f64) -> bool {
        stress >= ai::SUPPRESSED_AT
            || self.out_of_rounds
            || self.health_share() < self.behaviour.wounded_below
    }

    /// The enemy it expects round the cover it is down behind: the one it heard now, nearer than its `close_fight_m` and outside what it sees while it faces the
    /// first of its threats, else the one it expected until [`ai::EXPECT_S`] after it heard him.
    fn expects(&self, ai: &Ai) -> Option<Expected> {
        let hides = ai
            .cover
            .is_some_and(|c| matches!(c.phase, CoverPhase::Hide { .. }) && !c.concealed());
        if !hides {
            return None;
        }
        let towards = |to: [f64; 3]| yaw_towards(self.me.position, to);
        let comes = |at: [f64; 3]| {
            if horizontal(self.me.position, at) > self.behaviour.close_fight_m {
                return false;
            }
            let threats = ai.threats(|id| self.eye_rise(id));
            match (towards(at), threats.first().and_then(|t| towards(t.point))) {
                (Some(there), Some(face)) => {
                    wrap_deg(there - face).abs() > self.behaviour.fov_deg / 2.0
                }
                _ => false,
            }
        };
        match self.heard_enemy.filter(|&at| comes(at)) {
            Some(point) => Some(Expected {
                point,
                left_s: ai::EXPECT_S,
            }),
            None => ai.expects.map(|e| Expected {
                left_s: e.left_s - DT,
                ..e
            }),
        }
        .filter(|e| e.left_s > 0.0)
    }

    /// Where it looks from down behind its cover: to the enemy it expects round it, else
    /// `face`, the threat it hides from.
    fn watches(&self, ai: &Ai, face: f64) -> f64 {
        ai.expects
            .and_then(|e| yaw_towards(self.me.position, e.point))
            .unwrap_or(face)
    }

    /// Whether the enemy it sees is within its `close_fight_m`.
    fn close_by(&self, enemy: Option<&Entity>) -> bool {
        enemy.is_some_and(|t| {
            horizontal(self.me.position, t.position) <= self.behaviour.close_fight_m
        })
    }

    /// Whether it goes on fighting `enemy` from its cover point when its pause is over: nothing
    /// hides it there (`c.open`) and its peek is a step away, which it does not walk to and
    /// back from for nothing. Where it only rises to fire (a low wall) it does rise: down in
    /// the stance of its cover its rounds would go into the wall.
    fn fights_on(&self, c: &InCover, enemy: Option<&Entity>) -> bool {
        c.open
            && enemy.is_some()
            && c.at
                .peek
                .is_none_or(|peek| horizontal(peek, c.at.point) > ai::COVER_ARRIVE_M)
    }

    /// How many of `threats` see its eyes or its chest where it is now, as the cover query
    /// weighs a place ([`cover::sees_body`]); the rays are counted with the query's.
    fn seen_by(&self, threats: &[Threat]) -> usize {
        let body = [
            self.eye(),
            chest(self.me, self.posture(self.me.id), self.place(self.me.id)),
        ];
        let standing = self.moment.standing(self.world, self.index);
        threats
            .iter()
            .filter(|t| {
                let (seen, work) = cover::sees_body(
                    self.world,
                    self.heights,
                    standing,
                    self.me.id,
                    t,
                    body,
                    Some(self.solids),
                );
                self.work.set(self.work.get().plus(work));
                seen
            })
            .count()
    }

    /// Whether it may search for cover in this tick: while any of the tick's lines are left
    /// ([`ai::COVER_RAYS_PER_TICK`]). If not it waits its turn, which its next ask keeps.
    fn may_search(&self, ai: &mut Ai) -> bool {
        if self.cover_rays_left.get() > 0 {
            return true;
        }
        ai.cover_waits_since = Some(self.waits_since.unwrap_or(self.tick));
        false
    }

    /// The best cover in reach that hides it from more of `threats` than `c` does where it was
    /// seen, away from that place; `None` without one.
    fn a_better_cover(&self, threats: &[Threat], c: &InCover) -> Option<InCover> {
        self.cover_candidates(threats, Some(*c), None)
            .into_iter()
            .find(|n| {
                n.reachable == Some(true)
                    && n.protection > c.at.protection
                    && horizontal(n.point, c.at.point) > ai::COVER_ARRIVE_M
            })
            .map(InCover::on_the_way)
    }

    /// Driven far off the cover it hides behind, it is on its way there again, round the
    /// corners; in the leaves it steps back to its place as it hides.
    fn back_on_its_way(&self, c: &mut InCover) {
        if matches!(c.phase, CoverPhase::Hide { .. })
            && !c.concealed()
            && horizontal(self.me.position, c.at.point) > ai::COVER_SIDESTEP_M
        {
            c.phase = CoverPhase::Move {
                left_s: ai::COVER_MOVE_MAX_S,
            };
        }
    }

    /// How long the pause behind its cover lasts that begins now: `hide_s` down there, and the
    /// way back from where it stands.
    fn pause_s(&self, c: &InCover, hide_s: f64) -> f64 {
        let walk = self.me.character().map_or(0.0, |c| c.walk_speed_mps);
        let speed = if walk.is_finite() && walk > 0.0 {
            walk
        } else {
            ai::PEEK_STEP_SPEED_MPS
        };
        let back = horizontal(self.me.position, c.at.point).min(ai::COVER_SIDESTEP_M) / speed;
        if back.is_finite() {
            hide_s + back
        } else {
            hide_s
        }
    }

    /// A tick of the pause behind its cover `c` (not in leaves), with `left` seconds of it left
    /// after this one: back to the cover point, facing the threat, down in the stance `hide`,
    /// and it does not fire. Whether that hides it is judged by the threats' sight of its eyes
    /// and chest, looked at when it is down at the point (at once when it sees an enemy from
    /// there, else every [`ai::COVER_EVAL_TICKS`]) and when the pause ends, so a man on his way
    /// back or out of everybody's view casts next to nothing. `c.at.protection`
    /// becomes what the look found. Seen there, with `moves` it goes to a better cover when one is in reach, at most
    /// `cover_tries` in a row, and else it is in the open (`c.open`): it fights the
    /// enemy it sees (`fight`) from where it is. `c` comes back in its `Move` phase when it
    /// leaves for another cover.
    #[allow(clippy::too_many_arguments)]
    fn pause(
        &self,
        ai: &mut Ai,
        c: &mut InCover,
        threats: &[Threat],
        enemy: Option<&Entity>,
        left: f64,
        (hide, face): (Stance, f64),
        moves: bool,
        fight: &dyn Fn(&Entity) -> Input,
    ) -> (Input, bool) {
        let settled = horizontal(self.me.position, c.at.point) <= ai::COVER_SETTLE_M;
        let looks = self
            .tick
            .wrapping_add(self.me.id.0)
            .is_multiple_of(u64::from(ai::COVER_EVAL_TICKS));
        // On its way down into the stance of its cover it is seen: that says nothing of the
        // cover.
        let down = self.posture(self.me.id).upright <= hide.upright() + STANCE_SETTLED;
        let judges = if c.open {
            looks
        } else {
            left <= 0.0 || (settled && down && (looks || enemy.is_some()))
        };
        if judges {
            let seen = self.seen_by(threats);
            c.at.protection = 1.0 - seen as f64 / threats.len().max(1) as f64;
            if seen == 0 {
                c.open = false;
                ai.cover_tries = 0;
            } else {
                if !c.open && moves && ai.cover_tries < self.behaviour.cover_tries {
                    if !self.may_search(ai) {
                        // It fights from where it is until its turn comes.
                        return (
                            enemy.map_or_else(
                                || self.stand_at(face, hide),
                                |t| in_stance(fight(t), hide),
                            ),
                            false,
                        );
                    }
                    if let Some(better) = self.a_better_cover(threats, c) {
                        ai.cover_tries = ai.cover_tries.saturating_add(1);
                        *c = better;
                        return (self.stand_at(face, hide), false);
                    }
                }
                c.open = true;
            }
        }
        match enemy {
            Some(t) if c.open => (in_stance(fight(t), hide), false),
            _ if settled => (self.stand_at(face, hide), false),
            _ => (
                in_stance(self.step_to(c.at.point, face), hide),
                self.behaviour.path == WalkStyle::Nav,
            ),
        }
    }

    /// An input that goes straight to `to` in any direction while facing `face`, running when
    /// it stands, and slower on the last tick so that it ends on the point.
    fn step_to(&self, to: [f64; 3], face: f64) -> Input {
        let mut input = self.stand(face);
        let (dx, dz) = (to[0] - self.me.position[0], to[2] - self.me.position[2]);
        let d = (dx * dx + dz * dz).sqrt();
        if !d.is_finite() || d <= 0.0 {
            return input;
        }
        input.run = self.stance() == Stance::Stand;
        let a_tick = DT
            * self.me.character().map_or(0.0, |c| {
                if input.run {
                    c.run_speed_mps
                } else {
                    c.walk_speed_mps
                }
            });
        let share = if a_tick.is_finite() && a_tick > d {
            d / a_tick
        } else {
            1.0
        };
        let f = gamecraft_math::yaw_forward(face);
        input.right = (-f.z * dx + f.x * dz) / d * share;
        input.forward = (f.x * dx + f.z * dz) / d * share;
        input
    }

    /// The input of its way to cover at the pace of its own behaviour: standing and running,
    /// whatever stance it was ordered to keep at rest, unless it was ordered to stay low on the
    /// way as well ([`STAY_LOW_TAG`]). On a link (`link`) or standing still it is as it was.
    fn dash(&self, input: Input, link: bool) -> Input {
        if link
            || (input.forward == 0.0 && input.right == 0.0)
            || ordered_stance(self.me).is_none()
            || stays_low(self.me)
        {
            return input;
        }
        Input {
            stance: Stance::Stand,
            stance_height: Stance::Stand.default_height(),
            run: true,
            ..input
        }
    }

    /// Fights from cover ([`crate::cover`]): chooses, keeps or drops a cover and gives the
    /// input of its phase and whether it steers on the mesh; `None` when it has no threat to
    /// hide from, and then it has no cover. It fires from the peek point and goes back behind
    /// its cover after it ([`Mind::pause`]), where it fires only when nothing hides it; hidden
    /// in vegetation, it stays where it is and holds its fire until the enemy is close or
    /// engages it. `engaged_now`: the brain engaged its enemy on
    /// this tick, so a peek it is on gives it [`ai::PEEK_FIRE_S`] of fire before it ducks.
    #[allow(clippy::too_many_arguments)]
    fn take_cover(
        &self,
        brain: &mut Brain,
        enemy: Option<&Entity>,
        error_mrad: f64,
        time_factor: f64,
        steer: Option<&mut Steer>,
        wanted: &mut Option<[f64; 3]>,
        engaged_now: bool,
    ) -> Option<(Input, bool)> {
        let b = self.behaviour;
        let ai = brain.ai.as_mut()?;
        let threats = ai.threats(|id| self.eye_rise(id));
        let Some(first) = threats.first().copied() else {
            ai.cover = None;
            ai.cover_eval_in = 0;
            ai.cover_tries = 0;
            return None;
        };
        let peeking = ai
            .cover
            .is_some_and(|c| matches!(c.phase, CoverPhase::Peek { .. }));
        // An enemy it sees came close to the cover it reached: it stays there and fights.
        let close = self.close_by(enemy)
            && ai
                .cover
                .is_some_and(|c| matches!(c.phase, CoverPhase::Hide { .. }) && !c.concealed());
        if ai.cover_eval_in == 0 && !peeking && !close && self.may_search(ai) {
            let ticks = f64::from(ai::COVER_EVAL_TICKS) * time_factor;
            ai.cover_eval_in = if ticks.is_finite() && ticks >= 1.0 {
                (ticks.round().min(f64::from(u32::MAX)) as u32).max(1)
            } else {
                ai::COVER_EVAL_TICKS
            };
            self.choose_cover(ai, &threats);
        } else {
            ai.cover_eval_in = ai.cover_eval_in.saturating_sub(1);
        }
        let stress = ai.stress;
        let concealed = ai.cover.is_some_and(|c| c.concealed());
        if ai.cover.is_none() && ai.cover_waits_since.is_some() {
            let engaging = matches!(brain.state, BrainState::Engage { .. });
            return Some((
                self.until_its_turn(enemy, &first, engaging, error_mrad),
                false,
            ));
        }
        let mut c = ai.cover?;
        // Down at its cover in the stance that cover needs: a fallen trunk's (it rises to fire).
        let hide = self.hide_stance(&c.at);
        let face = yaw_towards(self.me.position, first.point).unwrap_or(self.me.rotation_y_deg);
        let at = |p: [f64; 3], within: f64| horizontal(self.me.position, p) <= within;
        let engaging = matches!(brain.state, BrainState::Engage { .. });
        let fight = |t: &Entity| {
            let fire = engaging
                && horizontal(self.me.position, t.position) <= b.engage_range_m
                && self.fires_from(t, concealed, stress);
            self.aim(t, fire, error_mrad)
        };
        let hide_s = ai::HIDE_S * time_factor;
        let mesh = b.path == WalkStyle::Nav;
        // Stepping out of cover and back: sideways, facing the threat.
        let stepping = |to: [f64; 3]| (self.sidestep(to, face, true), mesh);
        // The way to the cover: round its corners as the behaviour asks for the mesh, like any
        // other way it walks.
        let walking = |to: [f64; 3], steer: Option<&mut Steer>, wanted: &mut Option<[f64; 3]>| {
            let (input, link) = self.head_for(to, true, steer, wanted);
            let input = self.dash(input, link.is_some());
            let steering = b.path == WalkStyle::Nav
                && (input.forward != 0.0 || input.right != 0.0)
                && link.is_none();
            (input, steering)
        };
        let stays_down = self.stays_down(stress);
        self.back_on_its_way(&mut c);
        let (input, steering, phase) = match c.phase {
            CoverPhase::Move { left_s } => {
                let left = left_s - DT;
                if left <= 0.0 {
                    ai.cover = None;
                    ai.cover_eval_in = 0;
                    return None;
                }
                let corners: Vec<[f64; 3]> = c.at.via.into_iter().flatten().collect();
                while let Some(&corner) = corners.get(usize::from(c.via_passed)) {
                    if !at(corner, ai::CORNER_ARRIVE_M) {
                        break;
                    }
                    c.via_passed = c.via_passed.saturating_add(1);
                }
                match corners.get(usize::from(c.via_passed)) {
                    Some(&corner) => {
                        let (input, steering) = walking(corner, steer, wanted);
                        (input, steering, CoverPhase::Move { left_s: left })
                    }
                    None if at(c.at.point, ai::COVER_ARRIVE_M) => (
                        self.stand_at(face, hide),
                        false,
                        CoverPhase::Hide { left_s: hide_s },
                    ),
                    None => {
                        let (input, steering) = walking(c.at.point, steer, wanted);
                        (input, steering, CoverPhase::Move { left_s: left })
                    }
                }
            }
            CoverPhase::Hide { left_s } if !concealed => {
                let left = left_s - DT;
                let down = (hide, self.watches(ai, face));
                let (input, steering) =
                    self.pause(ai, &mut c, &threats, enemy, left, down, !close, &fight);
                let phase = if matches!(c.phase, CoverPhase::Move { .. }) {
                    c.phase
                } else if ai.cover_waits_since.is_some() {
                    // Seen there and waiting its turn to search: it asks again next tick.
                    CoverPhase::Hide {
                        left_s: left.max(DT),
                    }
                } else if left > 0.0 {
                    CoverPhase::Hide { left_s: left }
                } else if stays_down
                    || c.at.peek.is_none()
                    || self.fights_on(&c, enemy)
                    || (enemy.is_none() && ai.expects.is_some())
                {
                    CoverPhase::Hide { left_s: hide_s }
                } else {
                    // The peek lasts what it takes to spot the first threat from where it steps
                    // out, to react and to fire.
                    CoverPhase::Peek {
                        left_s: self.peek_s(ai, &c, &first, !engaging, time_factor),
                    }
                };
                (input, steering, phase)
            }
            // Concealed in the leaves it does not step out to peek: it waits there.
            CoverPhase::Hide { left_s } => {
                let (input, steering) = if !at(c.at.point, 2.0 * ai::COVER_ARRIVE_M)
                    && horizontal(self.me.position, c.at.point) <= ai::COVER_SIDESTEP_M
                {
                    stepping(c.at.point)
                } else if !at(c.at.point, 2.0 * ai::COVER_ARRIVE_M) {
                    walking(c.at.point, steer, wanted)
                } else {
                    // It fights from the leaves, down in the stance its cover asks for.
                    (
                        enemy.map_or_else(
                            || self.stand_at(face, hide),
                            |t| in_stance(fight(t), hide),
                        ),
                        false,
                    )
                };
                let left = left_s - DT;
                let phase = if left > 0.0 {
                    CoverPhase::Hide { left_s: left }
                } else {
                    CoverPhase::Hide { left_s: hide_s }
                };
                (input, steering, phase)
            }
            CoverPhase::Peek { left_s } => {
                let peek = c.at.peek.unwrap_or(c.at.point);
                // On its way to the peek, or stopped short of seeing from it: on to the point,
                // down in the stance of its cover until it is there, where it rises to fire.
                let (input, steering) = match enemy {
                    Some(t) if at(peek, ai::COVER_ARRIVE_M) => (fight(t), false),
                    // There, and no enemy in view from down in the stance its cover asked for
                    // (a lying body behind a fallen trunk sees nothing over the wood): it
                    // rises into the stance it was ordered to, to look and to fire from
                    // there as it does for an enemy it sees; ordered lower, it stays down.
                    // Until 2026-12-09 it waited for an enemy only a standing body could see,
                    // and never rose.
                    None if at(peek, ai::COVER_ARRIVE_M) && hide != self.stance() => {
                        (self.stand(face), false)
                    }
                    _ => {
                        let (input, steering) = stepping(peek);
                        (in_stance(input, hide), steering)
                    }
                };
                // It has spotted its enemy at the peek: it fires from there for the fire time
                // of a peek before it ducks, whatever is left of the peek.
                let left_s = if engaged_now && at(peek, ai::COVER_ARRIVE_M) {
                    left_s.max(ai::PEEK_FIRE_S)
                } else {
                    left_s
                };
                let left = left_s - DT;
                let phase = if left > 0.0 && !stays_down {
                    CoverPhase::Peek { left_s: left }
                } else {
                    c.open = false;
                    CoverPhase::Hide {
                        left_s: self.pause_s(&c, hide_s),
                    }
                };
                (input, steering, phase)
            }
        };
        c.phase = phase;
        ai.cover = Some(c);
        Some((input, steering))
    }

    /// What it does in the open without a cover while it waits its turn to search for one: it
    /// fires back at an enemy it sees in range, and else it goes down on a knee and looks to
    /// where the first threat is. It neither walks on in the threat's sight nor stands in it.
    fn until_its_turn(
        &self,
        enemy: Option<&Entity>,
        first: &Threat,
        engaging: bool,
        error_mrad: f64,
    ) -> Input {
        let in_range =
            |t: &&Entity| horizontal(self.me.position, t.position) <= self.behaviour.engage_range_m;
        match enemy.filter(in_range) {
            Some(t) if engaging => self.aim(t, true, error_mrad),
            _ => {
                let face =
                    yaw_towards(self.me.position, first.point).unwrap_or(self.me.rotation_y_deg);
                let low = match self.stance() {
                    Stance::Prone => Stance::Prone,
                    _ => Stance::Crouch,
                };
                self.stand_at(face, low)
            }
        }
    }

    /// How long the peek it begins now lasts ([`ai::peek_s`]): the step from where it stands
    /// to its peek point, counted at its walking speed; the time to spot the first threat
    /// from what it knows of it, where the peek point looks at it, within the range the light,
    /// the mist and the rain leave; its reaction time (`reacting`: one that engages already
    /// has waited it); then the fire after.
    fn peek_s(
        &self,
        ai: &Ai,
        c: &InCover,
        first: &Threat,
        reacting: bool,
        time_factor: f64,
    ) -> f64 {
        let peek = c.at.peek.unwrap_or(c.at.point);
        let knowledge = first.entity.map_or(0.0, |id| ai.knows(id));
        ai::peek_s(
            self.behaviour,
            knowledge,
            self.sight().effective_range_m(self.behaviour.view_range_m),
            horizontal(peek, first.point),
            horizontal(self.me.position, peek),
            self.me.character().map_or(0.0, |c| c.walk_speed_mps),
            reacting,
            time_factor,
        )
    }

    /// Asks for cover against `threats` ([`crate::cover`]) and keeps, changes or drops the
    /// behaviour's cover ([`ai::keep_or_switch`]).
    fn choose_cover(&self, ai: &mut Ai, threats: &[Threat]) {
        let found = self.cover_candidates(threats, ai.cover, None);
        ai.cover = ai::keep_or_switch(ai.cover, &found, self.behaviour.concealment_weight);
    }

    /// The cover query ([`crate::cover::evaluate`]) for this character against `threats`,
    /// with its friends where they stand and the covers they chose (`mine`: its own), best
    /// first; nothing for a character without a `character` component. With `towards` (the
    /// next cover of a team's bound) the query also checks the way to and the peek of the
    /// candidates that lie most towards it ([`CoverAsk::towards`]).
    fn cover_candidates(
        &self,
        threats: &[Threat],
        mine: Option<InCover>,
        towards: Option<[f64; 3]>,
    ) -> Vec<cover::CoverPoint> {
        let Some(character) = self.me.character() else {
            return Vec::new();
        };
        let posture = self.posture(self.me.id);
        let friends = self.friends(mine);
        let ask = CoverAsk {
            me: Some(self.me.id),
            feet: self.me.position,
            height_m: posture.collider_height(character),
            chest_m: posture.chest([0.0; 3], 0.0, character)[1],
            eye_m: posture.eye_height(character),
            radius_m: character.radius_m,
            search_m: self.behaviour.cover_search_m,
            threats,
            friends: &friends,
            concealment_weight: self.behaviour.concealment_weight,
            towards,
            upright: posture.upright,
            // In a seat that says where its eyes are, where it sits is weighed as it sits.
            seated: crate::seats::seated_body_of(self.world, self.bodies, self.me.id),
        };
        let mut work = cover::CoverWork::ZERO;
        let found = cover::evaluate(
            self.world,
            self.heights,
            Some(self.moment.standing(self.world, self.index)),
            self.solids,
            self.plants,
            &ask,
            &mut work,
        );
        self.work.set(self.work.get().plus(work));
        self.cover_rays_left
            .set(self.cover_rays_left.get().saturating_sub(work.rays));
        found
    }

    /// Whether a member on its way to the cover of its bound keeps it: while that cover
    /// still protects from as many threats as a bound needs ([`teams::BOUND_MIN_PROTECTION`]),
    /// judged as the query sees it now; a cover the query no longer lists keeps what it was
    /// chosen with.
    fn keeps_bound(&self, threats: &[Threat], current: &InCover) -> bool {
        let found = self.cover_candidates(threats, Some(*current), None);
        found
            .iter()
            .find(|c| horizontal(c.point, current.at.point) <= ai::COVER_ARRIVE_M)
            .map_or(current.at.protection, |c| c.protection)
            >= teams::BOUND_MIN_PROTECTION
    }

    /// Whether a cover of the team ([`Mind::a_team_cover`]) that protects from as many
    /// threats as a bound needs is in the member's reach, for one that stands or goes for
    /// a cover that is not one.
    fn has_team_cover(&self, threats: &[Threat], mine: Option<InCover>) -> bool {
        let first = threats.first().map(|t| t.point);
        self.cover_candidates(threats, mine, first).iter().any(|c| {
            c.reachable == Some(true)
                && c.protection >= teams::BOUND_MIN_PROTECTION
                && self.a_team_cover(c, first)
        })
    }

    /// A cover to take as a team in contact, or to bound to: the candidate rings a solid and
    /// lies at least [`teams::BOUND_BEHIND_M`] behind the solid's centre as the first threat
    /// sees it ([`cover::shelter_m`]); that it is protected, by that solid or by a row beyond,
    /// is asked separately. A point on the enemy's side of a wall is protected too where a
    /// further row shades it, and by progress it comes first: a bound there is a bound past the
    /// row into the open; one beside the end of a wall is sheltered by it, but is no place of
    /// the row (2026-12-07).
    fn a_team_cover(&self, c: &cover::CoverPoint, threat: Option<[f64; 3]>) -> bool {
        c.around.is_some()
            && threat.is_some_and(|t| {
                cover::shelter_m(self.world, self.solids, c, t)
                    .is_some_and(|s| s >= teams::BOUND_BEHIND_M)
            })
    }

    /// Asks for cover for a member of a team in contact, for its part ([`crate::teams`]).
    /// Not `towards`, while the team takes cover or for a holder without a cover: behind a
    /// solid, on its far side ([`Mind::a_team_cover`]) and protecting from at least
    /// [`teams::BOUND_MIN_PROTECTION`] of the threats, ranked by what taking cover needs
    /// (2026-12-07): the nearest that no team mate stands on or is going to
    /// ([`teams::BOUND_FRIEND_M`]), of equal length of the way the better protecting and the
    /// better by score; where a friend is on every one, the nearest all the same. Chosen, it
    /// is kept while it protects ([`Mind::keeps_bound`]); a cover that is not one (where it
    /// stands in the shade of a far row, a bush) is left for one as soon as the team has one
    /// in reach; where none is, the cycle's own choice among all. `towards`: the next cover of
    /// a **bound**, ranked by what bounding needs (2026-12-07): among the covers to bound to
    /// that the member can reach, that protect from at least [`teams::BOUND_MIN_PROTECTION`]
    /// of the threats and lie at least [`ARRIVE_M`] on towards the first threat, and that no
    /// team mate stands on or is going to ([`teams::BOUND_FRIEND_M`]), the one with the most
    /// progress towards it; of equal progress the shorter way (the length of the way is the
    /// exposure of a bound: between two covers nothing hides), of equal length the better
    /// score. A cover to bound to is a place behind a solid ([`Mind::a_team_cover`]) or a
    /// place the relief of the terrain hides ([`cover::CoverPoint::hidden_by_the_relief`],
    /// 2026-12-11: dead ground behind a rise as the threat sees it; before, only a solid's
    /// place was, and a member without one ahead held behind the cover it had for the rest of
    /// the fight); a place the relief hides only where the bound closes on the threat by at
    /// least half the length of its way (dead ground runs along a fold: by progress alone the
    /// team shuttled along it). Without such a cover, it holds where it is when that still
    /// protects from as many threats (nothing to bound to), else it takes the best protecting
    /// cover it can reach that is not where it stands (one to bound to first); without one,
    /// what it has. The
    /// query is asked with the threat as the place to make progress towards, so that the way
    /// to and the peek of the covers that gain ground towards it are looked for too
    /// ([`CoverAsk::towards`]): ranked by score alone, the nearest covers took the whole
    /// budget, a row of cover ahead was never checked (a team could not bound through two
    /// rows), and the points behind a member's own wall, crowded in the score, went unchecked
    /// too. A member fires from a peek of its cover, as out of a team
    /// ([`Mind::take_cover`]): a cover is a place no threat sees, so none can be fired from
    /// without stepping out (until 2026-12-06 only the chest had to be hidden, and a member
    /// behind a low wall was "in cover" with its eyes over the top).
    fn choose_team_cover(&self, ai: &mut Ai, threats: &[Threat], towards: bool) {
        let first = threats.first().map(|t| t.point);
        let found = self.cover_candidates(threats, ai.cover, first);
        let moving_to = InCover::on_the_way;
        let a_team_cover = |c: &cover::CoverPoint| self.a_team_cover(c, first);
        // A cover to bound to: behind a solid, or hidden by the relief of the terrain
        // (2026-12-11).
        let a_bound_cover = |c: &cover::CoverPoint| a_team_cover(c) || c.hidden_by_the_relief();
        let weight = self.behaviour.concealment_weight;
        if !towards {
            // Ranked by what taking cover needs (2026-12-07): the nearest cover of the team
            // it can reach that no team mate stands on or is going to; where a friend is on
            // every one, the nearest all the same. By score, whose crowding is soft, a member
            // whose own wall had just been taken walked along the row to an uncrowded point
            // ten metres off while the corner of its own wall stood free.
            let friends = self.friends(ai.cover);
            let free = |c: &cover::CoverPoint| {
                friends
                    .iter()
                    .all(|f| horizontal(c.point, [f[0], c.point[1], f[1]]) > teams::BOUND_FRIEND_M)
            };
            // (a friend is on it, length of the way, protection, score)
            let mut best: Option<(bool, f64, f64, f64, cover::CoverPoint)> = None;
            for c in found
                .iter()
                .filter(|c| {
                    c.reachable == Some(true) && c.protection >= teams::BOUND_MIN_PROTECTION
                })
                .filter(|c| a_team_cover(c))
            {
                let key = (!free(c), c.distance_m, -c.protection, -c.score);
                if best.as_ref().is_none_or(|b| key < (b.0, b.1, b.2, b.3)) {
                    best = Some((key.0, key.1, key.2, key.3, *c));
                }
            }
            let best = best.map(|(_, _, _, _, c)| c);
            let kept = ai.cover;
            let at_one = kept.is_some_and(|c| a_team_cover(&c.at));
            ai.cover = match (best, kept) {
                (Some(c), None) => Some(moving_to(c)),
                (Some(c), Some(_)) if !at_one => Some(moving_to(c)),
                (_, _) => ai::keep_or_switch(kept, &found, weight),
            };
            return;
        }
        let here = self.me.position;
        let at_here = |c: &cover::CoverPoint| horizontal(here, c.point) <= ai::COVER_ARRIVE_M;
        // Progress is measured along the bearing from here to the first threat, not as the
        // distance closed to the place it is seen at (2026-12-07): that favoured every step in
        // on the place, the members converged on it and two chose walls beside each other. On
        // the bearing, to the decimetre, a diagonal bound of 15 m still beat one straight
        // ahead of 10 m: so it is counted in steps ([`teams::BOUND_BAND_M`]) below, and of the
        // covers that gain as much the shorter way wins. With the threat where it stands
        // there is no bearing, and nothing is progress.
        let bearing = first
            .and_then(|t| cover::bearing(here, t))
            .unwrap_or([0.0, 0.0]);
        let progress_of =
            |p: [f64; 3]| (p[0] - here[0]) * bearing[0] + (p[2] - here[2]) * bearing[1];
        // Not where a friend stands or is going: a cover is for one. Nor one whose peek is
        // where a friend stands or is going ([`ai::COVER_ARRIVE_M`]: the peek is where its
        // holder stands to fire, and two on one spot stand in each other's way; two covers
        // four metres apart have peeks a metre and a half apart, and are two covers)
        // (2026-12-07).
        let friends = self.friends(ai.cover);
        let clear_of_friends = |p: [f64; 3], within: f64| {
            friends
                .iter()
                .all(|f| horizontal(p, [f[0], p[1], f[1]]) > within)
        };
        let free = |c: &cover::CoverPoint| {
            clear_of_friends(c.point, teams::BOUND_FRIEND_M)
                && c.peek
                    .is_none_or(|p| clear_of_friends(p, ai::COVER_ARRIVE_M))
        };
        let reachable =
            |c: &cover::CoverPoint| c.reachable == Some(true) && c.protection > 0.0 && !at_here(c);
        // (step of progress, way, score, candidate): the most progress in steps of
        // [`teams::BOUND_BAND_M`], of equal step the shorter way, of equal length the better
        // score. To the decimetre, "the most progress" took a diagonal bound of 15 m over one
        // straight ahead of 10 m (2026-12-07).
        let band = |p: f64| (p / teams::BOUND_BAND_M).floor();
        let mut best: Option<(f64, f64, f64, cover::CoverPoint)> = None;
        for c in found
            .iter()
            .filter(|c| c.reachable == Some(true) && c.protection >= teams::BOUND_MIN_PROTECTION)
            .filter(|c| a_bound_cover(c))
            .filter(|c| free(c))
        {
            let progress = progress_of(c.point);
            // A bound along the relief closes on the threat by at least half the length of
            // its way (2026-12-11): dead ground runs along a fold, and by progress alone a
            // member shuttled from one end of the last fold to the other for a metre and a
            // half of bearing. A solid's place is the row's, and a bound along it gains a
            // place to fire from.
            let worth_the_way = !c.hidden_by_the_relief() || 2.0 * progress >= c.distance_m;
            if progress.is_nan() || progress < ARRIVE_M || !worth_the_way {
                continue;
            }
            let step = band(progress);
            let better = best.as_ref().is_none_or(|(s, way, score, _)| {
                step > *s
                    || (step == *s
                        && (c.distance_m < *way || (c.distance_m == *way && c.score > *score)))
            });
            if better {
                best = Some((step, c.distance_m, c.score, *c));
            }
        }
        let stands = found
            .iter()
            .find(|c| c.source == cover::CoverSource::Here && at_here(c))
            .copied();
        let here_protects = stands.is_some_and(|c| c.protection >= teams::BOUND_MIN_PROTECTION);
        let other = || {
            found
                .iter()
                .find(|c| reachable(c) && a_bound_cover(c))
                .or_else(|| found.iter().find(|c| reachable(c)))
                .map(|c| moving_to(*c))
        };
        let hide_s = ai::HIDE_S * ai::time_factor(self.behaviour.skill);
        let hiding = |at: cover::CoverPoint| InCover {
            at,
            via_passed: 0,
            phase: CoverPhase::Hide { left_s: hide_s },
            open: false,
        };
        let kept = ai.cover;
        let (cover, walked_again) = match best {
            Some((_, _, _, c)) => (Some(moving_to(c)), true),
            None if here_protects => (stands.map(hiding), false),
            None => match other() {
                Some(c) => (Some(c), true),
                None => (
                    ai::keep_or_switch(kept, &found, self.behaviour.concealment_weight),
                    true,
                ),
            },
        };
        ai.cover = cover;
        // A cover kept from before the bound is walked to again from the start.
        if let Some(c) = ai.cover.as_mut()
            && walked_again
        {
            c.phase = CoverPhase::Move {
                left_s: ai::COVER_MOVE_MAX_S,
            };
            c.via_passed = 0;
        }
    }

    /// In contact, a member of a team with the cover numbers does what its half does
    /// (`docs/design/ai.md`, *Teams*): while the team takes cover, and a holding one without
    /// a cover, goes to a cover behind a solid that shelters it
    /// ([`Mind::choose_team_cover`]); a moving one (its half this step) bounds from cover to
    /// cover towards the first threat it knows. Down behind a cover it hides
    /// [`ai::HIDE_S`], then peeks as out of a team ([`Mind::take_cover`]: steps out, spots,
    /// fires for the fire time of a peek, ducks), and when the peek is over a moving one goes
    /// on to the next cover, as does one with nothing to peek from where it is; a holding
    /// one peeks again. A holder keeps the cover it has and chooses no other, but one on its
    /// way when its step ends goes on to the cover it is bound for, which it keeps while it
    /// still protects ([`Mind::keeps_bound`]); without the cover numbers, or without a threat
    /// known, it holds where it is. `engaged_now`: the brain engaged its enemy on this tick,
    /// so a peek it is on gives it [`ai::PEEK_FIRE_S`] of fire before it ducks. The second of
    /// the pair is whether it steers on the mesh.
    #[allow(clippy::too_many_arguments)]
    fn overwatch(
        &self,
        brain: &mut Brain,
        enemy: Option<&Entity>,
        error_mrad: f64,
        time_factor: f64,
        steer: Option<&mut Steer>,
        wanted: &mut Option<[f64; 3]>,
        engaged_now: bool,
    ) -> (Input, bool) {
        let b = self.behaviour;
        let (moving, taking) = self.team().map_or((false, false), |t| {
            let taking = matches!(t.mind.overwatch, Overwatch::TakeCover { .. });
            let moving = taking
                || t.mind.overwatch.moving_half() == Some(u8::try_from(t.index % 2).unwrap_or(0));
            (moving, taking)
        });
        let engaging = matches!(brain.state, BrainState::Engage { .. });
        let stress = brain.ai.as_ref().map_or(0.0, |a| a.stress);
        let concealed = brain
            .ai
            .as_ref()
            .is_some_and(|a| a.cover.is_some_and(|c| c.concealed()));
        let fight = |t: &Entity| {
            let fire = engaging
                && horizontal(self.me.position, t.position) <= b.engage_range_m
                && self.fires_from(t, concealed, stress);
            self.aim(t, fire, error_mrad)
        };
        let threats = brain
            .ai
            .as_ref()
            .map(|ai| ai.threats(|id| self.eye_rise(id)))
            .unwrap_or_default();
        let first = threats.first().map(|t| t.point);
        let face = |threat: Option<[f64; 3]>| {
            threat.map_or(self.me.rotation_y_deg, |p| {
                yaw_towards(self.me.position, p).unwrap_or(self.me.rotation_y_deg)
            })
        };
        let ordered = self.stance();
        let hold = |enemy: Option<&Entity>, stance: Stance| {
            (
                enemy.map_or_else(
                    || self.stand_at(face(first), stance),
                    |t| in_stance(fight(t), stance),
                ),
                false,
            )
        };
        let Some(ai) = brain.ai.as_mut() else {
            return hold(enemy, ordered);
        };
        if b.cover_search_m <= 0.0 || first.is_none() {
            ai.cover = None;
            ai.cover_eval_in = 0;
            return hold(enemy, ordered);
        }
        let at = |p: [f64; 3], within: f64| horizontal(self.me.position, p) <= within;
        let hide_s = ai::HIDE_S * time_factor;
        let mesh = b.path == WalkStyle::Nav;
        let walking = |to: [f64; 3], steer: Option<&mut Steer>, wanted: &mut Option<[f64; 3]>| {
            let (input, link) = self.head_for(to, true, steer, wanted);
            let input = self.dash(input, link.is_some());
            let steering = mesh && (input.forward != 0.0 || input.right != 0.0) && link.is_none();
            (input, steering)
        };
        // Stepping out of cover and back: sideways, facing the threat.
        let stepping = |to: [f64; 3]| (self.sidestep(to, face(first), true), mesh);
        let holding = !moving;
        let down = ai
            .cover
            .is_some_and(|c| !matches!(c.phase, CoverPhase::Move { .. }));
        // As the cycle does, it asks for cover in turn. A holder keeps what it has (without
        // a cover it takes one), and so does a member down behind its cover until its peek is
        // over; one on its way to a cover of the team keeps it while it still protects (a new
        // threat may see it): the cycle's keep-or-change would have it turn back to the
        // nearest point that protects, which with cover in depth is the ground it just left,
        // in the shade of the row ahead (2026-12-07). While the team takes cover, a cover
        // that is not one of the team's is left for one as soon as there is one in reach.
        // Without a cover, when it is its half's turn, the next cover towards the threat.
        if ai.cover_eval_in == 0 && !down && (!holding || ai.cover.is_none()) && self.may_search(ai)
        {
            let ticks = f64::from(ai::COVER_EVAL_TICKS) * time_factor;
            ai.cover_eval_in = if ticks.is_finite() && ticks >= 1.0 {
                (ticks.round().min(f64::from(u32::MAX)) as u32).max(1)
            } else {
                ai::COVER_EVAL_TICKS
            };
            let stray = |c: &InCover| {
                taking
                    && !self.a_team_cover(&c.at, first)
                    && self.has_team_cover(&threats, ai.cover)
            };
            let keeps = ai
                .cover
                .as_ref()
                .is_some_and(|c| self.keeps_bound(&threats, c) && !stray(c));
            if !keeps && ai.cover.is_some() {
                ai.cover = None;
                ai.cover_eval_in = 0;
            } else if ai.cover.is_none() {
                self.choose_team_cover(ai, &threats, moving && !taking);
            }
        } else {
            ai.cover_eval_in = ai.cover_eval_in.saturating_sub(1);
        }
        let Some(mut c) = ai.cover else {
            if ai.cover_waits_since.is_some()
                && let Some(first) = threats.first()
            {
                return (
                    self.until_its_turn(enemy, first, engaging, error_mrad),
                    false,
                );
            }
            return hold(enemy, ordered);
        };
        // Down at its cover in the stance that cover needs: a fallen trunk's.
        let hide = self.hide_stance(&c.at);
        let peeking = matches!(c.phase, CoverPhase::Peek { .. });
        let stays_down = self.stays_down(stress);
        self.back_on_its_way(&mut c);
        let (input, steering, phase) = match c.phase {
            // On its way when its half's step ends, it goes on to the cover it is bound for:
            // a bound once begun is finished, not stopped in the open (2026-12-07; before, a
            // holder stood where the step caught it until its turn came again).
            CoverPhase::Move { left_s } => {
                let left = left_s - DT;
                if left <= 0.0 {
                    ai.cover = None;
                    ai.cover_eval_in = 0;
                    return hold(enemy, ordered);
                }
                let corners: Vec<[f64; 3]> = c.at.via.into_iter().flatten().collect();
                while let Some(&corner) = corners.get(usize::from(c.via_passed)) {
                    if !at(corner, ai::CORNER_ARRIVE_M) {
                        break;
                    }
                    c.via_passed = c.via_passed.saturating_add(1);
                }
                match corners.get(usize::from(c.via_passed)) {
                    Some(&corner) => {
                        let (input, steering) = walking(corner, steer, wanted);
                        (input, steering, CoverPhase::Move { left_s: left })
                    }
                    None if at(c.at.point, ai::COVER_ARRIVE_M) => (
                        hold(enemy.filter(|_| concealed), hide).0,
                        false,
                        CoverPhase::Hide { left_s: hide_s },
                    ),
                    None => {
                        let (input, steering) = walking(c.at.point, steer, wanted);
                        (input, steering, CoverPhase::Move { left_s: left })
                    }
                }
            }
            phase => {
                let left_s = phase.left_s();
                // Down behind its cover it does not fire, unless nothing hides it there; a
                // team mate keeps the cover it has. At the peek it fires when it sees its
                // enemy; hidden in the leaves, from there.
                let (input, steering) = match phase {
                    CoverPhase::Peek { .. } => {
                        let peek = c.at.peek.unwrap_or(c.at.point);
                        // Down in the stance of its cover until it is at the peek.
                        match enemy {
                            Some(t) if at(peek, ai::COVER_ARRIVE_M) => (fight(t), false),
                            _ => {
                                let (input, steering) = stepping(peek);
                                (in_stance(input, hide), steering)
                            }
                        }
                    }
                    _ if !concealed => {
                        let down = (hide, self.watches(ai, face(first)));
                        let left = left_s - DT;
                        self.pause(ai, &mut c, &threats, enemy, left, down, false, &fight)
                    }
                    _ if at(c.at.point, 2.0 * ai::COVER_ARRIVE_M) => hold(enemy, hide),
                    _ if at(c.at.point, ai::COVER_SIDESTEP_M) => stepping(c.at.point),
                    _ => walking(c.at.point, steer, wanted),
                };
                // It has spotted its enemy at the peek: it fires from there for the fire
                // time of a peek before it ducks, as the cycle does.
                let left_s = if peeking
                    && engaged_now
                    && at(c.at.peek.unwrap_or(c.at.point), ai::COVER_ARRIVE_M)
                {
                    left_s.max(ai::PEEK_FIRE_S)
                } else {
                    left_s
                };
                let left = left_s - DT;
                if left > 0.0 && !stays_down {
                    (input, steering, phase.with_left(left))
                } else {
                    match phase {
                        // Nothing hides it there and it has an enemy in view: it fights on.
                        CoverPhase::Hide { .. } if holding && self.fights_on(&c, enemy) => {
                            (input, steering, CoverPhase::Hide { left_s: hide_s })
                        }
                        // The pause is over: it peeks before it goes on. Concealed, it does
                        // not step out of the leaves: it waits.
                        CoverPhase::Hide { .. }
                            if c.at.peek.is_some() && !stays_down && !concealed =>
                        {
                            let first = threats.first().copied();
                            let left_s = first.map_or(left_s, |first| {
                                self.peek_s(ai, &c, &first, !engaging, time_factor)
                            });
                            (input, steering, CoverPhase::Peek { left_s })
                        }
                        // The peek is over: a holder ducks back and peeks again.
                        CoverPhase::Peek { .. } if holding => {
                            c.open = false;
                            let left_s = self.pause_s(&c, hide_s);
                            (input, steering, CoverPhase::Hide { left_s })
                        }
                        // Staying down, concealed, or a holder with nothing to peek from: down
                        // for another pause.
                        CoverPhase::Hide { .. } if holding || concealed || stays_down => {
                            (input, steering, CoverPhase::Hide { left_s: hide_s })
                        }
                        // A moving one whose peek is over, or that has nothing to peek from
                        // at this cover (it cannot fire from here: it would wait for ever):
                        // on to the next cover towards the threat.
                        _ => {
                            ai.cover = None;
                            ai.cover_eval_in = 0;
                            return hold(enemy, ordered);
                        }
                    }
                }
            }
        };
        c.phase = phase;
        ai.cover = Some(c);
        (input, steering)
    }

    /// How far above where it last knew the enemy `id` (its chest) the enemy's eyes are:
    /// what a behaviour adds to that place to judge its cover from where the enemy sees
    /// ([`cover::Threat`]). A standing character's ([`ai::eye_rise`]): the enemy seen
    /// crouched, its eyes are lower than this; judged as standing, since a behaviour does not
    /// remember a posture. Of one seated in a seat that says where its eyes are, its seated
    /// eyes' ([`ai::eye_rise_in`]; since 2026-12-09).
    fn eye_rise(&self, id: EntityId) -> f64 {
        ai::eye_rise_in(self.world, self.bodies, id)
    }

    /// Whether a patrol on its route stands this tick to look, and which way (`Some(None)`
    /// keeps its facing): a wary one (`wary`) pausing at a corner or on hearing a shot
    /// ([`crate::patrol::Patrol::pause`]); `None` without the numbers or when it walks on.
    fn patrol_pause(&self, brain: &mut Brain, wary: bool) -> Option<Option<f64>> {
        let home = self.home(brain);
        let ai = brain.ai.as_mut()?;
        let look_at = ai.patrol.looks_at(ai);
        ai.patrol.pause(
            self.behaviour,
            wary,
            self.me.position,
            home,
            brain.waypoint,
            look_at,
        )
    }

    /// Where its eyes are: as the simulation has them where its own weapon fires from
    /// ([`crate::seats::fitted_seat_eye_of`], [`crate::Sim::bore`]): over the cushion of the
    /// seat it sits in when it has one (since 2026-12-09), else where its posture puts them
    /// over where it stands. Not [`crate::Sim::eye`]: in a seat with an `eye` and no
    /// `cushion` its round still leaves from a standing body's eyes over the seat's base,
    /// and it aims from nowhere else.
    fn eye(&self) -> [f64; 3] {
        self.me.character().map_or(self.me.position, |c| {
            crate::seats::fitted_seat_eye_of(self.world, self.bodies, self.me.id).unwrap_or_else(
                || {
                    self.posture(self.me.id)
                        .eye(self.me.position, self.me.rotation_y_deg, c)
                },
            )
        })
    }

    /// Where its launcher fires from: its eye, `sight_height_m` lower with a sight.
    fn bore(&self) -> [f64; 3] {
        let eye = self.eye();
        if self.sight_height_m > 0.0 {
            [eye[0], eye[1] - self.sight_height_m, eye[2]]
        } else {
            eye
        }
    }

    /// Where it goes back to: its route's next point, or its post.
    fn home(&self, brain: &Brain) -> [f64; 3] {
        match (
            self.behaviour.mode,
            self.behaviour.route.get(brain.waypoint),
        ) {
            (BehaviourMode::Patrol, Some(&[x, z])) => [x, self.me.position[1], z],
            _ => brain.post,
        }
    }

    /// Whether it is a guard set to stay (`docs/design/ai.md`, *A post is held*): it neither
    /// searches (`search_s` 0) nor looks for cover (`cover_search_m` 0), so nothing it sees or
    /// hears takes it off its post. It turns, changes stance and fires from there.
    fn holds_its_post(&self) -> bool {
        let b = self.behaviour;
        b.mode == BehaviourMode::Guard && b.search_s <= 0.0 && b.cover_search_m <= 0.0
    }

    /// An input that walks (or runs) towards `to`.
    pub(crate) fn go(&self, to: [f64; 3], run: bool) -> Input {
        match yaw_towards(self.me.position, to) {
            Some(yaw_deg) => Input {
                forward: 1.0,
                // Running is for a standing body: the simulation sees to the rest.
                run: run && self.stance() == Stance::Stand,
                yaw_deg,
                ..self.base()
            },
            None => self.stand(self.me.rotation_y_deg),
        }
    }

    pub(crate) fn stand(&self, yaw_deg: f64) -> Input {
        Input {
            yaw_deg,
            ..self.base()
        }
    }

    /// An input that walks (or runs) sideways towards `to` while facing `face`: how it steps
    /// out of cover and back with its eyes on the threat. Facing `to` where that is straight
    /// ahead or behind (nothing to step towards), standing where it is already there.
    fn sidestep(&self, to: [f64; 3], face: f64, run: bool) -> Input {
        let (dx, dz) = (to[0] - self.me.position[0], to[2] - self.me.position[2]);
        let f = gamecraft_math::yaw_forward(face);
        let across = -f.z * dx + f.x * dz;
        let along = f.x * dx + f.z * dz;
        if !across.is_finite() || across.abs() <= 1e-9 {
            return if along.abs() <= 1e-9 {
                self.stand(face)
            } else {
                let mut input = self.base();
                input.yaw_deg = face;
                input.forward = along.signum();
                input.run = run && self.stance() == Stance::Stand;
                input
            };
        }
        let mut input = self.base();
        input.yaw_deg = face;
        input.right = across.signum();
        input.run = run && self.stance() == Stance::Stand;
        input
    }

    /// Faces and aims at `target`; with `fire`, also holds the trigger with an aim error of
    /// `error_mrad` (the behaviour's, settled and stressed: [`ai::aim_error_mrad`]), unless a
    /// team mate crosses its line of fire ([`Mind::friend_in_the_line`]): then it aims and
    /// holds its fire. The pitch is a look: what the bore needs to reach the chest, less the
    /// elevation its launcher's zero already raises it by.
    fn aim(&self, target: &Entity, fire: bool, error_mrad: f64) -> Input {
        let bore = self.bore();
        let fire = fire && !self.friend_in_the_line(target);
        let chest = chest(target, self.posture(target.id), self.place(target.id));
        let yaw = yaw_towards(bore, chest).unwrap_or(self.me.rotation_y_deg);
        let pitch = aim_pitch_deg(bore, chest, self.muzzle_velocity_mps.unwrap_or(0.0))
            - self.elevation_deg;
        let (yaw, pitch) = if fire {
            let mut rng = Rng::new(self.world.seed)
                .fork(LABEL_AIM)
                .fork(self.me.id.0)
                .fork(self.shots);
            let (dy, dp) = cone_offset(&mut rng, error_mrad);
            (yaw + rad_to_deg(dy), pitch + rad_to_deg(dp))
        } else {
            (yaw, pitch)
        };
        Input {
            yaw_deg: wrap_deg(yaw),
            pitch_deg: pitch.clamp(-crate::MAX_PITCH_DEG, crate::MAX_PITCH_DEG),
            fire: fire && self.muzzle_velocity_mps.is_some(),
            ..self.base()
        }
    }

    /// Whether a team mate crosses its line of fire to `target` (`docs/design/ai.md`,
    /// *Teams*, 2026-12-07): a friend of its team, not down, whose chest or eyes lie within
    /// [`teams::HOLD_FIRE_ANGLE_DEG`] of the line from its bore to the target's chest, or
    /// within [`teams::HOLD_FIRE_CLEARANCE_M`] of it (a body, however near; the eyes too: a
    /// round passes over the chest of a crouching friend and reaches its head), and nearer
    /// along that line than the target. Whoever fires holds its fire then, from cover, from
    /// a peek or in the open; a character without a team never holds for anyone.
    fn friend_in_the_line(&self, target: &Entity) -> bool {
        let Some(mine) = team_of(self.me) else {
            return false;
        };
        let bore = self.bore();
        let to = chest(target, self.posture(target.id), self.place(target.id));
        let length = distance3(bore, to);
        if !(length.is_finite() && length > 0.0) {
            return false;
        }
        let cone = (teams::HOLD_FIRE_ANGLE_DEG * std::f64::consts::PI / 180.0).ptan();
        for &other in self.characters {
            if other == self.me.id {
                continue;
            }
            let Some(e) = self.world.entity(other) else {
                continue;
            };
            if e.character().is_none() || e.is_down() || !friend_of(self.world, mine, e) {
                continue;
            }
            let posture = self.posture(other);
            let eyes = e.character().map_or(e.position, |c| {
                posture.eye_unless_lying(e.position, e.rotation_y_deg, c)
            });
            // Beside its bore, a friend's arms and what it holds are in the way of any shot.
            if distance3(bore, chest(e, posture, self.place(other))) <= teams::HOLD_FIRE_BESIDE_M {
                return true;
            }
            for point in [chest(e, posture, self.place(other)), eyes] {
                let (t, lateral) = ai::along_and_distance(bore, to, point);
                // In front of it, and short of the target along the line.
                if t > 0.0 && t < 1.0 && lateral.is_finite() {
                    let half_width = (t * length * cone).max(teams::HOLD_FIRE_CLEARANCE_M);
                    if lateral <= half_width {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// Follows a route of corners: towards the next corner, or standing when the walk holds
    /// or is over. The brain's waypoint is the route point the walk leads to. A corner within
    /// [`CORNER_M`] counts as reached, the last one of a stretch (the point of the route)
    /// within [`ARRIVE_M`]: the walk goes on to the next corner or stretch at once. The point
    /// a move ends at is walked up to like a corner, as a straight walk ends on its point,
    /// unless another character stands on it ([`Mind::taken`]): then it counts from
    /// [`ARRIVE_M`], as far as avoidance lets it come. A corner that starts an off-mesh link
    /// is crossed from there ([`Mind::cross`]).
    fn follow(&self, brain: &mut Brain, walk: &mut Walk) -> Decision {
        brain.waypoint = walk.point();
        // Over a link: from its start to its landing, first, whatever else is near.
        if let Some(decision) = self.crossing(walk) {
            return decision;
        }
        if walk.blocked().is_some() {
            return self.still();
        }
        // Back at the point of the route another way (it returned to it in a straight line):
        // the rest of the stretch is not walked backwards.
        if !walk.at_last_corner()
            && walk.end().is_some_and(|[x, z]| {
                horizontal(self.me.position, [x, self.me.position[1], z]) <= ARRIVE_M
            })
        {
            walk.skip_rest();
        }
        let Some([x, z]) = walk.target() else {
            return self.still();
        };
        let target = [x, self.me.position[1], z];
        // A link starts at this corner: up to it, then over it.
        if let Some(link) = walk.link() {
            if horizontal(self.me.position, target) > LINK_REACH_M {
                return self.walking(self.go(target, false));
            }
            walk.crossing_from(walk.corner(), self.tick);
            return self.cross(link);
        }
        let taken = self.behaviour.path == WalkStyle::Nav && self.taken(target);
        let there = if walk.at_last_corner() && (!walk.is_single() || taken) {
            ARRIVE_M
        } else {
            CORNER_M
        };
        if horizontal(self.me.position, target) > there {
            return self.walking(self.go(target, false));
        }
        walk.advance();
        match walk.target() {
            Some([x, z]) => self.walking(self.go([x, self.me.position[1], z], false)),
            None => self.still(),
        }
    }

    /// Whether another character stands on the point `to`: its disc meets the disc this
    /// character would have there. A character that walks the mesh cannot come closer
    /// ([`crate::avoid`] keeps the two apart), so a point that is taken counts as reached
    /// from [`ARRIVE_M`].
    fn taken(&self, to: [f64; 3]) -> bool {
        let Some(mine) = self.me.character().map(|c| c.radius_m) else {
            return false;
        };
        self.characters.iter().any(|&id| {
            if id == self.me.id {
                return false;
            }
            let Some(other) = self.world.entity(id) else {
                return false;
            };
            let Some(theirs) = other.character().map(|c| c.radius_m) else {
                return false;
            };
            horizontal(other.position, to) <= CORNER_M + mine + theirs
        })
    }

    /// An input that goes to `to` as the behaviour asks for the mesh ([`crate::steer`]): along
    /// its steer when that is for the goal and still its way; held when the steer has no way;
    /// else in a straight line. A steer for another place than `to`, or a way the character
    /// was pushed off, still takes it as far as it leads (or holds it) and the goal is put in
    /// `wanted`: the engine plans again from where the character stands. The second of the
    /// pair is the link the input crosses, when it does.
    pub(crate) fn head_for(
        &self,
        to: [f64; 3],
        run: bool,
        steer: Option<&mut Steer>,
        wanted: &mut Option<[f64; 3]>,
    ) -> (Input, Option<LinkStart>) {
        let Some(steer) = steer else {
            *wanted = Some(to);
            return (self.go(to, run), None);
        };
        if !steer.is_for(to) || steer.off_the_way(self.me.position[0], self.me.position[2]) {
            *wanted = Some(to);
        }
        if let Some(decision) = self.crossing(steer) {
            return (decision.input, decision.link);
        }
        if steer.blocked().is_some() {
            return (self.stand(self.me.rotation_y_deg), None);
        }
        let here = self.me.position;
        while let Some([x, z]) = steer.target() {
            let corner = [x, here[1], z];
            if let Some(link) = steer.link() {
                if horizontal(here, corner) > LINK_REACH_M {
                    return (self.go(corner, run), None);
                }
                steer.crossing_from(steer.corner(), self.tick);
                let decision = self.cross(link);
                return (decision.input, decision.link);
            }
            if horizontal(here, corner) > CORNER_M {
                return (self.go(corner, run), None);
            }
            steer.advance();
        }
        // Past the last corner: the rest of the way, never far, in a straight line.
        (self.go(to, run), None)
    }

    /// The link `route` is crossing, while it is ([`Linker`]): the decision that goes on with
    /// it; `None` when none is being crossed, or when it just ended (the character is past
    /// its landing: the corner after it is the one to walk to) or failed (not past it in
    /// [`try_ticks`]: the route is blocked with the reason and the character holds).
    fn crossing<R: Linker>(&self, route: &mut R) -> Option<Decision> {
        let crossing = route.crossing()?;
        let Some(link) = route.link_at(crossing.corner) else {
            route.crossed();
            return None;
        };
        let here = self.me.position;
        let landing = [link.landing[0], here[1], link.landing[2]];
        // Past the landing: at its place on the ground plane and at its height (a body still
        // climbing or falling towards it is not there yet).
        let climbing = self
            .bodies
            .get(&self.me.id)
            .is_some_and(|b| b.climbing.is_some());
        let arrived = !climbing
            && horizontal(here, landing) <= CORNER_M
            && (here[1] - link.landing[1]).abs() <= LINK_ARRIVE_M;
        if arrived {
            // It counts as reached too (the character stands on it), so the corner after it
            // is the one to walk to, unless it was the last.
            let last = crossing.corner + 2 >= route.corners_len();
            route.crossed();
            route.advance();
            if !last {
                route.advance();
            }
            return None;
        }
        let length = distance3(here, link.landing);
        let ticks = self.tick.saturating_sub(crossing.since);
        if ticks > try_ticks_waiting(link.kind, length, self.door_wait_s(&link)) {
            let at = route
                .corner_at(crossing.corner)
                .unwrap_or([here[0], here[2]]);
            route.block_with(crossing_failed(link.kind, at, ticks));
            return None;
        }
        Some(self.cross(link))
    }

    /// How many seconds the door of `link` takes to swing, when it is a door's way: what
    /// the crossing waits for.
    fn door_wait_s(&self, link: &LinkStart) -> f64 {
        match link.entity {
            Some(door) if link.kind == LinkKind::Door => self
                .world
                .entity(door)
                .and_then(|e| e.door())
                .map_or(0.0, |d| d.open_s),
            _ => 0.0,
        }
    }

    /// The decision that crosses `link` from where the character stands: a ladder is climbed
    /// by the simulation ([`crate::climb`]), so the input stands facing the landing and the
    /// link is asked for; a jump down is walked off, towards the landing; a vault is walked
    /// at with `vault` held (a press a tick until the simulation takes it); a door is asked
    /// for (the simulation opens it, [`crate::doors`]) and waited for, facing it, until its
    /// panel is mostly through its swing, then walked through to the landing. Nobody gives
    /// way while crossing: the character is committed to the link.
    fn cross(&self, link: LinkStart) -> Decision {
        let here = self.me.position;
        let landing = [link.landing[0], here[1], link.landing[2]];
        let input = match link.kind {
            LinkKind::Ladder => {
                self.stand(yaw_towards(here, landing).unwrap_or(self.me.rotation_y_deg))
            }
            LinkKind::Drop => self.go(landing, false),
            LinkKind::Vault => {
                let mut input = self.go(landing, false);
                input.vault = true;
                input
            }
            LinkKind::Door => match link.entity.filter(|door| {
                self.doors.get(door).is_some_and(|mind| {
                    let swing = self
                        .world
                        .entity(*door)
                        .and_then(|e| e.door())
                        .map_or(mind.target, |d| d.swing_deg);
                    swing.abs() <= f64::EPSILON || mind.angle / swing >= DOOR_WALK_SHARE
                })
            }) {
                // Open enough to walk through.
                Some(_) => self.go(landing, false),
                // Closed or swinging: face the door and wait for it.
                None => {
                    let door = link
                        .entity
                        .and_then(|door| self.world.entity(door))
                        .map_or(here, |e| e.position);
                    self.stand(yaw_towards(here, door).unwrap_or(self.me.rotation_y_deg))
                }
            },
        };
        Decision {
            input,
            wanted: None,
            gives_way: false,
            closes_on: None,
            link: Some(link),
            problems: Vec::new(),
        }
    }

    /// A decision that stands still.
    pub(crate) fn still(&self) -> Decision {
        Decision {
            input: self.stand(self.me.rotation_y_deg),
            wanted: None,
            gives_way: false,
            closes_on: None,
            link: None,
            problems: Vec::new(),
        }
    }

    /// A decision that walks `input` over the mesh when the behaviour asks for the mesh and
    /// the input moves: then it gives way to other characters ([`crate::avoid`]).
    fn walking(&self, input: Input) -> Decision {
        let gives_way =
            self.behaviour.path == WalkStyle::Nav && (input.forward != 0.0 || input.right != 0.0);
        Decision {
            input,
            wanted: None,
            gives_way,
            closes_on: None,
            link: None,
            problems: Vec::new(),
        }
    }

    /// One decision: the graph says which state the `brain` is in (fed from this tick's facts,
    /// stepped, and its state given the data the code always kept), then the input of that
    /// state is written, with the way it asks the engine for. A patrol follows `walk` when it
    /// has one for its route (`Sim::set_walk`); one that fights, searches or returns follows
    /// `steer` when it has one for its goal (`Sim::set_steer`).
    pub(crate) fn decide(
        &self,
        brain: &mut Brain,
        walk: Option<&mut Walk>,
        mut steer: Option<&mut Steer>,
    ) -> Decision {
        let mut wanted = None;
        let on_the_mesh = self.behaviour.path == WalkStyle::Nav;
        let walking = |pair: (Input, Option<LinkStart>), closes_on: Option<EntityId>| {
            let (input, link) = pair;
            let gives_way =
                on_the_mesh && (input.forward != 0.0 || input.right != 0.0) && link.is_none();
            (input, gives_way, closes_on, link)
        };
        let b = self.behaviour;
        let time_factor = ai::time_factor(b.skill);
        // What the state machine is given: the enemy it reacts to, whether that one is spotted
        // (it fires only then), its reaction time and the error of its aim. A behaviour that
        // sets none of the skill numbers learns and feels nothing: it reacts at once to the
        // nearest enemy it sees, exactly as it always did.
        let (enemy, spotted, reaction_s, error_mrad) = match brain.ai.as_mut() {
            None => (self.enemy(), true, b.reaction_s, b.aim_error_mrad),
            Some(ai) => {
                crate::profile::mark("think: ready to decide");
                let seen = self.perceived();
                crate::profile::mark("think: whom it sees");
                self.learn(ai, &seen, time_factor);
                let enemy = self.noticed(ai, &seen);
                let spotted = enemy.is_some_and(|t| ai.knows(t.id) >= ai::SPOTTED);
                let error_mrad = ai::aim_error_mrad(b, ai.aim_settled_s, ai.stress);
                (enemy, spotted, b.reaction_s * time_factor, error_mrad)
            }
        };
        crate::profile::mark("think: what it knows");
        let (stress, knows) = brain
            .ai
            .as_ref()
            .map_or((0.0, 0.0), |a| (a.stress, a.best_known()));
        // Transitions: the graph decides. It is fed, in a fixed order, from the facts of this
        // tick and the state the brain was in: the enemy it notices and whether it is spotted,
        // the code's own clocks (the alert's wait and the search, each a tick less, exactly
        // as they were kept), a shot heard, whether it is home, its mode and its team. The
        // built-in graph reads them as the code always did, so it decides to the bit the same.
        let before = brain.state;
        if let Some(t) = enemy {
            // What it last knew of the enemy: a standing body's chest over where it is, as
            // `eye_rise` expects (it lifts this to where the enemy's eyes are, seated or not).
            brain.last_seen = Some(chest(
                t,
                self.posture(t.id),
                BodyPlace::on_foot(t.is_down()),
            ));
        }
        let (enemy_id, enemy_distance_m) = match enemy {
            Some(t) => (Some(t.id), horizontal(self.me.position, t.position)),
            None => (None, 0.0),
        };
        let same_target = before
            .target()
            .is_some_and(|target| Some(target) == enemy_id);
        let alert_left_s = match before {
            BrainState::Alert { wait_s, .. } => wait_s - DT,
            _ => 0.0,
        };
        let search_left_s = match before {
            BrainState::Search { left_s, .. } => left_s - DT,
            _ => 0.0,
        };
        let at_home = horizontal(self.me.position, self.home(brain)) <= ARRIVE_M;
        // A member of a team ([`crate::teams`]): out of contact a follower keeps its place in
        // the file behind the leader; in contact the team's overwatch says whether its half
        // moves (and whether the whole team is still taking cover).
        let team = self.team();
        let contact = team.as_ref().is_some_and(|t| t.mind.overwatch.in_contact());
        let follows = team.as_ref().is_some_and(|t| {
            follows_the_file(t.rank, b, enemy.is_none(), contact)
                && !matches!(before, BrainState::Alert { .. } | BrainState::Engage { .. })
        });
        let overwatch = contact && team.is_some();
        let mut said = Vec::new();
        let found;
        let doing = {
            let GraphRun {
                machine,
                own,
                instance,
                fed,
                ..
            } = &mut brain.graph;
            let m = machine.as_ref();
            let flags = [
                ("enemy", enemy_id.is_some()),
                ("spotted", spotted),
                ("same_target", same_target),
                ("heard", self.heard.is_some()),
                ("at_home", at_home),
                ("follows", follows),
                ("overwatch", overwatch),
            ];
            let numbers = [
                ("alert_left_s", alert_left_s),
                ("reaction_s", reaction_s),
                ("search_left_s", search_left_s),
                (
                    "mode",
                    match b.mode {
                        BehaviourMode::Idle => 0.0,
                        BehaviourMode::Patrol => 1.0,
                        BehaviourMode::Guard => 2.0,
                    },
                ),
                ("enemy_distance_m", enemy_distance_m),
                ("health", self.health_share()),
                ("rounds_left", f64::from(self.rounds_left)),
                ("stress", stress),
                ("knows", knows),
            ];
            for (name, value) in flags {
                fed.set_flag(m, name, value);
            }
            for (name, value) in numbers {
                fed.set_number(m, name, value);
            }
            // What a pack's graph keeps besides these is fed by nobody: it stays at its default.
            if !*own {
                said = misfed(m);
            }
            let clips = Doings {
                machine: m,
                reaction_s,
                search_s: b.search_s,
            };
            let active = instance.step(m, &clips, fed, DT);
            instance.collapse();
            found = active
                .problems
                .iter()
                .map(|p| p.text().to_string())
                .collect();
            instance
                .current()
                .and_then(|s| m.states.get(s))
                .and_then(|s| s.clip.as_deref())
                .and_then(Doing::parse)
        }
        .unwrap_or(before.doing());
        crate::profile::mark("think: state machine");
        brain.graph.problems = found;
        let mut problems = brain.graph.problems.clone();
        problems.extend(said);
        brain.state = self.state_after(
            before,
            doing,
            enemy_id,
            same_target,
            alert_left_s,
            search_left_s,
            reaction_s,
            brain.last_seen,
        );
        // The leaves and a patrol's alertness rule what the graph chose for a behaviour with
        // the numbers ([`Mind::kept_or_left`]); any other behaviour does what the graph says.
        brain.state = self.kept_or_left(brain, before, brain.state);
        // What it knows and feels follows from this tick: its aim settles on the enemy it keeps
        // reacting to (a lost one starts it over) and its alertness from its knowledge, its
        // stress, a shot heard and its state. Before the input, which may end a return.
        let mut patrol_wary = false;
        if let Some(ai) = brain.ai.as_mut() {
            match enemy {
                Some(t) if ai.aim_target == Some(t.id) => {
                    ai.aim_settled_s = (ai.aim_settled_s + DT).min(BEHAVIOUR_TIME_MAX_S);
                }
                other => {
                    ai.aim_target = other.map(|t| t.id);
                    ai.aim_settled_s = 0.0;
                }
            }
            ai.alertness = ai::alertness_of(
                ai.best_known(),
                ai.stress,
                self.heard.is_some() || ai.patrol.noise.is_some(),
                brain.state,
                b.alertness,
            );
            // A patrol on its route with the numbers: its mode from its alertness
            // ([`patrol`]). Alert, it leaves the route for the last place it knew an enemy or
            // heard a shot, once per place; wary, it walks slowly and pauses at the corners.
            if patrol::on_the_route(true, b.mode, brain.state) {
                let mode = ai.patrol.mode(ai, b);
                patrol_wary = mode == patrol::PatrolMode::Wary;
                if mode == patrol::PatrolMode::Alert {
                    match ai.patrol.leaves(ai) {
                        Some([x, _, z]) => {
                            brain.state = BrainState::Search {
                                point: [x, z],
                                left_s: b.search_s,
                            };
                            ai.patrol.searched = Some([x, 0.0, z]);
                            ai.patrol.pause_s = 0.0;
                            // The machine with it, so its next step starts from the search.
                            brain.graph.enter(Doing::Search);
                        }
                        None => patrol_wary = true,
                    }
                }
                ai.patrol.tick(mode == patrol::PatrolMode::Calm);
            }
        }
        // Out of contact, a leader that waits for a follower stands where it is until the
        // follower is near its place or the time is up (`teams::waiting`, 2026-12-08).
        let waits = team
            .as_ref()
            .is_some_and(|t| t.rank == 0 && !contact && t.mind.waiting.is_some());
        // Out of contact, a follower (not reacting to an enemy) keeps its place in the file,
        // unless it has a post it was set to watch from: a guard keeps it (2026-12-06).
        let follow = match &team {
            Some(t)
                if follows_the_file(t.rank, b, enemy.is_none(), contact)
                    && !matches!(
                        brain.state,
                        BrainState::Alert { .. } | BrainState::Engage { .. }
                    ) =>
            {
                self.world
                    .entity(t.view.leader)
                    .map(|leader| self.formation_point(t.view, t.rank, leader))
            }
            _ => None,
        };
        // The tick a return ends at home, it stands: the graph moved it on to what its mode
        // does, and that starts with the next tick (as the code always had it).
        let arrived = matches!(before, BrainState::Return)
            && at_home
            && !matches!(brain.state, BrainState::Return);
        // Fighting from cover on its own: in a fight, with a threat known, for a behaviour
        // that sets `cover_search_m`, while its team is not in contact (then it does what its
        // half does). Otherwise the input of the state.
        // One that stays down behind the cover it reached is still in its fight for as long as
        // it knows an enemy at all, also when its search is over: it does not walk back to its
        // post or its route through the enemy's sight with an empty rifle or a wound.
        let keeps_down = brain.ai.as_ref().is_some_and(|ai| {
            ai.cover.is_some_and(|c| {
                !c.concealed()
                    && !matches!(c.phase, CoverPhase::Move { .. })
                    && self.stays_down(ai.stress)
            })
        });
        let in_the_fight = fighting(brain.state) || keeps_down;
        // Behind its cover it turns to an enemy it hears come round it.
        if let Some(ai) = brain.ai.as_mut() {
            ai.expects = self.expects(ai);
        }
        let from_cover = if brain.ai.is_some() && b.cover_search_m > 0.0 && in_the_fight && !contact
        {
            // It engaged its enemy on this tick: a peek it is on gives it its fire time.
            let engaged_now = matches!(brain.state, BrainState::Engage { .. })
                && !matches!(before, BrainState::Engage { .. });
            self.take_cover(
                brain,
                enemy,
                error_mrad,
                time_factor,
                steer.as_deref_mut(),
                &mut wanted,
                engaged_now,
            )
        } else {
            if let Some(ai) = brain.ai.as_mut()
                && !contact
            {
                ai.cover = None;
                ai.cover_eval_in = 0;
            }
            None
        };
        let (input, gives_way, closes_on, link) = if waits {
            (self.stand(self.me.rotation_y_deg), false, None, None)
        } else if let Some(to) = follow {
            let far = horizontal(self.me.position, to);
            if far.is_finite() && far > ARRIVE_M {
                walking(
                    self.head_for(to, far > FOLLOW_RUN_M, steer, &mut wanted),
                    None,
                )
            } else {
                (self.stand(self.me.rotation_y_deg), false, None, None)
            }
        } else if overwatch {
            let engaged_now = matches!(brain.state, BrainState::Engage { .. })
                && !matches!(before, BrainState::Engage { .. });
            let (input, steering) = self.overwatch(
                brain,
                enemy,
                error_mrad,
                time_factor,
                steer,
                &mut wanted,
                engaged_now,
            );
            (input, steering, None, None)
        } else if arrived {
            (self.stand(self.me.rotation_y_deg), false, None, None)
        } else {
            match from_cover {
                Some(covered) => (covered.0, covered.1, None, None),
                None => match brain.state {
                    BrainState::Alert { .. } => match enemy {
                        Some(t) => (self.aim(t, false, error_mrad), false, None, None),
                        None => (self.stand(self.me.rotation_y_deg), false, None, None),
                    },
                    BrainState::Engage { .. } => match enemy {
                        // In range, unless it is on a link: a character on a ladder or a vault
                        // goes on with it to the landing.
                        Some(t)
                            if horizontal(self.me.position, t.position) <= b.engage_range_m
                                && !steer.as_ref().is_some_and(|s| s.crossing().is_some()) =>
                        {
                            (self.aim(t, true, error_mrad), false, None, None)
                        }
                        // Out of range of a guard set to stay: it waits for it, aiming.
                        Some(t)
                            if self.holds_its_post()
                                && !steer.as_ref().is_some_and(|s| s.crossing().is_some()) =>
                        {
                            (self.aim(t, false, error_mrad), false, None, None)
                        }
                        Some(t) => walking(
                            self.head_for(t.position, true, steer, &mut wanted),
                            Some(t.id),
                        ),
                        None => (self.stand(self.me.rotation_y_deg), false, None, None),
                    },
                    BrainState::Search { point: [x, z], .. } => {
                        let to = [x, self.me.position[1], z];
                        if self.holds_its_post() {
                            // Its search lasts the tick it lost its enemy or heard a shot: a
                            // step a shot would take it off its post, over any edge. It turns there.
                            let yaw = yaw_towards(self.me.position, to);
                            (
                                self.stand(yaw.unwrap_or(self.me.rotation_y_deg)),
                                false,
                                None,
                                None,
                            )
                        } else if horizontal(self.me.position, to) > ARRIVE_M {
                            walking(self.head_for(to, true, steer, &mut wanted), None)
                        } else {
                            (
                                self.stand(wrap_deg(
                                    self.me.rotation_y_deg + SEARCH_TURN_DEG_PER_S * DT,
                                )),
                                false,
                                None,
                                None,
                            )
                        }
                    }
                    BrainState::Return => {
                        let home = self.home(brain);
                        if horizontal(self.me.position, home) > ARRIVE_M {
                            walking(self.head_for(home, false, steer, &mut wanted), None)
                        } else {
                            (self.stand(self.me.rotation_y_deg), false, None, None)
                        }
                    }
                    BrainState::Patrol => {
                        // Wary, it stands at a corner (or on hearing a shot) and looks
                        // towards what it noticed; it walks on slowly when it does not.
                        if let Some(look) = self.patrol_pause(brain, patrol_wary) {
                            let yaw = look.unwrap_or(self.me.rotation_y_deg);
                            (self.stand(yaw), false, None, None)
                        } else {
                            // A patrol that walks its route over the mesh gives way too
                            // ([`avoid`]).
                            if let Some(walk) = walk.filter(|w| w.is_for(&b.route)) {
                                let mut decision = self.follow(brain, walk);
                                if patrol_wary && decision.link.is_none() {
                                    patrol::slow(&mut decision.input, b);
                                }
                                return decision;
                            }
                            let mut target = self.home(brain);
                            if horizontal(self.me.position, target) <= ARRIVE_M
                                && !b.route.is_empty()
                            {
                                brain.waypoint = (brain.waypoint + 1) % b.route.len();
                                target = self.home(brain);
                            }
                            let mut input = self.go(target, false);
                            if patrol_wary {
                                patrol::slow(&mut input, b);
                            }
                            (input, false, None, None)
                        }
                    }
                    BrainState::Guard => {
                        if horizontal(self.me.position, brain.post) > ARRIVE_M {
                            (self.go(brain.post, false), false, None, None)
                        } else {
                            (self.stand(brain.post_yaw_deg), false, None, None)
                        }
                    }
                    BrainState::Idle => (self.stand(self.me.rotation_y_deg), false, None, None),
                },
            }
        };
        let input = self.in_its_mode(brain, enemy, input);
        let input = self.in_its_stance(brain, input);
        Decision {
            input,
            wanted,
            gives_way,
            closes_on,
            link,
            problems,
        }
    }

    /// Makes `input` ask for the crouch while a patrol or a guard with `crouch_when_wary`
    /// is wary or alert (`docs/design/ai.md`, *A stance from alertness*; for a guard too
    /// since 2026-12-11): the stance is its mode's (`patrol::PatrolMode`), a patrol's as it
    /// remembers and knows, a guard's as its alertness is ([`patrol::stance_mode`]), in
    /// whatever state it is. A behaviour in any other mode, a calm one and one without the
    /// flag keep the stance it chose, and so does one ordered to stand or lie (`gm.order`);
    /// so does a body whose cover names a stance ([`Mind::hide_stance`], behind a fallen
    /// trunk or a low wall): the cover's stance is the body's, down to hide and up to fire.
    fn in_its_stance(&self, brain: &Brain, mut input: Input) -> Input {
        let Some(ai) = brain.ai.as_ref() else {
            return input;
        };
        // A cover that names a stance owns the body's: it goes down into it to hide and up
        // from it to fire (a low wall, a fallen trunk), whatever the flag asks.
        if !self.behaviour.crouch_when_wary
            || !patrol::takes_a_stance(true, self.behaviour.mode)
            || input.stance != Stance::Stand
            || ordered_stance(self.me).is_some_and(|s| s != Stance::Crouch)
            || ai
                .cover
                .as_ref()
                .is_some_and(|c| c.at.stance != Stance::Stand)
        {
            return input;
        }
        if patrol::stance_mode(&ai.patrol, ai, self.behaviour) != patrol::PatrolMode::Calm {
            input.stance = Stance::Crouch;
        }
        input
    }

    /// Makes `input` fire in the fire mode the behaviour's rules choose
    /// ([`gamecraft_world::Behaviour::select`], `docs/design/ai.md`, *The fire mode by
    /// range*) for a target `enemy` away (no enemy: any range): the first rule whose
    /// `within_m` covers the range and whose mode the launcher has. The launcher is pressed
    /// to it with `fire_mode` and fires nothing until it is on it. Then as the mode asks:
    /// `auto` fires as decided; `semi` and `burst` press `fire` for one tick and again when
    /// `shot_interval_s` (else the launcher's own cycle) has passed and the launcher is
    /// ready; `safe` fires nothing. A behaviour without rules fires as it decided.
    fn in_its_mode(&self, brain: &mut Brain, enemy: Option<&Entity>, input: Input) -> Input {
        let b = self.behaviour;
        if b.select.is_empty() {
            return input;
        }
        let Some(rhythm) = brain.rhythm.as_mut() else {
            return input;
        };
        let Some(launcher) = self
            .launcher
            .filter(|launcher| launcher.fire_modes.is_some())
        else {
            return input;
        };
        // The target it fires at, or the one its state names before it fires: an alert guard
        // already selects for the range of what it tracks.
        let target = enemy.or_else(|| match brain.state {
            BrainState::Alert { target, .. } | BrainState::Engage { target } => {
                self.world.entity(target)
            }
            _ => None,
        });
        let range = target.map_or(f64::INFINITY, |t| horizontal(self.me.position, t.position));
        let Some(rule) = b.select.iter().find(|rule| {
            rule.within_m.is_none_or(|within_m| range <= within_m)
                && launcher
                    .fire_modes
                    .as_ref()
                    .is_some_and(|modes| modes.contains(&rule.mode))
        }) else {
            return input;
        };
        let mut input = input;
        // Not on the mode it wants: step the selector, and fire nothing meanwhile.
        if self.mode != Some(rule.mode) {
            input.fire_mode = true;
            input.fire = false;
            rhythm.pressed_tick = None;
            return input;
        }
        if rule.mode == FireMode::Safe || !input.fire {
            rhythm.pressed_tick = None;
            input.fire &= rule.mode != FireMode::Safe;
            return input;
        }
        if rule.mode == FireMode::Auto {
            return input;
        }
        // Semi and burst: a press of one tick, then a pause of the interval, then the next
        // press once the launcher is ready.
        let interval = b.shot_interval_s.unwrap_or(match rule.mode {
            FireMode::Burst => launcher.rate_s * f64::from(launcher.burst().saturating_add(1)),
            _ => launcher.rate_s,
        });
        let interval_ticks = ((interval / DT).floor() as u64).max(1);
        match rhythm.pressed_tick {
            Some(tick)
                if self.tick.saturating_sub(tick) >= interval_ticks && self.ready_in_s <= 0.0 =>
            {
                rhythm.pressed_tick = Some(self.tick);
            }
            Some(_) => input.fire = false,
            None => rhythm.pressed_tick = Some(self.tick),
        }
        input
    }

    /// What the graph chose (`after`) for a behaviour with the numbers, as the leaves and a
    /// patrol's alertness rule it; any other behaviour gets `after` as it is. Hidden in
    /// vegetation it does not follow the graph into a search: it keeps what it did, or
    /// engages what it knows once its reaction time is over. A patrol on its route does not
    /// go to search a shot it hears: it remembers where ([`crate::patrol`]) and walks on,
    /// wary. A patrol with the numbers that lost an enemy it saw goes to search where it
    /// last knew it only while alert, once per place, and otherwise returns to its route.
    /// Where this rules otherwise, the machine is put back in the state of what the brain
    /// does, so its next step starts from there.
    fn kept_or_left(&self, brain: &mut Brain, before: BrainState, after: BrainState) -> BrainState {
        let b = self.behaviour;
        let lost = matches!(before, BrainState::Alert { .. } | BrainState::Engage { .. });
        let kept = brain.ai.as_mut().and_then(|ai| {
            if ai.cover.is_some_and(|c| c.concealed()) && (!lost || ai.knows_unseen()) {
                // It stays hidden: what it knew fades over `calm_s`; its reaction time over,
                // it engages what it knows, from the leaves.
                match before {
                    BrainState::Alert { target, wait_s }
                        if wait_s <= 0.0 && ai.knows(target) > 0.0 =>
                    {
                        Some(BrainState::Engage { target })
                    }
                    _ => Some(before),
                }
            } else if patrol::on_the_route(true, b.mode, before)
                && matches!(after, BrainState::Search { .. })
            {
                if let Some(at) = self.heard {
                    ai.patrol.hears(b, at);
                }
                Some(BrainState::Patrol)
            } else if lost
                && patrol::of_a_route(true, b.mode)
                && matches!(after, BrainState::Search { .. })
            {
                if ai.patrol.mode(ai, b) == patrol::PatrolMode::Alert
                    && let Some([x, _, z]) = ai.patrol.leaves(ai)
                {
                    ai.patrol.searched = Some([x, 0.0, z]);
                    ai.patrol.pause_s = 0.0;
                    Some(BrainState::Search {
                        point: [x, z],
                        left_s: b.search_s,
                    })
                } else {
                    Some(BrainState::Return)
                }
            } else {
                None
            }
        });
        match kept {
            Some(state) => {
                if state.doing() != after.doing() {
                    brain.graph.enter(state.doing());
                }
                state
            }
            None => after,
        }
    }

    /// The state the brain is in once its machine chose the doing `after`: the doing with the
    /// data the code always kept for it, from the state it was in (`before`), the enemy it
    /// notices and the facts of the tick. The arms of the code before the graph decided, to
    /// the bit; a graph of a pack's that goes where the code never did (an alert without an
    /// enemy, a search with nothing heard) gets the nearest of them: the enemy it had, the
    /// place it last saw one or where it stands.
    #[allow(clippy::too_many_arguments)]
    fn state_after(
        &self,
        before: BrainState,
        after: Doing,
        enemy: Option<EntityId>,
        same_target: bool,
        alert_left_s: f64,
        search_left_s: f64,
        reaction_s: f64,
        last_seen: Option<[f64; 3]>,
    ) -> BrainState {
        let search_s = self.behaviour.search_s;
        let here = [self.me.position[0], self.me.position[2]];
        let target = enemy.or(before.target()).unwrap_or(EntityId(0));
        match after {
            Doing::Idle => BrainState::Idle,
            Doing::Patrol => BrainState::Patrol,
            Doing::Guard => BrainState::Guard,
            Doing::Return => BrainState::Return,
            Doing::Engage => BrainState::Engage { target },
            Doing::Alert => BrainState::Alert {
                target,
                wait_s: match before {
                    BrainState::Alert { .. } if same_target => {
                        if alert_left_s > 0.0 {
                            alert_left_s
                        } else {
                            0.0
                        }
                    }
                    BrainState::Engage { .. } => 0.0,
                    _ => reaction_s,
                },
            },
            Doing::Search => {
                let last_seen = || last_seen.map_or(here, |p| [p[0], p[2]]);
                let heard = self.heard.map(|p| [p[0], p[2]]);
                let (point, left_s) = match before {
                    BrainState::Alert { .. } | BrainState::Engage { .. } => (last_seen(), search_s),
                    BrainState::Search { point, .. } => match heard {
                        Some(point) => (point, search_s),
                        None => (point, search_left_s.max(0.0)),
                    },
                    _ => match heard {
                        Some(point) => (point, search_s),
                        None => (last_seen(), search_s),
                    },
                };
                BrainState::Search { point, left_s }
            }
        }
    }

    /// The share of its health it has left, 0 to 1; 1 without a `health` component or with
    /// one that has no maximum.
    fn health_share(&self) -> f64 {
        self.me
            .health()
            .and_then(|h| {
                let share = h.current / h.max;
                (h.max > 0.0 && share.is_finite()).then(|| share.clamp(0.0, 1.0))
            })
            .unwrap_or(1.0)
    }
}

/// What a state does for the evaluator: the length of its doing where it has one (`alert`:
/// the reaction time, `search`: the search time), so a graph may hold a state for `"clip"`;
/// no doing loops.
struct Doings<'a> {
    machine: &'a Machine,
    reaction_s: f64,
    search_s: f64,
}

impl Clips for Doings<'_> {
    fn clip(&self, state: usize) -> Option<ClipPlay> {
        let doing = self
            .machine
            .states
            .get(state)
            .and_then(|s| s.clip.as_deref())
            .and_then(Doing::parse)?;
        match doing {
            Doing::Alert => Some(ClipPlay {
                length_s: self.reaction_s,
                loops: false,
            }),
            Doing::Search => Some(ClipPlay {
                length_s: self.search_s,
                loops: false,
            }),
            _ => None,
        }
    }

    fn rate(&self, _state: usize, _params: &statemachine::Params) -> f64 {
        1.0
    }
}

/// Whether a follower of a team out of contact falls in behind its leader (`rank` its place
/// in the file, 0 for the leader): it does unless it notices an enemy, the team is in
/// `contact`, or it has a **post**: a guard (`mode: "guard"`) was set to watch from where it
/// stands, and keeps it when the team forms up (2026-12-06). A leader who wants it along
/// changes its mode (`ai.set {mode}`), as it changes any other order.
fn follows_the_file(rank: usize, b: &Behaviour, quiet: bool, contact: bool) -> bool {
    rank > 0 && quiet && !contact && b.mode != BehaviourMode::Guard
}

/// Whether a state is part of a fight, as far as cover goes: alert on an enemy, engaging it,
/// or searching for one it lost from view (which is what it does while hidden).
fn fighting(state: BrainState) -> bool {
    matches!(
        state,
        BrainState::Alert { .. } | BrainState::Engage { .. } | BrainState::Search { .. }
    )
}

/// What one decision came to.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Decision {
    /// The input it writes.
    pub input: Input,
    /// The goal the engine is asked for a way to over the mesh ([`crate::steer`]): the
    /// behaviour asks for the mesh, is on its way to it, and has no way for it.
    pub wanted: Option<[f64; 3]>,
    /// Whether the character gives way to other characters this tick ([`crate::avoid`]): it
    /// walks over the mesh towards something, a patrol's next corner or what moves, and is
    /// not crossing a link.
    pub gives_way: bool,
    /// The enemy it closes on this tick, when it is: one it does not give way to.
    pub closes_on: Option<EntityId>,
    /// The link the input crosses this tick, when it does ([`Mind::cross`]).
    pub link: Option<LinkStart>,
    /// What the step of its graph found odd, as sentences: said once by the simulation.
    pub problems: Vec<String>,
}

/// A route or a way with links on it, for the crossing they share ([`Mind::crossing`]).
trait Linker {
    /// The link being crossed, while the character is between its start and its landing.
    fn crossing(&self) -> Option<Crossing>;
    /// The link that starts at corner `index`, if any.
    fn link_at(&self, index: usize) -> Option<LinkStart>;
    /// The corner `index` of the route or way.
    fn corner_at(&self, index: usize) -> Option<[f64; 2]>;
    /// How many corners the stretch being walked (the way) has.
    fn corners_len(&self) -> usize;
    /// The link is crossed: the character is past its landing.
    fn crossed(&mut self);
    /// The corner was reached: the next one is the one to walk to.
    fn advance(&mut self);
    /// Blocks the route or way with `reason` (a link that was not crossed in time).
    fn block_with(&mut self, reason: String);
}

impl Linker for Walk {
    fn crossing(&self) -> Option<Crossing> {
        self.crossing()
    }
    fn link_at(&self, index: usize) -> Option<LinkStart> {
        self.link_at(index)
    }
    fn corner_at(&self, index: usize) -> Option<[f64; 2]> {
        self.current().corners.get(index).copied()
    }
    fn corners_len(&self) -> usize {
        self.current().corners.len()
    }
    fn crossed(&mut self) {
        self.crossed();
    }
    fn advance(&mut self) {
        Walk::advance(self);
    }
    fn block_with(&mut self, reason: String) {
        self.block_with(reason);
    }
}

impl Linker for Steer {
    fn crossing(&self) -> Option<Crossing> {
        self.crossing()
    }
    fn link_at(&self, index: usize) -> Option<LinkStart> {
        self.link_at(index)
    }
    fn corner_at(&self, index: usize) -> Option<[f64; 2]> {
        self.corners.get(index).copied()
    }
    fn corners_len(&self) -> usize {
        self.corners.len()
    }
    fn crossed(&mut self) {
        self.crossed();
    }
    fn advance(&mut self) {
        Steer::advance(self);
    }
    fn block_with(&mut self, reason: String) {
        self.block_with(reason);
    }
}

/// The distance between two places, heights included.
fn distance3(a: [f64; 3], b: [f64; 3]) -> f64 {
    let (dx, dy, dz) = (b[0] - a[0], b[1] - a[1], b[2] - a[2]);
    (dx * dx + dy * dy + dz * dz).sqrt()
}

/// A character's chest where its body is in the world ([`Posture::body_chest`]; its position
/// without a character component), as the running world has it: in a seat, the seated chest,
/// lower while it slumps ([`place`]).
pub(crate) fn chest(e: &Entity, posture: Posture, place: BodyPlace) -> [f64; 3] {
    match e.character() {
        Some(c) => posture.body_chest(e.position, e.rotation_y_deg, c, place),
        None => e.position,
    }
}

pub(crate) fn horizontal(a: [f64; 3], b: [f64; 3]) -> f64 {
    let (dx, dz) = (b[0] - a[0], b[2] - a[2]);
    (dx * dx + dz * dz).sqrt()
}
