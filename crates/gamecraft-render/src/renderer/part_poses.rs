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
//! move is not written. [`PartPoses`] keeps, by place, the matrix the renderer holds of each
//! instance that stands away from its rest. Everything else that writes one of those
//! instances says so: a sync that writes it or gives its list
//! ([`WorldRenderer::move_models`]) forgets it, and a build or a world let go clears all (the
//! items are new, and their numbers are used again). A play that poses the same instance in
//! a frame is found in the list of what to put back ([`WorldRenderer::posed`]): the part is
//! written after the play, and the play's entry leaves that list, so the next frame has
//! nothing to put back over it.

use super::*;

/// Where an instance is to the renderer: its item's number ([`vc::ItemId::index`]) and its
/// place in the item's list.
pub(super) type Place = (u32, u32);

/// What the renderer holds of the parts posed from what the simulation says of a vehicle, by
/// place: where the posing last wrote an instance that stands away from its rest. An
/// instance at its rest is in its list as the renderer was given it, and is not in here.
#[derive(Debug, Default)]
pub(super) struct PartPoses {
    held: BTreeMap<Place, Mat4>,
}

impl PartPoses {
    /// Every item of the scene is new, or the world is let go: nothing posed is held.
    pub(super) fn clear(&mut self) {
        self.held.clear();
    }

    /// Whether the renderer holds `now` of the instance at `place`: where the posing wrote
    /// it last, or at its rest in its list (`rest`) when the posing wrote nothing.
    pub(super) fn holds(&self, place: Place, now: &Mat4, rest: &Mat4) -> bool {
        match self.held.get(&place) {
            Some(held) => held == now,
            None => now == rest,
        }
    }

    /// The posing wrote the instance at `now` (`rest` is where its list has it): kept when it
    /// stands away from its rest, forgotten when it is at it.
    pub(super) fn written(&mut self, place: Place, now: Mat4, rest: &Mat4) {
        if now == *rest {
            self.held.remove(&place);
        } else {
            self.held.insert(place, now);
        }
    }

    /// Something else wrote the instance (a sync that moved its body where it is): the posing
    /// writes it again.
    pub(super) fn forget(&mut self, place: Place) {
        self.held.remove(&place);
    }

    /// Every instance of item number `item` was given again, as a move or whole: the posing
    /// writes each that stands away from its rest again.
    pub(super) fn forget_item(&mut self, item: u32) {
        self.held.retain(|(of, _), _| *of != item);
    }

    /// Whether nothing is held: then no posed instance can be one a play wrote over.
    pub(super) fn is_empty(&self) -> bool {
        self.held.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f32) -> Mat4 {
        Mat4::from_translation(Vec3::new(x, 0.5, 0.0))
    }

    /// A part away from its rest is held where it was written, and written again only when
    /// its place changed; at its rest it is not held, and not written either.
    #[test]
    fn a_part_is_written_only_where_its_place_changed() {
        let (place, rest) = ((3, 7), at(0.0));
        let mut poses = PartPoses::default();
        assert!(poses.is_empty());
        assert!(poses.holds(place, &rest, &rest), "at its rest, in its list");
        assert!(
            !poses.holds(place, &at(1.0), &rest),
            "away from its rest: written"
        );
        poses.written(place, at(1.0), &rest);
        assert!(poses.holds(place, &at(1.0), &rest));
        assert!(!poses.holds(place, &at(2.0), &rest), "moved: written again");
        assert!(
            !poses.holds(place, &rest, &rest),
            "back at its rest, while the renderer holds the pose: written"
        );
        poses.written(place, rest, &rest);
        assert!(poses.is_empty(), "at its rest, nothing is held");
        assert!(poses.holds(place, &rest, &rest));
        // Another instance of the item is its own.
        assert!(!poses.holds((3, 8), &at(1.0), &rest));
    }

    /// What something else wrote is written again by the posing: the instance a sync wrote,
    /// and every instance of an item whose list was given again.
    #[test]
    fn what_else_wrote_it_is_forgotten() {
        let mut poses = PartPoses::default();
        for place in [(3, 7), (3, 8), (4, 7)] {
            poses.written(place, at(1.0), &at(0.0));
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
    }
}
