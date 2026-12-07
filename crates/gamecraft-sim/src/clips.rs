//! A clip a character plays by name (`anim.play`, `docs/design/animation.md`, *Playing a
//! clip by name*). The simulation keeps no pose: it keeps **what plays, on which joints, and
//! how far**, and it is the clock. A play begins on the tick of the command, its time is the
//! simulation's (a tick a [`DT`]), a play of a known length ends on a whole tick and says so
//! with a `clip_ended` event, and what plays is in the state hash only while anything does.
//! The picture a host draws of it is the host's: the layer's weight is computed here, from
//! numbers both share, so a picture and `anim.playing` agree.
//!
//! - [`ClipLayer`]: the joints the clip is a layer over: the whole body, the upper body (over
//!   a locomotion that goes on underneath), the arms, or the clip's own channels and what is
//!   under them.
//! - [`ClipPlay`]: a play: the clip, its layer, whether it loops, the fades, when it began and
//!   when it ends ([`ClipPlay::at`]: its time, its progress and its weight at a tick).
//! - [`ClipEnd`]: why a play ended: it came to its end, it was stopped, or another replaced
//!   it.

use gamecraft_math::StateHasher;
use serde::Serialize;

use crate::{EntityId, Sim, SimError, TICK_HZ, events::EventKind};

/// Most characters in the name of a clip.
pub const MAX_CLIP_NAME_CHARS: usize = 200;
/// The longest fade in or out of a play, seconds.
pub const MAX_BLEND_S: f64 = 10.0;
/// The default fade in and out of a play, seconds: the locomotion graph's own crossfade.
pub const DEFAULT_BLEND_S: f64 = 0.2;
/// The longest clip a play is timed for, seconds ([`gamecraft_world::MAX_CLIP_DURATION_S`]).
pub const MAX_CLIP_DURATION_S: f64 = gamecraft_world::MAX_CLIP_DURATION_S;

/// The joints a played clip is a layer over. The locomotion goes on underneath in every case,
/// so when the layer fades out the character is in step.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ClipLayer {
    /// The whole body: what the clip has no channel for takes its rest pose.
    Body,
    /// The upper body: the chest's chain, the neck, the head and the arms.
    UpperBody,
    /// The arms alone.
    Arms,
    /// The clip's own channels, and what is under them; every other joint keeps the
    /// locomotion's pose.
    Channels,
}

impl ClipLayer {
    /// Its name, as the command takes it.
    pub fn name(self) -> &'static str {
        match self {
            ClipLayer::Body => "body",
            ClipLayer::UpperBody => "upper_body",
            ClipLayer::Arms => "arms",
            ClipLayer::Channels => "channels",
        }
    }

    /// The layer of its name; `None` for another word.
    pub fn of_name(name: &str) -> Option<Self> {
        [
            ClipLayer::Body,
            ClipLayer::UpperBody,
            ClipLayer::Arms,
            ClipLayer::Channels,
        ]
        .into_iter()
        .find(|l| l.name() == name)
    }

    /// The layers, by name, for an error that names the nearest.
    pub const NAMES: [&'static str; 4] = ["body", "upper_body", "arms", "channels"];
}

/// Why a play of a clip ended ([`Sim::play_clip`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ClipEnd {
    /// A play of a known length came to its end.
    Ended,
    /// It was stopped with `anim.stop`, or its character went down.
    Stopped,
    /// Another clip was played on the same character.
    Replaced,
}

/// What is wrong with a play a command asks for, as a sentence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipError(pub String);

/// A clip a character plays: what was asked and when it began. One at a time on a character
/// ([`Sim::play_clip`]); time is the simulation's.
#[derive(Clone, Debug, PartialEq)]
pub struct ClipPlay {
    /// The clip, by the name it was played by.
    pub clip: String,
    /// The joints it is a layer over.
    pub layer: ClipLayer,
    /// Whether it starts over at its end: it then never ends by itself.
    pub looping: bool,
    /// The ticks its layer takes to come to its full weight.
    pub blend_in_ticks: u32,
    /// The ticks its layer takes to leave before the play ends, or from a stop.
    pub blend_out_ticks: u32,
    /// The tick it began.
    started_tick: u64,
    /// The tick a play that does not loop ends on: the tick it began plus its length in
    /// ticks, at least one. `None` when the clip's length is not known: it plays until it is
    /// stopped.
    ends_tick: Option<u64>,
    /// The tick its fade-out began before its own end, by `anim.stop`.
    stopped_at: Option<u64>,
}

/// Where a play is at a tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ClipPhase {
    /// Coming to its weight.
    FadingIn,
    /// At its weight.
    Holding,
    /// Leaving: it ends, or was stopped.
    FadingOut,
}

/// What a play comes to at a tick: the numbers a picture draws by and `anim.playing` answers.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ClipPlaying {
    /// The clip.
    pub clip: String,
    /// The joints it is a layer over.
    pub layer: ClipLayer,
    /// Whether it starts over at its end.
    pub looping: bool,
    /// The clip's clock, seconds: the ticks since it began, a [`DT`] each.
    pub time_s: f64,
    /// Seconds since it began.
    pub elapsed_s: f64,
    /// The clip's length, when it is known.
    pub duration_s: Option<f64>,
    /// How far it has come, 0 to 1, when its length is known and it does not loop; `None`
    /// otherwise.
    pub progress: Option<f64>,
    /// Its share of the picture, 0 to 1.
    pub weight: f32,
    /// Where its fades are.
    pub phase: ClipPhase,
    /// The simulation's time, seconds, when it leaves: when its fade-out is over. `None` for
    /// a play that loops or has no known length, until it is stopped.
    pub ends_at_s: Option<f64>,
    /// Seconds until it leaves, when it is on its way out (it ends, or was stopped); `None`
    /// otherwise.
    pub left_s: Option<f64>,
}

/// The seconds of `ticks` on the simulation's clock, as [`Sim::time_s`] counts them.
fn seconds(ticks: u64) -> f64 {
    ticks as f64 / f64::from(TICK_HZ)
}

impl ClipEnd {
    /// Its name, as a `clip_ended` trigger's `reason` takes it
    /// ([`gamecraft_world::CLIP_END_REASONS`]).
    pub fn name(self) -> &'static str {
        match self {
            ClipEnd::Ended => "ended",
            ClipEnd::Stopped => "stopped",
            ClipEnd::Replaced => "replaced",
        }
    }
}

impl ClipPlay {
    /// The play of `clip` begun on `tick`: `duration_s` is the clip's length (`None` or 0: a
    /// clip with no time of its own, which plays until it is stopped), `blend_in_s` and
    /// `blend_out_s` its fades, 0 to [`MAX_BLEND_S`]. A play that loops never ends by itself.
    /// A length is rounded to whole ticks, and is at least one.
    pub fn new(
        clip: &str,
        layer: ClipLayer,
        looping: bool,
        duration_s: Option<f64>,
        blend_in_s: f64,
        blend_out_s: f64,
        tick: u64,
    ) -> Result<Self, ClipError> {
        let name = clip.trim();
        if name.is_empty() {
            return Err(ClipError(
                "`clip` is empty: name a clip of the character's model".into(),
            ));
        }
        if name.chars().count() > MAX_CLIP_NAME_CHARS {
            return Err(ClipError(format!(
                "`clip` has {} characters, at most {MAX_CLIP_NAME_CHARS} are taken",
                name.chars().count()
            )));
        }
        let ticks = |seconds: f64, what: &str| -> Result<u32, ClipError> {
            if !seconds.is_finite() || !(0.0..=MAX_BLEND_S).contains(&seconds) {
                return Err(ClipError(format!(
                    "`{what}` {seconds} is not a number of seconds between 0 and {MAX_BLEND_S}"
                )));
            }
            Ok((seconds * f64::from(TICK_HZ)).round() as u32)
        };
        if let Some(d) = duration_s
            && (!d.is_finite() || !(0.0..=MAX_CLIP_DURATION_S).contains(&d))
        {
            return Err(ClipError(format!(
                "`duration_s` {d} is not a number of seconds between 0 and {MAX_CLIP_DURATION_S}"
            )));
        }
        let blend_in_ticks = ticks(blend_in_s, "blend_in_s")?;
        let blend_out_ticks = ticks(blend_out_s, "blend_out_s")?;
        // A length of 0 is a pose: it has no time of its own and plays until it is stopped.
        let ends_tick = match duration_s {
            Some(d) if d > 0.0 => {
                let length = ((d * f64::from(TICK_HZ)).round() as u64).max(1);
                Some(tick.saturating_add(length))
            }
            _ => None,
        };
        Ok(ClipPlay {
            clip: name.to_string(),
            layer,
            looping,
            blend_in_ticks,
            blend_out_ticks,
            started_tick: tick,
            ends_tick,
            stopped_at: None,
        })
    }

    /// The tick it began.
    pub fn started_tick(&self) -> u64 {
        self.started_tick
    }

    /// The tick a play fades out from: before its own end (a play that loops has none), or
    /// from a stop.
    fn fade_out_from(&self) -> Option<u64> {
        self.stopped_at.or_else(|| {
            (!self.looping)
                .then_some(self.ends_tick)
                .flatten()
                .map(|end| end.saturating_sub(u64::from(self.blend_out_ticks)))
        })
    }

    /// The tick the play leaves the simulation on: when its fade-out is over.
    fn leaves_at(&self) -> Option<u64> {
        match self.stopped_at {
            Some(stopped) => Some(stopped.saturating_add(u64::from(self.blend_out_ticks))),
            None if !self.looping => self.ends_tick,
            None => None,
        }
    }

    /// What the play is at `tick`: its time, its progress and its weight.
    pub fn at(&self, tick: u64) -> ClipPlaying {
        let elapsed = tick.saturating_sub(self.started_tick);
        let time_s = seconds(elapsed);
        let duration_s = if self.looping {
            None
        } else {
            self.ends_tick
                .map(|end| seconds(end.saturating_sub(self.started_tick)))
        };
        let progress = duration_s
            .filter(|d| *d > 0.0)
            .map(|d| (time_s / d).clamp(0.0, 1.0));
        let share = |from: u64, ticks: u32| -> f32 {
            if ticks == 0 {
                return 1.0;
            }
            (tick.saturating_sub(from) as f64 / f64::from(ticks)).clamp(0.0, 1.0) as f32
        };
        let fading_in = share(self.started_tick, self.blend_in_ticks);
        // No fade-out ticks: at its weight until it goes.
        let fading_out = match self.fade_out_from() {
            Some(from) if self.blend_out_ticks > 0 => 1.0 - share(from, self.blend_out_ticks),
            _ => 1.0,
        };
        let weight = fading_in.min(fading_out).clamp(0.0, 1.0);
        // A play is on its way out from the tick its fade-out begins, at its full weight
        // still on that tick.
        let on_the_way_out = self.fade_out_from().is_some_and(|from| tick >= from);
        let phase = if on_the_way_out {
            ClipPhase::FadingOut
        } else if fading_in < 1.0 {
            ClipPhase::FadingIn
        } else {
            ClipPhase::Holding
        };
        let ends_at_s = self.leaves_at().map(seconds);
        // Whole ticks, so the number is as clean as the clock's.
        let left_s = on_the_way_out
            .then(|| {
                self.leaves_at()
                    .map(|leaves| seconds(leaves.saturating_sub(tick)))
            })
            .flatten();
        ClipPlaying {
            clip: self.clip.clone(),
            layer: self.layer,
            looping: self.looping,
            time_s,
            elapsed_s: time_s,
            duration_s,
            progress,
            weight,
            phase,
            ends_at_s,
            left_s,
        }
    }

    /// Whether the play has come to its end on `tick`, and why; `None` while it plays.
    pub fn ended_at(&self, tick: u64) -> Option<ClipEnd> {
        match self.leaves_at() {
            Some(leaves) if tick >= leaves => Some(if self.stopped_at.is_some() {
                ClipEnd::Stopped
            } else {
                ClipEnd::Ended
            }),
            _ => None,
        }
    }
}

impl Sim {
    /// Plays `play` on the character `who` from this tick: it is the only clip the character
    /// plays, and one that played before is replaced (a `clip_ended` event says so). An error
    /// when the entity is no character of the simulation.
    pub fn play_clip(&mut self, who: EntityId, play: ClipPlay) -> Result<(), SimError> {
        if !self.bodies.contains_key(&who) {
            return Err(if self.world.entity(who).is_some() {
                SimError::NotACharacter(who)
            } else {
                SimError::NoEntity(who)
            });
        }
        if let Some(before) = self.clips.insert(who, play) {
            self.push_event(
                self.tick,
                EventKind::ClipEnded {
                    who,
                    clip: before.clip,
                    reason: ClipEnd::Replaced,
                },
            );
        }
        Ok(())
    }

    /// Stops the clip the character `who` plays: its layer fades out over the play's
    /// `blend_out_s` and a `clip_ended` event says when it has. Nothing changes when none
    /// plays or one is already leaving. The play that was stopped, when one was.
    pub fn stop_clip(&mut self, who: EntityId) -> Option<&ClipPlay> {
        if let Some(play) = self.clips.get_mut(&who)
            && play.stopped_at.is_none()
        {
            play.stopped_at = Some(self.tick);
            return Some(play);
        }
        None
    }

    /// What the character `who` plays at this tick; `None` when nothing plays.
    pub fn clip_playing(&self, who: EntityId) -> Option<ClipPlaying> {
        self.clips.get(&who).map(|play| play.at(self.tick))
    }

    /// What every character plays at this tick, by character.
    pub fn clips_playing(&self) -> impl Iterator<Item = (EntityId, ClipPlaying)> + '_ {
        let tick = self.tick;
        self.clips
            .iter()
            .map(move |(who, play)| (*who, play.at(tick)))
    }

    /// The plays that ended on the tick that just ended, in id order: each one whose fade-out
    /// is over, one whose character went down (it leaves at once), and one whose character is
    /// gone (without an event).
    pub(crate) fn advance_clips(&mut self) -> Vec<EventKind> {
        let tick = self.tick;
        let mut events = Vec::new();
        let mut gone = Vec::new();
        for (who, play) in &self.clips {
            let Some(entity) = self.world.entity(*who) else {
                gone.push(*who);
                continue;
            };
            if entity.is_down() {
                events.push(EventKind::ClipEnded {
                    who: *who,
                    clip: play.clip.clone(),
                    reason: ClipEnd::Stopped,
                });
                gone.push(*who);
            } else if let Some(reason) = play.ended_at(tick) {
                events.push(EventKind::ClipEnded {
                    who: *who,
                    clip: play.clip.clone(),
                    reason,
                });
                gone.push(*who);
            }
        }
        for who in &gone {
            self.clips.remove(who);
        }
        events
    }

    /// The clips characters play, written only while anybody plays one, so a world where
    /// nobody does hashes as it did before clips were played.
    pub(crate) fn hash_clips(&self, hasher: &mut StateHasher) {
        if self.clips.is_empty() {
            return;
        }
        hasher.write_u64(HASH_MARK_CLIPS);
        hasher.write_u64(self.clips.len() as u64);
        for (who, play) in &self.clips {
            hasher.write_u64(who.0);
            hasher.write_str(&play.clip);
            hasher.write_u64(play.layer.name().len() as u64);
            hasher.write_bool(play.looping);
            hasher.write_u64(u64::from(play.blend_in_ticks));
            hasher.write_u64(u64::from(play.blend_out_ticks));
            hasher.write_u64(self.tick.saturating_sub(play.started_tick));
            hasher.write_u64(
                play.leaves_at()
                    .map_or(u64::MAX, |leaves| leaves.saturating_sub(self.tick)),
            );
        }
    }
}

/// Marks the clips characters play in the state hash: written only while anybody does.
const HASH_MARK_CLIPS: u64 = 0xC11B_C11B_C11B_C11B;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DT, EntityId};
    use gamecraft_world::{
        Character, Component, EntityDraft, Health, Terrain, TerrainSource, World,
    };

    /// A flat world with one character, in a running simulation after two ticks.
    fn sim() -> (Sim, EntityId) {
        let mut world = World::new("clips", 11);
        world.terrain = Some(Terrain {
            size_m: 64.0,
            cell_m: 2.0,
            source: TerrainSource::Flat { height_m: 0.0 },
            ..Terrain::default()
        });
        let id = world
            .add_entity(EntityDraft {
                name: "Actor".into(),
                components: vec![
                    Component::Character(Character::default()),
                    Component::Health(Health::default()),
                ],
                ..EntityDraft::default()
            })
            .expect("a valid entity");
        let mut sim = Sim::new(world).expect("a valid world");
        sim.step(2);
        (sim, id)
    }

    fn play(clip: &str, looping: bool, duration_s: Option<f64>, tick: u64) -> ClipPlay {
        ClipPlay::new(
            clip,
            ClipLayer::UpperBody,
            looping,
            duration_s,
            0.2,
            0.2,
            tick,
        )
        .expect("a valid play")
    }

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn a_play_fades_in_holds_and_leaves_before_its_end() {
        // 1 s long, begun at tick 100: in over 12 ticks, out over the last 12.
        let p = play("wave", false, Some(1.0), 100);
        assert_eq!(p.started_tick(), 100);
        assert_eq!(p.ended_at(100), None);
        let at = |tick| p.at(tick);
        assert!(near(at(100).weight as f64, 0.0) && at(100).phase == ClipPhase::FadingIn);
        assert!(near(at(106).weight as f64, 0.5), "{:?}", at(106));
        assert!(near(at(112).weight as f64, 1.0) && at(112).phase == ClipPhase::Holding);
        assert!(
            near(at(112).time_s, 0.2),
            "the clip's clock is the ticks since it began"
        );
        assert!(at(112).left_s.is_none());
        // The fade-out takes the last 0.2 s: from tick 148.
        assert_eq!(at(147).phase, ClipPhase::Holding);
        assert!(near(at(154).weight as f64, 0.5), "{:?}", at(154));
        assert_eq!(at(154).phase, ClipPhase::FadingOut);
        assert!(near(at(154).left_s.unwrap(), 0.1), "{:?}", at(154));
        assert!(at(154).ends_at_s.is_some());
        assert!(near(at(154).progress.unwrap(), 0.9), "{:?}", at(154));
        assert!(
            near(at(160).ends_at_s.unwrap(), 160.0 * DT),
            "the clock, not the clip's time"
        );
        assert!(
            at(147).left_s.is_none(),
            "not on its way out before tick 148"
        );
        assert!(
            near(at(148).left_s.unwrap(), 12.0 * DT),
            "on its way out from tick 148"
        );
        assert_eq!(p.ended_at(159), None);
        assert_eq!(p.ended_at(160), Some(ClipEnd::Ended));
        assert_eq!(p.ended_at(400), Some(ClipEnd::Ended));
    }

    #[test]
    fn a_short_play_never_reaches_its_full_weight_and_a_long_fade_is_capped() {
        // 0.2 s long with fades of 0.2 s: the ramps meet at half weight.
        let p = play("blink", false, Some(0.2), 0);
        assert!(near(p.at(6).weight as f64, 0.5), "{:?}", p.at(6));
        assert_eq!(p.ended_at(12), Some(ClipEnd::Ended));
        // A length rounds to whole ticks, and is at least one tick.
        let p = play("blink", false, Some(0.001), 0);
        assert_eq!(p.ended_at(1), Some(ClipEnd::Ended));
        // No fade at all: full weight at once, gone at its end.
        let p = ClipPlay::new("blink", ClipLayer::Body, false, Some(0.5), 0.0, 0.0, 0)
            .expect("a valid play");
        assert!(near(p.at(0).weight as f64, 1.0) && p.at(0).phase == ClipPhase::Holding);
        assert!(near(p.at(29).weight as f64, 1.0), "{:?}", p.at(29));
        assert_eq!(
            p.at(29).phase,
            ClipPhase::Holding,
            "no fade-out: holding until it goes"
        );
        assert_eq!(p.ended_at(30), Some(ClipEnd::Ended));
        // A length of 0 is a pose: it plays until it is stopped, and a negative one is refused.
        let pose = play("pose_stand", false, Some(0.0), 0);
        assert!(pose.ended_at(100_000).is_none() && pose.at(100_000).ends_at_s.is_none());
        assert_eq!(
            ClipPlay::new("blink", ClipLayer::Body, false, Some(-2.0), 0.2, 0.2, 0)
                .err()
                .map(|e| e.0),
            Some("`duration_s` -2 is not a number of seconds between 0 and 3600".to_string())
        );
        assert_eq!(
            ClipPlay::new("blink", ClipLayer::Body, false, Some(0.5), 10.01, 0.0, 0)
                .err()
                .map(|e| e.0),
            Some("`blend_in_s` 10.01 is not a number of seconds between 0 and 10".to_string())
        );
    }

    #[test]
    fn a_looping_play_or_one_of_unknown_length_plays_until_stopped() {
        let p = play("dance", true, Some(1.0), 0);
        assert!(p.ended_at(10_000).is_none());
        let at = p.at(9000);
        assert!(near(at.time_s, 150.0) && at.duration_s.is_none() && at.progress.is_none());
        assert!(at.ends_at_s.is_none() && at.weight == 1.0, "{at:?}");
        let p = play("anything", false, None, 0);
        assert!(p.ended_at(10_000).is_none());
        assert!(p.at(10_000).ends_at_s.is_none());
    }

    #[test]
    fn a_stopped_play_leaves_over_its_fade_out_and_a_new_one_replaces_it() {
        let (mut sim, actor) = sim();
        let tick = sim.tick();
        assert!(sim.clip_playing(actor).is_none());
        // Not a character.
        let thing = sim
            .world()
            .entities()
            .find(|e| e.character().is_none())
            .map(|e| e.id);
        if let Some(thing) = thing {
            assert!(matches!(
                sim.play_clip(thing, play("x", false, None, tick)),
                Err(SimError::NotACharacter(_))
            ));
        }
        assert!(matches!(
            sim.play_clip(EntityId(9999), play("x", false, None, tick)),
            Err(SimError::NoEntity(_))
        ));
        sim.play_clip(actor, play("dance", true, None, tick))
            .expect("the actor plays");
        sim.step(60);
        assert!(near(sim.clip_playing(actor).unwrap().time_s, 1.0));
        // Stopped at tick 62: full weight still, gone 12 ticks later.
        assert!(sim.stop_clip(actor).is_some());
        assert!(
            sim.stop_clip(actor).is_none(),
            "stopping again changes nothing"
        );
        sim.step(1);
        let run = sim.clip_playing(actor).unwrap();
        assert_eq!(run.phase, ClipPhase::FadingOut);
        assert!(near(run.left_s.unwrap(), 11.0 / 60.0), "{run:?}");
        assert!(near(run.ends_at_s.unwrap(), 74.0 / 60.0), "{run:?}");
        assert_eq!(
            run.left_s,
            Some(11.0 / 60.0),
            "whole ticks over the clock's hertz"
        );
        assert!(sim.take_events().is_empty(), "no event before it is gone");
        sim.step(11);
        let events = sim.take_events();
        assert_eq!(events.len(), 1, "{events:?}");
        assert!(matches!(
            &events[0].kind,
            EventKind::ClipEnded {
                who,
                clip,
                reason: ClipEnd::Stopped
            } if *who == actor && clip == "dance"
        ));
        assert!(sim.clip_playing(actor).is_none());
        // A new play replaces the one playing, which says so at once.
        sim.play_clip(actor, play("wave", false, Some(5.0), sim.tick()))
            .expect("the actor plays");
        sim.play_clip(actor, play("cheer", false, Some(5.0), sim.tick()))
            .expect("the actor plays");
        let events = sim.take_events();
        assert!(
            matches!(
                &events[0].kind,
                EventKind::ClipEnded {
                    clip,
                    reason: ClipEnd::Replaced,
                    ..
                } if clip == "wave"
            ),
            "{events:?}"
        );
        assert_eq!(sim.clips_playing().count(), 1);
        assert_eq!(sim.clip_playing(actor).unwrap().clip, "cheer");
    }

    #[test]
    fn what_plays_is_in_the_hash_and_a_finished_play_leaves_no_trace() {
        let (mut a, actor) = sim();
        let (mut b, actor_b) = sim();
        let quiet = a.state_hash();
        assert_eq!(quiet, b.state_hash());
        // The same play at the same tick: equal hashes.
        a.play_clip(actor, play("dance", true, None, a.tick()))
            .expect("the actor plays");
        b.play_clip(actor_b, play("dance", true, None, b.tick()))
            .expect("the actor plays");
        assert_eq!(a.state_hash(), b.state_hash());
        a.step(30);
        b.step(30);
        assert_eq!(a.state_hash(), b.state_hash());
        // The same play of another clip, or on another layer, hashes apart.
        let (mut c, actor_c) = sim();
        c.play_clip(
            actor_c,
            ClipPlay::new("dance", ClipLayer::Body, true, None, 0.2, 0.2, c.tick())
                .expect("a valid play"),
        )
        .expect("the actor plays");
        c.step(30);
        assert_ne!(a.state_hash(), c.state_hash());
        // Stopped and gone: the hash is the quiet one again.
        a.stop_clip(actor);
        a.step(12);
        assert!(a.clip_playing(actor).is_none());
        let (mut quiet_later, _) = sim();
        quiet_later.step(42);
        assert_eq!(a.state_hash(), quiet_later.state_hash());
    }

    #[test]
    fn a_character_that_is_down_loses_its_play() {
        let (mut sim, actor) = sim();
        sim.play_clip(actor, play("dance", true, None, sim.tick()))
            .expect("the actor plays");
        // Its health used up in the running world: down from the next step on.
        let mut world = sim.world().clone();
        if let Some(e) = world.entity_mut(actor)
            && let Some(health) = e.health_mut()
        {
            health.current = 0.0;
        }
        sim.replace_world(world).expect("a valid change");
        sim.step(1);
        assert!(sim.clip_playing(actor).is_none());
        let events = sim.take_events();
        assert!(
            matches!(
                &events[0].kind,
                EventKind::ClipEnded {
                    who,
                    reason: ClipEnd::Stopped,
                    ..
                } if *who == actor
            ),
            "{events:?}"
        );
    }

    #[test]
    fn a_play_refuses_an_empty_or_endless_name_and_clip_names() {
        assert!(ClipPlay::new("", ClipLayer::Body, false, None, 0.2, 0.2, 0).is_err());
        assert!(ClipPlay::new("  ", ClipLayer::Body, false, None, 0.2, 0.2, 0).is_err());
        let long: String = std::iter::repeat_n('a', MAX_CLIP_NAME_CHARS + 1).collect();
        assert!(ClipPlay::new(&long, ClipLayer::Body, false, None, 0.2, 0.2, 0).is_err());
        assert!(
            ClipPlay::new("wave", ClipLayer::Body, false, Some(f64::NAN), 0.2, 0.2, 0).is_err()
        );
        assert!(ClipPlay::new("wave", ClipLayer::Body, false, Some(4000.0), 0.2, 0.2, 0).is_err());
        assert!(
            ClipPlay::new(" wave ", ClipLayer::Body, false, None, 0.2, 0.2, 0)
                .is_ok_and(|p| p.clip == "wave")
        );
        for (name, layer) in [
            ("body", ClipLayer::Body),
            ("upper_body", ClipLayer::UpperBody),
            ("arms", ClipLayer::Arms),
            ("channels", ClipLayer::Channels),
        ] {
            assert_eq!(ClipLayer::of_name(name), Some(layer));
            assert_eq!(layer.name(), name);
        }
        assert_eq!(ClipLayer::of_name("head"), None);
    }
}
