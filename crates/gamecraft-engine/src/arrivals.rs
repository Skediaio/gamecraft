//! What enters a running world (`docs/design/scenarios.md`, *What arrives*): a command whose
//! work is to place something (`entity.add`, `prefab.spawn`, `inventory.spawn`) raises one
//! `spawned` event about it, whoever ran the command: the game master, a trigger or a script.
//!
//! The event waits in the simulation's own queue and is answered after the next tick. So a
//! peer's rollback, a trigger that fails and is undone, a replay and a late join carry it as
//! they carry the rest of the simulation: nothing of it is kept here.
//!
//! A rule that places things may answer its own event. The event says how deep the rule that
//! placed the thing ran, its answer runs one deeper, and the depth at which every chain of
//! rules ends (`crate::triggers::MAX_TRIGGER_DEPTH`) ends this one. Depth alone does not bound
//! how wide such a chain grows (two things for each one placed), so what the answers to
//! arrivals place in one tick is bounded too: [`MAX_ANSWERED_ARRIVALS`].

use crate::error::{CommandError, failed};
use crate::session::{Edit, Session};
use crate::spec::{ParamSpec, ParamType as T, param};
use gamecraft_sim::EventKind;
use gamecraft_world::{EntityId, World};
use serde_json::Value;

/// Most things that rules answering an arrival, or rules nested in rules, may place in one
/// tick. What a rule places in answer to anything else is not counted.
pub(crate) const MAX_ANSWERED_ARRIVALS: usize = 1024;

/// The `who` parameter of the commands that place something.
pub(crate) fn who_param() -> ParamSpec {
    param(
        "who",
        T::Entity,
        "The character it is placed for: its id or name, the `who` of the `spawned` event that a \
         running world raises. Left out, the game master places it.",
    )
}

impl Edit<'_> {
    /// Says that the command placed `target` in the running world, with `children` directly
    /// below it, for `who`: a `spawned` event once the world took the change. Nothing on a
    /// document. Refused when the rules that answer arrivals placed too much in this tick.
    pub(crate) fn arrived(
        &mut self,
        target: EntityId,
        children: Vec<EntityId>,
        who: Option<EntityId>,
    ) -> Result<(), CommandError> {
        let Some(sim) = self.simulation() else {
            return Ok(());
        };
        let depth = self.rule_depth;
        if depth > 1 && sim.answered_arrivals() >= MAX_ANSWERED_ARRIVALS {
            return Err(failed(format!(
                "rules that answer rules placed {MAX_ANSWERED_ARRIVALS} things in this tick, the \
                 most they may: a rule that places things whenever something is `spawned` answers \
                 itself; give its `when` a `tag` or a `prefab` that what it places does not have"
            )));
        }
        let prefab = self.world.entity(target).and_then(|e| e.prefab.clone());
        self.arrival = Some(EventKind::Spawned {
            target,
            prefab,
            children,
            who,
            depth,
        });
        Ok(())
    }
}

impl Session {
    /// Runs a command of a rule whose event is `depth` rules deep: what it places is one
    /// deeper.
    pub(crate) fn run_as_rule(
        &mut self,
        depth: usize,
        command: &str,
        params: &Value,
    ) -> Result<Value, CommandError> {
        self.play_mut().rule_depth = depth.saturating_add(1);
        let outcome = self.run(command, params);
        self.play_mut().rule_depth = 0;
        outcome
    }
}

/// Whether what arrived is what a trigger on `spawned` waits for: it still stands in the
/// world, it carries `tag` (one of its own or of its item) and it is an instance of `prefab`.
pub(crate) fn wanted(
    world: &World,
    arrived: Option<EntityId>,
    tag: Option<&str>,
    prefab: Option<&str>,
) -> bool {
    arrived.and_then(|id| world.entity(id)).is_some_and(|e| {
        tag.is_none_or(|tag| e.has_tag(tag) || e.item().is_some_and(|i| i.has_tag(tag)))
            && prefab.is_none_or(|prefab| e.prefab.as_deref() == Some(prefab))
    })
}
