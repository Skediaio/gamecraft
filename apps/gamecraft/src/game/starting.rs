//! The start of a game in slices, while the window shows its loading screen
//! (`docs/design/hud.md`, *Loading screens*): Play on the start menu, `--play` and a restart.
//!
//! `sim.start` runs every trigger that waits for the start, which in a game that places its
//! units there takes seconds. A window begins it instead ([`Game::begin_start`]) and goes on
//! for a slice at each frame ([`Game::go_on_starting`]); the view shows how far it is
//! ([`Game::start_progress`]) and holds the ticks until the scene is built
//! ([`Game::hold_ticks`]). What starts is what starts in one go
//! (`gamecraft_engine::Session::start_some`). A game that is not a window starts in one go, and
//! so does one that starts for a session of peers, whose command follows at once.
//!
//! While the screen is over a world the player has not seen yet, keys, the pointer and the pads
//! are nobody's, for a world that opens and a session that is joined as for a start
//! ([`Game::behind_the_screen`]).

use super::Game;
use gamecraft_automation::PressBegun;
use gamecraft_project::menu::{MenuCommand, Target};
use serde_json::{Map, Value};
use web_time::Instant;

/// How long a restart may take without a loading screen: a small game plays again at once.
const RESTART_MS: f64 = 80.0;

/// A start under way.
pub(super) struct Beginning {
    /// Whether the simulation was made, and only what waits for the start is left.
    begun: bool,
    /// Whether a frame has yet to show the loading screen before anything is done.
    unseen: bool,
    /// How long its slices took so far, milliseconds.
    ms: f64,
    /// The row of the start menu to run once the game plays.
    then: Option<Then>,
    /// What is told when it is over.
    told: Option<&'static str>,
    /// The commands a menu's `restart` brought for the new world.
    commands: Vec<MenuCommand>,
}

/// A row of the start menu that waits for the start: its operation, and the press to say what
/// came of it under.
pub(super) struct Then {
    act: Map<String, Value>,
    press: Option<(Target, PressBegun)>,
}

impl Game {
    /// Begins to start the simulation: in one go, or in slices when the window asked for them
    /// ([`super::Start::slices`]). The row `act` of the start menu runs once it plays.
    pub(super) fn begin_start(&mut self, act: Option<&Map<String, Value>>) {
        if !self.slices {
            self.start();
            return;
        }
        self.beginning = Some(Beginning {
            begun: false,
            unseen: false,
            ms: 0.0,
            then: act.map(|act| Then {
                act: act.clone(),
                press: None,
            }),
            told: None,
            commands: Vec::new(),
        });
    }

    /// [`Game::begin_start`] before the window has shown anything (`--play`): the loading
    /// screen comes first.
    pub(super) fn begin_start_unseen(&mut self) {
        self.begin_start(None);
        if let Some(beginning) = &mut self.beginning {
            beginning.unseen = true;
        }
    }

    /// Starts again after a stop: at once when it takes less than [`RESTART_MS`].
    /// The commands of `then` run once it plays, before a frame shows the new world.
    pub(super) fn begin_restart(&mut self, then: &[MenuCommand]) {
        self.begin_start(None);
        match &mut self.beginning {
            Some(beginning) => {
                beginning.told = Some("Restarted");
                beginning.commands = then.to_vec();
                self.go_on_starting(RESTART_MS);
            }
            None => {
                self.told.push("Restarted".to_string());
                self.for_the_new_world(then);
            }
        }
    }

    /// The press the row that waits for the start came of; given back when none waits.
    pub(super) fn press_waits(&mut self, target: &Target, begun: PressBegun) -> Option<PressBegun> {
        match self.beginning.as_mut().and_then(|b| b.then.as_mut()) {
            Some(then) if then.press.is_none() => {
                then.press = Some((target.clone(), begun));
                None
            }
            _ => Some(begun),
        }
    }

    /// Whether a start is under way: its commands are not all over yet.
    pub(super) fn beginning(&self) -> bool {
        self.beginning.is_some()
    }

    /// Whether the loading screen is over a game the player has not seen yet: a start, from
    /// the first of its commands to the last of its scene, and a world that opens or a session
    /// that is joined, until its menu is seen. Keys, the pointer and the pads are nobody's
    /// meanwhile ([`Game::input`], [`Game::wheel`], [`Game::pad`], [`Game::look`],
    /// [`Game::cursor`], [`Game::text`]); what must work behind the screen does not come
    /// through them: closing the window is the window's own, a control line is the host's
    /// ([`Game::control`]), and Back on a failed loading is the window's and the view's.
    ///
    /// A start's commands are the game's own knowledge ([`Game::beginning`]); its scene is the
    /// view's, said with the ticks that wait ([`Game::hold_ticks`]); and what the view says of
    /// its screen stands for a start as for an opening ([`Game::hold_input`]).
    pub(super) fn behind_the_screen(&self) -> bool {
        self.beginning() || self.held || self.input_held
    }

    /// How many of the commands that wait for the start are over, of how many; `None` while no
    /// start is under way.
    pub fn start_progress(&self) -> Option<(u64, u64)> {
        self.beginning()
            .then(|| self.session().start_progress().unwrap_or((0, 0)))
    }

    /// Whether the window still builds the scene of a game that has just started: no tick runs
    /// before the player sees it.
    pub fn hold_ticks(&mut self, on: bool) {
        self.held = on;
    }

    /// The view's loading screen is over a world the player has not seen yet
    /// ([`crate::view::GameView::loading_unseen`]): keys, the pointer and the pads are nobody's
    /// until it is gone ([`Game::behind_the_screen`]). Said by the view once a frame. A click
    /// that comes meanwhile is nobody's: it is not kept for when the screen is gone.
    ///
    /// When the screen comes, all that is held is let go, as when the window loses the
    /// keyboard ([`Game::release_keys`], [`Game::release_mouse`]): a release that arrives behind
    /// the screen is nobody's, so a button or a key held then would stay down until it was
    /// pressed again. Said once, at the screen's coming: a key still held after that does not
    /// come back by itself, for the platform's repeat of it is not a press
    /// ([`crate::keys::key_event`]).
    pub fn hold_input(&mut self, on: bool) {
        if on && !self.input_held {
            self.release_keys();
            self.release_mouse();
        }
        self.input_held = on;
    }

    /// How long a slice of a start is, milliseconds ([`crate::view::GameView::slice_ms`]).
    pub fn slice_for(&mut self, ms: f64) {
        self.slice_ms = ms;
    }

    /// One frame of a start under way: a slice of it.
    pub(super) fn starting_frame(&mut self) {
        match &mut self.beginning {
            Some(beginning) if beginning.unseen => beginning.unseen = false,
            Some(_) => self.go_on_starting(self.slice_ms),
            None => {}
        }
    }

    /// Runs what is left of a start under way.
    pub(super) fn end_starting(&mut self) {
        if self.beginning() {
            self.go_on_starting(f64::INFINITY);
        }
    }

    /// Goes on with the start for `budget_ms`: the simulation is made, then the commands that
    /// wait for the start run one by one (one at least), then the row that was pressed.
    fn go_on_starting(&mut self, budget_ms: f64) {
        let Some(mut beginning) = self.beginning.take() else {
            return;
        };
        let clock = Instant::now();
        let ms = || clock.elapsed().as_secs_f64() * 1000.0;
        let session = self.session_mut();
        let mut failed = None;
        if !beginning.begun {
            beginning.begun = true;
            if let Err(e) = session.start_begin() {
                failed = Some(e.to_string());
            }
        }
        if session.start_progress().is_some() {
            match session.start_some(&mut || ms() < budget_ms) {
                None => {
                    beginning.ms += ms();
                    self.beginning = Some(beginning);
                    return;
                }
                Some(Err(e)) => failed = Some(e.to_string()),
                Some(Ok(_)) => {}
            }
        }
        self.start.sim_start_ms = beginning.ms + ms();
        let then = beginning.then;
        if !self.session().is_playing() {
            // It cannot start (or a control line stopped it): the menu says why.
            if let Some(why) = failed {
                self.error(why.clone());
                match then.and_then(|then| then.press) {
                    Some((target, begun)) => {
                        self.host.menu_press_end(&target, begun, &Err(why));
                    }
                    None => self.session_mut().menu_refusal(Some(why)),
                }
            }
            return;
        }
        self.started();
        if let Some(told) = beginning.told {
            self.told.push(told.to_string());
        }
        self.for_the_new_world(&beginning.commands);
        if let Some(Then { act, press }) = then {
            let answer = self.menu_act_started(&act);
            if let Some((target, begun)) = press {
                self.host.menu_press_end(&target, begun, &answer);
            }
        }
    }
}
