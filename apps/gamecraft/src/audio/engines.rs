//! The engines and the tyres of the vehicles, and the tools and the actuators of machines,
//! in the window (`docs/design/sound.md`, *Engines* and *Tools and actuators*). The session
//! says which loops sound for the listener (`audio.vehicle.state`, `audio.tool.state`,
//! `audio.actuator.state`: each loop at its share, its pitch, its side and, from a seat in
//! the vehicle, through the cabin's low-pass) and the window follows it with loop voices
//! ([`Backend::set_loop`]): one a file of a source, a short sample looping in memory whose
//! gain, pan, low-pass and rate move every frame. The one-shots (a starter, a shutdown, a
//! gear change, a dump, a spill, a scrape, an end stop) are cues ([`Cue`]) at the moment
//! their sound reaches the ear. Nothing here is in any state hash: a listener's ears are not
//! the world.

use super::backend::{Backend, Cue, LoopVoice};
use super::gain_of;
use super::music::Loader;
use super::sample::Sample;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

/// The first number of a loop voice's: above every music voice's (which count from 1), so
/// the mixer never takes one for the other.
pub const FIRST_LOOP_VOICE: u64 = 1 << 32;

/// A file's sample, or why it could not be read.
type Samples = HashMap<String, Result<Arc<Sample>, String>>;

/// A loop voice sounding: the source's (which state lists it), the entity's, the file's.
struct EngineVoice {
    source: usize,
    entity: u64,
    file: String,
    voice: u64,
}

/// The loops of sounds the session derives, following `audio.vehicle.state`,
/// `audio.tool.state` and `audio.actuator.state`.
#[derive(Default)]
pub struct Engines {
    voices: Vec<EngineVoice>,
    next: u64,
    /// Reads a loop's file, by its path under `assets/`; `None` reads nothing.
    loader: Option<Arc<Mutex<Loader>>>,
    samples: Samples,
    /// The one-shots played, by id: each once.
    played: HashSet<String>,
    told: Vec<String>,
    problems: Vec<String>,
}

impl Engines {
    pub fn new() -> Engines {
        Engines {
            voices: Vec::new(),
            next: FIRST_LOOP_VOICE,
            loader: None,
            samples: Samples::new(),
            played: HashSet::new(),
            told: Vec::new(),
            problems: Vec::new(),
        }
    }

    /// Reads the loops' files through `loader` (the packs').
    pub fn set_loader(&mut self, loader: Arc<Mutex<Loader>>) {
        self.loader = Some(loader);
    }

    /// What could not be read or decoded, each once.
    pub fn take_problems(&mut self) -> Vec<String> {
        std::mem::take(&mut self.problems)
    }

    /// Ends every loop voice (another game, another output).
    pub fn stop_all(&mut self, backend: &mut dyn Backend) {
        for voice in self.voices.drain(..) {
            backend.stop_loop(voice.voice);
        }
        self.played.clear();
    }

    /// Follows the sound states: every loop each lists is a voice at its share times the
    /// gain of its level at the ear, its pan, the cabin's low-pass and its pitch (`rate`);
    /// a voice no state lists any more is ended. Every one-shot is played once, when the
    /// picture shows it reaching the ear (`when`: the output's clock of a moment on the
    /// simulation's). A bus the world has not is `bus_of`'s. Each state comes with the key
    /// its list is under (`vehicles`, `tools`, `actuators`): a voice is the state's, the
    /// entity's and the file's, so one file may sound for a tool and for its actuator.
    pub fn follow(
        &mut self,
        states: &[(&str, &Value)],
        backend: &mut dyn Backend,
        bus_of: &dyn Fn(&str) -> Arc<str>,
        when: impl Fn(f64) -> f64,
    ) {
        let mut asked: Vec<u64> = Vec::with_capacity(self.voices.len());
        let listed_sources: Vec<Vec<Value>> = states
            .iter()
            .map(|(key, state)| {
                state
                    .get(*key)
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default()
            })
            .collect();
        for (source, vehicles) in listed_sources.iter().enumerate() {
            for vehicle in vehicles {
                let entity = vehicle.get("entity").and_then(Value::as_u64).unwrap_or(0);
                let loops = vehicle
                    .get("loops")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                for loop_ in &loops {
                    let Some(file) = loop_.get("file").and_then(Value::as_str) else {
                        continue;
                    };
                    // How it sounds: its share times the gain of its level at the ear.
                    let bus = bus_of(
                        loop_
                            .get("bus")
                            .and_then(Value::as_str)
                            .unwrap_or("effects"),
                    );
                    let sound = Sound {
                        gain: (number(loop_, "gain")
                            * f64::from(gain_of(
                                loop_
                                    .get("level_db")
                                    .and_then(Value::as_f64)
                                    .unwrap_or(f64::NAN),
                            ))) as f32,
                        pan: number(loop_, "pan") as f32,
                        lowpass_hz: lowpass_of(loop_),
                        rate: (number(loop_, "pitch") as f32).clamp(0.25, 4.0),
                    };
                    let known = self
                        .voices
                        .iter()
                        .find(|v| v.source == source && v.entity == entity && v.file == file)
                        .map(|v| v.voice);
                    let voice = match known {
                        Some(voice) => voice,
                        None => {
                            let Some(sample) = self.sample(file) else {
                                continue;
                            };
                            let voice = self.next;
                            self.next = self.next.wrapping_add(1);
                            self.voices.push(EngineVoice {
                                source,
                                entity,
                                file: file.to_owned(),
                                voice,
                            });
                            backend.set_loop(LoopVoice {
                                voice,
                                sample: Some(sample),
                                bus: &bus,
                                gain: sound.gain,
                                pan: sound.pan,
                                lowpass_hz: sound.lowpass_hz,
                                rate: sound.rate,
                            });
                            asked.push(voice);
                            continue;
                        }
                    };
                    asked.push(voice);
                    backend.set_loop(LoopVoice {
                        voice,
                        sample: None,
                        bus: &bus,
                        gain: sound.gain,
                        pan: sound.pan,
                        lowpass_hz: sound.lowpass_hz,
                        rate: sound.rate,
                    });
                }
                // The one-shots on their way, each once.
                for cue in vehicle
                    .get("cues")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    let Some(id) = cue.get("id").and_then(Value::as_str) else {
                        continue;
                    };
                    if !self.played.insert(id.to_owned()) {
                        continue;
                    }
                    let (Some(file), Some(at_s)) = (
                        cue.get("file").and_then(Value::as_str),
                        cue.get("at_s").and_then(Value::as_f64),
                    ) else {
                        continue;
                    };
                    let Some(sample) = self.sample(file) else {
                        continue;
                    };
                    let bus = bus_of(cue.get("bus").and_then(Value::as_str).unwrap_or("effects"));
                    backend.play(Cue {
                        sample,
                        when_s: when(at_s),
                        gain: gain_of(
                            cue.get("level_db")
                                .and_then(Value::as_f64)
                                .unwrap_or(f64::NAN),
                        ),
                        pan: number(cue, "pan") as f32,
                        lowpass_hz: lowpass_of(cue),
                        rate: 1.0,
                        bus,
                    });
                }
            }
        }
        // A voice no state lists any more is ended: the source is gone, or sounds no more.
        let mut gone = Vec::new();
        self.voices.retain(|v| {
            let kept = asked.contains(&v.voice);
            if !kept {
                gone.push(v.voice);
            }
            kept
        });
        for voice in gone {
            backend.stop_loop(voice);
        }
        // The one-shots no state lists any more need no remembering.
        let listed: HashSet<String> = listed_sources
            .iter()
            .flatten()
            .filter_map(|v| v.get("cues").and_then(Value::as_array))
            .flatten()
            .filter_map(|c| c.get("id").and_then(Value::as_str))
            .map(str::to_owned)
            .collect();
        self.played.retain(|id| listed.contains(id));
    }

    /// The sample of the file `file`, read through the loader and decoded once; what cannot
    /// be is a problem, told once, and `None` for as long as it is asked.
    fn sample(&mut self, file: &str) -> Option<Arc<Sample>> {
        if let Some(known) = self.samples.get(file) {
            return known.clone().ok();
        }
        let read = match self.loader.as_ref() {
            None => Err("nothing reads its file (no pack is open)".to_owned()),
            Some(loader) => match loader.lock() {
                Ok(mut loader) => loader(file),
                Err(_) => Err("the reader of the pack's files is locked".to_owned()),
            },
        };
        let sample = read.and_then(|bytes| super::sample::decode(file, &bytes).map(Arc::new));
        if let Err(problem) = &sample {
            self.tell(format!("the loop {file:?} cannot play: {problem}"));
        }
        self.samples.insert(file.to_owned(), sample.clone());
        sample.ok()
    }

    fn tell(&mut self, problem: String) {
        if !self.told.contains(&problem) {
            self.told.push(problem.clone());
            self.problems.push(problem);
        }
    }
}

/// How a loop sounds now.
struct Sound {
    gain: f32,
    pan: f32,
    lowpass_hz: Option<f32>,
    rate: f32,
}

/// A number of the state, 0 when it is none.
fn number(v: &Value, field: &str) -> f64 {
    v.get(field)
        .and_then(Value::as_f64)
        .filter(|n| n.is_finite())
        .unwrap_or(0.0)
}

/// The low-pass the state asks (`lowpass_hz`), none for silence's null.
fn lowpass_of(v: &Value) -> Option<f32> {
    v.get("lowpass_hz")
        .and_then(Value::as_f64)
        .filter(|hz| hz.is_finite() && *hz > 0.0)
        .map(|hz| hz as f32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::backend::{LoopEvent, NullBackend, Played};
    use crate::audio::sample;
    use serde_json::json;

    /// The share of each of two loops crossfaded with equal power half way.
    const HALF: f64 = std::f64::consts::FRAC_1_SQRT_2;

    /// A loader with the files `names`, each a short tone.
    fn loader(names: &[&str]) -> Arc<Mutex<Loader>> {
        let files: HashMap<String, Vec<u8>> = names
            .iter()
            .map(|name| {
                (
                    (*name).to_owned(),
                    sample::test_wav(48_000, &[(0.5, 0.5); 48]),
                )
            })
            .collect();
        Arc::new(Mutex::new(Box::new(move |path: &str| {
            files
                .get(path)
                .cloned()
                .ok_or_else(|| format!("{path} is in no pack"))
        })))
    }

    fn bus_of(bus: &str) -> Arc<str> {
        Arc::from(bus)
    }

    /// The starts and stops among the events.
    fn started(backend: &NullBackend) -> Vec<(u64, &str)> {
        backend
            .loops
            .iter()
            .filter_map(|e| match e {
                LoopEvent::Start { voice, sample, .. } => Some((*voice, sample.as_str())),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_loops_of_the_state_are_voices_at_their_share_level_side_filter_and_pitch() {
        let mut engines = Engines::new();
        engines.set_loader(loader(&[
            "assets/s/1500.wav",
            "assets/s/2500.wav",
            "assets/s/starter.wav",
        ]));
        let mut backend = NullBackend::new();
        // At 2000 rpm: the two nearest loops at HALF each, 90 dB at the ear; a starter on
        // its way.
        let state = json!({"time_s": 1.5, "vehicles": [{
            "entity": 7,
            "loops": [
                {"kind": "engine", "file": "assets/s/1500.wav", "gain": HALF, "pitch": 1.3333,
                 "level_db": 90.0, "lowpass_hz": null, "pan": 0.5, "bus": "effects"},
                {"kind": "engine", "file": "assets/s/2500.wav", "gain": HALF, "pitch": 0.8,
                 "level_db": 90.0, "lowpass_hz": null, "pan": 0.5, "bus": "effects"}
            ],
            "cues": [{"id": "7:starter:0", "kind": "starter", "file": "assets/s/starter.wav",
                      "at_s": 0.02, "level_db": 85.0, "lowpass_hz": null, "pan": 0.5,
                      "bus": "effects"}]
        }]});
        engines.follow(&[("vehicles", &state)], &mut backend, &bus_of, |at_s| at_s);
        assert_eq!(
            started(&backend),
            vec![
                (FIRST_LOOP_VOICE, "assets/s/1500.wav"),
                (FIRST_LOOP_VOICE + 1, "assets/s/2500.wav")
            ]
        );
        let gain = HALF * f64::from(gain_of(90.0));
        let LoopEvent::Start {
            gain: g,
            pan,
            rate,
            lowpass_hz,
            bus,
            ..
        } = &backend.loops[0]
        else {
            panic!("{:?}", backend.loops);
        };
        assert!((f64::from(*g) - gain).abs() < 1.0e-6, "{g}");
        assert_eq!((*pan, *rate, *lowpass_hz), (0.5, 1.3333, None));
        assert_eq!(bus, "effects");
        // The starter is a cue when it reaches the ear.
        assert_eq!(
            backend.played,
            vec![Played {
                sample: "assets/s/starter.wav".to_owned(),
                when_s: 0.02,
                gain: gain_of(85.0),
                pan: 0.5,
                lowpass_hz: None,
                rate: 1.0,
                bus: "effects".to_owned(),
                bus_gain: 1.0,
            }]
        );
        // The next frame: the same voices move on (no restart), the lower loop gives way to
        // the upper one, and inside the cabin both through its low-pass.
        let state = json!({"time_s": 1.52, "vehicles": [{
            "entity": 7, "inside": true,
            "loops": [
                {"kind": "engine", "file": "assets/s/1500.wav", "gain": 0.1, "pitch": 1.36,
                 "level_db": 92.0, "lowpass_hz": 1200.0, "pan": 0.0, "bus": "engine"},
                {"kind": "engine", "file": "assets/s/2500.wav", "gain": 0.995, "pitch": 0.82,
                 "level_db": 92.0, "lowpass_hz": 1200.0, "pan": 0.0, "bus": "engine"}
            ],
            "cues": [{"id": "7:starter:0", "kind": "starter", "file": "assets/s/starter.wav",
                      "at_s": 0.02, "level_db": 85.0, "lowpass_hz": null, "pan": 0.5,
                      "bus": "effects"}]
        }]});
        engines.follow(&[("vehicles", &state)], &mut backend, &bus_of, |at_s| at_s);
        assert_eq!(
            started(&backend).len(),
            2,
            "no voice restarts: {:?}",
            backend.loops
        );
        let last = backend.loops.last().unwrap();
        let LoopEvent::Set {
            voice,
            gain,
            pan,
            lowpass_hz,
            rate,
        } = last
        else {
            panic!("{last:?}");
        };
        assert_eq!(
            (*voice, *pan, *lowpass_hz, *rate),
            (FIRST_LOOP_VOICE + 1, 0.0, Some(1200.0), 0.82)
        );
        let expected = 0.995 * f64::from(gain_of(92.0));
        assert!((f64::from(*gain) - expected).abs() < 1.0e-6, "{gain}");
        assert_eq!(backend.played.len(), 1, "a one-shot plays once");
        // A listed loop that is silent stays a voice at nothing, so it does not start over.
        let state = json!({"time_s": 1.54, "vehicles": [{
            "entity": 7,
            "loops": [
                {"kind": "engine", "file": "assets/s/1500.wav", "gain": 0.0, "pitch": 1.36,
                 "level_db": null, "lowpass_hz": null, "pan": null, "bus": "effects"}
            ],
            "cues": []
        }]});
        engines.follow(&[("vehicles", &state)], &mut backend, &bus_of, |at_s| at_s);
        assert_eq!(started(&backend).len(), 2);
        assert!(
            matches!(&backend.loops[backend.loops.len() - 2], LoopEvent::Set { voice, gain: 0.0, .. } if *voice == FIRST_LOOP_VOICE)
        );
        assert!(
            matches!(backend.loops.last(), Some(LoopEvent::Stop { voice }) if *voice == FIRST_LOOP_VOICE + 1)
        );
        // No simulation: every voice ends.
        let state = json!({"time_s": 1.56, "vehicles": [], "why": "no simulation is running; start one with sim.start"});
        engines.follow(&[("vehicles", &state)], &mut backend, &bus_of, |at_s| at_s);
        assert!(
            matches!(backend.loops.last(), Some(LoopEvent::Stop { voice }) if *voice == FIRST_LOOP_VOICE)
        );
        assert!(engines.voices.is_empty());
    }

    #[test]
    fn a_file_no_pack_has_is_told_once_and_asked_of_no_more() {
        let mut engines = Engines::new();
        engines.set_loader(loader(&[]));
        let mut backend = NullBackend::new();
        let state = json!({"time_s": 0.0, "vehicles": [{
            "entity": 3,
            "loops": [{"kind": "tyres", "file": "assets/s/none.wav", "gain": 0.5, "pitch": 1.0,
                       "level_db": 70.0, "lowpass_hz": null, "pan": 0.0, "bus": "effects"}],
            "cues": [{"id": "3:starter:0", "kind": "starter", "file": "assets/s/none.wav",
                      "at_s": 0.0, "level_db": 80.0, "lowpass_hz": null, "pan": 0.0,
                      "bus": "effects"}]
        }]});
        engines.follow(&[("vehicles", &state)], &mut backend, &bus_of, |at_s| at_s);
        engines.follow(&[("vehicles", &state)], &mut backend, &bus_of, |at_s| at_s);
        let problems = engines.take_problems();
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(
            problems[0].contains("\"assets/s/none.wav\""),
            "{problems:?}"
        );
        assert!(problems[0].contains("is in no pack"), "{problems:?}");
        assert!(backend.loops.is_empty() && backend.played.is_empty());
        assert!(engines.take_problems().is_empty(), "told once");
    }

    #[test]
    fn the_voices_of_two_vehicles_are_told_apart_by_their_file_and_entity() {
        let mut engines = Engines::new();
        engines.set_loader(loader(&["assets/s/loop.wav"]));
        let mut backend = NullBackend::new();
        let loop_ = |gain: f64| {
            json!({"kind": "engine", "file": "assets/s/loop.wav", "gain": gain, "pitch": 1.0,
                   "level_db": 80.0, "lowpass_hz": null, "pan": 0.0, "bus": "effects"})
        };
        let state = json!({"time_s": 0.0, "vehicles": [
            {"entity": 1, "loops": [loop_(0.5)], "cues": []},
            {"entity": 2, "loops": [loop_(0.25)], "cues": []}
        ]});
        engines.follow(&[("vehicles", &state)], &mut backend, &bus_of, |at_s| at_s);
        assert_eq!(started(&backend).len(), 2);
        // The first is gone: its voice ends, the other's stays.
        let state =
            json!({"time_s": 0.02, "vehicles": [{"entity": 2, "loops": [loop_(0.3)], "cues": []}]});
        engines.follow(&[("vehicles", &state)], &mut backend, &bus_of, |at_s| at_s);
        assert_eq!(
            backend.loops.last(),
            Some(&LoopEvent::Stop {
                voice: FIRST_LOOP_VOICE
            })
        );
        assert_eq!(engines.voices.len(), 1);
        engines.stop_all(&mut backend);
        assert_eq!(
            backend.loops.last(),
            Some(&LoopEvent::Stop {
                voice: FIRST_LOOP_VOICE + 1
            })
        );
    }

    #[test]
    fn the_loops_of_tools_and_actuators_are_followed_beside_the_vehicles() {
        let mut engines = Engines::new();
        engines.set_loader(loader(&["assets/s/cut.wav", "assets/s/drive.wav"]));
        let mut backend = NullBackend::new();
        let loop_ = |file: &str, gain: f64| {
            json!({"kind": "cut", "file": file, "gain": gain, "pitch": 0.7, "level_db": 70.0,
                   "pan": -0.25, "bus": "effects"})
        };
        // A bucket that is a tool and hangs from a driven joint: its cut loop and the loop
        // of its actuator are two voices, one file each; a cue is on its way.
        let tools = json!({"time_s": 0.0, "tools": [
            {"entity": 5, "loops": [loop_("assets/s/cut.wav", 0.4)], "cues": [
                {"id": "5:dump:120", "kind": "dump", "file": "assets/s/cut.wav", "at_s": 2.0,
                 "level_db": 80.0, "pan": 0.0, "bus": "effects"}]}
        ]});
        let actuators = json!({"time_s": 0.0, "actuators": [
            {"entity": 5, "loops": [loop_("assets/s/drive.wav", 1.0)], "cues": []}
        ]});
        let none = json!({"time_s": 0.0, "vehicles": []});
        engines.follow(
            &[
                ("vehicles", &none),
                ("tools", &tools),
                ("actuators", &actuators),
            ],
            &mut backend,
            &bus_of,
            |at_s| at_s,
        );
        let begun = started(&backend);
        assert_eq!(begun.len(), 2, "{begun:?}");
        assert!(
            begun
                .iter()
                .any(|(_, sample)| *sample == "assets/s/cut.wav")
        );
        assert!(
            begun
                .iter()
                .any(|(_, sample)| *sample == "assets/s/drive.wav")
        );
        assert_eq!(engines.voices.len(), 2);
        assert_eq!(backend.played.len(), 1, "the dump is played once");
        // The same file in two states is two voices: a tool's loop and its actuator's.
        let same = json!({"time_s": 0.02, "actuators": [
            {"entity": 5, "loops": [loop_("assets/s/cut.wav", 0.9)], "cues": []}
        ]});
        engines.follow(
            &[("vehicles", &none), ("tools", &tools), ("actuators", &same)],
            &mut backend,
            &bus_of,
            |at_s| at_s,
        );
        // The actuator's loop of `drive.wav` is gone with its listing; the one of `cut.wav`
        // stands beside the tool's, the same file in two states: two voices.
        assert_eq!(engines.voices.len(), 2, "one file, two voices");
        assert_eq!(
            backend.played.len(),
            1,
            "a cue plays once while it is listed"
        );
        // The run ends: every state is empty and every voice ends.
        let empty = json!({"time_s": 0.04, "tools": []});
        let empty_too = json!({"time_s": 0.04, "actuators": []});
        engines.follow(
            &[
                ("vehicles", &none),
                ("tools", &empty),
                ("actuators", &empty_too),
            ],
            &mut backend,
            &bus_of,
            |at_s| at_s,
        );
        assert!(engines.voices.is_empty());
        assert_eq!(
            backend
                .loops
                .iter()
                .filter(|e| matches!(e, LoopEvent::Stop { .. }))
                .count(),
            3,
            "the actuator's first loop, then both"
        );
    }
}
