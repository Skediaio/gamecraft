//! A tool: the cutting edge a rigid body digs ground with, or the tail a body lets its load
//! out through (`docs/design/soil.md`, *Tools* and *Bodies that carry*).
//!
//! A `tool` component says where the edge of a bucket, a blade or a body is, in the entity's
//! own frame, and what the tool does with the ground it meets. The simulation reads it every
//! tick the tool moves (`gamecraft_sim`'s `tools`): the edge's way below the ground is cut, a
//! bucket keeps what it cuts as its `load` ([`crate::SoilLoad`]) up to its capacity and dumps
//! it when it tilts past its dump angle, a blade sets what it cuts down ahead of itself, and a
//! body cuts nothing: it holds what is set down over it, up to its capacity, and tips it out
//! through its tail past its tip angle. A bucket's or a body's walls stand `wall_m` above its
//! floor: what the load carries above the walls is a heap, and a heap spills (*Bodies that
//! carry*). Its `sound` block says how it sounds while it works ([`crate::tool_sound`]).
//! Nothing else reads a tool in this step.

use crate::error::{Ctx, WorldError};
use crate::limits::{
    MAX_COORDINATE_M, TOOL_BODY_TIP_DEG_DEFAULT, TOOL_CAPACITY_DEFAULT_M3, TOOL_CAPACITY_MAX_M3,
    TOOL_DUMP_DEG_DEFAULT, TOOL_DUMP_DEG_MAX, TOOL_EDGE_MAX_M, TOOL_EDGE_MIN_M, TOOL_WALL_MAX_M,
};
use crate::tool_sound::ToolSound;
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// What a tool does with the ground it meets, or with what is set down over it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolKind {
    /// Holds what it cuts, up to `capacity_m3`, and lets it go when it tilts past `dump_deg`.
    #[default]
    Bucket,
    /// Holds nothing: what it cuts is set down ahead of it, as a ridge.
    Blade,
    /// Cuts nothing: a truck body, a bed or a wagon. It holds what a bucket dumps over it, up
    /// to `capacity_m3`, and tips it out through its `edge` (its tail) once it tilts past
    /// `dump_deg` with the tail down, or once the soil it carries slopes toward its tail past
    /// its angle of repose.
    Body,
}

impl ToolKind {
    /// The kinds, as the parameters name them.
    pub const NAMES: [&'static str; 3] = ["bucket", "blade", "body"];

    /// The name as in JSON.
    pub fn name(self) -> &'static str {
        match self {
            ToolKind::Bucket => "bucket",
            ToolKind::Blade => "blade",
            ToolKind::Body => "body",
        }
    }

    /// The kind a parameter names, in [`ToolKind::NAMES`]'s spelling; `None` for any other word.
    pub fn named(word: &str) -> Option<ToolKind> {
        Self::NAMES
            .iter()
            .zip([ToolKind::Bucket, ToolKind::Blade, ToolKind::Body])
            .find_map(|(name, kind)| (*name == word).then_some(kind))
    }

    /// Whether it keeps a load: a bucket what it cuts, a body what is set down over it.
    pub fn holds(self) -> bool {
        matches!(self, ToolKind::Bucket | ToolKind::Body)
    }

    /// Whether it cuts the ground under its edge.
    pub fn cuts(self) -> bool {
        matches!(self, ToolKind::Bucket | ToolKind::Blade)
    }

    /// The tilt it lets its load go past when its `dump_deg` is left out, degrees from
    /// upright: a bucket's dump angle, or a body's tip angle.
    pub fn default_dump_deg(self) -> f64 {
        match self {
            ToolKind::Body => TOOL_BODY_TIP_DEG_DEFAULT,
            _ => TOOL_DUMP_DEG_DEFAULT,
        }
    }
}

/// A bucket, a blade or a body on the entity's rigid body: the `edge` is its cutting edge or
/// its tail, the two ends of the straight line that meets the ground, in metres from the
/// entity's base along its own axes. A bucket or a blade digs in whichever direction the
/// simulation moves it: the ground under the edge's way is cut down to the edge. A body's edge
/// is the line its load leaves through, the low side when it tips.
#[derive(Clone, Debug, PartialEq)]
pub struct Tool {
    /// `bucket` (the default), `blade` or `body`.
    pub kind: ToolKind,
    /// The edge: `[a, b]`, each `[x, y, z]` in the entity's own frame. The two ends are
    /// [`TOOL_EDGE_MIN_M`] to [`TOOL_EDGE_MAX_M`] apart.
    pub edge: [[f64; 3]; 2],
    /// What a bucket or a body holds, cubic metres, above 0 and at most
    /// [`TOOL_CAPACITY_MAX_M3`]; left out, [`crate::limits::TOOL_CAPACITY_DEFAULT_M3`]. A
    /// blade holds nothing: give it none.
    pub capacity_m3: Option<f64>,
    /// How far a bucket tilts, in degrees between its own up and the world's, before it lets
    /// its load go, or how far a body tips before its load slides out through its tail: above
    /// 0 and at most [`TOOL_DUMP_DEG_MAX`]. Left out, the kind's default ([`ToolKind::default_dump_deg`]).
    /// A blade sets down without tilting: give it none.
    pub dump_deg: f64,
    /// How high the walls of a bucket or a body stand above its floor, metres: above 0 and at
    /// most [`TOOL_WALL_MAX_M`]. Left out, the height at which they hold exactly
    /// [`Self::capacity_m3`] when the load lies level: the capacity over the area of the
    /// entity's footprint ([`Self::wall_height_m`]). What the load carries above the walls is
    /// a heap, and a heap spills. A blade holds nothing: give it none.
    pub wall_m: Option<f64>,
    /// How the tool sounds while the world plays ([`ToolSound`]; `docs/design/sound.md`,
    /// *Tools and actuators*): a loop while its edge cuts and one-shots as it dumps, spills
    /// and scrapes. Left out: it does not sound. Not written when left out.
    pub sound: Option<ToolSound>,
}

fn is_bucket(kind: &ToolKind) -> bool {
    *kind == ToolKind::Bucket
}

/// The document's form of a tool: every field but the edge may be left out; the kind's own
/// defaults are filled in after it is read ([`Tool`]'s `Deserialize`).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ToolDoc {
    #[serde(default)]
    kind: ToolKind,
    edge: [[f64; 3]; 2],
    #[serde(default)]
    capacity_m3: Option<f64>,
    #[serde(default)]
    dump_deg: Option<f64>,
    #[serde(default)]
    wall_m: Option<f64>,
    #[serde(default)]
    sound: Option<ToolSound>,
}

impl Serialize for Tool {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        // A bucket's kind, a default capacity and the kind's default angle are not written.
        let mut map = serializer.serialize_map(None)?;
        if !is_bucket(&self.kind) {
            map.serialize_entry("kind", &self.kind)?;
        }
        map.serialize_entry("edge", &self.edge)?;
        if let Some(capacity) = &self.capacity_m3 {
            map.serialize_entry("capacity_m3", capacity)?;
        }
        if self.dump_deg != self.kind.default_dump_deg() {
            map.serialize_entry("dump_deg", &self.dump_deg)?;
        }
        if let Some(wall) = &self.wall_m {
            map.serialize_entry("wall_m", wall)?;
        }
        if let Some(sound) = &self.sound {
            map.serialize_entry("sound", sound)?;
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for Tool {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let doc = ToolDoc::deserialize(deserializer)?;
        Ok(Tool {
            kind: doc.kind,
            edge: doc.edge,
            capacity_m3: doc.capacity_m3,
            dump_deg: doc.dump_deg.unwrap_or_else(|| doc.kind.default_dump_deg()),
            wall_m: doc.wall_m,
            sound: doc.sound,
        })
    }
}

impl Tool {
    /// A bucket with the cutting edge `edge`.
    pub fn bucket(edge: [[f64; 3]; 2]) -> Self {
        Tool {
            kind: ToolKind::Bucket,
            edge,
            capacity_m3: None,
            dump_deg: TOOL_DUMP_DEG_DEFAULT,
            wall_m: None,
            sound: None,
        }
    }

    /// A blade with the cutting edge `edge`.
    pub fn blade(edge: [[f64; 3]; 2]) -> Self {
        Tool {
            kind: ToolKind::Blade,
            edge,
            capacity_m3: None,
            dump_deg: TOOL_DUMP_DEG_DEFAULT,
            wall_m: None,
            sound: None,
        }
    }

    /// A body whose tail is `edge`: it holds what is set down over it and tips it out through
    /// the tail past its tip angle.
    pub fn body(edge: [[f64; 3]; 2]) -> Self {
        Tool {
            kind: ToolKind::Body,
            edge,
            capacity_m3: None,
            dump_deg: TOOL_BODY_TIP_DEG_DEFAULT,
            wall_m: None,
            sound: None,
        }
    }

    /// The cutting edge's length, metres.
    pub fn length_m(&self) -> f64 {
        let d = [
            self.edge[1][0] - self.edge[0][0],
            self.edge[1][1] - self.edge[0][1],
            self.edge[1][2] - self.edge[0][2],
        ];
        (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
    }

    /// What the tool holds, cubic metres: a bucket's or a body's capacity, 0 for a blade.
    pub fn capacity_m3(&self) -> f64 {
        match self.kind {
            ToolKind::Bucket | ToolKind::Body => {
                self.capacity_m3.unwrap_or(TOOL_CAPACITY_DEFAULT_M3)
            }
            ToolKind::Blade => 0.0,
        }
    }

    /// Whether the tool keeps a load.
    pub fn holds(&self) -> bool {
        self.kind.holds()
    }

    /// How high the walls of a bucket or a body stand above its floor, metres; `None` for a
    /// blade or without a footprint to strike the level from. `footprint_m2` is the area of
    /// the entity's footprint (its shape's box); where [`Self::wall_m`] is not set, the height
    /// at which the walls hold the capacity when the load lies level.
    pub fn wall_height_m(&self, footprint_m2: Option<f64>) -> Option<f64> {
        if !self.kind.holds() {
            return None;
        }
        if let Some(wall) = self.wall_m {
            return Some(wall);
        }
        let area = footprint_m2.filter(|area| area.is_finite() && *area > 0.0)?;
        Some(self.capacity_m3() / area)
    }

    /// What the walls hold when the load lies level, cubic metres: the walls' height over the
    /// footprint ([`Self::wall_height_m`]); what a tool without walls holds at most, its
    /// capacity, where there is no footprint to strike the level from (nothing of it can
    /// spill, for there is no brim); 0 for a blade.
    pub fn struck_m3(&self, footprint_m2: Option<f64>) -> f64 {
        let Some(area) = footprint_m2.filter(|area| area.is_finite() && *area > 0.0) else {
            return if self.kind.holds() {
                self.capacity_m3()
            } else {
                0.0
            };
        };
        self.wall_height_m(Some(area))
            .map_or(0.0, |wall| wall * area)
    }

    /// Whether the tool cuts the ground under its edge.
    pub fn cuts(&self) -> bool {
        self.kind.cuts()
    }

    /// The edge, the capacity and the dump angle in range, and a kind given only its own
    /// fields.
    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        for (end, point) in self.edge.iter().enumerate() {
            for (axis, &v) in point.iter().enumerate() {
                ctx.range(
                    || format!("tool.edge[{end}][{axis}]"),
                    v,
                    -MAX_COORDINATE_M,
                    MAX_COORDINATE_M,
                    " metres",
                )?;
            }
        }
        let length = self.length_m();
        if !length.is_finite() || length < TOOL_EDGE_MIN_M || length > TOOL_EDGE_MAX_M {
            return Err(ctx.invalid(
                "tool.edge",
                format!("{length} m apart"),
                format!(
                    "the two ends of the cutting edge must be {TOOL_EDGE_MIN_M} to \
                     {TOOL_EDGE_MAX_M} m apart, such as [[-0.6, 0, 0.6], [0.6, 0, 0.6]] for a \
                     1.2 m bucket whose edge is at the front of its bottom"
                ),
            ));
        }
        if let Some(capacity) = self.capacity_m3 {
            if !self.kind.holds() {
                return Err(ctx.invalid(
                    "tool.capacity_m3",
                    capacity,
                    "a blade holds nothing: it sets down what it cuts ahead of it; leave \
                     `capacity_m3` out, or make the tool a bucket or a body (kind \"bucket\" or \
                     \"body\")",
                ));
            }
            if !(capacity.is_finite() && capacity > 0.0 && capacity <= TOOL_CAPACITY_MAX_M3) {
                return Err(ctx.invalid(
                    "tool.capacity_m3",
                    capacity,
                    format!(
                        "it must be a finite number above 0 and at most {TOOL_CAPACITY_MAX_M3} \
                         cubic metres; left out, a bucket or a body holds \
                         {TOOL_CAPACITY_DEFAULT_M3}"
                    ),
                ));
            }
        }
        if !self.kind.holds() && self.dump_deg != self.kind.default_dump_deg() {
            return Err(ctx.invalid(
                "tool.dump_deg",
                self.dump_deg,
                "a blade sets down what it cuts without tilting: leave `dump_deg` out, or make \
                 the tool a bucket or a body (kind \"bucket\" or \"body\")",
            ));
        }
        if !(self.dump_deg.is_finite() && self.dump_deg > 0.0 && self.dump_deg <= TOOL_DUMP_DEG_MAX)
        {
            return Err(ctx.invalid(
                "tool.dump_deg",
                self.dump_deg,
                format!(
                    "it must be a finite number above 0 and at most {TOOL_DUMP_DEG_MAX} degrees \
                     (the tilt between the tool's own up and the world's); left out, a bucket \
                     dumps past {TOOL_DUMP_DEG_DEFAULT} and a body tips its load out past \
                     {TOOL_BODY_TIP_DEG_DEFAULT}"
                ),
            ));
        }
        if let Some(wall) = self.wall_m {
            if !self.kind.holds() {
                return Err(ctx.invalid(
                    "tool.wall_m",
                    wall,
                    "a blade holds nothing: it sets down what it cuts ahead of it; leave \
                     `wall_m` out, or make the tool a bucket or a body (kind \"bucket\" or \
                     \"body\")",
                ));
            }
            if !(wall.is_finite() && wall > 0.0 && wall <= TOOL_WALL_MAX_M) {
                return Err(ctx.invalid(
                    "tool.wall_m",
                    wall,
                    format!(
                        "it must be a finite number above 0 and at most {TOOL_WALL_MAX_M} metres; \
                         left out, the walls stand as high as they hold {TOOL_CAPACITY_DEFAULT_M3} \
                         cubic metres level, over the entity's footprint"
                    ),
                ));
            }
        }
        if let Some(sound) = &self.sound {
            sound.validate(ctx)?;
        }
        Ok(())
    }
}
