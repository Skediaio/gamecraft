//! What a server says of a fall, as it travels reliably: once at the fall and once at rest
//! (`docs/design/networking.md`, *In a shared game*; `docs/design/death.md`, *State and
//! picture*).
//!
//! While the body moves, its replica carries the frame of its box in every packet
//! ([`crate::replica::FLAG_LYING`]), and a packet that is lost comes again, newer. What a
//! client cannot derive from the document, and must not wait for, goes here once, over the
//! reliable channel ([`crate::message::Message::Falls`]): which fall it is and when it began,
//! which way the head goes, what the body lies on, the box it ends in and the one it began in,
//! and, once it rests, the pose it came to rest in. A client that comes near later, or joins,
//! is told both, and draws the body where it lies without playing anything.
//!
//! **Quantised, in the replica's own steps.** A position in millimetres ([`quantise_mm`]) and
//! an angle in 65536ths of a turn ([`quantise_turn`]): the resolution of every replica, so a
//! body a client draws at rest is the server's within a millimetre and a step of a turn (the
//! head end of a 1.8 m box within 0.2 mm). A box's side in millimetres too ([`side_mm`]), held
//! into the range a box's may have. A swing in ticks ([`down_ticks`]): the simulation's own
//! clock, which the swing and the clip are timed by, held into the range a fall's may have. A
//! clip's name travels as text, once: an index both sides derive from the model would tie the
//! wire to the order of a file's clips, and this is sent twice a fall, never a tick.
//!
//! **Hostile input.** Any JSON whatever gives a word or an error ([`read_falls`]); a number out
//! of its range is held into it, a name that is no fall of the model is the engine's own fall
//! (`Sim::give_fall`), and nothing here panics.

use gamecraft_math::Orientation;
use gamecraft_sim::DT;
use gamecraft_sim::collapse::{FallSaid, FallStage, Fallen};
use gamecraft_sim::physics::Pose;
use gamecraft_world::limits::{FALL_BOX_MAX_M, FALL_BOX_MIN_M, FALL_DOWN_MAX_S, FALL_DOWN_MIN_S};
use gamecraft_world::{EntityId, LiesOn};
use serde_json::{Map, Value};

use crate::NetError;
use crate::replica::{quantise_mm, quantise_turn, turn_to_deg};

/// The most bytes a fall's name has: as long as the picture keeps one
/// (`gamecraft_render::collapse_pose::CLIP_NAME_MAX`).
pub const FALL_NAME_MAX_BYTES: usize = 31;

/// How far past the newest tick a client heard of a fall may say it began. The word travels
/// beside the state packets and may reach a client before the first of them does; past this a
/// fall is refused, for it cannot have begun in the future.
pub const FALL_TICK_SLACK: u64 = 600;

/// Millimetres in a metre.
const MM_PER_M: f64 = 1000.0;

/// A swing in ticks: the simulation's own clock, held into the time a fall's may take
/// ([`FALL_DOWN_MIN_S`] to [`FALL_DOWN_MAX_S`]). One that is not a number is the least.
pub fn down_ticks(down_s: f64) -> u16 {
    let ticks = if down_s.is_finite() { down_s / DT } else { 0.0 };
    ticks
        .round()
        .clamp(FALL_DOWN_MIN_S / DT, FALL_DOWN_MAX_S / DT) as u16
}

/// Ticks back to seconds.
pub fn down_s(ticks: u16) -> f64 {
    f64::from(ticks) * DT
}

/// A box's side in millimetres, held into the range a box's may have ([`FALL_BOX_MIN_M`] to
/// [`FALL_BOX_MAX_M`]). One that is not a number is the least.
pub fn side_mm(metres: f64) -> u16 {
    let mm = if metres.is_finite() {
        metres * MM_PER_M
    } else {
        0.0
    };
    mm.round()
        .clamp(FALL_BOX_MIN_M * MM_PER_M, FALL_BOX_MAX_M * MM_PER_M) as u16
}

/// Millimetres back to metres.
pub fn side_m(mm: u16) -> f64 {
    f64::from(mm) / MM_PER_M
}

/// The pose a body came to rest in, quantised.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RestPose {
    /// The middle of the box, millimetres on the world axes.
    pub at_mm: [i64; 3],
    /// How the box is turned: yaw, pitch and roll in 65536ths of a turn, as a replica's
    /// angles are ([`crate::replica::Replica::box_pose`]).
    pub turn: [u16; 3],
}

impl RestPose {
    /// Of a record at rest.
    pub fn of(fallen: &Fallen) -> RestPose {
        RestPose {
            at_mm: fallen.pose.position.map(quantise_mm),
            turn: angles_of(fallen).map(quantise_turn),
        }
    }

    /// As the simulation writes a pose: a position in metres and a unit quaternion.
    pub fn pose(self) -> Pose {
        let [yaw, pitch, roll] = self.turn.map(turn_to_deg);
        Pose {
            position: self.at_mm.map(|mm| mm as f64 / MM_PER_M),
            rotation: Orientation {
                yaw_deg: yaw,
                pitch_deg: pitch,
                roll_deg: roll,
            }
            .quaternion()
            .to_array(),
        }
    }
}

/// What the server says of one fall ([module docs](self)).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FallWord {
    /// The tick the character went down in.
    pub since_tick: u64,
    /// The fall's name: the clip of the pack that plays, or, when `own`, one of the engine's
    /// own (`fall_back`, `fall_front`, `fall_left`, `fall_right`, `slump`).
    pub fall: String,
    /// Whether it is the engine's own.
    pub own: bool,
    /// Which way its head goes, as a yaw in 65536ths of a turn.
    pub head: u16,
    /// The way the body faced when it went down: the yaw its entity keeps, in 65536ths of a
    /// turn.
    pub yaw: u16,
    /// What it lies on at the end of the fall.
    pub lies: LiesOn,
    /// The box it ends in: across the body, sole to crown, back to chest, millimetres
    /// ([`side_mm`]).
    pub size_mm: [u16; 3],
    /// When the body has reached the ground, ticks after [`FallWord::since_tick`]
    /// ([`down_ticks`]).
    pub down_ticks: u16,
    /// Whether the body already lay prone when it went down.
    pub began_prone: bool,
    /// The box it began its fall in, millimetres ([`side_mm`]).
    pub began_in_mm: [u16; 3],
    /// The pose it came to rest in, once it did.
    pub rest: Option<RestPose>,
    /// Not from the wire: the tick of a host's own clock that this fall began at, as the client
    /// that holds this word settled it when the word came ([`NetClient::falls_shown_from`]).
    /// A host's clock runs on while the server's tick it shows may stand still, so it is
    /// settled once and kept, never worked out again.
    pub shown_from: Option<u64>,
}

/// The record's turn as a replica's three angles, degrees.
fn angles_of(fallen: &Fallen) -> [f64; 3] {
    let turn = gamecraft_math::DQuat::from_array(fallen.pose.rotation);
    let orientation = Orientation::of_quaternion(turn);
    [
        orientation.yaw_deg,
        orientation.pitch_deg,
        orientation.roll_deg,
    ]
}

/// The engine's own name of a fall whose head goes `to_deg`, for a body that faced `yaw_deg`
/// when it went down: `fall_back`, `fall_front`, `fall_left` or `fall_right`, by the way
/// the head goes round the body. For a clip whose name the wire cannot carry.
pub fn engine_own_name(to_deg: f64, yaw_deg: f64) -> String {
    // The side the head goes to, by the simulation's rule (`gamecraft_sim::collapse::side_of`):
    // how far ahead of the body the way goes against how far to its right; the greater wins.
    // A way that is not a number, or none, is backwards.
    let f = gamecraft_math::yaw_forward(yaw_deg);
    let way = gamecraft_math::yaw_forward(to_deg);
    let ahead = way.x * f.x + way.z * f.z;
    let right = way.z * f.x - way.x * f.z;
    let side = if !(ahead.is_finite() && right.is_finite()) || (ahead == 0.0 && right == 0.0) {
        "back"
    } else if ahead.abs() >= right.abs() {
        if ahead > 0.0 { "front" } else { "back" }
    } else if right > 0.0 {
        "right"
    } else {
        "left"
    };
    format!("fall_{side}")
}

impl FallWord {
    /// Of the simulation's record, quantised. A clip's name that does not fit the wire
    /// ([`FALL_NAME_MAX_BYTES`]) travels as the engine's own fall, named by where the head
    /// goes ([`engine_own_name`]): the server never sends what a client refuses, and a pack
    /// may name a fall as long as it likes.
    pub fn of(fallen: &Fallen) -> FallWord {
        let said = FallSaid::of(fallen);
        let (fall, own) = if said.own || said.fall.len() <= FALL_NAME_MAX_BYTES {
            (said.fall, said.own)
        } else {
            (engine_own_name(said.to_deg, said.yaw_deg), true)
        };
        FallWord {
            since_tick: said.since_tick,
            fall,
            own,
            head: quantise_turn(said.to_deg),
            yaw: quantise_turn(said.yaw_deg),
            lies: said.lies,
            size_mm: said.size.map(side_mm),
            down_ticks: down_ticks(said.down_s),
            began_prone: said.began_prone,
            began_in_mm: said.began_in.map(side_mm),
            rest: (fallen.stage == FallStage::Resting).then(|| RestPose::of(fallen)),
            shown_from: None,
        }
    }

    /// What the simulation is told of the fall, in its own numbers
    /// ([`Fallen::given`] takes it): everything here but the pose it rests in.
    pub fn said(&self) -> FallSaid {
        FallSaid {
            since_tick: self.since_tick,
            fall: self.fall.clone(),
            own: self.own,
            to_deg: turn_to_deg(self.head),
            yaw_deg: turn_to_deg(self.yaw),
            lies: self.lies,
            size: self.size_mm.map(side_m),
            down_s: down_s(self.down_ticks),
            began_prone: self.began_prone,
            began_in: self.began_in_mm.map(side_m),
        }
    }
}

/// `[[id, word | null], ...]`.
pub fn falls_json(falls: &[(EntityId, Option<FallWord>)]) -> Value {
    Value::Array(
        falls
            .iter()
            .map(|(id, word)| {
                let body = match word {
                    Some(word) => word.to_json(),
                    None => Value::Null,
                };
                Value::Array(vec![Value::from(id.0), body])
            })
            .collect(),
    )
}

impl FallWord {
    /// The word as JSON, as [`read_word`] reads it.
    pub fn to_json(&self) -> Value {
        let mut out = Map::new();
        out.insert("since".into(), Value::from(self.since_tick));
        out.insert("fall".into(), Value::String(self.fall.clone()));
        if self.own {
            out.insert("own".into(), Value::Bool(true));
        }
        out.insert("head".into(), Value::from(self.head));
        out.insert("yaw".into(), Value::from(self.yaw));
        out.insert("lies".into(), Value::String(self.lies.name().to_owned()));
        out.insert("size".into(), sides_json(self.size_mm));
        out.insert("down".into(), Value::from(self.down_ticks));
        if self.began_prone {
            out.insert("prone".into(), Value::Bool(true));
        }
        out.insert("began".into(), sides_json(self.began_in_mm));
        if let Some(rest) = &self.rest {
            let mut rest_json = Map::new();
            rest_json.insert(
                "at".into(),
                Value::Array(rest.at_mm.iter().map(|mm| Value::from(*mm)).collect()),
            );
            rest_json.insert("turn".into(), sides_json(rest.turn));
            out.insert("rest".into(), Value::Object(rest_json));
        }
        Value::Object(out)
    }
}

fn sides_json(sides: [u16; 3]) -> Value {
    Value::Array(sides.iter().map(|v| Value::from(*v)).collect())
}

/// A malformed fall's error.
fn malformed(id: EntityId, detail: impl AsRef<str>) -> NetError {
    NetError::Malformed {
        what: "reliable message",
        detail: format!("the fall of entity {}: {}", id.0, detail.as_ref()),
    }
}

/// Reads a whole number that fits in `max`, out of a field.
fn whole(id: EntityId, field: &str, value: Value, max: u64) -> Result<u64, NetError> {
    let found = value.as_u64();
    match found {
        Some(n) if n <= max => Ok(n),
        Some(n) => Err(malformed(id, format!("`{field}` is {n}; at most {max}"))),
        None => Err(malformed(
            id,
            format!("`{field}` is not a whole number from 0 to {max}"),
        )),
    }
}

/// Reads `[a, b, c]` of whole numbers up to `max`.
fn three(id: EntityId, field: &str, value: Value, max: u64) -> Result<[u64; 3], NetError> {
    let Value::Array(items) = value else {
        return Err(malformed(
            id,
            format!("`{field}` is not a list of three numbers"),
        ));
    };
    let mut out = [0_u64; 3];
    for (slot, item) in out.iter_mut().zip(items.iter()) {
        *slot = whole(id, field, item.clone(), max)?;
    }
    if items.len() != 3 {
        return Err(malformed(
            id,
            format!("`{field}` has {} numbers, not three", items.len()),
        ));
    }
    Ok(out)
}

/// Reads a word ([`FallWord::to_json`]) of the entity `id`. Unknown fields are refused: a
/// client that skipped one would draw another body than the server meant.
pub fn read_word(id: EntityId, value: Value) -> Result<FallWord, NetError> {
    let Value::Object(mut body) = value else {
        return Err(malformed(id, "it is not an object"));
    };
    let since_tick = whole(
        id,
        "since",
        body.remove("since").unwrap_or(Value::Null),
        u64::MAX,
    )?;
    let fall = match body.remove("fall") {
        Some(Value::String(name)) => {
            if name.len() > FALL_NAME_MAX_BYTES {
                return Err(NetError::TooLarge {
                    what: "a fall's name, in bytes,",
                    size: name.len(),
                    max: FALL_NAME_MAX_BYTES,
                });
            }
            name
        }
        _ => {
            return Err(malformed(
                id,
                "`fall` is not text: the clip's name, or the engine's own",
            ));
        }
    };
    let own = match body.remove("own") {
        None | Some(Value::Bool(false)) => false,
        Some(Value::Bool(true)) => true,
        Some(_) => return Err(malformed(id, "`own` is not true or false")),
    };
    let head = whole(
        id,
        "head",
        body.remove("head").unwrap_or(Value::Null),
        u64::from(u16::MAX),
    )?;
    let yaw = whole(
        id,
        "yaw",
        body.remove("yaw").unwrap_or(Value::Null),
        u64::from(u16::MAX),
    )?;
    let lies = match body.remove("lies") {
        Some(Value::String(name)) => match name.as_str() {
            "prone" => LiesOn::Prone,
            "supine" => LiesOn::Supine,
            "side" => LiesOn::Side,
            other => {
                return Err(malformed(
                    id,
                    format!("`lies` is {other:?}; prone, supine or side"),
                ));
            }
        },
        _ => return Err(malformed(id, "`lies` is not text: prone, supine or side")),
    };
    let size = three(
        id,
        "size",
        body.remove("size").unwrap_or(Value::Null),
        u64::from(u16::MAX),
    )?;
    let down = whole(
        id,
        "down",
        body.remove("down").unwrap_or(Value::Null),
        u64::from(u16::MAX),
    )?;
    let began_prone = match body.remove("prone") {
        None | Some(Value::Bool(false)) => false,
        Some(Value::Bool(true)) => true,
        Some(_) => return Err(malformed(id, "`prone` is not true or false")),
    };
    let began = three(
        id,
        "began",
        body.remove("began").unwrap_or(Value::Null),
        u64::from(u16::MAX),
    )?;
    let rest = match body.remove("rest") {
        None | Some(Value::Null) => None,
        Some(Value::Object(mut rest)) => {
            let at = match rest.remove("at") {
                Some(Value::Array(at)) => {
                    let mut out = [0_i64; 3];
                    for (slot, item) in out.iter_mut().zip(&at) {
                        *slot = item.as_i64().ok_or_else(|| {
                            malformed(id, "`rest.at` is not a list of three whole numbers")
                        })?;
                    }
                    if at.len() != 3 {
                        return Err(malformed(id, "`rest.at` has not three numbers"));
                    }
                    out
                }
                _ => {
                    return Err(malformed(
                        id,
                        "`rest.at` is not a list of three whole numbers",
                    ));
                }
            };
            let turn = three(
                id,
                "rest.turn",
                rest.remove("turn").unwrap_or(Value::Null),
                u64::from(u16::MAX),
            )?;
            if !rest.is_empty() {
                return Err(malformed(
                    id,
                    "`rest` has fields that are not `at` and `turn`",
                ));
            }
            Some(RestPose {
                at_mm: at,
                turn: turn.map(|v| v as u16),
            })
        }
        Some(_) => {
            return Err(malformed(
                id,
                "`rest` is not an object with `at` and `turn`",
            ));
        }
    };
    if !body.is_empty() {
        let names: Vec<String> = body.keys().map(|name| format!("`{name}`")).collect();
        return Err(malformed(
            id,
            format!(
                "it has fields that are not `since`, `fall`, `own`, `head`, `yaw`, `lies`, \
                 `size`, `down`, `prone`, `began` or `rest`: {}",
                names.join(", ")
            ),
        ));
    }
    let small = |v: u64| v as u16;
    Ok(FallWord {
        since_tick,
        fall,
        own,
        head: small(head),
        yaw: small(yaw),
        lies,
        size_mm: size.map(small),
        down_ticks: small(down).clamp(down_ticks(FALL_DOWN_MIN_S), down_ticks(FALL_DOWN_MAX_S)),
        began_prone,
        began_in_mm: began.map(small),
        rest,
        shown_from: None,
    })
}

/// Reads `[[id, word | null], ...]` ([`falls_json`]). A list of at most [`MAX_FALLS`] pairs;
/// a word that is not read is an error naming it.
pub fn read_falls(value: Value) -> Result<Vec<(EntityId, Option<FallWord>)>, NetError> {
    let (falls, error) = read_falls_lenient(value);
    match error {
        Some(error) => Err(error),
        None => Ok(falls),
    }
}

/// Reads `[[id, word | null], ...]` ([`falls_json`]): the words it could read, in their
/// order, and the first it could not, named. A list of at most [`MAX_FALLS`] pairs; a list
/// that is not a list of pairs, or over that many, is no message at all (nothing read). A word
/// that is not read is left out, and never loses the others of its message.
pub fn read_falls_lenient(value: Value) -> (Vec<(EntityId, Option<FallWord>)>, Option<NetError>) {
    let unread = |error: NetError| (Vec::new(), Some(error));
    let Value::Array(items) = value else {
        return unread(NetError::Malformed {
            what: "reliable message",
            detail: "the falls are not a list of [id, fall] pairs".to_string(),
        });
    };
    if items.len() > MAX_FALLS {
        return unread(NetError::TooLarge {
            what: "falls in a message,",
            size: items.len(),
            max: MAX_FALLS,
        });
    }
    let mut out = Vec::with_capacity(items.len());
    let mut first_error = None;
    for item in items {
        let Value::Array(pair) = item else {
            return unread(NetError::Malformed {
                what: "reliable message",
                detail: "a fall is not a pair [id, fall]".to_string(),
            });
        };
        let mut pair = pair.into_iter();
        let (Some(id), Some(body), None) = (pair.next(), pair.next(), pair.next()) else {
            return unread(NetError::Malformed {
                what: "reliable message",
                detail: "a fall is not a pair [id, fall]".to_string(),
            });
        };
        let not_a_number = || NetError::Malformed {
            what: "reliable message",
            detail: "a fall's id is not a whole number".to_string(),
        };
        let Some(id) = id.as_u64().map(EntityId) else {
            return unread(not_a_number());
        };
        let word = match body {
            Value::Null => None,
            body => match read_word(id, body) {
                Ok(word) => Some(word),
                Err(error) => {
                    // Left out and named; the others of the message are kept: one bad word
                    // must not lose every fall the message told of.
                    first_error.get_or_insert(error);
                    continue;
                }
            },
        };
        out.push((id, word));
    }
    (out, first_error)
}

/// The most falls one message carries: as many as a message carries records.
pub const MAX_FALLS: usize = 4096;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::message::Message;
    use gamecraft_math::Rng;
    use gamecraft_sim::Sim;
    use gamecraft_sim::physics::Velocity;
    use gamecraft_world::{
        Character, Component, EntityDraft, Health, Terrain, TerrainSource, World,
    };
    use serde_json::json;

    /// A flat world with one character that has `collapse`, standing at the origin, one tick
    /// in.
    fn live_man() -> (Sim, EntityId) {
        let mut world = World::new("fall", 13);
        world.terrain = Some(Terrain {
            size_m: 64.0,
            cell_m: 4.0,
            source: TerrainSource::Flat { height_m: 0.0 },
            ..Terrain::default()
        });
        let id = world
            .add_entity(EntityDraft {
                name: "man".into(),
                position: [0.0; 3],
                components: vec![
                    Component::Character(Character::falling()),
                    Component::Health(Health {
                        max: 100.0,
                        current: 100.0,
                        armor: 0.0,
                        blood_volume_ml: None,
                        bleed_down_share: None,
                        incapacitation: None,
                    }),
                ],
                ..EntityDraft::default()
            })
            .unwrap();
        let mut sim = Sim::new(world).unwrap();
        sim.step(1);
        (sim, id)
    }

    fn dead(sim: &mut Sim, id: EntityId) {
        let mut next = sim.world().clone();
        next.entity_mut(id)
            .unwrap()
            .set_component(Component::Health(Health {
                max: 100.0,
                current: 0.0,
                armor: 0.0,
                blood_volume_ml: None,
                bleed_down_share: None,
                incapacitation: None,
            }));
        sim.replace_world(next).unwrap();
    }

    /// The word of the record of a fall through its whole course: what the server sends at
    /// the fall, and at rest.
    fn words() -> (Fallen, FallWord, Fallen, FallWord) {
        let (mut sim, id) = live_man();
        dead(&mut sim, id);
        sim.step(2);
        let falling = sim.fallen(id).expect("it fell").clone();
        let at_fall = FallWord::of(&falling);
        while sim
            .fallen(id)
            .is_some_and(|f| f.stage != FallStage::Resting)
        {
            sim.step(1);
        }
        let resting = sim.fallen(id).expect("at rest").clone();
        let at_rest = FallWord::of(&resting);
        (falling, at_fall, resting, at_rest)
    }

    #[test]
    fn a_word_says_the_record_again_within_the_quantisation() {
        let (falling, at_fall, resting, at_rest) = words();
        assert_eq!(at_fall.since_tick, falling.since_tick);
        assert_eq!(at_fall.down_ticks, down_ticks(falling.down_s()));
        assert!(at_fall.rest.is_none(), "nothing is at rest when it falls");
        assert_eq!(at_rest.since_tick, at_fall.since_tick);
        assert_eq!(at_rest.head, at_fall.head);
        let rest = at_rest.rest.expect("at rest");
        // A millimetre, and a step of a turn.
        for (was, sent) in resting.pose.position.iter().zip(rest.at_mm) {
            assert!((was * 1000.0 - sent as f64).abs() <= 0.5, "{was} as {sent}");
        }
        for (was, sent) in angles_of(&resting).iter().zip(rest.turn) {
            let back = turn_to_deg(sent);
            let turn = |deg: f64| (deg / 360.0).rem_euclid(1.0) * 65536.0;
            assert!(
                (turn(*was) - turn(back)).abs() <= 0.5
                    || (turn(*was) - turn(back)).abs() >= 65535.5,
                "{was} as {back}"
            );
        }
        // What the simulation is told makes the record again, within the same steps.
        let said = at_rest.said();
        assert_eq!(said.fall, resting.fall);
        assert_eq!(said.own, resting.own);
        assert_eq!(said.lies, resting.lies);
        assert!((said.down_s - resting.down_s()).abs() <= DT);
        assert!((said.to_deg - resting.to_deg).abs() < 0.006);
        let was = FallSaid::of(&resting);
        assert!((said.yaw_deg - was.yaw_deg).abs() < 0.006);
        for (was, sent) in resting.size.iter().zip(said.size) {
            assert!((was - sent).abs() <= 0.0005, "{was} as {sent}");
        }
        for (was, sent) in resting.began_in().iter().zip(said.began_in) {
            assert!((was - sent).abs() <= 0.0005, "{was} as {sent}");
        }
        assert_eq!(said.began_prone, resting.began_prone());
        let again = Fallen::given(&said, FallStage::Resting, rest.pose(), Velocity::ZERO);
        for (a, b) in resting.pose.position.iter().zip(again.pose.position) {
            assert!((a - b).abs() <= 0.0015, "{a} against {b}");
        }
        let (want, got) = (
            gamecraft_math::DQuat::from_array(resting.pose.rotation),
            gamecraft_math::DQuat::from_array(again.pose.rotation),
        );
        for axis in [gamecraft_math::DVec3::Y, gamecraft_math::DVec3::NEG_Z] {
            assert!((want * axis - got * axis).length() < 1e-4);
        }
    }

    #[test]
    fn a_word_travels_as_it_was_read() {
        let (_, at_fall, _, at_rest) = words();
        let falls = vec![
            (EntityId(7), Some(at_fall.clone())),
            (EntityId(9), Some(at_rest.clone())),
            (EntityId(11), None),
        ];
        let value = falls_json(&falls);
        assert_eq!(read_falls(value).unwrap(), falls);
        // Little: a fall is about a hundred bytes, once.
        let bytes = serde_json::to_vec(&at_fall.to_json()).unwrap().len();
        let rest = serde_json::to_vec(&at_rest.to_json()).unwrap().len();
        eprintln!("a fall's word {bytes} bytes, with its rest {rest} bytes");
        assert!(bytes < 200, "{}", bytes);
    }

    #[test]
    fn a_word_of_every_field_wrong_is_an_error_that_names_it() {
        let (_, word, _, _) = words();
        let Value::Object(body) = word.to_json() else {
            panic!("a word is an object");
        };
        // Every field missing, one at a time.
        for key in [
            "since", "fall", "head", "yaw", "lies", "size", "down", "began",
        ] {
            let mut less = body.clone();
            less.remove(key);
            let err = read_word(EntityId(7), Value::Object(less)).unwrap_err();
            assert!(err.to_string().contains(key), "{key}: {err}");
            assert!(err.to_string().contains("entity 7"), "{err}");
        }
        // Every field of the wrong sort, one at a time.
        for (key, bad) in [
            ("since", Value::from(-1)),
            ("since", Value::from(1.5)),
            ("fall", Value::from(3)),
            ("own", Value::from(1)),
            ("head", Value::String("north".into())),
            ("head", Value::from(70_000)),
            ("yaw", Value::Null),
            ("lies", Value::String("belly".into())),
            ("size", Value::from(1800)),
            ("size", Value::Array(vec![Value::from(1)])),
            ("down", Value::Bool(true)),
            ("prone", Value::from(1)),
            (
                "began",
                Value::Array(vec![Value::from(1.5), Value::from(2), Value::from(3)]),
            ),
            ("rest", Value::from(0)),
        ] {
            let mut wrong = body.clone();
            wrong.insert(key.into(), bad.clone());
            let err = read_word(EntityId(7), Value::Object(wrong)).unwrap_err();
            assert!(err.to_string().contains(key), "{key} {bad}: {err}");
        }
        // A rest with a field too many or too few.
        let mut rest = body.clone();
        rest.insert(
            "rest".into(),
            serde_json::json!({"at": [1, 2], "turn": [0, 0, 0]}),
        );
        assert!(read_word(EntityId(7), Value::Object(rest)).is_err());
        let mut rest = body.clone();
        rest.insert(
            "rest".into(),
            serde_json::json!({"at": [1, 2, 3], "turn": 5}),
        );
        assert!(read_word(EntityId(7), Value::Object(rest)).is_err());
        let mut extra = body.clone();
        extra.insert("swing".into(), Value::from(1));
        let err = read_word(EntityId(7), Value::Object(extra)).unwrap_err();
        assert!(err.to_string().contains("`swing`"), "{err}");
        // A name too long to be drawn.
        let mut long = body.clone();
        long.insert("fall".into(), Value::String("x".repeat(40)));
        assert!(matches!(
            read_word(EntityId(7), Value::Object(long)),
            Err(NetError::TooLarge { .. })
        ));
        // The list itself.
        assert!(read_falls(Value::Null).is_err());
        assert!(read_falls(Value::Array(vec![Value::from(3)])).is_err());
        assert!(read_falls(Value::Array(vec![Value::Array(vec![Value::from(3)])])).is_err());
        assert!(
            read_falls(Value::Array(vec![Value::Array(vec![
                Value::from(-3),
                Value::Null
            ])]))
            .is_err()
        );
    }

    /// A swing or a side out of its range is held into it, never refused: a server of another
    /// build may know falls this one does not.
    #[test]
    fn a_number_out_of_its_range_is_held_into_it() {
        assert_eq!(down_ticks(f64::NAN), down_ticks(FALL_DOWN_MIN_S));
        assert_eq!(down_ticks(0.01), down_ticks(FALL_DOWN_MIN_S));
        assert_eq!(down_ticks(30.0), down_ticks(FALL_DOWN_MAX_S));
        assert_eq!(down_ticks(0.9), 54);
        assert_eq!(side_mm(f64::NAN), 20);
        assert_eq!(side_mm(-1.0), 20);
        assert_eq!(side_mm(1.0e6), 10_000);
        assert_eq!(side_mm(1.8), 1800);
        assert!((down_s(54) - 0.9).abs() < 1e-9);
        let (_, word, _, _) = words();
        let Value::Object(mut body) = word.to_json() else {
            panic!("a word is an object");
        };
        body.insert("down".into(), Value::from(65_535));
        body.insert("size".into(), serde_json::json!([65_535, 0, 100]));
        let held = read_word(EntityId(1), Value::Object(body)).unwrap();
        assert_eq!(held.down_ticks, down_ticks(FALL_DOWN_MAX_S));
        assert_eq!(
            held.size_mm,
            [65_535, 0, 100],
            "a side is the simulation's to hold"
        );
        let said = held.said();
        assert!(said.size.iter().all(|v| v.is_finite()));
    }

    /// Beside the other hostile-input tests of the crate: random JSON and random bytes in the
    /// place of a fall are a word or an error, never a panic.
    #[test]
    fn random_falls_are_words_or_errors_never_panics() {
        let mut rng = Rng::new(20_261_227);
        fn anything(rng: &mut Rng, depth: u8) -> Value {
            match rng.below(if depth == 0 { 6 } else { 8 }) {
                0 => Value::Null,
                1 => Value::Bool(rng.below(2) == 0),
                2 => Value::from(rng.range(-1.0e9, 1.0e9)),
                3 => Value::from(rng.below(1 << 40)),
                4 => Value::String(
                    (0..rng.below(12))
                        .map(|_| char::from(u8::try_from(rng.below(96)).unwrap_or(b' ') + b' '))
                        .collect(),
                ),
                5 => Value::Array(
                    (0..rng.below(6))
                        .map(|_| anything(rng, depth.saturating_sub(1)))
                        .collect(),
                ),
                6 => Value::Object(
                    (0..rng.below(6))
                        .map(|_| {
                            (
                                format!("f{}", rng.below(8)),
                                anything(rng, depth.saturating_sub(1)),
                            )
                        })
                        .collect(),
                ),
                _ => {
                    let names = [
                        "since", "fall", "own", "head", "yaw", "lies", "size", "down", "prone",
                        "began", "rest", "at", "turn",
                    ];
                    Value::String(names[rng.below(names.len() as u64) as usize].to_owned())
                }
            }
        }
        let mut read = 0;
        let template = words().1.to_json();
        let Value::Object(ref template) = template else {
            panic!("a word is an object");
        };
        for _ in 0..20_000 {
            let mut value = anything(&mut rng, 3);
            // Half of the time, nearly a word: the right keys around random values.
            if rng.below(2) == 0 {
                let mut body = template.clone();
                for key in [
                    "since", "fall", "own", "head", "yaw", "lies", "size", "down", "prone",
                    "began", "rest",
                ] {
                    if rng.below(3) == 0 {
                        body.insert(key.into(), anything(&mut rng, 1));
                    }
                }
                value = Value::Object(body);
            }
            value = Value::Array(vec![Value::Array(vec![Value::from(5), value])]);
            match read_falls(value) {
                Ok(falls) => {
                    if let Some(word) = &falls[0].1 {
                        read += 1;
                        // What comes out is sound: the simulation takes it without a fuss.
                        let said = word.said();
                        let record = Fallen::given(
                            &said,
                            FallStage::Settling,
                            word.rest.map_or_else(
                                || Pose {
                                    position: [0.0; 3],
                                    rotation: [0.0, 0.0, 0.0, 1.0],
                                },
                                RestPose::pose,
                            ),
                            Velocity::ZERO,
                        );
                        assert!(record.pose.position.iter().all(|v| v.is_finite()));
                        assert!(
                            (gamecraft_math::DQuat::from_array(record.pose.rotation).length()
                                - 1.0)
                                .abs()
                                < 1e-9
                        );
                        assert!(
                            !record.fall.is_empty() || record.own,
                            "a name, or the engine's own"
                        );
                    }
                }
                Err(error) => assert!(!error.to_string().is_empty()),
            }
        }
        eprintln!("{read} of the random falls were words");
        assert!(read > 100, "the near-words are read: {read}");
    }

    #[test]
    fn the_engine_s_own_fall_keeps_its_name() {
        let (mut sim, id) = live_man();
        dead(&mut sim, id);
        sim.step(2);
        let record = sim.fallen(id).expect("it fell");
        let word = FallWord::of(record);
        assert!(word.own, "the engine's own fall");
        assert!(word.said().own, "said to be the engine's own");
        assert_eq!(word.said().fall, record.fall);
        assert_ne!(word.said().fall, gamecraft_sim::collapse::SLUMP);
    }

    /// A pack may name a fall as long as it likes (`ModelClip::is_valid` bounds nothing): the
    /// server never sends what a client refuses. A clip's name of more bytes than the wire
    /// keeps travels as the engine's own fall, named by where the head goes, as the picture
    /// draws one that does not fit (`ClipName::new`): the client reads the word and the body
    /// lies as the server has it. Until 2026-12-27 the server sent the whole name and the
    /// client refused the message, so the body stood where its replica had it, in its box.
    #[test]
    fn a_fall_whose_clip_s_name_is_too_long_for_the_wire_travels_as_the_engine_s_own() {
        let (mut sim, id) = live_man();
        dead(&mut sim, id);
        sim.step(60);
        let mut record = sim.fallen(id).expect("it fell").clone();
        // A clip of a pack: named as long as a file names an animation, and not the engine's
        // own.
        record.own = false;
        record.fall = "fall_over_the_balcony_and_down_the_stairs_x".to_owned();
        assert!(
            record.fall.len() > FALL_NAME_MAX_BYTES,
            "{} bytes",
            record.fall.len()
        );
        let word = FallWord::of(&record);
        assert!(word.own, "the engine's own on the wire: {:?}", word.fall);
        assert!(word.fall.len() <= FALL_NAME_MAX_BYTES);
        assert!(word.fall.starts_with("fall_") || word.fall == gamecraft_sim::collapse::SLUMP);
        // The client reads it, and it says a record of the same fall and the same rest.
        let read = read_word(id, word.to_json()).expect("read");
        assert!(read.own);
        assert_eq!(read.since_tick, word.since_tick);
        assert_eq!(read.rest.is_some(), word.rest.is_some());
    }

    /// A name of exactly the most bytes the wire keeps, ending in a letter of several bytes,
    /// travels whole: the bound is on bytes, and a letter is never cut.
    #[test]
    fn a_fall_s_name_of_the_most_bytes_ending_in_a_long_letter_travels_whole() {
        // 29 one-byte letters and one of two bytes: 31.
        let name = format!("{}é", "a".repeat(29));
        assert_eq!(name.len(), FALL_NAME_MAX_BYTES);
        let (mut sim, id) = live_man();
        dead(&mut sim, id);
        sim.step(60);
        let mut record = sim.fallen(id).expect("it fell").clone();
        record.own = false;
        record.fall = name.clone();
        let word = FallWord::of(&record);
        assert!(!word.own, "a clip's name still");
        let read = read_word(id, word.to_json()).expect("read");
        assert_eq!(read.fall, name);
    }

    /// One bad word in a message never loses the others in it: a word that is not read is left
    /// out and named in the error, and the good ones beside it are kept. Until 2026-12-27 the
    /// first bad word made the whole message an error, and every fall it told of was lost.
    #[test]
    fn one_bad_word_in_a_message_loses_no_other_fall_of_it() {
        let (_falling, at_fall, _resting, at_rest) = words();
        let id = EntityId(7);
        let (other_id, other) = (EntityId(41), at_rest);
        let bad = json!([9, {"since": "yesterday", "fall": 7}]);
        let list = json!([
            [other_id.0, other.to_json()],
            bad,
            [id.0, at_fall.to_json()],
        ]);
        let (read, error) = read_falls_lenient(list);
        let error = error.expect("the bad one is named");
        assert!(error.to_string().contains("since"), "{error}");
        let kept: Vec<EntityId> = read.iter().map(|(id, _)| *id).collect();
        assert_eq!(
            kept,
            vec![other_id, id],
            "in their order, the bad one left out"
        );
        assert!(read.iter().all(|(_, word)| word.is_some()), "whole words");
        // The message carries the good words and the name of the bad one.
        let packed = json!({"falls": [
            [other_id.0, other.to_json()],
            [9, {"since": "yesterday", "fall": 7}],
            [id.0, at_fall.to_json()],
        ]});
        let bytes = serde_json::to_vec(&packed).unwrap();
        let Message::Falls { falls, unread } = Message::decode(&bytes).expect("a message") else {
            panic!("a falls message");
        };
        assert_eq!(falls.len(), 2, "the good words kept");
        assert_eq!(unread.len(), 1, "the bad one named: {unread:?}");
        assert!(unread[0].contains("since"));
    }
}
