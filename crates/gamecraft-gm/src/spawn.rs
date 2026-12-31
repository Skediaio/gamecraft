//! The prefabs the game master places: the list of them with what a ghost shows (a ring of
//! the prefab's reach, a post of its height), narrowed by a search, and the `prefab.spawn` a
//! click sends. The command is the engine's: the mode only chooses where.

use crate::catalog::{self, Kind};
use gamecraft_math::DVec3;
use gamecraft_world::{Component, Prefab as WorldPrefab, World};
use serde_json::{Value, json};

/// The ring of a ghost around a prefab nothing measures (a zone, a trigger): its radius and
/// the height of its post, metres.
pub const DEFAULT_RADIUS_M: f64 = 0.5;
pub const DEFAULT_HEIGHT_M: f64 = 2.0;
/// What one press of the turn key turns the ghost, degrees.
pub const ROTATE_STEP_DEG: f64 = 90.0;
/// Most prefabs the list shows at once.
pub const MAX_LISTED: usize = 8;
/// Most characters of a search.
pub const MAX_QUERY_CHARS: usize = 32;
/// Levels of prefabs inside prefabs the extent follows.
const NESTING: usize = 4;

/// A prefab of the world as the list shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Prefab {
    /// Its id, as `prefab.spawn` names it.
    pub id: String,
    /// The name an instance gets.
    pub name: String,
    /// How many instances stand in the world.
    pub instances: usize,
    /// The reach of its ghost, metres from where it stands.
    pub radius_m: f64,
    /// The top of its ghost, metres above where it stands.
    pub height_m: f64,
    /// What it is, as the catalog groups it.
    pub kind: Kind,
    /// The tags an instance gets: the search finds a prefab by them too.
    pub tags: Vec<String>,
    /// A hash of what the prefab is (its components and children, and those of the prefabs
    /// nested in it): the key its picture is kept by, with its id and the picture's size
    /// (`prefab.picture`). An edit gives another one.
    pub content: u64,
    /// The half extents `[x, z]` of its footprint when a click picks what it places as a box
    /// (a shape, a model): its ghost is the turned rectangle of it, its front edge bold.
    /// `None` for what has no box to show (a character's capsule, a zone, nothing
    /// measurable): a ring then.
    pub box_half: Option<[f64; 2]>,
}

/// The prefabs of the `prefab.list` answer (its `prefabs: [{id, name, instances, ...}]`) with
/// what their ghosts show, measured from the world's prefabs (`world.prefab(id)`), in the
/// answer's order. An entry the world no longer has is left out.
pub fn prefabs(world: &World, listed: &Value) -> Vec<Prefab> {
    let empty = Vec::new();
    let entries = listed
        .get("prefabs")
        .and_then(Value::as_array)
        .unwrap_or(&empty);
    entries
        .iter()
        .filter_map(|entry| {
            let id = entry.get("id").and_then(Value::as_str)?;
            let prefab = world.prefab(id)?;
            let (radius_m, height_m) = extent(world, prefab, 0)?;
            Some(Prefab {
                id: id.to_string(),
                name: entry
                    .get("name")
                    .and_then(Value::as_str)
                    .filter(|name| !name.is_empty())
                    .unwrap_or(&prefab.name)
                    .to_string(),
                instances: entry
                    .get("instances")
                    .and_then(Value::as_array)
                    .map_or(0, Vec::len),
                radius_m,
                height_m,
                kind: catalog::kind_of(world, prefab, 0),
                tags: catalog::tags_of(prefab),
                content: gamecraft_engine::prefab_content(world, id),
                box_half: box_half(world, prefab),
            })
        })
        .collect()
}

/// The half extents of the box `prefab` takes on the ground, in its own frame, when a click
/// would pick it as a box ([`crate::pick::Volume::Box`]): a model's measured bounds (times
/// its scale), a shape's (a prism's: its outline's bounds when they are a box). `None` when a
/// character comes first (a click picks a capsule: its ghost is a ring) or nothing draws.
fn box_half(world: &World, prefab: &WorldPrefab) -> Option<[f64; 2]> {
    let first_child = prefab
        .children
        .first()
        .map(|child| child.components.as_slice())
        .unwrap_or(&[]);
    let mut drawn = prefab.components.iter().chain(first_child);
    if drawn
        .clone()
        .any(|component| matches!(component, Component::Character(_)))
    {
        return None;
    }
    drawn.find_map(|component| match component {
        Component::Model(model) => world.model_bounds(&model.asset).map(|b| {
            let [min_x, _, min_z] = b.min;
            let [max_x, _, max_z] = b.max;
            [
                (max_x - min_x) * 0.5 * model.scale,
                (max_z - min_z) * 0.5 * model.scale,
            ]
        }),
        Component::Shape(shape) => {
            let span = match shape.kind {
                gamecraft_world::ShapeKind::Prism => {
                    let mut lo = DVec3::splat(f64::INFINITY);
                    let mut hi = DVec3::splat(f64::NEG_INFINITY);
                    for point in &shape.outline {
                        let at = DVec3::new(
                            point.first().copied().unwrap_or(0.0),
                            0.0,
                            point.get(1).copied().unwrap_or(0.0),
                        );
                        lo = lo.min(at);
                        hi = hi.max(at);
                    }
                    let span = (hi - lo) * 0.5;
                    (span.x.is_finite() && span.z.is_finite() && span.x > 0.0 && span.z > 0.0)
                        .then_some([span.x, span.z])
                }
                _ => None,
            };
            span.or_else(|| {
                let [sx, _, sz] = shape.size;
                Some([sx * 0.5, sz * 0.5])
            })
        }
        _ => None,
    })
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

/// The reach and the height of what `prefab` places, around and above where an instance
/// stands: its own components' and its children's (offsets included), `depth` levels of
/// prefabs inside prefabs deep. Nothing measurable gives the defaults.
fn extent(world: &World, prefab: &WorldPrefab, depth: usize) -> Option<(f64, f64)> {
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

/// The prefabs whose id, name or tags contain every word of `query` (in any case), in the
/// list's order; the whole list for no words.
pub fn filter<'a>(list: &'a [Prefab], query: &str) -> Vec<&'a Prefab> {
    let words: Vec<String> = query.split_whitespace().map(|w| w.to_lowercase()).collect();
    list.iter()
        .filter(|p| {
            words.iter().all(|w| {
                p.id.to_lowercase().contains(w.as_str())
                    || p.name.to_lowercase().contains(w.as_str())
                    || p.tags.iter().any(|t| t.to_lowercase().contains(w.as_str()))
            })
        })
        .collect()
}

/// One typed character as a search takes it: a letter, digit or sign, not a control character;
/// a search is at most [`MAX_QUERY_CHARS`] long.
pub fn typed(query: &str, text: &str) -> String {
    let mut out = query.to_string();
    for c in text.chars() {
        if out.chars().count() >= MAX_QUERY_CHARS {
            break;
        }
        if !c.is_control() {
            out.push(c);
        }
    }
    out
}

/// The parameters of `prefab.spawn` placing `prefab` with its base on the ground point `at`,
/// turned `yaw_deg`, where it fits: the world that takes the command may be another than the one
/// the ghost was measured in.
pub fn spawn_params(prefab: &str, at: DVec3, yaw_deg: f64) -> Value {
    json!({
        "prefab": prefab,
        "at": [round_cm(at.x), round_cm(at.z)],
        "rotation_y_deg": round_cm(yaw_deg),
        "if_fits": true,
    })
}

/// A number rounded to centimetres; not a number is 0.
pub(crate) fn round_cm(value: f64) -> f64 {
    if value.is_finite() {
        (value * 100.0).round() / 100.0
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_world::{Character, ModelBounds, Prefab as WorldPrefab, PrefabChild, Shape};
    use std::collections::BTreeMap;

    fn shape(size: [f64; 3]) -> Component {
        Component::Shape(Shape {
            size,
            ..Shape::default()
        })
    }

    fn child(offset: [f64; 3], components: Vec<Component>) -> PrefabChild {
        PrefabChild {
            name: String::new(),
            offset,
            rotation_y_deg: 0.0,
            prefab: None,
            components,
        }
    }

    fn bare_child(offset: [f64; 3]) -> PrefabChild {
        child(offset, Vec::new())
    }

    fn prefab(
        id: &str,
        name: &str,
        components: Vec<Component>,
        children: Vec<PrefabChild>,
    ) -> WorldPrefab {
        WorldPrefab {
            id: id.into(),
            name: name.into(),
            components,
            children,
        }
    }

    /// A world with a crate, a squad (two shapes, one of them a crate of its own on top of a
    /// post), a soldier, a model whose asset was measured, and a gate that draws nothing.
    fn world() -> World {
        let mut world = World::new("spawn", 1);
        for prefab in [
            prefab("crate", "Crate", vec![shape([2.0, 1.0, 2.0])], Vec::new()),
            prefab(
                "squad",
                "",
                vec![Component::Character(Character::default())],
                vec![
                    child([3.0, 0.0, 0.0], vec![shape([1.0, 1.0, 1.0])]),
                    child([0.0, 2.0, 0.0], vec![shape([0.2, 2.0, 0.2])]),
                ],
            ),
            prefab(
                "tower",
                "",
                Vec::new(),
                vec![PrefabChild {
                    prefab: Some("crate".into()),
                    ..bare_child([0.0, 4.0, 0.0])
                }],
            ),
            prefab(
                "soldier",
                "",
                vec![Component::Character(Character {
                    radius_m: 0.35,
                    height_m: 1.9,
                    ..Character::default()
                })],
                Vec::new(),
            ),
            prefab(
                "car",
                "",
                vec![Component::Model(
                    serde_json::from_value(json!({"asset": "models/car.glb", "scale": 2.0}))
                        .unwrap(),
                )],
                Vec::new(),
            ),
            prefab("gate", "Gate", Vec::new(), Vec::new()),
        ] {
            world.put_prefab(prefab).unwrap();
        }
        world.set_model_bounds(BTreeMap::from([(
            "models/car.glb".to_string(),
            ModelBounds {
                min: [-1.0, 0.0, -2.0],
                max: [1.0, 0.8, 2.0],
            },
        )]));
        world
    }

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn a_ghost_shows_the_prefab_s_reach_and_height_children_and_nested_prefabs_included() {
        let world = world();
        let listed = json!({"prefabs": [
            {"id": "soldier", "name": "Soldier", "instances": [1, 2, 3]},
            {"id": "crate", "name": "", "instances": []},
            {"id": "squad", "name": "Squad", "instances": [4]},
            {"id": "tower", "name": "Tower", "instances": []},
            {"id": "car", "name": "Car", "instances": []},
            {"id": "gate", "name": "Gate", "instances": []},
            {"id": "gone", "name": "Gone", "instances": []},
        ]});
        let list = prefabs(&world, &listed);
        let by = |id: &str| {
            list.iter()
                .find(|p| p.id == id)
                .unwrap_or_else(|| panic!("{id}"))
        };
        assert_eq!(list.len(), 6, "the one the world no longer has is left out");
        assert_eq!(
            (by("soldier").name.as_str(), by("soldier").instances),
            ("Soldier", 3)
        );
        assert!(near(by("soldier").radius_m, 0.35) && near(by("soldier").height_m, 1.9));
        assert_eq!(
            by("crate").name,
            "Crate",
            "the prefab's own name when the list gives none"
        );
        assert!(near(by("crate").radius_m, 2f64.sqrt()) && near(by("crate").height_m, 1.0));
        // The squad: a character 0.3 wide and 1.8 tall, a box 3 m to the east, and a post 2 m
        // up: the reach is the box's, the height the post's top.
        assert!(
            near(by("squad").radius_m, 3.0 + 2f64.sqrt() / 2.0),
            "{}",
            by("squad").radius_m
        );
        assert!(near(by("squad").height_m, 4.0));
        // The tower: a crate on top of a 4 m post, through the nesting.
        assert!(
            near(by("tower").radius_m, 2f64.sqrt()),
            "{}",
            by("tower").radius_m
        );
        assert!(near(by("tower").height_m, 5.0));
        // The model: its measured bounds, times the model's scale.
        assert!(near(by("car").radius_m, 4.0) && near(by("car").height_m, 1.6));
        // Nothing to measure: the defaults.
        assert_eq!(
            (by("gate").radius_m, by("gate").height_m),
            (DEFAULT_RADIUS_M, DEFAULT_HEIGHT_M)
        );
        // No answer, no prefabs; a bad answer is no list.
        assert!(prefabs(&world, &Value::Null).is_empty());
        assert!(prefabs(&world, &json!({"prefabs": "x"})).is_empty());
    }

    #[test]
    fn the_search_narrows_the_list_by_every_word_of_id_or_name_in_any_case() {
        let world = world();
        // The world has the soldier, the squad and the crate; the list names them otherwise.
        let listed = json!({"prefabs": [
            {"id": "soldier", "name": "Enemy soldier", "instances": []},
            {"id": "squad", "name": "Walker squad", "instances": []},
            {"id": "crate", "name": "Supply crate", "instances": []},
        ]});
        let list = prefabs(&world, &listed);
        let ids = |q: &str| -> Vec<&str> {
            filter(&list, q)
                .into_iter()
                .map(|p| p.id.as_str())
                .collect()
        };
        assert_eq!(ids(""), ["soldier", "squad", "crate"]);
        assert_eq!(ids("   "), ["soldier", "squad", "crate"]);
        assert_eq!(ids("CR"), ["crate"]);
        assert_eq!(
            ids("SO"),
            ["soldier"],
            "an id's and a name's letters both count"
        );
        assert_eq!(ids("squad"), ["squad"]);
        assert_eq!(
            ids("ER"),
            ["soldier", "squad"],
            "in either field, in the list's order"
        );
        assert_eq!(ids("supply CRATE"), ["crate"], "every word, in any field");
        assert_eq!(ids("crate supply"), ["crate"]);
        assert_eq!(
            ids("ER wa"),
            ["squad"],
            "the words may sit in different fields"
        );
        assert_eq!(ids("enemy walker"), Vec::<&str>::new());
        // An id the world no longer has is no line to place.
        assert!(
            prefabs(
                &world,
                &json!({"prefabs": [{"id": "gone", "name": "Gone"}]})
            )
            .is_empty()
        );
        // Typed characters join the search; control characters do not; it is capped.
        assert_eq!(typed("en", "emy"), "enemy");
        assert_eq!(typed("en", "m\u{1}y"), "enmy");
        assert_eq!(
            typed("", "\u{7f}"),
            "",
            "a control character is not a search's"
        );
        let long = "x".repeat(MAX_QUERY_CHARS);
        assert_eq!(typed(&long, "more"), long);
        assert_eq!(typed("ab", &long).chars().count(), MAX_QUERY_CHARS);
    }

    #[test]
    fn a_click_spawns_the_prefab_on_the_ground_point_turned_as_the_ghost_was() {
        assert_eq!(
            spawn_params("crate", DVec3::new(1.2345, 3.0, -4.0), 90.0),
            json!({"prefab": "crate", "at": [1.23, -4.0], "rotation_y_deg": 90.0, "if_fits": true})
        );
        assert_eq!(
            spawn_params("crate", DVec3::new(f64::NAN, 0.0, f64::INFINITY), f64::NAN),
            json!({"prefab": "crate", "at": [0.0, 0.0], "rotation_y_deg": 0.0, "if_fits": true})
        );
    }
}
