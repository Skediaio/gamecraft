//! `entity.scatter`: many copies of a template entity on the ground, placed deterministically.

use crate::entity_cmds::{layer_of, layer_param};
use crate::error::{CommandError, bad, failed};
use crate::params::{Params, component};
use crate::session::{Edit, Handler, Registration};
use crate::spec::{CommandSpec, ParamType as T, param, spec};
use gamecraft_math::{Orientation, Portable, Rng, rad_to_deg};
use gamecraft_world::limits::{MAX_NAME_CHARS, SCALE_MAX, SCALE_MIN};
use gamecraft_world::{Component, Entity, EntityDraft, EntityId, Terrain, WorldError};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::f64::consts::TAU;

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[Registration {
    spec: scatter_spec,
    handler: Handler::World(scatter),
}];

/// Most copies one `entity.scatter` places.
const MAX_SCATTER_COUNT: u64 = 5000;
/// Points drawn per requested copy before the command gives up on the rest.
const TRIES_PER_COPY: u64 = 30;
/// Most circles one `entity.scatter` keeps clear.
const MAX_EXCLUDE: usize = 256;
/// Most different plants `variants` asks for.
const MAX_VARIANTS: u64 = 256;
/// Degrees in a full turn: a copy's turn is taken into [0, this), and `rotation_range` lies
/// within a full turn either way.
const FULL_TURN_DEG: f64 = 360.0;
/// The default of `max_tilt_deg`: the steepest lean of a copy on a slope that is not said.
const DEFAULT_MAX_TILT_DEG: f64 = 30.0;
/// The default of `align_strength`: a copy on a slope lies flush on it.
const DEFAULT_ALIGN_STRENGTH: f64 = 1.0;

fn scatter_spec() -> CommandSpec {
    spec(
        "entity.scatter",
        "Scatter Entities",
        "Places copies of a template entity on the ground of the terrain, at points drawn from \
         a seeded generator: inside a circle, or anywhere on the terrain. Each copy is turned \
         about +Y by an angle drawn from `rotation_range` (a full random turn by default), \
         unless `random_rotation` is false; with `align` \"slope\" it also leans to the normal \
         of the ground it stands on (at most `max_tilt_deg`, times `align_strength`), its yaw \
         being a turn about its own up. Points steeper than \
         `max_slope_deg`, inside a circle of `exclude`, or closer than `min_distance_m` to a \
         copy placed by the same call are skipped, with a bounded number of tries (30 per \
         copy), so `placed` can be lower than \
         `requested`. The same parameters on the same world give the same entities in the same \
         order. One undo step; works on a running world. Needs a terrain.",
        vec![
            param("count", T::Integer, "Copies wanted, 1 to 5000.").required(),
            param(
                "components",
                T::Array,
                "The template's components as in entity.add: {\"type\": \"shape\"|\"plant\"|\
                 \"character\", ...}, at most one of each type.",
            )
            .required(),
            param(
                "seed",
                T::Integer,
                "Seed of the placement; the world's seed when left out.",
            ),
            param(
                "name",
                T::String,
                "Base name: copies are called `<name> 1`, `<name> 2`, ...; empty names them \
                 nothing.",
            )
            .default(json!("")),
            layer_param("The layer every copy belongs to."),
            param(
                "center",
                T::Point2,
                "Centre [x, z] of the circle to scatter in, with `radius_m`; the whole terrain \
                 when left out.",
            )
            .unit("m"),
            param(
                "radius_m",
                T::Number,
                "Radius of the circle around `center`, above 0.",
            )
            .unit("m"),
            param(
                "exclude",
                T::Array,
                "Circles kept clear, [{\"center\": [x, z], \"radius_m\": r}, ...], at most 256: \
                 no copy stands inside one (a path, a clearing, a camp).",
            )
            .default(json!([])),
            param(
                "min_distance_m",
                T::Number,
                "Least horizontal distance between two copies of this call, 0 or more.",
            )
            .unit("m")
            .default(json!(0)),
            param(
                "max_slope_deg",
                T::Number,
                "Steepest ground a copy is put on, 0 to 90.",
            )
            .unit("deg")
            .default(json!(90)),
            param(
                "scale_range",
                T::Array,
                "[min, max] of each copy's uniform scale, drawn evenly, 0.001 to 1000, min <= \
                 max.",
            )
            .default(json!([1, 1])),
            param(
                "random_rotation",
                T::Boolean,
                "Turn each copy about +Y by an angle drawn from `rotation_range`; false faces \
                 them all north (0 degrees).",
            )
            .default(json!(true)),
            param(
                "rotation_range",
                T::Array,
                "[min, max] of each copy's turn about +Y in degrees, drawn evenly and taken \
                 into [0, 360): [40, 100] a fan, [90, 90] one facing for all, [-10, 10] around \
                 north. Within a full turn either way, min <= max; only with \
                 `random_rotation` true.",
            )
            .default(json!([0, 360])),
            param(
                "align",
                T::String,
                "\"up\": every copy stands upright. \"slope\": a copy leans to the ground it \
                 stands on, its +Y along the normal of the ground there, within the limits of \
                 `max_tilt_deg` and `align_strength`; it keeps its drawn yaw, as a turn about \
                 its own up. Not for a template with a `character`, which stands upright.",
            )
            .allowed(&["up", "slope"])
            .default(json!("up")),
            param(
                "max_tilt_deg",
                T::Number,
                "With `align` \"slope\": the most a copy leans from upright towards the normal \
                 of its ground, 0 to 90. On steeper ground it leans this many degrees, straight \
                 downhill; 0 keeps every copy upright.",
            )
            .unit("deg")
            .default(json!(30)),
            param(
                "align_strength",
                T::Number,
                "With `align` \"slope\": how much of that lean a copy takes, 0 to 1: 1 lies \
                 flush on the ground, 0.5 leans half the slope, 0 stands upright.",
            )
            .default(json!(1)),
            param(
                "vary_seed",
                T::Boolean,
                "Give the `plant` component of each copy a seed of its own; false keeps the \
                 template's.",
            )
            .default(json!(true)),
            param(
                "variants",
                T::Integer,
                "How many different plants the copies are, 1 to 256: each copy's `plant` takes \
                 one of the seeds from the template's `seed` up, so calls with the same template \
                 share them. Every different plant is generated once, at the first open of the \
                 world, and holds memory of its own: 16 a species opens a wood many times \
                 sooner than a seed for every tree. Places, turns and sizes are the same with \
                 and without it. Left out: every copy a seed of its own. Only with `vary_seed` \
                 true.",
            ),
        ],
        "{placed, requested, first_id (null when none placed), last_id}",
        json!({
            "count": 12,
            "components": [{"type": "plant", "species": "quercus-robur"}],
            "name": "Young oak",
            "center": [0, 0],
            "radius_m": 40,
            "min_distance_m": 5,
            "max_slope_deg": 30,
            "scale_range": [0.6, 1.0]
        }),
    )
}

/// How many different plants the copies are; `None` gives every copy a seed of its own.
fn variants(p: Params<'_>, vary_seed: bool) -> Result<Option<u64>, CommandError> {
    let Some(n) = p.u64("variants")? else {
        return Ok(None);
    };
    if !(1..=MAX_VARIANTS).contains(&n) {
        return Err(bad(format!(
            "`variants` is {n}; it must be from 1 to {MAX_VARIANTS} different plants (leave it \
             out to give every copy a seed of its own)"
        )));
    }
    if !vary_seed {
        return Err(bad(
            "`variants` is given and `vary_seed` is false, which gives every copy the \
             template's own seed: leave one of the two out",
        ));
    }
    Ok(Some(n))
}

/// `[min, max]` of the scale.
fn scale_range(p: Params<'_>) -> Result<[f64; 2], CommandError> {
    let Some(v) = p.value("scale_range") else {
        return Ok([1.0, 1.0]);
    };
    let wrong = || {
        bad(format!(
            "`scale_range` must be [min, max] with {SCALE_MIN} <= min <= max <= {SCALE_MAX}, \
             got {}",
            crate::spec::excerpt(&v.to_string())
        ))
    };
    let Some([lo, hi]) = v.as_array().and_then(|a| match a.as_slice() {
        [lo, hi] => Some([lo.as_f64()?, hi.as_f64()?]),
        _ => None,
    }) else {
        return Err(wrong());
    };
    if !(SCALE_MIN <= lo && lo <= hi && hi <= SCALE_MAX) {
        return Err(wrong());
    }
    Ok([lo, hi])
}

/// `[min, max]` of the turn about +Y in degrees; `None` when `rotation_range` is left out.
fn yaw_range(p: Params<'_>) -> Result<Option<[f64; 2]>, CommandError> {
    let Some(v) = p.value("rotation_range") else {
        return Ok(None);
    };
    let wrong = || {
        bad(format!(
            "`rotation_range` must be [min, max] in degrees with -{FULL_TURN_DEG} <= min <= max \
             <= {FULL_TURN_DEG}, got {}",
            crate::spec::excerpt(&v.to_string())
        ))
    };
    let Some([lo, hi]) = v.as_array().and_then(|a| match a.as_slice() {
        [lo, hi] => Some([lo.as_f64()?, hi.as_f64()?]),
        _ => None,
    }) else {
        return Err(wrong());
    };
    if !(-FULL_TURN_DEG..=FULL_TURN_DEG).contains(&lo) || !(lo..=FULL_TURN_DEG).contains(&hi) {
        return Err(wrong());
    }
    Ok(Some([lo, hi]))
}

/// A turn in degrees taken into [0, 360). A value already there stays to the bit, so the
/// default range draws what it drew before the range existed; this is the old `% 360`, which
/// took a rare exact 360 to 0, made to work for negative degrees too.
fn into_turn(deg: f64) -> f64 {
    if (0.0..FULL_TURN_DEG).contains(&deg) {
        deg
    } else {
        ((deg % FULL_TURN_DEG) + FULL_TURN_DEG) % FULL_TURN_DEG
    }
}

/// Where points are drawn.
enum Area {
    Circle { center: [f64; 2], radius: f64 },
    Square { half: f64 },
}

impl Area {
    /// The next point, two draws of `rng`.
    fn draw(&self, rng: &mut Rng) -> [f64; 2] {
        match self {
            Area::Circle {
                center: [cx, cz],
                radius,
            } => {
                let r = radius * rng.unit().sqrt();
                let (s, c) = (TAU * rng.unit()).psin_cos();
                [cx + r * c, cz + r * s]
            }
            Area::Square { half } => [rng.range(-half, *half), rng.range(-half, *half)],
        }
    }
}

/// A circle no copy stands in.
struct Clearing {
    center: [f64; 2],
    radius: f64,
}

impl Clearing {
    fn contains(&self, [x, z]: [f64; 2]) -> bool {
        let (dx, dz) = (x - self.center[0], z - self.center[1]);
        dx * dx + dz * dz < self.radius * self.radius
    }
}

/// The circles of `exclude`.
fn clearings(p: Params<'_>) -> Result<Vec<Clearing>, CommandError> {
    let Some(v) = p.value("exclude") else {
        return Ok(Vec::new());
    };
    let form = "[{\"center\": [x, z], \"radius_m\": r}, ...]";
    let Some(list) = v.as_array() else {
        return Err(bad(format!("`exclude` must be a list of circles, {form}")));
    };
    if list.len() > MAX_EXCLUDE {
        return Err(bad(format!(
            "`exclude` holds {} circles; at most {MAX_EXCLUDE}",
            list.len()
        )));
    }
    let mut out = Vec::with_capacity(list.len());
    for (i, item) in list.iter().enumerate() {
        let Some(map) = item.as_object() else {
            return Err(bad(format!(
                "`exclude[{i}]` must be a circle {{\"center\": [x, z], \"radius_m\": r}}"
            )));
        };
        if let Some(extra) = map.keys().find(|k| *k != "center" && *k != "radius_m") {
            return Err(bad(format!(
                "`exclude[{i}]` has an unknown field `{}`; a circle has `center` and `radius_m`",
                crate::spec::excerpt(extra)
            )));
        }
        let center = map
            .get("center")
            .and_then(Value::as_array)
            .and_then(|a| match a.as_slice() {
                [x, z] => Some([x.as_f64()?, z.as_f64()?]),
                _ => None,
            });
        let Some(center) = center.filter(|c| c.iter().all(|v| v.is_finite())) else {
            return Err(bad(format!(
                "`exclude[{i}].center` must be a point [x, z] in metres"
            )));
        };
        let radius = map.get("radius_m").and_then(Value::as_f64);
        let Some(radius) = radius.filter(|r| r.is_finite() && *r > 0.0) else {
            return Err(bad(format!(
                "`exclude[{i}].radius_m` must be a number of metres above 0"
            )));
        };
        out.push(Clearing { center, radius });
    }
    Ok(out)
}

/// Whether `components` with `layer` make an entity the world accepts, as `entity.add` would
/// place it: the world's own checks, with its sentences.
fn checked(components: &[Component], layer: Option<&str>) -> Result<(), WorldError> {
    Entity {
        id: EntityId(0),
        name: String::new(),
        position: [0.0; 3],
        rotation_y_deg: 0.0,
        pitch_deg: 0.0,
        roll_deg: 0.0,
        scale: gamecraft_world::Scale::ONE,
        prefab: None,
        parent: None,
        layer: layer.map(str::to_string),
        prefab_child: None,
        components: components.to_vec(),
    }
    .validate()
}

/// The error of an entity that was only there to be checked: the same sentence, naming no
/// entity, since nothing was placed.
fn unplaced(e: WorldError) -> WorldError {
    match e {
        WorldError::Invalid {
            entity: _,
            field,
            value,
            expected,
        } => WorldError::Invalid {
            entity: None,
            field,
            value,
            expected,
        },
        other => other,
    }
}

fn area(p: Params<'_>, terrain: &Terrain) -> Result<Area, CommandError> {
    match (p.point2("center")?, p.f64("radius_m")?) {
        (Some(center), Some(radius)) => {
            if radius <= 0.0 {
                return Err(bad(format!(
                    "`radius_m` is {radius}; it must be above 0 metres"
                )));
            }
            Ok(Area::Circle { center, radius })
        }
        (Some(_), None) => Err(bad(
            "`center` needs `radius_m`, the radius of the circle to scatter in; leave both out \
             to scatter over the whole terrain",
        )),
        (None, Some(_)) => Err(bad(
            "`radius_m` needs `center` [x, z]; leave both out to scatter over the whole terrain",
        )),
        (None, None) => Ok(Area::Square {
            half: terrain.size_m / 2.0,
        }),
    }
}

/// The terrain triangle under `x`, `z`: its cell in metres and the rise of the ground per
/// cell along x and z (`du`, `dv`), from the heights of its corners read through
/// [`Edit::ground_or_none`], where the copy stands: the ground of the world before the
/// command, whatever levels it. The same triangles as [`gamecraft_world::HeightField`]: each
/// cell is cut along its diagonal.
struct Triangle {
    cell: f64,
    du: f64,
    dv: f64,
}

impl Triangle {
    /// The triangle under `x`, `z`; `None` without ground under a corner.
    fn under(edit: &Edit<'_>, terrain: &Terrain, x: f64, z: f64) -> Option<Triangle> {
        let cell = terrain.cell_m;
        let half = terrain.size_m / 2.0;
        let last = (terrain.size_m / cell).round() - 1.0;
        if !(cell > 0.0 && last >= 0.0) {
            return None;
        }
        let (u, v) = ((x + half) / cell, (z + half) / cell);
        let (col, row) = (u.floor().clamp(0.0, last), v.floor().clamp(0.0, last));
        let (fu, fv) = (u - col, v - row);
        let (x0, z0) = (-half + col * cell, -half + row * cell);
        let h = |dc: f64, dr: f64| edit.ground_or_none(x0 + dc * cell, z0 + dr * cell);
        let (h00, h10, h01, h11) = (h(0.0, 0.0)?, h(1.0, 0.0)?, h(0.0, 1.0)?, h(1.0, 1.0)?);
        let (du, dv) = if fu >= fv {
            (h10 - h00, h11 - h10)
        } else {
            (h11 - h01, h01 - h00)
        };
        Some(Triangle { cell, du, dv })
    }

    /// The slope of the triangle in degrees.
    fn slope_deg(&self) -> f64 {
        let gradient = (self.du * self.du + self.dv * self.dv).sqrt() / self.cell;
        rad_to_deg(gradient.patan())
    }

    /// The unit upward normal of the triangle, as [`gamecraft_world::HeightField::normal_at`]
    /// gives it: its horizontal part points downhill.
    fn normal(&self) -> [f64; 3] {
        let (nx, nz) = (-self.du / self.cell, -self.dv / self.cell);
        let len = (nx * nx + 1.0 + nz * nz).sqrt();
        [nx / len, 1.0 / len, nz / len]
    }
}

/// What `align` does with every copy.
#[derive(Clone, Copy)]
enum Align {
    /// The copy stands upright.
    Up,
    /// The copy leans to the normal of the ground it stands on: at most `max_tilt_deg` from
    /// upright, times `strength` (0 to 1).
    Slope { max_tilt_deg: f64, strength: f64 },
}

impl Align {
    /// `align` with its two limits, refused unless they go together.
    fn of(p: Params<'_>, template: &[Component]) -> Result<Align, CommandError> {
        let max_tilt = p.f64("max_tilt_deg")?;
        let strength = p.f64("align_strength")?;
        let slope = match p.str("align")? {
            None | Some("up") => false,
            Some("slope") => true,
            Some(other) => {
                return Err(bad(format!(
                    "`align` is {}; it must be \"up\" or \"slope\"",
                    crate::spec::excerpt(other)
                )));
            }
        };
        if !slope {
            // They would be ignored without a word.
            for (name, value) in [("max_tilt_deg", max_tilt), ("align_strength", strength)] {
                if let Some(value) = value {
                    return Err(bad(format!(
                        "`align` is \"up\", which stands every copy upright, and `{name}` is \
                         {value}: leave `{name}` out, or set `align` to \"slope\" to lay the \
                         copies on the ground they stand on"
                    )));
                }
            }
            return Ok(Align::Up);
        }
        let max_tilt_deg = max_tilt.unwrap_or(DEFAULT_MAX_TILT_DEG);
        if !(0.0..=90.0).contains(&max_tilt_deg) {
            return Err(bad(format!(
                "`max_tilt_deg` is {max_tilt_deg}; it must be from 0 to 90 degrees"
            )));
        }
        let strength = strength.unwrap_or(DEFAULT_ALIGN_STRENGTH);
        if !(0.0..=1.0).contains(&strength) {
            return Err(bad(format!(
                "`align_strength` is {strength}; it must be from 0 to 1"
            )));
        }
        if template
            .iter()
            .any(|c| matches!(c, Component::Character(_)))
        {
            return Err(bad(
                "`align` is \"slope\", which lays every copy on the ground it stands on, and \
                 the template has a `character` component: a character stands upright. Scatter \
                 shapes, models or plants to lay them on a slope",
            ));
        }
        Ok(Align::Slope {
            max_tilt_deg,
            strength,
        })
    }

    /// The turn of a copy with the drawn `rotation_y_deg` standing on `triangle`.
    fn orientation(self, triangle: Option<&Triangle>, rotation_y_deg: f64) -> Orientation {
        match self {
            Align::Up => Orientation::yaw(rotation_y_deg),
            Align::Slope {
                max_tilt_deg,
                strength,
            } => {
                // The normal of the ground, and how far it is from upright (0 to 90 degrees);
                // the copy leans that far downhill, capped, times the strength.
                let normal = triangle.map_or([0.0, 1.0, 0.0], Triangle::normal);
                let tilt_deg = rad_to_deg(normal[0].phypot(normal[2]).patan2(normal[1]));
                let lean_deg = tilt_deg.min(max_tilt_deg) * strength;
                Orientation::leaning(normal, lean_deg, rotation_y_deg)
            }
        }
    }
}

/// The points placed so far, bucketed by cells of `min_distance_m` for the spacing check.
struct Spacing {
    cell: f64,
    min2: f64,
    buckets: BTreeMap<(i64, i64), Vec<[f64; 2]>>,
}

impl Spacing {
    fn new(min_distance: f64) -> Spacing {
        Spacing {
            cell: min_distance,
            min2: min_distance * min_distance,
            buckets: BTreeMap::new(),
        }
    }

    fn key(&self, [x, z]: [f64; 2]) -> (i64, i64) {
        // Saturating float-to-int casts: far or odd values share an edge bucket.
        (
            (x / self.cell).floor() as i64,
            (z / self.cell).floor() as i64,
        )
    }

    /// Whether `point` keeps the distance to every point placed so far.
    fn fits(&self, point: [f64; 2]) -> bool {
        if self.cell <= 0.0 {
            return true;
        }
        let (kx, kz) = self.key(point);
        let [x, z] = point;
        for dx in -1..=1 {
            for dz in -1..=1 {
                let key = (kx.saturating_add(dx), kz.saturating_add(dz));
                let Some(points) = self.buckets.get(&key) else {
                    continue;
                };
                for [px, pz] in points {
                    let (ex, ez) = (x - px, z - pz);
                    if ex * ex + ez * ez < self.min2 {
                        return false;
                    }
                }
            }
        }
        true
    }

    fn add(&mut self, point: [f64; 2]) {
        if self.cell > 0.0 {
            self.buckets.entry(self.key(point)).or_default().push(point);
        }
    }
}

fn scatter(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let count = p.u64("count")?.ok_or_else(|| bad("missing `count`"))?;
    if !(1..=MAX_SCATTER_COUNT).contains(&count) {
        return Err(bad(format!(
            "`count` is {count}; it must be from 1 to {MAX_SCATTER_COUNT}"
        )));
    }
    let list = p
        .value("components")
        .and_then(Value::as_array)
        .ok_or_else(|| bad("missing `components`, the template's components"))?;
    let mut template = Vec::with_capacity(list.len());
    for (i, v) in list.iter().enumerate() {
        template.push(component(v, &format!("components[{i}]"))?);
    }
    let name = p.str("name")?.unwrap_or("");
    let suffix_chars = count.to_string().chars().count() + 1;
    let name_chars = name.chars().count();
    if !name.is_empty() && name_chars + suffix_chars > MAX_NAME_CHARS {
        return Err(bad(format!(
            "`name` has {name_chars} characters; with the number appended (\" {count}\") a \
             name may have at most {MAX_NAME_CHARS}, so give at most {} characters",
            MAX_NAME_CHARS.saturating_sub(suffix_chars)
        )));
    }
    let layer = layer_of(p)?.flatten();
    // Checked as `entity.add` checks the layer of the entity it places, before anything is
    // placed: refused with the same sentence, also where no copy would have stood. Nothing is
    // placed yet, so the sentence names no entity.
    if let Err(e) = checked(&[], layer.as_deref()) {
        return Err(bad(unplaced(e).to_string()));
    }
    let min_distance = p.f64("min_distance_m")?.unwrap_or(0.0);
    if min_distance < 0.0 {
        return Err(bad(format!(
            "`min_distance_m` is {min_distance}; it must be 0 or more metres"
        )));
    }
    let max_slope = p.f64("max_slope_deg")?.unwrap_or(90.0);
    if !(0.0..=90.0).contains(&max_slope) {
        return Err(bad(format!(
            "`max_slope_deg` is {max_slope}; it must be from 0 to 90 degrees"
        )));
    }
    let [scale_lo, scale_hi] = scale_range(p)?;
    let random_rotation = p.bool("random_rotation")?.unwrap_or(true);
    let yaw_range = yaw_range(p)?;
    if !random_rotation && yaw_range.is_some() {
        return Err(bad(
            "`random_rotation` is false, which faces every copy north (0 degrees), and \
             `rotation_range` is given too: leave `rotation_range` out, or set \
             `random_rotation` true to draw in the range",
        ));
    }
    let align = Align::of(p, &template)?;
    let vary_seed = p.bool("vary_seed")?.unwrap_or(true);
    let variants = variants(p, vary_seed)?;
    let seed = p.u64("seed")?.unwrap_or(edit.world.seed);
    let Some(terrain) = edit.world.terrain.clone() else {
        return Err(failed(
            "there is no ground to scatter on: the world has no terrain; add one with \
             terrain.set",
        ));
    };
    let area = area(p, &terrain)?;
    let clear = clearings(p)?;

    // The template must be a valid entity on its own, even when nothing is placed.
    checked(&template, None)
        .map_err(|e| bad(format!("the template in `components` is not valid: {e}")))?;

    let mut rng = Rng::new(seed);
    let mut spacing = Spacing::new(min_distance);
    let tries = count.saturating_mul(TRIES_PER_COPY);
    // The default range is [0, 360]: the draw of a full random turn, as before the range.
    let [yaw_lo, yaw_hi] = yaw_range.unwrap_or([0.0, FULL_TURN_DEG]);
    let (mut placed, mut first, mut last) = (0u64, None, None);
    for _ in 0..tries {
        if placed >= count {
            break;
        }
        let point = area.draw(&mut rng);
        let [x, z] = point;
        if clear.iter().any(|c| c.contains(point)) {
            continue;
        }
        let Some(y) = edit.ground_or_none(x, z) else {
            continue;
        };
        // The slope limit and the lean read the same triangle.
        let needs_triangle = max_slope < 90.0 || !matches!(align, Align::Up);
        let triangle = if needs_triangle {
            Triangle::under(edit, &terrain, x, z)
        } else {
            None
        };
        if max_slope < 90.0 && triangle.as_ref().is_none_or(|t| t.slope_deg() > max_slope) {
            continue;
        }
        if !spacing.fits(point) {
            continue;
        }
        spacing.add(point);
        placed += 1;
        let scale = rng.range(scale_lo, scale_hi).clamp(scale_lo, scale_hi);
        let rotation_y_deg = if random_rotation {
            into_turn(rng.range(yaw_lo, yaw_hi))
        } else {
            0.0
        };
        let mut components = template.clone();
        if vary_seed {
            for c in &mut components {
                if let Component::Plant(plant) = c {
                    // One draw either way, so the copies after it stand where they stood.
                    let drawn = u64::from(rng.next_u32());
                    plant.seed = match variants {
                        Some(n) => plant.seed.wrapping_add(drawn % n),
                        None => drawn,
                    };
                }
            }
        }
        let orientation = align.orientation(triangle.as_ref(), rotation_y_deg);
        let draft = EntityDraft {
            name: if name.is_empty() {
                String::new()
            } else {
                format!("{name} {placed}")
            },
            position: [x, y, z],
            rotation_y_deg: orientation.yaw_deg,
            pitch_deg: orientation.pitch_deg,
            roll_deg: orientation.roll_deg,
            scale: gamecraft_world::Scale::uniform(scale),
            components,
            layer: layer.clone(),
        };
        let id = edit
            .world
            .add_entity(draft)
            .map_err(|e| failed(e.to_string()))?;
        first.get_or_insert(id.0);
        last = Some(id.0);
    }
    Ok(json!({"placed": placed, "requested": count, "first_id": first, "last_id": last}))
}
