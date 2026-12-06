//! What a picture needs of the weapon a character holds, read from the simulation
//! (`docs/design/held-weapon.md`, *A visible reload* and *The weapon pose*): how far a reload
//! is, and (from the weapon's raise and run) how the weapon is carried. The simulation keeps
//! the reload itself, the weapon slots' [`crate::KitReload`] or a plain launcher's
//! [`crate::Magazine`]; the reload is read here, never kept twice, so nothing of it is added
//! to the state hash.

use crate::{DT, Sim};
use gamecraft_world::EntityId;

/// A reload under way, as the picture plays it: a pose sequence over the reload's own time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reload {
    /// How far the reload is: 0 as it starts, 1 as it ends.
    pub done: f64,
    /// Its whole time in seconds: `reload_s`, or `reload_empty_s` for a weapon that ran
    /// empty, plus, for a weapon held as an item, the `access_s` of the slot the magazine
    /// comes from.
    pub total_s: f64,
    /// Seconds until it ends.
    pub left_s: f64,
    /// The weapon was empty when the reload began, magazine and chamber: the pose charges
    /// it at the end. A plain launcher's magazine still reads 0 throughout its reload.
    pub empty: bool,
}

impl Sim {
    /// The reload under way for the launcher that acts for entity `id` (a character's, in its
    /// hands, or a weapon item's own); `None` when none is.
    pub fn reload_of(&self, id: EntityId) -> Option<Reload> {
        if let Some(job) = self.kits.get(&id).and_then(|k| k.reload.as_ref()) {
            let (left, total) = (f64::from(job.ticks_left), f64::from(job.ticks_total));
            return Some(Reload {
                done: phase(left, total),
                total_s: total * DT,
                left_s: left * DT,
                empty: job.empty,
            });
        }
        let magazine = self.magazine_of(id).filter(|m| m.reloading)?;
        // A plain launcher's reload: with rounds left `reload_s` (a press of `reload`,
        // `Sim::reload_magazine`); empty, after its last round or on a press,
        // `reload_empty_s` where it has one, else `reload_s`, never less than the rate
        // (`Magazine::count`). Its magazine reads 0 throughout an empty reload.
        let empty = magazine.left == 0;
        let total_s = self
            .launcher_of(id)
            .map_or(magazine.ready_in_s, |launcher| {
                if empty {
                    crate::combat::empty_reload_s(launcher).max(launcher.rate_s)
                } else {
                    launcher.reload_s
                }
            });
        Some(Reload {
            done: phase(magazine.ready_in_s, total_s),
            total_s,
            left_s: magazine.ready_in_s,
            empty,
        })
    }
}

/// The share of a reload that has passed: `1 - left / total`, for a time counted down and
/// for ticks (`(total - left) / total` is the same sum).
fn phase(left: f64, total: f64) -> f64 {
    if total > 0.0 {
        (1.0 - left / total).clamp(0.0, 1.0)
    } else {
        1.0
    }
}
