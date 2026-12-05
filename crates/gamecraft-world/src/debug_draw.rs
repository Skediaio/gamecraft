//! Transient annotations shared by the command engine and renderer.

use serde::Serialize;

/// A shape's geometry in world metres.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Geometry {
    Line {
        from: [f64; 3],
        to: [f64; 3],
    },
    Polyline {
        points: Vec<[f64; 3]>,
    },
    Box {
        center: [f64; 3],
        half_sizes: [f64; 3],
        yaw_deg: f64,
        pitch_deg: f64,
        roll_deg: f64,
    },
    Sphere {
        center: [f64; 3],
        radius: f64,
    },
    Arrow {
        from: [f64; 3],
        to: [f64; 3],
    },
    Text {
        position: [f64; 3],
        text: String,
    },
}

/// One live session annotation. No world document contains this type.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Shape {
    pub id: u64,
    #[serde(flatten)]
    pub geometry: Geometry,
    /// Straight RGBA, normalised to 0–1 by the command engine.
    pub color: [f64; 4],
    pub duration_s: f64,
    pub group: String,
    pub depth_test: bool,
}
