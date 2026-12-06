//! The geodata importer's rules and plan: what an OpenStreetMap element becomes in a world
//! whose terrain is a digital elevation model (DEM), and where (`docs/design/geodata.md`).
//! Pure: the files are read elsewhere ([`osm`] is the reader of an extract, `crate::geotiff`
//! the reader of a DEM); this turns what they hold into roads, buildings and water at world
//! positions, and the host writes those into the document with the engine's own components.
//!
//! The rules are a table in data ([`ImportRules`]): the width of a road by its `highway`
//! class, the height of a building from its `height` or `building:levels` tags or a default,
//! and the names of the three layers. What a building *is* in a game stays out: the importer
//! places a solid that stands on the ground and keeps the building's footprint, a prism over
//! its own outline with its courtyards as holes, nothing more ([`Decision`]). Where the
//! engine refuses that outline (it crosses itself, is too thin, or its holes do not fit) the
//! least rectangle around it is placed as a box.
//!
//! Every count of the plan is in file order and sorted by name, so two runs over the same
//! files give the same plan and the same answer ([`Plan`]).

pub mod geometry;
pub mod osm;
pub mod provenance;

use crate::geotiff::GeoFrame;
use gamecraft_math::yaw_of;
use gamecraft_world::limits::{
    MAX_NAME_CHARS, PRISM_HOLES_MAX, PRISM_POINTS_MAX, PRISM_POINTS_TOTAL_MAX,
};
use gamecraft_world::prism;
use geometry::{MAX_OUTLINE_POINTS, Point};
use osm::{MemberKind, OsmData, OsmRelation, OsmWay};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// The height of one storey, metres (`building:levels`).
pub const BUILDING_LEVEL_M: f64 = 3.0;
/// The height of a building that says none, metres.
pub const BUILDING_HEIGHT_DEFAULT_M: f64 = 7.0;
/// The lowest and highest building the importer makes, metres.
pub const BUILDING_HEIGHT_MIN_M: f64 = 1.0;
pub const BUILDING_HEIGHT_MAX_M: f64 = 1000.0;
/// The shortest side of a building's footprint, metres; a smaller one is skipped.
pub const BUILDING_SIDE_MIN_M: f64 = 0.5;
/// The width of a road of a class the table does not name, metres.
pub const ROAD_WIDTH_DEFAULT_M: f64 = 5.0;
/// The width of a road of the class `road` and of unclassified roads when the table names
/// neither (kept for clarity: the default table names both).
pub const ROAD_WIDTH_MINOR_M: f64 = 5.5;
/// The least distance between two road or shore points, metres (the engine's own minimum).
pub const POINT_GAP_MIN_M: f64 = 0.01;
/// The most warnings a plan holds; the rest are counted.
pub const MAX_WARNINGS: usize = 20;
/// The most shore samples a water's level is taken from.
pub const MAX_SHORE_SAMPLES: usize = 256;

/// The names of the layers the importer writes to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportLayers {
    pub roads: String,
    pub buildings: String,
    pub water: String,
}

/// The table of the importer, with defaults.
#[derive(Clone, Debug, PartialEq)]
pub struct ImportRules {
    /// The width of a road by its `highway` class, metres.
    pub road_widths_m: BTreeMap<String, f64>,
    pub default_road_width_m: f64,
    pub building_default_height_m: f64,
    pub building_level_height_m: f64,
    pub layers: ImportLayers,
}

impl Default for ImportRules {
    /// The default table: the widths a carriageway of each class typically has (one way is
    /// one carriageway; a motorway or trunk road is two ways), buildings of 7 m or 3 m a
    /// storey, the layers `roads`, `buildings` and `water`.
    fn default() -> ImportRules {
        let widths: &[(&str, f64)] = &[
            ("motorway", 13.5),
            ("trunk", 12.5),
            ("primary", 10.5),
            ("secondary", 9.5),
            ("tertiary", 8.5),
            ("unclassified", 5.5),
            ("residential", 6.5),
            ("living_street", 5.5),
            ("service", 3.5),
            ("pedestrian", 4.0),
            ("track", 3.0),
            ("footway", 1.5),
            ("path", 1.2),
            ("cycleway", 2.0),
            ("bridleway", 2.0),
            ("steps", 1.5),
            ("road", 5.5),
            ("motorway_link", 7.5),
            ("trunk_link", 7.5),
            ("primary_link", 6.5),
            ("secondary_link", 6.5),
            ("tertiary_link", 6.5),
            ("busway", 3.5),
            ("escape", 4.0),
            ("via_ferrata", 1.0),
        ];
        ImportRules {
            road_widths_m: widths.iter().map(|(k, v)| ((*k).to_string(), *v)).collect(),
            default_road_width_m: ROAD_WIDTH_DEFAULT_M,
            building_default_height_m: BUILDING_HEIGHT_DEFAULT_M,
            building_level_height_m: BUILDING_LEVEL_M,
            layers: ImportLayers {
                roads: "roads".into(),
                buildings: "buildings".into(),
                water: "water".into(),
            },
        }
    }
}

impl ImportRules {
    /// The width of a road of `class`, metres: the table's, else the default.
    pub fn road_width_m(&self, class: &str) -> f64 {
        self.road_widths_m
            .get(class)
            .copied()
            .unwrap_or(self.default_road_width_m)
    }
}

/// The `highway` values that are not roads a vehicle or a person walks along (areas,
/// stops, things planned or gone).
const HIGHWAY_NOT_A_ROAD: &[&str] = &[
    "no",
    "proposed",
    "construction",
    "demolished",
    "removed",
    "platform",
    "bus_stop",
    "elevator",
    "corridor",
    "bus_guideway",
    "rest_area",
    "services",
    "escape",
    "raceway",
    "bus_bay",
    "turning_circle",
    "turning_loop",
    "street_lamp",
    "traffic_signals",
    "stop",
    "crossing",
    "give_way",
    "milestone",
    "street_cabinet",
];

/// The keys that describe an element without saying what it is; a skipped element is counted
/// under its other keys, or under its first one of these when it has no other.
const SECONDARY_KEYS: &[&str] = &[
    "name",
    "ref",
    "source",
    "note",
    "description",
    "wikidata",
    "wikipedia",
    "url",
    "website",
    "email",
    "phone",
    "opening_hours",
    "fixme",
    "created_by",
    "check_date",
    "timestamp",
    "addr:housenumber",
    "addr:street",
    "addr:city",
    "addr:postcode",
    "alt_name",
    "official_name",
    "short_name",
    "old_name",
    "layer",
    "level",
    "indoor",
];

/// What an element with these tags becomes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decision {
    /// A `highway=*` way: a road of its class.
    Road { class: String },
    /// A `building=*` area.
    Building,
    /// `natural=water`, `waterway=riverbank` or `water=*`: an area of water.
    Water,
    /// Anything else, counted under a key.
    Skip(String),
}

/// An element's `name` tag as the name of its entity: at most `MAX_NAME_CHARS` characters,
/// empty without one.
pub fn entity_name(tags: &[(String, String)]) -> String {
    tag(tags, "name")
        .map(|name| name.chars().take(MAX_NAME_CHARS).collect())
        .unwrap_or_default()
}

/// The value of a tag.
fn tag<'a>(tags: &'a [(String, String)], key: &str) -> Option<&'a str> {
    tags.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

/// What an element with `tags` is: the first rule that matches wins, in this order: a
/// building, water, a road; else a skip under the key that best says what it is.
pub fn classify(tags: &[(String, String)]) -> Decision {
    if let Some(building) = tag(tags, "building")
        && building != "no"
    {
        return Decision::Building;
    }
    if tag(tags, "natural") == Some("water")
        || tag(tags, "waterway") == Some("riverbank")
        || tag(tags, "water").is_some_and(|w| w != "no")
    {
        return Decision::Water;
    }
    if let Some(highway) = tag(tags, "highway") {
        if tag(tags, "area") == Some("yes") || HIGHWAY_NOT_A_ROAD.contains(&highway) {
            return Decision::Skip("highway".into());
        }
        return Decision::Road {
            class: highway.to_string(),
        };
    }
    let keys: Vec<&str> = tags
        .iter()
        .map(|(k, _)| k.as_str())
        .filter(|k| !SECONDARY_KEYS.contains(k))
        .collect();
    let key = keys
        .iter()
        .min()
        .copied()
        .or_else(|| tags.iter().map(|(k, _)| k.as_str()).min())
        .unwrap_or("(no tags)");
    Decision::Skip(key.to_string())
}

/// A road the plan places: its centre line as offsets from its first point, where its entity
/// stands on the ground.
#[derive(Clone, Debug, PartialEq)]
pub struct PlannedRoad {
    /// The way's id.
    pub id: i64,
    /// Its entity's position `[x, y, z]`: the first point, on the ground.
    pub position: [f64; 3],
    /// The centre line, `[x, z]` offsets from the position, 2 to 4096 points.
    pub points: Vec<Point>,
    pub width_m: f64,
    /// The `highway` class.
    pub class: String,
    /// The way's `name` tag, at most 200 characters; empty without one.
    pub name: String,
}

/// A building the plan places: a prism over its own outline and holes when the engine takes
/// them, else a box: the least rectangle around them. Both stand on the lowest ground under
/// them.
#[derive(Clone, Debug, PartialEq)]
pub struct PlannedBuilding {
    /// The way's or relation's id.
    pub id: i64,
    /// The entity's position `[x, y, z]`: the mean of the outline's points (the rectangle's
    /// centre for a box), at the lowest ground under them.
    pub position: [f64; 3],
    /// Turn about +Y, degrees: 0 for a prism, whose outline is on the world axes; the box's
    /// for a box.
    pub rotation_y_deg: f64,
    /// How far the building reaches `[x, y, z]`: around its outline (the rectangle's length
    /// and width for a box), and its height.
    pub size_m: [f64; 3],
    /// The element's `name` tag, at most 200 characters; empty without one.
    pub name: String,
    /// The building's own outline, `[x, z]` offsets from the position on the world axes, and
    /// its holes: the prism the host places. `None` where the engine refused the outline: the
    /// box of `size_m` is placed then.
    pub outline: Option<Vec<Point>>,
    /// The holes of `outline`, each `[x, z]` offsets from the position; empty for a box.
    pub holes: Vec<Vec<Point>>,
}

/// Water the plan places: a flat surface over an outline.
#[derive(Clone, Debug, PartialEq)]
pub struct PlannedWater {
    /// The way's or relation's id.
    pub id: i64,
    /// The entity's position `[x, y, z]`: the outline's first point, at the surface's level.
    pub position: [f64; 3],
    /// The outline, `[x, z]` offsets from the position, 3 to 64 points.
    pub outline: Vec<Point>,
    /// The way's or relation's `name` tag, at most 200 characters; empty without one.
    pub name: String,
}

/// What the planner made of a file, and what it left.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    pub roads: Vec<PlannedRoad>,
    pub buildings: Vec<PlannedBuilding>,
    pub water: Vec<PlannedWater>,
    /// Skipped elements by key (`landuse`, `natural`, ...; `(no tags)` for a way without
    /// tags), sorted.
    pub skipped: BTreeMap<String, u64>,
    /// The other counts of the plan, sorted by name: see the importer's answer.
    pub counts: BTreeMap<String, u64>,
    /// What went wrong with single elements, at most [`MAX_WARNINGS`] of them, then counted.
    pub warnings: Vec<String>,
}

impl Plan {
    fn count(&mut self, what: &str) {
        *self.counts.entry(what.to_string()).or_insert(0) += 1;
    }

    fn count_more(&mut self, what: &str, by: usize) {
        if by > 0 {
            *self.counts.entry(what.to_string()).or_insert(0) += by as u64;
        }
    }

    fn skip(&mut self, key: &str) {
        *self.skipped.entry(key.to_string()).or_insert(0) += 1;
    }

    fn warn(&mut self, what: String) {
        if self.warnings.len() < MAX_WARNINGS {
            self.warnings.push(what);
        } else {
            self.count("more_warnings");
        }
    }
}

/// The ground under a world position `[x, z]`, metres; `None` where there is none.
pub type Ground<'a> = &'a dyn Fn(f64, f64) -> Option<f64>;

/// Parses a length in metres as OpenStreetMap writes it (`12`, `12.5`, `12 m`, `12.5m`,
/// `12 metres`): a finite number above 0, else `None`.
pub fn parse_metres(text: &str) -> Option<f64> {
    let text = text.trim();
    let lower = text.to_ascii_lowercase();
    let number = lower
        .strip_suffix("meters")
        .or_else(|| lower.strip_suffix("metres"))
        .or_else(|| lower.strip_suffix("meter"))
        .or_else(|| lower.strip_suffix("metre"))
        .or_else(|| lower.strip_suffix('m'))
        .unwrap_or(&lower);
    let v: f64 = number.trim().parse().ok()?;
    (v.is_finite() && v > 0.0).then_some(v)
}

/// The height of a building from its tags: `height` (metres) wins, then `building:levels`
/// times the level height, then the default; a tag that says nothing usable counts as
/// `default` and is named in a warning. The result lies within the importer's limits.
fn building_height(
    tags: &[(String, String)],
    rules: &ImportRules,
) -> (f64, &'static str, Option<String>) {
    let clamp = |h: f64| h.clamp(BUILDING_HEIGHT_MIN_M, BUILDING_HEIGHT_MAX_M);
    let mut problem = None;
    if let Some(text) = tag(tags, "height") {
        match parse_metres(text) {
            Some(h) => return (clamp(h), "height", None),
            None => problem = Some(format!("`height` is {text:?}, not a number of metres")),
        }
    }
    if let Some(text) = tag(tags, "building:levels") {
        match text.trim().parse::<f64>() {
            Ok(levels) if levels.is_finite() && levels > 0.0 => {
                return (
                    clamp(levels * rules.building_level_height_m),
                    "levels",
                    problem,
                );
            }
            _ if problem.is_none() => {
                problem = Some(format!("`building:levels` is {text:?}, not a number"));
            }
            _ => {}
        }
    }
    (rules.building_default_height_m, "default", problem)
}

/// The width of a road from its tags and class: the `width` tag when it is a number of
/// metres, else the table's.
fn road_width(way: &OsmWay, rules: &ImportRules, class: &str) -> f64 {
    way.tag("width")
        .and_then(parse_metres)
        .unwrap_or_else(|| rules.road_width_m(class))
}

/// The planner over one file and one frame.
struct Planner<'a> {
    frame: GeoFrame,
    extent: [f64; 4],
    nodes: &'a [[f64; 2]],
    ways: &'a [OsmWay],
    rules: &'a ImportRules,
    ground: Ground<'a>,
    plan: Plan,
    /// The world positions of the file's nodes, projected as they are first needed.
    projected: Vec<Option<Point>>,
}

/// The rings of a multipolygon: its outer rings and the holes inside them.
struct Rings {
    outers: Vec<Ring>,
    inners: Vec<Ring>,
}

/// Why a building's outline is no prism ([`Planner::prism_form`]): the key its count is named
/// by, `buildings_as_boxes_<key>`, and the sentence said of the building.
struct Refused {
    key: &'static str,
    text: String,
}

/// A building as a prism: its outline and its holes, on the world axes.
struct Form {
    outline: Vec<Point>,
    holes: Vec<Vec<Point>>,
}

/// A closed ring without its closing point (a ring that does not close is taken as it is).
fn open_ring(points: &[Point]) -> Vec<Point> {
    match (points.first(), points.last()) {
        (Some(&first), Some(&last)) if points.len() > 1 && first == last => {
            points.get(..points.len() - 1).unwrap_or(&[]).to_vec()
        }
        _ => points.to_vec(),
    }
}

/// A closed ring as the file's node indices, first and last the same.
type Ring = Vec<u32>;

/// What joining ways into rings gave.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Joined {
    /// The closed rings, each with at least four node references.
    pub rings: Vec<Ring>,
    /// The ways that belong to a ring that never closed.
    pub open_ways: usize,
}

impl<'a> Planner<'a> {
    /// The world position of a node of the file: projected into the frame's zone the first
    /// time it is asked for. `None` for a node the projection refuses (too far from the
    /// central meridian), which the caller counts.
    fn world_of(&mut self, node: u32) -> Option<Point> {
        if let Some(Some(p)) = self.projected.get(node as usize) {
            return Some(*p);
        }
        let [lon, lat] = *self.nodes.get(node as usize)?;
        let p = match self.frame.lon_lat_to_world(lon, lat) {
            Ok(p) if p[0].is_finite() && p[1].is_finite() => Some(p),
            _ => None,
        };
        if let Some(slot) = self.projected.get_mut(node as usize) {
            *slot = p;
        }
        p
    }

    /// The world positions of a list of node references; `None` when one of them is not
    /// projected.
    fn positions(&mut self, nodes: &[u32]) -> Option<Vec<Point>> {
        let mut out = Vec::with_capacity(nodes.len());
        for &n in nodes {
            out.push(self.world_of(n)?);
        }
        Some(out)
    }

    /// The ground under a world position held inside the frame's samples (a corner or a
    /// shore node a little past the edge takes the ground of the edge): `None` only where the
    /// terrain gives none there (a hole in the raster).
    fn ground_at(&self, x: f64, z: f64) -> Option<f64> {
        let [x0, x1, z0, z1] = self.extent;
        let (x, z) = (x.clamp(x0, x1), z.clamp(z0, z1));
        (self.ground)(x, z).filter(|h| h.is_finite())
    }

    /// Whether a world position lies over the frame.
    fn inside(&self, p: &Point) -> bool {
        let [x0, x1, z0, z1] = self.extent;
        p[0] >= x0 && p[0] <= x1 && p[1] >= z0 && p[1] <= z1
    }

    fn run(&mut self, osm: &OsmData) {
        // The ways the relations took: by index, so they are not imported again on their own.
        let mut in_relations: BTreeSet<u32> = BTreeSet::new();
        for relation in &osm.relations {
            if relation.members.is_empty() {
                // The reader dropped it: a member the file does not hold.
                self.plan.count("relations_unusable");
                continue;
            }
            if relation.tag("type") != Some("multipolygon") {
                self.plan.count("relations_not_multipolygon");
                match classify(&relation.tags) {
                    Decision::Skip(key) => self.plan.skip(&key),
                    _ => self.plan.skip("type"),
                }
                continue;
            }
            match classify(&relation.tags) {
                Decision::Building => {
                    if let Some(rings) = self.assemble(relation, &mut in_relations) {
                        for i in 0..rings.outers.len() {
                            let outer = rings.outers.get(i).cloned().unwrap_or_default();
                            self.building(relation.id, &outer, &rings.inners, &relation.tags);
                        }
                        self.plan.count("relations_buildings");
                    }
                }
                Decision::Water => {
                    if let Some(rings) = self.assemble(relation, &mut in_relations) {
                        self.holes_dropped(&rings, "water");
                        for i in 0..rings.outers.len() {
                            let outer = rings.outers.get(i).cloned().unwrap_or_default();
                            self.water(relation.id, &outer, &relation.tags);
                        }
                        self.plan.count("relations_water");
                    }
                }
                Decision::Skip(key) => {
                    self.plan.skip(&key);
                    self.plan.count("relations_skipped");
                }
                Decision::Road { .. } => {
                    // A relation with a highway tag is a route, not an area.
                    self.plan.skip("highway");
                    self.plan.count("relations_skipped");
                }
            }
        }
        for (index, way) in osm.ways.iter().enumerate() {
            if way.nodes.is_empty() {
                // The reader dropped it: a missing node or fewer than two.
                self.plan.count("ways_unusable");
                continue;
            }
            if in_relations.contains(&(index as u32)) {
                self.plan.count("ways_in_relations");
                continue;
            }
            match classify(&way.tags) {
                Decision::Road { class } => self.road(way, &class),
                Decision::Building if way.is_closed() => {
                    let ring: Ring = way.nodes.clone();
                    self.building(way.id, &ring, &[], &way.tags);
                }
                Decision::Water if way.is_closed() => {
                    let ring: Ring = way.nodes.clone();
                    self.water(way.id, &ring, &way.tags);
                }
                Decision::Building | Decision::Water => {
                    // An area tag on an open way: a line, not an area.
                    self.plan.count("open_ways");
                    let key = if matches!(classify(&way.tags), Decision::Building) {
                        "building"
                    } else {
                        "natural"
                    };
                    self.plan.skip(key);
                }
                Decision::Skip(key) => self.plan.skip(&key),
            }
        }
    }

    /// Counts the holes of a multipolygon the importer cannot keep: an area of water is one
    /// outline. (A building keeps its holes: they are the holes of its prism.)
    fn holes_dropped(&mut self, rings: &Rings, what: &str) {
        if !rings.inners.is_empty() {
            let key = format!("{what}_holes_dropped");
            let count = rings.inners.len() as u64;
            *self.plan.counts.entry(key).or_insert(0) += count;
        }
    }

    /// Joins the ways of a multipolygon relation into rings: the outer ones and the inner
    /// ones. The ways that are members are marked so they are not imported again on their
    /// own. `None`, with a warning, when the relation cannot be used.
    fn assemble(
        &mut self,
        relation: &OsmRelation,
        in_relations: &mut BTreeSet<u32>,
    ) -> Option<Rings> {
        let mut outers: Vec<Vec<u32>> = Vec::new();
        let mut inners: Vec<Vec<u32>> = Vec::new();
        for m in &relation.members {
            if m.kind != MemberKind::Way {
                continue;
            }
            let Some(index) = m.index else {
                continue;
            };
            in_relations.insert(index);
            let Some(way) = self.ways.get(index as usize) else {
                continue;
            };
            let target = if m.role == "inner" {
                &mut inners
            } else {
                &mut outers
            };
            target.push(way.nodes.clone());
        }
        let outer = join_rings(&outers);
        let inner = join_rings(&inners);
        if outer.rings.is_empty() {
            self.plan.warn(format!(
                "relation {} has no closed outer ring ({} ways left open); skipped",
                relation.id, outer.open_ways
            ));
            self.plan.count("relations_unusable");
            return None;
        }
        if outer.open_ways > 0 || inner.open_ways > 0 {
            self.plan.warn(format!(
                "relation {}: {} of its ways do not close into rings and are left out",
                relation.id,
                outer.open_ways + inner.open_ways
            ));
        }
        let mut usable = |rings: Vec<Ring>| -> Vec<Ring> {
            rings
                .into_iter()
                .filter(|ring| {
                    ring.len() >= 4
                        && self
                            .positions(ring)
                            .is_some_and(|pts| geometry::is_finite(&pts))
                })
                .collect()
        };
        Some(Rings {
            outers: usable(outer.rings),
            inners: usable(inner.rings),
        })
    }

    /// A building from a closed ring and the inner rings of its multipolygon: a prism over
    /// its own outline and holes when the engine takes them ([`PlannedBuilding::outline`]),
    /// else the least rectangle around the ring as a box. Both stand on the lowest ground
    /// under them.
    fn building(&mut self, id: i64, ring: &[u32], inners: &[Ring], tags: &[(String, String)]) {
        let Some(points) = self.positions(ring) else {
            self.plan.count("nodes_unprojected");
            return;
        };
        let Some(centre) = geometry::centroid(&points) else {
            self.plan.count("buildings_degenerate");
            return;
        };
        if !self.inside(&centre) {
            self.plan.count("buildings_outside_frame");
            return;
        }
        let hull = geometry::hull(&points);
        let Some(rect) = geometry::min_area_rect(&hull) else {
            self.plan.count("buildings_degenerate");
            return;
        };
        if rect.length_m < BUILDING_SIDE_MIN_M || rect.width_m < BUILDING_SIDE_MIN_M {
            self.plan.count("buildings_too_small");
            return;
        }
        let (height_m, source, problem) = building_height(tags, self.rules);
        self.plan.count(&format!("building_height_{source}"));
        if let Some(problem) = problem {
            self.plan.warn(format!(
                "building {id}: {problem}; the default height is used"
            ));
        }
        match self.prism_form(&points, inners) {
            Ok(Form { outline, holes }) => {
                let Some(about) = geometry::centroid(&outline) else {
                    self.plan.count("buildings_degenerate");
                    return;
                };
                // A point over a hole in the raster has no ground: the others decide.
                let ground = outline
                    .iter()
                    .chain(holes.iter().flatten())
                    .filter_map(|p| self.ground_at(p[0], p[1]));
                let Some(ground_y) = ground.reduce(f64::min) else {
                    self.plan.count("buildings_without_ground");
                    return;
                };
                let first = outline.first().copied().unwrap_or([0.0; 2]);
                let (mut lo, mut hi) = (first, first);
                for p in &outline {
                    lo = [lo[0].min(p[0]), lo[1].min(p[1])];
                    hi = [hi[0].max(p[0]), hi[1].max(p[1])];
                }
                self.plan.count("buildings_as_prisms");
                self.plan.buildings.push(PlannedBuilding {
                    id,
                    position: [about[0], ground_y, about[1]],
                    rotation_y_deg: 0.0,
                    size_m: [hi[0] - lo[0], height_m, hi[1] - lo[1]],
                    name: entity_name(tags),
                    outline: Some(
                        outline
                            .iter()
                            .map(|p| [p[0] - about[0], p[1] - about[1]])
                            .collect(),
                    ),
                    holes: holes
                        .iter()
                        .map(|hole| {
                            hole.iter()
                                .map(|p| [p[0] - about[0], p[1] - about[1]])
                                .collect()
                        })
                        .collect(),
                });
                return;
            }
            Err(refused) => {
                // Said for the building, and counted by reason.
                self.plan
                    .count(&format!("buildings_as_boxes_{}", refused.key));
                self.plan.warn(format!(
                    "building {id}: its outline is no prism ({}); the least rectangle around \
                     it is placed as a box",
                    refused.text
                ));
            }
        }
        // A corner over a hole in the raster has no ground: the others decide.
        let Some(ground_y) = rect
            .corners()
            .iter()
            .filter_map(|c| self.ground_at(c[0], c[1]))
            .reduce(f64::min)
        else {
            self.plan.count("buildings_without_ground");
            return;
        };
        self.plan.count("buildings_as_boxes");
        // The box's x runs along the rectangle's axis: the yaw whose local +X is `axis`.
        let yaw = yaw_of(rect.axis[1], -rect.axis[0]).unwrap_or(0.0);
        self.plan.buildings.push(PlannedBuilding {
            id,
            position: [rect.centre[0], ground_y, rect.centre[1]],
            rotation_y_deg: yaw,
            size_m: [rect.length_m, height_m, rect.width_m],
            name: entity_name(tags),
            outline: None,
            holes: Vec::new(),
        });
    }

    /// The building's own shape on the world axes: its outline thinned to what the engine
    /// takes (at most [`PRISM_POINTS_MAX`] points, none two closer than [`POINT_GAP_MIN_M`])
    /// with the holes of its multipolygon (the [`PRISM_HOLES_MAX`] largest, each thinned the
    /// same way), as long as the engine's check takes them ([`prism::check`]). A hole the
    /// check refuses is left out and counted; an outline it refuses is no prism: [`Err`] says
    /// why, and the caller places the box around it.
    fn prism_form(&mut self, points: &[Point], inners: &[Ring]) -> Result<Form, Refused> {
        let open = open_ring(points);
        let mut holes: Vec<Vec<Point>> = Vec::new();
        for inner in inners {
            let Some(points) = self.positions(inner) else {
                self.plan.count("nodes_unprojected");
                continue;
            };
            let hole = geometry::thin_gaps(
                &geometry::thin_ring(&open_ring(&points), MAX_OUTLINE_POINTS),
                POINT_GAP_MIN_M,
                true,
            );
            if hole.len() >= 3 {
                holes.push(hole);
            }
        }
        // The largest holes first, as many as a prism holds.
        holes.sort_by(|a, b| {
            let area = |ring: &[Point]| geometry::area(ring).unwrap_or(0.0);
            area(b).total_cmp(&area(a))
        });
        let kept = holes.len().min(PRISM_HOLES_MAX);
        self.plan
            .count_more("building_holes_dropped", holes.len() - kept);
        holes.truncate(kept);
        let budget = PRISM_POINTS_TOTAL_MAX.saturating_sub(holes.iter().map(Vec::len).sum());
        let outline = geometry::thin_gaps(
            &geometry::thin_ring(&open, budget.min(PRISM_POINTS_MAX)),
            POINT_GAP_MIN_M,
            true,
        );
        if outline.len() < 3 {
            return Err(Refused {
                key: "points",
                text: format!(
                    "{}, fewer than 3 points are left once the ring is thinned",
                    outline.len()
                ),
            });
        }
        loop {
            match prism::check(&outline, &holes) {
                Ok(()) => return Ok(Form { outline, holes }),
                Err(fault) if (fault.holes || fault.ring.is_some()) && !holes.is_empty() => {
                    // A hole: the first the check names goes (the list's fault is one hole
                    // too many as well).
                    let at = fault.ring.unwrap_or(0).min(holes.len().saturating_sub(1));
                    self.plan.count_more("building_holes_dropped", 1);
                    holes.remove(at);
                }
                Err(fault) => {
                    return Err(Refused {
                        key: fault.reason.key(),
                        text: format!("{} is {}; {}", fault.field(), fault.value, fault.expected),
                    });
                }
            }
        }
    }

    /// Water from a closed ring: the outline thinned to 64 points, the surface at the median
    /// height of its shore.
    fn water(&mut self, id: i64, ring: &[u32], tags: &[(String, String)]) {
        let Some(points) = self.positions(ring) else {
            self.plan.count("nodes_unprojected");
            return;
        };
        let Some(centre) = geometry::centroid(&points) else {
            self.plan.count("water_degenerate");
            return;
        };
        if !self.inside(&centre) {
            self.plan.count("water_outside_frame");
            return;
        }
        // The ring closes: the thinning works on the open line.
        let Some(open) = points.get(..points.len().saturating_sub(1)) else {
            self.plan.count("water_degenerate");
            return;
        };
        let outline = geometry::thin_ring(open, MAX_OUTLINE_POINTS);
        let outline = geometry::thin_gaps(&outline, POINT_GAP_MIN_M, true);
        if outline.len() < 3 {
            self.plan.count("water_too_small");
            return;
        }
        // The surface: the median of the ground under the shore, sampled evenly; a sample
        // over a hole in the raster has none and is left out.
        let stride = (open.len() / MAX_SHORE_SAMPLES).max(1);
        let mut shore: Vec<f64> = open
            .iter()
            .step_by(stride)
            .filter_map(|p| self.ground_at(p[0], p[1]))
            .collect();
        if shore.len() < 3 {
            self.plan.count("water_without_ground");
            return;
        }
        shore.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let middle = shore.len() / 2;
        let level = match (shore.get(middle), shore.get(middle.wrapping_sub(1))) {
            (Some(&hi), Some(&lo)) if shore.len().is_multiple_of(2) => (lo + hi) / 2.0,
            (Some(&odd), _) => odd,
            _ => 0.0,
        };
        let Some(&first) = outline.first() else {
            self.plan.count("water_degenerate");
            return;
        };
        self.plan.water.push(PlannedWater {
            id,
            position: [first[0], level, first[1]],
            outline: outline
                .iter()
                .map(|p| [p[0] - first[0], p[1] - first[1]])
                .collect(),
            name: entity_name(tags),
        });
    }

    /// A road from a way: its centre line projected, clipped to the frame and split where it
    /// is longer than one road may be; the pieces keep the way's id.
    fn road(&mut self, way: &OsmWay, class: &str) {
        let Some(line) = self.positions(&way.nodes) else {
            self.plan.count("nodes_unprojected");
            return;
        };
        let line = geometry::thin_gaps(&line, POINT_GAP_MIN_M, false);
        let pieces = geometry::clip_line(&line, self.extent);
        if pieces.is_empty() {
            self.plan.count("roads_outside_frame");
            return;
        }
        let width_m = road_width(way, self.rules, class);
        for piece in pieces {
            for (n, part) in piece
                .chunks(gamecraft_world::limits::ROAD_POINTS_MAX)
                .enumerate()
            {
                if part.len() < 2 {
                    continue;
                }
                let Some(&first) = part.first() else {
                    continue;
                };
                self.plan.roads.push(PlannedRoad {
                    id: way.id,
                    position: [
                        first[0],
                        self.ground_at(first[0], first[1]).unwrap_or(0.0),
                        first[1],
                    ],
                    points: part
                        .iter()
                        .map(|p| [p[0] - first[0], p[1] - first[1]])
                        .collect(),
                    width_m,
                    class: class.to_string(),
                    name: entity_name(&way.tags),
                });
                if n > 0 {
                    self.plan.count("roads_split");
                }
            }
        }
    }
}

/// Joins ways into closed rings: a ring starts with a way and grows at its end with the
/// first unused way that shares that end node (reversed when needed), or at its start when
/// none does, until it closes or nothing fits. A way that fits no closing ring is counted in
/// [`Joined::open_ways`]. The order is the list's, so the result is stable.
pub fn join_rings(segments: &[Vec<u32>]) -> Joined {
    let mut used = vec![false; segments.len()];
    let mut joined = Joined::default();
    for start in 0..segments.len() {
        if used.get(start).copied().unwrap_or(true) {
            continue;
        }
        let Some(first) = segments.get(start).filter(|s| s.len() >= 2) else {
            if let Some(u) = used.get_mut(start) {
                *u = true;
            }
            continue;
        };
        let mut ring = first.clone();
        let mut members = 1usize;
        if let Some(u) = used.get_mut(start) {
            *u = true;
        }
        let mut steps = 0usize;
        while ring.first() != ring.last() && steps <= MAX_RING_WAYS {
            steps += 1;
            let (Some(&tail), Some(&head)) = (ring.last(), ring.first()) else {
                break;
            };
            let mut attached = false;
            for (i, seg) in segments.iter().enumerate() {
                if used.get(i).copied().unwrap_or(true) || seg.len() < 2 {
                    continue;
                }
                let (Some(&s_first), Some(&s_last)) = (seg.first(), seg.last()) else {
                    continue;
                };
                if s_first == tail {
                    ring.extend_from_slice(seg.get(1..).unwrap_or(&[]));
                } else if s_last == tail {
                    ring.extend(seg.get(..seg.len() - 1).unwrap_or(&[]).iter().rev());
                } else if s_last == head {
                    let mut grown = seg.get(..seg.len() - 1).unwrap_or(&[]).to_vec();
                    grown.extend_from_slice(&ring);
                    ring = grown;
                } else if s_first == head {
                    let mut grown: Vec<u32> =
                        seg.get(1..).unwrap_or(&[]).iter().rev().copied().collect();
                    grown.extend_from_slice(&ring);
                    ring = grown;
                } else {
                    continue;
                }
                if let Some(u) = used.get_mut(i) {
                    *u = true;
                }
                members += 1;
                attached = true;
                break;
            }
            if !attached {
                break;
            }
        }
        if ring.first() == ring.last() && ring.len() >= 4 {
            joined.rings.push(ring);
        } else {
            joined.open_ways += members;
        }
    }
    joined
}

/// The most ways a multipolygon may join into one ring.
const MAX_RING_WAYS: usize = 4096;

/// Makes the plan of `osm` over the terrain of `frame`, with the table `rules`; `ground` is
/// the terrain's height at a world position (`None` where there is none: the importer then
/// stands things at 0 m). See the module for what becomes what.
pub fn plan(osm: &OsmData, frame: &GeoFrame, rules: &ImportRules, ground: Ground<'_>) -> Plan {
    let mut planner = Planner {
        extent: frame.extent(),
        frame: *frame,
        nodes: &osm.nodes,
        ways: &osm.ways,
        rules,
        ground,
        plan: Plan::default(),
        projected: vec![None; osm.nodes.len()],
    };
    planner.run(osm);
    planner.plan
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geotiff::GeoFrame;
    use gamecraft_math::utm::WGS84;

    /// A frame around a point of Belgium: 9 samples of 10 m, so 80 m across, centred on the
    /// origin, which lies at the UTM position of 3 degrees east, 51 degrees north.
    fn frame() -> GeoFrame {
        let zone = gamecraft_math::utm::UtmZone::new(31, false).unwrap();
        let (e, n) = WGS84.forward(zone, 3.0, 51.0).unwrap();
        GeoFrame {
            zone,
            origin: [e, n],
            first: [e - 40.0, n + 40.0],
            spacing_m: 10.0,
            cols: 9,
            rows: 9,
        }
    }

    /// A file of features around the origin: at 51 degrees north a 0.0001 of a degree of
    /// latitude is 11 m and of longitude 7 m. A road 28 m east along the origin's latitude, a
    /// building of 10 m by 10 m south of it, a lake north-east, a road far outside, an open
    /// way tagged as a building, an area, a way with `width`.
    fn file() -> OsmData {
        let text = "<osm>\
            <node id=\"1\" lat=\"51.0\" lon=\"3.0\"/>\
            <node id=\"2\" lat=\"51.0\" lon=\"3.0002\"/>\
            <node id=\"3\" lat=\"51.0\" lon=\"3.0004\"/>\
            <way id=\"100\"><nd ref=\"1\"/><nd ref=\"2\"/><nd ref=\"3\"/><tag k=\"highway\" v=\"secondary\"/>\
              <tag k=\"name\" v=\"Station Road\"/></way>\
            <node id=\"10\" lat=\"50.99991\" lon=\"3.0001\"/>\
            <node id=\"11\" lat=\"50.99991\" lon=\"3.000243\"/>\
            <node id=\"12\" lat=\"51.0\" lon=\"3.000243\"/>\
            <node id=\"13\" lat=\"51.0\" lon=\"3.0001\"/>\
            <way id=\"101\"><nd ref=\"10\"/><nd ref=\"11\"/><nd ref=\"12\"/><nd ref=\"13\"/><nd ref=\"10\"/>\
              <tag k=\"building\" v=\"yes\"/><tag k=\"building:levels\" v=\"2.5\"/></way>\
            <node id=\"20\" lat=\"51.000135\" lon=\"3.000286\"/>\
            <node id=\"21\" lat=\"51.000135\" lon=\"3.000429\"/>\
            <node id=\"22\" lat=\"51.000045\" lon=\"3.000429\"/>\
            <node id=\"23\" lat=\"51.000045\" lon=\"3.000286\"/>\
            <way id=\"102\"><nd ref=\"20\"/><nd ref=\"21\"/><nd ref=\"22\"/><nd ref=\"23\"/><nd ref=\"20\"/><tag k=\"natural\" v=\"water\"/>\
              <tag k=\"name\" v=\"Mill Pond\"/></way>\
            <node id=\"30\" lat=\"52.0\" lon=\"3.0\"/>\
            <node id=\"31\" lat=\"52.0\" lon=\"3.001\"/>\
            <way id=\"103\"><nd ref=\"30\"/><nd ref=\"31\"/><tag k=\"highway\" v=\"residential\"/></way>\
            <way id=\"104\"><nd ref=\"20\"/><nd ref=\"21\"/><tag k=\"building\" v=\"house\"/></way>\
            <way id=\"105\"><nd ref=\"1\"/><nd ref=\"2\"/><tag k=\"landuse\" v=\"grass\"/><tag k=\"name\" v=\"Park\"/></way>\
            <way id=\"106\"><nd ref=\"1\"/><nd ref=\"2\"/><tag k=\"highway\" v=\"pedestrian\"/><tag k=\"area\" v=\"yes\"/></way>\
            <way id=\"107\"><nd ref=\"2\"/><nd ref=\"3\"/><tag k=\"highway\" v=\"service\"/><tag k=\"width\" v=\"4 m\"/></way>\
        </osm>";
        osm::read_osm(text.as_bytes(), "test.osm", &osm::OsmLimits::default()).unwrap()
    }

    #[test]
    fn tags_decide_what_an_element_becomes() {
        let t = |tags: &[(&str, &str)]| {
            tags.iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            classify(&t(&[("highway", "residential"), ("name", "x")])),
            Decision::Road {
                class: "residential".into()
            }
        );
        assert_eq!(classify(&t(&[("building", "yes")])), Decision::Building);
        assert_eq!(
            classify(&t(&[("building", "no"), ("amenity", "school")])),
            Decision::Skip("amenity".into())
        );
        assert_eq!(classify(&t(&[("natural", "water")])), Decision::Water);
        assert_eq!(classify(&t(&[("waterway", "riverbank")])), Decision::Water);
        assert_eq!(classify(&t(&[("water", "pond")])), Decision::Water);
        assert_eq!(
            classify(&t(&[("highway", "bus_stop")])),
            Decision::Skip("highway".into())
        );
        assert_eq!(
            classify(&t(&[("highway", "footway"), ("area", "yes")])),
            Decision::Skip("highway".into())
        );
        assert_eq!(
            classify(&t(&[
                ("landuse", "grass"),
                ("name", "Park"),
                ("leisure", "park")
            ])),
            Decision::Skip("landuse".into())
        );
        assert_eq!(
            classify(&t(&[("name", "only a name")])),
            Decision::Skip("name".into())
        );
        assert_eq!(classify(&t(&[])), Decision::Skip("(no tags)".into()));
    }

    #[test]
    fn lengths_are_read_as_osm_writes_them() {
        assert_eq!(parse_metres("12"), Some(12.0));
        assert_eq!(parse_metres("12.5 m"), Some(12.5));
        assert_eq!(parse_metres(" 3.0 metres "), Some(3.0));
        assert_eq!(parse_metres("0"), None);
        assert_eq!(parse_metres("high"), None);
        assert_eq!(parse_metres("-4"), None);
        assert_eq!(parse_metres("nan"), None);
        let rules = ImportRules::default();
        assert_eq!(rules.road_width_m("motorway"), 13.5);
        assert_eq!(rules.road_width_m("service"), 3.5);
        assert_eq!(
            rules.road_width_m("no_such_class"),
            rules.default_road_width_m
        );
    }

    #[test]
    fn the_plan_puts_a_road_a_prism_and_water_where_the_file_has_them() {
        let frame = frame();
        let flat = |_: f64, _: f64| Some(5.0);
        let data = file();
        let plan = plan(&data, &frame, &ImportRules::default(), &flat);
        // Ways 100 and 107 are roads; 103 lies far outside the frame; 106 is an area.
        assert_eq!(plan.roads.len(), 2, "{:?}", plan.counts);
        let road = &plan.roads[0];
        assert_eq!(road.id, 100);
        assert_eq!(road.class, "secondary");
        assert_eq!(road.width_m, 9.5);
        assert_eq!(road.points.len(), 3);
        // The first point is the origin itself, on the flat ground.
        assert!(
            (road.position[0]).abs() < 1e-6 && (road.position[2]).abs() < 1e-6,
            "{:?}",
            road.position
        );
        assert_eq!(road.position[1], 5.0);
        assert!(
            road.points[1][0] > 13.0 && road.points[1][0] < 15.0,
            "{:?}",
            road.points
        );
        assert_eq!(plan.roads[1].width_m, 4.0, "the `width` tag wins");
        assert_eq!(plan.roads[0].name, "Station Road");
        assert_eq!(plan.buildings[0].name, "", "no `name` tag");
        assert_eq!(plan.counts.get("roads_outside_frame"), Some(&1));
        // One building: 2.5 levels of 3 m, a prism over its own outline (a way of four
        // nodes: four points), which reaches about 10 m by 10 m.
        assert_eq!(
            plan.buildings.len(),
            1,
            "{:?} {:?}",
            plan.counts,
            plan.warnings
        );
        let building = &plan.buildings[0];
        assert_eq!(building.id, 101);
        assert_eq!(building.size_m[1], 7.5);
        assert!(
            (building.size_m[0] - 10.0).abs() < 1.0 && (building.size_m[2] - 10.0).abs() < 1.0,
            "{:?}",
            building.size_m
        );
        assert_eq!(building.position[1], 5.0);
        assert_eq!(building.rotation_y_deg, 0.0, "a prism is on the world axes");
        let outline = building.outline.as_ref().expect("the building is a prism");
        assert_eq!(outline.len(), 4, "{outline:?}");
        assert!(building.holes.is_empty());
        // The outline is where the way's nodes are, about the entity's position.
        let reach = |ring: &[[f64; 2]]| {
            ring.iter().fold(
                [[f64::INFINITY; 2], [f64::NEG_INFINITY; 2]],
                |[mut lo, mut hi], p| {
                    lo = [lo[0].min(p[0]), lo[1].min(p[1])];
                    hi = [hi[0].max(p[0]), hi[1].max(p[1])];
                    [lo, hi]
                },
            )
        };
        let [lo, hi] = reach(outline);
        assert!(
            (hi[0] - lo[0] - 10.0).abs() < 1.0 && (hi[1] - lo[1] - 10.0).abs() < 1.0,
            "{outline:?}"
        );
        assert_eq!(plan.counts.get("buildings_as_prisms"), Some(&1));
        assert_eq!(plan.counts.get("buildings_as_boxes"), None);
        assert_eq!(plan.counts.get("building_height_levels"), Some(&1));
        assert_eq!(plan.counts.get("open_ways"), Some(&1));
        // The lake: at the flat ground's level, with few enough points.
        assert_eq!(plan.water.len(), 1);
        let lake = &plan.water[0];
        assert_eq!(lake.name, "Mill Pond");
        assert_eq!(lake.id, 102);
        assert_eq!(lake.position[1], 5.0);
        assert!((3..=MAX_OUTLINE_POINTS).contains(&lake.outline.len()));
        // What was skipped, by key.
        assert_eq!(plan.skipped.get("landuse"), Some(&1));
        assert_eq!(plan.skipped.get("highway"), Some(&1));
        assert_eq!(plan.skipped.get("building"), Some(&1));
        assert_eq!(plan.warnings, Vec::<String>::new());
        // The same file gives the same plan again.
        let again = super::plan(&data, &frame, &ImportRules::default(), &flat);
        assert_eq!(plan, again);
    }

    #[test]
    fn a_multipolygon_is_one_prism_with_its_inner_ring_as_a_hole() {
        let frame = frame();
        let flat = |_: f64, _: f64| Some(2.0);
        let text = "<osm>\
            <node id=\"1\" lat=\"50.99988\" lon=\"3.0000\"/><node id=\"2\" lat=\"50.99988\" lon=\"3.0003\"/>\
            <node id=\"3\" lat=\"51.0000\" lon=\"3.0003\"/><node id=\"4\" lat=\"51.0000\" lon=\"3.0000\"/>\
            <node id=\"10\" lat=\"50.99994\" lon=\"3.0001\"/><node id=\"11\" lat=\"50.99994\" lon=\"3.0002\"/>\
            <node id=\"12\" lat=\"50.99997\" lon=\"3.0002\"/><node id=\"13\" lat=\"50.99997\" lon=\"3.0001\"/>\
            <way id=\"110\"><nd ref=\"1\"/><nd ref=\"2\"/></way>\
            <way id=\"111\"><nd ref=\"2\"/><nd ref=\"3\"/><nd ref=\"4\"/><nd ref=\"1\"/></way>\
            <way id=\"112\"><nd ref=\"10\"/><nd ref=\"11\"/><nd ref=\"12\"/><nd ref=\"13\"/><nd ref=\"10\"/></way>\
            <relation id=\"200\"><member type=\"way\" ref=\"110\" role=\"outer\"/><member type=\"way\" ref=\"111\" role=\"outer\"/>\
              <member type=\"way\" ref=\"112\" role=\"inner\"/><tag k=\"type\" v=\"multipolygon\"/><tag k=\"building\" v=\"yes\"/><tag k=\"height\" v=\"20\"/></relation>\
        </osm>";
        let data = osm::read_osm(text.as_bytes(), "test.osm", &osm::OsmLimits::default()).unwrap();
        let plan = plan(&data, &frame, &ImportRules::default(), &flat);
        assert_eq!(
            plan.buildings.len(),
            1,
            "{:?} {:?}",
            plan.counts,
            plan.warnings
        );
        assert_eq!(plan.buildings[0].id, 200);
        assert_eq!(plan.buildings[0].size_m[1], 20.0);
        let (long, short) = (
            plan.buildings[0].size_m[0].max(plan.buildings[0].size_m[2]),
            plan.buildings[0].size_m[0].min(plan.buildings[0].size_m[2]),
        );
        // The outer ring is about 21 m (east) by 13 m (north) on the ground.
        assert!(
            (long - 21.0).abs() < 1.5 && (short - 13.3).abs() < 1.5,
            "{:?}",
            plan.buildings[0].size_m
        );
        // The inner ring is the prism's hole: nothing is dropped.
        assert_eq!(plan.buildings[0].outline.as_ref().map(Vec::len), Some(4));
        assert_eq!(plan.buildings[0].holes.len(), 1, "the courtyard is kept");
        assert_eq!(plan.buildings[0].holes[0].len(), 4);
        assert_eq!(plan.counts.get("building_holes_dropped"), None);
        assert_eq!(plan.counts.get("buildings_as_prisms"), Some(&1));
        assert_eq!(plan.counts.get("ways_in_relations"), Some(&3));
        assert_eq!(plan.counts.get("relations_buildings"), Some(&1));
        // The hole lies inside the outline and takes about its own place: 7 m by 3 m.
        let building = &plan.buildings[0];
        let inside = |p: &[f64; 2], ring: &[[f64; 2]]| {
            let mut cross = 0;
            for (i, a) in ring.iter().enumerate() {
                let b = ring.get((i + 1) % ring.len()).unwrap_or(a);
                if (a[1] > p[1]) != (b[1] > p[1])
                    && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0]
                {
                    cross += 1;
                }
            }
            cross % 2 == 1
        };
        assert!(
            building.holes[0]
                .iter()
                .all(|p| inside(p, building.outline.as_ref().unwrap_or(&Vec::new()))),
            "the hole is inside the outline"
        );
        assert!(
            geometry::area(&building.holes[0]).is_some_and(|a| (a - 21.0).abs() < 4.0),
            "{:?}",
            building.holes[0]
        );
    }

    #[test]
    fn an_outline_that_crosses_itself_becomes_a_box_and_is_counted() {
        let frame = frame();
        let flat = |_: f64, _: f64| Some(1.0);
        // Four corners visited in a bow-tie: the ring crosses itself.
        let text = "<osm>\
            <node id=\"1\" lat=\"51.0\" lon=\"3.0\"/><node id=\"2\" lat=\"51.00018\" lon=\"3.00043\"/>\
            <node id=\"3\" lat=\"51.0\" lon=\"3.00043\"/><node id=\"4\" lat=\"51.00018\" lon=\"3.0\"/>\
            <way id=\"120\"><nd ref=\"1\"/><nd ref=\"2\"/><nd ref=\"3\"/><nd ref=\"4\"/><nd ref=\"1\"/>\
              <tag k=\"building\" v=\"yes\"/></way>\
        </osm>";
        let data = osm::read_osm(text.as_bytes(), "test.osm", &osm::OsmLimits::default()).unwrap();
        let plan = plan(&data, &frame, &ImportRules::default(), &flat);
        assert_eq!(plan.buildings.len(), 1, "{:?}", plan.counts);
        let building = &plan.buildings[0];
        assert_eq!(building.id, 120);
        assert!(building.outline.is_none(), "a box: the outline is refused");
        assert!(building.holes.is_empty());
        // The least rectangle around the four corners: about 30 m by 20 m.
        assert!(
            (building.size_m[0] - 30.0).abs() < 2.0 && (building.size_m[2] - 20.0).abs() < 2.0,
            "{:?}",
            building.size_m
        );
        assert_eq!(plan.counts.get("buildings_as_boxes_crosses"), Some(&1));
        assert_eq!(plan.counts.get("buildings_as_prisms"), None);
        // Said for the building, as the count is by reason.
        assert_eq!(plan.warnings.len(), 1, "{:?}", plan.warnings);
        let warning = &plan.warnings[0];
        assert!(
            warning.starts_with("building 120: its outline is no prism (outline")
                && warning.ends_with("the least rectangle around it is placed as a box"),
            "{warning}"
        );
        assert!(
            warning.contains("crosses") || warning.contains("meets"),
            "{warning}"
        );
    }

    #[test]
    fn a_hole_the_engine_refuses_is_left_out_and_counted() {
        let frame = frame();
        let flat = |_: f64, _: f64| Some(3.0);
        // The inner ring lies north of the outer one, outside it: the engine refuses the
        // hole, and the outline stays a prism.
        let text = "<osm>\
            <node id=\"1\" lat=\"50.99988\" lon=\"3.0000\"/><node id=\"2\" lat=\"50.99988\" lon=\"3.0003\"/>\
            <node id=\"3\" lat=\"51.0000\" lon=\"3.0003\"/><node id=\"4\" lat=\"51.0000\" lon=\"3.0000\"/>\
            <node id=\"10\" lat=\"51.0001\" lon=\"3.0001\"/><node id=\"11\" lat=\"51.0001\" lon=\"3.0002\"/>\
            <node id=\"12\" lat=\"51.00013\" lon=\"3.0002\"/><node id=\"13\" lat=\"51.00013\" lon=\"3.0001\"/>\
            <way id=\"110\"><nd ref=\"1\"/><nd ref=\"2\"/></way>\
            <way id=\"111\"><nd ref=\"2\"/><nd ref=\"3\"/><nd ref=\"4\"/><nd ref=\"1\"/></way>\
            <way id=\"112\"><nd ref=\"10\"/><nd ref=\"11\"/><nd ref=\"12\"/><nd ref=\"13\"/><nd ref=\"10\"/></way>\
            <relation id=\"200\"><member type=\"way\" ref=\"110\" role=\"outer\"/><member type=\"way\" ref=\"111\" role=\"outer\"/>\
              <member type=\"way\" ref=\"112\" role=\"inner\"/><tag k=\"type\" v=\"multipolygon\"/><tag k=\"building\" v=\"yes\"/></relation>\
        </osm>";
        let data = osm::read_osm(text.as_bytes(), "test.osm", &osm::OsmLimits::default()).unwrap();
        let plan = plan(&data, &frame, &ImportRules::default(), &flat);
        assert_eq!(plan.buildings.len(), 1, "{:?}", plan.counts);
        let building = &plan.buildings[0];
        assert!(
            building.outline.is_some(),
            "the outline is a prism without the hole"
        );
        assert!(building.holes.is_empty(), "{:?}", building.holes);
        assert_eq!(plan.counts.get("building_holes_dropped"), Some(&1));
        assert_eq!(plan.counts.get("buildings_as_prisms"), Some(&1));
    }

    #[test]
    fn a_relation_that_does_not_close_is_skipped_with_a_warning() {
        let frame = frame();
        let flat = |_: f64, _: f64| Some(0.0);
        let text = "<osm>\
            <node id=\"1\" lat=\"51.0000\" lon=\"3.0000\"/><node id=\"2\" lat=\"51.0000\" lon=\"3.0020\"/>\
            <way id=\"110\"><nd ref=\"1\"/><nd ref=\"2\"/></way>\
            <relation id=\"200\"><member type=\"way\" ref=\"110\" role=\"outer\"/><tag k=\"type\" v=\"multipolygon\"/><tag k=\"natural\" v=\"water\"/></relation>\
        </osm>";
        let data = osm::read_osm(text.as_bytes(), "test.osm", &osm::OsmLimits::default()).unwrap();
        let plan = plan(&data, &frame, &ImportRules::default(), &flat);
        assert!(plan.water.is_empty());
        assert_eq!(plan.counts.get("relations_unusable"), Some(&1));
        assert!(
            plan.warnings[0].contains("relation 200")
                && plan.warnings[0].contains("1 ways left open"),
            "{:?}",
            plan.warnings
        );
    }

    #[test]
    fn heights_that_say_nothing_take_the_default_and_are_counted() {
        let tags = |items: &[(&str, &str)]| {
            items
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect::<Vec<_>>()
        };
        let rules = ImportRules::default();
        assert_eq!(
            building_height(&tags(&[("height", "12.5 m")]), &rules),
            (12.5, "height", None)
        );
        assert_eq!(
            building_height(&tags(&[("building:levels", "3")]), &rules),
            (9.0, "levels", None)
        );
        assert_eq!(
            building_height(
                &tags(&[("height", "tall"), ("building:levels", "3")]),
                &rules
            ),
            (
                9.0,
                "levels",
                Some("`height` is \"tall\", not a number of metres".into())
            )
        );
        assert_eq!(
            building_height(&tags(&[("height", "tall")]), &rules),
            (
                7.0,
                "default",
                Some("`height` is \"tall\", not a number of metres".into())
            )
        );
        assert_eq!(building_height(&tags(&[]), &rules), (7.0, "default", None));
        assert_eq!(
            building_height(&tags(&[("height", "5000")]), &rules).0,
            BUILDING_HEIGHT_MAX_M
        );
    }

    #[test]
    fn a_road_longer_than_one_entity_is_split() {
        let frame = frame();
        let flat = |_: f64, _: f64| Some(0.0);
        // A road of 5000 points, back and forth along 30 m: more than one road may hold.
        let mut text = String::from("<osm>");
        for i in 0..5000 {
            let lon = 3.0 + (i % 10) as f64 * 0.00005;
            text.push_str(&format!("<node id=\"{i}\" lat=\"51.0\" lon=\"{lon:.7}\"/>"));
        }
        text.push_str("<way id=\"100\">");
        for i in 0..5000 {
            text.push_str(&format!("<nd ref=\"{i}\"/>"));
        }
        text.push_str("<tag k=\"highway\" v=\"residential\"/></way></osm>");
        let data = osm::read_osm(text.as_bytes(), "test.osm", &osm::OsmLimits::default()).unwrap();
        let plan = plan(&data, &frame, &ImportRules::default(), &flat);
        assert_eq!(
            plan.roads.len(),
            2,
            "{} {:?}",
            plan.roads.len(),
            plan.counts
        );
        assert_eq!(plan.counts.get("roads_split"), Some(&1));
        assert!(plan.roads[0].points.len() <= gamecraft_world::limits::ROAD_POINTS_MAX);
    }
}
