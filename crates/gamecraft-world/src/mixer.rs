//! The mixer as data (`docs/design/sound.md`, *Music and the mixer*): the buses a sound goes
//! through before the speaker, each with a volume, a mute and a parent; the music tracks a
//! world names; and the ducks that turn one bus down while another sounds. The world's
//! `audio` entry holds them; a world without it has the five built-in buses alone and writes
//! the text it always wrote.
//!
//! Nothing here is simulation state: no character hears a bus, no rule reads a track and no
//! hash moves. The session reports it, the commands change it and the window mixes by it.

use gamecraft_math::Portable;
use serde::{Deserialize, Serialize};

use crate::World;
use crate::error::{Ctx, WorldError};
use crate::is_event_name;

/// The buses every world has: `master` at the top of every chain, and under it `effects`
/// (every simulated sound), `music`, `ui` and `voice`. A world may list one of them to
/// change its parent, its volume or its mute.
pub const BUILTIN_BUSES: [&str; 5] = ["master", "effects", "music", "ui", "voice"];
/// The top of every chain of buses.
pub const BUS_MASTER: &str = "master";
/// Every sound the simulation gives a `heard` event for, unless a layer names another bus.
pub const BUS_EFFECTS: &str = "effects";
/// Music, unless a track names another bus.
pub const BUS_MUSIC: &str = "music";
/// The interface: clicks and the like of a pack's screens.
pub const BUS_UI: &str = "ui";
/// Speech.
pub const BUS_VOICE: &str = "voice";

/// A bus's volume and a track's, decibels: -80 (what a mixer calls silence) to +12.
pub const VOLUME_MIN_DB: f64 = -80.0;
pub const VOLUME_MAX_DB: f64 = 12.0;
/// Most buses a world lists, beyond the built-in ones.
pub const MAX_BUSES: usize = 64;
/// Most buses in the chain from a bus up to `master`, both counted: a bus lies at most
/// fifteen under `master`.
pub const MAX_BUS_DEPTH: usize = 16;
/// Most characters in a bus's name or a track's id.
pub const MAX_NAME_CHARS: usize = 64;
/// Most tracks a world names.
pub const MAX_TRACKS: usize = 256;
/// Most files one track plays, one after another.
pub const MAX_TRACK_FILES: usize = 64;
/// Most ducks a world names.
pub const MAX_DUCKS: usize = 64;
/// A duck's depth, decibels: `amount_db` is from -80 (to silence) to 0 (none).
pub const DUCK_MIN_DB: f64 = -80.0;
/// Most a duck's attack or release lasts, seconds.
pub const DUCK_TIME_MAX_S: f64 = 60.0;

/// The `audio` entry of a world: its buses beyond the built-in ones (or a built-in one
/// changed), its music tracks and its ducks. Every list is written only where it is not
/// empty, and the entry only where the world says something.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Audio {
    /// Buses, in the order given; names unique. One named as a built-in bus replaces its
    /// settings.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub buses: Vec<Bus>,
    /// Music tracks, in the order given; ids unique.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub music: Vec<Track>,
    /// Ducks, in the order given; a `(bus, under)` pair is listed once.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ducks: Vec<Duck>,
}

/// The mixer of a world that says nothing: the built-in buses alone, which every world has.
pub static EMPTY_AUDIO: Audio = Audio {
    buses: Vec::new(),
    music: Vec::new(),
    ducks: Vec::new(),
};

/// One bus: a volume and a mute on the way of its sounds to its parent.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Bus {
    /// Its name, a plain name as an event's: 1 to [`MAX_NAME_CHARS`] ASCII letters, digits,
    /// `-`, `_` and `.`.
    pub name: String,
    /// The bus it feeds. Left out: `master`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// Its volume, decibels, [`VOLUME_MIN_DB`] to [`VOLUME_MAX_DB`]. Default 0.
    #[serde(skip_serializing_if = "is_zero")]
    pub volume_db: f64,
    /// Whether nothing of it sounds. Default false.
    #[serde(skip_serializing_if = "is_false")]
    pub muted: bool,
}

impl Default for Bus {
    fn default() -> Self {
        Bus {
            name: String::new(),
            parent: None,
            volume_db: 0.0,
            muted: false,
        }
    }
}

impl Bus {
    /// The bus it feeds: its parent, else `master`.
    pub fn parent_or_master(&self) -> &str {
        self.parent.as_deref().unwrap_or(BUS_MASTER)
    }

    /// Its own level, decibels: its volume, or silence (minus infinity) while muted.
    pub fn own_db(&self) -> f64 {
        if self.muted {
            f64::NEG_INFINITY
        } else {
            self.volume_db
        }
    }

    /// The bus as a file writes it when it differs from the built-in one of its name.
    pub fn named(name: &str, parent: Option<&str>, volume_db: f64, muted: bool) -> Bus {
        Bus {
            name: name.to_owned(),
            parent: parent.filter(|p| *p != BUS_MASTER).map(str::to_owned),
            volume_db,
            muted,
        }
    }
}

/// A music track: files under `assets/`, played one after another, on a bus.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Track {
    /// Its id, a plain name as an event's: what `music.play` names.
    pub id: String,
    /// The files, each a path under `assets/` to a `.wav` or an `.ogg` (Vorbis), with its
    /// licence record as every asset has; at least one, played in this order.
    pub files: Vec<String>,
    /// Whether the track starts again at its end. Default true.
    #[serde(rename = "loop", skip_serializing_if = "is_true")]
    pub loop_: bool,
    /// Its volume, decibels, [`VOLUME_MIN_DB`] to [`VOLUME_MAX_DB`]. Default 0.
    #[serde(skip_serializing_if = "is_zero")]
    pub volume_db: f64,
    /// The bus it plays on. Left out: `music`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bus: Option<String>,
}

impl Default for Track {
    fn default() -> Self {
        Track {
            id: String::new(),
            files: Vec::new(),
            loop_: true,
            volume_db: 0.0,
            bus: None,
        }
    }
}

impl Track {
    /// The bus it plays on: its own, else `music`.
    pub fn bus_or_music(&self) -> &str {
        self.bus.as_deref().unwrap_or(BUS_MUSIC)
    }
}

/// A duck: while a sound plays on `under`, `bus` is turned down by `amount_db`, in
/// `attack_s`, and comes back in `release_s` once it stops.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Duck {
    /// The bus that is turned down.
    pub bus: String,
    /// The bus whose sounding turns it down.
    pub under: String,
    /// How far down, decibels: [`DUCK_MIN_DB`] to 0.
    pub amount_db: f64,
    /// How long it takes to go down, seconds, 0 to [`DUCK_TIME_MAX_S`].
    pub attack_s: f64,
    /// How long it takes to come back, seconds, 0 to [`DUCK_TIME_MAX_S`].
    pub release_s: f64,
}

/// Whether `name` can name a bus or a track (`music`, `alarm_loop`, `ui.clicks`): 1 to
/// [`MAX_NAME_CHARS`] ASCII letters, digits, `-`, `_` and `.`, as a sound event is named.
pub fn is_bus_name(name: &str) -> bool {
    is_event_name(name)
}

/// Whether `path` is a sample file a track plays: under `assets/`, climbing nowhere, a `.wav`
/// or an `.ogg`, as a pack's manifest names its samples.
pub fn is_sample_path(path: &str) -> bool {
    if !path.starts_with("assets/")
        || path.contains('\\')
        || path.contains("//")
        || path.ends_with('/')
    {
        return false;
    }
    if path
        .split('/')
        .any(|part| part.is_empty() || part == ".." || part == ".")
    {
        return false;
    }
    let lower = path.to_ascii_lowercase();
    lower.ends_with(".wav") || lower.ends_with(".ogg")
}

/// The built-in bus `index` of [`BUILTIN_BUSES`], as every world has it.
fn builtin(index: usize) -> Bus {
    let name = BUILTIN_BUSES.get(index).copied().unwrap_or(BUS_MASTER);
    let parent = (name != BUS_MASTER).then_some(BUS_MASTER);
    Bus::named(name, parent, 0.0, false)
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

fn is_false(v: &bool) -> bool {
    !*v
}

fn is_true(v: &bool) -> bool {
    *v
}

impl Audio {
    /// Whether it lists nothing.
    pub fn is_empty(&self) -> bool {
        self.buses.is_empty() && self.music.is_empty() && self.ducks.is_empty()
    }

    /// The mixer of `world`: its `audio` entry, else the built-in buses alone.
    pub fn of(world: &World) -> &Audio {
        world.audio.as_ref().unwrap_or(&EMPTY_AUDIO)
    }

    /// Whether `name` is one of the built-in buses.
    pub fn is_builtin(name: &str) -> bool {
        BUILTIN_BUSES.contains(&name)
    }

    /// The bus `name`: a built-in one with what the world lists for it, or one of its own.
    /// `None` for a name that is no bus.
    pub fn bus(&self, name: &str) -> Option<Bus> {
        let listed = self.buses.iter().find(|b| b.name == name);
        if let Some(index) = BUILTIN_BUSES.iter().position(|b| *b == name) {
            let mut bus = builtin(index);
            if let Some(listed) = listed {
                bus.parent = listed.parent.clone();
                bus.volume_db = listed.volume_db;
                bus.muted = listed.muted;
            }
            return Some(bus);
        }
        listed.filter(|b| is_bus_name(&b.name)).cloned()
    }

    /// Every bus, the built-in ones first in the order of [`BUILTIN_BUSES`], then the others
    /// as the world lists them.
    pub fn all_buses(&self) -> Vec<Bus> {
        let mut out: Vec<Bus> = (0..BUILTIN_BUSES.len()).map(builtin).collect();
        for bus in &self.buses {
            match out.iter_mut().find(|b| b.name == bus.name) {
                Some(slot) => *slot = bus.clone(),
                None => out.push(bus.clone()),
            }
        }
        out
    }

    /// The bus `name` feeds: `None` for a name that is no bus. `master` feeds nothing.
    pub fn parent(&self, name: &str) -> Option<Option<String>> {
        let bus = self.bus(name)?;
        if bus.name == BUS_MASTER {
            return Some(None);
        }
        Some(Some(bus.parent_or_master().to_owned()))
    }

    /// The chain of `name`: itself, the bus it feeds, and so on up to `master`; `None` for
    /// a name that is no bus. A chain never walks more than [`MAX_BUS_DEPTH`] buses, so a
    /// world that was not validated cannot make it loop.
    pub fn chain(&self, name: &str) -> Option<Vec<String>> {
        let first = self.bus(name)?;
        let mut chain = vec![first.name.clone()];
        let mut current = first;
        while current.name != BUS_MASTER && chain.len() < MAX_BUS_DEPTH {
            let parent = current.parent_or_master().to_owned();
            if chain.contains(&parent) {
                break;
            }
            current = self.bus(&parent)?;
            chain.push(current.name.clone());
        }
        Some(chain)
    }

    /// The own level of the bus `name`, decibels ([`Bus::own_db`]); `None` for a name that is
    /// no bus.
    pub fn own_db(&self, name: &str) -> Option<f64> {
        self.bus(name).map(|bus| bus.own_db())
    }

    /// The gain of the bus `name`, decibels: the volumes of its chain from itself up to
    /// `master`, added; silence (minus infinity) when any of them is muted. So a bus at -6 dB
    /// under a parent at -6 dB gives -12 dB. `None` for a name that is no bus.
    pub fn gain_db(&self, name: &str) -> Option<f64> {
        let mut total = 0.0;
        for bus in self.chain(name)? {
            let own = self.own_db(&bus)?;
            if own.is_infinite() {
                return Some(f64::NEG_INFINITY);
            }
            total += own;
        }
        Some(total)
    }

    /// The track `id`.
    pub fn track(&self, id: &str) -> Option<&Track> {
        self.music.iter().find(|t| t.id == id)
    }

    /// The ducks that turn `bus` down, in the order listed.
    pub fn ducks_on<'a>(&'a self, bus: &'a str) -> impl Iterator<Item = &'a Duck> + 'a {
        self.ducks.iter().filter(move |d| d.bus == bus)
    }

    /// The duck of `(bus, under)`.
    pub fn duck(&self, bus: &str, under: &str) -> Option<&Duck> {
        self.ducks.iter().find(|d| d.bus == bus && d.under == under)
    }

    /// The names of every bus, for an error that names what there is: the built-in ones and
    /// those listed once, at most ten.
    fn known_buses(&self) -> String {
        let mut names: Vec<&str> = BUILTIN_BUSES.to_vec();
        for bus in &self.buses {
            if !names.contains(&bus.name.as_str()) {
                names.push(&bus.name);
            }
        }
        let shown: Vec<&str> = names.into_iter().take(10).collect();
        format!("the buses are {}", shown.join(", "))
    }

    /// Checks the buses (their names, parents, volumes, that no chain loops or is too deep),
    /// the tracks and the ducks. The errors name the field as `audio.buses[0].parent`.
    pub(crate) fn validate(&self) -> Result<(), WorldError> {
        let ctx = Ctx::WORLD;
        if self.buses.len() > MAX_BUSES {
            return Err(ctx.invalid(
                "audio.buses",
                format!("a list of {}", self.buses.len()),
                format!("a world lists at most {MAX_BUSES} buses beyond the built-in ones"),
            ));
        }
        let names: Vec<&str> = self.buses.iter().map(|b| b.name.as_str()).collect();
        for (i, bus) in self.buses.iter().enumerate() {
            let name = format!("audio.buses[{i}].name");
            if !is_bus_name(&bus.name) {
                return Err(ctx.invalid(
                    name,
                    &bus.name,
                    format!(
                        "a bus's name is 1 to {MAX_NAME_CHARS} ASCII letters, digits, `-`, `_` \
                         and `.`"
                    ),
                ));
            }
            if names.iter().take(i).any(|n| *n == bus.name) {
                return Err(ctx.invalid(name, &bus.name, "the bus is listed twice"));
            }
            if let Some(parent) = &bus.parent {
                let field = format!("audio.buses[{i}].parent");
                if bus.name == BUS_MASTER {
                    return Err(ctx.invalid(
                        field,
                        parent,
                        "master is the top of every chain and has no parent",
                    ));
                }
                if !is_bus_name(parent) {
                    return Err(ctx.invalid(
                        field,
                        parent,
                        format!(
                            "a bus's name, 1 to {MAX_NAME_CHARS} ASCII letters, digits, `-`, `_` \
                             and `.`"
                        ),
                    ));
                }
                if self.bus(parent).is_none() {
                    return Err(ctx.invalid(
                        field,
                        parent,
                        format!("the name of a bus that exists: {}", self.known_buses()),
                    ));
                }
            }
            ctx.range(
                || format!("audio.buses[{i}].volume_db"),
                bus.volume_db,
                VOLUME_MIN_DB,
                VOLUME_MAX_DB,
                " decibels",
            )?;
        }
        // Every chain ends at master within the depth: no bus is its own ancestor (a cycle
        // is cut where it closes, in the sentence) and none lies too deep under master.
        for (i, bus) in self.buses.iter().enumerate() {
            let mut chain = self.chain(&bus.name).unwrap_or_default();
            let at_master = chain.last().is_some_and(|last| last == BUS_MASTER);
            if at_master {
                continue;
            }
            if let Some(Some(closing)) = chain.last().and_then(|last| self.parent(last)) {
                chain.push(closing);
            }
            return Err(ctx.invalid(
                format!("audio.buses[{i}].parent"),
                bus.parent_or_master(),
                format!(
                    "every chain of parents ends at master within {MAX_BUS_DEPTH} buses, and no \
                     bus is its own ancestor ({})",
                    chain.join(" -> ")
                ),
            ));
        }
        self.validate_tracks()?;
        self.validate_ducks()?;
        Ok(())
    }

    fn validate_tracks(&self) -> Result<(), WorldError> {
        let ctx = Ctx::WORLD;
        if self.music.len() > MAX_TRACKS {
            return Err(ctx.invalid(
                "audio.music",
                format!("a list of {}", self.music.len()),
                format!("a world names at most {MAX_TRACKS} tracks"),
            ));
        }
        let ids: Vec<&str> = self.music.iter().map(|t| t.id.as_str()).collect();
        for (i, track) in self.music.iter().enumerate() {
            let at = format!("audio.music[{i}]");
            if !is_bus_name(&track.id) {
                return Err(ctx.invalid(
                    format!("{at}.id"),
                    &track.id,
                    format!(
                        "a track's id is 1 to {MAX_NAME_CHARS} ASCII letters, digits, `-`, `_` \
                         and `.`"
                    ),
                ));
            }
            if ids.iter().take(i).any(|id| *id == track.id) {
                return Err(ctx.invalid(
                    format!("{at}.id"),
                    &track.id,
                    "the track is listed twice",
                ));
            }
            if track.files.is_empty() {
                return Err(ctx.invalid(
                    format!("{at}.files"),
                    "empty",
                    "a track plays at least one file under assets/",
                ));
            }
            if track.files.len() > MAX_TRACK_FILES {
                return Err(ctx.invalid(
                    format!("{at}.files"),
                    format!("a list of {}", track.files.len()),
                    format!("a track plays at most {MAX_TRACK_FILES} files"),
                ));
            }
            for (j, file) in track.files.iter().enumerate() {
                if !is_sample_path(file) {
                    return Err(ctx.invalid(
                        format!("{at}.files[{j}]"),
                        file,
                        "a path under assets/ to a .wav or an .ogg (Vorbis) file, like \
                         assets/music/menu.ogg",
                    ));
                }
            }
            ctx.range(
                || format!("{at}.volume_db"),
                track.volume_db,
                VOLUME_MIN_DB,
                VOLUME_MAX_DB,
                " decibels",
            )?;
            if let Some(bus) = &track.bus {
                let field = format!("{at}.bus");
                if self.bus(bus).is_none() {
                    return Err(ctx.invalid(
                        field,
                        bus,
                        format!("the name of a bus that exists: {}", self.known_buses()),
                    ));
                }
            }
        }
        Ok(())
    }

    fn validate_ducks(&self) -> Result<(), WorldError> {
        let ctx = Ctx::WORLD;
        if self.ducks.len() > MAX_DUCKS {
            return Err(ctx.invalid(
                "audio.ducks",
                format!("a list of {}", self.ducks.len()),
                format!("a world names at most {MAX_DUCKS} ducks"),
            ));
        }
        for (i, duck) in self.ducks.iter().enumerate() {
            let at = format!("audio.ducks[{i}]");
            if self
                .ducks
                .iter()
                .take(i)
                .any(|d| d.bus == duck.bus && d.under == duck.under)
            {
                return Err(ctx.invalid(
                    &at,
                    format!("{} under {}", duck.bus, duck.under),
                    "the duck is listed twice",
                ));
            }
            for (field, name) in [("bus", &duck.bus), ("under", &duck.under)] {
                if self.bus(name).is_none() {
                    return Err(ctx.invalid(
                        format!("{at}.{field}"),
                        name,
                        format!("the name of a bus that exists: {}", self.known_buses()),
                    ));
                }
            }
            if duck.bus == duck.under {
                return Err(ctx.invalid(
                    format!("{at}.under"),
                    &duck.under,
                    "a bus does not duck under itself; name the bus whose sounding turns it \
                     down",
                ));
            }
            if !(duck.amount_db.is_finite() && (DUCK_MIN_DB..=0.0).contains(&duck.amount_db)) {
                return Err(ctx.invalid(
                    format!("{at}.amount_db"),
                    duck.amount_db,
                    format!("a number of decibels from {DUCK_MIN_DB} (to silence) to 0 (none)"),
                ));
            }
            for (field, value) in [("attack_s", duck.attack_s), ("release_s", duck.release_s)] {
                ctx.range(
                    || format!("{at}.{field}"),
                    value,
                    0.0,
                    DUCK_TIME_MAX_S,
                    " seconds",
                )?;
            }
        }
        Ok(())
    }
}

/// A level in decibels as a gain: `10^(db / 20)`; silence for minus infinity and for a number
/// that is not finite.
pub fn gain_of_db(db: f64) -> f64 {
    if db.is_finite() {
        10.0.ppowf(db / 20.0)
    } else {
        0.0
    }
}

/// The gains of a crossfade at `u`, 0 at its start and 1 at its end: the outgoing and the
/// incoming, each 0 to 1. Equal power (a cosine and a sine of a quarter turn), so two sounds
/// uncorrelated keep their loudness through the fade: (1, 0) at the start, (0.7071, 0.7071)
/// in the middle, (0, 1) at the end. A `u` outside 0 to 1 is its end; one that is not a
/// number is the start.
pub fn crossfade(u: f64) -> (f64, f64) {
    let u = if u.is_finite() {
        u.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (sin, cos) = (u * std::f64::consts::FRAC_PI_2).psin_cos();
    (cos.max(0.0), sin.max(0.0))
}

/// A fade in decibels from `from` to `to` at `u` (0 at its start, 1 at its end, as
/// [`crossfade`] takes it): how a bus moves to a new volume. The line is straight in
/// decibels, so the amplitude rises or falls exponentially, as a console's fader is heard.
/// Silence (minus infinity) at either end is [`VOLUME_MIN_DB`], what a mixer calls silence:
/// a fade in rises from there and a fade to mute reaches it, then mutes.
pub fn fade_db(from: f64, to: f64, u: f64) -> f64 {
    let u = if u.is_finite() {
        u.clamp(0.0, 1.0)
    } else {
        0.0
    };
    if !from.is_finite() && !to.is_finite() {
        return f64::NEG_INFINITY;
    }
    let floor = |db: f64| if db.is_finite() { db } else { VOLUME_MIN_DB };
    floor(from) + (floor(to) - floor(from)) * u
}

/// How far a duck holds its bus down at a moment, in decibels (0: not at all; at most its
/// `amount_db`): the window's rule, by what it has scheduled on the bus `under`. `loud_for_s`
/// is how long a sound has played on it without a break (`None`: it is silent now);
/// `release` is how far down the bus was when it went silent and how long ago that was.
/// The attack goes down and the release comes back, straight in decibels over their times; a
/// time of 0 is at once. A release starts from where the attack had got to.
pub fn duck_db(duck: &Duck, loud_for_s: Option<f64>, release: Option<(f64, f64)>) -> f64 {
    let amount = if duck.amount_db.is_finite() {
        duck.amount_db.clamp(DUCK_MIN_DB, 0.0)
    } else {
        0.0
    };
    // The share of the way through a time `over`: whole at once when there is no time
    // (an attack or a release of 0), none before it starts.
    let share = |t: f64, over: f64| {
        if !(over.is_finite() && over > 0.0) {
            1.0
        } else if !t.is_finite() || t <= 0.0 {
            0.0
        } else {
            (t / over).min(1.0)
        }
    };
    match loud_for_s {
        Some(t) => amount * share(t, duck.attack_s),
        None => release.map_or(0.0, |(from_db, t)| {
            let from = if from_db.is_finite() {
                from_db.clamp(DUCK_MIN_DB, 0.0)
            } else {
                amount
            };
            from * (1.0 - share(t, duck.release_s))
        }),
    }
}
