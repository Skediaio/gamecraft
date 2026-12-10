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

impl World {
    /// Puts the entities `ids`, as they are in this world, into `view`, a copy made by
    /// [`World::view_keeping`] that does not hold them: for a host whose rule leaves an
    /// entity out because of another one is (a cable whose end is left out) and lets it in
    /// again when that one is back. An id this world does not hold is skipped, and so is one
    /// the view holds already. Says how many went in. No walk: the ids are looked up.
    pub fn add_to_view(&self, view: &mut World, ids: &[EntityId]) -> usize {
        let mut added = 0;
        for id in ids {
            if let Some(entity) = self.entity(*id)
                && !view.entities.contains_key(*id)
            {
                view.entities.insert(*id, entity.clone());
                added += 1;
            }
        }
        added
    }

    /// Takes the entities `ids` out of `view`, a copy made by [`World::view_keeping`]: the
    /// entities alone, as [`World::refresh_view`] takes out what is no longer kept. Nothing
    /// else follows (the children, the contents and the lists of a real world do when an
    /// entity is removed): a view holds them only as it was made. Says how many went out.
    pub fn take_from_view(&self, view: &mut World, ids: &[EntityId]) -> usize {
        ids.iter()
            .filter(|id| view.entities.remove(**id).is_some())
            .count()
    }
}
