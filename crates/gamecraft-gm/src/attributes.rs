//! The inspector: what the game master reads and changes of the selection, as rows of data.
//! A row is a label, a value and the commands that change it: one for less, one for more, one
//! for acting on it. The mode keeps no rule of its own: every change is a command an agent
//! could send (`entity.set_component`, `ai.set`, `gm.order`, `gm.group`), so the journal
//! holds it. The world panel ([`crate::world_panel`]) is rows of the same kind.

use crate::orders::{references, round_cm};
use gamecraft_world::{Alertness, Component, Entity, EntityId, World};
use serde_json::{Value, json};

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
    /// The command that acts on it (Enter): a timer starts or stops.
    pub act: Option<Act>,
}

impl Row {
    /// A row that only says something.
    pub fn says(label: impl Into<String>, value: impl Into<String>) -> Row {
        Row {
            label: label.into(),
            value: value.into(),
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
        if self.act.is_some() {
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

/// The neighbours of `now` in `all`, which is walked round: the one before and the one after.
/// A value that is not in the list (`mixed`) has the first as both.
fn neighbours<'a>(all: &[&'a str], now: &str) -> Option<(&'a str, &'a str)> {
    let n = all.len();
    let first = all.first().copied()?;
    let Some(at) = all.iter().position(|v| *v == now) else {
        return Some((first, first));
    };
    let before = all.get((at + n - 1) % n).copied()?;
    let after = all.get((at + 1) % n).copied()?;
    Some((before, after))
}

/// A row that walks `all` with a command made by `to` for each value.
fn cycle(label: &str, value: String, all: &[&str], to: impl Fn(&str) -> Option<Act>) -> Row {
    let (less, more) = match neighbours(all, &value) {
        Some((before, after)) => (to(before), to(after)),
        None => (None, None),
    };
    Row {
        label: label.into(),
        value,
        less,
        more,
        act: None,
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

/// The health row of one entity: its current and most health, a step less and a step more.
fn health_row(entity: &Entity) -> Option<Row> {
    let health = entity.health()?;
    let to = |current: f64| {
        let mut next = health.clone();
        next.current = round_cm(current.clamp(0.0, health.max));
        (next.current != health.current)
            .then(|| component_act(entity.id, &Component::Health(next)))
            .flatten()
    };
    Some(Row {
        label: "Health".into(),
        value: format!("{:.0} of {:.0}", health.current.max(0.0), health.max),
        less: to(health.current - HEALTH_STEP),
        more: to(health.current + HEALTH_STEP),
        act: None,
    })
}

/// The side row: the behaviour's team of every selected character, walked through `teams`
/// (the sides the world has, and no side). A character without a behaviour takes its side
/// from a tag and is not changed here.
fn side_row(entities: &[&Entity], teams: &[String]) -> Row {
    let value = shared(entities.iter().map(|e| {
        e.behaviour()
            .map(|b| b.team.clone())
            .filter(|t| !t.is_empty())
            .or_else(|| tagged(e, "team:").map(str::to_owned))
            .unwrap_or_else(|| "none".into())
    }));
    let mut all: Vec<&str> = vec!["none"];
    all.extend(teams.iter().map(String::as_str).filter(|t| !t.is_empty()));
    // One command changes one behaviour, so the row changes a single character's side.
    let single = match entities {
        [one] => one.behaviour().map(|b| (one.id, b)),
        _ => None,
    };
    match single {
        Some((id, behaviour)) => cycle("Side", value, &all, |team| {
            let mut next = behaviour.clone();
            next.team = if team == "none" {
                String::new()
            } else {
                team.to_owned()
            };
            component_act(id, &Component::Behaviour(next))
        }),
        None => Row::says("Side", value),
    }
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
/// sides the world has. Nothing selected: no rows.
pub fn rows(world: &World, ids: &[EntityId], teams: &[String]) -> Vec<Row> {
    let entities: Vec<&Entity> = ids.iter().filter_map(|&id| world.entity(id)).collect();
    let Some(first) = entities.first() else {
        return Vec::new();
    };
    let mut rows = Vec::new();
    if let [one] = entities.as_slice() {
        rows.push(Row::says(
            "Name",
            format!("{} (entity {})", one.name, one.id.0),
        ));
        rows.extend(health_row(one));
        if let Some(launcher) = one.launcher() {
            rows.push(Row::says(
                "Magazine",
                format!("{} round(s) when full", launcher.magazine),
            ));
        }
    } else {
        rows.push(Row::says(
            "Selected",
            format!("{} entities, the first `{}`", entities.len(), first.name),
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
    let who: Vec<EntityId> = characters.iter().map(|e| e.id).collect();
    let who = references(&who);
    rows.push(side_row(&characters, teams));
    let order = shared(characters.iter().map(|e| order_word(e)));
    rows.push(cycle("Order", order, &POINTLESS_ORDERS, |order| {
        Act::new("gm.order", json!({"entity": who, "order": order}))
    }));
    let alertness = shared(characters.iter().map(|e| {
        e.behaviour()
            .map_or(Alertness::Safe, |b| b.alertness)
            .name()
            .to_owned()
    }));
    rows.push(cycle("Alertness", alertness, &Alertness::NAMES, |state| {
        Act::new("ai.set", json!({"entity": who, "state": state}))
    }));
    let stance = shared(
        characters
            .iter()
            .map(|e| tagged(e, STANCE_TAG_PREFIX).unwrap_or("stand").to_owned()),
    );
    rows.push(cycle("Stance", stance, &STANCES, |stance| {
        Act::new("gm.group", json!({"entity": who, "stance": stance}))
    }));
    let group = shared(
        characters
            .iter()
            .map(|e| tagged(e, GROUP_TAG_PREFIX).unwrap_or("none").to_owned()),
    );
    rows.push(Row::says("Group", group));
    let formation = shared(
        characters
            .iter()
            .map(|e| tagged(e, FORMATION_TAG_PREFIX).unwrap_or("none").to_owned()),
    );
    rows.push(cycle("Formation", formation, &FORMATIONS, |formation| {
        Act::new("gm.group", json!({"entity": who, "formation": formation}))
    }));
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
    use gamecraft_world::{Behaviour, Character, EntityDraft, Health, Tags};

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
        assert_eq!(row(&rows, "Name").value, "Scout (entity 1)");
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
        assert_eq!(row(&rows, "Name").line(false), "  Name: Scout (entity 1)");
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
        assert_eq!(rows.len(), 1);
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
}
