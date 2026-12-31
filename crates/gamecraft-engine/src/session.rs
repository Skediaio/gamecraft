//! The session: the document, the running simulation, the command registry and the history.
//!
//! Modelled on VisionCraft's `crates/visioncraft-core/src/session.rs` (MIT): commands are
//! registered with their spec and checked against it before the handler runs, a World command
//! runs on a copy and the previous document is one undo step (snapshot undo, limit 100), and a
//! transaction makes several commands one step or none. The copies share their entities
//! (`gamecraft-world`'s entity map), so a copy, a snapshot and the check of a change cost
//! O(log n) in the number of entities, not O(n). Adapted: handlers are `fn` pointers of
//! three kinds (by [`Scope`]), and a session has two states, editing and playing.

use crate::error::{CommandError, bad, failed};
use crate::journal::{
    CHECKPOINT_TICKS, How, Journal, JournalEnd, JournalEntry, MAX_JOURNAL_ENTRIES,
    MAX_JOURNAL_READS, RecordRead, hash_text,
};
use crate::nav_cmds::{NavSlot, Source};
use crate::params::Params;
use crate::rollback::{PeerPacket, Rollback, RollbackSettings};
use crate::spec::{CommandSpec, Scope, nearest};
use crate::triggers::PlayLog;
use crate::walk;
use gamecraft_sim::PlantSpecies;
use gamecraft_sim::Sim;
use gamecraft_sim::SpatialIndex;
use gamecraft_world::{
    EntityId, Ground, HeightField, Heightmap, Measure, ModelBounds, ModelBox, ModelCollider,
    ModelDecomposition, ModelHulls, ModelMeshes, Socket, World, WorldError,
};
use serde_json::Value;
use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::{Arc, Mutex};

/// Most undo steps kept.
pub const UNDO_LIMIT: usize = 100;

/// One step of the history: the document as it was before a change, and the commands that
/// made that change, in their order: one, or all of a transaction's (an atomic batch). What
/// `edit.undo` and `edit.redo` answer with ([`History`]).
#[derive(Clone)]
struct UndoStep {
    world: World,
    by: Vec<Arc<str>>,
}

/// What `edit.undo` or `edit.redo` did ([`Session::take_back`], [`Session::do_again`]).
pub(crate) struct History {
    /// How many changes went: taken back, or done again.
    pub steps: usize,
    /// The commands that made them, in the order they went: one per change, or all of a
    /// transaction's for its one step.
    pub changes: Vec<String>,
}

/// The error of the history with the name of the session's own method in front, as
/// [`Session::undo`] and [`Session::redo`] tell it (`undo: there is nothing to undo`); the
/// commands' errors get their id in front from [`Session::run`].
fn named(what: &str, error: CommandError) -> CommandError {
    match error {
        CommandError::Failed(m) => failed(format!("{what}: {m}")),
        CommandError::BadParams(m) => bad(format!("{what}: {m}")),
        other => other,
    }
}

/// Most turns a turn-based world keeps for `sim.undo` (`docs/design/turns.md`): the
/// simulation as it stood at the end of each of its last ticks. The state the run started
/// from stays as the oldest, so the number kept always leads back to it or further.
pub const TURN_HISTORY_LIMIT: usize = 256;

/// A clock, in milliseconds: what a host hands the session ([`Session::set_clock`]) to time
/// what it derives. The engine has no clock of its own (AGENTS.md rule 9: nothing below L4
/// reads one), so an answer's `ms` is null until a host gives one.
pub type Clock = fn() -> f64;

/// The world a World command edits: a copy of the target world, the world it was copied from
/// and the ground of that world.
pub struct Edit<'a> {
    /// The copy; the handler changes it. The session validates it afterwards.
    pub world: World,
    /// The world `world` was copied from, before the command.
    pub(crate) before: &'a World,
    /// The ground of the world before the command (`None` without terrain); its fields are
    /// shared with the session's.
    ground: Option<Ground>,
    /// The ground the handler built for the new world, so the session need not build it
    /// again.
    pub(crate) built: Option<Ground>,
    /// Whether the world is a running one, which has no history.
    playing: bool,
    /// The tick the running simulation is at, `None` while the document is edited: what a
    /// command that takes time ([`Edit::tick`]) counts from.
    tick: Option<u64>,
    /// What the handler asks to run once the command succeeded and the document or the
    /// running world took its change ([`Edit::after`]). It borrows nothing of the handler's
    /// own, so `edit` is dropped before the session changes.
    pub(crate) after: Option<After>,
    /// The simulation, read only, while the world is a running one: what a handler asks of
    /// the running state before it changes anything.
    live: Option<&'a Sim>,
    /// The session as it is before the command, for a rule a query answers too
    /// ([`Session::placement`]).
    pub(crate) session: &'a Session,
    /// The plant species of the session ([`Session::plant_species`]): what a handler that
    /// fells a plant must know of it.
    plants: Arc<BTreeMap<String, PlantSpecies>>,
    /// Events of the running world the command raises even when it fails
    /// ([`Edit::raise_even_when_failed`]).
    raise: Vec<gamecraft_sim::EventKind>,
    /// What the command placed in the running world, to say once it is there
    /// ([`Edit::arrived`]).
    pub(crate) arrival: Option<gamecraft_sim::EventKind>,
    /// How many rules in a row led to the command: 0 outside a rule.
    pub(crate) rule_depth: usize,
}

impl Edit<'_> {
    /// The ground height at `x`, `z` of the world before the command; an error that says why
    /// when there is no ground there (no terrain, or outside it).
    pub fn ground(&self, x: f64, z: f64) -> Result<f64, CommandError> {
        if self.world.terrain.is_none() {
            return Err(failed(format!(
                "there is no ground at [{x}, {z}]: the world has no terrain; add one with \
                 terrain.set"
            )));
        }
        let Some(field) = self.ground.as_ref().map(|g| g.field.as_ref()) else {
            if self
                .world
                .terrain
                .as_ref()
                .is_some_and(|t| t.needs_samples())
            {
                return Err(failed(format!(
                    "there is no ground at [{x}, {z}]: the terrain's heightmap has no samples \
                     yet; the host hands them over (terrain.import over gamecraft-cli)"
                )));
            }
            return Err(failed(format!(
                "there is no ground at [{x}, {z}]: the terrain could not be built"
            )));
        };
        field.height_at(x, z).ok_or_else(|| {
            let [x0, z0] = field.min();
            let [x1, z1] = field.max();
            failed(format!(
                "there is no ground at [{x}, {z}]: it is outside the terrain, which spans x \
                 from {x0} to {x1} and z from {z0} to {z1}"
            ))
        })
    }

    /// The ground height at `x`, `z`, `None` where there is none.
    pub fn ground_or_none(&self, x: f64, z: f64) -> Option<f64> {
        self.world.terrain.as_ref()?;
        self.ground.as_ref()?.field.height_at(x, z)
    }

    /// The ground of the world before the command, to rebuild from in place
    /// (`gamecraft_world::World::rebuild_ground`); `None` without terrain.
    pub(crate) fn ground_before(&self) -> Option<&Ground> {
        self.ground.as_ref()
    }

    /// The world to change and the ground before the soil layer of the world before the
    /// command (`gamecraft_world::Ground::firm`, the ground itself where none is kept):
    /// borrowed apart, so a command changes the one while it reads the other. `None` without
    /// a ground.
    pub(crate) fn world_and_firm(&mut self) -> (&mut World, Option<&HeightField>) {
        let firm = self
            .ground
            .as_ref()
            .map(|g| g.firm.as_deref().unwrap_or(&g.field));
        (&mut self.world, firm)
    }

    /// Whether the command edits a running world: its changes cannot be undone, since a
    /// running world has no history; otherwise the document is the one being edited.
    pub fn is_playing(&self) -> bool {
        self.playing
    }

    /// The tick the running simulation has reached; `None` while the document is edited.
    pub fn tick(&self) -> Option<u64> {
        self.tick
    }

    /// The simulation, read only, while the world is a running one; `None` while the
    /// document is edited.
    pub fn simulation(&self) -> Option<&Sim> {
        self.live
    }

    /// Every species of the plant library the session knows ([`Session::plant_species`]):
    /// what a plant's trunk is, to fell it.
    pub(crate) fn plant_species(&self) -> Arc<BTreeMap<String, PlantSpecies>> {
        Arc::clone(&self.plants)
    }

    /// Asks that the running simulation hands out `kind` with its next events, also when
    /// the command fails: for a character's try the command refuses, which a trigger waits
    /// to hear of (a locked door). Nothing is raised without a simulation.
    pub fn raise_even_when_failed(&mut self, kind: gamecraft_sim::EventKind) {
        self.raise.push(kind);
    }
}

impl Edit<'_> {
    /// Asks that `f` runs after the command succeeded and its world was taken over, with the
    /// answer to complete and the session as it is then (while playing: with the simulation).
    /// For what only the session can know after the change, such as the routes the engine
    /// planned over the navigation mesh for the characters an order moved. Nothing runs when
    /// the command fails. `f` borrows nothing of the handler: what it needs it owns.
    pub fn after(&mut self, f: impl FnOnce(&mut Value, &mut Session) + 'static) {
        self.after = Some(Box::new(f));
    }
}

/// A World handler: changes the copy in `edit`.
pub type WorldFn = fn(&mut Edit<'_>, Params<'_>) -> Result<Value, CommandError>;
/// A Query handler: reads the session.
pub type QueryFn = fn(&Session, Params<'_>) -> Result<Value, CommandError>;
/// A Play handler: works on the session's play state.
pub type PlayFn = fn(&mut Session, Params<'_>) -> Result<Value, CommandError>;

/// A command's handler, by scope.
#[derive(Clone, Copy)]
pub enum Handler {
    /// Changes the document, or the running world while playing.
    World(WorldFn),
    /// Reads only.
    Query(QueryFn),
    /// Starts, stops, steps or feeds the simulation.
    Play(PlayFn),
}

impl Handler {
    /// The scope this kind of handler belongs to.
    pub fn scope(self) -> Scope {
        match self {
            Handler::World(_) => Scope::World,
            Handler::Query(_) => Scope::Query,
            Handler::Play(_) => Scope::Play,
        }
    }
}

/// One command of a module's `SPECS`: how to build its spec, and its handler.
pub struct Registration {
    /// Builds the spec.
    pub spec: fn() -> CommandSpec,
    /// Runs the command.
    pub handler: Handler,
}

/// Every command module's list. A new module of commands is one more line here.
const MODULES: &[&[Registration]] = &[
    crate::world_cmds::SPECS,
    crate::runoff_cmds::SPECS,
    crate::clock_cmds::SPECS,
    crate::record_cmds::SPECS,
    crate::report_cmds::SPECS,
    crate::view_cmds::SPECS,
    crate::camera_cmds::SPECS,
    crate::entity_cmds::SPECS,
    crate::play_cmds::SPECS,
    crate::edit_cmds::SPECS,
    crate::combat_cmds::SPECS,
    crate::projectile_cmds::SPECS,
    crate::debug_cmds::SPECS,
    crate::parts_cmds::SPECS,
    crate::inspect_cmds::SPECS,
    crate::find_cmds::SPECS,
    crate::geometry_cmds::SPECS,
    crate::physics_cmds::SPECS,
    crate::aim_cmds::SPECS,
    crate::catalog_cmds::SPECS,
    crate::scatter_cmds::SPECS,
    crate::scenario_cmds::SPECS,
    crate::script_cmds::SPECS,
    crate::sound_cmds::SPECS,
    crate::burst_cmds::SPECS,
    crate::network_cmds::SPECS,
    crate::effect_cmds::SPECS,
    crate::audio_cmds::SPECS,
    crate::music_cmds::SPECS,
    crate::ambience_cmds::SPECS,
    crate::engine_sound_cmds::SPECS,
    crate::collapse_cmds::SPECS,
    crate::tool_sound_cmds::SPECS,
    crate::timer_cmds::SPECS,
    crate::anim_cmds::SPECS,
    crate::prefab_cmds::SPECS,
    crate::prefab_picture_cmds::SPECS,
    crate::journal_cmds::SPECS,
    crate::save_cmds::SPECS,
    crate::locale_cmds::SPECS,
    crate::gm_cmds::SPECS,
    crate::gm_characters_cmds::SPECS,
    crate::placement_cmds::SPECS,
    crate::plan_cmds::SPECS,
    crate::order_queue::SPECS,
    crate::gm_group_cmds::SPECS,
    crate::ai_cmds::SPECS,
    crate::task_cmds::SPECS,
    crate::team_cmds::SPECS,
    crate::side_cmds::SPECS,
    crate::terrain_cmds::SPECS,
    crate::soil_cmds::SPECS,
    crate::road_cmds::SPECS,
    crate::road_junction_cmds::SPECS,
    crate::marking_cmds::SPECS,
    crate::water_cmds::SPECS,
    crate::attachment_cmds::SPECS,
    crate::terrain_bake_cmds::SPECS,
    crate::nav_cmds::SPECS,
    crate::body_cmds::SPECS,
    crate::throw_cmds::SPECS,
    crate::drag_cmds::SPECS,
    crate::treat_cmds::SPECS,
    crate::joint_cmds::SPECS,
    crate::tool_cmds::SPECS,
    crate::actuator_cmds::SPECS,
    crate::vehicle_cmds::SPECS,
    crate::park_cmds::SPECS,
    crate::right_cmds::SPECS,
    crate::mount_cmds::SPECS,
    crate::seat_cmds::SPECS,
    crate::door_cmds::SPECS,
    crate::felling_cmds::SPECS,
    crate::plate_cmds::SPECS,
    crate::material_cmds::SPECS,
    crate::expr_cmds::SPECS,
    crate::inventory_cmds::SPECS,
    crate::hud_cmds::SPECS,
    crate::ui_cmds::SPECS,
    crate::menu_cmds::SPECS,
    crate::graph_cmds::SPECS,
    crate::sprites_cmds::SPECS,
];

/// The spec and scope of the built-in command `name`, without a session (for checking the
/// commands inside a trigger's `do`).
pub(crate) fn registered(name: &str) -> Option<(CommandSpec, Scope)> {
    MODULES.iter().flat_map(|m| m.iter()).find_map(|r| {
        let spec = (r.spec)();
        (spec.name == name).then(|| (spec, r.handler.scope()))
    })
}

/// The ids of every built-in command.
pub(crate) fn registered_names() -> Vec<String> {
    MODULES
        .iter()
        .flat_map(|m| m.iter())
        .map(|r| (r.spec)().name)
        .collect()
}

#[derive(Clone)]
struct Command {
    spec: CommandSpec,
    handler: Handler,
}

/// The ground of a world, with the world it was built from. The ground follows from the
/// terrain and the roads that flatten it (`gamecraft_world::ground`), so the world it was
/// built from stands for both: a copy shares the world's entities, and comparing is work in
/// proportion to what changed.
#[derive(Clone)]
struct HeightCache {
    from: Option<World>,
    ground: Option<Ground>,
}

impl HeightCache {
    /// The ground of `world`, built (`None` without a terrain, or when it cannot be built).
    fn for_world(world: &World) -> HeightCache {
        HeightCache::with_ground(world, world.build_ground().ok().flatten())
    }

    /// `ground` as the ground of `world`.
    fn with_ground(world: &World, ground: Option<Ground>) -> HeightCache {
        HeightCache {
            from: world.terrain.as_ref().map(|_| world.clone()),
            ground,
        }
    }

    /// The height field of the ground.
    fn field(&self) -> Option<&HeightField> {
        self.ground.as_ref().map(|g| g.field.as_ref())
    }

    /// Whether the field is the ground of `world`: that world follows from the same terrain
    /// and the same flattening roads as the one it was built from.
    fn is_ground_of(&self, world: &World) -> bool {
        match &self.from {
            Some(from) => from.same_ground(world),
            None => world.terrain.is_none(),
        }
    }
}

/// What the session keeps of the document for its queries and its pictures while nothing
/// plays ([`Session::with_query_world`], [`Session::picture_world`]): the document as its
/// queries read it and its spatial index, made for the document `base` and brought up to date
/// for the entities a change touched. Derived data (AGENTS.md rule 2): never written into the
/// document, never in a hash. Kept behind an `Arc` by the session, so that a copy of the
/// session (a client's predictor, every tick) copies a pointer; the first of the copies that
/// needs it changed makes its own.
#[derive(Clone)]
struct DocumentQueries {
    /// The document both were made for (a copy: it shares the document's entities).
    base: World,
    /// The document as its queries and its pictures read it: a copy in which every door that
    /// stands open is where its panel stands open
    /// ([`gamecraft_sim::world_with_doors_standing`]), as a simulation started from the
    /// document shows it at its first tick. `None` while no door stands open: the document
    /// itself is read, and nothing is copied.
    standing: Option<World>,
    /// The doors of the document that stand open, in id order: what `standing` poses.
    open: Vec<EntityId>,
    /// The spatial index of the world the queries read: empty until the first query asks for
    /// it ([`DocumentQueries::build_index`]), because a picture needs the world alone.
    index: SpatialIndex,
    /// Whether `index` was made.
    indexed: bool,
    /// The water areas and the characters of the document, gathered for the first question that
    /// asks for them ([`Session::with_document_gathered`]) and let go when the document changes.
    gathered: Option<Gathered>,
    /// The revision of the session's document this was made for or last brought to
    /// ([`Session::revision`]) and how often the session had let go what it kept of the
    /// document by then ([`Session::stale_marks`]): while both are the session's, this is that
    /// of the document, said in constant time ([`Self::up_to_date`]: a picture asks with every
    /// frame).
    revision: u64,
    marks: u64,
}

/// What a question of the document asks of every entity and no index holds
/// ([`Session::with_document_gathered`]).
#[derive(Clone, Default)]
pub(crate) struct Gathered {
    /// The water areas, in id order of their entities.
    pub(crate) waters: Vec<gamecraft_world::WaterArea>,
    /// The characters, in id order.
    pub(crate) characters: Vec<EntityId>,
}

impl Gathered {
    /// Those of `world`: one walk of it.
    fn of(world: &World) -> Gathered {
        Gathered {
            waters: gamecraft_world::water_areas(world),
            characters: world
                .entities()
                .filter(|e| e.character().is_some())
                .map(|e| e.id)
                .collect(),
        }
    }
}

impl DocumentQueries {
    /// Made for `document`: its doors that stand open, and the document as its queries and its
    /// pictures read it (one walk). The index is made by [`Self::build_index`].
    fn build(document: &World, revision: u64, marks: u64) -> DocumentQueries {
        let open = gamecraft_sim::doors_standing_open(document);
        let standing = gamecraft_sim::world_with_doors_standing(document, &open);
        DocumentQueries {
            base: document.clone(),
            standing,
            open,
            index: SpatialIndex::new(),
            indexed: false,
            gathered: None,
            revision,
            marks,
        }
    }

    /// The world the queries and the pictures read, the document `document` itself while no
    /// door of it stands open.
    fn read<'a>(&'a self, document: &'a World) -> &'a World {
        self.standing.as_ref().unwrap_or(document)
    }

    /// Makes the index of the world the queries read if it was not made yet: the first query
    /// asks for it, and from then on [`Self::follow`] keeps it up to date. One walk.
    fn build_index(&mut self, document: &World, plants: Arc<BTreeMap<String, PlantSpecies>>) {
        if !self.indexed {
            self.index = SpatialIndex::build_with_plants(self.read(document), plants);
            self.indexed = true;
        }
    }

    /// Whether this was made for, or last brought to, the document of `session`: its revision
    /// and its stale marks are the session's. The document changes its revision with every
    /// command, undo, redo and replaced document, and the session counts every other change of
    /// it ([`Session::perception_stale`]: a host's handing over of the samples and of what a
    /// model's colliders are, a failed transaction, a run that starts), so the two together say
    /// it without looking at the document.
    fn up_to_date(&self, session: &Session) -> bool {
        self.revision == session.revision && self.marks == session.stale_marks
    }

    /// Brings it from the document it was made for to `document`: the doors that stand open
    /// are followed through the entities the change touched (looked at one by one when they
    /// can be, [`World::changes_since`]), the standing document is made again only while one
    /// stands open, and the index, once it is made, is brought up to date as it was
    /// ([`SpatialIndex::update`]).
    fn follow(
        &mut self,
        document: &World,
        plants: Arc<BTreeMap<String, PlantSpecies>>,
        revision: u64,
        marks: u64,
    ) {
        let Some(changes) = document.changes_since(&self.base) else {
            // Every entity must be looked at: made again, and the index with it once it was
            // made, so an index that exists is always one of the world the queries read.
            let indexed = self.indexed;
            *self = DocumentQueries::build(document, revision, marks);
            if indexed {
                self.build_index(document, plants);
            }
            return;
        };
        let touched: BTreeSet<EntityId> = changes.touched().into_iter().collect();
        if !touched.is_empty() {
            self.open.retain(|id| !touched.contains(id));
            self.open.extend(
                touched
                    .iter()
                    .copied()
                    .filter(|&id| gamecraft_sim::door_stands_open(document, id)),
            );
            self.open.sort_unstable();
        }
        self.gathered = None;
        let before = self.standing.take();
        self.standing = gamecraft_sim::world_with_doors_standing(document, &self.open);
        if self.indexed {
            let after = self.standing.as_ref().unwrap_or(document);
            match &before {
                Some(before) => self.index.update(before, after),
                None => self.index.update(&self.base, after),
            }
        }
        self.base = document.clone();
        self.revision = revision;
        self.marks = marks;
    }
}

/// The document as the simulation sees it while nothing plays
/// ([`Session::perception_world`]): a simulation of the document, built for an answer that
/// reads the simulation's own perception (`gm.sight`), with the revision of the document it
/// was built from. Shared, so a copy of the session (a client's, every tick) does not copy it.
#[derive(Clone)]
struct Perception {
    /// The revision of the document it was built from ([`Session::revision`]).
    revision: u64,
    sim: Arc<Sim>,
}

/// The shapes and models of the document, gathered as a cover question while nothing plays
/// gathers them ([`Session::cover_world`]), with the revision of the document they were
/// gathered from. Shared, so a copy of the session (a client's, every tick) does not copy
/// them.
#[derive(Clone)]
struct Cover {
    /// The revision of the document they were gathered from ([`Session::revision`]).
    revision: u64,
    world: Arc<gamecraft_sim::cover::CoverWorld>,
}

/// What a World handler asks to run once the session took its change ([`Edit::after`]): it
/// completes the answer with what only the session knows then, and may tell the simulation
/// something of the change (who asked for a door's swing, for the event when it arrives).
pub(crate) type After = Box<dyn FnOnce(&mut Value, &mut Session) + 'static>;

/// A world being edited and, while playing, a simulation of it. Every action is a command.
///
/// **Editing**: World commands change the document; each change is one undo step.
/// **Playing** (after `sim.start`): the simulation runs on a copy of the document; World
/// commands change that running world and leave the document untouched; `sim.stop` throws
/// the running world away or, with `keep`, makes it the document as one undo step.
#[derive(Clone)]
pub struct Session {
    document: World,
    live: Option<Sim>,
    /// The start of `live` while it is run in slices ([`crate::starting`]).
    pub(crate) starting: Option<Box<crate::starting::Starting>>,
    commands: BTreeMap<String, Command>,
    undo: VecDeque<UndoStep>,
    redo: Vec<UndoStep>,
    /// The command whose handler runs, the innermost, and the number of its run: the change
    /// of the document it makes is named by it in the history.
    running: Option<(u64, Arc<str>)>,
    /// How many commands ran, the outermost and the nested: the number of the one that runs.
    runs: u64,
    /// The commands that changed the document inside the running transaction, in their
    /// order: what its one step is named by. A command is in it once, however often it set
    /// the document.
    transaction_by: Vec<Arc<str>>,
    /// The run that put the last command in `transaction_by`.
    noted_run: Option<u64>,
    revision: u64,
    view_revision: u64,
    resume_revision: u64,
    /// How often [`Session::perception_stale`] ran. With [`Session::revision`] it says in
    /// constant time whether what the session keeps of the document
    /// ([`DocumentQueries`]) is that of the document it was made for: a picture asks with
    /// every frame it draws while nothing plays.
    stale_marks: u64,
    heights: HeightCache,
    in_transaction: bool,
    /// `replace_document` ran inside the current transaction: the history is cleared when it
    /// succeeds.
    cleared_in_transaction: bool,
    /// What the scenario keeps while playing: messages, trigger errors, variables changed
    /// since the last step.
    play: PlayLog,
    /// The number the next message shown gets (`triggers::Message::seq`), from 1. It belongs to
    /// the session, not to the play log, so a `sim.start`, a `sim.load` or a new document
    /// never gives a number again: a host that asks [`Session::messages_since`] keeps the
    /// newest it was given.
    message_seq: u64,
    /// The turns of a turn-based world ([`crate::play_cmds`], `docs/design/turns.md`): the
    /// states `sim.undo` can give back, oldest first: the simulation as it stood when the run
    /// started, then as it stood at the end of each of its last ticks (at most
    /// [`TURN_HISTORY_LIMIT`] ends; the oldest end goes first). Empty while editing and in a
    /// world that steps by the clock. Shared with the copies a transaction keeps of the
    /// session ([`Session::transaction`]), copied only when one of them changes it.
    turns: Arc<VecDeque<Sim>>,
    /// The state of this host as a peer of a session of peers (`crate::rollback`,
    /// `docs/design/rollback.md`): the snapshots of its last ticks, the input records by tick
    /// and what it knows of the other peers. `None` while editing, while playing alone and
    /// once `sim.stop` ends the run. Outside the world, the state hash and the journal: a
    /// snapshot is derived state, never a document.
    pub(crate) rollback: Option<crate::rollback::Rollback>,
    /// The journal of the current simulation, or of the last one until the next `sim.start`.
    journal: Option<Journal>,
    /// Whether the journal records the state hash after each entry (default). Off, an entry
    /// has a `hash` only once in `CHECKPOINT_TICKS` ticks, and the journal's `final` is worked
    /// out when it is read or saved: the hash walks every entity that has health, which a
    /// window stepping every frame cannot afford.
    journal_hashes: bool,
    /// The most entries one journal (one epoch) records ([`Session::set_journal_cap`]).
    journal_cap: usize,
    /// The most reads of records one journal keeps
    /// ([`Session::set_record_reads_cap`]).
    record_reads_cap: usize,
    /// The journal a `sim.start` inside the running transaction replaced, to put back when
    /// the transaction fails.
    journal_stash: Option<Option<Journal>>,
    /// How deep [`Session::run`] is nested (a trigger's commands run inside a step): only
    /// the outermost command is recorded in the journal.
    depth: u32,
    /// The last world a World command left behind, which passed validation: a command on
    /// this very world checks only what it changed (`World::validate_change`). Shares its
    /// entities with the world it copies. While playing it is not what the check starts from:
    /// the running world is, which is valid of itself.
    validated: Option<World>,
    /// How many entities the last World command checked.
    checked_entities: usize,
    /// How many times this session built that simulation ([`Session::perception_builds`]).
    perception_builds: Cell<u64>,
    /// How many times this session gathered the shapes and models of the document for a
    /// cover question while nothing plays ([`Session::cover_builds`]).
    cover_builds: Cell<u64>,
    /// The shapes and models of the document for `query.cover` while nothing plays
    /// ([`Session::cover_world`]), gathered by the first question that asks for them and let
    /// go when the document changes under them or a host hands over what they read, as the
    /// simulation of the document is ([`Session::perception_stale`]). `None` until one asks.
    /// Derived data: never in the document, never hashed. Shared, so a copy of the session
    /// does not copy them.
    cover: RefCell<Option<Cover>>,
    /// The document as its queries and its pictures read it, and its spatial index, while
    /// nothing plays ([`DocumentQueries`]): the document is made the first time a query or a
    /// picture needs it, the index the first time a query does, and both are brought up to
    /// date for the entities a change touched. `None` until then. While playing the
    /// simulation's own world and index are used. Shared, so a copy of the session does not
    /// copy it; the first copy that needs it changed makes its own.
    document_queries: RefCell<Option<Arc<DocumentQueries>>>,
    /// The document as the simulation sees it while nothing plays
    /// ([`Session::perception_world`]): a simulation of the document for the answers that
    /// read the simulation's own perception (`gm.sight`), built by the first question that
    /// asks for it and let go when the document changes under it or a run starts. `None`
    /// until one asks. Derived data: never in the document, never hashed. Shared, so a copy
    /// of the session does not copy it.
    perception: RefCell<Option<Perception>>,
    /// Every species of the plant library ([`gamecraft_sim::PlantSpecies`]): what the
    /// document's index is built with, so the queries that hit plants (`plants: true`) find
    /// them and a line of sight's visibility counts their leaves, and what a simulation is
    /// given when it starts. The engine knows the library; the world does not.
    plants: Arc<BTreeMap<String, PlantSpecies>>,
    /// The navigation mesh of the current world: the world it was made for, the tiles per
    /// agent (`gamecraft_nav::NavCache`) and the water areas. Brought up to date for the
    /// entities and the terrain an edit touched when a `nav.` command asks for it, as the
    /// index is; built tile by tile, on demand. `None` until then. Derived data: never in the
    /// document, never hashed.
    nav: RefCell<Option<NavSlot>>,
    /// The host's clock, for the `ms` of what the session derives.
    clock: Option<Clock>,
    /// The HUD profiles, the choice and the key names: the window's, outside the world, the
    /// hash and the journal (`hud_cmds`).
    pub(crate) hud: crate::hud_cmds::Setup,
    /// The menus of the open project, the engine's own under the packs': a host's, outside
    /// the world, the hash and the journal (`menu`).
    pub(crate) menus: gamecraft_project::menu::Catalog,
    /// The loading screens of the open project, the engine's own `default` under the packs':
    /// a host's, outside the world, the hash and the journal (`loading`).
    pub(crate) loading: gamecraft_project::loading::Catalog,
    /// The state machines the packs give, beside the engine's own locomotion and behaviour
    /// graphs: a host's, outside the world and the hash; a run's journal keeps those it began
    /// with (`graph_cmds`).
    pub(crate) graphs: crate::graph_cmds::Setup,
    pub(crate) debug: RefCell<crate::debug_cmds::DebugDraw>,
    /// What music plays and the fades of the buses under way: the session's, outside the
    /// world, the hash and the journal (`mixer`), because a listener's ears are not the world.
    pub(crate) mixer: RefCell<crate::mixer::Mixer>,
    /// The open screen of the window (the inventory screen) and its layout: the window's,
    /// outside the world, the hash and the journal (`ui_cmds`).
    pub(crate) ui: crate::ui_cmds::Screen,
    /// The language files, the language in use and the player's settings: the player's own,
    /// outside the world, the hash and the journal (`locale_cmds`).
    pub(crate) locale: crate::locale_cmds::Locale,
    /// The records of the player's runs beside the world: the player's own, outside the
    /// document, the hash and the journal (`record_cmds`).
    pub(crate) records: crate::record_cmds::Records,
    /// How a script's read of a record is answered while a command runs
    /// ([`crate::journal::RecordGate`]): kept for the journal entry of a recorded command,
    /// answered from the run's reads in a replay, else the store's. Shared with every host
    /// the expressions of the command are evaluated against; a copy of the session shares
    /// it until its next command makes it its own.
    record_gate: Arc<Mutex<crate::journal::RecordGate>>,
    /// Whether every tick is noted for [`Self::gaits`] ([`Self::keep_gaits`]).
    keeps_gaits: bool,
    /// Whether the running simulation's falls are given ([`Session::set_falls_given`]): kept
    /// over a start again.
    falls_given: bool,
}

/// What a transaction remembers of the journal: its length, end, truncation and count of reads.
type JournalMark = Option<(
    usize,
    Option<JournalEnd>,
    bool,
    Option<crate::journal::CutShort>,
    usize,
)>;

impl Session {
    /// A session editing `world`, with the built-in commands registered.
    pub fn new(world: World) -> Session {
        let mut commands = BTreeMap::new();
        for module in MODULES {
            for registration in module.iter() {
                let mut spec = (registration.spec)();
                // The handler decides what the command can touch, so it decides the scope.
                spec.scope = registration.handler.scope();
                commands.insert(
                    spec.name.clone(),
                    Command {
                        spec,
                        handler: registration.handler,
                    },
                );
            }
        }
        Session {
            heights: HeightCache::for_world(&world),
            document: world,
            live: None,
            starting: None,
            commands,
            undo: VecDeque::new(),
            redo: Vec::new(),
            running: None,
            runs: 0,
            transaction_by: Vec::new(),
            noted_run: None,
            revision: 0,
            view_revision: 0,
            resume_revision: 0,
            stale_marks: 0,
            in_transaction: false,
            cleared_in_transaction: false,
            play: PlayLog::new(),
            message_seq: 0,
            turns: Arc::default(),
            rollback: None,
            journal: None,
            journal_hashes: true,
            journal_cap: MAX_JOURNAL_ENTRIES,
            record_reads_cap: MAX_JOURNAL_READS,
            journal_stash: None,
            depth: 0,
            validated: None,
            checked_entities: 0,
            perception_builds: Cell::new(0),
            cover_builds: Cell::new(0),
            cover: RefCell::new(None),
            document_queries: RefCell::new(None),
            perception: RefCell::new(None),
            plants: Arc::new(crate::plants::species_table()),
            nav: RefCell::new(None),
            clock: None,
            hud: crate::hud_cmds::Setup::default(),
            menus: gamecraft_project::menu::Catalog::engine(),
            loading: gamecraft_project::loading::Catalog::engine(),
            graphs: crate::graph_cmds::Setup::default(),
            debug: RefCell::default(),
            mixer: RefCell::default(),
            ui: crate::ui_cmds::Screen::default(),
            locale: crate::locale_cmds::Locale::default(),
            records: crate::record_cmds::Records::default(),
            record_gate: Arc::default(),
            keeps_gaits: false,
            falls_given: false,
        }
    }

    /// Hands over a clock, in milliseconds ([`Clock`]); the `ms` of `nav.build`, `nav.path`
    /// and `nav.info` are null until a host does.
    pub fn set_clock(&mut self, clock: Option<Clock>) {
        self.clock = clock.filter(|c| c().is_finite());
    }

    /// The clock a host handed over, if any.
    pub fn clock(&self) -> Option<Clock> {
        self.clock
    }

    /// Milliseconds between two readings of the clock, to a tenth; `None` without a clock.
    pub(crate) fn elapsed_ms(clock: Option<Clock>, started: f64) -> Option<f64> {
        clock.map(|c| ((c() - started) * 10.0).round() / 10.0)
    }

    /// Brings the navigation mesh up to date with the current world and hands its source to
    /// `f`: the tiles it asks for are built as needed, for the agent `f` names.
    pub(crate) fn with_nav<R>(&self, f: impl FnOnce(&mut Source<'_>) -> R) -> R {
        let current = self.current_world();
        let started = self.clock.map_or(0.0, |c| c());
        let mut slot = self.nav.borrow_mut();
        let slot = slot.get_or_insert_with(|| NavSlot::new(current.clone()));
        crate::nav_cmds::sync_nav(slot, current, self.ground_is_levelled());
        self.with_index(|index| {
            let mut source = Source {
                world: current,
                heights: self.current_heights(),
                index,
                slot,
                key: None,
                clock: self.clock,
                started,
                built: 0,
                extra: Vec::new(),
                rebuilt: BTreeMap::new(),
            };
            f(&mut source)
        })
    }

    /// Whether roads flatten the ground of [`Session::current_world`]: the terrain's own
    /// field is kept beside the ground only then ([`gamecraft_world::Ground::natural`]). What
    /// the mesh asks before it looks for the roads a sculpt edit moves.
    fn ground_is_levelled(&self) -> bool {
        let natural = match &self.live {
            Some(sim) => sim.ground().and_then(|g| g.natural),
            None => self.heights.ground.as_ref().and_then(|g| g.natural.clone()),
        };
        natural.is_some()
    }

    /// The derived data a host handed over changed without the document: every tile is stale.
    fn nav_stale(&mut self) {
        if let Some(slot) = self.nav.get_mut() {
            slot.cache.mark_all_dirty();
            slot.water_stale = true;
            slot.edits = slot.edits.wrapping_add(1);
        }
    }

    /// Every species of the plant library, for the simulation the session starts
    /// ([`gamecraft_sim::Sim::set_plant_species`]).
    pub(crate) fn plant_species(&self) -> Arc<BTreeMap<String, PlantSpecies>> {
        Arc::clone(&self.plants)
    }

    /// Plans again the routes of characters that walk the navigation mesh, after the running
    /// world changed or the simulation started (`walk::sync_walks`), and puts every behaviour
    /// on the graph it names (`graph_cmds::sync_behaviour_graphs`).
    fn sync_walks(&mut self) {
        walk::sync_walks(self);
        crate::graph_cmds::sync_behaviour_graphs(self);
    }

    /// Runs `f` with the spatial index of the current world: the simulation's while playing,
    /// else the document's, made the first time a query needs it and brought up to date for
    /// the entities a change touched since ([`Session::with_query_world`]). The index is
    /// never written into the document.
    pub(crate) fn with_index<R>(&self, f: impl FnOnce(&SpatialIndex) -> R) -> R {
        self.with_query_world(|_, index| f(index))
    }

    /// Runs `f` with the world the queries of the current world read and that world's
    /// spatial index: the running world and its index while playing; while nothing plays,
    /// **the document as its queries read it** and the index of that. The document poses the
    /// panel of a door at its closed pose, always, and says with `open` where it stands; a
    /// simulation swings it there, and the queries of the document meet it there too, or the
    /// answers of a document and of a running world would not be the same around such a door
    /// (AGENTS.md rule 6; `docs/decisions.md`, 2026-12-22). So while a door of the document
    /// stands open the world handed to `f` is a copy in which every door that stands open is
    /// where its panel stands open, by the pose a simulation gives it at its take-over
    /// ([`gamecraft_sim::world_with_doors_standing`]); while none does it is the document
    /// itself. The copy is made the first time a query or a picture needs it
    /// ([`Session::picture_world`] hands it to the pictures), the index the first time a query
    /// does, and both are brought up to date for the entities a change touched. Nothing of it
    /// is written into the document: `entity.get` and `world.inspect` answer the document's
    /// own pose, the closed one, as the door component says they do.
    ///
    /// Public for a host that casts rays of its own for a picture (the window's feet on the
    /// ground): it asks here, so it has the index whether a world plays or not.
    pub fn with_query_world<R>(&self, f: impl FnOnce(&World, &SpatialIndex) -> R) -> R {
        match &self.live {
            Some(sim) => f(sim.world(), sim.index()),
            None => self.with_document_queries(|world, index| f(world, index)),
        }
    }

    /// [`Session::with_query_world`] for the document alone, whether a world plays or not:
    /// what the session keeps for the document's queries ([`DocumentQueries`]), made the first
    /// time a query or a picture needs it and brought up to date with the document when that
    /// changed ([`DocumentQueries::up_to_date`]), and its index made for the first query that
    /// needs it.
    fn with_document_queries<R>(&self, f: impl FnOnce(&World, &SpatialIndex) -> R) -> R {
        let plants = Arc::clone(&self.plants);
        let mut kept = self.document_queries.borrow_mut();
        let kept = kept.get_or_insert_with(|| {
            Arc::new(DocumentQueries::build(
                &self.document,
                self.revision,
                self.stale_marks,
            ))
        });
        // Only what has to change is made the session's own: while it is the document's and
        // has its index, a copy of the session that shares it keeps sharing it.
        if !(kept.up_to_date(self) && kept.indexed) {
            let kept = Arc::make_mut(kept);
            if !kept.up_to_date(self) {
                kept.follow(
                    &self.document,
                    Arc::clone(&plants),
                    self.revision,
                    self.stale_marks,
                );
            }
            kept.build_index(&self.document, plants);
        }
        f(kept.read(&self.document), &kept.index)
    }

    /// [`Session::with_document_queries`] with what no index holds of the document
    /// ([`Gathered`]), gathered once for every question asked of the document as it is.
    pub(crate) fn with_document_gathered<R>(
        &self,
        f: impl FnOnce(&World, &SpatialIndex, &Gathered) -> R,
    ) -> R {
        self.with_document_queries(|_, _| ());
        let mut kept = self.document_queries.borrow_mut();
        let Some(kept) = kept.as_mut() else {
            // Never: it was made just now. Answered all the same.
            let gathered = Gathered::of(&self.document);
            return f(
                &self.document,
                &SpatialIndex::build(&self.document),
                &gathered,
            );
        };
        if kept.gathered.is_none() {
            let made = Gathered::of(kept.read(&self.document));
            Arc::make_mut(kept).gathered = Some(made);
        }
        let none = Gathered::default();
        f(
            kept.read(&self.document),
            &kept.index,
            kept.gathered.as_ref().unwrap_or(&none),
        )
    }

    /// The world a picture shows, for a host that draws one (`gamecraft_automation`'s
    /// `Pictures::render`, the window's frames): the running world while playing; while
    /// nothing plays, the document as its queries read it, with every door that stands open
    /// where its panel stands open, as a running world started from the document shows it at
    /// its first tick ([`Session::with_query_world`]; `docs/decisions.md`, 2026-12-22). Until
    /// 2026-12-22 a picture was handed the document itself, which poses a door's panel at its
    /// closed pose always, so the picture drew a door that stands open across the doorway where
    /// the queries and a running world no longer met it. The document itself does not change
    /// for it: `entity.get`, `world.inspect` and a saved file answer the closed pose. Borrowed
    /// while a world plays and while no door of the document stands open; a copy otherwise,
    /// the one the session keeps for its queries, made the first time a picture or a query
    /// needs it and brought up to date for the entities a change touched (whether the
    /// document changed is said by its revision and the session's stale marks, never by
    /// looking at the document: a window asks with every frame it draws). Derived data
    /// (AGENTS.md rule 2): never written into the document, never in a hash.
    pub fn picture_world(&self) -> Cow<'_, World> {
        match &self.live {
            Some(sim) => Cow::Borrowed(sim.world()),
            None => {
                let standing = {
                    let mut kept = self.document_queries.borrow_mut();
                    let kept = kept.get_or_insert_with(|| {
                        Arc::new(DocumentQueries::build(
                            &self.document,
                            self.revision,
                            self.stale_marks,
                        ))
                    });
                    let kept = Arc::make_mut(kept);
                    if !kept.up_to_date(self) {
                        kept.follow(
                            &self.document,
                            Arc::clone(&self.plants),
                            self.revision,
                            self.stale_marks,
                        );
                    }
                    kept.standing.clone()
                };
                match standing {
                    Some(standing) => Cow::Owned(standing),
                    None => Cow::Borrowed(&self.document),
                }
            }
        }
    }

    /// The document as the simulation sees it, for an answer while nothing plays that reads
    /// the simulation's own perception (`gm.sight`): a simulation of the document with the
    /// session's ground and plant species, built by the first question that asks for it and
    /// kept for the next ones until the document changes under it
    /// ([`Session::perception_stale`]). A game master who asks ten times between two edits
    /// pays one build, not ten. It is read through `&Sim` and never stepped, so every answer
    /// is the one a simulation built for that question alone gives. Let go when a run
    /// starts: at most one is kept, and only while nothing plays. Derived data (AGENTS.md
    /// rule 2): never written into the document, never in a hash, and whether anybody asks
    /// changes nothing. Refused as `Sim::with_plants` refuses the document.
    pub(crate) fn perception_world(&self) -> Result<Arc<Sim>, CommandError> {
        {
            let kept = self.perception.borrow();
            if let Some(kept) = kept.as_ref()
                && kept.revision == self.revision
            {
                return Ok(Arc::clone(&kept.sim));
            }
        }
        self.perception_builds
            .set(self.perception_builds.get().saturating_add(1));
        let sim = Sim::with_plants(
            self.document.clone(),
            self.document_ground_shared(),
            self.plant_species(),
        )
        .map_err(failed)?;
        let sim = Arc::new(sim);
        *self.perception.borrow_mut() = Some(Perception {
            revision: self.revision,
            sim: Arc::clone(&sim),
        });
        Ok(sim)
    }

    /// The shapes and models of the document for the cover query while nothing plays
    /// ([`gamecraft_sim::cover::evaluate_world`] gathers them the same way for every
    /// question): gathered by the first question that asks for them
    /// ([`Session::cover_builds`] counts it) and kept for the next ones until the document
    /// changes under them or a host hands over what they or a simulation of the document
    /// read ([`Session::perception_stale`]), as the simulation of the document is
    /// ([`Session::perception_world`]). Asked with the document's spatial index
    /// ([`Session::with_index`]), the answer is the one of a gather for that question alone:
    /// nothing of them changes between two questions, and both are made the same way. A game
    /// master or an agent that asks ten times between two edits pays one walk of the world
    /// for them, not ten. Let go when a run starts: at most one is kept, and only while
    /// nothing plays. Derived data (AGENTS.md rule 2): never written into the document,
    /// never in a hash, and whether anybody asks changes nothing.
    pub(crate) fn cover_world(&self) -> Arc<gamecraft_sim::cover::CoverWorld> {
        {
            let kept = self.cover.borrow();
            if let Some(kept) = kept.as_ref()
                && kept.revision == self.revision
            {
                return Arc::clone(&kept.world);
            }
        }
        self.cover_builds
            .set(self.cover_builds.get().saturating_add(1));
        // Gathered from the document as its queries read it, as the index it is asked with
        // is ([`Session::with_query_world`]).
        let world = Arc::new(
            self.with_document_queries(|read, _| gamecraft_sim::cover::CoverWorld::of(read)),
        );
        *self.cover.borrow_mut() = Some(Cover {
            revision: self.revision,
            world: Arc::clone(&world),
        });
        world
    }

    /// The document changed, a host handed over something of the document a simulation
    /// reads (its samples and the models' colliders, without a change of its text), a
    /// transaction failed or a run starts: the simulation kept of the document
    /// ([`Session::perception_world`]) and the shapes and models gathered for the cover
    /// query ([`Session::cover_world`]) are let go, and the next question that needs one
    /// builds it again from the document as it is then. The document as its queries and its
    /// pictures read it ([`DocumentQueries`]) is not let go but followed, the next time a
    /// query or a picture needs it.
    fn perception_stale(&mut self) {
        self.perception.get_mut().take();
        self.cover.get_mut().take();
        // Counted, so that what is kept of the document and followed through changes
        // (`DocumentQueries`) knows it was let go without being compared with the document.
        self.stale_marks = self.stale_marks.saturating_add(1);
    }

    /// How many times this session gathered the shapes and models of the document for a
    /// cover question while nothing plays ([`Session::cover_world`]): a measure of the work
    /// questions cost (AGENTS.md rule 18).
    pub fn cover_builds(&self) -> u64 {
        self.cover_builds.get()
    }

    /// How many times this session built a simulation of the document for an answer while
    /// nothing plays ([`Session::perception_world`]): a measure of the work questions cost
    /// (AGENTS.md rule 18).
    pub fn perception_builds(&self) -> u64 {
        self.perception_builds.get()
    }

    /// How many entities the validation of the last World command looked at: those it
    /// changed, with the entities a removal left referring to a gone one, or all of them when
    /// the change could affect others (a prefab changed, an entity got another parent) or the
    /// world was not one the session knows to be valid. A measure of the work a command costs
    /// (AGENTS.md rule 18).
    pub fn checked_entities(&self) -> usize {
        self.checked_entities
    }

    /// The journal of the running simulation, or of the last one until the next `sim.start`
    /// (`docs/design/journal.md`); `None` before the first `sim.start`.
    pub fn journal(&self) -> Option<&Journal> {
        self.journal.as_ref()
    }

    /// Chooses whether the journal hashes the state after every entry (the default). A host
    /// that steps once per frame and never replays (the window) turns it off: an entry then
    /// carries a hash only when it ends past a multiple of [`CHECKPOINT_TICKS`] ticks, and the
    /// final state is hashed when the journal is read ([`Session::journal_end`]) or the
    /// simulation stops. Applies to entries recorded from now on.
    pub fn set_journal_hashes(&mut self, on: bool) {
        self.journal_hashes = on;
    }

    /// The most entries one journal records before it is cut short (truncated): at most
    /// [`MAX_JOURNAL_ENTRIES`], the default, and at least 1. A host that runs for hours starts
    /// a new epoch before the cap ([`Session::begin_epoch`]); a test sets a small cap to show
    /// it.
    pub fn set_journal_cap(&mut self, cap: usize) {
        self.journal_cap = cap.clamp(1, MAX_JOURNAL_ENTRIES);
    }

    /// The most entries one journal records ([`Session::set_journal_cap`]).
    pub fn journal_cap(&self) -> usize {
        self.journal_cap
    }

    /// The most reads of records one journal keeps ([`MAX_JOURNAL_READS`]): at most that,
    /// and at least 1. A run that reaches it is cut short as past its entries; a test sets a
    /// small one to show it.
    pub fn set_record_reads_cap(&mut self, cap: usize) {
        self.record_reads_cap = cap.clamp(1, MAX_JOURNAL_READS);
    }

    /// Ends the journal's epoch and starts the next one where the run stands
    /// (`docs/design/journal.md`, *Epochs*): the journal ended is handed back, with its final
    /// tick and hash, for the host to write away (`journal.epoch`, `net.save`), and the
    /// session's journal starts again empty, saying it follows that one. The epochs of a run
    /// replay one after the other ([`Journal::replay_epochs`]). Not a command and not
    /// journaled: nothing of the world changes. Refused while nothing plays and for a journal
    /// already cut short, which does not end where the run stands.
    pub fn begin_epoch(&mut self) -> Result<Journal, String> {
        if self.live.is_none() {
            return Err(
                "no simulation runs, so its journal has no epoch to end; run sim.start".into(),
            );
        }
        let end = self.journal_end().ok_or(
            "the journal was cut short at its cap, so it cannot end an epoch; a run \
                    starts epochs before its journal is full",
        )?;
        let journal = self
            .journal
            .as_mut()
            .ok_or("the simulation has no journal")?;
        let next = journal
            .next_epoch(end.clone())
            .ok_or("the journal was cut short at its cap, so it cannot end an epoch")?;
        let mut ended = std::mem::replace(journal, next);
        ended.end = Some(end);
        Ok(ended)
    }

    /// Whether the journal hashes the state after every entry ([`Session::set_journal_hashes`]).
    pub fn journal_hashes(&self) -> bool {
        self.journal_hashes
    }

    /// Records a command that succeeded while playing, at `tick` (the tick before it ran),
    /// with the records its scripts read meanwhile (`reads`, [`Self::record_gate`]).
    fn record(&mut self, command: &str, params: &Value, tick: u64, reads: Vec<RecordRead>) {
        let Some(sim) = &self.live else {
            return;
        };
        let Some(journal) = &mut self.journal else {
            return;
        };
        if journal.truncated {
            return;
        }
        if journal.entries.len() >= self.journal_cap {
            journal.truncated = true;
            journal.cut_short = Some(crate::journal::CutShort::Entries);
            return;
        }
        if journal.record_reads().saturating_add(reads.len()) > self.record_reads_cap {
            journal.truncated = true;
            journal.cut_short = Some(crate::journal::CutShort::Reads);
            return;
        }
        let after = sim.tick();
        // Without per-entry hashes, one entry in CHECKPOINT_TICKS ticks carries one.
        let checkpoint = tick / CHECKPOINT_TICKS != after / CHECKPOINT_TICKS;
        let hash = (self.journal_hashes || checkpoint).then(|| hash_text(sim.state_hash()));
        let kept = reads.len();
        journal.entries.push(JournalEntry {
            tick,
            command: command.to_string(),
            params: params.clone(),
            end_tick: (command == "sim.step").then_some(after),
            hash: hash.clone(),
            reads,
        });
        journal.reads_count = journal.reads_count.saturating_add(kept);
        journal.end = self
            .journal_hashes
            .then(|| hash.map(|hash| JournalEnd { tick: after, hash }))
            .flatten();
    }

    /// Where the journal ends: the tick and state hash after its last entry. With per-entry
    /// hashes that is recorded; without them ([`Session::set_journal_hashes`]) it is worked
    /// out here, from the running simulation (one hash), or was kept when the simulation
    /// stopped. `None` before the first `sim.start` or for a journal that was cut short.
    pub fn journal_end(&self) -> Option<JournalEnd> {
        let journal = self.journal.as_ref()?;
        match &self.live {
            Some(sim) if !self.journal_hashes && !journal.truncated => Some(JournalEnd {
                tick: sim.tick(),
                hash: hash_text(sim.state_hash()),
            }),
            _ => journal.end.clone(),
        }
    }

    fn journal_mark(&self) -> JournalMark {
        self.journal.as_ref().map(|j| {
            (
                j.entries.len(),
                j.end.clone(),
                j.truncated,
                j.cut_short,
                j.reads_count,
            )
        })
    }

    /// The document being edited.
    pub fn document(&self) -> &World {
        &self.document
    }

    /// The running simulation while playing.
    pub fn live(&self) -> Option<&Sim> {
        self.live.as_ref()
    }

    /// Exchanges what the two sessions show of a running world: the simulation and the play
    /// log (the shots, the effects, the marks, the messages and what the HUD remembers of the
    /// last seconds), and moves this session's view revision. For a host that shows another
    /// session's steps through its own without copying a world, as a client's window shows
    /// its prediction (`gamecraft-net`'s `Predictor`): the other steps, and this session is
    /// handed what it stepped each time. Neither document, journal nor history moves. Not a
    /// command: nothing of the world changes, and whether anybody asks changes nothing. The
    /// other notes the gaits from now on if this session, the one shown, does
    /// ([`Self::keep_gaits`]).
    pub fn swap_running(&mut self, other: &mut Session) {
        other.keeps_gaits = self.keeps_gaits;
        std::mem::swap(&mut self.live, &mut other.live);
        std::mem::swap(&mut self.play, &mut other.play);
        self.view_revision = self.view_revision.saturating_add(1);
        // The one that shows the run from now on lets go of the simulation it kept of the
        // document ([`Session::perception_world`]): that is for the questions while nothing
        // plays.
        for shown in [self, other] {
            if shown.live.is_some() {
                shown.perception_stale();
            }
        }
    }

    /// Hands what `other` runs over to this session, which leaves the other running nothing:
    /// for a host whose own simulation is stale (the other made itself a new one) and shows
    /// the other's from now on, exchanging it each tick ([`Session::swap_running`]).
    pub fn take_running_from(&mut self, other: &mut Session) {
        other.keeps_gaits = self.keeps_gaits;
        self.live = other.live.take();
        self.play = std::mem::take(&mut other.play);
        self.view_revision = self.view_revision.saturating_add(1);
        self.perception_stale();
    }

    /// Puts the character `id` of the running world in `state` ([`Sim::set_character_state`]):
    /// what a client that predicts its own character does when the server's state differs
    /// from its own (`docs/design/networking.md`, *Prediction and reconciliation*). Not a
    /// command: the state is the server's, written into the client's copy of a world it does
    /// not own; the document is untouched. Refused while nothing plays, and as the simulation
    /// refuses it.
    pub fn set_character_state(
        &mut self,
        id: gamecraft_world::EntityId,
        state: &gamecraft_sim::CharacterState,
    ) -> Result<(), String> {
        let sim = self.live.as_mut().ok_or_else(|| {
            format!("no simulation runs, so character {id} has no state to write; run sim.start")
        })?;
        sim.set_character_state(id, state)
            .map_err(|e| e.to_string())
    }

    /// What the running simulation has of the launchers' separable parts for a picture
    /// ([`crate::parts_state`]): nothing while nothing plays.
    pub fn parts(&self) -> crate::PartsState {
        self.live().map(crate::parts_state).unwrap_or_default()
    }

    /// What the launchers did in the last second of steps ([`gamecraft_sim::Sim::take_fired`]),
    /// oldest first: what the window plays from each step's answer (a weapon's clip, the
    /// kick, the flash), for a host that draws its pictures from the session instead
    /// (`view.render`, the MCP server). Empty while nothing plays or nothing was fired. A
    /// picture's only: never hashed, and whether anybody asks changes nothing.
    pub fn shots(&self) -> &[gamecraft_sim::Shots] {
        &self.play.shots
    }

    /// The `burst` events of the last tick in which anything went off
    /// (`docs/design/burst.md`), each with its tick: what a server tells its clients
    /// (`gamecraft_net::NetServer::note_bursts`). Empty while nothing plays and until
    /// something went off. Never hashed.
    pub fn bursts(&self) -> &[gamecraft_sim::Event] {
        &self.play.bursts
    }

    /// How each character of the running world moved, tick by tick, up to the tick it stands
    /// on ([`crate::GaitTrack`]): what a host without a window hands its renderer with a
    /// picture, so that where a walking body is in its stride follows from the tick and not
    /// from the pictures taken before (`docs/design/animation.md`, *The gait follows the
    /// tick*). Empty while nothing plays, and every track is empty unless the host asked for
    /// them ([`Self::keep_gaits`]). Nothing of it is hashed.
    pub fn gaits(&self) -> BTreeMap<gamecraft_world::EntityId, crate::GaitTrack> {
        self.live
            .as_ref()
            .map(|sim| self.play.gaits.of(sim))
            .unwrap_or_default()
    }

    /// Notes from now on how every character moves on every tick ([`Self::gaits`]), or no
    /// longer: for a host that takes stills of a running world, which says so once, before
    /// play. A window steps its gaits by its frames and a server draws nothing, so neither
    /// pays for the notes. Not a command: nothing of the world, the hash or the journal
    /// depends on it.
    pub fn keep_gaits(&mut self, on: bool) {
        self.keeps_gaits = on;
        if !on {
            self.play.gaits = crate::gait::Gaits::default();
        }
    }

    /// Whether the gaits are noted ([`Self::keep_gaits`]).
    pub fn keeps_gaits(&self) -> bool {
        self.keeps_gaits
    }

    /// Makes the falls of the running world **given**, or the simulation's own again
    /// (`Sim::set_falls_given`): for a host that shows a server's world, where the server
    /// alone decides how a body falls (`docs/design/networking.md`, *In a shared game*). Given,
    /// no character that goes down is made to fall by this simulation and no body that fell is
    /// swung, settled or rested by it: what it holds of a fall was written by
    /// [`Session::give_falls`]. Kept over a start again. Not a command: nothing of the
    /// document, the hash or the journal depends on it, and a server never gives its falls.
    pub fn set_falls_given(&mut self, given: bool) {
        self.falls_given = given;
        if let Some(sim) = self.live.as_mut() {
            sim.set_falls_given(given);
        }
    }

    /// Whether the falls of the running world are given ([`Session::set_falls_given`]).
    pub fn falls_given(&self) -> bool {
        self.falls_given
    }

    /// Writes what a server said of the falls of the running world into it, whole
    /// (`gamecraft_net::NetClient::falls_at`; `Sim::give_fall`): every record of `falls` is
    /// held from now on where its box is, in place of what was given for its entity, and a
    /// character that was given one and is not among them holds none. Only while something
    /// plays whose falls are given; nothing is stepped, and a tick goes on holding them where
    /// they are. Not a command.
    pub fn give_falls(
        &mut self,
        falls: BTreeMap<gamecraft_world::EntityId, gamecraft_sim::collapse::Fallen>,
    ) {
        if let Some(sim) = self.live.as_mut() {
            sim.give_falls(falls);
        }
    }

    /// Notes the tick that just ended for [`Self::gaits`], if a host asked for them.
    pub(crate) fn note_gaits(&mut self) {
        if self.keeps_gaits
            && let Some(sim) = &self.live
        {
            self.play.gaits.note(sim);
        }
    }

    /// The running world went back to an earlier tick: the notes go back with it.
    pub(crate) fn take_gaits_back(&mut self) {
        if let Some(sim) = &self.live {
            self.play.gaits.back_to(sim);
        }
    }

    /// Whether a simulation runs.
    pub fn is_playing(&self) -> bool {
        self.live.is_some()
    }

    /// The running world while playing, else the document.
    pub fn current_world(&self) -> &World {
        match &self.live {
            Some(sim) => sim.world(),
            None => &self.document,
        }
    }

    /// The height field of [`Session::current_world`], `None` without terrain: the terrain's
    /// with every road that flattens it applied. Derived and cached: rebuilt only when the
    /// ground changes.
    pub fn current_heights(&self) -> Option<&HeightField> {
        match &self.live {
            Some(sim) => sim.heights(),
            None => self.heights.field(),
        }
    }

    /// The ground of the current world: its height field and, while roads flatten it, the
    /// terrain's own field beside it ([`gamecraft_world::Ground`]); `None` without terrain.
    /// What the queries over roads that flatten the ground read.
    pub fn current_ground(&self) -> Option<Ground> {
        match &self.live {
            Some(sim) => sim.ground(),
            None => self.heights.ground.clone(),
        }
    }

    /// How deep the ground is sank at the point `x`, `z` of the ground plane, in a rut the
    /// wheels of the run left in soft ground: 0 where none is. While the world plays the
    /// simulation's deformation layer, sprung back to the tick; else the document's
    /// (`design/vehicle-dynamics.md`, *Step 4*).
    pub fn current_rut_depth(&self, x: f64, z: f64) -> f64 {
        match &self.live {
            Some(sim) => sim.rut_depth_at(x, z),
            None => self.document.rut_depth_at(x, z),
        }
    }

    /// The water on the ground at `x`, `z` of the current world: how deep it stands and how
    /// soaked the ground under it is, metres and 0 to 1 (0, 0 where none and dry). Of the
    /// running world's layer while the world plays, else of the document's `runoff.cells`.
    pub fn current_runoff(&self, x: f64, z: f64) -> (f64, f64) {
        match &self.live {
            Some(sim) => (sim.runoff().depth_at(x, z), sim.runoff().wetness_at(x, z)),
            None => match &self.document.runoff {
                Some(runoff) => (runoff.depth_at(x, z), runoff.wetness_at(x, z)),
                None => (0.0, 0.0),
            },
        }
    }

    /// Grows with every change of the document (commands, undo, redo, `sim.stop` with
    /// `keep`, `replace_document`).
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Grows with every change of what [`Session::current_world`] shows: document edits,
    /// `sim.start`, `sim.stop`, steps and World commands on the running world. A renderer's
    /// cache key.
    pub fn view_revision(&self) -> u64 {
        self.view_revision
    }

    /// Grows each time a checkpoint replaces the running simulation.
    pub fn resume_revision(&self) -> u64 {
        self.resume_revision
    }

    /// The specs of all commands, sorted by name.
    pub fn specs(&self) -> Vec<&CommandSpec> {
        self.commands.values().map(|c| &c.spec).collect()
    }

    /// The spec of one command.
    pub fn spec(&self, name: &str) -> Option<&CommandSpec> {
        self.commands.get(name).map(|c| &c.spec)
    }

    /// Runs a command by id with JSON parameters (an object, or null for none).
    ///
    /// The parameters are checked against the spec first. A World command runs on a copy of
    /// [`Session::current_world`]; the result is validated, then it becomes the document (one
    /// undo step) or, while playing, the running world. On any error nothing changes, and the
    /// message starts with the command id.
    pub fn run(&mut self, command: &str, params: &Value) -> Result<Value, CommandError> {
        if self.depth == 0 && self.starting.is_some() {
            self.finish_start();
        }
        let Some(entry) = self.commands.get(command) else {
            let hint = nearest(command, self.commands.keys().map(String::as_str))
                .map(|n| format!("; did you mean `{n}`?"))
                .unwrap_or_else(|| "; list the commands to see them all".to_string());
            return Err(CommandError::Unknown(format!(
                "unknown command `{}`{hint}",
                crate::spec::excerpt(command)
            )));
        };
        let map = entry
            .spec
            .check(params)
            .map_err(|why| CommandError::BadParams(why).for_command(command))?;
        let recorded = crate::journal::records(command, entry.spec.scope);
        let handler = entry.handler;
        // A session of peers carries input records only: a command that would change the
        // world or act on the moment here, and not on the other peers, is refused at the
        // outermost level (`crate::rollback::gate`); a trigger's or a script's commands run
        // inside a tick, which every peer runs alike.
        if self.depth == 0
            && let Some(rollback) = self.rollback.as_ref()
        {
            crate::rollback::gate(command, entry.spec.scope, rollback)?;
        }
        let outer = self.depth == 0;
        let tick = self.live.as_ref().map(Sim::tick);
        if outer {
            // A copy's gate is its own from now on, and what a script read in a command
            // before (one that failed, one the journal does not record, steps from outside
            // any command) is nobody's: the reads of this command start empty.
            // A replay's gate is the replay's: the journal hands it the reads of each entry.
            if !matches!(
                crate::journal::lock(&self.record_gate).how,
                How::Again { .. }
            ) {
                self.own_record_gate();
                let mut gate = crate::journal::lock(&self.record_gate);
                gate.how = How::Open;
                gate.kept.clear();
                gate.seen.clear();
            }
        }
        self.depth = self.depth.saturating_add(1);
        // The innermost command running names the change of the document it makes, for the
        // history to tell what a step took back.
        self.runs = self.runs.saturating_add(1);
        let outside = self.running.replace((self.runs, Arc::from(command)));
        let outcome = match handler {
            Handler::World(f) => self.run_world(f, Params::new(map)),
            Handler::Query(f) => f(self, Params::new(map)),
            Handler::Play(f) => f(self, Params::new(map)),
        };
        self.running = outside;
        self.depth = self.depth.saturating_sub(1);
        let reads = if outer {
            self.take_record_reads()
        } else {
            Vec::new()
        };
        if outer
            && recorded
            && outcome.is_ok()
            && let Some(tick) = tick
        {
            self.record(command, params, tick, reads);
            gamecraft_sim::profile::mark("engine: the journal");
        }
        outcome.map_err(|e| e.for_command(command))
    }

    /// Runs `command` as the outermost command would run, recorded in the journal while
    /// playing, also when a Play command of the screen (`ui.act`) asks for it: the moves a
    /// screen makes are the moves an agent sends, entry for entry. Deeper inside (a trigger's
    /// commands) it runs nested as usual.
    pub(crate) fn run_as_sent(
        &mut self,
        command: &str,
        params: &Value,
    ) -> Result<Value, CommandError> {
        let depth = self.depth;
        if depth == 1 {
            self.depth = 0;
        }
        let outcome = self.run(command, params);
        self.depth = depth;
        outcome
    }

    /// Runs `within` as the handler of a step runs a tick: nested in a command, so that a
    /// session of peers does not refuse the commands a tick's triggers and scripts emit
    /// ([`crate::rollback::gate`]: a tick runs alike on every peer) and nothing is journaled
    /// as a command sent from outside. A late join's replay steps its ticks from outside any
    /// command ([`Self::rollback_catch_up`]), where a step's handler steps from within.
    pub(crate) fn nested<R>(&mut self, within: impl FnOnce(&mut Self) -> R) -> R {
        self.depth = self.depth.saturating_add(1);
        let out = within(self);
        self.depth = self.depth.saturating_sub(1);
        out
    }

    /// Refuses what would run from outside any command, at the host's level (depth 0); `what`
    /// names it, a tick stepped or triggers fired. Every tick steps through
    /// `crate::play_cmds::step_one_tick` and every trigger and script fires through
    /// `crate::triggers::happen`: inside the handler of `sim.step` or `sim.start` (a rollback
    /// too, which runs in `sim.step`'s handler), or nested in a command ([`Self::nested`])
    /// when a host steps between its own commands, as a late join's replay does. From outside,
    /// a session of peers refuses every world command a tick's script emits
    /// ([`crate::rollback::gate`]) and the journal keeps those commands as sent from outside,
    /// without the tick. Refused before anything of the tick runs, in every build: an error
    /// stops the path where an assertion would panic in one build and be nothing in another
    /// (2026-12-21, the audit of every path that steps a tick: none was wrong but the late
    /// join's replay, and this keeps it so).
    pub(crate) fn require_nested(&self, what: &str) -> Result<(), CommandError> {
        if self.depth == 0 {
            return Err(CommandError::Failed(format!(
                "{what} from outside any command (depth {}): nest the call in a command \
                 (`Session::nested`), as a step's handler and a late join's replay are",
                self.depth
            )));
        }
        Ok(())
    }

    fn run_world(&mut self, f: WorldFn, params: Params<'_>) -> Result<Value, CommandError> {
        // `edit` borrows the session (the world and the ground before the command) and is
        // dropped inside this block, before the session is changed.
        let (result, mut world, built, after, raise, arrival) = {
            let mut edit = Edit {
                world: self.current_world().clone(),
                before: self.current_world(),
                ground: self.current_ground(),
                built: None,
                playing: self.live.is_some(),
                tick: self.live.as_ref().map(Sim::tick),
                after: None,
                live: self.live.as_ref(),
                session: self,
                plants: Arc::clone(&self.plants),
                raise: Vec::new(),
                arrival: None,
                rule_depth: self.play.rule_depth,
            };
            let result = f(&mut edit, params);
            let raise = std::mem::take(&mut edit.raise);
            let Edit {
                world,
                built,
                after,
                arrival,
                before: _,
                ground: _,
                playing: _,
                tick: _,
                live: _,
                session: _,
                plants: _,
                raise: _,
                rule_depth: _,
            } = edit;
            (result, world, built, after, raise, arrival)
        };
        // What the handler wants the triggers to hear, whatever came of the command.
        for kind in raise {
            if let Some(sim) = self.live.as_mut() {
                sim.raise(kind);
            }
        }
        let mut result = result?;
        let base = self.current_world();
        // The handler changed entities in place; the index of the inventory learns what that
        // made of the ones that carry items before anything reads or validates the world.
        world.resync_placement(base);
        let checked = match (&self.live, &self.validated) {
            // While playing the running world is valid (the simulation starts from a world
            // that passed and the steps keep it so), so a command on it is checked as a
            // change of it: after ticks it differs from the world the last command left in
            // what the ticks wrote, which is nothing a validation looks at again.
            (Some(_), _) => world.validate_change(base),
            (None, Some(valid)) if valid == base => world.validate_change(base),
            (None, _) => world.validate().map(|()| world.entity_count()),
        }
        .map_err(failed)?;
        self.checked_entities = checked;
        self.validated = Some(world.clone());
        match &mut self.live {
            Some(sim) => {
                if world != *sim.world() {
                    let changed = crate::triggers::changed_vars(&sim.world().vars, &world.vars);
                    sim.replace_world(world).map_err(failed)?;
                    self.view_revision += 1;
                    self.play.pending_vars.extend(changed);
                    // An effect may have been added, changed or taken off.
                    self.play.standing_dirty = true;
                }
                if let Some(arrival) = arrival {
                    sim.raise(arrival);
                }
            }
            None => {
                if world != self.document {
                    self.set_document(world, built);
                }
            }
        }
        // The characters that walk the navigation mesh: planned again where the change
        // touched their way, then what the handler asked to add to its answer.
        walk::sync_walks(self);
        if let Some(after) = after {
            after(&mut result, self);
        }
        Ok(result)
    }

    /// Makes `world` the document as one undo step (joined into the transaction while one
    /// runs). `built` is its ground when the caller has one.
    pub(crate) fn set_document(&mut self, world: World, built: Option<Ground>) {
        // Whether the ground changed, asked of the document this one step changes: work in
        // proportion to what this command changed, never to what changed since the ground was
        // last built.
        let ground_changed = !self.document.same_ground(&world);
        let previous = std::mem::replace(&mut self.document, world);
        if !self.in_transaction {
            self.push_undo(UndoStep {
                world: previous,
                by: self.made_by(),
            });
            self.redo.clear();
        } else {
            self.note_change();
        }
        self.revision += 1;
        self.view_revision += 1;
        self.refresh_heights(built, ground_changed);
        self.perception_stale();
    }

    /// The commands a change of the document is named by in the history: the one whose
    /// handler runs, or none.
    fn made_by(&self) -> Vec<Arc<str>> {
        self.running
            .as_ref()
            .map(|(_, command)| vec![Arc::clone(command)])
            .unwrap_or_default()
    }

    /// A command changed the document inside the running transaction: the step the whole
    /// transaction makes is named by it too, once however often that run set the document.
    fn note_change(&mut self) {
        if let Some((run, command)) = &self.running
            && self.noted_run != Some(*run)
        {
            self.transaction_by.push(Arc::clone(command));
            self.noted_run = Some(*run);
        }
    }

    fn push_undo(&mut self, step: UndoStep) {
        self.undo.push_back(step);
        while self.undo.len() > UNDO_LIMIT {
            self.undo.pop_front();
        }
    }

    /// Every world of the history, to change: the documents to take back and those to do
    /// again.
    fn history_worlds(&mut self) -> impl Iterator<Item = &mut World> {
        self.undo
            .iter_mut()
            .chain(self.redo.iter_mut())
            .map(|step| &mut step.world)
    }

    /// Rebuilds the document's height field when its ground changed (the terrain, or a road
    /// that flattens it), which the caller found out by comparing the document of the step
    /// before with this one: takes `built` when the handler made it, else rebuilds what the
    /// change touches from the ground it kept (a whole build for another grid or source, or
    /// without a ground before). A ground a host handed over for this very document is kept.
    fn refresh_heights(&mut self, built: Option<Ground>, ground_changed: bool) {
        if !ground_changed || self.heights.is_ground_of(&self.document) {
            return;
        }
        let document = &self.document;
        let ground = match (&self.heights.from, &self.heights.ground) {
            (_, _) if built.is_some() => built,
            (Some(old), Some(before)) => document.rebuild_ground(old, before).ok().flatten(),
            _ => document.build_ground().ok().flatten(),
        };
        self.heights = HeightCache::with_ground(document, ground);
    }

    /// The ground of the document (not of a running world), shared: what `sim.start` hands
    /// the simulation so it does not build the terrain again. `None` without terrain.
    pub(crate) fn document_ground_shared(&self) -> Option<Ground> {
        self.heights.ground.clone()
    }

    /// The height field of the document (not of a running world), `None` without terrain: the
    /// terrain's with every road that flattens it applied.
    pub fn document_heights(&self) -> Option<&HeightField> {
        self.heights.field()
    }

    /// The height field of the document's terrain on its own, before any road flattens it
    /// (`gamecraft_world::Terrain::build`; the same as [`Session::document_heights`] when no
    /// road does): what a host writes the terrain tile cache from. `None` without a terrain.
    pub fn document_natural_heights(&self) -> Option<&HeightField> {
        self.heights
            .ground
            .as_ref()
            .map(|g| g.natural.as_deref().unwrap_or(&g.field))
    }

    /// The running simulation, to change.
    pub(crate) fn live_mut(&mut self) -> Option<&mut Sim> {
        self.live.as_mut()
    }

    /// Starts playing `sim`, with an empty play log and a new journal of `world`, the
    /// document it started from.
    pub(crate) fn start_live(&mut self, mut sim: Sim, world: World) {
        if self.falls_given {
            sim.set_falls_given(true);
        }
        self.live = Some(sim);
        self.play = PlayLog::new();
        self.play.graphs = self.pack_graphs();
        self.turns = Arc::default();
        self.rollback = None;
        self.view_revision += 1;
        // The simulation kept of the document for the questions while editing is not needed
        // while a world plays.
        self.perception_stale();
        let mut journal = Journal::new(world);
        journal.graphs = self.pack_graphs();
        let old = self.journal.replace(journal);
        if self.in_transaction && self.journal_stash.is_none() {
            self.journal_stash = Some(old);
        }
    }

    pub(crate) fn resume_live(&mut self, mut restored: Session, journal: Journal) {
        self.live = restored.live.take();
        self.play = restored.play;
        self.perception_stale();
        // The turns the replay rebuilt are the run's: what it can undo after the load.
        self.turns = restored.turns;
        self.resume_revision = self.resume_revision.saturating_add(1);
        self.view_revision = self.view_revision.saturating_add(1);
        // The navigation slot of the replay stays: it is what the uninterrupted play has at
        // this tick (the tiles it built, the edits it counted, when each walk was planned),
        // built with this session's measured ground. A slot started empty here finds no tile
        // stale at the next edit, keeps the walks the uninterrupted play plans again, and the
        // two part on the state hash.
        *self.nav.get_mut() = restored.nav.take();
        self.set_resumed_journal(journal);
    }

    pub(crate) fn set_resumed_journal(&mut self, journal: Journal) {
        let old = self.journal.replace(journal);
        if self.in_transaction && self.journal_stash.is_none() {
            self.journal_stash = Some(old);
        }
    }

    /// Marks the journal's end at the simulation's current tick and hash (after `sim.start`
    /// and its triggers), and keeps what the triggers and scripts that waited for the start
    /// read of the records ([`Journal::start_reads`]).
    pub(crate) fn mark_journal_start(&mut self) {
        let reads = self.take_record_reads();
        if let (Some(sim), Some(journal)) = (&self.live, &mut self.journal) {
            if reads.len() > self.record_reads_cap {
                journal.truncated = true;
                journal.cut_short = Some(crate::journal::CutShort::Reads);
            }
            journal.reads_count = journal
                .reads_count
                .saturating_add(reads.len().saturating_sub(journal.start_reads.len()));
            journal.start_reads = reads;
            journal.end = self.journal_hashes.then(|| JournalEnd {
                tick: sim.tick(),
                hash: hash_text(sim.state_hash()),
            });
        }
    }

    /// The gate every expression evaluated against this session reads records through
    /// ([`crate::journal::RecordGate`]).
    pub(crate) fn record_gate(&self) -> Arc<Mutex<crate::journal::RecordGate>> {
        Arc::clone(&self.record_gate)
    }

    /// Whether a script's read of a record from now on is kept: inside a command (a step's
    /// or a start's triggers and scripts; a read from outside any command is the host's) of
    /// a run whose journal can still be recorded in.
    pub(crate) fn reads_are_kept(&self) -> bool {
        self.depth > 0 && self.journal.as_ref().is_some_and(|j| !j.truncated)
    }

    /// The value of the record `name` as a script of the run reads it now, before the run
    /// writes it ([`Self::record_written`]): through the gate, so it is kept when it says
    /// something new and a replay answers from what the run read. From outside a command
    /// (a host's `record.set`) it is the store's and nothing is kept: the write is not
    /// journaled, so the first read after it is.
    pub(crate) fn record_before_write(&mut self, name: &str) -> Option<f64> {
        let value = self.records.get(name);
        let mut gate = crate::journal::lock(&self.record_gate);
        match gate.how {
            How::Open => value,
            _ => gate.read(name, self.records.values()),
        }
    }

    /// The reads a script kept since the command began, leaving none.
    fn take_record_reads(&mut self) -> Vec<RecordRead> {
        let mut gate = crate::journal::lock(&self.record_gate);
        if !matches!(gate.how, How::Again { .. }) {
            gate.how = How::Open;
        }
        gate.seen.clear();
        std::mem::take(&mut gate.kept)
    }

    /// What the run last read or wrote of the record `name` moved: `None` when it was taken
    /// away. A read after a write of the same value says nothing new, so it is not kept
    /// ([`crate::journal::RecordGate::written`]). Only a write inside a recorded command
    /// (a trigger's or a script's `record.set`, which a replay makes again) counts: a
    /// `record.set` sent from outside is not journaled, so a replay does not make it, and
    /// the first read after it is kept whatever the write said. A replay's gate is the
    /// replay's (the journal holds it): it is never made this session's own there, or the
    /// reads it answers from would be lost.
    pub(crate) fn record_written(&mut self, name: &str, now: Option<f64>) {
        // A command's own handler runs at depth 1 ([`Self::run`]): a write of a trigger's or
        // a script's command, which a replay makes again, is one nested deeper.
        if self.depth < 2 || !self.reads_are_kept() {
            return;
        }
        // The gate is the command's, made this session's own when the command began
        // ([`Self::own_record_gate`]): it is never made a new one here, in the middle of a
        // command, while the hosts of its expressions hold it and it holds the reads so far.
        crate::journal::lock(&self.record_gate).written(name, now);
    }

    /// Makes the gate this session's alone: a copy of the session shares it until the copy's
    /// or this one's next command, which begins with an empty gate anyway.
    fn own_record_gate(&mut self) {
        if Arc::strong_count(&self.record_gate) > 1 {
            self.record_gate = Arc::default();
        }
    }

    /// `world`, the running world a `sim.stop` with `keep` makes the document, with every
    /// `once` trigger the run disabled enabled again (2026-12-06): a trigger's having run
    /// belongs to the run, as the rest of what the run changed, and a world that starts again
    /// from the document is a new run (a host's restart, Play again). A save resumed is the
    /// same run going on, and there the trigger stays spent. A trigger the document the run
    /// started from already had disabled is left as it is.
    pub(crate) fn rearm_once_triggers(&self, mut world: World) -> World {
        let Some(journal) = &self.journal else {
            return world;
        };
        for trigger in world.triggers.iter_mut() {
            if trigger.once
                && !trigger.enabled
                && journal
                    .world
                    .trigger(&trigger.id)
                    .is_some_and(|before| before.enabled)
            {
                trigger.enabled = true;
            }
        }
        world
    }

    /// Stops playing and hands back the simulation; the play log is cleared.
    pub(crate) fn take_live(&mut self) -> Option<Sim> {
        let end = self.journal_end();
        self.starting = None;
        let sim = self.live.take();
        if sim.is_some() {
            self.view_revision += 1;
            if !self.journal_hashes
                && let Some(journal) = &mut self.journal
            {
                journal.end = end;
            }
        }
        self.play = PlayLog::new();
        self.turns = Arc::default();
        self.rollback = None;
        sim
    }

    /// How many turns `sim.undo` can take the running simulation back, 0 while editing or in
    /// a world that steps by the clock (`docs/design/turns.md`): the ends kept, without the
    /// state the run started from.
    pub fn turns_kept(&self) -> usize {
        self.turns.len().saturating_sub(1)
    }

    /// Keeps the simulation as it stood when the run of a turn-based world started, if it is
    /// not kept yet: the oldest state `sim.undo` gives back.
    pub(crate) fn keep_turn_start(&mut self) {
        if !self.turns.is_empty() {
            return;
        }
        if let Some(sim) = self.live.clone() {
            Arc::make_mut(&mut self.turns).push_back(sim);
        }
    }

    /// Keeps the simulation as it stood at the end of a tick of a turn-based world, as its
    /// newest turn ([`Self::keep_turn_start`] first, when it was not yet); over
    /// [`TURN_HISTORY_LIMIT`] ends the oldest end goes.
    pub(crate) fn keep_turn(&mut self, end: Sim) {
        self.keep_turn_start();
        let turns = Arc::make_mut(&mut self.turns);
        while turns.len() > TURN_HISTORY_LIMIT {
            turns.remove(1);
        }
        turns.push_back(end);
    }

    /// The simulation as it stood at the end of the turn `turns` moves ago (the state
    /// `sim.undo` gives back), with the later ends dropped from the history, as a clone
    /// that becomes the running one. `None` when `turns` is 0 or more than are kept.
    pub(crate) fn take_turns(&mut self, turns: usize) -> Option<Sim> {
        let ends = self.turns.len().saturating_sub(1);
        if turns == 0 || turns > ends {
            return None;
        }
        let kept = Arc::make_mut(&mut self.turns);
        kept.truncate(kept.len() - turns);
        kept.back().cloned()
    }

    /// Makes `sim`, the simulation of an earlier turn ([`Self::take_turns`]), the running
    /// one, as a load does: what a host derived from the later ticks is made again, and the
    /// navigation mesh is told that the world is not the one it planned for. The simulation,
    /// to read.
    pub(crate) fn restore_turn(&mut self, sim: Sim) -> Option<&Sim> {
        self.live = Some(sim);
        self.resume_revision = self.resume_revision.saturating_add(1);
        self.view_revision = self.view_revision.saturating_add(1);
        self.nav_stale();
        self.live.as_ref()
    }

    /// The character a menu button's `press` is for when none is named (2026-12-19): in a
    /// session of peers the first this peer plays, else the first character of the world
    /// ([`Self::hud_default_player`]), as the window follows it.
    pub fn pressed_for(&self) -> Option<EntityId> {
        self.rollback
            .as_ref()
            .and_then(|r| r.own().first().copied())
            .or_else(|| self.hud_default_player())
    }

    /// Opens a session of peers over the running simulation (`docs/design/rollback.md`):
    /// this host is peer 0 of `settings.peers` and plays `own`, or else the first character
    /// in id order that is a character standing on its own. Every peer starts the same world
    /// at tick 0 and steps it a tick a frame (`sim.step {ticks: 1}`); the host carries the
    /// packets the peers exchange ([`Session::rollback_take_outbox`],
    /// [`Session::rollback_deliver`]). `Err` when this host is in a session already, when
    /// nothing plays, when the run is not at tick 0 or when the world steps on its input.
    pub fn open_rollback(
        &mut self,
        settings: RollbackSettings,
        own: Option<Vec<EntityId>>,
    ) -> Result<(), String> {
        self.begin_rollback(|world, sim, pending| {
            Rollback::open(settings, world, own, sim, pending)
        })
    }

    /// Joins a session of peers as its peer `seat` (1 to `peers − 1`), playing `own` or else
    /// the `seat`-th character in id order ([`Session::open_rollback`]).
    pub fn join_rollback(
        &mut self,
        settings: RollbackSettings,
        seat: usize,
        own: Option<Vec<EntityId>>,
    ) -> Result<(), String> {
        self.begin_rollback(|world, sim, pending| {
            Rollback::join(settings, seat, world, own, sim, pending)
        })
    }

    fn begin_rollback(
        &mut self,
        make: impl FnOnce(&World, &Sim, Vec<String>) -> Result<Rollback, String>,
    ) -> Result<(), String> {
        if self.rollback.is_some() {
            return Err(
                "this host is in a session of peers already: net.leave ends it before another                  opens"
                    .into(),
            );
        }
        let Some(sim) = self.live.as_ref() else {
            return Err(
                "nothing plays: sim.start the world first; every peer of a session starts from                  the same world at tick 0"
                    .into(),
            );
        };
        if sim.tick() != 0 {
            return Err(format!(
                "the simulation is at tick {}: a session of peers starts at tick 0, every peer \
                 from the same world; sim.stop, then sim.start, then net.open or net.join",
                sim.tick()
            ));
        }
        if sim.world().view.turn_based {
            return Err(
                "this world steps on its input (`view.turn_based`), so its ticks are moves, not \
                 frames: a session of peers steps a tick a frame (docs/design/rollback.md)"
                    .into(),
            );
        }
        let pending_vars = self.play.pending_vars.clone();
        self.rollback = Some(make(sim.world(), sim, pending_vars)?);
        Ok(())
    }

    /// Ends the session of peers ([`Session::open_rollback`]): the simulation goes on from
    /// where it stands, alone. Whether there was one.
    pub fn leave_rollback(&mut self) -> bool {
        self.rollback.take().is_some()
    }

    /// The state of this host as a peer of a session of peers, while it is in one.
    pub fn rollback(&self) -> Option<&Rollback> {
        self.rollback.as_ref()
    }

    pub(crate) fn rollback_mut(&mut self) -> Option<&mut Rollback> {
        self.rollback.as_mut()
    }

    /// Another peer joined the session, as the host heard its handshake: seat `seat` plays
    /// `entities`, or else the `seat`-th character in id order ([`Rollback::peer_joined`]);
    /// the answer is what it plays.
    pub fn rollback_peer_joined(
        &mut self,
        seat: usize,
        entities: Option<Vec<EntityId>>,
    ) -> Result<Vec<EntityId>, String> {
        if self.rollback.is_none() {
            return Err("this host is in no session of peers; net.open or net.join first".into());
        }
        let world = self.live.as_ref().map(Sim::world);
        let Some(world) = world else {
            return Err("nothing plays: no session of peers is open".into());
        };
        let Some(rollback) = self.rollback.as_mut() else {
            return Err("this host is in no session of peers; net.open or net.join first".into());
        };
        rollback.peer_joined(seat, entities, world)
    }

    /// Another peer left the session, as the host heard it ([`Rollback::peer_left`]).
    pub fn rollback_peer_left(&mut self, seat: usize) -> Result<(), String> {
        let Some(rollback) = self.rollback.as_mut() else {
            return Err("this host is in no session of peers; net.open or net.join first".into());
        };
        rollback.peer_left(seat, None)
    }

    /// Another peer left the session, as a relay told the host: with the seat's last word
    /// ([`Rollback::peer_left`]).
    pub fn rollback_peer_left_with(
        &mut self,
        seat: usize,
        last: Option<PeerPacket>,
    ) -> Result<(), String> {
        let Some(rollback) = self.rollback.as_mut() else {
            return Err("this host is in no session of peers; net.open or net.join first".into());
        };
        rollback.peer_left(seat, last)
    }

    /// A packet of the peer `peer` arrived over the host's link: it is read at the next frame.
    /// Nothing happens outside a session.
    pub fn rollback_deliver(&mut self, peer: usize, packet: PeerPacket) {
        if let Some(rollback) = self.rollback.as_mut() {
            rollback.push_inbox(peer, packet);
        }
    }

    /// Bytes came off a link that were not a peer's packet: counted as a bad one
    /// ([`Rollback::refuse_packet`]). Nothing happens outside a session.
    pub fn rollback_refuse_packet(&mut self) {
        if let Some(rollback) = self.rollback.as_mut() {
            rollback.refuse_packet();
        }
    }

    /// The packets to send since the last look, each with the peer it is for; empty outside a
    /// session.
    pub fn rollback_take_outbox(&mut self) -> Vec<(usize, PeerPacket)> {
        self.rollback
            .as_mut()
            .map(Rollback::take_outbox)
            .unwrap_or_default()
    }

    /// A peer that joins a running session late replays what a peer that was there from the
    /// start holds for it ([`Rollback::log_since`]): the records of the confirmed ticks and
    /// the hash of the newest. Every tick to the head's steps again from tick 0, where this
    /// peer must stand ([`Session::join_rollback`] just before), and the state hash of the
    /// last must be the head's: else nothing of it stands (the simulation is back at tick 0)
    /// and the error names both hashes. The work is counted (`catch_up_ticks`). The host
    /// then says the others are joined ([`Session::rollback_peer_joined`]) and known through
    /// the head's tick ([`Session::rollback_known_through`]).
    pub fn rollback_catch_up(
        &mut self,
        inputs: Vec<crate::rollback::TickInputs>,
        head: crate::rollback::ConfirmedHash,
    ) -> Result<(), String> {
        crate::rollback::catch_up(self, inputs, head)
    }

    /// After a late join's replay ([`Session::rollback_catch_up`]): the peer `seat`'s inputs
    /// are known through `tick`, the head's.
    pub fn rollback_known_through(&mut self, seat: usize, tick: u64) -> Result<(), String> {
        let Some(rollback) = self.rollback.as_mut() else {
            return Err("this host is in no session of peers; net.open or net.join first".into());
        };
        rollback.known_through(seat, tick)
    }

    /// This host is the `epoch`th holder of its seat, as the relay's welcome said when it
    /// seated it again ([`Rollback::at_epoch`]): its packets say so.
    pub fn rollback_at_epoch(&mut self, epoch: u64) {
        if let Some(rollback) = self.rollback.as_mut() {
            rollback.at_epoch(epoch);
        }
    }

    /// The seat `seat` is held by its `epoch`th holder, as the relay told it
    /// ([`Rollback::peer_epoch`]).
    pub fn rollback_peer_epoch(&mut self, seat: usize, epoch: u64) -> Result<(), String> {
        let Some(rollback) = self.rollback.as_mut() else {
            return Err("this host is in no session of peers; net.open or net.join first".into());
        };
        rollback.peer_epoch(seat, epoch)
    }

    /// The characters the peer at `seat` of the session of peers plays, once it joined
    /// ([`Rollback::peer_plays`]); `None` outside a session too.
    pub fn rollback_peer_plays(&self, seat: usize) -> Option<&[EntityId]> {
        self.rollback
            .as_ref()
            .and_then(|rollback| rollback.peer_plays(seat))
    }

    /// The records of the confirmed ticks from `from_tick` on, at most `most` entries, for
    /// a peer that joins late ([`Rollback::log_chunk`]); empty outside a session.
    pub fn rollback_log_chunk(
        &self,
        from_tick: u64,
        most: usize,
    ) -> Vec<crate::rollback::TickInputs> {
        self.rollback
            .as_ref()
            .map_or_else(Vec::new, |rollback| rollback.log_chunk(from_tick, most))
    }

    /// The newest confirmed tick with the state hash of it: what a late joiner replays to,
    /// and the head a peer serving the log names in each chunk it sends (it moves on while
    /// the joiner replays: the others step on meanwhile).
    pub fn rollback_confirmed(&self) -> Option<crate::rollback::ConfirmedHash> {
        self.rollback.as_ref().and_then(Rollback::confirmed)
    }

    /// The seat that holds this peer past its word, once there is one
    /// ([`Rollback::held_by_a_seat_past_its_word`]).
    pub fn rollback_held_by_a_seat_past_its_word(&self) -> Option<usize> {
        self.rollback
            .as_ref()
            .and_then(Rollback::held_by_a_seat_past_its_word)
    }

    /// What this peer knows and counted, as `sim.state` shows it under `rollback`.
    pub fn rollback_json(&self) -> Option<Value> {
        self.rollback.as_ref().map(Rollback::json)
    }

    /// Puts back a running simulation saved before (a trigger that failed). Nothing happens
    /// when `sim` is `None`.
    pub(crate) fn restore_live(&mut self, sim: Option<Sim>) {
        if sim.is_some() {
            self.live = sim;
        }
    }

    /// Active session annotations, in id order.
    pub fn debug_shapes(&self) -> Arc<[gamecraft_world::debug_draw::Shape]> {
        self.debug.borrow().snapshot()
    }

    /// What music plays: the track, how far and the crossfade (`music.state`), for a window
    /// that streams the files. Nothing of it is in the world or in any state hash.
    pub fn music(&self) -> Value {
        self.mixer.borrow().music_json()
    }

    /// The ambience layers of the pack the host opened (`sounds.ambience`): what
    /// `audio.ambience.state` reports from now on. Handed over as the pack's samples are to
    /// a window's bank; the pack's, not the world's: in no state hash and in no journal. A
    /// layer that stays by name keeps its crossfade.
    pub fn set_ambience(&mut self, layers: Vec<gamecraft_project::AmbienceLayer>) {
        self.mixer.get_mut().set_ambience(layers);
    }

    /// `audio.ambience.state` for the listener at `at`, in the environment `environment`
    /// when the host knows it (a window asks every frame and keeps the zones on a grid: it
    /// must not walk them again); else the environment at `at` is looked up in the world,
    /// which walks its zones once per ask, and is the one outside every zone when `at` is
    /// `None`. A crossfade that starts here is remembered (the listener's ears', never the
    /// world's).
    pub fn ambience(&self, at: Option<[f64; 3]>, environment: Option<&str>) -> Value {
        self.mixer
            .borrow_mut()
            .ambience_json(self.current_world(), at, environment)
    }

    /// A tick of the simulation ran (or a run began): the engines and tyres of the running
    /// world's vehicles keep their speed and load for the arrival time, and what began or
    /// ended is a one-shot (`audio.vehicle.state`); the tools and the actuators the same
    /// (`audio.tool.state`, `audio.actuator.state`). Like music, in no state hash.
    pub(crate) fn engines_tick(&mut self) {
        let now = self.mixer.borrow().now();
        if let Some(sim) = self.live.as_ref() {
            self.mixer.get_mut().engines.tick(sim, now);
            self.mixer.get_mut().tools.tick(sim);
        }
    }

    /// `audio.tool.state` for the `listener`: the loops of the tools' `sound` blocks (the
    /// cut loop by the soil and the volume cut) with their share, pitch and level at the
    /// ear, and the one-shots on their way. `only` names one tool. In no state hash and in
    /// no journal.
    pub fn tool_sound(
        &self,
        listener: crate::engine_sound::VehicleListener,
        only: Option<gamecraft_world::EntityId>,
    ) -> Value {
        let now = self.mixer.borrow().now();
        let mut mixer = self.mixer.borrow_mut();
        let mixer = &mut *mixer;
        mixer.tools.tool_state(
            self.live.as_ref(),
            &mut mixer.ways,
            listener,
            only,
            now,
            true,
        )
    }

    /// `audio.actuator.state` for the `listener`: the loops of the actuators' sounds (the
    /// flow by the speed, the strain by the load) with their share, pitch and level at the
    /// ear, and the one-shots on their way. `only` names one actuator. In no state hash and
    /// in no journal.
    pub fn actuator_sound(
        &self,
        listener: crate::engine_sound::VehicleListener,
        only: Option<gamecraft_world::EntityId>,
    ) -> Value {
        let now = self.mixer.borrow().now();
        let mut mixer = self.mixer.borrow_mut();
        let mixer = &mut *mixer;
        mixer.tools.actuator_state(
            self.live.as_ref(),
            &mut mixer.ways,
            listener,
            only,
            now,
            true,
        )
    }

    /// `audio.vehicle.state` for the `listener`: the loops of the vehicles' `sound` blocks
    /// (engines by speed and load, tyres by the ground and the speed) with their share, pitch
    /// and level at the ear, and the one-shots on their way. `only` names one vehicle. The
    /// load fades from where the last ask left it; a window asks every frame. In no state
    /// hash and in no journal.
    pub fn vehicle_sound(
        &self,
        listener: crate::engine_sound::VehicleListener,
        only: Option<gamecraft_world::EntityId>,
    ) -> Value {
        let now = self.mixer.borrow().now();
        let mut mixer = self.mixer.borrow_mut();
        let mixer = &mut *mixer;
        mixer.engines.state(
            self.live.as_ref(),
            &mut mixer.ways,
            listener,
            only,
            now,
            true,
        )
    }

    /// What a window mixes by every frame: `audio.vehicle.state`, `audio.tool.state` and
    /// `audio.actuator.state` of everything for the `listener`, in that order, with `solids`
    /// null. The count of the solids of a way is what a command tells; a mix has no use for
    /// it, and counting it would cast a line each frame to every machine out of earshot in a
    /// world that moves. Everything else is the commands' answer.
    pub fn sounds_to_mix(&self, listener: crate::engine_sound::VehicleListener) -> [Value; 3] {
        let now = self.mixer.borrow().now();
        let mut mixer = self.mixer.borrow_mut();
        let mixer = &mut *mixer;
        let (sim, ways) = (self.live.as_ref(), &mut mixer.ways);
        [
            mixer.engines.state(sim, ways, listener, None, now, false),
            mixer
                .tools
                .tool_state(sim, ways, listener, None, now, false),
            mixer
                .tools
                .actuator_state(sim, ways, listener, None, now, false),
        ]
    }

    /// Forgets the ways of the lasting sounds to the ear that were kept while the world stayed
    /// the same (`sound_ways`): the next `audio.vehicle.state`, `audio.tool.state` and
    /// `audio.actuator.state` measure every way again. It changes no answer; a test compares
    /// what is kept with what is measured anew by it.
    pub fn forget_sound_ways(&self) {
        self.mixer.borrow_mut().ways.clear();
    }

    /// Advances timed annotations and the mixer's music and fades on the window's edit
    /// clock. While playing, only simulation ticks advance the clock.
    pub fn advance_debug_wall_time(&mut self, seconds: f64) {
        if self.live.is_none() {
            self.debug.get_mut().advance(seconds);
            self.mixer.get_mut().advance_wall(seconds);
        }
    }

    /// Every record of the player's runs beside the world (`record.set`), by name: what a
    /// host keeps between sessions, beside the saves of the world (`docs/design/records.md`).
    pub fn records(&self) -> &BTreeMap<String, f64> {
        self.records.values()
    }

    /// The record `name`, `None` when there is none.
    pub fn record_value(&self, name: &str) -> Option<f64> {
        self.records.get(name)
    }

    /// How many times a record changed since the session began or a host handed records
    /// over: a host compares it to know whether to keep them.
    pub fn records_revision(&self) -> u64 {
        self.records.revision()
    }

    /// Takes the records a host kept, in place of everything there was (`record.set` says
    /// what is dropped). How many were taken.
    pub fn set_records(&mut self, values: BTreeMap<String, f64>) -> usize {
        self.records.replace(values)
    }

    /// The records, to change.
    pub(crate) fn records_mut(&mut self) -> &mut crate::record_cmds::Records {
        &mut self.records
    }

    /// The mixer, to change (the music and the fades).
    pub(crate) fn mixer_mut(&mut self) -> &mut crate::mixer::Mixer {
        self.mixer.get_mut()
    }

    /// The bus `bus` moves from `from_db` to `to_db` over `fade_s` in what sounds
    /// (`audio.bus.set`).
    pub(crate) fn fade_bus(&self, bus: &str, from_db: f64, to_db: f64, fade_s: f64) {
        self.mixer
            .borrow_mut()
            .fade_bus(bus, from_db, to_db, fade_s);
    }

    /// `music.state`'s answer.
    pub(crate) fn music_json(&self) -> Value {
        self.mixer.borrow().music_json()
    }

    /// `audio.bus.list`'s answer: every bus as the document has it and as it sounds now, for
    /// a window that mixes by it. Nothing of the fades is in the world or in any state hash.
    pub fn buses(&self) -> Value {
        self.mixer.borrow().buses_json(self.current_world())
    }

    /// The player's own volume of `bus`, 0 to 1 (a menu's sliders; `audio.player.set`).
    pub fn player_volume(&self, bus: &str) -> f64 {
        self.mixer.borrow().player(bus)
    }

    /// How many times a player's volume was set: a window keeps the player's settings when
    /// it moves.
    pub fn player_volume_revision(&self) -> u64 {
        self.mixer.borrow().player_revision()
    }

    /// The sliders of the engine's menus: `(bus, label, volume)`, the player's own; the label
    /// is the key's word in the language in use (`menu.volume.master`: Master, Hoofdvolume).
    pub fn menu_mixer(&self) -> Vec<(&'static str, String, f64)> {
        self.mixer
            .borrow()
            .mixer_rows()
            .into_iter()
            .map(|(bus, key, volume)| (bus, self.locale_text(key, &[]).0, volume))
            .collect()
    }

    /// The fade of the bus under way, as `audio.bus.set` shows it.
    pub(crate) fn bus_fade_json(&self, bus: &str) -> Value {
        self.mixer.borrow().bus_fade_json(bus)
    }

    /// The marks the rounds of the running simulation left (holes and dust; a picture's,
    /// `crate::marks`): empty when nothing plays.
    pub fn impact_marks(&self) -> &crate::marks::MarkRing {
        &self.play.marks
    }

    /// The marks of the running simulation as a picture has them, placed as the simulation
    /// stands at its tick ([`MarkRing::pictures`]): each where what it stays on is now. Empty
    /// when nothing plays.
    pub fn placed_marks(&self) -> Vec<crate::marks::PlacedMark> {
        self.placed_marks_without(None)
    }

    /// [`Session::placed_marks`] as a picture through the eyes of `unseen` shows them: the marks
    /// that stay on it are left out, for its body is not drawn and they would hang before the
    /// eye ([`crate::marks::ImpactMark::stays_on`]).
    pub fn placed_marks_without(&self, unseen: Option<EntityId>) -> Vec<crate::marks::PlacedMark> {
        let Some(sim) = self.live() else {
            return Vec::new();
        };
        self.play.marks.pictures(
            unseen,
            |id| sim.world().entity(id),
            |id| sim.posture(id),
            |id| sim.seated_place(id),
            sim.tick(),
        )
    }

    /// What the launchers did in the ticks stepped since the last call, in order and each
    /// once, for the window, which plays a shot as it comes (as it read them from each step's
    /// answer before 2026-12-08). It is the same list a host without a window takes its
    /// pictures from ([`Session::shots`]): one source, so a picture and the window show the
    /// same shot. Empty while nothing plays and after a start. Never hashed.
    pub fn take_shots(&mut self) -> Vec<gamecraft_sim::Shots> {
        self.play_mut().take_shots()
    }

    /// The messages showing now, as `sim.state` answers them in its `messages` (the same
    /// JSON, made by the same code): all of them, or with `only` those for that character.
    /// An empty list while nothing plays. For a host that tells its player what the scenario
    /// shows at every frame: it reads this, and not the whole of `sim.state`, which says
    /// every character, vehicle and body besides. It changes no state and no hash.
    pub fn messages_showing(&self, only: Option<gamecraft_world::EntityId>) -> Value {
        if self.live.is_none() {
            return Value::Array(Vec::new());
        }
        crate::scenario_cmds::messages_json(self, only)
    }

    /// How many commands this session ran so far, the outermost and the nested: a count for
    /// tests and measurements of what a host asks of it (AGENTS.md rule 18).
    pub fn commands_run(&self) -> u64 {
        self.runs
    }

    /// The messages shown since the host last asked: those numbered above `after`, oldest
    /// first ([`crate::ShownMessage::seq`]; 0 for all still showing). A host that shows the
    /// players what the session shows elsewhere (a network server) calls it after each step
    /// and after each of its own commands, and keeps the newest number it was given. Empty
    /// while nothing plays and when nothing was shown since. Like the messages themselves it
    /// is the session's presentation: it changes no state and no hash.
    pub fn messages_since(&self, after: u64) -> Vec<crate::ShownMessage> {
        let mut out = Vec::new();
        if !self.play.messages.iter().any(|m| m.seq > after) {
            return out;
        }
        let world = self.current_world();
        // The ids of the characters: the simulation's bodies while playing, so listing them
        // costs nothing in proportion to the entities.
        let characters: Vec<gamecraft_world::EntityId> = self
            .live
            .iter()
            .flat_map(|sim| sim.bodies().map(|(id, _)| id))
            .collect();
        let texts = self.texts();
        out.extend(
            self.play
                .messages
                .iter()
                .filter(|m| m.seq > after)
                .map(|m| m.shown(world, &characters, &texts)),
        );
        out
    }

    /// The number the next message shown gets: one above the last, never again.
    pub(crate) fn next_message_seq(&mut self) -> u64 {
        self.message_seq = self.message_seq.saturating_add(1);
        self.message_seq
    }

    /// The effects playing ([`crate::effects`]): the runs, what they ask of the caps. Empty
    /// while nothing plays.
    pub fn effects(&self) -> &crate::effects::EffectRing {
        &self.play.effects
    }

    /// The effect runs for a host that steps particles with VisionCraft
    /// ([`crate::effects::EffectRun`]), in seconds on the simulation's clock: what the
    /// running world shows at this tick. Empty while nothing plays.
    pub fn effect_runs(&self) -> Vec<crate::effects::EffectRun> {
        self.play.effects.view(None)
    }

    /// [`Session::effect_runs`] as a picture through the eyes of `unseen` shows them: what a hit
    /// on its own body raises is left out, for it would stand before the eye.
    pub fn effect_runs_without(&self, unseen: Option<EntityId>) -> Vec<crate::effects::EffectRun> {
        self.play.effects.view(unseen)
    }

    pub(crate) fn play(&self) -> &PlayLog {
        &self.play
    }

    /// The play log, to change.
    pub(crate) fn play_mut(&mut self) -> &mut PlayLog {
        &mut self.play
    }

    /// What the running world shows changed (a step).
    pub(crate) fn bump_view(&mut self) {
        self.view_revision += 1;
    }

    /// Whether [`Session::undo`] has a step to take back.
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// Whether [`Session::redo`] has a step to do again.
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// How many changes [`Session::undo`] (the command `edit.undo`) can still take back.
    pub fn undo_left(&self) -> usize {
        self.undo.len()
    }

    /// How many changes [`Session::redo`] (the command `edit.redo`) can still do again.
    pub fn redo_left(&self) -> usize {
        self.redo.len()
    }

    /// Whether the history may change the document now: not while a simulation runs (a
    /// running world has no history) and not inside a transaction. The sentence has no name in
    /// front: the session puts the command's id there, and [`named`] the method's.
    pub(crate) fn check_history(&self) -> Result<(), CommandError> {
        if self.live.is_some() {
            return Err(failed(
                "the document cannot change while a simulation runs, and a running world has \
                 no history; stop it first with sim.stop",
            ));
        }
        if self.in_transaction {
            return Err(failed(
                "not inside a transaction; the transaction is one step as a whole",
            ));
        }
        Ok(())
    }

    /// Takes back the last change of the document. Refused while playing (a running world has
    /// no history) and inside a transaction; an error when there is nothing to undo. The
    /// command `edit.undo` takes back any number of changes by id and answers what went
    /// ([`Session::take_back`]).
    pub fn undo(&mut self) -> Result<(), CommandError> {
        self.take_back(1).map(|_| ()).map_err(|e| named("undo", e))
    }

    /// Does again what [`Session::undo`] took back. Refused while playing and inside a
    /// transaction; an error when there is nothing to redo.
    pub fn redo(&mut self) -> Result<(), CommandError> {
        self.do_again(1).map(|_| ()).map_err(|e| named("redo", e))
    }

    /// Takes back the last `steps` changes of the document, the last one first: each step
    /// becomes one to do again. Refused while playing and inside a transaction; an error when
    /// there is nothing to undo, and when `steps` is more than the history holds (the sentence
    /// names the nearest valid value). One command is one change of the document to a host:
    /// both revisions grow by one, and the height field is built again when the ground of the
    /// document changed.
    pub(crate) fn take_back(&mut self, steps: usize) -> Result<History, CommandError> {
        self.check_history()?;
        let kept = self.undo.len();
        if kept == 0 {
            return Err(failed("there is nothing to undo"));
        }
        if steps > kept {
            return Err(bad(format!(
                "`steps` is {steps}; the history holds {kept} change{} to undo: the nearest \
                 valid value is {kept}",
                if kept == 1 { "" } else { "s" }
            )));
        }
        let mut changes = Vec::new();
        let mut ground_changed = false;
        for _ in 0..steps {
            // The check above says the history holds every step asked for.
            let Some(step) = self.undo.pop_back() else {
                break;
            };
            ground_changed |= !step.world.same_ground(&self.document);
            let current = std::mem::replace(&mut self.document, step.world);
            self.redo.push(UndoStep {
                world: current,
                by: step.by.clone(),
            });
            changes.extend(step.by.iter().map(|command| command.to_string()));
        }
        self.revision += 1;
        self.view_revision += 1;
        self.refresh_heights(None, ground_changed);
        self.perception_stale();
        Ok(History { steps, changes })
    }

    /// Does again the last `steps` changes [`Session::take_back`] took back, the first one
    /// undone first: each becomes one to take back again. Refused while playing and inside a
    /// transaction; an error when there is nothing to redo, and when `steps` is more than can
    /// be done again.
    pub(crate) fn do_again(&mut self, steps: usize) -> Result<History, CommandError> {
        self.check_history()?;
        let kept = self.redo.len();
        if kept == 0 {
            return Err(failed("there is nothing to redo"));
        }
        if steps > kept {
            return Err(bad(format!(
                "`steps` is {steps}; the history holds {kept} change{} to do again: the \
                 nearest valid value is {kept}",
                if kept == 1 { "" } else { "s" }
            )));
        }
        let mut changes = Vec::new();
        let mut ground_changed = false;
        for _ in 0..steps {
            // The check above says the history holds every step asked for.
            let Some(step) = self.redo.pop() else {
                break;
            };
            ground_changed |= !step.world.same_ground(&self.document);
            let current = std::mem::replace(&mut self.document, step.world);
            self.push_undo(UndoStep {
                world: current,
                by: step.by.clone(),
            });
            changes.extend(step.by.iter().map(|command| command.to_string()));
        }
        self.revision += 1;
        self.view_revision += 1;
        self.refresh_heights(None, ground_changed);
        self.perception_stale();
        Ok(History { steps, changes })
    }

    /// Hands over the samples of the terrain's heightmap ([`gamecraft_world::Heightmap`]),
    /// which the host read from the project's files: they replace those of the document, of
    /// every world in the history and of the running world, and the height field is built
    /// again. The document's text does not change (its source names them by content), so
    /// neither revision changes and nothing is undone by it.
    pub fn set_heightmap(&mut self, tiles: Heightmap) -> Result<(), WorldError> {
        // Checked on copies first, so that a refusal leaves the session as it was: a world
        // takes only the samples its document names ([`World::set_heightmap`]). While a
        // simulation runs the running world is the one that names them (world commands do
        // not touch the document then); each of the two that does is set.
        let names = |world: &World| {
            world
                .terrain
                .as_ref()
                .is_some_and(|t| t.heightmap().is_some())
        };
        let mut document = self.document.clone();
        let mut running = None;
        if names(&document) {
            document.set_heightmap(tiles.clone())?;
        }
        if let Some(sim) = self.live.as_ref()
            && names(sim.world())
        {
            let mut world = sim.world().clone();
            world.set_heightmap(tiles.clone())?;
            running = Some(world);
        }
        if !names(&self.document) && running.is_none() {
            // Neither names a heightmap: the document's own error says what it has.
            return self.document.clone().set_heightmap(tiles);
        }
        if let (Some(sim), Some(running)) = (self.live.as_mut(), running) {
            // Only the samples changed, which the simulation's hash does not cover: the
            // running world is taken over between ticks as after any change. The field is
            // built here; a failure leaves everything as it was.
            sim.replace_world(running)
                .map_err(|e| WorldError::Invalid {
                    entity: None,
                    field: "terrain.source".into(),
                    value: "heightmap".into(),
                    expected: e.to_string(),
                })?;
        }
        self.document = document;
        for world in self.history_worlds() {
            // A world of the history that names another heightmap keeps its own, or none.
            let _ = world.set_heightmap(tiles.clone());
        }
        // The field is built again from the samples.
        self.heights = HeightCache::for_world(&self.document);
        // The ground of every tile changed without the document saying so.
        self.nav_stale();
        self.perception_stale();
        self.sync_walks();
        Ok(())
    }

    /// [`Session::replace_document`] with the height field of `world`'s terrain, which the
    /// host built (from a tile cache): it must be what the terrain builds to on its own
    /// (`gamecraft_world::Terrain::build`, before roads flatten it), and is ignored when the
    /// world has no
    /// terrain. The roads that flatten the ground are applied over it here.
    pub fn replace_document_with_heights(&mut self, world: World, heights: HeightField) {
        let ground = Ground::over(&world, heights)
            .ok()
            .or_else(|| world.build_ground().ok().flatten());
        self.heights = HeightCache::with_ground(&world, ground);
        self.replace_document(world);
    }

    /// Hands over the bounding boxes of the model assets (by asset path), which the host
    /// derived from the assets' bytes: they replace those of the document, of every world in
    /// the history and of the running world, where solid models start or stop blocking from
    /// the next tick. Derived data: neither revision changes and nothing is undone by it.
    pub fn set_model_bounds(&mut self, bounds: BTreeMap<String, ModelBounds>) {
        self.document.set_model_bounds(bounds);
        self.share_measured(Measure::Bounds);
        self.solids_stale();
    }

    /// Hands over the collision parts of the model assets (by asset path), which the host
    /// derived from the assets' bytes for the `mesh` collider, and what each part is made of
    /// (per asset, a material's name per part, from the nodes' `extras.gamecraft.material`;
    /// [`gamecraft_world::World::set_model_parts`]): they replace those of the
    /// document, of every world in the history and of the running world, where a solid model
    /// collides with its own geometry and a projectile meets what it is made of from the next
    /// tick. Derived data: neither revision changes and nothing is undone by it.
    pub fn set_model_parts(
        &mut self,
        parts: BTreeMap<String, Vec<ModelBox>>,
        materials: BTreeMap<String, Vec<Option<String>>>,
    ) {
        self.document.set_model_parts(parts, materials);
        self.share_measured(Measure::Parts);
        self.solids_stale();
    }

    /// Hands over the convex hulls of the model assets (by asset path), which the host derived
    /// from the assets' bytes for the `convex` collider ([`gamecraft_world::World::set_model_hulls`]):
    /// they replace those of the document, of every world in the history and of the running
    /// world, where a solid model with a `convex` collider stops meeting as its bounding box
    /// from the next tick. Derived data: neither revision changes and nothing is undone by it.
    pub fn set_model_hulls(&mut self, hulls: BTreeMap<String, ModelHulls>) {
        self.document.set_model_hulls(hulls);
        self.share_measured(Measure::Hulls);
        self.solids_stale();
    }

    /// Hands over the triangles of the collision meshes of the model assets (by asset path,
    /// each with its name and what it is made of, and why a mesh is left out), which the host
    /// derived from the assets' bytes for the `trimesh` collider
    /// ([`gamecraft_world::World::set_model_meshes`]): they replace those of the document, of
    /// every world in the history and of the running world, where a solid model with a
    /// `trimesh` collider meets at its own triangles from the next tick. Derived data: neither
    /// revision changes and nothing is undone by it.
    pub fn set_model_meshes(&mut self, meshes: BTreeMap<String, ModelMeshes>) {
        self.document.set_model_meshes(meshes);
        self.share_measured(Measure::Meshes);
        self.solids_stale();
    }

    /// Hands over the convex parts of the collision meshes of the model assets (by asset
    /// path; each decomposition with the settings it was made with and the meshes it was made
    /// from), ready-made for the `decomposed` collider
    /// ([`gamecraft_world::World::set_model_decompositions`]). The simulation makes them
    /// itself from the triangles handed over for the `trimesh` collider as a model first
    /// takes that collider, so a host hands them over only when it has them ready-made (a
    /// cache of its own). They replace those of the document, of every world in the history
    /// and of the running world, where a model with a `decomposed` collider meets as the
    /// parts from the next tick. Derived data: neither revision changes and nothing is undone
    /// by it.
    pub fn set_model_decompositions(
        &mut self,
        decompositions: BTreeMap<String, Vec<ModelDecomposition>>,
    ) {
        self.document.set_model_decompositions(decompositions);
        self.share_measured(Measure::Decompositions);
        self.solids_stale();
    }

    /// Hands over the collider each model asset's file declares for a model that says `auto`
    /// (by asset path, from `asset.extras.gamecraft.collider`;
    /// [`gamecraft_world::World::set_model_defaults`]): they replace those of the document, of
    /// every world in the history and of the running world, where such a model takes its
    /// file's collider from the next tick. Derived data: neither revision changes and nothing
    /// is undone by it.
    pub fn set_model_defaults(&mut self, defaults: BTreeMap<String, ModelCollider>) {
        self.document.set_model_defaults(defaults);
        self.share_measured(Measure::Defaults);
        self.solids_stale();
    }

    /// Marks what was derived from the solids of the models to be made again: a hand-over
    /// changes them without the document.
    fn solids_stale(&mut self) {
        self.nav_stale();
        self.perception_stale();
        self.sync_walks();
    }

    /// Gives the kind `what` of what the document was just handed to every world in the
    /// history and to the running world, as the one piece the document keeps
    /// ([`World::share_measured`]): each of them has what a hand-over of its own would have
    /// left it, and a copy or a comparison between them reads none of it. A running world
    /// that only changed its derived data is valid, so replacing it cannot fail; if it did,
    /// the simulation would keep what it had.
    fn share_measured(&mut self, what: Measure) {
        let handed = self.document.measured().clone();
        for world in self.history_worlds() {
            world.share_measured(what, &handed);
        }
        if let Some(sim) = self.live.as_mut() {
            let mut running = sim.world().clone();
            running.share_measured(what, &handed);
            let _ = sim.replace_world(running);
        }
    }

    /// Hands over the sockets of the model assets (by asset path, then by name), which the host
    /// derived from the assets' glTF nodes `socket_<name>`: they replace those of the document,
    /// of every world in the history and of the running world, so attachments can be mounted
    /// and placed. Derived data: neither revision changes and nothing is undone by it.
    pub fn set_model_sockets(&mut self, sockets: BTreeMap<String, BTreeMap<String, Socket>>) {
        self.document.set_model_sockets(sockets);
        self.share_measured(Measure::Sockets);
        self.perception_stale();
    }

    /// Hands over what the host measured for the first person of the model assets (the hold
    /// a model's file declares, the centre of an optic's lens), for the document, every world
    /// in the history and the running world ([`World::set_model_holds`]). Derived data:
    /// neither revision changes and nothing is undone by it.
    pub fn set_model_holds(&mut self, held: gamecraft_world::HeldModels) {
        self.document.set_model_holds(held);
        self.share_measured(Measure::Holds);
        self.perception_stale();
    }

    /// Hands over the clips of the model assets as the host read them (by asset path;
    /// [`gamecraft_world::ModelClips`], [`World::set_model_clips`]): each clip's name,
    /// length and whether it loops, what `anim.play` checks a clip's name against and times a
    /// play with. They replace those of the document, of every world in the history and of the
    /// running world. Derived data: neither revision changes and nothing is undone by it.
    pub fn set_model_clips(&mut self, clips: gamecraft_world::ModelClips) {
        self.document.set_model_clips(clips);
        self.share_measured(Measure::Clips);
        self.perception_stale();
    }

    /// Hands over the named nodes the host measured of the model assets (by asset path,
    /// then by base name; [`gamecraft_world::Nodes`], [`World::set_model_nodes`]): they
    /// replace those of the document, of every world in the history and of the running
    /// world, where a launcher's loose parts start from and collide as from the next shot.
    /// Derived data: neither revision changes and nothing is undone by it.
    pub fn set_model_nodes(&mut self, nodes: gamecraft_world::Nodes) {
        self.document.set_model_nodes(nodes);
        self.share_measured(Measure::Nodes);
        self.perception_stale();
    }

    /// Hands over the ammunition catalog the document's launchers name (a project's
    /// `ammo.json` files, merged; [`gamecraft_world::World::set_ammo_catalog`]): it replaces
    /// that of the document, of every world in the history and of the running world, where a
    /// launcher's next round is found from the next shot. Data of the pack, not of the
    /// document: neither revision changes and nothing is undone by it.
    pub fn set_ammo_catalog(&mut self, catalog: Vec<gamecraft_world::Ammo>) {
        self.document.set_ammo_catalog(catalog);
        self.share_measured(Measure::Ammo);
        self.perception_stale();
    }

    /// Hands over the kinds of road marking the roads' `markings` name (a project's
    /// `markings.json` files, merged by id; [`gamecraft_world::World::set_marking_catalog`]):
    /// they replace the document's, those of every world in the history and of the running
    /// world, and stand over the engine's own kinds of the same id. Data of the packs, not of
    /// the document: neither revision changes and nothing is undone by it.
    pub fn set_marking_catalog(&mut self, catalog: Vec<gamecraft_world::MarkingKind>) {
        self.document.set_marking_catalog(catalog);
        self.share_measured(Measure::Markings);
        self.perception_stale();
    }

    /// Hands over the effect presets the document's effects name beside the engine's (a
    /// project's `effects.json` files, layered by id;
    /// [`gamecraft_world::World::set_effect_presets`]): they replace the document's, those of
    /// every world in the history and of the running world, and stand over the engine's own
    /// of the same id, where the `effect` component, a material's `effect` and `effect.emit`
    /// and `effect.burst` find them. Data of the packs, not of the document: neither revision
    /// changes and nothing is undone by it.
    pub fn set_effect_presets(&mut self, presets: Vec<gamecraft_world::EffectPreset>) {
        self.document.set_effect_presets(presets);
        self.share_measured(Measure::Presets);
        self.perception_stale();
    }

    /// Hands over the materials the packs give (a project's `materials.json` files, layered by
    /// name; [`gamecraft_world::World::set_material_catalog`]), after the effect presets they
    /// may name: they replace the document's, those of every world in the history and of the
    /// running world, and stand under the world's own entries. Data of the packs, not of the
    /// document: neither revision changes and nothing is undone by it.
    pub fn set_material_catalog(&mut self, materials: BTreeMap<String, gamecraft_world::Material>) {
        self.document.set_material_catalog(materials);
        self.share_measured(Measure::Materials);
        self.perception_stale();
    }

    /// Changes the document through `change`, as a command of the Play scope does when what
    /// it sets is declared in the document rather than in a running simulation: the change is
    /// validated as a change of the document, becomes one undo step and makes the next view
    /// another. Nothing while a simulation runs (the running world is the document's then,
    /// and the caller says why).
    pub(crate) fn change_document(
        &mut self,
        change: impl FnOnce(&mut World) -> Result<(), CommandError>,
    ) -> Result<(), CommandError> {
        let mut world = self.document.clone();
        change(&mut world)?;
        world
            .validate_change(&self.document)
            .map_err(crate::error::failed)?;
        self.validated = Some(world.clone());
        if world != self.document {
            self.set_document(world, None);
        }
        Ok(())
    }

    /// A host opened a file or started a new world: stops any simulation, makes `world` the
    /// document and clears the history (inside a transaction: when it succeeds).
    pub fn replace_document(&mut self, world: World) {
        let ground_changed = !self.document.same_ground(&world);
        self.live = None;
        self.play = PlayLog::new();
        // Another world: nothing of the one before plays.
        self.mixer.get_mut().reset();
        self.document = world;
        if self.in_transaction {
            self.cleared_in_transaction = true;
        } else {
            self.undo.clear();
            self.redo.clear();
        }
        self.revision += 1;
        self.view_revision += 1;
        self.refresh_heights(None, ground_changed);
        self.perception_stale();
    }

    /// Runs `f`, which may run any commands; all or nothing.
    ///
    /// On `Err` the document, the history, the play state and both revisions are exactly as
    /// before. On `Ok` the document changes of the whole closure are one undo step (none when
    /// the document ended as it was). A transaction inside a transaction joins the outer one;
    /// `undo` and `redo` are refused inside one.
    pub fn transaction<T>(
        &mut self,
        f: impl FnOnce(&mut Session) -> Result<T, CommandError>,
    ) -> Result<T, CommandError> {
        if self.in_transaction {
            return f(self);
        }
        let document = self.document.clone();
        let live = self.live.clone();
        let heights = self.heights.clone();
        let play = self.play.clone();
        let turns = Arc::clone(&self.turns);
        let debug = self.debug.get_mut().clone();
        let mixer = self.mixer.borrow().clone();
        let mark = self.journal_mark();
        self.journal_stash = None;
        let (revision, view_revision) = (self.revision, self.view_revision);
        let resume_revision = self.resume_revision;
        self.in_transaction = true;
        self.cleared_in_transaction = false;
        self.transaction_by.clear();
        self.noted_run = None;
        let outcome = f(self);
        self.in_transaction = false;
        let cleared = std::mem::take(&mut self.cleared_in_transaction);
        let by = std::mem::take(&mut self.transaction_by);
        let stash = self.journal_stash.take();
        match outcome {
            Ok(value) => {
                if cleared {
                    self.undo.clear();
                    self.redo.clear();
                } else if self.document != document {
                    self.push_undo(UndoStep {
                        world: document,
                        by,
                    });
                    self.redo.clear();
                }
                Ok(value)
            }
            Err(e) => {
                self.document = document;
                self.live = live;
                self.heights = heights;
                self.play = play;
                self.turns = turns;
                *self.debug.get_mut() = debug;
                *self.mixer.get_mut() = mixer;
                // A `sim.start` or `sim.load` inside the run put the journal there was
                // aside: back in its place. Then the journal as it was at the start, whether
                // it was put aside or went on: entries recorded before the start or the load
                // are gone with the run that rolled them back.
                if let Some(old) = stash {
                    self.journal = old;
                }
                if let (Some(journal), Some((len, end, truncated, cut_short, reads_count))) =
                    (&mut self.journal, mark)
                {
                    journal.entries.truncate(len);
                    journal.end = end;
                    journal.truncated = truncated;
                    journal.cut_short = cut_short;
                    journal.reads_count = reads_count;
                }
                self.revision = revision;
                self.view_revision = view_revision;
                self.resume_revision = resume_revision;
                // What was kept of a document inside the run is not the one shown again.
                self.perception_stale();
                Err(e)
            }
        }
    }
}
