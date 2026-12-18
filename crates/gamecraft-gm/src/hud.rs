//! The game master's heads-up display as plain text: a short title for the window and the
//! lines of the panel, for the console and the page's corner. The window has no text in its
//! picture yet (that is the versatile engine track), so the mode draws no HUD of its own: it
//! hands the window words.

use gamecraft_world::{Entity, Objective, ObjectiveStatus};
use serde_json::Value;

/// The text of the mode, as the window shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Hud {
    /// One short line for the window's title: the mode and what it is about.
    pub title: String,
    /// The panel: the selection, the objectives, the list, the keys.
    pub lines: Vec<String>,
}

impl Hud {
    /// Everything, the title first, one line each: what the page's corner shows and the
    /// console is told when it changes.
    pub fn text(&self) -> String {
        std::iter::once(self.title.as_str())
            .chain(self.lines.iter().map(String::as_str))
            .filter(|line| !line.is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Everything as lines of at most `chars` characters, broken between words (a line that
    /// continues is indented), at most `most` lines: what a window draws as the mode's panel
    /// in its picture.
    pub fn wrapped(&self, chars: usize, most: usize) -> Vec<String> {
        let chars = chars.max(8);
        let mut out: Vec<String> = Vec::new();
        for line in std::iter::once(&self.title).chain(self.lines.iter()) {
            if line.is_empty() {
                continue;
            }
            let lead: String = line.chars().take_while(|c| *c == ' ').collect();
            let mut now = lead.clone();
            let mut empty = true;
            for word in line.split_whitespace() {
                let fits =
                    now.chars().count() + word.chars().count() + usize::from(!empty) <= chars;
                if !fits && !empty {
                    out.push(std::mem::replace(&mut now, format!("{lead}    ")));
                    empty = true;
                }
                if !empty {
                    now.push(' ');
                }
                // A word longer than a line is cut to it.
                now.extend(word.chars().take(chars));
                empty = false;
            }
            if !empty {
                out.push(now);
            }
        }
        out.truncate(most);
        out
    }

    /// Whether it says nothing.
    pub fn is_empty(&self) -> bool {
        self.title.is_empty() && self.lines.iter().all(String::is_empty)
    }

    /// Forgets everything.
    pub fn clear(&mut self) {
        *self = Hud::default();
    }
}

/// How the entity is named in the panel: its name, or `entity <id>` when it has none.
fn named(entity: &Entity) -> String {
    if entity.name.trim().is_empty() {
        format!("entity {}", entity.id.0)
    } else {
        entity.name.clone()
    }
}

/// What the panel says of a character that is down, from its `gm.overview` row: **dead** when
/// it died while down; down and alive with how long it has before it bleeds out, or that it is
/// stabilised (nothing of its wounds bleeding, waiting for a revive); and only "down" when the
/// row says no more (a world without the `incapacitation` block, where health 0 is death as
/// ever, or the document while editing).
fn down_word(row: &Value) -> String {
    if row.get("died").is_some_and(Value::is_object) {
        return "dead".into();
    }
    let dies_in = row.get("down_dies_in_s").and_then(Value::as_f64);
    if let Some(s) = dies_in.filter(|s| s.is_finite()) {
        return format!("down, bleeds out in {} s", s.ceil().max(0.0) as u64);
    }
    if row.get("down_since_tick").is_some() {
        "down, stabilised".into()
    } else {
        "down".into()
    }
}

/// One line of the panel for a selected entity: its name, its side, its health and its
/// order with the behaviour's state, from its `gm.overview` row when it has one; its tags.
/// The order is said as the one who gave it calls it, the overview's `order` (the word the
/// inspector says: a move is kept as a patrol of one point); a row without it says the mode.
pub fn row(entity: &Entity, overview: Option<&Value>) -> String {
    let mut parts = vec![named(entity)];
    let flag = |key: &str| {
        overview
            .and_then(|row| row.get(key))
            .and_then(Value::as_bool)
            == Some(true)
    };
    match overview {
        Some(row) => {
            let team = row.get("team").and_then(Value::as_str);
            match team {
                Some(team) => parts.push(format!("team {team}")),
                None => parts.push("no team".into()),
            }
            if let Some(health) = row.get("health").and_then(Value::as_f64) {
                parts.push(format!("hp {:.0}", health.max(0.0)));
            }
            if flag("down") {
                parts.push(down_word(row));
            }
            let mode = row.get("mode").and_then(Value::as_str).unwrap_or("none");
            let word = row.get("order").and_then(Value::as_str).unwrap_or(mode);
            let mut order = format!("order {word}");
            // The state that is the mode's own (a route walked, a post kept) is not repeated.
            if let Some(state) = row
                .get("state")
                .and_then(Value::as_str)
                .filter(|state| *state != mode)
            {
                order.push_str(&format!(", {state}"));
            }
            if let Some(target) = row.get("target").and_then(Value::as_u64) {
                order.push_str(&format!(" (target {target})"));
            }
            if flag("taken_over") {
                order.push_str(", taken over");
            }
            parts.push(order);
        }
        None if entity.character().is_some() => parts.push("character".into()),
        None => {}
    }
    if !entity.tags().is_empty() {
        let tags: Vec<String> = entity.tags().iter().map(|t| format!("#{t}")).collect();
        parts.push(tags.join(" "));
    }
    parts.join(" · ")
}

/// The objectives that are not hidden, each with its status, as one line; `None` when the
/// world shows none.
pub fn objectives(objectives: &[Objective]) -> Option<String> {
    let shown: Vec<String> = objectives
        .iter()
        .filter(|o| !o.hidden)
        .map(|o| {
            let status = match o.status {
                ObjectiveStatus::Open => "open",
                ObjectiveStatus::Done => "done",
                ObjectiveStatus::Failed => "failed",
            };
            format!("{} ({status})", o.title)
        })
        .collect();
    (!shown.is_empty()).then(|| format!("Objectives: {}", shown.join(", ")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_world::{Character, Component, EntityDraft, Tags, World};

    fn entity(name: &str, tags: &[&str], character: bool) -> Entity {
        let mut world = World::new("hud", 1);
        let mut components = Vec::new();
        if character {
            components.push(Component::Character(Character::default()));
        }
        if !tags.is_empty() {
            components.push(Component::Tags(Tags {
                tags: tags.iter().map(|t| t.to_string()).collect(),
            }));
        }
        let id = world
            .add_entity(EntityDraft {
                name: name.into(),
                components,
                ..EntityDraft::default()
            })
            .unwrap();
        world.entity(id).unwrap().clone()
    }

    #[test]
    fn a_row_names_the_entity_its_side_its_health_and_its_order_with_its_tags() {
        let e = entity("West 0", &["squad-a", "walker"], true);
        assert_eq!(
            row(
                &e,
                Some(&serde_json::json!({
                    "team": "red", "health": 80.0, "down": false, "mode": "patrol", "state": "alert",
                    "target": 12,
                }))
            ),
            "West 0 · team red · hp 80 · order patrol, alert (target 12) · #squad-a #walker"
        );
        // The state that is the mode's own is not repeated; down is said; no team is said too.
        assert_eq!(
            row(
                &e,
                Some(&serde_json::json!({
                    "team": null, "health": 0.0, "down": true, "mode": "idle", "state": "idle",
                    "taken_over": true,
                }))
            ),
            "West 0 · no team · hp 0 · down · order idle, taken over · #squad-a #walker"
        );
        // Down and alive on its clock, stabilised, and dead: said apart, from what
        // `gm.overview` lists as `sim.state` does.
        let downed = |more: serde_json::Value| {
            let mut r = serde_json::json!({"team": "red", "health": 0.0, "down": true, "mode": "idle",
                "down_since_tick": 120, "downed_by": 7});
            for (k, v) in more.as_object().unwrap() {
                r[k] = v.clone();
            }
            row(&e, Some(&r))
        };
        assert_eq!(
            downed(serde_json::json!({"down_dies_in_s": 10.0})),
            "West 0 · team red · hp 0 · down, bleeds out in 10 s · order idle · #squad-a #walker"
        );
        assert_eq!(
            downed(serde_json::json!({"down_dies_in_s": 241.0 / 60.0})),
            "West 0 · team red · hp 0 · down, bleeds out in 5 s · order idle · #squad-a #walker"
        );
        assert_eq!(
            downed(serde_json::json!({"down_dies_in_s": null})),
            "West 0 · team red · hp 0 · down, stabilised · order idle · #squad-a #walker"
        );
        assert_eq!(
            downed(serde_json::json!({"died": {"tick": 720, "cause": "clock"}})),
            "West 0 · team red · hp 0 · dead · order idle · #squad-a #walker"
        );
        // A number that is not a number says nothing; a negative health is shown as 0.
        assert_eq!(
            row(
                &e,
                Some(&serde_json::json!({"team": "blue", "health": "many", "mode": "guard"}))
            ),
            "West 0 · team blue · order guard · #squad-a #walker"
        );
        // Without a row: a character, or an entity by id; no name: its id.
        assert_eq!(row(&e, None), "West 0 · character · #squad-a #walker");
        let box_entity = entity("", &[], false);
        assert_eq!(row(&box_entity, None), "entity 1");
        assert_eq!(
            row(
                &box_entity,
                Some(&serde_json::json!({"team": "red", "health": 3.0, "mode": "idle"}))
            ),
            "entity 1 · team red · hp 3 · order idle"
        );
    }

    #[test]
    fn a_row_says_an_order_as_the_one_who_gave_it() {
        let e = entity("West 0", &[], true);
        // The engine keeps a move as a patrol of one point. The overview's `order` is the word
        // the one who gave the order used, the word the inspector says; the state that is the
        // mode's own is still not repeated after it.
        assert_eq!(
            row(
                &e,
                Some(&serde_json::json!({
                    "team": "blue", "health": 100.0, "mode": "patrol", "order": "move",
                    "state": "patrol",
                }))
            ),
            "West 0 · team blue · hp 100 · order move"
        );
        assert_eq!(
            row(
                &e,
                Some(&serde_json::json!({
                    "team": "blue", "health": 100.0, "mode": "patrol", "order": "patrol",
                    "state": "idle",
                }))
            ),
            "West 0 · team blue · hp 100 · order patrol, idle"
        );
        // Another state is said after the word, with its target.
        assert_eq!(
            row(
                &e,
                Some(&serde_json::json!({
                    "team": "red", "health": 100.0, "mode": "patrol", "order": "move",
                    "state": "alert", "target": 12,
                }))
            ),
            "West 0 · team red · hp 100 · order move, alert (target 12)"
        );
        // A row without the word (an answer that has only the mode) says the mode.
        assert_eq!(
            row(
                &e,
                Some(&serde_json::json!({"team": "red", "mode": "patrol", "order": null}))
            ),
            "West 0 · team red · order patrol"
        );
        // Without a behaviour: no word, as there is no mode.
        assert_eq!(
            row(
                &e,
                Some(&serde_json::json!({"team": null, "mode": null, "order": null}))
            ),
            "West 0 · no team · order none"
        );
    }

    #[test]
    fn the_objectives_line_lists_what_is_not_hidden_with_its_status() {
        use gamecraft_world::Objective;
        let o = |id: &str, title: &str, status: ObjectiveStatus, hidden: bool| Objective {
            id: id.into(),
            title: title.into(),
            status,
            hidden,
        };
        assert_eq!(objectives(&[]), None);
        assert_eq!(
            objectives(&[
                o("crossing", "Cross the gate", ObjectiveStatus::Done, false),
                o("square", "Reach the square", ObjectiveStatus::Open, false),
                o("secret", "Find the cache", ObjectiveStatus::Open, true),
                o("late", "Ring the bell", ObjectiveStatus::Failed, false),
            ]),
            Some("Objectives: Cross the gate (done), Reach the square (open), Ring the bell (failed)".into())
        );
        assert_eq!(
            objectives(&[o("s", "Find the cache", ObjectiveStatus::Open, true)]),
            None
        );
    }

    #[test]
    fn the_panel_wraps_between_words_and_keeps_a_row_s_mark() {
        let hud = Hud {
            title: "Game master".into(),
            lines: vec![
                "one two three four five six".into(),
                String::new(),
                "> Health: 95".into(),
                "  Side: red blue".into(),
            ],
        };
        assert_eq!(
            hud.wrapped(12, 10),
            [
                "Game master",
                "one two",
                "    three",
                "    four",
                "    five six",
                "> Health: 95",
                "  Side: red",
                "      blue",
            ]
        );
        assert_eq!(hud.wrapped(12, 2), ["Game master", "one two"]);
        assert!(Hud::default().wrapped(40, 10).is_empty());
        // A width of nothing is a narrow one, and a long word is cut, never a panic.
        let long = Hud {
            title: "abcdefghijklmnop".into(),
            lines: Vec::new(),
        };
        assert_eq!(long.wrapped(0, 3), ["abcdefgh"]);
    }

    #[test]
    fn the_text_is_the_title_then_the_lines_and_nothing_when_empty() {
        let mut hud = Hud::default();
        assert!(hud.is_empty());
        assert_eq!(hud.text(), "");
        hud.title = "Game master".into();
        hud.lines = vec![
            "Selected 2".into(),
            String::new(),
            "Objectives: none".into(),
        ];
        assert!(!hud.is_empty());
        assert_eq!(hud.text(), "Game master\nSelected 2\nObjectives: none");
        hud.clear();
        assert!(hud.is_empty() && hud.lines.is_empty());
    }
}
