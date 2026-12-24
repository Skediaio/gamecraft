//! The start of a run, in slices: what `sim.start` does, one command of a trigger at a time.
//!
//! A game's start triggers may place hundreds of units, and each of their commands is an edit of
//! the running world, so `sim.start` can take seconds. A window that shows a loading screen
//! meanwhile runs it in slices: [`Session::start_begin`], then [`Session::start_some`] until it
//! is over. `sim.start` itself is the same steps run to their end, so the state, its hash, the
//! journal and the answer are those of a start in one go, whatever the slices were.
//!
//! No command sees a run that has half begun: one sent from outside while a start is under way
//! ends the start first ([`Session::run`]).

use crate::error::CommandError;
use crate::session::Session;
use crate::triggers::{self, Firing, Happening, Pass};
use gamecraft_sim::Sim;
use serde_json::Value;
use std::collections::VecDeque;

/// A start under way: what is left of it.
#[derive(Clone)]
pub(crate) struct Starting {
    /// What `sim.start` answers of the world it began with.
    begun: crate::play_cmds::Begun,
    /// The triggers that wait for the start and did not run yet, each with its count of
    /// commands.
    triggers: VecDeque<(String, u64)>,
    /// The scripts that wait for it; listed once the triggers ran, which may change them.
    scripts: Option<VecDeque<String>>,
    /// The trigger that is running.
    firing: Option<Box<Firing>>,
    /// The commands and scripts that are over, and of how many.
    done: u64,
    total: u64,
}

impl Starting {
    /// The start of the simulation that was just made (`begun`), before its triggers.
    fn new(session: &mut Session, begun: crate::play_cmds::Begun) -> Starting {
        triggers::record_event(session, 0, &Happening::Start);
        let (waiting, scripts) = session.live().map(Sim::world).map_or_else(
            || (VecDeque::new(), 0),
            |world| {
                let waiting: VecDeque<(String, u64)> =
                    triggers::waiting_triggers(world, &Happening::Start)
                        .into_iter()
                        .map(|id| {
                            let commands = world.trigger(&id).map_or(0, |t| t.actions.len());
                            (id, commands as u64)
                        })
                        .collect();
                let scripts = triggers::due_scripts(world, &Happening::Start, 0).len();
                (waiting, scripts as u64)
            },
        );
        Starting {
            total: waiting
                .iter()
                .fold(scripts, |sum, (_, commands)| sum.saturating_add(*commands)),
            triggers: waiting,
            scripts: None,
            firing: None,
            done: 0,
            begun,
        }
    }

    /// Runs the next command or script; false when none is left.
    fn step(
        &mut self,
        session: &mut Session,
        evaluator: &mut Option<crate::expr::Evaluator>,
    ) -> bool {
        let pass = Pass {
            tick: 0,
            happening: &Happening::Start,
            depth: 0,
            report: None,
        };
        if let Some(mut firing) = self.firing.take() {
            self.done = self.done.saturating_add(1);
            if firing.step(session, evaluator, &pass) {
                firing.end(session, &pass, &mut Vec::new());
            } else {
                self.firing = Some(firing);
            }
            return true;
        }
        if session.live().is_none() {
            return false;
        }
        if let Some((id, commands)) = self.triggers.pop_front() {
            match Firing::begin(session, evaluator, &pass, &id, &[]) {
                Some(firing) => self.firing = Some(firing),
                // It does not run: its commands are over.
                None => self.done = self.done.saturating_add(commands),
            }
            return true;
        }
        if self.scripts.is_none() {
            self.scripts = session
                .live()
                .map(|sim| triggers::due_scripts(sim.world(), &Happening::Start, 0).into());
        }
        let Some(id) = self.scripts.as_mut().and_then(VecDeque::pop_front) else {
            return false;
        };
        triggers::run_script(session, 0, &Happening::Start, 0, &mut Vec::new(), id);
        self.done = self.done.saturating_add(1);
        true
    }
}

/// `sim.start` in one go: the slices run to their end.
pub(crate) fn whole(session: &mut Session) -> Result<Value, CommandError> {
    let begun = crate::play_cmds::begin(session)?;
    let mut starting = Starting::new(session, begun);
    let mut evaluator = None;
    while starting.step(session, &mut evaluator) {}
    crate::play_cmds::finish(session, starting.begun)
}

impl Session {
    /// Begins `sim.start` without running what waits for the start: [`Session::start_some`]
    /// does that. Refused as `sim.start` is.
    pub fn start_begin(&mut self) -> Result<(), CommandError> {
        self.finish_start();
        let started = self.nested(|session| {
            crate::play_cmds::begin(session).map(|begun| Starting::new(session, begun))
        });
        let starting = started.map_err(|e| e.for_command("sim.start"))?;
        self.starting = Some(Box::new(starting));
        Ok(())
    }

    /// Goes on with the start while `more` says so, and at least one command of it: the answer
    /// of `sim.start` once it is over, `None` while something is left (or no start is under
    /// way).
    pub fn start_some(
        &mut self,
        more: &mut dyn FnMut() -> bool,
    ) -> Option<Result<Value, CommandError>> {
        let mut starting = self.starting.take()?;
        let mut evaluator = None;
        while self.nested(|session| starting.step(session, &mut evaluator)) {
            if !more() {
                self.starting = Some(starting);
                return None;
            }
        }
        Some(
            self.nested(|session| crate::play_cmds::finish(session, starting.begun))
                .map_err(|e| e.for_command("sim.start")),
        )
    }

    /// How many of the commands and scripts that wait for the start are over, and how many
    /// there are; `None` while no start is under way.
    pub fn start_progress(&self) -> Option<(u64, u64)> {
        self.starting
            .as_ref()
            .map(|s| (s.done.min(s.total), s.total))
    }

    /// Ends a start that is under way: a command from outside never meets half of one.
    pub(crate) fn finish_start(&mut self) {
        // Its answer is the one who began it's; a start that began is refused no more.
        let _ = self.start_some(&mut || true);
    }
}

#[cfg(test)]
mod tests {
    use crate::Session;
    use gamecraft_world::World;
    use serde_json::{Value, json};

    /// A world whose start places things by triggers (one of them refused half-way, one fired
    /// by a variable another sets, one with an expression, one turned off) and by scripts.
    fn session() -> Session {
        let add = |name: &str, x: f64| json!({"command": "entity.add", "params": {"name": name, "position": [x, 0, 0]}});
        let mut s = Session::new(World::new("Start", 5));
        for t in [
            json!({"id": "b", "when": {"event": "start"}, "once": true,
                   "do": [add("One", 1.0), add("Two", 2.0),
                          {"command": "var.set", "params": {"name": "placed", "value": 2}}]}),
            json!({"id": "a", "when": {"event": "start"},
                   "do": [add("Three", 3.0), {"command": "entity.remove", "params": {"id": "Nobody"}}]}),
            json!({"id": "then", "when": {"event": "var", "name": "placed"},
                   "do": [add("Four", 4.0)]}),
            json!({"id": "sum", "when": {"event": "start"},
                   "do": [{"command": "var.set",
                           "params": {"name": "sum", "value": {"expr": "variable(\"placed\") * 3"}}}]}),
            json!({"id": "off", "when": {"event": "start"}, "enabled": false,
                   "do": [add("Never", 9.0)]}),
        ] {
            s.run("trigger.add", &t).unwrap();
        }
        s.run(
            "script.add",
            &json!({"id": "last", "when": {"event": "start"},
                    "source": "emit(\"var.set\", #{name: \"last\", value: variable(\"sum\") + 1});"}),
        )
        .unwrap();
        s
    }

    fn state(s: &Session) -> Value {
        json!([
            gamecraft_world::World::to_json(s.current_world()).unwrap(),
            s.live().unwrap().state_hash().to_string(),
        ])
    }

    #[test]
    fn a_start_in_slices_is_the_start_in_one_go() {
        let mut whole = session();
        let answer = whole.run("sim.start", &json!({})).unwrap();
        assert_eq!(answer["fired"].as_array().unwrap().len(), 5, "{answer}");
        // One command a slice, then two, then all.
        for slice in [1, 2, usize::MAX] {
            let mut s = session();
            s.start_begin().unwrap();
            let (mut slices, mut last) = (0, 0);
            let sliced = loop {
                let (done, total) = s.start_progress().unwrap();
                assert!(
                    done >= last && done <= total,
                    "{done} of {total} after {last}"
                );
                last = done;
                let mut ran = 0;
                let over = s.start_some(&mut || {
                    ran += 1;
                    ran < slice
                });
                slices += 1;
                if let Some(answer) = over {
                    break answer.unwrap();
                }
            };
            assert!(slice > 2 || slices > 3, "{slices} slices of {slice}");
            assert_eq!(sliced, answer, "slices of {slice}");
            assert_eq!(state(&s), state(&whole));
            assert_eq!(s.start_progress(), None);
            // And they step alike.
            let step = json!({"ticks": 30});
            let mut one = whole.clone();
            assert_eq!(
                s.run("sim.step", &step).unwrap(),
                one.run("sim.step", &step).unwrap()
            );
            assert_eq!(
                s.run("journal.get", &json!({})).ok(),
                one.run("journal.get", &json!({})).ok()
            );
        }
    }

    #[test]
    fn a_command_from_outside_never_meets_half_a_start() {
        let mut whole = session();
        whole.run("sim.start", &json!({})).unwrap();
        let mut s = session();
        s.start_begin().unwrap();
        assert!(s.start_some(&mut || false).is_none());
        // It is refused as over a run that is on, and that run has begun whole.
        let why = s.run("sim.start", &json!({})).unwrap_err().to_string();
        assert!(why.contains("already running"), "{why}");
        assert_eq!(state(&s), state(&whole));
        // A start is no change of the document, and a stop ends one that is under way.
        let mut s = session();
        let document = s.document().clone();
        s.start_begin().unwrap();
        s.run("sim.stop", &json!({})).unwrap();
        assert!(!s.is_playing() && s.start_progress().is_none());
        assert!(*s.document() == document);
        assert!(s.start_some(&mut || true).is_none());
    }
}
