//! The catalog of what the game master can place: the world's prefabs (a pack's prefabs are
//! the world's once it is opened, `prefab.list`) in groups by what they are, narrowed by the
//! search, laid out as a panel of rows at the left of the window ([`layout`]). The panel is
//! data ([`PanelFrame`]): the renderer draws its rectangles and the mode hit-tests the same
//! ones, so a click on a row picks the prefab of that row.

use crate::spawn::Prefab;
use gamecraft_render::inventory::Area;
use gamecraft_render::panel::{Panel, PanelFrame, PanelRow, PanelRowKind};
use gamecraft_world::{Component, Prefab as WorldPrefab, World};

/// The panel's place in the window, as shares of its width and height.
const LEFT: f64 = 0.012;
const TOP: f64 = 0.07;
/// The panel ends where the screen keeps its middle clear ([`crate::KEEP_CLEAR`], a
/// quarter of the width in), so it never covers the world the game master directs.
const WIDTH: f64 = 0.236;
const HEIGHT: f64 = 0.86;
/// The height of the capitals of a row, as a share of the window's height.
const CAPS: f64 = 0.02;
/// A row's height, the title's band and the padding at the sides, in capitals.
const ROW: f64 = 2.0;
const TITLE_BAND: f64 = 3.2;
const PAD: f64 = 0.7;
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
}

/// The catalog's panel in a window (or a picture) of `size` pixels: the search, then the
/// groups with their prefabs, as many rows as fit around the chosen one, then how many there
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
    let area = Area {
        x: (w * LEFT) as f32,
        y: (h * TOP) as f32,
        w: (w * WIDTH) as f32,
        h: (h * HEIGHT) as f32,
    };
    let row_area = |k: usize| Area {
        x: (w * LEFT + pad) as f32,
        y: (h * TOP + caps * TITLE_BAND + row_h * k as f64) as f32,
        w: (w * WIDTH - pad * 2.0) as f32,
        h: (row_h * 0.92) as f32,
    };
    // The rows of the whole list: a heading before the first prefab of each kind.
    let mut all: Vec<(String, String, String, PanelRowKind)> = Vec::new();
    let mut chosen_row = 0usize;
    let mut last_kind = None;
    for (at, &index) in shown.shown.iter().enumerate() {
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
            all.push((
                format!("kind:{}", prefab.kind.said()),
                prefab.kind.said().to_uppercase(),
                count.to_string(),
                PanelRowKind::Heading,
            ));
        }
        let chosen = match shown.placing {
            Some(placing) => placing == index,
            None => at == shown.highlight,
        };
        if chosen {
            chosen_row = all.len();
        }
        let label = if prefab.name.is_empty() || prefab.name == prefab.id {
            prefab.id.clone()
        } else {
            format!("{} ({})", prefab.name, prefab.id)
        };
        let detail = if prefab.instances > 0 {
            format!("x{}", prefab.instances)
        } else {
            String::new()
        };
        all.push((
            format!("{ROW_PREFAB}{}", prefab.id),
            label,
            detail,
            PanelRowKind::Choice { chosen },
        ));
    }
    // The rows that fit under the search and over the foot's line.
    let fit = ((h * HEIGHT - caps * TITLE_BAND - pad) / row_h).floor();
    let fit = if fit.is_finite() && fit > 3.0 {
        (fit as usize).saturating_sub(2)
    } else {
        1
    };
    let first = chosen_row
        .saturating_sub(fit / 2)
        .min(all.len().saturating_sub(fit));
    let mut rows = vec![PanelRow {
        id: "search".into(),
        area: row_area(0),
        text: if shown.placing.is_some() {
            "Click the ground to place".to_string()
        } else {
            format!("Search: {}_", shown.query)
        },
        detail: String::new(),
        kind: if shown.placing.is_some() {
            PanelRowKind::Line
        } else {
            PanelRowKind::Field
        },
    }];
    for (k, (id, text, detail, kind)) in all.into_iter().skip(first).take(fit).enumerate() {
        rows.push(PanelRow {
            id,
            area: row_area(k + 1),
            text,
            detail,
            kind,
        });
    }
    rows.push(PanelRow {
        id: "count".into(),
        area: row_area(fit + 1),
        text: if shown.shown.is_empty() {
            "Nothing matches the search".to_string()
        } else {
            format!("{} of {}", shown.shown.len(), shown.list.len())
        },
        detail: String::new(),
        kind: PanelRowKind::Line,
    });
    Some(PanelFrame {
        panels: vec![Panel {
            area,
            title: "Place".into(),
            caps: caps as f32,
            rows,
        }],
        pointer: pointer.map(|[x, y]| [x as f32, y as f32]),
    })
}

/// The id of the prefab a row names, when it names one.
pub fn prefab_of(row: &PanelRow) -> Option<&str> {
    row.id.strip_prefix(ROW_PREFAB)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prefab(id: &str, kind: Kind) -> Prefab {
        Prefab {
            id: id.into(),
            name: id.into(),
            instances: 0,
            radius_m: 0.5,
            height_m: 2.0,
            kind,
            tags: Vec::new(),
        }
    }

    #[test]
    fn the_panel_groups_by_kind_and_a_row_is_hit_where_it_is_drawn() {
        let list = vec![
            prefab("crate", Kind::Objects),
            prefab("soldier", Kind::Characters),
            prefab("wall", Kind::Objects),
        ];
        let shown = grouped(&list, vec![0, 1, 2]);
        assert_eq!(shown, [1, 0, 2], "characters first, then the objects");
        let frame = layout(
            &Shown {
                list: &list,
                shown: &shown,
                query: "",
                highlight: 1,
                placing: None,
            },
            [960.0, 540.0],
            None,
        )
        .unwrap();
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
        let row = frame.row("prefab:crate").unwrap();
        assert_eq!(row.kind, PanelRowKind::Choice { chosen: true });
        let hit = frame.hit(row.area.centre()).unwrap();
        assert_eq!(prefab_of(hit), Some("crate"));
        // A heading and the search take no click; the panel still covers them.
        let heading = frame.row("kind:Objects").unwrap().area.centre();
        assert!(frame.hit(heading).is_none());
        assert!(frame.covers(heading));
        assert!(!frame.covers([900.0, 300.0]), "the world beside the panel");
        // The same panel at twice the size: the same row under twice the point.
        let big = layout(
            &Shown {
                list: &list,
                shown: &shown,
                query: "",
                highlight: 1,
                placing: None,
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
    }

    #[test]
    fn a_long_list_shows_the_rows_round_the_chosen_one_and_no_size_gives_no_panel() {
        let list: Vec<Prefab> = (0..200)
            .map(|i| prefab(&format!("p{i:03}"), Kind::Objects))
            .collect();
        let shown: Vec<usize> = (0..200).collect();
        let at = |highlight: usize| {
            layout(
                &Shown {
                    list: &list,
                    shown: &shown,
                    query: "p",
                    highlight,
                    placing: None,
                },
                [960.0, 540.0],
                None,
            )
            .unwrap()
        };
        let frame = at(150);
        let panel = &frame.panels[0];
        assert!(
            panel.rows.len() < 40,
            "only what fits: {}",
            panel.rows.len()
        );
        assert!(frame.row("prefab:p150").is_some());
        assert!(frame.row("prefab:p000").is_none());
        for row in &panel.rows {
            assert!(row.area.y + row.area.h <= panel.area.y + panel.area.h + 0.5);
        }
        assert!(at(0).row("prefab:p000").is_some());
        assert!(at(199).row("prefab:p199").is_some());
        for size in [[0.0, 540.0], [f64::NAN, 540.0], [960.0, f64::INFINITY]] {
            assert!(
                layout(
                    &Shown {
                        list: &list,
                        shown: &shown,
                        query: "",
                        highlight: usize::MAX,
                        placing: Some(usize::MAX),
                    },
                    size,
                    None
                )
                .is_none()
            );
        }
    }
}
