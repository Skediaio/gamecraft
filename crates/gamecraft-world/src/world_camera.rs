//! The world-level camera recipe stored alongside the other view rules.

use crate::error::Ctx;
use crate::limits::{CAMERA_FOV_MAX_DEG, CAMERA_FOV_MIN_DEG, MAX_COORDINATE_M};
use crate::{Entity, EntityId, World, WorldError};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// How the world camera obtains its position and orientation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CameraMode {
    /// The player camera at the character's eyes.
    FirstPerson,
    /// The player camera behind and above the character.
    #[default]
    ThirdPerson,
    /// A fixed position and orientation.
    Fixed,
    /// Follows an entity, looking at its position.
    Follow,
    /// Follows an entity, looking straight down.
    TopDown,
}

impl CameraMode {
    /// The mode as a file names it.
    pub fn name(self) -> &'static str {
        match self {
            CameraMode::FirstPerson => "first_person",
            CameraMode::ThirdPerson => "third_person",
            CameraMode::Fixed => "fixed",
            CameraMode::Follow => "follow",
            CameraMode::TopDown => "top_down",
        }
    }
}

/// How the world camera projects the world onto its screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CameraProjection {
    /// Objects farther from the eye appear smaller.
    #[default]
    Perspective,
    /// An object's screen size is independent of its depth.
    Orthographic,
}

/// How much of the look input (the mouse's motion, the stick's look axes) the camera takes
/// (`docs/design/camera.md`, *Look*; `docs/decisions.md`, 2026-12-06).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CameraLook {
    /// Nothing: the look turns neither the view, nor the character, nor its head, nor its
    /// aim. The default for `fixed`, `follow` and `top_down`.
    None,
    /// The heading only: it turns the character's facing (and so a `follow` or `top_down`
    /// camera that `turn_with_entity`), or the head's while `free_look` is held. The vertical
    /// look is dropped: the aim's tilt is not touched.
    Yaw,
    /// Every look: the heading and the tilt, as the player cameras always took them. The
    /// default for `first_person` and `third_person`.
    Free,
}

impl CameraLook {
    /// The look as a file names it.
    pub fn name(self) -> &'static str {
        match self {
            CameraLook::None => "none",
            CameraLook::Yaw => "yaw",
            CameraLook::Free => "free",
        }
    }

    /// Whether the horizontal look (`look_x`, and `free_look` with it) is taken.
    pub fn takes_yaw(self) -> bool {
        self != CameraLook::None
    }

    /// Whether the vertical look (`look_y`) is taken.
    pub fn takes_pitch(self) -> bool {
        self == CameraLook::Free
    }
}

/// An entity reference in a camera recipe.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum CameraTarget {
    /// A numeric id, which resolves only to the entity with that id.
    Id(EntityId),
    /// A string accepted by the world's usual id-or-name lookup.
    Reference(String),
}

const MIN_LENGTH_M: f64 = 0.001;
const MAX_NEAR_M: f64 = 1000.0;
const CAMERA_FIELDS: &[&str] = &[
    "mode",
    "projection",
    "fov_deg",
    "height_m",
    "near_m",
    "far_m",
    "position",
    "look_at",
    "yaw_deg",
    "pitch_deg",
    "roll_deg",
    "target",
    "offset",
    "follow_height_m",
    "turn_with_entity",
    "look",
];

/// How to obtain a view of the world. The file writes optional values only when supplied.
/// The recipe stores the view settings and entity reference, never a resolved camera pose.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct WorldCamera {
    /// Third person by default.
    #[serde(skip_serializing_if = "default_mode")]
    pub mode: CameraMode,
    /// Perspective by default.
    #[serde(skip_serializing_if = "default_projection")]
    pub projection: CameraProjection,
    /// Vertical perspective field of view, 5 to 150 degrees. Defaults to `view.fov_y_deg`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fov_deg: Option<f64>,
    /// Vertical orthographic span, 0.001 to 1,000,000 metres. Default 20.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height_m: Option<f64>,
    /// Near clipping distance, 0.001 to 1000 metres. Default 0.1.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub near_m: Option<f64>,
    /// Far clipping distance, at least 0.001 metres beyond near and at most
    /// 1,000,000 metres. Default 10,000.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub far_m: Option<f64>,
    /// Fixed eye position in world metres, default [0, 5, 10].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position: Option<[f64; 3]>,
    /// Fixed point of interest in world metres, absent when using angles.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub look_at: Option<[f64; 3]>,
    /// Fixed heading, -180 to 180 degrees. Default 0.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub yaw_deg: Option<f64>,
    /// Fixed tilt, -90 to 90 degrees, positive upward. Default 0.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pitch_deg: Option<f64>,
    /// Fixed roll about the viewing direction, -180 to 180 degrees. Default 0.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub roll_deg: Option<f64>,
    /// Entity id or name, required for follow and top-down.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<CameraTarget>,
    /// Offset in metres from the target, default [0, 0, 6] for follow and [0, 0, 0] for top-down.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offset: Option<[f64; 3]>,
    /// Height added to the offset, 0.001 to 1,000,000 metres. Default 4 for follow and 20
    /// for top-down.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub follow_height_m: Option<f64>,
    /// Rotate the offset and top-down heading with the entity. Default false.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub turn_with_entity: Option<bool>,
    /// How much look input the camera takes; absent when the file says nothing, and then by
    /// mode ([`WorldCamera::look`]): every look for a player camera, none for a camera the
    /// world places.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub look: Option<CameraLook>,
}

fn default_mode(mode: &CameraMode) -> bool {
    *mode == CameraMode::default()
}

fn default_projection(projection: &CameraProjection) -> bool {
    *projection == CameraProjection::default()
}

fn field<T: DeserializeOwned>(object: &Map<String, Value>, key: &str) -> Result<Option<T>, String> {
    object
        .get(key)
        .filter(|value| !value.is_null())
        .map(|value| T::deserialize(value).map_err(|why| format!("camera.{key}: {why}")))
        .transpose()
}

impl<'de> Deserialize<'de> for WorldCamera {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::read(&Value::deserialize(deserializer)?).map_err(serde::de::Error::custom)
    }
}

impl WorldCamera {
    /// Read and validate a world camera, with errors naming the field. Null fields have
    /// their defaults, so a layered world can remove settings supplied by a pack.
    pub fn read(value: &Value) -> Result<Self, String> {
        let camera = Self::read_fields(value)?;
        camera.validate().map_err(|why| why.to_string())?;
        Ok(camera)
    }

    /// The mode as a file names it.
    pub fn mode_name(&self) -> &'static str {
        self.mode.name()
    }

    /// Read the fields of a partial recipe before its layer is merged.
    pub(crate) fn read_fields(value: &Value) -> Result<Self, String> {
        let object = value.as_object().ok_or("camera must be an object")?;
        if let Some(key) = object
            .keys()
            .find(|key| !CAMERA_FIELDS.contains(&key.as_str()))
        {
            return Err(format!(
                "unknown camera.{key}; camera fields are {}",
                CAMERA_FIELDS.join(", ")
            ));
        }
        Ok(Self {
            mode: field(object, "mode")?.unwrap_or_default(),
            projection: field(object, "projection")?.unwrap_or_default(),
            fov_deg: field(object, "fov_deg")?,
            height_m: field(object, "height_m")?,
            near_m: field(object, "near_m")?,
            far_m: field(object, "far_m")?,
            position: field(object, "position")?,
            look_at: field(object, "look_at")?,
            yaw_deg: field(object, "yaw_deg")?,
            pitch_deg: field(object, "pitch_deg")?,
            roll_deg: field(object, "roll_deg")?,
            target: field(object, "target")?,
            offset: field(object, "offset")?,
            follow_height_m: field(object, "follow_height_m")?,
            turn_with_entity: field(object, "turn_with_entity")?,
            look: field(object, "look")?,
        })
    }

    /// How much look input the camera takes: what its `look` says, else the default of its
    /// mode: every look for `first_person` and `third_person`, none for `fixed`, `follow` and
    /// `top_down`. A window, a controls list and `sim.input`'s note go by this.
    pub fn look(&self) -> CameraLook {
        self.look.unwrap_or(match self.mode {
            CameraMode::FirstPerson | CameraMode::ThirdPerson => CameraLook::Free,
            CameraMode::Fixed | CameraMode::Follow | CameraMode::TopDown => CameraLook::None,
        })
    }

    /// The base field of view for this recipe, in degrees. A player's preference applies to
    /// perspective player cameras. Orthographic cameras use their height for projection.
    pub fn fov_deg(&self, world_fov_deg: f64, player_fov_deg: Option<f64>) -> f64 {
        if self.projection == CameraProjection::Orthographic {
            return world_fov_deg;
        }
        let player_fov_deg = player_fov_deg
            .filter(|_| matches!(self.mode, CameraMode::FirstPerson | CameraMode::ThirdPerson));
        player_fov_deg.or(self.fov_deg).unwrap_or(world_fov_deg)
    }

    /// The vertical orthographic span in metres.
    pub fn height_m(&self) -> f64 {
        self.height_m.unwrap_or(20.0)
    }

    /// The near clipping distance in metres.
    pub fn near_m(&self) -> f64 {
        self.near_m.unwrap_or(0.1)
    }

    /// The far clipping distance in metres.
    pub fn far_m(&self) -> f64 {
        self.far_m.unwrap_or(10_000.0)
    }

    /// The fixed eye position in world metres.
    pub fn position(&self) -> [f64; 3] {
        self.position.unwrap_or([0.0, 5.0, 10.0])
    }

    /// The follower offset in metres.
    pub fn offset(&self) -> [f64; 3] {
        self.offset.unwrap_or(match self.mode {
            CameraMode::TopDown => [0.0; 3],
            _ => [0.0, 0.0, 6.0],
        })
    }

    /// The follower height added to the offset, in metres.
    pub fn follow_height_m(&self) -> f64 {
        self.follow_height_m.unwrap_or(match self.mode {
            CameraMode::TopDown => 20.0,
            _ => 4.0,
        })
    }

    /// Resolve against the world being drawn, including a running world's latest entity pose.
    /// A target may disappear while the game is played.
    pub fn resolve_target<'w>(&self, world: &'w World) -> Option<&'w Entity> {
        let target = self.target.as_ref()?;
        let id = match target {
            CameraTarget::Id(id) => *id,
            CameraTarget::Reference(reference) => world.find(reference).ok()?,
        };
        world.entity(id)
    }

    /// Check the field ranges and the combinations that define a usable camera recipe.
    pub fn validate(&self) -> Result<(), WorldError> {
        let ctx = Ctx::WORLD;
        match self.projection {
            CameraProjection::Perspective => {
                if self.height_m.is_some() {
                    return Err(ctx.invalid(
                        "camera.height_m",
                        "supplied",
                        "it applies only to the orthographic projection",
                    ));
                }
                if let Some(degrees) = self.fov_deg {
                    ctx.range(
                        "camera.fov_deg",
                        degrees,
                        CAMERA_FOV_MIN_DEG,
                        CAMERA_FOV_MAX_DEG,
                        " degrees",
                    )?;
                }
            }
            CameraProjection::Orthographic => {
                if self.fov_deg.is_some() {
                    return Err(ctx.invalid(
                        "camera.fov_deg",
                        "supplied",
                        "it applies only to the perspective projection",
                    ));
                }
                ctx.range(
                    "camera.height_m",
                    self.height_m(),
                    MIN_LENGTH_M,
                    MAX_COORDINATE_M,
                    " metres",
                )?;
            }
        }
        ctx.range(
            "camera.near_m",
            self.near_m(),
            MIN_LENGTH_M,
            MAX_NEAR_M,
            " metres",
        )?;
        ctx.range(
            "camera.far_m",
            self.far_m(),
            self.near_m() + MIN_LENGTH_M,
            MAX_COORDINATE_M,
            " metres",
        )?;

        let fixed = self.mode == CameraMode::Fixed;
        let follows = matches!(self.mode, CameraMode::Follow | CameraMode::TopDown);
        for (key, supplied, allowed, expected) in [
            (
                "camera.position",
                self.position.is_some(),
                fixed,
                "it applies only to fixed mode",
            ),
            (
                "camera.look_at",
                self.look_at.is_some(),
                fixed,
                "it applies only to fixed mode",
            ),
            (
                "camera.yaw_deg",
                self.yaw_deg.is_some(),
                fixed && self.look_at.is_none(),
                "it applies only to fixed mode without look_at",
            ),
            (
                "camera.pitch_deg",
                self.pitch_deg.is_some(),
                fixed && self.look_at.is_none(),
                "it applies only to fixed mode without look_at",
            ),
            (
                "camera.roll_deg",
                self.roll_deg.is_some(),
                fixed && self.look_at.is_none(),
                "it applies only to fixed mode without look_at",
            ),
            (
                "camera.target",
                self.target.is_some(),
                follows,
                "it applies only to follow and top_down modes",
            ),
            (
                "camera.offset",
                self.offset.is_some(),
                follows,
                "it applies only to follow and top_down modes",
            ),
            (
                "camera.follow_height_m",
                self.follow_height_m.is_some(),
                follows,
                "it applies only to follow and top_down modes",
            ),
            (
                "camera.turn_with_entity",
                self.turn_with_entity.is_some(),
                follows,
                "it applies only to follow and top_down modes",
            ),
        ] {
            if supplied && !allowed {
                return Err(ctx.invalid(key, "supplied", expected));
            }
        }
        if fixed {
            self.validate_fixed()?;
        }
        if follows {
            self.validate_follow()?;
        }
        Ok(())
    }

    fn validate_fixed(&self) -> Result<(), WorldError> {
        let ctx = Ctx::WORLD;
        let position = self.position();
        validate_point("camera.position", position)?;
        if let Some(look_at) = self.look_at {
            validate_point("camera.look_at", look_at)?;
            let distance_squared: f64 = position
                .into_iter()
                .zip(look_at)
                .map(|(from, to)| {
                    let delta = from - to;
                    delta * delta
                })
                .sum();
            if distance_squared < MIN_LENGTH_M * MIN_LENGTH_M {
                return Err(ctx.invalid(
                    "camera.look_at",
                    format!("{look_at:?}"),
                    "it must be at least 0.001 metres from camera.position",
                ));
            }
        }
        for (key, angle, max) in [
            ("camera.yaw_deg", self.yaw_deg, 180.0),
            ("camera.pitch_deg", self.pitch_deg, 90.0),
            ("camera.roll_deg", self.roll_deg, 180.0),
        ] {
            if let Some(angle) = angle {
                ctx.range(key, angle, -max, max, " degrees")?;
            }
        }
        Ok(())
    }

    fn validate_follow(&self) -> Result<(), WorldError> {
        let ctx = Ctx::WORLD;
        let target = self.target.as_ref().ok_or_else(|| {
            ctx.invalid(
                "camera.target",
                "missing",
                "follow and top_down require an entity id or name",
            )
        })?;
        match target {
            CameraTarget::Id(EntityId(0)) => {
                return Err(ctx.invalid("camera.target", 0, "an entity id must be at least 1"));
            }
            CameraTarget::Id(_) => {}
            CameraTarget::Reference(reference) => ctx.id("camera.target", reference)?,
        }
        let offset = self.offset();
        validate_point("camera.offset", offset)?;
        ctx.range(
            "camera.follow_height_m",
            self.follow_height_m(),
            MIN_LENGTH_M,
            MAX_COORDINATE_M,
            " metres",
        )?;
        let [x, y, z] = offset;
        let height = y + self.follow_height_m();
        if self.mode == CameraMode::TopDown {
            if height < MIN_LENGTH_M {
                return Err(ctx.invalid("camera.offset", format!("{offset:?}"), "with follow_height_m it must place the camera at least 0.001 metres above the target"));
            }
        } else if x * x + height * height + z * z < MIN_LENGTH_M * MIN_LENGTH_M {
            return Err(ctx.invalid("camera.offset", format!("{offset:?}"), "with follow_height_m it must place the camera at least 0.001 metres from the target"));
        }
        Ok(())
    }
}

fn validate_point(key: &str, point: [f64; 3]) -> Result<(), WorldError> {
    for axis in point {
        Ctx::WORLD.range(key, axis, -MAX_COORDINATE_M, MAX_COORDINATE_M, " metres")?;
    }
    Ok(())
}
