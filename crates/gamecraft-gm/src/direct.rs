//! Steering from the window: the state and the handlers of what the game master directs with
//! the mouse and a few keys on top of the selection and the plain orders: orders that wait
//! (Shift), the waypoints drawn, dragged and taken off ([`crate::waypoints`]), groups, and the
//! three panels of rows, the inspector ([`crate::attributes`]), the world panel
//! ([`crate::world_panel`]) and the sides panel ([`crate::sides`]). Every change is a command
//! of the engine, sent as an agent would.

use crate::attributes::{self, Act, FORMATION_TAG_PREFIX, Row, side_of, tagged};
use crate::controls::Command;
use crate::orders::Formation;
use crate::sides;
use crate::waypoints::{self, Chain, GROUP_VIEW_HEIGHT_M, Group};
use crate::world_panel::{self, QuickMove};
use crate::{Ctx, Gm, PANEL_REFRESH_S};
use gamecraft_engine::controls::Input;
use gamecraft_math::DVec3;
use gamecraft_project::locale::Translate;
use gamecraft_render::Tracer;
use gamecraft_world::{EntityId, World};
use serde_json::{Value, json};

/// The point the world panel's `gm.overview` asks round: far outside any world, so the answer
/// lists the weather, the objectives, the timers and the teams and no character.
const NOWHERE: [f64; 2] = [9.0e8, 9.0e8];

/// Which panel of rows is open.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Panel {
    /// None.
    #[default]
    Closed,
    /// The selection's attributes.
    Inspector,
    /// The time, the weather, the objectives and the timers, and the pack's quick moves.
    World,
    /// The sides of the world, their counts and how they stand to each other.
    Sides,
}

impl Panel {
    /// The panel the key opens after this one.
    pub fn next(self) -> Panel {
        match self {
            Panel::Closed => Panel::Inspector,
            Panel::Inspector => Panel::World,
            Panel::World => Panel::Closed,
            // Not in the key's cycle: its segment of the head opens it.
            Panel::Sides => Panel::Closed,
        }
    }

    /// Its name in a sentence.
    pub fn said(self) -> &'static str {
        match self {
            Panel::Closed => "no panel",
            Panel::Inspector => "the inspector",
            Panel::World => "the world panel",
            Panel::Sides => "the sides panel",
        }
    }
}

/// A waypoint held by the left button.
#[derive(Clone, Debug, PartialEq)]
struct Grab {
    members: Vec<EntityId>,
    order: usize,
    from: DVec3,
}

/// What the mode keeps for steering.
#[derive(Clone, Debug, Default)]
pub(crate) struct Direct {
    ctrl_left: bool,
    ctrl_right: bool,
    chains: Vec<Chain>,
    groups: Vec<Group>,
    /// The groups' middles, in the order of `groups`, while the camera is high enough to see
    /// groups as marks; empty below.
    middles: Vec<DVec3>,
    above_m: f64,
    grab: Option<Grab>,
    panel: Panel,
    row: usize,
    /// The last `gm.overview` read for the world panel.
    overview: Value,
    teams: Vec<String>,
    read_at_s: Option<f64>,
    /// The fields of every component type (`component.list`), read once; empty until then.
    specs: crate::attributes::Specs,
    /// The quick moves of the pack's `menus/game-master.json`, read once (`None` until then).
    moves: Option<Vec<QuickMove>>,
}

impl Direct {
    /// A new start: nothing held, the panel stays as the game master left it.
    pub(crate) fn restart(&mut self) {
        self.chains.clear();
        self.groups.clear();
        self.middles.clear();
        self.grab = None;
        self.read_at_s = None;
    }

    pub(crate) fn key(&mut self, input: Input, pressed: bool) {
        match input {
            Input::ControlLeft => self.ctrl_left = pressed,
            Input::ControlRight => self.ctrl_right = pressed,
            _ => {}
        }
    }

    fn ctrl(&self) -> bool {
        self.ctrl_left || self.ctrl_right
    }
}

impl Gm {
    /// Which panel is open.
    pub fn panel(&self) -> Panel {
        self.direct.panel
    }

    /// Opens `panel` in place of the one open (the screen's strips do; the key cycles), the
    /// chosen row back to the first and the world panel's numbers read again.
    pub(crate) fn set_panel(&mut self, panel: Panel) {
        self.direct.panel = panel;
        self.direct.row = 0;
        self.direct.read_at_s = None;
    }

    /// The row of the open panel the keys act on.
    pub(crate) fn chosen_row(&self) -> usize {
        self.direct.row
    }

    /// The row of the open panel the keys act on from now (a click on a row).
    pub(crate) fn choose_row(&mut self, row: usize) {
        self.direct.row = row;
    }

    /// The last `gm.overview` the world panel and the screen's strips read.
    pub(crate) fn overview(&self) -> &Value {
        &self.direct.overview
    }

    /// How high the camera is over the ground, from the last frame.
    pub(crate) fn above_ground_m(&self) -> Option<f64> {
        self.direct
            .above_m
            .is_finite()
            .then_some(self.direct.above_m)
    }

    /// The side of the character the window plays, as [`side_of`] names it (`none` for none);
    /// `None` while the window plays no character. The sides panel lists it first, as the
    /// badges colour it first.
    pub(crate) fn players_side(&self, world: &World) -> Option<String> {
        world.entity(self.side_player?).map(side_of)
    }

    /// The rows of the open panel, for `world`, in English (the console's and the page
    /// corner's text).
    pub fn panel_rows(&self, world: &World) -> Vec<Row> {
        let player_side = self.players_side(world);
        let mut rows = match self.direct.panel {
            Panel::Closed => Vec::new(),
            Panel::Inspector => {
                attributes::rows(world, self.selection.as_slice(), &self.direct.teams)
            }
            Panel::World => world_panel::rows(&self.direct.overview),
            Panel::Sides => sides::rows(&self.direct.overview, player_side.as_deref()),
        };
        if self.direct.panel == Panel::World {
            rows.extend(world_panel::quick_rows(
                self.direct.moves.as_deref().unwrap_or(&[]),
                &attributes::english(),
            ));
        }
        rows
    }

    /// The rows of the open panel in the language `texts` gives, each with its control: the
    /// screen lays them out as controls and sends what they say.
    pub(crate) fn panel_controls(&self, world: &World, texts: &dyn Translate) -> Vec<Row> {
        let mut rows = match self.direct.panel {
            Panel::Closed => Vec::new(),
            Panel::Inspector => attributes::controls(
                world,
                self.selection.as_slice(),
                &self.direct.teams,
                &self.direct.specs,
                texts,
            ),
            Panel::World => world_panel::controls(&self.direct.overview, texts),
            Panel::Sides => {
                let player_side = self.players_side(world);
                sides::controls(&self.direct.overview, player_side.as_deref(), texts)
            }
        };
        if self.direct.panel == Panel::World {
            rows.extend(world_panel::quick_rows(
                self.direct.moves.as_deref().unwrap_or(&[]),
                texts,
            ));
        }
        rows
    }

    /// The chains of waypoints drawn: the orders of the selected characters.
    pub fn waypoint_chains(&self) -> &[Chain] {
        &self.direct.chains
    }

    /// The formation of the next order to `ids`: the one their group keeps (the tag
    /// `formation:<name>` on every one of them), else the one the key chose.
    pub(crate) fn formation_for(&self, world: &World, ids: &[EntityId]) -> Formation {
        let mut kept: Option<&str> = None;
        for id in ids {
            let Some(name) = world
                .entity(*id)
                .and_then(|e| tagged(e, FORMATION_TAG_PREFIX))
            else {
                return self.formation;
            };
            if kept.is_some_and(|k| k != name) {
                return self.formation;
            }
            kept = Some(name);
        }
        Formation::CYCLE
            .iter()
            .copied()
            .find(|f| f.name() == kept && kept.is_some())
            .unwrap_or(self.formation)
    }

    /// An order's parameters as the keys held ask: with Shift it waits behind the others.
    pub(crate) fn as_asked(&self, params: Value) -> Value {
        if self.shift() {
            waypoints::queued(params)
        } else {
            params
        }
    }

    /// Each frame in the camera: the waypoints of the selection and the groups' marks are
    /// read from the world, and once a second the world panel's numbers.
    pub(crate) fn direct_frame(&mut self, ctx: &mut Ctx<'_>) {
        let due = self
            .direct
            .read_at_s
            .is_none_or(|at| self.clock_s - at >= PANEL_REFRESH_S);
        if due {
            self.direct.read_at_s = Some(self.clock_s);
            self.read_world(ctx);
        }
        let world = ctx.session.current_world();
        let heights = ctx.session.current_heights();
        let height = |x: f64, z: f64| heights.and_then(|h| h.height_at(x, z));
        self.direct.chains = waypoints::chains(world, self.selection.as_slice(), &height);
        let eye = self.camera.position();
        let above = eye.y - height(eye.x, eye.z).unwrap_or(0.0);
        self.direct.above_m = above;
        self.direct.middles = if above >= GROUP_VIEW_HEIGHT_M {
            self.direct
                .groups
                .iter()
                .map(|g| waypoints::middle(world, g, &height).unwrap_or(DVec3::NAN))
                .collect()
        } else {
            Vec::new()
        };
    }

    /// Reads what the world panel shows, the sides and the groups of the world.
    pub(crate) fn read_world(&mut self, ctx: &mut Ctx<'_>) {
        let params = json!({"near": NOWHERE, "radius_m": 1.0});
        match ctx.session.run("gm.overview", &params) {
            Ok(answer) => {
                self.direct.teams = answer
                    .get("teams")
                    .and_then(Value::as_array)
                    .map(|teams| {
                        teams
                            .iter()
                            .filter_map(|t| t.get("team").and_then(Value::as_str))
                            .map(str::to_owned)
                            .collect()
                    })
                    .unwrap_or_default();
                self.direct.overview = answer;
            }
            Err(e) => self.tell(format!("Error: {e}")),
        }
        // What a component's fields are, once: the inspector's rows of them.
        if self.direct.specs.is_empty()
            && let Ok(list) = ctx.session.run("component.list", &json!({}))
        {
            self.direct.specs = crate::attributes::specs_of(&list);
        }
        let world = ctx.session.current_world();
        self.direct.groups =
            waypoints::groups(world.entities().filter(|e| e.character().is_some()));
        // The pack's quick moves of the world panel, once: the buttons of its game master
        // menu. A project without one has none; a menu that is not one gives none too.
        if self.direct.moves.is_none() {
            self.direct.moves = Some(
                ctx.session
                    .run("menu.get", &json!({"id": world_panel::MENU_ID}))
                    .ok()
                    .map(|menu| {
                        let texts = ctx.session.texts();
                        world_panel::quick_moves(&menu, &texts)
                    })
                    .unwrap_or_default(),
            );
        }
    }

    /// The overlay lines of the waypoints. A group is no line of the mode's: it is a badge
    /// of the overlay with a box on the ground from high up ([`crate::badges`]).
    pub(crate) fn direct_markers(&self, out: &mut Vec<Tracer>) {
        waypoints::lines(&self.direct.chains, out);
    }

    /// The lines of the open panel, and of the waypoints, for the HUD.
    pub(crate) fn direct_lines(&self, world: &World, lines: &mut Vec<String>) {
        let stops: usize = self.direct.chains.iter().map(|c| c.stops.len()).sum();
        if stops > 0 {
            lines.push(format!(
                "Waypoints: {stops} of {} group(s) or character(s); drag one to move it, Ctrl \
                 and a right-click takes it off, Shift and a right-click adds one behind.",
                self.direct.chains.len()
            ));
        }
        if !self.direct.middles.is_empty() {
            let names: Vec<String> = self
                .direct
                .groups
                .iter()
                .take(crate::MAX_NAMED)
                .map(|g| format!("`{}` ({})", g.name, g.members.len()))
                .collect();
            lines.push(format!(
                "Groups: {}; a click on a group's mark selects it.",
                names.join(", ")
            ));
        }
        let rows = self.panel_rows(world);
        match self.direct.panel {
            Panel::Closed => return,
            Panel::Inspector if rows.is_empty() => {
                lines.push("Inspector: select something to inspect it.".into());
            }
            Panel::Inspector => lines
                .push("Inspector (up/down choose a row, left/right change it, Enter acts):".into()),
            Panel::World => {
                lines.push("World (up/down choose a row, left/right change it, Enter acts):".into())
            }
            Panel::Sides => lines.push(
                "Sides (up/down choose a row; a click on a side selects its characters):".into(),
            ),
        }
        let chosen = self.direct.row.min(rows.len().saturating_sub(1));
        for (i, row) in rows.iter().enumerate() {
            lines.push(row.line(i == chosen));
        }
    }

    /// One of the steering keys; returns whether it was one (so the mode's own keys are not
    /// asked).
    pub(crate) fn direct_command(&mut self, command: Command, ctx: &mut Ctx<'_>) -> bool {
        let open = self.direct.panel != Panel::Closed;
        match command {
            Command::Panel => {
                self.direct.panel = self.direct.panel.next();
                self.direct.row = 0;
                self.direct.read_at_s = None;
                self.tell(format!("Game master: {}.", self.direct.panel.said()));
            }
            Command::PanelInspector => self.toggle_panel(Panel::Inspector),
            Command::PanelWorld => self.toggle_panel(Panel::World),
            Command::PanelSides => self.toggle_panel(Panel::Sides),
            Command::Group => self.group_key(ctx),
            Command::ListUp if open => self.direct.row = self.direct.row.saturating_sub(1),
            Command::ListDown if open => {
                let rows = self.panel_rows(ctx.session.current_world()).len();
                self.direct.row = (self.direct.row + 1).min(rows.saturating_sub(1));
            }
            Command::Less | Command::More | Command::Confirm
                if open && (command != Command::Confirm || self.patrol.is_none()) =>
            {
                let rows = self.panel_rows(ctx.session.current_world());
                let row = rows.get(self.direct.row.min(rows.len().saturating_sub(1)));
                let act = row.and_then(|row| match command {
                    Command::Less => row.less.clone(),
                    Command::More => row.more.clone(),
                    _ => row.act.clone(),
                });
                match (row, act) {
                    (Some(row), Some(Act { command, params })) => {
                        let label = row.label.clone();
                        self.send(&command, params, ctx, move || label);
                        // What the rows say is read again at once.
                        self.read_world(ctx);
                        self.read_panel(ctx);
                    }
                    (Some(row), None) => {
                        let line = format!("Game master: `{}` has no such change.", row.label);
                        self.tell(line);
                    }
                    (None, _) => {}
                }
            }
            Command::Less | Command::More => {}
            _ => return false,
        }
        true
    }

    /// One panel of the left opens, or closes when it is the one open: the head's segment
    /// and its key. The keys panel gives way to it, as to any panel.
    fn toggle_panel(&mut self, panel: Panel) {
        let next = if self.direct.panel == panel {
            Panel::Closed
        } else {
            panel
        };
        self.set_panel(next);
        self.tell(format!("Game master: {}.", self.direct.panel.said()));
    }

    /// The group key: the selected characters become a new group, or leave the one they all
    /// are of.
    fn group_key(&mut self, ctx: &mut Ctx<'_>) {
        let world = ctx.session.current_world();
        let ids = self.selection.characters(world);
        if ids.is_empty() {
            self.tell("Game master: select the characters of the group first.");
            return;
        }
        let mut groups = ids.iter().map(|id| {
            world
                .entity(*id)
                .and_then(|e| tagged(e, attributes::GROUP_TAG_PREFIX))
        });
        let first = groups.next().flatten();
        let one_group = first.is_some() && groups.all(|g| g == first);
        let name = if one_group {
            String::new()
        } else {
            let taken: Vec<String> = waypoints::groups(world.entities())
                .into_iter()
                .map(|g| g.name)
                .collect();
            attributes::free_group_name(&taken)
        };
        let count = ids.len();
        let said = name.clone();
        self.send(
            "gm.group",
            attributes::group_params(&ids, &name),
            ctx,
            move || match said.as_str() {
                "" => format!("{count} character(s) leave their group"),
                name => format!("{count} character(s) are the group `{name}`"),
            },
        );
        self.direct.read_at_s = None;
    }

    /// The left button went down: a waypoint under the cursor is held. Returns whether one
    /// was.
    pub(crate) fn grab_waypoint(&mut self) -> bool {
        let Some(pointer) = self.pointer else {
            return false;
        };
        if self.patrol.is_some() || self.placing.is_some() {
            return false;
        }
        let found = waypoints::under(
            &self.direct.chains,
            &self.camera.camera(),
            self.size,
            pointer,
        );
        let Some((c, stop)) = found else {
            return false;
        };
        let Some(chain) = self.direct.chains.get(c) else {
            return false;
        };
        self.direct.grab = Some(Grab {
            members: chain.members.clone(),
            order: stop.order,
            from: stop.at,
        });
        true
    }

    /// The left button went up: a held waypoint is put down where the cursor is on the
    /// ground (`gm.waypoint` with `by`). Returns whether one was held.
    pub(crate) fn drop_waypoint(&mut self, ctx: &mut Ctx<'_>) -> bool {
        let Some(grab) = self.direct.grab.take() else {
            return false;
        };
        let Some(to) = self.ground_under_cursor(ctx) else {
            return true;
        };
        let params = waypoints::shift(&grab.members, grab.order, grab.from, to);
        // Put down where it was picked up: nothing to send.
        if params.get("by") == Some(&json!([0.0, 0.0])) {
            return true;
        }
        let (x, z) = (to.x, to.z);
        self.send("gm.waypoint", params, ctx, move || {
            format!("a waypoint moved to ({x:.0}, {z:.0})")
        });
        true
    }

    /// A click: a group's mark under the cursor selects the group (Shift adds it). Returns
    /// whether one was clicked.
    pub(crate) fn click_group(&mut self, ctx: &mut Ctx<'_>) -> bool {
        let Some(pointer) = self.pointer else {
            return false;
        };
        let found = waypoints::group_under(
            &self.direct.middles,
            &self.camera.camera(),
            self.size,
            pointer,
        );
        let Some(members) = found
            .and_then(|i| self.direct.groups.get(i))
            .map(|g| g.members.clone())
        else {
            return false;
        };
        let changed = if self.shift() {
            self.selection.add(members)
        } else {
            self.selection.set(members)
        };
        if changed {
            self.read_panel(ctx);
            self.panel_at_s = Some(self.clock_s);
            self.after_change(ctx.session.current_world());
        }
        true
    }

    /// A right-click with Ctrl: the waypoint under the cursor is taken off (`gm.waypoint`
    /// with `remove`). Returns whether Ctrl was held, so no order is given instead.
    pub(crate) fn remove_waypoint(&mut self, ctx: &mut Ctx<'_>) -> bool {
        if !self.direct.ctrl() {
            return false;
        }
        let found = self.pointer.and_then(|pointer| {
            waypoints::under(
                &self.direct.chains,
                &self.camera.camera(),
                self.size,
                pointer,
            )
        });
        let Some((members, order)) = found.and_then(|(c, stop)| {
            self.direct
                .chains
                .get(c)
                .map(|chain| (chain.members.clone(), stop.order))
        }) else {
            self.tell("Game master: no waypoint under the cursor to take off.");
            return true;
        };
        self.send(
            "gm.waypoint",
            waypoints::remove(&members, order),
            ctx,
            move || format!("order {order} taken off"),
        );
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Event, Flight, State, pixel};
    use gamecraft_engine::Session;
    use gamecraft_render::Camera;
    use gamecraft_world::{Character, Component, EntityDraft, Terrain, TerrainSource};

    const SIZE: [f64; 2] = [960.0, 540.0];

    fn view() -> Camera {
        Camera {
            position: [2.5, 5.0, 10.0],
            target: [2.5, 0.0, 0.0],
            fov_y_deg: 60.0,
        }
    }

    /// Two characters on flat ground, the game played, the game master's camera up.
    fn directing() -> (Gm, Session) {
        let mut world = World::new("Direct", 3);
        world.terrain = Some(Terrain {
            size_m: 64.0,
            cell_m: 1.0,
            source: TerrainSource::Flat { height_m: 0.0 },
            ..Default::default()
        });
        world.view.game_master = true;
        for (name, x) in [("Scout", 0.0), ("Sentry", 5.0)] {
            world
                .add_entity(EntityDraft {
                    name: name.into(),
                    position: [x, 0.0, 0.0],
                    components: vec![Component::Character(Character::default())],
                    ..EntityDraft::default()
                })
                .unwrap();
        }
        let mut session = Session::new(world);
        session
            .run("timer.add", &json!({"id": "bell", "duration_s": 40}))
            .unwrap();
        session.run("sim.start", &json!({})).unwrap();
        let mut gm = Gm::new(true);
        let mut ctx = Ctx {
            session: &mut session,
            view: view(),
        };
        gm.handle(Event::Command(Command::Toggle), &mut ctx);
        assert_eq!(gm.state(), State::Camera);
        (gm, session)
    }

    fn send(gm: &mut Gm, session: &mut Session, event: Event) {
        let mut ctx = Ctx {
            session,
            view: view(),
        };
        let _ = gm.handle(event, &mut ctx);
    }

    fn frame(gm: &mut Gm, session: &mut Session, dt_s: f64) {
        let flight = Flight {
            dt_s,
            forward: 0.0,
            right: 0.0,
            up: 0.0,
            fast: false,
        };
        send(gm, session, Event::Frame(flight));
    }

    fn cursor(gm: &mut Gm, session: &mut Session, point: DVec3) {
        let [x, y] = pixel(&gm.camera().unwrap(), point, SIZE).unwrap();
        let (width, height) = (SIZE[0], SIZE[1]);
        send(
            gm,
            session,
            Event::Cursor {
                x,
                y,
                width,
                height,
            },
        );
    }

    fn click(gm: &mut Gm, session: &mut Session, button: Input, point: DVec3) {
        cursor(gm, session, point);
        send(gm, session, Event::Button(button, true));
        send(gm, session, Event::Button(button, false));
    }

    fn key(gm: &mut Gm, session: &mut Session, command: Command) {
        send(gm, session, Event::Command(command));
    }

    fn journal(session: &Session, command: &str) -> Vec<Value> {
        session
            .journal()
            .unwrap()
            .entries
            .iter()
            .filter(|e| e.command == command)
            .map(|e| e.params.clone())
            .collect()
    }

    fn behaviour(session: &Session, id: u64) -> Value {
        let e = session.current_world().entity(EntityId(id)).unwrap();
        serde_json::to_value(e.behaviour().unwrap()).unwrap()
    }

    fn tags(session: &Session, id: u64) -> Vec<String> {
        let e = session.current_world().entity(EntityId(id)).unwrap();
        e.tags().to_vec()
    }

    fn close(v: &Value, to: [f64; 2]) -> bool {
        let at = |i: usize| v.get(i).and_then(Value::as_f64).unwrap_or(f64::NAN);
        (at(0) - to[0]).abs() <= 0.02 && (at(1) - to[1]).abs() <= 0.02
    }

    #[test]
    fn shift_queues_waypoints_which_are_drawn_dragged_and_taken_off() {
        let (mut gm, mut session) = directing();
        click(
            &mut gm,
            &mut session,
            Input::MouseLeft,
            DVec3::new(0.0, 0.9, 0.0),
        );
        assert_eq!(gm.selection().as_slice(), [EntityId(1)]);
        let rings = gm.markers(session.current_world()).len();
        // A right-click orders; with Shift the next one waits behind it.
        click(
            &mut gm,
            &mut session,
            Input::MouseRight,
            DVec3::new(0.0, 0.0, -6.0),
        );
        send(&mut gm, &mut session, Event::Button(Input::ShiftLeft, true));
        click(
            &mut gm,
            &mut session,
            Input::MouseRight,
            DVec3::new(4.0, 0.0, -6.0),
        );
        send(
            &mut gm,
            &mut session,
            Event::Button(Input::ShiftLeft, false),
        );
        let orders = journal(&session, "gm.order");
        assert_eq!(orders.len(), 2, "{orders:?}");
        assert!(orders[0].get("queue").is_none());
        assert_eq!(orders[1]["queue"], true);
        assert!(close(&orders[1]["point"], [4.0, -6.0]), "{}", orders[1]);
        let b = behaviour(&session, 1);
        assert!(close(&b["route"][0], [0.0, -6.0]), "{b}");
        assert!(close(&b["queue"][0]["route"][0], [4.0, -6.0]), "{b}");
        // The chain is drawn: a leg and a mark for each of the two stops.
        frame(&mut gm, &mut session, 0.016);
        let chains = gm.waypoint_chains().to_vec();
        assert_eq!(chains.len(), 1);
        assert_eq!(chains[0].members, [EntityId(1)]);
        let orders: Vec<usize> = chains[0].stops.iter().map(|s| s.order).collect();
        assert_eq!(orders, [0, 1]);
        assert_eq!(gm.markers(session.current_world()).len(), rings + 2 * 6);
        assert!(gm.hud().text().contains("Waypoints: 2 of 1"));
        // The waiting one is dragged 2 m east and 2 m south.
        let held = chains[0].stops[1].at;
        cursor(&mut gm, &mut session, held);
        send(&mut gm, &mut session, Event::Button(Input::MouseLeft, true));
        cursor(&mut gm, &mut session, DVec3::new(6.0, 0.0, -4.0));
        send(
            &mut gm,
            &mut session,
            Event::Button(Input::MouseLeft, false),
        );
        let moved = journal(&session, "gm.waypoint");
        assert_eq!(moved.len(), 1, "{moved:?}");
        assert_eq!(moved[0]["entity"], json!([1]));
        assert_eq!(moved[0]["index"], 1);
        assert!(close(&moved[0]["by"], [2.0, 2.0]), "{}", moved[0]);
        let b = behaviour(&session, 1);
        assert!(close(&b["queue"][0]["route"][0], [6.0, -4.0]), "{b}");
        // The drag selected nothing else.
        assert_eq!(gm.selection().as_slice(), [EntityId(1)]);
        // Ctrl and a right-click on it takes it off; no order is given by that click.
        frame(&mut gm, &mut session, 0.016);
        let held = gm.waypoint_chains()[0].stops[1].at;
        send(
            &mut gm,
            &mut session,
            Event::Button(Input::ControlLeft, true),
        );
        click(&mut gm, &mut session, Input::MouseRight, held);
        send(
            &mut gm,
            &mut session,
            Event::Button(Input::ControlLeft, false),
        );
        let taken = journal(&session, "gm.waypoint");
        assert_eq!(taken[1], json!({"entity": [1], "index": 1, "remove": true}));
        assert!(behaviour(&session, 1).get("queue").is_none());
        assert_eq!(journal(&session, "gm.order").len(), 2);
        // The game replays: the journal holds what the mouse did.
        session.run("sim.step", &json!({"seconds": 2})).unwrap();
    }

    #[test]
    fn a_group_is_made_keeps_a_formation_and_is_one_mark_from_high_up() {
        let (mut gm, mut session) = directing();
        click(
            &mut gm,
            &mut session,
            Input::MouseLeft,
            DVec3::new(0.0, 0.9, 0.0),
        );
        send(&mut gm, &mut session, Event::Button(Input::ShiftLeft, true));
        click(
            &mut gm,
            &mut session,
            Input::MouseLeft,
            DVec3::new(5.0, 0.9, 0.0),
        );
        send(
            &mut gm,
            &mut session,
            Event::Button(Input::ShiftLeft, false),
        );
        key(&mut gm, &mut session, Command::Group);
        assert_eq!(
            journal(&session, "gm.group"),
            [json!({"entity": [1, 2], "group": "group-1"})]
        );
        assert_eq!(tags(&session, 2), ["group:group-1"]);
        // The inspector's rows change the group through commands.
        key(&mut gm, &mut session, Command::Panel);
        assert_eq!(gm.panel(), Panel::Inspector);
        let rows = gm.panel_rows(session.current_world());
        assert_eq!(
            rows.iter().find(|r| r.label == "Group").unwrap().value,
            "group-1"
        );
        let down = |gm: &mut Gm, session: &mut Session, label: &str| {
            let rows = gm.panel_rows(session.current_world());
            let at = rows.iter().position(|r| r.label == label).unwrap();
            for _ in 0..rows.len() {
                key(gm, session, Command::ListUp);
            }
            for _ in 0..at {
                key(gm, session, Command::ListDown);
            }
        };
        down(&mut gm, &mut session, "Stance");
        assert!(
            gm.hud().text().contains("> Stance: stand"),
            "{}",
            gm.hud().text()
        );
        key(&mut gm, &mut session, Command::More);
        assert_eq!(tags(&session, 1), ["group:group-1", "stance:crouch"]);
        down(&mut gm, &mut session, "Formation");
        key(&mut gm, &mut session, Command::Less);
        assert_eq!(
            journal(&session, "gm.group")[2],
            json!({"entity": [1, 2], "formation": "column"})
        );
        down(&mut gm, &mut session, "Alertness");
        key(&mut gm, &mut session, Command::More);
        assert_eq!(behaviour(&session, 1)["alertness"], "aware");
        // An order to the group goes in the formation it keeps.
        click(
            &mut gm,
            &mut session,
            Input::MouseRight,
            DVec3::new(2.0, 0.0, -6.0),
        );
        assert_eq!(journal(&session, "gm.order")[0]["formation"], "column");
        // From high up the group is one badge of the overlay (with a box on the ground), no
        // line of the mode's, and a click on its middle selects its members.
        click(
            &mut gm,
            &mut session,
            Input::MouseLeft,
            DVec3::new(20.0, 0.0, -20.0),
        );
        assert!(gm.selection().is_empty());
        gm.look_from(DVec3::new(2.5, 90.0, 1.0), DVec3::new(2.5, 0.0, 0.0));
        frame(&mut gm, &mut session, 1.1);
        let marks = gm.markers(session.current_world());
        assert!(
            marks.is_empty(),
            "a group is a badge and a box of the overlay: {marks:?}"
        );
        assert!(gm.hud().text().contains("Groups: `group-1` (2)"));
        let middle = {
            let world = session.current_world();
            let at = |id: u64| world.entity(EntityId(id)).unwrap().position;
            let (a, b) = (at(1), at(2));
            DVec3::new((a[0] + b[0]) / 2.0, 0.0, (a[2] + b[2]) / 2.0)
        };
        click(&mut gm, &mut session, Input::MouseLeft, middle);
        assert_eq!(gm.selection().as_slice(), [EntityId(1), EntityId(2)]);
        // The same key takes them out of the group they all are of.
        key(&mut gm, &mut session, Command::Group);
        assert_eq!(
            journal(&session, "gm.group").last().unwrap(),
            &json!({"entity": [1, 2], "group": ""})
        );
        assert!(!tags(&session, 1).iter().any(|t| t.starts_with("group:")));
    }

    #[test]
    fn the_world_panel_turns_the_weather_and_starts_a_timer() {
        let (mut gm, mut session) = directing();
        key(&mut gm, &mut session, Command::Panel);
        key(&mut gm, &mut session, Command::Panel);
        assert_eq!(gm.panel(), Panel::World);
        frame(&mut gm, &mut session, 0.016);
        let text = gm.hud().text();
        assert!(
            text.contains("World (") && text.contains("> Time of day: "),
            "{text}"
        );
        let before = session.current_world().environment.time_of_day_h;
        key(&mut gm, &mut session, Command::More);
        let after = session.current_world().environment.time_of_day_h;
        assert!(
            ((after - before).rem_euclid(24.0) - 0.5).abs() < 1e-9,
            "{before} {after}"
        );
        // The row below is the rain: two steps more, one less.
        key(&mut gm, &mut session, Command::ListDown);
        key(&mut gm, &mut session, Command::More);
        key(&mut gm, &mut session, Command::More);
        key(&mut gm, &mut session, Command::Less);
        let rain = session.current_world().environment.rain;
        assert!((rain - 0.1).abs() < 1e-9, "{rain}");
        // The timer's row starts it with Enter, and stops it again.
        let rows = gm.panel_rows(session.current_world());
        let at = rows.iter().position(|r| r.label == "Timer `bell`").unwrap();
        assert_eq!(rows[at].value, "waits (40 s)");
        for _ in 1..at {
            key(&mut gm, &mut session, Command::ListDown);
        }
        key(&mut gm, &mut session, Command::Confirm);
        assert_eq!(journal(&session, "timer.start"), [json!({"id": "bell"})]);
        let rows = gm.panel_rows(session.current_world());
        assert!(rows[at].value.starts_with("running"), "{}", rows[at].value);
        key(&mut gm, &mut session, Command::Confirm);
        assert_eq!(journal(&session, "timer.stop"), [json!({"id": "bell"})]);
        // A row without the change says so and sends nothing.
        let sent = session.journal().unwrap().entries.len();
        key(&mut gm, &mut session, Command::More);
        assert_eq!(session.journal().unwrap().entries.len(), sent);
        // The panel closes with the same key.
        key(&mut gm, &mut session, Command::Panel);
        assert_eq!(gm.panel(), Panel::Closed);
        key(&mut gm, &mut session, Command::More);
        assert_eq!(session.journal().unwrap().entries.len(), sent);
    }
}
