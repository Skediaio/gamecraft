//! Doors that open while the simulation runs (`docs/design/navigation.md`, *Doors*).
//!
//! A door is its entity's `door` component and the solid box that is its panel. **The
//! entity's pose in the document is the closed pose**; while the simulation runs the panel
//! turns about its hinge from there to the open angle over `open_s` seconds, and the
//! simulation writes the entity's pose in the running world every tick it moves, so walking,
//! rays, lines of sight, shots and the physics' fixed collider all meet the panel where it
//! stands. What it keeps of a door between the ticks is a [`DoorMind`]: the closed pose, the
//! panel, how far it has turned and where it is on its way to.
//!
//! A door moves because somebody asks it to ([`Sim::door_move`]): a character's `interact`
//! (a door is an interactable without the component, [`crate::events`]), a behaviour that
//! reached the door on its route ([`crate::behaviour`]) or a command (`door.open`,
//! `door.close`: the engine sets the component's `open`, and the panel follows it at the
//! take-over). A locked door is refused unless the one who tries holds its key
//! ([`gamecraft_world::check_move`]); a closing panel that would meet a character stops and
//! says who holds it ([`Sim::door_blocked_by`]); an opening panel pushes, as any solid does.
//! When the panel arrives the event `door_opened` or `door_closed` is raised for whoever set
//! it going. A character that holds the key of a locked door unlocks it as it opens it
//! (`door_unlocked`).
//!
//! **Doors that close** (`docs/design/navigation.md`, *Closing by itself* and *Closing
//! behind*). A door with `close_after_s` closes by itself that long after it stood open: the
//! same swing back, never on a character (it waits, saying who keeps it, until nobody stands
//! where the panel sweeps), and never before a behaviour that opened it on its way has passed
//! it and left the sweep, or went away ([`DoorMind::pass`]). A behaviour with `close_behind`
//! closes the door it opened on its way once it is through and clear ([`DoorMind::closes_by`]):
//! the event `door_closed` names it. The countdown, the opener waited for and who will close
//! are in the state hash, and only when there is one, so a world without keeps its hashes.
//!
//! **A world that is not running** (a document between two edits) has no swing, but its
//! queries meet a door that stands open where its panel stands open, as a simulation started
//! from it does at its first tick: the host poses the doors in a copy of the document
//! ([`doors_standing_open`], [`world_with_doors_standing`]) and reads that. The angle is
//! [`Door::standing_angle`], the one a simulation gives a door at its take-over, and the pose
//! [`Door::pose_from`]: the queries of a document and the running world cannot meet a panel
//! in two places. The document itself is never changed: its entity keeps the closed pose and
//! `open` says where the panel stands.

use gamecraft_math::Portable;
use gamecraft_world::{
    Disc, Door, DoorPose, DoorRefusal, DoorWant, EntityId, Panel, check_move, sweep_meets_from,
};

use crate::{EventKind, Sim, SimError, TICK_HZ};

/// What the simulation keeps of a door between the ticks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct DoorMind {
    /// The closed pose, as the document puts the entity.
    pub(crate) closed: DoorPose,
    /// The panel as its entity's `shape` gives it now.
    pub(crate) panel: Panel,
    /// How far the panel has turned from its closed pose, degrees.
    pub(crate) angle: f64,
    /// Where it is on its way to: 0 or the component's `swing_deg`.
    pub(crate) target: f64,
    /// Who set the swing under way, for the event when the panel arrives.
    pub(crate) asked_by: Option<EntityId>,
    /// The character a closing panel stopped for, in the last tick.
    pub(crate) held_by: Option<EntityId>,
    /// The door's `close_after_s` in whole ticks, as the mind armed it; `None` for a door
    /// that does not close by itself.
    pub(crate) close_ticks: Option<u64>,
    /// The tick at which the door is due to be asked closed by itself (`close_ticks` after it
    /// stood open), while it stands open and counts down.
    pub(crate) closes_at: Option<u64>,
    /// The behaviour that opened the door on its way and has not passed it yet: the door
    /// does not close before it is through and clear, or gone.
    pub(crate) pass: Option<Pass>,
    /// The opener with `close_behind`: it closes the door once it is through and clear of
    /// the sweep.
    pub(crate) closes_by: Option<EntityId>,
}

/// A behaviour that opened a door on its way, and the side of the doorway it is headed for:
/// the sign of the panel-frame z of the place it goes to (+1: the entity's back, -1: its
/// front). It has passed when its disc is wholly on that side of the closed panel's plane.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Pass {
    /// The character.
    pub(crate) who: EntityId,
    /// The side it is headed for, +1 or -1.
    pub(crate) far_side: f64,
}

/// What a behaviour asks of a door this tick: the door it reached on its route, and where
/// the way through it lands (behind the panel): the side the behaviour is headed for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct DoorAsk {
    /// The door.
    pub(crate) door: EntityId,
    /// Where its way lands, with the height of the ground there.
    pub(crate) landing: [f64; 3],
}

impl DoorMind {
    /// The mind of a door whose entity is where the document puts it, standing closed or
    /// open as its component says: at [`Door::standing_angle`], where the queries of the
    /// document meet it too.
    pub(crate) fn standing(open: bool, swing_deg: f64, closed: DoorPose, panel: Panel) -> DoorMind {
        let angle = Door::standing_angle(open, swing_deg);
        DoorMind {
            closed,
            panel,
            angle,
            target: angle,
            asked_by: None,
            held_by: None,
            close_ticks: None,
            closes_at: None,
            pass: None,
            closes_by: None,
        }
    }

    /// The mind of a door standing where the document puts it, as [`DoorMind::standing`],
    /// with the door's `close_after_s` (in ticks at `tick_hz`) and, when it stands open, its
    /// countdown from `tick`.
    pub(crate) fn taken_over(
        open: bool,
        swing_deg: f64,
        closed: DoorPose,
        panel: Panel,
        close_after_s: Option<f64>,
        tick: u64,
        tick_hz: u32,
    ) -> DoorMind {
        let mut mind = DoorMind::standing(open, swing_deg, closed, panel);
        mind.arm(close_after_s, open, tick, tick_hz);
        mind
    }

    /// Arms the door's countdown: with `close_after_s` the door takes that long, rounded up
    /// to whole ticks at `tick_hz`, to close by itself once it stood open; standing open at
    /// `from`, it is due then; otherwise nothing is due until it stands open. Without
    /// `close_after_s` the door does not close by itself.
    pub(crate) fn arm(&mut self, close_after_s: Option<f64>, open: bool, from: u64, tick_hz: u32) {
        let Some(seconds) = close_after_s.filter(|s| s.is_finite() && *s > 0.0) else {
            self.close_ticks = None;
            self.closes_at = None;
            return;
        };
        // As the world validates it: at least three ticks, at most an hour.
        let ticks = (seconds * f64::from(tick_hz)).ceil();
        self.close_ticks = Some(ticks as u64);
        self.closes_at = open.then(|| from.saturating_add(ticks as u64));
    }

    /// How long before the door is due to close by itself, seconds, at `tick`: `None` when
    /// no time is set; 0 once the time is up and the door waits for the way to be free.
    pub(crate) fn closes_in_s(&self, tick: u64) -> Option<f64> {
        let at = self.closes_at?;
        Some(at.saturating_sub(tick) as f64 / f64::from(TICK_HZ))
    }

    /// Whether the door will close by itself: its time is set, or a character closes it
    /// behind itself.
    pub(crate) fn closes_by_itself(&self) -> bool {
        self.close_ticks.is_some() || self.closes_by.is_some()
    }

    /// Nothing will close the door any more: it is closing, or was closed, by somebody.
    pub(crate) fn nothing_will_close(&mut self) {
        self.closes_at = None;
        self.closes_by = None;
        self.pass = None;
    }
}

/// The doors of `world`, a world that is not running, that stand open with the panel they
/// swing: their components say `open`, in id order. One walk of the entities, each looked at
/// as it comes. What [`world_with_doors_standing`] poses; a host that keeps the list follows
/// a change with [`door_stands_open`] on the entities it touched.
pub fn doors_standing_open(world: &gamecraft_world::World) -> Vec<EntityId> {
    world
        .entities()
        .filter(|e| stands_open(e))
        .map(|e| e.id)
        .collect()
}

/// Whether the entity `id` of `world`, a world that is not running, is a door that stands
/// open with the panel it swings ([`doors_standing_open`]): one entity looked at.
pub fn door_stands_open(world: &gamecraft_world::World, id: EntityId) -> bool {
    world.entity(id).is_some_and(stands_open)
}

/// A door whose component says `open`, with a panel to swing.
fn stands_open(entity: &gamecraft_world::Entity) -> bool {
    entity.door().is_some_and(|door| door.open) && gamecraft_world::Door::panel(entity).is_some()
}

/// `world`, a world that is not running, as its queries meet a door that stands open: a
/// copy in which every door among `doors` that stands open with a panel is where its panel
/// stands open
/// ([`Door::standing_pose`]), the pose a simulation gives it at its take-over and writes into
/// the running world ([`Door::standing_angle`], [`Door::pose_from`]). `None` when no door of
/// `doors` stands open with a panel: nothing is placed anywhere else, so the world itself is
/// read. The document data does not change: in `world` the entity keeps its closed pose and
/// `open` says where the panel stands. Derived data (AGENTS.md rule 2): never written into a
/// document, never in a hash.
pub fn world_with_doors_standing(
    world: &gamecraft_world::World,
    doors: &[EntityId],
) -> Option<gamecraft_world::World> {
    if !doors.iter().any(|&id| door_stands_open(world, id)) {
        return None;
    }
    let mut standing = world.clone();
    for &id in doors {
        // One of `doors` that stands closed in `world` keeps the document's pose.
        let Some(entity) = standing.entity(id) else {
            continue;
        };
        let Some(door) = entity.door().filter(|door| door.open) else {
            continue;
        };
        let Some(pose) = door.standing_pose(true, entity) else {
            continue;
        };
        if let Some(entity) = standing.entity_mut(id) {
            entity.position = pose.position;
            entity.rotation_y_deg = pose.rotation_y_deg;
        }
    }
    Some(standing)
}

/// A door of the running world as the last tick left it: what [`Sim::door`] gives.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DoorState {
    /// The entity.
    pub entity: EntityId,
    /// Whether it stands open or is on its way there (the component's `open`).
    pub open: bool,
    /// Whether it is locked.
    pub locked: bool,
    /// How far the panel has turned from its closed pose, degrees.
    pub angle_deg: f64,
    /// How far it turns when open, degrees.
    pub swing_deg: f64,
    /// How long the swing takes, seconds.
    pub open_s: f64,
    /// The key, when it has one.
    pub key: Option<EntityId>,
    /// The panel is on its way.
    pub on_the_way: bool,
    /// Who set the swing under way, while it is.
    pub asked_by: Option<EntityId>,
    /// The character a closing panel stopped for, in the last tick.
    pub held_by: Option<EntityId>,
    /// After how many seconds standing open the door closes by itself (the component's
    /// `close_after_s`); `None` when it does not.
    pub close_after_s: Option<f64>,
    /// How long before the door starts closing by itself, seconds, while it stands open with
    /// a time set (0: the time is up and it waits for the way to be free); `None` when
    /// nothing will close it by time.
    pub closes_in_s: Option<f64>,
    /// The character that opened the door on its way and will close it behind itself once it
    /// is through and clear of the sweep; `None` when no character will.
    pub closes_by: Option<EntityId>,
}

/// Marks the doors in the state hash.
const HASH_MARK_DOORS: u64 = 0xD005_D005_D005_D005;

/// Marks what will close the doors in the state hash ([`Sim::hash_doors`]).
const HASH_MARK_DOORS_CLOSING: u64 = 0xC105_E50E_D005_C105;

impl Sim {
    /// The doors of the running world, in id order.
    pub fn doors(&self) -> impl Iterator<Item = EntityId> + '_ {
        self.doors.keys().copied()
    }

    /// The door `id` as the last tick left it; `None` when the entity is no door.
    pub fn door(&self, id: EntityId) -> Option<DoorState> {
        let entity = self.world.entity(id)?;
        let door = entity.door()?;
        let mind = self.doors.get(&id)?;
        Some(DoorState {
            entity: id,
            open: door.open,
            locked: door.locked,
            angle_deg: mind.angle,
            swing_deg: door.swing_deg,
            open_s: door.open_s,
            key: door.key,
            on_the_way: mind.angle != mind.target,
            asked_by: mind.asked_by,
            held_by: mind.held_by,
            close_after_s: door.close_after_s,
            closes_in_s: mind.closes_in_s(self.tick),
            closes_by: mind.closes_by,
        })
    }

    /// The character a closing of door `id` would meet, from where its panel stands now to
    /// its closed pose: the lowest id first; `None` when nobody stands in its way or it is no
    /// door. A read: nothing changes.
    pub fn door_blocked_by(&self, id: EntityId) -> Option<EntityId> {
        let mind = self.doors.get(&id)?;
        let door = self.world.entity(id).and_then(|e| e.door())?;
        self.sweep_meets(door, mind, mind.angle, 0.0)
    }

    /// The first character (in id order) the panel of the door `door`, at the mind's closed
    /// pose, meets turning from `from_deg` to `to_deg`.
    pub(crate) fn sweep_meets(
        &self,
        door: &gamecraft_world::Door,
        mind: &DoorMind,
        from_deg: f64,
        to_deg: f64,
    ) -> Option<EntityId> {
        for &id in self.characters.iter() {
            let Some(entity) = self.world.entity(id) else {
                continue;
            };
            let Some(character) = entity.character() else {
                continue;
            };
            let posture = self.posture_or_default(id);
            // A body that fell is met along the box it lies in; one that lies without a
            // record (down without a `collapse` block, prone by will) along its capsule as
            // posed, on the ground it lies on (2026-12-28); one in a seat, as the disc at its
            // seat's base (its body stands up in the seat, down or not); one that stands, as
            // the disc at its feet.
            let discs = self.fallen_discs(id).unwrap_or_else(|| {
                let (a, b, radius) = posture.body_capsule(
                    entity.position,
                    entity.rotation_y_deg,
                    character,
                    crate::seats::place_of(&self.world, &self.bodies, id),
                );
                match lying_discs(a, b, radius, entity.position[1]) {
                    Some(discs) => discs,
                    None => vec![gamecraft_world::Disc {
                        centre: entity.position,
                        radius_m: character.radius_m,
                        height_m: posture.collider_height(character),
                    }],
                }
            });
            if discs.into_iter().any(|disc| {
                sweep_meets_from(door, &mind.closed, &mind.panel, from_deg, to_deg, disc)
            }) {
                return Some(id);
            }
        }
        None
    }

    /// The doors whose panel is on its swing.
    pub(crate) fn doors_moving(&self) -> impl Iterator<Item = EntityId> + '_ {
        self.doors
            .iter()
            .filter(|(_, mind)| mind.angle != mind.target)
            .map(|(id, _)| *id)
    }

    /// Puts every panel to rest at its closed pose in the running world, as the document
    /// puts it, with the component's `open` saying where it stands: what the engine keeps
    /// when a play stops (`sim.stop` with `keep`). The minds are untouched: a tick from here
    /// writes the swung pose again.
    pub fn put_doors_to_rest(&mut self) {
        let ids: Vec<EntityId> = self.doors.keys().copied().collect();
        for id in ids {
            let Some((door, mind)) = self
                .world
                .entity(id)
                .and_then(|e| Some((e.door().copied()?, self.doors.get(&id).copied()?)))
            else {
                continue;
            };
            if let Some(pose) = door.pose_from(&mind.closed, &mind.panel, 0.0)
                && let Some(entity) = self.world.entity_mut(id)
            {
                entity.position = pose.position;
                entity.rotation_y_deg = pose.rotation_y_deg;
            }
        }
    }

    /// Hands out `kind` with the next events, as between the ticks: for a host that knows
    /// of something the triggers wait for and the ticks do not raise (a command that refused
    /// a character's try of a locked door). The event is the host's to make true.
    pub fn raise(&mut self, kind: EventKind) {
        self.push_event(self.tick, kind);
    }

    /// How many things placed since the last tick by a rule nested in a rule wait to be said
    /// ([`EventKind::Spawned`], a `depth` above 1): what a host bounds the answers to arrivals
    /// by.
    pub fn answered_arrivals(&self) -> usize {
        self.events
            .iter()
            .filter(|event| matches!(event.kind, EventKind::Spawned { depth, .. } if depth > 1))
            .count()
    }

    /// Notes that `who` (a character, or the game master: `None`) set the swing of door `id`
    /// under way: the event when the panel arrives names them. For the engine's `door.open`
    /// and `door.close`, which set the component's `open` themselves.
    pub fn door_asked_by(&mut self, id: EntityId, who: Option<EntityId>) {
        if who.is_some_and(|w| !self.bodies.contains_key(&w)) {
            return;
        }
        if let Some(mind) = self.doors.get_mut(&id) {
            mind.asked_by = who;
        }
    }

    /// Makes door `door` do `want` as the character `who` tries it from where it stands: a
    /// door `who` does not reach, or a locked door without the key, is refused with the
    /// sentence (for a locked door the event `door_locked_refused` says so too); a locked
    /// door is unlocked by the key holder that opens it (`door_unlocked`); a door that
    /// is already where `want` puts it does nothing. The panel swings from the next tick on;
    /// who asked is kept for the event when it arrives.
    pub fn door_move(
        &mut self,
        who: EntityId,
        door: EntityId,
        want: DoorWant,
    ) -> Result<(), SimError> {
        let Some(entity) = self.world.entity(door) else {
            return Err(not_a_door(door));
        };
        let Some(component) = entity.door() else {
            return Err(not_a_door(door));
        };
        let key = component.key;
        let locked = component.locked;
        let want = want.resolves_to(component.open);
        if let Err(why) = check_move(&self.world, door, Some(who), want) {
            if why == (DoorRefusal::Locked { key }) {
                self.push_event(
                    self.tick.saturating_add(1),
                    EventKind::DoorLockedRefused {
                        who: Some(who),
                        target: door,
                    },
                );
            }
            return Err(refused(door, why));
        }
        // A key holder unlocks the door as it opens it: from here on it is a door like any
        // other, until door.lock.
        if locked && want == DoorWant::Open {
            if let Some(component) = self.world.entity_mut(door).and_then(|e| e.door_mut()) {
                component.locked = false;
            }
            self.push_event(
                self.tick.saturating_add(1),
                EventKind::DoorUnlocked {
                    who: Some(who),
                    target: door,
                },
            );
        }
        self.set_door_target(door, want, Some(who));
        Ok(())
    }

    /// Sets where the panel of door `door` is on its way to ([`DoorWant::Open`]: its swing;
    /// [`DoorWant::Close`]: 0), with the component's `open` as the document shows it, and who
    /// asked.
    fn set_door_target(&mut self, door: EntityId, want: DoorWant, who: Option<EntityId>) {
        let open = want == DoorWant::Open;
        let swing = self
            .world
            .entity(door)
            .and_then(|e| e.door())
            .map_or(0.0, |d| d.swing_deg);
        if let Some(component) = self.world.entity_mut(door).and_then(|e| e.door_mut()) {
            component.open = open;
        }
        if let Some(mind) = self.doors.get_mut(&door) {
            mind.target = Door::standing_angle(open, swing);
            mind.asked_by = who;
            mind.held_by = None;
            if !open {
                mind.nothing_will_close();
            }
        }
    }

    /// The asks of the behaviours this tick: each character opens the door it reached on its
    /// route. A refusal is the event's to say (a locked door: `door_locked_refused`; a key
    /// holder unlocks instead); the stretch is blocked when the landing is not reached in
    /// time, as for any link. A door that closes by itself waits for the behaviour until it
    /// passed, and one with `close_behind` is closed by it behind itself.
    fn open_asked_doors(&mut self) {
        let asks: Vec<(EntityId, DoorAsk)> = self.door_asks.iter().map(|(a, b)| (*a, *b)).collect();
        self.door_asks.clear();
        for (who, ask) in asks {
            if self.door_move(who, ask.door, DoorWant::Open).is_err() {
                continue;
            }
            let habit = self
                .world
                .entity(who)
                .and_then(|e| e.behaviour())
                .is_some_and(|b| b.close_behind);
            let Some(mind) = self.doors.get_mut(&ask.door) else {
                continue;
            };
            if habit {
                mind.closes_by = Some(who);
            }
            if habit || mind.closes_by_itself() {
                mind.pass = Some(Pass {
                    who,
                    far_side: side_of(&mind.closed, ask.landing),
                });
            }
        }
    }

    /// Swings every door on its way a tick further, before the characters move: the asks of
    /// the behaviours first. A panel that would close on a character stays where it is and
    /// the character is said ([`DoorMind::held_by`]); an opening panel pushes, as any solid
    /// does. Where the panel stands is written into the running world, and its solid and its
    /// fixed collider follow. The event of an arrival is raised for who asked.
    pub(crate) fn swing_doors(&mut self) {
        self.open_asked_doors();
        let ids: Vec<EntityId> = self.doors.keys().copied().collect();
        for id in ids {
            let Some(mind) = self.doors.get(&id) else {
                continue;
            };
            if mind.angle == mind.target {
                // Standing open: a door that will close by itself does so now when its time
                // is up and the way is free; one just asked closes, and swings at once.
                let due =
                    mind.closes_at.is_some() || mind.closes_by.is_some() || mind.pass.is_some();
                if !due || !self.close_when_due(id) {
                    continue;
                }
            }
            let Some(mind) = self.doors.get(&id) else {
                continue;
            };
            let Some(door) = self.world.entity(id).and_then(|e| e.door()).copied() else {
                continue;
            };
            // A tick's turn: the swing over its seconds, never a number that is not finite.
            let per_tick = if door.open_s > 0.0 {
                door.swing_deg / (door.open_s * f64::from(TICK_HZ))
            } else {
                0.0
            };
            if !per_tick.is_finite() || per_tick == 0.0 {
                continue;
            }
            let step = if mind.target > mind.angle {
                per_tick.abs()
            } else {
                -per_tick.abs()
            };
            let mut next = mind.angle + step;
            if (step > 0.0 && next > mind.target) || (step < 0.0 && next < mind.target) {
                next = mind.target;
            }
            // On its way to the closed pose, whichever way the swing turns: a negative swing
            // closes while its angle rises.
            let closing = mind.target == 0.0;
            if closing && let Some(holder) = self.sweep_meets(&door, mind, mind.angle, next) {
                if let Some(mind) = self.doors.get_mut(&id) {
                    mind.held_by = Some(holder);
                }
                continue;
            }
            let arrived = next == mind.target;
            let who = mind.asked_by;
            let event = arrived.then_some(if next == 0.0 {
                EventKind::DoorClosed { who, target: id }
            } else {
                EventKind::DoorOpened { who, target: id }
            });
            let pose = door.pose_from(&mind.closed, &mind.panel, next);
            let stepping = self.tick.saturating_add(1);
            if let Some(mind) = self.doors.get_mut(&id) {
                mind.held_by = None;
                mind.angle = next;
                if arrived {
                    mind.asked_by = None;
                    if next == 0.0 {
                        mind.nothing_will_close();
                    } else if let Some(ticks) = mind.close_ticks {
                        // Open from this tick on: the countdown starts here.
                        mind.closes_at = Some(stepping.saturating_add(ticks));
                    }
                }
            }
            self.write_door(id, pose);
            if let Some(event) = event {
                self.push_event(self.tick.saturating_add(1), event);
            }
        }
    }

    /// A door standing open that will close by itself: whether it was just asked closed, by
    /// the character that closes it behind itself or by its own time (the panel then swings
    /// from this tick on). It waits, and says who keeps it ([`DoorMind::held_by`]), while a
    /// character stands where the panel sweeps; its own time also waits for the behaviour
    /// that opened it on its way until it passed ([`DoorMind::pass`]), and a behaviour that
    /// cannot pass anymore (gone or down) or went away from the door is waited for no longer.
    fn close_when_due(&mut self, id: EntityId) -> bool {
        let Some((door, mind)) = self
            .world
            .entity(id)
            .and_then(|e| Some((e.door().copied()?, self.doors.get(&id).copied()?)))
        else {
            return false;
        };
        if mind.angle != mind.target || mind.target == 0.0 {
            return false;
        }
        if let Some(pass) = mind.pass {
            match self.opener_passed(&door, &mind, pass) {
                Some(false) => return false,
                Some(true) => {
                    if let Some(mind) = self.doors.get_mut(&id) {
                        mind.pass = None;
                    }
                }
                None => {
                    if let Some(mind) = self.doors.get_mut(&id) {
                        mind.pass = None;
                        if mind.closes_by == Some(pass.who) {
                            mind.closes_by = None;
                        }
                    }
                }
            }
        }
        let Some(mind) = self.doors.get(&id).copied() else {
            return false;
        };
        let by = if mind.closes_by.is_some() {
            mind.closes_by
        } else if mind.closes_at.is_some_and(|at| self.tick >= at) {
            None
        } else {
            return false;
        };
        if let Some(holder) = self.sweep_meets(&door, &mind, mind.angle, 0.0) {
            if let Some(mind) = self.doors.get_mut(&id) {
                mind.held_by = Some(holder);
            }
            return false;
        }
        self.set_door_target(id, DoorWant::Close, by);
        true
    }

    /// Whether the behaviour `pass` that opened the door on its way has passed it: `Some`
    /// once its disc is wholly on the far side of the closed panel's plane and out of the
    /// sweep of the closing panel, `Some(false)` while it is not there yet and still near the
    /// door (within [`gamecraft_world::limits::DOOR_REACH_M`] of its closed pose), and `None`
    /// when it is waited for no longer: gone from the world, down, or went away.
    fn opener_passed(
        &self,
        door: &gamecraft_world::Door,
        mind: &DoorMind,
        pass: Pass,
    ) -> Option<bool> {
        let entity = self.world.entity(pass.who)?;
        let character = entity.character()?;
        let [dx, _, dz] = [
            entity.position[0] - mind.closed.position[0],
            0.0,
            entity.position[2] - mind.closed.position[2],
        ];
        let away = (dx * dx + dz * dz).sqrt() > gamecraft_world::limits::DOOR_REACH_M;
        if entity.is_down() || away {
            return None;
        }
        let posture = self.posture_or_default(pass.who);
        let disc = gamecraft_world::Disc {
            centre: entity.position,
            radius_m: character.radius_m,
            height_m: posture.collider_height(character),
        };
        let across = across_of(&mind.closed, entity.position) * pass.far_side;
        let through = across >= character.radius_m + mind.panel.thickness_m / 2.0;
        Some(through && !sweep_meets_from(door, &mind.closed, &mind.panel, mind.angle, 0.0, disc))
    }

    /// Writes where the panel of door `id` stands into the running world, and brings its
    /// solid and its fixed collider along.
    fn write_door(&mut self, id: EntityId, pose: Option<DoorPose>) {
        let Some(pose) = pose else {
            return;
        };
        if let Some(entity) = self.world.entity_mut(id) {
            entity.position = pose.position;
            entity.rotation_y_deg = pose.rotation_y_deg;
        }
        self.solids.set_door(&self.world, id);
        self.move_door_collider(id);
    }

    /// Puts the fixed collider of door `id`, when the physics holds one, where its panel
    /// stands in the running world.
    fn move_door_collider(&mut self, id: EntityId) {
        if self.physics.kind(id) != Some(crate::physics::Kind::Fixed) {
            return;
        }
        let fixed = self
            .world
            .entity(id)
            .and_then(|e| crate::colliders::fixed(&self.world, e, self.heights.as_deref()));
        if let Some(crate::colliders::Fixed::Shape { pose, .. }) = fixed {
            let _ = self.physics.move_fixed(id, pose);
        }
    }

    /// Brings the minds of the doors from the running world (`before`) to `world`, the world
    /// taken over: a door whose entity is where it was keeps its swing and follows the
    /// component's `open`; a door that moved, turned or was made stands where its component
    /// says, and its pose in `world` is written where its panel is, before anything else
    /// reads the world. With `touched` only those entities are looked at; without, every one
    /// is, and the minds of the doors that left go.
    pub(crate) fn sync_doors(
        &mut self,
        before: Option<&gamecraft_world::World>,
        touched: Option<&[EntityId]>,
        world: &mut gamecraft_world::World,
    ) {
        let ids: Vec<EntityId> = match touched {
            Some(touched) => touched.to_vec(),
            None => world.entities().map(|e| e.id).collect(),
        };
        if touched.is_none() {
            self.doors
                .retain(|id, _| world.entity(*id).is_some_and(|e| e.door().is_some()));
        }
        for id in ids {
            let Some((door, panel, pose_now)) = world.entity(id).and_then(|e| {
                Some((
                    e.door().copied()?,
                    gamecraft_world::Door::panel(e)?,
                    gamecraft_world::Door::closed_of(e),
                ))
            }) else {
                self.doors.remove(&id);
                continue;
            };
            let same_place = before.and_then(|b| b.entity(id)).is_some_and(|old| {
                old.door().is_some()
                    && old.position == pose_now.position
                    && old.rotation_y_deg == pose_now.rotation_y_deg
            });
            let kept = same_place && self.doors.contains_key(&id);
            if kept {
                if let Some(mind) = self.doors.get_mut(&id) {
                    mind.panel = panel;
                    mind.target = Door::standing_angle(door.open, door.swing_deg);
                    if !door.open {
                        // Closed by the change: whatever would have closed it is moot.
                        mind.nothing_will_close();
                    }
                    let ticks = door.close_after_ticks(TICK_HZ);
                    if ticks != mind.close_ticks {
                        // Another time: the countdown starts again from now for a door that
                        // stands open; one on its way arms when it arrives.
                        mind.close_ticks = ticks;
                        mind.closes_at = ticks
                            .filter(|_| {
                                door.open && mind.angle == mind.target && mind.target != 0.0
                            })
                            .map(|n| self.tick.saturating_add(n));
                    }
                }
            } else {
                let mind = DoorMind::taken_over(
                    door.open,
                    door.swing_deg,
                    pose_now,
                    panel,
                    door.close_after_s,
                    self.tick,
                    TICK_HZ,
                );
                self.doors.insert(id, mind);
            }
            let Some(mind) = self.doors.get(&id) else {
                continue;
            };
            if let Some(pose) = door.pose_from(&mind.closed, &mind.panel, mind.angle)
                && let Some(entity) = world.entity_mut(id)
            {
                entity.position = pose.position;
                entity.rotation_y_deg = pose.rotation_y_deg;
            }
        }
        self.door_asks
            .retain(|who, ask| self.bodies.contains_key(who) && self.doors.contains_key(&ask.door));
    }

    /// Gives every door its solid where its panel stands, and takes the solid of a door that
    /// is none anymore away: after the solids were renewed for the world taken over.
    pub(crate) fn sync_door_solids(&mut self, world: &gamecraft_world::World) {
        let ids: Vec<EntityId> = self.doors.keys().copied().collect();
        self.solids.retain_doors(&ids);
        for id in ids {
            self.solids.set_door(world, id);
        }
    }

    /// Puts the fixed colliders of the doors where their panels stand: after the physics took
    /// over the world, which made a new door's collider where the panel was written.
    pub(crate) fn move_door_colliders(&mut self) {
        let ids: Vec<EntityId> = self.doors.keys().copied().collect();
        for id in ids {
            self.move_door_collider(id);
        }
    }

    /// The doors in the state hash: the closed pose of each, where its panel is and where it
    /// is on its way to, who asked and who holds it, in id order. Nothing when there are
    /// none. The component itself is in the running world's text, and the pose the ticks
    /// write is left out of it ([`crate::still`]).
    pub(crate) fn hash_doors(&self, hasher: &mut gamecraft_math::StateHasher) {
        if self.doors.is_empty() {
            return;
        }
        hasher.write_u64(HASH_MARK_DOORS);
        hasher.write_u64(self.doors.len() as u64);
        for (id, mind) in &self.doors {
            hasher.write_u64(id.0);
            for v in mind.closed.position {
                hasher.write_f64(v);
            }
            hasher.write_f64(mind.closed.rotation_y_deg);
            hasher.write_f64(mind.angle);
            hasher.write_f64(mind.target);
            hasher.write_u64(mind.asked_by.map_or(u64::MAX, |w| w.0));
            hasher.write_u64(mind.held_by.map_or(u64::MAX, |w| w.0));
        }
        // What will close a door, after the doors: only while some door has a countdown, an
        // opener it waits for or one that closes it behind itself, so a world without keeps
        // every hash. In id order: the door, the tick it is due, who closes it behind
        // itself, and the opener it waits for with the side it is headed for.
        let closing: Vec<(&EntityId, &DoorMind)> = self
            .doors
            .iter()
            .filter(|(_, m)| m.closes_at.is_some() || m.closes_by.is_some() || m.pass.is_some())
            .collect();
        if closing.is_empty() {
            return;
        }
        hasher.write_u64(HASH_MARK_DOORS_CLOSING);
        hasher.write_u64(closing.len() as u64);
        for (id, mind) in closing {
            let id = *id;
            hasher.write_u64(id.0);
            hasher.write_u64(mind.closes_at.unwrap_or(u64::MAX));
            hasher.write_u64(mind.closes_by.map_or(u64::MAX, |w| w.0));
            match mind.pass {
                None => hasher.write_u64(u64::MAX),
                Some(pass) => {
                    hasher.write_u64(pass.who.0);
                    hasher.write_f64(pass.far_side);
                }
            }
        }
    }
}

/// Where the point lies through the door, in the panel's own frame (its z, the entity's
/// back positive), in metres.
fn across_of(closed: &DoorPose, point: [f64; 3]) -> f64 {
    let (sin, cos) = gamecraft_math::deg_to_rad(closed.rotation_y_deg).psin_cos();
    let (dx, dz) = (point[0] - closed.position[0], point[2] - closed.position[2]);
    dx * sin + dz * cos
}

/// The side of the doorway the point lies on: +1 (the entity's back) or -1 (its front); a
/// point in the plane of the closed panel counts as the back.
fn side_of(closed: &DoorPose, point: [f64; 3]) -> f64 {
    if across_of(closed, point) >= 0.0 {
        1.0
    } else {
        -1.0
    }
}

/// The error of a door that is none.
fn not_a_door(door: EntityId) -> SimError {
    SimError::Door(format!("no entity {door} of the running world is a door"))
}

/// The sweep of a door meets a body that lies along the axis `a`-`b` of its capsule, `radius`
/// wide, as it meets a standing one: as discs along the axis, a radius apart at most, each as
/// tall as the capsule is thick, from the ground under it to its top. `None` for a body that
/// stands (its axis is more up than along: the disc at its feet is what the sweep meets) or a
/// capsule with no width.
pub(crate) fn lying_discs(a: [f64; 3], b: [f64; 3], radius: f64, feet: f64) -> Option<Vec<Disc>> {
    let d = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let length = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    if !(length.is_finite() && radius.is_finite() && radius > 0.0 && length > 0.0)
        || d[1].abs() > 0.5 * length
    {
        return None;
    }
    // A disc every radius at most (a diameter apart they touched in a point only, and a panel
    // could come at the body between two: review 3): together they cover the capsule, however
    // the panel comes at it.
    let count = (length / radius).ceil().clamp(1.0, 64.0) as usize;
    let mut discs = Vec::with_capacity(count + 1);
    for n in 0..=count {
        let k = n as f64 / count as f64;
        let at = [a[0] + d[0] * k, a[1] + d[1] * k, a[2] + d[2] * k];
        // The disc's feet are the ground under it, at most a radius below the axis.
        let ground = at[1] - radius;
        discs.push(Disc {
            centre: [at[0], ground.max(feet), at[2]],
            radius_m: radius,
            height_m: at[1] + radius - ground.max(feet),
        });
    }
    Some(discs)
}

/// The error of a refusal for a character's try.
fn refused(door: EntityId, why: DoorRefusal) -> SimError {
    let why = match why {
        DoorRefusal::NotADoor(id) => return not_a_door(id),
        DoorRefusal::NotACharacter(id) => {
            format!("entity {id} is not a character of the running world")
        }
        DoorRefusal::OutOfReach => {
            "the character is further from the door than an interactable's reach (2 m)".to_owned()
        }
        DoorRefusal::Locked { key } => match key {
            Some(key) => {
                format!("the door is locked and the character does not hold its key, item {key}")
            }
            None => "the door is locked and nothing unlocks it but door.unlock".to_owned(),
        },
    };
    SimError::Door(format!("door {door} does not move: {why}"))
}

#[cfg(test)]
mod tests {
    use super::lying_discs;

    /// A body that lies is discs along its axis, each as thick as the capsule, a radius apart
    /// at most: a diameter apart they touched in a point only, and a panel could come at the
    /// body between two of them. One that stands is none of them.
    #[test]
    fn a_body_that_lies_is_discs_a_radius_apart_along_its_axis() {
        let on_its_side = lying_discs([0.0, 0.3, 0.0], [0.0, 0.3, -1.2], 0.3, 0.0).unwrap();
        assert_eq!(on_its_side[0].centre, [0.0, 0.0, 0.0]);
        assert_eq!(
            on_its_side.last().unwrap().centre,
            [0.0, 0.0, -1.2],
            "from the foot end to the head end"
        );
        for pair in on_its_side.windows(2) {
            let d = [
                pair[1].centre[0] - pair[0].centre[0],
                pair[1].centre[1] - pair[0].centre[1],
                pair[1].centre[2] - pair[0].centre[2],
            ];
            let apart = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
            assert!(
                apart <= 0.3 + 1e-9,
                "{apart} m apart: a panel comes at the body between them"
            );
        }
        for disc in &on_its_side {
            assert_eq!((disc.radius_m, disc.height_m), (0.3, 0.6));
        }
        let prone = lying_discs([0.0, 0.18, 0.0], [0.0, 0.18, -0.84], 0.18, 0.0).unwrap();
        assert_eq!(prone.last().unwrap().centre, [0.0, 0.0, -0.84]);
        assert_eq!(prone[0].height_m, 0.36);
        assert!(
            lying_discs([0.0, 0.3, 0.0], [0.0, 1.5, 0.0], 0.3, 0.0).is_none(),
            "standing"
        );
        assert!(
            lying_discs([0.0; 3], [0.0; 3], 0.3, 0.0).is_none(),
            "no length"
        );
        assert!(
            lying_discs([0.0; 3], [0.0, 0.0, -1.2], 0.0, 0.0).is_none(),
            "no width"
        );
        assert!(
            lying_discs([f64::NAN, 0.3, 0.0], [0.0, 0.3, -1.2], 0.3, 0.0).is_none(),
            "not finite"
        );
    }
}
