//! The cursor card (`docs/design/game-master-ui.md`, §3 *The preview: where they will go* and
//! §5 *Why a place is refused, at the cursor*): the one panel that follows the pointer, beside
//! and below it, turned back at the window's edges so it stays whole. While a ghost is under
//! the cursor the card is the ghost's: what is placed, how tall and how far turned, and from
//! the moment the ghost is red why it cannot stand there, in the `warning` role. Otherwise it
//! is what the pointer rests on (a character's or a group's badge, a waypoint) and the
//! refusals of the preview, in the `warning` role. Never both: the ghost has the pointer while
//! one is under it, and the preview is not asked meanwhile.
//!
//! Every word is a key of the language in use. A refusal is said by its kind ([`Refusal`]):
//! one line for all the characters when they are refused the same way, one per character when
//! they are not. The engine's own sentence is not changed: it stays what `query.plan` answers
//! an agent.

use crate::order_bar::Slot;
use crate::{Gm, MIN_CAPS_PX, Placing};
use gamecraft_math::DVec3;
use gamecraft_project::locale::Translate;
use gamecraft_render::inventory::Area;
use gamecraft_render::menu::Measure;
use gamecraft_render::overlay::Subject;
use gamecraft_render::panel::{self, Panel, PanelRow, PanelRowKind};
use gamecraft_world::{Entity, EntityId, World};
use serde_json::{Value, json};

/// Most refusals the cursor card names when they differ; the rest is a count.
pub const MAX_NAMED_REFUSALS: usize = 3;
/// Most characters of a line of the cursor card; a longer one is cut with an ellipsis.
pub const MAX_CARD_CHARS: usize = 64;

/// The card's row and its title band in capitals, the padding round it, its least width and
/// how far it stands from the pointer, in capitals; the most of the picture's width it takes,
/// a share.
const ROW: f64 = 2.0;
const TITLE_BAND: f64 = 2.6;
const PAD: f64 = 0.7;
const CARD_MIN_W: f64 = 16.0;
const CARD_OFF: f64 = 2.0;
const CARD_MAX_SHARE: f64 = 0.45;

/// Why the engine refused a character its place, as the player hears it: the kind of the
/// sentence `query.plan` answered, which stays what an agent gets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// No way leads there from where the character stands: a wall, deep water, a drop or a
    /// steep slope separates them, or the way is too long for one search.
    NoWay,
    /// Nothing walkable lies near the place.
    NoGround,
    /// The place lies beyond the world's ground.
    Outside,
    /// The character stands where nothing is walkable.
    NoGroundUnder,
    /// Any other sentence, cut to its first clause.
    Other(String),
}

impl Refusal {
    /// The kind of the engine's `reason` for a place, told by how the sentence begins (the
    /// navigation's own words); `beyond` says the place lies outside the world's ground. A
    /// sentence it does not know is [`Refusal::Other`].
    pub(crate) fn of(reason: &str, beyond: bool) -> Refusal {
        let reason = reason.trim();
        let no_ground = reason.starts_with("there is nothing walkable within");
        let under = no_ground && reason.contains("of `from`");
        if no_ground && beyond && !under {
            return Refusal::Outside;
        }
        const NO_WAY: [&str; 5] = [
            "`from` and `to` are not connected",
            "the search looked at",
            "the search entered",
            "the path was lost",
            "no way was planned",
        ];
        if NO_WAY.iter().any(|start| reason.starts_with(start)) {
            Refusal::NoWay
        } else if under {
            Refusal::NoGroundUnder
        } else if no_ground {
            Refusal::NoGround
        } else {
            Refusal::Other(short(reason))
        }
    }

    /// The refusal in the language in use (`gm.refusal.*`); the engine's clause as it is.
    fn said_in(&self, texts: &dyn Translate) -> String {
        match self {
            Refusal::NoWay => texts.text("gm.refusal.no_way", &[]),
            Refusal::NoGround => texts.text("gm.refusal.no_ground", &[]),
            Refusal::Outside => texts.text("gm.refusal.outside", &[]),
            Refusal::NoGroundUnder => texts.text("gm.refusal.no_ground_under", &[]),
            Refusal::Other(clause) => clause.clone(),
        }
    }
}

/// The engine's sentence up to its first clause (before a colon or a semicolon), at most
/// [`MAX_CARD_CHARS`] characters.
fn short(reason: &str) -> String {
    let clause = reason.split([':', ';']).next().unwrap_or_default().trim();
    cut(clause, MAX_CARD_CHARS)
}

/// `text` cut to at most `most` characters, an ellipsis where it was cut.
fn cut(text: &str, most: usize) -> String {
    if text.chars().count() <= most {
        return text.to_string();
    }
    let mut out: String = text.chars().take(most.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// Whether the place lies outside the terrain's square (around the origin, `size_m` wide):
/// nothing walkable is built beyond it.
fn beyond_ground(world: &World, at: DVec3) -> bool {
    world.terrain.as_ref().is_some_and(|terrain| {
        let half = terrain.size_m * 0.5;
        at.x.abs() > half || at.z.abs() > half
    })
}

/// Why the place of the preview was refused, in the language in use.
fn refusal_said(world: &World, slot: &Slot, texts: &dyn Translate) -> String {
    let reason = slot.refused.as_deref().unwrap_or_default();
    Refusal::of(reason, beyond_ground(world, slot.at)).said_in(texts)
}

/// The card before it is placed: a title and its rows.
#[derive(Default)]
struct Card {
    /// The title over the rows (a character's or a group's name, a waypoint's number).
    title: String,
    /// The rows, not yet placed.
    rows: Vec<PanelRow>,
}

impl Card {
    fn push(&mut self, id: &str, text: String, detail: String, kind: PanelRowKind) {
        self.rows.push(PanelRow {
            id: id.into(),
            area: Area::default(),
            text,
            detail,
            kind,
        });
    }

    /// A row of a label and its value.
    fn line(&mut self, id: &str, label: String, value: String) {
        self.push(id, label, value, PanelRowKind::Line);
    }

    /// A refusal, in the `warning` role.
    fn warning(&mut self, id: &str, text: String) {
        self.push(id, text, String::new(), PanelRowKind::Warning);
    }
}

/// The card at the pointer: beside and below it, turned back inside the picture when it
/// would run over an edge. It is wide enough for the longest label and its value two and a
/// half times over, as the font draws them (`m`, the mode's measure), and it pads every row
/// itself; where a small picture caps its width, a row's value goes under its label.
fn place_at_pointer(
    m: &dyn Measure,
    card: Card,
    size: [f64; 2],
    pointer: [f64; 2],
    caps: f64,
) -> Panel {
    let [w, h] = size;
    let caps = if caps.is_finite() && caps > 0.0 {
        caps
    } else {
        MIN_CAPS_PX
    };
    let row_h = caps * ROW;
    let pad = caps * PAD;
    let top = if card.title.is_empty() {
        pad * 0.5
    } else {
        caps * TITLE_BAND
    };
    let widest = card
        .rows
        .iter()
        .map(|r| {
            f64::from(m.width(&r.text, caps as f32))
                + 2.5 * f64::from(m.width(&r.detail, panel::shrunk(caps as f32, 0.8)))
                + pad * 4.2
        })
        .fold(0.0f64, f64::max);
    let width = widest.max(caps * CARD_MIN_W).min(w * CARD_MAX_SHARE);
    let row_w = ((width - pad * 2.0).max(0.0) as f32) - caps as f32 * 0.7 * 1.2;
    // A row takes a second line where the card is narrower than its words: the value goes
    // under the label, whole, as the painter lays it out ([`panel::line_lines`]).
    let lines_of = |row: &PanelRow| -> f64 {
        panel::line_lines(m, row_w, caps as f32, &row.text, &row.detail).max(1) as f64
    };
    let height = top
        + card
            .rows
            .iter()
            .map(lines_of)
            .map(|l| row_h * l)
            .sum::<f64>()
        + pad * 0.5;
    let off = caps * CARD_OFF;
    let x = if pointer[0] + off + width <= w {
        pointer[0] + off
    } else {
        (pointer[0] - off - width).max(0.0)
    };
    let y = if pointer[1] + off + height <= h {
        pointer[1] + off
    } else {
        (pointer[1] - off - height).max(0.0)
    };
    let mut rows = card.rows;
    let mut at = y + top;
    for row in rows.iter_mut() {
        let lines = lines_of(row);
        row.area = Area {
            x: (x + pad) as f32,
            y: at as f32,
            w: (width - pad * 2.0).max(0.0) as f32,
            h: (row_h * 0.92 * lines) as f32,
        };
        at += row_h * lines;
    }
    Panel {
        area: Area {
            x: x as f32,
            y: y as f32,
            w: width as f32,
            h: height as f32,
        },
        title: card.title,
        caps: caps as f32,
        rows,
    }
}

/// The rows of a character's card: side, health, order and queue, group, stance, from the
/// world and from its `gm.overview` row.
fn character_rows(entity: &Entity, row: Option<&Value>, texts: &dyn Translate, card: &mut Card) {
    let t = |key: &str, args: &[(&str, Value)]| texts.text(key, args);
    let none = || t("gm.card.none", &[]);
    // The side: the row's team, else the behaviour's.
    let team = row
        .and_then(|r| r.get("team"))
        .and_then(Value::as_str)
        .or_else(|| entity.behaviour().map(|b| b.team.as_str()))
        .filter(|v| !v.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| t("gm.card.no_side", &[]));
    card.line("card:side", t("gm.card.side", &[]), team);
    let health = match entity.health() {
        Some(h) if h.max.is_finite() && h.max > 0.0 && h.current.is_finite() => t(
            "gm.card.health_value",
            &[
                ("current", json!(h.current.max(0.0).round())),
                ("max", json!(h.max.round())),
            ],
        ),
        _ => none(),
    };
    card.line("card:health", t("gm.card.health", &[]), health);
    // The order as the one who gave it calls it, from the world (live, not the badges' row
    // of the last ask), and how many wait behind it.
    let word_key = entity
        .behaviour()
        .map(crate::badges::order_key)
        .unwrap_or("gm.order_hold");
    card.line("card:order", t("gm.card.order", &[]), t(word_key, &[]));
    let waiting = entity.behaviour().map_or(0, |b| b.queue.len());
    card.line(
        "card:queue",
        t("gm.card.queue", &[]),
        if waiting > 0 {
            t("gm.waiting", &[("count", json!(waiting))])
        } else {
            none()
        },
    );
    let group = row
        .and_then(|r| r.get("group"))
        .and_then(Value::as_str)
        .or_else(|| crate::attributes::tagged(entity, crate::attributes::GROUP_TAG_PREFIX))
        .filter(|g| !g.is_empty())
        .map(str::to_string)
        .unwrap_or_else(none);
    card.line("card:group", t("gm.card.group", &[]), group);
    let stance = row
        .and_then(|r| r.get("stance"))
        .and_then(Value::as_str)
        .unwrap_or("stand");
    let stance_key = match stance {
        "crouch" => "gm.stance.crouch",
        "prone" => "gm.stance.prone",
        _ => "gm.stance.stand",
    };
    card.line("card:stance", t("gm.card.stance", &[]), t(stance_key, &[]));
}

impl Gm {
    /// The cursor's card in a picture of `size` pixels, at `pointer`: the ghost's while one
    /// is under the cursor, else what the pointer rests on and the preview's refusals; `None`
    /// when there is nothing to say (no pointer, a ghost over a panel or the sky, nothing
    /// under the pointer and no refusal). `caps` is the height of its text.
    pub(crate) fn cursor_card(
        &self,
        world: &World,
        size: [f64; 2],
        pointer: Option<[f64; 2]>,
        caps: f64,
        texts: &dyn Translate,
    ) -> Option<Panel> {
        let pointer = pointer?;
        if !(pointer[0].is_finite() && pointer[1].is_finite()) {
            return None;
        }
        let mut card = Card::default();
        if matches!(self.placing, Some(Placing::Ghost(_))) {
            self.ghost_card(&mut card, texts)?;
        } else {
            self.rested_card(world, pointer, &mut card, texts);
            self.refused_card(world, &mut card, texts);
        }
        if card.title.is_empty() && card.rows.is_empty() {
            return None;
        }
        Some(place_at_pointer(
            &self.screen.measure,
            card,
            size,
            pointer,
            caps,
        ))
    }

    /// The ghost's card: what is placed, how tall and how far turned, and from the moment the
    /// ghost is red why it cannot stand where it is. `None` while the ghost has no ground
    /// under it (the cursor is over a panel or the sky): then there is no card at all.
    fn ghost_card(&self, card: &mut Card, texts: &dyn Translate) -> Option<()> {
        let Some(Placing::Ghost(ghost)) = &self.placing else {
            return None;
        };
        ghost.at.as_ref()?;
        let prefab = self.prefabs.get(ghost.prefab)?;
        let name = if prefab.name.is_empty() {
            &prefab.id
        } else {
            &prefab.name
        };
        let height = texts.text(
            "gm.place.height",
            &[("height", json!(format!("{:.1}", prefab.height_m)))],
        );
        let heading = texts.text("gm.place.heading", &[("deg", json!(ghost.yaw_deg.round()))]);
        card.line("cursor", name.to_string(), format!("{height} · {heading}"));
        if let Some(why) = &ghost.blocked {
            card.warning(
                "cursor:why",
                texts.text("gm.place.blocked", &[("reason", json!(why.said_in(texts)))]),
            );
        }
        Some(())
    }

    /// What the pointer rests on: a character's badge (its name as the title, its rows), a
    /// group's badge (its name and how many it has), or a waypoint (its number and how it is
    /// moved and taken off).
    fn rested_card(
        &self,
        world: &World,
        pointer: [f64; 2],
        card: &mut Card,
        texts: &dyn Translate,
    ) {
        let t = |key: &str, args: &[(&str, Value)]| texts.text(key, args);
        match self.hovered() {
            Some(Subject::Character(id)) => {
                let Some(entity) = world.entity(EntityId(*id)) else {
                    return;
                };
                card.title = entity.name.clone();
                character_rows(entity, self.badge_row_of(EntityId(*id)), texts, card);
            }
            Some(Subject::Group(name)) => {
                let count = self
                    .badge_group_members(name)
                    .map_or(0, |g| g.members.len());
                card.title = name.clone();
                card.line(
                    "card:members",
                    t("gm.card.members_label", &[]),
                    t("gm.card.members", &[("count", json!(count))]),
                );
            }
            None => {
                let stop = crate::waypoints::under(
                    self.waypoint_chains(),
                    &self.camera.camera(),
                    self.size,
                    pointer,
                )
                .map(|(_, stop)| stop);
                if let Some(stop) = stop {
                    card.title = t("gm.card.waypoint", &[("n", json!(stop.order))]);
                    card.line("card:drag", t("gm.card.waypoint_drag", &[]), String::new());
                    card.line(
                        "card:remove",
                        t("gm.card.waypoint_remove", &[]),
                        String::new(),
                    );
                }
            }
        }
    }

    /// The refusals of the preview, in the `warning` role, each in the player's language by
    /// its kind: one line for every character when they are refused the same way, one per
    /// character when they are not (at most [`MAX_NAMED_REFUSALS`], then a count).
    fn refused_card(&self, world: &World, card: &mut Card, texts: &dyn Translate) {
        let Some(preview) = &self.preview else {
            return;
        };
        let t = |key: &str, args: &[(&str, Value)]| texts.text(key, args);
        let mut refused: Vec<(&Slot, String)> = Vec::new();
        for slot in &preview.slots {
            if slot.refused.is_some() {
                refused.push((slot, refusal_said(world, slot, texts)));
            }
        }
        let Some((first, said)) = refused
            .first()
            .map(|(slot, reason)| (*slot, reason.as_str()))
        else {
            return;
        };
        let same = refused
            .iter()
            .zip(refused.iter().skip(1))
            .all(|((_, a), (_, b))| a == b);
        if same {
            if refused.len() == 1 {
                card.warning(
                    "card:refused",
                    t(
                        "gm.card.refused",
                        &[("name", json!(first.name)), ("reason", json!(said))],
                    ),
                );
            } else {
                card.warning(
                    "card:refused",
                    t(
                        "gm.card.refused_all",
                        &[("count", json!(refused.len())), ("reason", json!(said))],
                    ),
                );
            }
            return;
        }
        for (slot, reason) in refused.iter().take(MAX_NAMED_REFUSALS) {
            card.warning(
                "card:refused",
                t(
                    "gm.card.refused",
                    &[("name", json!(slot.name)), ("reason", json!(reason))],
                ),
            );
        }
        let more = refused.len().saturating_sub(MAX_NAMED_REFUSALS);
        if more > 0 {
            card.line(
                "card:more",
                String::new(),
                t("gm.card.more", &[("count", json!(more))]),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
    use super::*;
    use gamecraft_project::locale::{Catalog, CatalogTexts};
    use gamecraft_render::menu::EguiMeasure;

    /// The engine's own strings in `lang`.
    fn texts(lang: &str) -> CatalogTexts {
        CatalogTexts {
            catalog: Catalog::engine(),
            lang: lang.to_string(),
        }
    }

    /// A slot refused with `reason`, at the origin.
    fn refused(reason: &str) -> Slot {
        Slot {
            id: EntityId(0),
            name: String::new(),
            at: DVec3::ZERO,
            way: Vec::new(),
            refused: Some(reason.to_string()),
            eta_s: None,
        }
    }

    #[test]
    fn a_refusal_is_told_by_its_kind_in_the_language_in_use() {
        // The navigation's own sentences, each by its kind.
        let cases: [(&str, bool, Refusal); 8] = [
            (
                "`from` and `to` are not connected for this agent: the search looked at 64 \
                 polygons in 3 tiles and came no nearer to `to` than 4.0 m. A wall separates \
                 them, or the tiles between are not walkable for this agent",
                false,
                Refusal::NoWay,
            ),
            (
                "the search looked at 4000 polygons without reaching `to`: it is far away or \
                 behind a long detour; ask for a path in legs",
                false,
                Refusal::NoWay,
            ),
            ("the path was lost on its way back", true, Refusal::NoWay),
            (
                "no way was planned for it; gm.overview says more",
                false,
                Refusal::NoWay,
            ),
            (
                "there is nothing walkable within 2 m of `to` for this agent: move it nearer",
                false,
                Refusal::NoGround,
            ),
            (
                // The same sentence for a place beyond the terrain: the world ends there.
                "there is nothing walkable within 2 m of `to` for this agent: move it nearer",
                true,
                Refusal::Outside,
            ),
            (
                "there is nothing walkable within 2 m of `from` for this agent: move it",
                true,
                Refusal::NoGroundUnder,
            ),
            (
                "something new the engine says: with a detail; and more",
                false,
                Refusal::Other("something new the engine says".into()),
            ),
        ];
        for (reason, beyond, kind) in cases {
            assert_eq!(Refusal::of(reason, beyond), kind, "{reason}");
        }
        // Each kind is a key of both of the engine's languages. A world without terrain has
        // nothing beyond it.
        let empty = World::new("Empty", 1);
        assert!(!beyond_ground(&empty, DVec3::new(1e6, 0.0, 1e6)));
        let said = |lang: &str, reason: &str| refusal_said(&empty, &refused(reason), &texts(lang));
        assert_eq!(
            said("en", "`from` and `to` are not connected"),
            "no way there"
        );
        assert_eq!(
            said("nl-BE", "`from` and `to` are not connected"),
            "geen weg ernaartoe"
        );
        assert_eq!(
            said("en", "there is nothing walkable within 2 m of `to`"),
            "no ground there"
        );
        assert_eq!(
            said("nl-BE", "there is nothing walkable within 2 m of `to`"),
            "geen begaanbare grond daar"
        );
        assert_eq!(
            said("en", "there is nothing walkable within 2 m of `from`"),
            "it stands on no walkable ground"
        );
        assert_eq!(
            said("nl-BE", "there is nothing walkable within 2 m of `from`"),
            "het staat op geen begaanbare grond"
        );
        // Outside the world: the terrain's square decides.
        let mut world = World::new("Ground", 1);
        world.terrain = Some(gamecraft_world::Terrain {
            size_m: 64.0,
            cell_m: 1.0,
            source: gamecraft_world::TerrainSource::Flat { height_m: 0.0 },
            ..Default::default()
        });
        assert!(!beyond_ground(&world, DVec3::new(31.0, 0.0, -32.0)));
        assert!(beyond_ground(&world, DVec3::new(32.1, 0.0, 0.0)));
        let mut off = refused("there is nothing walkable within 2 m of `to`");
        assert_eq!(
            refusal_said(&world, &off, &texts("en")),
            "no ground there",
            "inside the terrain"
        );
        off.at = DVec3::new(40.0, 0.0, 0.0);
        assert_eq!(
            refusal_said(&world, &off, &texts("en")),
            "outside the world"
        );
        assert_eq!(
            refusal_said(&world, &off, &texts("nl-BE")),
            "buiten de wereld"
        );
        // The line for all, in both languages.
        for (lang, line) in [
            ("en", "2 characters: no way there"),
            ("nl-BE", "2 personages: geen weg ernaartoe"),
        ] {
            let reason = texts(lang).text("gm.refusal.no_way", &[]);
            assert_eq!(
                texts(lang).text(
                    "gm.card.refused_all",
                    &[("count", json!(2)), ("reason", json!(reason))]
                ),
                line
            );
        }
        // A long unknown sentence is cut to a line's worth.
        let long = "x".repeat(100);
        assert_eq!(
            Refusal::of(&long, false),
            Refusal::Other(format!("{}…", "x".repeat(MAX_CARD_CHARS - 1)))
        );
    }

    /// A card of `rows` rows under `title` (empty: no title band).
    fn card_of(title: &str, rows: usize) -> Card {
        let mut card = Card {
            title: title.to_string(),
            rows: Vec::new(),
        };
        for k in 0..rows {
            card.line(&format!("card:{k}"), "health".into(), "80 of 100".into());
        }
        card
    }

    #[test]
    fn the_card_stays_inside_the_picture_whatever_the_pointer_and_the_rows() {
        // Beside and below the pointer in the middle; turned back at the edges so it stays
        // whole; never wider than its share of the picture, and never under the least
        // capitals; the pointer is never inside it, so the card takes no click. With a title
        // (a character's card) and without (a ghost's, a refusal's).
        for (title, rows) in [("Scout", 6), ("", 2), ("waypoint 2", 2)] {
            for pointer in [[480.0, 270.0], [955.0, 535.0], [2.0, 2.0], [958.0, 3.0]] {
                for caps in [9.0, 12.0, f64::NAN] {
                    let panel = place_at_pointer(
                        &EguiMeasure::default(),
                        card_of(title, rows),
                        [960.0, 540.0],
                        pointer,
                        caps,
                    );
                    let area = panel.area;
                    assert!(area.x >= 0.0 && area.y >= 0.0, "{area:?}");
                    assert!(
                        f64::from(area.x + area.w) <= 960.0 && f64::from(area.y + area.h) <= 540.0,
                        "{area:?}"
                    );
                    assert!(area.w > 0.0 && area.h > 0.0, "{area:?}");
                    assert!(f64::from(panel.caps) >= MIN_CAPS_PX);
                    assert!(
                        !(pointer[0] >= f64::from(area.x)
                            && pointer[0] <= f64::from(area.x + area.w)
                            && pointer[1] >= f64::from(area.y)
                            && pointer[1] <= f64::from(area.y + area.h)),
                        "{area:?} holds {pointer:?}"
                    );
                    assert_eq!(panel.rows.len(), rows);
                    assert_eq!(panel.title, title);
                    for row in &panel.rows {
                        assert!(row.area.h > 0.0 && row.area.w > 0.0, "{:?}", row.area);
                        assert!(
                            f64::from(row.area.x) >= f64::from(area.x)
                                && f64::from(row.area.x + row.area.w) <= f64::from(area.x + area.w)
                                && f64::from(row.area.y) >= f64::from(area.y)
                                && f64::from(row.area.y + row.area.h) <= f64::from(area.y + area.h),
                            "a row leaves the card: {:?} in {area:?}",
                            row.area
                        );
                    }
                }
            }
        }
        // In the middle of the picture: beside and below the pointer.
        let panel = place_at_pointer(
            &EguiMeasure::default(),
            card_of("Scout", 6),
            [960.0, 540.0],
            [480.0, 270.0],
            9.7,
        );
        assert!(f64::from(panel.area.x) > 480.0 && f64::from(panel.area.y) > 270.0);
        assert!(f64::from(panel.area.x) - 480.0 < 30.0);
        assert!(f64::from(panel.area.y) - 270.0 < 30.0);
    }
}
