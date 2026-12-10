//! The world as a host that streams cells keeps it: a copy of a world holding only some of
//! its entities (`docs/design/streaming.md`). The simulation is authoritative over the whole document; a renderer that keeps only the
//! cells round the viewer resident draws such a view, made once when the resident cells change
//! and brought level with the world for what changed since, without walking it again.
//!
//! Everything else of the view is the world's (its terrain, environment, sheets, ...): a host
//! reads the environment and the water from the world itself, never from a view.

use crate::{Entity, EntityId, World};

impl World {
    /// A copy of the world holding only the entities `keeps` accepts. Everything else is as
    /// in this world. One walk of the entities; the copy shares what it keeps with this world.
    pub fn view_keeping(&self, keeps: &mut dyn FnMut(&Entity) -> bool) -> World {
        let mut view = self.clone();
        let gone: Vec<EntityId> = self
            .entities
            .values()
            .filter(|e| !keeps(e))
            .map(|e| e.id)
            .collect();
        for id in gone {
            view.entities.remove(id);
        }
        view
    }

    /// Brings `view`, a copy of a world made by [`World::view_keeping`], level with this
    /// world. `source` is the world the view was last brought level with (the world it was
    /// made from): the entities that differ between the two are set in the view as they are
    /// here when `keeps` accepts them, and taken out when it does not, whatever became of
    /// them; everything else of the view is replaced by this world's. Returns the entities
    /// that are not the same in the view as they were, in id order, or `None` when the two
    /// worlds cannot be compared ([`World::changes_since`]: the prefabs differ, the ids went
    /// down, ...): the view is then left as it is, and the caller makes it again with
    /// [`World::view_keeping`].
    pub fn refresh_view(
        &self,
        view: &mut World,
        source: &World,
        keeps: &mut dyn FnMut(&Entity) -> bool,
    ) -> Option<Vec<EntityId>> {
        let changes = self.changes_since(source)?;
        let mut touched = Vec::new();
        for id in changes.touched() {
            let fresh = self.entity(id).filter(|e| keeps(e));
            let same = fresh.is_some_and(|e| view.entities.get(id) == Some(e));
            match fresh {
                Some(e) if !same => {
                    view.entities.insert(id, e.clone());
                    touched.push(id);
                }
                Some(_) => {}
                None => {
                    if view.entities.remove(id).is_some() {
                        touched.push(id);
                    }
                }
            }
        }
        // The rest of the document is the world's now; the entities stay the view's.
        let entities = std::mem::take(&mut view.entities);
        *view = self.clone();
        view.entities = entities;
        Some(touched)
    }
}
