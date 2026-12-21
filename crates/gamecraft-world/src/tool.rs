//! A tool: the cutting edge a rigid body digs ground with (`docs/design/soil.md`, *Tools*).
//!
//! A `tool` component says where the edge of a bucket or a blade is, in the entity's own
//! frame, and what the tool does with the ground it meets. The simulation reads it every tick
//! the tool moves (`gamecraft_sim`'s `tools`): the edge's way below the ground is cut, a
//! bucket keeps what it cuts as its `load` ([`crate::SoilLoad`]) up to its capacity and dumps
//! it when it tilts past its dump angle, and a blade sets what it cuts down ahead of itself.
//! Nothing else reads a tool in this step.

use crate::error::{Ctx, WorldError};
use crate::limits::{
    MAX_COORDINATE_M, TOOL_CAPACITY_DEFAULT_M3, TOOL_CAPACITY_MAX_M3, TOOL_DUMP_DEG_DEFAULT,
    TOOL_DUMP_DEG_MAX, TOOL_EDGE_MAX_M, TOOL_EDGE_MIN_M,
};
use serde::{Deserialize, Serialize};

/// What a tool does with the ground it cuts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolKind {
    /// Holds what it cuts, up to `capacity_m3`, and lets it go when it tilts past `dump_deg`.
    #[default]
    Bucket,
    /// Holds nothing: what it cuts is set down ahead of it, as a ridge.
    Blade,
}

impl ToolKind {
    /// The kinds, as the parameters name them.
    pub const NAMES: [&'static str; 2] = ["bucket", "blade"];

    /// The name as in JSON.
    pub fn name(self) -> &'static str {
        match self {
            ToolKind::Bucket => "bucket",
            ToolKind::Blade => "blade",
        }
    }

    /// Whether it keeps what it cuts.
    pub fn holds(self) -> bool {
        matches!(self, ToolKind::Bucket)
    }
}

/// A bucket or a blade on the entity's rigid body: the `edge` is its cutting edge, the two
/// ends of the straight line that meets the ground, in metres from the entity's base along
/// its own axes. The tool digs in whichever direction the simulation moves it: the ground
/// under the edge's way is cut down to the edge.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tool {
    /// `bucket` (the default) or `blade`.
    #[serde(default, skip_serializing_if = "is_bucket")]
    pub kind: ToolKind,
    /// The cutting edge: `[a, b]`, each `[x, y, z]` in the entity's own frame. The two ends
    /// are [`TOOL_EDGE_MIN_M`] to [`TOOL_EDGE_MAX_M`] apart.
    pub edge: [[f64; 3]; 2],
    /// What a bucket holds, cubic metres, above 0 and at most [`TOOL_CAPACITY_MAX_M3`]; left
    /// out, [`crate::limits::TOOL_CAPACITY_DEFAULT_M3`]. A blade holds nothing: give it none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capacity_m3: Option<f64>,
    /// How far a bucket tilts, in degrees between its own up and the world's, before it lets
    /// its load go: above 0 and at most [`TOOL_DUMP_DEG_MAX`]. Left out,
    /// [`TOOL_DUMP_DEG_DEFAULT`]. A blade sets down without tilting: give it none.
    #[serde(
        default = "default_dump_deg",
        skip_serializing_if = "is_default_dump_deg"
    )]
    pub dump_deg: f64,
}

fn is_bucket(kind: &ToolKind) -> bool {
    *kind == ToolKind::Bucket
}

fn default_dump_deg() -> f64 {
    TOOL_DUMP_DEG_DEFAULT
}

fn is_default_dump_deg(dump_deg: &f64) -> bool {
    *dump_deg == TOOL_DUMP_DEG_DEFAULT
}

impl Tool {
    /// A bucket with the cutting edge `edge`.
    pub fn bucket(edge: [[f64; 3]; 2]) -> Self {
        Tool {
            kind: ToolKind::Bucket,
            edge,
            capacity_m3: None,
            dump_deg: TOOL_DUMP_DEG_DEFAULT,
        }
    }

    /// A blade with the cutting edge `edge`.
    pub fn blade(edge: [[f64; 3]; 2]) -> Self {
        Tool {
            kind: ToolKind::Blade,
            edge,
            capacity_m3: None,
            dump_deg: TOOL_DUMP_DEG_DEFAULT,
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

    /// What the tool holds, cubic metres: the bucket's capacity, 0 for a blade.
    pub fn capacity_m3(&self) -> f64 {
        match self.kind {
            ToolKind::Bucket => self.capacity_m3.unwrap_or(TOOL_CAPACITY_DEFAULT_M3),
            ToolKind::Blade => 0.0,
        }
    }

    /// Whether the tool keeps what it cuts.
    pub fn holds(&self) -> bool {
        self.kind.holds()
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
                     `capacity_m3` out, or make the tool a bucket (kind \"bucket\")",
                ));
            }
            if !(capacity.is_finite() && capacity > 0.0 && capacity <= TOOL_CAPACITY_MAX_M3) {
                return Err(ctx.invalid(
                    "tool.capacity_m3",
                    capacity,
                    format!(
                        "it must be a finite number above 0 and at most {TOOL_CAPACITY_MAX_M3} \
                         cubic metres; left out, a bucket holds {TOOL_CAPACITY_DEFAULT_M3}"
                    ),
                ));
            }
        }
        if !self.kind.holds() && !is_default_dump_deg(&self.dump_deg) {
            return Err(ctx.invalid(
                "tool.dump_deg",
                self.dump_deg,
                "a blade sets down what it cuts without tilting: leave `dump_deg` out, or make \
                 the tool a bucket (kind \"bucket\")",
            ));
        }
        if !(self.dump_deg.is_finite() && self.dump_deg > 0.0 && self.dump_deg <= TOOL_DUMP_DEG_MAX)
        {
            return Err(ctx.invalid(
                "tool.dump_deg",
                self.dump_deg,
                format!(
                    "it must be a finite number above 0 and at most {TOOL_DUMP_DEG_MAX} degrees \
                     (the tilt between the bucket's own up and the world's)"
                ),
            ));
        }
        Ok(())
    }
}
