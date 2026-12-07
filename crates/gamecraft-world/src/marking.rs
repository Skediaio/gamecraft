//! Road markings: the kinds of marking there are, and what a road's `markings` name of them.
//!
//! A **kind** ([`MarkingKind`]) is what a marking looks like: a solid line or dashes of a
//! length and a gap ([`MarkingPattern`]), how wide, where across the road ([`MarkingFrom`]: an
//! offset from the centre line or from an edge), in a colour or showing an image of the pack,
//! with optional wear. The engine ships a few general kinds ([`default_marking_kinds`]): a
//! centre line, a dashed centre line, a dashed lane divider and two edge lines. A pack defines
//! more, or replaces one by its id, in `markings.json` (`gamecraft_project`): what one
//! country's roads look like is a pack's, not the engine's (AGENTS.md rule 16).
//!
//! A road's `markings` are a list of [`RoadMarking`]: a kind by id, with the road's own place
//! (`offset_m`) and stretch (`from_m`, `to_m`) where they differ from the kind's. The paint is
//! derived ([`crate::Road::drape_markings`]): pieces on the road's surface, rebuilt from the
//! road, its markings and the kinds there are, never stored, and outside the state hash, as a
//! picture only.
//!
//! The kinds the host hands over are kept by the world ([`crate::World::set_marking_catalog`]),
//! as the ammunition catalog is: data of the pack, never written to the file.

use crate::error::Ctx;
use crate::limits::{
    MARKING_ID_CHARS, MARKING_KINDS_MAX, MARKING_LENGTH_MAX_M, MARKING_LENGTH_MIN_M,
    MARKING_STOP_MAX_M, MARKING_WIDTH_MAX_M, MARKING_WIDTH_MIN_M, ROAD_MARKINGS_MAX,
    ROAD_WIDTH_MAX_M,
};
use crate::{MAX_ASSET_PATH_CHARS, WorldError, is_image_path};
use gamecraft_math::noise::value2;
use serde::{Deserialize, Serialize};

/// The width of the engine's own kinds' lines, metres.
pub const DEFAULT_MARKING_WIDTH_M: f64 = 0.12;
/// How far the engine's own edge lines lie inside the road's edges, metres.
pub const DEFAULT_MARKING_EDGE_IN_M: f64 = 0.3;
/// White road paint, linear RGB.
pub const MARKING_WHITE: [f32; 3] = [0.8, 0.8, 0.78];

/// How a marking runs along the road: dashes of `dash_m` metres with `gap_m` metres between
/// them. A kind without a pattern is one unbroken line.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MarkingPattern {
    /// The length of one dash, metres, 0.05 to 1000.
    pub dash_m: f64,
    /// The length of the gap between two dashes, metres, 0.05 to 1000.
    pub gap_m: f64,
}

/// Where a marking's `offset_m` is measured from, looking along the road's points: from the
/// centre line, or inward from the left or the right edge.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MarkingFrom {
    /// The centre line; `offset_m` is positive towards the right edge.
    #[default]
    Centre,
    /// The left edge; `offset_m` goes inward.
    Left,
    /// The right edge; `offset_m` goes inward.
    Right,
}

impl MarkingFrom {
    /// All three, in the order the engine lists them.
    pub const ALL: [MarkingFrom; 3] = [MarkingFrom::Centre, MarkingFrom::Left, MarkingFrom::Right];

    /// The name as in JSON.
    pub fn name(self) -> &'static str {
        match self {
            MarkingFrom::Centre => "centre",
            MarkingFrom::Left => "left",
            MarkingFrom::Right => "right",
        }
    }
}

/// Wear of a marking's paint: gone in patches along the line.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MarkingWear {
    /// How much of the paint is gone, 0 to 1: of every patch a share `strength` is left out
    /// (a tenth stays at 1). About 0.2 for a used road.
    pub strength: f64,
    /// The length of a patch along the line, metres, 0.05 to 1000.
    pub scale_m: f64,
}

/// A kind of road marking: what a pack's `markings.json` defines and a road's `markings` name
/// by id.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MarkingKind {
    /// Its id, 1 to 64 ASCII letters, digits, `-` and `_`: what a road's `markings` name. A
    /// pack's kind of the id of one of the engine's own replaces it.
    pub id: String,
    /// Its name for people, at most 200 characters; the id when left out. Not written then.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// Dashes; left out, one unbroken line. Not written when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pattern: Option<MarkingPattern>,
    /// The width of the line, metres, 0.02 to 2. Default 0.12.
    #[serde(default = "default_width")]
    pub width_m: f64,
    /// Where the line lies across the road: metres from [`Self::offset_from`], positive
    /// towards the right edge (looking along the road's points) from the centre, inward from
    /// an edge. -200 to 200. Default 0: the centre line. Not written when 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub offset_m: f64,
    /// What `offset_m` is measured from. Default `centre`; not written then.
    #[serde(default, skip_serializing_if = "is_centre")]
    pub offset_from: MarkingFrom,
    /// Linear RGB of the paint, each 0 to 1; with an `image`, the tint it is shown with.
    /// Default white. Not written when white.
    #[serde(default = "white", skip_serializing_if = "is_white")]
    pub color: [f32; 3],
    /// An image of the pack's `assets/` folder (PNG or JPEG, an asset with its own licence
    /// record) shown on each piece of the marking, cut out where it is transparent: its top
    /// edge ahead, along the road. Left out, the flat `color`. Not written when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    /// How long the image is along an unbroken line, metres, 0.05 to 1000: it repeats every
    /// `length_m` (left out: the line's width). A dash shows the image once, over the dash.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length_m: Option<f64>,
    /// Wear: patches of the paint gone. Left out, intact. Not written when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wear: Option<MarkingWear>,
    /// How far before a road that lies on top of its own the marking stops, metres, 0 to 50:
    /// at 0 it runs on until it is under that road's edge. Not written when 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub stop_m: f64,
}

fn default_width() -> f64 {
    DEFAULT_MARKING_WIDTH_M
}

fn white() -> [f32; 3] {
    MARKING_WHITE
}

fn is_white(c: &[f32; 3]) -> bool {
    *c == MARKING_WHITE
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

fn is_centre(from: &MarkingFrom) -> bool {
    *from == MarkingFrom::Centre
}

impl MarkingKind {
    /// A solid white line of the default width, on the centre line.
    pub fn new(id: &str) -> MarkingKind {
        MarkingKind {
            id: id.to_string(),
            name: String::new(),
            pattern: None,
            width_m: DEFAULT_MARKING_WIDTH_M,
            offset_m: 0.0,
            offset_from: MarkingFrom::Centre,
            color: MARKING_WHITE,
            image: None,
            length_m: None,
            wear: None,
            stop_m: 0.0,
        }
    }

    /// Its name for people: the one it was given, else its id.
    pub fn label(&self) -> &str {
        if self.name.is_empty() {
            &self.id
        } else {
            &self.name
        }
    }

    /// The lateral place of the line's centre on a road `width_m` wide, metres from the centre
    /// line, positive towards the right edge: `offset_m` as [`Self::offset_from`] measures it.
    /// Not finite for a width that is not.
    pub fn lateral_offset_m(&self, width_m: f64) -> f64 {
        lateral_place(self.offset_m, self.offset_from, width_m)
    }

    /// The length of an image along an unbroken line: `length_m`, else the line's width.
    pub fn image_length_m(&self) -> f64 {
        self.length_m.unwrap_or(self.width_m)
    }

    /// The paths inside `assets/` of the images it reads: its image, if any.
    pub fn images(&self) -> impl Iterator<Item = &str> {
        self.image.iter().map(String::as_str)
    }

    /// Checks the kind as a pack gives it; the error names its field and says what is allowed.
    pub fn validate(&self) -> Result<(), String> {
        if !crate::entity::is_plain_name(&self.id, MARKING_ID_CHARS) {
            return Err(format!(
                "id {:?}: a marking kind's id is 1 to {MARKING_ID_CHARS} ASCII letters, digits, \
                 `-` and `_`",
                self.id
            ));
        }
        if self.name.chars().count() > crate::limits::MAX_NAME_CHARS {
            return Err(format!(
                "name: it must be at most {} characters long",
                crate::limits::MAX_NAME_CHARS
            ));
        }
        if let Some(p) = &self.pattern {
            for (name, v) in [("dash_m", p.dash_m), ("gap_m", p.gap_m)] {
                if !(v.is_finite() && (MARKING_LENGTH_MIN_M..=MARKING_LENGTH_MAX_M).contains(&v)) {
                    return Err(format!(
                        "pattern.{name}: {v} metres; it must be a finite number from \
                         {MARKING_LENGTH_MIN_M} to {MARKING_LENGTH_MAX_M}"
                    ));
                }
            }
        }
        if !(self.width_m.is_finite()
            && (MARKING_WIDTH_MIN_M..=MARKING_WIDTH_MAX_M).contains(&self.width_m))
        {
            return Err(format!(
                "width_m: {} metres; it must be a finite number from {MARKING_WIDTH_MIN_M} to \
                 {MARKING_WIDTH_MAX_M}",
                self.width_m
            ));
        }
        if !(self.offset_m.is_finite() && self.offset_m.abs() <= ROAD_WIDTH_MAX_M) {
            return Err(format!(
                "offset_m: {} metres; it must be a finite number from -{ROAD_WIDTH_MAX_M} to \
                 {ROAD_WIDTH_MAX_M}",
                self.offset_m
            ));
        }
        for (channel, c) in self.color.iter().enumerate() {
            if !(c.is_finite() && (0.0..=1.0).contains(c)) {
                return Err(format!(
                    "color[{channel}]: {c}; it must be a finite number from 0 to 1 (linear RGB)"
                ));
            }
        }
        if let Some(image) = &self.image
            && !is_image_path(image)
        {
            let shown: String = image.chars().take(MAX_ASSET_PATH_CHARS + 8).collect();
            return Err(format!(
                "image: {shown:?}; it must be a path inside the pack's assets/ folder ending in \
                 .png, .jpg or .jpeg, such as \"markings/arrow.png\""
            ));
        }
        if let Some(len) = self.length_m
            && !(len.is_finite() && (MARKING_LENGTH_MIN_M..=MARKING_LENGTH_MAX_M).contains(&len))
        {
            return Err(format!(
                "length_m: {len} metres; it must be a finite number from {MARKING_LENGTH_MIN_M} \
                 to {MARKING_LENGTH_MAX_M}"
            ));
        }
        if let Some(w) = &self.wear {
            if !(w.strength.is_finite() && (0.0..=1.0).contains(&w.strength)) {
                return Err(format!(
                    "wear.strength: {}; it must be a finite number from 0 to 1",
                    w.strength
                ));
            }
            if !(w.scale_m.is_finite()
                && (MARKING_LENGTH_MIN_M..=MARKING_LENGTH_MAX_M).contains(&w.scale_m))
            {
                return Err(format!(
                    "wear.scale_m: {} metres; it must be a finite number from \
                     {MARKING_LENGTH_MIN_M} to {MARKING_LENGTH_MAX_M}",
                    w.scale_m
                ));
            }
        }
        if !(self.stop_m.is_finite() && (0.0..=MARKING_STOP_MAX_M).contains(&self.stop_m)) {
            return Err(format!(
                "stop_m: {} metres; it must be a finite number from 0 to {MARKING_STOP_MAX_M}",
                self.stop_m
            ));
        }
        Ok(())
    }
}

/// The lateral place of a line `offset_m` from `from` on a road `width_m` wide, metres from
/// the centre line, positive towards the right edge.
pub fn lateral_place(offset_m: f64, from: MarkingFrom, width_m: f64) -> f64 {
    let half = width_m / 2.0;
    match from {
        MarkingFrom::Centre => offset_m,
        MarkingFrom::Left => offset_m - half,
        MarkingFrom::Right => half - offset_m,
    }
}

/// The engine's own kinds, general ones: a centre line, a dashed centre line, a dashed lane
/// divider, and an edge line on each side. A pack's kind of the same id replaces one.
pub fn default_marking_kinds() -> &'static [MarkingKind] {
    use std::sync::OnceLock;
    static DEFAULTS: OnceLock<Vec<MarkingKind>> = OnceLock::new();
    DEFAULTS.get_or_init(|| {
        let centre = MarkingKind::new("centre");
        let mut dashed = MarkingKind::new("centre-dashed");
        dashed.name = "Dashed centre line".into();
        dashed.pattern = Some(MarkingPattern {
            dash_m: 3.0,
            gap_m: 6.0,
        });
        let mut lane = MarkingKind::new("lane-dashed");
        lane.name = "Dashed lane divider".into();
        lane.pattern = Some(MarkingPattern {
            dash_m: 3.0,
            gap_m: 9.0,
        });
        let mut left = MarkingKind::new("edge-left");
        left.name = "Left edge line".into();
        left.offset_m = DEFAULT_MARKING_EDGE_IN_M;
        left.offset_from = MarkingFrom::Left;
        let mut right = MarkingKind::new("edge-right");
        right.name = "Right edge line".into();
        right.offset_m = DEFAULT_MARKING_EDGE_IN_M;
        right.offset_from = MarkingFrom::Right;
        vec![centre, dashed, lane, left, right]
    })
}

/// A marking on a road: a kind by id, with where the road differs from the kind.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoadMarking {
    /// The id of the marking kind: one of the engine's own or of a pack's `markings.json`
    /// (`marking.list`). Required.
    pub kind: String,
    /// Where the line lies across the road, instead of the kind's own place: metres as the
    /// kind's `offset_from` measures them. Not written when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset_m: Option<f64>,
    /// Where along the road the marking starts, metres from its first point (0 when left
    /// out). Not written when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_m: Option<f64>,
    /// Where along the road it ends (the road's length when left out). Not written when left
    /// out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_m: Option<f64>,
}

impl RoadMarking {
    /// The kind `kind`, as the kind defines it, over the whole road.
    pub fn new(kind: &str) -> RoadMarking {
        RoadMarking {
            kind: kind.to_string(),
            offset_m: None,
            from_m: None,
            to_m: None,
        }
    }

    pub(crate) fn validate(&self, ctx: Ctx, index: usize) -> Result<(), WorldError> {
        if !crate::entity::is_plain_name(&self.kind, MARKING_ID_CHARS) {
            let shown: String = self.kind.chars().take(MARKING_ID_CHARS + 8).collect();
            return Err(ctx.invalid(
                || format!("road.markings[{index}].kind"),
                format!("{shown:?}"),
                format!(
                    "it must be the id of a marking kind (marking.list), 1 to {MARKING_ID_CHARS} \
                     ASCII letters, digits, `-` and `_`, such as \"centre-dashed\""
                ),
            ));
        }
        if let Some(o) = self.offset_m {
            ctx.range(
                || format!("road.markings[{index}].offset_m"),
                o,
                -ROAD_WIDTH_MAX_M,
                ROAD_WIDTH_MAX_M,
                " metres",
            )?;
        }
        for (name, v) in [("from_m", self.from_m), ("to_m", self.to_m)] {
            if let Some(v) = v {
                ctx.range(
                    || format!("road.markings[{index}].{name}"),
                    v,
                    0.0,
                    crate::limits::MAX_COORDINATE_M * 2.0,
                    " metres along the road",
                )?;
            }
        }
        if let (Some(from), Some(to)) = (self.from_m, self.to_m)
            && to <= from
        {
            return Err(ctx.invalid(
                || format!("road.markings[{index}].to_m"),
                to,
                format!("it must be beyond from_m ({from}); leave both out for the whole road"),
            ));
        }
        Ok(())
    }
}

/// A road's markings, checked as a list: at most [`ROAD_MARKINGS_MAX`].
pub(crate) fn validate_markings(
    markings: &[RoadMarking],
    ctx: Ctx,
    field: &str,
) -> Result<(), WorldError> {
    if markings.len() > ROAD_MARKINGS_MAX {
        return Err(ctx.invalid(
            field,
            format!("{} markings", markings.len()),
            format!("a road carries at most {ROAD_MARKINGS_MAX} markings"),
        ));
    }
    for (index, m) in markings.iter().enumerate() {
        m.validate(ctx, index)?;
    }
    Ok(())
}

/// A marking of a road with its kind found: what the paint is made from.
#[derive(Clone, Debug, PartialEq)]
pub struct MarkingPaint {
    /// The kind, as the road names it.
    pub kind: MarkingKind,
    /// The road's own place of the line, metres as the kind measures them; `None`: the kind's.
    pub offset_m: Option<f64>,
    /// Where it starts along the road, metres; `None`: at the first point.
    pub from_m: Option<f64>,
    /// Where it ends; `None`: at the last point.
    pub to_m: Option<f64>,
}

impl MarkingPaint {
    /// The paint of `marking` with its kind, when there is one: `None` when no kind has the
    /// id it names.
    pub fn resolve(
        marking: &RoadMarking,
        find: impl FnOnce(&str) -> Option<MarkingKind>,
    ) -> Option<MarkingPaint> {
        find(&marking.kind).map(|kind| MarkingPaint {
            kind,
            offset_m: marking.offset_m,
            from_m: marking.from_m,
            to_m: marking.to_m,
        })
    }

    /// The lateral place of the line's centre on a road `width_m` wide, metres from the centre
    /// line towards the right edge.
    pub fn lateral_offset_m(&self, width_m: f64) -> f64 {
        lateral_place(
            self.offset_m.unwrap_or(self.kind.offset_m),
            self.kind.offset_from,
            width_m,
        )
    }
}

/// Whether the patch `index` of a worn marking (patches of `scale_m` along the road, counted
/// from the road's first point) keeps its paint: a fixed hash of the index decides, the same
/// on every run, so that a share `strength` of them is gone.
pub fn patch_kept(wear: &MarkingWear, index: u64) -> bool {
    let strength = if wear.strength.is_finite() {
        wear.strength.clamp(0.0, 1.0)
    } else {
        0.0
    };
    if strength <= 0.0 {
        return true;
    }
    // An integer coordinate: the lattice value itself, uniform in [-1, 1].
    let v = value2(0x4d41_524b_5745_4152, index as f64, 0.0);
    let draw = (v + 1.0) * 0.5;
    draw >= strength * 0.9
}

/// The marking kinds of a list are valid and their ids unique, as a pack's `markings.json`
/// lists them: at most [`MARKING_KINDS_MAX`].
pub fn validate_marking_kinds(kinds: &[MarkingKind]) -> Result<(), String> {
    if kinds.len() > MARKING_KINDS_MAX {
        return Err(format!(
            "markings lists more than {MARKING_KINDS_MAX} kinds"
        ));
    }
    let mut ids = std::collections::BTreeSet::new();
    for (index, kind) in kinds.iter().enumerate() {
        kind.validate()
            .map_err(|e| format!("markings[{index}]: {e}"))?;
        if !ids.insert(&kind.id) {
            return Err(format!("markings[{index}].id {:?} is duplicated", kind.id));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::limits::ROAD_MARKINGS_MAX;

    fn kind(json: &str) -> MarkingKind {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn a_kind_takes_its_defaults_and_round_trips() {
        let c = kind(r#"{"id": "centre"}"#);
        assert_eq!(c, MarkingKind::new("centre"));
        let text = serde_json::to_string(&c).unwrap();
        assert_eq!(text, r#"{"id":"centre","width_m":0.12}"#);
        assert_eq!(serde_json::from_str::<MarkingKind>(&text).unwrap(), c);
        assert_eq!(c.label(), "centre");
        // Everything given, everything kept; an unknown field is refused.
        let c = kind(
            r#"{"id": "be-stop", "name": "Stop line", "pattern": {"dash_m": 0.5, "gap_m": 0.5},
                "width_m": 0.3, "offset_m": 1.5, "offset_from": "right", "color": [0.9, 0.1, 0.1],
                "image": "markings/stop.png", "length_m": 6, "wear": {"strength": 0.2, "scale_m": 1},
                "stop_m": 1}"#,
        );
        assert_eq!(c.label(), "Stop line");
        assert!(c.validate().is_ok(), "{:?}", c.validate());
        assert!(serde_json::from_str::<MarkingKind>(r#"{"id": "x", "colour": 1}"#).is_err());
        assert!(
            serde_json::from_str::<MarkingKind>(r#"{"id": "x", "pattern": "dashed"}"#).is_err()
        );
    }

    #[test]
    fn the_lateral_place_is_measured_from_the_centre_or_an_edge() {
        let mut k = MarkingKind::new("k");
        assert_eq!(k.lateral_offset_m(7.0), 0.0);
        k.offset_m = 1.5;
        assert_eq!(k.lateral_offset_m(7.0), 1.5, "the right of the centre line");
        k.offset_from = MarkingFrom::Left;
        assert_eq!(
            k.lateral_offset_m(7.0),
            1.5 - 3.5,
            "inward from the left edge"
        );
        k.offset_from = MarkingFrom::Right;
        assert_eq!(
            k.lateral_offset_m(7.0),
            3.5 - 1.5,
            "inward from the right edge"
        );
        // A road's own place wins over the kind's.
        let paint = MarkingPaint {
            kind: k.clone(),
            offset_m: Some(0.25),
            from_m: None,
            to_m: None,
        };
        assert_eq!(paint.lateral_offset_m(7.0), 3.25);
        assert_eq!(paint.kind.image_length_m(), 0.12);
    }

    #[test]
    fn the_engine_ships_general_kinds_and_a_bad_kind_names_its_field() {
        let all = default_marking_kinds();
        let ids: Vec<&str> = all.iter().map(|k| k.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "centre",
                "centre-dashed",
                "lane-dashed",
                "edge-left",
                "edge-right"
            ]
        );
        for k in all {
            assert!(k.validate().is_ok(), "{}: {:?}", k.id, k.validate());
        }
        assert_eq!(all[0].pattern, None);
        assert_eq!(
            all[1].pattern,
            Some(MarkingPattern {
                dash_m: 3.0,
                gap_m: 6.0
            })
        );
        assert_eq!(all[3].offset_from, MarkingFrom::Left);
        assert_eq!(all[4].offset_from, MarkingFrom::Right);
        assert_eq!(all[3].lateral_offset_m(6.0), -(3.0 - 0.3));
        assert_eq!(all[4].lateral_offset_m(6.0), 3.0 - 0.3);
        for (json, needle) in [
            (r#"{"id": "", "width_m": 0.1}"#, "id"),
            (r#"{"id": "has space", "width_m": 0.1}"#, "id"),
            (r#"{"id": "x", "width_m": 0}"#, "width_m"),
            (r#"{"id": "x", "width_m": 3}"#, "width_m"),
            (
                r#"{"id": "x", "width_m": 0.1, "pattern": {"dash_m": 0, "gap_m": 1}}"#,
                "pattern.dash_m",
            ),
            (
                r#"{"id": "x", "width_m": 0.1, "offset_m": 500}"#,
                "offset_m",
            ),
            (
                r#"{"id": "x", "width_m": 0.1, "color": [1, 1, 2]}"#,
                "color[2]",
            ),
            (r#"{"id": "x", "width_m": 0.1, "image": "a.bmp"}"#, "image"),
            (
                r#"{"id": "x", "width_m": 0.1, "image": "../a.png"}"#,
                "image",
            ),
            (r#"{"id": "x", "width_m": 0.1, "length_m": 0}"#, "length_m"),
            (
                r#"{"id": "x", "width_m": 0.1, "wear": {"strength": 2, "scale_m": 1}}"#,
                "wear.strength",
            ),
            (
                r#"{"id": "x", "width_m": 0.1, "wear": {"strength": 0.1, "scale_m": 0}}"#,
                "wear.scale_m",
            ),
            (r#"{"id": "x", "width_m": 0.1, "stop_m": -1}"#, "stop_m"),
            (
                r#"{"id": "x", "width_m": 0.1, "name": "012345678901234567890123456789012345678901234567890123456789012345678901234567890123456789012345678901234567890123456789012345678901234567890123456789012345678901234567890123456789012345678901234567891"}"#,
                "name",
            ),
        ] {
            let err = kind(json).validate().unwrap_err();
            assert!(err.contains(needle), "{json}: {err}");
        }
        // The same list twice is refused, and so is a huge one.
        assert!(
            validate_marking_kinds(&[MarkingKind::new("a"), MarkingKind::new("a")])
                .unwrap_err()
                .contains("duplicated")
        );
        assert!(validate_marking_kinds(all).is_ok());
    }

    #[test]
    fn a_road_s_marking_names_a_kind_and_takes_a_place_and_a_stretch() {
        let m: RoadMarking = serde_json::from_str(r#"{"kind": "lane-dashed"}"#).unwrap();
        assert_eq!(m, RoadMarking::new("lane-dashed"));
        assert_eq!(
            serde_json::to_string(&m).unwrap(),
            r#"{"kind":"lane-dashed"}"#
        );
        let m: RoadMarking = serde_json::from_str(
            r#"{"kind": "lane-dashed", "offset_m": -1.8, "from_m": 20, "to_m": 80}"#,
        )
        .unwrap();
        assert_eq!(m.offset_m, Some(-1.8));
        assert_eq!((m.from_m, m.to_m), (Some(20.0), Some(80.0)));
        assert!(serde_json::from_str::<RoadMarking>(r#"{"kind": "x", "offset": 1}"#).is_err());
        assert!(serde_json::from_str::<RoadMarking>(r#"{"offset_m": 1}"#).is_err());
    }

    #[test]
    fn wear_leaves_a_share_of_the_patches_out_the_same_on_every_run() {
        let wear = MarkingWear {
            strength: 0.0,
            scale_m: 1.0,
        };
        assert!((0..100).all(|i| patch_kept(&wear, i)));
        let wear = MarkingWear {
            strength: 0.3,
            scale_m: 1.0,
        };
        let kept: usize = (0..10_000).filter(|&i| patch_kept(&wear, i)).count();
        assert!(
            (6800..=7500).contains(&kept),
            "{kept} of 10 000 kept at 0.3"
        );
        for i in [0u64, 1, 999, 1 << 40] {
            assert_eq!(
                patch_kept(&wear, i),
                patch_kept(&wear, i),
                "the same on every run"
            );
        }
        let worn = MarkingWear {
            strength: 1.0,
            scale_m: 1.0,
        };
        let kept: usize = (0..10_000).filter(|&i| patch_kept(&worn, i)).count();
        assert!(kept > 500 && kept < 1500, "{kept} kept at 1: a tenth stays");
        let hostile = MarkingWear {
            strength: f64::NAN,
            scale_m: f64::NAN,
        };
        assert!(patch_kept(&hostile, 7));
        // The count is capped.
        let many = vec![RoadMarking::new("centre"); ROAD_MARKINGS_MAX + 1];
        let err = validate_markings(&many, Ctx::WORLD, "road.markings").unwrap_err();
        assert!(err.to_string().contains("16 markings"), "{err}");
        for (json, needle) in [
            (r#"{"kind": "bad kind"}"#, "road.markings[0].kind"),
            (
                r#"{"kind": "centre", "offset_m": 300}"#,
                "road.markings[0].offset_m",
            ),
            (
                r#"{"kind": "centre", "from_m": -1}"#,
                "road.markings[0].from_m",
            ),
            (
                r#"{"kind": "centre", "from_m": 5, "to_m": 5}"#,
                "road.markings[0].to_m",
            ),
        ] {
            let m: RoadMarking = serde_json::from_str(json).unwrap();
            let err = validate_markings(&[m], Ctx::WORLD, "road.markings").unwrap_err();
            assert!(err.to_string().contains(needle), "{json}: {err}");
        }
    }
}
