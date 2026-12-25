//! Audio zones of the world the window shows (`docs/design/sound.md`, *Zones*): the
//! `audio_zone` components of its entities on a grid of [`CELL_M`] metres, so that the
//! environment at a point is found in constant time however many zones the world has. Built
//! from the world once per change ([`Zones::build`]); the simulation never reads a zone.

use std::collections::HashMap;

use gamecraft_world::{ENVIRONMENT_DEFAULT, EntityId, World};

/// The side of a cell of the grid, metres: a street's width, a house's front.
pub const CELL_M: f64 = 32.0;
/// Most cells a zone's outline may span (a zone of 10 km a side: 316 by 316); a bigger one
/// is in every cell the lookup asks for.
pub const MAX_ZONE_CELLS: usize = 200_000;

/// One zone on the grid.
#[derive(Clone, Debug, PartialEq)]
struct Placed {
    entity: EntityId,
    zone: gamecraft_world::AudioZone,
    position: [f64; 3],
    rotation_y_deg: f64,
    scale: [f64; 3],
    /// The cells it lies in, inclusive.
    cells: [(i64, i64); 2],
}

/// The zones of a world and the environment outside them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Zones {
    /// The environment outside every zone (the world's `audio_environment`).
    pub default: String,
    zones: Vec<Placed>,
    /// The zones touching each cell, by the cell's `(x, z)`.
    grid: HashMap<(i64, i64), Vec<usize>>,
    /// The zones that span more cells than the grid holds ([`MAX_ZONE_CELLS`]): asked of
    /// every lookup.
    wide: Vec<usize>,
}

impl Zones {
    /// No zone, the default environment.
    pub fn none(default: &str) -> Zones {
        Zones {
            default: default.to_owned(),
            zones: Vec::new(),
            grid: HashMap::new(),
            wide: Vec::new(),
        }
    }

    /// The zones of `world`, and the environment outside them.
    pub fn build(world: &World) -> Zones {
        let default = world
            .audio_environment
            .as_ref()
            .map_or(ENVIRONMENT_DEFAULT, |a| a.environment.as_str());
        let mut zones = Zones::none(default);
        for entity in world.entities() {
            let Some(zone) = entity.audio_zone() else {
                continue;
            };
            let (half_x, half_z) = match zone.shape {
                gamecraft_world::AudioZoneShape::Box => (zone.size[0] / 2.0, zone.size[1] / 2.0),
                // A polygon may be anywhere within the reach of its corners.
                gamecraft_world::AudioZoneShape::Polygon => {
                    let reach = zone
                        .polygon
                        .iter()
                        .fold(0.0f64, |m, c| m.max(c[0].abs()).max(c[1].abs()));
                    (reach, reach)
                }
            };
            // Turned, a box spans as much in x and z as its longer side.
            let reach = half_x.hypot(half_z) * entity.scale.x.max(entity.scale.z);
            let cells = [
                (
                    cell(entity.position[0] - reach),
                    cell(entity.position[2] - reach),
                ),
                (
                    cell(entity.position[0] + reach),
                    cell(entity.position[2] + reach),
                ),
            ];
            let index = zones.zones.len();
            zones.zones.push(Placed {
                entity: entity.id,
                zone: zone.clone(),
                position: entity.position,
                rotation_y_deg: entity.rotation_y_deg,
                scale: [entity.scale.x, entity.scale.y, entity.scale.z],
                cells,
            });
            let [from, to] = cells;
            let huge = zones.zones.last().is_some_and(span_is_huge);
            if huge {
                zones.wide.push(index);
                continue;
            }
            for x in from.0..=to.0 {
                for z in from.1..=to.1 {
                    zones.grid.entry((x, z)).or_default().push(index);
                }
            }
        }
        zones
    }

    /// Whether these zones, built from `before`, are the zones of `world` as well: the
    /// environment outside them is the same, and no entity that differs between the two is a
    /// zone or was one. `false` when the worlds cannot be compared entity by entity
    /// ([`World::changes_since`]); then [`Zones::build`] says.
    pub fn stand(&self, before: &World, world: &World) -> bool {
        let default = world
            .audio_environment
            .as_ref()
            .map_or(ENVIRONMENT_DEFAULT, |a| a.environment.as_str());
        default == self.default
            && world.changes_since(before).is_some_and(|changes| {
                changes.touched().iter().all(|id| {
                    !self.zones.iter().any(|z| z.entity == *id)
                        && world.entity(*id).is_none_or(|e| e.audio_zone().is_none())
                })
            })
    }

    /// How many zones.
    pub fn len(&self) -> usize {
        self.zones.len()
    }

    /// Whether there is none.
    pub fn is_empty(&self) -> bool {
        self.zones.is_empty()
    }

    /// The environment at `point`: that of the zone holding it with the highest priority
    /// (the lower entity id on a tie), else the world's default.
    pub fn environment_at(&self, point: [f64; 3]) -> &str {
        let here = self.grid.get(&(cell(point[0]), cell(point[2])));
        let candidates = here
            .into_iter()
            .flatten()
            .copied()
            .chain(self.wide.iter().copied());
        let best = candidates
            .filter_map(|i| self.zones.get(i))
            .filter(|z| {
                z.zone
                    .contains(z.position, z.rotation_y_deg, z.scale, point)
            })
            .max_by_key(|z| (z.zone.priority, usize::MAX - z.entity.0 as usize));
        best.map_or(self.default.as_str(), |z| z.zone.environment.as_str())
    }
}

/// Whether a zone spans too many cells to be on the grid.
fn span_is_huge(zone: &Placed) -> bool {
    let [from, to] = zone.cells;
    let span = (to.0 - from.0 + 1).saturating_mul(to.1 - from.1 + 1);
    span as usize > MAX_ZONE_CELLS
}

fn cell(metres: f64) -> i64 {
    if !metres.is_finite() {
        return 0;
    }
    (metres / CELL_M).floor() as i64
}
