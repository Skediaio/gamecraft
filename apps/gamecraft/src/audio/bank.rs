//! The samples the window plays: a pack's, by the model of a launcher's weapon, the calibre
//! of its round and the distance band or miss distance of a `heard` event
//! (`docs/design/sound.md`, *The samples a pack gives*); the window's own where the pack
//! gives none. A sample that cannot be read is told once and the window's own is played in
//! its place.

use std::sync::Arc;

use gamecraft_project::Sounds;
use gamecraft_sim::DistanceBand;
use gamecraft_world::Entity;

use super::sample::{Sample, decode};
use super::synth;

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
            problems: Vec::new(),
        };
        // One blast for every band: the level says how loud it is.
        let blast = bank.add(synth::blast());
        bank.own_blast = [blast; 3];
        bank.own_crack = bank.add(synth::crack());
        bank.own_step = bank.add(synth::step());
        bank.own_impact = bank.add(synth::impact());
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
        bank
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

    /// A step.
    pub fn step(&self) -> Arc<Sample> {
        self.get(self.step.unwrap_or(self.own_step))
    }

    /// An impact.
    pub fn impact(&self) -> Arc<Sample> {
        self.get(self.impact.unwrap_or(self.own_impact))
    }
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
