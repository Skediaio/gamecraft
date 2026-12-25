//! Orders by mouse (`docs/design/game-master-ui.md`, §3 *Orders by mouse*): the order bar,
//! the preview, and what they send. A quick right-click stays a move ([`crate::Gm`]'s
//! `right_up`); the right button **held still** for [`ORDER_BAR_S`] springs a bar of chips
//! above the point, a leader from the point to the bar's edge, and from then on the pointer
//! steers the bar's highlight and no longer turns the camera. Releasing on a chip sends it
//! (an order chip itself; a how, shape or gap chip the chosen order in that way); releasing
//! outside the bar is a move, so a hold that changes its mind still does the common thing; a
//! release back at the point, or Escape, sends nothing. The arrows and the wheel walk the
//! chips and Enter sends, and the mode's own keys give their order while the bar is open.
//!
//! The preview is what the engine would do: while the cursor rests on the ground for
//! [`PREVIEW_REST_S`] with characters selected, or while the bar is open, the mode asks
//! `query.plan` for the order the selection would get (the bar's choices, else a move in the
//! formation of the moment, waiting with Shift) and draws the answer: a hollow disc at each
//! character's place, a dashed way from the character to it over the mesh, and a refused
//! place crossed in the `warning` role with its reason in the cursor card
//! ([`crate::cursor_card`]).
//! One ask when the cursor comes to rest, asked again when the point under it moved a metre
//! or the order changed, at most [`PREVIEW_ASKS_PER_S`] times a second, for at most
//! [`PREVIEW_MAX`] characters ([`Gm::preview_asks`]; AGENTS.md rule 18). Every line is a
//! palette role the renderer colours: the mode holds no RGB.

use crate::orders::Formation;
use crate::pick;
use crate::waypoints;
use crate::{CLICK_SLOP_PX, Ctx, Gm};
use gamecraft_math::{DVec3, Portable};
use gamecraft_project::locale::Translate;
use gamecraft_render::inventory::Area;
use gamecraft_render::menu::Measure;
use gamecraft_render::overlay::{Hue, Ink, OverlayFrame, PixelLine, WorldLine};
use gamecraft_render::panel::{self, Panel, PanelRow, PanelRowKind};
use gamecraft_world::{EntityId, World};
use serde_json::{Value, json};

/// How long the right button is held still before the order bar springs, seconds, when the
/// host's controls say nothing else (the design's 0.18; the window hands the controls' hold
/// over, [`Gm::set_hold_s`], 0.2 in the engine's defaults).
pub const ORDER_BAR_S: f64 = 0.18;
/// How long the cursor rests on the ground before the preview is asked, seconds.
pub const PREVIEW_REST_S: f64 = 0.15;
/// Most times a second the preview is asked again.
pub const PREVIEW_ASKS_PER_S: f64 = 5.0;
/// How far the point under the cursor moves, metres, before the preview is asked again.
pub const PREVIEW_MOVE_M: f64 = 1.0;
/// Most characters the preview asks a way for: the design's sixteen (the command plans
/// thirty-two).
pub const PREVIEW_MAX: usize = 16;

/// The bar's and the card's capitals as a share of the picture's height (the strips'), never
/// under [`MIN_CAPS_PX`] pixels; a row and a title band in capitals; the padding round a
/// panel, the gap between chips and the leader from the point to the bar, in capitals; the
/// bar's label column, in capitals (the widest label: nl-BE `tussenruimte`).
const CAPS: f64 = 0.018;
const MIN_CAPS_PX: f64 = 9.0;
const ROW: f64 = 2.0;
const TITLE_BAND: f64 = 2.6;
const PAD: f64 = 0.7;
const GAP: f64 = 0.5;
const LEADER: f64 = 1.6;
const LABEL_W: f64 = 10.0;
/// The slot's disc on the ground, metres (a refused one is drawn half as wide again, that it
/// reads from far), and how far the preview's lines are lifted; the way's dashes and their
/// gaps, metres.
const DISC_M: f64 = 0.7;
const REFUSED_SHARE: f64 = 1.5;
const LIFT_M: f64 = 0.08;
const DASH_M: f64 = 0.7;
const GAP_M: f64 = 0.5;
/// Segments of a disc; most dashes one leg draws, whatever its length.
const RING_SEGMENTS: u32 = 16;
const MAX_DASHES: usize = 512;
/// The spacing the Gap row starts at, its step and its bounds, metres.
const GAP_STEP_M: f64 = 1.0;
const GAP_MIN_M: f64 = 1.0;
const GAP_MAX_M: f64 = 12.0;
/// The thickness of the preview's lines and of a refused place's, pixels.
const LINE_PX: f32 = 1.0;
const REFUSED_PX: f32 = 1.5;

/// The orders the bar gives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    /// To the point, in the formation.
    Move,
    /// Where they stand.
    Hold,
    /// The patrol tool, its first point at the press.
    Patrol,
    /// Back to their posts.
    Guard,
}

impl Order {
    /// The orders, in the bar's order.
    pub const ALL: [Order; 4] = [Order::Move, Order::Hold, Order::Patrol, Order::Guard];

    /// As the command spells it.
    pub fn name(self) -> &'static str {
        match self {
            Order::Move => "move",
            Order::Hold => "hold",
            Order::Patrol => "patrol",
            Order::Guard => "guard",
        }
    }

    /// The language key of its word.
    pub fn word_key(self) -> &'static str {
        match self {
            Order::Move => "gm.order_move",
            Order::Hold => "gm.order_hold",
            Order::Patrol => "gm.order_patrol",
            Order::Guard => "gm.order_guard",
        }
    }
}

/// A row of the bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    /// The orders.
    Orders,
    /// Now, or waiting behind the others.
    How,
    /// The formation.
    Shape,
    /// The formation's spacing.
    Gap,
}

impl Row {
    /// The rows, from the top.
    pub const ALL: [Row; 4] = [Row::Orders, Row::How, Row::Shape, Row::Gap];

    /// The language key of its label.
    pub fn label_key(self) -> &'static str {
        match self {
            Row::Orders => "gm.bar.orders",
            Row::How => "gm.bar.how",
            Row::Shape => "gm.bar.shape",
            Row::Gap => "gm.bar.gap",
        }
    }

    /// The id of the row's label in the frame (`bar:<row>`).
    fn id(self) -> &'static str {
        match self {
            Row::Orders => "orders",
            Row::How => "how",
            Row::Shape => "shape",
            Row::Gap => "gap",
        }
    }
}

/// One chip of the bar: its row, its id in the frame (`bar:<id>`), the key it shows, its
/// verb, and whether it is the row's choice.
#[derive(Clone, Debug, PartialEq)]
pub struct Chip {
    /// Its row.
    pub row: Row,
    /// Its id in the frame: `bar:<id>`.
    pub id: String,
    /// The key cap; empty for none.
    pub key: String,
    /// The verb.
    pub verb: String,
    /// Whether it is the row's choice now.
    pub chosen: bool,
}

/// The right button held on the ground: a hold that becomes the order bar when the pointer
/// stays still, or a look when it moves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Hold {
    /// Where the button went down, pixels.
    at: [f64; 2],
    /// The mode's clock when it went down, seconds.
    since_s: f64,
    /// The pointer moved: a look, never a bar.
    look: bool,
    /// The bar is open.
    open: bool,
    /// The order was sent, or called off: the release sends nothing more.
    done: bool,
    /// The highlighted chip, an index into the chips in reading order.
    chosen: usize,
    /// The highlight came from the keys (the arrows, the wheel): the pointer steers it
    /// again once it moves over a chip.
    keyed: bool,
    /// What the bar would send.
    order: Order,
    waits: bool,
    formation: Formation,
    spacing_m: f64,
}

impl Hold {
    fn pressed(at: [f64; 2], since_s: f64, formation: Formation, waits: bool) -> Hold {
        Hold {
            at,
            since_s,
            look: false,
            open: false,
            done: false,
            chosen: 0,
            keyed: false,
            order: Order::Move,
            waits,
            formation,
            spacing_m: 3.0,
        }
    }
}

/// One character's place of the preview, in the world.
#[derive(Clone, Debug, PartialEq)]
pub struct Slot {
    /// The character.
    pub id: EntityId,
    /// Its name.
    pub name: String,
    /// Its place, on the ground.
    pub at: DVec3,
    /// The way to it over the mesh, on the ground; empty when it walks straight.
    pub way: Vec<DVec3>,
    /// Why it cannot, when there is no way.
    pub refused: Option<String>,
    /// How long it needs, seconds, when it can.
    pub eta_s: Option<f64>,
}

/// The preview as last asked.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Preview {
    /// The parameters asked.
    pub(crate) asked: Value,
    /// The answer of `query.plan`, as it came.
    pub(crate) answer: Value,
    /// The places, in the world.
    pub(crate) slots: Vec<Slot>,
    /// The ground point it was asked for.
    ground: DVec3,
    /// When, the mode's clock.
    at_s: f64,
}

/// The bar as laid out: its panel, the point its leader lands on, and its chips in reading
/// order.
pub(crate) struct BarLayout {
    /// The bar.
    pub panel: Panel,
    /// The pressed point, pixels.
    pub point: [f32; 2],
    /// The chips in reading order: each one's row and id.
    pub chips: Vec<(Row, String)>,
}

/// The capital height of the bar's and the card's text in a picture of `height` pixels: a
/// share of the height through the player's text size, never under [`MIN_CAPS_PX`].
pub(crate) fn caps_px(height: f64, scale: f64) -> f32 {
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    caps(height, scale) as f32
}

fn caps(height: f64, scale: f64) -> f64 {
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    (height * CAPS * scale).max(MIN_CAPS_PX)
}

/// The width a chip is given ([`panel::chip_w`], as the font draws it, and a breath round it).
fn chip_width(m: &dyn Measure, key: &str, verb: &str, caps: f64) -> f64 {
    f64::from(panel::chip_w(m, key, verb, "", caps as f32)) + PAD * 2.0 * caps
}

/// The distance between two points of the window, pixels.
fn apart(a: [f64; 2], b: [f64; 2]) -> f64 {
    let (dx, dy) = (a[0] - b[0], a[1] - b[1]);
    (dx * dx + dy * dy).sqrt()
}

/// `params` with the formation's `spacing_m` when it has a formation (the command refuses
/// the spacing without one).
fn with_spacing(params: Value, formation: Formation, spacing_m: f64) -> Value {
    let mut params = params;
    if formation.name().is_some()
        && let Some(object) = params.as_object_mut()
        && spacing_m.is_finite()
        && spacing_m > 0.0
    {
        object.insert("spacing_m".into(), json!(spacing_m));
    }
    params
}

impl Gm {
    /// Whether the order bar is open (the right button held still on the ground).
    pub fn order_bar_open(&self) -> bool {
        self.hold.as_ref().is_some_and(|h| h.open)
    }

    /// The preview as last asked: the answer of `query.plan`, while the cursor rests on the
    /// ground with characters selected or the bar is open; `None` otherwise.
    pub fn preview(&self) -> Option<&Value> {
        self.preview.as_ref().map(|p| &p.answer)
    }

    /// The places of the preview, in the world.
    pub fn preview_slots(&self) -> &[Slot] {
        self.preview.as_ref().map_or(&[], |p| p.slots.as_slice())
    }

    /// How many `query.plan` asks the preview made since the mode came on.
    pub fn preview_asks(&self) -> u64 {
        self.preview_asked
    }

    /// The bar's chips as they stand: the orders, how, the shape and the gap, each row with
    /// its choice lit. `None` while the bar is not open.
    pub fn order_bar(&self, texts: &dyn Translate) -> Option<Vec<Chip>> {
        let hold = self.hold.as_ref().filter(|h| h.open)?;
        let t = |key: &str, args: &[(&str, Value)]| texts.text(key, args);
        let key = |action: &str| self.screen.keys.get(action).unwrap_or_default();
        let mut chips = Vec::new();
        for order in Order::ALL {
            // Move is the right button's own and guard has no key; hold and patrol are the
            // mode's keys.
            let cap = match order {
                Order::Hold => key(crate::controls::actions::HOLD),
                Order::Patrol => key(crate::controls::actions::PATROL),
                Order::Move | Order::Guard => String::new(),
            };
            chips.push(Chip {
                row: Row::Orders,
                id: order.name().into(),
                key: cap,
                verb: t(order.word_key(), &[]),
                chosen: hold.order == order,
            });
        }
        for (id, key_name, verb_key, chosen) in [
            ("now", "", "gm.bar.now", !hold.waits),
            ("waits", "gm.key.shift", "gm.bar.waits", hold.waits),
        ] {
            chips.push(Chip {
                row: Row::How,
                id: id.into(),
                key: if key_name.is_empty() {
                    String::new()
                } else {
                    t(key_name, &[])
                },
                verb: t(verb_key, &[]),
                chosen,
            });
        }
        for formation in Formation::CYCLE {
            chips.push(Chip {
                row: Row::Shape,
                id: formation.said().into(),
                key: String::new(),
                verb: t(&format!("gm.formation.{}", formation.said()), &[]),
                chosen: hold.formation == formation,
            });
        }
        for (id, verb_key) in [
            ("less", "gm.bar.less"),
            ("this", "gm.bar.metres"),
            ("more", "gm.bar.more"),
        ] {
            let verb = if id == "this" {
                t(verb_key, &[("m", json!(hold.spacing_m))])
            } else {
                t(verb_key, &[])
            };
            chips.push(Chip {
                row: Row::Gap,
                id: id.into(),
                key: String::new(),
                verb,
                chosen: false,
            });
        }
        Some(chips)
    }

    /// The bar's layout in a picture of `size` pixels: above the pressed point, centred on
    /// it, kept inside the picture. `None` while the bar is not open or the size is not one.
    pub(crate) fn bar_layout(&self, size: [f64; 2], texts: &dyn Translate) -> Option<BarLayout> {
        let hold = self.hold.as_ref().filter(|h| h.open)?;
        let [w, h] = size;
        if !(w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0) {
            return None;
        }
        let caps = caps(h, self.screen.scale);
        let chips = self.order_bar(texts)?;
        let row_h = caps * ROW;
        // The widest row: its label and its chips.
        let mut width = 0.0f64;
        for row in Row::ALL {
            let mut x = caps * (PAD + LABEL_W);
            for chip in chips.iter().filter(|c| c.row == row) {
                x += chip_width(&self.screen.measure, &chip.key, &chip.verb, caps) + caps * GAP;
            }
            width = width.max(x + caps * PAD);
        }
        let width = width.min(w);
        let height = caps * TITLE_BAND + row_h * Row::ALL.len() as f64 + caps * PAD;
        let x = (hold.at[0] - width * 0.5).clamp(0.0, (w - width).max(0.0));
        let y = (hold.at[1] - caps * LEADER - height).max(0.0);
        let mut rows = Vec::new();
        let mut placed = Vec::new();
        for (k, row) in Row::ALL.iter().enumerate() {
            let top = y + caps * TITLE_BAND + row_h * k as f64;
            rows.push(PanelRow {
                id: format!("bar:{}", row.id()),
                area: Area {
                    x: (x + caps * PAD) as f32,
                    y: top as f32,
                    w: (caps * LABEL_W) as f32,
                    h: row_h as f32,
                },
                text: texts.text(row.label_key(), &[]),
                detail: String::new(),
                kind: PanelRowKind::Line,
            });
            let mut cx = x + caps * (PAD + LABEL_W);
            for chip in chips.iter().filter(|c| c.row == *row) {
                let cw = chip_width(&self.screen.measure, &chip.key, &chip.verb, caps);
                if cx + cw > x + width {
                    break;
                }
                rows.push(PanelRow {
                    id: format!("bar:{}", chip.id),
                    area: Area {
                        x: cx as f32,
                        y: top as f32,
                        w: cw as f32,
                        h: row_h as f32,
                    },
                    text: chip.verb.clone(),
                    detail: String::new(),
                    kind: if chip.chosen {
                        PanelRowKind::Chosen {
                            key: chip.key.clone(),
                            click: true,
                        }
                    } else {
                        PanelRowKind::Chip {
                            key: chip.key.clone(),
                            dim: false,
                            click: true,
                        }
                    },
                });
                placed.push((chip.row, chip.id.clone()));
                cx += cw + caps * GAP;
            }
        }
        Some(BarLayout {
            panel: Panel {
                area: Area {
                    x: x as f32,
                    y: y as f32,
                    w: width as f32,
                    h: height as f32,
                },
                title: texts.text("gm.bar.title", &[]),
                caps: caps as f32,
                rows,
            },
            point: [hold.at[0] as f32, hold.at[1] as f32],
            chips: placed,
        })
    }

    /// The right button went down at `at`: the hold begins.
    pub(crate) fn hold_pressed(&mut self, at: [f64; 2]) {
        let (_, to_s) = self.seen_s();
        self.hold = Some(Hold::pressed(at, to_s, self.formation, self.shift()));
    }

    /// The hold is over (the button let go, the window lost the mouse, the mode left).
    pub(crate) fn hold_released(&mut self) {
        self.hold = None;
    }

    /// Each frame: the bar springs when the button was held still long enough.
    pub(crate) fn hold_frame(&mut self) {
        if let Some(hold) = &mut self.hold
            && !hold.open
            && !hold.look
            && self.moved_px <= CLICK_SLOP_PX
            && self.clock_s - hold.since_s >= self.hold_s
        {
            hold.open = true;
        }
    }

    /// The pointer moved while the right button is held: before the bar opens, a motion
    /// beyond a click is a look, and the bar never springs.
    pub(crate) fn hold_moved(&mut self) {
        if let Some(hold) = &mut self.hold
            && !hold.open
            && self.moved_px > CLICK_SLOP_PX
        {
            hold.look = true;
        }
    }

    /// The chip of the bar under `at`, if one takes a click there.
    fn bar_chip_at(&self, at: [f64; 2], texts: &dyn Translate) -> Option<(Row, String)> {
        let layout = self.bar_layout(self.size, texts)?;
        let id = layout
            .panel
            .rows
            .iter()
            .find(|row| row.takes_click() && row.area.contains([at[0] as f32, at[1] as f32]))
            .map(|row| row.id.trim_start_matches("bar:").to_string())?;
        layout.chips.iter().find(|(_, chip)| *chip == id).cloned()
    }

    /// The pointer is over the open bar: the highlight follows it over a chip, unless the
    /// keys moved it.
    pub(crate) fn bar_pointer(&mut self, at: [f64; 2], texts: &dyn Translate) {
        let Some(chip) = self.bar_chip_at(at, texts) else {
            return;
        };
        let chosen = self
            .bar_layout(self.size, texts)
            .and_then(|l| l.chips.iter().position(|c| *c == chip));
        if let (Some(hold), Some(i)) = (self.hold.as_mut(), chosen)
            && !hold.keyed
        {
            hold.chosen = i;
        }
    }

    /// The arrows walk the chips and Enter sends the highlighted one. Whether the key was
    /// the bar's.
    pub(crate) fn bar_key(&mut self, command: crate::controls::Command, ctx: &mut Ctx<'_>) -> bool {
        if !self.order_bar_open() {
            return false;
        }
        let count = self
            .bar_layout(self.size, &ctx.session.texts())
            .map_or(0, |l| l.chips.len());
        let Some(hold) = self.hold else {
            return true;
        };
        let step = |hold: &mut Hold, chosen: usize| {
            hold.chosen = chosen;
            hold.keyed = true;
        };
        match command {
            crate::controls::Command::ListDown => {
                if let Some(h) = self.hold.as_mut() {
                    step(h, (hold.chosen + 1).min(count.saturating_sub(1)));
                }
            }
            crate::controls::Command::ListUp => {
                if let Some(h) = self.hold.as_mut() {
                    step(h, hold.chosen.saturating_sub(1));
                }
            }
            crate::controls::Command::Confirm => {
                let chosen = hold.chosen;
                let texts = ctx.session.catalog_texts();
                let chip = self
                    .bar_layout(self.size, &texts)
                    .and_then(|l| l.chips.get(chosen).cloned());
                if let Some((row, id)) = chip {
                    self.bar_choose(row, &id);
                    // The bar stays till the release, marked sent: the release sends nothing.
                    self.bar_send(ctx);
                }
            }
            _ => return false,
        }
        true
    }

    /// The wheel while the bar is open: the highlight walks the chips. Whether it was the
    /// bar's.
    pub(crate) fn bar_wheel(&mut self, up: bool, ctx: &Ctx<'_>) -> bool {
        if !self.order_bar_open() {
            return false;
        }
        let count = self
            .bar_layout(self.size, &ctx.session.texts())
            .map_or(0, |l| l.chips.len());
        if let Some(hold) = self.hold.as_mut()
            && count > 0
        {
            hold.chosen = if up {
                hold.chosen.saturating_sub(1)
            } else {
                (hold.chosen + 1).min(count - 1)
            };
            hold.keyed = true;
        }
        true
    }

    /// The centre of the highlighted chip while the keys move it: the painter lights what is
    /// under the frame's pointer, so the keys' highlight is shown that way.
    pub(crate) fn bar_pointer_for_keys(&self, texts: &dyn Translate) -> Option<[f32; 2]> {
        let hold = self.hold.as_ref().filter(|h| h.open && h.keyed)?;
        let layout = self.bar_layout(self.size, texts)?;
        let (_, id) = layout.chips.get(hold.chosen)?;
        let row = layout
            .panel
            .rows
            .iter()
            .find(|r| r.id == format!("bar:{id}"))?;
        Some(row.area.centre())
    }

    /// A chip of the bar is taken as its row's choice.
    fn bar_choose(&mut self, row: Row, id: &str) {
        let Some(hold) = self.hold.as_mut() else {
            return;
        };
        match (row, id) {
            (Row::Orders, _) => {
                if let Some(order) = Order::ALL.iter().copied().find(|o| o.name() == id) {
                    hold.order = order;
                }
            }
            (Row::How, "now") => hold.waits = false,
            (Row::How, "waits") => hold.waits = true,
            (Row::How, _) => {}
            (Row::Shape, name) => {
                if let Some(formation) = Formation::CYCLE.iter().copied().find(|f| f.said() == name)
                {
                    hold.formation = formation;
                }
            }
            (Row::Gap, "less") => hold.spacing_m = (hold.spacing_m - GAP_STEP_M).max(GAP_MIN_M),
            (Row::Gap, "more") => hold.spacing_m = (hold.spacing_m + GAP_STEP_M).min(GAP_MAX_M),
            (Row::Gap, _) => {}
        }
    }

    /// The bar's order is sent with its choices; the release sends nothing more.
    fn bar_send(&mut self, ctx: &mut Ctx<'_>) {
        let Some(hold) = self.hold else {
            return;
        };
        let point = self.hold_point(ctx, hold.at);
        self.formation = hold.formation;
        self.give_order(
            hold.order,
            point,
            hold.waits,
            hold.formation,
            hold.spacing_m,
            ctx,
        );
        if let Some(hold) = self.hold.as_mut() {
            hold.done = true;
        }
    }

    /// The ground point under the pressed pixel, as the camera stands now.
    fn hold_point(&self, ctx: &Ctx<'_>, at: [f64; 2]) -> Option<DVec3> {
        let ray = pick::ray(&self.camera.camera(), at, self.size)?;
        pick::ground(&ray, ctx.session.current_heights(), pick::GROUND_REACH_M)
    }

    /// Gives `order` to the selected characters: the command an agent sends, journaled.
    fn give_order(
        &mut self,
        order: Order,
        point: Option<DVec3>,
        waits: bool,
        formation: Formation,
        spacing_m: f64,
        ctx: &mut Ctx<'_>,
    ) {
        let world = ctx.session.current_world();
        let ids = self.selection.characters(world);
        if ids.is_empty() {
            self.tell("Game master: select characters to send (click one, or drag a box).");
            return;
        }
        let nav = Self::has_ground(world);
        let params = match order {
            Order::Move => {
                let Some(point) = point else {
                    return;
                };
                crate::orders::move_order(&ids, point.to_array(), formation, nav)
            }
            Order::Hold => crate::orders::hold_order(&ids, nav),
            Order::Guard => crate::orders::guard_order(&ids, nav),
            Order::Patrol => {
                // The patrol tool starts with its first point at the press; the formation is
                // the one it is sent in.
                let Some(point) = point else {
                    return;
                };
                self.patrol = Some(vec![point]);
                self.tell(
                    "Game master: patrol started at the point; click the next points of the \
                     patrol on the ground, Enter or T sends it, Esc cancels.",
                );
                return;
            }
        };
        let params = if waits {
            waypoints::queued(params)
        } else {
            params
        };
        let params = with_spacing(params, formation, spacing_m);
        let count = ids.len();
        let what: Box<dyn FnOnce() -> String> = match order {
            Order::Move => {
                let [x, _, z] = point.map_or([0.0; 3], |p| p.to_array());
                Box::new(move || format!("move of {count} character(s) to ({x:.0}, {z:.0})"))
            }
            Order::Hold => Box::new(move || format!("hold of {count} character(s)")),
            Order::Guard => Box::new(move || format!("guard of {count} character(s)")),
            Order::Patrol => return,
        };
        self.send("gm.order", params, ctx, what);
    }

    /// The release of the right button while the bar was open: a chip sends its order (the
    /// chip's row takes it, and the chosen order goes in that way), a release back at the
    /// point sends nothing, anywhere else is a move to the point. Whether it was the bar's.
    pub(crate) fn bar_release(&mut self, ctx: &mut Ctx<'_>) -> bool {
        let Some(hold) = self.hold.filter(|h| h.open) else {
            return false;
        };
        if hold.done {
            self.hold = None;
            return true;
        }
        let texts = ctx.session.catalog_texts();
        let on_chip = self.pointer.and_then(|at| self.bar_chip_at(at, &texts));
        if let Some((row, id)) = on_chip {
            self.bar_choose(row, &id);
            self.bar_send(ctx);
            self.hold = None;
            return true;
        }
        self.hold = None;
        if self
            .pointer
            .is_some_and(|at| apart(at, hold.at) <= CLICK_SLOP_PX)
        {
            return true;
        }
        // Outside the bar: the common thing, a move to the point.
        self.formation = hold.formation;
        let point = self.hold_point(ctx, hold.at);
        self.give_order(
            Order::Move,
            point,
            hold.waits,
            hold.formation,
            hold.spacing_m,
            ctx,
        );
        true
    }

    /// The ground point under the press while the bar is open (the patrol's first point).
    pub(crate) fn order_bar_point(&self, ctx: &Ctx<'_>) -> Option<DVec3> {
        let hold = self.hold.as_ref().filter(|h| h.open)?;
        self.hold_point(ctx, hold.at)
    }

    /// The mode's own keys while the bar is open gave an order (H, T): the release sends
    /// nothing more.
    pub(crate) fn bar_done(&mut self) {
        if let Some(hold) = &mut self.hold {
            hold.done = true;
        }
    }

    /// Escape: the bar is called off; the release sends nothing.
    pub(crate) fn bar_cancel(&mut self) {
        if let Some(hold) = &mut self.hold {
            hold.done = true;
        }
    }

    /// Each frame: the preview is asked when it should be, and dropped when not.
    pub(crate) fn preview_frame(&mut self, ctx: &mut Ctx<'_>) {
        let asked = self.preview_wanted(ctx);
        let Some((ground, ids)) = asked else {
            self.preview = None;
            return;
        };
        let params = self.preview_params(ctx, ground, &ids);
        // Asked again when the point moved a metre or the order changed, and at most so often.
        let due = self
            .preview
            .as_ref()
            .is_none_or(|p| self.clock_s - p.at_s >= 1.0 / PREVIEW_ASKS_PER_S);
        if !due {
            return;
        }
        let stale = self
            .preview
            .as_ref()
            .is_none_or(|p| p.asked != params || (p.ground - ground).length() >= PREVIEW_MOVE_M);
        if !stale {
            return;
        }
        match ctx.session.run("query.plan", &params) {
            Ok(answer) => {
                self.preview_asked += 1;
                let slots = self.slots_of(ctx, &answer);
                self.preview = Some(Preview {
                    asked: params,
                    answer,
                    slots,
                    ground,
                    at_s: self.clock_s,
                });
            }
            Err(e) => self.tell(format!("Error: {e}")),
        }
    }

    /// Whether the preview is wanted now, and for what: the cursor rests on the ground with
    /// characters selected, or the bar is open; then the point under the cursor and the
    /// characters. `None` otherwise.
    fn preview_wanted(&self, ctx: &Ctx<'_>) -> Option<(DVec3, Vec<EntityId>)> {
        if !self.state.is_camera()
            || self.is_typing()
            || self.placing.is_some()
            || self.patrol.is_some()
        {
            return None;
        }
        let pointer = self.pointer?;
        let open = self.order_bar_open();
        let rested = self
            .rest
            .is_some_and(|(at, t)| at == pointer && self.clock_s - t >= PREVIEW_REST_S);
        if !open && !rested {
            return None;
        }
        let ids = self.selection.characters(ctx.session.current_world());
        if ids.is_empty() {
            return None;
        }
        // Over one of the screen's panels the cursor points at a row, not at the ground.
        let ground = self
            .ground_at(ctx, pointer)
            .filter(|g| g.is_finite())
            .filter(|_| !self.pointer_on_panel(ctx))?;
        Some((ground, ids))
    }

    /// The ground point under a pixel of the window.
    fn ground_at(&self, ctx: &Ctx<'_>, at: [f64; 2]) -> Option<DVec3> {
        let ray = pick::ray(&self.camera.camera(), at, self.size)?;
        pick::ground(&ray, ctx.session.current_heights(), pick::GROUND_REACH_M)
    }

    /// The parameters of the order the selection would get now.
    fn preview_params(&self, ctx: &Ctx<'_>, ground: DVec3, ids: &[EntityId]) -> Value {
        let (order, formation, waits, spacing) = match self.hold.as_ref().filter(|h| h.open) {
            Some(hold) => (hold.order, hold.formation, hold.waits, hold.spacing_m),
            None => (
                Order::Move,
                self.formation_for(ctx.session.current_world(), ids),
                self.shift(),
                3.0,
            ),
        };
        let nav = Self::has_ground(ctx.session.current_world());
        let ids: Vec<EntityId> = ids.iter().take(PREVIEW_MAX).copied().collect();
        let params = match order {
            Order::Move => crate::orders::move_order(&ids, ground.to_array(), formation, nav),
            Order::Hold => crate::orders::hold_order(&ids, nav),
            Order::Guard => crate::orders::guard_order(&ids, nav),
            Order::Patrol => {
                crate::orders::patrol_order(&ids, &[[ground.x, ground.z]], formation, nav)
            }
        };
        let params = if waits {
            waypoints::queued(params)
        } else {
            params
        };
        with_spacing(params, formation, spacing)
    }

    /// The places of an answer, in the world: on the ground under each `at`.
    fn slots_of(&self, ctx: &Ctx<'_>, answer: &Value) -> Vec<Slot> {
        let heights = ctx.session.current_heights();
        let world = ctx.session.current_world();
        let on_ground = |x: f64, z: f64, fallback: f64| -> DVec3 {
            let y = heights
                .and_then(|h| h.height_at(x, z))
                .filter(|y| y.is_finite())
                .unwrap_or(fallback);
            DVec3::new(x, y, z)
        };
        let point = |v: &Value| -> Option<(f64, f64)> {
            let x = v.get(0).and_then(Value::as_f64)?;
            let z = v.get(1).and_then(Value::as_f64)?;
            (x.is_finite() && z.is_finite()).then_some((x, z))
        };
        answer
            .get("places")
            .and_then(Value::as_array)
            .map(|places| {
                places
                    .iter()
                    .filter_map(|place| {
                        let id = place.get("id").and_then(Value::as_u64).map(EntityId)?;
                        let (x, z) = point(&place["at"])?;
                        let standing = world.entity(id).map_or(0.0, |e| e.position[1]);
                        let at = on_ground(x, z, standing);
                        let way: Vec<DVec3> = place
                            .get("way")
                            .and_then(Value::as_array)
                            .map(|corners| {
                                corners
                                    .iter()
                                    .filter_map(point)
                                    .map(|(x, z)| on_ground(x, z, at.y))
                                    .collect()
                            })
                            .unwrap_or_default();
                        let walk = place.get("walk").filter(|w| w.is_object());
                        let refused = (walk.and_then(|w| w.get("ok")).and_then(Value::as_bool)
                            == Some(false))
                        .then(|| {
                            walk.and_then(|w| w.get("reason").and_then(Value::as_str))
                                .unwrap_or("no way")
                                .to_string()
                        });
                        Some(Slot {
                            id,
                            name: place
                                .get("name")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string(),
                            at,
                            way,
                            refused,
                            eta_s: place.get("eta_s").and_then(Value::as_f64),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The preview's lines in the world: a disc at each place, the way from the character
    /// to it as dashes, and a refused place crossed in the `warning` role.
    pub(crate) fn preview_marks(&self, world: &World, frame: &mut OverlayFrame) {
        let Some(preview) = &self.preview else {
            return;
        };
        for slot in &preview.slots {
            let ink = if slot.refused.is_some() {
                Ink::Hue(Hue::Warning)
            } else {
                Ink::Dim
            };
            let centre = slot.at + DVec3::Y * LIFT_M;
            let radius = if slot.refused.is_some() {
                DISC_M * REFUSED_SHARE
            } else {
                DISC_M
            };
            ring(centre, radius, ink, LINE_PX, &mut frame.ground);
            if let Some(entity) = world.entity(slot.id)
                && entity.position.iter().all(|v| v.is_finite())
            {
                let from = DVec3::from_array(entity.position) + DVec3::Y * LIFT_M;
                let mut last = from;
                for &corner in slot.way.iter().chain(std::iter::once(&centre)) {
                    dashed(last, corner, ink, &mut frame.ground);
                    last = corner;
                }
            }
            if slot.refused.is_some() {
                // The bar across the disc: two diameters.
                let d = DVec3::new(DISC_M * REFUSED_SHARE, 0.0, 0.0);
                let e = DVec3::new(0.0, 0.0, DISC_M * REFUSED_SHARE);
                for (a, b) in [(centre - d, centre + d), (centre - e, centre + e)] {
                    frame.ground.push(WorldLine {
                        from: a.to_array(),
                        to: b.to_array(),
                        ink: Ink::Hue(Hue::Warning),
                        width_px: REFUSED_PX,
                    });
                }
            }
        }
    }

    /// The leader from the pressed point to the bar's edge, in pixels.
    pub(crate) fn bar_leader(&self, size: [f64; 2], texts: &dyn Translate) -> Option<PixelLine> {
        let layout = self.bar_layout(size, texts)?;
        let [px, py] = layout.point;
        let area = layout.panel.area;
        Some(PixelLine {
            from: [px, py],
            to: [px.clamp(area.x, area.x + area.w), area.y + area.h],
            ink: Ink::Dim,
            width_px: LINE_PX,
        })
    }
}

/// A ring of overlay lines around `centre`.
fn ring(centre: DVec3, radius: f64, ink: Ink, width_px: f32, out: &mut Vec<WorldLine>) {
    if !(centre.is_finite() && radius.is_finite() && radius > 0.0) {
        return;
    }
    let point = |k: u32| {
        let angle = 2.0 * core::f64::consts::PI * f64::from(k) / f64::from(RING_SEGMENTS);
        centre + DVec3::new(angle.pcos() * radius, 0.0, angle.psin() * radius)
    };
    for k in 0..RING_SEGMENTS {
        out.push(WorldLine {
            from: point(k).to_array(),
            to: point(k + 1).to_array(),
            ink,
            width_px,
        });
    }
}

/// The way from `from` to `to` as dashes of [`DASH_M`] with gaps of [`GAP_M`], at most
/// [`MAX_DASHES`] in all.
fn dashed(from: DVec3, to: DVec3, ink: Ink, out: &mut Vec<WorldLine>) {
    let length = (to - from).length();
    if !(length.is_finite() && length > 0.0) || out.len() >= MAX_DASHES {
        return;
    }
    let step = DASH_M + GAP_M;
    let mut start = 0.0f64;
    while start < length && out.len() < MAX_DASHES {
        let end = (start + DASH_M).min(length);
        let a = from + (to - from) * (start / length);
        let b = from + (to - from) * (end / length);
        out.push(WorldLine {
            from: a.to_array(),
            to: b.to_array(),
            ink,
            width_px: LINE_PX,
        });
        start += step;
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
    use super::*;
    use crate::{Command, Event, Flight, Input, Seen, State, pixel};
    use gamecraft_engine::Session;
    use gamecraft_project::locale::Catalog;
    use gamecraft_render::Camera;
    use gamecraft_render::overlay::Subject;
    use gamecraft_world::{
        Behaviour, Character, Component, EntityDraft, Health, Shape, ShapeKind, Tags, Terrain,
        TerrainSource,
    };

    /// The window the bar is laid out in, pixels.
    const SIZE: [f64; 2] = [960.0, 540.0];
    /// A point of the ground in front of the camera, south of the characters.
    const POINT: DVec3 = DVec3::new(0.0, 0.0, -6.0);

    fn view() -> Camera {
        Camera {
            position: [2.5, 5.0, 10.0],
            target: [2.5, 0.0, 0.0],
            fov_y_deg: 60.0,
        }
    }

    /// Two characters on flat ground, Scout (of a team) and Sentry; with `walls`, a closed
    /// courtyard round the point they would be sent to, so no way reaches it from outside.
    fn world(walls: bool) -> World {
        let mut world = World::new("Orders", 3);
        world.terrain = Some(Terrain {
            size_m: 100.0,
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
                    components: vec![
                        Component::Character(Character::default()),
                        Component::Health(Health {
                            max: 100.0,
                            current: 80.0,
                            ..Health::default()
                        }),
                        Component::Behaviour(Behaviour {
                            team: "blue".into(),
                            ..Behaviour::default()
                        }),
                        Component::Tags(Tags {
                            tags: vec!["group:alpha".into()],
                        }),
                    ],
                    ..EntityDraft::default()
                })
                .unwrap();
        }
        if walls {
            for (name, x, z, size) in [
                ("North", 0.0, -10.0, [9.0, 3.0, 1.0]),
                ("South", 0.0, -2.0, [9.0, 3.0, 1.0]),
                ("West", -4.0, -6.0, [1.0, 3.0, 8.0]),
                ("East", 4.0, -6.0, [1.0, 3.0, 8.0]),
            ] {
                world
                    .add_entity(EntityDraft {
                        name: name.into(),
                        position: [x, 1.5, z],
                        components: vec![Component::Shape(Shape {
                            kind: ShapeKind::Box,
                            size,
                            solid: true,
                            ..Shape::default()
                        })],
                        ..EntityDraft::default()
                    })
                    .unwrap();
            }
        }
        world
    }

    /// The mode over a session of the world, playing, the camera looking north over the
    /// characters; the pointer in the window's corner.
    fn up(world: World) -> (Gm, Session) {
        let mut session = Session::new(world);
        session.run("sim.start", &json!({})).unwrap();
        let mut gm = Gm::new(true);
        let mut ctx = Ctx {
            session: &mut session,
            view: view(),
        };
        let _ = gm.handle(Event::Command(Command::Toggle), &mut ctx);
        assert_eq!(gm.state(), State::Camera);
        gm.set_player(Some(EntityId(1)));
        let _ = gm.handle(
            Event::Cursor {
                x: 0.0,
                y: 0.0,
                width: SIZE[0],
                height: SIZE[1],
            },
            &mut ctx,
        );
        (gm, session)
    }

    fn send(gm: &mut Gm, session: &mut Session, event: Event) -> Vec<crate::Effect> {
        let mut ctx = Ctx {
            session,
            view: view(),
        };
        gm.handle(event, &mut ctx)
    }

    fn frame(gm: &mut Gm, session: &mut Session, dt_s: f64) {
        send(
            gm,
            session,
            Event::Frame(Flight {
                dt_s,
                forward: 0.0,
                right: 0.0,
                up: 0.0,
                fast: false,
            }),
        );
    }

    fn cursor_at(gm: &mut Gm, session: &mut Session, point: DVec3) -> [f64; 2] {
        let [x, y] = pixel(&gm.camera().unwrap(), point, SIZE).unwrap();
        send(
            gm,
            session,
            Event::Cursor {
                x,
                y,
                width: SIZE[0],
                height: SIZE[1],
            },
        );
        [x, y]
    }

    fn click(gm: &mut Gm, session: &mut Session, button: Input, point: DVec3) {
        cursor_at(gm, session, point);
        send(gm, session, Event::Button(button, true));
        send(gm, session, Event::Button(button, false));
    }

    fn key(gm: &mut Gm, session: &mut Session, command: Command) {
        send(gm, session, Event::Command(command));
    }

    fn orders(session: &Session) -> Vec<Value> {
        session
            .journal()
            .unwrap()
            .entries
            .iter()
            .filter(|e| e.command == "gm.order")
            .map(|e| e.params.clone())
            .collect()
    }

    fn panels(gm: &Gm, session: &Session) -> gamecraft_render::panel::PanelFrame {
        let texts = session.texts();
        gm.panels(session.current_world(), SIZE, gm.pointer, &texts)
            .unwrap()
    }

    fn row<'a>(
        frame: &'a gamecraft_render::panel::PanelFrame,
        id: &str,
    ) -> &'a gamecraft_render::panel::PanelRow {
        frame.row(id).unwrap_or_else(|| panic!("no row {id}"))
    }

    /// Selects Scout, and holds the right button on the point until the bar springs.
    fn bar_open(walls: bool) -> (Gm, Session, [f64; 2]) {
        let (mut gm, mut session) = up(world(walls));
        click(
            &mut gm,
            &mut session,
            Input::MouseLeft,
            DVec3::new(0.0, 0.9, 0.0),
        );
        assert_eq!(gm.selection().as_slice(), [EntityId(1)]);
        let at = cursor_at(&mut gm, &mut session, POINT);
        send(
            &mut gm,
            &mut session,
            Event::Button(Input::MouseRight, true),
        );
        frame(&mut gm, &mut session, ORDER_BAR_S + 0.02);
        assert!(gm.order_bar_open(), "the bar springs");
        (gm, session, at)
    }

    #[test]
    fn a_quick_right_click_moves_and_a_held_one_opens_the_bar() {
        let (mut gm, mut session) = up(world(false));
        click(
            &mut gm,
            &mut session,
            Input::MouseLeft,
            DVec3::new(0.0, 0.9, 0.0),
        );
        // Quick: a move, as before, and no bar.
        click(&mut gm, &mut session, Input::MouseRight, POINT);
        let given = orders(&session);
        assert_eq!(given.len(), 1, "{given:?}");
        assert_eq!(given[0]["order"], "move");
        assert!(!gm.order_bar_open());
        // Held still: no bar before the delay, a look; the bar after it, and no look.
        let at = cursor_at(&mut gm, &mut session, POINT);
        send(
            &mut gm,
            &mut session,
            Event::Button(Input::MouseRight, true),
        );
        frame(&mut gm, &mut session, ORDER_BAR_S * 0.5);
        assert!(!gm.order_bar_open());
        assert!(gm.is_looking());
        frame(&mut gm, &mut session, ORDER_BAR_S);
        assert!(gm.order_bar_open());
        assert!(
            !gm.is_looking(),
            "the pointer steers the bar, not the camera"
        );
        // Its chips: four rows, the orders with their keys, move chosen, hold on H, the how,
        // the shapes, the gap at three metres.
        let texts = session.texts();
        let chips = gm.order_bar(&texts).unwrap();
        let ids: Vec<&str> = chips.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "move", "hold", "patrol", "guard", "now", "waits", "none", "line", "wedge",
                "column", "less", "this", "more"
            ]
        );
        assert!(chips[0].chosen, "move is the order");
        assert!(!chips[1].chosen);
        let hold = chips.iter().find(|c| c.id == "hold").unwrap();
        assert_eq!(hold.key, "H");
        assert_eq!(hold.verb, "hold");
        let patrol = chips.iter().find(|c| c.id == "patrol").unwrap();
        assert_eq!(patrol.key, "T");
        let shape = chips.iter().find(|c| c.id == "line").unwrap();
        assert_eq!(shape.verb, "line");
        assert_eq!(chips.iter().find(|c| c.id == "this").unwrap().verb, "3 m");
        // The panel: a leader's point at the press, the chosen chip lit, a click on it sends.
        let frame = panels(&gm, &session);
        assert!(frame.row("bar:orders").is_some());
        let moved = row(&frame, "bar:move");
        assert!(matches!(moved.kind, PanelRowKind::Chosen { .. }));
        let held = row(&frame, "bar:hold");
        assert!(matches!(held.kind, PanelRowKind::Chip { click: true, .. }));
        let leader = gm
            .bar_leader(SIZE, &session.texts())
            .expect("the leader from the point to the bar");
        let (dx, dy) = (
            f64::from(leader.from[0]) - at[0],
            f64::from(leader.from[1]) - at[1],
        );
        assert!((dx * dx + dy * dy).sqrt() < 0.5, "{leader:?}");
        // Released back at the point: nothing is sent, and the bar is gone.
        send(
            &mut gm,
            &mut session,
            Event::Button(Input::MouseRight, false),
        );
        assert!(!gm.order_bar_open());
        assert_eq!(orders(&session).len(), 1, "nothing sent");
        // Released on a chip: the chip's order, hold, and the look is not resumed.
        let (mut gm, mut session, at) = bar_open(false);
        let frame = panels(&gm, &session);
        let centre = row(&frame, "bar:hold").area.centre();
        send(
            &mut gm,
            &mut session,
            Event::Cursor {
                x: f64::from(centre[0]),
                y: f64::from(centre[1]),
                width: SIZE[0],
                height: SIZE[1],
            },
        );
        assert!(gm.order_bar_open());
        assert_ne!(at, [f64::from(centre[0]), f64::from(centre[1])]);
        send(
            &mut gm,
            &mut session,
            Event::Button(Input::MouseRight, false),
        );
        let given = orders(&session);
        assert_eq!(given.len(), 1, "a fresh session: {given:?}");
        assert_eq!(given[0]["order"], "hold", "{given:?}");
        assert!(!gm.order_bar_open());
        assert!(!gm.is_looking());
    }

    #[test]
    fn the_bar_s_keys_give_their_order_and_the_arrows_and_enter_send_a_chip() {
        // H while the bar is open: the hold goes at once; the release sends nothing more.
        let (mut gm, mut session, _) = bar_open(false);
        key(&mut gm, &mut session, Command::Hold);
        assert_eq!(orders(&session).len(), 1);
        assert_eq!(orders(&session)[0]["order"], "hold");
        send(
            &mut gm,
            &mut session,
            Event::Button(Input::MouseRight, false),
        );
        assert_eq!(
            orders(&session).len(),
            1,
            "the release sends nothing more: {:?}",
            orders(&session)
        );
        // The arrows walk the chips: the first is move, the second hold; Enter sends it.
        let (mut gm, mut session, _) = bar_open(false);
        key(&mut gm, &mut session, Command::ListDown);
        let texts = session.texts();
        // The highlight is not the row's choice: it is shown as the pointer over the chip.
        assert!(!gm.order_bar(&texts).unwrap()[1].chosen);
        let shown = gm
            .bar_pointer_for_keys(&texts)
            .expect("the keys' highlight is shown as the pointer");
        let frame = panels(&gm, &session);
        assert!(row(&frame, "bar:hold").area.contains(shown));
        key(&mut gm, &mut session, Command::Confirm);
        let given = orders(&session);
        assert_eq!(given.len(), 1, "{given:?}");
        assert_eq!(given[0]["order"], "hold");
        assert!(gm.order_bar_open(), "sent: the bar stays till the release");
        send(
            &mut gm,
            &mut session,
            Event::Button(Input::MouseRight, false),
        );
        assert_eq!(orders(&session).len(), 1);
        // The wheel walks too, back up; Escape calls the bar off and the release sends nothing.
        let (mut gm, mut session, _) = bar_open(false);
        send(&mut gm, &mut session, Event::Wheel(false));
        send(&mut gm, &mut session, Event::Wheel(false));
        send(&mut gm, &mut session, Event::Wheel(true));
        let texts = session.texts();
        let shown = gm.bar_pointer_for_keys(&texts).unwrap();
        let frame = panels(&gm, &session);
        assert!(row(&frame, "bar:hold").area.contains(shown));
        gm.cancel(session.current_world());
        send(
            &mut gm,
            &mut session,
            Event::Button(Input::MouseRight, false),
        );
        assert!(orders(&session).is_empty(), "called off");
    }

    #[test]
    fn enter_sends_the_order_while_the_bar_is_open_although_the_ring_is_on_a_field() {
        // Card 4 opens a field with Enter when the inspector's ring is on one. While the order
        // bar is open Enter is the bar's: it sends the highlighted chip, and the field stays
        // shut. Without the bar, Enter on the same row opens the field (card 4, as before).
        let (mut gm, mut session) = up(world(false));
        click(
            &mut gm,
            &mut session,
            Input::MouseLeft,
            DVec3::new(0.0, 0.9, 0.0),
        );
        key(&mut gm, &mut session, Command::Panel);
        key(&mut gm, &mut session, Command::ListDown);
        {
            let texts = session.texts();
            let controls = gm.panel_controls(session.current_world(), &texts);
            assert!(
                matches!(
                    controls.get(1).and_then(|row| row.control.as_ref()),
                    Some(crate::attributes::Control::Field { .. })
                ),
                "the ring is on the Name field: {controls:?}"
            );
        }
        assert!(!gm.is_typing());
        // The bar springs over the inspector: nothing is sent, the field is not opened.
        let _ = cursor_at(&mut gm, &mut session, POINT);
        send(
            &mut gm,
            &mut session,
            Event::Button(Input::MouseRight, true),
        );
        frame(&mut gm, &mut session, ORDER_BAR_S + 0.02);
        assert!(gm.order_bar_open(), "the bar springs");
        assert!(!gm.is_typing());
        key(&mut gm, &mut session, Command::Confirm);
        assert!(!gm.is_typing(), "no field opened under the bar");
        assert!(gm.order_bar_open(), "the bar stays till the release");
        let given = orders(&session);
        assert_eq!(given.len(), 1, "Enter sent the highlighted chip: {given:?}");
        assert_eq!(given[0]["order"], "move");
        send(
            &mut gm,
            &mut session,
            Event::Button(Input::MouseRight, false),
        );
        assert!(!gm.order_bar_open());
        assert!(!gm.is_typing(), "the release opens nothing");
        // The arrows are the bar's too, while it is open: the ring stays where it was.
        let _ = cursor_at(&mut gm, &mut session, POINT);
        send(
            &mut gm,
            &mut session,
            Event::Button(Input::MouseRight, true),
        );
        frame(&mut gm, &mut session, ORDER_BAR_S + 0.02);
        key(&mut gm, &mut session, Command::ListUp);
        key(&mut gm, &mut session, Command::Confirm);
        assert_eq!(orders(&session).len(), 2, "the highlighted chip again");
        assert!(!gm.is_typing());
        send(
            &mut gm,
            &mut session,
            Event::Button(Input::MouseRight, false),
        );
        assert!(!gm.order_bar_open());
        // Without the bar, Enter on the same row is the panel's: the field opens.
        key(&mut gm, &mut session, Command::Confirm);
        assert!(
            gm.is_typing(),
            "card 4: Enter opens the field under the ring"
        );
    }

    #[test]
    fn a_focused_field_blocks_the_order_bar_s_keys_and_the_placing_keys() {
        // While a field is typed into every key of the mode is the field's (card 4): the
        // order bar's (card 3) and the placing keys (card 5) too. Although the bar is open
        // over the field, its arrows, its orders and the hold send nothing, Enter leaves the
        // field before it is the bar's, and turn, copy beside and remove send nothing.
        let (mut gm, mut session) = up(world(false));
        click(
            &mut gm,
            &mut session,
            Input::MouseLeft,
            DVec3::new(0.0, 0.9, 0.0),
        );
        assert_eq!(gm.selection().as_slice(), [EntityId(1)]);
        key(&mut gm, &mut session, Command::Panel);
        key(&mut gm, &mut session, Command::ListDown);
        key(&mut gm, &mut session, Command::Confirm);
        assert!(gm.is_typing(), "the name field is open");
        // The bar springs over the field.
        let _ = cursor_at(&mut gm, &mut session, POINT);
        send(
            &mut gm,
            &mut session,
            Event::Button(Input::MouseRight, true),
        );
        frame(&mut gm, &mut session, ORDER_BAR_S + 0.02);
        assert!(gm.order_bar_open(), "the bar springs");
        assert!(gm.is_typing(), "the field stays open");
        let entries = session.journal().unwrap().entries.len();
        let turned = |session: &Session| {
            session
                .current_world()
                .entity(EntityId(1))
                .map(|e| e.rotation_y_deg)
        };
        let turn = turned(&session);
        key(&mut gm, &mut session, Command::ListDown);
        key(&mut gm, &mut session, Command::Hold);
        key(&mut gm, &mut session, Command::Patrol);
        key(&mut gm, &mut session, Command::Formation);
        key(&mut gm, &mut session, Command::Rotate);
        key(&mut gm, &mut session, Command::Duplicate);
        key(&mut gm, &mut session, Command::Delete);
        assert!(
            orders(&session).is_empty(),
            "no order while the field is focused"
        );
        assert_eq!(session.journal().unwrap().entries.len(), entries);
        assert_eq!(turned(&session), turn, "the selection did not turn");
        assert_eq!(
            session.current_world().entities().count(),
            2,
            "no copy beside"
        );
        assert!(gm.is_typing() && gm.order_bar_open());
        // Enter is the field's first: it leaves the field (its text is not a change, nothing
        // is sent), and the bar's highlight stayed on its first chip, move.
        key(&mut gm, &mut session, Command::Confirm);
        assert!(!gm.is_typing(), "Enter left the field");
        assert!(orders(&session).is_empty(), "not the bar's yet");
        assert_eq!(session.journal().unwrap().entries.len(), entries);
        assert!(gm.order_bar_open(), "the bar stays");
        // The next Enter is the bar's.
        key(&mut gm, &mut session, Command::Confirm);
        let given = orders(&session);
        assert_eq!(given.len(), 1, "{given:?}");
        assert_eq!(
            given[0]["order"], "move",
            "the first chip, still highlighted"
        );
        send(
            &mut gm,
            &mut session,
            Event::Button(Input::MouseRight, false),
        );
    }

    #[test]
    fn the_how_shape_and_gap_chips_change_what_goes_out() {
        // Shift at the press: the order waits. Enter on the gap chip "less" sends the chosen
        // order (a move) with the bar's choices: waiting, and the spacing (two metres, for a
        // formation that has one).
        let (mut gm, mut session) = up(world(false));
        click(
            &mut gm,
            &mut session,
            Input::MouseLeft,
            DVec3::new(0.0, 0.9, 0.0),
        );
        send(&mut gm, &mut session, Event::Button(Input::ShiftLeft, true));
        cursor_at(&mut gm, &mut session, POINT);
        send(
            &mut gm,
            &mut session,
            Event::Button(Input::MouseRight, true),
        );
        frame(&mut gm, &mut session, ORDER_BAR_S + 0.02);
        send(
            &mut gm,
            &mut session,
            Event::Button(Input::ShiftLeft, false),
        );
        let texts = session.texts();
        let chips = gm.order_bar(&texts).unwrap();
        assert!(chips.iter().find(|c| c.id == "waits").unwrap().chosen);
        // Ten arrows walk to "less"; Enter sends the move in that way.
        for _ in 0..10 {
            key(&mut gm, &mut session, Command::ListDown);
        }
        let texts = session.texts();
        let lit = gm.bar_pointer_for_keys(&texts).unwrap();
        let shown = panels(&gm, &session);
        assert!(row(&shown, "bar:less").area.contains(lit));
        key(&mut gm, &mut session, Command::Confirm);
        let given = orders(&session);
        assert_eq!(given.len(), 1, "{given:?}");
        assert_eq!(given[0]["order"], "move");
        assert_eq!(given[0]["queue"], true);
        assert!(gm.order_bar_open(), "sent: the bar stays till the release");
        send(
            &mut gm,
            &mut session,
            Event::Button(Input::MouseRight, false),
        );
        assert_eq!(orders(&session).len(), 1);
        // Take the line chip with the pointer and release on it: a move in a line, waiting,
        // at the bar's spacing of three metres.
        let (mut gm, mut session) = up(world(false));
        click(
            &mut gm,
            &mut session,
            Input::MouseLeft,
            DVec3::new(0.0, 0.9, 0.0),
        );
        send(&mut gm, &mut session, Event::Button(Input::ShiftLeft, true));
        cursor_at(&mut gm, &mut session, POINT);
        send(
            &mut gm,
            &mut session,
            Event::Button(Input::MouseRight, true),
        );
        frame(&mut gm, &mut session, ORDER_BAR_S + 0.02);
        send(
            &mut gm,
            &mut session,
            Event::Button(Input::ShiftLeft, false),
        );
        let shown = panels(&gm, &session);
        let centre = row(&shown, "bar:line").area.centre();
        send(
            &mut gm,
            &mut session,
            Event::Cursor {
                x: f64::from(centre[0]),
                y: f64::from(centre[1]),
                width: SIZE[0],
                height: SIZE[1],
            },
        );
        send(
            &mut gm,
            &mut session,
            Event::Button(Input::MouseRight, false),
        );
        let given = orders(&session);
        assert_eq!(given.len(), 1, "{given:?}");
        assert_eq!(given[0]["order"], "move");
        assert_eq!(given[0]["queue"], true);
        assert_eq!(given[0]["formation"], "line");
        assert_eq!(given[0]["spacing_m"], 3.0);
        assert!(!gm.order_bar_open());
        // A release outside the bar is the common thing: a move to the point, not waiting.
        let (mut gm, mut session, _) = bar_open(false);
        cursor_at(&mut gm, &mut session, POINT + DVec3::new(0.0, 0.0, 3.0));
        send(
            &mut gm,
            &mut session,
            Event::Button(Input::MouseRight, false),
        );
        let given = orders(&session);
        assert_eq!(given.len(), 1, "{given:?}");
        assert_eq!(given[0]["order"], "move");
        assert!(given[0].get("queue").is_none());
        assert!(!gm.order_bar_open());
    }

    #[test]
    fn the_preview_is_asked_when_the_cursor_rests_and_shows_the_way() {
        let (mut gm, mut session) = up(world(false));
        click(
            &mut gm,
            &mut session,
            Input::MouseLeft,
            DVec3::new(0.0, 0.9, 0.0),
        );
        cursor_at(&mut gm, &mut session, POINT);
        // Not yet: the cursor has not rested.
        frame(&mut gm, &mut session, PREVIEW_REST_S * 0.5);
        assert!(gm.preview().is_none());
        assert_eq!(gm.preview_asks(), 0);
        // Rested: one ask, and the answer says where Scout goes.
        frame(&mut gm, &mut session, PREVIEW_REST_S);
        let answer = gm.preview().expect("asked").clone();
        assert_eq!(gm.preview_asks(), 1);
        assert_eq!(answer["places"][0]["id"], 1);
        let at = gm.preview_slots()[0].at;
        assert!(
            (at.x - POINT.x).abs() < 0.05 && (at.z - POINT.z).abs() < 0.05,
            "{at}"
        );
        assert!(gm.preview_slots()[0].refused.is_none());
        // The picture: a disc at the place and the way from Scout, in the dim ink; no
        // refusal in the warning role.
        let texts = session.texts();
        let overlay = gm.overlay(session.current_world(), SIZE, 1.0, &texts);
        let dim = overlay.ground.iter().filter(|l| l.ink == Ink::Dim).count();
        assert!(dim >= 16 + 7, "a ring of 16 and the dashes: {dim}");
        assert!(
            overlay
                .ground
                .iter()
                .all(|l| l.ink != Ink::Hue(Hue::Warning)),
            "nothing refused"
        );
        assert!(overlay.tags.is_empty(), "no waypoints yet");
        // The same frame again: no second ask (nothing moved).
        frame(&mut gm, &mut session, 0.05);
        assert_eq!(gm.preview_asks(), 1);
        // The cursor moves two metres: the preview goes until the cursor rests again.
        cursor_at(&mut gm, &mut session, POINT + DVec3::new(2.0, 0.0, 0.0));
        frame(&mut gm, &mut session, 0.05);
        assert!(gm.preview().is_none());
        frame(&mut gm, &mut session, PREVIEW_REST_S);
        assert_eq!(gm.preview_asks(), 2);
        // With the bar open the preview follows the bar's order; nothing selected, nothing.
        let (mut gm, mut session, _) = bar_open(false);
        frame(&mut gm, &mut session, 0.05);
        assert!(gm.preview().is_some(), "the bar keeps the preview asked");
        let (mut gm, mut session) = up(world(false));
        cursor_at(&mut gm, &mut session, POINT);
        frame(&mut gm, &mut session, PREVIEW_REST_S * 2.0);
        assert!(gm.preview().is_none(), "nothing selected");
        assert_eq!(gm.preview_asks(), 0);
    }

    #[test]
    fn a_refused_place_is_red_and_the_cursor_card_says_why() {
        // The point is walled in: no way reaches it, and the preview says so.
        let (mut gm, mut session) = up(world(true));
        click(
            &mut gm,
            &mut session,
            Input::MouseLeft,
            DVec3::new(0.0, 0.9, 0.0),
        );
        cursor_at(&mut gm, &mut session, POINT);
        frame(&mut gm, &mut session, PREVIEW_REST_S * 2.0);
        let slot = gm.preview_slots()[0].clone();
        assert!(slot.refused.is_some(), "{slot:?}");
        let texts = session.texts();
        let overlay = gm.overlay(session.current_world(), SIZE, 1.0, &texts);
        let warning = overlay
            .ground
            .iter()
            .filter(|l| l.ink == Ink::Hue(Hue::Warning))
            .count();
        assert!(warning >= 16 + 2, "a ring and the cross: {warning}");
        // The cursor card names the character and the reason in the player's words, in the
        // warning role: not with the engine's sentence.
        let frame = panels(&gm, &session);
        let refused = row(&frame, "card:refused");
        assert_eq!(refused.kind, PanelRowKind::Warning);
        assert_eq!(refused.text, "Scout: no way there");
        // The card stands at the pointer, inside the picture.
        let area = frame
            .panels
            .iter()
            .find(|p| p.rows.iter().any(|r| r.id == "card:refused"))
            .map(|p| p.area)
            .unwrap();
        assert!(area.x >= 0.0 && area.y >= 0.0);
        assert!(f64::from(area.x + area.w) <= SIZE[0] && f64::from(area.y + area.h) <= SIZE[1]);
        // What the order would say, an agent gets: the engine refuses it in its own words.
        let answer = gm.preview().unwrap();
        assert_eq!(answer["places"][0]["walk"]["ok"], false);
        let reason = slot.refused.as_deref().unwrap();
        assert!(reason.contains("not connected"), "{reason}");
        assert_eq!(answer["places"][0]["walk"]["reason"], json!(reason));
    }

    #[test]
    fn the_refusal_card_speaks_the_player_s_language() {
        // Both characters are selected and the point is walled in: each is refused the same
        // way, and the card says it once, for all of them, in the words of the language.
        let (mut gm, mut session) = up(world(true));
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
        assert_eq!(gm.selection().as_slice(), [EntityId(1), EntityId(2)]);
        cursor_at(&mut gm, &mut session, POINT);
        frame(&mut gm, &mut session, PREVIEW_REST_S * 2.0);
        let engine: Vec<&str> = gm
            .preview_slots()
            .iter()
            .filter_map(|s| s.refused.as_deref())
            .collect();
        assert_eq!(engine.len(), 2, "{engine:?}");
        assert!(
            engine.iter().all(|r| r.contains("not connected")),
            "{engine:?}"
        );
        let shown = panels(&gm, &session);
        let lines: Vec<&PanelRow> = shown
            .panels
            .iter()
            .flat_map(|p| p.rows.iter())
            .filter(|r| r.id == "card:refused")
            .collect();
        assert_eq!(lines.len(), 1, "one line for all: {lines:?}");
        assert_eq!(lines[0].text, "2 characters: no way there");
        assert!(shown.row("card:more").is_none());
        // In Flemish Dutch the same.
        session
            .run(
                "ui.setting",
                &json!({"lang": "nl-BE", "ui_scale": 1.0, "palette": "default", "reduce_motion": false}),
            )
            .unwrap();
        let shown = panels(&gm, &session);
        assert_eq!(
            row(&shown, "card:refused").text,
            "2 personages: geen weg ernaartoe"
        );
        session
            .run(
                "ui.setting",
                &json!({"lang": "en", "ui_scale": 1.0, "palette": "default", "reduce_motion": false}),
            )
            .unwrap();
        // One character: the line names it.
        click(
            &mut gm,
            &mut session,
            Input::MouseLeft,
            DVec3::new(0.0, 0.9, 0.0),
        );
        assert_eq!(gm.selection().as_slice(), [EntityId(1)]);
        cursor_at(&mut gm, &mut session, POINT);
        frame(&mut gm, &mut session, PREVIEW_REST_S * 2.0);
        let shown = panels(&gm, &session);
        assert_eq!(row(&shown, "card:refused").text, "Scout: no way there");
    }

    #[test]
    fn waypoints_carry_numbers_and_chevrons_and_the_card_names_them() {
        let (mut gm, mut session) = up(world(false));
        click(
            &mut gm,
            &mut session,
            Input::MouseLeft,
            DVec3::new(0.0, 0.9, 0.0),
        );
        click(&mut gm, &mut session, Input::MouseRight, POINT);
        send(&mut gm, &mut session, Event::Button(Input::ShiftLeft, true));
        click(
            &mut gm,
            &mut session,
            Input::MouseRight,
            POINT + DVec3::new(4.0, 0.0, 0.0),
        );
        click(
            &mut gm,
            &mut session,
            Input::MouseRight,
            POINT + DVec3::new(8.0, 0.0, 0.0),
        );
        send(
            &mut gm,
            &mut session,
            Event::Button(Input::ShiftLeft, false),
        );
        frame(&mut gm, &mut session, 0.05);
        let chains: Vec<usize> = gm.waypoint_chains()[0]
            .stops
            .iter()
            .map(|s| s.order)
            .collect();
        assert_eq!(chains, [0, 1, 2]);
        let texts = session.texts();
        let overlay = gm.overlay(session.current_world(), SIZE, 1.0, &texts);
        // The followed order's word over its stop, the waiting orders' numbers over theirs.
        let tags: Vec<&str> = overlay.tags.iter().map(|t| t.text.as_str()).collect();
        assert_eq!(tags, ["move", "1", "2"]);
        assert_eq!(overlay.tags[0].hue, Hue::Friend);
        assert_eq!(overlay.tags[1].hue, Hue::Warning);
        assert_eq!(overlay.tags[2].hue, Hue::Warning);
        // The legs carry chevrons in the hue of the order they belong to.
        let friend = overlay
            .ground
            .iter()
            .filter(|l| l.ink == Ink::Hue(Hue::Friend))
            .count();
        let warning = overlay
            .ground
            .iter()
            .filter(|l| l.ink == Ink::Hue(Hue::Warning))
            .count();
        assert!(friend >= 2, "one followed leg: {friend}");
        assert!(warning >= 4, "two waiting legs: {warning}");
        // The pointer over the second stop: the cursor card names it.
        let held = gm.waypoint_chains()[0].stops[1].at;
        let pointer = cursor_at(&mut gm, &mut session, held);
        let shown = panels(&gm, &session);
        let card = shown
            .panels
            .iter()
            .find(|p| p.title.starts_with("waypoint 1"))
            .expect("the waypoint's card");
        assert_eq!(card.rows.len(), 2, "how it is moved and taken off");
        assert_eq!(card.rows[0].text, "drag it to move it");
        let (dx, dy) = (
            f64::from(card.area.x) - pointer[0],
            f64::from(card.area.y) - pointer[1],
        );
        assert!(dx >= 0.0 && dy >= 0.0 && dx < 60.0, "{card:?}");
        // A waiting order taken off: the numbers move up.
        click(
            &mut gm,
            &mut session,
            Input::MouseLeft,
            DVec3::new(0.0, 0.9, 0.0),
        );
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
        frame(&mut gm, &mut session, 0.05);
        let chains: Vec<usize> = gm.waypoint_chains()[0]
            .stops
            .iter()
            .map(|s| s.order)
            .collect();
        assert_eq!(chains, [0, 1]);
        let texts = session.texts();
        let overlay = gm.overlay(session.current_world(), SIZE, 1.0, &texts);
        let tags: Vec<&str> = overlay.tags.iter().map(|t| t.text.as_str()).collect();
        assert_eq!(tags, ["move", "1"]);
    }

    #[test]
    fn the_cursor_card_names_a_character_under_its_badge() {
        let (mut gm, mut session) = up(world(false));
        frame(&mut gm, &mut session, 0.5);
        // The pointer over Scout's badge.
        let texts = session.texts();
        let overlay = gm.overlay(session.current_world(), SIZE, 1.0, &texts);
        let badge = overlay
            .badges
            .iter()
            .find(|b| b.subject == Subject::Character(1))
            .expect("Scout's badge");
        let c = badge.area.centre();
        send(
            &mut gm,
            &mut session,
            Event::Cursor {
                x: f64::from(c[0]),
                y: f64::from(c[1]),
                width: SIZE[0],
                height: SIZE[1],
            },
        );
        frame(&mut gm, &mut session, 0.05);
        assert_eq!(gm.hovered(), Some(&Subject::Character(1)));
        let shown = panels(&gm, &session);
        let card = shown
            .panels
            .iter()
            .find(|p| p.title == "Scout")
            .expect("the card");
        let said = |id: &str| {
            card.rows
                .iter()
                .find(|r| r.id == format!("card:{id}"))
                .map(|r| (r.text.clone(), r.detail.clone()))
        };
        assert_eq!(said("side"), Some(("side".into(), "blue".into())));
        assert_eq!(said("health"), Some(("health".into(), "80 of 100".into())));
        assert_eq!(said("order"), Some(("order".into(), "hold".into())));
        assert_eq!(said("queue"), Some(("queue".into(), "none".into())));
        assert_eq!(said("group"), Some(("group".into(), "alpha".into())));
        assert_eq!(said("stance"), Some(("stance".into(), "standing".into())));
        // Over nothing: no card.
        cursor_at(&mut gm, &mut session, DVec3::new(-20.0, 0.0, -20.0));
        frame(&mut gm, &mut session, 0.05);
        assert!(gm.hovered().is_none());
        let shown = panels(&gm, &session);
        assert!(shown.row("card:side").is_none());
    }

    #[test]
    fn the_badges_chip_hides_the_badges_and_the_strip_counts_the_unmarked() {
        let (mut gm, mut session) = up(world(false));
        frame(&mut gm, &mut session, 0.5);
        let shown = panels(&gm, &session);
        let chip = row(&shown, "chip:gm_badges");
        assert!(matches!(chip.kind, PanelRowKind::Chip { click: true, .. }));
        assert_eq!(chip.text, "badges");
        let dim = matches!(chip.kind, PanelRowKind::Chip { dim: true, .. });
        assert!(!dim, "shown: not dim");
        let centre = chip.area.centre();
        send(
            &mut gm,
            &mut session,
            Event::Cursor {
                x: f64::from(centre[0]),
                y: f64::from(centre[1]),
                width: SIZE[0],
                height: SIZE[1],
            },
        );
        send(&mut gm, &mut session, Event::Button(Input::MouseLeft, true));
        send(
            &mut gm,
            &mut session,
            Event::Button(Input::MouseLeft, false),
        );
        assert!(!gm.badges_shown(), "the chip hides the badges");
        let shown = panels(&gm, &session);
        let chip = row(&shown, "chip:gm_badges");
        assert!(matches!(chip.kind, PanelRowKind::Chip { dim: true, .. }));
        key(&mut gm, &mut session, Command::Badges);
        assert!(gm.badges_shown());
        // The strip: 209 characters in view, 200 badges, "+9 not marked".
        let mut w = World::new("Many", 1);
        w.terrain = Some(Terrain {
            size_m: 400.0,
            cell_m: 1.0,
            source: TerrainSource::Flat { height_m: 0.0 },
            ..Default::default()
        });
        w.view.game_master = true;
        let mut placed = 0;
        'rows: for row in 0..13 {
            for col in 0..16 {
                if placed == 209 {
                    break 'rows;
                }
                let (x, z) = (-60.0 + 8.0 * f64::from(col), -60.0 + 10.0 * f64::from(row));
                w.add_entity(EntityDraft {
                    name: format!("S{placed}"),
                    position: [x, 0.0, z],
                    components: vec![Component::Character(Character::default())],
                    ..EntityDraft::default()
                })
                .unwrap();
                placed += 1;
            }
        }
        let (mut gm, mut session) = up(w);
        gm.look_from(DVec3::new(0.0, 150.0, 8.0), DVec3::new(0.0, 0.0, 0.0));
        frame(&mut gm, &mut session, 0.5);
        // 209 characters, but the player's own has no badge: 208 counted, 200 badges.
        assert_eq!(gm.not_marked(), 8);
        let shown = panels(&gm, &session);
        let strip = row(&shown, "strip:mode").text.clone();
        assert!(strip.ends_with("· +8 not marked"), "{strip}");
        let _ = Catalog::default();
    }

    #[test]
    fn the_bar_s_time_is_the_controls_hold_once_the_host_gives_it() {
        // The mode's own time is the design's; a host hands the controls' hold over.
        let (mut gm, mut session) = up(world(false));
        assert!((gm.hold_s() - ORDER_BAR_S).abs() < 1e-9);
        gm.set_hold_s(0.35);
        assert!((gm.hold_s() - 0.35).abs() < 1e-9);
        // A time that is no time leaves it; one over the controls' largest is that largest.
        gm.set_hold_s(f64::NAN);
        assert!((gm.hold_s() - 0.35).abs() < 1e-9);
        gm.set_hold_s(-1.0);
        assert!((gm.hold_s() - 0.35).abs() < 1e-9);
        gm.set_hold_s(60.0);
        assert!((gm.hold_s() - 5.0).abs() < 1e-9, "{}", gm.hold_s());
        // The bar springs at the controls' time, not before.
        click(
            &mut gm,
            &mut session,
            Input::MouseLeft,
            DVec3::new(0.0, 0.9, 0.0),
        );
        gm.set_hold_s(0.35);
        cursor_at(&mut gm, &mut session, POINT);
        send(
            &mut gm,
            &mut session,
            Event::Button(Input::MouseRight, true),
        );
        frame(&mut gm, &mut session, ORDER_BAR_S + 0.02);
        assert!(!gm.order_bar_open(), "not yet at the controls' longer hold");
        frame(&mut gm, &mut session, 0.2);
        assert!(gm.order_bar_open());
        send(
            &mut gm,
            &mut session,
            Event::Button(Input::MouseRight, false),
        );
    }

    #[test]
    fn a_click_at_long_frames_springs_no_bar() {
        // The right button is down for 190 ms, less than the hold's 200, and the frames take
        // 140: the frame that begins while it is down hears of it at its end.
        let (mut gm, mut session) = up(world(false));
        gm.set_hold_s(0.2);
        click(
            &mut gm,
            &mut session,
            Input::MouseLeft,
            DVec3::new(0.0, 0.9, 0.0),
        );
        cursor_at(&mut gm, &mut session, POINT);
        frame(&mut gm, &mut session, 0.14);
        gm.happened(Seen::handed_over(140.0, None));
        send(
            &mut gm,
            &mut session,
            Event::Button(Input::MouseRight, true),
        );
        frame(&mut gm, &mut session, 0.14);
        frame(&mut gm, &mut session, 0.14);
        assert!(!gm.order_bar_open(), "heard of it 140 ms ago");
        frame(&mut gm, &mut session, 0.14);
        assert!(gm.order_bar_open(), "held on: 280 ms");
    }

    #[test]
    fn the_bar_s_words_come_from_the_language() {
        let (gm, mut session, _) = bar_open(false);
        let _ = session.run(
            "ui.setting",
            &json!({"lang": "nl-BE", "ui_scale": 1.0, "palette": "default", "reduce_motion": false}),
        );
        let texts = session.texts();
        let chips = gm.order_bar(&texts).unwrap();
        let said = |id: &str| chips.iter().find(|c| c.id == id).map(|c| c.verb.clone());
        assert_eq!(said("move").as_deref(), Some("verplaatsen"));
        assert_eq!(said("hold").as_deref(), Some("houden"));
        assert_eq!(said("waits").as_deref(), Some("wacht"));
        assert_eq!(said("less").as_deref(), Some("minder"));
        let frame = panels(&gm, &session);
        assert_eq!(row(&frame, "bar:orders").text, "bevelen");
        assert_eq!(row(&frame, "bar:gap").text, "tussenruimte");
        let panel = frame
            .panels
            .iter()
            .find(|p| p.rows.iter().any(|r| r.id == "bar:orders"))
            .unwrap();
        assert_eq!(panel.title, "Bevel");
        assert_eq!(row(&frame, "chip:gm_badges").text, "badges");
    }

    #[test]
    fn the_shape_chips_say_their_word_in_the_language_in_use() {
        // The formation's words in the bar's shape row and in the band's formation chip: in
        // Flemish Dutch a Dutch word ("lijn"), not the misspelt loan ("linie").
        let (mut gm, mut session, _) = bar_open(false);
        let shapes = |gm: &Gm, session: &Session| -> Vec<(String, String)> {
            let texts = session.texts();
            gm.order_bar(&texts)
                .unwrap()
                .into_iter()
                .filter(|c| c.row == Row::Shape)
                .map(|c| (c.id.clone(), c.verb.clone()))
                .collect()
        };
        let words = |pairs: [&str; 8]| -> Vec<(String, String)> {
            pairs
                .chunks(2)
                .map(|pair| (pair[0].to_string(), pair[1].to_string()))
                .collect()
        };
        assert_eq!(
            shapes(&gm, &session),
            words([
                "none", "none", "line", "line", "wedge", "wedge", "column", "column"
            ])
        );
        let _ = session.run(
            "ui.setting",
            &json!({"lang": "nl-BE", "ui_scale": 1.0, "palette": "default", "reduce_motion": false}),
        );
        assert_eq!(
            shapes(&gm, &session),
            words([
                "none", "geen", "line", "lijn", "wedge", "wig", "column", "kolom"
            ])
        );
        // The band's formation chip, once the formation is a line.
        key(&mut gm, &mut session, Command::Formation);
        assert_eq!(gm.formation(), Formation::Line);
        assert_eq!(
            row(&panels(&gm, &session), "chip:gm_formation").text,
            "lijn"
        );
        // Every key of the game master's words is in both of the engine's languages.
        let engine = Catalog::engine();
        let en = engine.table("en").unwrap();
        let nl = engine.table("nl-BE").unwrap();
        let ours = |key: &str| key.starts_with("gm.") || key.starts_with("action.gm");
        let missing: Vec<&String> = en
            .keys()
            .filter(|k| ours(k) && !nl.contains_key(*k))
            .collect();
        assert!(missing.is_empty(), "nl-BE lacks {missing:?}");
        let missing: Vec<&String> = nl
            .keys()
            .filter(|k| ours(k) && !en.contains_key(*k))
            .collect();
        assert!(missing.is_empty(), "en lacks {missing:?}");
    }

    #[test]
    fn the_discs_and_dashes_are_bounded_and_never_nan() {
        // A dash of a leg with no length draws nothing; a long leg draws at most so many.
        let mut out = Vec::new();
        dashed(DVec3::ZERO, DVec3::ZERO, Ink::Dim, &mut out);
        assert!(out.is_empty());
        dashed(
            DVec3::ZERO,
            DVec3::new(10_000.0, 0.0, 0.0),
            Ink::Dim,
            &mut out,
        );
        assert!(out.len() <= MAX_DASHES, "{}", out.len());
        out.clear();
        dashed(
            DVec3::new(f64::NAN, 0.0, 0.0),
            DVec3::ZERO,
            Ink::Dim,
            &mut out,
        );
        assert!(out.is_empty());
        ring(DVec3::ZERO, f64::NAN, Ink::Dim, 1.0, &mut out);
        assert!(out.is_empty());
        ring(DVec3::ZERO, 0.6, Ink::Dim, 1.0, &mut out);
        assert_eq!(out.len(), 16);
    }
}
