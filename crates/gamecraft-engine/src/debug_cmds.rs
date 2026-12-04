//! Session-only annotations and the commands that expose them.

use crate::error::{CommandError, bad};
use crate::params::Params;
use crate::session::{Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, param, spec};
use gamecraft_world::debug_draw::{Geometry, Shape};
use serde_json::{Value, json};
use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

const MAX_SHAPES: usize = 10_000;
pub(crate) const MAX_POINTS: usize = 1_024;
const MAX_VERTICES: usize = 250_000;
const MAX_LABEL_BYTES: usize = 256;
const MAX_GROUP_BYTES: usize = 128;
const MAX_COORDINATE_M: f64 = 10_000_000.0;
const DEFAULT_COLOR: [f64; 4] = [1.0; 4];

pub(crate) const SPECS: &[Registration] = &[
    Registration {
        spec: draw_spec,
        handler: Handler::Query(draw),
    },
    Registration {
        spec: clear_spec,
        handler: Handler::Query(clear),
    },
    Registration {
        spec: list_spec,
        handler: Handler::Query(list),
    },
];

fn draw_spec() -> CommandSpec {
    spec(
        "debug.draw",
        "Draw Debug Shapes",
        "Adds session-only annotations. A shape has a kind (line, polyline, box, sphere, arrow \
         or text), geometry in metres, optional RGBA color, duration_s, group and depth_test.",
        vec![
            param("shape", T::Object, "A single shape object."),
            param(
                "shapes",
                T::Array,
                "A list of shape objects, added atomically.",
            ),
        ],
        "{ids: [id, ...]}",
        json!({"shape":{"kind":"line","from":[0,1,0],"to":[2,1,0]}}),
    )
    .query()
}

fn clear_spec() -> CommandSpec {
    spec(
        "debug.clear",
        "Clear Debug Shapes",
        "Removes every annotation, or only those with the given group or ids.",
        vec![
            param(
                "group",
                T::String,
                "Remove annotations with this group name.",
            ),
            param("ids", T::Array, "Remove annotations with these ids."),
        ],
        "{removed}",
        json!({}),
    )
    .query()
}

fn list_spec() -> CommandSpec {
    spec(
        "debug.list",
        "List Debug Shapes",
        "Lists every active annotation in id order, including its geometry and settings.",
        vec![],
        "{shapes: [{id, kind, color, duration_s, group, depth_test, ...}, ...]}",
        json!({}),
    )
    .query()
}

#[derive(Clone, Default)]
pub(crate) struct DebugDraw {
    next_id: u64,
    shapes: Arc<BTreeMap<u64, Entry>>,
    snapshot: OnceCell<Arc<[Shape]>>,
    wall_s: f64,
    ticks: u64,
    next_deadline_s: Option<f64>,
    vertices: usize,
}

#[derive(Clone)]
struct Entry {
    shape: Shape,
    deadline_s: Option<f64>,
    vertices: usize,
}

impl DebugDraw {
    fn insert(&mut self, shapes: Vec<Shape>) -> Result<Vec<u64>, CommandError> {
        if shapes.is_empty() {
            return Ok(Vec::new());
        }
        if self.shapes.len().saturating_add(shapes.len()) > MAX_SHAPES {
            return Err(bad(format!(
                "`shapes` would exceed the session limit of {MAX_SHAPES} shapes"
            )));
        }
        let weights: Vec<_> = shapes.iter().map(|shape| weight(&shape.geometry)).collect();
        let added: usize = weights.iter().sum();
        if self.vertices.saturating_add(added) > MAX_VERTICES {
            return Err(bad(format!(
                "`shapes` would exceed the session geometry budget of {MAX_VERTICES}"
            )));
        }
        let now = self.time_s();
        let end_id = self
            .next_id
            .checked_add(shapes.len() as u64)
            .ok_or_else(|| bad("`shapes` would exhaust the session's shape ids"))?;
        let ids = (self.next_id + 1..=end_id).collect::<Vec<_>>();
        for ((mut shape, &id), vertices) in shapes.into_iter().zip(&ids).zip(weights) {
            shape.id = id;
            let deadline_s = (shape.duration_s > 0.0).then_some(now + shape.duration_s);
            if let Some(deadline) = deadline_s {
                self.next_deadline_s = Some(
                    self.next_deadline_s
                        .map_or(deadline, |next| next.min(deadline)),
                );
            }
            Arc::make_mut(&mut self.shapes).insert(
                id,
                Entry {
                    shape,
                    deadline_s,
                    vertices,
                },
            );
        }
        self.snapshot.take();
        self.next_id = end_id;
        self.vertices += added;
        Ok(ids)
    }

    fn remove(&mut self, mut matches: impl FnMut(&Entry) -> bool) -> usize {
        let before = self.shapes.len();
        Arc::make_mut(&mut self.shapes).retain(|_, entry| {
            let removed = matches(entry);
            if removed {
                self.vertices -= entry.vertices;
            }
            !removed
        });
        let removed = before - self.shapes.len();
        if removed > 0 {
            self.snapshot.take();
        }
        removed
    }

    fn time_s(&self) -> f64 {
        self.wall_s + self.ticks as f64 / f64::from(gamecraft_sim::TICK_HZ)
    }

    fn expire(&mut self) {
        let now = self.time_s();
        if self.next_deadline_s.is_some_and(|end| end <= now) {
            self.remove(|entry| entry.deadline_s.is_some_and(|end| end <= now));
            self.next_deadline_s = self
                .shapes
                .values()
                .filter_map(|entry| entry.deadline_s)
                .reduce(f64::min);
        }
    }

    pub(crate) fn step(&mut self) {
        self.ticks = self.ticks.saturating_add(1);
        self.expire();
    }

    pub(crate) fn advance(&mut self, seconds: f64) {
        if seconds.is_finite() && seconds > 0.0 && (self.wall_s + seconds).is_finite() {
            self.wall_s += seconds;
            self.expire();
        }
    }

    pub(crate) fn snapshot(&self) -> Arc<[Shape]> {
        Arc::clone(
            self.snapshot
                .get_or_init(|| self.shapes().cloned().collect()),
        )
    }

    fn shapes(&self) -> impl Iterator<Item = &Shape> {
        self.shapes.values().map(|entry| &entry.shape)
    }
}

fn weight(geometry: &Geometry) -> usize {
    match geometry {
        Geometry::Line { .. } => 2,
        Geometry::Polyline { points } => points.len() * 2,
        Geometry::Arrow { .. } => 10,
        Geometry::Box { .. } => 24,
        Geometry::Sphere { .. } => 144,
        Geometry::Text { text, .. } => text.len() * 128,
    }
}

fn point(fields: Params<'_>, name: &str) -> Result<[f64; 3], CommandError> {
    let point = fields
        .point3(name)?
        .ok_or_else(|| bad(format!("missing `{name}`")))?;
    check_point(point, name)
}

pub(crate) fn check_point(point: [f64; 3], name: &str) -> Result<[f64; 3], CommandError> {
    if point
        .iter()
        .any(|v| !v.is_finite() || v.abs() > MAX_COORDINATE_M)
    {
        return Err(bad(format!(
            "`{name}` coordinates must be finite and within ±{MAX_COORDINATE_M} m"
        )));
    }
    Ok(point)
}

fn bounded_string<'a>(
    fields: Params<'a>,
    name: &str,
    max_bytes: usize,
) -> Result<Option<&'a str>, CommandError> {
    let text = fields.str(name)?;
    if text.is_some_and(|text| text.len() > max_bytes || text.chars().any(char::is_control)) {
        return Err(bad(format!(
            "`{name}` must be at most {max_bytes} bytes with no control characters"
        )));
    }
    Ok(text)
}

fn geometry(fields: Params<'_>) -> Result<Geometry, CommandError> {
    match fields.str("kind")?.unwrap_or("") {
        "line" => Ok(Geometry::Line {
            from: point(fields, "from")?,
            to: point(fields, "to")?,
        }),
        "arrow" => Ok(Geometry::Arrow {
            from: point(fields, "from")?,
            to: point(fields, "to")?,
        }),
        "polyline" => {
            let points = fields
                .value("points")
                .and_then(Value::as_array)
                .filter(|points| (2..=MAX_POINTS).contains(&points.len()))
                .ok_or_else(|| bad(format!("`points` must hold 2 to {MAX_POINTS} points")))?;
            let points = points
                .iter()
                .enumerate()
                .map(|(index, value)| {
                    if let Some([x, y, z]) = value.as_array().map(Vec::as_slice)
                        && let [Some(x), Some(y), Some(z)] = [x, y, z].map(Value::as_f64)
                    {
                        return check_point([x, y, z], &format!("points[{index}]"));
                    }
                    Err(bad(format!(
                        "`points[{index}]` must be [x, y, z] in metres"
                    )))
                })
                .collect::<Result<_, _>>()?;
            Ok(Geometry::Polyline { points })
        }
        "box" => {
            let half_sizes = point(fields, "half_sizes")?;
            if half_sizes.iter().any(|v| *v <= 0.0) {
                return Err(bad("`half_sizes` must all be positive"));
            }
            Ok(Geometry::Box {
                center: point(fields, "center")?,
                half_sizes,
                yaw_deg: fields.f64("yaw_deg")?.unwrap_or(0.0),
                pitch_deg: fields.f64("pitch_deg")?.unwrap_or(0.0),
                roll_deg: fields.f64("roll_deg")?.unwrap_or(0.0),
            })
        }
        "sphere" => {
            let radius = fields
                .f64("radius")?
                .filter(|r| *r > 0.0 && *r <= MAX_COORDINATE_M)
                .ok_or_else(|| {
                    bad(format!(
                        "`radius` must be positive and at most {MAX_COORDINATE_M} m"
                    ))
                })?;
            Ok(Geometry::Sphere {
                center: point(fields, "center")?,
                radius,
            })
        }
        "text" => {
            let text = bounded_string(fields, "text", MAX_LABEL_BYTES)?
                .filter(|text| !text.is_empty())
                .ok_or_else(|| bad("`text` must be a non-empty string"))?;
            Ok(Geometry::Text {
                position: point(fields, "position")?,
                text: text.into(),
            })
        }
        _ => Err(bad(
            "`kind` must be line, polyline, box, sphere, arrow or text",
        )),
    }
}

fn color(value: Option<&Value>) -> Result<[f64; 4], CommandError> {
    let Some(value) = value else {
        return Ok(DEFAULT_COLOR);
    };
    if let Some(array) = value.as_array()
        && let [r, g, b, a] = array.as_slice()
        && let [Some(r), Some(g), Some(b), Some(a)] = [r, g, b, a].map(Value::as_f64)
        && [r, g, b, a].iter().all(|v| (0.0..=1.0).contains(v))
    {
        return Ok([r, g, b, a]);
    }
    if let Some(hex) = value.as_str().and_then(|s| s.strip_prefix('#'))
        && matches!(hex.len(), 6 | 8)
        && hex.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        let rgb = u32::from_str_radix(hex, 16).map_err(|_| bad("invalid hex `color`"))?;
        let rgba = if hex.len() == 6 {
            (rgb << 8) | 255
        } else {
            rgb
        };
        return Ok(rgba.to_be_bytes().map(|byte| f64::from(byte) / 255.0));
    }
    Err(bad(
        "`color` must be [r, g, b, a] in 0–1, #RRGGBB or #RRGGBBAA",
    ))
}

fn parse(value: &Value) -> Result<Shape, CommandError> {
    let fields = Params::new(Some(
        value
            .as_object()
            .ok_or_else(|| bad("`shape` must be an object"))?,
    ));
    let geometry = geometry(fields)?;
    let duration_s = fields.f64("duration_s")?.unwrap_or(0.0);
    if duration_s < 0.0 {
        return Err(bad("`duration_s` must be non-negative"));
    }
    Ok(Shape {
        id: 0,
        geometry,
        duration_s,
        color: color(fields.value("color"))?,
        group: bounded_string(fields, "group", MAX_GROUP_BYTES)?
            .unwrap_or("")
            .into(),
        depth_test: fields.bool("depth_test")?.unwrap_or(true),
    })
}

fn draw(session: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let values = match (p.value("shape"), p.value("shapes")) {
        (Some(shape), None) => std::slice::from_ref(shape),
        (None, Some(shapes)) => shapes
            .as_array()
            .map(Vec::as_slice)
            .ok_or_else(|| bad("`shapes` must be an array"))?,
        _ => return Err(bad("give exactly one of `shape` and `shapes`")),
    };
    if !(1..=MAX_SHAPES).contains(&values.len()) {
        return Err(bad(format!("`shapes` must hold 1 to {MAX_SHAPES} shapes")));
    }
    let mut store = session.debug.borrow_mut();
    let mut vertices = store.vertices;
    let mut shapes = Vec::new();
    for value in values {
        let shape = parse(value)?;
        vertices += weight(&shape.geometry);
        if vertices > MAX_VERTICES {
            return Err(bad(format!(
                "`shapes` would exceed the session geometry budget of {MAX_VERTICES}"
            )));
        }
        shapes.push(shape);
    }
    let ids = store.insert(shapes)?;
    Ok(json!({"ids": ids}))
}

fn clear(session: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let mut store = session.debug.borrow_mut();
    let removed = match (p.str("group")?, p.value("ids")) {
        (Some(_), Some(_)) => {
            return Err(bad(
                "give `group` or `ids`, or omit both to clear every shape",
            ));
        }
        (Some(group), None) => store.remove(|entry| entry.shape.group == group),
        (None, Some(ids)) => {
            let ids = ids
                .as_array()
                .filter(|ids| ids.len() <= MAX_SHAPES)
                .ok_or_else(|| {
                    bad(format!(
                        "`ids` must be an array of at most {MAX_SHAPES} whole ids"
                    ))
                })?;
            let ids = ids
                .iter()
                .map(|id| {
                    id.as_u64()
                        .ok_or_else(|| bad("`ids` must contain whole ids"))
                })
                .collect::<Result<BTreeSet<_>, _>>()?;
            store.remove(|entry| ids.contains(&entry.shape.id))
        }
        (None, None) => store.remove(|_| true),
    };
    Ok(json!({"removed": removed}))
}

fn list(session: &Session, _: Params<'_>) -> Result<Value, CommandError> {
    let store = session.debug.borrow();
    Ok(json!({"shapes": store.shapes().collect::<Vec<_>>()}))
}

pub(crate) fn add_query_shapes(
    session: &Session,
    group: &str,
    color: [f64; 4],
    geometry: impl IntoIterator<Item = Geometry>,
) -> Result<(), CommandError> {
    let shapes: Vec<_> = geometry
        .into_iter()
        .map(|geometry| Shape {
            id: 0,
            geometry,
            color,
            duration_s: 0.0,
            group: group.into(),
            depth_test: true,
        })
        .collect();
    if !shapes.is_empty() {
        session.debug.borrow_mut().insert(shapes)?;
    }
    Ok(())
}
