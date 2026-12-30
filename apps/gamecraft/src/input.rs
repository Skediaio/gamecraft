//! Keys, the mouse and a gamepad turned into an input record (`sim.input`) and the window's
//! own actions, through the controls' action map (`gamecraft_engine::controls`).
//!
//! The map says which input does what: the engine's defaults (W and S walk, A and D strafe,
//! Shift runs, Space jumps, E interacts, the mouse turns the character and tilts the camera,
//! its left button fires and its right button aims down the sights, the wheel sets the
//! walking pace, F1 switches the view, F5 saves, F9 loads, F6 restarts, P pauses and Esc releases the pointer),
//! then a pack's `controls.json`, then the user's own overrides (`input.bind`).
//! [`Controls`] feeds device events into a [`Resolver`] and reads the actions back: the ones
//! that feed `sim.input` as an [`InputRecord`], the window's own (pause, restart, the view, the
//! pointer) as [`Action`]s, and those of a mode of the window that is on (the game master's,
//! `gamecraft-gm`) by id ([`Controls::take_mode_fired`], [`Controls::held`]). A window hands it
//! the host's map whenever that moves ([`Controls::set_map`]) and the time that passes
//! ([`Controls::advance_ms`]); the triggers (hold, click, toggle, double tap, long press) need
//! nothing else. The aim button is one button with two actions: a click toggles `aiming` (the
//! record's field is the toggled state, on the release of a short press) and holding it is
//! [`Controls::focusing`], which the window's view alone hears.
//!
//! The stance, the lean, the free look and the pace are actions whose buttons and axes the
//! record turns into the fields the simulation knows ([`InputRecord`]): crouch and prone name
//! the stance when they change, the stance buttons and axis give one notch a tick, the lean
//! buttons and axis lean on, the pace axis (the wheel by default) gives one step of the pace
//! ladder a tick, and while free look is held the look turns the head instead of the body. A
//! press of jump while crouch or prone is on stands the character up instead of jumping: the record
//! names the stance standing, the press is no jump, a toggled crouch or prone is turned off,
//! and Space held on stays without a jump until it is let go.
//!
//! Driving is a mode of its own (`docs/design/controls.md`, *Driving*): while the character
//! the window plays sits in a seat, a driver's or not, the window says so
//! ([`Controls::set_seated`]) and the seat buttons of the driving mode's layer (`seat_next`,
//! `seat_previous`) go into the record and are sent with it, off or on; in a driver's seat
//! the window says so too ([`Controls::set_driving`]) and the three actions of the layer
//! (`throttle`, `steer`, `brake`: the walking keys there) go with every record, zeros
//! included: W the engine, S the brake and the reverse together. Nothing of them is sent on
//! foot. The view turns with the seat: the mouse turns the head apart from the body, as far
//! round as it likes, and the body's facing follows the seat ([`Controls::face`] each frame).
//!
//! How much of the look is taken is the camera's to say ([`Controls::set_look`],
//! `docs/design/camera.md`, *Look*): a player camera takes it all; a camera the world places
//! (`fixed`, `follow`, `top_down`) takes none unless its block opts it in, and then the mouse
//! and the stick's look axes turn nothing at all, the head included.

use gamecraft_engine::Session;
use gamecraft_engine::controls::{
    ACTIONS, ActionMap, Input, Kind, Output, Resolver, Rule, RuleState, Seen, action_of,
};
use gamecraft_math::wrap_deg;
use gamecraft_world::{CameraLook, Entity, EntityId};
use serde_json::{Value, json};
use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

pub use gamecraft_engine::controls::{LOOK_DEG_PER_PIXEL, MAX_LOOK_PIXELS, PITCH_LIMIT_DEG};

/// The actions the record holds in fields of its own (`forward` is `move_forward`, the look
/// turns `yaw_deg` and `pitch_deg`, or the head's while `free_look` is on; the stance's, the
/// lean's and the pace's buttons and axes are turned into the simulation's fields; the
/// driving mode's three are the vehicle's shares while the character drives); every other
/// action that feeds `sim.input` is in [`InputRecord::extra`].
const OWN_FIELDS: [&str; 25] = [
    "move_forward",
    "move_right",
    "look_x",
    "look_y",
    "run",
    "jump",
    "interact",
    "fire",
    "aim",
    "crouch",
    "prone",
    "stance_cycle",
    "stance_up",
    "stance_down",
    "stance_adjust",
    "pace_adjust",
    "lean_left",
    "lean_right",
    "lean_adjust",
    "free_look",
    "zero_up",
    "zero_down",
    "throttle",
    "steer",
    "brake",
];

/// What a driver asks of a car with a drivetrain (`docs/design/vehicle-dynamics.md`, *Step
/// 3*): two pedals and three buttons. They go into a record only while the character drives,
/// as the three above do, off or on, each a button's level or an axis's value.
const DRIVING_FIELDS: [&str; 5] = ["handbrake", "clutch", "gear_up", "gear_down", "diff_lock"];

/// Changing seats inside a vehicle (`docs/design/physics.md`, *Seats*). They go into a record
/// while the character sits in any seat, a driver's or not: R is the next free seat, T the one
/// before, in the driving mode's layer.
const SEAT_FIELDS: [&str; 2] = ["seat_next", "seat_previous"];

/// The window's actions the window reads as a level from frame to frame, so their turning on
/// is nothing that fires: `focus` ([`Controls::focusing`]).
const LEVELS: [&str; 1] = ["focus"];

/// What a press of the map asks of the weapons a character carries, as the `weapon` of
/// `sim.input` says it ([`InputRecord::weapon`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WeaponAsk {
    /// The next slot, around to the first (`weapon_switch`).
    Next,
    /// The previous slot, around to the last (`weapon_previous`).
    Previous,
    /// The slot at the index (`weapon_slot_1` to `weapon_slot_8`: 0 the first).
    Slot(u8),
}

impl WeaponAsk {
    /// The ask the engine action `id` makes (`weapon_switch`, `weapon_previous`,
    /// `weapon_slot_n`); `None` for any other action.
    pub fn of(id: &str) -> Option<WeaponAsk> {
        Some(match id {
            "weapon_switch" => WeaponAsk::Next,
            "weapon_previous" => WeaponAsk::Previous,
            other => WeaponAsk::Slot(
                other
                    .strip_prefix("weapon_slot_")?
                    .parse::<u8>()
                    .ok()
                    .filter(|n| (1..=8).contains(n))?
                    - 1,
            ),
        })
    }

    /// The engine action that makes this ask.
    pub fn action(&self) -> &'static str {
        match self {
            WeaponAsk::Next => "weapon_switch",
            WeaponAsk::Previous => "weapon_previous",
            WeaponAsk::Slot(0) => "weapon_slot_1",
            WeaponAsk::Slot(1) => "weapon_slot_2",
            WeaponAsk::Slot(2) => "weapon_slot_3",
            WeaponAsk::Slot(3) => "weapon_slot_4",
            WeaponAsk::Slot(4) => "weapon_slot_5",
            WeaponAsk::Slot(5) => "weapon_slot_6",
            WeaponAsk::Slot(6) => "weapon_slot_7",
            WeaponAsk::Slot(_) => "weapon_slot_8",
        }
    }

    /// The `weapon` of `sim.input`: `"next"`, `"previous"` or the slot's index.
    pub fn to_value(&self) -> Value {
        match self {
            WeaponAsk::Next => json!("next"),
            WeaponAsk::Previous => json!("previous"),
            WeaponAsk::Slot(index) => json!(index),
        }
    }
}

/// Where a character carries the weapons a press asks for, from what it has
/// ([`WeaponCarry::of`]): the one place that says which fields of `sim.input` it understands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WeaponCarry {
    /// A `weapons` component: `weapon` is its switch, `"next"`, `"previous"` or a slot's
    /// index, 0 to 7 ([`WeaponAsk::to_value`]).
    Weapons,
    /// A `character` whose `container` has weapon slots (`gamecraft_sim::is_kit`, a slot
    /// with a `weapon_key`): `weapon_slot` is a slot's key, 1 to 8, and `weapon_switch` and
    /// `weapon_previous` are its next and its previous. It refuses `weapon`.
    Slots,
    /// Neither: nothing of a weapon is sent, and nothing is an error.
    None,
}

impl WeaponCarry {
    /// From what `entity` has: the slots of its container before a `weapons` component when
    /// it has both (the items it carries, `docs/design/inventory.md`, *Weapons*).
    pub fn of(entity: &Entity) -> WeaponCarry {
        if gamecraft_sim::is_kit(entity) {
            WeaponCarry::Slots
        } else if entity.weapons().is_some() {
            WeaponCarry::Weapons
        } else {
            WeaponCarry::None
        }
    }
}

/// The weapon actions in the order a press of two of them in one tick is taken: a slot's
/// press wins over the next, and that over the previous.
const WEAPON_ACTIONS: [&str; 10] = [
    "weapon_slot_1",
    "weapon_slot_2",
    "weapon_slot_3",
    "weapon_slot_4",
    "weapon_slot_5",
    "weapon_slot_6",
    "weapon_slot_7",
    "weapon_slot_8",
    "weapon_switch",
    "weapon_previous",
];

/// How far the head looks up or down, degrees, as the simulation allows it.
pub use gamecraft_sim::MAX_PITCH_DEG as HEAD_PITCH_LIMIT_DEG;
/// How far the head turns apart from the body, degrees, as the simulation allows it standing
/// or crouched.
pub use gamecraft_sim::stance::HEAD_YAW_LIMIT_DEG;
/// Most stance steps that wait for their tick: more asked for at once are dropped.
pub const MAX_STANCE_STEPS: i32 = 16;
/// Most pace steps that wait for their tick: more asked for at once are dropped. The ladder
/// has four steps, so three at most change anything from wherever the pace is.
pub const MAX_PACE_STEPS: i32 = 4;

/// The buttons of the stance as they are on (or were tapped) now, and jump with them: a
/// press of jump is told from the tick before by them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct StanceLevels {
    crouch: bool,
    prone: bool,
    up: bool,
    down: bool,
    jump: bool,
}

impl StanceLevels {
    /// The stance they name: prone while it is held, else crouch, else standing.
    const fn stance(self) -> &'static str {
        if self.prone {
            "prone"
        } else if self.crouch {
            "crouch"
        } else {
            "stand"
        }
    }
}

/// A key of the default map, named by what it does there: [`Key::input`] is the physical key.
/// The window feeds every key as an [`Input`] ([`Game::input`]); these are for a test or a
/// script that presses the usual keys by name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// W: walk forward.
    Forward,
    /// S: walk back.
    Back,
    /// A: strafe left.
    Left,
    /// D: strafe right.
    Right,
    /// Shift: run.
    Run,
    /// Space: jump.
    Jump,
    /// E: interact.
    Interact,
    /// F1: first or third person.
    ToggleView,
    /// F6: restart the simulation.
    Restart,
    /// F5: save the running game.
    QuickSave,
    /// F9: load the quick save.
    QuickLoad,
    /// P: pause.
    Pause,
    /// Esc: release the pointer.
    Release,
    /// Ctrl+M: mute or unmute the sound (hold a Control key with it; the plain M is the
    /// map's).
    Mute,
    /// B: raise the held item's view of its own (binoculars, a compass), or lower it.
    RaiseHeld,
    /// M: open or close the map screen.
    Map,
    /// Tab: the map's next tool.
    MapTool,
    /// Delete: the map's last line or marker erased.
    MapErase,
}

impl Key {
    /// The physical key, as the controls name it.
    pub const fn input(self) -> Input {
        match self {
            Key::Forward => Input::KeyW,
            Key::Back => Input::KeyS,
            Key::Left => Input::KeyA,
            Key::Right => Input::KeyD,
            Key::Run => Input::ShiftLeft,
            Key::Jump => Input::Space,
            Key::Interact => Input::KeyE,
            Key::ToggleView => Input::F1,
            Key::Restart => Input::F6,
            Key::QuickSave => Input::F5,
            Key::QuickLoad => Input::F9,
            Key::Pause => Input::KeyP,
            Key::Release => Input::Escape,
            Key::Mute => Input::KeyM,
            Key::RaiseHeld => Input::KeyB,
            Key::Map => Input::KeyM,
            Key::MapTool => Input::Tab,
            Key::MapErase => Input::Delete,
        }
    }
}

/// What a window action asks of the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Switch between first and third person.
    ToggleView,
    /// Stop and start the simulation again.
    Restart,
    /// Save the running game.
    QuickSave,
    /// Load the quick save.
    QuickLoad,
    /// Pause or resume the simulation.
    Pause,
    /// Release the pointer lock.
    Release,
    /// Mute or unmute the sound.
    Mute,
    /// B (the pad's north button): raise the held item's view of its own (binoculars, a
    /// compass), or lower it. The window reads whether it is on from frame to frame
    /// ([`Controls::held`]); this is its press.
    RaiseHeld,
    /// M (the pad's east button): open the map screen, or close it (`game/map.rs`).
    Map,
    /// Tab: the map's next tool.
    MapTool,
    /// Delete: the map's last line or marker erased.
    MapErase,
    /// Unbound by default: feel the magazine's weight, the HUD shows the ammunition for a few seconds
    /// (`hud.check`).
    CheckMagazine,
    /// Open or close the inventory screen (`game/inventory.rs`).
    Inventory,
    /// On the inventory screen: take the item under the pointer.
    InventoryTake,
    /// On the inventory screen: take everything of the other pane.
    InventoryTakeAll,
    /// On the inventory screen: drop the item under the pointer.
    InventoryDrop,
    /// On the inventory screen: unfold the container under the pointer, or fold it again.
    InventoryFold,
    /// On the inventory screen: split the stack under the pointer (its count entry, or the
    /// split when the entry is open).
    InventorySplit,
}

impl Action {
    /// The window action of an action's id (`pause`); `None` for any other action.
    pub fn of(id: &str) -> Option<Action> {
        Some(match id {
            "toggle_view" => Action::ToggleView,
            "restart" => Action::Restart,
            "quick_save" => Action::QuickSave,
            "quick_load" => Action::QuickLoad,
            "pause" => Action::Pause,
            "release" => Action::Release,
            "mute" => Action::Mute,
            "raise_held" => Action::RaiseHeld,
            "map" => Action::Map,
            "map_tool" => Action::MapTool,
            "map_erase" => Action::MapErase,
            "check_magazine" => Action::CheckMagazine,
            "inventory" => Action::Inventory,
            "inventory_take" => Action::InventoryTake,
            "inventory_take_all" => Action::InventoryTakeAll,
            "inventory_drop" => Action::InventoryDrop,
            "inventory_fold" => Action::InventoryFold,
            "inventory_split" => Action::InventorySplit,
            _ => return None,
        })
    }
}

/// What a character is asked to do: the fields of `sim.input`.
#[derive(Clone, Debug, PartialEq)]
pub struct InputRecord {
    /// -1 (back) to 1 (forward).
    pub forward: f64,
    /// -1 (left) to 1 (right).
    pub right: f64,
    /// The facing, degrees counter-clockwise from north seen from above.
    pub yaw_deg: f64,
    /// Run instead of walk.
    pub run: bool,
    /// Jump whenever on the ground.
    pub jump: bool,
    /// Interact once when it turns true.
    pub interact: bool,
    /// The aim's tilt, degrees up from level (the camera's pitch), for a launcher.
    pub pitch_deg: f64,
    /// Fire the launcher while held.
    pub fire: bool,
    /// Aim down the sights while held.
    pub aiming: bool,
    /// The stance the body goes to (`sim.input`'s `stance`: `stand`, `crouch` or `prone`), when
    /// crouch or prone was pressed or let go since the tick before; `None` otherwise: the stance
    /// asked for before stands, and a step ([`InputRecord::stance_adjust`]) moves it.
    pub stance: Option<&'static str>,
    /// One stance notch higher (1) or lower (-1) in this tick, as the stance buttons and the
    /// stance axis asked; 0 for none. One notch a tick, however many were asked: the rest
    /// follow in the ticks after.
    pub stance_adjust: i8,
    /// Leaning on from the set lean, -1 to the left, 1 to the right (the lean buttons and the
    /// lean axis); 0, and the lean returns to the one set.
    pub lean_adjust: i8,
    /// One step of the pace ladder faster (1) or slower (-1) in this tick, as the pace axis
    /// (the wheel by default) asked; 0 for none. One step a tick, however many were asked.
    pub pace_adjust: i8,
    /// Free look: where the head turns apart from the body while `free_look` is held,
    /// counter-clockwise from the body's facing; 0 when it is not held.
    pub head_yaw_deg: f64,
    /// Free look: where the head looks, up from level, while `free_look` is held; 0 otherwise.
    pub head_pitch_deg: f64,
    /// The other actions of the map that feed `sim.input` (`reload`, `fire_mode`,
    /// `hold_breath`, `flashlight`, ...) that are no field of the record's own, by name: a
    /// button is true or false, an axis its value. They are stored only when the engine's
    /// `sim.input` lists the field ([`InputRecord::send`]): until it does, the engine does
    /// not know them.
    pub extra: BTreeMap<&'static str, Value>,
    /// One zero setting further (1) or nearer (-1) in this tick, as `zero_up` and `zero_down`
    /// are on ([`Controls::record`]); 0 for none. The simulation moves the launcher's zero
    /// one setting a tick while it is set.
    pub zero_adjust: i8,
    /// The character sits in a driver's seat ([`Controls::driving`]): the three below go with
    /// every record, zeros included, for `sim.input` holds what it was given; on foot none of
    /// them is sent, and the simulation let go of them when the character got out.
    pub driving: bool,
    /// What the driver asks of the engine: -1 (reverse) to 1 (full force); 0 on foot.
    pub throttle: f64,
    /// What the driver asks of the steering wheels: -1 (right) to 1 (left); 0 on foot.
    pub steer: f64,
    /// What the driver asks of the brakes: 0 (off) to 1 (full force); 0 on foot.
    pub brake: f64,
    /// The actions a pack declares that are on now, by name with their value: a button that is
    /// on is `true`, a held axis its value, a relative axis its change since the last tick;
    /// one that is off is absent ([`Controls::record`]). The whole set is sent as `sim.input`'s
    /// `actions` and replaces the one before: `{}` turns them all off.
    pub actions: BTreeMap<String, Value>,
    /// The switch of the weapon in the character's hands a press asked for since the last
    /// tick ([`WeaponAsk`]), as `sim.input`'s `weapon`: the next, the previous or a slot's
    /// index. One a tick, a slot's press first; `None` without a press. The simulation spends
    /// the ask on its tick.
    pub weapon: Option<WeaponAsk>,
}

impl InputRecord {
    /// The parameters of `sim.input` for `entity`: the record's own fields. The extra
    /// actions go with them only when the engine lists the field
    /// ([`InputRecord::params_for`], [`InputRecord::send`]).
    pub fn params(&self, entity: EntityId) -> Value {
        let mut params = json!({
            "entity": entity.0,
            "forward": self.forward,
            "right": self.right,
            "yaw_deg": self.yaw_deg,
            "run": self.run,
            "jump": self.jump,
            "interact": self.interact,
            "pitch_deg": self.pitch_deg,
            "fire": self.fire,
            "aiming": self.aiming,
        });
        if self.driving
            && let Some(object) = params.as_object_mut()
        {
            object.insert("throttle".into(), json!(self.throttle));
            object.insert("steer".into(), json!(self.steer));
            object.insert("brake".into(), json!(self.brake));
        }
        params
    }

    /// The parameters of `sim.input` for a character with a `weapons` component
    /// ([`Self::params_for_carry`], [`WeaponCarry::Weapons`]).
    pub fn params_for(&self, entity: EntityId, listed: impl Fn(&str) -> bool) -> Value {
        self.params_for_carry(entity, listed, WeaponCarry::Weapons)
    }

    /// The parameters of `sim.input` for `entity` with what the engine's spec lists and no
    /// other: the stance, the lean and the free look (the fields the record's own that not
    /// every engine knows), then the extra actions, then the weapon press in the fields the
    /// character has ([`WeaponCarry`]): `weapon` for a `weapons` component, `weapon_slot` (the
    /// key, 1 to 8), `weapon_switch` or `weapon_previous` for a character whose container has
    /// weapon slots, nothing for a character with neither.
    pub fn params_for_carry(
        &self,
        entity: EntityId,
        listed: impl Fn(&str) -> bool,
        carry: WeaponCarry,
    ) -> Value {
        let mut params = self.params(entity);
        if let Some(object) = params.as_object_mut() {
            let mut gated: Vec<(&str, Value)> = vec![
                ("stance_adjust", json!(self.stance_adjust)),
                ("pace_adjust", json!(self.pace_adjust)),
                ("lean_adjust", json!(self.lean_adjust)),
                ("head_yaw_deg", json!(self.head_yaw_deg)),
                ("head_pitch_deg", json!(self.head_pitch_deg)),
                ("zero_adjust", json!(self.zero_adjust)),
            ];
            if let Some(stance) = self.stance {
                gated.push(("stance", json!(stance)));
            }
            for (name, value) in gated {
                if listed(name) {
                    object.insert(name.to_string(), value);
                }
            }
            // The pack's actions: the whole set, also empty, as the simulation replaces the
            // one before with it.
            if listed("actions") {
                object.insert("actions".into(), json!(self.actions));
            }
            for (name, value) in &self.extra {
                if listed(name) {
                    object.insert((*name).to_string(), value.clone());
                }
            }
            if let Some(ask) = self.weapon {
                let mut field = |name: &'static str, value: Value| {
                    if listed(name) {
                        object.insert(name.into(), value);
                    }
                };
                match (carry, ask) {
                    (WeaponCarry::Weapons, _) => field("weapon", ask.to_value()),
                    (WeaponCarry::Slots, WeaponAsk::Slot(index)) => {
                        // The slot's key, 1 to 8; `weapon`'s index is 0 to 7.
                        field("weapon_slot", json!(index.saturating_add(1)));
                    }
                    (WeaponCarry::Slots, WeaponAsk::Next) => {
                        field("weapon_switch", Value::Bool(true));
                    }
                    (WeaponCarry::Slots, WeaponAsk::Previous) => {
                        field("weapon_previous", Value::Bool(true));
                    }
                    (WeaponCarry::None, _) => {}
                }
            }
        }
        params
    }

    /// The extra actions (those of `sim.input` that are no field of the record's own) with
    /// the value `value` gives each: only stored when the engine's `sim.input` lists the field.
    fn extras(value: impl Fn(&'static str, Kind) -> Value) -> BTreeMap<&'static str, Value> {
        ACTIONS
            .iter()
            .filter(|a| {
                a.output == Output::Input
                    && !OWN_FIELDS.contains(&a.id.as_ref())
                    && !DRIVING_FIELDS.contains(&a.id.as_ref())
                    && !SEAT_FIELDS.contains(&a.id.as_ref())
                    && WeaponAsk::of(a.id.as_ref()).is_none()
            })
            .map(|a: &'static gamecraft_engine::controls::Action| {
                (a.id.as_ref(), value(a.id.as_ref(), a.kind))
            })
            .collect()
    }

    /// A character asked to do nothing: standing still, facing `yaw_deg`, looking level, every
    /// button off and every axis at rest, the extra actions too. What the window sends its own
    /// character when the game master's camera is up and the keys fly the camera instead:
    /// `sim.input` holds until replaced, so what was asked before is taken back field by field
    /// ([`InputRecord::params_for`]).
    pub fn still(yaw_deg: f64) -> InputRecord {
        InputRecord {
            forward: 0.0,
            right: 0.0,
            yaw_deg: if yaw_deg.is_finite() {
                wrap_deg(yaw_deg)
            } else {
                0.0
            },
            run: false,
            jump: false,
            interact: false,
            pitch_deg: 0.0,
            fire: false,
            aiming: false,
            stance: None,
            stance_adjust: 0,
            lean_adjust: 0,
            pace_adjust: 0,
            head_yaw_deg: 0.0,
            head_pitch_deg: 0.0,
            extra: Self::extras(|_, kind| match kind {
                Kind::Button => Value::Bool(false),
                Kind::Axis | Kind::Relative => json!(0.0),
            }),
            zero_adjust: 0,
            driving: false,
            throttle: 0.0,
            steer: 0.0,
            brake: 0.0,
            actions: BTreeMap::new(),
            weapon: None,
        }
    }

    /// A character asked to do nothing but drive ([`InputRecord::still`]): standing still at
    /// `yaw_deg`, every button off and every axis at rest, and the vehicle's three at rest
    /// too, which go with it while the character sits in a driver's seat
    /// ([`InputRecord::driving`]).
    pub fn parked(yaw_deg: f64, driving: bool) -> InputRecord {
        let mut still = InputRecord::still(yaw_deg);
        still.driving = driving;
        still
    }

    /// Stores this record for `entity` through the session (`sim.input`), with the actions
    /// its spec lists and no other, and the weapon press in the fields the character has
    /// as the world has it ([`WeaponCarry::of`]).
    pub fn send(&self, session: &mut Session, entity: EntityId) -> Result<Value, String> {
        let spec = session.spec("sim.input");
        let carry = session
            .current_world()
            .entity(entity)
            .map(WeaponCarry::of)
            .unwrap_or(WeaponCarry::None);
        let params = self.params_for_carry(
            entity,
            |name| spec.is_some_and(|s| s.param(name).is_some()),
            carry,
        );
        session.run("sim.input", &params).map_err(|e| e.to_string())
    }
}

/// The controls of a window: device events go in by their [`Input`], the actions come out.
/// The map is the host's (the defaults, a pack's, the user's overrides), read again whenever
/// it moves; the time is the window's, in milliseconds since it started. How much look the
/// controls take is the camera's ([`Controls::set_look`]).
#[derive(Clone, Debug)]
pub struct Controls {
    map: Arc<ActionMap>,
    resolver: Resolver,
    now_ms: f64,
    /// When the event being handled happened, since the last frame ([`Controls::seen`]).
    seen: Seen,
    yaw_deg: f64,
    pitch_deg: f64,
    /// Where the head turns apart from the body while `free_look` is held
    /// ([`InputRecord::head_yaw_deg`], [`InputRecord::head_pitch_deg`]); 0 once it is let go.
    head_yaw_deg: f64,
    head_pitch_deg: f64,
    /// How much of the look the camera in use takes ([`Controls::set_look`]); every look until
    /// the window says otherwise.
    look: CameraLook,
    /// The stance steps asked for and not given yet, beyond the one of the tick they were
    /// asked in (a wheel turned fast): one a tick more ([`InputRecord::stance_adjust`]).
    stance_steps: i32,
    /// The pace steps asked for and not given yet, beyond the one of the tick they were
    /// asked in (a wheel turned fast): one a tick more ([`InputRecord::pace_adjust`]).
    pace_steps: i32,
    /// The stance's buttons as the tick before left them ([`StanceLevels`]): a step is asked
    /// when `stance_up` or `stance_down` goes down, and the stance is named when crouch or
    /// prone changes.
    before: StanceLevels,
    /// The last stance requested, including requests from the cycle.
    requested_stance: gamecraft_sim::stance::Stance,
    /// A pending gesture uses the stance read before it was first sent until its tick.
    cycle_synced: bool,
    /// A press of jump stood the character up (crouch or prone was on): the record says no
    /// jump until the key is let go, so the hold never jumps.
    jump_muted: bool,
    /// The trigger was pressed and let go of before a tick saw it: the next one fires.
    shot_owed: bool,
    /// The character sits in a driver's seat ([`Controls::set_driving`]).
    driving: bool,
    /// The character sits in a seat, a driver's or not ([`Controls::set_seated`]).
    seated: bool,
    /// The window actions that fired and were not taken yet.
    actions: VecDeque<Action>,
    /// The modes' actions that fired and were not taken yet
    /// ([`Controls::take_mode_fired`]).
    mode_fired: VecDeque<String>,
    /// The actions the map's files declare ([`ActionMap::declared`]), by name with their
    /// kind: what [`Controls::record`] reads as `actions`.
    declared: Vec<(String, Kind)>,
    /// The rules that hold in the map ([`ActionMap::rules`], `docs/design/controls.md`, *A
    /// rule: an action that means another*): what [`Controls::ruled`] applies to a record.
    rules: Vec<Rule>,
}

/// Whether the button `action` is on in the record: `None` for no button of the record
/// (its own fields that are buttons, or an extra action that is one).
fn button(record: &InputRecord, action: &str) -> Option<bool> {
    match action {
        "aim" => Some(record.aiming),
        "run" => Some(record.run),
        "jump" => Some(record.jump),
        "interact" => Some(record.interact),
        "fire" => Some(record.fire),
        other => match record.extra.get(other) {
            Some(Value::Bool(on)) => Some(*on),
            _ => None,
        },
    }
}

/// Puts the button `action` of the record on or off ([`button`]); nothing for no button of
/// the record.
fn set_button(record: &mut InputRecord, action: &str, on: bool) {
    match action {
        "aim" => record.aiming = on,
        "run" => record.run = on,
        "jump" => record.jump = on,
        "interact" => record.interact = on,
        "fire" => record.fire = on,
        other => {
            // The name of an extra action is the engine's own, shared by every map.
            let Some(known) = gamecraft_engine::controls::action_of(other)
                .and_then(|a| (a.kind == Kind::Button).then_some(a.id.as_ref()))
            else {
                return;
            };
            if on {
                record.extra.insert(known, Value::Bool(true));
            } else {
                record.extra.remove(known);
            }
        }
    }
}

/// The actions the layers of `map` declare, by name with their kind, in the listing's order.
fn declared_of(map: &ActionMap) -> Vec<(String, Kind)> {
    map.declared()
        .into_iter()
        .map(|a| (a.id.to_string(), a.kind))
        .collect()
}

impl Default for Controls {
    fn default() -> Controls {
        Controls::new(0.0)
    }
}

impl Controls {
    /// No key held, facing `yaw_deg`, looking level, with the engine's default map.
    pub fn new(yaw_deg: f64) -> Controls {
        Controls::with_map(yaw_deg, Arc::new(ActionMap::defaults()))
    }

    /// As [`Controls::new`], with the map of a host (what its layers say).
    pub fn with_map(yaw_deg: f64, map: Arc<ActionMap>) -> Controls {
        let declared = declared_of(&map);
        let rules = map.rules();
        Controls {
            resolver: Resolver::new(&map),
            map,
            now_ms: 0.0,
            seen: Seen::default(),
            yaw_deg: if yaw_deg.is_finite() {
                wrap_deg(yaw_deg)
            } else {
                0.0
            },
            pitch_deg: 0.0,
            head_yaw_deg: 0.0,
            head_pitch_deg: 0.0,
            look: CameraLook::Free,
            stance_steps: 0,
            pace_steps: 0,
            before: StanceLevels::default(),
            requested_stance: gamecraft_sim::stance::Stance::Stand,
            cycle_synced: false,
            jump_muted: false,
            shot_owed: false,
            driving: false,
            seated: false,
            actions: VecDeque::new(),
            mode_fired: VecDeque::new(),
            declared,
            rules,
        }
    }

    /// The revision of the map held: it differs from the host's when that moved
    /// ([`Controls::set_map`]).
    pub fn revision(&self) -> u64 {
        self.map.revision()
    }

    /// Holds `map` from now on: a key held stays held, and nothing fires.
    /// The controls' map: the actions, their bindings and their rules.
    pub fn map(&self) -> &ActionMap {
        &self.map
    }

    pub fn set_map(&mut self, map: Arc<ActionMap>) {
        self.resolver.rebind(map.as_ref());
        self.declared = declared_of(&map);
        self.rules = map.rules();
        self.cycle_synced = false;
        self.map = map;
    }

    /// Whether the character the window plays sits in a driver's seat: the window says so
    /// each time it changes, with the seat's facing, and installs the driving mode's layer in
    /// the host's map beside it (`gamecraft_engine::controls::install_driving`). Getting out,
    /// the head looks forward again and the body keeps the facing it had in the seat.
    pub fn set_driving(&mut self, driving: bool, seat_yaw_deg: f64) {
        if driving == self.driving {
            return;
        }
        self.driving = driving;
        self.head_yaw_deg = 0.0;
        self.head_pitch_deg = 0.0;
        if driving {
            self.face(seat_yaw_deg);
        }
    }

    /// Whether the character sits in a driver's seat ([`Controls::set_driving`]).
    pub fn driving(&self) -> bool {
        self.driving
    }

    /// Whether the character sits in a seat, a driver's or not: the window says so each time
    /// it changes, and from then on the seat buttons go with every record, off or on, so that
    /// a passenger changes seats too.
    pub fn set_seated(&mut self, seated: bool) {
        self.seated = seated;
    }

    /// Whether the character sits in a seat ([`Controls::set_seated`]).
    pub fn seated(&self) -> bool {
        self.seated
    }

    /// How much of the look the camera in use takes, from now on
    /// (`docs/design/camera.md`, *Look*): the window says it each time the camera may have
    /// moved. `CameraLook::None` turns nothing: the mouse and the stick's look axes reach no
    /// view, no body, no head and no aim, and a head that free look had turned looks forward
    /// again; `CameraLook::Yaw` takes the heading only; `CameraLook::Free` is every look.
    pub fn set_look(&mut self, look: CameraLook) {
        if look == self.look {
            return;
        }
        self.look = look;
        if look == CameraLook::None {
            self.head_yaw_deg = 0.0;
            self.head_pitch_deg = 0.0;
        }
    }

    /// How much of the look the controls take ([`Controls::set_look`]).
    pub fn look_taken(&self) -> CameraLook {
        self.look
    }

    /// The events that come next happened at `seen`, counted from the last frame
    /// ([`Controls::advance_ms`]); it stands until the next frame or the next call. Without
    /// one they count as made at that frame.
    pub fn happened(&mut self, seen: Seen) {
        self.seen = Seen::between(seen.from_ms, seen.to_ms);
    }

    /// When the event being handled happened, since the last frame ([`Controls::happened`]).
    pub fn seen(&self) -> Seen {
        self.seen
    }

    /// `ms` milliseconds passed: the holds and the long presses that are due turn on, and
    /// the window actions that fired are queued ([`Controls::take_actions`]).
    pub fn advance_ms(&mut self, ms: f64) {
        if ms.is_finite() && ms > 0.0 {
            self.now_ms += ms;
        }
        self.seen = Seen::default();
        self.resolver.advance(self.now_ms);
        // Pressed and let go of between two frames, which a slow frame makes of any click: the
        // next tick fires it all the same.
        self.shot_owed = self.resolver.pressed_since_tick("fire") && !self.resolver.level("fire");
        self.collect();
    }

    /// A button went down or up: a key, a mouse button or a pad button. The actions that
    /// fired are taken by [`Controls::take_actions`].
    pub fn input(&mut self, input: Input, pressed: bool) {
        let seen = self.seen_on_clock();
        self.resolver.button_seen(input, pressed, seen);
        self.collect();
    }

    /// When the event being handled happened, on the controls' own clock.
    fn seen_on_clock(&self) -> Seen {
        Seen::between(
            self.now_ms + self.seen.from_ms,
            self.now_ms + self.seen.to_ms,
        )
    }

    /// One notch of the wheel, up or down: a step of the pace by default (faster up, slower
    /// down); with Ctrl held it adjusts the stance where something binds that, and a pack or
    /// the user may bind either to something else.
    pub fn wheel(&mut self, up: bool) {
        let input = if up { Input::WheelUp } else { Input::WheelDown };
        let seen = self.seen_on_clock();
        self.resolver.button_seen(input, true, seen);
        self.resolver.button_seen(input, false, seen);
        self.collect();
    }

    /// A pad stick's deflection, -1 to 1 (its dead zone taken out; at rest 0).
    pub fn stick(&mut self, input: Input, value: f64) {
        self.resolver.stick(input, value, self.now_ms);
    }

    /// A key of the default map went down or up; returns the first window action that fired
    /// (the rest stay queued for [`Controls::take_actions`]).
    pub fn key(&mut self, key: Key, pressed: bool) -> Option<Action> {
        self.input(key.input(), pressed);
        self.take_actions().into_iter().next()
    }

    /// The mouse moved by `dx`, `dy` pixels (right and down positive): right turns right
    /// (clockwise seen from above), up looks up, as far as the `look_x` and `look_y` bindings
    /// count it. The pitch stays within 85 degrees, and one event turns at most
    /// [`MAX_LOOK_PIXELS`]' worth.
    pub fn look(&mut self, dx: f64, dy: f64) {
        let clean = |v: f64| {
            if v.is_finite() {
                v.clamp(-MAX_LOOK_PIXELS, MAX_LOOK_PIXELS)
            } else {
                0.0
            }
        };
        self.resolver.motion(Input::MouseX, clean(dx));
        self.resolver.motion(Input::MouseY, clean(dy));
        self.turn_view();
    }

    /// A pad's right stick turned the view by `dyaw_deg` (counter-clockwise positive) and
    /// tilted it by `dpitch_deg` (up positive), as the look bindings count it.
    pub fn pad_look(&mut self, dyaw_deg: f64, dpitch_deg: f64) {
        if dyaw_deg.is_finite() {
            self.resolver
                .motion(Input::PadRightStickX, -dyaw_deg / LOOK_DEG_PER_PIXEL);
        }
        if dpitch_deg.is_finite() {
            self.resolver
                .motion(Input::PadRightStickY, -dpitch_deg / LOOK_DEG_PER_PIXEL);
        }
        self.turn_view();
    }

    /// Applies what the look actions gathered since the last call, as far as the camera takes
    /// it ([`Controls::set_look`]): what it does not take is let go of here, so it reaches no
    /// view, no body, no head and no aim.
    fn turn_view(&mut self) {
        let dx = self.resolver.take_relative("look_x");
        let dy = self.resolver.take_relative("look_y");
        let (dx, dy) = match self.look {
            CameraLook::None => return,
            CameraLook::Yaw => (dx, 0.0),
            CameraLook::Free => (dx, dy),
        };
        if self.resolver.level("free_look") {
            // The head turns apart from the body; the muzzle and the feet stay where they were.
            self.head_yaw_deg = (self.head_yaw_deg - dx * LOOK_DEG_PER_PIXEL)
                .clamp(-HEAD_YAW_LIMIT_DEG, HEAD_YAW_LIMIT_DEG);
            self.head_pitch_deg = (self.head_pitch_deg - dy * LOOK_DEG_PER_PIXEL)
                .clamp(-HEAD_PITCH_LIMIT_DEG, HEAD_PITCH_LIMIT_DEG);
        } else if self.driving {
            // In a driver's seat the body faces where the seat does (the window keeps it so);
            // the head turns apart from it as far round as it likes, and the tilt is the aim's.
            self.head_yaw_deg = wrap_deg(self.head_yaw_deg - dx * LOOK_DEG_PER_PIXEL);
            self.pitch_deg =
                (self.pitch_deg - dy * LOOK_DEG_PER_PIXEL).clamp(-PITCH_LIMIT_DEG, PITCH_LIMIT_DEG);
        } else {
            self.yaw_deg = wrap_deg(self.yaw_deg - dx * LOOK_DEG_PER_PIXEL);
            self.pitch_deg =
                (self.pitch_deg - dy * LOOK_DEG_PER_PIXEL).clamp(-PITCH_LIMIT_DEG, PITCH_LIMIT_DEG);
        }
    }

    /// The aim button (the right mouse button by default) went down or up: as the map binds
    /// it, through the resolver like every button.
    pub fn set_aim(&mut self, held: bool) {
        self.input(Input::MouseRight, held);
    }

    /// The stance's buttons as they are now.
    fn stance_levels(&self) -> StanceLevels {
        StanceLevels {
            crouch: self.resolver.level("crouch"),
            prone: self.resolver.level("prone"),
            up: self.resolver.level("stance_up"),
            down: self.resolver.level("stance_down"),
            jump: self.resolver.level("jump"),
        }
    }

    /// Whether jump was pressed since the tick before while crouch or prone is on: the
    /// character stands up instead of jumping.
    fn stands_up(&self, now: StanceLevels) -> bool {
        now.jump
            && !self.before.jump
            && (now.stance() != "stand"
                || (!self.map.live_bindings("stance_cycle").is_empty()
                    && self.requested_stance != gamecraft_sim::stance::Stance::Stand))
    }

    /// Keep the cycle in step with the simulation's requested stance, including agent input.
    pub fn sync_stance(&mut self, stance: gamecraft_sim::stance::Stance) {
        let pending = self.resolver.pressed_since_tick("stance_cycle")
            || self.resolver.pressed_since_tick("$stance_cycle_hold");
        if !pending || !self.cycle_synced {
            self.requested_stance = stance;
            self.cycle_synced = pending;
        }
    }

    fn cycle_stance(&self) -> Option<&'static str> {
        use gamecraft_sim::stance::Stance;
        if self.resolver.pressed_since_tick("$stance_cycle_hold") {
            Some(if self.requested_stance == Stance::Prone {
                "stand"
            } else {
                "prone"
            })
        } else if self.resolver.pressed_since_tick("stance_cycle") {
            Some(if self.requested_stance == Stance::Crouch {
                "stand"
            } else {
                "crouch"
            })
        } else {
            None
        }
    }

    /// The stance steps asked for and not given yet, within [`MAX_STANCE_STEPS`]: those still
    /// waiting, a press of `stance_up` or `stance_down` since the tick before, and a whole
    /// notch of the stance axis for each of its units since then.
    fn stance_asked(&self) -> i32 {
        let now = self.stance_levels();
        let mut asked = self.stance_steps.saturating_add(
            i32::from(now.up && !self.before.up) - i32::from(now.down && !self.before.down),
        );
        asked = asked.saturating_add(self.axis_steps("stance_adjust"));
        asked.clamp(-MAX_STANCE_STEPS, MAX_STANCE_STEPS)
    }

    /// A whole step for each unit of the relative axis `action` since the last tick, four at
    /// most either way (more asked for at once are dropped).
    fn axis_steps(&self, action: &str) -> i32 {
        let axis = self.resolver.relative(action);
        if axis.is_finite() {
            (axis.round() as i32).clamp(-4, 4)
        } else {
            0
        }
    }

    /// The pace steps asked for and not given yet, within [`MAX_PACE_STEPS`]: those still
    /// waiting and a whole step of the pace axis for each of its units since the last tick.
    fn pace_asked(&self) -> i32 {
        self.pace_steps
            .saturating_add(self.axis_steps("pace_adjust"))
            .clamp(-MAX_PACE_STEPS, MAX_PACE_STEPS)
    }

    /// The left mouse button went down or up (fire, unless the map says otherwise).
    pub fn set_fire(&mut self, held: bool) {
        self.input(Input::MouseLeft, held);
    }

    /// The pointer was released: the mouse's buttons are let go, the keys stay.
    pub fn release_mouse(&mut self) {
        self.resolver.release_mouse();
    }

    /// Turns the view by `dyaw_deg` (counter-clockwise positive) and tilts it by `dpitch_deg`
    /// (up positive); the pitch stays within 85 degrees.
    pub fn turn(&mut self, dyaw_deg: f64, dpitch_deg: f64) {
        if dyaw_deg.is_finite() {
            self.yaw_deg = wrap_deg(self.yaw_deg + dyaw_deg);
        }
        if dpitch_deg.is_finite() {
            self.pitch_deg = (self.pitch_deg + dpitch_deg).clamp(-PITCH_LIMIT_DEG, PITCH_LIMIT_DEG);
        }
    }

    /// Faces `yaw_deg` (a restart puts the character back as it stood).
    pub fn face(&mut self, yaw_deg: f64) {
        if yaw_deg.is_finite() {
            self.yaw_deg = wrap_deg(yaw_deg);
        }
    }

    /// Faces `yaw_deg` and aims `pitch_deg` up from level, as [`Controls::face`] and within
    /// the pitch's limit: what a mode that took the view over puts back when it is done.
    pub fn face_towards(&mut self, yaw_deg: f64, pitch_deg: f64) {
        self.face(yaw_deg);
        if pitch_deg.is_finite() {
            self.pitch_deg = pitch_deg.clamp(-PITCH_LIMIT_DEG, PITCH_LIMIT_DEG);
        }
    }

    /// The facing of the body, degrees, 0 to 360.
    pub fn yaw_deg(&self) -> f64 {
        self.yaw_deg
    }

    /// The body's tilt of the aim, degrees, up positive.
    pub fn pitch_deg(&self) -> f64 {
        self.pitch_deg
    }

    /// Where the view looks, degrees counter-clockwise from north: the body's facing and,
    /// while free look is held, the head's turn apart from it.
    pub fn view_yaw_deg(&self) -> f64 {
        wrap_deg(self.yaw_deg + self.head_yaw_deg)
    }

    /// Where the view looks, degrees up from level: the aim's tilt and, while free look is
    /// held, the head's.
    pub fn view_pitch_deg(&self) -> f64 {
        (self.pitch_deg + self.head_pitch_deg).clamp(-PITCH_LIMIT_DEG, PITCH_LIMIT_DEG)
    }

    /// Where the head turns apart from the body while free look is held, degrees
    /// counter-clockwise; 0 otherwise.
    pub fn head_yaw_deg(&self) -> f64 {
        self.head_yaw_deg
    }

    /// The window actions that fired since the last take, in order.
    pub fn take_actions(&mut self) -> Vec<Action> {
        self.actions.drain(..).collect()
    }

    /// The other actions of the window that fired since the last take, by id, in order: those
    /// no window action of this file stands for, as the keys of a mode of the window that is
    /// on (the game master's, `gamecraft-gm`). A mode reads them here and acts on them itself.
    pub fn take_mode_fired(&mut self) -> Vec<String> {
        self.mode_fired.drain(..).collect()
    }

    /// The actions the map's files declare that are on now, by name with their value: a
    /// button that is on is `true`, a held axis its value (-1 to 1, at rest 0), a relative
    /// axis its change since the last tick; one that is off (a button let go, an axis at
    /// rest, no change) is absent.
    fn declared_on(&self) -> BTreeMap<String, Value> {
        self.declared
            .iter()
            .filter_map(|(name, kind)| {
                let value = match kind {
                    Kind::Button => Value::Bool(self.resolver.level(name)),
                    Kind::Axis => json!(self.resolver.axis(name)),
                    Kind::Relative => json!(self.resolver.relative(name)),
                };
                let on = match kind {
                    Kind::Button => value.as_bool().unwrap_or(false),
                    Kind::Axis | Kind::Relative => {
                        value.as_f64().is_some_and(|v| v.is_finite() && v != 0.0)
                    }
                };
                on.then(|| (name.clone(), value))
            })
            .collect()
    }

    /// Whether the button action `action` is on now: held, toggled on, or inside its hold
    /// trigger. For an action the window acts on itself from frame to frame (a mode's rise
    /// and descent); `false` for no such button.
    pub fn held(&self, action: &str) -> bool {
        self.resolver.level(action)
    }

    /// Whether `input` is held now: the window said it went down and not yet up
    /// ([`Resolver::is_held`]). What tells a modifier the platform announces
    /// ([`crate::keys::modifiers_changed`]) from one the window already has.
    pub fn is_held(&self, input: Input) -> bool {
        self.resolver.is_held(input)
    }

    /// Whether button `action` was pressed since the last tick, whatever is on now
    /// ([`Resolver::pressed_since_tick`]): a press the simulation spends is sent again for it.
    pub fn pressed_since_tick(&self, action: &str) -> bool {
        self.resolver.pressed_since_tick(action)
    }

    /// Whether the aim button is held past a click: the window's `focus` action, on from the
    /// hold's time until the button is let go (`docs/design/held-weapon.md`, *Focus*). The
    /// view narrows and the weapon steadies; nothing of it reaches the simulation.
    pub fn focusing(&self) -> bool {
        self.resolver.level("focus")
    }

    /// Forgets a click of the trigger that no tick has seen ([`Resolver::forget_press`]): it
    /// was a screen's over the game, or made while the game is paused, and fires nothing
    /// once the game goes on.
    pub fn forget_shot(&mut self) {
        self.resolver.forget_press("fire");
        self.shot_owed = false;
    }

    /// Puts button `action` off when it is latched on by a `click`, a `toggle` or a
    /// `double_tap` binding, whatever its key ([`Resolver::unlatch`]): the next press of
    /// such a binding turns it on again.
    pub fn unlatch(&mut self, action: &str) {
        self.resolver.unlatch(action);
    }

    /// The value of the held axis `action`, -1 to 1, as held now (0 for no such axis): for
    /// an axis the window reads itself from frame to frame (a mode's flight).
    pub fn axis(&self, action: &str) -> f64 {
        self.resolver.axis(action)
    }

    /// Moves the actions the resolver fired into the queues: the window's own
    /// ([`Controls::take_actions`]) and the modes' ([`Controls::take_mode_fired`]). An
    /// action the window reads as a level ([`LEVELS`]) fires nothing here.
    fn collect(&mut self) {
        for id in self.resolver.take_fired() {
            if LEVELS.contains(&id.as_str()) {
                continue;
            }
            if let Some(action) = Action::of(&id) {
                self.actions.push_back(action);
            } else if action_of(&id).is_some_and(|a| a.output == Output::Window) {
                self.mode_fired.push_back(id);
            }
        }
    }

    /// The input record of the actions on now (a tap that ended counts until the tick), the
    /// look, and the relative axes' change since the last tick.
    pub fn record(&self) -> InputRecord {
        let value_of = |id: &'static str, kind: Kind| match kind {
            Kind::Button => Value::Bool(self.resolver.level(id)),
            Kind::Axis => json!(self.resolver.axis(id)),
            Kind::Relative => json!(self.resolver.relative(id)),
        };
        let mut extra = InputRecord::extras(value_of);
        // The driver's handbrake, clutch, gears and lock: only while the character drives,
        // off or on, as the three pedals are.
        if self.driving {
            for id in DRIVING_FIELDS {
                if let Some(kind) = gamecraft_engine::controls::action_of(id).map(|a| a.kind) {
                    extra.insert(id, value_of(id, kind));
                }
            }
        }
        // The seat buttons while the character sits in any seat: off or on, so that the
        // simulation sees the press.
        if self.seated {
            for id in SEAT_FIELDS {
                if let Some(kind) = gamecraft_engine::controls::action_of(id).map(|a| a.kind) {
                    extra.insert(id, value_of(id, kind));
                }
            }
        }
        // The stance: crouch and prone name it when they change from the tick before (prone
        // while both are held). The lean: the axis where it is moved, else the buttons. One
        // stance step and one pace step a tick, from those asked for and those waiting.
        let now = self.stance_levels();
        let stance = now.stance();
        let lean_axis = self.resolver.axis("lean_adjust");
        let lean_adjust = if lean_axis.is_finite() && lean_axis != 0.0 {
            if lean_axis > 0.0 { 1 } else { -1 }
        } else {
            i8::from(self.resolver.level("lean_right") && !self.resolver.level("lean_left"))
                - i8::from(self.resolver.level("lean_left") && !self.resolver.level("lean_right"))
        };
        let asked = self.stance_asked();
        let pace = self.pace_asked();
        let stands_up = self.stands_up(now);
        let mut record = InputRecord {
            forward: self.resolver.axis("move_forward"),
            right: self.resolver.axis("move_right"),
            yaw_deg: self.yaw_deg,
            run: self.resolver.level("run"),
            jump: now.jump && !stands_up && !self.jump_muted,
            interact: self.resolver.level("interact"),
            pitch_deg: self.pitch_deg,
            fire: self.resolver.level("fire") || self.shot_owed,
            aiming: self.resolver.level("aim"),
            stance: if stands_up {
                Some("stand")
            } else {
                self.cycle_stance()
                    .or_else(|| (stance != self.before.stance()).then_some(stance))
            },
            stance_adjust: match asked {
                a if a > 0 => 1,
                a if a < 0 => -1,
                _ => 0,
            },
            pace_adjust: match pace {
                a if a > 0 => 1,
                a if a < 0 => -1,
                _ => 0,
            },
            lean_adjust,
            // The simulation's head keeps to its limits; the view ([`Controls::view_yaw_deg`])
            // turns as far as the mouse did.
            head_yaw_deg: if self.resolver.level("free_look") {
                self.head_yaw_deg
            } else if self.driving {
                self.head_yaw_deg
                    .clamp(-HEAD_YAW_LIMIT_DEG, HEAD_YAW_LIMIT_DEG)
            } else {
                0.0
            },
            head_pitch_deg: if self.resolver.level("free_look") {
                self.head_pitch_deg
            } else {
                0.0
            },
            extra,
            // The zero: one setting a tick while `zero_up` or `zero_down` is on (a press of
            // either is one tick: both at once is nothing).
            zero_adjust: i8::from(self.resolver.level("zero_up"))
                - i8::from(self.resolver.level("zero_down")),
            driving: self.driving,
            throttle: if self.driving {
                self.resolver.axis("throttle")
            } else {
                0.0
            },
            steer: if self.driving {
                self.resolver.axis("steer")
            } else {
                0.0
            },
            brake: if self.driving {
                self.resolver.axis("brake")
            } else {
                0.0
            },
            actions: self.declared_on(),
            weapon: self.weapon_asked(),
        };
        self.ruled(&mut record);
        record
    }

    /// The rules that hold, on a record ([`Rule`], `docs/design/controls.md`, *A rule: an
    /// action that means another*): while the character is in the rule's state and the
    /// rule's button is on, that button goes off and the one it means comes on, as if it
    /// were pressed. A button of the record's own is its field; any other is an extra action.
    fn ruled(&self, record: &mut InputRecord) {
        for rule in &self.rules {
            let in_state = match rule.while_ {
                RuleState::Aiming => record.aiming,
            };
            if in_state && button(record, &rule.action) == Some(true) {
                set_button(record, &rule.action, false);
                if let Some(means) = &rule.means {
                    set_button(record, means, true);
                }
            }
        }
    }

    /// The switch of the weapon in the hands a press asked for since the last tick
    /// ([`InputRecord::weapon`]): the first of [`WEAPON_ACTIONS`] pressed since the tick,
    /// `None` without one.
    pub fn weapon_asked(&self) -> Option<WeaponAsk> {
        WEAPON_ACTIONS
            .iter()
            .find(|id| self.pressed_since_tick(id))
            .and_then(|id| WeaponAsk::of(id))
    }

    /// A tick ran with the current record: the taps have been seen, the relative axes start
    /// over (their change is the next tick's), one of the stance steps asked for is given and
    /// the rest wait, the same for the pace steps, the stance's buttons are those the tick has
    /// left (a tap or a long press that was this tick's is over: what it asked stands), and a
    /// head let go of free look looks forward again. A hold or a long press that is due fires
    /// its window action here too.
    pub fn ticked(&mut self) {
        let now = self.stance_levels();
        let stands_up = self.stands_up(now);
        let stance = if stands_up {
            Some("stand")
        } else {
            self.cycle_stance()
                .or_else(|| (now.stance() != self.before.stance()).then_some(now.stance()))
        };
        if let Some(stance) = stance.and_then(gamecraft_sim::stance::Stance::parse) {
            self.requested_stance = stance;
        }
        if stands_up {
            // The press stood the character up: a toggled crouch or prone is turned off with
            // it (one press crouches again), and the key held on says no jump.
            self.jump_muted = true;
            self.resolver.unlatch("crouch");
            self.resolver.unlatch("prone");
        } else if self.jump_muted && !self.resolver.level("jump") {
            self.jump_muted = false;
        }
        let asked = self.stance_asked();
        self.stance_steps = asked - asked.signum();
        let asked = self.pace_asked();
        self.pace_steps = asked - asked.signum();
        if !self.resolver.level("free_look") && !self.driving {
            self.head_yaw_deg = 0.0;
            self.head_pitch_deg = 0.0;
        }
        self.resolver.ticked();
        self.shot_owed = false;
        self.cycle_synced = false;
        // The stance's buttons as the tick has left them: a tap or a long press that was this
        // tick's is over now, so what it asked stands until the buttons say otherwise (the
        // tick after a long press does not ask the stance the other buttons name).
        self.before = self.stance_levels();
        self.collect();
    }

    /// Lets go of every input (the window lost the focus and will not hear them come up).
    pub fn release_all(&mut self) {
        self.resolver.release_all();
        self.shot_owed = false;
        self.actions.clear();
        self.mode_fired.clear();
    }
}
