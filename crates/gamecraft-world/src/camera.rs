//! The camera component: a fixed camera an entity carries, as world data.

use crate::WorldError;
use crate::error::Ctx;
use crate::limits::{
    CAMERA_EXPOSURE_STOPS_MAX, CAMERA_FOV_MAX_DEG, CAMERA_FOV_MIN_DEG, CAMERA_PITCH_MAX_DEG,
};
use serde::{Deserialize, Serialize};

/// Vertical field of view of a [`Camera`] that does not say, degrees.
pub const CAMERA_FOV_DEFAULT_DEG: f64 = 60.0;

fn default_fov_y_deg() -> f64 {
    CAMERA_FOV_DEFAULT_DEG
}

fn default_pitch_deg() -> f64 {
    0.0
}

/// Bit equality: only the exact default (60) is left out, so another value reads back the
/// same.
fn is_default_fov(fov_y_deg: &f64) -> bool {
    *fov_y_deg == CAMERA_FOV_DEFAULT_DEG
}

/// Bit equality: a level camera is written without its pitch.
fn is_level(pitch_deg: &f64) -> bool {
    *pitch_deg == 0.0
}

/// A fixed camera on the entity's position, looking where the entity faces (its
/// `rotation_y_deg`), tilted up or down by `pitch_deg`. It is world data like any other
/// component: `view.render` takes a picture from it (`{"camera": {"entity": ...}}`), it is
/// listed with the other components, and "the gate cam, 2 m higher" is a plain `entity.set` of
/// the entity's position. It changes nothing in the simulation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Camera {
    /// Vertical field of view, degrees, 5 to 150. Default 60; written only when it is not 60.
    #[serde(default = "default_fov_y_deg", skip_serializing_if = "is_default_fov")]
    pub fov_y_deg: f64,
    /// How far the view tilts up from level, degrees, -85 to 85; negative looks down. Default
    /// 0; written only when it is not 0.
    #[serde(default = "default_pitch_deg", skip_serializing_if = "is_level")]
    pub pitch_deg: f64,
    /// Exposure compensation in stops on top of the automatic exposure (+1 is one stop
    /// brighter), -8 to 8. Kept by the document and listed by the commands; no picture uses
    /// it yet. Default none; written only when it is set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exposure: Option<f64>,
}

impl Default for Camera {
    /// A level camera of 60 degrees.
    fn default() -> Self {
        Camera {
            fov_y_deg: CAMERA_FOV_DEFAULT_DEG,
            pitch_deg: 0.0,
            exposure: None,
        }
    }
}

impl Camera {
    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        ctx.range(
            "camera.fov_y_deg",
            self.fov_y_deg,
            CAMERA_FOV_MIN_DEG,
            CAMERA_FOV_MAX_DEG,
            " degrees",
        )?;
        ctx.range(
            "camera.pitch_deg",
            self.pitch_deg,
            -CAMERA_PITCH_MAX_DEG,
            CAMERA_PITCH_MAX_DEG,
            " degrees",
        )?;
        if let Some(stops) = self.exposure {
            ctx.range(
                "camera.exposure",
                stops,
                -CAMERA_EXPOSURE_STOPS_MAX,
                CAMERA_EXPOSURE_STOPS_MAX,
                " stops",
            )?;
        }
        Ok(())
    }
}
