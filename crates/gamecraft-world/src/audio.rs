//! Where a sound is heard: audio zones and the environment they name (`docs/design/sound.md`,
//! *Zones*). An `audio_zone` component is a volume whose `environment` tag (`street`, `open`,
//! `interior`) picks the layers of a pack's sound event that are heard there; the world's
//! `audio_environment` entry names the environment outside every zone and how the window's
//! mix behaves (the HDR window). Nothing here is simulation state: no character reacts to a
//! zone, and no hash reads one.

use gamecraft_math::Portable;
use serde::{Deserialize, Serialize};

use crate::error::{Ctx, WorldError};
use crate::limits::{SHAPE_SIZE_MAX_M, SHAPE_SIZE_MIN_M};

/// Most corners of a zone's polygon.
pub const MAX_ZONE_CORNERS: usize = 64;
/// Most characters in an environment's name.
pub const MAX_ENVIRONMENT_CHARS: usize = 64;
/// The HDR window of [`AudioEnvironment::default`], decibels.
pub const HDR_WINDOW_DEFAULT_DB: f64 = 40.0;
/// The release of [`AudioEnvironment::default`], seconds.
pub const HDR_RELEASE_DEFAULT_S: f64 = 1.0;
/// The environment of [`AudioEnvironment::default`].
pub const ENVIRONMENT_DEFAULT: &str = "open";
/// Most the HDR window may be, decibels.
pub const HDR_WINDOW_MAX_DB: f64 = 120.0;
/// Most the release may be, seconds.
pub const HDR_RELEASE_MAX_S: f64 = 30.0;

/// The environment at `point` in `world`: that of the `audio_zone` holding it with the
/// highest `priority` (the lower entity id on a tie), else the world's default outside every
/// zone ([`environment_outside_zones`]). Every zone is asked in turn: the window keeps a
/// grid for a world of many, and both give the same answer.
pub fn environment_at(world: &crate::World, point: [f64; 3]) -> &str {
    let best = world
        .entities()
        .filter_map(|entity| entity.audio_zone().map(|zone| (entity, zone)))
        .filter(|(entity, zone)| {
            zone.contains(
                entity.position,
                entity.rotation_y_deg,
                [entity.scale.x, entity.scale.y, entity.scale.z],
                point,
            )
        })
        .max_by_key(|(entity, zone)| (zone.priority, usize::MAX - entity.id.0 as usize));
    best.map_or_else(
        || environment_outside_zones(world),
        |(_, zone)| zone.environment.as_str(),
    )
}

/// The environment outside every zone of `world`: its `audio_environment`'s, else
/// [`ENVIRONMENT_DEFAULT`].
pub fn environment_outside_zones(world: &crate::World) -> &str {
    world
        .audio_environment
        .as_ref()
        .map_or(ENVIRONMENT_DEFAULT, |a| a.environment.as_str())
}

/// A volume with an environment: where a listener inside it hears the layers of a sound event
/// tagged with that environment (`docs/design/sound.md`, *Zones*). A box turned by the entity's
/// yaw, or a polygon on the ground, from `depth_m` below the entity's position to `height_m`
/// above it. Its sizes are multiplied by the entity's scale. Of the zones holding a point,
/// the one with the highest `priority` names its environment.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AudioZone {
    /// `box` or `polygon`. Default `box`.
    pub shape: AudioZoneShape,
    /// Extent `[x, z]` of a box, metres (a polygon ignores it). Default `[4, 4]`.
    pub size: [f64; 2],
    /// The corners of a polygon on the ground, `[x, z]` in metres from the entity's position
    /// in its own frame (turned by its yaw), at least 3 and at most [`MAX_ZONE_CORNERS`]. A
    /// box ignores it. Default none.
    pub polygon: Vec<[f64; 2]>,
    /// Height above the entity's position, metres. Default 3.
    pub height_m: f64,
    /// Depth below the entity's position, metres. Default 0.
    pub depth_m: f64,
    /// The environment, a name as a pack's sound events tag their layers (`street`,
    /// `interior_small`): 1 to [`MAX_ENVIRONMENT_CHARS`] ASCII letters, digits, `-`, `_` and `.`.
    pub environment: String,
    /// Of the zones holding a point, the highest priority names its environment; on a tie
    /// the lower entity id. Default 0.
    pub priority: i32,
}

/// The footprint of an [`AudioZone`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AudioZoneShape {
    /// A box of `size` `[x, z]`, turned by the entity's yaw.
    #[default]
    Box,
    /// A polygon on the ground.
    Polygon,
}

impl Default for AudioZone {
    fn default() -> Self {
        AudioZone {
            shape: AudioZoneShape::Box,
            size: [4.0, 4.0],
            polygon: Vec::new(),
            height_m: 3.0,
            depth_m: 0.0,
            environment: ENVIRONMENT_DEFAULT.to_owned(),
            priority: 0,
        }
    }
}

impl AudioZone {
    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        for (axis, &v) in self.size.iter().enumerate() {
            ctx.range(
                || format!("audio_zone.size[{axis}]"),
                v,
                SHAPE_SIZE_MIN_M,
                SHAPE_SIZE_MAX_M,
                " metres",
            )?;
        }
        if self.shape == AudioZoneShape::Polygon {
            if self.polygon.len() < 3 {
                return Err(ctx.invalid(
                    "audio_zone.polygon",
                    format!("{} corners", self.polygon.len()),
                    "a polygon zone has at least 3 corners",
                ));
            }
            if self.polygon.len() > MAX_ZONE_CORNERS {
                return Err(ctx.invalid(
                    "audio_zone.polygon",
                    format!("{} corners", self.polygon.len()),
                    format!("a polygon zone has at most {MAX_ZONE_CORNERS} corners"),
                ));
            }
            for (i, corner) in self.polygon.iter().enumerate() {
                for (axis, &v) in corner.iter().enumerate() {
                    ctx.range(
                        || format!("audio_zone.polygon[{i}][{axis}]"),
                        v,
                        -SHAPE_SIZE_MAX_M,
                        SHAPE_SIZE_MAX_M,
                        " metres",
                    )?;
                }
            }
        }
        ctx.range(
            "audio_zone.height_m",
            self.height_m,
            SHAPE_SIZE_MIN_M,
            SHAPE_SIZE_MAX_M,
            " metres",
        )?;
        ctx.range(
            "audio_zone.depth_m",
            self.depth_m,
            0.0,
            SHAPE_SIZE_MAX_M,
            " metres",
        )?;
        if !is_environment_name(&self.environment) {
            return Err(ctx.invalid(
                "audio_zone.environment",
                &self.environment,
                format!(
                    "an environment is 1 to {MAX_ENVIRONMENT_CHARS} ASCII letters, digits, `-`, \
                     `_` and `.`, as a pack's sound event tags its layers"
                ),
            ));
        }
        Ok(())
    }

    /// Whether `point` (world metres) is inside the zone of an entity at `position`, turned
    /// `rotation_y_deg` and of the scale `(sx, sy, sz)`: between the floor and the ceiling,
    /// and within the footprint.
    pub fn contains(
        &self,
        position: [f64; 3],
        rotation_y_deg: f64,
        scale: [f64; 3],
        point: [f64; 3],
    ) -> bool {
        let [px, py, pz] = position;
        let [x, y, z] = point;
        if !point.iter().all(|c| c.is_finite()) {
            return false;
        }
        let top = py + self.height_m * scale[1];
        let floor = py - self.depth_m * scale[1];
        if !(y >= floor && y <= top) {
            return false;
        }
        let (dx, dz) = (x - px, z - pz);
        // World to local: the inverse of the entity's turn, counter-clockwise from above.
        let (sin, cos) = gamecraft_math::deg_to_rad(rotation_y_deg).psin_cos();
        let lx = dx * cos - dz * sin;
        let lz = dx * sin + dz * cos;
        match self.shape {
            AudioZoneShape::Box => {
                let [sx, sz] = self.size;
                lx.abs() <= sx * scale[0] / 2.0 && lz.abs() <= sz * scale[2] / 2.0
            }
            AudioZoneShape::Polygon => {
                let n = self.polygon.len();
                if n < 3 {
                    return false;
                }
                // The crossing number: a ray from the point along +x crosses the outline an
                // odd number of times when the point is inside.
                let mut inside = false;
                for i in 0..n {
                    let Some(a) = self.polygon.get(i) else {
                        break;
                    };
                    let Some(b) = self.polygon.get((i + 1) % n) else {
                        break;
                    };
                    let ((ax, az), (bx, bz)) = (
                        (a[0] * scale[0], a[1] * scale[2]),
                        (b[0] * scale[0], b[1] * scale[2]),
                    );
                    if (az > lz) != (bz > lz) {
                        let cross_x = ax + (lz - az) * (bx - ax) / (bz - az);
                        if lx < cross_x {
                            inside = !inside;
                        }
                    }
                }
                inside
            }
        }
    }
}

/// Whether `name` can be an environment (`street`, `interior_small`): 1 to
/// [`MAX_ENVIRONMENT_CHARS`] ASCII letters, digits, `-`, `_` and `.`.
pub fn is_environment_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_ENVIRONMENT_CHARS
        && !name.starts_with('.')
        && !name.contains("..")
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.')
}

/// The sound of a place where no zone says: the environment outside every `audio_zone`, and
/// how the window mixes what the listener hears (`docs/design/sound.md`, *The HDR window*).
/// A world without the entry has the defaults and writes the text it always wrote.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AudioEnvironment {
    /// The environment outside every zone. Default `open`.
    pub environment: String,
    /// The HDR window: a sound whose level at the ear is more than this many decibels under
    /// the loudest sound still sounding is not played. 0 to [`HDR_WINDOW_MAX_DB`]. Default 40.
    #[serde(skip_serializing_if = "hdr_window_is_default")]
    pub hdr_window_db: f64,
    /// How long the top of the window takes to fall by the window's height once nothing loud
    /// sounds, seconds, above 0 and at most [`HDR_RELEASE_MAX_S`]. Default 1.
    #[serde(skip_serializing_if = "hdr_release_is_default")]
    pub hdr_release_s: f64,
}

impl Default for AudioEnvironment {
    fn default() -> Self {
        AudioEnvironment {
            environment: ENVIRONMENT_DEFAULT.to_owned(),
            hdr_window_db: HDR_WINDOW_DEFAULT_DB,
            hdr_release_s: HDR_RELEASE_DEFAULT_S,
        }
    }
}

impl AudioEnvironment {
    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        if !is_environment_name(&self.environment) {
            return Err(ctx.invalid(
                "audio_environment.environment",
                &self.environment,
                format!(
                    "an environment is 1 to {MAX_ENVIRONMENT_CHARS} ASCII letters, digits, `-`, \
                     `_` and `.`, as a pack's sound event tags its layers"
                ),
            ));
        }
        ctx.range(
            "audio_environment.hdr_window_db",
            self.hdr_window_db,
            0.0,
            HDR_WINDOW_MAX_DB,
            " decibels",
        )?;
        ctx.range(
            "audio_environment.hdr_release_s",
            self.hdr_release_s,
            1e-3,
            HDR_RELEASE_MAX_S,
            " seconds",
        )?;
        Ok(())
    }
}

fn hdr_window_is_default(v: &f64) -> bool {
    *v == HDR_WINDOW_DEFAULT_DB
}

fn hdr_release_is_default(v: &f64) -> bool {
    *v == HDR_RELEASE_DEFAULT_S
}
