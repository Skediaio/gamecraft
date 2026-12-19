//! The catalog of what the game master can place: the world's prefabs (a pack's prefabs are
//! the world's once it is opened, `prefab.list`) in groups by what they are, narrowed by the
//! search, laid out as a panel of **tiles** at the left of the window ([`layout`]): a square
//! picture of the prefab with its name under it and the count of its instances in a corner,
//! four or five across, the groups as headings (`docs/design/game-master-ui.md`, §5). Until a
//! picture is there a tile shows the glyph of its kind. The panel is data ([`PanelFrame`]): the
//! renderer draws its rectangles and the mode hit-tests the same ones, so a click on a tile
//! picks the prefab of that tile; the window fills the picture in from its own cache, by
//! prefab and content hash (`Prefab::content`).

use crate::spawn::Prefab;
use gamecraft_project::locale::Translate;
use gamecraft_render::inventory::Area;
use gamecraft_render::menu::Measure;
use gamecraft_render::panel::{Panel, PanelFrame, PanelRow, PanelRowKind, TileGlyph};
use gamecraft_world::{Component, Prefab as WorldPrefab, World};

/// The panel's place in the window, as shares of its width and height.
const LEFT: f64 = 0.012;
const TOP: f64 = 0.07;
/// The panel ends where the screen keeps its middle clear ([`crate::KEEP_CLEAR`], a
/// quarter of the width in), so it never covers the world the game master directs.
const WIDTH: f64 = 0.236;
/// The tallest the panel is, as a share of the window's height; it is as short as its tiles.
const HEIGHT: f64 = 0.86;
/// The height of the capitals of a row, as a share of the window's height.
const CAPS: f64 = 0.02;
/// A row's height (the search, a heading, the foot), the title's band and the padding at the
/// sides, in capitals.
const ROW: f64 = 2.0;
const TITLE_BAND: f64 = 3.2;
const PAD: f64 = 0.7;
/// A tile's cell is a share of the panel's inner width: at most [`TILE_ACROSS_MAX`] across, and
/// never narrower than [`TILE_MIN_CAPS`] capitals. Between two tiles a gap, and under the
/// picture its name, in capitals.
const TILE_ACROSS_MAX: usize = 5;
const TILE_MIN_CAPS: f64 = 4.6;
const TILE_GAP: f64 = 0.5;
const TILE_NAME: f64 = 1.4;
/// The prefix of a row's id that names a prefab.
pub const ROW_PREFAB: &str = "prefab:";
/// Levels of prefabs inside prefabs the kind is looked for in.
const NESTING: usize = 4;

/// What a prefab is, as the catalog groups it: the first of these its components (or its
/// children's) make it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    /// It drives: a `vehicle` (with whoever sits in it).
    Vehicles,
    /// It walks: a `character`.
    Characters,
    /// It is carried or holds things: an `item`, a `magazine`, a `container`.
    Items,
    /// It stands there: a `model` or a `shape`.
    Objects,
    /// It lights: a `light` or a `glow`.
    Lights,
    /// It marks a place: a `zone`, an `audio_zone`.
    Zones,
    /// Anything else.
    Other,
}

impl Kind {
    /// Every kind, in the catalog's order.
    pub const ALL: [Kind; 7] = [
        Kind::Vehicles,
        Kind::Characters,
        Kind::Items,
        Kind::Objects,
        Kind::Lights,
        Kind::Zones,
        Kind::Other,
    ];

    /// The group's heading.
    pub const fn said(self) -> &'static str {
        match self {
            Kind::Characters => "Characters",
            Kind::Vehicles => "Vehicles",
            Kind::Items => "Items",
            Kind::Objects => "Objects",
            Kind::Lights => "Lights",
            Kind::Zones => "Zones",
            Kind::Other => "Other",
        }
    }

    /// The key of the group's heading in the language in use.
    pub const fn key(self) -> &'static str {
        match self {
            Kind::Characters => "gm.kind.characters",
            Kind::Vehicles => "gm.kind.vehicles",
            Kind::Items => "gm.kind.items",
            Kind::Objects => "gm.kind.objects",
            Kind::Lights => "gm.kind.lights",
            Kind::Zones => "gm.kind.zones",
            Kind::Other => "gm.kind.other",
        }
    }

    /// The glyph a tile shows until the prefab's picture is there.
    pub const fn glyph(self) -> TileGlyph {
        match self {
            Kind::Vehicles => TileGlyph::Vehicle,
            Kind::Characters => TileGlyph::Figure,
            Kind::Items => TileGlyph::Crate,
            Kind::Objects => TileGlyph::Cube,
            Kind::Lights => TileGlyph::Lamp,
            Kind::Zones => TileGlyph::Flag,
            Kind::Other => TileGlyph::Dot,
        }
    }

    /// The kind one component makes a prefab, if it says anything.
    fn of_component(component: &Component) -> Option<Kind> {
        Some(match component {
            Component::Character(_) => Kind::Characters,
            Component::Vehicle(_) => Kind::Vehicles,
            Component::Item(_) | Component::Magazine(_) | Component::Container(_) => Kind::Items,
            Component::Model(_) | Component::Shape(_) => Kind::Objects,
            Component::Light(_) | Component::Glow(_) => Kind::Lights,
            Component::Zone(_) | Component::AudioZone(_) => Kind::Zones,
            _ => return None,
        })
    }
}

/// The kind of `prefab`: the first kind (in [`Kind::ALL`]'s order) any of its components or
/// of its children's makes it, `depth` levels of prefabs inside prefabs deep.
pub fn kind_of(world: &World, prefab: &WorldPrefab, depth: usize) -> Kind {
    let mut best = prefab
        .components
        .iter()
        .filter_map(Kind::of_component)
        .min()
        .unwrap_or(Kind::Other);
    for child in &prefab.children {
        if let Some(kind) = child.components.iter().filter_map(Kind::of_component).min() {
            best = best.min(kind);
        }
        if depth < NESTING
            && let Some(nested) = child.prefab.as_deref().and_then(|id| world.prefab(id))
        {
            best = best.min(kind_of(world, nested, depth + 1));
        }
    }
    best
}

/// The tags an instance of `prefab` gets (its `tags` component).
pub fn tags_of(prefab: &WorldPrefab) -> Vec<String> {
    prefab
        .components
        .iter()
        .find_map(|c| match c {
            Component::Tags(tags) => Some(tags.tags.clone()),
            _ => None,
        })
        .unwrap_or_default()
}

/// The indexes `shown` in the catalog's order: by kind, each kind in the list's order.
pub fn grouped(list: &[Prefab], shown: Vec<usize>) -> Vec<usize> {
    let mut out = shown;
    out.sort_by_key(|&i| (list.get(i).map_or(Kind::Other, |p| p.kind), i));
    out
}

/// What the panel shows.
pub struct Shown<'a> {
    /// Every prefab of the list.
    pub list: &'a [Prefab],
    /// Those the search leaves, as indexes, in the catalog's order ([`grouped`]).
    pub shown: &'a [usize],
    /// The search as typed.
    pub query: &'a str,
    /// Which of `shown` the keys chose.
    pub highlight: usize,
    /// The prefab whose ghost is under the cursor, as an index; `None` while choosing.
    pub placing: Option<usize>,
    /// The language in use, for the panel's own words.
    pub texts: &'a dyn Translate,
    /// The fonts the panel's words are measured with, as the painter draws them.
    pub measure: &'a dyn Measure,
}

/// How many tiles are laid across the panel when its inner width is `inner_w` and its capitals
/// are `caps` pixels: as many as fit that are not narrower than [`TILE_MIN_CAPS`] capitals,
/// at most [`TILE_ACROSS_MAX`], and one at least.
pub fn across(inner_w: f64, caps: f64) -> usize {
    if !(inner_w.is_finite() && caps.is_finite() && inner_w > 0.0 && caps > 0.0) {
        return 1;
    }
    let fit = (inner_w / (caps * TILE_MIN_CAPS)).floor();
    if !fit.is_finite() || fit < 1.0 {
        1
    } else {
        (fit as usize).clamp(1, TILE_ACROSS_MAX)
    }
}

/// One line of the panel under the search: a group's heading, a row of tiles, or the foot.
struct Line {
    height: f64,
    what: Liner,
}

enum Liner {
    Heading { kind: Kind, count: usize },
    Tiles(Vec<(usize, bool)>),
    Foot,
}

/// The catalog's panel in a window (or a picture) of `size` pixels: the search, then the
/// groups with their tiles, as many lines as fit around the chosen tile, then how many there
/// are. Every measure is a share of `size`, so the panel of the picture and that of the
/// window's own pixels are the same panel. `None` for a size that is not one.
pub fn layout(shown: &Shown<'_>, size: [f64; 2], pointer: Option<[f64; 2]>) -> Option<PanelFrame> {
    let [w, h] = size;
    if !(w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0) {
        return None;
    }
    let caps = (h * CAPS).max(crate::screen::MIN_CAPS_PX);
    let row_h = caps * ROW;
    let pad = caps * PAD;
    let t = shown.texts;
    let inner_w = w * WIDTH - pad * 2.0;
    let across = across(inner_w, caps);
    let pitch = inner_w / across as f64;
    let side = (pitch - caps * TILE_GAP).max(caps);
    // A tile is its picture, its name's lines (as the font draws them, wrapped whole:
    // [`gamecraft_render::panel::tile_name_lines`]) and a gap; a row of tiles is as tall as
    // its tallest.
    let tile_height = |name: &str| {
        side + caps
            * TILE_NAME
            * gamecraft_render::panel::tile_name_lines(
                shown.measure,
                side as f32,
                caps as f32,
                name,
            ) as f64
            + caps * TILE_GAP
    };
    // The lines of the whole list: a heading before the first prefab of each kind, then its
    // tiles, `across` to a line.
    let mut lines: Vec<Line> = Vec::new();
    let mut chosen_line = 0usize;
    let mut last_kind = None;
    for &index in shown.shown {
        let Some(prefab) = shown.list.get(index) else {
            continue;
        };
        if last_kind != Some(prefab.kind) {
            last_kind = Some(prefab.kind);
            let count = shown
                .shown
                .iter()
                .filter(|&&i| shown.list.get(i).is_some_and(|p| p.kind == prefab.kind))
                .count();
            lines.push(Line {
                height: row_h,
                what: Liner::Heading {
                    kind: prefab.kind,
                    count,
                },
            });
        }
        let chosen = match shown.placing {
            Some(placing) => placing == index,
            None => false,
        };
        let highlighted =
            shown.highlight < shown.shown.len() && shown.shown.get(shown.highlight) == Some(&index);
        let chosen = chosen || (shown.placing.is_none() && highlighted);
        let starts = !matches!(
            lines.last(),
            Some(Line {
                what: Liner::Tiles(tiles),
                ..
            }) if tiles.len() < across
        );
        if starts {
            lines.push(Line {
                height: 0.0,
                what: Liner::Tiles(Vec::new()),
            });
        }
        if let Some(Line { height, .. }) = lines.last_mut() {
            *height = (*height).max(tile_height(name_of(prefab)));
        }
        if let Some(Line {
            what: Liner::Tiles(tiles),
            ..
        }) = lines.last_mut()
        {
            tiles.push((index, chosen));
            if chosen {
                chosen_line = lines.len() - 1;
            }
        }
    }
    lines.push(Line {
        height: row_h,
        what: Liner::Foot,
    });
    // The search's row: a field is one line; the hint under a placing is as many as its
    // words take (the panel's width is a share of the picture's), shown whole.
    let search_text = if shown.placing.is_some() {
        t.text("gm.catalog.click", &[])
    } else {
        t.text(
            "gm.catalog.search",
            &[("query", serde_json::json!(shown.query))],
        )
    };
    let search_lines = if shown.placing.is_some() {
        gamecraft_render::panel::line_lines(
            shown.measure,
            (inner_w - caps * 0.84) as f32,
            caps as f32,
            &search_text,
            "",
        )
        .max(1)
    } else {
        1
    };
    let search_h = row_h * search_lines as f64;
    // The lines that fit under the search, round the chosen one (the foot is the last of
    // them): upward from it first, then on downward while there is room.
    let most = h * HEIGHT - caps * TITLE_BAND - search_h - pad;
    let fits = |first: usize, last: usize| -> bool {
        lines
            .get(first..=last)
            .is_some_and(|window| window.iter().map(|l| l.height).sum::<f64>() <= most)
    };
    let mut first = chosen_line.min(lines.len().saturating_sub(1));
    let mut last = first;
    while first > 0 && fits(first - 1, last) {
        first -= 1;
    }
    while last + 1 < lines.len() && fits(first, last + 1) {
        last += 1;
    }
    let shown_height = lines
        .get(first..=last)
        .map_or(0.0, |window| window.iter().map(|l| l.height).sum::<f64>());
    let panel_h = caps * TITLE_BAND + search_h + shown_height + pad;
    let area = Area {
        x: (w * LEFT) as f32,
        y: (h * TOP) as f32,
        w: (w * WIDTH) as f32,
        h: panel_h as f32,
    };
    let row_area = |y: f64| Area {
        x: (w * LEFT + pad) as f32,
        y: y as f32,
        w: inner_w as f32,
        h: (row_h * 0.92) as f32,
    };
    let mut y = h * TOP + caps * TITLE_BAND;
    let search_area = Area {
        h: (row_h * 0.92 * search_lines as f64) as f32,
        ..row_area(y)
    };
    let mut rows = vec![PanelRow {
        id: "search".into(),
        area: search_area,
        text: search_text,
        detail: String::new(),
        kind: if shown.placing.is_some() {
            PanelRowKind::Line
        } else {
            PanelRowKind::Field
        },
    }];
    y += search_h;
    for line in lines.into_iter().skip(first).take(last - first + 1) {
        match line.what {
            Liner::Heading { kind, count } => {
                rows.push(PanelRow {
                    id: format!("kind:{}", kind.said()),
                    area: row_area(y),
                    text: t.text(kind.key(), &[]).to_uppercase(),
                    detail: count.to_string(),
                    kind: PanelRowKind::Heading,
                });
                y += row_h;
            }
            Liner::Tiles(tiles) => {
                for (col, (index, chosen)) in tiles.into_iter().enumerate() {
                    let Some(prefab) = shown.list.get(index) else {
                        continue;
                    };
                    let x = w * LEFT + pad + pitch * col as f64;
                    rows.push(PanelRow {
                        id: format!("{ROW_PREFAB}{}", prefab.id),
                        area: Area {
                            x: x as f32,
                            y: y as f32,
                            w: side as f32,
                            h: (tile_height(name_of(prefab)) - caps * TILE_GAP) as f32,
                        },
                        text: name_of(prefab).to_owned(),
                        detail: if prefab.instances > 0 {
                            t.text(
                                "gm.catalog.count",
                                &[("count", serde_json::json!(prefab.instances))],
                            )
                        } else {
                            String::new()
                        },
                        kind: PanelRowKind::Tile {
                            // The window fills the picture in from its cache.
                            image: String::new(),
                            glyph: prefab.kind.glyph(),
                            chosen,
                        },
                    });
                }
                y += line.height;
            }
            Liner::Foot => {
                rows.push(PanelRow {
                    id: "count".into(),
                    area: row_area(y),
                    text: if shown.shown.is_empty() {
                        t.text("gm.catalog.none", &[])
                    } else {
                        t.text(
                            "gm.catalog.shown",
                            &[
                                ("shown", serde_json::json!(shown.shown.len())),
                                ("total", serde_json::json!(shown.list.len())),
                            ],
                        )
                    },
                    detail: String::new(),
                    kind: PanelRowKind::Line,
                });
            }
        }
    }
    Some(PanelFrame {
        panels: vec![Panel {
            area,
            title: t.text("gm.catalog.title", &[]),
            caps: caps as f32,
            rows,
        }],
        pointer: pointer.map(|[x, y]| [x as f32, y as f32]),
    })
}

/// What a tile says of a prefab: its name, or its id while it has none.
fn name_of(prefab: &Prefab) -> &str {
    if prefab.name.is_empty() {
        &prefab.id
    } else {
        &prefab.name
    }
}

/// The id of the prefab a row names, when it names one.
pub fn prefab_of(row: &PanelRow) -> Option<&str> {
    row.id.strip_prefix(ROW_PREFAB)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_engine::Session;
    use gamecraft_render::menu::EguiMeasure;
    use serde_json::json;

    fn prefab(id: &str, kind: Kind) -> Prefab {
        Prefab {
            id: id.into(),
            name: id.into(),
            instances: 0,
            radius_m: 0.5,
            height_m: 2.0,
            kind,
            tags: Vec::new(),
            content: 0,
            box_half: None,
        }
    }

    fn three() -> Vec<Prefab> {
        vec![
            prefab("crate", Kind::Objects),
            prefab("soldier", Kind::Characters),
            prefab("wall", Kind::Objects),
        ]
    }

    #[test]
    fn the_panel_groups_by_kind_in_tiles_and_a_tile_is_hit_where_it_is_drawn() {
        let mut session = Session::new(World::new("test", 1));
        let list = three();
        let shown = grouped(&list, vec![0, 1, 2]);
        assert_eq!(shown, [1, 0, 2], "characters first, then the objects");
        let lay = |session: &Session| {
            layout(
                &Shown {
                    measure: &EguiMeasure::default(),
                    list: &list,
                    shown: &shown,
                    query: "",
                    highlight: 1,
                    placing: None,
                    texts: &session.texts(),
                },
                [960.0, 540.0],
                None,
            )
            .unwrap()
        };
        let frame = lay(&session);
        let ids: Vec<&str> = frame.panels[0].rows.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "search",
                "kind:Characters",
                "prefab:soldier",
                "kind:Objects",
                "prefab:crate",
                "prefab:wall",
                "count"
            ]
        );
        let panel = &frame.panels[0];
        assert_eq!(panel.title, "Place");
        let row = frame.row("prefab:crate").unwrap();
        assert_eq!(
            row.kind,
            PanelRowKind::Tile {
                image: String::new(),
                glyph: TileGlyph::Cube,
                chosen: true
            }
        );
        assert_eq!(row.text, "crate", "its name under the picture");
        let soldier = frame.row("prefab:soldier").unwrap();
        assert!(matches!(
            soldier.kind,
            PanelRowKind::Tile {
                glyph: TileGlyph::Figure,
                chosen: false,
                ..
            }
        ));
        // The objects are side by side on one line, each under its group's heading.
        let wall = frame.row("prefab:wall").unwrap();
        assert_eq!(row.area.y, wall.area.y);
        assert!(row.area.x < wall.area.x);
        assert!(soldier.area.y < row.area.y);
        let hit = frame.hit(row.area.centre()).unwrap();
        assert_eq!(prefab_of(hit), Some("crate"));
        assert_eq!(
            prefab_of(frame.hit(wall.area.centre()).unwrap()),
            Some("wall"),
            "a click on a tile takes that prefab"
        );
        // A heading and the search take no click; the panel still covers them.
        let heading = frame.row("kind:Objects").unwrap().area.centre();
        assert!(frame.hit(heading).is_none());
        assert!(frame.covers(heading));
        assert!(!frame.covers([900.0, 300.0]), "the world beside the panel");
        // Three tiles: the panel is as short as they are, not a mostly empty column.
        assert!(
            f64::from(panel.area.h) < 540.0 * HEIGHT * 0.6,
            "{}",
            panel.area.h
        );
        for row in &panel.rows {
            assert!(
                row.area.y + row.area.h <= panel.area.y + panel.area.h + 0.5,
                "{}",
                row.id
            );
        }
        // The same panel at twice the size: the same tile under twice the point.
        let big = layout(
            &Shown {
                measure: &EguiMeasure::default(),
                list: &list,
                shown: &shown,
                query: "",
                highlight: 1,
                placing: None,
                texts: &session.texts(),
            },
            [1920.0, 1080.0],
            None,
        )
        .unwrap();
        let [x, y] = row.area.centre();
        assert_eq!(
            prefab_of(big.hit([x * 2.0, y * 2.0]).unwrap()),
            Some("crate")
        );
        // In Flemish Dutch every word of the panel is Flemish.
        session
            .run(
                "ui.setting",
                &json!({"lang": "nl-BE", "ui_scale": 1.0, "palette": "default", "reduce_motion": false}),
            )
            .unwrap();
        let frame = lay(&session);
        let words: Vec<&str> = frame.panels[0]
            .rows
            .iter()
            .map(|r| r.text.as_str())
            .collect();
        assert_eq!(words[0], "Zoeken: _");
        assert_eq!(words[1], "PERSONAGES");
        assert_eq!(frame.panels[0].title, "Plaatsen");
    }

    #[test]
    fn a_long_list_shows_the_tiles_round_the_chosen_one_and_no_size_gives_no_panel() {
        let session = Session::new(World::new("test", 1));
        let list: Vec<Prefab> = (0..200)
            .map(|i| prefab(&format!("p{i:03}"), Kind::Objects))
            .collect();
        let shown: Vec<usize> = (0..200).collect();
        let at = |highlight: usize, placing: Option<usize>| {
            layout(
                &Shown {
                    measure: &EguiMeasure::default(),
                    list: &list,
                    shown: &shown,
                    query: "p",
                    highlight,
                    placing,
                    texts: &session.texts(),
                },
                [960.0, 540.0],
                None,
            )
            .unwrap()
        };
        let frame = at(150, None);
        let panel = &frame.panels[0];
        assert!(
            panel.rows.len() < 40,
            "only what fits: {}",
            panel.rows.len()
        );
        let chosen = frame.row("prefab:p150").unwrap();
        assert!(matches!(
            chosen.kind,
            PanelRowKind::Tile { chosen: true, .. }
        ));
        assert!(frame.row("prefab:p000").is_none());
        for row in &panel.rows {
            assert!(
                row.area.y + row.area.h <= panel.area.y + panel.area.h + 0.5,
                "{}",
                row.id
            );
            assert!(
                row.area.x + row.area.w <= panel.area.x + panel.area.w + 0.5,
                "{}",
                row.id
            );
        }
        assert!(f64::from(panel.area.h) <= 540.0 * HEIGHT + 0.5);
        assert!(at(0, None).row("prefab:p000").is_some());
        assert!(at(199, None).row("prefab:p199").is_some());
        // With a ghost under the cursor its tile is the chosen one, wherever the keys stand.
        let ghost = at(0, Some(150));
        let tile = ghost.row("prefab:p150").unwrap();
        assert!(matches!(tile.kind, PanelRowKind::Tile { chosen: true, .. }));
        assert!(
            ghost.row("prefab:p000").is_none(),
            "the tiles before the chosen one's line are scrolled out"
        );
        assert!(matches!(
            ghost.row("prefab:p149").unwrap().kind,
            PanelRowKind::Tile { chosen: false, .. }
        ));
        assert_eq!(
            ghost.row("search").unwrap().text,
            "Click the ground to place"
        );
        // A search nothing matches: the foot says so, and there is no tile.
        let none = layout(
            &Shown {
                measure: &EguiMeasure::default(),
                list: &list,
                shown: &[],
                query: "zzz",
                highlight: 0,
                placing: None,
                texts: &session.texts(),
            },
            [960.0, 540.0],
            None,
        )
        .unwrap();
        assert_eq!(none.panels[0].rows.len(), 2);
        assert_eq!(
            none.row("count").unwrap().text,
            "Nothing matches the search"
        );
        // Tiles whose prefab carries instances say how many.
        let mut placed = three();
        placed[0].instances = 3;
        let frame = layout(
            &Shown {
                measure: &EguiMeasure::default(),
                list: &placed,
                shown: &grouped(&placed, vec![0, 1, 2]),
                query: "",
                highlight: 0,
                placing: None,
                texts: &session.texts(),
            },
            [960.0, 540.0],
            None,
        )
        .unwrap();
        assert_eq!(frame.row("prefab:crate").unwrap().detail, "x3");
        for size in [[0.0, 540.0], [f64::NAN, 540.0], [960.0, f64::INFINITY]] {
            assert!(
                layout(
                    &Shown {
                        measure: &EguiMeasure::default(),
                        list: &list,
                        shown: &shown,
                        query: "",
                        highlight: usize::MAX,
                        placing: Some(usize::MAX),
                        texts: &session.texts(),
                    },
                    size,
                    None
                )
                .is_none()
            );
        }
    }

    #[test]
    fn four_or_five_tiles_across_the_panel_however_big_the_window() {
        let caps = |h: f64| (h * CAPS).max(crate::screen::MIN_CAPS_PX);
        let inner = |w: f64, caps: f64| w * WIDTH - caps * PAD * 2.0;
        for w in [960.0, 1280.0, 1920.0, 2560.0] {
            let n = across(inner(w, caps(w * 9.0 / 16.0)), caps(w * 9.0 / 16.0));
            assert!((4..=5).contains(&n), "{w} px wide: {n} across");
        }
        assert_eq!(across(inner(640.0, caps(360.0)), caps(360.0)), 3);
        assert_eq!(across(0.0, 10.0), 1);
        assert_eq!(across(100.0, f64::NAN), 1);
    }
}
