//! The badges of the game master's screen over the characters in view
//! (`docs/design/game-master-ui.md`, §2 *Units in the world: badges*): what each is over,
//! what it says, where it stands in the picture and which ones are left out. The mode lays
//! them out in pixels and hit-tests the same rectangles (a click on a badge selects what it
//! marks, near and far: at 150 m a soldier is four pixels, its badge the target); the
//! renderer paints them (`gamecraft_render::overlay`). Nothing of it is in a hash.
//!
//! What the world holds is read from the world shown every frame: position, facing, side,
//! health, order, group. What only the simulation knows (the brain's state, being down and
//! its clock, whether an agent took the character over) comes from one `gm.overview` ask a
//! second for all of them, round the camera. A scan a second lists the characters in view,
//! the teams and the groups, and once more at the first frame after the picture's size
//! arrives or changes. Both are counted ([`Gm::overview_asks`]; AGENTS.md rule 18),
//! and what is not drawn is counted too ([`Gm::not_marked`]): the cap of [`MAX_BADGES`] and
//! the badges that find no room are never a silent cut.
//!
//! Badges are placed in a fixed order, so two windows of one state draw the same: the
//! hovered one, the selected in their order, then the rest by distance from the camera and
//! by id. A badge that would overlap one placed before it moves up in a step over that one,
//! with a stem down to the head, at most a few times ([`MAX_STEPS`]); then it is not drawn.
//! The screen's own rectangles ([`Gm::panels`]: the strips and the open panel) are in the
//! way before any badge is: the renderer paints them over the badges, and a press on one is
//! the panel's.

use crate::attributes::GROUP_TAG_PREFIX;
use crate::pick::{self, Volume};
use crate::waypoints::{self, GROUP_VIEW_HEIGHT_M, Group};
use crate::{Ctx, Gm, PANEL_REFRESH_S};
use gamecraft_math::{DVec3, Portable, yaw_forward};
use gamecraft_project::locale::Translate;
use gamecraft_project::palette::Palette;
use gamecraft_render::Theme;
use gamecraft_render::inventory::Area;
use gamecraft_render::overlay::{
    BAR_GAP_PX, Badge, Glyph, Hue, Ink, NAME_LINE_OVER_CAPS, NameLine, Outline, OverlayFrame,
    PixelLine, Subject, WorldLine, grown, name_width_caps, overlaps,
};
use gamecraft_world::{Behaviour, BehaviourMode, Entity, EntityId, World};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Most characters' badges drawn, the most `gm.overview` lists; the rest is counted
/// ([`Gm::not_marked`]).
pub const MAX_BADGES: usize = 200;
/// The camera's height over the ground from which the badges are the far band's, metres: the
/// height from which a group is one mark ([`GROUP_VIEW_HEIGHT_M`]).
pub const BAND_EDGE_M: f64 = GROUP_VIEW_HEIGHT_M;
/// The plate's height near (up to [`BAND_EDGE_M`]) and far, as a share of the picture's
/// height: a constant size on the screen, whatever the character's distance from the camera,
/// so it reads the same over a soldier 20 m away and over one 200 m away.
pub const PLATE_NEAR_SHARE: f64 = 0.026;
pub const PLATE_FAR_SHARE: f64 = 0.02;
/// The health bar's height, as a share of the picture's height.
pub const BAR_SHARE: f64 = 0.006;
/// The name line's capitals over the plate's height.
pub const CAPS_OVER_PLATE: f64 = 0.8;
/// No plate and no text under this, pixels, whatever the picture's height.
pub const MIN_PX: f64 = 9.0;
/// Most badges a character's badge steps over to make room, one a step; after them it is not
/// drawn and is counted. The design says four steps of a plate's height; a step here goes over
/// a whole badge, with its name line, so twice as many reaches as high.
pub const MAX_STEPS: usize = 8;
/// Most badges a group's badge steps over: it is never counted out, and it has to climb over
/// its members' badges.
pub const MAX_GROUP_STEPS: usize = 32;
/// Most characters the scan a second looks at; the rest is counted as not marked.
pub const MAX_SCAN: usize = 4_000;
/// How far the badge stands above the top of the character's volume, metres.
pub const ANCHOR_ABOVE_M: f64 = 0.35;
/// Most selected characters with a name line; beyond it only the hovered one has one.
pub const MAX_NAMED_LINES: usize = 12;
/// How often the characters in view are scanned again and a round of their rows begins,
/// seconds.
pub const SCAN_S: f64 = PANEL_REFRESH_S;
/// Most rows of characters the badges ask for in one frame: the rows of the badges laid out
/// are read a part at a frame, so that no frame carries them all (AGENTS.md rule 18). At
/// sixty frames a second the [`MAX_BADGES`] rows are read again within a quarter of a second.
pub const BADGE_ROWS_A_FRAME: usize = 16;

/// The plate's width over its height.
const PLATE_ASPECT: f32 = 1.7;
/// The plate's bottom over the head, in plate heights.
const GAP: f32 = 0.3;
/// The room two badges keep, pixels.
const ROOM_PX: f32 = 1.0;
/// The room a click has round a badge, pixels.
const CLICK_PX: f32 = 2.0;
/// Segments of the ring round what the pointer rests on.
const RING_SEGMENTS: u32 = 16;
/// How far that ring and a group's box are lifted over the ground, metres.
const LIFT_M: f64 = 0.08;
/// The room a group's box has round its members, metres.
const BOX_PAD_M: f64 = 1.0;
/// The far band shows the health bar only under this share.
const FAR_BAR_SHARE: f32 = 0.5;
/// The thickness of the lines: a spoke and a stem, a hover's outline, a group's box.
const LINE_PX: f32 = 1.0;
const OUTLINE_PX: f32 = 1.5;
/// A character's height when its component's is not a number, metres (as the pick takes it).
const FALLBACK_HEIGHT_M: f64 = 1.8;

/// What the mode keeps for the badges between its frames.
#[derive(Clone, Debug)]
pub(crate) struct Badges {
    /// Whether they are drawn at all: the `gm_badges` key hides them for a clean look.
    shown: bool,
    /// The characters in view at the last scan, in id order.
    in_view: Vec<EntityId>,
    /// The characters the scan did not look at, over [`MAX_SCAN`].
    unscanned: usize,
    /// The camera's height over the ground, as the steering keeps it: the band's edge.
    above_m: f64,
    /// The teams of the world, by name.
    teams: Vec<String>,
    /// The groups of the world, by name.
    groups: Vec<Group>,
    scanned_at_s: Option<f64>,
    /// The characters' rows by id (`gm.characters`), as last read.
    rows: BTreeMap<EntityId, Value>,
    /// The character the window plays: its side is the player's.
    player: Option<EntityId>,
    /// What the pointer rests on.
    hover: Option<Subject>,
    /// The frame as last laid out, for a click and a hover.
    frame: OverlayFrame,
    /// The characters whose rows the round under way has still to ask for, in id order.
    pending: VecDeque<EntityId>,
    /// When that round began: the next begins a second after it, once it is over.
    round_at_s: Option<f64>,
    /// Whether the next round names the characters in view and not those of the last
    /// layout: the picture has another size, so the layout is of another picture.
    round_of_view: bool,
    /// How many asks the badges made.
    asks: u64,
    /// How many rows of characters those asks were answered with, and the most in one frame.
    rows_asked: u64,
    most_rows_a_frame: usize,
}

impl Default for Badges {
    fn default() -> Badges {
        Badges {
            shown: true,
            in_view: Vec::new(),
            unscanned: 0,
            above_m: 0.0,
            teams: Vec::new(),
            groups: Vec::new(),
            scanned_at_s: None,
            rows: BTreeMap::new(),
            player: None,
            hover: None,
            frame: OverlayFrame::default(),
            pending: VecDeque::new(),
            round_at_s: None,
            round_of_view: false,
            asks: 0,
            rows_asked: 0,
            most_rows_a_frame: 0,
        }
    }
}

impl Badges {
    /// A new start of the simulation: the characters, the rows and the pointer's are
    /// forgotten; whether the badges are shown is the player's choice and stays.
    pub(crate) fn restart(&mut self) {
        let shown = self.shown;
        *self = Badges::default();
        self.shown = shown;
    }
}

/// The side of a character: its behaviour's team, else its `team:` tag, as the inspector
/// reads it (`attributes::side_row`); `None` without one.
fn side_of(entity: &Entity) -> Option<String> {
    entity
        .behaviour()
        .map(|b| b.team.clone())
        .filter(|t| !t.is_empty())
        .or_else(|| {
            entity
                .tags()
                .iter()
                .find_map(|t| t.strip_prefix("team:"))
                .map(str::to_owned)
        })
}

/// The top of what a click meets of a character, metres: the top of its volume.
fn top_of(volume: &Volume) -> f64 {
    match *volume {
        Volume::Cylinder { base, height, .. } => base.y + height,
        Volume::Box { centre, half } => centre.y + half.y,
    }
}

/// The point a character's badge stands over: above the top of its volume
/// ([`pick::volume`]) by [`ANCHOR_ABOVE_M`]. `None` for a character the pick cannot place.
fn anchor_of(
    world: &World,
    entity: &Entity,
    plants: &mut BTreeMap<String, (f64, f64)>,
) -> Option<DVec3> {
    let base = DVec3::from_array(entity.position);
    let volume = pick::volume(world, entity, plants)?;
    if !base.is_finite() {
        return None;
    }
    Some(base.with_y(top_of(&volume)) + DVec3::Y * ANCHOR_ABOVE_M)
}

/// What a badge says of its character's order, from its `gm.overview` row: only what the
/// game master must act on. The second is whether the character is dead (the badge is dim).
fn glyph_of(entity: &Entity, row: Option<&Value>) -> (Glyph, bool) {
    let flag = |key: &str| {
        row.and_then(|r| r.get(key))
            .is_some_and(|v| matches!(v, Value::Bool(true)))
    };
    if row.is_some_and(|r| r.get("died").is_some_and(Value::is_object)) {
        return (Glyph::Slash, true);
    }
    if flag("down") || (row.is_none() && entity.is_down()) {
        return (Glyph::Cross, false);
    }
    if flag("taken_over") {
        return (Glyph::Played, false);
    }
    let state = row.and_then(|r| r.get("state")).and_then(Value::as_str);
    match state {
        Some("engage") => (Glyph::Star, false),
        Some("alert") => (Glyph::Dot, false),
        Some("search") => (Glyph::Dots, false),
        _ => (Glyph::None, false),
    }
}

/// The key of the order a behaviour follows, the word the one who gave it calls it: a patrol
/// of one point is a move.
pub(crate) fn order_key(behaviour: &Behaviour) -> &'static str {
    match behaviour.mode {
        BehaviourMode::Idle => "gm.order_hold",
        BehaviourMode::Guard => "gm.order_guard",
        BehaviourMode::Patrol if behaviour.route.len() == 1 => "gm.order_move",
        BehaviourMode::Patrol => "gm.order_patrol",
    }
}

/// Whether the row (or, without one, the world) says the character is dead of being down.
fn died(entity: &Entity, row: Option<&Value>) -> bool {
    if row.is_some_and(|r| r.get("died").is_some_and(Value::is_object)) {
        return true;
    }
    row.is_none() && entity.is_down() && entity.health().is_some_and(|h| h.current < 0.0)
}

/// Whether the row (or, without one, the world) says the character is down.
fn down(entity: &Entity, row: Option<&Value>) -> bool {
    row.and_then(|r| r.get("down")).map_or_else(
        || row.is_none() && entity.is_down(),
        |down| matches!(down, Value::Bool(true)),
    )
}

/// The name line under a badge: `Bravo 2 · group-1 · move, 2 waiting`, then that it is down,
/// and that it is played. Every word is a key of the language in use; the name and the
/// group's are the world's.
fn name_line(entity: &Entity, row: Option<&Value>, texts: &dyn Translate) -> String {
    let name = match entity.name.trim() {
        "" => format!("entity {}", entity.id.0),
        name => name.to_owned(),
    };
    let mut parts = vec![name];
    if let Some(group) = entity
        .tags()
        .iter()
        .find_map(|t| t.strip_prefix(GROUP_TAG_PREFIX))
    {
        parts.push(group.to_owned());
    }
    if let Some(behaviour) = entity.behaviour() {
        let mut order = texts.text(order_key(behaviour), &[]);
        let waiting = behaviour.queue.len();
        if waiting > 0 {
            order.push_str(", ");
            order.push_str(&texts.text("gm.waiting", &[("count", json!(waiting))]));
        }
        parts.push(order);
    }
    if died(entity, row) {
        parts.push(texts.text("gm.dead", &[]));
    } else if down(entity, row) {
        let dies_in = row
            .and_then(|r| r.get("down_dies_in_s"))
            .and_then(Value::as_f64)
            .filter(|s| s.is_finite());
        let stabilised = row.is_some_and(|r| r.get("down_since_tick").is_some());
        parts.push(match dies_in {
            Some(s) => texts.text("gm.down_bleeds", &[("s", json!(s.ceil().max(0.0) as u64))]),
            None if stabilised => texts.text("gm.down_stabilised", &[]),
            None => texts.text("gm.down", &[]),
        });
    }
    if row
        .and_then(|r| r.get("taken_over"))
        .is_some_and(|v| matches!(v, Value::Bool(true)))
    {
        parts.push(texts.text("gm.taken_over", &[]));
    }
    parts.join(" · ")
}

/// One character a badge is laid out for, before it is placed.
#[derive(Clone)]
struct Candidate {
    /// The character; `None` for a group's badge.
    id: Option<EntityId>,
    /// Where its badge's anchor is, pixels: the head.
    at: [f32; 2],
    /// The anchor's distance from the eye, metres.
    distance: f64,
    /// The character's rank in the selection, if it is selected.
    rank: Option<usize>,
    /// The pointer rests on it.
    hovered: bool,
    /// Its side's hue.
    hue: Hue,
    /// Its side's outline.
    outline: Outline,
    glyph: Glyph,
    dim: bool,
    /// The health bar's fill, 0 to 1, when the band shows one.
    health: Option<f32>,
    /// The way the character faces on the screen; the beak stands on the rim that way.
    beak: Option<[f32; 2]>,
    /// The name line, when it has one.
    name: Option<String>,
}

/// Places badges one by one in the order they come, in the frame's geometry.
struct Placer {
    /// What the next badge must not overlap: the screen's rectangles (the strips and the
    /// open panel, [`Gm::panels`], with the room a click has round a badge), then each badge
    /// placed, with the room it keeps.
    placed: Vec<Area>,
    /// How many characters' badges were placed: the cap is on them.
    count: usize,
    /// How many characters could not be placed, or came after the cap.
    not_marked: usize,
    width: f32,
    plate_w: f32,
    plate_h: f32,
    gap: f32,
    caps: f32,
    bar: f32,
}

impl Placer {
    /// Places the badge of `c`: its plate's bottom a gap above the head. While it overlaps a
    /// badge placed before it (the plate with what hangs under it, as wide as its name line),
    /// it moves up in a step over that one, to just above it, at most `steps` times
    /// ([`MAX_STEPS`] for a character's, [`MAX_GROUP_STEPS`] for a group's); the stem shows
    /// whose it is. A character's badge (`counted`) that comes after [`MAX_BADGES`] is
    /// counted. `None` when it would leave the top of the picture or found no room; a
    /// character's is counted then too.
    fn place(
        &mut self,
        c: Candidate,
        subject: Subject,
        counted: bool,
        steps: usize,
    ) -> Option<Badge> {
        if counted && self.count >= MAX_BADGES {
            self.not_marked += 1;
            return None;
        }
        // The name line is wider than the plate: it takes room sideways too (an estimate of
        // its width, [`name_width_caps`]), and a click on its words is the badge's.
        let name_w = c
            .name
            .as_ref()
            .map_or(0.0, |text| self.caps * name_width_caps(text))
            .min(self.width * 0.5);
        let name_h = if c.name.is_some() {
            self.caps * NAME_LINE_OVER_CAPS
        } else {
            0.0
        };
        let bar_h = if c.health.is_some() {
            BAR_GAP_PX + self.bar
        } else {
            0.0
        };
        let block_h = self.plate_h + bar_h + name_h;
        let half = (self.plate_w * 0.5).max(name_w * 0.5);
        // The plate's top: a gap above the head, then a step up over each badge in the way.
        let mut top = c.at[1] - self.gap - block_h;
        let mut placed_top = None;
        for _ in 0..=steps {
            // Further up would only leave the picture more: no room.
            if top < 0.0 {
                break;
            }
            let block = grown(
                Area {
                    x: c.at[0] - half,
                    y: top,
                    w: half * 2.0,
                    h: block_h,
                },
                ROOM_PX,
            );
            // The badge in the way that reaches farthest down: the next step clears it.
            let in_the_way = self
                .placed
                .iter()
                .filter(|p| overlaps(p, &block))
                .max_by(|a, b| (a.y + a.h).total_cmp(&(b.y + b.h)));
            match in_the_way {
                None => {
                    self.placed.push(block);
                    placed_top = Some(top);
                    break;
                }
                Some(over) => top = over.y - ROOM_PX - block_h,
            }
        }
        let Some(top) = placed_top else {
            if counted {
                self.not_marked += 1;
            }
            return None;
        };
        let plate = Area {
            x: c.at[0] - self.plate_w * 0.5,
            y: top,
            w: self.plate_w,
            h: self.plate_h,
        };
        if counted {
            self.count += 1;
        }
        // What a click on the badge is: the plate with what hangs under it, as wide as its
        // name line, and room round it.
        let hit = Area {
            x: c.at[0] - half,
            y: plate.y,
            w: half * 2.0,
            h: block_h,
        };
        Some(Badge {
            subject,
            area: plate,
            hit: grown(hit, CLICK_PX),
            head: c.at,
            outline: c.outline,
            hue: c.hue,
            glyph: c.glyph,
            health: c.health,
            beak: c.beak,
            name: c.name.map(|text| NameLine {
                text,
                top: plate.y + self.plate_h + bar_h,
                centre_x: c.at[0],
            }),
            selected: c.rank.is_some(),
            hovered: c.hovered,
            dim: c.dim,
        })
    }
}

/// The way the character faces on the screen: from its head `at` to where a metre before it
/// shows; `None` when the way is not visible from here (it faces along the camera's axis).
fn facing_way(at: [f64; 2], ahead: [f64; 2]) -> Option<[f32; 2]> {
    let (dx, dy) = (ahead[0] - at[0], ahead[1] - at[1]);
    let length = (dx * dx + dy * dy).sqrt();
    if !(length.is_finite() && length > 0.75) {
        return None;
    }
    Some([(dx / length) as f32, (dy / length) as f32])
}

/// The outline on the ground of what a click picks for `id`: the volume of the entity it
/// belongs to (a prefab's instance for a child of one), lifted a little; a ring or a box.
fn outline_on_ground(
    world: &World,
    id: EntityId,
    plants: &mut BTreeMap<String, (f64, f64)>,
    out: &mut Vec<WorldLine>,
) {
    let root = pick::root_of(world, id);
    let Some(entity) = world.entity(root) else {
        return;
    };
    let Some(volume) = pick::volume(world, entity, plants) else {
        return;
    };
    let corners: Vec<DVec3> = match volume {
        Volume::Cylinder { base, radius, .. } => {
            let centre = base + DVec3::Y * LIFT_M;
            (0..=RING_SEGMENTS)
                .map(|k| {
                    let angle =
                        2.0 * core::f64::consts::PI * f64::from(k) / f64::from(RING_SEGMENTS);
                    centre + DVec3::new(angle.pcos() * radius, 0.0, angle.psin() * radius)
                })
                .collect()
        }
        Volume::Box { centre, half } => {
            let low = centre.y - half.y + LIFT_M;
            vec![
                DVec3::new(centre.x - half.x, low, centre.z - half.z),
                DVec3::new(centre.x + half.x, low, centre.z - half.z),
                DVec3::new(centre.x + half.x, low, centre.z + half.z),
                DVec3::new(centre.x - half.x, low, centre.z + half.z),
                DVec3::new(centre.x - half.x, low, centre.z - half.z),
            ]
        }
    };
    for pair in corners.windows(2) {
        if let [from, to] = pair {
            out.push(WorldLine {
                from: from.to_array(),
                to: to.to_array(),
                ink: Ink::White,
                width_px: OUTLINE_PX,
            });
        }
    }
}

impl Gm {
    /// The character the window plays: its side is the one the badges draw as the player's
    /// (the `friend` role, the round outline). The window tells it at each frame.
    pub fn set_player(&mut self, id: Option<EntityId>) {
        self.badges.player = id;
    }

    /// Whether the badges are drawn (the `gm_badges` key turns them off for a clean look at
    /// the scene).
    pub fn badges_shown(&self) -> bool {
        self.badges.shown
    }

    /// Shows or hides every badge.
    pub fn show_badges(&mut self, shown: bool) {
        self.badges.shown = shown;
    }

    /// The picture's size arrived or changed (the window hands it over with a cursor event,
    /// [`Gm::cursor`]): the characters in view are listed again at the next frame, not when
    /// the second of the scan is up. Until the mode has a size nothing is in view.
    pub(crate) fn picture_resized(&mut self) {
        self.badges.scanned_at_s = None;
        // The rows too: a round of the characters now in view begins at the next frame.
        self.badges.pending.clear();
        self.badges.round_at_s = None;
        self.badges.round_of_view = true;
    }

    /// The badges as last laid out for a click: what the window drew before this frame.
    pub fn badge_frame(&self) -> &OverlayFrame {
        &self.badges.frame
    }

    /// The characters in view that got no badge in the last layout: over [`MAX_BADGES`], or
    /// no room after [`MAX_STEPS`], or beyond the scan. The screen says `+N not marked`.
    pub fn not_marked(&self) -> usize {
        self.badges.frame.not_marked
    }

    /// How many asks for rows the badges made since the mode came on (`gm.characters`): one a
    /// second while the camera is over a few characters, and over many as many more as it
    /// takes to read their rows [`BADGE_ROWS_A_FRAME`] at a frame (AGENTS.md rule 18).
    pub fn overview_asks(&self) -> u64 {
        self.badges.asks
    }

    /// How many rows of characters the badges' asks were answered with since the mode came
    /// on, and the most in one frame (at most [`BADGE_ROWS_A_FRAME`]).
    pub fn badge_rows_asked(&self) -> (u64, usize) {
        (self.badges.rows_asked, self.badges.most_rows_a_frame)
    }

    /// What the pointer rests on, if on a badge.
    pub fn hovered(&self) -> Option<&Subject> {
        self.badges.hover.as_ref()
    }

    /// The badges and their lines over `shown` in a picture of `size` pixels, with the
    /// player's text size (`ui_scale`, 0.75 to 2) and the words in the language `texts`
    /// resolves: from the characters in view at the last scan and the rows of the last ask,
    /// as the mode hit-tests them, out of the screen's rectangles as the mode lays them out
    /// for the same picture ([`Gm::panels`]). Nothing while the camera is down or the badges
    /// are hidden.
    pub fn overlay(
        &self,
        shown: &World,
        size: [f64; 2],
        ui_scale: f32,
        texts: &dyn Translate,
    ) -> OverlayFrame {
        let mut frame = if self.badges.shown {
            self.lay_out(
                shown,
                &self.badges.in_view,
                self.badges.unscanned,
                size,
                ui_scale,
                texts,
            )
        } else {
            OverlayFrame::default()
        };
        if !self.state.is_camera() {
            return frame;
        }
        let Some([width, height]) = crate::clean_size(size[0], size[1]) else {
            return frame;
        };
        // The preview, the bar's leader and the waypoints are drawn with the badges hidden
        // too; their tags need the capitals the badges would have had.
        if !(frame.caps_px.is_finite() && frame.caps_px > 0.0) {
            frame.caps_px = crate::order_bar::caps_px(width, f64::from(ui_scale));
        }
        self.preview_marks(shown, &mut frame);
        if let Some(leader) = self.bar_leader([width, height], texts) {
            frame.lines.push(leader);
        }
        let chains = self.waypoint_chains();
        crate::waypoints::chevrons(
            chains,
            &self.camera.camera(),
            [width, height],
            &mut frame.ground,
        );
        crate::waypoints::tags(
            chains,
            shown,
            &self.camera.camera(),
            [width, height],
            texts,
            &mut frame.tags,
        );
        frame
    }

    /// The `gm.overview` row of a character, as the badges got it.
    pub(crate) fn badge_row_of(&self, id: EntityId) -> Option<&Value> {
        self.badges.rows.get(&id)
    }

    /// The group of the badges with `name`.
    pub(crate) fn badge_group_members(&self, name: &str) -> Option<&crate::waypoints::Group> {
        self.badges.groups.iter().find(|g| g.name == name)
    }

    /// Each frame in the camera: once a second, and at the first frame after the picture's
    /// size arrived or changed, the characters in view are listed and `gm.overview` asked
    /// round the camera; the pointer's badge is found on the frame laid out before, and the
    /// frame is laid out again for the next click and hover.
    pub(crate) fn badges_frame(&mut self, ctx: &mut Ctx<'_>) {
        if !self.state.is_camera() {
            self.badges.frame = OverlayFrame::default();
            self.badges.hover = None;
            return;
        }
        let due = self
            .badges
            .scanned_at_s
            .is_none_or(|at| self.clock_s - at >= SCAN_S);
        if due {
            self.badges.scanned_at_s = Some(self.clock_s);
            self.scan(ctx.session);
        }
        self.ask_rows(ctx);
        // The band's edge: the camera's height over the ground, as the steering keeps it.
        let eye = self.camera.position();
        self.badges.above_m = eye.y
            - ctx
                .session
                .current_heights()
                .and_then(|h| h.height_at(eye.x, eye.z))
                .unwrap_or(0.0);
        self.badges.hover = self.badge_under_pointer();
        let ui_scale = Theme::new(Palette::Default, ctx.session.settings().ui_scale).ui_scale;
        let texts = ctx.session.texts();
        let size = self.size;
        self.badges.frame = self.overlay(ctx.session.current_world(), size, ui_scale, &texts);
    }

    /// Once a second: the characters whose badge's anchor is in the picture, in id order, at
    /// most [`MAX_SCAN`] looked at (the rest is counted); the teams and the groups of the
    /// world.
    ///
    /// The characters are the simulation's bodies while it plays, each looked up: no walk
    /// over the entities of a large world ([`crate::characters_of`]).
    fn scan(&mut self, session: &gamecraft_engine::Session) {
        let world = session.current_world();
        let camera = self.camera.camera();
        let size = self.size;
        let mut plants = BTreeMap::new();
        let mut in_view = Vec::new();
        let mut unscanned = 0usize;
        let mut teams: BTreeSet<String> = BTreeSet::new();
        let mut seen = 0usize;
        let mut characters = Vec::new();
        for entity in crate::characters_of(session) {
            if seen >= MAX_SCAN {
                unscanned += 1;
                continue;
            }
            seen += 1;
            if let Some(team) = side_of(entity) {
                teams.insert(team);
            }
            characters.push(entity.id);
            if world.is_stowed(entity.id) {
                continue;
            }
            let Some(anchor) = anchor_of(world, entity, &mut plants) else {
                continue;
            };
            let Some(at) = pick::pixel(&camera, anchor, size) else {
                continue;
            };
            if !(0.0..=size[0]).contains(&at[0]) || !(0.0..=size[1]).contains(&at[1]) {
                continue;
            }
            in_view.push(entity.id);
        }
        self.badges.in_view = in_view;
        self.badges.unscanned = unscanned;
        self.badges.teams = teams.into_iter().collect();
        self.badges.groups = waypoints::groups(
            characters
                .iter()
                .filter_map(|&id| world.entity(id))
                .filter(|e| e.character().is_some()),
        );
    }

    /// The rows of the characters whose badge is laid out, a part at a frame
    /// (`gm.characters {ids}`, at most [`BADGE_ROWS_A_FRAME`] ids, without the lists of who
    /// sees whom, which no badge shows). A round names the characters with a badge in the
    /// last layout (before the first and after the picture changed its size, those in view,
    /// up to [`MAX_BADGES`]) and begins once
    /// the round before is over and [`SCAN_S`] passed since it began; the rows of characters
    /// it no longer names are let go. A failing ask is told and keeps the rows read before.
    /// Nothing is asked while nothing is in view.
    fn ask_rows(&mut self, ctx: &mut Ctx<'_>) {
        if self.badges.pending.is_empty() {
            let due = self
                .badges
                .round_at_s
                .is_none_or(|at| self.clock_s - at >= SCAN_S);
            if !due {
                return;
            }
            let mut ids: BTreeSet<EntityId> = if std::mem::take(&mut self.badges.round_of_view) {
                BTreeSet::new()
            } else {
                self.badges
                    .frame
                    .badges
                    .iter()
                    .filter_map(|badge| match badge.subject {
                        Subject::Character(id) => Some(EntityId(id)),
                        Subject::Group(_) => None,
                    })
                    .collect()
            };
            if ids.is_empty() {
                ids = self
                    .badges
                    .in_view
                    .iter()
                    .take(MAX_BADGES)
                    .copied()
                    .collect();
            }
            self.badges.rows.retain(|id, _| ids.contains(id));
            if ids.is_empty() {
                return;
            }
            self.badges.pending = ids.into_iter().collect();
            self.badges.round_at_s = Some(self.clock_s);
        }
        let take = self.badges.pending.len().min(BADGE_ROWS_A_FRAME);
        let part: Vec<EntityId> = self.badges.pending.drain(..take).collect();
        self.badges.asks += 1;
        let params = json!({ "ids": part.iter().map(|id| id.0).collect::<Vec<u64>>() });
        match ctx.session.run("gm.characters", &params) {
            Ok(answer) => {
                let mut rows: BTreeMap<EntityId, Value> = answer
                    .get("characters")
                    .and_then(Value::as_array)
                    .map(|list| {
                        list.iter()
                            .filter_map(|row| {
                                let id = row.get("id").and_then(Value::as_u64)?;
                                Some((EntityId(id), row.clone()))
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                self.badges.rows_asked = self.badges.rows_asked.saturating_add(rows.len() as u64);
                self.badges.most_rows_a_frame = self.badges.most_rows_a_frame.max(rows.len());
                // One asked for that has no row is a character no more.
                for id in part {
                    match rows.remove(&id) {
                        Some(row) => self.badges.rows.insert(id, row),
                        None => self.badges.rows.remove(&id),
                    };
                }
            }
            Err(e) => self.tell(format!("Error: {e}")),
        }
    }

    /// The badge the pointer is on, from the frame laid out last.
    fn badge_under_pointer(&self) -> Option<Subject> {
        let pointer = self.pointer?;
        let at = [pointer[0] as f32, pointer[1] as f32];
        self.badges.frame.badge_at(at).map(|b| b.subject.clone())
    }

    /// A click: the badge under the pointer selects what it marks (Shift adds). Returns
    /// whether a badge took the click.
    pub(crate) fn badge_clicked(&mut self, ctx: &mut Ctx<'_>) -> bool {
        let Some(subject) = self.badge_under_pointer() else {
            return false;
        };
        let world = ctx.session.current_world();
        let ids: Vec<EntityId> = match &subject {
            Subject::Character(id) => world
                .entity(EntityId(*id))
                .filter(|e| e.character().is_some())
                .map(|e| vec![e.id])
                .unwrap_or_default(),
            Subject::Group(name) => self
                .badges
                .groups
                .iter()
                .find(|g| &g.name == name)
                .map(|g| g.members.clone())
                .unwrap_or_default(),
        };
        if ids.is_empty() {
            return true;
        }
        let changed = if self.shift() {
            self.selection.add(ids)
        } else {
            self.selection.set(ids)
        };
        if changed {
            self.read_panel(ctx);
            self.panel_at_s = Some(self.clock_s);
            self.after_change(ctx.session.current_world());
        }
        true
    }

    /// The frame: every character of `in_view` that finds room gets its badge, in the fixed
    /// order; then a group's badge at the middle of the members in view, with a spoke to each
    /// member's badge near and a box on the ground round them far; then the outline on the
    /// ground of what the pointer rests on.
    fn lay_out(
        &self,
        world: &World,
        in_view: &[EntityId],
        unscanned: usize,
        size: [f64; 2],
        ui_scale: f32,
        texts: &dyn Translate,
    ) -> OverlayFrame {
        let mut frame = OverlayFrame::default();
        if !self.state.is_camera() || !self.badges.shown {
            return frame;
        }
        let Some([width, height]) = crate::clean_size(size[0], size[1]) else {
            return frame;
        };
        let (width, height) = (width as f32, height as f32);
        let camera = self.camera.camera();
        let far = self.badges.above_m >= BAND_EDGE_M;
        // A share of the height, through the player's text size; a plate and a line of text are
        // never under `MIN_PX` pixels, a bar under two.
        let px = |share: f64| {
            let px = share * f64::from(height) * f64::from(ui_scale);
            if px.is_finite() { px as f32 } else { 0.0 }
        };
        let plate_h = px(if far {
            PLATE_FAR_SHARE
        } else {
            PLATE_NEAR_SHARE
        })
        .max(MIN_PX as f32);
        frame.caps_px = (plate_h * CAPS_OVER_PLATE as f32).max(MIN_PX as f32);
        frame.bar_px = px(BAR_SHARE).max(2.0);
        let eye = DVec3::from_array(camera.position);
        let pixels = [f64::from(width), f64::from(height)];
        let selected = self.selection.len();
        let mut plants = BTreeMap::new();
        let listed: BTreeSet<EntityId> = in_view.iter().copied().collect();

        // The candidates: the characters in view the world still has.
        let mut candidates: Vec<Candidate> = Vec::new();
        for &id in in_view {
            let Some(entity) = world
                .entity(id)
                .filter(|e| e.character().is_some() && !world.is_stowed(e.id))
            else {
                continue;
            };
            let Some(anchor) = anchor_of(world, entity, &mut plants) else {
                continue;
            };
            let Some(at) = pick::pixel(&camera, anchor, pixels) else {
                continue;
            };
            if !(0.0..=pixels[0]).contains(&at[0]) || !(0.0..=pixels[1]).contains(&at[1]) {
                continue;
            }
            let row = self.badges.rows.get(&id);
            let (glyph, dim) = glyph_of(entity, row);
            let rank = self.selection.as_slice().iter().position(|&s| s == id);
            let hovered = self.badges.hover == Some(Subject::Character(id.0));
            // The health bar: near whenever it is hurt, far only under half.
            let health = entity.health().and_then(|h| {
                (h.max.is_finite() && h.max > 0.0 && h.current.is_finite()).then(|| {
                    let share = (h.current / h.max).clamp(0.0, 1.0);
                    (if far {
                        share < f64::from(FAR_BAR_SHARE)
                    } else {
                        share < 1.0
                    })
                    .then_some(share as f32)
                })?
            });
            // The beak: the way the character faces, on the screen; none far, none when down.
            let beak = if far || glyph == Glyph::Cross || glyph == Glyph::Slash {
                None
            } else {
                pick::pixel(&camera, anchor + yaw_forward(entity.rotation_y_deg), pixels)
                    .and_then(|ahead| facing_way(at, ahead))
            };
            let named = hovered
                || (rank.is_some() && selected <= MAX_NAMED_LINES)
                || (!far && glyph == Glyph::Cross);
            candidates.push(Candidate {
                id: Some(id),
                at: [at[0] as f32, at[1] as f32],
                distance: (anchor - eye).length(),
                rank,
                hovered,
                hue: Hue::Friend,
                outline: Outline::Round,
                glyph,
                dim,
                health,
                beak,
                name: named.then(|| name_line(entity, row, texts)),
            });
        }

        // The sides in the order the hues and the outlines go round: the player's first, then
        // the teams the world has, then any other met here, the characters without a team last.
        let player_team = self
            .badges
            .player
            .and_then(|id| world.entity(id))
            .and_then(side_of);
        let mut sides: Vec<Option<String>> = Vec::new();
        if let Some(team) = &player_team {
            sides.push(Some(team.clone()));
        }
        for team in &self.badges.teams {
            let team = Some(team.clone());
            if !sides.contains(&team) {
                sides.push(team);
            }
        }
        for &id in in_view {
            let side = world.entity(id).and_then(side_of);
            if !sides.contains(&side) {
                sides.push(side);
            }
        }
        let side_index = |entity: &Entity| {
            sides
                .iter()
                .position(|s| *s == side_of(entity))
                .unwrap_or(0)
        };
        for c in &mut candidates {
            if let Some(entity) = c.id.and_then(|id| world.entity(id)) {
                let index = side_index(entity);
                c.hue = Hue::of_side(index);
                c.outline = Outline::of_side(index);
            }
        }

        // The fixed order: the hovered one, the selected in their order, then the rest by
        // distance from the camera and by id.
        candidates.sort_by(|a, b| {
            let hover = |c: &Candidate| usize::from(!c.hovered);
            hover(a)
                .cmp(&hover(b))
                .then(
                    a.rank
                        .unwrap_or(usize::MAX)
                        .cmp(&b.rank.unwrap_or(usize::MAX)),
                )
                .then(a.distance.total_cmp(&b.distance))
                .then(
                    a.id.map(|id| id.0)
                        .unwrap_or(0)
                        .cmp(&b.id.map(|id| id.0).unwrap_or(0)),
                )
        });

        let mut placer = Placer {
            // The screen's rectangles are in the way before any badge is: the strips and the
            // open panel ([`Gm::panels`]) are painted over the badges and a press on one is
            // the panel's, so a badge steps out of them as out of a badge, the room a click
            // has included, and one that finds no room above them is counted.
            placed: self
                .panels(world, size, None, texts)
                .map(|screen| {
                    screen
                        .panels
                        .iter()
                        .map(|p| grown(p.area, CLICK_PX))
                        .collect()
                })
                .unwrap_or_default(),
            count: 0,
            not_marked: unscanned,
            width,
            plate_w: plate_h * PLATE_ASPECT,
            plate_h,
            gap: plate_h * GAP,
            caps: frame.caps_px,
            bar: frame.bar_px,
        };
        for c in candidates {
            // Every candidate is a character's.
            let Some(id) = c.id else {
                continue;
            };
            if let Some(badge) = placer.place(c, Subject::Character(id.0), true, MAX_STEPS) {
                frame.badges.push(badge);
            }
        }

        // The groups: a badge at the middle of the members in view, above the tallest head,
        // in the side of the group's first member; near, a spoke to each member's badge; far,
        // a thin box on the ground round the members.
        for group in &self.badges.groups {
            let members: Vec<&Entity> = group
                .members
                .iter()
                .filter(|&id| listed.contains(id))
                .filter_map(|id| world.entity(*id))
                .filter(|e| e.character().is_some())
                .collect();
            if members.len() < 2 {
                continue;
            }
            let mut middle = DVec3::ZERO;
            let mut tallest = 0.0f64;
            let mut countable = 0usize;
            for entity in &members {
                let base = DVec3::from_array(entity.position);
                if !base.is_finite() {
                    continue;
                }
                middle += base;
                countable += 1;
                let height = entity.character().map_or(0.0, |c| {
                    if c.height_m.is_finite() && c.height_m > 0.0 {
                        c.height_m
                    } else {
                        FALLBACK_HEIGHT_M
                    }
                });
                tallest = tallest.max(height);
            }
            if countable == 0 {
                continue;
            }
            let anchor = middle / (countable as f64) + DVec3::Y * (tallest + ANCHOR_ABOVE_M);
            let Some(at) = pick::pixel(&camera, anchor, pixels) else {
                continue;
            };
            if !(0.0..=pixels[0]).contains(&at[0]) || !(0.0..=pixels[1]).contains(&at[1]) {
                continue;
            }
            let first = group
                .members
                .first()
                .and_then(|id| world.entity(*id))
                .map(&side_index)
                .unwrap_or(0);
            let hue = Hue::of_side(first);
            // How many members are up, counted of their rows (else of the world).
            let up = group
                .members
                .iter()
                .filter(|&id| match self.badges.rows.get(id) {
                    Some(row) => matches!(row.get("down"), Some(Value::Bool(false))),
                    None => world.entity(*id).is_some_and(|e| !e.is_down()),
                })
                .count();
            let name = texts.text(
                "gm.group_up",
                &[("name", json!(group.name)), ("up", json!(up))],
            );
            let c = Candidate {
                id: None,
                at: [at[0] as f32, at[1] as f32],
                distance: (anchor - eye).length(),
                rank: None,
                hovered: self.badges.hover == Some(Subject::Group(group.name.clone())),
                hue,
                outline: Outline::of_side(first),
                glyph: Glyph::None,
                dim: false,
                health: None,
                beak: None,
                name: Some(name),
            };
            let subject = Subject::Group(group.name.clone());
            let Some(badge) = placer.place(c, subject, false, MAX_GROUP_STEPS) else {
                continue;
            };
            let bottom = [badge.area.centre()[0], badge.area.y + badge.area.h];
            frame.badges.push(badge);
            let mut box_from = DVec3::new(f64::INFINITY, 0.0, f64::INFINITY);
            let mut box_to = DVec3::new(f64::NEG_INFINITY, 0.0, f64::NEG_INFINITY);
            let mut mean_y = 0.0;
            for entity in &members {
                let base = DVec3::from_array(entity.position);
                if !base.is_finite() {
                    continue;
                }
                box_from = box_from
                    .with_x(box_from.x.min(base.x))
                    .with_z(box_from.z.min(base.z));
                box_to = box_to
                    .with_x(box_to.x.max(base.x))
                    .with_z(box_to.z.max(base.z));
                mean_y += base.y;
                // Near: a thin spoke from the group's badge to the member's.
                if !far && let Some(member) = frame.badge(&Subject::Character(entity.id.0)) {
                    frame.lines.push(PixelLine {
                        from: bottom,
                        to: [member.area.centre()[0], member.area.y],
                        ink: Ink::Hue(hue),
                        width_px: LINE_PX,
                    });
                }
            }
            // Far: a thin box on the ground round the members.
            if far && box_from.x.is_finite() && box_to.x.is_finite() {
                let y = mean_y / (members.len() as f64) + LIFT_M;
                let (x0, z0) = (box_from.x - BOX_PAD_M, box_from.z - BOX_PAD_M);
                let (x1, z1) = (box_to.x + BOX_PAD_M, box_to.z + BOX_PAD_M);
                let corners = [
                    [x0, y, z0],
                    [x1, y, z0],
                    [x1, y, z1],
                    [x0, y, z1],
                    [x0, y, z0],
                ];
                for pair in corners.windows(2) {
                    if let [from, to] = pair {
                        frame.ground.push(WorldLine {
                            from: *from,
                            to: *to,
                            ink: Ink::Hue(hue),
                            width_px: OUTLINE_PX,
                        });
                    }
                }
            }
        }
        frame.not_marked = placer.not_marked;

        // The outline on the ground of what the pointer rests on, thin and white: the whole
        // prefab when the character is a child of one; a group's under each member.
        match self.badges.hover.as_ref() {
            Some(Subject::Character(id)) => {
                outline_on_ground(world, EntityId(*id), &mut plants, &mut frame.ground)
            }
            Some(Subject::Group(name)) => {
                if let Some(group) = self.badges.groups.iter().find(|g| &g.name == name) {
                    for id in &group.members {
                        outline_on_ground(world, *id, &mut plants, &mut frame.ground);
                    }
                }
            }
            None => {}
        }
        frame
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
    use super::*;
    use crate::{Command, Event, Flight, State};
    use gamecraft_engine::Session;
    use gamecraft_project::locale::Catalog;
    use gamecraft_render::Camera;
    use gamecraft_render::overlay::EDGE_PX;
    use gamecraft_world::{
        Character, Component, EntityDraft, Health, QueuedOrder, Tags, Terrain, TerrainSource,
    };

    /// The window the badges are laid out in, pixels.
    const SIZE: [f64; 2] = [960.0, 540.0];

    fn view() -> Camera {
        Camera {
            position: [0.0, 5.0, 10.0],
            target: [0.0, 0.0, 0.0],
            fov_y_deg: 60.0,
        }
    }

    fn character(name: &str, at: [f64; 3], team: &str, tags: &[&str]) -> EntityDraft {
        EntityDraft {
            name: name.into(),
            position: at,
            components: vec![
                Component::Character(Character::default()),
                Component::Health(Health {
                    max: 100.0,
                    current: 100.0,
                    ..Health::default()
                }),
                Component::Behaviour(Behaviour {
                    team: team.into(),
                    ..Behaviour::default()
                }),
                Component::Tags(Tags {
                    tags: tags.iter().map(|t| t.to_string()).collect(),
                }),
            ],
            ..EntityDraft::default()
        }
    }

    fn world() -> World {
        let mut world = World::new("Badges", 1);
        world.terrain = Some(Terrain {
            size_m: 400.0,
            cell_m: 1.0,
            source: TerrainSource::Flat { height_m: 0.0 },
            ..Default::default()
        });
        world.view.game_master = true;
        for (name, x, z, team, tags) in [
            ("Alpha 1", 0.0, 0.0, "blue", vec!["group:alpha"]),
            ("Alpha 2", 3.0, 0.0, "blue", vec!["group:alpha"]),
            ("Bravo 1", -6.0, 2.0, "red", vec![]),
            ("Bravo 2", -9.0, 4.0, "red", vec![]),
        ] {
            world
                .add_entity(character(name, [x, 0.0, z], team, &tags))
                .unwrap();
        }
        world
    }

    /// The mode over a session of the world, playing, the camera `height` metres over the
    /// ground south of the middle, looking at it; the player is Alpha 1; the window is
    /// `SIZE`, the pointer in its corner.
    fn up(world: World, height: f64) -> (Gm, Session) {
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
        gm.look_from(DVec3::new(0.0, height, 8.0), DVec3::new(0.0, 0.0, 0.0));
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

    fn tick(gm: &mut Gm, session: &mut Session, dt_s: f64) {
        let mut ctx = Ctx {
            session,
            view: view(),
        };
        let _ = gm.handle(
            Event::Frame(Flight {
                dt_s,
                forward: 0.0,
                right: 0.0,
                up: 0.0,
                fast: false,
            }),
            &mut ctx,
        );
    }

    fn overlay(gm: &Gm, session: &Session) -> OverlayFrame {
        let texts = session.texts();
        gm.overlay(session.current_world(), SIZE, 1.0, &texts)
    }

    fn id_of(session: &Session, name: &str) -> EntityId {
        session
            .current_world()
            .entities()
            .find(|e| e.name == name)
            .unwrap()
            .id
    }

    fn badge<'a>(frame: &'a OverlayFrame, session: &Session, name: &str) -> &'a Badge {
        let id = id_of(session, name);
        frame
            .badge(&Subject::Character(id.0))
            .unwrap_or_else(|| panic!("no badge over {name}: {:?}", frame.badges))
    }

    #[test]
    fn a_badge_is_as_many_pixels_high_whatever_the_distance_and_the_bands_change_at_40_m() {
        let (mut gm, mut session) = up(world(), 25.0);
        tick(&mut gm, &mut session, 0.5);
        assert_eq!(gm.overview_asks(), 1, "one ask at the first frame");
        // Near: the plate is 2.6 % of 540 pixels (the design's table), as many under Alpha 1,
        // 33 m from the camera, as under Bravo 2, farther.
        let frame = overlay(&gm, &session);
        let (a, b) = (
            badge(&frame, &session, "Alpha 1").area.h,
            badge(&frame, &session, "Bravo 2").area.h,
        );
        assert!((a - 14.04).abs() < 1e-3, "{a}");
        assert_eq!(a, b, "the distance from the camera changes nothing");
        assert!((frame.caps_px - 11.232).abs() < 1e-3, "{}", frame.caps_px);
        assert!((frame.bar_px - 3.24).abs() < 1e-3, "{}", frame.bar_px);
        assert!((badge(&frame, &session, "Alpha 1").area.w - 23.868).abs() < 1e-2);
        // Far, 150 m up: the plate is 2 % (the design's far band), the name lines 0.8 of it
        // but never under 9 pixels.
        gm.look_from(DVec3::new(0.0, 150.0, 8.0), DVec3::new(0.0, 0.0, 0.0));
        tick(&mut gm, &mut session, 1.1);
        assert_eq!(gm.overview_asks(), 2, "one ask a second");
        let frame = overlay(&gm, &session);
        let (a, b) = (
            badge(&frame, &session, "Alpha 1").area.h,
            badge(&frame, &session, "Bravo 2").area.h,
        );
        assert!((a - 10.8).abs() < 1e-3, "{a} {b} caps {}", frame.caps_px);
        assert_eq!(a, b);
        assert!((frame.caps_px - 9.0).abs() < 1e-3, "{}", frame.caps_px);
        assert_eq!(frame.badges.len(), 5, "four characters and a group");
        // Near again, but 200 m south: the same plate as at 33 m, in the same band.
        gm.look_from(DVec3::new(0.0, 25.0, 200.0), DVec3::new(0.0, 2.0, 0.0));
        tick(&mut gm, &mut session, 1.1);
        let frame = overlay(&gm, &session);
        assert_eq!(
            frame.badges.len(),
            5,
            "all five in view from 200 m: {:?}",
            frame.not_marked
        );
        assert!((badge(&frame, &session, "Alpha 1").area.h - 14.04).abs() < 1e-3);
        assert!((frame.caps_px - 11.232).abs() < 1e-3, "{}", frame.caps_px);
        // 40 m is the edge: 39.9 is near, 40 far.
        gm.look_from(DVec3::new(0.0, 39.9, 8.0), DVec3::new(0.0, 0.0, 0.0));
        tick(&mut gm, &mut session, 0.2);
        assert!((overlay(&gm, &session).caps_px - 11.232).abs() < 1e-3);
        gm.look_from(DVec3::new(0.0, 40.0, 8.0), DVec3::new(0.0, 0.0, 0.0));
        tick(&mut gm, &mut session, 0.2);
        assert!((overlay(&gm, &session).caps_px - 9.0).abs() < 1e-3);
        // The player's text size scales everything, and nothing is under 9 pixels on a small
        // picture.
        let texts = session.texts();
        let world = session.current_world();
        let small = gm.overlay(world, [640.0, 360.0], 1.0, &texts);
        assert!((small.caps_px - 9.0).abs() < 1e-3, "{}", small.caps_px);
        assert!((badge(&small, &session, "Alpha 1").area.h - 9.0).abs() < 1e-3);
        let big = gm.overlay(world, SIZE, 2.0, &texts);
        assert!((big.caps_px - 17.28).abs() < 1e-3, "{}", big.caps_px);
        assert!((badge(&big, &session, "Alpha 1").area.h - 21.6).abs() < 1e-3);
    }

    #[test]
    fn the_sides_go_round_the_hues_from_the_player_s_and_the_words_are_keys() {
        let (mut gm, mut session) = up(world(), 25.0);
        tick(&mut gm, &mut session, 0.5);
        let frame = overlay(&gm, &session);
        // The player (Alpha 1) is of blue: blue is the friend role and round, red the foe
        // and a lozenge; the group takes its first member's side.
        assert_eq!(
            (
                badge(&frame, &session, "Alpha 2").hue,
                badge(&frame, &session, "Alpha 2").outline
            ),
            (Hue::Friend, Outline::Round)
        );
        assert_eq!(
            (
                badge(&frame, &session, "Bravo 1").hue,
                badge(&frame, &session, "Bravo 1").outline
            ),
            (Hue::Foe, Outline::Lozenge)
        );
        let group = frame.badge(&Subject::Group("alpha".into())).unwrap();
        assert_eq!((group.hue, group.outline), (Hue::Friend, Outline::Round));
        assert_eq!(group.name.as_ref().unwrap().text, "alpha · 2 up");
        // Near, a group's badge has a spoke to each member's badge, and no box; nothing is
        // hovered, so nothing is on the ground.
        assert_eq!(frame.lines.len(), 2);
        assert!(frame.ground.is_empty());
        assert!(frame.top.is_empty());
        // Every badge faces somewhere: a beak on the rim, pointing the way the character
        // does (north, up the picture); nobody is selected, so nobody has a name line.
        let alpha2 = badge(&frame, &session, "Alpha 2");
        let beak = alpha2.beak.unwrap();
        assert!(beak[1] < -0.9 && beak[0].abs() < 0.1, "{beak:?}");
        assert!(alpha2.name.is_none());
        assert!(!alpha2.selected && !alpha2.hovered && !alpha2.dim);
        assert_eq!(alpha2.glyph, Glyph::None);
        // The words: a name line with a waiting order, down, played; in the language in use.
        let texts = (&Catalog::engine(), "en".to_string());
        let mut w = World::new("words", 1);
        w.add_entity(character(
            "Bravo 2",
            [0.0, 0.0, 0.0],
            "red",
            &["group:group-1"],
        ))
        .unwrap();
        let e = w.entity_mut(EntityId(1)).unwrap();
        if let Some(Component::Behaviour(b)) = e
            .components
            .iter_mut()
            .find(|c| matches!(c, Component::Behaviour(_)))
        {
            b.mode = BehaviourMode::Patrol;
            b.route = vec![[5.0, 5.0]];
            b.queue.push(QueuedOrder {
                mode: BehaviourMode::Patrol,
                route: vec![[9.0, 9.0]],
            });
            b.queue.push(QueuedOrder {
                mode: BehaviourMode::Patrol,
                route: vec![[1.0, 1.0]],
            });
        }
        let e = w.entity(EntityId(1)).unwrap();
        assert_eq!(
            name_line(e, None, &texts),
            "Bravo 2 · group-1 · move, 2 waiting"
        );
        let mut row = json!({"down": true, "down_dies_in_s": 41.2, "taken_over": true});
        assert_eq!(
            name_line(e, Some(&row), &texts),
            "Bravo 2 · group-1 · move, 2 waiting · down, bleeds out in 42 s · played"
        );
        row.as_object_mut().unwrap().remove("down_dies_in_s");
        row["down_since_tick"] = json!(10);
        row["taken_over"] = json!(false);
        assert_eq!(
            name_line(e, Some(&row), &texts),
            "Bravo 2 · group-1 · move, 2 waiting · down, stabilised"
        );
        row["died"] = json!({"tick": 20, "cause": "clock"});
        assert_eq!(
            name_line(e, Some(&row), &texts),
            "Bravo 2 · group-1 · move, 2 waiting · dead"
        );
        // Without a name: its id; the other orders' words.
        let mut plain = character("", [0.0, 0.0, 0.0], "", &[]);
        if let Some(Component::Behaviour(b)) = plain
            .components
            .iter_mut()
            .find(|c| matches!(c, Component::Behaviour(_)))
        {
            b.mode = BehaviourMode::Guard;
        }
        w.add_entity(plain).unwrap();
        assert_eq!(
            name_line(w.entity(EntityId(2)).unwrap(), None, &texts),
            "entity 2 · guard"
        );
        let e = w.entity(EntityId(1)).unwrap();
        // The glyphs: dead, down, played, fighting, noticed, searching, nothing.
        let glyph = |row: Value| glyph_of(e, Some(&row)).0;
        assert_eq!(glyph(json!({"died": {"tick": 1}})), Glyph::Slash);
        assert_eq!(glyph(json!({"down": true})), Glyph::Cross);
        assert_eq!(glyph(json!({"state": "engage"})), Glyph::Star);
        assert_eq!(glyph(json!({"state": "alert"})), Glyph::Dot);
        assert_eq!(glyph(json!({"state": "search"})), Glyph::Dots);
        assert_eq!(glyph(json!({"state": "return"})), Glyph::None);
        assert_eq!(
            glyph(json!({"taken_over": true, "state": "alert"})),
            Glyph::Played
        );
        assert_eq!(
            glyph(json!({"taken_over": true, "down": true})),
            Glyph::Cross
        );
        assert_eq!(glyph_of(e, None).0, Glyph::None);
        assert!(!glyph_of(e, None).1);
        // A character the world says is down, without a row: the cross.
        let mut hurt = character("Hurt", [0.0, 0.0, 0.0], "", &[]);
        if let Some(Component::Health(h)) = hurt
            .components
            .iter_mut()
            .find(|c| matches!(c, Component::Health(_)))
        {
            h.current = 0.0;
        }
        w.add_entity(hurt).unwrap();
        assert_eq!(
            glyph_of(w.entity(EntityId(3)).unwrap(), None).0,
            Glyph::Cross
        );
    }

    #[test]
    fn a_badge_finds_room_over_a_column_of_badges_whose_edges_touch() {
        // 150 m up these four stand in a line towards the camera, half a pixel apart on the
        // screen, so their badges pile up in a column: each one that comes later steps over
        // the ones before it, and lands on the top edge of the last one. That edge is a sum in
        // floating point, a hundredth of a pixel off at most; it is not a shared point, or a
        // badge that lands there would take the same step for ever and be counted as not
        // marked.
        let mut w = World::new("Column", 1);
        w.terrain = Some(Terrain {
            size_m: 400.0,
            cell_m: 1.0,
            source: TerrainSource::Flat { height_m: 0.0 },
            ..Default::default()
        });
        w.view.game_master = true;
        for (name, x, z, team, tags) in [
            ("Alpha 1", 0.0, 0.0, "blue", vec![]),
            ("Alpha 2", 0.3, 0.0, "blue", vec![]),
            ("Bravo 1", -0.3, 2.0, "red", vec![]),
            ("Bravo 2", 0.0, 4.0, "red", vec![]),
        ] {
            w.add_entity(character(name, [x, 0.0, z], team, &tags))
                .unwrap();
        }
        let (mut gm, mut session) = up(w, 150.0);
        gm.selection
            .set([id_of(&session, "Alpha 1"), id_of(&session, "Alpha 2")]);
        tick(&mut gm, &mut session, 0.5);
        let frame = overlay(&gm, &session);
        for name in ["Alpha 1", "Alpha 2", "Bravo 1", "Bravo 2"] {
            let _ = badge(&frame, &session, name);
        }
        assert_eq!(frame.badges.len(), 4, "{:?}", frame.badges);
        assert_eq!(gm.not_marked(), 0);
        // In a column, from the head up: each over the one before, none sharing a point with
        // another (the plate with what hangs under it), and each above its own head.
        let tops: Vec<f32> = frame.badges.iter().map(|b| b.area.y).collect();
        assert!(
            tops.windows(2).all(|p| p[1] < p[0]),
            "each over the one before it, in the order they were placed: {tops:?}"
        );
        for (i, a) in frame.badges.iter().enumerate() {
            assert!(a.area.y + a.area.h <= a.head[1], "{a:?}");
            for b in &frame.badges[i + 1..] {
                assert!(
                    !overlaps(&grown(a.hit, -CLICK_PX), &grown(b.hit, -CLICK_PX)),
                    "{a:?} and {b:?}"
                );
            }
        }
    }

    #[test]
    fn far_up_a_click_on_the_badge_selects_and_near_the_body_still_does() {
        let (mut gm, mut session) = up(world(), 150.0);
        tick(&mut gm, &mut session, 0.5);
        let alpha2 = id_of(&session, "Alpha 2");
        let frame = overlay(&gm, &session);
        let target = badge(&frame, &session, "Alpha 2");
        // A soldier is four pixels at 150 m; its badge is the target.
        let head = pick::pixel(&gm.camera().unwrap(), DVec3::new(3.0, 2.15, 0.0), SIZE).unwrap();
        assert!(target.area.h >= 9.0 && (target.hit.centre()[1] - head[1] as f32).abs() < 40.0);
        let cursor = |gm: &mut Gm, session: &mut Session, at: [f64; 2]| {
            let mut ctx = Ctx {
                session,
                view: view(),
            };
            let _ = gm.handle(
                Event::Cursor {
                    x: at[0],
                    y: at[1],
                    width: SIZE[0],
                    height: SIZE[1],
                },
                &mut ctx,
            );
        };
        let click = |gm: &mut Gm, session: &mut Session| {
            let mut ctx = Ctx {
                session,
                view: view(),
            };
            let _ = gm.handle(
                Event::Button(gamecraft_engine::controls::Input::MouseLeft, true),
                &mut ctx,
            );
            let _ = gm.handle(
                Event::Button(gamecraft_engine::controls::Input::MouseLeft, false),
                &mut ctx,
            );
        };
        let at = target.hit.centre();
        cursor(&mut gm, &mut session, [at[0] as f64, at[1] as f64]);
        click(&mut gm, &mut session);
        assert_eq!(
            gm.selection().as_slice(),
            &[alpha2],
            "at {at:?}: {:?} -- the mode's own: {:?}",
            frame
                .badges
                .iter()
                .map(|b| (b.subject.clone(), b.hit, b.area))
                .collect::<Vec<_>>(),
            gm.badge_frame()
                .badges
                .iter()
                .map(|b| (b.subject.clone(), b.hit, b.area))
                .collect::<Vec<_>>(),
        );
        // The body's own pixel, four pixels below the head, selects through the pick as
        // before (Bravo 2, which is in no group: a click beside a group's middle is the
        // group's, as it was).
        let bravo2 = id_of(&session, "Bravo 2");
        let feet = session.current_world().entity(bravo2).unwrap().position;
        let bravo_head = pick::pixel(
            &gm.camera().unwrap(),
            DVec3::new(feet[0], 2.15, feet[2]),
            SIZE,
        )
        .unwrap();
        let body = pick::pixel(
            &gm.camera().unwrap(),
            DVec3::new(feet[0], 0.9, feet[2]),
            SIZE,
        )
        .unwrap();
        assert!(
            (body[1] - bravo_head[1]).abs() < 6.0,
            "four pixels: {}",
            (body[1] - bravo_head[1]).abs()
        );
        cursor(&mut gm, &mut session, body);
        click(&mut gm, &mut session);
        assert_eq!(gm.selection().as_slice(), &[bravo2]);
        // A group's badge selects the group.
        let group = frame.badge(&Subject::Group("alpha".into())).unwrap();
        let at = group.hit.centre();
        cursor(&mut gm, &mut session, [at[0] as f64, at[1] as f64]);
        click(&mut gm, &mut session);
        assert_eq!(gm.selection().as_slice(), &[EntityId(1), alpha2]);
        // Far up the group has a box on the ground round its members and no spokes; the
        // pointer has not rested on anything since the last frame, so nothing is hovered.
        let far = overlay(&gm, &session);
        assert_eq!(
            far.ground.len(),
            4,
            "a box of four lines: above {:?} badges {:?}",
            gm.badges.above_m,
            far.badges
                .iter()
                .map(|b| (b.subject.clone(), b.area, b.hit))
                .collect::<Vec<_>>()
        );
        assert!(far.lines.is_empty());
        assert!(far.ground.iter().all(|l| l.ink == Ink::Hue(Hue::Friend)));
        // Near, the pointer on a badge hovers it: its outline white, its name line, the ring
        // of what a click picks on the ground; the group has its spokes.
        gm.look_from(DVec3::new(0.0, 25.0, 8.0), DVec3::new(0.0, 0.0, 0.0));
        tick(&mut gm, &mut session, 0.1);
        let frame = overlay(&gm, &session);
        let at = badge(&frame, &session, "Alpha 2").hit.centre();
        cursor(&mut gm, &mut session, [at[0] as f64, at[1] as f64]);
        tick(&mut gm, &mut session, 0.1);
        assert_eq!(gm.hovered(), Some(&Subject::Character(alpha2.0)));
        let frame = overlay(&gm, &session);
        let b = badge(&frame, &session, "Alpha 2");
        assert!(b.hovered && b.selected && b.name.is_some());
        assert!(
            badge(&frame, &session, "Alpha 1").name.is_some(),
            "selected, and at most twelve"
        );
        assert!(badge(&frame, &session, "Bravo 1").name.is_none());
        let rings = frame.ground.iter().filter(|l| l.ink == Ink::White).count();
        assert_eq!(rings, 16, "the ring of what a click picks, on the ground");
        assert_eq!(frame.lines.len(), 2, "the group's spokes near");
        // An empty click clears, as before: on the ground under the top strip (a press on a
        // strip or on the band is the screen's, card 1).
        cursor(&mut gm, &mut session, [5.0, 40.0]);
        click(&mut gm, &mut session);
        assert!(gm.selection().is_empty());
    }

    #[test]
    fn badges_are_placed_in_a_fixed_order_and_the_cap_counts_what_it_leaves_out() {
        // 205 characters in a grid 8 m by 10 m apart, all in view from 150 m up.
        let mut w = world();
        let mut placed = 0;
        'rows: for row in 0..13 {
            for col in 0..16 {
                if placed == 205 {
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
        let (mut gm, mut session) = up(w, 150.0);
        tick(&mut gm, &mut session, 0.5);
        let frame = overlay(&gm, &session);
        assert_eq!(
            frame
                .badges
                .iter()
                .filter(|b| matches!(b.subject, Subject::Character(_)))
                .count(),
            MAX_BADGES
        );
        assert_eq!(gm.not_marked(), 9, "209 characters in view, 200 badges");
        assert_eq!(gm.overview_asks(), 1);
        assert_eq!(gm.badge_frame().not_marked, 9);
        // The order does not depend on the order the characters were listed in: the same
        // list the other way round lays out the same badges in the same places.
        let shown = session.current_world().clone();
        let reversed: Vec<EntityId> = gm.badges.in_view.iter().rev().copied().collect();
        let texts = session.texts();
        let a = gm.lay_out(&shown, &gm.badges.in_view, 0, SIZE, 1.0, &texts);
        let b = gm.lay_out(&shown, &reversed, 0, SIZE, 1.0, &texts);
        let subjects = |f: &OverlayFrame| {
            f.badges
                .iter()
                .map(|b| (b.subject.clone(), b.area.x.to_bits(), b.area.y.to_bits()))
                .collect::<Vec<_>>()
        };
        assert_eq!(subjects(&a), subjects(&b));
        // The hovered one first, the selected in their order, then the rest by distance.
        let (mut gm, mut session) = up(world(), 25.0);
        let (bravo1, bravo2) = (id_of(&session, "Bravo 1"), id_of(&session, "Bravo 2"));
        let _ = bravo1;
        gm.selection.set([EntityId(3), EntityId(1)]);
        tick(&mut gm, &mut session, 0.5);
        gm.badges.hover = Some(Subject::Character(bravo2.0));
        let frame = overlay(&gm, &session);
        let order: Vec<Subject> = frame.badges.iter().map(|b| b.subject.clone()).collect();
        assert_eq!(
            order,
            [
                Subject::Character(bravo2.0),
                Subject::Character(3),
                Subject::Character(1),
                Subject::Character(2),
                Subject::Group("alpha".into()),
            ],
            "the hovered one, the selected in their order, then by distance, then the group"
        );
        // The selected have their name line while they are at most twelve.
        assert!(badge(&frame, &session, "Alpha 1").name.is_some());
        assert!(badge(&frame, &session, "Alpha 2").name.is_none());
        assert!(
            badge(&frame, &session, "Bravo 2").name.is_some(),
            "the hovered one"
        );
        // Thirteen selected: only the hovered one keeps its name line.
        let mut w = world();
        for i in 0..9 {
            w.add_entity(EntityDraft {
                name: format!("M{i}"),
                position: [-24.0 + 4.0 * f64::from(i), 0.0, -12.0],
                components: vec![Component::Character(Character::default())],
                ..EntityDraft::default()
            })
            .unwrap();
        }
        let (mut gm, mut session) = up(w, 25.0);
        let all: Vec<EntityId> = session
            .current_world()
            .entities()
            .filter(|e| e.character().is_some())
            .map(|e| e.id)
            .collect();
        gm.selection.set(all);
        tick(&mut gm, &mut session, 0.5);
        gm.badges.hover = Some(Subject::Character(id_of(&session, "Alpha 1").0));
        let frame = overlay(&gm, &session);
        let named = frame
            .badges
            .iter()
            .filter(|b| b.name.is_some())
            .map(|b| b.subject.clone())
            .collect::<Vec<_>>();
        assert_eq!(
            named,
            [Subject::Character(1), Subject::Group("alpha".into())],
            "only the hovered one is named (a group's badge always says its name)"
        );
        // Hidden: nothing. Shown again: everything.
        gm.show_badges(false);
        assert!(overlay(&gm, &session).is_empty());
        assert!(!gm.badges_shown());
        gm.show_badges(true);
        assert_eq!(overlay(&gm, &session).badges.len(), 14);
    }

    /// The field with `count` characters of two sides on it, 2 m apart in rows of twenty
    /// round the middle, every tenth pair a group.
    fn crowd(count: usize) -> World {
        let mut world = World::new("Crowd", 1);
        world.terrain = Some(Terrain {
            size_m: 400.0,
            cell_m: 1.0,
            source: TerrainSource::Flat { height_m: 0.0 },
            ..Default::default()
        });
        world.view.game_master = true;
        for i in 0..count {
            let (column, row) = ((i % 20) as f64, (i / 20) as f64);
            let at = [column * 2.0 - 19.0, 0.0, row * 2.0 - 16.0];
            let team = if i % 2 == 0 { "blue" } else { "red" };
            let tags: &[&str] = if i % 10 < 2 { &["group:alpha"] } else { &[] };
            world
                .add_entity(character(&format!("Man {i}"), at, team, tags))
                .unwrap();
        }
        world
    }

    /// The count gate (AGENTS.md rule 18): two seconds of the mode's frames over a crowd ask
    /// the simulation's perception nothing, walk the entities of the world not once, and read
    /// the rows of the badges laid out a bounded part at a frame; and every badge has its row.
    #[test]
    fn the_frames_over_a_crowd_cost_what_is_shown_and_not_the_square_of_the_characters() {
        for count in [60, 300] {
            let (mut gm, mut session) = up(crowd(count), 60.0);
            let walks = gamecraft_world::entity_walks();
            let sees = gamecraft_engine::sees_asked();
            for _ in 0..120 {
                tick(&mut gm, &mut session, 1.0 / 60.0);
            }
            let walks = gamecraft_world::entity_walks() - walks;
            let sees = gamecraft_engine::sees_asked() - sees;
            let (rows, most) = gm.badge_rows_asked();
            let drawn: Vec<EntityId> = gm
                .badge_frame()
                .badges
                .iter()
                .filter_map(|badge| match badge.subject {
                    Subject::Character(id) => Some(EntityId(id)),
                    Subject::Group(_) => None,
                })
                .collect();
            println!(
                "COUNT {count} characters, {} in view, {} badges of characters, 120 frames: \
                 {walks} walks over the entities, {sees} times perception asked, {} asks of \
                 {rows} rows, {most} rows at most in one frame",
                gm.badges.in_view.len(),
                drawn.len(),
                gm.overview_asks()
            );
            // What the badges asked once a second before 2026-12-25, for the record: one
            // `gm.overview` of the characters in view, each row with who it sees.
            let before = gamecraft_engine::sees_asked();
            let whole = session
                .run(
                    "gm.overview",
                    &json!({"near": [0.0, 0.0], "radius_m": 100.0}),
                )
                .unwrap();
            println!(
                "COUNT {count} characters: one gm.overview of them, as the badges asked once a \
                 second: {} rows, {} times perception asked",
                whole["characters"].as_array().unwrap().len(),
                gamecraft_engine::sees_asked() - before
            );
            assert!(drawn.len() >= 50, "the crowd is in view: {}", drawn.len());
            assert_eq!(sees, 0, "{count}: perception asked");
            assert_eq!(walks, 0, "{count}: walks over the entities");
            assert!(
                most <= BADGE_ROWS_A_FRAME,
                "{count}: {most} rows in one frame"
            );
            for id in &drawn {
                assert!(gm.badges.rows.contains_key(id), "{count}: no row of {id:?}");
            }
        }
    }

    #[test]
    fn the_scan_and_the_ask_come_once_a_second_and_count_what_is_left_out() {
        let (mut gm, mut session) = up(world(), 25.0);
        for _ in 0..61 {
            tick(&mut gm, &mut session, 1.0 / 60.0);
        }
        assert_eq!(
            gm.overview_asks(),
            2,
            "at the first frame and a second later"
        );
        for _ in 0..30 {
            tick(&mut gm, &mut session, 1.0 / 60.0);
        }
        assert_eq!(gm.overview_asks(), 2);
        for _ in 0..31 {
            tick(&mut gm, &mut session, 1.0 / 60.0);
        }
        assert_eq!(gm.overview_asks(), 3);
        // A query is not journaled: the asks changed nothing.
        assert!(
            !session
                .journal()
                .unwrap()
                .entries
                .iter()
                .any(|e| e.command == "gm.overview")
        );
        // Beyond the scan's cap the characters are counted, not looked at.
        let (mut gm, mut session) = up(world(), 25.0);
        tick(&mut gm, &mut session, 0.1);
        gm.badges.unscanned = 7;
        gm.badges.scanned_at_s = Some(gm.clock_s);
        tick(&mut gm, &mut session, 0.1);
        assert_eq!(gm.not_marked(), 7);
        // A restart forgets the characters and the rows; whether the badges are shown stays
        // as the player left it.
        gm.show_badges(false);
        gm.restart();
        assert!(gm.badge_frame().is_empty());
        assert!(!gm.badges_shown());
        assert_eq!(gm.state(), State::Playing);
        assert!(overlay(&gm, &session).is_empty());
        // Not a number: a size without one lays out nothing.
        let (mut gm, mut session) = up(world(), 25.0);
        tick(&mut gm, &mut session, 0.5);
        let texts = session.texts();
        let world = session.current_world();
        assert!(gm.overlay(world, [f64::NAN, 540.0], 1.0, &texts).is_empty());
        assert_eq!(gm.overlay(world, SIZE, 1.0, &texts).badges.len(), 5);
        // No player: the first team of the world is the player's side.
        gm.set_player(None);
        let frame = gm.overlay(world, SIZE, 1.0, &texts);
        assert_eq!(badge(&frame, &session, "Alpha 2").hue, Hue::Friend);
    }

    /// The screen's rectangles as the mode lays them out now ([`Gm::panels`]): the top
    /// strip, the bottom band, the catalog's and the left panel's.
    fn screen(gm: &Gm, session: &Session) -> Vec<Area> {
        let texts = session.texts();
        gm.panels(session.current_world(), SIZE, None, &texts)
            .unwrap()
            .panels
            .iter()
            .map(|p| p.area)
            .collect()
    }

    /// Where a character's head (its badge's anchor) is in the picture.
    fn head(gm: &Gm, session: &Session, id: EntityId) -> Option<[f32; 2]> {
        let world = session.current_world();
        let entity = world.entity(id)?;
        let mut plants = BTreeMap::new();
        let anchor = anchor_of(world, entity, &mut plants)?;
        let at = pick::pixel(&gm.camera()?, anchor, SIZE)?;
        Some([at[0] as f32, at[1] as f32])
    }

    #[test]
    fn no_badge_enters_the_screen_s_strips_or_panels() {
        // The screen of card 1 ([`Gm::panels`]: the top strip, the bottom band, the catalog
        // and the left panel) is painted over the badges, and a press on one of its
        // rectangles is the panel's ([`Gm::pointer_on_panel`]). So a badge never enters one:
        // it steps over it as over a badge, with its stem to its head, and one that finds no
        // room above it is counted, never drawn under the screen. Swept: from 25 m up, the
        // camera looks at the four at every pitch from straight down to nearly over their
        // heads, which brings them from above the middle to under the bottom band; from
        // 150 m up, looking down beside them, which brings them up to the top strip; with
        // nothing, the inspector, the world panel and the keys panel open. A fifth
        // character stands where the left panel hides it.
        let mut w = world();
        w.add_entity(character("Left", [-14.0, 0.0, 2.0], "red", &[]))
            .unwrap();
        let (mut gm, mut session) = up(w, 25.0);
        let four: Vec<EntityId> = ["Alpha 1", "Alpha 2", "Bravo 1", "Bravo 2"]
            .iter()
            .map(|name| id_of(&session, name))
            .collect();
        let left = id_of(&session, "Left");
        gm.selection.set(four.clone());
        tick(&mut gm, &mut session, 0.5);
        let command = |gm: &mut Gm, session: &mut Session, command: Command| {
            let mut ctx = Ctx {
                session,
                view: view(),
            };
            let _ = gm.handle(Event::Command(command), &mut ctx);
        };
        let look = |gm: &mut Gm, session: &mut Session, from: DVec3, at: DVec3| {
            gm.look_from(from, at);
            tick(gm, session, 1.1);
        };
        // What the sweep met, so the test is known to have seen each case: a head under the
        // bottom band, one just under or under the top strip, one under the left panel; and
        // a badge stepped out of the band, over its head.
        let (mut under_band, mut under_strip, mut under_panel, mut stepped) =
            (0usize, 0usize, 0usize, 0usize);
        let mut views = 0usize;
        let mut badges = 0usize;
        for opened in ["nothing", "inspector", "world", "keys"] {
            match opened {
                "inspector" | "world" => command(&mut gm, &mut session, Command::Panel),
                "keys" => command(&mut gm, &mut session, Command::Help),
                _ => {}
            }
            assert_eq!(
                (gm.panel(), gm.help_open()),
                match opened {
                    "inspector" => (crate::Panel::Inspector, false),
                    "world" => (crate::Panel::World, false),
                    "keys" => (crate::Panel::Closed, true),
                    _ => (crate::Panel::Closed, false),
                },
                "{opened}"
            );
            let mut poses: Vec<(DVec3, DVec3)> = Vec::new();
            for step in 0..=60 {
                poses.push((
                    DVec3::new(0.0, 25.0, 8.0),
                    DVec3::new(0.0, 0.0, 7.0 - f64::from(step) * 107.0 / 60.0),
                ));
            }
            for step in 0..=50 {
                let beside = 70.0 + f64::from(step) * 0.5;
                poses.push((
                    DVec3::new(0.0, 150.0, beside),
                    DVec3::new(0.01, 0.0, beside),
                ));
            }
            for (from, at) in poses {
                look(&mut gm, &mut session, from, at);
                views += 1;
                let areas = screen(&gm, &session);
                let band = areas
                    .iter()
                    .copied()
                    .find(|a| a.y + a.h >= SIZE[1] as f32 - 1.0)
                    .unwrap();
                let strip = areas.iter().copied().find(|a| a.y <= 0.0).unwrap();
                let side = areas
                    .iter()
                    .copied()
                    .filter(|a| *a != band && *a != strip)
                    .collect::<Vec<_>>();
                let frame = overlay(&gm, &session);
                badges += frame.badges.len();
                // The rule, whatever the view: no badge (its plate, what hangs under it and
                // the room a click has) shares a pixel with the screen.
                for b in &frame.badges {
                    for a in &areas {
                        assert!(
                            !overlaps(&b.hit, a),
                            "{opened}, from {from:?} at {at:?}: {b:?} enters {a:?}"
                        );
                    }
                }
                for &id in four.iter().chain([&left]) {
                    let Some(at) = head(&gm, &session, id) else {
                        continue;
                    };
                    if band.contains(at) {
                        under_band += 1;
                        // Out of the band, over its own head: the stem shows whose it is.
                        match frame.badge(&Subject::Character(id.0)) {
                            Some(b) => {
                                assert!(
                                    b.area.y + b.area.h <= band.y + EDGE_PX,
                                    "{opened}, from {from:?} at {at:?}: {b:?} under the band {band:?}"
                                );
                                assert!(b.head[1] >= band.y, "{b:?}");
                                stepped += 1;
                            }
                            None => assert!(frame.not_marked >= 1, "counted, not cut"),
                        }
                    }
                    if at[1] < strip.y + strip.h + 40.0 {
                        under_strip += 1;
                    }
                    if side.iter().any(|a| a.contains(at)) {
                        under_panel += 1;
                        // Under the left panel there is no room above it but over the top
                        // strip, which is out of the picture: counted, not drawn under it.
                        assert!(
                            frame.badge(&Subject::Character(id.0)).is_none(),
                            "{opened}, from {from:?} at {at:?}: drawn under {:?}",
                            side
                        );
                        assert!(frame.not_marked >= 1, "counted, not cut");
                    }
                }
            }
        }
        assert!(
            views == 4 * 112 && badges > 0,
            "{views} views, {badges} badges"
        );
        assert!(
            under_band > 0 && stepped > 0,
            "under the band: {under_band}, stepped: {stepped}"
        );
        assert!(under_strip > 0, "under the top strip: {under_strip}");
        assert!(under_panel > 0, "under the left panel: {under_panel}");
    }

    #[test]
    fn the_badges_come_at_the_first_frame_after_the_picture_has_a_size() {
        // The scan lists the characters in view with the picture's size, which the window
        // hands over with a cursor event. Until the mode has one nothing is in view: a frame
        // scans nothing, and without more that would stand for the second the scan waits.
        // When the size arrives, or changes, the next frame lists the characters again.
        let mut session = Session::new(world());
        session.run("sim.start", &json!({})).unwrap();
        let mut gm = Gm::new(true);
        let cursor = |gm: &mut Gm, session: &mut Session, at: [f64; 2], size: [f64; 2]| {
            let mut ctx = Ctx {
                session,
                view: view(),
            };
            let _ = gm.handle(
                Event::Cursor {
                    x: at[0],
                    y: at[1],
                    width: size[0],
                    height: size[1],
                },
                &mut ctx,
            );
        };
        {
            let mut ctx = Ctx {
                session: &mut session,
                view: view(),
            };
            let _ = gm.handle(Event::Command(Command::Toggle), &mut ctx);
        }
        assert_eq!(gm.state(), State::Camera);
        gm.look_from(DVec3::new(0.0, 25.0, 8.0), DVec3::new(0.0, 0.0, 0.0));
        tick(&mut gm, &mut session, 0.5);
        assert_eq!(
            gm.overview_asks(),
            0,
            "nothing asked while nothing is in view"
        );
        assert!(overlay(&gm, &session).is_empty(), "no picture, no badges");
        // The size arrives with the first cursor event: the next frame lays the badges out.
        cursor(&mut gm, &mut session, [0.0, 0.0], SIZE);
        tick(&mut gm, &mut session, 0.1);
        assert_eq!(
            overlay(&gm, &session).badges.len(),
            5,
            "four characters and a group, at once"
        );
        assert_eq!(gm.overview_asks(), 1);
        // Then the scan keeps its second.
        tick(&mut gm, &mut session, 0.5);
        assert_eq!(gm.overview_asks(), 1);
        cursor(&mut gm, &mut session, [10.0, 10.0], SIZE);
        tick(&mut gm, &mut session, 0.1);
        assert_eq!(gm.overview_asks(), 1, "the same size asks nothing");
        tick(&mut gm, &mut session, 0.6);
        assert_eq!(gm.overview_asks(), 2, "the second is up");
        // A new size: the window was made bigger or smaller; the next frame lists again.
        cursor(&mut gm, &mut session, [10.0, 10.0], [1280.0, 720.0]);
        tick(&mut gm, &mut session, 0.1);
        assert_eq!(
            gm.overview_asks(),
            3,
            "a new size lists the characters again"
        );
    }
}
