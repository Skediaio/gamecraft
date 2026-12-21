//! Picking: the ray a click sends from the game master's camera, what it meets of the world
//! (a character's capsule, a visible shape or model, a plant's crown) and where it meets the
//! ground; the box a drag selects. Pure maths over the world shown; nothing of it reaches a
//! simulation. A click meets the top-most entity of what it hits (a prefab's instance for one
//! of its children).

use gamecraft_math::{DVec3, Orientation};
use gamecraft_render::Camera;
use gamecraft_world::{Entity, EntityId, HeightField, ModelBounds, World};

use std::collections::{BTreeMap, BTreeSet};

/// Farthest from the camera that a click still picks an entity, metres.
pub const PICK_REACH_M: f64 = 3_000.0;
/// Farthest the ground is looked for along a ray, metres.
pub const GROUND_REACH_M: f64 = 40_000.0;
/// Room a click has around a character's capsule, metres.
const PICK_PAD_M: f64 = 0.15;
/// The ground's height beyond the terrain and where there is none: the endless plane the
/// renderer draws.
const GROUND_BEYOND_M: f64 = 0.0;
/// The march along the ray: the shortest and the longest step, and the share of the height
/// over the ground that a step is.
const MARCH_MIN_STEP_M: f64 = 0.25;
const MARCH_MAX_STEP_M: f64 = 500.0;
const MARCH_SHARE: f64 = 0.5;
/// Most steps of the march and most of the bisection after a crossing.
const MARCH_STEPS: usize = 4_000;
const BISECT_STEPS: u32 = 32;
/// Most parents walked to find the entity a child belongs to.
const ROOT_WALK_LIMIT: usize = 32;
/// A plant's volume when its species is not known to the library: a cylinder this wide and
/// this tall, metres.
const UNKNOWN_PLANT_M: (f64, f64) = (1.0, 4.0);

/// A ray from the eye along a unit direction.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ray {
    /// The eye.
    pub origin: DVec3,
    /// The unit direction.
    pub dir: DVec3,
}

impl Ray {
    /// The point `t` metres along the ray.
    pub fn at(&self, t: f64) -> DVec3 {
        self.origin + self.dir * t
    }

    /// Where the ray enters the axis-aligned box of `half` extents around `centre`: the
    /// distance of the entry, if it is within `reach_m`. A ray that starts inside enters at 0.
    fn box_hit(&self, centre: DVec3, half: DVec3, reach_m: f64) -> Option<f64> {
        let rel = self.origin - centre;
        let mut enter = 0.0f64;
        let mut exit = reach_m;
        let axes = rel
            .to_array()
            .into_iter()
            .zip(self.dir.to_array())
            .zip(half.to_array());
        for ((o, d), h) in axes {
            if d.abs() < 1e-12 {
                if o.abs() > h {
                    return None;
                }
                continue;
            }
            let (t1, t2) = ((-h - o) / d, (h - o) / d);
            let (t_near, t_far) = if t1 <= t2 { (t1, t2) } else { (t2, t1) };
            enter = enter.max(t_near);
            exit = exit.min(t_far);
            if enter > exit {
                return None;
            }
        }
        (enter.is_finite() && exit.is_finite() && enter <= reach_m).then_some(enter.max(0.0))
    }

    /// Where the ray enters the vertical cylinder of `radius` standing on `base`, `height`
    /// tall: the distance of the entry, if it is within `reach_m`. A ray that starts inside
    /// enters at 0.
    fn cylinder_hit(&self, base: DVec3, radius: f64, height: f64, reach_m: f64) -> Option<f64> {
        if !(radius.is_finite() && radius > 0.0 && height.is_finite() && height > 0.0) {
            return None;
        }
        let rel = self.origin - base;
        let (ox, oz, oy) = (rel.x, rel.z, rel.y);
        let (dx, dz, dy) = (self.dir.x, self.dir.z, self.dir.y);
        // The side: a circle in the ground plane.
        let a = dx * dx + dz * dz;
        let side = if a < 1e-14 {
            if ox * ox + oz * oz > radius * radius {
                return None;
            }
            (f64::NEG_INFINITY, f64::INFINITY)
        } else {
            let b = 2.0 * (ox * dx + oz * dz);
            let c = ox * ox + oz * oz - radius * radius;
            let disc = b * b - 4.0 * a * c;
            if disc < 0.0 {
                return None;
            }
            let root = disc.sqrt();
            let (t1, t2) = ((-b - root) / (2.0 * a), (-b + root) / (2.0 * a));
            (t1.min(t2), t1.max(t2))
        };
        // The caps: a slab from the base to the top.
        let cap = if dy.abs() < 1e-12 {
            if oy < 0.0 || oy > height {
                return None;
            }
            (f64::NEG_INFINITY, f64::INFINITY)
        } else {
            let (t1, t2) = ((-oy) / dy, (height - oy) / dy);
            (t1.min(t2), t1.max(t2))
        };
        let enter = side.0.max(cap.0);
        let exit = side.1.min(cap.1);
        (exit >= 0.0 && enter <= exit && enter <= reach_m).then_some(enter.max(0.0))
    }
}

/// The ray through the point `px` (pixels from the window's top-left corner) of the picture
/// `camera` draws in a window of `size` pixels. `None` for a window without a size, a point
/// that is not a number, or a camera that is not valid.
pub fn ray(camera: &Camera, px: [f64; 2], size: [f64; 2]) -> Option<Ray> {
    let [width, height] = size;
    if !(width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0) {
        return None;
    }
    let [x, y] = px;
    // Normalised device coordinates as the renderer's project gives them: x right, y up.
    let ndc = [2.0 * x / width - 1.0, 1.0 - 2.0 * y / height];
    let dir = camera.direction(ndc, width / height)?;
    let origin = DVec3::from_array(camera.position);
    (origin.is_finite() && dir.is_finite()).then_some(Ray { origin, dir })
}

/// Where `point` of the world appears in the picture `camera` draws in a window of `size`
/// pixels: pixels from the top-left corner. `None` when the point is behind the camera, not
/// a number, or the window has no size.
pub fn pixel(camera: &Camera, point: DVec3, size: [f64; 2]) -> Option<[f64; 2]> {
    let [width, height] = size;
    if !(width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0) {
        return None;
    }
    let ndc = camera.project(point.to_array(), width / height)?;
    let [x, y] = ndc;
    Some([(x + 1.0) * 0.5 * width, (1.0 - y) * 0.5 * height])
}

/// What a click can meet of an entity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Volume {
    /// A vertical cylinder standing on `base`: a character's capsule with room for the click,
    /// a plant's crown.
    Cylinder {
        /// The base, the point it stands on.
        base: DVec3,
        /// The radius, metres.
        radius: f64,
        /// The height, metres.
        height: f64,
    },
    /// A box around a shape or a model, as the entity is turned (the box that holds its
    /// turned box).
    Box {
        /// The centre.
        centre: DVec3,
        /// The half extents.
        half: DVec3,
    },
}

impl Volume {
    /// The distance along `ray` at which it enters the volume, if it does within `reach_m`.
    pub fn hit(&self, ray: &Ray, reach_m: f64) -> Option<f64> {
        match *self {
            Volume::Cylinder {
                base,
                radius,
                height,
            } => ray.cylinder_hit(base, radius, height, reach_m),
            Volume::Box { centre, half } => ray.box_hit(centre, half, reach_m),
        }
    }

    /// A point in the middle of the volume: where a box selection counts it.
    pub fn focus(&self) -> DVec3 {
        match *self {
            Volume::Cylinder { base, height, .. } => base + DVec3::Y * (height * 0.5),
            Volume::Box { centre, .. } => centre,
        }
    }

    /// Its reach in the ground plane, metres: what a ring around it has to enclose.
    pub fn radius(&self) -> f64 {
        match *self {
            Volume::Cylinder { radius, .. } => radius,
            Volume::Box { half, .. } => DVec3::new(half.x, 0.0, half.z).length(),
        }
    }
}

/// The half extents of the box that holds a box of `half` extents turned `orientation`:
/// exact for a box turned about +Y only, the largest extent on every axis for a tilted one.
fn enclosing_half(half: [f64; 3], orientation: Orientation) -> DVec3 {
    let [hx, hy, hz] = half;
    if !orientation.is_upright() {
        let most = hx.abs().max(hy.abs()).max(hz.abs());
        return DVec3::splat(most);
    }
    let (sin, cos) = orientation.yaw_sin_cos();
    DVec3::new(
        cos.abs() * hx.abs() + sin.abs() * hz.abs(),
        hy.abs(),
        sin.abs() * hx.abs() + cos.abs() * hz.abs(),
    )
}

/// A size as a volume takes it: finite and above 0, else the `fallback`.
fn clean(value: f64, fallback: f64) -> f64 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        fallback
    }
}

/// What a click meets of `entity` in `world`: its character's capsule, its visible model (when
/// the host measured the asset's bounds), its visible shape, or its plant's crown; `None` for
/// an entity that draws nothing a click could aim at. `plants` caches what the library says
/// of a species, filled as it is asked.
pub fn volume(
    world: &World,
    entity: &Entity,
    plants: &mut BTreeMap<String, (f64, f64)>,
) -> Option<Volume> {
    let base = DVec3::from_array(entity.position);
    if !base.is_finite() {
        return None;
    }
    if let Some(c) = entity.character() {
        return Some(Volume::Cylinder {
            base,
            radius: clean(c.radius_m, 0.3) + PICK_PAD_M,
            height: clean(c.height_m, 1.8),
        });
    }
    if let Some(model) = entity.visible_model() {
        let bounds: Option<ModelBounds> = world.model_bounds(&model.asset).copied();
        if let Some(bounds) = bounds.filter(|b| b.is_valid()) {
            let scale = DVec3::from_array(entity.scale.times([model.scale; 3]));
            let (min, max) = (
                DVec3::from_array(bounds.min) * scale,
                DVec3::from_array(bounds.max) * scale,
            );
            let centre =
                base + DVec3::from_array(entity.orientation().turn(((min + max) * 0.5).to_array()));
            let half = enclosing_half(((max - min) * 0.5).to_array(), entity.orientation());
            if centre.is_finite() && half.is_finite() {
                return Some(Volume::Box { centre, half });
            }
        }
    }
    if let Some(shape) = entity.visible_shape() {
        let size = entity.scale.times(shape.size);
        let half = enclosing_half(
            [size[0] * 0.5, size[1] * 0.5, size[2] * 0.5],
            entity.orientation(),
        );
        return Some(Volume::Box {
            centre: base + DVec3::Y * (size[1] * 0.5),
            half,
        });
    }
    if let Some(plant) = entity.plant() {
        let (width, height) = match plants.get(&plant.species) {
            Some(size) => *size,
            None => {
                let size = gamecraft_engine::plants::species_info(&plant.species)
                    .map_or(UNKNOWN_PLANT_M, |s| (s.mature_width_m, s.mature_height_m));
                plants.insert(plant.species.clone(), size);
                size
            }
        };
        let growth = clean(plant.growth, 1.0).min(1.0);
        let scale = entity.scale.middle();
        return Some(Volume::Cylinder {
            base,
            radius: clean(width, UNKNOWN_PLANT_M.0) * 0.5 * growth * scale,
            height: clean(height, UNKNOWN_PLANT_M.1) * growth * scale,
        });
    }
    None
}

/// The entity `id` belongs to at the top: itself, or the prefab instance it is a child of.
pub fn root_of(world: &World, id: EntityId) -> EntityId {
    let mut current = id;
    for _ in 0..ROOT_WALK_LIMIT {
        let Some(parent) = world.entity(current).and_then(|e| e.parent) else {
            break;
        };
        if parent == current {
            break;
        }
        current = parent;
    }
    current
}

/// What a click met: the top-most entity, and how far along the ray.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Picked {
    /// The entity, or the prefab instance it is a child of.
    pub id: EntityId,
    /// The distance from the eye, metres.
    pub distance_m: f64,
}

/// The entity `ray` meets first within `reach_m`: every entity that draws something is
/// tested, and the one met nearest along the ray wins. One walk of the world, so a click costs
/// what the world holds; a frame picks nothing. `None` when the ray meets nothing.
pub fn pick(world: &World, ray: &Ray, reach_m: f64) -> Option<Picked> {
    let reach_m = if reach_m.is_finite() && reach_m > 0.0 {
        reach_m
    } else {
        PICK_REACH_M
    };
    let mut plants = BTreeMap::new();
    let mut best: Option<(EntityId, f64)> = None;
    for entity in world.entities() {
        // An item in a slot has no place in the world: it cannot be picked.
        if world.is_stowed(entity.id) {
            continue;
        }
        let Some(volume) = volume(world, entity, &mut plants) else {
            continue;
        };
        let Some(distance) = volume.hit(ray, reach_m) else {
            continue;
        };
        if best.is_none_or(|(_, nearest)| distance < nearest) {
            best = Some((entity.id, distance));
        }
    }
    let (id, distance_m) = best?;
    Some(Picked {
        id: root_of(world, id),
        distance_m,
    })
}

/// Where the ray meets the ground that `sample(x, z)` gives the height of (`None`: the
/// endless plane at y = 0, as the renderer draws it): marched from the eye with steps as long
/// as half the height over the ground (so a slope is not jumped), then bisected to a
/// millimetre. `None` when the ray meets nothing within `reach_m` (it rises from above the
/// ground, or leaves the reach first).
pub fn ground_over(
    ray: &Ray,
    sample: &dyn Fn(f64, f64) -> Option<f64>,
    reach_m: f64,
) -> Option<DVec3> {
    if !(ray.origin.is_finite() && ray.dir.is_finite()) || !(reach_m.is_finite() && reach_m > 0.0) {
        return None;
    }
    let height = |p: DVec3| -> f64 {
        sample(p.x, p.z)
            .filter(|h| h.is_finite())
            .unwrap_or(GROUND_BEYOND_M)
    };
    let mut t = 0.0f64;
    // The last point of the march that was above the ground: the crossing is between it and
    // the first point at or below.
    let mut above = None;
    for _ in 0..MARCH_STEPS {
        let p = ray.at(t);
        let g = height(p);
        if p.y <= g {
            // Started at or below the ground: the ground over the eye.
            let Some(mut lo) = above else {
                return Some(DVec3::new(p.x, g, p.z));
            };
            let mut hi = t;
            for _ in 0..BISECT_STEPS {
                let mid = lo + (hi - lo) * 0.5;
                let m = ray.at(mid);
                if m.y <= height(m) {
                    hi = mid;
                } else {
                    lo = mid;
                }
            }
            let hit = ray.at(hi);
            return Some(DVec3::new(hit.x, height(hit), hit.z));
        }
        let clearance = p.y - g;
        above = Some(t);
        t += (clearance * MARCH_SHARE).clamp(MARCH_MIN_STEP_M, MARCH_MAX_STEP_M);
        if t > reach_m {
            return None;
        }
    }
    None
}

/// Where the ray meets the ground of `heights` (the terrain, and the endless plane beyond
/// it): [`ground_over`].
pub fn ground(ray: &Ray, heights: Option<&HeightField>, reach_m: f64) -> Option<DVec3> {
    match heights {
        Some(h) => ground_over(ray, &|x, z| h.height_at(x, z), reach_m),
        None => ground_over(ray, &|_, _| None, reach_m),
    }
}

/// The top-most entities whose focus (the middle of what a click meets) lies inside the
/// rectangle from `a` to `b` (pixels from the window's corner, either corner first) of the
/// picture `camera` draws in a window of `size` pixels, in id order.
pub fn in_box(
    world: &World,
    camera: &Camera,
    size: [f64; 2],
    a: [f64; 2],
    b: [f64; 2],
) -> Vec<EntityId> {
    let [ax, ay] = a;
    let [bx, by] = b;
    let inside = |p: [f64; 2]| {
        let [x, y] = p;
        x >= ax.min(bx) && x <= ax.max(bx) && y >= ay.min(by) && y <= ay.max(by)
    };
    let mut plants = BTreeMap::new();
    let mut roots = BTreeSet::new();
    for entity in world.entities() {
        // An item in a slot has no place in the world: it cannot be picked.
        if world.is_stowed(entity.id) {
            continue;
        }
        let Some(volume) = volume(world, entity, &mut plants) else {
            continue;
        };
        if pixel(camera, volume.focus(), size).is_some_and(inside) {
            roots.insert(root_of(world, entity.id));
        }
    }
    roots.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_math::{Portable, deg_to_rad};
    use gamecraft_world::{
        Character, Component, EntityDraft, Plant, Shape, Tags, Terrain, TerrainSource,
    };

    fn flat(height_m: f64) -> HeightField {
        Terrain {
            size_m: 256.0,
            cell_m: 4.0,
            source: TerrainSource::Flat { height_m },
            ..Default::default()
        }
        .build()
        .unwrap()
    }

    /// Whether the volume is the box around `centre` with `half` extents, to a billionth (a
    /// turn's sine and cosine leave that much noise).
    fn near_box(v: Volume, centre: [f64; 3], half: [f64; 3]) -> bool {
        matches!(
            v,
            Volume::Box { centre: c, half: h }
                if (c - DVec3::from_array(centre)).length() < 1e-9
                    && (h - DVec3::from_array(half)).length() < 1e-9
        )
    }

    /// A camera 20 m up over the origin, looking north and 30 degrees down, in a 1600 x 900
    /// window.
    fn overview() -> (Camera, [f64; 2]) {
        let pitch = deg_to_rad(-30.0);
        let forward = DVec3::new(0.0, pitch.psin(), -pitch.pcos());
        (
            Camera {
                position: [0.0, 20.0, 0.0],
                target: (DVec3::new(0.0, 20.0, 0.0) + forward * 10.0).to_array(),
                fov_y_deg: 60.0,
            },
            [1600.0, 900.0],
        )
    }

    fn add(world: &mut World, name: &str, at: [f64; 3], components: Vec<Component>) -> EntityId {
        world
            .add_entity(EntityDraft {
                name: name.into(),
                position: at,
                components,
                ..EntityDraft::default()
            })
            .unwrap()
    }

    #[test]
    fn the_ray_through_the_centre_looks_forward_and_the_corners_look_their_way() {
        let (camera, size) = overview();
        camera.validate().unwrap();
        let forward =
            (DVec3::from_array(camera.target) - DVec3::from_array(camera.position)).normalize();
        let centre = ray(&camera, [800.0, 450.0], size).unwrap();
        assert!((centre.dir - forward).length() < 1e-12, "{}", centre.dir);
        assert_eq!(centre.origin.to_array(), camera.position);
        // The top-left corner looks left and up of the centre; the bottom-right right and down.
        let tl = ray(&camera, [0.0, 0.0], size).unwrap();
        let br = ray(&camera, [1600.0, 900.0], size).unwrap();
        let right = forward.cross(DVec3::Y).normalize();
        assert!(tl.dir.dot(right) < 0.0 && br.dir.dot(right) > 0.0);
        assert!(tl.dir.y > centre.dir.y && br.dir.y < centre.dir.y);
        // A point and its pixel round-trip.
        let point = DVec3::new(12.0, 3.0, -40.0);
        let px = pixel(&camera, point, size).unwrap();
        let back = ray(&camera, px, size).unwrap();
        let closest = back.origin + back.dir * (point - back.origin).dot(back.dir);
        assert!(
            (closest - point).length() < 1e-6,
            "{}",
            (closest - point).length()
        );
        // Behind the camera there is no pixel; a window without size, a point that is not a
        // number and an invalid camera give no ray.
        assert!(pixel(&camera, DVec3::new(0.0, 20.0, 50.0), size).is_none());
        assert!(ray(&camera, [800.0, 450.0], [0.0, 900.0]).is_none());
        assert!(ray(&camera, [f64::NAN, 0.0], size).is_none());
        assert!(pixel(&camera, DVec3::splat(f64::NAN), size).is_none());
        let bad = Camera {
            position: [0.0, 20.0, 0.0],
            target: [0.0, 20.0, 0.0],
            fov_y_deg: 60.0,
        };
        assert!(ray(&bad, [800.0, 450.0], size).is_none());
    }

    #[test]
    fn a_click_meets_the_nearest_thing_it_passes_through_and_names_the_instance() {
        let (camera, size) = overview();
        let mut world = World::new("pick", 1);
        // Two characters abreast 20 m north, a crate beside them, a hidden shape and a trigger
        // zone (nothing drawn), and a child of an instance.
        let west = add(
            &mut world,
            "West",
            [-3.0, 0.0, -20.0],
            vec![Component::Character(Character::default())],
        );
        let east = add(
            &mut world,
            "East",
            [3.0, 0.0, -20.0],
            vec![Component::Character(Character::default())],
        );
        let crate_id = add(
            &mut world,
            "Crate",
            [9.0, 0.0, -20.0],
            vec![Component::Shape(Shape {
                size: [2.0, 1.0, 2.0],
                ..Shape::default()
            })],
        );
        add(
            &mut world,
            "Hidden",
            [-9.0, 0.0, -20.0],
            vec![Component::Shape(Shape {
                visible: false,
                ..Shape::default()
            })],
        );
        add(
            &mut world,
            "Gate",
            [0.0, 0.0, -25.0],
            vec![Component::Tags(Tags {
                tags: vec!["gate".into()],
            })],
        );
        let instance = add(
            &mut world,
            "Wall",
            [0.0, 0.0, -40.0],
            vec![Component::Shape(Shape::default())],
        );
        let mut child = EntityDraft {
            name: "Brick".into(),
            position: [1.5, 0.0, -40.0],
            components: vec![Component::Shape(Shape::default())],
            ..EntityDraft::default()
        };
        child.position[0] = 2.5;
        let brick = world.add_entity(child).unwrap();
        world.entity_mut(brick).unwrap().parent = Some(instance);
        assert_eq!(root_of(&world, brick), instance);
        assert_eq!(root_of(&world, east), east);
        // The pixel of each character's chest picks it, at its distance.
        for (id, x) in [(west, -3.0), (east, 3.0)] {
            let chest = DVec3::new(x, 0.9, -20.0);
            let px = pixel(&camera, chest, size).unwrap();
            let picked = pick(&world, &ray(&camera, px, size).unwrap(), PICK_REACH_M).unwrap();
            assert_eq!(picked.id, id, "{}", world.entity(id).unwrap().name);
            // The ray enters the capsule (0.3 m wide, 0.15 m of room) before its axis.
            assert!(
                (picked.distance_m - (DVec3::new(0.0, 20.0, 0.0) - chest).length()).abs() < 1.0,
                "{}",
                picked.distance_m
            );
        }
        // The crate's top, the brick (its instance named), the hidden shape and the zone.
        let px = pixel(&camera, DVec3::new(9.0, 1.0, -20.0), size).unwrap();
        assert_eq!(
            pick(&world, &ray(&camera, px, size).unwrap(), PICK_REACH_M)
                .unwrap()
                .id,
            crate_id
        );
        let px = pixel(&camera, DVec3::new(2.5, 0.5, -40.0), size).unwrap();
        assert_eq!(
            pick(&world, &ray(&camera, px, size).unwrap(), PICK_REACH_M)
                .unwrap()
                .id,
            instance
        );
        let px = pixel(&camera, DVec3::new(-9.0, 0.5, -20.0), size).unwrap();
        assert_eq!(
            pick(&world, &ray(&camera, px, size).unwrap(), PICK_REACH_M),
            None
        );
        let px = pixel(&camera, DVec3::new(0.0, 0.5, -25.0), size).unwrap();
        assert_eq!(
            pick(&world, &ray(&camera, px, size).unwrap(), PICK_REACH_M),
            None
        );
        // A ray in front of them all, and one from too far away.
        let px = pixel(&camera, DVec3::new(30.0, 0.0, -20.0), size).unwrap();
        assert_eq!(
            pick(&world, &ray(&camera, px, size).unwrap(), PICK_REACH_M),
            None
        );
        let px = pixel(&camera, DVec3::new(3.0, 0.9, -20.0), size).unwrap();
        assert_eq!(pick(&world, &ray(&camera, px, size).unwrap(), 10.0), None);
        // The nearer of two on one line wins: a character (here in the air) halfway to East.
        let front = add(
            &mut world,
            "Front",
            [1.5, 10.2, -10.0],
            vec![Component::Character(Character::default())],
        );
        let r = ray(
            &camera,
            pixel(&camera, DVec3::new(3.0, 0.9, -20.0), size).unwrap(),
            size,
        )
        .unwrap();
        let picked = pick(&world, &r, PICK_REACH_M).unwrap();
        assert_eq!(picked.id, front);
        assert!(picked.distance_m < 15.0, "{}", picked.distance_m);
        // Volumes: a character's capsule with room, a shape's box standing on its base, a
        // plant's crown, a tilted shape's largest extent.
        let mut plants = BTreeMap::new();
        let v = volume(&world, world.entity(east).unwrap(), &mut plants).unwrap();
        // The capsule's own 0.3 m and 0.15 m of room for the click, 1.8 m tall.
        assert!(
            matches!(
                v,
                Volume::Cylinder { base, radius, height }
                    if base == DVec3::new(3.0, 0.0, -20.0)
                        && (radius - 0.45).abs() < 1e-9
                        && height == 1.8
            ),
            "{v:?}"
        );
        assert_eq!(v.focus(), DVec3::new(3.0, 0.9, -20.0));
        let v = volume(&world, world.entity(crate_id).unwrap(), &mut plants).unwrap();
        assert_eq!(
            v,
            Volume::Box {
                centre: DVec3::new(9.0, 0.5, -20.0),
                half: DVec3::new(1.0, 0.5, 1.0)
            }
        );
        assert!((v.radius() - 2f64.sqrt()).abs() < 1e-9);
        let oak = add(
            &mut world,
            "Oak",
            [50.0, 0.0, 0.0],
            vec![Component::Plant(Plant {
                species: "quercus-robur".into(),
                seed: 1,
                growth: 0.5,
                leaf_density_per_m: None,
                felled: None,
            })],
        );
        let v = volume(&world, world.entity(oak).unwrap(), &mut plants).unwrap();
        let (width, height) = plants["quercus-robur"];
        assert_eq!(
            v,
            Volume::Cylinder {
                base: DVec3::new(50.0, 0.0, 0.0),
                radius: width * 0.25,
                height: height * 0.5
            }
        );
        let unknown = add(
            &mut world,
            "Weed",
            [60.0, 0.0, 0.0],
            vec![Component::Plant(Plant {
                species: "no-such-plant".into(),
                seed: 1,
                growth: 1.0,
                leaf_density_per_m: None,
                felled: None,
            })],
        );
        assert!(volume(&world, world.entity(unknown).unwrap(), &mut plants).is_some());
        let mut tilted = EntityDraft {
            position: [0.0, 5.0, 60.0],
            pitch_deg: 10.0,
            components: vec![Component::Shape(Shape {
                size: [4.0, 1.0, 2.0],
                ..Shape::default()
            })],
            ..EntityDraft::default()
        };
        tilted.rotation_y_deg = 90.0;
        let turned = world.add_entity(tilted).unwrap();
        let v = volume(&world, world.entity(turned).unwrap(), &mut plants).unwrap();
        assert!(
            near_box(v, [0.0, 5.5, 60.0], [2.0, 2.0, 2.0]),
            "tilted: the largest extent on every axis: {v:?}"
        );
        world.entity_mut(turned).unwrap().pitch_deg = 0.0;
        let v = volume(&world, world.entity(turned).unwrap(), &mut plants).unwrap();
        assert!(
            near_box(v, [0.0, 5.5, 60.0], [1.0, 0.5, 2.0]),
            "turned 90: the long side lies along z: {v:?}"
        );
        // A base that is not a number is nothing to click.
        world.entity_mut(east).unwrap().position = [f64::NAN, 0.0, 0.0];
        assert!(volume(&world, world.entity(east).unwrap(), &mut plants).is_none());
    }

    #[test]
    fn a_box_takes_whatever_has_its_middle_inside_in_id_order() {
        let (camera, size) = overview();
        let mut world = World::new("box", 1);
        let a = add(
            &mut world,
            "A",
            [-3.0, 0.0, -20.0],
            vec![Component::Character(Character::default())],
        );
        let b = add(
            &mut world,
            "B",
            [3.0, 0.0, -20.0],
            vec![Component::Character(Character::default())],
        );
        let c = add(
            &mut world,
            "C",
            [40.0, 0.0, -20.0],
            vec![Component::Character(Character::default())],
        );
        let pa = pixel(&camera, DVec3::new(-3.0, 0.9, -20.0), size).unwrap();
        let pb = pixel(&camera, DVec3::new(3.0, 0.9, -20.0), size).unwrap();
        let pad = 6.0;
        let both = in_box(
            &world,
            &camera,
            size,
            [pa[0] - pad, pa[1] - pad],
            [pb[0] + pad, pb[1] + pad],
        );
        assert_eq!(both, [a, b]);
        // Either corner first.
        assert_eq!(
            in_box(
                &world,
                &camera,
                size,
                [pb[0] + pad, pb[1] + pad],
                [pa[0] - pad, pa[1] - pad]
            ),
            [a, b]
        );
        let one = in_box(
            &world,
            &camera,
            size,
            [pb[0] - pad, pb[1] - pad],
            [pb[0] + pad, pb[1] + pad],
        );
        assert_eq!(one, [b]);
        assert!(in_box(&world, &camera, size, [10.0, 10.0], [20.0, 20.0]).is_empty());
        assert_ne!(a, c);
    }

    #[test]
    fn the_ground_under_a_ray_is_the_terrain_and_the_plane_beyond_it() {
        let heights = flat(2.0);
        let (camera, size) = overview();
        // Straight down from 20 m: the flat terrain at 2 m.
        let down = Ray {
            origin: DVec3::new(10.0, 20.0, 10.0),
            dir: DVec3::NEG_Y,
        };
        let hit = ground(&down, Some(&heights), GROUND_REACH_M).unwrap();
        assert!((hit - DVec3::new(10.0, 2.0, 10.0)).length() < 1e-6, "{hit}");
        // Through the centre of the picture: 30 degrees down from 20 m over ground at 2 m.
        let r = ray(&camera, [800.0, 450.0], size).unwrap();
        let hit = ground(&r, Some(&heights), GROUND_REACH_M).unwrap();
        assert!((hit.y - 2.0).abs() < 1e-3 && hit.x.abs() < 1e-6, "{hit}");
        assert!(
            (hit.z + 18.0 / (deg_to_rad(30.0).ptan())).abs() < 0.05,
            "{hit}"
        );
        // Beyond the terrain (256 m wide) the endless plane at y = 0: a flat ray far out.
        let far = Ray {
            origin: DVec3::new(0.0, 1000.0, 0.0),
            dir: DVec3::new(0.0, -0.1, -1.0).normalize(),
        };
        let hit = ground(&far, Some(&heights), GROUND_REACH_M).unwrap();
        assert!(hit.z.abs() > 128.0 && hit.y.abs() < 1e-6, "{hit}");
        // No terrain at all: the plane; a ray that rises meets nothing; a reach that ends
        // first meets nothing; the ground is bisected on a slope to a millimetre.
        let hit = ground(&down, None, GROUND_REACH_M).unwrap();
        assert!((hit.y - 0.0).abs() < 1e-9);
        let up = Ray {
            origin: DVec3::new(0.0, 5.0, 0.0),
            dir: DVec3::Y,
        };
        assert!(ground(&up, Some(&heights), GROUND_REACH_M).is_none());
        assert!(ground(&down, Some(&heights), 10.0).is_none());
        let slope = |x: f64, _: f64| Some(0.5 * (x + 100.0));
        let r = Ray {
            origin: DVec3::new(0.0, 60.0, 0.0),
            dir: DVec3::new(1.0, -0.25, 0.0).normalize(),
        };
        let hit = ground_over(&r, &slope, GROUND_REACH_M).unwrap();
        // 60 - 0.25 t = 50 + 0.5 t  =>  t = 13.333: x = 13.333, y = 56.667.
        assert!(
            (hit.x - 40.0 / 3.0).abs() < 1e-6 && (hit.y - 170.0 / 3.0).abs() < 1e-6,
            "bisected to a millimetre: {hit}"
        );
        // A slope met at a shallow angle, where the march's last step above was long: still
        // the crossing, not the sample before it.
        let shallow = |_: f64, _: f64| Some(0.0);
        let r = Ray {
            origin: DVec3::new(0.0, 3.0, 0.0),
            dir: DVec3::new(1.0, -0.02, 0.0).normalize(),
        };
        let hit = ground_over(&r, &shallow, GROUND_REACH_M).unwrap();
        assert!((hit.x - 150.0).abs() < 1e-6 && hit.y.abs() < 1e-9, "{hit}");
        // From below the ground: the point above the eye at once; not a number: nothing.
        let under = Ray {
            origin: DVec3::new(0.0, 0.0, 0.0),
            dir: DVec3::new(0.0, 1.0, 0.0),
        };
        let hit = ground(&under, Some(&heights), GROUND_REACH_M).unwrap();
        assert_eq!(hit, DVec3::new(0.0, 2.0, 0.0));
        let nan = Ray {
            origin: DVec3::new(f64::NAN, 1.0, 0.0),
            dir: DVec3::NEG_Y,
        };
        assert!(ground(&nan, Some(&heights), GROUND_REACH_M).is_none());
    }
}
