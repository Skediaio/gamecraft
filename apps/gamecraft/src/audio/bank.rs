//! The samples the window plays: a pack's, by the model of a launcher's weapon, the calibre
//! of its round and the distance band or miss distance of a `heard` event
//! (`docs/design/sound.md`, *The samples a pack gives*), and its sound events as layers
//! (*Layers*: [`EventSamples`]); the window's own where the pack gives none (a splash is
//! only the window's own made one, until a pack gives the event). A sample that cannot be
//! read is told once and the window's own is played in its place.

use std::sync::Arc;

use gamecraft_project::{AmbienceLayer, LayerFile, SoundEvent, Sounds};
use gamecraft_sim::DistanceBand;
use gamecraft_world::{Entity, WeaponSlot};

use super::layers::LayerFiles;
use super::sample::{Sample, decode};
use super::synth;

/// A sound event of a pack as the bank holds it: the event and, per layer, its files read
/// ([`LayerFiles`]).
#[derive(Clone, Debug, PartialEq)]
pub struct EventSamples {
    /// The event's name, as the pack names it.
    pub name: String,
    /// The event.
    pub event: SoundEvent,
    /// Per layer of the event: its files.
    pub layers: Vec<LayerFiles>,
}

/// The name a crack event takes by convention: `crack.<calibre in mm>`.
pub const CRACK_EVENT_PREFIX: &str = "crack.";

/// The blasts of one weapon: its model (every launcher when `None`) and a sample per band.
type BlastSet = (Option<String>, [usize; 3]);
/// The cracks of one calibre: its `diameter_mm` (every round when `None`) and a sample per
/// miss distance.
type CrackSet = (Option<f64>, Vec<(f64, usize)>);

/// Every sample the window can play, with how a `heard` event picks one.
#[derive(Debug)]
pub struct Bank {
    samples: Vec<Arc<Sample>>,
    /// By weapon model: the blasts at each band.
    blasts: Vec<BlastSet>,
    /// By calibre: the cracks at each miss distance.
    cracks: Vec<CrackSet>,
    /// The window's own.
    own_blast: [usize; 3],
    own_crack: usize,
    own_step: usize,
    own_impact: usize,
    /// A step and an impact of the pack, when it gives them.
    step: Option<usize>,
    impact: Option<usize>,
    own_flyby: usize,
    own_chime: usize,
    own_echo: usize,
    own_splash: usize,
    /// The pack's sound events, by name.
    events: Vec<EventSamples>,
    /// The pack's ambience layers, as its manifest names them: the window plays them by the
    /// session's word (`audio.ambience.state`).
    ambience: Vec<AmbienceLayer>,
    /// What could not be read, each once.
    problems: Vec<String>,
}

impl Bank {
    /// The window's own samples only: what a pack without samples sounds like.
    pub fn own() -> Bank {
        let mut bank = Bank {
            samples: Vec::new(),
            blasts: Vec::new(),
            cracks: Vec::new(),
            own_blast: [0; 3],
            own_crack: 0,
            own_step: 0,
            own_impact: 0,
            step: None,
            impact: None,
            own_flyby: 0,
            own_chime: 0,
            own_echo: 0,
            own_splash: 0,
            events: Vec::new(),
            ambience: Vec::new(),
            problems: Vec::new(),
        };
        // One blast for every band: the level says how loud it is.
        let blast = bank.add(synth::blast());
        bank.own_blast = [blast; 3];
        bank.own_crack = bank.add(synth::crack());
        bank.own_step = bank.add(synth::step());
        bank.own_impact = bank.add(synth::impact());
        bank.own_flyby = bank.add(synth::flyby());
        bank.own_chime = bank.add(synth::chime());
        bank.own_echo = bank.add(synth::echo());
        bank.own_splash = bank.add(synth::splash());
        bank
    }

    /// The samples a pack names in `sounds`, each read with `load` (a path under the pack's
    /// `assets/`); what cannot be read is a problem and the window's own sample sounds in its
    /// place.
    pub fn with_pack(
        sounds: &Sounds,
        mut load: impl FnMut(&str) -> Result<Vec<u8>, String>,
    ) -> Bank {
        let mut bank = Bank::own();
        for blast in &sounds.blast {
            let mut at = bank.own_blast;
            for (slot, path) in at.iter_mut().zip([&blast.near, &blast.middle, &blast.far]) {
                if let Some(id) = bank.read(path, &mut load) {
                    *slot = id;
                }
            }
            bank.blasts.push((blast.model.clone(), at));
        }
        for crack in &sounds.crack {
            let mut at = Vec::new();
            for sample in &crack.samples {
                if let Some(id) = bank.read(&sample.file, &mut load) {
                    at.push((sample.miss_m, id));
                }
            }
            if !at.is_empty() {
                bank.cracks.push((crack.diameter_mm, at));
            }
        }
        bank.step = bank.read_or(sounds.step.as_deref(), &mut load);
        bank.impact = bank.read_or(sounds.impact.as_deref(), &mut load);
        bank.read_events(sounds, &mut load);
        bank.ambience = sounds.ambience.clone();
        bank
    }

    /// Reads every file of every layer of the pack's events, each once.
    fn read_events(
        &mut self,
        sounds: &Sounds,
        load: &mut impl FnMut(&str) -> Result<Vec<u8>, String>,
    ) {
        self.events = sounds
            .events
            .iter()
            .map(|(name, event)| EventSamples {
                name: name.clone(),
                event: event.clone(),
                layers: event
                    .layers
                    .iter()
                    .map(|layer| LayerFiles {
                        files: layer
                            .files
                            .iter()
                            .filter_map(|file| {
                                self.read(file.path(), load)
                                    .map(|sample| (sample, gain_of(sounds, file)))
                            })
                            .collect(),
                    })
                    .collect(),
            })
            .collect();
    }

    fn add(&mut self, sample: Sample) -> usize {
        self.samples.push(Arc::new(sample));
        self.samples.len() - 1
    }

    /// Reads a sample, or tells why it could not be read; `None` then.
    fn read(
        &mut self,
        path: &str,
        load: &mut impl FnMut(&str) -> Result<Vec<u8>, String>,
    ) -> Option<usize> {
        match load(path).and_then(|bytes| decode(path, &bytes)) {
            Ok(sample) => Some(self.add(sample)),
            Err(why) => {
                self.tell(format!("sound: {why}"));
                None
            }
        }
    }

    fn read_or(
        &mut self,
        path: Option<&str>,
        load: &mut impl FnMut(&str) -> Result<Vec<u8>, String>,
    ) -> Option<usize> {
        path.and_then(|path| self.read(path, load))
    }

    fn tell(&mut self, what: String) {
        if !self.problems.contains(&what) {
            self.problems.push(what);
        }
    }

    /// The pack's ambience layers (`sounds.ambience`), as its manifest names them.
    pub fn ambience(&self) -> &[AmbienceLayer] {
        &self.ambience
    }

    /// What could not be read, each once; taken by the window for its console.
    pub fn take_problems(&mut self) -> Vec<String> {
        std::mem::take(&mut self.problems)
    }

    /// How many samples it holds.
    pub fn len(&self) -> usize {
        self.samples.len()
    }

    /// Whether it holds no sample (it never does: the window's own are always there).
    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }

    /// The sample `id` of the bank, when it holds it.
    pub fn sample(&self, id: usize) -> Option<Arc<Sample>> {
        self.samples.get(id).cloned()
    }

    fn get(&self, id: usize) -> Arc<Sample> {
        self.samples
            .get(id)
            .cloned()
            .unwrap_or_else(|| Arc::new(Sample::mono("silence", synth::RATE_HZ, Vec::new())))
    }

    /// The blast of a launcher whose weapon is the model `weapon` (or of any, `None`) at
    /// `distance`: the entry of that model, else the entry for every launcher, else the
    /// window's own.
    pub fn blast(&self, weapon: Option<&str>, distance: DistanceBand) -> Arc<Sample> {
        let band = match distance {
            DistanceBand::Near => 0,
            DistanceBand::Middle => 1,
            DistanceBand::Far => 2,
        };
        let entry = self
            .blasts
            .iter()
            .rev()
            .find(|(model, _)| model.as_deref() == weapon)
            .or_else(|| self.blasts.iter().rev().find(|(model, _)| model.is_none()));
        entry.map_or_else(
            || self.get(self.own_blast.get(band).copied().unwrap_or(0)),
            |(_, at)| self.get(at.get(band).copied().unwrap_or(usize::MAX)),
        )
    }

    /// The crack of a round of `calibre_mm` that passed `miss_m` from the ear: the entry of
    /// its calibre, else the entry for every round, else the entry of the nearest calibre;
    /// and of it the sample at the miss distance that is nearest as a ratio. Two calibres
    /// within a per cent are the same.
    pub fn crack(&self, calibre_mm: f64, miss_m: f64) -> Arc<Sample> {
        let apart = |a: f64, b: f64| (a.max(1e-6).ln() - b.max(1e-6).ln()).abs();
        let named = self
            .cracks
            .iter()
            .filter_map(|(diameter, at)| diameter.map(|d| (apart(calibre_mm, d), at)));
        let own = || {
            self.cracks
                .iter()
                .find(|(diameter, _)| diameter.is_none())
                .map(|(_, at)| at)
        };
        let set = named
            .clone()
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .filter(|(distance, _)| *distance < 0.01)
            .map(|(_, at)| at)
            .or_else(own)
            .or_else(|| named.min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, at)| at));
        let id = set.and_then(|at| {
            at.iter()
                .min_by(|a, b| apart(miss_m, a.0).total_cmp(&apart(miss_m, b.0)))
                .map(|(_, id)| *id)
        });
        id.map_or_else(|| self.get(self.own_crack), |id| self.get(id))
    }

    /// The event a launcher's `sound_event` names: the event and its files.
    pub fn event(&self, name: &str) -> Option<(&SoundEvent, &[LayerFiles])> {
        let index = self.event_index(name)?;
        self.parts(index)
    }

    /// Where the bank holds the event `name`.
    pub fn event_index(&self, name: &str) -> Option<usize> {
        self.events.iter().position(|e| e.name == name)
    }

    /// The event at `index` and its files.
    pub fn parts(&self, index: usize) -> Option<(&SoundEvent, &[LayerFiles])> {
        self.events
            .get(index)
            .map(|e| (&e.event, e.layers.as_slice()))
    }

    /// The crack event of a shot's event: the one its `crack_event` names, else the event
    /// named `crack.<calibre>` within a per cent of `calibre_mm`, else the nearest of those.
    pub fn crack_event(&self, shot: &SoundEvent, calibre_mm: f64) -> Option<&str> {
        if let Some(named) = &shot.crack_event
            && let Some(found) = self.event_index(named)
        {
            return self.events.get(found).map(|e| e.name.as_str());
        }
        let apart = |diameter: f64| (calibre_mm.max(1e-6).ln() - diameter.max(1e-6).ln()).abs();
        let mut by_calibre: Vec<(f64, &str)> = self
            .events
            .iter()
            .filter(|e| e.name.starts_with(CRACK_EVENT_PREFIX))
            .filter_map(|e| {
                e.name[CRACK_EVENT_PREFIX.len()..]
                    .trim()
                    .parse::<f64>()
                    .ok()
                    .filter(|d| d.is_finite() && *d > 0.0)
                    .map(|d| (apart(d), e.name.as_str()))
            })
            .collect();
        by_calibre.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(b.1)));
        by_calibre.first().map(|(_, name)| *name)
    }

    /// The event of an impact on `material`: `impact.<material>`, else `impact`.
    pub fn impact_event(&self, material: Option<&str>) -> Option<(&SoundEvent, &[LayerFiles])> {
        material
            .and_then(|m| self.event(&format!("impact.{m}")))
            .or_else(|| self.event("impact"))
    }

    /// The event of a step, when the pack names one.
    pub fn step_event(&self) -> Option<(&SoundEvent, &[LayerFiles])> {
        self.event("step")
    }

    /// The event of the flyby of a round passing, when the pack names one.
    pub fn flyby_event(&self) -> Option<(&SoundEvent, &[LayerFiles])> {
        self.event("flyby")
    }

    /// The name of the event a splash plays in water whose area is made of `material`: the
    /// pack's `splash.<material>`, else its `splash`; `None` when it has neither (the
    /// window's own sample sounds).
    pub fn splash_event_name(&self, material: Option<&str>) -> Option<&str> {
        material
            .and_then(|m| self.event_index(&format!("splash.{m}")))
            .or_else(|| self.event_index("splash"))
            .map(|index| self.events.get(index).map_or("", |e| e.name.as_str()))
    }

    /// Every event, by name.
    pub fn events(&self) -> impl Iterator<Item = &EventSamples> {
        self.events.iter()
    }

    /// A step.
    pub fn step(&self) -> Arc<Sample> {
        self.get(self.step.unwrap_or(self.own_step))
    }

    /// An impact.
    pub fn impact(&self) -> Arc<Sample> {
        self.get(self.impact.unwrap_or(self.own_impact))
    }

    /// A flyby: the window's own, as the first cut names no flyby sample.
    pub fn flyby(&self) -> Arc<Sample> {
        self.get(self.own_flyby)
    }

    /// A sound a command started at a thing that names no event of the pack: the window's
    /// own, a hand bell's ring.
    pub fn chime(&self) -> Arc<Sample> {
        self.get(self.own_chime)
    }

    /// The echo of such a sound off a surface: the window's own.
    pub fn echo(&self) -> Arc<Sample> {
        self.get(self.own_echo)
    }

    /// A splash: the window's own, as no splash sample ships with the window (a pack gives
    /// it as an event, `splash` or `splash.<material>`).
    pub fn splash(&self) -> Arc<Sample> {
        self.get(self.own_splash)
    }
}

/// The gain a file of a layer plays at: its own when it says one, else the pack's table.
fn gain_of(sounds: &Sounds, file: &LayerFile) -> f64 {
    file.gain_db()
        .unwrap_or_else(|| sounds.file_gain_db(file.path()))
}

/// The model of the weapon a launcher's entity fires: the first model mounted on a
/// character's own model (the held weapon, `docs/design/held-weapon.md`), or the entity's own
/// model for anything else; `None` for an entity without a model or with nothing mounted.
pub fn weapon_model(entity: &Entity) -> Option<&str> {
    let model = entity.model()?;
    if entity.character().is_some() {
        model.attachments.first().map(|held| held.asset.as_str())
    } else {
        Some(model.asset.as_str())
    }
}

/// [`weapon_model`] for a character that carries `weapons` with the slot `slot` in its hands:
/// that slot's `model`; without one (a plain `launcher`, or anything else), the model as
/// [`weapon_model`] takes it.
pub fn weapon_model_in<'a>(entity: &'a Entity, slot: Option<&'a WeaponSlot>) -> Option<&'a str> {
    slot.and_then(|slot| slot.model.as_deref())
        .or_else(|| weapon_model(entity))
}
