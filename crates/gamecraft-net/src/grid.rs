//! The spatial grid of the server's relevancy (`docs/design/networking.md`, *Scale*).
//!
//! Every packet tick the server sorts the world's replicas into square cells on the ground
//! plane, a quarter of the leave radius wide; a client's relevancy then tests only the
//! entities in the cells within the leave radius of its view points, not every entity. The
//! result is the same as testing them all: an entity outside those cells is beyond the leave
//! radius of every view point, so it neither enters nor stays.

use std::collections::{BTreeMap, BTreeSet};

use gamecraft_world::EntityId;

use crate::replica::Replica;

/// How many cells wide the leave radius is: smaller cells test fewer entities and visit more
/// cells.
pub const CELLS_PER_RADIUS: i64 = 4;

/// The replicas of one tick by cell.
#[derive(Clone, Debug, Default)]
pub struct Grid {
    cell_mm: i64,
    cells: BTreeMap<(i64, i64), Vec<EntityId>>,
}

impl Grid {
    /// Sorts `world` into cells of a [`CELLS_PER_RADIUS`]th of `leave_mm` (at least a
    /// millimetre).
    pub fn new(leave_mm: i64, world: &BTreeMap<EntityId, Replica>) -> Grid {
        let cell_mm = (leave_mm / CELLS_PER_RADIUS).max(1);
        let mut cells: BTreeMap<(i64, i64), Vec<EntityId>> = BTreeMap::new();
        for (id, replica) in world {
            let [x, _, z] = replica.position_mm;
            cells
                .entry((x.div_euclid(cell_mm), z.div_euclid(cell_mm)))
                .or_default()
                .push(*id);
        }
        Grid { cell_mm, cells }
    }

    /// The entities in the cells within `reach_mm` of any of `views` on the ground plane, in
    /// id order, and the number of cells looked at.
    pub fn near(&self, views: &[[i64; 3]], reach_mm: i64) -> (BTreeSet<EntityId>, u64) {
        let mut keys = BTreeSet::new();
        for [x, _, z] in views {
            let cell = |v: i64, by: i64| v.saturating_add(by).div_euclid(self.cell_mm);
            let (x0, x1) = (cell(*x, -reach_mm), cell(*x, reach_mm));
            let (z0, z1) = (cell(*z, -reach_mm), cell(*z, reach_mm));
            // At most CELLS_PER_RADIUS * 2 + 2 a side; an absurd span (a reach beyond the
            // world) falls back to every cell.
            let side = CELLS_PER_RADIUS * 2 + 2;
            if x1.saturating_sub(x0) > side || z1.saturating_sub(z0) > side {
                keys.extend(self.cells.keys().copied());
                continue;
            }
            for cx in x0..=x1 {
                for cz in z0..=z1 {
                    if self.cells.contains_key(&(cx, cz)) {
                        keys.insert((cx, cz));
                    }
                }
            }
        }
        let looked = keys.len() as u64;
        let ids = keys
            .iter()
            .filter_map(|key| self.cells.get(key))
            .flatten()
            .copied()
            .collect();
        (ids, looked)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::replica::{FLAG_GROUNDED, Kind};

    fn at(x: i64, z: i64) -> Replica {
        Replica {
            kind: Kind::Character,
            position_mm: [x, 0, z],
            rotation: [0, 0, 0],
            velocity_cms: [0; 3],
            flags: FLAG_GROUNDED,
        }
    }

    #[test]
    fn the_grid_finds_every_entity_within_reach_and_few_beyond() {
        let mut world = BTreeMap::new();
        let mut id = 0;
        for x in (-20_000..=20_000).step_by(500) {
            for z in (-20_000..=20_000).step_by(500) {
                world.insert(EntityId(id), at(x * 1000, z * 1000));
                id += 1;
            }
        }
        let reach = 1_100_000;
        let grid = Grid::new(reach, &world);
        let views = [[0, 0, 0], [-3_250_000, 0, 7_000_000]];
        let (near, cells) = grid.near(&views, reach);
        for (id, r) in &world {
            let within = views.iter().any(|v| {
                let (dx, dz) = (r.position_mm[0] - v[0], r.position_mm[2] - v[2]);
                i128::from(dx) * i128::from(dx) + i128::from(dz) * i128::from(dz)
                    <= i128::from(reach) * i128::from(reach)
            });
            assert!(!within || near.contains(id), "{id:?} missed");
        }
        assert!(
            near.len() * 10 < world.len(),
            "{} of {}",
            near.len(),
            world.len()
        );
        assert!(cells <= 2 * 100);
        // Hostile numbers: the edge of i64 and a reach wider than the world.
        let (all, _) = grid.near(&[[i64::MAX, 0, i64::MIN]], i64::MAX);
        assert_eq!(all.len(), world.len());
    }
}
