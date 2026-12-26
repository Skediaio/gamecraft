//! What the renderer holds of the parts a frame poses from what the simulation says of a
//! vehicle, since 2026-12-26: its wheels and hubs, the ring and the cradle of its mounts and
//! its steering wheels ([`WorldRenderer::place_wheels`]). A part is written where it is only
//! when its place changed since the posing wrote it there last.
//!
//! Before, every frame and every picture put them back at the file's rest and wrote them
//! where they were, moved or not, as a play poses a node ([`WorldRenderer::pose`]): the car of
//! `tests/body_models.rs`, ten such parts, was written 600 times in 60 frames at rest. Each
//! write makes the renderer make its item's bounds again and stales the shadow maps the
//! item's shadow reaches (`docs/decisions.md`, 2026-12-25). A clip is posed again at every
//! frame because it is a function of the clock; a wheel's place is state the host hands over
//! ([`WorldRenderer::set_wheels`], [`WorldRenderer::set_mounts`]) and the frame has nothing
//! to add to it.
//!
//! So the way the models of the bodies are kept from being written is used
//! ([`super::move_models`]): what the renderer holds is kept, and an instance that did not
//! move is not written. [`PartPoses`] keeps, by place, where the posing last wrote each
//! instance that stands away from its rest. The rest the base gave, which put every posed
//! part back at its rest in each frame whoever had posed it, is kept by three rules:
//!
//! - **Of a part at its rest nothing is held**, and nothing is written: what a play posed
//!   over it in the frame ([`WorldRenderer::hide_out`], a clip, a held part) stays, as before.
//! - **Everything else that writes one of those instances says so.** A sync that writes the
//!   instance or gives its list ([`WorldRenderer::move_models`]) forgets it; a play that puts
//!   one on the list of what to put back ([`PutBack::push`]) forgets it, and the next frame's
//!   putting back ([`WorldRenderer::restore_poses`]) forgets it too: a vehicle put elsewhere,
//!   or a part a play wrote over, is written again at once. A build and a world let go clear
//!   all: the items are new, and their numbers are used again.
//! - **What is held and no frame places any more goes back to its rest, once**, and is
//!   forgotten ([`PartPoses::end_frame`]): a part whose vehicle has no place for it now.
//!   A change of the document builds the scene (the vehicle, its model and its nodes are of
//!   the scene's key), which clears the record; this is for what does not build. An item a
//!   build let go of is never written: the build cleared the record, and VisionCraft ignores
//!   an instance of an item it does not have.

use super::*;

/// Where an instance is to the renderer: its item's number ([`vc::ItemId::index`]) and its
/// place in the item's list.
pub(super) type Place = (u32, u32);

/// An item as the record keeps it: by its number, which is where an instance is.
pub(super) trait Item: Copy {
    fn number(self) -> u32;
}

impl Item for vc::ItemId {
    fn number(self) -> u32 {
        self.index()
    }
}

/// What the renderer holds of one posed instance.
#[derive(Clone, Copy, Debug)]
pub(super) struct Held<I> {
    /// Its item, to write it again.
    pub(super) item: I,
    pub(super) index: u32,
    /// Where the posing wrote it last: away from its rest.
    now: Mat4,
    /// Where its list has it.
    pub(super) rest: Mat4,
    /// The frame that placed it last ([`PartPoses::begin_frame`]).
    placed: u64,
}

/// What the renderer holds of the parts posed from what the simulation says of a vehicle, by
/// place: where the posing last wrote an instance that stands away from its rest. An
/// instance at its rest is in its list as the renderer was given it, and is not in here.
#[derive(Debug)]
pub(super) struct PartPoses<I> {
    held: BTreeMap<Place, Held<I>>,
    /// Counts the frames and pictures that place the parts.
    frame: u64,
    /// What the last frame held and did not place: kept from frame to frame, so that ending
    /// one allocates nothing.
    unplaced: Vec<(Place, Held<I>)>,
}

impl<I> Default for PartPoses<I> {
    fn default() -> Self {
        PartPoses {
            held: BTreeMap::new(),
            frame: 0,
            unplaced: Vec::new(),
        }
    }
}

impl<I: Item> PartPoses<I> {
    /// Every item of the scene is new, or the world is let go: nothing posed is held.
    pub(super) fn clear(&mut self) {
        self.held.clear();
    }

    /// A frame or a picture places the parts from now: what is held and is not placed before
    /// [`Self::end_frame`] goes back to its rest there.
    pub(super) fn begin_frame(&mut self) {
        self.frame = self.frame.wrapping_add(1);
    }

    /// Whether the renderer holds `now` of the instance at `place`: where the posing wrote
    /// it last, or at its rest in its list (`rest`) when the posing wrote nothing.
    pub(super) fn holds(&self, place: Place, now: &Mat4, rest: &Mat4) -> bool {
        match self.held.get(&place) {
            Some(held) => held.now == *now,
            None => now == rest,
        }
    }

    /// The instance at `place` stands where the renderer holds it: placed this frame,
    /// nothing written.
    pub(super) fn placed(&mut self, place: Place) {
        if let Some(held) = self.held.get_mut(&place) {
            held.placed = self.frame;
        }
    }

    /// The posing wrote the instance at `now` (`rest` is where its list has it): kept when it
    /// stands away from its rest, forgotten when it is at it.
    pub(super) fn written(&mut self, place: Place, item: I, index: u32, now: Mat4, rest: &Mat4) {
        if now == *rest {
            self.held.remove(&place);
            return;
        }
        let placed = self.frame;
        self.held.insert(
            place,
            Held {
                item,
                index,
                now,
                rest: *rest,
                placed,
            },
        );
    }

    /// Something else wrote the instance (a sync that moved its body where it is, a play, the
    /// putting back of a play): the posing writes it again.
    pub(super) fn forget(&mut self, place: Place) {
        self.held.remove(&place);
    }

    /// Every instance of the item of number `item` was given again, as a move or whole: the
    /// posing writes each that stands away from its rest again.
    pub(super) fn forget_item(&mut self, item: u32) {
        self.held.retain(|(of, _), _| *of != item);
    }

    /// Ends the frame: what was held and was not placed since [`Self::begin_frame`] leaves
    /// the record, to be put back at its rest by the frame, once. Each with its place.
    pub(super) fn end_frame(&mut self) -> &[(Place, Held<I>)] {
        self.unplaced.clear();
        self.unplaced.extend(
            self.held
                .iter()
                .filter(|(_, held)| held.placed != self.frame)
                .map(|(place, held)| (*place, *held)),
        );
        for (place, _) in &self.unplaced {
            self.held.remove(place);
        }
        &self.unplaced
    }
}

/// The list of what a frame's plays moved, which the next frame puts back
/// ([`WorldRenderer::posed`]), with the record of the posed parts ([`PartPoses`]): whatever goes on the list
/// wrote over an instance, so what the posing held of that place is forgotten, and the posing
/// writes its part there again after the plays.
pub(super) struct PutBack<'a, I> {
    pub(super) list: &'a mut Vec<(I, u32, Mat4)>,
    pub(super) parts: &'a mut PartPoses<I>,
}

impl<I: Item> PutBack<'_, I> {
    /// An instance was put anywhere but where its item's list has it: remembered with where
    /// that is, and what the posing held of it is forgotten.
    pub(super) fn push(&mut self, item: I, index: u32, rest: Mat4) {
        self.list.push((item, index, rest));
        self.parts.forget((item.number(), index));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The record over items by number: VisionCraft gives no item without a renderer.
    type Poses = PartPoses<u32>;

    impl Item for u32 {
        fn number(self) -> u32 {
            self
        }
    }

    fn at(x: f32) -> Mat4 {
        Mat4::from_translation(Vec3::new(x, 0.5, 0.0))
    }

    fn poses() -> Poses {
        let mut poses = Poses::default();
        poses.begin_frame();
        poses
    }

    /// A part away from its rest is held where it was written, and written again only when
    /// its place changed; at its rest it is not held, and not written either: of a part at
    /// its rest that is held by nothing, what another posed stays.
    #[test]
    fn a_part_is_written_only_where_its_place_changed() {
        let (place, rest) = ((3, 7), at(0.0));
        let mut poses = poses();
        assert!(poses.holds(place, &rest, &rest), "at its rest, in its list");
        assert!(
            !poses.holds(place, &at(1.0), &rest),
            "away from its rest: written"
        );
        poses.written(place, 3, 7, at(1.0), &rest);
        assert!(poses.holds(place, &at(1.0), &rest));
        assert!(!poses.holds(place, &at(2.0), &rest), "moved: written again");
        assert!(
            !poses.holds(place, &rest, &rest),
            "back at its rest, while the renderer holds the pose: written"
        );
        poses.written(place, 3, 7, rest, &rest);
        assert!(poses.holds(place, &rest, &rest));
        assert!(poses.end_frame().is_empty(), "at its rest, nothing is held");
        // Another instance of the item is its own.
        assert!(!poses.holds((3, 8), &at(1.0), &rest));
    }

    /// What something else wrote is written again by the posing: the instance a sync wrote,
    /// every instance of an item whose list was given again, and the instance a play put on
    /// the list of what to put back.
    #[test]
    fn what_else_wrote_it_is_forgotten() {
        let mut poses = poses();
        for place in [(3, 7), (3, 8), (4, 7)] {
            poses.written(place, place.0, place.1, at(1.0), &at(0.0));
        }
        poses.forget((3, 7));
        assert!(!poses.holds((3, 7), &at(1.0), &at(0.0)));
        assert!(poses.holds((3, 8), &at(1.0), &at(0.0)));
        poses.forget_item(3);
        assert!(!poses.holds((3, 8), &at(1.0), &at(0.0)));
        assert!(
            poses.holds((4, 7), &at(1.0), &at(0.0)),
            "another item keeps its own"
        );

        // A play's entry on the list of what to put back: the place is the posing's again.
        let mut list = Vec::new();
        let mut put_back = PutBack {
            list: &mut list,
            parts: &mut poses,
        };
        put_back.push(4, 7, at(0.0));
        assert_eq!(
            list,
            vec![(4, 7, at(0.0))],
            "the play's entry is on the list"
        );
        assert!(
            !poses.holds((4, 7), &at(1.0), &at(0.0)),
            "and the posing writes the part again after the play"
        );
    }

    /// What is held and no frame places goes back to its rest, once, and is forgotten; a part
    /// placed in the frame (written, or left where it stands) is not put back.
    #[test]
    fn what_no_frame_places_goes_back_to_its_rest_once() {
        let mut poses = poses();
        for place in [(3, 7), (3, 8), (4, 7)] {
            poses.written(place, place.0, place.1, at(1.0), &at(0.0));
        }
        assert!(poses.end_frame().is_empty(), "all placed in their frame");
        poses.begin_frame();
        poses.placed((3, 7));
        poses.written((3, 8), 3, 8, at(2.0), &at(0.0));
        let unplaced: Vec<_> = poses
            .end_frame()
            .iter()
            .map(|(place, held)| (*place, held.item, held.index, held.rest))
            .collect();
        assert_eq!(
            unplaced,
            vec![((4, 7), 4, 7, at(0.0))],
            "the one not placed, with where its list has it"
        );
        assert!(!poses.holds((4, 7), &at(1.0), &at(0.0)), "and forgotten");
        assert!(
            poses.holds((3, 7), &at(1.0), &at(0.0)),
            "the one left standing stays"
        );
        assert!(
            poses.holds((3, 8), &at(2.0), &at(0.0)),
            "the one written stays"
        );
        poses.begin_frame();
        poses.placed((3, 7));
        poses.placed((3, 8));
        assert!(
            poses.end_frame().is_empty(),
            "once: the one put back is forgotten, and not put back again"
        );
    }
}
