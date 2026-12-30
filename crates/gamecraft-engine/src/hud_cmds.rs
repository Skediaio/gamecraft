//! The HUD as data, on the engine's side: the bindings (the player character's state by name,
//! worked out headless and pure from the session, and a variable of the world by
//! `var.<name>`), the profiles a host handed over, the choice
//! of one, and the commands `hud.list`, `hud.set`, `hud.state` and `hud.check`
//! (`docs/design/hud.md`).
//!
//! Nothing here is in the world, the state hash or the journal: the choice of a profile is the
//! window's (the session's, as a host holds it), and what the bindings remember of the last
//! seconds (a shot, a hit, a check of the magazine) is kept in the play log, a picture's and a
//! HUD's, never hashed. `hud.state` is the oracle: what the renderer draws is exactly what it
//! reports.

use crate::error::{CommandError, bad, failed};
use crate::params::Params;
use crate::session::{Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, param, spec};
use gamecraft_project::hud::{
    BINDINGS, BUILTIN_ID, HudCatalog, HudEntry, Notice, Profile, Shown, ViewKind, builtin,
    evaluate, is_record_binding, is_var_binding,
};
use gamecraft_project::locale::Fallback;
use gamecraft_sim::{Event, EventKind, Shots, TICK_HZ};
use gamecraft_world::{Entity, EntityId, Seat, VarValue, World};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[
    Registration {
        spec: list_spec,
        handler: Handler::Query(list),
    },
    Registration {
        spec: set_spec,
        handler: Handler::Play(set),
    },
    Registration {
        spec: state_spec,
        handler: Handler::Query(state),
    },
    Registration {
        spec: check_spec,
        handler: Handler::Play(check),
    },
];

/// How long `weapon.checking` stays true after `hud.check` (the input action
/// `check_magazine`), seconds.
pub const CHECK_S: f64 = 3.0;
/// How long `weapon.recent` stays true after a shot, a reload, a change of fire mode or a
/// check, seconds: the ammunition is shown for this long, as the window always did.
pub const RECENT_S: f64 = 3.0;
/// How long `damage.flash_s` counts down after a hit on the character, seconds.
pub const FLASH_S: f64 = 0.4;
/// The bleeding rate that reads 1 in `health.bleeding`, millilitres per minute.
pub const BLEEDING_FULL_ML_PER_MIN: f64 = 500.0;
/// What `death.s` reads for a character that is down but whose going down the HUD did not
/// see (the world started so): long enough ago for every fade to be over, seconds.
pub const NO_RECORD_S: f64 = 3600.0;

/// What the bindings remember of the running world's last seconds, by character, in ticks.
/// A picture's, never hashed; bounded by the number of characters.
#[derive(Clone, Debug, Default)]
pub(crate) struct Memory {
    /// The last shot, reload, change of fire mode or dry pull of each launcher's owner.
    weapon: BTreeMap<EntityId, u64>,
    /// The last check of the magazine.
    check: BTreeMap<EntityId, u64>,
    /// The last tick a shot of this shooter hit an entity.
    landed: BTreeMap<EntityId, u64>,
    /// The last tick this entity was hit.
    hurt: BTreeMap<EntityId, u64>,
    /// Who hit this entity last, and how far away they were, metres.
    hurt_by: BTreeMap<EntityId, (EntityId, f64)>,
    /// The tick this entity went down.
    down: BTreeMap<EntityId, u64>,
}

/// Remembers what a tick's events and shots mean for the HUD.
pub(crate) fn note(session: &mut Session, events: &[Event], shots: &[Shots]) {
    let mut memory = std::mem::take(&mut session.play_mut().hud);
    let distance = |session: &Session, a: EntityId, b: EntityId| -> f64 {
        let world = session.current_world();
        match (world.entity(a), world.entity(b)) {
            (Some(a), Some(b)) => {
                let d: f64 = a
                    .position
                    .iter()
                    .zip(b.position.iter())
                    .map(|(x, y)| (x - y) * (x - y))
                    .sum::<f64>()
                    .sqrt();
                if d.is_finite() { d } else { 0.0 }
            }
            _ => 0.0,
        }
    };
    for shot in shots {
        if shot.fired.fires() || shot.fired.reloads() || shot.fired.selects() || shot.fired.is_dry()
        {
            memory.weapon.insert(shot.entity, shot.tick);
        }
    }
    for event in events {
        match &event.kind {
            EventKind::Hit {
                shooter,
                target: Some(target),
                ..
            } if shooter != target => {
                memory.landed.insert(*shooter, event.tick);
                memory.hurt.insert(*target, event.tick);
                let d = distance(session, *shooter, *target);
                memory.hurt_by.insert(*target, (*shooter, d));
            }
            EventKind::Down { who, target, .. } => {
                memory.down.insert(*target, event.tick);
                if !memory.hurt_by.contains_key(target) && who != target {
                    let d = distance(session, *who, *target);
                    memory.hurt_by.insert(*target, (*who, d));
                }
            }
            _ => {}
        }
    }
    session.play_mut().hud = memory;
}

/// The profiles a host handed over, which of them is allowed and chosen, and the names of the
/// keys the prompts show. The window's, outside the world.
#[derive(Clone, Debug, Default)]
pub(crate) struct Setup {
    catalog: Vec<HudEntry>,
    pub(crate) default: Option<String>,
    choice: Option<String>,
    keys: BTreeMap<String, String>,
}

/// What `profile` shows for a character, with the profile.
#[derive(Clone, Debug)]
pub struct HudShown {
    /// The profile.
    pub profile: Arc<Profile>,
    /// The character the bindings were read from; `None` when the world has none (everything
    /// read null).
    pub who: Option<EntityId>,
    /// One entry per widget.
    pub shown: Vec<Shown>,
}

impl Session {
    /// Hands over the HUD profiles of the open project and the default
    /// ([`gamecraft_project::Project::hud_catalog`]); an empty catalog leaves only the
    /// built-in profile. The chosen profile is kept when it still exists.
    pub fn set_hud_catalog(&mut self, catalog: HudCatalog) {
        let setup = &mut self.hud;
        setup.catalog = catalog.profiles;
        setup.default = catalog.default;
        if setup.choice.as_ref().is_some_and(|id| {
            !setup.catalog.iter().any(|e| &e.profile.id == id) && id != BUILTIN_ID
        }) {
            setup.choice = None;
        }
    }

    /// The names of the keys the prompts of the profiles show, by action (`interact` to `F`):
    /// the host's controls say them.
    pub fn set_hud_keys(&mut self, keys: BTreeMap<String, String>) {
        self.hud.keys = keys;
    }

    /// The actions the prompts of the profiles name, each once: what a host looks up the keys
    /// of ([`Session::set_hud_keys`]).
    pub fn hud_key_actions(&self) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        for entry in &self.hud.catalog {
            for widget in &entry.profile.widgets {
                if let gamecraft_project::hud::Kind::Prompt { key_action, .. } = &widget.kind {
                    out.insert(key_action.clone());
                }
            }
        }
        for widget in &builtin().widgets {
            if let gamecraft_project::hud::Kind::Prompt { key_action, .. } = &widget.kind {
                out.insert(key_action.clone());
            }
        }
        out
    }

    /// The images of every profile, paths inside `assets/`: what a host hands the renderer.
    pub fn hud_images(&self) -> Vec<String> {
        let mut out: BTreeSet<String> = BTreeSet::new();
        for entry in &self.hud.catalog {
            out.extend(entry.profile.images().into_iter().map(str::to_string));
        }
        out.into_iter().collect()
    }

    /// Every profile there is: the packs' in load order, then the built-in one.
    pub(crate) fn hud_all(&self) -> Vec<HudEntry> {
        let mut all = self.hud.catalog.clone();
        if !all.iter().any(|e| e.profile.id == BUILTIN_ID) {
            all.push(HudEntry {
                profile: builtin(),
                pack: None,
            });
        }
        all
    }

    /// The ids of the profiles the world allows (`view.hud_profiles`; empty allows all), in
    /// the order of [`Session::hud_all`].
    pub(crate) fn hud_allowed(&self) -> Vec<String> {
        let narrowed = &self.current_world().view.hud_profiles;
        self.hud_all()
            .iter()
            .map(|e| e.profile.id.clone())
            .filter(|id| narrowed.is_empty() || narrowed.contains(id))
            .collect()
    }

    /// The id of the profile in use: the choice when it is allowed, else the packs' default
    /// when allowed, else the first allowed, else the built-in profile.
    pub fn hud_current_id(&self) -> String {
        let allowed = self.hud_allowed();
        let pick = |id: &Option<String>| id.clone().filter(|id| allowed.contains(id));
        pick(&self.hud.choice)
            .or_else(|| pick(&self.hud.default))
            .or_else(|| allowed.first().cloned())
            .unwrap_or_else(|| BUILTIN_ID.to_string())
    }

    /// The profile `id` (any profile there is, allowed or not).
    pub(crate) fn hud_profile(&self, id: &str) -> Option<Arc<Profile>> {
        self.hud_all()
            .into_iter()
            .find(|e| e.profile.id == id)
            .map(|e| e.profile)
    }

    /// The character whose HUD it is when none is named: the first character of the world in
    /// id order, as the window follows it.
    pub fn hud_default_player(&self) -> Option<EntityId> {
        self.current_world()
            .entities()
            .find(|e| e.character().is_some())
            .map(|e| e.id)
    }

    /// The character whose HUD a view that follows `entity` shows (2026-12-08): `entity`
    /// itself when it is a character, or neither a character nor a vehicle. For a vehicle, the
    /// character seated in it that the view belongs to: the world's player character
    /// ([`Session::hud_default_player`], the one the window follows) when it sits in this
    /// vehicle, else the occupant of the driver's seat, else that of the first occupied seat in
    /// seat order. `None` for a vehicle nobody sits in: a document's (a kept world has nobody
    /// seated), one whose seats are free or that has none. [`Session::hud_shown`] then shows
    /// the player character's, so the window and a picture (`view.render`'s `hud`) draw by one
    /// rule. A pure read that never fails: an occupant that is gone or no longer a character is
    /// passed over, whatever became of the seat list.
    pub fn hud_character_of(&self, entity: EntityId) -> Option<EntityId> {
        let world = self.current_world();
        let Some(target) = world.entity(entity) else {
            return Some(entity);
        };
        let Some(vehicle) = target.vehicle().filter(|_| target.character().is_none()) else {
            return Some(entity);
        };
        // While nothing plays nobody sits anywhere.
        let sim = self.live()?;
        let occupants = sim.seat_occupants(entity);
        let is_character =
            |who: EntityId| world.entity(who).is_some_and(|e| e.character().is_some());
        // The character in the seat at `index`, when there is one and it is a character still.
        let seated = |index: usize| {
            occupants
                .get(index)
                .copied()
                .flatten()
                .filter(|who| is_character(*who))
        };
        if let Some(player) = self
            .hud_default_player()
            .filter(|player| occupants.contains(&Some(*player)))
        {
            return Some(player);
        }
        if let Some(driver) = vehicle
            .seats
            .iter()
            .position(Seat::is_driver)
            .and_then(&seated)
        {
            return Some(driver);
        }
        (0..occupants.len()).find_map(seated)
    }

    /// What the HUD shows in `view` for `who`, with `profile` (the one in use when `None`):
    /// the default player when `who` is `None`, and for a vehicle the character seated in it
    /// that the view belongs to ([`Session::hud_character_of`]), so a picture whose camera
    /// follows a vehicle draws the dashboard of whoever sits in it, as the window does for the
    /// player. The renderer draws exactly this, and `hud.state` reports it. An unknown profile
    /// is an error naming the ones there are.
    ///
    /// A widget bound to `var.<name>` reads the world variable `name` of the running world
    /// (the document's when nothing is played): null when there is none. A `notices` widget
    /// shows the messages for `who` that still show ([`Session::hud_notices`]).
    pub fn hud_shown(
        &self,
        profile: Option<&str>,
        who: Option<EntityId>,
        view: ViewKind,
    ) -> Result<HudShown, String> {
        let id = profile.map_or_else(|| self.hud_current_id(), str::to_string);
        let profile = self.hud_profile(&id).ok_or_else(|| {
            let ids: Vec<String> = self
                .hud_all()
                .iter()
                .map(|e| e.profile.id.clone())
                .collect();
            format!(
                "`{id}` is not a HUD profile; the profiles are {}",
                ids.join(", ")
            )
        })?;
        let who = who
            .and_then(|followed| self.hud_character_of(followed))
            .or_else(|| self.hud_default_player());
        let values = who.map_or_else(BTreeMap::new, |who| bindings(self, who));
        // A widget's binding: the character's state by name, else a variable of the world or
        // a record of the player's.
        let lookup = |name: &str| {
            values
                .get(name)
                .cloned()
                .unwrap_or_else(|| variable(self, name))
        };
        let keys = |action: &str| self.hud.keys.get(action).cloned();
        let notices = self.hud_notices(who);
        let shown = evaluate(&profile, view, &lookup, &keys, &self.texts(), &notices);
        Ok(HudShown {
            profile,
            who,
            shown,
        })
    }

    /// The notices showing for character `who` (only those for everyone when `None`), in the
    /// order they were shown: what a `notices` widget draws and `hud.state` lists. While
    /// playing only, since messages are for players. They are the session's play log's, like
    /// the HUD's memory: never in the world or the state hash (a `message.show` an agent sends
    /// is journaled as every play command is; a script's or a trigger's is derived on replay).
    pub(crate) fn hud_notices(&self, who: Option<EntityId>) -> Vec<Notice> {
        let Some(sim) = self.live() else {
            return Vec::new();
        };
        let tick = sim.tick();
        let world = self.current_world();
        let texts = self.texts();
        self.play()
            .messages
            .iter()
            .filter(|m| who.is_none_or(|id| m.is_for(world, id)))
            .map(|m| Notice {
                text: m.words(&texts),
                text_key: m.by_key.as_ref().map(|keyed| keyed.key.clone()),
                role: m.role,
                left_s: m.until_tick.saturating_sub(tick) as f64 / f64::from(TICK_HZ),
            })
            .collect()
    }
}

/// How a binding names the entity `id`: its name, or `entity <id>` while it has none.
fn called(world: &World, id: EntityId) -> String {
    world.entity(id).map_or_else(
        || format!("entity {}", id.0),
        |entity| {
            if entity.name.trim().is_empty() {
                format!("entity {}", id.0)
            } else {
                entity.name.clone()
            }
        },
    )
}

fn seconds_since(now: u64, then: u64) -> f64 {
    now.saturating_sub(then) as f64 / f64::from(TICK_HZ)
}

/// Kilometres per hour for a metre per second (`vehicle.speed_kmh`).
pub const KMH_PER_MPS: f64 = 3.6;

/// A number of the dashboard as a binding reads it: `null` when it is not finite, so a speed
/// or an engine speed the simulation could not make sense of draws nothing, never words that
/// are not a number and never a panic.
fn reading(value: f64) -> Value {
    if value.is_finite() {
        json!(value)
    } else {
        Value::Null
    }
}

/// What a `var.<name>` or a `record.<name>` binding reads: the variable `<name>` of the
/// world, of any kind (a number, a boolean or a text), or the record `<name>` of the player's
/// runs beside the world (`record.set`); else `null` (no such variable or record, or a name
/// that is neither).
fn variable(session: &Session, binding: &str) -> Value {
    if let Some(record) = is_record_binding(binding) {
        return session
            .record_value(record)
            .map_or(Value::Null, |value| json!(value));
    }
    is_var_binding(binding)
        .and_then(|name| session.current_world().vars.get(name))
        .map_or(Value::Null, VarValue::to_json)
}

/// The launcher of character `who` in a world that is not played: its own, the one of the
/// `weapons` slot it holds, or the one of the weapon item in its hands.
fn document_launcher(world: &World, who: EntityId) -> Option<&gamecraft_world::Launcher> {
    let entity = world.entity(who)?;
    if let Some(launcher) = entity.launcher() {
        return Some(launcher);
    }
    if let Some(weapons) = entity.weapons() {
        return weapons.slots.get(weapons.active).map(|slot| &slot.launcher);
    }
    world
        .held_weapon_of(entity.id)
        .and_then(|item| world.entity(item))
        .and_then(Entity::launcher)
}

/// Every binding of character `who` now, by name: `null` for one whose mechanism does not
/// exist or does not apply (a weapon binding of a character without a launcher, the
/// interactable of a world that is not played). A pure read of the session.
pub fn bindings(session: &Session, who: EntityId) -> BTreeMap<&'static str, Value> {
    let mut out: BTreeMap<&'static str, Value> =
        BTreeMap::from_iter(BINDINGS.iter().map(|(name, _)| (*name, Value::Null)));
    let world: &World = session.current_world();
    let Some(entity) = world.entity(who) else {
        return out;
    };
    let sim = session.live();
    let now = sim.map(gamecraft_sim::Sim::tick);
    let memory = &session.play().hud;
    let mut set = |name: &'static str, value: Value| {
        out.insert(name, value);
    };
    // The weapon in the hands.
    let launcher = match sim {
        Some(sim) => sim.launcher_of(who),
        None => document_launcher(world, who),
    };
    if let Some(weapons) = entity.weapons() {
        let active = sim
            .and_then(|s| s.carried(who))
            .map_or(weapons.active, |kept| kept.active);
        if let Some(slot) = weapons.slots.get(active) {
            set("weapon.name", json!(slot.name));
        }
        set(
            "weapon.switching",
            json!(
                sim.and_then(|s| s.carried(who))
                    .is_some_and(|kept| kept.switching.is_some())
            ),
        );
    }
    if let Some(launcher) = launcher {
        let mode = match sim {
            Some(sim) => sim.fire_mode(who).map(|m| m.name().to_string()),
            None => launcher
                .fire_modes
                .as_ref()
                .and_then(|modes| modes.first())
                .map(|m| m.name().to_string()),
        };
        set("weapon.mode", json!(mode));
        let magazine = sim.and_then(|s| s.magazine_of(who));
        // A fed weapon (an item with a `well` slot) fires from the magazine item in its well:
        // its rounds are that magazine's (played: as the simulation keeps them, a chambered
        // round included) and its capacity the magazine's own, never the launcher's default.
        // With an empty well the capacity is that of nothing: null, and so no share. Anything
        // else reads the launcher's own magazine.
        let fed = world
            .held_weapon_of(who)
            .and_then(|w| world.entity(w))
            .filter(|w| w.is_fed());
        let well = fed
            .and_then(|w| world.well_magazine_of(w.id))
            .and_then(Entity::magazine);
        let (rounds, capacity) = if fed.is_some() {
            let at_rest =
                |m: &gamecraft_world::Magazine| u32::try_from(m.round_count()).unwrap_or(u32::MAX);
            (
                magazine.map_or_else(|| well.map_or(0, at_rest), |m| m.left),
                well.map(|m| m.capacity),
            )
        } else {
            (
                magazine.map_or(launcher.magazine, |m| m.left),
                Some(launcher.magazine),
            )
        };
        set("weapon.magazine.rounds", json!(rounds));
        if let Some(capacity) = capacity {
            set("weapon.magazine.capacity", json!(capacity));
            if capacity > 0 {
                set(
                    "weapon.magazine.share",
                    json!((f64::from(rounds) / f64::from(capacity)).clamp(0.0, 1.0)),
                );
            }
        }
        set(
            "weapon.magazine.round_top",
            json!(sim.and_then(|s| s.next_round(who))),
        );
        set(
            "weapon.reloading",
            json!(magazine.is_some_and(|m| m.reloading)),
        );
        let within = |map: &BTreeMap<EntityId, u64>, limit_s: f64| {
            matches!((now, map.get(&who)), (Some(now), Some(then))
                if seconds_since(now, *then) < limit_s)
        };
        set("weapon.checking", json!(within(&memory.check, CHECK_S)));
        set(
            "weapon.recent",
            json!(within(&memory.weapon, RECENT_S) || within(&memory.check, RECENT_S)),
        );
    }
    // The body.
    if entity.character().is_some() {
        let stance = sim
            .and_then(|s| s.posture(who))
            .map_or("stand", |p| p.stance().name());
        set("stance", json!(stance));
        set(
            "heading_deg",
            json!(gamecraft_math::wrap_deg(-entity.rotation_y_deg)),
        );
    }
    if let Some(health) = entity.health() {
        if health.max > 0.0 {
            set(
                "health.share",
                json!((health.current / health.max).clamp(0.0, 1.0)),
            );
        }
        set("health.down", json!(health.is_down()));
        // Down and alive is the simulation's record of a character whose `health` has its
        // `incapacitation` block on; dead is health 0 without a record that lives (a world
        // without the block, a death while down, or the document while editing). The clock
        // is whole seconds, rounded up, and null while the character is stabilised.
        let downed = sim.and_then(|s| s.downed(who));
        let dead = health.is_down() && downed.as_ref().is_none_or(gamecraft_sim::Downed::is_dead);
        set("health.dead", json!(dead));
        set(
            "health.down_dies_in_s",
            json!(
                downed
                    .filter(|d| !d.is_dead())
                    .and_then(|d| d.dies_in_s(now.unwrap_or(0)))
                    .map(f64::ceil)
            ),
        );
        if let Some(sim) = sim {
            let rate = sim.bleeding(who).map_or(0.0, |blood| blood.ml_per_min);
            set(
                "health.bleeding",
                json!((rate / BLEEDING_FULL_ML_PER_MIN).clamp(0.0, 1.0)),
            );
        }
    }
    // The wounds and the treatments (`design/ballistics.md`, *Treatment by one key*): read
    // from the simulation's own record, the numbers `sim.state` lists under `wounds`,
    // `treating` and `applying`, never computed a second time. The worst zone is the one that
    // bleeds most now (`gamecraft_sim::Sim::worst_wound`).
    if let Some(sim) = sim {
        let bleeding = |w: &gamecraft_sim::WoundState<'_>| w.ml_per_min > 0.0;
        let wounds: Vec<gamecraft_sim::WoundState<'_>> = sim.wounds(who).filter(bleeding).collect();
        set("wounds.count", json!(wounds.len()));
        set(
            "wounds.untreated",
            json!(
                wounds
                    .iter()
                    .filter(|w| !w.tourniquet && !w.dressed)
                    .count()
            ),
        );
        if let Some(worst) = sim.worst_wound(who) {
            set("wounds.worst", json!(worst.zone));
            set("wounds.worst_ml_per_min", json!(worst.ml_per_min));
            set("wounds.worst_dressed", json!(worst.dressed));
        }
        set(
            "wounds.blood_lost_ml",
            json!(sim.bleeding(who).map_or(0.0, |blood| blood.lost_ml)),
        );
        let tick = sim.tick();
        if let Some(applying) = sim.applying(who) {
            set("applying.kind", json!(applying.kind.name()));
            set("applying.zone", json!(applying.zone));
            set("applying.progress", json!(applying.progress(tick)));
            set("applying.left_s", json!(applying.left_s(tick)));
            set("applying.target", json!(called(world, applying.target)));
        }
        if let Some(treating) = sim.treating(who) {
            set("treating.kind", json!(treating.kind.name()));
            set("treating.zone", json!(treating.zone));
            set("treating.progress", json!(treating.progress(tick)));
            set("treating.left_s", json!(treating.left_s(tick)));
            set("treating.by", json!(called(world, treating.treater)));
        }
    }
    // The breath of a diver (`design/water.md`, *Diving and breath*), only while it keeps
    // one: from the tick its eye went under water until it is whole again.
    if let Some(diving) = sim.and_then(|s| s.diving(who)) {
        set("breath.under", json!(diving.under));
        set("breath.eye_depth_m", json!(diving.eye_depth_m));
        set("breath.left_s", json!(diving.left_s));
        set("breath.share", json!(diving.share));
    }
    // The vehicle it is seated in (`vehicle.enter`): the dashboard, as `vehicle.inspect`
    // reads the vehicle.
    if let Some(sim) = sim
        && let Some(seated) = sim.seated(who)
        && let Ok(vehicle) = sim.vehicle(seated.vehicle)
    {
        set("vehicle.speed_mps", reading(vehicle.speed_mps));
        set(
            "vehicle.speed_kmh",
            reading(vehicle.speed_mps * KMH_PER_MPS),
        );
        if let Some(drivetrain) = vehicle.drivetrain.as_ref() {
            set("vehicle.gear", json!(drivetrain.gear));
            set("vehicle.engine_rpm", reading(drivetrain.engine_rpm));
        } else if let Some(block) = sim
            .world()
            .entity(seated.vehicle)
            .and_then(|e| e.vehicle())
            .and_then(|v| v.drivetrain.as_ref())
        {
            // A vehicle at rest is not stepped, so the last step left nothing: a car with an
            // engine and a box stands in neutral, its engine at its idle.
            set("vehicle.gear", json!(0));
            set(
                "vehicle.engine_rpm",
                reading(block.engine.idle_rpm_or_first()),
            );
        }
    }
    // The world around it.
    if let Some(sim) = sim {
        // The prompt of what `interact` would act on now: an `interactable`'s, or the implicit
        // one of a lootable body or of an item on the ground (the simulation's one rule).
        set("interact.prompt", json!(sim.reached_prompt(who)));
        // The rigid body in its hands, how far a throw is charged, and where the body would
        // go if it left now (`docs/design/physics.md`, *Pick up and throw*); null with empty
        // hands, so a widget bound to one is not drawn.
        if let Some(held) = sim.holding(who) {
            let name = world.entity(held.body).map_or_else(
                || format!("entity {}", held.body.0),
                |body| {
                    if body.name.trim().is_empty() {
                        format!("entity {}", body.id.0)
                    } else {
                        body.name.clone()
                    }
                },
            );
            set("held.body", json!(name));
            set("throw.charge", json!(held.charge));
            if let Some(points) = sim.throw_arc(who) {
                set("throw.arc", json!(points));
            }
        }
    }
    if let Some(now) = now {
        if let Some(then) = memory.landed.get(&who) {
            set("hit.marker_s", json!(seconds_since(now, *then)));
        }
        let flash = memory
            .hurt
            .get(&who)
            .map_or(0.0, |then| (FLASH_S - seconds_since(now, *then)).max(0.0));
        set("damage.flash_s", json!(flash));
    }
    if entity.is_down() {
        let since = match (now, memory.down.get(&who)) {
            (Some(now), Some(then)) => seconds_since(now, *then),
            _ => NO_RECORD_S,
        };
        set("death.s", json!(since));
        if let Some((killer, metres)) = memory.hurt_by.get(&who)
            && let Some(name) = world.entity(*killer).map(|k| {
                if k.name.trim().is_empty() {
                    format!("entity {}", k.id.0)
                } else {
                    k.name.clone()
                }
            })
        {
            set("death.killer", json!(name));
            set("death.killer_m", json!(metres));
        }
    }
    out
}

fn list_spec() -> CommandSpec {
    spec(
        "hud.list",
        "List HUD Profiles",
        "Lists the HUD profiles there are (the packs' `hud/<id>.json` files and the engine's own \
         `builtin`), the one a pack makes the default, the ones the world allows \
         (`view.set`'s `hud_profiles`; all when it lists none) and the one in use. The choice of \
         a profile is the window's, outside the world, the state hash and the journal.",
        vec![],
        "{profiles: [{id, name, pack (null for builtin)}], default, allowed: [ids], current}",
        json!({}),
    )
}

fn list(session: &Session, _p: Params<'_>) -> Result<Value, CommandError> {
    let profiles: Vec<Value> = session
        .hud_all()
        .iter()
        .map(|e| {
            json!({
                "id": e.profile.id,
                "name": e.profile.display_name(&session.texts()),
                "pack": e.pack,
            })
        })
        .collect();
    Ok(json!({
        "profiles": profiles,
        "default": session.hud.default,
        "allowed": session.hud_allowed(),
        "current": session.hud_current_id(),
    }))
}

fn set_spec() -> CommandSpec {
    spec(
        "hud.set",
        "Set HUD Profile",
        "Chooses the HUD profile this window (or this host's pictures) uses. Refused for a \
         profile the world does not allow (`view.set`'s `hud_profiles`), naming the allowed \
         ones. Not part of the world, the state hash or the journal; it works with or without \
         a simulation.",
        vec![
            param(
                "profile",
                T::String,
                "The id of a profile `hud.list` shows.",
            )
            .required(),
        ],
        "{current}",
        json!({"profile": "builtin"}),
    )
    .play()
}

fn set(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    let id = p
        .str("profile")?
        .ok_or_else(|| bad("missing `profile` (the id of a profile `hud.list` shows)"))?;
    let known: Vec<String> = session
        .hud_all()
        .iter()
        .map(|e| e.profile.id.clone())
        .collect();
    if !known.iter().any(|k| k == id) {
        return Err(bad(format!(
            "`profile` is {id:?}; the profiles are {}",
            known.join(", ")
        )));
    }
    let allowed = session.hud_allowed();
    if !allowed.iter().any(|a| a == id) {
        return Err(failed(format!(
            "the world does not allow the HUD profile {id:?}; the allowed ones are {} \
             (`view.set` with `hud_profiles` changes the list)",
            allowed.join(", ")
        )));
    }
    session.hud.choice = Some(id.to_string());
    Ok(json!({"current": session.hud_current_id()}))
}

fn state_spec() -> CommandSpec {
    spec(
        "hud.state",
        "HUD State",
        "What the HUD would draw for a character now, without pixels: the profile, and for each \
         widget its kind, its binding and the bound value (null for a binding that has none: \
         a widget bound to null is not drawn), the words, image and strength it shows and \
         whether it is drawn. A widget may bind `var.<name>`, a world variable (a number, a \
         boolean or a text; null until it is set). The renderer draws exactly this \
         (`view.render`'s `hud`); the words are in the language in use (`lang`, \
         docs/design/locale.md), each by its key where the profile names one. `notices` lists \
         the messages showing for the character (message.show from a script, a trigger or a \
         game master), with the time each has left; a `notices` widget draws them, the newest \
         first, as its `lines`. An `arc` widget lists the world `points` it draws (the \
         binding `throw.arc`: where the body in the character's hands would go, \
         docs/design/physics.md, Pick up and throw). A world that is not played reads the \
         document: a full magazine, no memory of shots or hits, no interactable, no notices, \
         nothing held.",
        vec![
            param(
                "for",
                T::Entity,
                "The character whose state the bindings read: its id or name. A vehicle names \
                 the character seated in it that a view following it belongs to: the player's \
                 character when it sits in it, else the driver's, else the first occupied \
                 seat's; nobody in it, the player's character. Default: the first character of \
                 the world. The answer's `for` says whose it is.",
            ),
            param(
                "profile",
                T::String,
                "The id of the profile to evaluate (any `hud.list` shows). Default: the one in \
                 use.",
            ),
            param(
                "view",
                T::String,
                "The camera the HUD is drawn for: \"first\" (the character's eyes) or \"third\".",
            )
            .allowed(&["first", "third"])
            .default(json!("first")),
        ],
        "{profile, name, lang, missing (keys the language lacked), for (entity id | null), \
         view, widgets: [{index, kind, bind, value, text?, text_key? (the key of the language \
         files the words came from), image?, strength?, key?, points? (an arc widget), lines? \
         ([{text, text_key?, role, \
         left_s}] for a notices widget), drawn}], notices: [{text, key?, args?, to, role?, \
         recipients, shown_at_s, until_s, left_s}]}",
        json!({"for": "Scout"}),
    )
}

fn state(session: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let who = p.entity_named("for", session.current_world())?;
    let view = match p.str("view")? {
        Some(name) => ViewKind::parse(name).ok_or_else(|| {
            bad(format!(
                "`view` is {name:?}; it must be \"first\" or \"third\""
            ))
        })?,
        None => ViewKind::First,
    };
    let profile = p.str("profile")?;
    let shown = session
        .hud_shown(profile, who, view)
        .map_err(|why| bad(format!("`profile`: {why}")))?;
    Ok(shown_json(session, &shown, view))
}

/// A [`HudShown`] as `hud.state` answers it: the language in use, the profile's name in it,
/// per widget its words and, for a text by key, the key they came from, and the notices
/// showing for the character.
pub fn shown_json(session: &Session, shown: &HudShown, view: ViewKind) -> Value {
    let texts = session.texts();
    let widgets: Vec<Value> = shown
        .shown
        .iter()
        .map(|s| {
            let mut w = Map::new();
            w.insert("index".into(), json!(s.index));
            w.insert("kind".into(), json!(s.kind));
            w.insert("bind".into(), json!(s.bind));
            w.insert("value".into(), s.value.clone());
            if let Some(text) = &s.text {
                w.insert("text".into(), json!(text));
            }
            if let Some(key) = &s.text_key {
                w.insert("text_key".into(), json!(key));
            }
            if let Some(image) = &s.image {
                w.insert("image".into(), json!(image));
            }
            if let Some(strength) = s.strength {
                w.insert("strength".into(), json!(strength));
            }
            if let Some(key) = &s.key {
                w.insert("key".into(), json!(key));
            }
            if !s.points.is_empty() {
                w.insert("points".into(), json!(s.points));
            }
            if !s.lines.is_empty() {
                w.insert(
                    "lines".into(),
                    Value::Array(s.lines.iter().map(line_json).collect()),
                );
            }
            w.insert("drawn".into(), json!(s.drawn));
            Value::Object(w)
        })
        .collect();
    let mut out = Map::new();
    out.insert("profile".into(), json!(shown.profile.id));
    out.insert("name".into(), json!(shown.profile.display_name(&texts)));
    out.insert("lang".into(), json!(session.language()));
    out.insert(
        "missing".into(),
        json!(
            shown
                .profile
                .keys()
                .into_iter()
                .filter(|key| session.locale_found(key) != Fallback::Language)
                .collect::<Vec<String>>()
        ),
    );
    out.insert("for".into(), json!(shown.who.map(|id| id.0)));
    out.insert("view".into(), json!(view.name()));
    out.insert("widgets".into(), Value::Array(widgets));
    out.insert("notices".into(), notices_json(session, shown.who));
    Value::Object(out)
}

/// A notice as `hud.state` lists it in a `notices` widget's `lines`.
fn line_json(line: &Notice) -> Value {
    let mut out = Map::new();
    out.insert("text".into(), json!(line.text));
    if let Some(key) = &line.text_key {
        out.insert("text_key".into(), json!(key));
    }
    out.insert("role".into(), json!(line.role.map(|role| role.name())));
    out.insert("left_s".into(), json!(line.left_s));
    Value::Object(out)
}

/// The notices showing for character `who` (only those for everyone when `None`), as
/// `message.show` answers them with how long each has left (`left_s`); empty when nothing is
/// played.
fn notices_json(session: &Session, who: Option<EntityId>) -> Value {
    let Some(sim) = session.live() else {
        return Value::Array(Vec::new());
    };
    let tick = sim.tick();
    let world = session.current_world();
    let ids: Vec<EntityId> = sim.bodies().map(|(id, _)| id).collect();
    let texts = session.texts();
    Value::Array(
        session
            .play()
            .messages
            .iter()
            .filter(|m| who.is_none_or(|id| m.is_for(world, id)))
            .map(|m| {
                let mut value = m.to_json(world, ids.iter().copied(), &texts);
                if let Value::Object(map) = &mut value {
                    map.insert(
                        "left_s".into(),
                        json!(m.until_tick.saturating_sub(tick) as f64 / f64::from(TICK_HZ)),
                    );
                }
                value
            })
            .collect(),
    )
}

fn check_spec() -> CommandSpec {
    spec(
        "hud.check",
        "Check Magazine",
        "The character feels the weight of its magazine: `weapon.checking` reads true for 3 \
         seconds and the ammunition shows (`weapon.recent`), as the input action \
         `check_magazine` does in the window. Remembered for the HUD only: not in the world, \
         the state hash or the journal. Needs a simulation.",
        vec![param(
            "entity",
            T::Entity,
            "The character: its id or name. Default: the first character of the world.",
        )],
        "{entity, checking_s}",
        json!({"entity": "Scout"}),
    )
    .play()
}

fn check(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    let Some(sim) = session.live() else {
        return Err(failed(
            "no simulation is running; start one with sim.start, the HUD remembers what \
             happens while it plays",
        ));
    };
    let tick = sim.tick();
    let id = match p.entity_named("entity", sim.world())? {
        Some(id) => id,
        None => session
            .hud_default_player()
            .ok_or_else(|| failed("the world has no character to check a magazine"))?,
    };
    if session
        .current_world()
        .entity(id)
        .is_none_or(|e| e.character().is_none())
    {
        return Err(bad("`entity` must be a character"));
    }
    session.play_mut().hud.check.insert(id, tick);
    Ok(json!({"entity": id.0, "checking_s": CHECK_S}))
}

#[cfg(test)]
mod tests {
    use super::reading;
    use serde_json::{Value, json};

    /// A speed that is not a number is no reading: the binding is null and its widget is not
    /// drawn, whatever the simulation came to.
    #[test]
    fn a_reading_that_is_not_a_number_is_null() {
        assert_eq!(reading(f64::NAN), Value::Null);
        assert_eq!(reading(f64::INFINITY), Value::Null);
        assert_eq!(reading(f64::NEG_INFINITY), Value::Null);
        assert_eq!(reading(4.5), json!(4.5));
        assert_eq!(reading(0.0), json!(0.0));
    }
}
