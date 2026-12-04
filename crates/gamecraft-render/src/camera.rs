//! Cameras: where a picture is taken from, and the views the engine offers.

use crate::RenderError;
use crate::plants;
use gamecraft_math::{DVec3, deg_to_rad, yaw_forward};
use gamecraft_world::{Entity, HeightField, TerrainSource, World};

/// Narrowest vertical field of view, degrees.
pub const FOV_MIN_DEG: f64 = 5.0;
/// Widest vertical field of view, degrees.
pub const FOV_MAX_DEG: f64 = 150.0;

/// Vertical field of view of [`Camera::framing`], degrees.
const FRAMING_FOV_DEG: f64 = 40.0;
/// How far above the horizon [`Camera::framing`] looks down from, degrees. The narrow field of
/// view keeps the perspective gentle, so a wide landscape can fill the picture; far land and
/// sky show above the terrain only when the relief or the margin leaves room.
const FRAMING_ELEVATION_DEG: f64 = 24.0;
/// Compass direction from the scene to [`Camera::framing`]: south-east.
const FRAMING_AZIMUTH_DEG: f64 = 135.0;
/// Share of the half frame the scene's corners may reach in [`Camera::framing`].
const FRAMING_MARGIN: f64 = 0.95;
/// The aspect [`Camera::framing`] assumes when given one that is not finite and positive.
const FRAMING_DEFAULT_ASPECT: f64 = 16.0 / 9.0;
/// Bisection steps of the framing distance.
const FRAMING_STEPS: u32 = 48;
/// Half extent of the box framed when the world holds nothing, metres.
const EMPTY_HALF_EXTENT_M: f64 = 10.0;
/// Smallest radius framed, metres.
const FRAMING_MIN_RADIUS_M: f64 = 1.0;
/// Vertical field of view of [`Camera::first_person`], degrees.
pub(crate) const FIRST_PERSON_FOV_DEG: f64 = 70.0;
/// How far ahead [`Camera::first_person`] puts its target, metres.
const LOOK_AHEAD_M: f64 = 10.0;
/// Vertical field of view of [`Camera::third_person`], degrees.
const THIRD_PERSON_FOV_DEG: f64 = 60.0;
/// How far above the entity's facing [`Camera::third_person`] looks down from, degrees.
const THIRD_PERSON_PITCH_DEG: f64 = 20.0;
/// The height an entity without a body is looked at, metres.
const DEFAULT_FOCUS_HEIGHT_M: f64 = 1.0;
/// Above this share of a full turn up or down, the view's up vector is north instead of +Y.
const STRAIGHT_UP_DOWN: f64 = 0.999;
/// Near plane of a view through a character's eyes (a first-person view, whose own body is
/// left out of the picture), metres: one centimetre, so that what the character holds is
/// drawn to its rear face (a rifle at a cheek weld puts its receiver's rear 5 to 10 cm from
/// the eye). VisionCraft's depth buffer is reversed-Z since v0.2.4, which resolves
/// `2^-24 x distance` at any near plane, so the near plane costs the far world nothing, and
/// such a view has no far plane ([`Planes::infinite_far`]) (`decisions.md`, 2026-12-01). The
/// simulation keeps a leaning or rising eye at least `gamecraft_sim::stance::EYE_CLEARANCE_M`
/// (12 cm) from what is solid, so this plane never cuts into a wall.
pub const NEAR_EYE_M: f64 = 0.01;
/// Near plane of any other camera inside the scene, metres. Anything may be right in front
/// of it: a third-person boom is pulled in to 0.4 m, which leaves 9 cm between the camera and
/// the shoulder of the character it looks at.
const NEAR_SCENE_M: f64 = 0.05;
/// The share of the way to the scene that a camera outside it keeps in front of its near
/// plane: the rest is margin for what moved since the scene was built.
const NEAR_APPROACH_SHARE: f64 = 0.5;
/// The far plane: at least this far, metres, so the endless ground runs to the horizon as it
/// always did, and this many times the distance to the farthest corner of the scene.
const FAR_MIN_M: f64 = 20_000.0;
const FAR_SHARE: f64 = 2.0;

/// The near and far planes of a view, metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Planes {
    /// Nearer than this nothing is drawn.
    pub near: f64,
    /// Farther than this nothing is drawn; ignored, and still where it would be, when the far
    /// plane is at infinity.
    pub far: f64,
    /// Whether the projection has no far plane (an infinite one): a view through a character's
    /// eyes, whose near plane is the nearest of all ([`Camera::planes_past`]).
    pub infinite_far: bool,
}

/// A perspective camera in world coordinates (metres, Y up).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    /// The eye.
    pub position: [f64; 3],
    /// The point looked at; the picture's centre.
    pub target: [f64; 3],
    /// Vertical field of view, degrees, 5 to 150.
    pub fov_y_deg: f64,
}

impl Camera {
    /// A view that frames the whole world from above and to the south-east.
    ///
    /// The box framed holds the terrain (the height field when given, else the terrain
    /// recipe's square and height range) and every entity from its base to its top. The camera
    /// looks at the box's centre from the south-east, 24 degrees above the horizon, with a
    /// 40 degree field of view, as close as it can while every corner of the box stays inside
    /// a frame of width / height `aspect` (with a 5 % margin). An `aspect` that is not finite
    /// and positive counts as 16 / 9. An empty world frames 20 m round the origin.
    pub fn framing(world: &World, heights: Option<&HeightField>, aspect: f64) -> Camera {
        let aspect = if aspect.is_finite() && aspect > 0.0 {
            aspect
        } else {
            FRAMING_DEFAULT_ASPECT
        };
        let (lo, hi) = world_bounds(world, heights);
        let centre = (lo + hi) * 0.5;
        let radius = ((hi - lo).length() * 0.5).max(FRAMING_MIN_RADIUS_M);
        let (az, el) = (
            deg_to_rad(FRAMING_AZIMUTH_DEG),
            deg_to_rad(FRAMING_ELEVATION_DEG),
        );
        let towards_camera = DVec3::new(az.sin() * el.cos(), el.sin(), -az.cos() * el.cos());
        let corners: Vec<DVec3> = (0..8)
            .map(|k| {
                DVec3::new(
                    if k & 1 == 0 { lo.x } else { hi.x },
                    if k & 2 == 0 { lo.y } else { hi.y },
                    if k & 4 == 0 { lo.z } else { hi.z },
                )
            })
            .collect();
        let at = |distance: f64| Camera {
            position: (centre + towards_camera * distance).to_array(),
            target: centre.to_array(),
            fov_y_deg: FRAMING_FOV_DEG,
        };
        let fits = |camera: &Camera| {
            corners.iter().all(|c| {
                camera
                    .project(c.to_array(), aspect)
                    .is_some_and(|[x, y]| x.abs() <= FRAMING_MARGIN && y.abs() <= FRAMING_MARGIN)
            })
        };
        // The bounding sphere fits at this distance (its angular radius is the margin's
        // angle), so the bisection keeps a distance that fits as its upper end.
        let half = deg_to_rad(FRAMING_FOV_DEG / 2.0);
        let angle = (FRAMING_MARGIN * half.tan()).atan();
        let mut far = radius / angle.sin() * 1.001;
        // A frame narrower than it is tall needs more room than the sphere's vertical fit.
        for _ in 0..FRAMING_STEPS {
            if fits(&at(far)) {
                break;
            }
            far *= 2.0;
        }
        let mut near = 0.0;
        for _ in 0..FRAMING_STEPS {
            let mid = (near + far) / 2.0;
            if fits(&at(mid)) {
                far = mid;
            } else {
                near = mid;
            }
        }
        at(far)
    }

    /// From a character's eyes, looking along its facing (`yaw_forward` of its
    /// `rotation_y_deg`), level. `None` when the entity has no character component.
    pub fn first_person(entity: &Entity) -> Option<Camera> {
        let character = entity.character()?;
        let eye = DVec3::from_array(entity.position) + DVec3::Y * character.eye_height_m;
        Some(Self::first_person_from(eye, entity.rotation_y_deg))
    }

    /// [`Camera::first_person`] from `eye`, looking along `looking_deg`: where a character's
    /// posture (stance, lean, free look) puts a running one's eyes.
    pub fn first_person_from(eye: DVec3, looking_deg: f64) -> Camera {
        let forward = yaw_forward(looking_deg);
        Camera {
            position: eye.to_array(),
            target: (eye + forward * LOOK_AHEAD_M).to_array(),
            fov_y_deg: FIRST_PERSON_FOV_DEG,
        }
    }

    /// Behind and above an entity, looking at it: `distance_m` metres from the point looked at
    /// (a character's eyes, half a shape's height, else 1 m above the base), 20 degrees above
    /// its facing. A distance that is not finite and positive gives a camera that
    /// [`PictureRequest::validate`](crate::PictureRequest::validate) refuses.
    pub fn third_person(entity: &Entity, distance_m: f64) -> Camera {
        let focus_height = if let Some(c) = entity.character() {
            c.eye_height_m
        } else if let Some(s) = entity.shape() {
            s.size[1] * entity.scale.y / 2.0
        } else {
            DEFAULT_FOCUS_HEIGHT_M
        };
        let focus = DVec3::from_array(entity.position) + DVec3::Y * focus_height;
        let forward = yaw_forward(entity.rotation_y_deg);
        let pitch = deg_to_rad(THIRD_PERSON_PITCH_DEG);
        let back = -forward * pitch.cos() + DVec3::Y * pitch.sin();
        Camera {
            position: (focus + back * distance_m).to_array(),
            target: focus.to_array(),
            fov_y_deg: THIRD_PERSON_FOV_DEG,
        }
    }

    /// From the camera component of `entity` ([`gamecraft_world::Camera`]): at the entity's
    /// position, looking where the entity faces (`yaw_forward` of its `rotation_y_deg`),
    /// tilted up or down by the camera's `pitch_deg`, with the camera's vertical field of
    /// view. `None` when the entity has no camera component. The camera's `exposure` is left
    /// to the host.
    pub fn of_entity(entity: &Entity) -> Option<Camera> {
        let camera = entity.camera()?;
        let pitch = deg_to_rad(camera.pitch_deg);
        let forward = yaw_forward(entity.rotation_y_deg) * pitch.cos() + DVec3::Y * pitch.sin();
        Some(Camera {
            position: entity.position,
            target: (DVec3::from_array(entity.position) + forward * LOOK_AHEAD_M).to_array(),
            fov_y_deg: camera.fov_y_deg,
        })
    }

    /// Checks that every number is finite, the field of view is within 5 to 150 degrees and
    /// the position is not the target. The error names the field and the value.
    pub fn validate(&self) -> Result<(), RenderError> {
        for (name, point) in [
            ("camera.position", self.position),
            ("camera.target", self.target),
        ] {
            for (axis, value) in point.iter().enumerate() {
                if !value.is_finite() {
                    return Err(RenderError::BadRequest(format!(
                        "{name}[{axis}] is {value}; it must be a finite number of metres"
                    )));
                }
            }
        }
        let fov = self.fov_y_deg;
        if !(fov.is_finite() && (FOV_MIN_DEG..=FOV_MAX_DEG).contains(&fov)) {
            return Err(RenderError::BadRequest(format!(
                "camera.fov_y_deg {fov} is outside {FOV_MIN_DEG} to {FOV_MAX_DEG} degrees; \
                 use for example 60"
            )));
        }
        let distance = (DVec3::from_array(self.target) - DVec3::from_array(self.position)).length();
        if !(distance.is_finite() && distance > 1e-6) {
            return Err(RenderError::BadRequest(format!(
                "camera.position {:?} equals camera.target; move the camera away from the \
                 point it looks at",
                self.position
            )));
        }
        Ok(())
    }

    /// Where `point` appears in a picture of width / height `aspect`: normalised device
    /// coordinates, x right and y up, -1 to 1 inside the frame. `None` when the point is not
    /// in front of the camera (or the camera is invalid).
    pub fn project(&self, point: [f64; 3], aspect: f64) -> Option<[f64; 2]> {
        let (eye, forward, right, up) = self.basis()?;
        let rel = DVec3::from_array(point) - eye;
        let depth = rel.dot(forward);
        if depth.is_nan() || depth <= 0.0 {
            return None;
        }
        let t = deg_to_rad(self.fov_y_deg / 2.0).tan();
        let ndc = [
            rel.dot(right) / (depth * t * aspect),
            rel.dot(up) / (depth * t),
        ];
        ndc.iter().all(|v| v.is_finite()).then_some(ndc)
    }

    /// The unit direction from the eye through the point `ndc` of a picture of width / height
    /// `aspect` ([`Camera::project`]'s coordinates: x right and y up, -1 to 1 inside the
    /// frame), for what a click on the picture meets. `None` when the camera is invalid or
    /// the point is not a number.
    pub fn direction(&self, ndc: [f64; 2], aspect: f64) -> Option<DVec3> {
        let (_, forward, right, up) = self.basis()?;
        let [x, y] = ndc;
        if !(x.is_finite() && y.is_finite() && aspect.is_finite() && aspect > 0.0) {
            return None;
        }
        let t = deg_to_rad(self.fov_y_deg / 2.0).tan();
        let dir = forward + right * (x * t * aspect) + up * (y * t);
        dir.try_normalize().filter(|d| d.is_finite())
    }

    /// The eye and the unit forward, right and up vectors of the view.
    fn basis(&self) -> Option<(DVec3, DVec3, DVec3, DVec3)> {
        let eye = DVec3::from_array(self.position);
        let forward = (DVec3::from_array(self.target) - eye).try_normalize()?;
        let world_up = view_up(forward);
        let right = forward.cross(world_up).try_normalize()?;
        let up = right.cross(forward);
        Some((eye, forward, right, up))
    }

    /// The near and far planes chosen for what this camera is for. `scene` is the box of
    /// everything drawn that has a place (the terrain, the entities), `floors` the heights of
    /// the planes drawn without end under or over it (the ground, the sea), and
    /// `from_the_eyes` whether this is a view through a character's eyes.
    ///
    /// VisionCraft's depth buffer is `Depth32Float`, reversed-Z since v0.2.4: two surfaces are
    /// told apart from about `2^-24 x distance` on, whatever the near plane (0.06 mm at 1 m,
    /// 0.6 mm at 10 m, 0.024 mm at 400 m; `visioncraft_render::projection::depth_resolution`),
    /// where the standard buffer needed `2^-24 x distance^2 / near` (9.6 cm at 400 m for the
    /// 10 cm this plane was; `decisions.md`, 2026-11-30 and 2026-12-01). So the near plane is
    /// only as far as what stands in front of the camera allows:
    ///
    /// - through a character's eyes: [`NEAR_EYE_M`], 1 cm, and no far plane
    ///   ([`Planes::infinite_far`]: `Mat4::perspective_infinite_rh`, as exact at 5 km as at
    ///   1 m, and what VisionCraft recommends once the near plane is under about 5 cm);
    /// - inside the scene's box, or without a scene: [`NEAR_SCENE_M`], since anything may be
    ///   right in front of the camera;
    /// - outside the scene: [`NEAR_APPROACH_SHARE`] of the way to its box and to the nearest
    ///   endless plane, whichever is shorter, and never less than the near plane of what the
    ///   camera is for. An overview of a large scene seen from kilometres away so resolves
    ///   millimetres where the distance to the point looked at gave centimetres.
    ///
    /// The far plane of these is [`FAR_SHARE`] times the distance to the farthest corner of
    /// the scene, at least [`FAR_MIN_M`]: the far plane of a float depth buffer hardly matters
    /// for its resolution, and the ground must keep running to the horizon. A scene box or a
    /// scene so far that the numbers are not finite counts as no scene, and the near plane
    /// never reaches half the far plane.
    /// For a view through the eyes whose near plane goes past its own when `eye_near_m` says
    /// so (an aperture sight aimed through as a weld is: [`crate::held::sight_near_m`]):
    /// never nearer than [`NEAR_EYE_M`], and nothing to a view from anywhere else.
    pub(crate) fn planes_past(
        &self,
        scene: Option<(DVec3, DVec3)>,
        floors: impl IntoIterator<Item = f64>,
        from_the_eyes: bool,
        eye_near_m: Option<f64>,
    ) -> Planes {
        let eye = DVec3::from_array(self.position);
        let inside = if from_the_eyes {
            eye_near_m
                .filter(|near| near.is_finite() && *near >= NEAR_EYE_M)
                .unwrap_or(NEAR_EYE_M)
        } else {
            NEAR_SCENE_M
        };
        let Some((lo, hi)) = scene.filter(|(lo, hi)| lo.is_finite() && hi.is_finite()) else {
            return Planes {
                near: inside,
                far: FAR_MIN_M,
                infinite_far: from_the_eyes,
            };
        };
        let mut near = inside;
        // The nearest endless plane: a camera little above the ground sees that ground close
        // by, whatever the scene's box is worth.
        let approach = eye.distance(eye.clamp(lo, hi));
        let reach = floors
            .into_iter()
            .filter(|y| y.is_finite())
            .map(|y| (eye.y - y).abs())
            .fold(approach, f64::min);
        // Half the way, and never less than the camera's own near plane.
        if reach.is_finite() {
            near = near.max(reach * NEAR_APPROACH_SHARE);
        }
        let farthest = (0..8)
            .map(|k| {
                DVec3::new(
                    if k & 1 == 0 { lo.x } else { hi.x },
                    if k & 2 == 0 { lo.y } else { hi.y },
                    if k & 4 == 0 { lo.z } else { hi.z },
                )
            })
            .map(|c| eye.distance(c))
            .fold(0.0, f64::max);
        // A scene so far that the numbers overflow keeps the planes of no scene.
        let far = match farthest * FAR_SHARE {
            f if f.is_finite() => f.max(FAR_MIN_M),
            _ => FAR_MIN_M,
        };
        Planes {
            near: if near.is_finite() {
                near.min(far / 2.0)
            } else {
                inside
            },
            far,
            infinite_far: from_the_eyes,
        }
    }

    /// The view and projection matrices (depth 0 to 1, between `planes`; to infinity when
    /// the far plane is) and the eye, for a picture of width / height `aspect`. The camera
    /// must be valid and `planes` finite with `0 < near < far`. Both projections are the
    /// standard right-handed ones VisionCraft takes (`projection::perspective`): it keeps this
    /// matrix for its own CPU work and gives the GPU a reversed copy.
    pub(crate) fn matrices(
        &self,
        aspect: f64,
        planes: Planes,
    ) -> (glam::Mat4, glam::Mat4, glam::Vec3) {
        let eye = DVec3::from_array(self.position);
        let target = DVec3::from_array(self.target);
        let forward = (target - eye).normalize_or(DVec3::NEG_Z);
        let view = glam::DMat4::look_at_rh(eye, target, view_up(forward));
        let fov = deg_to_rad(self.fov_y_deg);
        let proj = if planes.infinite_far {
            glam::DMat4::perspective_infinite_rh(fov, aspect, planes.near)
        } else {
            glam::DMat4::perspective_rh(fov, aspect, planes.near, planes.far)
        };
        (view.as_mat4(), proj.as_mat4(), eye.as_vec3())
    }
}

/// The up vector of a view looking along `forward`: +Y, or north when looking straight up or
/// down.
fn view_up(forward: DVec3) -> DVec3 {
    if forward.y.abs() > STRAIGHT_UP_DOWN {
        DVec3::NEG_Z
    } else {
        DVec3::Y
    }
}

/// The box holding the terrain and every entity from its base to its top.
pub(crate) fn world_bounds(world: &World, heights: Option<&HeightField>) -> (DVec3, DVec3) {
    let mut lo = DVec3::splat(f64::INFINITY);
    let mut hi = DVec3::splat(f64::NEG_INFINITY);
    let mut add = |p: DVec3| {
        if p.is_finite() {
            lo = lo.min(p);
            hi = hi.max(p);
        }
    };
    if let Some(h) = heights {
        let ([x0, z0], [x1, z1]) = (h.min(), h.max());
        let (y0, y1) = h.height_range();
        add(DVec3::new(x0, f64::from(y0), z0));
        add(DVec3::new(x1, f64::from(y1), z1));
    } else if let Some(t) = &world.terrain {
        let half = t.size_m / 2.0;
        let (y0, y1) = match t.source {
            TerrainSource::Flat { height_m } => (height_m, height_m),
            TerrainSource::Noise { relief_m, .. } => (-relief_m / 2.0, relief_m / 2.0),
            TerrainSource::Grid { ref heights, .. } => heights
                .iter()
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), h| {
                    (lo.min(*h), hi.max(*h))
                }),
            // Without its samples (the host hands them over after the command) the ground
            // is at 0.
            TerrainSource::Heightmap { ref tiles, .. } => {
                let (lo, hi) = tiles.height_range();
                (f64::from(lo), f64::from(hi))
            }
        };
        add(DVec3::new(-half, y0, -half));
        add(DVec3::new(half, y1, half));
    }
    for e in world.entities() {
        // An item in a slot has no place in the world.
        if world.is_stowed(e.id) {
            continue;
        }
        let base = DVec3::from_array(e.position);
        add(base);
        add(base + DVec3::Y * entity_height(e));
    }
    if lo.x > hi.x {
        let h = EMPTY_HALF_EXTENT_M;
        return (DVec3::new(-h, 0.0, -h), DVec3::new(h, 2.0, h));
    }
    (lo, hi)
}

/// How tall an entity stands, metres: its shape, its character, or its plant when mature.
fn entity_height(e: &Entity) -> f64 {
    let shape = e.shape().map_or(0.0, |s| s.size[1] * e.scale.y);
    let character = e.character().map_or(0.0, |c| c.height_m);
    let plant = e.plant().map_or(0.0, |p| {
        plants::mature_height_m(&p.species).unwrap_or(0.0) * p.growth * e.scale.middle()
    });
    shape.max(character).max(plant)
}
