//! The game master's actions and the layer that binds them while the mode is on.
//!
//! The actions are the engine's (`gamecraft_engine::controls::ACTIONS`, group *game master*):
//! a pack's `controls.json` and `input.bind` can name them in any game. Their bindings come
//! from here, as the mode's own layer ([`layer`]), which the window installs in the host's
//! action map when the world turns the mode on and takes off when it turns it off
//! ([`install`]). So a world without the game master binds nothing of theirs, and a world
//! with it binds them under the packs' and the user's layers, where a game and a player
//! rebind them like any other action (`docs/design/controls.md`, *A mode's layer*).
//!
//! The free camera's flight is not bound here: it reuses `move_forward`, `move_right` and
//! `run`, so whoever moved the character's keys moves the camera's.

use gamecraft_engine::controls::{ActionMap, Binding, Device, Input, Layer, Modifier, Modifiers};
use std::collections::BTreeMap;

/// The id of the mode in the host's action map ([`ActionMap::set_mode`]): the same word as
/// the world's rule (`view.game_master`).
pub const MODE: &str = "game_master";

/// The ids of the game master's actions, as `input.actions` lists them.
pub mod actions {
    /// Play or direct: the switch between the window's own character and the mode.
    pub const TOGGLE: &str = "game_master";
    /// Rise (held).
    pub const UP: &str = "gm_up";
    /// Descend (held).
    pub const DOWN: &str = "gm_down";
    /// The selection holds where it stands.
    pub const HOLD: &str = "gm_hold";
    /// A patrol route: click the points, confirm ends.
    pub const PATROL: &str = "gm_patrol";
    /// The next formation of the next order.
    pub const FORMATION: &str = "gm_formation";
    /// Play the selected character; the same key gives it back.
    pub const TAKE_OVER: &str = "gm_take_over";
    /// Remove the selection.
    pub const DELETE: &str = "gm_delete";
    /// The list of prefabs to place, or away from it.
    pub const PLACE: &str = "gm_place";
    /// Turn the prefab to place.
    pub const ROTATE: &str = "gm_rotate";
    /// Place the selection again beside itself.
    pub const DUPLICATE: &str = "gm_duplicate";
    /// Take the game master's last edit back.
    pub const UNDO: &str = "gm_undo";
    /// Do again what was taken back.
    pub const REDO: &str = "gm_redo";
    /// Confirm: the highlighted prefab, the patrol's points.
    pub const CONFIRM: &str = "gm_confirm";
    /// The line above in the list.
    pub const LIST_UP: &str = "gm_list_up";
    /// The line below in the list.
    pub const LIST_DOWN: &str = "gm_list_down";
    /// The last character of the search.
    pub const ERASE: &str = "gm_erase";
    /// The next panel of rows: the inspector, the world panel, none.
    pub const PANEL: &str = "gm_panel";
    /// Less of the chosen row of the panel.
    pub const LESS: &str = "gm_less";
    /// More of the chosen row of the panel.
    pub const MORE: &str = "gm_more";
    /// The selected characters become a group, or leave theirs.
    pub const GROUP: &str = "gm_group";
    /// The keys panel: every action of the mode and its key.
    pub const HELP: &str = "gm_help";
    /// Show or hide the badges over the characters.
    pub const BADGES: &str = "gm_badges";
    /// The inspector panel, open or closed.
    pub const PANEL_INSPECTOR: &str = "gm_panel_inspector";
    /// The world panel, open or closed.
    pub const PANEL_WORLD: &str = "gm_panel_world";
    /// The sides panel, open or closed.
    pub const PANEL_SIDES: &str = "gm_panel_sides";
}

/// What a press of one of the mode's buttons asks of the mode. The camera's rise and descent
/// are held levels, read by the window each frame, not commands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Command {
    /// Play or direct.
    Toggle,
    /// The selection holds.
    Hold,
    /// A patrol route.
    Patrol,
    /// The next formation.
    Formation,
    /// Take a character over, or give it back.
    TakeOver,
    /// Remove the selection.
    Delete,
    /// The list of prefabs.
    Place,
    /// Turn the prefab to place, or the selection.
    Rotate,
    /// Place the selection again beside itself.
    Duplicate,
    /// Take the last edit back.
    Undo,
    /// Do again what was taken back.
    Redo,
    /// Confirm.
    Confirm,
    /// The line above.
    ListUp,
    /// The line below.
    ListDown,
    /// Erase a character of the search.
    Erase,
    /// The next panel of rows.
    Panel,
    /// Less of the chosen row.
    Less,
    /// More of the chosen row.
    More,
    /// Group the selection, or take it out of its group.
    Group,
    /// The keys panel, open or closed.
    Help,
    /// The badges, shown or hidden.
    Badges,
    /// The inspector panel, open or closed.
    PanelInspector,
    /// The world panel, open or closed.
    PanelWorld,
    /// The sides panel, open or closed.
    PanelSides,
}

impl Command {
    /// Every command, with its action's id.
    pub const ALL: &[Command] = &[
        Command::Toggle,
        Command::Hold,
        Command::Patrol,
        Command::Formation,
        Command::TakeOver,
        Command::Delete,
        Command::Place,
        Command::Rotate,
        Command::Duplicate,
        Command::Undo,
        Command::Redo,
        Command::Confirm,
        Command::ListUp,
        Command::ListDown,
        Command::Erase,
        Command::Panel,
        Command::Less,
        Command::More,
        Command::Group,
        Command::Help,
        Command::Badges,
        Command::PanelInspector,
        Command::PanelWorld,
        Command::PanelSides,
    ];

    /// The id of the action that fires this command.
    pub const fn id(self) -> &'static str {
        match self {
            Command::Toggle => actions::TOGGLE,
            Command::Hold => actions::HOLD,
            Command::Patrol => actions::PATROL,
            Command::Formation => actions::FORMATION,
            Command::TakeOver => actions::TAKE_OVER,
            Command::Delete => actions::DELETE,
            Command::Place => actions::PLACE,
            Command::Rotate => actions::ROTATE,
            Command::Duplicate => actions::DUPLICATE,
            Command::Undo => actions::UNDO,
            Command::Redo => actions::REDO,
            Command::Confirm => actions::CONFIRM,
            Command::ListUp => actions::LIST_UP,
            Command::ListDown => actions::LIST_DOWN,
            Command::Erase => actions::ERASE,
            Command::Panel => actions::PANEL,
            Command::Less => actions::LESS,
            Command::More => actions::MORE,
            Command::Group => actions::GROUP,
            Command::Help => actions::HELP,
            Command::Badges => actions::BADGES,
            Command::PanelInspector => actions::PANEL_INSPECTOR,
            Command::PanelWorld => actions::PANEL_WORLD,
            Command::PanelSides => actions::PANEL_SIDES,
        }
    }

    /// The command of an action's id; `None` for any other action.
    pub fn of(id: &str) -> Option<Command> {
        Command::ALL.iter().copied().find(|c| c.id() == id)
    }
}

/// The mode's own layer: what each of its actions is bound to while the world turns it on.
///
/// | Action | Keys |
/// |---|---|
/// | `game_master` | `F10` |
/// | `gm_up` | `KeyE` |
/// | `gm_down` | `KeyQ` |
/// | `gm_hold` | `KeyH` |
/// | `gm_patrol` | `KeyT` |
/// | `gm_formation` | `KeyF` |
/// | `gm_take_over` | `KeyG` |
/// | `gm_delete` | `Delete` |
/// | `gm_place` | `Tab` |
/// | `gm_rotate` | `KeyR` |
/// | `gm_duplicate` | `ctrl+KeyD` |
/// | `gm_undo` | `KeyZ` |
/// | `gm_redo` | `KeyY` |
/// | `gm_confirm` | `Enter`, `NumpadEnter` |
/// | `gm_list_up` | `ArrowUp` |
/// | `gm_list_down` | `ArrowDown` |
/// | `gm_erase` | `Backspace` |
/// | `gm_panel` | `KeyI` |
/// | `gm_less`, `gm_more` | `ArrowLeft`, `ArrowRight` |
/// | `gm_group` | `KeyC` |
/// | `gm_help` | nothing by default: the chips' last chip opens the keys panel |
/// | `gm_badges` | nothing by default: the chips' `badges` chip hides and shows them |
/// | `gm_panel_inspector`, `gm_panel_world`, `gm_panel_sides` | nothing by default: a segment of the left panel's head opens each |
///
/// `KeyE` is `interact` in the engine's defaults, so the listing reports the two as a
/// conflict while the mode is on: both act, and nothing comes of `interact` while the
/// window's own character stands parked. A game that wants no conflict rebinds either.
///
/// `KeyC` is the group's. The duplicate is `ctrl+KeyD`, a chord as in every editor: the two
/// were both on C while the steering and the placing of the sprint were merged (2026-12-18),
/// and two of the mode's actions on one key would both act at one press (the test
/// `no_two_of_the_mode_s_actions_share_a_key` keeps them apart). A binding with its modifier
/// wins over the plain `KeyD` of the camera's `move_right`, so the camera does not slide for it.
///
/// `gm_help` is not bound: the keys panel opens from the chips' last chip (`gm_help`,
/// `docs/design/game-master-ui.md`, *On demand*), and a pack or a player binds the key. So is
/// `gm_badges`: the badges are hidden and shown from the chips' `badges` chip.
pub fn layer() -> Layer {
    let mut layer = Layer::new();
    layer.set(actions::TOGGLE, vec![Binding::press(Input::F10)]);
    layer.set(actions::UP, vec![Binding::press(Input::KeyE)]);
    layer.set(actions::DOWN, vec![Binding::press(Input::KeyQ)]);
    layer.set(actions::HOLD, vec![Binding::press(Input::KeyH)]);
    layer.set(actions::PATROL, vec![Binding::press(Input::KeyT)]);
    layer.set(actions::FORMATION, vec![Binding::press(Input::KeyF)]);
    layer.set(actions::TAKE_OVER, vec![Binding::press(Input::KeyG)]);
    layer.set(actions::DELETE, vec![Binding::press(Input::Delete)]);
    layer.set(actions::PLACE, vec![Binding::press(Input::Tab)]);
    layer.set(actions::ROTATE, vec![Binding::press(Input::KeyR)]);
    // C is the group's (`gm_group`), so the duplicate is a chord, as in every editor. A
    // binding with its modifier wins over the plain `KeyD` of the camera's `move_right`.
    layer.set(
        actions::DUPLICATE,
        vec![Binding::with(Input::KeyD, Modifiers::only(Modifier::Ctrl))],
    );
    layer.set(actions::UNDO, vec![Binding::press(Input::KeyZ)]);
    layer.set(actions::REDO, vec![Binding::press(Input::KeyY)]);
    layer.set(
        actions::CONFIRM,
        vec![
            Binding::press(Input::Enter),
            Binding::press(Input::NumpadEnter),
        ],
    );
    layer.set(actions::LIST_UP, vec![Binding::press(Input::ArrowUp)]);
    layer.set(actions::LIST_DOWN, vec![Binding::press(Input::ArrowDown)]);
    layer.set(actions::ERASE, vec![Binding::press(Input::Backspace)]);
    layer.set(actions::PANEL, vec![Binding::press(Input::KeyI)]);
    layer.set(actions::LESS, vec![Binding::press(Input::ArrowLeft)]);
    layer.set(actions::MORE, vec![Binding::press(Input::ArrowRight)]);
    layer.set(actions::GROUP, vec![Binding::press(Input::KeyC)]);
    layer
}

/// Puts the mode's layer into `map` when the world turns the mode `on`, and takes it off when
/// it turns it off. The window calls this at its start and whenever the rule changes.
pub fn install(map: &mut ActionMap, on: bool) {
    map.set_mode(MODE, on.then(layer));
}

/// The key cap of a binding, as a chip shows it: the modifiers as the engine names them, each
/// with a capital (`Ctrl`, `Shift`, `Alt`), and the input's label (`KeyD` reads `D`):
/// `Ctrl+D`, `H`, `F10`. ([`ActionMap::key_label`] gives the input alone, which for a chord
/// is the key of another action: plain `D` flies the camera.)
pub fn cap(binding: &Binding) -> String {
    let mut text = String::new();
    for (held, name) in [
        (binding.modifiers.ctrl, "Ctrl"),
        (binding.modifiers.shift, "Shift"),
        (binding.modifiers.alt, "Alt"),
    ] {
        if held {
            if !text.is_empty() {
                text.push('+');
            }
            text.push_str(name);
        }
    }
    if !text.is_empty() {
        text.push('+');
    }
    text.push_str(&binding.input.label());
    text
}

/// The first binding of `bindings` on a keyboard, else on a mouse, else on a pad, as
/// [`ActionMap::key_label`] picks one.
fn first_cap(bindings: &[Binding]) -> Option<String> {
    [Device::Keyboard, Device::Mouse, Device::Pad]
        .iter()
        .find_map(|device| bindings.iter().find(|b| b.input.device() == *device))
        .map(cap)
}

/// The key caps of the mode's actions as the host binds them: what the chips and the keys
/// panel show. The window hands them over whenever the controls' layers change
/// ([`KeyCaps::of`]); a host that gave none has the mode's own layer ([`layer`]), so a chip
/// reads `Ctrl+D` for the duplicate as the mode binds it. An action nothing is bound to has
/// no cap.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeyCaps {
    /// The caps a host told, by action; empty: the mode's own layer stands in.
    told: BTreeMap<&'static str, Option<String>>,
}

impl KeyCaps {
    /// Every action of the mode as `map` binds it: `None` where nothing is bound.
    pub fn of(map: &ActionMap) -> KeyCaps {
        let told = Command::ALL
            .iter()
            .filter_map(|command| {
                map.bindings(command.id())
                    .map(|_| (command.id(), first_cap(&map.live_bindings(command.id()))))
            })
            .chain([actions::UP, actions::DOWN].into_iter().filter_map(|id| {
                map.bindings(id)
                    .map(|_| (id, first_cap(&map.live_bindings(id))))
            }))
            .collect();
        KeyCaps { told }
    }

    /// The cap of `action`: the host's where it told one, else the mode's own layer's first
    /// binding; `None` where nothing is bound, or for an action that is not the mode's.
    pub fn get(&self, action: &str) -> Option<String> {
        if let Some(told) = self.told.get(action) {
            return told.clone();
        }
        let own = Command::of(action).is_some() || [actions::UP, actions::DOWN].contains(&action);
        own.then(|| first_cap(layer().get(action).unwrap_or(&[])))
            .flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_engine::controls::Resolver;

    #[test]
    fn every_command_is_an_engine_action_of_the_game_master_group() {
        for command in Command::ALL {
            let action = gamecraft_engine::controls::action_of(command.id())
                .unwrap_or_else(|| panic!("`{}` is not an action", command.id()));
            assert_eq!(Command::of(action.id.as_ref()), Some(*command));
            assert_eq!(
                action.group,
                gamecraft_engine::controls::Group::GameMaster,
                "{}",
                action.id
            );
            assert_eq!(action.output, gamecraft_engine::controls::Output::Window);
            assert!(action.defaults.is_empty(), "bound by the mode's layer only");
        }
        assert_eq!(Command::of("pause"), None);
        assert_eq!(Command::of("jump"), None);
    }

    #[test]
    fn the_layer_binds_every_command_and_the_two_levels() {
        let layer = layer();
        for id in [
            actions::TOGGLE,
            actions::UP,
            actions::DOWN,
            actions::HOLD,
            actions::PATROL,
            actions::FORMATION,
            actions::TAKE_OVER,
            actions::DELETE,
            actions::PLACE,
            actions::ROTATE,
            actions::DUPLICATE,
            actions::UNDO,
            actions::REDO,
            actions::CONFIRM,
            actions::LIST_UP,
            actions::LIST_DOWN,
            actions::ERASE,
            actions::PANEL,
            actions::LESS,
            actions::MORE,
            actions::GROUP,
        ] {
            let list = layer.get(id).unwrap_or_else(|| panic!("{id} is not bound"));
            assert!(!list.is_empty(), "{id}");
        }
        // Nothing of the player's own actions moves.
        for own in [
            "move_forward",
            "interact",
            "jump",
            "fire",
            "release",
            "pause",
        ] {
            assert!(layer.get(own).is_none(), "{own}");
        }
        // On and off: the map has the layer or not, and the revision moves.
        let mut map = ActionMap::defaults();
        let before = map.revision();
        install(&mut map, true);
        assert_eq!(
            map.bindings(actions::TOGGLE),
            Some((
                &[Binding::press(Input::F10)][..],
                gamecraft_engine::controls::Source::Mode
            ))
        );
        assert_eq!(map.revision(), before + 1);
        install(&mut map, false);
        assert!(map.mode(MODE).is_none());
        assert!(map.bindings(actions::TOGGLE).unwrap().0.is_empty());
        assert_eq!(map.revision(), before + 2);
    }

    #[test]
    fn no_two_of_the_mode_s_actions_share_a_key() {
        // Two of the mode's actions on one key would both act at one press: the engine reports
        // that as a conflict and never picks one (`gamecraft_engine::controls`, `conflicts`).
        // While the sprint's steering and its placing were merged, `gm_group` and
        // `gm_duplicate` were both on C (2026-12-18).
        let mut map = ActionMap::defaults();
        install(&mut map, true);
        let conflicts = map.conflicts();
        // The listing sees the mode's layer at all: `KeyE` is `interact` below it.
        assert!(
            conflicts.iter().any(|c| c.input == Input::KeyE),
            "the mode's layer is not listed: {conflicts:?}"
        );
        for conflict in &conflicts {
            let mine: Vec<&str> = conflict
                .actions
                .iter()
                .filter(|(id, _)| Command::of(id).is_some())
                .map(|(id, _)| id.as_str())
                .collect();
            assert!(
                mine.len() <= 1,
                "two of the mode's actions are on {:?}: {mine:?} (all there: {:?})",
                conflict.input,
                conflict.actions
            );
        }
    }

    #[test]
    fn the_keys_action_is_the_mode_s_and_unbound_by_default() {
        // `gm_help` is an engine action of the game master's group that the mode's layer
        // leaves unbound: the chips' last chip opens the keys panel, and a pack or a player
        // binds the key. It never shares a key with another of the mode's actions.
        assert_eq!(Command::of(actions::HELP), Some(Command::Help));
        assert_eq!(Command::Help.id(), "gm_help");
        let layer = layer();
        assert!(layer.get(actions::HELP).is_none(), "unbound by default");
        assert!(KeyCaps::default().get(actions::HELP).is_none());
        // A host that binds it: the cap is its key.
        let mut map = ActionMap::defaults();
        install(&mut map, true);
        let _ = map.bind(actions::HELP, Binding::press(Input::F1), true);
        assert_eq!(KeyCaps::of(&map).get(actions::HELP), Some("F1".into()));
    }

    #[test]
    fn the_badges_action_is_the_mode_s_and_unbound_by_default() {
        // `gm_badges` is an engine action of the game master's group that the mode's layer
        // leaves unbound (2026-12-11, gmbadges-review): the badges chip hides and shows the
        // badges, and a pack or a player binds the key.
        assert_eq!(Command::of(actions::BADGES), Some(Command::Badges));
        assert_eq!(Command::Badges.id(), "gm_badges");
        assert!(
            gamecraft_engine::controls::action_of(actions::BADGES).is_some(),
            "the engine lists the action"
        );
        assert!(layer().get(actions::BADGES).is_none(), "unbound by default");
        assert!(KeyCaps::default().get(actions::BADGES).is_none());
        let mut map = ActionMap::defaults();
        install(&mut map, true);
        let _ = map.bind(actions::BADGES, Binding::press(Input::F2), true);
        assert_eq!(KeyCaps::of(&map).get(actions::BADGES), Some("F2".into()));
    }

    #[test]
    fn a_key_cap_names_the_modifiers_and_the_key_as_a_chip_shows_them() {
        // The duplicate is a chord: its cap says so, where the engine's own `key_label` gives
        // the key alone (plain D is the camera's).
        let mut map = ActionMap::defaults();
        install(&mut map, true);
        assert_eq!(map.key_label(actions::DUPLICATE).as_deref(), Some("D"));
        let caps = KeyCaps::of(&map);
        assert_eq!(caps.get(actions::DUPLICATE), Some("Ctrl+D".into()));
        assert_eq!(caps.get(actions::HOLD), Some("H".into()));
        assert_eq!(caps.get(actions::TOGGLE), Some("F10".into()));
        assert_eq!(caps.get(actions::UP), Some("E".into()));
        assert_eq!(caps.get(actions::HELP), None, "unbound: no cap");
        assert_eq!(caps.get("fire"), None, "not the mode's action");
        // A rebound key shows: the user's layer wins.
        let chord = Binding::with(Input::KeyJ, Modifiers::only(Modifier::Shift));
        let _ = map.bind(actions::HOLD, chord, true);
        assert_eq!(KeyCaps::of(&map).get(actions::HOLD), Some("Shift+J".into()));
        // Without a host the mode's own layer stands in.
        let own = KeyCaps::default();
        assert_eq!(own.get(actions::DUPLICATE), Some("Ctrl+D".into()));
        assert_eq!(own.get(actions::GROUP), Some("C".into()));
    }

    #[test]
    fn ctrl_and_d_is_the_duplicate_s_alone_and_the_camera_s_d_stays_its_own() {
        // The duplicate is a chord: with Ctrl held, the press of D is `gm_duplicate`'s alone
        // and the camera's plain `KeyD` (`move_right`) hears nothing of it. Without Ctrl the
        // key is the camera's, and the duplicate does not act.
        let mut map = ActionMap::defaults();
        install(&mut map, true);
        let mut resolver = Resolver::new(&map);
        resolver.button(Input::ControlLeft, true, 0.0);
        resolver.button(Input::KeyD, true, 10.0);
        assert!(resolver.level(actions::DUPLICATE), "Ctrl and D duplicates");
        assert_eq!(
            resolver.axis("move_right"),
            0.0,
            "the camera does not slide"
        );
        let fired = resolver.take_fired();
        let duplicates = fired
            .iter()
            .filter(|id| id.as_str() == actions::DUPLICATE)
            .count();
        assert_eq!(duplicates, 1, "{fired:?}");
        resolver.button(Input::KeyD, false, 20.0);
        resolver.button(Input::ControlLeft, false, 30.0);
        // Plain D: the camera's.
        resolver.button(Input::KeyD, true, 40.0);
        assert!(!resolver.level(actions::DUPLICATE));
        assert!((resolver.axis("move_right") - 1.0).abs() < 1e-9);
        let fired = resolver.take_fired();
        assert!(
            !fired.iter().any(|id| id.as_str() == actions::DUPLICATE),
            "{fired:?}"
        );
    }
}
