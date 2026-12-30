//! Who may send a command to a shared world (`docs/design/networking.md`, *Game masters and
//! rights*): the right of every command, derived from its scope in this one place and
//! published with the command (`engine.commands` gives `right`), so an agent can ask who may
//! run what (AGENTS.md rule 4).
//!
//! A query may be sent by anyone; a command that changes the world, and a play command that
//! directs it, by a game master; a play command that acts for a character by that character's
//! player (or a game master); the commands that start, stop, save or load the simulation by
//! the host alone; and what is the player's own (the HUD, the menus, the music) by nobody: it
//! stays on the client. The engine only says what a command's right is; the network server
//! checks a seat against it.

use crate::spec::Scope;

/// Who may send a command to a shared world.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Right {
    /// Every seat: it reads only.
    Anyone,
    /// The player of the character the command acts for, and a game master.
    Own,
    /// A game master and the host: it changes or directs the world.
    GameMaster,
    /// The host alone: it starts, stops, steps, saves or loads the shared simulation.
    Host,
    /// Nobody over the network: it is the player's own and stays on the client.
    Local,
}

impl Right {
    /// The right as one word, as `engine.commands` gives it.
    pub fn name(self) -> &'static str {
        match self {
            Right::Anyone => "anyone",
            Right::Own => "own",
            Right::GameMaster => "game_master",
            Right::Host => "host",
            Right::Local => "local",
        }
    }
}

/// The play commands only the host may send: they start, stop, step, rewind, save or load the
/// simulation that every seat shares, or step through the history of the document the host
/// edits.
const HOST: &[&str] = &[
    "sim.start",
    "sim.stop",
    "sim.step",
    "sim.undo",
    "sim.save",
    "sim.load",
    "edit.undo",
    "edit.redo",
];

/// What the parameter of an [`Right::Own`] command names, so the server knows which seat's
/// it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Acts {
    /// A character: the seat must play it.
    Character,
    /// A vehicle: one of the seat's characters must sit in it.
    Vehicle,
    /// A body in somebody's hands: one of the seat's characters must hold it.
    Held,
    /// A body that is down in somebody's hold: one of the seat's characters must drag it.
    Dragged,
}

/// The play commands a player sends for its own character, with the parameter that names what
/// it acts through: the character itself (`entity` of `sim.input`, `by` of `body.pick_up`), the
/// vehicle one of its characters sits in (`vehicle`), or the body one of them holds (`entity`
/// of `body.put_down` and `body.throw`).
const OWN: &[(&str, &str, Acts)] = &[
    ("sim.input", "entity", Acts::Character),
    ("sim.fire", "entity", Acts::Character),
    ("sim.release", "entity", Acts::Character),
    ("vehicle.enter", "entity", Acts::Character),
    ("vehicle.exit", "entity", Acts::Character),
    ("vehicle.aim", "vehicle", Acts::Vehicle),
    ("vehicle.park", "entity", Acts::Vehicle),
    ("body.pick_up", "by", Acts::Character),
    ("body.put_down", "entity", Acts::Held),
    ("body.throw", "entity", Acts::Held),
    ("body.take", "by", Acts::Character),
    ("body.release", "entity", Acts::Dragged),
    // `body.treat`'s treater is `by`; the one it treats is `target`, itself by default.
    ("body.treat", "by", Acts::Character),
];

/// The commands that are the player's own: its screen, its menus, its music and its records,
/// outside the world, the hash and the journal.
const LOCAL: &[&str] = &[
    "hud.set",
    "hud.check",
    "ui.open",
    "ui.close",
    "ui.act",
    "ui.setting",
    "music.play",
    "music.stop",
    "audio.player.set",
    "record.set",
    "record.remove",
    "prefab.picture",
];

/// The play commands that only read (an inspection, a query of the physics): anyone may send
/// them, as a query.
const READS: &[&str] = &[
    "sim.state",
    "door.inspect",
    "joint.inspect",
    "vehicle.inspect",
    "tool.inspect",
    "body.assembly",
    "query.shape_cast",
    "query.overlap",
    "query.contacts",
];

/// The right of the command `name` of scope `scope`. A play command none of the lists names
/// directs the world: a game master's.
pub fn right_of(name: &str, scope: Scope) -> Right {
    if LOCAL.contains(&name) {
        return Right::Local;
    }
    match scope {
        Scope::Query => Right::Anyone,
        Scope::World => Right::GameMaster,
        Scope::Play if HOST.contains(&name) => Right::Host,
        Scope::Play if OWN.iter().any(|(own, ..)| *own == name) => Right::Own,
        Scope::Play if READS.contains(&name) => Right::Anyone,
        Scope::Play => Right::GameMaster,
    }
}

/// The parameter of an [`Right::Own`] command that names what it acts for: `entity` for the
/// character itself (`by` for `body.pick_up`), `vehicle` for the vehicle one of the player's
/// characters sits in, `entity` for the body one of them holds. `None` for any other command.
pub fn own_param(name: &str) -> Option<&'static str> {
    own_target(name).map(|(param, _)| param)
}

/// The parameter of an [`Right::Own`] command and what it names ([`Acts`]). `None` for any
/// other command.
pub fn own_target(name: &str) -> Option<(&'static str, Acts)> {
    OWN.iter()
        .find_map(|(own, param, acts)| (*own == name).then_some((*param, *acts)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Session;

    #[test]
    fn every_named_command_exists_with_the_scope_its_list_needs() {
        let session = Session::new(crate::example_world());
        let scope = |name: &str| {
            session
                .spec(name)
                .map(|s| s.scope)
                .unwrap_or_else(|| panic!("{name} is not a command"))
        };
        for name in HOST.iter().chain(READS) {
            assert_eq!(scope(name), Scope::Play, "{name}");
        }
        for (name, param, _) in OWN {
            assert_eq!(scope(name), Scope::Play, "{name}");
            let spec = session.spec(name).unwrap();
            assert!(
                spec.params.iter().any(|p| p.name == *param),
                "{name} has no parameter `{param}`"
            );
        }
        for name in LOCAL {
            scope(name);
        }
    }

    #[test]
    fn rights_follow_the_scope_and_the_lists() {
        assert_eq!(right_of("entity.get", Scope::Query), Right::Anyone);
        assert_eq!(right_of("entity.add", Scope::World), Right::GameMaster);
        assert_eq!(right_of("sim.stop", Scope::Play), Right::Host);
        assert_eq!(right_of("sim.input", Scope::Play), Right::Own);
        assert_eq!(right_of("body.impulse", Scope::Play), Right::GameMaster);
        assert_eq!(right_of("hud.set", Scope::Play), Right::Local);
        assert_eq!(right_of("sim.state", Scope::Play), Right::Anyone);
        assert_eq!(own_param("vehicle.aim"), Some("vehicle"));
        assert_eq!(own_target("vehicle.park"), Some(("entity", Acts::Vehicle)));
        assert_eq!(own_param("sim.fire"), Some("entity"));
        assert_eq!(own_param("entity.add"), None);
        // `body.pick_up`'s `entity` is the body: the character that takes it is `by`.
        assert_eq!(own_target("body.pick_up"), Some(("by", Acts::Character)));
        assert_eq!(own_target("body.put_down"), Some(("entity", Acts::Held)));
        assert_eq!(own_target("body.throw"), Some(("entity", Acts::Held)));
        // `body.take`'s `entity` is the body that is down: the character that takes hold is
        // `by`; `body.release` acts for the one that drags it.
        assert_eq!(own_target("body.take"), Some(("by", Acts::Character)));
        assert_eq!(own_target("body.treat"), Some(("by", Acts::Character)));
        assert_eq!(right_of("body.treat", Scope::Play), Right::Own);
        assert_eq!(own_target("body.release"), Some(("entity", Acts::Dragged)));
        assert_eq!(Right::GameMaster.name(), "game_master");
    }

    #[test]
    fn every_command_has_a_right_named_in_one_word() {
        let session = Session::new(crate::example_world());
        for spec in session.specs() {
            let right = spec.right();
            assert!(!right.name().contains(' '), "{}", spec.name);
            if spec.scope == Scope::World {
                assert_eq!(right, Right::GameMaster, "{}", spec.name);
            }
        }
    }
}
