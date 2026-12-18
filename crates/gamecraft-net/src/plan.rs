//! A seat's plan: what an agent playing over the network does, as data
//! (`docs/design/networking.md`, *As built: step 10*). A plan is a list of steps a client
//! carries out against what it shows: walk to a point or an entity, take a body in its
//! character's hands, put it down, wait until something is near, send a command. Each tick
//! [`Plan::tick`] reads the client's own world (its character where the render tick shows it,
//! the others where the server had them) and gives the input of the tick and the requests to
//! send, so the same plan drives a client in one process and a `gamecraft-cli join` over a
//! socket.
//!
//! A plan only sees what its client shows: it steers by positions an interpolation delay and a
//! latency old, and it learns that a command ran from the server's reply. A refused
//! `body.pick_up` (out of reach, in another's hands) is sent again; any other refusal ends the
//! plan with the server's sentence.
//!
//! ```json
//! [
//!   {"walk_to": "Ember", "within_m": 0.9},
//!   {"take": "Ember"},
//!   {"walk_to": [-1.0, 0.0]},
//!   {"put_down": "Ember"},
//!   {"wait_near": "Ember", "to": [16.0, 0.0], "within_m": 2.0},
//!   {"request": "message.show", "params": {"text": "Well done"}},
//!   {"wait": 60}
//! ]
//! ```

use serde_json::{Map, Value, json};

use gamecraft_world::EntityId;

use crate::NetError;
use crate::session::{ClientState, NetClient};

/// The most steps of a plan.
pub const MAX_STEPS: usize = 256;

/// How long a step may take before the plan fails, ticks, unless it says otherwise: a minute.
pub const DEFAULT_MAX_TICKS: u64 = 3600;

/// The most ticks a step may be given: an hour.
pub const MAX_STEP_TICKS: u64 = 216_000;

/// How close a walk comes to where it goes, metres, unless it says otherwise.
pub const DEFAULT_WITHIN_M: f64 = 0.8;

/// How close a character comes to a body before it asks to take it, metres: within the
/// default reach of two metres from the eye for a body on the ground.
pub const DEFAULT_TAKE_WITHIN_M: f64 = 0.9;

/// How long a plan waits after a refused `body.pick_up` or `body.put_down` before it asks
/// again, ticks. (The reliable channel delivers every reply, so a plan never asks twice
/// while one is on its way.)
pub const RETRY_TICKS: u64 = 20;

/// The farthest a walk's or a wait's distance may be, metres.
const MAX_DISTANCE_M: f64 = 100_000.0;

/// Where a step goes or measures to.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// A point on the ground, `[x, z]`, metres.
    Point([f64; 2]),
    /// An entity, by its name or id, where the client shows it.
    Entity(String),
}

/// What a step does.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// Walk (or run) to `to` until within `within_m` of it.
    WalkTo {
        /// Where to.
        to: Target,
        /// How close is there, metres.
        within_m: f64,
        /// Whether to run.
        run: bool,
    },
    /// Walk up to the body, face it and ask the server to put it in the character's hands
    /// (`body.pick_up`), again until it does.
    Take {
        /// The body, by name or id.
        body: String,
        /// How close to come before asking, metres.
        within_m: f64,
    },
    /// Ask the server to put the body down (`body.put_down`), again until it does.
    PutDown {
        /// The body, by name or id.
        body: String,
    },
    /// Stand until the entity `what` is within `within_m` of `to` (the own character when
    /// left out).
    WaitNear {
        /// The entity watched.
        what: String,
        /// What it must come near; `None` is the own character.
        to: Option<Target>,
        /// How near, metres.
        within_m: f64,
    },
    /// Stand for a number of ticks.
    Wait {
        /// How many.
        ticks: u64,
    },
    /// Send a command and wait for its reply; a refusal ends the plan.
    Request {
        /// The command's id.
        command: String,
        /// Its parameters.
        params: Value,
    },
}

impl Action {
    /// The step's name, as its key in the plan's text.
    pub fn name(&self) -> &'static str {
        match self {
            Action::WalkTo { .. } => "walk_to",
            Action::Take { .. } => "take",
            Action::PutDown { .. } => "put_down",
            Action::WaitNear { .. } => "wait_near",
            Action::Wait { .. } => "wait",
            Action::Request { .. } => "request",
        }
    }
}

/// A step and how long it may take.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    /// What it does.
    pub action: Action,
    /// How long it may take, ticks.
    pub max_ticks: u64,
}

/// A plan and where it stands.
#[derive(Clone, Debug)]
pub struct Plan {
    steps: Vec<Step>,
    at: usize,
    /// The tick the current step began.
    began: Option<u64>,
    /// The request the current step waits for.
    waiting: Option<u64>,
    /// The step asks again from this tick on, after a refusal.
    retry_at: u64,
    /// The newest refusal of the current step.
    refusal: Option<String>,
    /// How many times the current step asked.
    tries: u64,
    failed: Option<String>,
    /// What happened: one entry a step finished or failed.
    log: Vec<Value>,
}

fn invalid(index: usize, why: impl std::fmt::Display) -> NetError {
    NetError::Session(format!("plan step {index}: {why}"))
}

fn number(
    index: usize,
    step: &Map<String, Value>,
    key: &str,
    default: f64,
) -> Result<f64, NetError> {
    match step.get(key) {
        None => Ok(default),
        Some(value) => value
            .as_f64()
            .filter(|v| v.is_finite() && *v > 0.0 && *v <= MAX_DISTANCE_M)
            .ok_or_else(|| {
                invalid(
                    index,
                    format!("`{key}` is {value}; give metres above 0 and at most {MAX_DISTANCE_M}"),
                )
            }),
    }
}

fn name(index: usize, key: &str, value: &Value) -> Result<String, NetError> {
    match value {
        Value::String(text) if !text.trim().is_empty() && text.len() <= 256 => Ok(text.clone()),
        Value::Number(n) if n.as_u64().is_some() => Ok(n.to_string()),
        _ => Err(invalid(
            index,
            format!("`{key}` is {value}; give an entity's name or id"),
        )),
    }
}

fn target(index: usize, key: &str, value: &Value) -> Result<Target, NetError> {
    if let Some([x, z]) = value.as_array().map(Vec::as_slice) {
        let point = [x.as_f64(), z.as_f64()];
        if let [Some(x), Some(z)] = point
            && x.is_finite()
            && z.is_finite()
            && x.abs() <= MAX_DISTANCE_M
            && z.abs() <= MAX_DISTANCE_M
        {
            return Ok(Target::Point([x, z]));
        }
        return Err(invalid(
            index,
            format!("`{key}` is {value}; a point is [x, z] in metres, two finite numbers"),
        ));
    }
    name(index, key, value).map(Target::Entity)
}

impl Plan {
    /// A plan from its text: a list of steps, each an object with one of the keys `walk_to`,
    /// `take`, `put_down`, `wait_near`, `wait` and `request`, and `max_ticks`. Every error
    /// names the step and the key.
    pub fn from_json(value: &Value) -> Result<Plan, NetError> {
        let Some(list) = value.as_array() else {
            return Err(NetError::Session(
                "a plan is a list of steps, such as [{\"walk_to\": [0, 0]}]".to_string(),
            ));
        };
        if list.len() > MAX_STEPS {
            return Err(NetError::TooLarge {
                what: "the steps of a plan",
                size: list.len(),
                max: MAX_STEPS,
            });
        }
        let mut steps = Vec::with_capacity(list.len());
        for (index, step) in list.iter().enumerate() {
            let Some(step) = step.as_object() else {
                return Err(invalid(index, "is not an object"));
            };
            let known = [
                "walk_to",
                "take",
                "put_down",
                "wait_near",
                "wait",
                "request",
            ];
            let kinds: Vec<&str> = known
                .into_iter()
                .filter(|key| step.contains_key(*key))
                .collect();
            let [kind] = kinds.as_slice() else {
                return Err(invalid(
                    index,
                    format!("give exactly one of {}", known.join(", ")),
                ));
            };
            let allowed: &[&str] = match *kind {
                "walk_to" => &["walk_to", "within_m", "run", "max_ticks"],
                "take" => &["take", "within_m", "max_ticks"],
                "put_down" => &["put_down", "max_ticks"],
                "wait_near" => &["wait_near", "to", "within_m", "max_ticks"],
                "wait" => &["wait"],
                _ => &["request", "params", "max_ticks"],
            };
            if let Some(key) = step.keys().find(|key| !allowed.contains(&key.as_str())) {
                let key: String = key.chars().take(40).collect();
                return Err(invalid(
                    index,
                    format!("`{kind}` takes {}, not `{key}`", allowed.join(", ")),
                ));
            }
            let value = step.get(*kind).unwrap_or(&Value::Null);
            let action = match *kind {
                "walk_to" => Action::WalkTo {
                    to: target(index, kind, value)?,
                    within_m: number(index, step, "within_m", DEFAULT_WITHIN_M)?,
                    run: match step.get("run") {
                        None => false,
                        Some(Value::Bool(run)) => *run,
                        Some(other) => {
                            return Err(invalid(
                                index,
                                format!("`run` is {other}; give true or false"),
                            ));
                        }
                    },
                },
                "take" => Action::Take {
                    body: name(index, kind, value)?,
                    within_m: number(index, step, "within_m", DEFAULT_TAKE_WITHIN_M)?,
                },
                "put_down" => Action::PutDown {
                    body: name(index, kind, value)?,
                },
                "wait_near" => Action::WaitNear {
                    what: name(index, kind, value)?,
                    to: step
                        .get("to")
                        .map(|to| target(index, "to", to))
                        .transpose()?,
                    within_m: number(index, step, "within_m", DEFAULT_WITHIN_M)?,
                },
                "wait" => Action::Wait {
                    ticks: value
                        .as_u64()
                        .filter(|ticks| *ticks <= MAX_STEP_TICKS)
                        .ok_or_else(|| {
                            invalid(
                                index,
                                format!("`wait` is {value}; give 0 to {MAX_STEP_TICKS} ticks"),
                            )
                        })?,
                },
                _ => Action::Request {
                    command: match value {
                        Value::String(command) if !command.is_empty() && command.len() <= 64 => {
                            command.clone()
                        }
                        _ => {
                            return Err(invalid(
                                index,
                                format!(
                                    "`request` is {value}; give a command's id, such as \"entity.add\""
                                ),
                            ));
                        }
                    },
                    params: match step.get("params") {
                        None => json!({}),
                        Some(Value::Object(params)) => Value::Object(params.clone()),
                        Some(other) => {
                            return Err(invalid(
                                index,
                                format!("`params` is {other}; give an object"),
                            ));
                        }
                    },
                },
            };
            let max_ticks = match step.get("max_ticks") {
                None => DEFAULT_MAX_TICKS,
                Some(value) => value
                    .as_u64()
                    .filter(|ticks| (1..=MAX_STEP_TICKS).contains(ticks))
                    .ok_or_else(|| {
                        invalid(
                            index,
                            format!("`max_ticks` is {value}; give 1 to {MAX_STEP_TICKS}"),
                        )
                    })?,
            };
            steps.push(Step { action, max_ticks });
        }
        Ok(Plan {
            steps,
            at: 0,
            began: None,
            waiting: None,
            retry_at: 0,
            refusal: None,
            tries: 0,
            failed: None,
            log: Vec::new(),
        })
    }

    /// The steps.
    pub fn steps(&self) -> &[Step] {
        &self.steps
    }

    /// Whether every step is done.
    pub fn done(&self) -> bool {
        self.failed.is_none() && self.at >= self.steps.len()
    }

    /// Why the plan stopped, when a step failed.
    pub fn failed(&self) -> Option<&str> {
        self.failed.as_deref()
    }

    /// The step under way, from 0; the number of steps once done.
    pub fn at(&self) -> usize {
        self.at
    }

    /// Where the plan stands, for `net.state`-like reports: the step, whether it is done or
    /// failed, and one entry for each step finished.
    pub fn state_json(&self) -> Value {
        json!({
            "step": self.at,
            "steps": self.steps.len(),
            "done": self.done(),
            "failed": self.failed,
            "log": self.log,
        })
    }

    /// The tick `now` of the plan on `client`: the replies that came, the requests it sends
    /// (through [`NetClient::request`]) and the input of the tick, `None` before the client
    /// is seated and after the plan ended (done or failed). It takes the client's replies.
    pub fn tick(
        &mut self,
        now: u64,
        client: &mut NetClient,
    ) -> Result<Option<Map<String, Value>>, NetError> {
        let replies = client.take_replies();
        self.tick_with(now, client, &replies)
    }

    /// [`Plan::tick`] over replies the host took off the client itself ([`NetClient::take_replies`])
    /// and hands to more than this plan: a window that follows a plan shows every reply on its
    /// control channel too, the plan's among them.
    pub fn tick_with(
        &mut self,
        now: u64,
        client: &mut NetClient,
        replies: &[(u64, Result<Value, String>)],
    ) -> Result<Option<Map<String, Value>>, NetError> {
        if client.state() != ClientState::Seated || self.failed.is_some() {
            return Ok(None);
        }
        // A game master or a spectator plays no character: it sends commands and waits.
        let own = client.welcome().and_then(|w| w.owned.first().copied());
        // A step that ends hands the tick to the next one, at most a few in one tick.
        for _ in 0..8 {
            let Some(step) = self.steps.get(self.at).cloned() else {
                return Ok(None);
            };
            let began = *self.began.get_or_insert(now);
            if now.saturating_sub(began) > step.max_ticks {
                let mut why = format!(
                    "plan step {} (`{}`) did not finish in {} ticks",
                    self.at,
                    step.action.name(),
                    step.max_ticks
                );
                if let Some(refusal) = &self.refusal {
                    why.push_str(&format!("; the server's last answer: {refusal}"));
                }
                return Ok(self.fail(why));
            }
            let reply = self.waiting.and_then(|id| {
                replies
                    .iter()
                    .find(|(reply, _)| *reply == id)
                    .map(|(_, result)| result.clone())
            });
            if reply.is_some() {
                self.waiting = None;
            }
            match self.act(now, began, &step.action, own, client, reply)? {
                Outcome::Input(input) => return Ok(Some(input)),
                Outcome::Next(note) => self.next(now, note),
                Outcome::Fail(why) => return Ok(self.fail(why)),
            }
        }
        Ok(Some(stand(None)))
    }

    fn fail(&mut self, why: String) -> Option<Map<String, Value>> {
        self.log.push(json!({"step": self.at, "failed": why}));
        self.failed = Some(why);
        None
    }

    fn next(&mut self, now: u64, note: Value) {
        let name = self
            .steps
            .get(self.at)
            .map_or("", |step| step.action.name());
        self.log.push(json!({
            "step": self.at,
            "did": name,
            "tick": now,
            "tries": self.tries,
            "result": note,
        }));
        self.at += 1;
        self.began = None;
        self.waiting = None;
        self.retry_at = 0;
        self.refusal = None;
        self.tries = 0;
    }

    /// Notes a refusal of a request the step sends again.
    fn refused(&mut self, now: u64, why: String) {
        self.refusal = Some(why);
        self.retry_at = now.saturating_add(RETRY_TICKS);
    }

    /// Sends `command` unless a request of this step is on its way or a refusal is younger
    /// than [`RETRY_TICKS`].
    fn ask(
        &mut self,
        now: u64,
        client: &mut NetClient,
        command: &str,
        params: Value,
    ) -> Result<(), NetError> {
        if self.waiting.is_none() && now >= self.retry_at {
            self.waiting = Some(client.request(command, params)?);
            self.tries += 1;
        }
        Ok(())
    }

    fn act(
        &mut self,
        now: u64,
        began: u64,
        action: &Action,
        own: Option<EntityId>,
        client: &mut NetClient,
        reply: Option<Result<Value, String>>,
    ) -> Result<Outcome, NetError> {
        let needs_character = matches!(
            action,
            Action::WalkTo { .. } | Action::Take { .. } | Action::WaitNear { to: None, .. }
        );
        let own = match own {
            Some(own) => own,
            None if needs_character => {
                return Ok(Outcome::Fail(format!(
                    "plan step {} (`{}`): this seat plays no character; a game master's or a \
                     spectator's plan sends commands and waits",
                    self.at,
                    action.name()
                )));
            }
            // Never read: the steps that read it need a character.
            None => EntityId(0),
        };
        let me = position(client, own);
        match action {
            Action::WalkTo { to, within_m, run } => {
                let (Some(me), Some(there)) = (me, point_of(client, to)) else {
                    return Ok(Outcome::Input(stand(None)));
                };
                // There in what this client shows; the server's character is a lead behind
                // it, and it is the server's that the next step acts on (a body is put down
                // where the server has the keeper: with the step ending on the prediction
                // alone, the ember landed a lead short of the handing stone, out of the
                // second keeper's reach). So the step ends when the server has it there too.
                if flat_distance(me, there) <= *within_m {
                    let server_there = client
                        .server_position(own)
                        .is_none_or(|(_, at)| flat_distance(at, there) <= *within_m);
                    if server_there {
                        return Ok(Outcome::Next(json!({"at": me})));
                    }
                    return Ok(Outcome::Input(stand(None)));
                }
                Ok(Outcome::Input(walk(me, there, *run)))
            }
            Action::Take { body, within_m } => {
                match reply {
                    Some(Ok(answer)) => return Ok(Outcome::Next(answer)),
                    // Out of reach, behind, or in another's hands for now: ask again.
                    Some(Err(why)) => self.refused(now, why),
                    None => {}
                }
                let (Some(me), Some(there)) = (me, entity_point(client, body)) else {
                    return Ok(Outcome::Input(stand(None)));
                };
                // Close enough is where the server has the character, not where the
                // prediction shows it: a prediction leads the server, and near another
                // keeper that moves it is a metre or two off (the second keeper stood
                // within reach in its prediction and 2.89 m from the ember on the server,
                // and asked in place until the step ran out). Until the server said where it
                // is, the prediction's word stands.
                let at = client.server_position(own).map_or(me, |(_, at)| at);
                if flat_distance(at, there) > *within_m {
                    return Ok(Outcome::Input(walk(me, there, false)));
                }
                self.ask(
                    now,
                    client,
                    "body.pick_up",
                    json!({"entity": body, "by": own.0}),
                )?;
                Ok(Outcome::Input(stand(yaw_to(me, there))))
            }
            Action::PutDown { body } => {
                match reply {
                    Some(Ok(answer)) => return Ok(Outcome::Next(answer)),
                    Some(Err(why)) => self.refused(now, why),
                    None => {}
                }
                self.ask(now, client, "body.put_down", json!({"entity": body}))?;
                Ok(Outcome::Input(stand(None)))
            }
            Action::WaitNear { what, to, within_m } => {
                let there = match to {
                    Some(to) => point_of(client, to),
                    None => me,
                };
                if let (Some(seen), Some(there)) = (entity_point(client, what), there)
                    && flat_distance(seen, there) <= *within_m
                {
                    return Ok(Outcome::Next(json!({"seen": seen})));
                }
                Ok(Outcome::Input(stand(None)))
            }
            Action::Wait { ticks } => {
                if now.saturating_sub(began) >= *ticks {
                    return Ok(Outcome::Next(Value::Null));
                }
                Ok(Outcome::Input(stand(None)))
            }
            Action::Request { command, params } => match reply {
                Some(Ok(answer)) => Ok(Outcome::Next(answer)),
                Some(Err(why)) => Ok(Outcome::Fail(why)),
                None => {
                    self.ask(now, client, command, params.clone())?;
                    Ok(Outcome::Input(stand(None)))
                }
            },
        }
    }
}

/// What a step did in a tick.
enum Outcome {
    /// It goes on, with this input.
    Input(Map<String, Value>),
    /// It is done; what to note of it.
    Next(Value),
    /// It failed: why.
    Fail(String),
}

/// Where the client shows the entity `id`: where the host's prediction has its own character
/// when it said so ([`NetClient::show_position`]), else at the render tick when it moves, else
/// where its document has it.
fn position(client: &NetClient, id: EntityId) -> Option<[f64; 3]> {
    if let Some(position) = client.shown_position(id) {
        return Some(position);
    }
    if let Some(pose) = client.timeline().pose(id, client.render_tick()) {
        return Some(pose.position);
    }
    client.world().entity(id).map(|entity| entity.position)
}

/// Where the client shows the entity of a name or id.
fn entity_point(client: &NetClient, reference: &str) -> Option<[f64; 3]> {
    let id = client.world().find(reference).ok()?;
    position(client, id)
}

/// The ground point of a target, as `[x, y, z]` with y 0 for a point.
fn point_of(client: &NetClient, target: &Target) -> Option<[f64; 3]> {
    match target {
        Target::Point([x, z]) => Some([*x, 0.0, *z]),
        Target::Entity(reference) => entity_point(client, reference),
    }
}

/// The distance on the ground plane.
fn flat_distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    let (dx, dz) = (b[0] - a[0], b[2] - a[2]);
    (dx * dx + dz * dz).sqrt()
}

/// The yaw from `from` to `to`, degrees; `None` when they stand on one point.
fn yaw_to(from: [f64; 3], to: [f64; 3]) -> Option<f64> {
    gamecraft_math::yaw_of(to[0] - from[0], to[2] - from[2])
}

/// The input that walks from `from` towards `to`.
fn walk(from: [f64; 3], to: [f64; 3], run: bool) -> Map<String, Value> {
    let mut input = stand(yaw_to(from, to));
    input.insert("forward".to_string(), json!(1.0));
    input.insert("run".to_string(), json!(run));
    input
}

/// The input that stands still, turned to `yaw` when given.
fn stand(yaw: Option<f64>) -> Map<String, Value> {
    let mut input = Map::new();
    input.insert("forward".to_string(), json!(0.0));
    input.insert("right".to_string(), json!(0.0));
    input.insert("run".to_string(), json!(false));
    if let Some(yaw) = yaw {
        input.insert("yaw_deg".to_string(), json!(yaw));
    }
    input
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plan_reads_every_step_and_names_the_step_of_an_error() {
        let plan = Plan::from_json(&json!([
            {"walk_to": [1.5, -2]},
            {"walk_to": "Ember", "within_m": 0.5, "run": true, "max_ticks": 600},
            {"take": "Ember"},
            {"put_down": 7},
            {"wait_near": "Ember", "to": [16, 0], "within_m": 2},
            {"wait": 30},
            {"request": "message.show", "params": {"text": "hi"}},
        ]))
        .unwrap();
        let names: Vec<&str> = plan.steps().iter().map(|s| s.action.name()).collect();
        assert_eq!(
            names,
            [
                "walk_to",
                "walk_to",
                "take",
                "put_down",
                "wait_near",
                "wait",
                "request"
            ]
        );
        assert_eq!(plan.steps()[1].max_ticks, 600);
        assert_eq!(
            plan.steps()[3].action,
            Action::PutDown {
                body: "7".to_string()
            }
        );
        assert!(!plan.done());
        for (bad, words) in [
            (json!({"walk_to": [0, 0]}), "a list of steps"),
            (
                json!([{"walk_to": [0, 0], "take": "x"}]),
                "plan step 0: give exactly one",
            ),
            (json!([{}]), "plan step 0: give exactly one"),
            (
                json!([{"wait": 1}, {"walk_to": [0, "x"]}]),
                "plan step 1: `walk_to`",
            ),
            (json!([{"walk_to": [1e300, 0]}]), "two finite numbers"),
            (json!([{"walk_to": [0, 0], "within_m": -1}]), "`within_m`"),
            (json!([{"walk_to": [0, 0], "fast": true}]), "not `fast`"),
            (json!([{"take": ""}]), "name or id"),
            (json!([{"wait": -3}]), "`wait`"),
            (json!([{"request": 5}]), "command's id"),
            (json!([{"request": "a.b", "params": [1]}]), "`params`"),
            (json!([{"wait": 1, "max_ticks": 5}]), "not `max_ticks`"),
            (json!([{"take": "x", "max_ticks": 0}]), "`max_ticks`"),
            (json!(["walk"]), "not an object"),
        ] {
            let error = Plan::from_json(&bad).unwrap_err().to_string();
            assert!(error.contains(words), "{bad}: {error}");
        }
        let long = Value::Array(vec![json!({"wait": 1}); MAX_STEPS + 1]);
        assert!(Plan::from_json(&long).is_err());
    }

    #[test]
    fn the_inputs_walk_towards_the_point_and_stand_facing_it() {
        let input = walk([0.0, 0.0, 0.0], [10.0, 0.0, 0.0], false);
        assert_eq!(input["forward"], json!(1.0));
        let yaw = input["yaw_deg"].as_f64().unwrap();
        let forward = gamecraft_math::yaw_forward(yaw);
        assert!(
            (forward.x - 1.0).abs() < 1e-9 && forward.z.abs() < 1e-9,
            "{yaw}"
        );
        assert!(
            stand(yaw_to([1.0, 0.0, 1.0], [1.0, 0.0, 1.0]))
                .get("yaw_deg")
                .is_none()
        );
        assert_eq!(flat_distance([0.0, 5.0, 0.0], [3.0, 0.0, 4.0]), 5.0);
    }
}
