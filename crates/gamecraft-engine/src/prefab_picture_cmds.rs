//! A picture of one prefab alone: `prefab.picture`. The engine draws nothing (nothing below
//! L4 touches a GPU): the command *describes* the shot ([`PrefabShot`]), a world that holds
//! the prefab alone at the origin on a neutral plate under one fixed sky, with the camera
//! that frames it, and a host with a renderer draws it as it draws `view.render`
//! (`gamecraft_automation::Pictures::prefab`). The same prefab gives the same shot in every
//! world and on every machine, so a window keeps the pictures by prefab and content hash:
//! the game master's catalog shows them as tiles (`docs/design/game-master-ui.md`, §5).

use crate::error::{CommandError, bad, failed};
use crate::params::Params;
use crate::session::{Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, nearest, param, spec};
use gamecraft_math::{DVec3, Portable, StateHasher};
use gamecraft_world::{Component, EntityDraft, Shape, ShapeKind, Spawn, World};
use serde_json::{Value, json};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[Registration {
    spec: picture_spec,
    handler: Handler::Query(picture),
}];

/// The least and the largest side of the picture, pixels (a tile is 96).
pub const SIZE_MIN_PX: u32 = 16;
pub const SIZE_MAX_PX: u32 = 1024;
/// The side of the picture when the request gives none, pixels: the catalog's tile.
pub const SIZE_DEFAULT_PX: u32 = 96;
/// How far the prefab may be turned in the picture, degrees either way.
pub const YAW_MAX_DEG: f64 = 360.0;
/// The vertical field of view of the picture, degrees.
pub const CAMERA_FOV_Y_DEG: f64 = 35.0;
/// Where the camera stands around the prefab: to the front and the left of it (a prefab faces
/// -Z, as a model does), and above the horizon.
const CAMERA_AZIMUTH_DEG: f64 = 34.0;
const CAMERA_ELEVATION_DEG: f64 = 28.0;
/// How much room the picture leaves round the prefab: its bounding sphere takes a share
/// `1 / CAMERA_MARGIN` of the field of view.
const CAMERA_MARGIN: f64 = 1.12;
/// The sky's hour: the morning sun of the default day and latitude, clear and still.
const LIGHT_HOUR: f64 = 11.0;
/// The seed of the shot's world: its sky's clouds are the same whatever world asked.
const SHOT_SEED: u64 = 1;
/// The plate the prefab stands on: a neutral grey slab, its top at the prefab's base.
pub const PLATE_NAME: &str = "Plate";
pub const PLATE_COLOUR: [f32; 3] = [0.3, 0.31, 0.32];
pub const PLATE_THICKNESS_M: f64 = 0.1;
/// The plate reaches this share of the prefab's reach beyond it, and at least a metre.
const PLATE_SHARE: f64 = 1.25;
const PLATE_MIN_REACH_M: f64 = 1.0;
/// The reach and the height of a prefab nothing measures (a zone, a trigger): as the ghost's.
pub const DEFAULT_RADIUS_M: f64 = 0.5;
pub const DEFAULT_HEIGHT_M: f64 = 2.0;
/// Levels of prefabs inside prefabs the extent and the content hash follow.
const NESTING: usize = 4;

fn picture_spec() -> CommandSpec {
    spec(
        "prefab.picture",
        "Picture Of Prefab",
        "A picture of one prefab alone: an instance of it at the origin of an empty world, on a \
         neutral grey plate, under one clear morning sky, seen from the front left and above by \
         a camera that frames its reach and height. The engine describes the shot (the world, \
         the camera, the content hash of the prefab) and a host with a renderer draws it as it \
         draws view.render: the answer carries the PNG there (`base64`), and a session without \
         one answers the description with `drawn: false`. The same prefab gives the same pixels \
         in every world and on every machine, so a window keeps them by prefab and content hash \
         (the game master's catalog, docs/design/game-master-ui.md, §5).",
        vec![
            param(
                "prefab",
                T::String,
                "The id of the prefab (`prefab.list` names them).",
            )
            .required(),
            param(
                "size_px",
                T::Integer,
                &format!(
                    "The side of the square picture, pixels, {SIZE_MIN_PX} to {SIZE_MAX_PX}. \
                     Default {SIZE_DEFAULT_PX}."
                ),
            )
            .default(json!(SIZE_DEFAULT_PX)),
            param(
                "yaw_deg",
                T::Number,
                &format!(
                    "How far the prefab is turned about +Y in the picture, degrees, \
                     -{YAW_MAX_DEG:.0} to {YAW_MAX_DEG:.0}: 0 shows its front. Default 0."
                ),
            )
            .unit("degrees")
            .default(json!(0)),
            param(
                "path",
                T::String,
                "A .png file inside the host's write root; left out, the picture is in the \
                 answer (`base64`). A host without a write root refuses it.",
            ),
        ],
        "{prefab, size_px, yaw_deg, camera: {position, target, fov_y_deg}, extent_m: {radius, \
height}, content, drawn: false}; a host with a renderer answers the same with `drawn: true` \
and `{mime, base64}`, or `{path, bytes}` with `path`, then `width`, `height`, `renderer` and \
`problems`",
        json!({"prefab": "marker"}),
    )
}

fn picture(session: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let prefab = p.str("prefab")?.ok_or_else(|| {
        bad("`prefab` must be given: the id of a prefab (prefab.list names them)")
    })?;
    let size_px = p.u32("size_px")?.unwrap_or(SIZE_DEFAULT_PX);
    let yaw_deg = p.f64("yaw_deg")?.unwrap_or(0.0);
    let shot = session.prefab_shot(prefab, size_px, yaw_deg)?;
    Ok(shot.described())
}

/// Where the picture is taken from: a camera at `position` looking at `target`, metres in the
/// shot's world, with a vertical field of view in degrees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShotCamera {
    pub position: [f64; 3],
    pub target: [f64; 3],
    pub fov_y_deg: f64,
}

/// What `prefab.picture` asks a host to draw: the engine's description of the shot.
#[derive(Clone, Debug)]
pub struct PrefabShot {
    /// The prefab's id.
    pub prefab: String,
    /// The side of the square picture, pixels.
    pub size_px: u32,
    /// How far the instance is turned, degrees.
    pub yaw_deg: f64,
    /// The world of the picture: the prefab alone, an instance of it at the origin turned by
    /// `yaw_deg`, on a plate ([`PLATE_NAME`]), without terrain, the world's prefabs, layers,
    /// materials, surfaces and sheets kept, under the fixed sky. Nothing else of the world is
    /// in it.
    pub world: World,
    /// Where the picture is taken from.
    pub camera: ShotCamera,
    /// The reach and the height the camera framed, metres from and above where the instance
    /// stands.
    pub radius_m: f64,
    pub height_m: f64,
    /// A hash of what the prefab is (its components and children, and those of the prefabs
    /// nested in it): a cache's key together with the id, the size and the turn.
    pub content: u64,
}

impl PrefabShot {
    /// The shot as a command answers it without a picture: `drawn` is false.
    pub fn described(&self) -> Value {
        json!({
            "prefab": self.prefab,
            "size_px": self.size_px,
            "yaw_deg": self.yaw_deg,
            "camera": {
                "position": self.camera.position,
                "target": self.camera.target,
                "fov_y_deg": self.camera.fov_y_deg,
            },
            "extent_m": {"radius": self.radius_m, "height": self.height_m},
            "content": format!("{:016x}", self.content),
            "drawn": false,
        })
    }

    /// The key a renderer syncs the shot's scene by: another one than every revision of a
    /// session's own world (a small growing number), and another for another prefab, turn,
    /// size or content.
    pub fn revision(&self) -> u64 {
        let mut hasher = StateHasher::new();
        hasher.write_u64(self.content);
        hasher.write_f64(self.yaw_deg);
        hasher.write_u32(self.size_px);
        hasher.write_str(&self.prefab);
        u64::MAX ^ hasher.finish()
    }
}

impl Session {
    /// The shot `prefab.picture` describes for the prefab `prefab` of the world shown
    /// ([`Session::current_world`]): a picture of `size_px` pixels square, the instance turned
    /// `yaw_deg`. Errors name the parameter that is wrong.
    pub fn prefab_shot(
        &self,
        prefab: &str,
        size_px: u32,
        yaw_deg: f64,
    ) -> Result<PrefabShot, CommandError> {
        if !(SIZE_MIN_PX..=SIZE_MAX_PX).contains(&size_px) {
            return Err(bad(format!(
                "`size_px` must be a whole number of pixels from {SIZE_MIN_PX} to {SIZE_MAX_PX}, got \
                 {size_px}; for example {SIZE_DEFAULT_PX}"
            )));
        }
        if !yaw_deg.is_finite() || yaw_deg.abs() > YAW_MAX_DEG {
            return Err(bad(format!(
                "`yaw_deg` must be a number of degrees from -{YAW_MAX_DEG:.0} to {YAW_MAX_DEG:.0}, \
                 got {yaw_deg}; for example 0"
            )));
        }
        self.shot_of(prefab, size_px, yaw_deg)
    }

    /// [`Session::prefab_shot`] once the parameters are checked to be in range.
    fn shot_of(
        &self,
        prefab: &str,
        size_px: u32,
        yaw_deg: f64,
    ) -> Result<PrefabShot, CommandError> {
        let source = self.current_world();
        let Some(definition) = source.prefab(prefab) else {
            return Err(unknown_prefab(source, prefab));
        };
        let Some((radius_m, height_m)) = extent(source, definition, 0) else {
            return Err(failed(format!(
                "the prefab \"{}\" could not be measured",
                crate::spec::excerpt(prefab)
            )));
        };
        let content = prefab_content(source, prefab);
        let world = stage(source, prefab, yaw_deg, radius_m)?;
        let camera = frame(radius_m, height_m);
        Ok(PrefabShot {
            prefab: prefab.to_string(),
            size_px,
            yaw_deg,
            world,
            camera,
            radius_m,
            height_m,
            content,
        })
    }
}

/// The error for a `prefab` that names none: the nearest id, when there is one.
fn unknown_prefab(world: &World, id: &str) -> CommandError {
    let ids: Vec<&str> = world.prefabs.iter().map(|p| p.id.as_str()).collect();
    let hint = nearest(id, ids.iter().copied())
        .map(|n| format!("; did you mean \"{n}\"?"))
        .unwrap_or_default();
    let said = if ids.is_empty() {
        format!(
            "`prefab` names no prefab: the world has none (add one with prefab.add); \"{}\" is \
             not one",
            crate::spec::excerpt(id)
        )
    } else {
        format!(
            "`prefab` names no prefab: no prefab has the id \"{}\"; prefab.list lists them{hint}",
            crate::spec::excerpt(id)
        )
    };
    bad(said)
}

/// The world of the picture: the world shown with nothing in it but an instance of `prefab`
/// at the origin, turned by `yaw_deg`, on the plate under it. The prefabs, the collision
/// layers, the materials, the surfaces and the sheets stay (an instance's components name
/// them), and so do the measurements of the models; the terrain, the scenario, the sounds and
/// the network settings go. The sky is the fixed one, the seed the fixed one: a shot of a
/// prefab is the same in every world.
fn stage(source: &World, prefab: &str, yaw_deg: f64, radius_m: f64) -> Result<World, CommandError> {
    let mut world = source.clone();
    let ids: Vec<gamecraft_world::EntityId> = world.entities().map(|e| e.id).collect();
    world.remove_entities(&ids);
    world.name = "prefab picture".into();
    world.seed = SHOT_SEED;
    world.terrain = None;
    world.environment.time_of_day_h = LIGHT_HOUR;
    world.environment.wind_speed_mps = 0.0;
    world.environment.cloud_cover = 0.0;
    world.view = Default::default();
    world.vars.clear();
    world.objectives.clear();
    world.timers.clear();
    world.triggers.clear();
    world.scripts.clear();
    world.sound = None;
    world.network = None;
    world.audio = None;
    world.audio_environment = None;
    world.deformation = None;
    let reach = radius_m * PLATE_SHARE + PLATE_MIN_REACH_M;
    let said = |what: &str, why: gamecraft_world::WorldError| {
        failed(format!(
            "the {what} of the picture could not be placed: {why}"
        ))
    };
    world
        .add_entity(EntityDraft {
            name: PLATE_NAME.into(),
            // Its top is where the prefab stands.
            position: [0.0, -PLATE_THICKNESS_M * 0.5, 0.0],
            components: vec![Component::Shape(Shape {
                kind: ShapeKind::Box,
                size: [2.0 * reach, PLATE_THICKNESS_M, 2.0 * reach],
                color: PLATE_COLOUR,
                solid: false,
                visible: true,
                ..Shape::default()
            })],
            ..EntityDraft::default()
        })
        .map_err(|why| said("plate", why))?;
    world
        .spawn_prefab(
            prefab,
            Spawn {
                rotation_y_deg: yaw_deg,
                ..Spawn::default()
            },
        )
        .map_err(|why| said("prefab", why))?;
    Ok(world)
}

/// The camera of the picture: one that frames a sphere of the prefab's reach and height
/// ([`extent`]), whole and with room to spare, from the front left and above.
fn frame(radius_m: f64, height_m: f64) -> ShotCamera {
    let target = DVec3::new(0.0, height_m * 0.5, 0.0);
    let half_height = height_m * 0.5;
    let bound = (radius_m * radius_m + half_height * half_height)
        .sqrt()
        .max(0.05);
    let half = (CAMERA_FOV_Y_DEG * 0.5).to_radians();
    let distance = bound / half.psin() * CAMERA_MARGIN;
    let azimuth = CAMERA_AZIMUTH_DEG.to_radians();
    let elevation = CAMERA_ELEVATION_DEG.to_radians();
    // In front of the prefab is -Z, to its left -X.
    let away = DVec3::new(
        -azimuth.psin() * elevation.pcos(),
        elevation.psin(),
        -azimuth.pcos() * elevation.pcos(),
    );
    ShotCamera {
        position: (target + away * distance).to_array(),
        target: target.to_array(),
        fov_y_deg: CAMERA_FOV_Y_DEG,
    }
}

/// The reach in the ground plane and the height of what `prefab` places, around and above
/// where an instance stands: its own components' and its children's (offsets included),
/// `depth` levels of prefabs inside prefabs deep. `None` for one the world no longer has.
pub fn extent(world: &World, prefab: &gamecraft_world::Prefab, depth: usize) -> Option<(f64, f64)> {
    let mut radius = 0.0f64;
    let mut height = 0.0f64;
    take(
        world,
        &prefab.components,
        DVec3::ZERO,
        &mut radius,
        &mut height,
    );
    for child in &prefab.children {
        let offset = DVec3::from_array(child.offset);
        let base = if offset.is_finite() {
            offset
        } else {
            DVec3::ZERO
        };
        take(world, &child.components, base, &mut radius, &mut height);
        if let Some(nested) = child.prefab.as_deref().and_then(|id| world.prefab(id))
            && depth < NESTING
            && let Some((r, top)) = extent(world, nested, depth + 1)
        {
            radius = radius.max(r + DVec3::new(base.x, 0.0, base.z).length());
            height = height.max(top + base.y);
        }
    }
    let radius = if radius.is_finite() && radius > 0.0 {
        radius
    } else {
        DEFAULT_RADIUS_M
    };
    let height = if height.is_finite() && height > 0.0 {
        height
    } else {
        DEFAULT_HEIGHT_M
    };
    Some((radius, height))
}

/// The reach in the ground plane and the height of one component: a shape's footprint and
/// its size, a character's capsule, a model's measured bounds (times the model's scale);
/// `None` for a component that draws nothing to measure.
fn reach(world: &World, component: &Component) -> Option<(f64, f64)> {
    let (r, top) = match component {
        Component::Shape(shape) => {
            let [sx, sy, sz] = shape.size;
            (DVec3::new(sx, 0.0, sz).length() * 0.5, sy)
        }
        Component::Character(c) => (c.radius_m, c.height_m),
        Component::Model(model) => match world.model_bounds(&model.asset).copied() {
            Some(b) if b.is_valid() => {
                let [min_x, _, min_z] = b.min;
                let [max_x, max_y, max_z] = b.max;
                let far = min_x
                    .abs()
                    .max(max_x.abs())
                    .max(min_z.abs())
                    .max(max_z.abs());
                (far * model.scale, max_y * model.scale)
            }
            _ => return None,
        },
        _ => return None,
    };
    (r.is_finite() && top.is_finite()).then_some((r, top))
}

/// Folds the components' reach and height, `offset` from where the instance stands, into
/// `radius` and `height`.
fn take(
    world: &World,
    components: &[Component],
    offset: DVec3,
    radius: &mut f64,
    height: &mut f64,
) {
    for component in components {
        if let Some((r, top)) = reach(world, component) {
            *radius = (*radius).max(r + DVec3::new(offset.x, 0.0, offset.z).length());
            *height = (*height).max(top + offset.y);
        }
    }
}

/// A hash of what the prefab `prefab` is: its definition as the file format writes it, and
/// that of every prefab nested in it (in id order, so the order of the list does not count).
/// What a picture of it is kept by, with its id: an edit gives another hash, and so does an
/// edit of a prefab it nests.
pub fn prefab_content(world: &World, prefab: &str) -> u64 {
    let mut nested: Vec<&str> = Vec::new();
    collect_nested(world, prefab, 0, &mut nested);
    nested.sort_unstable();
    nested.dedup();
    let mut hasher = StateHasher::new();
    hasher.write_str(prefab);
    for id in nested {
        if let Some(definition) = world.prefab(id)
            && let Ok(text) = serde_json::to_string(definition)
        {
            hasher.write_str(id);
            hasher.write_bytes(text.as_bytes());
        }
    }
    hasher.finish()
}

/// The ids of the prefabs under `prefab`, `depth` levels deep.
fn collect_nested<'a>(world: &'a World, prefab: &'a str, depth: usize, out: &mut Vec<&'a str>) {
    out.push(prefab);
    let Some(definition) = world.prefab(prefab) else {
        return;
    };
    if depth >= NESTING {
        return;
    }
    for child in &definition.children {
        if let Some(inner) = child.prefab.as_deref()
            && !out.contains(&inner)
        {
            collect_nested(world, inner, depth + 1, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CAMERA_FOV_Y_DEG, DEFAULT_HEIGHT_M, DEFAULT_RADIUS_M, PLATE_COLOUR, PLATE_NAME,
        PLATE_THICKNESS_M, SHOT_SEED, SIZE_DEFAULT_PX, SIZE_MAX_PX, SIZE_MIN_PX,
    };
    use crate::error::CommandError;
    use crate::session::Session;
    use gamecraft_math::{DVec3, Portable};
    use gamecraft_world::{Component, Prefab, Shape, ShapeKind};
    use serde_json::{Value, json};

    fn described(shot: &crate::prefab_picture_cmds::PrefabShot) -> serde_json::Value {
        shot.described()
    }

    #[test]
    fn the_marker_is_shot_alone_on_its_plate_under_the_fixed_sky() {
        let mut world = crate::example_world();
        world.environment.time_of_day_h = 21.5;
        world.environment.wind_speed_mps = 9.0;
        world.seed = 99;
        let session = Session::new(world);
        let shot = session
            .prefab_shot("marker", SIZE_DEFAULT_PX, 0.0)
            .expect("the shot");
        // The world of the world shown stays what it was.
        assert_eq!(session.current_world().seed, 99);
        assert_eq!(session.current_world().environment.time_of_day_h, 21.5);
        let world = &shot.world;
        assert_eq!(world.seed, SHOT_SEED, "the sky is the same in every world");
        assert_eq!(world.environment.time_of_day_h, 11.0);
        assert_eq!(world.environment.wind_speed_mps, 0.0);
        assert_eq!(world.environment.cloud_cover, 0.0);
        assert!(world.terrain.is_none());
        assert!(world.vars.is_empty() && world.objectives.is_empty());
        assert!(world.prefabs.iter().any(|p| p.id == "marker"));
        // Only the plate and the one instance.
        let plate = world
            .entities()
            .find(|e| e.name == PLATE_NAME)
            .expect("the plate");
        let Component::Shape(shape) = plate.components.first().expect("the plate's shape") else {
            panic!("the plate is a shape");
        };
        assert_eq!(shape.kind, ShapeKind::Box);
        assert_eq!(shape.color, PLATE_COLOUR);
        assert!(!shape.solid);
        assert_eq!(
            plate.position[1],
            -PLATE_THICKNESS_M * 0.5,
            "its top is the ground"
        );
        assert_eq!(shape.size[1], PLATE_THICKNESS_M);
        let marker = world.prefab_instances("marker");
        assert_eq!(marker.len(), 1, "one instance");
        let instance = world.entity(marker[0]).expect("the instance");
        assert_eq!(instance.position, [0.0; 3]);
        assert_eq!(instance.rotation_y_deg, 0.0);
        assert_eq!(
            world.entities().count(),
            2,
            "the plate and the instance: nothing of the world"
        );
    }

    #[test]
    fn the_camera_frames_the_reach_and_height_from_the_front_left_and_above() {
        let session = Session::new(crate::example_world());
        let shot = session
            .prefab_shot("marker", SIZE_DEFAULT_PX, 0.0)
            .expect("the shot");
        // The marker: a cylinder 0.4 m wide and 1.5 m high. Its reach is its footprint's,
        // as the ghost's ring is: half the diagonal of its box.
        assert!(
            (shot.radius_m - 0.2 * 2.0f64.sqrt()).abs() < 1e-9,
            "{}",
            shot.radius_m
        );
        assert!((shot.height_m - 1.5).abs() < 1e-9, "{}", shot.height_m);
        let camera = shot.camera;
        let target = DVec3::new(0.0, 0.75, 0.0);
        assert_eq!(DVec3::from_array(camera.target), target);
        assert_eq!(camera.fov_y_deg, CAMERA_FOV_Y_DEG);
        let position = DVec3::from_array(camera.position);
        assert!(
            position.z < 0.0 && position.x < 0.0,
            "in front of it and to its left: {position}"
        );
        assert!(position.y > target.y, "above it: {position}");
        // Every point of a sphere round the prefab is inside the field of view, with room.
        let bound = ((shot.radius_m * shot.radius_m) + 0.75 * 0.75).sqrt();
        let distance = (position - target).length();
        let half_angle = (bound / distance).pasin().to_degrees();
        assert!(
            half_angle * 2.0 < CAMERA_FOV_Y_DEG && half_angle * 2.0 > CAMERA_FOV_Y_DEG * 0.75,
            "the prefab fills {half_angle} of {} degrees",
            CAMERA_FOV_Y_DEG * 0.5
        );
    }

    #[test]
    fn the_turn_turns_the_prefab_and_the_picture_stays_the_same_twice() {
        let session = Session::new(crate::example_world());
        let first = session.prefab_shot("marker", 96, 0.0).expect("the shot");
        let again = session.prefab_shot("marker", 96, 0.0).expect("the shot");
        assert_eq!(described(&first), described(&again));
        assert_eq!(first.revision(), again.revision());
        let turned = session.prefab_shot("marker", 96, 90.0).expect("the shot");
        let instance = turned
            .world
            .entity(turned.world.prefab_instances("marker")[0])
            .expect("the instance");
        assert_eq!(instance.rotation_y_deg, 90.0);
        assert_eq!(
            turned.camera, first.camera,
            "the camera stays; the prefab turns"
        );
        assert_ne!(turned.revision(), first.revision(), "another picture");
        let big = session.prefab_shot("marker", 128, 0.0).expect("the shot");
        assert_ne!(big.revision(), first.revision());
        assert_eq!(
            big.camera, first.camera,
            "the size does not move the camera"
        );
    }

    #[test]
    fn the_content_follows_the_prefab_and_what_it_nests_not_the_rest_of_the_world() {
        let mut world = crate::example_world();
        world
            .put_prefab(Prefab {
                id: "post".into(),
                name: "Post".into(),
                components: vec![Component::Shape(Shape {
                    kind: ShapeKind::Cylinder,
                    size: [0.1, 1.0, 0.1],
                    ..Shape::default()
                })],
                children: Vec::new(),
            })
            .expect("a second prefab");
        let mut session = Session::new(world);
        let marker = session.prefab_shot("marker", 96, 0.0).expect("the shot");
        let post = session.prefab_shot("post", 96, 0.0).expect("the shot");
        assert_ne!(marker.content, post.content);
        // Another entity in the world changes no picture of a prefab.
        session
            .run("entity.add", &json!({"name": "Crate", "at": [3.0, 4.0]}))
            .expect("an entity");
        assert_eq!(
            session
                .prefab_shot("marker", 96, 0.0)
                .expect("the shot")
                .content,
            marker.content
        );
        // Another prefab's change is not in it...
        session
            .run("prefab.set", &json!({"id": "post", "components": [{"type": "shape", "kind": "box", "size": [1.0, 2.0, 1.0]}]}))
            .expect("the post changed");
        assert_eq!(
            session
                .prefab_shot("marker", 96, 0.0)
                .expect("the shot")
                .content,
            marker.content
        );
        // ... but the prefab's own is.
        session
            .run(
                "prefab.set",
                &json!({"id": "marker", "components": [
                    {"type": "shape", "kind": "cylinder", "size": [0.6, 1.5, 0.6]},
                    {"type": "tags", "tags": ["marker"]}
                ]}),
            )
            .expect("the marker changed");
        let changed = session.prefab_shot("marker", 96, 0.0).expect("the shot");
        assert_ne!(changed.content, marker.content);
        assert!(
            (changed.radius_m - 0.3 * 2.0f64.sqrt()).abs() < 1e-9,
            "measured again: {}",
            changed.radius_m
        );
        // A prefab nested in another is part of its picture.
        session
            .run(
                "prefab.set",
                &json!({"id": "post", "children": [{"name": "Mark", "prefab": "marker", "offset": [0.0, 1.0, 0.0]}]}),
            )
            .expect("the post nests the marker");
        let nesting = session.prefab_shot("post", 96, 0.0).expect("the shot");
        assert_eq!(
            nesting.world.prefab_instances("marker").len(),
            1,
            "placed with it"
        );
        // The post is 2 m high; the marker nested in it stands 1 m up and is 1.5 m tall.
        assert!(
            (nesting.height_m - 2.5).abs() < 1e-9,
            "the nested one's height counts: {}",
            nesting.height_m
        );
        session
            .run(
                "prefab.set",
                &json!({"id": "marker", "components": [
                    {"type": "shape", "kind": "cylinder", "size": [0.6, 2.5, 0.6]}
                ]}),
            )
            .expect("the marker changed again");
        assert_ne!(
            session
                .prefab_shot("post", 96, 0.0)
                .expect("the shot")
                .content,
            nesting.content,
            "a change in what it nests is a change in its picture"
        );
    }

    #[test]
    fn a_prefab_nothing_measures_gets_the_ghosts_reach_and_height() {
        let mut world = crate::example_world();
        world
            .put_prefab(Prefab {
                id: "gate".into(),
                name: "Gate".into(),
                components: vec![Component::Zone(gamecraft_world::Zone::default())],
                children: Vec::new(),
            })
            .expect("a zone");
        let session = Session::new(world);
        let shot = session.prefab_shot("gate", 96, 0.0).expect("the shot");
        assert_eq!(shot.radius_m, DEFAULT_RADIUS_M);
        assert_eq!(shot.height_m, DEFAULT_HEIGHT_M);
    }

    #[test]
    fn the_command_describes_the_shot_and_draws_nothing() {
        let mut session = Session::new(crate::example_world());
        let out = session
            .run("prefab.picture", &json!({"prefab": "marker"}))
            .expect("described");
        assert_eq!(out["drawn"], false);
        assert_eq!(out["prefab"], "marker");
        assert_eq!(out["size_px"], SIZE_DEFAULT_PX);
        assert_eq!(out["yaw_deg"], 0.0);
        assert_eq!(out["camera"]["fov_y_deg"], CAMERA_FOV_Y_DEG);
        assert_eq!(out["extent_m"]["height"], 1.5);
        assert!(out["content"].is_string());
        assert!(out.get("base64").is_none(), "a session draws nothing");
        // A query: the world and its history are as they were.
        assert!(!session.can_undo());
        // The same question is the same answer, also while the world plays.
        session.run("sim.start", &Value::Null).expect("started");
        let playing = session
            .run(
                "prefab.picture",
                &json!({"prefab": "marker", "size_px": 64, "yaw_deg": 30}),
            )
            .expect("described while playing");
        assert_eq!(playing["size_px"], 64);
        assert_eq!(playing["yaw_deg"], 30.0);
        assert_eq!(playing["drawn"], false);
    }

    #[test]
    fn bad_parameters_name_the_parameter() {
        let mut session = Session::new(crate::example_world());
        fn said(session: &mut Session, params: &Value) -> String {
            session
                .run("prefab.picture", params)
                .expect_err("refused")
                .to_string()
        }
        // The parameter itself names what is wrong, with the nearest id.
        let wrong = said(&mut session, &json!({"prefab": "markers"}));
        assert!(wrong.contains("`prefab`"), "{wrong}");
        assert!(wrong.contains("\"marker\""), "{wrong}");
        let size = said(
            &mut session,
            &json!({"prefab": "marker", "size_px": SIZE_MIN_PX - 1}),
        );
        assert!(size.contains("`size_px`"), "{size}");
        let size = said(
            &mut session,
            &json!({"prefab": "marker", "size_px": SIZE_MAX_PX + 1}),
        );
        assert!(size.contains("`size_px`"), "{size}");
        let turn = said(&mut session, &json!({"prefab": "marker", "yaw_deg": 361.0}));
        assert!(turn.contains("`yaw_deg`"), "{turn}");
        // Checked against the spec: a missing or ill-typed parameter.
        let missing = said(&mut session, &json!({"size_px": 96}));
        assert!(missing.contains("prefab"), "{missing}");
        let typed = said(&mut session, &json!({"prefab": "marker", "size_px": 96.5}));
        assert!(typed.contains("size_px"), "{typed}");
        let typed = said(
            &mut session,
            &json!({"prefab": "marker", "yaw_deg": "north"}),
        );
        assert!(typed.contains("yaw_deg"), "{typed}");
        let typed = said(&mut session, &json!({"prefab": 7}));
        assert!(typed.contains("prefab"), "{typed}");
        // A world without prefabs says so.
        let mut empty = Session::new(gamecraft_world::World::new("Empty", 1));
        let error = empty
            .run("prefab.picture", &json!({"prefab": "marker"}))
            .expect_err("refused");
        assert!(matches!(error, CommandError::BadParams(_)));
        assert!(error.to_string().contains("`prefab`"), "{error}");
        assert!(error.to_string().contains("has none"), "{error}");
    }

    #[test]
    fn a_revision_is_never_one_of_a_session() {
        let session = Session::new(crate::example_world());
        let shot = session.prefab_shot("marker", 96, 0.0).expect("the shot");
        // The top bit: a session's view revision is a small growing number.
        assert_eq!(shot.revision() >> 63, 1);
    }
}
