//! Ambience by weather and place (`docs/design/sound.md`, *Ambience*): a pack's
//! `sounds.ambience` lists beds of files heard where the world's weather and the listener's
//! audio zone let them. The host that opened the pack hands the layers to the session
//! ([`Session::set_ambience`]), as it hands the pack's samples to its bank; the session says
//! which sound at what share, crossfaded as the weather and the zone change
//! (`audio.ambience.state`), and the window plays them. Not simulation state: in no state
//! hash and in no journal, like music (decision of 2026-12-04).

use crate::error::CommandError;
use crate::params::Params;
use crate::session::{Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, param, spec};
use serde_json::{Value, json};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[Registration {
    spec: state_spec,
    handler: Handler::Query(state),
}];

const STATE_RESULT: &str = "{time_s, at, environment, weather: {rain, wind_speed_mps, \
     time_of_day_h}, layers: [{name, gain, target, bus, volume_db, lowpass_hz, fade_s, fade: \
     {elapsed_s, duration_s, remaining_s} | null}], why?}: `gain` and `target` are the layer's \
     share, 0 to 1, now and where it goes; `volume_db` is how loud the layer is now, decibels, \
     and `lowpass_hz` the cutoff of its low-pass (null: none): its own, or those of the \
     listener's environment in the layer's `by_environment`, moving over `fade_s` as the \
     listener crosses into it; its bus comes on top of both; `at` is null when no point is \
     known; `fade` is the crossfade under way. `why` says so when the host handed over no \
     ambience layer (no pack is open, or the `sounds` of its packs name none)";

fn state_spec() -> CommandSpec {
    spec(
        "audio.ambience.state",
        "Ambience State",
        "Which ambience layers of the pack sound for the listener, and at what share: each \
         layer's share by the world's weather (`rain`, `wind_speed_mps`, `time_of_day_h`: \
         design/sound.md, Ambience) and by the environment of the audio zone the listener \
         stands in, crossfaded over the layer's `fade_s` as they change; and how loud each \
         layer is there and how dull (its `volume_db` and its `lowpass_hz`: the environment's \
         entry in the layer's `by_environment`, else the layer's own), crossfaded the same \
         way. The clock is the session's: a running simulation's ticks, else the time a host \
         hands over. Nothing of it is in the world or in any state hash. The window plays the \
         layers on the busses named; without a sound device this tells what it would play.",
        vec![param(
            "at",
            T::Point3,
            "Where the listener is, for the zone: a character's eye, or anywhere else. Left \
             out: the host's ear while it is set (sim.listen); the environment outside every \
             zone otherwise.",
        )],
        STATE_RESULT,
        json!({"at": [0, 1.65, 0]}),
    )
    .query()
}

fn state(session: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let at = match p.point3("at")? {
        Some(at) => Some(at),
        None => session.live().and_then(|sim| sim.ear()),
    };
    let mut out = session.ambience(at, None);
    let none = out
        .get("layers")
        .and_then(Value::as_array)
        .is_none_or(|layers| layers.is_empty());
    if none && let Some(map) = out.as_object_mut() {
        map.insert(
            "why".into(),
            json!(
                "no ambience layer was handed over: no pack is open, or the `sounds` of its \
                 packs name no `ambience`"
            ),
        );
    }
    Ok(out)
}
