//! State machines as data (`docs/design/state-machines.md`): named parameters, states and
//! transitions with conditions, checked, and a deterministic evaluator over them.
//!
//! A [`Machine`] is a document: parameters (a number or a flag, each with a default), states
//! and transitions. A transition goes from a state (or from any state, [`ANY`]) to a state
//! when all its conditions hold (a parameter compared with a value, now or at the step
//! before), after a least time in the source state, with a fade and a priority; ties go to
//! the transition that comes first in the file. Hysteresis is two transitions with two
//! thresholds. A state may say what it plays: a clip, the clips that stand in when the file
//! lacks it, how fast it plays and whether it loops. The generic part is here, in the world
//! crate, because the renderer poses with it today and the simulation's behaviours will run
//! on it tomorrow, and nothing below L3 can reach a higher crate.
//!
//! The evaluator ([`Instance::step`]) is a pure function of the machine, the parameter
//! values, what the states play ([`Clips`], handed in by the host: the renderer knows the
//! clips) and the instance's own state: no clock, `f64` time, the same inputs give the same
//! bits. It answers the states that play with their shares: at most [`MAX_LAYERS`], the
//! shares summing to one, a state at share 1 dropping the rest exactly. At most [`MAX_HOPS`]
//! transitions are taken in one step, so a cycle of transitions without conditions or a
//! least time is bounded and reported ([`Problem`]).
//!
//! A host whose states do not crossfade (a behaviour's, `gamecraft-sim`) starts an instance
//! in a state of its own ([`Instance::in_state`]), keeps only the state that plays
//! ([`Instance::collapse`]) and writes what it keeps to a state hash of its own
//! ([`Instance::write_hash`]); the least time `"tick"` holds a state for the step it was
//! entered. Nothing here is hashed by itself, and nothing here knows a behaviour.

use gamecraft_math::StateHasher;
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};

/// The `gamecraft_graph` field of a machine document.
pub const GRAPH_FORMAT: u32 = 1;
/// The `from` of a transition that applies from every state.
pub const ANY: &str = "*";
/// Most states of a machine.
pub const MAX_STATES: usize = 64;
/// Most transitions of a machine.
pub const MAX_TRANSITIONS: usize = 512;
/// Most parameters of a machine.
pub const MAX_PARAMETERS: usize = 64;
/// Most conditions of one transition.
pub const MAX_CONDITIONS: usize = 16;
/// Most clips that stand in for one state's own.
pub const MAX_FALLBACK: usize = 8;
/// Most characters in an id (a machine's, a state's, a parameter's).
pub const MAX_ID_CHARS: usize = 64;
/// Most characters in a clip's name.
pub const MAX_CLIP_NAME_CHARS: usize = 100;
/// Most characters in a machine's name.
pub const MAX_NAME_CHARS: usize = 200;
/// Most characters in a summary, a documentation or a unit.
pub const MAX_TEXT_CHARS: usize = 500;
/// Largest least time in a state, seconds.
pub const MAX_MIN_TIME_S: f64 = 3600.0;
/// The fade of a transition that names none, seconds.
pub const DEFAULT_FADE_S: f64 = 0.2;
/// Largest fade of a transition, seconds.
pub const MAX_FADE_S: f64 = 10.0;
/// Largest constant rate of a state.
pub const MAX_RATE: f64 = 100.0;
/// Most states that still play at once; the oldest goes beyond, its share spread over the rest.
pub const MAX_LAYERS: usize = 4;
/// Most transitions taken in one step: a cycle of transitions without conditions or a least
/// time is bounded by it and reported.
pub const MAX_HOPS: usize = 8;

/// The kind of a parameter's value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A finite number.
    Number,
    /// `true` or `false`.
    Bool,
}

impl Kind {
    /// How it is said.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Number => "number",
            Kind::Bool => "bool",
        }
    }

    /// The value a parameter of this kind starts at when the file gives none.
    pub fn default_value(self) -> Value {
        match self {
            Kind::Number => Value::Number(0.0),
            Kind::Bool => Value::Bool(false),
        }
    }
}

/// A parameter's value, or what a condition compares it with.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Value {
    /// A finite number.
    Number(f64),
    /// A flag.
    Bool(bool),
}

impl Value {
    /// Its kind.
    pub fn kind(&self) -> Kind {
        match self {
            Value::Number(_) => Kind::Number,
            Value::Bool(_) => Kind::Bool,
        }
    }

    /// The number, when it is one.
    pub fn number(&self) -> Option<f64> {
        match self {
            Value::Number(n) => Some(*n),
            Value::Bool(_) => None,
        }
    }

    /// The flag, when it is one.
    pub fn flag(&self) -> Option<bool> {
        match self {
            Value::Number(_) => None,
            Value::Bool(b) => Some(*b),
        }
    }

    /// As JSON.
    pub fn to_json(&self) -> Json {
        match self {
            Value::Number(n) => json!(n),
            Value::Bool(b) => json!(b),
        }
    }
}

/// A comparison, as a condition writes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Compare {
    /// `<`
    #[serde(rename = "<")]
    Lt,
    /// `<=`
    #[serde(rename = "<=")]
    Le,
    /// `>`
    #[serde(rename = ">")]
    Gt,
    /// `>=`
    #[serde(rename = ">=")]
    Ge,
    /// `==`
    #[serde(rename = "==")]
    Eq,
    /// `!=`
    #[serde(rename = "!=")]
    Ne,
}

impl Compare {
    /// The comparison's name, as a condition writes it.
    pub fn name(self) -> &'static str {
        match self {
            Compare::Lt => "<",
            Compare::Le => "<=",
            Compare::Gt => ">",
            Compare::Ge => ">=",
            Compare::Eq => "==",
            Compare::Ne => "!=",
        }
    }

    /// Whether `a` stands in this relation to `b`; two values of different kinds compare
    /// false, except that they are not equal.
    pub fn holds(self, a: &Value, b: &Value) -> bool {
        let order = match (a, b) {
            (Value::Number(x), Value::Number(y)) => x.partial_cmp(y),
            _ => None,
        };
        match (self, a, b) {
            (Compare::Lt, _, _) => order.is_some_and(|o| o == std::cmp::Ordering::Less),
            (Compare::Le, _, _) => order.is_some_and(|o| o != std::cmp::Ordering::Greater),
            (Compare::Gt, _, _) => order.is_some_and(|o| o == std::cmp::Ordering::Greater),
            (Compare::Ge, _, _) => order.is_some_and(|o| o != std::cmp::Ordering::Less),
            (Compare::Eq, _, _) => a == b,
            (Compare::Ne, _, _) => a != b,
        }
    }
}

/// One condition of a transition: the parameter `param`, compared with `value` as `op` says,
/// and (with `was`) having had that value at the step before.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Condition {
    /// The parameter's name.
    pub param: String,
    /// The comparison.
    pub op: Compare,
    /// What the parameter is compared with, of its kind.
    pub value: Value,
    /// What the parameter was at the step before, of its kind: an edge (`grounded` false
    /// before and true now). Left out: only now counts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub was: Option<Value>,
}

/// How fast a state's clock runs against what it plays: a number (a constant multiplier,
/// 1 the clip's own rate) or `"speed_over_declared"` in a file.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Rate {
    /// A constant multiplier: 1 is the clip's own rate.
    Fixed(f64),
    /// The speed the host hands over (`speed_mps`) over the speed the clip was captured at,
    /// clamped by the host (the renderer's 0.5 to 2). A state of this rate is a gait.
    SpeedOverDeclared,
}

impl Serialize for Rate {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Rate::Fixed(r) => serializer.serialize_f64(*r),
            Rate::SpeedOverDeclared => serializer.serialize_str("speed_over_declared"),
        }
    }
}

impl<'de> Deserialize<'de> for Rate {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match Json::deserialize(deserializer)? {
            Json::Number(n) => n
                .as_f64()
                .filter(|r| r.is_finite() && *r > 0.0)
                .map(Rate::Fixed)
                .ok_or_else(|| {
                    serde::de::Error::custom(
                        "a rate is a number above 0 or \"speed_over_declared\"",
                    )
                }),
            Json::String(s) if s == "speed_over_declared" => Ok(Rate::SpeedOverDeclared),
            _ => Err(serde::de::Error::custom(
                "a rate is a number above 0 or \"speed_over_declared\"",
            )),
        }
    }
}

impl Default for Rate {
    fn default() -> Self {
        Rate::Fixed(1.0)
    }
}

/// Whether a state's clip plays over and over, or once and holds its last key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Play {
    /// Over and over.
    #[default]
    Loop,
    /// Once, holding the last key.
    OnceHold,
}

/// What plays when a file holds none of a state's clips.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LastResort {
    /// The stance pose of the posture (the renderer's): the state is entered all the same.
    #[default]
    Stance,
    /// Nothing: the state exists only when the file holds its clip, and no transition to
    /// it is taken.
    None,
}

/// The posture a state's clip is authored for, as the bands of the stance ladder.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Band {
    /// Standing.
    #[default]
    Stand,
    /// Crouched.
    Crouch,
    /// Prone.
    Prone,
}

impl Band {
    /// How it is said, as a command gives the stance.
    pub fn name(self) -> &'static str {
        match self {
            Band::Stand => "stand",
            Band::Crouch => "crouch",
            Band::Prone => "prone",
        }
    }
}

/// A least time before a transition may be taken, or before any leaves a state: a number
/// of seconds, `"clip"` or `"tick"` in a file.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MinTime {
    /// Seconds since the source state was entered.
    Seconds(f64),
    /// As long as the clip the source state plays: the state is left once its clip has
    /// played once (a landing).
    Clip,
    /// One step: the state is never left on the step it was entered, and may be on the next.
    /// A behaviour's search is not given up on the tick it begins, whatever its parameters
    /// say then.
    Tick,
}

impl Serialize for MinTime {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            MinTime::Seconds(t) => serializer.serialize_f64(*t),
            MinTime::Clip => serializer.serialize_str("clip"),
            MinTime::Tick => serializer.serialize_str("tick"),
        }
    }
}

impl<'de> Deserialize<'de> for MinTime {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match Json::deserialize(deserializer)? {
            Json::Number(n) => n
                .as_f64()
                .filter(|t| t.is_finite() && *t >= 0.0)
                .map(MinTime::Seconds)
                .ok_or_else(|| serde::de::Error::custom(min_time_rule())),
            Json::String(s) if s == "clip" => Ok(MinTime::Clip),
            Json::String(s) if s == "tick" => Ok(MinTime::Tick),
            _ => Err(serde::de::Error::custom(min_time_rule())),
        }
    }
}

impl Default for MinTime {
    fn default() -> Self {
        MinTime::Seconds(0.0)
    }
}

impl MinTime {
    /// The seconds it asks for, given that the source state's clip is `clip_s` long (0 for
    /// the stance pose) and that a step is `dt_s`.
    pub fn seconds(self, clip_s: f64, dt_s: f64) -> f64 {
        match self {
            MinTime::Seconds(s) => s,
            MinTime::Clip => clip_s,
            MinTime::Tick => dt_s,
        }
    }
}

/// A parameter of a machine: what the host feeds it, and what it starts at.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Parameter {
    /// Its name, unique in the machine.
    pub name: String,
    /// Number or bool.
    pub kind: Kind,
    /// Its value before the host feeds it, of its kind; 0 or false when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<Value>,
    /// Its unit, for people (`mps`, `deg`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    /// A sentence or two.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc: Option<String>,
}

/// A state of a machine.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StateDef {
    /// Its id, unique in the machine.
    pub id: String,
    /// The clip it plays, with the eight-direction variants a file holds for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip: Option<String>,
    /// The clips that stand in when the file holds none of those before them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fallback: Vec<String>,
    /// What plays when the file holds none of them all.
    #[serde(default)]
    pub last_resort: LastResort,
    /// The file may lack every clip of the chain without a word: a turn, a jump or a landing,
    /// which most files do not have. Nothing is said for `asset.list` then (the state is not
    /// entered all the same, by `last_resort`); a state that is not `optional` and lacks its
    /// clips is a sentence, so the author knows.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub optional: bool,
    /// How fast it plays.
    #[serde(default)]
    pub rate: Rate,
    /// Over and over, or once.
    #[serde(default)]
    pub play: Play,
    /// The posture its clip is authored for.
    #[serde(default)]
    pub band: Band,
    /// The least time before a transition leaves it, unless the transition names its own:
    /// seconds, `"clip"` or `"tick"`.
    #[serde(default)]
    pub min_time_s: MinTime,
    /// A sentence or two.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc: Option<String>,
}

/// A transition from a state (or any state) to a state.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Transition {
    /// The state it leaves, or `*` for every state.
    pub from: String,
    /// The state it enters.
    pub to: String,
    /// What must all hold; empty: always.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub when: Vec<Condition>,
    /// The least time in the source state before it may be taken; left out, the source
    /// state's own. `0` takes it whatever the source state says (an interrupt). A number of
    /// seconds, `"clip"` or `"tick"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_time_s: Option<MinTime>,
    /// How long its crossfade is; left out, the machine's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fade_s: Option<f64>,
    /// Among the transitions that may be taken, the highest wins; ties go to the first in
    /// the file.
    #[serde(default)]
    pub priority: i32,
    /// A sentence or two.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc: Option<String>,
}

/// A state machine as a document, checked ([`Machine::parse`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Machine {
    /// The format, [`GRAPH_FORMAT`].
    pub gamecraft_graph: u32,
    /// Its id, unique among a project's machines; `locomotion` is the engine's own.
    pub id: String,
    /// Its name, for people.
    pub name: String,
    /// What it is for, in a few sentences.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    /// The crossfade of a transition that names none, seconds.
    #[serde(default = "default_fade")]
    pub fade_s: f64,
    /// The state a new instance is in before its first step.
    pub start: String,
    /// What the host feeds it.
    #[serde(default)]
    pub parameters: Vec<Parameter>,
    /// Its states.
    pub states: Vec<StateDef>,
    /// Its transitions, in the file's order.
    #[serde(default)]
    pub transitions: Vec<Transition>,
}

fn default_fade() -> f64 {
    DEFAULT_FADE_S
}

/// What was found wrong with a machine, or what is odd about it: one sentence each, naming
/// the machine, the state and the field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    /// Where: `transitions[3].to`, `states[2]`.
    pub field: String,
    /// What.
    pub said: String,
}

impl Finding {
    fn new(field: impl Into<String>, said: impl Into<String>) -> Finding {
        Finding {
            field: field.into(),
            said: said.into(),
        }
    }

    /// `field: said`.
    pub fn text(&self) -> String {
        format!("{}: {}", self.field, self.said)
    }
}

impl std::fmt::Display for Finding {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text())
    }
}

/// A machine that is not valid: its id (when it could be read) and what is wrong.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invalid {
    /// The machine's id, or `?` when the document could not be read at all.
    pub id: String,
    /// The first problem, then the rest.
    pub problems: Vec<Finding>,
}

impl Invalid {
    /// The problems as one sentence each, in order.
    pub fn sentences(&self) -> Vec<String> {
        self.problems.iter().map(Finding::text).collect()
    }
}

impl std::fmt::Display for Invalid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "graph `{}`: {}", self.id, self.sentences().join("; "))
    }
}

/// A check of a machine that is valid: what is odd about it, as warnings.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// A state no transition reaches, a cycle of transitions without conditions or a least
    /// time, a parameter nothing compares: one sentence each, naming the field.
    pub warnings: Vec<Finding>,
}

impl Machine {
    /// Parses and checks a machine document. Every problem names the machine, the state and
    /// the field: `graph `limp`: transitions[3].to `runn`: no state of that name; the
    /// states are: idle, walk, run`.
    pub fn parse(text: &str, file: &str) -> Result<Machine, String> {
        let value: Json = serde_json::from_str(text)
            .map_err(|e| format!("{file}: not a valid state machine: {e}"))?;
        Machine::from_value(&value, file)
    }

    /// Parses and checks a machine from JSON.
    pub fn from_value(value: &Json, file: &str) -> Result<Machine, String> {
        let machine = Machine::unchecked(value, file)?;
        machine
            .check()
            .map_err(|invalid| format!("{file}: {invalid}"))?;
        Ok(machine)
    }

    /// Parses a machine from JSON without checking it ([`Machine::check`]): for a check that
    /// reports the problems one by one (`graph.check`).
    pub fn unchecked(value: &Json, file: &str) -> Result<Machine, String> {
        serde_json::from_value(value.clone()).map_err(|e| {
            let id = value
                .get("id")
                .and_then(Json::as_str)
                .map_or_else(|| "?".to_string(), str::to_string);
            format!("{file}: graph `{id}`: not a valid state machine: {e}")
        })
    }

    /// What is wrong with the machine (an error) and what is odd about it (warnings), each
    /// naming the field. A machine that parses may still be wrong: a transition to a state
    /// that does not exist, a condition on a parameter the machine does not have, a number
    /// compared with a flag, a state that can never be entered, sizes over the caps.
    pub fn check(&self) -> Result<Report, Invalid> {
        let mut problems = Vec::new();
        problems.extend(plain_id(&self.id).err().map(|e| Finding::new("id", e)));
        if self.gamecraft_graph != GRAPH_FORMAT {
            problems.push(Finding::new(
                "gamecraft_graph",
                format!(
                    "the format is {} and this engine reads {GRAPH_FORMAT}",
                    self.gamecraft_graph
                ),
            ));
        }
        if self.name.is_empty() || chars(&self.name) > MAX_NAME_CHARS {
            problems.push(Finding::new(
                "name",
                format!("a machine's name is 1 to {MAX_NAME_CHARS} characters"),
            ));
        }
        if let Some(summary) = &self.summary
            && chars(summary) > MAX_TEXT_CHARS
        {
            problems.push(Finding::new(
                "summary",
                format!("at most {MAX_TEXT_CHARS} characters"),
            ));
        }
        if !self.fade_s.is_finite() || self.fade_s < 0.0 || self.fade_s > MAX_FADE_S {
            problems.push(Finding::new(
                "fade_s",
                format!("a fade is 0 to {MAX_FADE_S} seconds"),
            ));
        }
        // Everything that can be checked is said at once, so an author fixes a file in one go.
        problems.extend(self.check_parameters());
        problems.extend(self.check_states());
        if self.state(&self.start).is_none() {
            problems.push(Finding::new(
                format!("start `{}`", self.start),
                format!(
                    "no state of that name; the states are: {}",
                    listed(&self.ids())
                ),
            ));
        }
        problems.extend(self.check_transitions());
        if !problems.is_empty() {
            return Err(self.invalid(problems));
        }
        Ok(self.report())
    }

    fn invalid(&self, problems: Vec<Finding>) -> Invalid {
        Invalid {
            id: self.id.clone(),
            problems,
        }
    }

    /// The states' ids, in order.
    fn ids(&self) -> Vec<&str> {
        self.states.iter().map(|s| s.id.as_str()).collect()
    }

    fn check_parameters(&self) -> Vec<Finding> {
        let mut problems = Vec::new();
        let mut names: Vec<&str> = Vec::new();
        if self.parameters.len() > MAX_PARAMETERS {
            problems.push(Finding::new(
                "parameters",
                format!("a machine has at most {MAX_PARAMETERS} parameters"),
            ));
        }
        for (i, p) in self.parameters.iter().enumerate() {
            let field = format!("parameters[{i}]");
            problems.extend(
                plain_id(&p.name)
                    .err()
                    .map(|e| Finding::new(format!("{field}.name"), e)),
            );
            if names.contains(&p.name.as_str()) {
                problems.push(Finding::new(
                    format!("{field}.name"),
                    format!("{:?} is the name of an earlier parameter", p.name),
                ));
            }
            names.push(p.name.as_str());
            if let Some(d) = &p.default {
                if d.kind() != p.kind {
                    problems.push(Finding::new(
                        format!("{field}.default"),
                        format!("{} for a {} parameter", d.kind().name(), p.kind.name()),
                    ));
                }
                if d.number().is_some_and(|n| !n.is_finite()) {
                    problems.push(Finding::new(
                        format!("{field}.default"),
                        "a number that is not finite",
                    ));
                }
            }
            if let Some(unit) = &p.unit
                && (unit.is_empty() || chars(unit) > 32)
            {
                problems.push(Finding::new(
                    format!("{field}.unit"),
                    "a unit is 1 to 32 characters",
                ));
            }
            if let Some(doc) = &p.doc
                && chars(doc) > MAX_TEXT_CHARS
            {
                problems.push(Finding::new(
                    format!("{field}.doc"),
                    format!("at most {MAX_TEXT_CHARS} characters"),
                ));
            }
        }
        problems
    }

    fn check_states(&self) -> Vec<Finding> {
        let mut problems = Vec::new();
        let mut ids: Vec<&str> = Vec::new();
        if self.states.is_empty() || self.states.len() > MAX_STATES {
            problems.push(Finding::new(
                "states",
                format!("a machine has 1 to {MAX_STATES} states"),
            ));
        }
        let clip_name = |c: &str| c.is_empty() || chars(c) > MAX_CLIP_NAME_CHARS;
        for (i, s) in self.states.iter().enumerate() {
            let field = format!("states[{i}]");
            problems.extend(
                plain_id(&s.id)
                    .err()
                    .map(|e| Finding::new(format!("{field}.id"), e)),
            );
            if ids.contains(&s.id.as_str()) {
                problems.push(Finding::new(
                    format!("{field}.id"),
                    format!("{:?} is the id of an earlier state", s.id),
                ));
            }
            ids.push(s.id.as_str());
            if s.clip.as_deref().is_some_and(clip_name) {
                problems.push(Finding::new(
                    format!("{field}.clip"),
                    format!("a clip's name is 1 to {MAX_CLIP_NAME_CHARS} characters"),
                ));
            }
            if s.fallback.len() > MAX_FALLBACK {
                problems.push(Finding::new(
                    format!("{field}.fallback"),
                    format!("a state has at most {MAX_FALLBACK} clips that stand in"),
                ));
            }
            for (k, c) in s.fallback.iter().enumerate() {
                if clip_name(c) {
                    problems.push(Finding::new(
                        format!("{field}.fallback[{k}]"),
                        format!("a clip's name is 1 to {MAX_CLIP_NAME_CHARS} characters"),
                    ));
                }
            }
            if s.clip.is_none() && !s.fallback.is_empty() {
                problems.push(Finding::new(
                    format!("{field}.fallback"),
                    "clips that stand in for nothing: the state names no clip",
                ));
            }
            if s.clip.is_none() && s.last_resort == LastResort::None {
                problems.push(Finding::new(
                    format!("{field}.last_resort"),
                    "`none` for a state that names no clip: it can never be entered; name a \
                     clip or let the stance pose play",
                ));
            }
            match s.rate {
                Rate::Fixed(r) if !r.is_finite() || r <= 0.0 || r > MAX_RATE => {
                    problems.push(Finding::new(
                        format!("{field}.rate"),
                        format!("a constant rate is above 0 and at most {MAX_RATE}"),
                    ));
                }
                _ => {}
            }
            if let MinTime::Seconds(t) = s.min_time_s
                && bad_min_time(t)
            {
                problems.push(Finding::new(format!("{field}.min_time_s"), min_time_rule()));
            }
            if let Some(doc) = &s.doc
                && chars(doc) > MAX_TEXT_CHARS
            {
                problems.push(Finding::new(
                    format!("{field}.doc"),
                    format!("at most {MAX_TEXT_CHARS} characters"),
                ));
            }
        }
        problems
    }

    fn check_transitions(&self) -> Vec<Finding> {
        let mut problems = Vec::new();
        if self.transitions.len() > MAX_TRANSITIONS {
            problems.push(Finding::new(
                "transitions",
                format!("a machine has at most {MAX_TRANSITIONS} transitions"),
            ));
        }
        for (i, t) in self.transitions.iter().enumerate() {
            let field = format!("transitions[{i}]");
            if t.from != ANY && self.state(&t.from).is_none() {
                problems.push(Finding::new(
                    format!("{field}.from `{}`", t.from),
                    format!(
                        "no state of that name (or `*` for every state); the states are: {}",
                        listed(&self.ids())
                    ),
                ));
            }
            if self.state(&t.to).is_none() {
                problems.push(Finding::new(
                    format!("{field}.to `{}`", t.to),
                    format!(
                        "no state of that name; the states are: {}",
                        listed(&self.ids())
                    ),
                ));
            }
            if t.when.len() > MAX_CONDITIONS {
                problems.push(Finding::new(
                    format!("{field}.when"),
                    format!("a transition has at most {MAX_CONDITIONS} conditions"),
                ));
            }
            for (k, c) in t.when.iter().enumerate() {
                let at = format!("{field}.when[{k}]");
                match self.parameter(&c.param) {
                    None => problems.push(Finding::new(
                        format!("{at}.param `{}`", c.param),
                        format!(
                            "the machine has no parameter of that name; the parameters are: {}",
                            listed(
                                &self
                                    .parameters
                                    .iter()
                                    .map(|p| p.name.as_str())
                                    .collect::<Vec<_>>()
                            )
                        ),
                    )),
                    Some(p) => {
                        if c.value.kind() != p.kind {
                            problems.push(Finding::new(
                                format!("{at}.value"),
                                format!(
                                    "{} for a {} parameter",
                                    c.value.kind().name(),
                                    p.kind.name()
                                ),
                            ));
                        }
                        if let Some(was) = &c.was
                            && was.kind() != p.kind
                        {
                            problems.push(Finding::new(
                                format!("{at}.was"),
                                format!("{} for a {} parameter", was.kind().name(), p.kind.name()),
                            ));
                        }
                        if p.kind == Kind::Bool && !matches!(c.op, Compare::Eq | Compare::Ne) {
                            problems.push(Finding::new(
                                format!("{at}.op"),
                                format!(
                                    "`{}` asks a number; a bool parameter is compared with == or \
                                     !=",
                                    c.op.name()
                                ),
                            ));
                        }
                    }
                }
            }
            if let Some(MinTime::Seconds(s)) = t.min_time_s
                && bad_min_time(s)
            {
                problems.push(Finding::new(format!("{field}.min_time_s"), min_time_rule()));
            }
            if let Some(f) = t.fade_s
                && (!f.is_finite() || f < 0.0 || f > MAX_FADE_S)
            {
                problems.push(Finding::new(
                    format!("{field}.fade_s"),
                    format!("a fade is 0 to {MAX_FADE_S} seconds"),
                ));
            }
            if let Some(doc) = &t.doc
                && chars(doc) > MAX_TEXT_CHARS
            {
                problems.push(Finding::new(
                    format!("{field}.doc"),
                    format!("at most {MAX_TEXT_CHARS} characters"),
                ));
            }
        }
        problems
    }

    /// The warnings about a valid machine: a state no transition reaches, a cycle of
    /// transitions without conditions or a least time. A parameter no condition reads is not
    /// one: the host feeds parameters for its own use too (the renderer blends a clip's
    /// directional variants by `move_dir_deg`, whatever the transitions read).
    fn report(&self) -> Report {
        let mut warnings = Vec::new();
        let n = self.states.len();
        // Which states a transition reaches from the start, over every transition whatever
        // its conditions: what is surely never entered, not what a given host never feeds.
        let mut reached = vec![false; n];
        if let Some((s, _)) = self.state(&self.start)
            && let Some(at) = reached.get_mut(s)
        {
            *at = true;
        }
        // Bounded: every pass marks one more state, or ends.
        for _ in 0..=n {
            let mut marked = false;
            for t in &self.transitions {
                let Some((to, _)) = self.state(&t.to) else {
                    continue;
                };
                let from_reached = self
                    .state(&t.from)
                    .and_then(|(s, _)| reached.get(s))
                    .copied()
                    .unwrap_or(false);
                if (t.from == ANY || from_reached)
                    && let Some(at) = reached.get_mut(to)
                    && !*at
                {
                    *at = true;
                    marked = true;
                }
            }
            if !marked {
                break;
            }
        }
        for (i, s) in self.states.iter().enumerate() {
            if !reached.get(i).copied().unwrap_or(false) {
                warnings.push(Finding::new(
                    format!("states[{i}]"),
                    format!("no transition reaches state `{}`", s.id),
                ));
            }
        }
        // A cycle of transitions without conditions and without a least time, each the one
        // the evaluator takes first (its priority, then the file's order): taken in one step
        // until the bound stops it.
        for start in 0..n {
            let mut path = vec![start];
            let mut seen = vec![false; n];
            if let Some(at) = seen.get_mut(start) {
                *at = true;
            }
            // Bounded: a path without a repeat is at most as long as there are states.
            for _ in 0..=n {
                let Some(next) = path.last().and_then(|&s| self.zero_time_exit(s)) else {
                    break;
                };
                if next == start {
                    let names: Vec<String> = path
                        .iter()
                        .filter_map(|&i| self.states.get(i))
                        .map(|s| s.id.clone())
                        .collect();
                    warnings.push(Finding::new(
                        "transitions",
                        format!(
                            "a cycle of transitions without conditions or a least time: {} → \
                             {start}; at most {MAX_HOPS} transitions are taken in one step",
                            names.join(" → "),
                            start = self.states.get(start).map_or("", |s| s.id.as_str())
                        ),
                    ));
                    break;
                }
                if let Some(at) = seen.get_mut(next) {
                    *at = true;
                }
                path.push(next);
            }
            if !warnings.is_empty() {
                break;
            }
        }
        Report { warnings }
    }

    /// The state an unconditional, untimed transition takes `from` to first (its priority,
    /// then the file's order), to another state; `None` when it holds or leaves by a least
    /// time.
    fn zero_time_exit(&self, from: usize) -> Option<usize> {
        let mut best: Option<(i32, usize)> = None;
        for t in &self.transitions {
            if !t.when.is_empty() {
                continue;
            }
            let own = self.state(&t.from).is_some_and(|(s, _)| s == from);
            if !(own || t.from == ANY) {
                continue;
            }
            let min = t.min_time_s.unwrap_or_else(|| {
                self.states
                    .get(from)
                    .map_or(MinTime::Seconds(0.0), |s| s.min_time_s)
            });
            if min.seconds(1.0, 1.0) > 0.0 {
                continue;
            }
            let Some((to, _)) = self.state(&t.to) else {
                continue;
            };
            if to != from && best.is_none_or(|(p, _)| t.priority > p) {
                best = Some((t.priority, to));
            }
        }
        best.map(|(_, to)| to)
    }

    /// The parameter called `name`.
    pub fn parameter(&self, name: &str) -> Option<&Parameter> {
        self.parameters.iter().find(|p| p.name == name)
    }

    /// The state called `id`, and its place among the states.
    pub fn state(&self, id: &str) -> Option<(usize, &StateDef)> {
        self.states.iter().enumerate().find(|(_, s)| s.id == id)
    }

    /// The place of the start state among the states (0 when the document has none, which
    /// the check refuses): where a new instance is before its first step.
    pub fn start_state(&self) -> usize {
        self.state(&self.start).map_or(0, |(i, _)| i)
    }

    /// The machine as JSON, in a stable order (the struct's).
    pub fn to_json(&self) -> Json {
        serde_json::to_value(self).unwrap_or(Json::Null)
    }

    /// The machine as pretty text, as a pack writes it.
    pub fn to_text(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }
}

/// Whether a least time of `min` (left out: 0) holds nothing.
fn untimed(min: Option<MinTime>) -> bool {
    match min {
        None => true,
        Some(MinTime::Seconds(s)) => s == 0.0,
        Some(MinTime::Clip | MinTime::Tick) => false,
    }
}

fn bad_min_time(s: f64) -> bool {
    !s.is_finite() || s < 0.0 || s > MAX_MIN_TIME_S
}

fn min_time_rule() -> String {
    format!("min_time_s: a least time is 0 to {MAX_MIN_TIME_S} seconds, \"clip\" or \"tick\"")
}

/// The name among `names` nearest to `name` by its letters (the fewest changes), the first
/// of equals; `None` for an empty `name` or an empty list. What a sentence offers as the
/// nearest valid name.
pub fn nearest<'a>(name: &str, names: &[&'a str]) -> Option<&'a str> {
    if name.is_empty() || names.is_empty() {
        return None;
    }
    let mut best: Option<(usize, &str)> = None;
    for candidate in names {
        let d = changes(name, candidate);
        if best.is_none_or(|(b, _)| d < b) {
            best = Some((d, candidate));
        }
    }
    best.map(|(_, n)| n)
}

/// How many single-letter changes (a put-in, a taking-out or a swap) turn `a` into `b`.
/// Bounded by the lengths: an author's typo is short.
fn changes(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let (n, m) = (a.len(), b.len());
    // One row of the matrix of edit distances, the one before it kept as `old`.
    let mut old: Vec<usize> = (0..=m).collect();
    let mut row = vec![0usize; m + 1];
    for i in 1..=n {
        if let Some(at) = row.first_mut() {
            *at = i;
        }
        for j in 1..=m {
            let cost = usize::from(a.get(i - 1) != b.get(j - 1));
            let put_in = row.get(j - 1).copied().unwrap_or(0);
            let take_out = old.get(j).copied().unwrap_or(0);
            let swap = old.get(j - 1).copied().unwrap_or(0);
            let best = swap
                .saturating_add(cost)
                .min(put_in.saturating_add(1))
                .min(take_out.saturating_add(1));
            if let Some(at) = row.get_mut(j) {
                *at = best;
            }
        }
        std::mem::swap(&mut old, &mut row);
    }
    old.get(m).copied().unwrap_or(m)
}

/// `name`, or why it cannot be an id.
fn plain_id(name: &str) -> Result<&str, String> {
    let ok = !name.is_empty()
        && name.len() <= MAX_ID_CHARS
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if ok {
        Ok(name)
    } else {
        Err(format!(
            "an id is 1 to {MAX_ID_CHARS} ASCII letters, digits, `-` and `_`, got {name:?}"
        ))
    }
}

fn chars(text: &str) -> usize {
    text.chars().count()
}

/// A list in words: `a`, `a and b`, `a, b and c`.
fn listed(names: &[&str]) -> String {
    let last = names.len().saturating_sub(1);
    match (names.first(), names.get(1)) {
        (Some(one), None) => (*one).to_string(),
        (Some(one), Some(two)) if names.len() == 2 => format!("{one} and {two}"),
        (Some(_), Some(_)) => format!(
            "{} and {}",
            names
                .iter()
                .take(last)
                .copied()
                .collect::<Vec<_>>()
                .join(", "),
            names.get(last).copied().unwrap_or("")
        ),
        _ => String::new(),
    }
}

/// The parameter values a step runs with: one per parameter of the machine, in its order.
#[derive(Clone, Debug, PartialEq)]
pub struct Params {
    values: Vec<Value>,
}

impl Params {
    /// Every parameter at its default.
    pub fn defaults(machine: &Machine) -> Params {
        Params {
            values: machine
                .parameters
                .iter()
                .map(|p| p.default.unwrap_or_else(|| p.kind.default_value()))
                .collect(),
        }
    }

    /// Sets the parameter `name` to `value`; `false` when the machine has no such parameter
    /// or the value is of another kind, and nothing changes.
    pub fn set(&mut self, machine: &Machine, name: &str, value: Value) -> bool {
        let Some(i) = machine.parameters.iter().position(|p| p.name == name) else {
            return false;
        };
        if machine
            .parameters
            .get(i)
            .is_some_and(|p| p.kind != value.kind())
        {
            return false;
        }
        self.values
            .resize(machine.parameters.len(), Value::Number(0.0));
        if let Some(at) = self.values.get_mut(i) {
            *at = value;
        }
        true
    }

    /// Sets a number parameter; `false` as [`Params::set`].
    pub fn set_number(&mut self, machine: &Machine, name: &str, n: f64) -> bool {
        self.set(
            machine,
            name,
            Value::Number(if n.is_finite() { n } else { 0.0 }),
        )
    }

    /// Sets a bool parameter; `false` as [`Params::set`].
    pub fn set_flag(&mut self, machine: &Machine, name: &str, b: bool) -> bool {
        self.set(machine, name, Value::Bool(b))
    }

    /// A parameter's value.
    pub fn get(&self, machine: &Machine, name: &str) -> Option<Value> {
        let i = machine.parameters.iter().position(|p| p.name == name)?;
        self.values.get(i).copied()
    }

    /// Every parameter's value with its name, in the machine's order.
    pub fn entries<'m>(&self, machine: &'m Machine) -> Vec<(&'m str, Value)> {
        machine
            .parameters
            .iter()
            .zip(&self.values)
            .map(|(p, v)| (p.name.as_str(), *v))
            .collect()
    }

    /// The values as JSON, by name.
    pub fn to_json(&self, machine: &Machine) -> Json {
        let mut out = serde_json::Map::new();
        for (p, v) in machine.parameters.iter().zip(&self.values) {
            out.insert(p.name.clone(), v.to_json());
        }
        Json::Object(out)
    }
}

/// What a state plays, as the host hands it to the evaluator: it knows the clips, the
/// machine does not.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClipPlay {
    /// How long the clip is, seconds: a looping clock wraps at it, one that plays once stops
    /// at it.
    pub length_s: f64,
    /// Whether it plays over and over.
    pub loops: bool,
}

/// What each state plays, by its place among the machine's states: the renderer over a
/// file's clips. Pure: no clock, no GPU.
pub trait Clips {
    /// The clip the state plays; `None` when it plays nothing of its own (the stance pose, or
    /// nothing at all).
    fn clip(&self, state: usize) -> Option<ClipPlay>;

    /// How fast the state's clock runs against its clip's own for these parameter values: 1
    /// for a state that plays nothing or at its own rate.
    fn rate(&self, state: usize, params: &Params) -> f64;
}

/// No state plays anything: a machine without clips (a behaviour's, one day).
impl Clips for () {
    fn clip(&self, _state: usize) -> Option<ClipPlay> {
        None
    }

    fn rate(&self, _state: usize, _params: &Params) -> f64 {
        1.0
    }
}

/// One state that still plays: which one, where its clock is, how long it has been in, and
/// the crossfade it entered with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layer {
    /// Its place among the machine's states.
    pub state: usize,
    /// Seconds of its clip (at its own rate): a looping clock wraps at the clip's length.
    pub time_s: f64,
    /// Seconds since it was entered.
    pub since_s: f64,
    /// The crossfade it entered with, seconds.
    pub fade_s: f64,
}

/// What a step found odd.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// More transitions were ready in one step than [`MAX_HOPS`]: a cycle without conditions
    /// or a least time. The last state [`MAX_HOPS`] reached is kept.
    HopsExhausted,
}

impl Problem {
    /// The sentence.
    pub fn text(self) -> &'static str {
        match self {
            Problem::HopsExhausted => {
                "more transitions were ready in one step than the bound of 8: a cycle of \
                 transitions without conditions or a least time; the state the eighth entered \
                 is kept"
            }
        }
    }
}

/// One state that plays after a step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ActiveLayer {
    /// Its place among the machine's states.
    pub state: usize,
    /// Its share of the picture, 0 to 1; the shares of a step sum to one.
    pub share: f32,
    /// Its clock, seconds of its clip.
    pub time_s: f64,
    /// Seconds since it was entered.
    pub since_s: f64,
}

/// What plays after a step: the states that still count, the oldest first, the last the one
/// now.
#[derive(Clone, Debug, PartialEq)]
pub struct Active {
    /// The layers, at most [`MAX_LAYERS`]; the last is the current state.
    pub layers: Vec<ActiveLayer>,
    /// What the step found odd; empty when nothing.
    pub problems: Vec<Problem>,
}

impl Active {
    /// The state now; `None` before anything was stepped.
    pub fn current(&self) -> Option<usize> {
        self.layers.last().map(|l| l.state)
    }

    /// The share of `state` in the picture, 0 when it does not play.
    pub fn share_of(&self, state: usize) -> f32 {
        self.layers
            .iter()
            .filter(|l| l.state == state)
            .map(|l| l.share)
            .sum()
    }
}

/// A machine running for one thing (a character): the states that still play and what the
/// parameters were at the step before. A new one is in the machine's start state.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Instance {
    layers: Vec<Layer>,
    before: Vec<Value>,
    stepped: bool,
}

impl Instance {
    /// A new instance, in the machine's start state, before its first step.
    pub fn new() -> Instance {
        Instance::default()
    }

    /// An instance that entered `state` on the step before: nothing plays under it, its
    /// clock and the time since entry are 0, and its first step sees no edge. For a host
    /// whose machine has no one start state (a behaviour's, which starts in the state that
    /// does its mode's doing) and for one that puts an instance into another state (the same
    /// behaviour, another mode).
    pub fn in_state(state: usize) -> Instance {
        Instance {
            layers: vec![Layer {
                state,
                time_s: 0.0,
                since_s: 0.0,
                fade_s: 0.0,
            }],
            before: Vec::new(),
            stepped: false,
        }
    }

    /// The state now; `None` before anything was stepped.
    pub fn current(&self) -> Option<usize> {
        self.layers.last().map(|l| l.state)
    }

    /// The states that still play, the oldest first, with their clocks.
    pub fn layers(&self) -> &[Layer] {
        &self.layers
    }

    /// Keeps only the state now, as if nothing played under it: for a host whose states do
    /// not crossfade (a behaviour's), so the states it left never pile up to the cap. The
    /// state now keeps its clocks and the step before's values.
    pub fn collapse(&mut self) {
        let drop = self.layers.len().saturating_sub(1);
        self.layers.drain(..drop);
    }

    /// What the instance keeps: the states that still play with their clocks, and for a
    /// stepped instance the values of the step before. For a host that hashes an instance
    /// under its own mark (a behaviour on a pack's graph); a picture is never hashed.
    pub fn write_hash(&self, hasher: &mut StateHasher) {
        hasher.write_u64(self.layers.len() as u64);
        for layer in &self.layers {
            hasher.write_u64(layer.state as u64);
            hasher.write_f64(layer.time_s);
            hasher.write_f64(layer.since_s);
        }
        hasher.write_bool(self.stepped);
        hasher.write_u64(self.before.len() as u64);
        for value in &self.before {
            match value {
                Value::Number(n) => {
                    hasher.write_bool(true);
                    hasher.write_f64(*n);
                }
                Value::Bool(b) => {
                    hasher.write_bool(false);
                    hasher.write_bool(*b);
                }
            }
        }
    }

    /// One step of `dt_s` seconds (not a positive finite number: 0). Every state that plays
    /// runs its clock; the transitions whose conditions hold are taken, at most
    /// [`MAX_HOPS`] of them, the first that leads elsewhere entering over a crossfade; a
    /// transition to the state it is in holds it. The first step enters a state without a
    /// fade, and sees no edge: every parameter was what it is now. Deterministic: the same
    /// machine, clips, values and steps give the same bits.
    pub fn step(
        &mut self,
        machine: &Machine,
        clips: &dyn Clips,
        params: &Params,
        dt_s: f64,
    ) -> Active {
        let dt = if dt_s.is_finite() && dt_s > 0.0 {
            dt_s
        } else {
            0.0
        };

        // 1. What plays runs on.
        for layer in &mut self.layers {
            let rate = clips.rate(layer.state, params);
            layer.time_s = advance(clips.clip(layer.state), rate, layer.time_s, dt);
            layer.since_s += dt;
        }
        let now: &[Value] = &params.values;
        let before: &[Value] = if self.stepped { &self.before } else { now };
        let holds = |c: &Condition| {
            let Some(i) = machine.parameters.iter().position(|p| p.name == c.param) else {
                return false;
            };
            let Some(v) = now.get(i) else {
                return false;
            };
            if !c.op.holds(v, &c.value) {
                return false;
            }
            match &c.was {
                None => true,
                Some(was) => before.get(i).is_some_and(|b| b == was),
            }
        };
        let start = machine.start_state();
        let playable = |state: usize| {
            clips.clip(state).is_some()
                || machine
                    .states
                    .get(state)
                    .is_some_and(|s| s.last_resort != LastResort::None)
        };
        // The transition to take from `from`, or `None`: the one with the highest priority
        // among those that may be taken now, the first of equal priority in the file.
        let next = |from: usize, since_s: f64, fresh: bool| -> Option<usize> {
            let mut best: Option<(i32, usize)> = None;
            for (i, t) in machine.transitions.iter().enumerate() {
                if t.from != ANY && machine.state(&t.from).is_none_or(|(s, _)| s != from) {
                    continue;
                }
                let min = t.min_time_s.unwrap_or_else(|| {
                    machine
                        .states
                        .get(from)
                        .map_or(MinTime::Seconds(0.0), |s| s.min_time_s)
                });
                if fresh && !untimed(Some(min)) {
                    continue;
                }
                let clip_s = clips.clip(from).map_or(0.0, |c| c.length_s);
                if since_s < min.seconds(clip_s, dt) {
                    continue;
                }
                let Some((to, _)) = machine.state(&t.to) else {
                    continue;
                };
                if !playable(to) || t.when.iter().any(|c| !holds(c)) {
                    continue;
                }
                if best.is_none_or(|(p, _)| t.priority > p) {
                    best = Some((t.priority, i));
                }
            }
            best.map(|(_, i)| {
                machine
                    .transitions
                    .get(i)
                    .and_then(|t| machine.state(&t.to))
                    .map_or(from, |(to, _)| to)
            })
        };

        // 2. Where the motion leads: followed from the state now, each state entered this
        // step only left by transitions without a least time, at most MAX_HOPS of them.
        let mut problems = Vec::new();
        let (top_before, mut current, mut entered, mut hops, mut since) = match self.layers.last() {
            Some(top) => (Some(*top), top.state, false, 0usize, top.since_s),
            None => (None, start, true, 0usize, 0.0),
        };
        while let Some(to) = next(current, since, entered) {
            if to == current {
                break;
            }
            if hops >= MAX_HOPS {
                problems.push(Problem::HopsExhausted);
                break;
            }
            hops += 1;
            current = to;
            entered = true;
            since = 0.0;
        }
        if let Some(top) = top_before {
            if current != top.state {
                let fade = fade_of(machine, self.layers.last().map(|l| l.state), current);
                self.layers.push(Layer {
                    state: current,
                    time_s: entry_time(machine, clips, top, current),
                    since_s: 0.0,
                    fade_s: fade,
                });
                if self.layers.len() > MAX_LAYERS {
                    self.layers.remove(0);
                }
            }
        } else {
            self.layers.push(Layer {
                state: current,
                time_s: 0.0,
                since_s: 0.0,
                fade_s: machine.fade_s,
            });
        }
        self.before = now.to_vec();
        self.stepped = true;

        // 3. What a finished fade leaves nothing of goes; the shares of the rest.
        let cut = covered(&self.layers);
        if cut > 0 {
            self.layers.drain(..cut);
        }
        let shares = layer_shares(&self.layers);
        Active {
            layers: self
                .layers
                .iter()
                .zip(&shares)
                .map(|(l, &share)| ActiveLayer {
                    state: l.state,
                    share,
                    time_s: l.time_s,
                    since_s: l.since_s,
                })
                .collect(),
            problems,
        }
    }
}

/// The fade the transition into `to` from `from` has: the first transition in the file that
/// goes there with a priority no lower than the others that do, its own fade or the
/// machine's.
fn fade_of(machine: &Machine, from: Option<usize>, to: usize) -> f64 {
    let from_id = from
        .and_then(|f| machine.states.get(f))
        .map(|s| s.id.as_str());
    let mut best: Option<(i32, Option<f64>)> = None;
    for t in &machine.transitions {
        let own = from_id.is_some_and(|id| t.from == id);
        if !(own || (from_id.is_some() && t.from == ANY))
            || t.to != machine.states.get(to).map_or("", |s| s.id.as_str())
        {
            continue;
        }
        if best.is_none_or(|(p, _)| t.priority > p) {
            best = Some((t.priority, t.fade_s));
        }
    }
    best.and_then(|(_, f)| f).unwrap_or(machine.fade_s)
}

/// Where a new state's clock starts: a gait that follows a gait starts where the old one is
/// in its cycle, so the feet change gait in step; anything else starts at 0.
fn entry_time(machine: &Machine, clips: &dyn Clips, top: Layer, to: usize) -> f64 {
    let gait = |s: usize| {
        machine
            .states
            .get(s)
            .is_some_and(|s| s.rate != Rate::Fixed(1.0))
    };
    if !(gait(top.state) && gait(to)) {
        return 0.0;
    }
    let (a, b) = (
        clips.clip(top.state).map_or(0.0, |c| c.length_s),
        clips.clip(to).map_or(0.0, |c| c.length_s),
    );
    if a > 0.0 && b > 0.0 {
        top.time_s / a * b
    } else {
        0.0
    }
}

/// Where the clock of a state is after `dt` seconds at `rate`: a looping clock wraps at the
/// clip's length, so a loop that ran for days keeps its phase; one that plays once stops at
/// the end. A state that plays nothing, or a clip of no length, has no clock.
fn advance(clip: Option<ClipPlay>, rate: f64, time_s: f64, dt: f64) -> f64 {
    let Some(clip) = clip else {
        return 0.0;
    };
    let period = clip.length_s;
    if period <= 0.0 {
        return 0.0;
    }
    let t = time_s + dt * rate;
    if clip.loops {
        t.rem_euclid(period)
    } else {
        t.min(period)
    }
}

/// How far a state's fade-in has come, 0 to 1: exactly 1 once it has lasted its fade.
fn faded_share(layer: &Layer) -> f32 {
    ((layer.since_s / layer.fade_s).min(1.0)) as f32
}

/// How many of the oldest states a finished fade leaves nothing of: those under a state that
/// has faded in completely (its share is exactly the whole picture).
fn covered(layers: &[Layer]) -> usize {
    let mut covered = false;
    let mut cut = layers.len();
    for (i, layer) in layers.iter().enumerate().rev() {
        if !covered {
            cut = i;
        }
        if faded_share(layer) >= 1.0 {
            covered = true;
        }
    }
    cut
}

/// How much of the picture each still-playing state is: the state now by how far its fade-in
/// has come (0 to 1), each one under it by what the fades above leave (so that they sum to
/// one at every time). When an unfinished state was dropped for lack of room, the rest are
/// scaled to sum to one again.
fn layer_shares(layers: &[Layer]) -> Vec<f32> {
    let mut shares = vec![0.0; layers.len()];
    let mut left = 1.0f32;
    for i in (0..layers.len()).rev() {
        let Some(layer) = layers.get(i) else {
            continue;
        };
        let faded = if i == 0 { 1.0 } else { faded_share(layer) };
        if let Some(share) = shares.get_mut(i) {
            *share = left * faded;
        }
        left *= 1.0 - faded;
    }
    let total: f32 = shares.iter().sum();
    if total > 0.0 && (total - 1.0).abs() > 1e-5 {
        shares.iter_mut().for_each(|s| *s /= total);
    }
    shares
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn machine(text: &str) -> Machine {
        Machine::parse(text, "test.graph.json").unwrap_or_else(|e| panic!("{e}"))
    }

    fn near(a: f32, b: f32, what: &str) {
        assert!((a - b).abs() < 1e-6, "{what}: {a} against {b}");
    }

    fn params(machine: &Machine, sets: &[(&str, Value)]) -> Params {
        let mut p = Params::defaults(machine);
        for (name, v) in sets {
            assert!(p.set(machine, name, *v), "{name}");
        }
        p
    }

    /// A lamp: off and on by a switch with hysteresis on a dial, held for a least time.
    const LAMP: &str = r#"{
        "gamecraft_graph": 1, "id": "lamp", "name": "Lamp", "start": "off",
        "parameters": [
            {"name": "dial", "kind": "number", "default": 0},
            {"name": "switch", "kind": "bool", "default": false}
        ],
        "states": [
            {"id": "off", "clip": "dark", "min_time_s": 0.5},
            {"id": "on", "clip": "lit"}
        ],
        "transitions": [
            {"from": "off", "to": "on", "when": [{"param": "dial", "op": ">", "value": 7}, {"param": "switch", "op": "==", "value": true}]},
            {"from": "on", "to": "off", "when": [{"param": "dial", "op": "<", "value": 3}, {"param": "switch", "op": "==", "value": true}]}
        ]
    }"#;

    struct Fixed(f64);
    impl Clips for Fixed {
        fn clip(&self, _state: usize) -> Option<ClipPlay> {
            Some(ClipPlay {
                length_s: self.0,
                loops: true,
            })
        }
        fn rate(&self, _state: usize, _params: &Params) -> f64 {
            1.0
        }
    }

    /// A condition fires on its comparison; a least time holds a transition; the first step
    /// enters without a fade and the shares sum to one.
    #[test]
    fn a_transition_fires_on_its_condition_after_its_least_time() {
        let m = machine(LAMP);
        assert_eq!(m.states.len(), 2);
        let mut instance = Instance::new();
        assert_eq!(instance.current(), None);
        let p = params(&m, &[("dial", Value::Number(1.0))]);
        let out = instance.step(&m, &Fixed(1.0), &p, 0.1);
        assert_eq!(out.current(), Some(0), "starts in `off`");
        assert_eq!(out.layers.len(), 1);
        assert_eq!(out.layers[0].share, 1.0);
        // The dial is high, but `off` holds for half a second.
        let p = params(
            &m,
            &[("dial", Value::Number(9.0)), ("switch", Value::Bool(true))],
        );
        let mut out = instance.step(&m, &Fixed(1.0), &p, 0.1);
        assert_eq!(out.current(), Some(0), "held by min_time_s");
        for _ in 0..3 {
            out = instance.step(&m, &Fixed(1.0), &p, 0.1);
        }
        assert_eq!(out.layers[0].since_s, 0.4);
        assert_eq!(out.current(), Some(0), "held to 0.4 s");
        // The step the least time is reached (0.5 s since entry) it is taken.
        out = instance.step(&m, &Fixed(1.0), &p, 0.1);
        assert_eq!(
            out.current(),
            Some(1),
            "fires once the least time has passed"
        );
        // The crossfade: the new state grows from exactly nothing to the whole picture.
        let out = instance.step(&m, &Fixed(1.0), &p, 0.1);
        let sum: f32 = out.layers.iter().map(|l| l.share).sum();
        assert!((sum - 1.0).abs() < 1e-6, "{sum}");
        assert!(
            out.layers[1].share > 0.4 && out.layers[1].share < 0.6,
            "{:?}",
            out.layers
        );
        // Hysteresis: the dial back to 5 does not switch off.
        let p = params(
            &m,
            &[("dial", Value::Number(5.0)), ("switch", Value::Bool(true))],
        );
        let out = instance.step(&m, &Fixed(1.0), &p, 0.1);
        assert_eq!(out.current(), Some(1));
        let p = params(
            &m,
            &[("dial", Value::Number(2.0)), ("switch", Value::Bool(true))],
        );
        for _ in 0..3 {
            let _ = instance.step(&m, &Fixed(1.0), &p, 0.1);
        }
        assert_eq!(instance.current(), Some(0));
    }

    /// Priority beats file order; equal priority goes to the first in the file; a transition
    /// to the state it is in holds it over lower priorities.
    #[test]
    fn priority_then_file_order_and_a_self_transition_holds() {
        let m = machine(
            r#"{
            "gamecraft_graph": 1, "id": "prio", "name": "Prio", "start": "a",
            "parameters": [{"name": "x", "kind": "number", "default": 0}],
            "states": [{"id": "a", "clip": "ca"}, {"id": "b", "clip": "cb"}, {"id": "c", "clip": "cc"}],
            "transitions": [
                {"from": "a", "to": "b", "when": [{"param": "x", "op": ">", "value": 0}]},
                {"from": "a", "to": "c", "when": [{"param": "x", "op": ">", "value": 0}], "priority": 1},
                {"from": "a", "to": "a", "when": [{"param": "x", "op": ">", "value": 0}], "priority": 2},
                {"from": "a", "to": "c", "when": [{"param": "x", "op": "<", "value": 0}], "priority": 1}
            ]
        }"#,
        );
        let mut instance = Instance::new();
        let low = params(&m, &[]);
        let high = params(&m, &[("x", Value::Number(1.0))]);
        let _ = instance.step(&m, &(), &low, 0.1);
        assert_eq!(instance.current(), Some(0));
        // The self-transition has the highest priority: a holds.
        let _ = instance.step(&m, &(), &high, 0.1);
        assert_eq!(instance.current(), Some(0));
        // Without it, c wins by priority over b; b's earlier place in the file is nothing.
        let mut m2 = m.clone();
        m2.transitions.remove(2);
        let m2 = Machine::from_value(&m2.to_json(), "test").unwrap();
        let mut instance = Instance::new();
        let _ = instance.step(&m2, &(), &low, 0.1);
        let _ = instance.step(&m2, &(), &high, 0.1);
        assert_eq!(instance.current(), Some(2));
        // Equal priority: the first in the file.
        let mut m3 = m.clone();
        m3.transitions.remove(2);
        m3.transitions.remove(1);
        let m3 = Machine::from_value(&m3.to_json(), "test").unwrap();
        let mut instance = Instance::new();
        let _ = instance.step(&m3, &(), &low, 0.1);
        let _ = instance.step(&m3, &(), &high, 0.1);
        assert_eq!(instance.current(), Some(1));
    }

    /// An edge: a condition with `was` holds only on the step the parameter changed, and
    /// never on the first step.
    #[test]
    fn an_edge_holds_for_one_step() {
        let m = machine(
            r#"{
            "gamecraft_graph": 1, "id": "edge", "name": "Edge", "start": "ground",
            "parameters": [{"name": "grounded", "kind": "bool", "default": true}],
            "states": [{"id": "ground", "clip": "stand"}, {"id": "land", "clip": "land", "last_resort": "none", "play": "once_hold", "min_time_s": "clip"},
                       {"id": "air", "clip": "jump", "last_resort": "none", "play": "once_hold"}],
            "transitions": [
                {"from": "*", "to": "air", "when": [{"param": "grounded", "op": "==", "value": false}], "min_time_s": 0},
                {"from": "*", "to": "land", "when": [{"param": "grounded", "op": "==", "value": true, "was": false}], "min_time_s": 0},
                {"from": "*", "to": "ground"}
            ]
        }"#,
        );
        struct One(f64);
        impl Clips for One {
            fn clip(&self, state: usize) -> Option<ClipPlay> {
                Some(ClipPlay {
                    length_s: if state == 1 { self.0 } else { 9.0 },
                    loops: state == 0,
                })
            }
            fn rate(&self, _state: usize, _params: &Params) -> f64 {
                1.0
            }
        }
        let mut instance = Instance::new();
        let grounded = params(&m, &[("grounded", Value::Bool(true))]);
        let air = params(&m, &[("grounded", Value::Bool(false))]);
        let _ = instance.step(&m, &One(0.3), &air, 0.1);
        assert_eq!(
            instance.current(),
            Some(2),
            "the first step enters through the transitions"
        );
        let _ = instance.step(&m, &One(0.3), &grounded, 0.1);
        assert_eq!(instance.current(), Some(1), "landed");
        // The landing holds for its clip: 0.3 s, the entry step and three more.
        let mut steps = 1;
        while instance.current() == Some(1) && steps < 10 {
            let _ = instance.step(&m, &One(0.3), &grounded, 0.1);
            steps += 1;
        }
        assert_eq!(
            (instance.current(), steps),
            (Some(0), 4),
            "the entry step and three more"
        );
        // A first step on the ground is no landing.
        let mut fresh = Instance::new();
        let _ = fresh.step(&m, &One(0.3), &grounded, 0.1);
        assert_eq!(fresh.current(), Some(0));
        // The jump interrupts the landing hold.
        let mut again = Instance::new();
        let _ = again.step(&m, &One(0.3), &air, 0.1);
        let _ = again.step(&m, &One(0.3), &grounded, 0.1);
        assert_eq!(again.current(), Some(1));
        let _ = again.step(&m, &One(0.3), &air, 0.1);
        assert_eq!(again.current(), Some(2));
    }

    /// At most four states play at once; the shares always sum to one and a state at share
    /// one drops the rest exactly.
    #[test]
    fn four_layers_at_most_and_a_finished_fade_drops_the_rest() {
        let m = machine(
            r#"{
            "gamecraft_graph": 1, "id": "four", "name": "Four", "start": "s0",
            "parameters": [{"name": "want", "kind": "number", "default": 0}],
            "states": [{"id": "s0", "clip": "c"}, {"id": "s1", "clip": "c"}, {"id": "s2", "clip": "c"}, {"id": "s3", "clip": "c"}, {"id": "s4", "clip": "c"}],
            "transitions": [
                {"from": "*", "to": "s4", "when": [{"param": "want", "op": "==", "value": 4}]},
                {"from": "*", "to": "s3", "when": [{"param": "want", "op": "==", "value": 3}]},
                {"from": "*", "to": "s2", "when": [{"param": "want", "op": "==", "value": 2}]},
                {"from": "*", "to": "s1", "when": [{"param": "want", "op": "==", "value": 1}]},
                {"from": "*", "to": "s0", "when": [{"param": "want", "op": "==", "value": 0}]}
            ]
        }"#,
        );
        let mut instance = Instance::new();
        for k in 0..5 {
            let p = params(&m, &[("want", Value::Number(k as f64))]);
            let out = instance.step(&m, &Fixed(1.0), &p, 0.05);
            assert!(out.layers.len() <= MAX_LAYERS, "{:?}", out.layers);
            let sum: f32 = out.layers.iter().map(|l| l.share).sum();
            assert!((sum - 1.0).abs() < 1e-6, "{sum}");
        }
        // The shares are each state's fade-in times what the fades above leave. A state
        // entered on a step has not begun to fade in at that step's end (as the renderer
        // always had it); the next steps bring it in over the machine's fade.
        let mut instance = Instance::new();
        let p = params(&m, &[("want", Value::Number(0.0))]);
        let out = instance.step(&m, &Fixed(1.0), &p, 10.0);
        assert_eq!(out.layers.len(), 1, "the start state, without a fade");
        near(out.layers[0].share, 1.0, "the start state");
        let p = params(&m, &[("want", Value::Number(1.0))]);
        let out = instance.step(&m, &Fixed(1.0), &p, DEFAULT_FADE_S * 0.5);
        assert_eq!(out.layers.len(), 2);
        near(out.layers[1].share, 0.0, "just entered");
        let p = params(&m, &[("want", Value::Number(1.0))]);
        let out = instance.step(&m, &Fixed(1.0), &p, DEFAULT_FADE_S * 0.5);
        assert_eq!(out.layers.len(), 2);
        near(out.layers[1].share, 0.5, "half way");
        let p = params(&m, &[("want", Value::Number(2.0))]);
        let out = instance.step(&m, &Fixed(1.0), &p, 0.0);
        assert_eq!(out.layers.len(), 3);
        near(out.layers[0].share, 0.5, "the oldest");
        near(out.layers[1].share, 0.5, "the middle");
        near(out.layers[2].share, 0.0, "just begun");
        let sum: f32 = out.layers.iter().map(|l| l.share).sum();
        near(sum, 1.0, "three layers");
        let p = params(&m, &[("want", Value::Number(3.0))]);
        let out = instance.step(&m, &Fixed(1.0), &p, 0.0);
        assert_eq!(out.layers.len(), 4);
        assert_eq!(instance.layers().len(), MAX_LAYERS);
        // A long step: the third's fade is finished and covers everything under it; the
        // fourth, entered on this step, has not begun to fade in.
        let p = params(&m, &[("want", Value::Number(4.0))]);
        let out = instance.step(&m, &Fixed(1.0), &p, 5.0);
        assert_eq!(out.layers.len(), 2, "the finished fade covers the rest");
        assert_eq!(out.layers[0].state, 3);
        near(out.layers[0].share, 1.0, "the third, finished");
        assert_eq!(out.layers[1].state, 4);
        near(out.layers[1].share, 0.0, "the fourth, just begun");
        let out = instance.step(&m, &Fixed(1.0), &p, DEFAULT_FADE_S);
        assert_eq!(out.layers.len(), 1, "and then the fourth covers it");
        assert_eq!(out.layers[0].state, 4);
        near(out.layers[0].share, 1.0, "the fourth alone");
    }

    /// A cycle of transitions without conditions or a least time is bounded in one step and
    /// reported, and said beforehand by the check.
    #[test]
    fn a_zero_time_cycle_is_bounded_and_reported() {
        let m = machine(
            r#"{
            "gamecraft_graph": 1, "id": "cycle", "name": "Cycle", "start": "a",
            "states": [{"id": "a", "clip": "ca"}, {"id": "b", "clip": "cb"}],
            "transitions": [
                {"from": "a", "to": "b"},
                {"from": "b", "to": "a"}
            ]
        }"#,
        );
        let report = m.check().unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(report.warnings.len(), 1, "{:?}", report.warnings);
        assert!(
            report.warnings[0].said.contains("a cycle"),
            "{}",
            report.warnings[0]
        );
        let mut instance = Instance::new();
        let p = Params::defaults(&m);
        let out = instance.step(&m, &(), &p, 0.1);
        assert_eq!(out.problems, vec![Problem::HopsExhausted]);
        assert_eq!(out.layers.len(), 1, "the chain's states never play");
        assert_eq!(
            out.current(),
            Some(0),
            "eight hops from a: b, a, b, a, b, a, b, a"
        );
        assert_eq!(out.layers[0].share, 1.0);
    }

    /// Validation names the machine, the state and the field; a malformed document is an
    /// error, never a panic; nothing over the caps is read.
    #[test]
    fn validation_names_the_field() {
        let bad = |text: &str| Machine::parse(text, "pack/graphs/x.json").unwrap_err();
        assert!(bad("{").contains("pack/graphs/x.json: not a valid state machine"));
        assert!(bad("[]").contains("not a valid state machine"));
        let e = bad(
            r#"{"gamecraft_graph": 1, "id": "x!", "name": "X", "start": "a",
            "parameters": [{"name": "p", "kind": "number"}],
            "states": [{"id": "a", "clip": "c"}],
            "transitions": [{"from": "a", "to": "nope", "when": [{"param": "p", "op": ">", "value": true}, {"param": "q", "op": "==", "value": 1}]}]}"#,
        );
        assert!(e.contains("graph `x!`"), "{e}");
        assert!(e.contains("id: an id is 1 to 64"), "{e}");
        assert!(
            e.contains("transitions[0].to `nope`: no state of that name; the states are: a"),
            "{e}"
        );
        assert!(
            e.contains("transitions[0].when[0].value: bool for a number parameter"),
            "{e}"
        );
        assert!(
            e.contains(
                "transitions[0].when[1].param `q`: the machine has no parameter of that name; \
                 the parameters are: p"
            ),
            "{e}"
        );
        let e = bad(
            r#"{"gamecraft_graph": 1, "id": "x", "name": "X", "start": "a",
            "parameters": [{"name": "p", "kind": "bool"}],
            "states": [{"id": "a", "clip": "c"}],
            "transitions": [{"from": "a", "to": "a", "when": [{"param": "p", "op": "<", "value": true}]}]}"#,
        );
        assert!(
            e.contains("when[0].op: `<` asks a number; a bool parameter is compared with == or !="),
            "{e}"
        );
        let e = bad(
            r#"{"gamecraft_graph": 2, "id": "x", "name": "X", "start": "a", "fade_s": -1.0,
            "states": [{"id": "a", "fallback": ["c"], "last_resort": "none"}], "transitions": []}"#,
        );
        assert!(e.contains("gamecraft_graph: the format is 2"), "{e}");
        assert!(e.contains("fade_s: a fade is 0 to 10 seconds"), "{e}");
        assert!(
            e.contains("states[0].fallback: clips that stand in for nothing"),
            "{e}"
        );
        let e = bad(
            r#"{"gamecraft_graph": 1, "id": "x", "name": "X", "start": "zz",
            "states": [{"id": "a", "clip": "c"}], "transitions": [{"from": "*", "to": "a", "fade_s": 99.0}]}"#,
        );
        assert!(e.contains("start `zz`: no state of that name"), "{e}");
        assert!(e.contains("fade_s: a fade is 0 to 10 seconds"), "{e}");
        // Unknown fields are refused, as everywhere in a pack's files.
        let e = bad(
            r#"{"gamecraft_graph": 1, "id": "x", "name": "X", "start": "a", "states": [{"id": "a", "clip": "c", "speed": 2}]}"#,
        );
        assert!(e.contains("unknown field `speed`"), "{e}");
        // Caps.
        let many: Vec<String> = (0..70)
            .map(|i| format!("{{\"id\": \"s{i}\", \"clip\": \"c\"}}"))
            .collect();
        let e = bad(&format!(
            r#"{{"gamecraft_graph": 1, "id": "x", "name": "X", "start": "s0", "states": [{}]}}"#,
            many.join(",")
        ));
        assert!(e.contains("states: a machine has 1 to 64 states"), "{e}");
        // A state nothing reaches is a warning, not an error; a parameter nothing reads is
        // nothing: the host may feed it for its own use.
        let m = machine(
            r#"{"gamecraft_graph": 1, "id": "x", "name": "X", "start": "a",
            "parameters": [{"name": "p", "kind": "number"}],
            "states": [{"id": "a", "clip": "c"}, {"id": "lost", "clip": "c", "last_resort": "none"}], "transitions": []}"#,
        );
        let report = m.check().unwrap();
        let said: Vec<String> = report.warnings.iter().map(Finding::text).collect();
        assert_eq!(
            said,
            vec!["states[1]: no transition reaches state `lost`".to_string()]
        );
    }

    /// The text round-trips through JSON in a stable order, and the values are of their kind.
    #[test]
    fn round_trip_and_values() {
        let m = machine(LAMP);
        let again = Machine::from_value(&m.to_json(), "test").unwrap();
        assert_eq!(m, again);
        assert_eq!(m.to_json()["id"], json!("lamp"));
        assert_eq!(Value::Number(1.0).kind(), Kind::Number);
        assert_eq!(Value::Bool(true).to_json(), json!(true));
        assert!(Compare::Ge.holds(&Value::Number(2.0), &Value::Number(2.0)));
        assert!(!Compare::Lt.holds(&Value::Number(2.0), &Value::Bool(true)));
        assert!(Compare::Ne.holds(&Value::Number(2.0), &Value::Bool(true)));
        assert_eq!(listed(&["a"]), "a");
        assert_eq!(listed(&["a", "b"]), "a and b");
        assert_eq!(listed(&["a", "b", "c"]), "a, b and c");
        let mut p = Params::defaults(&m);
        assert_eq!(p.get(&m, "dial"), Some(Value::Number(0.0)));
        assert!(
            !p.set(&m, "dial", Value::Bool(false)),
            "a bool for a number"
        );
        assert!(!p.set(&m, "nope", Value::Number(1.0)));
        assert!(p.set_number(&m, "dial", 4.5) && p.set_flag(&m, "switch", true));
        assert_eq!(p.to_json(&m), json!({"dial": 4.5, "switch": true}));
        assert_eq!(MinTime::Clip.seconds(0.3, 0.5), 0.3);
        assert_eq!(MinTime::Seconds(0.1).seconds(0.3, 0.5), 0.1);
        assert_eq!(MinTime::Tick.seconds(0.3, 0.5), 0.5);
        assert_eq!(Band::Crouch.name(), "crouch");
        assert_eq!(serde_json::to_value(MinTime::Tick).unwrap(), json!("tick"));
        assert_eq!(
            serde_json::from_value::<MinTime>(json!("tick")).unwrap(),
            MinTime::Tick
        );
        let e = Machine::parse(
            r#"{"gamecraft_graph": 1, "id": "x", "name": "X", "start": "a", "states": [{"id": "a", "clip": "c", "min_time_s": "ticks"}]}"#,
            "test",
        )
        .unwrap_err();
        assert!(
            e.contains("min_time_s: a least time is 0 to 3600 seconds, \"clip\" or \"tick\""),
            "{e}"
        );
        assert_eq!(nearest("enggae", &DOINGS), Some("engage"));
        assert_eq!(nearest("idle", &DOINGS), Some("idle"));
        assert_eq!(nearest("patrols", &DOINGS), Some("patrol"));
        assert_eq!(nearest("zzzz", &DOINGS), Some("idle"));
        assert_eq!(nearest("", &DOINGS), None);
        assert_eq!(nearest("a", &[]), None);
    }

    const DOINGS: [&str; 7] = [
        "idle", "patrol", "guard", "alert", "engage", "search", "return",
    ];

    /// An instance starts in a state of the host's choosing, is never left on the step it
    /// was entered under a least time of `"tick"`, and is left on the next; collapsed,
    /// only the state now plays; what it keeps is written to a hash as the values before.
    #[test]
    fn a_host_starts_in_a_state_and_a_tick_holds_the_entry_step() {
        let m = machine(
            r#"{
            "gamecraft_graph": 1, "id": "tick", "name": "Tick", "start": "idle",
            "parameters": [{"name": "go", "kind": "bool", "default": false}],
            "states": [{"id": "idle", "clip": "c"}, {"id": "search", "clip": "c", "min_time_s": "tick"},
                       {"id": "return", "clip": "c"}],
            "transitions": [
                {"from": "idle", "to": "search", "when": [{"param": "go", "op": "==", "value": true}]},
                {"from": "search", "to": "return"}
            ]
        }"#,
        );
        let mut instance = Instance::in_state(0);
        assert_eq!(instance.current(), Some(0));
        assert_eq!(instance.layers().len(), 1);
        assert_eq!(instance.layers()[0].since_s, 0.0);
        let go = params(&m, &[("go", Value::Bool(true))]);
        let out = instance.step(&m, &Fixed(1.0), &go, 0.1);
        assert_eq!(out.current(), Some(1), "entered search");
        assert_eq!(
            out.layers.len(),
            2,
            "the idle still plays under it until collapsed"
        );
        instance.collapse();
        assert_eq!(instance.layers().len(), 1);
        // The unconditional exit is held on the entry step by the tick, and taken on the next.
        let stay = params(&m, &[("go", Value::Bool(false))]);
        let out = instance.step(&m, &Fixed(1.0), &stay, 0.1);
        assert_eq!(out.current(), Some(2), "the step after the entry");
        assert_eq!(instance.layers()[0].since_s, 0.1);
        // The same machine without the tick leaves search on the step it is entered.
        let mut loose = m.clone();
        loose.states[1].min_time_s = MinTime::Seconds(0.0);
        let loose = Machine::from_value(&loose.to_json(), "test").unwrap();
        let mut instance = Instance::in_state(0);
        let out = instance.step(&loose, &Fixed(1.0), &go, 0.1);
        assert_eq!(out.current(), Some(2), "idle → search → return in one step");
        // A start state of the host's: an instance in `return` stays there.
        let mut instance = Instance::in_state(2);
        let out = instance.step(&m, &Fixed(1.0), &go, 0.1);
        assert_eq!(out.current(), Some(2));
        // What it keeps is hashed: the state, the clocks, and the values before.
        let mut a = StateHasher::new();
        instance.collapse();
        instance.write_hash(&mut a);
        let first = a.finish();
        let _ = instance.step(&m, &Fixed(1.0), &go, 0.1);
        instance.collapse();
        let mut b = StateHasher::new();
        instance.write_hash(&mut b);
        assert_ne!(first, b.finish(), "the clocks and the step before moved on");
    }
}
