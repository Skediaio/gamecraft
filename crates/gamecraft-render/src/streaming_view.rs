//! The resident cells' view of a world: what a streaming renderer builds its scene from
//! (`docs/design/streaming.md`).
//!
//! The view is a copy of the world holding only the entities that stand in a resident cell
//! ([`gamecraft_world::World::view_keeping`]), the followed and the hidden character wherever
//! they stand. It is made once for a set of cells, and brought level with the world at every
//! sync for what changed since, by the change list and without walking the world
//! ([`gamecraft_world::World::refresh_view`]). When the resident cells or the followed or the
//! hidden character change, it is made again.
//!
//! One entity depends on another for where it is drawn: a cable, whose tube hangs between the
//! entities its ends belong to. A cable stands where both its ends stand: the view keeps a
//! cable of a resident cell only when both its ends are kept too, so that the scene never
//! holds a cable an end is missing from (which the renderer would report as a broken line).
//! The cables standing in the resident cells are listed when the view is made, and at every
//! refresh each is put in or taken out as its ends came or left, without a walk. An end that
//! is not in the world at all is not streaming's doing: the cable is kept and says so, as it
//! does without streaming.

use gamecraft_project::Cell;
use gamecraft_project::streaming::Streamer;
use gamecraft_world::{Entity, EntityId, World};
use std::collections::BTreeSet;

/// The resident cells' view of a world: the view, the cells and the characters it was made
/// for, and the cables it follows.
pub(crate) struct StreamView {
    /// The world as its resident cells keep it.
    view: World,
    /// The resident cells it was made for.
    cells: BTreeSet<Cell>,
    /// The followed and the hidden character it was made for.
    kept: [Option<EntityId>; 2],
    /// The entities with a cable that stand in a resident cell, in id order: those in the
    /// view, and those waiting for an end.
    cables: Vec<EntityId>,
}

/// Whether `e` stands in a cell the view keeps: it is the followed or the hidden character,
/// wherever it stands, or its own place on the ground is in a resident cell.
fn stands(streamer: &Streamer, kept: [Option<EntityId>; 2], e: &Entity) -> bool {
    kept.contains(&Some(e.id)) || streamer.contains(e.position[0], e.position[2])
}

/// Whether both ends of the cable of `e` are kept by the view of `world`: an end that is not
/// in the world is not looked at (the cable is kept, drawn collapsed, and says so, as without
/// streaming).
fn ends_stay(world: &World, streamer: &Streamer, kept: [Option<EntityId>; 2], e: &Entity) -> bool {
    let Some(cable) = e.cable() else {
        return true;
    };
    [cable.start_entity(e.id), cable.end_entity(e.id)]
        .into_iter()
        .all(|end| {
            world
                .entity(end)
                .is_none_or(|end| stands(streamer, kept, end))
        })
}

/// Whether the view of `world` keeps `e`: where it stands, and a cable only when both its
/// ends stay too.
fn keeps(world: &World, streamer: &Streamer, kept: [Option<EntityId>; 2], e: &Entity) -> bool {
    stands(streamer, kept, e) && ends_stay(world, streamer, kept, e)
}

impl StreamView {
    /// Whether this is the view of `cells`, made for the followed and the hidden character
    /// `kept`.
    pub fn is_for(&self, cells: &BTreeSet<Cell>, kept: [Option<EntityId>; 2]) -> bool {
        self.cells == *cells && self.kept == kept
    }

    /// The view of `world` as the resident cells of `streamer` keep it: every entity is
    /// looked at once.
    pub fn make(world: &World, streamer: &Streamer, kept: [Option<EntityId>; 2]) -> StreamView {
        let view = world.view_keeping(&mut |e| stands(streamer, kept, e));
        let cables: Vec<EntityId> = view
            .entities()
            .filter(|e| e.cable().is_some())
            .map(|e| e.id)
            .collect();
        let mut made = StreamView {
            view,
            cells: streamer.resident().clone(),
            kept,
            cables,
        };
        let _ = made.settle_cables(world, streamer);
        made
    }

    /// Brings the view level with `world`, which it was last brought level with as `before`
    /// ([`World::refresh_view`]): the entities that differ are set in it as they are in
    /// `world` when the view keeps them, and taken out when it does not; a cable goes in or
    /// out with its ends. Returns the entities that are not the same in the view as they
    /// were, in id order, or `None` when the view is for other cells or characters, or the
    /// two worlds cannot be compared: it is then left as it is, and the caller makes it
    /// again with [`StreamView::make`]. No walk of the world.
    pub fn refresh(
        &mut self,
        world: &World,
        before: &World,
        streamer: &Streamer,
        kept: [Option<EntityId>; 2],
    ) -> Option<Vec<EntityId>> {
        if !self.is_for(streamer.resident(), kept) {
            return None;
        }
        let mut touched = world.refresh_view(&mut self.view, before, &mut |e| {
            keeps(world, streamer, kept, e)
        })?;
        for id in &touched {
            if self.view.entity(*id).is_some_and(|e| e.cable().is_some())
                && self.cables.binary_search(id).is_err()
            {
                self.cables.push(*id);
            }
        }
        self.cables.sort_unstable();
        let moved = self.settle_cables(world, streamer);
        let out = touched.len() + moved.len();
        if out > 0 {
            touched.extend(moved);
            touched.sort_unstable();
            touched.dedup();
        }
        Some(touched)
    }

    /// How many entities the view holds.
    pub fn entity_count(&self) -> usize {
        self.view.entity_count()
    }

    /// The world as its resident cells keep it: what the scene is built from.
    pub fn view(&self) -> &World {
        &self.view
    }

    /// Puts in the listed cables whose ends are all kept and are not in the view, takes out
    /// those in the view with an end left out, and forgets the ones that left their cell or
    /// the world. Says which moved. No walk: the cables are listed, their ends looked up.
    fn settle_cables(&mut self, world: &World, streamer: &Streamer) -> Vec<EntityId> {
        let mut moved = Vec::new();
        let mut listed = Vec::with_capacity(self.cables.len());
        for id in self.cables.drain(..) {
            let Some(entity) = world.entity(id) else {
                continue;
            };
            let is_in = self.view.entity(id).is_some();
            let wanted = keeps(world, streamer, self.kept, entity);
            if wanted != is_in {
                if wanted {
                    let _ = world.add_to_view(&mut self.view, &[id]);
                } else {
                    let _ = world.take_from_view(&mut self.view, &[id]);
                }
                moved.push(id);
            }
            if is_in || wanted {
                listed.push(id);
            }
        }
        self.cables = listed;
        moved
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_project::streaming::{DEFAULT_BUDGET_BYTES, StreamingSettings};
    use gamecraft_world::{Cable, Component, EntityDraft, entity_walks};

    fn streamer(radius_m: f64) -> Streamer {
        let mut streamer = Streamer::new(StreamingSettings {
            radius_m,
            band_m: 0.0,
            cells_per_frame: 16,
            budget_bytes: DEFAULT_BUDGET_BYTES,
            cell_m: 32.0,
            memory_bytes: None,
            frustum_far_m: None,
        })
        .unwrap();
        streamer.update([0.0, 0.0, 0.0], None);
        streamer
    }

    fn post(world: &mut World, name: &str, position: [f64; 3]) -> EntityId {
        world
            .add_entity(EntityDraft {
                name: name.into(),
                position,
                ..EntityDraft::default()
            })
            .unwrap()
    }

    /// Two posts, `a` within 128 m of the view and `b` where `b_is` puts it, and the cable
    /// from `a` to `b` hanging over `a`.
    fn line(b_is: [f64; 3]) -> (World, EntityId, EntityId, EntityId) {
        let mut world = World::new("line", 3);
        let a = post(&mut world, "Post A", [0.0, 0.0, 0.0]);
        let b = post(&mut world, "Post B", b_is);
        let cable = world
            .add_entity(EntityDraft {
                name: "Line".into(),
                position: [0.0, 6.0, 0.0],
                components: vec![Component::Cable(Cable {
                    from_entity: Some(a),
                    from: [0.0, 6.0, 0.0],
                    to_entity: Some(b),
                    to: [0.0, 6.0, 0.0],
                    sag_m: 1.0,
                    radius_m: 0.05,
                    color: [0.8, 0.05, 0.05],
                })],
                ..EntityDraft::default()
            })
            .unwrap();
        (world, a, b, cable)
    }

    fn has(view: &StreamView, id: EntityId) -> bool {
        view.view.entity(id).is_some()
    }

    #[test]
    fn a_cable_is_kept_only_when_both_its_ends_stand_in_the_cells() {
        let (world, a, b, cable) = line([300.0, 0.0, 0.0]);
        let view = StreamView::make(&world, &streamer(128.0), [None; 2]);
        assert!(has(&view, a), "the post within the radius");
        assert!(!has(&view, b), "the post beyond it");
        assert!(
            !has(&view, cable),
            "the cable hangs beyond the radius: left out whole"
        );
        assert_eq!((view.entity_count(), view.cables.len()), (1, 1));
        let view = StreamView::make(&world, &streamer(400.0), [None; 2]);
        assert!(has(&view, cable) && has(&view, b));
        assert_eq!(view.entity_count(), 3);
    }

    #[test]
    fn a_cable_to_an_end_that_is_not_in_the_world_is_kept_as_without_streaming() {
        let (mut world, a, b, cable) = line([300.0, 0.0, 0.0]);
        let _ = world.remove_entity(b);
        let view = StreamView::make(&world, &streamer(128.0), [None; 2]);
        assert!(has(&view, a) && has(&view, cable));
        assert_eq!(view.entity_count(), 2);
    }

    #[test]
    fn an_end_that_leaves_takes_the_cable_out_and_brings_it_back_without_a_walk() {
        let (mut world, a, b, cable) = line([100.0, 0.0, 0.0]);
        let streamer = streamer(128.0);
        let mut view = StreamView::make(&world, &streamer, [None; 2]);
        assert!(has(&view, cable) && has(&view, b) && has(&view, a));
        let walker = post(&mut world, "Walker", [5.0, 0.0, 5.0]);
        let mut before = world.clone();
        world.entity_mut(walker).unwrap().position = [6.0, 0.0, 5.0];
        let walks = entity_walks();
        assert_eq!(
            view.refresh(&world, &before, &streamer, [None; 2]),
            Some(vec![walker])
        );
        assert_eq!(entity_walks() - walks, 0, "a character that walks");
        assert!(has(&view, cable));

        // The far post walks out of the resident cells: it goes, and the cable with it.
        before = world.clone();
        world.entity_mut(b).unwrap().position = [300.0, 0.0, 0.0];
        let walks = entity_walks();
        let touched = view.refresh(&world, &before, &streamer, [None; 2]).unwrap();
        assert_eq!(entity_walks() - walks, 0, "an end that leaves");
        assert_eq!(touched, vec![b, cable]);
        assert!(!has(&view, b) && !has(&view, cable) && has(&view, a));
        assert_eq!(
            view.entity_count(),
            2,
            "the post within the radius and the walker"
        );

        // And back.
        before = world.clone();
        world.entity_mut(b).unwrap().position = [100.0, 0.0, 0.0];
        let walks = entity_walks();
        let touched = view.refresh(&world, &before, &streamer, [None; 2]).unwrap();
        assert_eq!(entity_walks() - walks, 0, "an end that comes back");
        assert_eq!(touched, vec![b, cable]);
        assert!(has(&view, b) && has(&view, cable));
        assert_eq!(view.entity_count(), 4);
    }

    #[test]
    fn a_cable_whose_own_place_leaves_is_forgotten_until_it_moves_back() {
        let (mut world, _a, _b, cable) = line([100.0, 0.0, 0.0]);
        let streamer = streamer(128.0);
        let mut view = StreamView::make(&world, &streamer, [None; 2]);
        assert!(has(&view, cable));
        let mut before = world.clone();
        world.entity_mut(cable).unwrap().position = [400.0, 6.0, 0.0];
        assert_eq!(
            view.refresh(&world, &before, &streamer, [None; 2]),
            Some(vec![cable])
        );
        assert!(!has(&view, cable));
        assert!(view.cables.is_empty(), "not waited for any more");
        before = world.clone();
        world.entity_mut(cable).unwrap().position = [0.0, 6.0, 0.0];
        assert_eq!(
            view.refresh(&world, &before, &streamer, [None; 2]),
            Some(vec![cable])
        );
        assert!(has(&view, cable));
        assert_eq!(view.cables, vec![cable]);
    }

    #[test]
    fn the_followed_character_keeps_a_cable_wherever_it_stands() {
        let (world, _a, b, cable) = line([300.0, 0.0, 0.0]);
        let view = StreamView::make(&world, &streamer(128.0), [Some(b), None]);
        assert!(has(&view, cable) && has(&view, b));
    }

    #[test]
    fn a_view_of_other_cells_is_not_refreshed() {
        let (mut world, _a, _b, cable) = line([100.0, 0.0, 0.0]);
        let mut streamer = streamer(128.0);
        let mut view = StreamView::make(&world, &streamer, [None; 2]);
        assert!(has(&view, cable));
        streamer.update([1000.0, 0.0, 1000.0], None);
        let before = world.clone();
        world.entity_mut(cable).unwrap().position = [1.0, 6.0, 0.0];
        assert_eq!(view.refresh(&world, &before, &streamer, [None; 2]), None);
        assert!(
            has(&view, cable),
            "left as it was: the caller makes it again"
        );
        assert!(!view.is_for(streamer.resident(), [None; 2]));
    }
}
