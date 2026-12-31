//! Scenario data of a world: variables, objectives, timers and triggers whose actions are
//! commands.
//!
//! These are data, not code: a trigger names an event pattern ([`When`]), an optional
//! [`Condition`] over the variables and objectives and a list of command [`Step`]s, exactly as an agent sends
//! them. The world checks their shape only; entity references and commands are resolved and
//! checked by whoever runs them (the engine), when they run. A condition may also be the text
//! of an expression ([`Condition::Expr`]): the world keeps its text, and the engine evaluates
//! it against the running world (`gamecraft-engine`, `expr.rs`). A [`Timer`] is a named countdown;
//! the simulation keeps how far it has run down.

use crate::WorldError;
use crate::entity::is_plain_name;
use crate::error::Ctx;
use crate::inventory::is_tag;
use crate::limits::{
    MAX_CONDITION_DEPTH, MAX_CONDITION_ITEMS, MAX_EXPR_CHARS, MAX_NAME_CHARS, MAX_OBJECTIVES,
    MAX_TEXT_CHARS, MAX_TIMERS, MAX_TRIGGER_STEPS, MAX_TRIGGERS, MAX_VARS, MAX_ZONE_NAME_CHARS,
    TIMER_DURATION_MAX_S, TRIGGER_SPEED_MAX_MPS, TRIGGER_TIME_MAX_S,
};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::fmt;

/// The value of a variable: a number, a boolean or a string.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(untagged)]
pub enum VarValue {
    /// `true` or `false`.
    Bool(bool),
    /// A finite number.
    Number(f64),
    /// A string of at most [`MAX_TEXT_CHARS`] characters.
    Text(String),
}

impl VarValue {
    /// Reads a JSON value; anything but a number, a boolean or a string is an error that says
    /// so.
    pub fn from_json(v: &Value) -> Result<VarValue, String> {
        match v {
            Value::Bool(b) => Ok(VarValue::Bool(*b)),
            Value::Number(n) => n
                .as_f64()
                .filter(|x| x.is_finite())
                .map(VarValue::Number)
                .ok_or_else(|| format!("the number {n} is not a finite number")),
            Value::String(s) => Ok(VarValue::Text(s.clone())),
            Value::Null => Err("a value must be a number, a boolean or a string, got null".into()),
            Value::Array(_) => {
                Err("a value must be a number, a boolean or a string, got an array".into())
            }
            Value::Object(_) => {
                Err("a value must be a number, a boolean or a string, got an object".into())
            }
        }
    }

    /// The value as JSON.
    pub fn to_json(&self) -> Value {
        match self {
            VarValue::Bool(b) => Value::Bool(*b),
            VarValue::Number(x) => serde_json::Number::from_f64(*x)
                .map(Value::Number)
                .unwrap_or(Value::Null),
            VarValue::Text(s) => Value::String(s.clone()),
        }
    }

    fn validate(&self, ctx: Ctx, field: &str) -> Result<(), WorldError> {
        match self {
            VarValue::Bool(_) => Ok(()),
            VarValue::Number(x) => ctx.finite(field, *x),
            VarValue::Text(s) => ctx.text(field, s, MAX_TEXT_CHARS),
        }
    }
}

impl fmt::Display for VarValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            VarValue::Bool(b) => write!(f, "{b}"),
            VarValue::Number(x) => write!(f, "{x}"),
            VarValue::Text(s) => write!(f, "{s:?}"),
        }
    }
}

impl<'de> Deserialize<'de> for VarValue {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = Value::deserialize(d)?;
        VarValue::from_json(&v).map_err(serde::de::Error::custom)
    }
}

/// Reads the `vars` object, naming the variable whose value is wrong.
pub(crate) fn deserialize_vars<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<BTreeMap<String, VarValue>, D::Error> {
    let raw: BTreeMap<String, Value> = BTreeMap::deserialize(d)?;
    raw.into_iter()
        .map(|(name, v)| match VarValue::from_json(&v) {
            Ok(value) => Ok((name, value)),
            Err(why) => Err(serde::de::Error::custom(format!(
                "vars.{}: {why}",
                excerpt(&name)
            ))),
        })
        .collect()
}

/// The state of an objective.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ObjectiveStatus {
    /// Still to do.
    #[default]
    Open,
    /// Achieved.
    Done,
    /// Can no longer be achieved.
    Failed,
}

impl ObjectiveStatus {
    /// Every status name, as in JSON.
    pub const NAMES: [&'static str; 3] = ["open", "done", "failed"];

    /// The name as in JSON.
    pub fn name(self) -> &'static str {
        match self {
            ObjectiveStatus::Open => "open",
            ObjectiveStatus::Done => "done",
            ObjectiveStatus::Failed => "failed",
        }
    }

    /// The status called `name`, `None` for another word.
    pub fn from_name(name: &str) -> Option<ObjectiveStatus> {
        match name {
            "open" => Some(ObjectiveStatus::Open),
            "done" => Some(ObjectiveStatus::Done),
            "failed" => Some(ObjectiveStatus::Failed),
            _ => None,
        }
    }
}

/// Something the players are to achieve. Players and the game master read objectives;
/// triggers and commands change them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Objective {
    /// Unique among the world's objectives, at most 200 characters.
    pub id: String,
    /// What to do, as the players read it, at most 2000 characters.
    pub title: String,
    /// `open`, `done` or `failed`. Default `open`.
    #[serde(default)]
    pub status: ObjectiveStatus,
    /// Kept from the players (the game master still sees it). Default false.
    #[serde(default)]
    pub hidden: bool,
}

/// A named countdown of a scenario (`docs/design/scenarios.md`). `timer.start` starts it again
/// from `duration_s`; while the simulation steps it runs down, and a `timer` event happens when
/// it reaches zero, for triggers to act on. The world holds the data; where a timer stands is
/// not in the document.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Timer {
    /// Unique among the world's timers, at most 200 characters.
    pub id: String,
    /// How long it counts each time it is started, seconds, above 0 and at most
    /// [`TIMER_DURATION_MAX_S`].
    pub duration_s: f64,
}

/// A reference to an entity inside a trigger: its id or its name, resolved when the trigger
/// runs. Written as a string; a whole number in a file is read as that id. In a `who` filter
/// it may also be `tag:<tag>`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Value", into = "String")]
pub struct EntityRef(pub String);

/// The prefix of a `who` filter that matches by tag.
pub const TAG_PREFIX: &str = "tag:";

/// The prefix of an `item` filter that matches by prefab.
pub const PREFAB_PREFIX: &str = "prefab:";

impl EntityRef {
    /// The tag of a `tag:<tag>` filter, `None` for an id or a name.
    pub fn tag(&self) -> Option<&str> {
        self.0.strip_prefix(TAG_PREFIX)
    }

    /// The prefab of a `prefab:<id>` filter, `None` for an id or a name.
    pub fn prefab(&self) -> Option<&str> {
        self.0.strip_prefix(PREFAB_PREFIX)
    }

    fn validate(&self, ctx: Ctx, field: &str) -> Result<(), WorldError> {
        ctx.id(field, &self.0)?;
        if let Some(prefab) = self.prefab()
            && prefab.trim().is_empty()
        {
            return Err(ctx.invalid(
                field,
                format!("{:?}", self.0),
                "a prefab filter names a prefab after `prefab:`, such as \"prefab:radio_a\"",
            ));
        }
        if let Some(tag) = self.tag()
            && tag.trim().is_empty()
        {
            return Err(ctx.invalid(
                field,
                format!("{:?}", self.0),
                "a tag filter names a tag after `tag:`, such as \"tag:player\"",
            ));
        }
        Ok(())
    }
}

impl TryFrom<Value> for EntityRef {
    type Error = String;

    fn try_from(v: Value) -> Result<Self, Self::Error> {
        match v {
            Value::String(s) => Ok(EntityRef(s)),
            Value::Number(n) if n.as_u64().is_some() => Ok(EntityRef(n.to_string())),
            other => Err(format!(
                "an entity reference must be an id or name (a whole number or a string), got {}",
                excerpt(&other.to_string())
            )),
        }
    }
}

impl From<EntityRef> for String {
    fn from(r: EntityRef) -> String {
        r.0
    }
}

impl fmt::Display for EntityRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Why a played clip ended, as a `clip_ended` trigger's `reason` names it
/// ([`When::ClipEnded`]); the simulation's own words.
pub const CLIP_END_REASONS: [&str; 3] = ["ended", "stopped", "replaced"];
/// The kinds of sound a `heard` trigger can wait for (`When::Heard::kind`): the names a
/// `heard` event's `kind` has in a world with `sound` settings, as the simulation's
/// `SoundKind` names them (`gamecraft-sim` keeps the two lists equal by a test). A shot is
/// heard as `blast` with settings and has no kind without, so `shot` is none of them.
pub const HEARD_KINDS: [&str; 10] = [
    "blast", "burst", "crack", "footstep", "impact", "splash", "flyby", "signal", "voice", "echo",
];

/// The event a trigger waits for. In JSON an object whose `event` field names the kind.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case", deny_unknown_fields)]
pub enum When {
    /// A character entered the zone of the entity `zone`.
    Enter {
        /// The entity with the `zone` component.
        zone: EntityRef,
        /// Only this character, or characters with this tag (`tag:player`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
    },
    /// A character left the zone of the entity `zone`.
    Leave {
        /// The entity with the `zone` component.
        zone: EntityRef,
        /// Only this character, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
    },
    /// A character interacted with an `interactable` entity.
    Interact {
        /// Only this entity (any interactable when left out).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<EntityRef>,
        /// Only this character, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
    },
    /// A character took a seat of a vehicle (`vehicle.enter`, or a press of `interact` beside
    /// it). `who` is the character, `target` the vehicle.
    Entered {
        /// Only this character, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
        /// Only this vehicle, or vehicles with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<EntityRef>,
    },
    /// A character left the seat of a vehicle (`vehicle.exit`, or a press of `interact` while
    /// seated). `who` is the character, `target` the vehicle.
    Exited {
        /// Only this character, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
        /// Only this vehicle, or vehicles with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<EntityRef>,
    },
    /// A round met a hit zone of a vehicle: through its armour, or stopped by it or bounced
    /// off it (`docs/design/physics.md`, *Vehicle damage*). `who` is the shooter, `target`
    /// the vehicle.
    VehicleHit {
        /// Only this character, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
        /// Only this vehicle, or vehicles with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<EntityRef>,
    },
    /// A hit zone of a vehicle reached no health: from now its wheel is flat, its engine gives
    /// no torque or its tank leaks, until `vehicle.repair` mends it. `who` is the shooter
    /// whose round did it, `target` the vehicle.
    VehicleDisabled {
        /// Only this character, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
        /// Only this vehicle, or vehicles with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<EntityRef>,
    },
    /// The tyre of a hit zone of a vehicle ran out of air (`docs/design/physics.md`, *Partial
    /// damage*): from that tick it is flat, until `vehicle.repair` inflates it. Said once, the
    /// tick the last of its air went: not again while it stays flat. `target` the vehicle; the
    /// event has no `who`, whoever opened the tyre and however long before.
    VehicleTyreFlat {
        /// Only this vehicle, or vehicles with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<EntityRef>,
    },
    /// A plant was cut (`docs/design/physics.md`, *Felling and breaking*): its shape is a
    /// stump and the trunk the felling made falls from the next tick. Said once, on the tick
    /// of the cut. `target` is the plant, `who` the character that cut it when one did (the
    /// game master's `plant.fell` without a `who` has none).
    PlantFelled {
        /// Only this character, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
        /// Only this plant, or plants with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<EntityRef>,
    },
    /// The trunk of a felled plant came to rest (`docs/design/physics.md`, *Felling and
    /// breaking*): it lies still from that tick. Said once, after its fall. `target` is the
    /// plant; nobody acts in it, so there is no `who`.
    TrunkLanded {
        /// Only this plant, or plants with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<EntityRef>,
    },
    /// The rigid body of an entity passed the floor of the world and stopped there
    /// (`gamecraft_sim::FALL_FLOOR_M`, `docs/design/physics.md`, *The edge of the world*):
    /// a loose thing, a vehicle, a trunk or a piece that went over the edge of the terrain.
    /// Said once, in the tick it stopped. `target` is the entity; nobody acts in it, so
    /// there is no `who`.
    CameToFloor {
        /// Only this entity, or entities with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<EntityRef>,
    },
    /// An entity broke into its pieces (`docs/design/physics.md`, *Felling and breaking*):
    /// it is gone and its pieces stand in its place. Said once, on the tick of the breaking.
    /// `target` is what broke, by its id or its name (the entity being gone, a tag cannot name
    /// it, and is refused), `who` the character that broke it when one did.
    EntityBroken {
        /// Only this character, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
        /// Only this entity, by its id or its name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<EntityRef>,
    },
    /// Something went off at a point: the fuze of an item ran out, a round struck, or a command
    /// did it (`docs/design/burst.md`). `who` is whose doing it is, when it is anybody's,
    /// `target` what the round struck or the command named.
    Burst {
        /// Only this character, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
        /// Only this item, by its id or its name, or those of this prefab (`prefab:<id>`). It is
        /// gone when the event comes, and its tags with it: a tag is refused.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        item: Option<EntityRef>,
        /// Only this entity, or entities with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<EntityRef>,
    },
    /// A door finished opening: its panel stands open. `target` is the door (any door when
    /// left out), `who` the character whose `interact` or `door.open` opened it, when a
    /// character did (`docs/design/navigation.md`, *Doors*).
    DoorOpened {
        /// Only this entity (any door when left out).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<EntityRef>,
        /// Only this character, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
    },
    /// A door finished closing.
    DoorClosed {
        /// Only this entity (any door when left out).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<EntityRef>,
        /// Only this character, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
    },
    /// Somebody tried a locked door without its key: `interact`, `door.open` by a character
    /// that does not hold it, or a behaviour at the door. The door does not move.
    DoorLockedRefused {
        /// Only this entity (any door when left out).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<EntityRef>,
        /// Only this character, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
    },
    /// A locked door was unlocked with its key by the character `who`: a behaviour at the
    /// door that holds it, a character's `interact` or `door.open` with `who` (`docs/design/
    /// navigation.md`, *Doors*). The door is unlocked from then on, and swings open.
    DoorUnlocked {
        /// Only this entity (any door when left out).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<EntityRef>,
        /// Only this character, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
    },
    /// A worker began the work of the task on the entity `target` (`gamecraft_sim::tasks`):
    /// it stands within its reach and faces it.
    TaskStarted {
        /// Only the task on this entity (any task when left out).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<EntityRef>,
        /// Only this worker, or workers with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
    },
    /// A worker finished one work of the task on the entity `target` (`gamecraft_sim::tasks`).
    /// What the work does is the pack's: a trigger or a script on this event.
    TaskDone {
        /// Only the task on this entity (any task when left out).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<EntityRef>,
        /// Only this worker, or workers with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
    },
    /// Simulated time since the start reached `at_s`.
    Time {
        /// Seconds of simulated time, 0 to 1e9.
        at_s: f64,
    },
    /// The timer `timer` (its id) ran down to zero.
    Timer {
        /// The timer's id.
        timer: String,
    },
    /// A clip the character `who` was playing with `anim.play` came to its end, was stopped
    /// with `anim.stop`, or made way for another clip. `clip` names the clip; left out, any
    /// clip of `who` does. The event has no `target`.
    ClipEnded {
        /// Only this clip, by the name it was played by; any clip when left out.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        clip: Option<String>,
        /// Only this character, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
        /// Only this end: `ended` (it came to its length), `stopped` (`anim.stop`, or the
        /// character went down) or `replaced` (another clip was played); any when left out.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
    /// The variable `name` changed (was set to another value, created or removed).
    Var {
        /// The variable.
        name: String,
    },
    /// The simulation started.
    Start,
    /// A projectile hit something. `who` is the shooter, `target` the entity hit (a character
    /// or a shape; a hit on the terrain has none).
    Hit {
        /// Only this shooter, or shooters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
        /// Only this entity hit, or entities with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<EntityRef>,
    },
    /// A hit used up a character's health. `who` is the shooter, `target` the character that
    /// went down.
    Down {
        /// Only this shooter, or shooters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
        /// Only this character, or characters with this tag (`tag:enemy`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<EntityRef>,
    },
    /// A landing after a fall cost a character health (`docs/design/falls.md`), on the
    /// ground or in deep water: every landing that hurts, and no other (one nobody feels
    /// changes nothing a scenario reacts to). The event says the speed and the damage. `who`
    /// is the character that landed; the event is about it alone.
    Fall {
        /// Only this character, or characters with this tag (`tag:player`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
    },
    /// A character heard a sound: a shot, or in a world with `sound` settings a step, a signal
    /// a command started at a thing, or a voice (`docs/design/sound.md`, *A voice*). `who` is
    /// the character that heard it, `target` the one whose sound it was: the shooter, the
    /// character that stepped or spoke, the thing that sounded.
    Heard {
        /// Only this listener, or listeners with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
        /// Only the one whose sound it was, or those with this tag: the shooter, the character
        /// that stepped or spoke, the thing that sounded.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<EntityRef>,
        /// Only this kind of sound ([`HEARD_KINDS`]: `voice`, `signal`, `footstep`, ...);
        /// any when left out.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<String>,
    },
    /// A character that walks the navigation mesh is held back by something the mesh does
    /// not know (`docs/design/navigation.md`, *Held back by what the mesh does not know*):
    /// `who` is the character, `target` what holds it when the collision or the avoidance
    /// named it (nothing did: a trigger with a `target` waits for one that does).
    #[serde(rename = "nav.held")]
    NavHeld {
        /// Only this character, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
        /// Only this entity, or entities with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<EntityRef>,
    },
    /// A team, or a behaviour on its own, first knows an enemy (`docs/design/ai.md`, *Teams*,
    /// *Contact as an event*): `who` is the member that first knew it, `target` the enemy.
    Contact {
        /// Only this character, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
        /// Only this enemy, or enemies with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<EntityRef>,
    },
    /// A team, or a behaviour on its own, knows no enemy any more, for a time: `who` is the
    /// member that knew the enemy last, `target` the enemy it knew.
    ContactLost {
        /// Only this character, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
        /// Only this enemy, or enemies with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<EntityRef>,
    },
    /// A member of a team, or a behaviour on its own, says what it sees (`docs/design/ai.md`,
    /// *Teams*, *Reporting what was seen*): `who` is the member that reports, `target` the
    /// enemy it reports.
    Report {
        /// Only this character, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
        /// Only this enemy, or enemies with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<EntityRef>,
    },
    /// A projectile went through a solid layer of a material and flies on. `who` is the
    /// shooter, `target` the entity it went through.
    Penetrate {
        /// Only this shooter, or shooters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
        /// Only this entity, or entities with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<EntityRef>,
    },
    /// A projectile bounced off a surface it met at a grazing angle. `who` is the shooter,
    /// `target` the entity it bounced off (the ground has none).
    Ricochet {
        /// Only this shooter, or shooters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
        /// Only this entity, or entities with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<EntityRef>,
    },
    /// A projectile broke up in the body of a character. `who` is the shooter, `target` the
    /// character whose body it broke up in.
    Fragment {
        /// Only this shooter, or shooters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
        /// Only this character, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<EntityRef>,
    },
    /// A plate a character wears took the last of the energy its material lets it absorb and
    /// protects no more (`docs/design/ballistics.md`, *Plates wear*). `who` fired the round
    /// that made it fail, `target` the character whose plate it is. Said once in a plate's
    /// life, until a game master puts a fresh one in its place (`plate.replace`).
    PlateFailed {
        /// Only this shooter, or shooters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
        /// Only this character, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<EntityRef>,
    },
    /// A plate a character wears threw fragments off its back face into the body behind it
    /// (`docs/design/ballistics.md`, *Spall*): a round stopped in it or went through it, and
    /// its material says it spalls. `who` is the shooter, `target` the character whose plate
    /// it is.
    Spall {
        /// Only this shooter, or shooters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
        /// Only this character, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<EntityRef>,
    },
    /// Something met the surface of water (`docs/design/water.md`): a round, or a character
    /// or a thing that fell in. `who` is the shooter of the round or the one who landed,
    /// `target` the water area. By its speed a trigger tells a landing, at a few metres a
    /// second, from a round, at hundreds.
    Splash {
        /// Only this shooter or the one who landed, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
        /// Only this water area, or water areas with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<EntityRef>,
        /// The lowest speed it went in with, metres a second (0: any).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        min_speed_mps: Option<f64>,
        /// The highest speed it went in with, metres a second.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_speed_mps: Option<f64>,
    },
    /// A character's eye went under the surface of water while it swims
    /// (`docs/design/water.md`, *Diving and breath*): from this tick it spends its breath.
    /// `who` is the character, `target` the water area. Said once a dive; `surfaced` says it
    /// is over.
    Dived {
        /// Only this character, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
        /// Only this water area, or water areas with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<EntityRef>,
    },
    /// A character's eye came out of the water it was under while it swims
    /// (`docs/design/water.md`, *Diving and breath*): from this tick its breath comes back.
    /// `who` is the character, `target` the water area it was under.
    Surfaced {
        /// Only this character, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
        /// Only this water area, or water areas with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<EntityRef>,
    },
    /// The body of a character that went down and fell lies still (`docs/design/death.md`):
    /// once for a fall. `who` is the character.
    CameToRest {
        /// Only this character, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
    },
    /// A character started a vault over or onto a solid. `who` is the character, `target`
    /// the entity the obstacle is on.
    Vault {
        /// Only this character, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
        /// Only this obstacle, or obstacles with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<EntityRef>,
    },
    /// A character took a rigid body in its hands (`docs/design/physics.md`, *Pick up and
    /// throw*): by a press of `interact` or `body.pick_up`. `who` is the character, `target`
    /// the body.
    PickedUp {
        /// Only this character, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
        /// Only this body, or bodies with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<EntityRef>,
    },
    /// A body left the hands of a character without a throw: put down by a press of
    /// `interact` or `body.put_down`, or let go. `who` is the character, `target` the body.
    PutDown {
        /// Only this character, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
        /// Only this body, or bodies with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<EntityRef>,
    },
    /// A character threw a rigid body along its look (`docs/design/physics.md`, *Pick up and
    /// throw*): the primary action let go, or `body.throw`. `who` is the character, `target`
    /// the body.
    Thrown {
        /// Only this character, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
        /// Only this body, or bodies with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<EntityRef>,
    },
    /// A character took hold of a character that is down to drag it
    /// (`docs/design/physics.md`, *Dragging a body*): a press of `grab` or `body.take`. `who`
    /// is the character, `target` the body.
    BodyTaken {
        /// Only this character, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
        /// Only this body, or bodies with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<EntityRef>,
    },
    /// A character let go of a body it dragged, or the hold ended by itself (the holder
    /// down, seated, swimming or gone; the body up again, gone, floating or too far). `who`
    /// is the character, `target` the body.
    BodyReleased {
        /// Only this character, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
        /// Only this body, or bodies with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<EntityRef>,
    },
    /// A hit started the clock of a zone with `down_after_s`: the character will go down
    /// when the simulation reaches a later tick, unless it goes down earlier
    /// (`docs/design/ballistics.md`, *Bodies*). `who` is the shooter, `target` the character
    /// that will go down.
    Wounded {
        /// Only this shooter, or shooters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
        /// Only this character, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<EntityRef>,
    },
    /// A hit opened a bleeding wound in a zone of a character's body: the character goes down
    /// when the simulation reaches a later tick, unless it goes down earlier
    /// (`docs/design/ballistics.md`, *Bleeding*). `who` is the shooter, `target` the character
    /// that bleeds.
    Bleeding {
        /// Only this shooter, or shooters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
        /// Only this character, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<EntityRef>,
        /// Only this zone of the body, as the body names it (`leg_right`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        zone: Option<String>,
    },
    /// A treatment a character was applying to a zone of a character's body is done: a
    /// tourniquet is on (`docs/design/ballistics.md`, *Bleeding*). `who` is the character
    /// that applied it (the treated one itself for self-aid), `target` the character treated.
    Treated {
        /// Only this character, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
        /// Only this character, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<EntityRef>,
        /// Only this zone of the body, as the body names it (`leg_right`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        zone: Option<String>,
        /// Only this kind of treatment (`tourniquet`, `dressing`, `splint`, `heal`, `revive`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<crate::TreatmentKind>,
    },
    /// A treatment a character was applying was interrupted before it was done, and nothing
    /// was applied (`docs/design/ballistics.md`, *Treatment and healing*): the treater moved,
    /// fired, was hit, or the treated one got out of its reach. `who` is the character that
    /// applied it, `target` the character treated.
    TreatmentInterrupted {
        /// Only this character, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
        /// Only this character, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<EntityRef>,
        /// Only this zone of the body, as the body names it (`leg_right`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        zone: Option<String>,
        /// Only this kind of treatment (`tourniquet`, `dressing`, `splint`, `heal`, `revive`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<crate::TreatmentKind>,
    },
    /// A character started to apply a treatment to a zone of a character's body
    /// (`docs/design/ballistics.md`, *Treatment and healing*): `body.treat` or `sim.input`'s
    /// `treat`, a `treating` event. `who` is the character that applies it (the treated one
    /// itself for self-aid), `target` the character treated.
    Treating {
        /// Only this character, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
        /// Only this character, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<EntityRef>,
        /// Only this zone of the body, as the body names it (`leg_right`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        zone: Option<String>,
        /// Only this kind of treatment (`tourniquet`, `dressing`, `splint`, `heal`, `revive`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<crate::TreatmentKind>,
    },
    /// An application in progress was dropped before it was done, and nothing was applied
    /// (`docs/design/ballistics.md`, *Treatment and healing*): the treater or the treated one
    /// went down, died or left, the treater began another treatment, or the item was gone
    /// before it was out of its slot. `who` is the character that applied it, `target` the
    /// character treated.
    TreatmentDropped {
        /// Only this character, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
        /// Only this character, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<EntityRef>,
        /// Only this zone of the body, as the body names it (`leg_right`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        zone: Option<String>,
        /// Only this kind of treatment (`tourniquet`, `dressing`, `splint`, `heal`, `revive`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<crate::TreatmentKind>,
    },
    /// A character that was down and alive died: the clock of its incapacitation ran out, or a
    /// hit on it while down hurt more than its `die_above_damage`
    /// (`docs/design/ballistics.md`, *Down, revive and die*). `who` fired the round that
    /// downed it, or the one that finished it; `target` the character that died.
    Died {
        /// Only this shooter, or shooters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
        /// Only this character, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<EntityRef>,
    },
    /// A character that was down and alive was brought back by a revive
    /// (`docs/design/ballistics.md`, *Down, revive and die*). `who` is the character that
    /// revived it, `target` the character that is up again.
    Revived {
        /// Only this character, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
        /// Only this character, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<EntityRef>,
    },
    /// A tourniquet was taken off a limb of a character that was long without blood, and the
    /// blood coming back cost the body (`docs/design/ballistics.md`, *Reperfusion*): the
    /// `reperfusion` block of the zone's `ischaemia` says what a release takes of its health.
    /// `who` is the character that took the tourniquet off (the character itself for
    /// self-aid), `target` the character whose limb it is.
    Reperfused {
        /// Only this character, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
        /// Only this character, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<EntityRef>,
    },
    /// A limb of a character was lost for good: it had been without blood under a tourniquet
    /// as long as the `ischaemia` block of its zone says (`docs/design/ballistics.md`,
    /// *Treatment and healing*). `target` the character; the event has no `who`.
    LimbLost {
        /// Only this character, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<EntityRef>,
    },
    /// An action a pack declares turned on or off for a character
    /// (`docs/design/controls.md`, *A pack's own actions*). `who` is the character; the
    /// event has no `target`. The expressions `action` and `action_went_on` read what is on.
    Action {
        /// The action, as the pack declares it (`radio_talk`).
        name: String,
        /// Only when it turns on (true) or off (false); both when left out.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        on: Option<bool>,
        /// Only this character, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
    },
    /// A character switched a `light` on or off with the `flashlight` action
    /// (`docs/design/controls.md`, *The flashlight*). `who` is the character, `target` the
    /// entity that carries the light.
    Lamp {
        /// Only this entity, or entities with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<EntityRef>,
        /// Only this character, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
        /// Only when it turns on (true) or off (false); both when left out.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        on: Option<bool>,
    },
    /// A character switched the `weapons` it carries: another slot came into its hands
    /// (`docs/design/controls.md`, *Carried weapons*). `who` is the character; the event has
    /// no `target`. `from` and `to` keep only the switches out of and into the slots of
    /// those names; both when left out.
    Weapon {
        /// Only this character, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
        /// Only from the slot of this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<String>,
        /// Only into the slot of this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to: Option<String>,
    },
    /// A character moved an item into a slot (`docs/design/inventory.md`, *Events*). `who` is
    /// the character, `target` the item (`$target`); `to` is the container it went into.
    ItemMoved {
        /// Only this item, items of this prefab (`prefab:<id>`) or with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        item: Option<EntityRef>,
        /// Only this character, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
        /// Only into this container (an entity).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to: Option<EntityRef>,
    },
    /// A character picked an item up from the ground. `target` is the item.
    ItemPicked {
        /// Only this item, items of this prefab (`prefab:<id>`) or with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        item: Option<EntityRef>,
        /// Only this character, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
        /// Only into this container (an entity).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to: Option<EntityRef>,
    },
    /// A character dropped an item onto the ground. `target` is the item.
    ItemDropped {
        /// Only this item, items of this prefab (`prefab:<id>`) or with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        item: Option<EntityRef>,
        /// Only this character, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
    },
    /// A character threw an item out of its hand (`inventory.throw`). `target` is the item.
    ItemThrown {
        /// Only this item, items of this prefab (`prefab:<id>`) or with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        item: Option<EntityRef>,
        /// Only this character, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
    },
    /// A dropped or thrown item came to rest where it is (`docs/design/inventory.md`, *A
    /// dropped item falls*). `target` is the item; `who` the character that let go of it.
    ItemLanded {
        /// Only this item, items of this prefab (`prefab:<id>`) or with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        item: Option<EntityRef>,
        /// Only this character, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
    },
    /// A transfer a character had accepted did not land. `target` is the item.
    InventoryFailed {
        /// Only this item, items of this prefab (`prefab:<id>`) or with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        item: Option<EntityRef>,
        /// Only this character, or characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
        /// Only for this reason (`out_of_reach`, `full_count`, ...).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
    /// Something entered the running world: a command of the game master, a trigger or a
    /// script placed an entity, a prefab or an item. Not what the world holds when the
    /// simulation starts: a `start` trigger is for that. `target` is what was placed, once for
    /// a prefab instance (its root); `who` the character it was placed for, when the command
    /// named one (`docs/design/scenarios.md`, *What arrives*).
    Spawned {
        /// Only what carries this tag: one of its `tags` component or of its `item`. The bare
        /// tag, without `tag:`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tag: Option<String>,
        /// Only instances of this prefab. The bare id, without `prefab:`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        prefab: Option<String>,
        /// Only what was placed for this character, or for characters with this tag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityRef>,
    },
}

impl When {
    /// The event name, as in JSON.
    pub fn event(&self) -> &'static str {
        match self {
            When::Enter { .. } => "enter",
            When::Leave { .. } => "leave",
            When::Interact { .. } => "interact",
            When::Entered { .. } => "entered",
            When::Exited { .. } => "exited",
            When::VehicleHit { .. } => "vehicle_hit",
            When::VehicleDisabled { .. } => "vehicle_disabled",
            When::VehicleTyreFlat { .. } => "vehicle_tyre_flat",
            When::PlantFelled { .. } => "plant_felled",
            When::TrunkLanded { .. } => "trunk_landed",
            When::CameToFloor { .. } => "came_to_floor",
            When::EntityBroken { .. } => "entity_broken",
            When::Burst { .. } => "burst",
            When::DoorOpened { .. } => "door_opened",
            When::DoorClosed { .. } => "door_closed",
            When::DoorLockedRefused { .. } => "door_locked_refused",
            When::DoorUnlocked { .. } => "door_unlocked",
            When::TaskStarted { .. } => "task_started",
            When::TaskDone { .. } => "task_done",
            When::Time { .. } => "time",
            When::Timer { .. } => "timer",
            When::ClipEnded { .. } => "clip_ended",
            When::Var { .. } => "var",
            When::Start => "start",
            When::Hit { .. } => "hit",
            When::Down { .. } => "down",
            When::Fall { .. } => "fall",
            When::Heard { .. } => "heard",
            When::NavHeld { .. } => "nav.held",
            When::Contact { .. } => "contact",
            When::ContactLost { .. } => "contact_lost",
            When::Report { .. } => "report",
            When::Penetrate { .. } => "penetrate",
            When::Ricochet { .. } => "ricochet",
            When::Fragment { .. } => "fragment",
            When::PlateFailed { .. } => "plate_failed",
            When::Spall { .. } => "spall",
            When::Splash { .. } => "splash",
            When::Dived { .. } => "dived",
            When::Surfaced { .. } => "surfaced",
            When::CameToRest { .. } => "came_to_rest",
            When::Vault { .. } => "vault",
            When::PickedUp { .. } => "picked_up",
            When::PutDown { .. } => "put_down",
            When::Thrown { .. } => "thrown",
            When::BodyTaken { .. } => "body_taken",
            When::BodyReleased { .. } => "body_released",
            When::Wounded { .. } => "wounded",
            When::Bleeding { .. } => "bleeding",
            When::Treated { .. } => "treated",
            When::Treating { .. } => "treating",
            When::TreatmentInterrupted { .. } => "treatment_interrupted",
            When::TreatmentDropped { .. } => "treatment_dropped",
            When::Died { .. } => "died",
            When::Revived { .. } => "revived",
            When::Reperfused { .. } => "reperfused",
            When::LimbLost { .. } => "limb_lost",
            When::Action { .. } => "action",
            When::Lamp { .. } => "lamp",
            When::Weapon { .. } => "weapon",
            When::ItemMoved { .. } => "item_moved",
            When::ItemPicked { .. } => "item_picked",
            When::ItemDropped { .. } => "item_dropped",
            When::ItemThrown { .. } => "item_thrown",
            When::ItemLanded { .. } => "item_landed",
            When::InventoryFailed { .. } => "inventory_failed",
            When::Spawned { .. } => "spawned",
        }
    }

    /// Whether events of this kind have an acting entity (`$who`).
    pub fn has_who(&self) -> bool {
        matches!(
            self,
            When::Enter { .. }
                | When::Leave { .. }
                | When::Interact { .. }
                | When::Entered { .. }
                | When::Exited { .. }
                | When::VehicleHit { .. }
                | When::VehicleDisabled { .. }
                | When::PlantFelled { .. }
                | When::EntityBroken { .. }
                | When::Burst { .. }
                | When::DoorOpened { .. }
                | When::DoorClosed { .. }
                | When::DoorLockedRefused { .. }
                | When::DoorUnlocked { .. }
                | When::TaskStarted { .. }
                | When::TaskDone { .. }
                | When::Hit { .. }
                | When::Down { .. }
                | When::Fall { .. }
                | When::Heard { .. }
                | When::Penetrate { .. }
                | When::Ricochet { .. }
                | When::Fragment { .. }
                | When::PlateFailed { .. }
                | When::Spall { .. }
                | When::Splash { .. }
                | When::Dived { .. }
                | When::Surfaced { .. }
                | When::CameToRest { .. }
                | When::Vault { .. }
                | When::PickedUp { .. }
                | When::PutDown { .. }
                | When::Thrown { .. }
                | When::BodyTaken { .. }
                | When::BodyReleased { .. }
                | When::Wounded { .. }
                | When::Bleeding { .. }
                | When::Treated { .. }
                | When::Treating { .. }
                | When::TreatmentInterrupted { .. }
                | When::TreatmentDropped { .. }
                | When::Died { .. }
                | When::Revived { .. }
                | When::Reperfused { .. }
                | When::NavHeld { .. }
                | When::Contact { .. }
                | When::ContactLost { .. }
                | When::Report { .. }
                | When::Action { .. }
                | When::Lamp { .. }
                | When::Weapon { .. }
                | When::ClipEnded { .. }
                | When::ItemMoved { .. }
                | When::ItemPicked { .. }
                | When::ItemDropped { .. }
                | When::ItemThrown { .. }
                | When::ItemLanded { .. }
                | When::InventoryFailed { .. }
                | When::Spawned { .. }
        )
    }

    /// Whether events of this kind are about an entity (`$target`): the zone or the target.
    /// An `action`, a `weapon`, a `clip_ended` or a `fall` event is about its character alone.
    pub fn has_target(&self) -> bool {
        // `limb_lost` is about a character, `vehicle_tyre_flat` about a vehicle,
        // `trunk_landed` about a felled plant and `came_to_floor` about any body that passed
        // the floor of the world, and nobody acts in any of the four: the ones with a
        // `$target` and no `$who`.
        matches!(
            self,
            When::LimbLost { .. }
                | When::VehicleTyreFlat { .. }
                | When::TrunkLanded { .. }
                | When::CameToFloor { .. }
        ) || (self.has_who()
            && !matches!(
                self,
                When::Action { .. }
                    | When::Weapon { .. }
                    | When::ClipEnded { .. }
                    | When::Fall { .. }
                    | When::CameToRest { .. }
            ))
    }

    /// The zone a `zone` filter names, for the events that take one: a bleeding, and every
    /// event of a treatment.
    fn zone_filter(&self) -> Option<&str> {
        match self {
            When::Bleeding { zone, .. }
            | When::Treated { zone, .. }
            | When::Treating { zone, .. }
            | When::TreatmentInterrupted { zone, .. }
            | When::TreatmentDropped { zone, .. } => zone.as_deref(),
            _ => None,
        }
    }

    fn validate(&self, ctx: Ctx, at: &str) -> Result<(), WorldError> {
        let field = |name: &str| format!("{at}.when.{name}");
        if let Some(zone) = self.zone_filter()
            && !is_plain_name(zone, MAX_ZONE_NAME_CHARS)
        {
            return Err(ctx.invalid(
                field("zone"),
                zone,
                format!(
                    "it must be a zone's name as a body names it: 1 to {MAX_ZONE_NAME_CHARS} \
                     ASCII letters, digits, `-` and `_`, such as \"leg_right\""
                ),
            ));
        }
        if let When::Heard {
            kind: Some(kind), ..
        } = self
            && !HEARD_KINDS.contains(&kind.as_str())
        {
            return Err(ctx.invalid(
                field("kind"),
                kind,
                format!(
                    "it must be one of {}",
                    HEARD_KINDS
                        .iter()
                        .map(|k| format!("`{k}`"))
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            ));
        }
        match self {
            When::Enter { zone, who } | When::Leave { zone, who } => {
                zone.validate(ctx, &field("zone"))?;
                if let Some(who) = who {
                    who.validate(ctx, &field("who"))?;
                }
            }
            When::Interact { target, who }
            | When::Entered { who, target }
            | When::Exited { who, target }
            | When::VehicleHit { who, target }
            | When::VehicleDisabled { who, target }
            | When::PlantFelled { who, target }
            | When::DoorOpened { target, who }
            | When::DoorClosed { target, who }
            | When::DoorLockedRefused { target, who }
            | When::DoorUnlocked { target, who }
            | When::TaskStarted { target, who }
            | When::TaskDone { target, who }
            | When::Hit { who, target }
            | When::Down { who, target }
            | When::Heard { who, target, .. }
            | When::NavHeld { who, target }
            | When::Contact { who, target }
            | When::ContactLost { who, target }
            | When::Report { who, target }
            | When::Penetrate { who, target }
            | When::Ricochet { who, target }
            | When::Fragment { who, target }
            | When::PlateFailed { who, target }
            | When::Spall { who, target }
            | When::Dived { who, target }
            | When::Surfaced { who, target }
            | When::Vault { who, target }
            | When::PickedUp { who, target }
            | When::PutDown { who, target }
            | When::Thrown { who, target }
            | When::BodyTaken { who, target }
            | When::BodyReleased { who, target }
            | When::Wounded { who, target }
            | When::Bleeding { who, target, .. }
            | When::Treated { who, target, .. }
            | When::Treating { who, target, .. }
            | When::TreatmentInterrupted { who, target, .. }
            | When::TreatmentDropped { who, target, .. }
            | When::Died { who, target }
            | When::Revived { who, target }
            | When::Reperfused { who, target } => {
                if let Some(target) = target {
                    target.validate(ctx, &field("target"))?;
                }
                if let Some(who) = who {
                    who.validate(ctx, &field("who"))?;
                }
            }
            When::Fall { who } | When::CameToRest { who } => {
                if let Some(who) = who {
                    who.validate(ctx, &field("who"))?;
                }
            }
            When::LimbLost { target }
            | When::VehicleTyreFlat { target }
            | When::TrunkLanded { target }
            | When::CameToFloor { target } => {
                if let Some(target) = target {
                    target.validate(ctx, &field("target"))?;
                }
            }
            When::Burst { who, item, target } => {
                for (name, r) in [("who", who), ("item", item), ("target", target)] {
                    if let Some(r) = r {
                        r.validate(ctx, &field(name))?;
                    }
                }
                if let Some(tag) = item.as_ref().and_then(EntityRef::tag) {
                    return Err(ctx.invalid(
                        field("item"),
                        format!("tag:{tag}"),
                        "the id, the name or the `prefab:<id>` of what goes off: it is gone when \
                         the event comes, and its tags went with it, so a tag cannot name it",
                    ));
                }
            }
            When::EntityBroken { target, who } => {
                if let Some(target) = target {
                    target.validate(ctx, &field("target"))?;
                    // What broke is gone when the event comes, and its tags went with it: a tag
                    // could never name it.
                    if let Some(tag) = target.tag() {
                        return Err(ctx.invalid(
                            field("target"),
                            format!("tag:{tag}"),
                            "the id or the name of what breaks: it is gone when the event comes, \
                             and its tags went with it, so a tag cannot name it",
                        ));
                    }
                }
                if let Some(who) = who {
                    who.validate(ctx, &field("who"))?;
                }
            }
            When::Lamp { target, who, .. } => {
                if let Some(target) = target {
                    target.validate(ctx, &field("target"))?;
                }
                if let Some(who) = who {
                    who.validate(ctx, &field("who"))?;
                }
            }
            When::ItemMoved { item, who, to } | When::ItemPicked { item, who, to } => {
                for (name, r) in [("item", item), ("who", who), ("to", to)] {
                    if let Some(r) = r {
                        r.validate(ctx, &field(name))?;
                    }
                }
            }
            When::ItemDropped { item, who }
            | When::ItemThrown { item, who }
            | When::ItemLanded { item, who } => {
                for (name, r) in [("item", item), ("who", who)] {
                    if let Some(r) = r {
                        r.validate(ctx, &field(name))?;
                    }
                }
            }
            When::InventoryFailed { item, who, reason } => {
                for (name, r) in [("item", item), ("who", who)] {
                    if let Some(r) = r {
                        r.validate(ctx, &field(name))?;
                    }
                }
                if let Some(reason) = reason
                    && !is_tag(reason)
                {
                    return Err(ctx.invalid(
                        field("reason"),
                        format!("{reason:?}"),
                        "a reason as the refusals name it, such as \"out_of_reach\"",
                    ));
                }
            }
            When::Spawned { tag, prefab, who } => {
                for (name, prefix, value) in
                    [("tag", TAG_PREFIX, tag), ("prefab", PREFAB_PREFIX, prefab)]
                {
                    let Some(value) = value else { continue };
                    ctx.id(field(name), value)?;
                    if let Some(bare) = value.strip_prefix(prefix) {
                        return Err(ctx.invalid(
                            field(name),
                            format!("{value:?}"),
                            format!("the {name} itself, without `{prefix}`: {bare:?}"),
                        ));
                    }
                }
                if let Some(who) = who {
                    who.validate(ctx, &field("who"))?;
                }
            }
            When::Weapon { who, from, to } => {
                for (name, slot) in [("from", from), ("to", to)] {
                    let Some(slot) = slot else { continue };
                    let chars = slot.chars().count();
                    if slot.is_empty() || chars > crate::combat::WEAPON_NAME_MAX_CHARS {
                        return Err(ctx.invalid(
                            field(name),
                            slot,
                            format!(
                                "a slot's name: 1 to {} characters, as the character's `weapons` \
                                 declares it",
                                crate::combat::WEAPON_NAME_MAX_CHARS
                            ),
                        ));
                    }
                }
                if let Some(who) = who {
                    who.validate(ctx, &field("who"))?;
                }
            }
            When::Action { name, who, .. } => {
                if !crate::limits::is_action_name(name) {
                    return Err(ctx.invalid(
                        field("name"),
                        name,
                        format!(
                            "it must be 1 to {} characters: a lowercase letter, then lowercase \
                             letters, digits and `_`, as the pack declares it",
                            crate::limits::MAX_ACTION_NAME_CHARS
                        ),
                    ));
                }
                if let Some(who) = who {
                    who.validate(ctx, &field("who"))?;
                }
            }
            When::ClipEnded { clip, who, reason } => {
                if let Some(clip) = clip {
                    ctx.id(field("clip"), clip)?;
                }
                if let Some(who) = who {
                    who.validate(ctx, &field("who"))?;
                }
                if let Some(reason) = reason
                    && !CLIP_END_REASONS.contains(&reason.as_str())
                {
                    return Err(ctx.invalid(
                        field("reason"),
                        reason,
                        format!(
                            "it must be one of {}",
                            CLIP_END_REASONS
                                .iter()
                                .map(|r| format!("`{r}`"))
                                .collect::<Vec<_>>()
                                .join(", ")
                        ),
                    ));
                }
            }
            When::Splash {
                who,
                target,
                min_speed_mps,
                max_speed_mps,
            } => {
                if let Some(target) = target {
                    target.validate(ctx, &field("target"))?;
                }
                if let Some(who) = who {
                    who.validate(ctx, &field("who"))?;
                }
                for (name, speed) in [
                    ("min_speed_mps", min_speed_mps),
                    ("max_speed_mps", max_speed_mps),
                ] {
                    if let Some(speed) = speed {
                        ctx.range(field(name), *speed, 0.0, TRIGGER_SPEED_MAX_MPS, " m/s")?;
                    }
                }
                if let (Some(min), Some(max)) = (min_speed_mps, max_speed_mps)
                    && *min > *max
                {
                    return Err(ctx.invalid(
                        field("min_speed_mps"),
                        *min,
                        format!("at most `when.max_speed_mps` ({max} m/s), or left out"),
                    ));
                }
            }
            When::Time { at_s } => {
                ctx.range(field("at_s"), *at_s, 0.0, TRIGGER_TIME_MAX_S, " seconds")?;
            }
            When::Timer { timer } => ctx.id(field("timer"), timer)?,
            When::Var { name } => ctx.id(field("name"), name)?,
            When::Start => {}
        }
        Ok(())
    }
}

/// How a condition compares a variable with a value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CompareOp {
    /// `==`
    Eq,
    /// `!=`
    Ne,
    /// `<`
    Lt,
    /// `<=`
    Le,
    /// `>`
    Gt,
    /// `>=`
    Ge,
}

impl CompareOp {
    /// Every operator, as in JSON.
    pub const SYMBOLS: [&'static str; 6] = ["==", "!=", "<", "<=", ">", ">="];

    /// The operator as in JSON.
    pub fn symbol(self) -> &'static str {
        match self {
            CompareOp::Eq => "==",
            CompareOp::Ne => "!=",
            CompareOp::Lt => "<",
            CompareOp::Le => "<=",
            CompareOp::Gt => ">",
            CompareOp::Ge => ">=",
        }
    }

    /// The operator written `symbol`.
    pub fn from_symbol(symbol: &str) -> Option<CompareOp> {
        match symbol {
            "==" => Some(CompareOp::Eq),
            "!=" => Some(CompareOp::Ne),
            "<" => Some(CompareOp::Lt),
            "<=" => Some(CompareOp::Le),
            ">" => Some(CompareOp::Gt),
            ">=" => Some(CompareOp::Ge),
            _ => None,
        }
    }
}

/// A condition over the world's variables and objectives: `{var, op, value}`,
/// `{objective, status}`, `{all: [...]}` or `{any: [...]}`, nested at most
/// [`MAX_CONDITION_DEPTH`] deep, or `{expr, ...}`, the text of an expression.
///
/// A comparison with a missing variable, or with a value of another type, is "not equal":
/// `!=` holds, every other operator does not. `<`, `<=`, `>` and `>=` need two numbers. An
/// objective condition holds when the objective exists and has that status. An empty `all`
/// holds, an empty `any` does not. An expression is evaluated by the engine, against the
/// running world: [`Condition::holds`] cannot, so it never holds here.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(try_from = "Value")]
pub enum Condition {
    /// `{var, op, value}`.
    Compare {
        /// The variable's name.
        var: String,
        /// The operator.
        op: CompareOp,
        /// What the variable is compared with.
        value: VarValue,
    },
    /// `{"expr": "..."}`: the text of an expression of at most [`MAX_EXPR_CHARS`] characters
    /// that must give `true` or `false` (`docs/design/scenarios.md`, *Expressions*). The
    /// engine evaluates it when the event happens; a trigger is never added with one that does
    /// not parse.
    Expr(String),
    /// `{objective, status}`: the objective with this id has this status.
    Objective {
        /// The objective's id.
        objective: String,
        /// The status it must have.
        status: ObjectiveStatus,
    },
    /// `{all: [...]}`: every one holds.
    All(Vec<Condition>),
    /// `{any: [...]}`: at least one holds.
    Any(Vec<Condition>),
}

const CONDITION_FORMS: &str = "a condition is {\"var\", \"op\", \"value\"}, {\"objective\", \
     \"status\"}, {\"all\": [...]}, {\"any\": [...]} or {\"expr\": \"...\"}";

impl Condition {
    /// Whether the condition holds for `vars` and `objectives`. A condition nested deeper than
    /// [`MAX_CONDITION_DEPTH`] does not hold.
    pub fn holds(&self, vars: &BTreeMap<String, VarValue>, objectives: &[Objective]) -> bool {
        self.holds_at(vars, objectives, 1)
    }

    fn holds_at(
        &self,
        vars: &BTreeMap<String, VarValue>,
        objectives: &[Objective],
        depth: usize,
    ) -> bool {
        if depth > MAX_CONDITION_DEPTH {
            return false;
        }
        match self {
            // Needs the running world, which the engine has: it evaluates an expression
            // itself and never asks here.
            Condition::Expr(_) => false,
            Condition::Compare { var, op, value } => compare(vars.get(var), *op, value),
            Condition::Objective { objective, status } => objectives
                .iter()
                .any(|o| o.id == *objective && o.status == *status),
            Condition::All(items) => items
                .iter()
                .all(|c| c.holds_at(vars, objectives, depth + 1)),
            Condition::Any(items) => items
                .iter()
                .any(|c| c.holds_at(vars, objectives, depth + 1)),
        }
    }

    fn parse(v: Value, depth: usize) -> Result<Condition, String> {
        if depth > MAX_CONDITION_DEPTH {
            return Err(format!(
                "the condition is nested too deep; at most {MAX_CONDITION_DEPTH} levels of \
                 all/any"
            ));
        }
        let Value::Object(mut m) = v else {
            return Err(format!(
                "{CONDITION_FORMS}, got {}",
                excerpt(&v.to_string())
            ));
        };
        for key in ["all", "any"] {
            if let Some(items) = m.remove(key) {
                if let Some(extra) = m.keys().next() {
                    return Err(format!(
                        "unknown field `{}` beside `{key}`; {CONDITION_FORMS}",
                        excerpt(extra)
                    ));
                }
                let Value::Array(items) = items else {
                    return Err(format!("`{key}` must be an array of conditions"));
                };
                let parsed = items
                    .into_iter()
                    .map(|c| Condition::parse(c, depth + 1))
                    .collect::<Result<Vec<_>, _>>()?;
                return Ok(if key == "all" {
                    Condition::All(parsed)
                } else {
                    Condition::Any(parsed)
                });
            }
        }
        if let Some(source) = m.remove("expr") {
            if let Some(extra) = m.keys().next() {
                return Err(format!(
                    "unknown field `{}` beside `expr`; {CONDITION_FORMS}",
                    excerpt(extra)
                ));
            }
            let Value::String(source) = source else {
                return Err(format!(
                    "`expr` must be the text of an expression (a string), got {}",
                    kind_of(&source)
                ));
            };
            return Ok(Condition::Expr(source));
        }
        if let Some(objective) = m.remove("objective") {
            return Condition::parse_objective(objective, m);
        }
        let (Some(var), Some(op), Some(value)) =
            (m.remove("var"), m.remove("op"), m.remove("value"))
        else {
            return Err(CONDITION_FORMS.to_string());
        };
        if let Some(extra) = m.keys().next() {
            return Err(format!(
                "unknown field `{}` in a comparison; {CONDITION_FORMS}",
                excerpt(extra)
            ));
        }
        let Value::String(var) = var else {
            return Err("`var` must be the name of a variable (a string)".into());
        };
        let op = op
            .as_str()
            .and_then(CompareOp::from_symbol)
            .ok_or_else(|| {
                format!(
                    "`op` is {}; it must be one of {}",
                    excerpt(&op.to_string()),
                    CompareOp::SYMBOLS.join(", ")
                )
            })?;
        let value = VarValue::from_json(&value).map_err(|why| format!("`value`: {why}"))?;
        Ok(Condition::Compare { var, op, value })
    }

    /// `{objective, status}`, with `objective` already taken out of `m`.
    fn parse_objective(objective: Value, mut m: Map<String, Value>) -> Result<Condition, String> {
        let Value::String(objective) = objective else {
            return Err("`objective` must be the id of an objective (a string)".into());
        };
        let Some(status) = m.remove("status") else {
            return Err(format!(
                "an objective condition needs `status`: one of {}",
                ObjectiveStatus::NAMES.join(", ")
            ));
        };
        if let Some(extra) = m.keys().next() {
            return Err(format!(
                "unknown field `{}` in an objective condition; {CONDITION_FORMS}",
                excerpt(extra)
            ));
        }
        let status = status
            .as_str()
            .and_then(ObjectiveStatus::from_name)
            .ok_or_else(|| {
                format!(
                    "`status` is {}; it must be one of {}",
                    excerpt(&status.to_string()),
                    ObjectiveStatus::NAMES.join(", ")
                )
            })?;
        Ok(Condition::Objective { objective, status })
    }

    /// The nesting depth (a comparison is 1), counted up to one beyond the limit.
    fn depth(&self) -> usize {
        self.depth_at(1)
    }

    fn depth_at(&self, depth: usize) -> usize {
        if depth > MAX_CONDITION_DEPTH {
            return depth;
        }
        match self {
            Condition::Compare { .. } | Condition::Objective { .. } | Condition::Expr(_) => depth,
            Condition::All(items) | Condition::Any(items) => items
                .iter()
                .map(|c| c.depth_at(depth + 1))
                .max()
                .unwrap_or(depth),
        }
    }

    fn validate(&self, ctx: Ctx, field: &str) -> Result<(), WorldError> {
        let depth = self.depth();
        if depth > MAX_CONDITION_DEPTH {
            return Err(ctx.invalid(
                field,
                "nested too deep",
                format!("a condition nests all/any at most {MAX_CONDITION_DEPTH} levels deep"),
            ));
        }
        self.validate_items(ctx, field)
    }

    fn validate_items(&self, ctx: Ctx, field: &str) -> Result<(), WorldError> {
        match self {
            Condition::Expr(source) => {
                let field = format!("{field}.expr");
                if source.trim().is_empty() {
                    return Err(ctx.invalid(
                        field,
                        "empty",
                        "an expression holds at least one character other than a space",
                    ));
                }
                ctx.text(&field, source, MAX_EXPR_CHARS)
            }
            Condition::Compare { var, value, .. } => {
                ctx.id(|| format!("{field}.var"), var)?;
                value.validate(ctx, &format!("{field}.value"))
            }
            Condition::Objective { objective, .. } => {
                ctx.id(|| format!("{field}.objective"), objective)
            }
            Condition::All(items) | Condition::Any(items) => {
                let key = if matches!(self, Condition::All(_)) {
                    "all"
                } else {
                    "any"
                };
                if items.len() > MAX_CONDITION_ITEMS {
                    return Err(ctx.invalid(
                        || format!("{field}.{key}"),
                        format!("{} conditions", items.len()),
                        format!("it holds at most {MAX_CONDITION_ITEMS} conditions"),
                    ));
                }
                for (i, c) in items.iter().enumerate() {
                    c.validate_items(ctx, &format!("{field}.{key}[{i}]"))?;
                }
                Ok(())
            }
        }
    }
}

fn compare(have: Option<&VarValue>, op: CompareOp, want: &VarValue) -> bool {
    let equal = have == Some(want);
    match op {
        CompareOp::Eq => equal,
        CompareOp::Ne => !equal,
        _ => match (have, want) {
            (Some(VarValue::Number(a)), VarValue::Number(b)) => match op {
                CompareOp::Lt => a < b,
                CompareOp::Le => a <= b,
                CompareOp::Gt => a > b,
                _ => a >= b,
            },
            _ => false,
        },
    }
}

impl TryFrom<Value> for Condition {
    type Error = String;

    fn try_from(v: Value) -> Result<Self, Self::Error> {
        Condition::parse(v, 1)
    }
}

impl Serialize for Condition {
    /// `{var, op, value}` in that order, or `{all: [...]}` / `{any: [...]}`.
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        match self {
            Condition::Compare { var, op, value } => {
                let mut m = s.serialize_map(Some(3))?;
                m.serialize_entry("var", var)?;
                m.serialize_entry("op", op.symbol())?;
                m.serialize_entry("value", value)?;
                m.end()
            }
            Condition::Expr(source) => {
                let mut m = s.serialize_map(Some(1))?;
                m.serialize_entry("expr", source)?;
                m.end()
            }
            Condition::Objective { objective, status } => {
                let mut m = s.serialize_map(Some(2))?;
                m.serialize_entry("objective", objective)?;
                m.serialize_entry("status", status.name())?;
                m.end()
            }
            Condition::All(items) => {
                let mut m = s.serialize_map(Some(1))?;
                m.serialize_entry("all", items)?;
                m.end()
            }
            Condition::Any(items) => {
                let mut m = s.serialize_map(Some(1))?;
                m.serialize_entry("any", items)?;
                m.end()
            }
        }
    }
}

/// One action of a trigger: a command exactly as an agent sends it. Inside `params` the strings
/// `$who` and `$target` stand for the entity that caused the event and the entity it was about.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    /// The command id (`environment.set`).
    pub command: String,
    /// Its parameters: an object, or null for none.
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub params: Value,
}

fn default_true() -> bool {
    true
}

/// When something happens, and a condition holds, run commands.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Trigger {
    /// Unique among the world's triggers, at most 200 characters.
    pub id: String,
    /// The event it waits for.
    pub when: When,
    /// A condition over the variables and objectives, or the text of an expression, that must
    /// hold when the event happens. Default none.
    #[serde(rename = "if", default, skip_serializing_if = "Option::is_none")]
    pub condition: Option<Condition>,
    /// The commands it runs, in order, as one all-or-nothing transaction; at most 64.
    #[serde(rename = "do")]
    pub actions: Vec<Step>,
    /// Disabled once it has run successfully. Default true.
    #[serde(default = "default_true")]
    pub once: bool,
    /// Only an enabled trigger runs. Default true.
    #[serde(default = "default_true")]
    pub enabled: bool,
}

impl Trigger {
    fn validate(&self, ctx: Ctx, at: &str) -> Result<(), WorldError> {
        self.when.validate(ctx, at)?;
        if let Some(c) = &self.condition {
            c.validate(ctx, &format!("{at}.if"))?;
        }
        if self.actions.len() > MAX_TRIGGER_STEPS {
            return Err(ctx.invalid(
                || format!("{at}.do"),
                format!("{} commands", self.actions.len()),
                format!("a trigger runs at most {MAX_TRIGGER_STEPS} commands"),
            ));
        }
        for (i, step) in self.actions.iter().enumerate() {
            let field = format!("{at}.do[{i}]");
            ctx.id(|| format!("{field}.command"), &step.command)?;
            if !(step.params.is_object() || step.params.is_null()) {
                return Err(ctx.invalid(
                    || format!("{field}.params"),
                    excerpt(&step.params.to_string()),
                    "it must be an object of parameters (or left out)",
                ));
            }
        }
        Ok(())
    }
}

/// The event discriminator used by a periodic script.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TickEvent {
    /// A simulation tick has finished.
    Tick,
}

/// The event a script answers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum ScriptWhen {
    /// A periodic event after each positive multiple of a number of ticks.
    Tick {
        /// The event name in the document.
        event: TickEvent,
        /// Run when the tick is a multiple of this positive period.
        period_ticks: u64,
    },
    /// A scenario event with the same filters as a trigger.
    Scenario(When),
}

/// A stateless rule that answers one event with commands.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Script {
    /// Unique among the world's scripts.
    pub id: String,
    /// The event the script answers.
    pub when: ScriptWhen,
    /// The source, evaluated by the engine.
    pub source: String,
}

pub(crate) fn validate_scripts(scripts: &[Script]) -> Result<(), WorldError> {
    let ctx = Ctx::WORLD;
    if scripts.len() > MAX_TRIGGERS {
        return Err(ctx.invalid(
            "scripts",
            format!("{} scripts", scripts.len()),
            format!("a world holds at most {MAX_TRIGGERS} scripts"),
        ));
    }
    let mut ids = std::collections::BTreeSet::new();
    for (i, script) in scripts.iter().enumerate() {
        let field = format!("scripts[{i}] ({:?})", excerpt(&script.id));
        ctx.id(|| format!("{field}.id"), &script.id)?;
        if !ids.insert(&script.id) {
            return Err(ctx.invalid(
                || format!("{field}.id"),
                excerpt(&script.id),
                "script ids must be unique",
            ));
        }
        ctx.text(format!("{field}.source"), &script.source, MAX_EXPR_CHARS)?;
        if script.source.trim().is_empty() {
            return Err(ctx.invalid(
                || format!("{field}.source"),
                "empty source",
                "write a script",
            ));
        }
        match &script.when {
            ScriptWhen::Tick {
                period_ticks: 0, ..
            } => {
                return Err(ctx.invalid(
                    || format!("{field}.when.period_ticks"),
                    "0",
                    "give a positive period in ticks",
                ));
            }
            ScriptWhen::Scenario(when) => when.validate(ctx, &field)?,
            ScriptWhen::Tick { .. } => {}
        }
    }
    Ok(())
}

/// Checks the scenario part of a world: counts, names, ids unique, every trigger's shape.
pub(crate) fn validate(
    vars: &BTreeMap<String, VarValue>,
    objectives: &[Objective],
    timers: &[Timer],
    triggers: &[Trigger],
) -> Result<(), WorldError> {
    let ctx = Ctx::WORLD;
    if vars.len() > MAX_VARS {
        return Err(ctx.invalid(
            "vars",
            format!("{} variables", vars.len()),
            format!("a world holds at most {MAX_VARS} variables"),
        ));
    }
    for (name, value) in vars {
        if name.trim().is_empty() {
            return Err(ctx.invalid(
                "vars",
                "a variable with an empty name",
                "a variable's name holds at least one character other than a space",
            ));
        }
        ctx.name(|| format!("vars.{}", excerpt(name)), name)?;
        value.validate(ctx, &format!("vars.{}", excerpt(name)))?;
    }
    if objectives.len() > MAX_OBJECTIVES {
        return Err(ctx.invalid(
            "objectives",
            format!("{} objectives", objectives.len()),
            format!("a world holds at most {MAX_OBJECTIVES} objectives"),
        ));
    }
    for (i, o) in objectives.iter().enumerate() {
        ctx.id(|| format!("objectives[{i}].id"), &o.id)?;
        if objectives.iter().take(i).any(|earlier| earlier.id == o.id) {
            return Err(ctx.invalid(
                || format!("objectives[{i}].id"),
                format!("{:?}", o.id),
                "the id is used more than once; every objective needs its own id",
            ));
        }
        ctx.text(
            || format!("objectives[{i}].title"),
            &o.title,
            MAX_TEXT_CHARS,
        )?;
    }
    if timers.len() > MAX_TIMERS {
        return Err(ctx.invalid(
            "timers",
            format!("{} timers", timers.len()),
            format!("a world holds at most {MAX_TIMERS} timers"),
        ));
    }
    for (i, t) in timers.iter().enumerate() {
        ctx.id(|| format!("timers[{i}].id"), &t.id)?;
        if timers.iter().take(i).any(|earlier| earlier.id == t.id) {
            return Err(ctx.invalid(
                || format!("timers[{i}].id"),
                format!("{:?}", t.id),
                "the id is used more than once; every timer needs its own id",
            ));
        }
        if t.duration_s.is_finite() && t.duration_s > 0.0 && t.duration_s <= TIMER_DURATION_MAX_S {
            continue;
        }
        return Err(ctx.invalid(
            || format!("timers[{i}].duration_s"),
            t.duration_s,
            format!(
                "it must be a finite number above 0 and at most {TIMER_DURATION_MAX_S} seconds"
            ),
        ));
    }
    if triggers.len() > MAX_TRIGGERS {
        return Err(ctx.invalid(
            "triggers",
            format!("{} triggers", triggers.len()),
            format!("a world holds at most {MAX_TRIGGERS} triggers"),
        ));
    }
    for (i, t) in triggers.iter().enumerate() {
        ctx.id(|| format!("triggers[{i}].id"), &t.id)?;
        if triggers.iter().take(i).any(|earlier| earlier.id == t.id) {
            return Err(ctx.invalid(
                || format!("triggers[{i}].id"),
                format!("{:?}", t.id),
                "the id is used more than once; every trigger needs its own id",
            ));
        }
        t.validate(ctx, &format!("triggers[{i}] ({:?})", excerpt(&t.id)))?;
    }
    Ok(())
}

/// The kind of a JSON value, as the end of "got ...".
fn kind_of(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        Value::Array(_) => "an array",
        Value::Object(_) => "an object",
    }
}

/// Longest excerpt of a name or value quoted in an error, in characters.
const MAX_EXCERPT_CHARS: usize = 60;

pub(crate) fn excerpt(text: &str) -> String {
    if text.chars().count() <= MAX_EXCERPT_CHARS.min(MAX_NAME_CHARS) {
        return text.to_string();
    }
    let mut cut: String = text.chars().take(MAX_EXCERPT_CHARS).collect();
    cut.push_str("...");
    cut
}
