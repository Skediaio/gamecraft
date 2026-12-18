//! The inspector: what the game master reads and changes of the selection, as rows of data.
//! A row is a label, a value, the commands that change it with the keys (one for less, one
//! for more, one for acting on it) and, as a control ([`Control`]), what a click, a drag or a
//! typed text sends: the same command the keys send. The mode keeps no rule of its own: every
//! change is a command an agent could send (`entity.set_component`, `ai.set`, `gm.order`,
//! `gm.group`), so the journal holds it and the document's take back takes it back. The
//! world panel ([`crate::world_panel`]) is rows of the same kind. Every word is a key of the
//! language in use (`gm.row.*`, `gm.value.*`), read through the session's texts.

use crate::orders::{references, round_cm};
use gamecraft_project::locale::{Catalog, Translate};
use gamecraft_world::{Alertness, Component, Entity, EntityId, Health, World};
use serde_json::{Value, json};
use std::sync::OnceLock;

/// How much one step changes a character's health.
pub const HEALTH_STEP: f64 = 10.0;
/// The tag of a group's members starts with this (the engine's `gm.group` writes it).
pub const GROUP_TAG_PREFIX: &str = "group:";
/// The tag of the formation a group keeps starts with this.
pub const FORMATION_TAG_PREFIX: &str = "formation:";
/// The tag of the stance a character keeps starts with this.
pub const STANCE_TAG_PREFIX: &str = "stance:";
/// The stances, from the tallest.
pub const STANCES: [&str; 3] = ["stand", "crouch", "prone"];
/// The formations a group keeps, `none` first.
pub const FORMATIONS: [&str; 4] = ["none", "line", "wedge", "column"];
/// The orders the inspector's row gives: the ones without a point.
pub const POINTLESS_ORDERS: [&str; 2] = ["hold", "guard"];

/// The rows' words in English, for the console and the page's corner, which have no session
/// to read the language from.
pub(crate) fn english() -> (&'static Catalog, String) {
    static ENGLISH: OnceLock<Catalog> = OnceLock::new();
    let catalog = ENGLISH.get_or_init(Catalog::engine);
    (catalog, "en".to_string())
}

/// A command a row sends.
#[derive(Clone, Debug, PartialEq)]
pub struct Act {
    /// The command's id.
    pub command: &'static str,
    /// Its parameters.
    pub params: Value,
}

impl Act {
    fn new(command: &'static str, params: Value) -> Option<Act> {
        Some(Act { command, params })
    }
}

/// What a slider, a dial or a field sends for the value it is set to: one command an agent
/// could send.
#[derive(Clone, Debug, PartialEq)]
pub enum Setter {
    /// `environment.set { key: value }` for a number.
    Weather(&'static str),
    /// The health of the entity: `entity.set_component` with `current` set, the rest of the
    /// component as it is.
    Health { id: EntityId, health: Health },
    /// The entity's name: `entity.set { id, name }`. An empty name changes nothing.
    Name(EntityId),
    /// The group of the characters: `gm.group { entity: who, group: name }`; the empty name
    /// takes them out of the one they are of.
    Group(Vec<EntityId>),
}

impl Setter {
    /// The command that sets the number `value` (as the command takes it, to a centimetre's
    /// precision), when it is a change of `now`; `None` for a setter of a text.
    pub fn number(&self, value: f64, now: f64) -> Option<Act> {
        if !value.is_finite() || !now.is_finite() {
            return None;
        }
        let (value, now) = (round_cm(value), round_cm(now));
        if value == now {
            return None;
        }
        match self {
            Setter::Weather(key) => {
                let mut params = serde_json::Map::new();
                params.insert((*key).to_string(), json!(value));
                Act::new("environment.set", Value::Object(params))
            }
            Setter::Health { id, health } => {
                let mut next = health.clone();
                next.current = value.clamp(0.0, health.max);
                component_act(*id, &Component::Health(next))
            }
            Setter::Name(_) | Setter::Group(_) => None,
        }
    }

    /// The command that sets the text `value` (as it is trimmed), when it is a change of
    /// `was`; `None` for a setter of a number.
    pub fn text(&self, value: &str, was: &str) -> Option<Act> {
        let (value, was) = (value.trim(), was.trim());
        if value == was {
            return None;
        }
        match self {
            Setter::Name(id) => (!value.is_empty())
                .then(|| Act::new("entity.set", json!({"id": id.0, "name": value})))
                .flatten(),
            Setter::Group(who) => Act::new(
                "gm.group",
                json!({"entity": references(who), "group": value}),
            ),
            Setter::Weather(_) | Setter::Health { .. } => None,
        }
    }
}

/// How a slider's value is said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Said {
    /// As a clock reads the time of day: `17:30`.
    Clock,
    /// As a share of a hundred: `40 %`.
    Percent,
    /// In metres a second: `3 m/s`.
    Speed,
    /// In degrees: `270°`.
    Degrees,
    /// As a health: `95 of 100`.
    Health,
}

/// A number a slider sets: the time of day, the rain, the wind's speed, a character's health.
#[derive(Clone, Debug, PartialEq)]
pub struct Number {
    /// What it is now.
    pub now: f64,
    /// The least it can be.
    pub lo: f64,
    /// The most it can be.
    pub hi: f64,
    /// How much one press of an arrow moves it; a tenth of that with Shift held.
    pub step: f64,
    /// Whether it walks round at its ends (the time of day) instead of stopping there.
    pub wrap: bool,
    /// How it is said.
    pub said: Said,
    /// What it sends.
    pub setter: Setter,
}

impl Number {
    /// A number with its now kept to its range (a number that is not one is the least).
    pub fn new(
        now: f64,
        lo: f64,
        hi: f64,
        step: f64,
        wrap: bool,
        said: Said,
        setter: Setter,
    ) -> Number {
        let lo = if lo.is_finite() { lo } else { 0.0 };
        let hi = if hi.is_finite() && hi >= lo { hi } else { lo };
        let number = Number {
            now: 0.0,
            lo,
            hi,
            step: if step.is_finite() && step > 0.0 {
                step
            } else {
                1.0
            },
            wrap,
            said,
            setter,
        };
        number.with_now(now)
    }

    /// The same number, `now` kept to its range.
    pub fn with_now(self, now: f64) -> Number {
        Number {
            now: self.kept(now),
            ..self
        }
    }

    /// `value` kept to the range: wrapped round it when it wraps, stopped at its ends
    /// otherwise; a number that is not one is the least.
    pub fn kept(&self, value: f64) -> f64 {
        if !value.is_finite() {
            return self.lo;
        }
        if self.wrap && self.hi > self.lo {
            self.lo + (value - self.lo).rem_euclid(self.hi - self.lo)
        } else {
            value.clamp(self.lo, self.hi)
        }
    }

    /// The value at a share of the way along the track (0 to 1), snapped to a tenth of the
    /// step and to a centimetre's precision: what a drag sets.
    pub fn at_share(&self, share: f32) -> f64 {
        let share = if share.is_finite() {
            share.clamp(0.0, 1.0) as f64
        } else {
            0.0
        };
        let value = self.lo + share * (self.hi - self.lo);
        let fine = self.step / 10.0;
        round_cm(self.kept((value / fine).round() * fine))
    }

    /// Where `value` is on the track, 0 to 1 (0 for a range that is not one).
    pub fn share(&self, value: f64) -> f32 {
        if self.hi <= self.lo || !value.is_finite() {
            return 0.0;
        }
        ((value - self.lo) / (self.hi - self.lo)).clamp(0.0, 1.0) as f32
    }

    /// A step from now: `way` steps (`-1` for less), a tenth of a step each with Shift
    /// (`fine`), kept to the range.
    pub fn stepped(&self, way: isize, fine: bool) -> f64 {
        let by = if fine { self.step / 10.0 } else { self.step };
        self.kept(self.now + f64::from(way as i32) * by)
    }

    /// The command that sets `value` (kept to the range), when it is a change of what it
    /// is now.
    pub fn act(&self, value: f64) -> Option<Act> {
        if !value.is_finite() {
            return None;
        }
        self.setter.number(self.kept(value), self.now)
    }

    /// How `value` is said, in the language `texts` gives.
    pub fn said(&self, value: f64, texts: &dyn Translate) -> String {
        let value = if value.is_finite() { value } else { 0.0 };
        match self.said {
            Said::Clock => crate::world_panel::clock_text(value),
            Said::Percent => texts.text(
                "menu.percent",
                &[("percent", json!((value * 100.0).round()))],
            ),
            Said::Speed => texts.text(
                "gm.value.speed",
                &[("value", json!(format!("{:.0}", value.max(0.0))))],
            ),
            Said::Degrees => texts.text(
                "gm.value.degrees",
                &[("value", json!(format!("{:.0}", value)))],
            ),
            Said::Health => texts.text(
                "gm.value.health",
                &[
                    ("now", json!(format!("{:.0}", value.max(0.0)))),
                    ("max", json!(format!("{:.0}", self.hi.max(0.0)))),
                ],
            ),
        }
    }
}

/// One segment of a segmented control: its word, and what a click on it sends: one command,
/// or one per entity where the command takes one (the side of several characters).
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    /// The segment's word, in the language in use.
    pub word: String,
    /// What a click sends, in order.
    pub acts: Vec<Act>,
}

/// How a row is drawn as a control, and what a click, a drag or a typed text sends.
#[derive(Clone, Debug, PartialEq)]
pub enum Control {
    /// A label and its value; nothing to click.
    Readout,
    /// A number between two bounds, set by a drag to a value or by the arrows a step.
    Slider(Number),
    /// One segment per choice; `lit` the one in use, `None` when none is (the selection
    /// differs, or the value is not among the choices: the row's value says what it is).
    Segmented {
        choices: Vec<Choice>,
        lit: Option<usize>,
    },
    /// A button; a click sends its command.
    Button { act: Act },
    /// A text field; a typed text is sent when the field is left with Enter.
    Field { text: String, setter: Setter },
    /// A dial the pointer turns (`turn`: the degrees clockwise from north, over 0 to 360,
    /// walking round; the arrows step it), with a slider for another number (`speed`) beside it.
    Dial {
        /// Where the arrow points, as a number a step or a drag sets.
        turn: Number,
        /// The slider beside it.
        speed: Box<Number>,
    },
}

impl Control {
    /// The row's text when it is a field (its text as it stands), for a test or a tool.
    pub fn field_text(&self) -> Option<&str> {
        match self {
            Control::Field { text, .. } => Some(text),
            _ => None,
        }
    }
}

/// One row of a panel.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    /// What it is.
    pub label: String,
    /// What it is now.
    pub value: String,
    /// The command for less of it (the key to the left), when it has one.
    pub less: Option<Act>,
    /// The command for more of it (the key to the right).
    pub more: Option<Act>,
    /// The command that acts on it (Enter): a timer starts or stops, a field opens.
    pub act: Option<Act>,
    /// How it is drawn as a control, and what a click, a drag or a typed text sends. `None`:
    /// nothing to click (the keys alone change it).
    pub control: Option<Control>,
}

impl Row {
    /// A row that only says something.
    pub fn says(label: impl Into<String>, value: impl Into<String>) -> Row {
        Row {
            label: label.into(),
            value: value.into(),
            control: Some(Control::Readout),
            ..Row::default()
        }
    }

    /// The row as a line of the panel: `chosen` marks the one the keys act on, and what the
    /// keys do stands behind the value.
    pub fn line(&self, chosen: bool) -> String {
        let mark = if chosen { ">" } else { " " };
        let mut keys = Vec::new();
        if self.less.is_some() || self.more.is_some() {
            keys.push("left/right");
        }
        if self.act.is_some() || matches!(self.control, Some(Control::Field { .. })) {
            keys.push("Enter");
        }
        if keys.is_empty() {
            format!("{mark} {}: {}", self.label, self.value)
        } else {
            format!(
                "{mark} {}: {}  [{}]",
                self.label,
                self.value,
                keys.join(", ")
            )
        }
    }
}

/// The value of the first tag of `entity` that starts with `prefix`.
pub fn tagged<'a>(entity: &'a Entity, prefix: &str) -> Option<&'a str> {
    entity.tags().iter().find_map(|t| t.strip_prefix(prefix))
}

/// What all of `values` say when they agree, `mixed` when they differ, `none` for nothing.
fn shared(values: impl Iterator<Item = String>) -> String {
    let mut out: Option<String> = None;
    for value in values {
        match &out {
            None => out = Some(value),
            Some(first) if *first == value => {}
            Some(_) => return "mixed".into(),
        }
    }
    out.unwrap_or_else(|| "none".into())
}

/// A row with a slider for a number: its value said, the keys' command a step less and a step
/// more, the drag's command when the pointer lets go.
pub(crate) fn number_row(label: String, number: Number, texts: &dyn Translate) -> Row {
    Row {
        label,
        value: number.said(number.now, texts),
        less: number.act(number.stepped(-1, false)),
        more: number.act(number.stepped(1, false)),
        act: None,
        control: Some(Control::Slider(number)),
    }
}

/// A row walked through choices: a segmented control, `lit` the choice in use. The keys send
/// the choice before and the one after, when those have one command (a side given to several
/// characters is one command each: the keys send none, a click on the segment sends all).
pub(crate) fn choice_row(
    label: String,
    value: String,
    choices: Vec<Choice>,
    lit: Option<usize>,
) -> Row {
    let n = choices.len();
    let neighbour = |way: isize| -> Option<Act> {
        let index = match lit {
            Some(at) if n > 0 => (at as isize + way).rem_euclid(n as isize) as usize,
            // Not among the choices (the selection differs): the first is both.
            _ => 0,
        };
        choices
            .get(index)
            .filter(|choice| choice.acts.len() == 1)
            .and_then(|choice| choice.acts.first())
            .cloned()
    };
    Row {
        label,
        value,
        less: neighbour(-1),
        more: neighbour(1),
        act: None,
        control: Some(Control::Segmented { choices, lit }),
    }
}

/// A row that acts: a button, a click and Enter sending its command; a row that only says
/// it when there is none (a timer that cannot run while nothing plays).
pub(crate) fn button_row(label: String, value: String, act: Option<Act>) -> Row {
    let control = match &act {
        Some(act) => Control::Button { act: act.clone() },
        None => Control::Readout,
    };
    Row {
        label,
        value,
        less: None,
        more: None,
        act,
        control: Some(control),
    }
}

/// A row whose text is typed: a field, sending the text when it is left with Enter.
pub(crate) fn field_row(label: String, text: String, setter: Setter) -> Row {
    Row {
        label,
        value: text.clone(),
        less: None,
        more: None,
        act: None,
        control: Some(Control::Field { text, setter }),
    }
}

/// `entity.set_component` putting `component` on the entity `id`.
fn component_act(id: EntityId, component: &Component) -> Option<Act> {
    let value = serde_json::to_value(component).ok()?;
    Act::new(
        "entity.set_component",
        json!({"id": id.0, "component": value}),
    )
}

/// The side of an entity: its behaviour's team, or the `team:` tag, or no side.
fn side_of(entity: &Entity) -> String {
    entity
        .behaviour()
        .map(|b| b.team.clone())
        .filter(|t| !t.is_empty())
        .or_else(|| tagged(entity, "team:").map(str::to_owned))
        .unwrap_or_else(|| "none".into())
}

/// The side row: the behaviour's team of every selected character, one segment per side the
/// world has (and no side), the one they share lit. A character without a behaviour takes
/// its side from a tag and is not changed here.
fn side_row(entities: &[&Entity], teams: &[String], texts: &dyn Translate) -> Row {
    let value = shared(entities.iter().map(|e| side_of(e)));
    let mut all: Vec<&str> = vec!["none"];
    all.extend(
        teams
            .iter()
            .map(String::as_str)
            .filter(|t| !t.is_empty() && *t != "none"),
    );
    let choices = all
        .iter()
        .map(|&team| {
            let acts = entities
                .iter()
                .filter_map(|e| {
                    let mut next = e.behaviour()?.clone();
                    next.team = if team == "none" {
                        String::new()
                    } else {
                        team.to_owned()
                    };
                    component_act(e.id, &Component::Behaviour(next))
                })
                .collect();
            let word = if team == "none" {
                texts.text("gm.side.none", &[])
            } else {
                team.to_owned()
            };
            Choice { word, acts }
        })
        .collect();
    let lit = all.iter().position(|t| *t == value);
    choice_row(texts.text("gm.row.side", &[]), value, choices, lit)
}

/// The health row of one entity: its current and most health, a slider from none to all.
fn health_row(entity: &Entity, texts: &dyn Translate) -> Option<Row> {
    let health = entity.health()?;
    let label = texts.text("gm.row.health", &[]);
    let number = Number::new(
        health.current,
        0.0,
        health.max,
        HEALTH_STEP,
        false,
        Said::Health,
        Setter::Health {
            id: entity.id,
            health: health.clone(),
        },
    );
    Some(number_row(label, number, texts))
}

/// What a character's order is called: a patrol of one point is a move.
pub fn order_word(entity: &Entity) -> String {
    use gamecraft_world::BehaviourMode as Mode;
    let Some(b) = entity.behaviour() else {
        return "none".into();
    };
    let word = match b.mode {
        Mode::Idle => "hold",
        Mode::Guard => "guard",
        Mode::Patrol if b.route.len() == 1 => "move",
        Mode::Patrol => "patrol",
    };
    if b.queue.is_empty() {
        word.into()
    } else {
        format!("{word}, {} waiting", b.queue.len())
    }
}

/// The rows of the inspector for the selected entities `ids` of `world`; `teams` are the
/// sides the world has, in English (the console's and the page corner's text). Nothing
/// selected: no rows.
pub fn rows(world: &World, ids: &[EntityId], teams: &[String]) -> Vec<Row> {
    controls(world, ids, teams, &english())
}

/// The rows of the inspector in the language `texts` gives, each with its control
/// ([`Control`]): the name as a field, the health as a slider, the side, the order, the
/// alertness, the stance and the formation as segmented controls, the group as a field.
/// Nothing selected: no rows.
pub fn controls(
    world: &World,
    ids: &[EntityId],
    teams: &[String],
    texts: &dyn Translate,
) -> Vec<Row> {
    let entities: Vec<&Entity> = ids.iter().filter_map(|&id| world.entity(id)).collect();
    let Some(first) = entities.first() else {
        return Vec::new();
    };
    let mut rows = Vec::new();
    if let [one] = entities.as_slice() {
        rows.push(Row::says(
            texts.text("gm.row.entity", &[]),
            texts.text(
                "gm.value.entity",
                &[("name", json!(one.name)), ("id", json!(one.id.0))],
            ),
        ));
        rows.push(field_row(
            texts.text("gm.row.name", &[]),
            one.name.clone(),
            Setter::Name(one.id),
        ));
        rows.extend(health_row(one, texts));
        if let Some(launcher) = one.launcher() {
            rows.push(Row::says(
                texts.text("gm.row.magazine", &[]),
                texts.text("gm.value.magazine", &[("count", json!(launcher.magazine))]),
            ));
        }
    } else {
        rows.push(Row::says(
            texts.text("gm.row.selected", &[]),
            texts.text(
                "gm.value.selected",
                &[
                    ("count", json!(entities.len())),
                    ("name", json!(first.name)),
                ],
            ),
        ));
    }
    let characters: Vec<&Entity> = entities
        .iter()
        .copied()
        .filter(|e| e.character().is_some())
        .collect();
    if characters.is_empty() {
        return rows;
    }
    let ids: Vec<EntityId> = characters.iter().map(|e| e.id).collect();
    let who = references(&ids);
    rows.push(side_row(&characters, teams, texts));

    // The order: hold and guard; the caption says how many wait behind it.
    let order = shared(characters.iter().map(|e| order_word(e)));
    let word = order.split(", ").next().unwrap_or("");
    let choices = POINTLESS_ORDERS
        .iter()
        .map(|order| Choice {
            word: texts.text(&format!("gm.order_{order}"), &[]),
            acts: vec![Act {
                command: "gm.order",
                params: json!({"entity": who, "order": order}),
            }],
        })
        .collect();
    let lit = POINTLESS_ORDERS.iter().position(|o| *o == word);
    rows.push(choice_row(
        texts.text("gm.row.order", &[]),
        order,
        choices,
        lit,
    ));

    let alertness = shared(characters.iter().map(|e| {
        e.behaviour()
            .map_or(Alertness::Safe, |b| b.alertness)
            .name()
            .to_owned()
    }));
    let choices = Alertness::NAMES
        .iter()
        .map(|state| Choice {
            word: texts.text(&format!("gm.alertness.{state}"), &[]),
            acts: vec![Act {
                command: "ai.set",
                params: json!({"entity": who, "state": state}),
            }],
        })
        .collect();
    let lit = Alertness::NAMES.iter().position(|s| *s == alertness);
    rows.push(choice_row(
        texts.text("gm.row.alertness", &[]),
        alertness,
        choices,
        lit,
    ));

    let stance = shared(
        characters
            .iter()
            .map(|e| tagged(e, STANCE_TAG_PREFIX).unwrap_or("stand").to_owned()),
    );
    let choices = STANCES
        .iter()
        .map(|stance| Choice {
            word: texts.text(&format!("gm.stance.{stance}"), &[]),
            acts: vec![Act {
                command: "gm.group",
                params: json!({"entity": who, "stance": stance}),
            }],
        })
        .collect();
    let lit = STANCES.iter().position(|s| *s == stance);
    rows.push(choice_row(
        texts.text("gm.row.stance", &[]),
        stance,
        choices,
        lit,
    ));

    // The group is a name: the field is empty for none and for a selection that differs.
    let named_of = shared(
        characters
            .iter()
            .map(|e| tagged(e, GROUP_TAG_PREFIX).unwrap_or("none").to_owned()),
    );
    let is_named = !matches!(named_of.as_str(), "none" | "mixed");
    let text = if is_named {
        named_of.clone()
    } else {
        String::new()
    };
    let value = if named_of == "mixed" {
        texts.text("gm.value.mixed", &[])
    } else if text.is_empty() {
        texts.text("gm.value.none", &[])
    } else {
        text.clone()
    };
    let mut group = field_row(
        texts.text("gm.row.group", &[]),
        text,
        Setter::Group(ids.clone()),
    );
    group.value = value;
    rows.push(group);

    let formation = shared(
        characters
            .iter()
            .map(|e| tagged(e, FORMATION_TAG_PREFIX).unwrap_or("none").to_owned()),
    );
    let choices = FORMATIONS
        .iter()
        .map(|formation| Choice {
            word: texts.text(&format!("gm.formation.{formation}"), &[]),
            acts: vec![Act {
                command: "gm.group",
                params: json!({"entity": who, "formation": formation}),
            }],
        })
        .collect();
    let lit = FORMATIONS.iter().position(|f| *f == formation);
    rows.push(choice_row(
        texts.text("gm.row.formation", &[]),
        formation,
        choices,
        lit,
    ));
    rows
}

/// The name of a new group: `group-<n>` with the lowest number that is not `taken`.
pub fn free_group_name(taken: &[String]) -> String {
    (1..=taken.len().saturating_add(1))
        .map(|n| format!("group-{n}"))
        .find(|name| !taken.contains(name))
        .unwrap_or_else(|| "group-1".into())
}

/// The parameters of `gm.group` that make `ids` the group `name` (empty: no group).
pub fn group_params(ids: &[EntityId], name: &str) -> Value {
    json!({"entity": references(ids), "group": name})
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_world::{Behaviour, Character, EntityDraft, Tags};

    fn world() -> World {
        let mut world = World::new("inspector", 1);
        for (name, team, tags) in [
            ("Scout", "red", vec!["group:alpha", "stance:crouch"]),
            ("Sentry", "blue", vec!["group:alpha"]),
        ] {
            world
                .add_entity(EntityDraft {
                    name: name.into(),
                    components: vec![
                        Component::Character(Character::default()),
                        Component::Health(Health {
                            max: 100.0,
                            current: 95.0,
                            ..Health::default()
                        }),
                        Component::Behaviour(Behaviour {
                            team: team.into(),
                            ..Behaviour::default()
                        }),
                        Component::Tags(Tags {
                            tags: tags.iter().map(|t| t.to_string()).collect(),
                        }),
                    ],
                    ..EntityDraft::default()
                })
                .unwrap();
        }
        world
            .add_entity(EntityDraft {
                name: "Crate".into(),
                ..EntityDraft::default()
            })
            .unwrap();
        world
    }

    fn row<'a>(rows: &'a [Row], label: &str) -> &'a Row {
        rows.iter().find(|r| r.label == label).unwrap()
    }

    #[test]
    fn one_character_has_rows_that_change_it_through_commands() {
        let world = world();
        let teams = vec!["blue".to_string(), "red".to_string()];
        let rows = rows(&world, &[EntityId(1)], &teams);
        let labels: Vec<&str> = rows.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "Entity",
                "Name",
                "Health",
                "Side",
                "Order",
                "Alertness",
                "Stance",
                "Group",
                "Formation"
            ]
        );
        assert_eq!(row(&rows, "Entity").value, "Scout · entity 1");
        assert_eq!(row(&rows, "Name").value, "Scout");
        let health = row(&rows, "Health");
        assert_eq!(health.value, "95 of 100");
        let less = health.less.as_ref().unwrap();
        assert_eq!(less.command, "entity.set_component");
        assert_eq!(less.params["id"], 1);
        assert_eq!(less.params["component"]["type"], "health");
        assert_eq!(less.params["component"]["current"], 85.0);
        // More stops at the most it has.
        assert_eq!(
            health.more.as_ref().unwrap().params["component"]["current"],
            100.0
        );
        let side = row(&rows, "Side");
        assert_eq!(side.value, "red");
        // none, blue, red: before red is blue, after it none.
        assert_eq!(
            side.less.as_ref().unwrap().params["component"]["team"],
            "blue"
        );
        assert_eq!(side.more.as_ref().unwrap().params["component"]["team"], "");
        let order = row(&rows, "Order");
        assert_eq!(order.value, "hold");
        assert_eq!(
            order.more.as_ref().unwrap().params,
            json!({"entity": [1], "order": "guard"})
        );
        let alert = row(&rows, "Alertness");
        assert_eq!(alert.value, "safe");
        assert_eq!(
            alert.more.as_ref().unwrap(),
            &Act {
                command: "ai.set",
                params: json!({"entity": [1], "state": "aware"})
            }
        );
        let stance = row(&rows, "Stance");
        assert_eq!(stance.value, "crouch");
        assert_eq!(
            stance.more.as_ref().unwrap().params,
            json!({"entity": [1], "stance": "prone"})
        );
        assert_eq!(row(&rows, "Group").value, "alpha");
        assert_eq!(
            row(&rows, "Formation").more.as_ref().unwrap().params,
            json!({"entity": [1], "formation": "line"})
        );
        assert_eq!(health.line(true), "> Health: 95 of 100  [left/right]");
        // A field opens with Enter.
        assert_eq!(row(&rows, "Name").line(false), "  Name: Scout  [Enter]");
    }

    #[test]
    fn several_show_what_they_share_and_change_together() {
        let world = world();
        let rows = rows(&world, &[EntityId(1), EntityId(2), EntityId(3)], &[]);
        assert_eq!(
            row(&rows, "Selected").value,
            "3 entities, the first `Scout`"
        );
        assert_eq!(row(&rows, "Side").value, "mixed");
        assert!(row(&rows, "Side").more.is_none());
        assert_eq!(row(&rows, "Stance").value, "mixed");
        // The characters only: the crate takes no order.
        assert_eq!(
            row(&rows, "Stance").more.as_ref().unwrap().params,
            json!({"entity": [1, 2], "stance": "stand"})
        );
        assert_eq!(row(&rows, "Group").value, "alpha");
        // A thing alone has a name and nothing to order; nothing selected has no rows.
        let rows = super::rows(&world, &[EntityId(3)], &[]);
        assert_eq!(rows.len(), 2);
        assert!(super::rows(&world, &[], &[]).is_empty());
        assert!(super::rows(&world, &[EntityId(99)], &[]).is_empty());
    }

    #[test]
    fn a_new_group_takes_the_lowest_free_number() {
        assert_eq!(free_group_name(&[]), "group-1");
        assert_eq!(
            free_group_name(&["group-1".into(), "group-3".into()]),
            "group-2"
        );
        assert_eq!(
            group_params(&[EntityId(4), EntityId(2)], "group-2"),
            json!({"entity": [4, 2], "group": "group-2"})
        );
    }

    #[test]
    fn the_rows_are_controls_that_send_one_command_each() {
        // A character's rows are controls: the name a field, the health a slider, the side,
        // the order, the alertness, the stance and the formation segmented controls, the
        // group a field; each sends one command an agent could send.
        let world = world();
        let teams = vec!["blue".to_string(), "red".to_string()];
        let rows = controls(&world, &[EntityId(1)], &teams, &english());
        let Some(Control::Field { text, setter }) = &row(&rows, "Name").control else {
            panic!("the name is a field: {:?}", row(&rows, "Name").control);
        };
        assert_eq!(text, "Scout");
        // A new name is `entity.set`; the same name, or an empty one, sends nothing.
        assert_eq!(
            setter.text("  Scout 2 ", text),
            Some(Act {
                command: "entity.set",
                params: json!({"id": 1, "name": "Scout 2"})
            })
        );
        assert_eq!(setter.text("Scout", text), None);
        assert_eq!(setter.text("  ", text), None);
        let Some(Control::Slider(health)) = &row(&rows, "Health").control else {
            panic!("the health is a slider");
        };
        assert_eq!(
            (health.now, health.lo, health.hi, health.step),
            (95.0, 0.0, 100.0, 10.0)
        );
        assert!(!health.wrap);
        // A drag to the middle of the track sets half the health: one command.
        let half = health
            .act(health.at_share(0.5))
            .expect("a change sends a command");
        assert_eq!(half.command, "entity.set_component");
        assert_eq!(half.params["id"], 1);
        assert_eq!(half.params["component"]["type"], "health");
        assert_eq!(half.params["component"]["current"], 50.0);
        assert_eq!(half.params["component"]["max"], 100.0);
        assert_eq!(health.share(95.0), 0.95);
        // Held where it is, or let go where it was: nothing is sent.
        assert_eq!(health.act(95.0), None);
        assert_eq!(health.act(f64::NAN), None);
        // The keys step it, Shift a tenth; at the ends it stops.
        assert_eq!(health.stepped(1, false), 100.0);
        assert_eq!(health.stepped(2, false), 100.0);
        assert_eq!(health.stepped(1, true), 96.0);
        assert_eq!(row(&rows, "Health").value, "95 of 100");
        // The side: a segment per side, the one in use lit, each sending the behaviour's team.
        let Some(Control::Segmented { choices, lit }) = &row(&rows, "Side").control else {
            panic!("the side is a segmented control");
        };
        let words: Vec<&str> = choices.iter().map(|c| c.word.as_str()).collect();
        assert_eq!(words, ["no side", "blue", "red"]);
        assert_eq!(*lit, Some(2));
        assert_eq!(choices[1].acts[0].params["component"]["team"], "blue");
        assert_eq!(choices[0].acts[0].params["component"]["team"], "");
        // The order: hold and guard, one `gm.order` for all; alertness, stance and formation
        // likewise through their commands, their words from the language.
        let Some(Control::Segmented { choices, lit }) = &row(&rows, "Order").control else {
            panic!("the order is a segmented control");
        };
        assert_eq!(*lit, Some(0));
        assert_eq!(choices[1].acts[0].command, "gm.order");
        assert_eq!(choices[1].acts[0].params["order"], "guard");
        let words = |label: &str| -> Vec<String> {
            let Some(Control::Segmented { choices, .. }) = &row(&rows, label).control else {
                panic!("{label} is a segmented control");
            };
            choices.iter().map(|c| c.word.clone()).collect()
        };
        assert_eq!(words("Alertness"), ["safe", "aware", "combat"]);
        assert_eq!(words("Stance"), ["stand", "crouch", "prone"]);
        assert_eq!(words("Formation"), ["none", "line", "wedge", "column"]);
        // The group is a field: a new name is `gm.group` for all, the empty name leaves.
        let Some(Control::Field { text, setter }) = &row(&rows, "Group").control else {
            panic!("the group is a field");
        };
        assert_eq!(text, "alpha");
        assert_eq!(
            setter.text("bravo", text),
            Some(Act {
                command: "gm.group",
                params: json!({"entity": [1], "group": "bravo"})
            })
        );
        assert_eq!(
            setter.text("", text),
            Some(Act {
                command: "gm.group",
                params: json!({"entity": [1], "group": ""})
            })
        );
        // The keys' commands are the segments' neighbours, as before.
        assert_eq!(
            row(&rows, "Side").less.as_ref().unwrap().params["component"]["team"],
            "blue"
        );
        assert_eq!(
            row(&rows, "Stance").more.as_ref().unwrap().params["stance"],
            "prone"
        );
    }

    #[test]
    fn several_characters_change_side_with_one_command_each_and_mixed_lights_no_segment() {
        let world = world();
        let teams = vec!["blue".to_string(), "red".to_string()];
        let rows = controls(&world, &[EntityId(1), EntityId(2)], &teams, &english());
        // Sides differ: no segment is lit, the caption says mixed; a segment sends one
        // `entity.set_component` per character with a behaviour.
        let Some(Control::Segmented { choices, lit }) = &row(&rows, "Side").control else {
            panic!("the side is a segmented control");
        };
        assert_eq!(*lit, None);
        assert_eq!(row(&rows, "Side").value, "mixed");
        assert_eq!(choices[1].acts.len(), 2);
        assert_eq!(choices[1].acts[0].params["id"], 1);
        assert_eq!(choices[1].acts[1].params["id"], 2);
        assert_eq!(choices[0].acts[1].params["component"]["team"], "");
        // The keys cannot send two: no step for them there.
        assert!(row(&rows, "Side").less.is_none() && row(&rows, "Side").more.is_none());
        // The group is shared: a field with its name; the health of several is not a row.
        assert!(matches!(
            row(&rows, "Group").control,
            Some(Control::Field { .. })
        ));
        assert_eq!(row(&rows, "Group").value, "alpha");
        assert!(rows.iter().all(|r| r.label != "Health"), "{rows:?}");
        // A character of no group: the field is empty and the row says none; without health,
        // no health row.
        let mut bare = World::new("bare", 1);
        bare.add_entity(EntityDraft {
            components: vec![Component::Character(Character::default())],
            ..EntityDraft::default()
        })
        .unwrap();
        let bare_rows = controls(&bare, &[EntityId(1)], &[], &english());
        assert_eq!(row(&bare_rows, "Group").value, "none");
        assert_eq!(
            row(&bare_rows, "Group")
                .control
                .as_ref()
                .and_then(Control::field_text),
            Some("")
        );
        assert!(
            bare_rows.iter().all(|r| r.label != "Health"),
            "{bare_rows:?}"
        );
        // In Dutch the same controls, their words Dutch.
        let dutch = (&Catalog::engine(), "nl-BE".to_string());
        let dutch_rows = controls(&world, &[EntityId(1), EntityId(2)], &teams, &dutch);
        let Some(Control::Segmented { choices, lit }) = &row(&dutch_rows, "Kant").control else {
            panic!("de kant");
        };
        let words: Vec<&str> = choices.iter().map(|c| c.word.as_str()).collect();
        assert_eq!(words, ["geen kant", "blue", "red"]);
        assert_eq!(*lit, None);
        assert_eq!(choices[1].acts.len(), 2);
        assert!(row(&dutch_rows, "Kant").more.is_none());
        // A shared stance lights its segment.
        let Some(Control::Segmented { lit, .. }) = &row(&rows, "Stance").control else {
            panic!("the stance is a segmented control");
        };
        assert_eq!(*lit, None);
    }

    #[test]
    fn a_number_walks_round_or_stops_and_is_said_in_the_language() {
        // The time of day wraps; the rain stops at its ends; each is said as the language says it.
        let time = Number::new(
            23.75,
            0.0,
            24.0,
            0.5,
            true,
            Said::Clock,
            Setter::Weather("time_of_day_h"),
        );
        assert_eq!(time.stepped(1, false), 0.25);
        assert_eq!(time.stepped(-1, false), 23.25);
        assert_eq!(time.said(time.now, &english()), "23:45");
        assert_eq!(
            time.act(time.stepped(1, false)).unwrap().params,
            json!({"time_of_day_h": 0.25})
        );
        let rain = Number::new(
            0.0,
            0.0,
            1.0,
            0.1,
            false,
            Said::Percent,
            Setter::Weather("rain"),
        );
        assert_eq!(rain.stepped(-1, false), 0.0);
        assert_eq!(rain.act(rain.stepped(-1, false)), None, "dry already");
        assert_eq!(
            rain.act(rain.stepped(1, false)).unwrap().params,
            json!({"rain": 0.1})
        );
        assert_eq!(rain.said(rain.stepped(1, false), &english()), "10 %");
        assert_eq!(rain.said(rain.at_share(0.333), &english()), "33 %");
        assert_eq!(rain.at_share(f32::NAN), 0.0);
        let wind = Number::new(
            3.0,
            0.0,
            40.0,
            2.0,
            false,
            Said::Speed,
            Setter::Weather("wind_speed_mps"),
        );
        assert_eq!(wind.said(wind.now, &english()), "3 m/s");
        // Not a number, or a range that is not one: the least, and nothing sent.
        let odd = Number::new(
            f64::NAN,
            0.0,
            10.0,
            1.0,
            false,
            Said::Percent,
            Setter::Weather("x"),
        );
        assert_eq!(odd.now, 0.0);
        assert_eq!(odd.share(5.0), 0.5);
        let flat = Number::new(
            5.0,
            5.0,
            5.0,
            1.0,
            false,
            Said::Percent,
            Setter::Weather("x"),
        );
        assert_eq!(flat.share(5.0), 0.0);
        assert_eq!(flat.act(f64::INFINITY), None);
    }

    #[test]
    fn the_words_are_keys_of_the_language() {
        // In Dutch the rows say it in Dutch; the commands are the same.
        let dutch = (&Catalog::engine(), "nl-BE".to_string());
        let world = world();
        let rows = controls(&world, &[EntityId(1)], &[], &dutch);
        let labels: Vec<&str> = rows.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(labels[1..4], ["Naam", "Gezondheid", "Kant"]);
        assert_eq!(row(&rows, "Naam").value, "Scout");
        assert_eq!(row(&rows, "Gezondheid").value, "95 van 100");
        let Some(Control::Segmented { choices, .. }) = &row(&rows, "Houding").control else {
            panic!("de houding");
        };
        let words: Vec<&str> = choices.iter().map(|c| c.word.as_str()).collect();
        assert_eq!(words, ["staand", "gebukt", "liggend"]);
        assert_eq!(
            choices[2].acts[0].params,
            json!({"entity": [1], "stance": "prone"})
        );
    }
}
