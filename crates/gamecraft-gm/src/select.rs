//! The game master's selection: the entities the next order, take-over or removal is about,
//! in the order they were chosen, each once. Ids, never indices (AGENTS.md rule 7).

use gamecraft_world::{Entity, EntityId, World};

/// Most entities a selection holds: a box over a crowd takes the first by id.
pub const MAX_SELECTED: usize = 200;

/// The selection: unique ids in the order they were chosen.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    ids: Vec<EntityId>,
}

impl Selection {
    /// An empty selection.
    pub fn new() -> Selection {
        Selection::default()
    }

    /// Whether nothing is selected.
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    /// How many are selected.
    pub fn len(&self) -> usize {
        self.ids.len()
    }

    /// The selected ids, in the order they were chosen.
    pub fn as_slice(&self) -> &[EntityId] {
        &self.ids
    }

    /// The first selected, whom a take-over takes.
    pub fn first(&self) -> Option<EntityId> {
        self.ids.first().copied()
    }

    /// Whether `id` is selected.
    pub fn contains(&self, id: EntityId) -> bool {
        self.ids.contains(&id)
    }

    /// The selection becomes exactly `ids` (each once, in order, at most [`MAX_SELECTED`]).
    /// Returns whether it changed.
    pub fn set(&mut self, ids: impl IntoIterator<Item = EntityId>) -> bool {
        let next = unique(ids);
        let changed = next != self.ids;
        self.ids = next;
        changed
    }

    /// Adds `ids` to the selection (Shift: what was selected stays). Returns whether it
    /// changed.
    pub fn add(&mut self, ids: impl IntoIterator<Item = EntityId>) -> bool {
        let mut next = self.ids.clone();
        let mut changed = false;
        for id in unique(ids) {
            if next.len() >= MAX_SELECTED {
                break;
            }
            if !next.contains(&id) {
                next.push(id);
                changed = true;
            }
        }
        self.ids = next;
        changed
    }

    /// Empties the selection. Returns whether it changed.
    pub fn clear(&mut self) -> bool {
        let changed = !self.ids.is_empty();
        self.ids.clear();
        changed
    }

    /// Forgets the ids that are no longer entities of `world`. Returns whether any went.
    pub fn retain_existing(&mut self, world: &World) -> bool {
        let before = self.ids.len();
        self.ids.retain(|&id| world.entity(id).is_some());
        before != self.ids.len()
    }

    /// The selected entities of `world`, in the selection's order.
    pub fn entities<'a>(&'a self, world: &'a World) -> impl Iterator<Item = &'a Entity> + 'a {
        self.ids.iter().filter_map(|&id| world.entity(id))
    }

    /// The selected ids that are characters of `world`, in the selection's order: whom an
    /// order or a take-over can be about.
    pub fn characters(&self, world: &World) -> Vec<EntityId> {
        self.ids
            .iter()
            .copied()
            .filter(|&id| world.entity(id).is_some_and(|e| e.character().is_some()))
            .collect()
    }
}

/// `ids` without repeats, at most [`MAX_SELECTED`].
fn unique(ids: impl IntoIterator<Item = EntityId>) -> Vec<EntityId> {
    let mut out: Vec<EntityId> = Vec::new();
    for id in ids {
        if out.len() >= MAX_SELECTED {
            break;
        }
        if !out.contains(&id) {
            out.push(id);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_world::{Character, Component, EntityDraft};

    fn world() -> World {
        let mut world = World::new("sel", 1);
        for (name, character) in [("A", true), ("B", true), ("C", false)] {
            world
                .add_entity(EntityDraft {
                    name: name.into(),
                    components: if character {
                        vec![Component::Character(Character::default())]
                    } else {
                        Vec::new()
                    },
                    ..EntityDraft::default()
                })
                .unwrap();
        }
        world
    }

    #[test]
    fn the_selection_keeps_its_order_and_each_id_once_and_shift_adds() {
        let mut s = Selection::new();
        assert!(s.is_empty() && !s.clear());
        assert!(s.set([EntityId(2), EntityId(1), EntityId(2)]));
        assert_eq!(s.as_slice(), [EntityId(2), EntityId(1)]);
        assert!(!s.set([EntityId(2), EntityId(1)]), "the same: not changed");
        assert!(s.add([EntityId(1), EntityId(3)]), "shift adds what is new");
        assert_eq!(s.as_slice(), [EntityId(2), EntityId(1), EntityId(3)]);
        assert!(!s.add([EntityId(3)]));
        assert_eq!(s.first(), Some(EntityId(2)));
        assert!(s.contains(EntityId(3)) && !s.contains(EntityId(4)));
        assert!(s.set([]));
        assert!(s.is_empty());
        assert_eq!(s.first(), None);
        assert_eq!(s.len(), 0);
    }

    #[test]
    fn a_selection_is_capped_and_lets_gone_entities_go() {
        let mut s = Selection::new();
        let many = (1..=500).map(EntityId);
        assert!(s.set(many));
        assert_eq!(s.len(), MAX_SELECTED);
        assert_eq!(s.first(), Some(EntityId(1)));
        assert_eq!(
            s.as_slice().last().copied(),
            Some(EntityId(MAX_SELECTED as u64))
        );
        let world = world();
        let mut s = Selection::new();
        s.set([EntityId(1), EntityId(2), EntityId(3), EntityId(9)]);
        assert_eq!(s.characters(&world), [EntityId(1), EntityId(2)]);
        let names: Vec<&str> = s.entities(&world).map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["A", "B", "C"]);
        assert!(s.retain_existing(&world));
        assert_eq!(s.as_slice(), [EntityId(1), EntityId(2), EntityId(3)]);
        assert!(!s.retain_existing(&world));
    }
}
