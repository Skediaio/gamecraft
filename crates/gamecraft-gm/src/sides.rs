//! The sides panel ([`crate::Panel::Sides`]): every side of the world with the colour and the
//! outline the badges give it, how many of its characters are up and how many are down, and
//! how the simulation sees it beside every other side (`docs/design/game-master-ui.md`, §4
//! *The panels*). The sides and their counts are the last `gm.overview`'s.
//!
//! The relations are the simulation's one rule, read-only until a command changes them: two
//! sides are enemies, and a character without a side is nobody's enemy and has none
//! (`gamecraft-sim`'s `Mind`). A click on a side selects the characters of it that are up.

use crate::attributes::{Control, Row, english, side_of};
use crate::{Ctx, Gm};
use gamecraft_project::locale::Translate;
use gamecraft_render::overlay::{Hue, Outline};
use gamecraft_render::panel;
use serde_json::{Value, json};

/// A side of the world as the panel lists it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Side {
    /// Its name; `None`: no side.
    pub name: Option<String>,
    /// Its colour and its outline, as the badges wear them.
    pub hue: Hue,
    pub outline: Outline,
    /// How many of its characters are up, and how many are down.
    pub alive: u64,
    pub down: u64,
}

/// The sides of the world in the order the badges colour them: the player's side first, then
/// the sides the overview lists (by name), then no side where some character has none. The
/// player's side stands there even when the overview counts no character of it, so that its
/// colour is the player's.
pub(crate) fn sides(overview: &Value, player_side: Option<&str>) -> Vec<Side> {
    let listed: Vec<(Option<String>, u64, u64)> = overview
        .get("teams")
        .and_then(Value::as_array)
        .map(|teams| {
            teams
                .iter()
                .map(|team| {
                    let count = |key: &str| team.get(key).and_then(Value::as_u64).unwrap_or(0);
                    (
                        team.get("team")
                            .and_then(Value::as_str)
                            .filter(|name| !name.is_empty())
                            .map(str::to_owned),
                        count("alive"),
                        count("down"),
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    let mut names: Vec<Option<String>> = Vec::new();
    names.extend(
        player_side
            .filter(|side| !side.is_empty() && *side != "none")
            .map(str::to_owned)
            .map(Some),
    );
    names.extend(listed.iter().map(|(name, _, _)| name.clone()));
    let mut out: Vec<Side> = Vec::new();
    for name in names {
        if out.iter().any(|side| side.name == name) {
            continue;
        }
        let index = out.len();
        let (_, alive, down) = listed
            .iter()
            .find(|(listed, _, _)| *listed == name)
            .cloned()
            .unwrap_or((None, 0, 0));
        out.push(Side {
            name,
            hue: Hue::of_side(index),
            outline: Outline::of_side(index),
            alive,
            down,
        });
    }
    out
}

/// The rows of the sides panel in the language `texts` gives: a side each, with its count;
/// then how every two of them stand to each other, read-only.
pub(crate) fn controls(
    overview: &Value,
    player_side: Option<&str>,
    texts: &dyn Translate,
) -> Vec<Row> {
    let sides = sides(overview, player_side);
    let said = |side: &Side| {
        side.name
            .clone()
            .unwrap_or_else(|| texts.text("gm.side.none", &[]))
    };
    // A side's short name, for a relation row too narrow for both names and their relation:
    // no side's short word, else the first word of its name.
    let said_short = |side: &Side| match &side.name {
        Some(name) => name.split_whitespace().next().unwrap_or(name).to_owned(),
        None => texts.text("gm.side.none_short", &[]),
    };
    let mut rows: Vec<Row> = sides
        .iter()
        .map(|side| Row {
            label: said(side),
            value: texts.text(
                "gm.value.side_count",
                &[("up", json!(side.alive)), ("down", json!(side.down))],
            ),
            less: None,
            more: None,
            act: None,
            control: Some(Control::Side {
                side: side.name.clone(),
                hue: side.hue,
                outline: side.outline,
            }),
            hint: None,
        })
        .collect();
    if sides.len() >= 2 {
        rows.push(Row::says(texts.text("gm.row.relations", &[]), ""));
        for (i, a) in sides.iter().enumerate() {
            for b in sides.iter().skip(i + 1) {
                // Two sides are enemies; no side is neither.
                let relation = if a.name.is_none() || b.name.is_none() {
                    "gm.relation.neutral"
                } else {
                    "gm.relation.enemy"
                };
                let args = [("a", json!(said(a))), ("b", json!(said(b)))];
                let mut row = Row::says(
                    texts.text("gm.row.relation", &args),
                    texts.text(relation, &[]),
                );
                // The panel draws the pair as two swatches and their names, never cut: the
                // sides' short names where the pair is long (`panel::Control::Relation`). The
                // console's line and the hint say the pair as the language does.
                let mark = |side: &Side| panel::SideMark {
                    name: said(side),
                    short: said_short(side),
                    hue: side.hue,
                    outline: side.outline,
                };
                row.control = Some(Control::Relation {
                    first: mark(a),
                    second: mark(b),
                });
                row.hint = Some(texts.text("gm.foot.relation", &args));
                rows.push(row);
            }
        }
    }
    rows
}

/// The rows of the sides panel, in English (the console's and the page corner's text).
pub(crate) fn rows(overview: &Value, player_side: Option<&str>) -> Vec<Row> {
    controls(overview, player_side, &english())
}

impl Gm {
    /// A click on a side of the sides panel: the characters of `side` that are up (`None`:
    /// those without a side) become the selection.
    pub(crate) fn select_side(&mut self, side: Option<String>, ctx: &mut Ctx<'_>) {
        let world = ctx.session.current_world();
        let of_side = |entity: &gamecraft_world::Entity| match (&side, side_of(entity).as_str()) {
            (None, "none") => true,
            (Some(name), has) => name == has,
            (None, _) => false,
        };
        let ids = world
            .entities()
            .filter(|entity| entity.character().is_some() && !entity.is_down())
            .filter(|entity| of_side(entity))
            .map(|entity| entity.id);
        let changed = self.selection.set(ids);
        if changed {
            self.read_panel(ctx);
            self.panel_at_s = Some(self.clock_s);
            self.after_change(ctx.session.current_world());
        }
    }
}
