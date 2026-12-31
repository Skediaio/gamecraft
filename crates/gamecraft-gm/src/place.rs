//! Placing and arranging with the mouse: whether the prefab under the cursor can stand where
//! it is ([`Blocked`]), the ghost that shows it (green where it can, red and crossed where it
//! cannot), the drag that moves the selection, the keys that turn, duplicate and take back.
//!
//! Every edit is the command an agent would send (`prefab.spawn`, `entity.set`, `entity.add`,
//! `entity.remove_many`), so the journal holds it. A running world has no history of its own
//! (`edit.undo` is the document's), so the mode keeps the edits it made itself ([`Edit`]) and
//! takes one back with the command that reverses it: a placed entity is removed, a moved one
//! is set back where it stood, a removed one is placed again from what it was (under a new
//! id). While nothing plays, the keys are the engine's own `edit.undo` and `edit.redo`.

use crate::pick;
use crate::spawn::Prefab;
use crate::{CLICK_SLOP_PX, Ctx, Gm, Placing, apart};
use gamecraft_engine::{Refusal, Session};
use gamecraft_math::{DVec3, Portable, wrap_deg, yaw_forward};
use gamecraft_project::locale::Translate;
use gamecraft_render::{Tracer, TracerLook};
use gamecraft_world::{Entity, EntityId, World};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// What Shift and the turn key, or a notch of the wheel, turn a ghost or the selection,
/// degrees.
pub const TURN_FINE_DEG: f64 = 15.0;
/// The gap a duplicate leaves beside what it copies, metres.
pub const DUPLICATE_GAP_M: f64 = 0.5;
/// How many of its own edits the mode can take back.
pub const MAX_HISTORY: usize = 64;
/// Most entities one drag moves, one key turns or duplicates.
pub const MAX_ARRANGED: usize = 64;
/// A drag shorter than this on the ground moves nothing, metres.
pub const MOVE_MIN_M: f64 = 0.05;
/// Segments of a footprint's ring.
const RING_SEGMENTS: u32 = 24;
/// The segments round the heading that are the bold front: a third of the ring.
const FRONT_SEGMENTS: u32 = 8;
/// How many lines, side by side, a bold line is drawn with.
const BOLD_LINES: u32 = 3;
/// How far apart a bold line's lines are, as a share of the radius (of the narrower half of
/// a rectangle).
const BOLD_GAP: f64 = 0.05;
/// The arrowhead at the front: its base is this share of the radius (of the rectangle's
/// narrowest half, times two) wide, and it is nearly as long as that.
const HEAD_SHARE: f64 = 1.0 / 6.0;
/// How far the ghost's lines are lifted off the ground, metres.
const LIFT_M: f64 = 0.06;
/// The ghost where it can stand and where it cannot, linear RGB.
const FREE_RGB: [f64; 3] = [0.15, 1.0, 0.25];
const BLOCKED_RGB: [f64; 3] = [1.0, 0.05, 0.05];
/// The ring round what stands in a refused ghost's way: the `warning` role of the default
/// palette, as the overlay's lines take a colour and not a role.
pub fn blocker_look() -> TracerLook {
    TracerLook::of_color(
        gamecraft_project::palette::Palette::Default
            .colors()
            .warning,
    )
}

/// Why a prefab cannot stand at a place: what the engine's one rule refused it for
/// ([`gamecraft_engine::Refusal`], the `query.placement` command), with the words to say it.
#[derive(Clone, Debug, PartialEq)]
pub enum Blocked {
    /// There is no ground under a part of it.
    Outside,
    /// The water under it is too deep.
    Water {
        /// How deep, metres.
        depth_m: f64,
    },
    /// Its base is not on the ground.
    OffGround {
        /// How far over the ground it hangs, metres; below 0 it lies under it.
        gap_m: f64,
    },
    /// The ground under its footprint is too steep.
    Steep {
        /// The steepest slope under it, degrees.
        slope_deg: f64,
    },
    /// Another entity stands in its way.
    Occupied {
        /// The entity (the top of its hierarchy).
        by: EntityId,
        /// Its name.
        name: String,
    },
}

impl Blocked {
    /// What the engine refused, with the name of what stands in the way in `world`.
    pub fn of(refusal: &Refusal, world: &World) -> Blocked {
        match *refusal {
            Refusal::Outside { .. } => Blocked::Outside,
            Refusal::Water { depth_m, .. } => Blocked::Water { depth_m },
            Refusal::OffGround { gap_m, .. } => Blocked::OffGround { gap_m },
            Refusal::Steep { slope_deg, .. } => Blocked::Steep { slope_deg },
            Refusal::Occupied { by, .. } => Blocked::Occupied {
                by,
                name: world.entity(by).map_or(String::new(), |e| e.name.clone()),
            },
        }
    }

    /// The sentence the cursor card tells, in the language in use (`gm.blocked.*`).
    pub fn said_in(&self, texts: &dyn Translate) -> String {
        match self {
            Blocked::Outside => texts.text("gm.blocked.outside", &[]),
            Blocked::Water { depth_m } => texts.text(
                "gm.blocked.water",
                &[("depth", json!(format!("{depth_m:.1}")))],
            ),
            Blocked::OffGround { gap_m } => texts.text(
                "gm.blocked.off_ground",
                &[("gap", json!(format!("{:.1}", gap_m.abs())))],
            ),
            Blocked::Steep { slope_deg } => texts.text(
                "gm.blocked.steep",
                &[("slope", json!(format!("{slope_deg:.0}")))],
            ),
            Blocked::Occupied { by, name } if name.trim().is_empty() => {
                texts.text("gm.blocked.unnamed", &[("id", json!(by.0))])
            }
            Blocked::Occupied { name, .. } => {
                texts.text("gm.blocked.occupied", &[("name", json!(name))])
            }
        }
    }

    /// The sentence the panel tells.
    pub fn said(&self) -> String {
        match self {
            Blocked::Outside => "there is no ground under all of it here".into(),
            Blocked::Water { depth_m } => {
                format!("the water is too deep here ({depth_m:.1} m)")
            }
            Blocked::OffGround { gap_m } => {
                format!(
                    "it would not stand on the ground ({:.1} m off)",
                    gap_m.abs()
                )
            }
            Blocked::Steep { slope_deg } => {
                format!("the ground is too steep here ({slope_deg:.0}°)")
            }
            Blocked::Occupied { by, name } if name.trim().is_empty() => {
                format!("entity {} stands in the way", by.0)
            }
            Blocked::Occupied { name, .. } => format!("`{name}` stands in the way"),
        }
    }
}

/// One overlay line.
fn line(from: DVec3, to: DVec3, look: TracerLook, out: &mut Vec<Tracer>) {
    if from.is_finite() && to.is_finite() {
        out.push(Tracer {
            from: from.to_array(),
            to: to.to_array(),
            age_s: 0.0,
            look,
        });
    }
}

/// The lines of the ghost of `prefab` at `at`, turned `yaw_deg` (`docs/design/game-master-ui.md`,
/// §5). What the prefab is decides the shape: the turned rectangle of its footprint
/// ([`Prefab::box_half`]) for a box, a ring of its reach for the rest; either way its front
/// third is bold, centred on its heading, an arrowhead lies on the ground pointing out of it,
/// and there is no post (the height is in the card at the cursor). Green where it can stand;
/// red, with a cross over the footprint, where not.
pub fn ghost_footprint(
    prefab: &Prefab,
    at: DVec3,
    yaw_deg: f64,
    blocked: bool,
    out: &mut Vec<Tracer>,
) {
    match prefab.box_half {
        Some(half) if half.iter().all(|v| v.is_finite() && *v > 0.0) => {
            rectangle(at, half, yaw_deg, blocked, out);
        }
        _ => footprint(at, prefab.radius_m, yaw_deg, blocked, out),
    }
}

/// A linear colour channel to its byte on the sRGB curve (IEC 61966-2-1), as a tracer's
/// colours are given.
fn byte(linear: f64) -> u8 {
    let l = if linear.is_finite() {
        linear.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let e = if l <= 0.003_130_8 {
        l * 12.92
    } else {
        1.055 * l.ppowf(1.0 / 2.4) - 0.055
    };
    (e * 255.0).round() as u8
}

/// The looks of a ghost: its thin lines, in the colour itself and dim, and its bold ones,
/// bright and lightened halfway to white ([`TracerLook::of_color`]).
fn looks(blocked: bool) -> (TracerLook, TracerLook) {
    let colour = if blocked { BLOCKED_RGB } else { FREE_RGB };
    let thin = TracerLook {
        glow_rgb: colour.map(|c| byte(c * 0.3)),
        core_rgb: colour.map(|c| byte(c * 0.7)),
        fire: None,
    };
    (thin, TracerLook::of_color(colour))
}

/// The vector to the right of a yaw, on the ground.
fn right_of(yaw_deg: f64) -> DVec3 {
    let (s, c) = gamecraft_math::deg_to_rad(yaw_deg).psin_cos();
    DVec3::new(c, 0.0, -s)
}

/// A line as several side by side, each a parallel of it: a bold one.
fn bold_line(from: DVec3, to: DVec3, gap: f64, look: TracerLook, out: &mut Vec<Tracer>) {
    let along = to - from;
    let across = DVec3::new(along.z, 0.0, -along.x);
    let len = across.length();
    if !(len.is_finite() && len > 0.0 && gap.is_finite() && gap > 0.0) {
        line(from, to, look, out);
        return;
    }
    let across = across / len;
    let spread = gap * f64::from(BOLD_LINES - 1) * 0.5;
    for i in 0..BOLD_LINES {
        let offset = across * (spread - gap * f64::from(i));
        line(from + offset, to + offset, look, out);
    }
}

/// The arrowhead on the ground whose base is centred on `front`, across the heading `yaw_deg`,
/// `width` wide: its outline and two lines within, all bold.
fn arrowhead(front: DVec3, yaw_deg: f64, width: f64, look: TracerLook, out: &mut Vec<Tracer>) {
    if !(width.is_finite() && width > 0.0) {
        return;
    }
    let forward = yaw_forward(yaw_deg);
    let right = right_of(yaw_deg);
    let half = width * 0.5;
    let tip = front + forward * (width * 0.9);
    let left = front - right * half;
    let r = front + right * half;
    let inner_l = front - right * (half / 3.0);
    let inner_r = front + right * (half / 3.0);
    for (a, b) in [
        (left, tip),
        (r, tip),
        (left, r),
        (inner_l, tip),
        (inner_r, tip),
    ] {
        bold_line(a, b, width * BOLD_GAP, look, out);
    }
}

/// The lines of a ring footprint at `at`: the ghost of what has no box to show (a character's
/// capsule, a zone, a trigger), and the mark of an entity being dragged from where it stood.
/// A ring of `radius_m` with its front third bold, centred on the heading `yaw_deg`, and an
/// arrowhead pointing out of it.
pub fn footprint(at: DVec3, radius_m: f64, yaw_deg: f64, blocked: bool, out: &mut Vec<Tracer>) {
    if !(at.is_finite() && radius_m.is_finite() && radius_m > 0.0) {
        return;
    }
    let (thin, bold) = looks(blocked);
    let base = at + DVec3::Y * LIFT_M;
    let middle = i64::from(RING_SEGMENTS / 2);
    let point = |k: i64| {
        let turned = 360.0 * (k - middle) as f64 / f64::from(RING_SEGMENTS);
        base + yaw_forward(yaw_deg + turned) * radius_m
    };
    let front_from = middle - i64::from(FRONT_SEGMENTS / 2);
    let front_to = middle + i64::from(FRONT_SEGMENTS / 2);
    for k in 0..RING_SEGMENTS {
        let k = i64::from(k);
        let (from, to) = (point(k), point(k + 1));
        if (front_from..front_to).contains(&k) {
            bold_line(from, to, radius_m * BOLD_GAP, bold, out);
        } else {
            line(from, to, thin, out);
        }
    }
    let width = radius_m * HEAD_SHARE;
    arrowhead(
        base + yaw_forward(yaw_deg) * radius_m,
        yaw_deg,
        width,
        bold,
        out,
    );
    if blocked {
        let d = radius_m * core::f64::consts::FRAC_1_SQRT_2;
        line(
            base + DVec3::new(-d, 0.0, -d),
            base + DVec3::new(d, 0.0, d),
            bold,
            out,
        );
        line(
            base + DVec3::new(-d, 0.0, d),
            base + DVec3::new(d, 0.0, -d),
            bold,
            out,
        );
    }
}

/// The lines of the ghost of a box: the turned rectangle of its footprint, its front edge
/// bold, an arrowhead in front of it, a cross over it where it cannot stand.
fn rectangle(at: DVec3, half: [f64; 2], yaw_deg: f64, blocked: bool, out: &mut Vec<Tracer>) {
    let [hx, hz] = half;
    if !(at.is_finite() && hx.is_finite() && hz.is_finite() && hx > 0.0 && hz > 0.0) {
        return;
    }
    let (thin, bold) = looks(blocked);
    let base = at + DVec3::Y * LIFT_M;
    let forward = yaw_forward(yaw_deg);
    let right = right_of(yaw_deg);
    // A local point `[x, z]` of the footprint: its front is -Z, its right is +X.
    let local = |x: f64, z: f64| base + right * x - forward * z;
    let front_l = local(-hx, -hz);
    let front_r = local(hx, -hz);
    let back_r = local(hx, hz);
    let back_l = local(-hx, hz);
    let narrow = hx.min(hz);
    bold_line(front_l, front_r, narrow * BOLD_GAP, bold, out);
    for (from, to) in [(front_r, back_r), (back_r, back_l), (back_l, front_l)] {
        line(from, to, thin, out);
    }
    arrowhead(
        local(0.0, -hz),
        yaw_deg,
        narrow * HEAD_SHARE * 2.0,
        bold,
        out,
    );
    if blocked {
        line(front_l, back_r, bold, out);
        line(front_r, back_l, bold, out);
    }
}

/// Where an entity stands and how it is turned.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    /// The entity.
    pub id: EntityId,
    /// Its position.
    pub position: [f64; 3],
    /// Its turn about +Y, degrees.
    pub yaw_deg: f64,
}

impl Pose {
    fn of(entity: &Entity) -> Pose {
        Pose {
            id: entity.id,
            position: entity.position,
            yaw_deg: entity.rotation_y_deg,
        }
    }

    /// The `entity.set` that puts the entity back in this pose.
    fn set(&self) -> Value {
        json!({ "id": self.id.0, "position": self.position, "rotation_y_deg": self.yaw_deg })
    }
}

/// One edit the mode made, as what takes it back needs.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    /// Entities were placed: taking it back removes them (as they are then, so doing it
    /// again places them as they were when it was taken back).
    Placed {
        /// The entities placed.
        ids: Vec<EntityId>,
    },
    /// Entities were removed: taking it back runs `again`, which places them as they were,
    /// under new ids; the other edits kept then follow the new ids.
    Removed {
        /// The entities removed, one per command of `again`.
        ids: Vec<EntityId>,
        /// The commands that place them again.
        again: Vec<(String, Value)>,
    },
    /// Entities were moved or turned from `from` to `to`.
    Posed {
        /// Where they were.
        from: Vec<Pose>,
        /// Where they are.
        to: Vec<Pose>,
    },
}

/// A drag of the selection over the ground, until the button is let go.
#[derive(Clone, Debug, PartialEq)]
struct Moving {
    /// The ground point the drag began on.
    anchor: DVec3,
    /// How far the cursor's ground point is from it now (y is 0).
    delta: DVec3,
    /// The entities moved, where they stood, and the reach of each for its ring.
    starts: Vec<(Pose, f64)>,
}

/// What the mode keeps for arranging: the drag under way, a press that began on a panel, and
/// its own edits to take back and to do again.
#[derive(Clone, Debug, Default)]
pub struct Arrange {
    moving: Option<Moving>,
    /// The left button went down on a panel: its release is the panel's.
    pub(crate) panel_press: bool,
    undo: Vec<Edit>,
    redo: Vec<Edit>,
}

impl Arrange {
    /// Forgets the drag and the press (the edits stay to be taken back).
    pub(crate) fn release(&mut self) {
        self.moving = None;
        self.panel_press = false;
    }

    /// Forgets everything: a new start of the simulation has none of the edits.
    pub(crate) fn clear(&mut self) {
        *self = Arrange::default();
    }

    /// How many edits can be taken back, and how many done again.
    pub fn depth(&self) -> (usize, usize) {
        (self.undo.len(), self.redo.len())
    }

    /// The edit the undo key would take back, the last made.
    pub fn last_undo(&self) -> Option<&Edit> {
        self.undo.last()
    }

    /// The edit the redo key would do again, the last taken back.
    pub fn last_redo(&self) -> Option<&Edit> {
        self.redo.last()
    }

    /// Whether the selection is being dragged.
    pub fn is_moving(&self) -> bool {
        self.moving.is_some()
    }

    /// The entity `old` is `new` from now on in every edit kept.
    fn follow(&mut self, old: EntityId, new: EntityId) {
        let swap = |id: &mut EntityId| {
            if *id == old {
                *id = new;
            }
        };
        for edit in self.undo.iter_mut().chain(self.redo.iter_mut()) {
            match edit {
                Edit::Placed { ids } | Edit::Removed { ids, .. } => ids.iter_mut().for_each(swap),
                Edit::Posed { from, to } => from
                    .iter_mut()
                    .chain(to.iter_mut())
                    .for_each(|pose| swap(&mut pose.id)),
            }
        }
    }

    fn record(&mut self, edit: Edit) {
        self.undo.push(edit);
        if self.undo.len() > MAX_HISTORY {
            self.undo.remove(0);
        }
        self.redo.clear();
    }
}

/// The command that places `entity` again as it is, at `at` when given (on the ground there)
/// and where it stands otherwise: `prefab.spawn` with its components as overrides for an
/// instance of a prefab (the prefab brings its children), `entity.add` for any other.
fn recreate(entity: &Entity, at: Option<[f64; 2]>) -> Option<(String, Value)> {
    let components = serde_json::to_value(&entity.components).ok()?;
    let mut params = json!({ "rotation_y_deg": entity.rotation_y_deg });
    let map = params.as_object_mut()?;
    match at {
        Some(at) => map.insert("at".into(), json!(at)),
        None => map.insert("position".into(), json!(entity.position)),
    };
    if !entity.name.is_empty() {
        map.insert("name".into(), json!(entity.name));
    }
    Some(match &entity.prefab {
        Some(prefab) => {
            map.insert("prefab".into(), json!(prefab));
            map.insert("overrides".into(), components);
            ("prefab.spawn".to_string(), params)
        }
        None => {
            map.insert("components".into(), components);
            ("entity.add".to_string(), params)
        }
    })
}

/// The id a placing command answered with.
fn placed_id(answer: &Value) -> Option<EntityId> {
    answer.get("id").and_then(Value::as_u64).map(EntityId)
}

/// Why a click would not place `prefab` at `at`, turned `yaw_deg`, in the current world.
fn blocked_at(session: &Session, prefab: &str, at: DVec3, yaw_deg: f64) -> Option<Blocked> {
    let round = crate::spawn::round_cm;
    match session.placement_at(prefab, [round(at.x), round(at.z)], round(yaw_deg)) {
        Ok(Some(found)) => Some(Blocked::of(&found.refusal?, session.current_world())),
        Ok(None) => Some(Blocked::Outside),
        Err(_) => None,
    }
}

impl Gm {
    /// What the mode keeps of arranging, for a test or a tool.
    pub fn arrange(&self) -> &Arrange {
        &self.arrange
    }

    /// Why the ghost cannot stand where it is, when it cannot.
    pub fn ghost_blocked(&self) -> Option<&Blocked> {
        match &self.placing {
            Some(Placing::Ghost(ghost)) => ghost.blocked.as_ref(),
            _ => None,
        }
    }

    /// The top-most selected entities, at most [`MAX_ARRANGED`], in the selection's order.
    fn arranged(&self, world: &World) -> Vec<EntityId> {
        let mut out: Vec<EntityId> = Vec::new();
        for &id in self.selection.as_slice() {
            let root = pick::root_of(world, id);
            if world.entity(root).is_some() && !out.contains(&root) {
                out.push(root);
            }
            if out.len() >= MAX_ARRANGED {
                break;
            }
        }
        out
    }

    /// Whether `prefab` can stand at `at`, turned `yaw_deg`, asked of the engine now
    /// ([`gamecraft_engine::Session::placement_at`]): with the numbers a click would send
    /// ([`crate::spawn::spawn_params`]), so the ghost says what the click will do. What the
    /// engine cannot measure is not refused here: the command says why.
    pub(crate) fn ghost_standing(
        &self,
        ctx: &Ctx<'_>,
        prefab: &str,
        at: DVec3,
        yaw_deg: f64,
    ) -> Option<Blocked> {
        blocked_at(ctx.session, prefab, at, yaw_deg)
    }

    /// A click with a ghost: the prefab is placed where the ground is under the cursor now
    /// (`prefab.spawn`), unless it cannot stand there, which is told. A plain click ends the
    /// placing; with Shift the ghost stays for the next one.
    pub(crate) fn place_click(&mut self, ctx: &mut Ctx<'_>, click: bool) {
        if !click {
            return;
        }
        let Some(Placing::Ghost(ghost)) = &self.placing else {
            return;
        };
        let Some(prefab) = self.prefabs.get(ghost.prefab) else {
            return;
        };
        let Some(at) = self.ground_under_cursor(ctx) else {
            return;
        };
        let (id, yaw_deg) = (prefab.id.clone(), ghost.yaw_deg);
        if let Some(blocked) = self.ghost_standing(ctx, &id, at, yaw_deg) {
            self.tell(format!(
                "Game master: `{id}` cannot be placed at ({:.0}, {:.0}): {}.",
                at.x,
                at.z,
                blocked.said()
            ));
            return;
        }
        let params = crate::spawn::spawn_params(&id, at, yaw_deg);
        match ctx.session.run("prefab.spawn", &params) {
            Ok(answer) => {
                if let Some(placed) = placed_id(&answer) {
                    self.arrange.record(Edit::Placed { ids: vec![placed] });
                }
                self.tell(format!(
                    "Game master: prefab.spawn, `{id}` at ({:.0}, {:.0}).",
                    at.x, at.z
                ));
            }
            Err(e) => self.tell(format!("Error: {e}")),
        }
        if !self.shift() {
            self.placing = None;
        } else {
            // What was just placed stands in the footprint now, though the cursor did not
            // move: the ghost is measured again where the click was.
            let blocked = self.ghost_standing(ctx, &id, at, yaw_deg);
            if let Some(Placing::Ghost(ghost)) = &mut self.placing {
                ghost.blocked = blocked;
            }
        }
    }

    /// The left button went down on the world: when it is on a selected entity, a drag of the
    /// selection begins (a release without moving is a click as ever).
    pub(crate) fn arrange_begin(&mut self, ctx: &Ctx<'_>) {
        self.arrange.moving = None;
        if self.placing.is_some() || self.patrol.is_some() {
            return;
        }
        let world = ctx.session.current_world();
        let Some(picked) = self.pick_under(ctx) else {
            return;
        };
        let roots = self.arranged(world);
        if !roots.contains(&pick::root_of(world, picked.id)) {
            return;
        }
        let Some(anchor) = self.ground_under_cursor(ctx) else {
            return;
        };
        let mut plants = BTreeMap::new();
        let starts = roots
            .iter()
            .filter_map(|&id| world.entity(id))
            .map(|e| {
                let reach = pick::volume(world, e, &mut plants).map_or(0.5, |v| v.radius());
                (Pose::of(e), reach)
            })
            .collect();
        self.arrange.moving = Some(Moving {
            anchor,
            delta: DVec3::ZERO,
            starts,
        });
    }

    /// The cursor moved: the drag follows the ground under it.
    pub(crate) fn arrange_drag(&mut self, ctx: &Ctx<'_>) {
        if self.arrange.moving.is_none() {
            return;
        }
        let under = self.ground_under_cursor(ctx);
        if let (Some(moving), Some(under)) = (&mut self.arrange.moving, under) {
            let delta = under - moving.anchor;
            if delta.is_finite() {
                moving.delta = DVec3::new(delta.x, 0.0, delta.z);
            }
        }
    }

    /// The left button went up, `from` where it went down: a drag of the selection moves it
    /// (`entity.set` with `at`, each on the ground where it lands), as one edit to take back.
    /// Whether it was such a drag: a release without moving is a click, and not ours.
    pub(crate) fn arrange_end(&mut self, ctx: &mut Ctx<'_>, from: [f64; 2]) -> bool {
        let Some(moving) = self.arrange.moving.take() else {
            return false;
        };
        let dragged = self
            .pointer
            .is_some_and(|to| apart(from, to) > CLICK_SLOP_PX);
        if !dragged || moving.delta.length() < MOVE_MIN_M {
            return false;
        }
        let (mut was, mut now) = (Vec::new(), Vec::new());
        for (pose, _) in &moving.starts {
            let [x, _, z] = pose.position;
            let to = [
                crate::orders::round_cm(x + moving.delta.x),
                crate::orders::round_cm(z + moving.delta.z),
            ];
            match ctx
                .session
                .run("entity.set", &json!({ "id": pose.id.0, "at": to }))
            {
                Ok(_) => {
                    if let Some(entity) = ctx.session.current_world().entity(pose.id) {
                        was.push(*pose);
                        now.push(Pose::of(entity));
                    }
                }
                Err(e) => self.tell(format!("Error: {e}")),
            }
        }
        if !now.is_empty() {
            self.tell(format!(
                "Game master: entity.set, moved {} by ({:.1}, {:.1}) m.",
                now.len(),
                moving.delta.x,
                moving.delta.z
            ));
            self.arrange.record(Edit::Posed { from: was, to: now });
        }
        true
    }

    /// The turn key without a ghost: the selected entities turn by `step_deg`, each about its
    /// own place (`entity.set`), as one edit to take back.
    pub(crate) fn turn_selection(&mut self, ctx: &mut Ctx<'_>, step_deg: f64) {
        let ids = self.arranged(ctx.session.current_world());
        if ids.is_empty() {
            self.tell("Game master: select something to turn, or choose a prefab to place.");
            return;
        }
        let (mut was, mut now) = (Vec::new(), Vec::new());
        for id in ids {
            let Some(pose) = ctx.session.current_world().entity(id).map(Pose::of) else {
                continue;
            };
            let yaw = crate::orders::round_cm(wrap_deg(pose.yaw_deg + step_deg));
            match ctx
                .session
                .run("entity.set", &json!({ "id": id.0, "rotation_y_deg": yaw }))
            {
                Ok(_) => {
                    if let Some(entity) = ctx.session.current_world().entity(id) {
                        was.push(pose);
                        now.push(Pose::of(entity));
                    }
                }
                Err(e) => self.tell(format!("Error: {e}")),
            }
        }
        if !now.is_empty() {
            self.tell(format!(
                "Game master: entity.set, turned {} by {step_deg:.0} degrees.",
                now.len()
            ));
            self.arrange.record(Edit::Posed { from: was, to: now });
        }
    }

    /// The duplicate key: each selected entity is placed again beside itself, on the ground
    /// (`prefab.spawn` for an instance of a prefab, `entity.add` for any other); the copies
    /// become the selection, so a drag moves them on.
    pub(crate) fn duplicate(&mut self, ctx: &mut Ctx<'_>) {
        let ids = self.arranged(ctx.session.current_world());
        if ids.is_empty() {
            self.tell("Game master: select something to duplicate.");
            return;
        }
        let mut plants = BTreeMap::new();
        let commands: Vec<(String, Value)> = {
            let world = ctx.session.current_world();
            ids.iter()
                .filter_map(|&id| world.entity(id))
                .filter_map(|e| {
                    let reach = pick::volume(world, e, &mut plants).map_or(0.5, |v| v.radius());
                    let [x, _, z] = e.position;
                    let aside = reach * 2.0 + DUPLICATE_GAP_M;
                    recreate(
                        e,
                        Some([
                            crate::orders::round_cm(x + aside),
                            crate::orders::round_cm(z),
                        ]),
                    )
                })
                .collect()
        };
        let placed: Vec<EntityId> = self
            .run_placing(ctx, &commands)
            .into_iter()
            .flatten()
            .collect();
        if placed.is_empty() {
            return;
        }
        self.tell(format!("Game master: duplicated {}.", placed.len()));
        self.selection.set(placed.iter().copied());
        self.arrange.record(Edit::Placed { ids: placed });
        self.read_panel(ctx);
    }

    /// Runs placing commands; the id of what each placed, `None` for one that failed (told).
    fn run_placing(
        &mut self,
        ctx: &mut Ctx<'_>,
        commands: &[(String, Value)],
    ) -> Vec<Option<EntityId>> {
        let mut placed = Vec::new();
        for (command, params) in commands {
            match ctx.session.run(command, params) {
                Ok(answer) => placed.push(placed_id(&answer)),
                Err(e) => {
                    self.tell(format!("Error: {e}"));
                    placed.push(None);
                }
            }
        }
        placed
    }

    /// The entities of `ids` that still stand, each with the command that places it again
    /// as it is now.
    fn again_of(world: &World, ids: &[EntityId]) -> (Vec<EntityId>, Vec<(String, Value)>) {
        ids.iter()
            .filter_map(|&id| world.entity(id))
            .filter_map(|e| recreate(e, None).map(|again| (e.id, again)))
            .unzip()
    }

    /// What places the selection again as it is, for the edit a removal records. Call before
    /// removing it.
    pub(crate) fn removal_of_selection(
        &self,
        world: &World,
    ) -> (Vec<EntityId>, Vec<(String, Value)>) {
        Self::again_of(world, &self.arranged(world))
    }

    /// The selection was removed: the edit is kept to take back.
    pub(crate) fn removed(&mut self, (ids, again): (Vec<EntityId>, Vec<(String, Value)>)) {
        if !again.is_empty() {
            self.arrange.record(Edit::Removed { ids, again });
        }
    }

    /// Does the reverse of `edit` with commands; the edit that reverses that again, or `None`
    /// when nothing of it could be done (told).
    fn reverse(&mut self, ctx: &mut Ctx<'_>, edit: Edit) -> Option<Edit> {
        match edit {
            Edit::Placed { ids } => {
                let (ids, again) = Self::again_of(ctx.session.current_world(), &ids);
                if ids.is_empty() {
                    self.tell("Game master: what was placed is gone already.");
                    return None;
                }
                let there: Vec<u64> = ids.iter().map(|id| id.0).collect();
                match ctx
                    .session
                    .run("entity.remove_many", &json!({ "ids": there }))
                {
                    Ok(_) => {
                        self.selection.retain_existing(ctx.session.current_world());
                        Some(Edit::Removed { ids, again })
                    }
                    Err(e) => {
                        self.tell(format!("Error: {e}"));
                        None
                    }
                }
            }
            Edit::Removed { ids, again } => {
                let placed = self.run_placing(ctx, &again);
                let mut new = Vec::new();
                for (old, now) in ids.iter().zip(placed) {
                    if let Some(now) = now {
                        self.arrange.follow(*old, now);
                        new.push(now);
                    }
                }
                (!new.is_empty()).then_some(Edit::Placed { ids: new })
            }
            Edit::Posed { from, to } => {
                let mut done = false;
                for pose in &from {
                    match ctx.session.run("entity.set", &pose.set()) {
                        Ok(_) => done = true,
                        Err(e) => self.tell(format!("Error: {e}")),
                    }
                }
                done.then_some(Edit::Posed { from: to, to: from })
            }
        }
    }

    /// The undo key (`redo` false) or the redo key: while a simulation runs, the mode's own
    /// last edit is reversed with commands, and once none is left the engine's history is
    /// asked by id as while nothing plays (it refuses while a simulation runs: a running world
    /// has no history); while none runs, it is the document's own history, the engine's
    /// commands `edit.undo` and `edit.redo`, sent by id as every other key's are (2026-12-11;
    /// before, the session's own methods, since the engine had no command of that name). A
    /// refusal is the engine's sentence, which names the command.
    pub(crate) fn take_back(&mut self, ctx: &mut Ctx<'_>, redo: bool) {
        let command = if redo { "edit.redo" } else { "edit.undo" };
        if !ctx.session.is_playing() {
            self.history(ctx, command);
            return;
        }
        let word = if redo { "redo" } else { "undo" };
        let edit = if redo {
            self.arrange.redo.pop()
        } else {
            self.arrange.undo.pop()
        };
        let Some(edit) = edit else {
            // Nothing of the mode's own while the world plays: the history is still asked by
            // id, and the engine's refusal is told.
            self.history(ctx, command);
            return;
        };
        let what = match &edit {
            Edit::Placed { ids, .. } => format!("{} placed", ids.len()),
            Edit::Removed { ids, .. } => format!("{} removed", ids.len()),
            Edit::Posed { from, .. } => format!("{} moved or turned", from.len()),
        };
        if let Some(reversed) = self.reverse(ctx, edit) {
            if redo {
                self.arrange.undo.push(reversed);
            } else {
                self.arrange.redo.push(reversed);
            }
            self.tell(format!("Game master: {word}, {what}."));
        }
        self.read_panel(ctx);
    }

    /// The document's history, one step back (`edit.undo`) or forward (`edit.redo`), sent by
    /// id: the journal line is the command's own, and a refusal is the engine's sentence
    /// (told as every error is). What was taken back may leave the selection: it keeps what
    /// still stands.
    fn history(&mut self, ctx: &mut Ctx<'_>, command: &str) {
        match ctx.session.run(command, &Value::Null) {
            Ok(_) => {
                self.tell(format!("Game master: {command}."));
                self.screen.journal = Some(crate::screen::JournalLine {
                    tick: 0,
                    command: command.into(),
                    text: crate::journal_sentence(command, &Value::Null, &ctx.session.texts()),
                    warning: false,
                    at_s: self.clock_s,
                });
            }
            Err(e) => self.tell(format!("Error: {e}")),
        }
        self.selection.retain_existing(ctx.session.current_world());
    }

    /// The rings of a drag under way: each moved entity's footprint where it would land.
    pub(crate) fn arrange_markers(&self, out: &mut Vec<Tracer>) {
        let Some(moving) = &self.arrange.moving else {
            return;
        };
        if moving.delta.length() < MOVE_MIN_M {
            return;
        }
        for (pose, reach) in &moving.starts {
            let at = DVec3::from_array(pose.position) + moving.delta;
            footprint(at, *reach + 0.25, pose.yaw_deg, false, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Command, Event, State, pixel};
    use gamecraft_engine::Session;
    use gamecraft_engine::controls::Input;
    use gamecraft_render::Camera;
    use gamecraft_render::panel::PanelRowKind;
    use gamecraft_world::{
        Character, Component, EntityDraft, Prefab as WorldPrefab, Shape, Terrain, TerrainSource,
    };

    const SIZE: [f64; 2] = [960.0, 540.0];

    fn view() -> Camera {
        Camera {
            position: [2.5, 5.0, 10.0],
            target: [2.5, 0.0, 0.0],
            fov_y_deg: 60.0,
        }
    }

    /// Two characters on flat ground, a crate and a soldier to place; the game runs and the
    /// free camera is up.
    fn directing() -> (Gm, Session) {
        let mut world = World::new("Place", 3);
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
        world.prefabs.push(WorldPrefab {
            id: "crate".into(),
            name: "Crate".into(),
            components: vec![Component::Shape(Shape::default())],
            children: Vec::new(),
        });
        world.prefabs.push(WorldPrefab {
            id: "soldier".into(),
            name: "Soldier".into(),
            components: vec![Component::Character(Character::default())],
            children: Vec::new(),
        });
        let mut session = Session::new(world);
        session.run("sim.start", &json!({})).unwrap();
        let mut gm = Gm::new(true);
        send(&mut gm, &mut session, Event::Command(Command::Toggle));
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

    fn cursor(gm: &mut Gm, session: &mut Session, [x, y]: [f64; 2]) {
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
        // The frame drawn next asks whether the ghost can stand there.
        send(
            gm,
            session,
            Event::Frame(crate::Flight {
                dt_s: 0.0,
                forward: 0.0,
                right: 0.0,
                up: 0.0,
                fast: false,
            }),
        );
    }

    fn over(gm: &Gm, point: DVec3) -> [f64; 2] {
        pixel(&gm.camera().unwrap(), point, SIZE).unwrap()
    }

    fn button(gm: &mut Gm, session: &mut Session, input: Input, pressed: bool) {
        send(gm, session, Event::Button(input, pressed));
    }

    fn click(gm: &mut Gm, session: &mut Session, at: [f64; 2]) {
        cursor(gm, session, at);
        button(gm, session, Input::MouseLeft, true);
        button(gm, session, Input::MouseLeft, false);
    }

    fn key(gm: &mut Gm, session: &mut Session, command: Command) {
        send(gm, session, Event::Command(command));
    }

    fn commands(session: &Session) -> Vec<(String, Value)> {
        session
            .journal()
            .unwrap()
            .entries
            .iter()
            .map(|e| (e.command.clone(), e.params.clone()))
            .filter(|(c, _)| c != "gm.overview" && c != "prefab.list" && c != "sim.start")
            .collect()
    }

    fn crates(session: &Session) -> Vec<EntityId> {
        session.current_world().prefab_instances("crate")
    }

    fn pose(session: &Session, id: EntityId) -> ([f64; 3], f64) {
        let e = session.current_world().entity(id).unwrap();
        (e.position, e.rotation_y_deg)
    }

    #[test]
    fn a_row_of_the_catalog_is_clicked_and_the_prefab_placed_where_it_can_stand() {
        let (mut gm, mut session) = directing();
        assert!(
            gm.catalog_panel(SIZE, None, &session.texts()).is_none(),
            "no catalog until it is asked"
        );
        key(&mut gm, &mut session, Command::Place);
        let panel = gm
            .catalog_panel(SIZE, None, &session.texts())
            .expect("the catalog is open");
        let ids: Vec<&str> = panel.panels[0].rows.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "search",
                "kind:Characters",
                "prefab:soldier",
                "kind:Objects",
                "prefab:crate",
                "count"
            ]
        );
        // A click on the crate's row: its ghost, and the catalog stays beside it.
        let row = panel.row("prefab:crate").unwrap().area.centre();
        click(
            &mut gm,
            &mut session,
            [f64::from(row[0]), f64::from(row[1])],
        );
        assert!(!gm.is_typing());
        assert!(gm.hud().title.contains("placing crate"), "{:?}", gm.hud());
        assert!(gm.catalog_panel(SIZE, None, &session.texts()).is_some());
        assert!(commands(&session).is_empty(), "choosing places nothing");
        // Over the panel there is no ghost; over free ground a green one.
        assert!(gm.markers(session.current_world()).is_empty());
        let free = DVec3::new(8.0, 0.0, -4.0);
        let at = over(&gm, free);
        cursor(&mut gm, &mut session, at);
        assert_eq!(gm.ghost_blocked(), None);
        let lines = gm.markers(session.current_world());
        assert_eq!(
            lines.len(),
            3 + 3 + 5 * 3,
            "its rectangle, its front edge in three lines, its arrow"
        );
        assert!(
            lines
                .iter()
                .all(|t| t.look.glow_rgb[1] > t.look.glow_rgb[0])
        );
        // The cursor card beside the pointer: what, how tall, how far turned; no refusal.
        let frame = gm
            .panels(session.current_world(), SIZE, Some(at), &session.texts())
            .expect("the camera is up");
        let card = frame.row("cursor").expect("the cursor card");
        assert_eq!(card.text, "Crate");
        assert!(card.detail.contains(" m · "), "{}", card.detail);
        assert!(card.detail.ends_with('°'), "{}", card.detail);
        assert!(frame.row("cursor:why").is_none());
        let [cx, cy] = card.area.centre();
        assert!((f64::from(cx) - at[0]).abs() < 300.0 && (f64::from(cy) - at[1]).abs() < 120.0);
        // The wheel turns it 15 degrees a notch; Shift and a click places and keeps the ghost.
        send(&mut gm, &mut session, Event::Wheel(true));
        send(&mut gm, &mut session, Event::Wheel(true));
        button(&mut gm, &mut session, Input::ShiftLeft, true);
        click(&mut gm, &mut session, at);
        // The crate just placed stands in the footprint the ghost rests on: red at once,
        // though the cursor did not move (a click there is refused now).
        assert!(
            matches!(gm.ghost_blocked(), Some(Blocked::Occupied { .. })),
            "what was just placed blocks the ghost that stays: {:?}",
            gm.ghost_blocked()
        );
        let second = over(&gm, DVec3::new(8.0, 0.0, 0.0));
        click(&mut gm, &mut session, second);
        assert_eq!(crates(&session).len(), 2);
        assert!(gm.hud().title.contains("placing crate"));
        // On the first crate it cannot stand: a red ghost with a cross, the click is refused
        // with a sentence, and nothing is placed.
        cursor(&mut gm, &mut session, at);
        assert!(matches!(gm.ghost_blocked(), Some(Blocked::Occupied { .. })));
        let red = TracerLook::of_color(BLOCKED_RGB);
        let lines = gm.markers(session.current_world());
        let (blocker, ghost): (Vec<&Tracer>, Vec<&Tracer>) =
            lines.iter().partition(|t| t.look == blocker_look());
        assert_eq!(
            ghost.len(),
            3 + 3 + 5 * 3 + 2,
            "the red ghost with its cross"
        );
        assert_eq!(blocker.len(), 16, "the footprint of what stands in the way");
        assert!(ghost.iter().any(|t| t.look == red));
        // From the moment the ghost is red, before any click, the cursor card says why,
        // in the warning role, beside the pointer; the rest of the screen keeps the middle
        // of the picture clear.
        let frame = gm
            .panels(session.current_world(), SIZE, Some(at), &session.texts())
            .expect("the camera is up");
        let why = frame.row("cursor:why").expect("the refusal");
        assert_eq!(why.kind, PanelRowKind::Warning);
        assert!(
            why.text.starts_with("Cannot stand here: ") && why.text.contains("stands in the way"),
            "{}",
            why.text
        );
        let [cx, cy] = why.area.centre();
        assert!(
            (f64::from(cx) - at[0]).abs() < 300.0 && (f64::from(cy) - at[1]).abs() < 120.0,
            "the reason is beside the cursor {at:?}: {:?}",
            why.area
        );
        let clear = crate::keep_clear(SIZE);
        for panel in frame
            .panels
            .iter()
            .filter(|p| !p.rows.is_empty() && p.rows[0].id != "cursor")
        {
            assert!(
                !(f64::from(panel.area.x) < f64::from(clear.x + clear.w)
                    && f64::from(clear.x) < f64::from(panel.area.x + panel.area.w)
                    && f64::from(panel.area.y) < f64::from(clear.y + clear.h)
                    && f64::from(clear.y) < f64::from(panel.area.y + panel.area.h)),
                "a panel enters KEEP_CLEAR: {:?}",
                panel.area
            );
        }
        // In Flemish Dutch the same, in so many words.
        session
            .run(
                "ui.setting",
                &json!({"lang": "nl-BE", "ui_scale": 1.0, "palette": "default", "reduce_motion": false}),
            )
            .unwrap();
        let frame = gm
            .panels(session.current_world(), SIZE, Some(at), &session.texts())
            .expect("the camera is up");
        let said = frame.row("cursor:why").expect("the refusal").text.clone();
        assert!(
            said.starts_with("Kan hier niet staan: ") && said.contains("staat in de weg"),
            "{said}"
        );
        session
            .run(
                "ui.setting",
                &json!({"lang": "en", "ui_scale": 1.0, "palette": "default", "reduce_motion": false}),
            )
            .unwrap();
        let _ = gm.take_told();
        click(&mut gm, &mut session, at);
        assert_eq!(crates(&session).len(), 2);
        let told = gm.take_told().join("\n");
        assert!(
            told.contains("cannot be placed") && told.contains("stands in the way"),
            "{told}"
        );
        // And on a character.
        let scout = over(&gm, DVec3::ZERO);
        cursor(&mut gm, &mut session, scout);
        assert!(
            matches!(gm.ghost_blocked(), Some(Blocked::Occupied { name, .. }) if name == "Scout")
        );
        // A plain click places the last one and ends the placing.
        button(&mut gm, &mut session, Input::ShiftLeft, false);
        let third = over(&gm, DVec3::new(8.0, 0.0, 4.0));
        click(&mut gm, &mut session, third);
        assert_eq!(crates(&session).len(), 3);
        assert!(gm.catalog_panel(SIZE, None, &session.texts()).is_none());
        assert!(!gm.hud().title.contains("placing"));
        // The journal holds the three commands an agent would have sent.
        let journal = commands(&session);
        assert_eq!(journal.len(), 3, "{journal:?}");
        for ((command, params), z) in journal.iter().zip([-4.0, 0.0, 4.0]) {
            assert_eq!(command, "prefab.spawn");
            assert_eq!(params["prefab"], "crate");
            assert_eq!(params["rotation_y_deg"], 30.0);
            let (x, pz) = (
                params["at"][0].as_f64().unwrap(),
                params["at"][1].as_f64().unwrap(),
            );
            assert!((x - 8.0).abs() < 0.02 && (pz - z).abs() < 0.02, "{params}");
        }
    }

    /// A frame of the mode.
    fn tick(gm: &mut Gm, session: &mut Session, dt_s: f64) {
        send(
            gm,
            session,
            Event::Frame(crate::Flight {
                dt_s,
                forward: 0.0,
                right: 0.0,
                up: 0.0,
                fast: false,
            }),
        );
    }

    /// The panels of the screen at the pointer that follow it: the ghost's card (`cursor`) and
    /// what rests under the pointer (`card:*`).
    fn cursor_cards(
        frame: &gamecraft_render::panel::PanelFrame,
    ) -> Vec<&gamecraft_render::panel::Panel> {
        frame
            .panels
            .iter()
            .filter(|p| {
                p.rows
                    .iter()
                    .any(|r| r.id == "cursor" || r.id.starts_with("card:"))
            })
            .collect()
    }

    #[test]
    fn the_cursor_card_is_one_card_and_the_ghost_s_while_a_prefab_is_placed() {
        // The pointer over a character's badge while the ghost follows it: the card is the
        // ghost's alone, never the badge's beside it; the badge's card comes back with the
        // ghost gone.
        let (mut gm, mut session) = directing();
        key(&mut gm, &mut session, Command::Place);
        let row = gm
            .catalog_panel(SIZE, None, &session.texts())
            .expect("the catalog is open")
            .row("prefab:crate")
            .unwrap()
            .area
            .centre();
        click(
            &mut gm,
            &mut session,
            [f64::from(row[0]), f64::from(row[1])],
        );
        assert!(gm.hud().title.contains("placing crate"));
        // The badges are laid out once the picture's size arrived and a frame went by.
        let free = over(&gm, DVec3::new(8.0, 0.0, -4.0));
        cursor(&mut gm, &mut session, free);
        tick(&mut gm, &mut session, 0.05);
        let texts = session.texts();
        let overlay = gm.overlay(session.current_world(), SIZE, 1.0, &texts);
        let scout = session.current_world().find("Scout").unwrap();
        let badge = overlay
            .badges
            .iter()
            .find(|b| b.subject == gamecraft_render::overlay::Subject::Character(scout.0))
            .expect("Scout's badge")
            .area
            .centre();
        let at = [f64::from(badge[0]), f64::from(badge[1])];
        cursor(&mut gm, &mut session, at);
        tick(&mut gm, &mut session, 0.05);
        assert_eq!(
            gm.hovered(),
            Some(&gamecraft_render::overlay::Subject::Character(scout.0)),
            "the pointer is over Scout's badge"
        );
        let frame = gm
            .panels(session.current_world(), SIZE, Some(at), &session.texts())
            .expect("the camera is up");
        let cards = cursor_cards(&frame);
        assert_eq!(cards.len(), 1, "one card at the pointer: {cards:?}");
        assert!(frame.row("cursor").is_some(), "the ghost's card");
        assert!(
            frame.row("card:side").is_none(),
            "not the badge's beside it"
        );
        assert!(frame.row("card:refused").is_none());
        // Esc: the ghost is gone, and over the badge the card is the badge's.
        gm.cancel(session.current_world());
        assert!(gm.markers(session.current_world()).is_empty());
        cursor(&mut gm, &mut session, at);
        tick(&mut gm, &mut session, 0.05);
        let frame = gm
            .panels(session.current_world(), SIZE, Some(at), &session.texts())
            .expect("the camera is up");
        let cards = cursor_cards(&frame);
        assert_eq!(cards.len(), 1, "one card at the pointer: {cards:?}");
        assert_eq!(cards[0].title, "Scout");
        assert!(frame.row("card:side").is_some());
        assert!(frame.row("cursor").is_none(), "no ghost, no ghost's card");
    }

    #[test]
    fn the_selection_is_dragged_turned_duplicated_removed_and_all_of_it_taken_back() {
        let (mut gm, mut session) = directing();
        let placed = session
            .run(
                "prefab.spawn",
                &json!({"prefab": "crate", "at": [8.0, 0.0]}),
            )
            .unwrap();
        let first = EntityId(placed["id"].as_u64().unwrap());
        let before = commands(&session).len();
        // A click selects it; a drag that begins on it moves it over the ground.
        let on = over(&gm, DVec3::new(8.0, 0.5, 0.0));
        click(&mut gm, &mut session, on);
        assert_eq!(gm.selection().as_slice(), [first]);
        assert_eq!(commands(&session).len(), before, "a click moves nothing");
        // A moment later (a second press at once would be a double-click, which travels).
        send(
            &mut gm,
            &mut session,
            Event::Frame(crate::Flight {
                dt_s: 1.0,
                forward: 0.0,
                right: 0.0,
                up: 0.0,
                fast: false,
            }),
        );
        cursor(&mut gm, &mut session, on);
        button(&mut gm, &mut session, Input::MouseLeft, true);
        assert!(gm.arrange().is_moving());
        let grabbed = crate::ground(
            &crate::ray(&gm.camera().unwrap(), on, SIZE).unwrap(),
            session.current_heights(),
            1000.0,
        )
        .unwrap();
        let to = over(&gm, grabbed + DVec3::new(-2.0, 0.0, 3.0));
        cursor(&mut gm, &mut session, to);
        assert!(
            !gm.markers(session.current_world()).is_empty(),
            "the drag shows where it lands"
        );
        button(&mut gm, &mut session, Input::MouseLeft, false);
        let (moved, _) = pose(&session, first);
        assert!(
            (moved[0] - 6.0).abs() < 0.03 && (moved[2] - 3.0).abs() < 0.03 && moved[1] == 0.0,
            "{moved:?}"
        );
        assert_eq!(gm.selection().as_slice(), [first], "it stays selected");
        // R turns it a quarter, Shift and R fifteen degrees.
        key(&mut gm, &mut session, Command::Rotate);
        button(&mut gm, &mut session, Input::ShiftLeft, true);
        key(&mut gm, &mut session, Command::Rotate);
        button(&mut gm, &mut session, Input::ShiftLeft, false);
        assert_eq!(pose(&session, first).1, 105.0);
        // Ctrl and D places it again beside itself; the copy is selected.
        key(&mut gm, &mut session, Command::Duplicate);
        let both = crates(&session);
        assert_eq!(both.len(), 2);
        let copy = *both.iter().find(|id| **id != first).unwrap();
        assert_eq!(gm.selection().as_slice(), [copy]);
        let (copied, yaw) = pose(&session, copy);
        assert!(copied[0] > moved[0] + 1.0 && (copied[2] - moved[2]).abs() < 0.03);
        assert_eq!(yaw, 105.0);
        // Delete removes the copy.
        key(&mut gm, &mut session, Command::Delete);
        assert_eq!(crates(&session), [first]);
        let journal: Vec<String> = commands(&session)
            .into_iter()
            .skip(before)
            .map(|(c, _)| c)
            .collect();
        assert_eq!(
            journal,
            [
                "entity.set",
                "entity.set",
                "entity.set",
                "prefab.spawn",
                "entity.remove_many"
            ]
        );
        assert_eq!(gm.arrange().depth(), (5, 0));
        // Z takes each back, the last first: the copy returns (under a new id), goes again,
        // the crate turns back twice and stands where it stood.
        key(&mut gm, &mut session, Command::Undo);
        assert_eq!(crates(&session).len(), 2);
        key(&mut gm, &mut session, Command::Undo);
        assert_eq!(crates(&session), [first]);
        key(&mut gm, &mut session, Command::Undo);
        assert_eq!(pose(&session, first).1, 90.0);
        key(&mut gm, &mut session, Command::Undo);
        assert_eq!(pose(&session, first), (moved, 0.0));
        key(&mut gm, &mut session, Command::Undo);
        assert_eq!(pose(&session, first), ([8.0, 0.0, 0.0], 0.0));
        assert_eq!(gm.arrange().depth(), (0, 5));
        let _ = gm.take_told();
        // Nothing of the mode's own is left while the world plays: Z still asks the engine's
        // history by id, as it does while nothing plays, and the engine refuses while a
        // simulation runs (its sentence names the command); nothing changes.
        let stood = (
            crates(&session),
            pose(&session, first),
            gm.arrange().depth(),
            commands(&session).len(),
        );
        key(&mut gm, &mut session, Command::Undo);
        let told = gm.take_told().join("\n");
        assert!(
            told.contains("Error: edit.undo:"),
            "sent by id and refused: {told}"
        );
        assert_eq!(
            (
                crates(&session),
                pose(&session, first),
                gm.arrange().depth(),
                commands(&session).len(),
            ),
            stood,
            "nothing changed"
        );
        // Y does the move again; a new edit forgets what could be done again.
        key(&mut gm, &mut session, Command::Redo);
        assert_eq!(pose(&session, first), (moved, 0.0));
        assert_eq!(gm.arrange().depth(), (1, 4));
        // Removing the copy left nothing selected, and taking an edit back selects nothing:
        // the game master clicks the crate where it stands again, a moment later and elsewhere
        // (a second press at once at the same spot would be a double-click, which travels).
        send(
            &mut gm,
            &mut session,
            Event::Frame(crate::Flight {
                dt_s: 1.0,
                forward: 0.0,
                right: 0.0,
                up: 0.0,
                fast: false,
            }),
        );
        let back = over(&gm, DVec3::new(moved[0], 0.5, moved[2]));
        click(&mut gm, &mut session, back);
        assert_eq!(gm.selection().as_slice(), [first]);
        key(&mut gm, &mut session, Command::Rotate);
        assert_eq!(gm.arrange().depth(), (2, 0));
        // Every step was a command: the journal replays what the mouse did.
        assert!(commands(&session).iter().skip(before).all(|(c, _)| {
            ["entity.set", "prefab.spawn", "entity.remove_many"].contains(&c.as_str())
        }));
    }

    #[test]
    fn steep_ground_and_what_stands_there_block_a_footprint() {
        let (_, mut session) = directing();
        let free = DVec3::new(10.0, 0.0, 10.0);
        assert_eq!(blocked_at(&session, "crate", free, 0.0), None);
        let world = session.current_world();
        let scout = world.entities().find(|e| e.name == "Scout").unwrap().id;
        assert_eq!(
            blocked_at(&session, "crate", DVec3::new(0.2, 0.0, 0.0), 0.0),
            Some(Blocked::Occupied {
                by: scout,
                name: "Scout".into()
            })
        );
        session
            .run(
                "terrain.sculpt",
                &json!({"op": "raise", "center": [10, 14], "radius_m": 5, "strength_m": 8}),
            )
            .unwrap();
        assert!(matches!(
            blocked_at(&session, "crate", DVec3::new(10.0, 0.0, 10.8), 0.0),
            Some(Blocked::Steep { slope_deg }) if slope_deg > 35.0
        ));
        assert_eq!(
            blocked_at(&session, "crate", DVec3::new(900.0, 0.0, 0.0), 0.0),
            Some(Blocked::Outside)
        );
        // Hostile numbers panic nowhere.
        for (at, yaw) in [
            (DVec3::new(f64::NAN, 0.0, 0.0), 0.0),
            (DVec3::new(0.0, 0.0, f64::INFINITY), f64::NAN),
            (free, f64::INFINITY),
        ] {
            let _ = blocked_at(&session, "crate", at, yaw);
        }
        let mut out = Vec::new();
        footprint(DVec3::NAN, 1.0, 0.0, true, &mut out);
        footprint(free, f64::NAN, 0.0, true, &mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn a_ghost_turned_where_it_stands_is_asked_again_in_the_next_frame() {
        let (mut gm, mut session) = directing();
        let post = json!({"id": "beam", "name": "Beam", "components": [
            {"type": "shape", "kind": "box", "size": [6.0, 1.0, 0.5]}]});
        session.run("prefab.add", &post).unwrap();
        put(
            &mut session,
            "Wall",
            [8.0, 0.0, -6.0],
            [8.0, 2.0, 0.5],
            true,
        );
        key(&mut gm, &mut session, Command::Place);
        let panel = gm.catalog_panel(SIZE, None, &session.texts()).unwrap();
        let row = panel.row("prefab:beam").unwrap().area.centre();
        click(
            &mut gm,
            &mut session,
            [f64::from(row[0]), f64::from(row[1])],
        );
        let at = over(&gm, DVec3::new(8.0, 0.0, -4.0));
        cursor(&mut gm, &mut session, at);
        assert_eq!(gm.ghost_blocked(), None);
        for _ in 0..6 {
            send(&mut gm, &mut session, Event::Wheel(true));
        }
        cursor(&mut gm, &mut session, at);
        assert!(
            matches!(gm.ghost_blocked(), Some(Blocked::Occupied { name, .. }) if name == "Wall"),
            "{:?}",
            gm.ghost_blocked()
        );
    }

    /// Why the ghost of `prefab` would be refused at `at`, turned `yaw_deg`.
    fn verdict(session: &Session, prefab: &str, at: [f64; 2], yaw_deg: f64) -> Option<Blocked> {
        blocked_at(session, prefab, DVec3::new(at[0], 0.0, at[1]), yaw_deg)
    }

    /// A shape of `size` standing at `at`, that collides when `solid`.
    fn put(session: &mut Session, name: &str, at: [f64; 3], size: [f64; 3], solid: bool) {
        session
            .run(
                "entity.add",
                &json!({"name": name, "position": at,
                        "components": [{"type": "shape", "kind": "box", "size": size, "solid": solid}]}),
            )
            .unwrap();
    }

    #[test]
    fn what_hangs_over_or_lies_flat_claims_no_ground() {
        let (_, mut session) = directing();
        put(
            &mut session,
            "Wire",
            [10.0, 6.0, 10.0],
            [20.0, 0.1, 0.1],
            true,
        );
        put(
            &mut session,
            "Stain",
            [-10.0, 0.0, -10.0],
            [8.0, 0.02, 8.0],
            false,
        );
        let refused: Vec<_> = [
            ("under the wire", [10.0, 10.0]),
            ("beside the wire", [10.0, 10.8]),
            ("on the stain", [-10.0, -10.0]),
        ]
        .into_iter()
        .filter_map(|(what, at)| Some((what, verdict(&session, "crate", at, 0.0)?)))
        .collect();
        assert_eq!(refused, []);
    }

    #[test]
    fn what_a_man_carries_claims_no_ground() {
        let (_, mut session) = directing();
        session
            .run(
                "entity.add",
                &json!({"name": "Porter", "position": [-12.0, 0.0, 12.0], "components": [
                    {"type": "character"},
                    {"type": "container", "slots": [{"name": "back"}]}]}),
            )
            .unwrap();
        // The pack lies where it was picked up as far as its entity says.
        session
            .run(
                "entity.add",
                &json!({"name": "Pack", "position": [-12.0, 0.0, 13.5], "components": [
                    {"type": "item", "mass_kg": 9.0, "volume_l": 40.0},
                    {"type": "shape", "kind": "box", "size": [0.5, 0.6, 0.3]}]}),
            )
            .unwrap();
        session
            .run(
                "inventory.move",
                &json!({"item": "Pack", "to": {"container": "Porter", "slot": "back"}}),
            )
            .unwrap();
        assert_eq!(verdict(&session, "crate", [-12.0, 13.5], 0.0), None);
        assert!(matches!(
            verdict(&session, "crate", [-12.0, 12.0], 0.0),
            Some(Blocked::Occupied { name, .. }) if name == "Porter"
        ));
    }

    #[test]
    fn a_long_fence_fits_along_a_street_and_not_across_it() {
        let (_, mut session) = directing();
        session
            .run(
                "prefab.add",
                &json!({"id": "fence", "name": "Fence",
                        "components": [{"type": "shape", "kind": "box", "size": [10.0, 2.0, 1.0]}]}),
            )
            .unwrap();
        for (name, z) in [("North", -17.0), ("South", -13.0)] {
            put(&mut session, name, [-15.0, 0.0, z], [20.0, 4.0, 1.0], true);
        }
        assert_eq!(verdict(&session, "fence", [-15.0, -15.0], 0.0), None);
        assert!(matches!(
            verdict(&session, "fence", [-15.0, -15.0], 90.0),
            Some(Blocked::Occupied { .. })
        ));
    }

    /// A prefab as the catalog lists it, with what its ghost is.
    fn ghost_prefab(radius_m: f64, box_half: Option<[f64; 2]>) -> Prefab {
        Prefab {
            id: "thing".into(),
            name: "Thing".into(),
            instances: 0,
            radius_m,
            height_m: 2.0,
            kind: crate::catalog::Kind::Objects,
            tags: Vec::new(),
            content: 0,
            box_half,
        }
    }

    /// Where the lines of a ghost lie: the midpoint of every line.
    fn mids(tracers: &[&Tracer]) -> Vec<DVec3> {
        tracers
            .iter()
            .map(|t| {
                let (from, to) = (DVec3::from(t.from), DVec3::from(t.to));
                (from + to) * 0.5
            })
            .collect()
    }

    /// A point of the ground plane as it lies from `of`.
    fn flat(from: DVec3, of: DVec3) -> f64 {
        DVec3::new(from.x - of.x, 0.0, from.z - of.z).length()
    }

    #[test]
    fn the_ghost_has_a_bold_front_an_arrowhead_and_no_post() {
        let at = DVec3::new(10.0, 2.0, -3.0);
        let free = ghost_prefab(0.5, None);
        let mut out = Vec::new();
        ghost_footprint(&free, at, 0.0, false, &mut out);
        // No post: every line lies on the ground, a little above it.
        assert!(!out.is_empty());
        assert!(out.iter().all(|t| {
            let (from, to) = (DVec3::from(t.from), DVec3::from(t.to));
            (from.y - (at.y + LIFT_M)).abs() < 1e-9 && (to.y - (at.y + LIFT_M)).abs() < 1e-9
        }));
        let bold = TracerLook::of_color(FREE_RGB);
        let (thin, thick): (Vec<&Tracer>, Vec<&Tracer>) = out.iter().partition(|t| t.look != bold);
        assert_eq!(
            thick.len(),
            39,
            "eight segments and the arrowhead, three lines each"
        );
        assert_eq!(
            thin.len(),
            16,
            "the other two thirds of the ring, one line each"
        );
        let thick_mid = mids(&thick);
        let thin_mid = mids(&thin);
        // The bold lines are the front third (within 60° of the heading, -Z) and the
        // arrowhead in front of it; every other segment of the ring is thin.
        assert!(
            thick_mid
                .iter()
                .all(|m| (m - at).z < -0.2 && (m - at).x.abs() < 0.45)
        );
        assert!(thin_mid.iter().all(|m| (m - at).z > -0.26));
        // The arrowhead: a triangle as wide as a sixth of the ring, pointing north out of it.
        let half = 0.5 / 6.0 * 0.5;
        let tip = DVec3::new(at.x, at.y + LIFT_M, at.z - (0.5 + 0.5 / 6.0 * 0.9));
        let left = DVec3::new(at.x - half, at.y + LIFT_M, at.z - 0.5);
        assert!(
            thick
                .iter()
                .any(|t| (DVec3::from(t.to) - tip).length() < 1e-3),
            "a line ends at the tip {tip:?}"
        );
        assert!(
            thick
                .iter()
                .any(|t| (DVec3::from(t.from) - left).length() < 1e-3),
            "a line starts at the base's left corner {left:?}"
        );
        // Turned a quarter: the front faces west (-X).
        out.clear();
        ghost_footprint(&free, at, 90.0, false, &mut out);
        let thick: Vec<&Tracer> = out.iter().filter(|t| t.look == bold).collect();
        assert!(mids(&thick).iter().all(|m| (m - at).x < -0.2));
        // Blocked: red, with a cross over the ring.
        out.clear();
        ghost_footprint(&free, at, 0.0, true, &mut out);
        let red = TracerLook::of_color(BLOCKED_RGB);
        assert!(out.iter().any(|t| t.look == red));
        let cross: Vec<&Tracer> = out
            .iter()
            .filter(|t| {
                let mid = (DVec3::from(t.from) + DVec3::from(t.to)) * 0.5;
                t.look == red && flat(mid, at) < 0.1
            })
            .collect();
        assert_eq!(
            cross.len(),
            2,
            "the two diagonals of the cross, through the centre"
        );
        // A box (a wall 2 m by 1 m): the turned rectangle of its footprint, its front edge
        // bold, an arrowhead before the middle of it, and nothing beyond its arrow.
        let wall = ghost_prefab(1.1, Some([1.0, 0.5]));
        let head = 0.5 / 6.0 * 2.0;
        let reach = 0.5 + head * 0.9 + head * BOLD_GAP;
        out.clear();
        ghost_footprint(&wall, at, 0.0, false, &mut out);
        let strays: Vec<&Tracer> = out
            .iter()
            .filter(|t| {
                let from = DVec3::from(t.from) - at;
                let to = DVec3::from(t.to) - at;
                from.x.abs() > 1.0 + 0.01
                    || to.x.abs() > 1.0 + 0.01
                    || from.z.abs() > reach + 1e-6
                    || to.z.abs() > reach + 1e-6
            })
            .collect();
        assert!(
            strays.is_empty(),
            "lines beyond the rectangle or its arrow: {strays:?} (reach {reach})"
        );
        fn is_corner(out: &[Tracer], p: DVec3) -> bool {
            out.iter().any(|t| {
                (DVec3::from(t.from) - p).length() < 1e-6 || (DVec3::from(t.to) - p).length() < 1e-6
            })
        }
        for x in [-1.0, 1.0] {
            for z in [-0.5, 0.5] {
                let corner = DVec3::new(at.x + x, at.y + LIFT_M, at.z + z);
                assert!(is_corner(&out, corner), "the corner {corner:?}");
            }
        }
        let front: Vec<&Tracer> = out
            .iter()
            .filter(|t| {
                let from = DVec3::from(t.from);
                let to = DVec3::from(t.to);
                (from.z - (at.z - 0.5)).abs() < 0.03
                    && (to.z - (at.z - 0.5)).abs() < 0.03
                    && (from.x - to.x).abs() > 1.9
            })
            .collect();
        assert_eq!(front.len(), 3, "the front edge, three lines");
        assert!(front.iter().all(|t| t.look == bold));
        let tip = DVec3::new(at.x, at.y + LIFT_M, at.z - 0.5 - head * 0.9);
        assert!(
            out.iter()
                .any(|t| (DVec3::from(t.to) - tip).length() < 1e-3),
            "the arrow's tip {tip:?}"
        );
        // Turned 90° the rectangle's long side lies along Z and its front faces west.
        out.clear();
        ghost_footprint(&wall, at, 90.0, false, &mut out);
        assert!(is_corner(
            &out,
            DVec3::new(at.x - 0.5, at.y + LIFT_M, at.z - 1.0)
        ));
        assert!(is_corner(
            &out,
            DVec3::new(at.x + 0.5, at.y + LIFT_M, at.z + 1.0)
        ));
        assert!(out.iter().any(|t| {
            let mid = (DVec3::from(t.from) + DVec3::from(t.to)) * 0.5;
            t.look == bold && (mid.x - (at.x - 0.5)).abs() < 0.03 && (mid.z - at.z).abs() < 1e-6
        }));
        // A box with a hostile measure draws a ring instead; a hostile place draws nothing.
        out.clear();
        ghost_footprint(
            &ghost_prefab(0.5, Some([f64::NAN, 0.5])),
            at,
            0.0,
            false,
            &mut out,
        );
        assert_eq!(out.len(), 16 + 8 * 3 + 5 * 3);
        out.clear();
        ghost_footprint(&wall, DVec3::NAN, 0.0, false, &mut out);
        assert!(out.is_empty());
    }
}
