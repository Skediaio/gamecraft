//! The ways of the sounds that last (the engines, the tyres, the tools and the actuators) to
//! the listener's ear, kept while the world is the one they were measured in.
//!
//! What such a sound is at the ear follows the rule of every sound, and the one part of it
//! that costs is the line through the world that counts the solids in the way
//! ([`Sim::sound_way`]). A window asks every frame, of every loop, every tyre and every
//! one-shot of a machine, and the line of each is the same one: from where the machine sounds
//! to the ear, past the same bodies. That count follows from the world alone, so it is kept
//! here by the line and the bodies left aside, and asked again only when what the line reads
//! is not what it was counted in, or the ear is another. The line reads the entities (their
//! shapes, their models' colliders, where they stand), what a host measured of the models,
//! and the ground: so the count is dropped when an entity changed, came or went
//! ([`World::changes_since`], which compares what two worlds share and walks nothing when
//! nothing changed), when what was measured is another, or when the simulation's ground is
//! another field. The clock of the day, which every tick writes, is none of them.
//!
//! None of it is the world's, as nothing of the mixer is: in no state hash and in no journal.
//! The answers are those of [`Sim::sound_level_at`], asked every time.

use gamecraft_sim::Sim;
use gamecraft_world::{EntityId, HeightField, World};
use std::sync::Arc;

/// Most ways kept: past it everything kept is dropped (a world of more machines than this
/// that sound at once measures each again every frame, as before).
const WAYS_KEPT_MOST: usize = 1024;

/// One way that was measured: from where, past which bodies, and the solids it crossed.
#[derive(Clone, Debug)]
struct Way {
    from: [u64; 3],
    aside: Vec<EntityId>,
    solids: usize,
}

/// The ways kept, the world and the ground they were measured in and the ear they lead to.
#[derive(Clone, Debug, Default)]
pub(crate) struct Ways {
    as_of: Option<(World, Option<Arc<HeightField>>)>,
    ear: [u64; 3],
    kept: Vec<Way>,
    /// Whether the answer under way tells the solids of every way, heard or not
    /// ([`Ways::follow`]).
    tells_solids: bool,
}

/// What is kept is no state: two mixers that sound the same are the same.
impl PartialEq for Ways {
    fn eq(&self, _: &Ways) -> bool {
        true
    }
}

fn bits(point: [f64; 3]) -> [u64; 3] {
    point.map(f64::to_bits)
}

impl Ways {
    /// Nothing kept: a run ended or the document was replaced.
    pub(crate) fn clear(&mut self) {
        self.as_of = None;
        self.kept.clear();
    }

    /// Before the ways are asked of `sim`: what was kept is dropped unless every entity, what
    /// was measured of the models and the ground are those it was counted in.
    ///
    /// `tells_solids` says whether the answer tells the solids of every way, heard or not
    /// ([`Ways::told_solids`]): a command's does; what a window mixes by every frame does
    /// not, so that a machine out of earshot costs it no line.
    pub(crate) fn follow(&mut self, sim: &Sim, tells_solids: bool) {
        self.tells_solids = tells_solids;
        let world = sim.world();
        let ground = sim.ground().map(|ground| ground.field);
        let same = self.as_of.as_ref().is_some_and(|(as_of, field)| {
            let same_ground = match (field, &ground) {
                (Some(then), Some(now)) => Arc::ptr_eq(then, now),
                (None, None) => true,
                _ => false,
            };
            same_ground
                && world.measured() == as_of.measured()
                && world
                    .changes_since(as_of)
                    .is_some_and(|changes| changes.changed.is_empty() && changes.removed.is_empty())
        });
        if !same {
            self.kept.clear();
            self.as_of = Some((world.clone(), ground));
        }
    }

    /// [`Sim::sound_level_at`] for a sound of `level_db` at 1 m from `point` to `ear`, the
    /// bodies of `aside` not in the way: the same answer, with the solids of a way that was
    /// counted in this world taken from what is kept. [`Ways::follow`] comes first.
    pub(crate) fn level_at(
        &mut self,
        sim: &Sim,
        point: [f64; 3],
        ear: [f64; 3],
        level_db: f64,
        aside: &[EntityId],
    ) -> (f64, usize) {
        sim.sound_level_through(point, ear, level_db, || self.solids(sim, point, ear, aside))
    }

    /// The solids of a way as the answer under way tells them ([`Ways::solids`]): `None` for
    /// an answer that does not tell them.
    pub(crate) fn told_solids(
        &mut self,
        sim: &Sim,
        point: [f64; 3],
        ear: [f64; 3],
        aside: &[EntityId],
    ) -> Option<usize> {
        self.tells_solids
            .then(|| self.solids(sim, point, ear, aside))
    }

    /// How many solids the way from `point` to `ear` crosses, the bodies of `aside` not in
    /// the way, whether a sound is heard at its end or not ([`Sim::sound_way`]): counted
    /// once and kept. A way between points that are no numbers crosses nothing.
    /// [`Ways::follow`] comes first.
    fn solids(&mut self, sim: &Sim, point: [f64; 3], ear: [f64; 3], aside: &[EntityId]) -> usize {
        if !point.iter().chain(ear.iter()).all(|c| c.is_finite()) {
            return 0;
        }
        if self.ear != bits(ear) || self.kept.len() >= WAYS_KEPT_MOST {
            self.kept.clear();
            self.ear = bits(ear);
        }
        let from = bits(point);
        if let Some(way) = self
            .kept
            .iter()
            .find(|way| way.from == from && way.aside == aside)
        {
            return way.solids;
        }
        let solids = sim.sound_way(point, ear, |other| aside.contains(&other));
        self.kept.push(Way {
            from,
            aside: aside.to_vec(),
            solids,
        });
        solids
    }
}
