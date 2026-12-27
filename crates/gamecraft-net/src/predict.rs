//! Prediction and reconciliation (`docs/design/networking.md`, *Prediction and
//! reconciliation*, step 4).
//!
//! The server sends each seat the exact state of the characters it plays ([`Exact`]: the
//! numbers of a tick of movement, as their bits), labelled with the tick it is of, which is
//! also the tick of the last input applied to it: inputs are applied by tick. A client runs a
//! [`Predictor`]: an engine session of its own over the world it holds, in which its own
//! character takes its own input every tick and steps at once, whatever the latency, and the
//! others are proxies placed where the client shows them. After every tick it keeps a copy of
//! that session (a ring). When the server's state of a tick arrives, it is compared with the
//! copy of that tick: equal, bit for bit, is the usual case and costs nothing; different, the
//! copy takes the server's state and the ticks since are stepped again with the inputs that
//! were sent (Gambetta's reconciliation), and the ring is made again from there.
//!
//! The predictor runs the engine's own commands (`sim.input`, `sim.step`) on its session, so
//! what an input does is what it does on the server, to the bit.

use std::collections::{BTreeMap, VecDeque};

use gamecraft_engine::Session;
use gamecraft_sim::{CharacterState, Sim};
use gamecraft_world::{EntityId, World};
use serde_json::{Map, Value, json};

use crate::error::NetError;
use crate::view::Pose;
use crate::wire::{Reader, Writer};

/// How many ticks of copies a predictor keeps: two seconds at sixty, past any round trip it
/// corrects across.
pub const RING_TICKS: usize = 120;

/// How far a predictor steps to catch up in one call, ticks: a client that fell further
/// behind starts again from the server's newest state.
pub const MAX_CATCH_UP_TICKS: u64 = 600;

/// The numbers of a character's state that a tick of movement reads and writes, as the server
/// had them: what a client compares its prediction with and writes when it differs.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Exact {
    /// Where its base is, metres.
    pub position: [f64; 3],
    /// Its yaw, degrees.
    pub rotation_y_deg: f64,
    /// Its velocity, metres a second.
    pub velocity: [f64; 3],
    /// Upright, lean, head yaw and head pitch ([`gamecraft_sim::stance`]).
    pub posture: [f64; 4],
    /// Arms and legs, left then right ([`gamecraft_sim::zones`]).
    pub limbs: [f64; 4],
    /// Ticks off the ground since it walked off an edge.
    pub off_ground_ticks: u32,
    /// [`EXACT_GROUNDED`], [`EXACT_SWIMMING`], [`EXACT_BUSY`].
    pub flags: u8,
}

/// The character stands on the ground.
pub const EXACT_GROUNDED: u8 = 1;
/// The character swims.
pub const EXACT_SWIMMING: u8 = 2;
/// The character vaults, climbs or sits in a seat: a state the numbers do not hold whole, so a
/// difference there is corrected by the server's next state rather than written.
pub const EXACT_BUSY: u8 = 4;

/// The bytes of an [`Exact`]: fifteen numbers of eight bytes, the ticks and the flags.
pub const EXACT_BYTES_MAX: usize = 15 * 8 + 5 + 1;

impl Exact {
    /// The exact state of a character's state.
    pub fn of(state: &CharacterState) -> Exact {
        let body = &state.body;
        let mut flags = 0;
        if body.grounded {
            flags |= EXACT_GROUNDED;
        }
        if body.swimming {
            flags |= EXACT_SWIMMING;
        }
        if body.vaulting.is_some() || body.climbing.is_some() || body.seated.is_some() {
            flags |= EXACT_BUSY;
        }
        Exact {
            position: state.position,
            rotation_y_deg: state.rotation_y_deg,
            velocity: body.velocity,
            posture: [
                body.posture.upright,
                body.posture.lean,
                body.posture.head_yaw_deg,
                body.posture.head_pitch_deg,
            ],
            limbs: [
                body.limbs.arm_left,
                body.limbs.arm_right,
                body.limbs.leg_left,
                body.limbs.leg_right,
            ],
            off_ground_ticks: body.off_ground_ticks,
            flags,
        }
    }

    /// `state` with these numbers written over it; what they do not hold (a vault, a climb, a
    /// seat) stays as it was.
    pub fn apply(&self, state: &CharacterState) -> CharacterState {
        let mut out = *state;
        out.position = self.position;
        out.rotation_y_deg = self.rotation_y_deg;
        let body = &mut out.body;
        body.velocity = self.velocity;
        body.grounded = self.flags & EXACT_GROUNDED != 0;
        body.swimming = self.flags & EXACT_SWIMMING != 0;
        [
            body.posture.upright,
            body.posture.lean,
            body.posture.head_yaw_deg,
            body.posture.head_pitch_deg,
        ] = self.posture;
        [
            body.limbs.arm_left,
            body.limbs.arm_right,
            body.limbs.leg_left,
            body.limbs.leg_right,
        ] = self.limbs;
        body.off_ground_ticks = self.off_ground_ticks;
        out
    }

    /// The numbers in order.
    fn numbers(&self) -> [f64; 15] {
        let [px, py, pz] = self.position;
        let [vx, vy, vz] = self.velocity;
        let [a, b, c, d] = self.posture;
        let [e, f, g, h] = self.limbs;
        [
            px,
            py,
            pz,
            self.rotation_y_deg,
            vx,
            vy,
            vz,
            a,
            b,
            c,
            d,
            e,
            f,
            g,
            h,
        ]
    }

    /// Equal to the bit: a zero's sign and a NaN's payload count.
    pub fn same(&self, other: &Exact) -> bool {
        self.flags == other.flags
            && self.off_ground_ticks == other.off_ground_ticks
            && self
                .numbers()
                .iter()
                .zip(other.numbers().iter())
                .all(|(a, b)| a.to_bits() == b.to_bits())
    }

    /// Writes the state.
    pub fn write(&self, w: &mut Writer) {
        for n in self.numbers() {
            w.raw(&n.to_bits().to_le_bytes());
        }
        w.var_u64(u64::from(self.off_ground_ticks));
        w.u8(self.flags);
    }

    /// Reads a state; a number that is not finite, or a flag that is not known, is an error.
    pub fn read(r: &mut Reader<'_>) -> Result<Exact, NetError> {
        let mut n = [0.0; 15];
        for slot in &mut n {
            let bytes = r.take(8, "exact state")?;
            let mut raw = [0u8; 8];
            raw.copy_from_slice(bytes);
            let value = f64::from_bits(u64::from_le_bytes(raw));
            if !value.is_finite() {
                return Err(NetError::Malformed {
                    what: "exact state",
                    detail: format!("{value}; every number of a state is finite"),
                });
            }
            *slot = value;
        }
        let ticks = r.var_u64("ticks off the ground")?;
        let off_ground_ticks = u32::try_from(ticks).map_err(|_| NetError::Malformed {
            what: "ticks off the ground",
            detail: format!("{ticks}; at most {}", u32::MAX),
        })?;
        let flags = r.u8("exact flags")?;
        if flags & !(EXACT_GROUNDED | EXACT_SWIMMING | EXACT_BUSY) != 0 {
            return Err(NetError::Malformed {
                what: "exact flags",
                detail: format!("{flags:#04x}; only the three lowest bits are flags"),
            });
        }
        let [px, py, pz, yaw, vx, vy, vz, a, b, c, d, e, f, g, h] = n;
        Ok(Exact {
            position: [px, py, pz],
            rotation_y_deg: yaw,
            velocity: [vx, vy, vz],
            posture: [a, b, c, d],
            limbs: [e, f, g, h],
            off_ground_ticks,
            flags,
        })
    }
}

/// The exact states of the characters each seat plays, as the server reads them off its
/// simulation.
pub fn exact_states(sim: &Sim, ids: &[EntityId]) -> BTreeMap<EntityId, Exact> {
    ids.iter()
        .filter_map(|id| Some((*id, Exact::of(&sim.character_state(*id)?))))
        .collect()
}

/// What a predictor counted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PredictStats {
    /// Ticks stepped ahead on the client's own input.
    pub predicted: u64,
    /// Server states that equalled the prediction of their tick, to the bit.
    pub matched: u64,
    /// Server states that did not, and were written and stepped again from.
    pub corrected: u64,
    /// Ticks stepped again after a correction.
    pub resimulated: u64,
    /// Server states older than the ring, or of a tick not predicted: dropped.
    pub dropped: u64,
    /// Times the predictor started again from a server state (the first start included).
    pub restarts: u64,
}

/// A copy of the predicting session after a tick, with what was placed in it.
#[derive(Clone)]
struct Kept {
    tick: u64,
    session: Session,
}

/// A client's prediction of the characters it plays (see the module docs).
pub struct Predictor {
    own: EntityId,
    session: Session,
    tick: u64,
    ring: VecDeque<Kept>,
    /// The inputs sent, by tick, while a correction may still need them.
    inputs: BTreeMap<u64, Map<String, Value>>,
    /// Where the proxies were placed, by tick.
    proxies: BTreeMap<u64, Vec<(EntityId, Pose)>>,
    /// The answer of the last step, for a host that shows through the predictor what its own
    /// steps told it (what was heard and hit): replaced at every tick.
    stepped: Option<Value>,
    /// The predicted state of each tick in the ring, for the comparison.
    predicted: BTreeMap<u64, Exact>,
    stats: PredictStats,
}

/// The most entries a predicting session's journal records: it is never replayed, and every
/// tick keeps a copy of the session ([`Predictor`]), so an unbounded journal grew with every
/// hour played.
const PREDICT_JOURNAL_CAP: usize = 3600;

/// A session of `world` that plays.
fn playing(world: World) -> Result<Session, NetError> {
    let mut session = Session::new(world);
    session.set_journal_hashes(false);
    session.set_journal_cap(PREDICT_JOURNAL_CAP);
    session
        .run("sim.start", &json!({}))
        .map_err(|e| NetError::Predict(format!("the client's world does not play: {e}")))?;
    // The server decides how a body falls: this simulation makes none, and holds the ones
    // its host writes into it (`Session::give_falls`, of `NetClient::falls_at`).
    session.set_falls_given(true);
    Ok(session)
}

impl Predictor {
    /// A predictor of `own` over `world` (the world the client shows), from the server's state
    /// `exact` of `tick`; `input` is the input the client sent for that tick, if any.
    pub fn start(
        world: World,
        own: EntityId,
        tick: u64,
        exact: &Exact,
        input: Option<&Map<String, Value>>,
    ) -> Result<Predictor, NetError> {
        let mut predictor = Predictor {
            own,
            session: playing(world)?,
            tick,
            ring: VecDeque::new(),
            inputs: BTreeMap::new(),
            proxies: BTreeMap::new(),
            stepped: None,
            predicted: BTreeMap::new(),
            stats: PredictStats::default(),
        };
        if let Some(input) = input {
            predictor.inputs.insert(tick, input.clone());
            predictor.apply_input(input)?;
        }
        predictor.write(exact)?;
        predictor.keep();
        predictor.stats.restarts = 1;
        Ok(predictor)
    }

    /// The character predicted.
    pub fn own(&self) -> EntityId {
        self.own
    }

    /// The tick the prediction has reached.
    pub fn tick(&self) -> u64 {
        self.tick
    }

    /// Writes what the server said of the falls of the ticks into the prediction, as a host
    /// does before every tick ([`Session::give_falls`], of [`crate::NetClient::falls_at`]):
    /// the records it shows now, whole, so a body that fell is where the server has it and
    /// one that is up again holds no record. The prediction's simulation makes no fall of its
    /// own ([`Predictor::start`]).
    pub fn give_falls(&mut self, falls: BTreeMap<EntityId, gamecraft_sim::collapse::Fallen>) {
        self.session.give_falls(falls);
    }

    /// What was counted.
    pub fn stats(&self) -> &PredictStats {
        &self.stats
    }

    /// The predicting session: its running world is the client's world as predicted.
    pub fn session(&self) -> &Session {
        &self.session
    }

    /// The predicting session, to run: a window shows the prediction through it by lending
    /// it its own simulation ([`gamecraft_engine::Session::swap_running`]), so the picture,
    /// the poses and what the play log shows are the prediction's without a copy of the world.
    pub fn session_mut(&mut self) -> &mut Session {
        &mut self.session
    }

    /// The answer of the last step the predictor ran, as a host's own `sim.step` gives it
    /// (`hash: false`): what that tick heard, hit and changed, for a window that shows the
    /// prediction through its own session. `None` before the first.
    pub fn stepped(&self) -> Option<&Value> {
        self.stepped.as_ref()
    }

    /// The predicted state of the own character now.
    pub fn state(&self) -> Option<Exact> {
        self.session
            .live()
            .and_then(|sim| sim.character_state(self.own))
            .map(|state| Exact::of(&state))
    }

    /// The predicted state of the own character at `tick`, while the ring holds it.
    pub fn state_at(&self, tick: u64) -> Option<Exact> {
        self.predicted.get(&tick).copied()
    }

    fn apply_input(&mut self, input: &Map<String, Value>) -> Result<(), NetError> {
        let mut params = input.clone();
        params.insert("entity".to_string(), json!(self.own.0));
        self.session
            .run("sim.input", &Value::Object(params))
            .map(|_| ())
            .map_err(|e| NetError::Predict(format!("the own input was refused: {e}")))
    }

    fn write(&mut self, exact: &Exact) -> Result<(), NetError> {
        let state = self
            .session
            .live()
            .and_then(|sim| sim.character_state(self.own))
            .ok_or_else(|| {
                NetError::Predict(format!(
                    "character {} is not in the client's world, so it cannot be predicted",
                    self.own
                ))
            })?;
        self.session
            .set_character_state(self.own, &exact.apply(&state))
            .map_err(NetError::Predict)
    }

    fn place(&mut self, proxies: &[(EntityId, Pose)]) {
        for (id, pose) in proxies {
            if *id == self.own {
                continue;
            }
            let Some(state) = self.session.live().and_then(|sim| sim.character_state(*id)) else {
                continue;
            };
            let mut placed = state;
            placed.position = pose.position;
            placed.rotation_y_deg = pose.rotation_deg[0];
            placed.body.velocity = pose.velocity;
            // A proxy that cannot be placed (a pose that is not finite) stays where it was.
            let _ = self.session.set_character_state(*id, &placed);
        }
    }

    /// Keeps a copy of the session as the state of the current tick.
    fn keep(&mut self) {
        if let Some(state) = self.state() {
            self.predicted.insert(self.tick, state);
        }
        self.ring.push_back(Kept {
            tick: self.tick,
            session: self.session.clone(),
        });
        while self.ring.len() > RING_TICKS {
            if let Some(old) = self.ring.pop_front() {
                self.predicted.remove(&old.tick);
                self.proxies.remove(&old.tick);
            }
        }
        let oldest = self.ring.front().map_or(self.tick, |copy| copy.tick);
        self.inputs = self.inputs.split_off(&oldest);
    }

    /// One tick: the proxies placed, the input applied, the world stepped.
    fn step(&mut self, tick: u64) -> Result<(), NetError> {
        if let Some(proxies) = self.proxies.get(&tick).cloned() {
            self.place(&proxies);
        }
        if let Some(input) = self.inputs.get(&tick).cloned() {
            self.apply_input(&input)?;
        }
        let answer = self
            .session
            .run("sim.step", &json!({"ticks": 1, "hash": false}))
            .map_err(|e| NetError::Predict(format!("the client's world did not step: {e}")))?;
        self.stepped = Some(answer);
        self.tick = tick;
        self.keep();
        Ok(())
    }

    /// Predicts the tick `tick` (the next, or a later one: the ticks between step without a
    /// new input): `input` is what the client sends for it, `proxies` where it shows the others.
    pub fn predict(
        &mut self,
        tick: u64,
        input: Option<&Map<String, Value>>,
        proxies: Vec<(EntityId, Pose)>,
    ) -> Result<(), NetError> {
        if tick <= self.tick {
            return Err(NetError::Predict(format!(
                "tick {tick} is predicted already; the prediction is at {}",
                self.tick
            )));
        }
        if tick - self.tick > MAX_CATCH_UP_TICKS {
            return Err(NetError::Predict(format!(
                "tick {tick} is {} ticks ahead of the prediction at {}; at most \
                 {MAX_CATCH_UP_TICKS} are stepped at once, start again from the server's state",
                tick - self.tick,
                self.tick
            )));
        }
        if let Some(input) = input {
            self.inputs.insert(tick, input.clone());
        }
        self.proxies.insert(tick, proxies);
        for t in self.tick + 1..=tick {
            self.step(t)?;
            self.stats.predicted = self.stats.predicted.saturating_add(1);
        }
        Ok(())
    }

    /// Takes the server's state `exact` of the own character at `tick`: compares it with the
    /// prediction of that tick and, when it differs, writes it into the copy of that tick and
    /// steps again to the present. Returns how many ticks were stepped again.
    pub fn reconcile(&mut self, tick: u64, exact: &Exact) -> Result<u64, NetError> {
        let Some(predicted) = self.predicted.get(&tick) else {
            self.stats.dropped = self.stats.dropped.saturating_add(1);
            return Ok(0);
        };
        if predicted.same(exact) {
            self.stats.matched = self.stats.matched.saturating_add(1);
            return Ok(0);
        }
        self.stats.corrected = self.stats.corrected.saturating_add(1);
        let Some(index) = self.ring.iter().position(|copy| copy.tick == tick) else {
            self.stats.dropped = self.stats.dropped.saturating_add(1);
            return Ok(0);
        };
        let now = self.tick;
        let Some(copy) = self.ring.get(index).cloned() else {
            return Ok(0);
        };
        self.ring.truncate(index);
        self.session = copy.session;
        self.tick = tick;
        self.write(exact)?;
        self.keep();
        for t in tick + 1..=now {
            self.step(t)?;
        }
        let again = now - tick;
        self.stats.resimulated = self.stats.resimulated.saturating_add(again);
        Ok(again)
    }

    /// Starts again from the server's state `exact` of `tick` over `world`, then steps to
    /// where the prediction was with the inputs it keeps: for a client whose world changed
    /// (an edit of the document, a character that came or went) or that fell too far behind.
    pub fn restart(&mut self, world: World, tick: u64, exact: &Exact) -> Result<(), NetError> {
        let to = self.tick.max(tick);
        let inputs = std::mem::take(&mut self.inputs);
        let proxies = std::mem::take(&mut self.proxies);
        let stats = self.stats;
        let mut fresh = Predictor::start(world, self.own, tick, exact, inputs.get(&tick))?;
        fresh.inputs = inputs.range(tick..).map(|(t, i)| (*t, i.clone())).collect();
        fresh.proxies = proxies
            .range(tick..)
            .map(|(t, p)| (*t, p.clone()))
            .collect();
        fresh.stats = stats;
        fresh.stats.restarts = fresh.stats.restarts.saturating_add(1);
        for t in tick + 1..=to {
            fresh.step(t)?;
        }
        *self = fresh;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A host shows the prediction through its own session: it hands its simulation to the
    /// predictor for a tick and takes the stepped one back, and the predictor gives it what
    /// its step answered.
    #[test]
    fn a_predictor_hands_a_host_its_tick_and_the_answer_of_its_step() {
        let world = gamecraft_engine::example_world();
        let own = world
            .entities()
            .find(|e| e.character().is_some())
            .map(|e| e.id)
            .expect("the example world has a character");
        let mut shown = Session::new(world.clone());
        shown.run("sim.start", &json!({})).unwrap();
        let mut predictor =
            Predictor::start(world, own, 0, &Exact::default(), None).expect("a predictor");
        shown.take_running_from(predictor.session_mut());
        assert!(predictor.session().live().is_none());
        for tick in 1..=3_u64 {
            shown.swap_running(predictor.session_mut());
            assert!(shown.live().is_none());
            predictor.predict(tick, None, Vec::new()).expect("a tick");
            shown.swap_running(predictor.session_mut());
            assert_eq!(shown.live().map(|sim| sim.tick()), Some(tick));
            let stepped = predictor.stepped().expect("the step's answer");
            assert_eq!(stepped["tick"], tick);
            assert!(
                stepped.get("hash").is_none_or(Value::is_null),
                "a prediction is never hashed: {stepped}"
            );
        }
    }

    #[test]
    fn a_predicting_session_keeps_a_bounded_journal_and_no_hash_a_tick() {
        let world = gamecraft_engine::example_world();
        let own = world
            .entities()
            .find(|e| e.character().is_some())
            .map(|e| e.id)
            .expect("the example world has a character");
        let mut predictor =
            Predictor::start(world, own, 0, &Exact::default(), None).expect("a predictor");
        // Nothing replays a prediction, so no tick is hashed and the journal is cut short
        // at a small cap: every tick keeps a copy of the session, and an unbounded journal
        // grew with every hour played.
        assert!(!predictor.session().journal_hashes());
        assert_eq!(predictor.session().journal_cap(), PREDICT_JOURNAL_CAP);
        for tick in 1..=200 {
            predictor.predict(tick, None, Vec::new()).expect("a tick");
        }
        assert_eq!(
            predictor.session().journal().map_or(0, |j| j.entries.len()),
            200
        );
        for tick in 201..=(PREDICT_JOURNAL_CAP as u64 + 50) {
            predictor.predict(tick, None, Vec::new()).expect("a tick");
        }
        let journal = predictor.session().journal().expect("a journal");
        assert_eq!(journal.entries.len(), PREDICT_JOURNAL_CAP);
        assert!(journal.truncated, "the journal was cut short at its cap");
    }

    fn sample() -> Exact {
        Exact {
            position: [1.0 / 3.0, -0.0, 12_345.678],
            rotation_y_deg: 359.999_999,
            velocity: [1.5, -9.81, f64::MIN_POSITIVE],
            posture: [1.0, -0.25, 30.0, -10.0],
            limbs: [1.0, 0.5, 1.0, 0.0],
            off_ground_ticks: 7,
            flags: EXACT_GROUNDED | EXACT_BUSY,
        }
    }

    #[test]
    fn an_exact_state_comes_back_to_the_bit() {
        let mut w = Writer::new();
        sample().write(&mut w);
        assert!(w.len() <= EXACT_BYTES_MAX);
        let bytes = w.into_bytes();
        let back = Exact::read(&mut Reader::new(&bytes)).unwrap();
        assert!(back.same(&sample()));
        let mut other = sample();
        other.position[1] = 0.0;
        assert!(!other.same(&sample()), "the sign of a zero counts");
    }

    #[test]
    fn a_state_that_is_not_finite_or_has_unknown_flags_is_refused() {
        let mut bad = sample();
        bad.velocity[2] = f64::NAN;
        let mut w = Writer::new();
        bad.write(&mut w);
        assert!(Exact::read(&mut Reader::new(w.as_bytes())).is_err());
        let mut w = Writer::new();
        sample().write(&mut w);
        let mut bytes = w.into_bytes();
        if let Some(last) = bytes.last_mut() {
            *last = 0x80;
        }
        assert!(Exact::read(&mut Reader::new(&bytes)).is_err());
        for cut in 0..bytes.len() {
            assert!(Exact::read(&mut Reader::new(&bytes[..cut])).is_err());
        }
    }

    #[test]
    fn written_over_a_state_the_numbers_are_the_state_s() {
        let state = Exact::default().apply(&CharacterState::default());
        let written = sample().apply(&state);
        let back = Exact::of(&written);
        // Busy is read off the body, which has no vault, climb or seat.
        assert!(back.same(&Exact {
            flags: EXACT_GROUNDED,
            ..sample()
        }));
    }
}
