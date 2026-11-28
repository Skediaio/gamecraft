//! The wasm side of the spike: the same runs as the native runner, by the road of
//! `cargo xtask wasm-hash` (`wasm-bindgen --target nodejs`, then Node). There is no clock
//! here: the Node driver times the call.

use wasm_bindgen::prelude::*;

use crate::{BODIES, EVERY, TICKS, report_json, run};

/// The report of the standard scene: `bodies` boxes for [`TICKS`] ticks, a hash every
/// [`EVERY`] ticks, everything moved by `origin_m` along +X and +Z. `bodies` 0 is [`BODIES`].
#[wasm_bindgen]
pub fn report(bodies: u32, origin_m: f64) -> String {
    let bodies = if bodies == 0 { BODIES } else { bodies };
    match run(bodies, origin_m, TICKS, EVERY, false) {
        Ok(outcome) => report_json(&outcome, origin_m),
        Err(error) => format!("{{\"error\":{error:?}}}"),
    }
}

/// The dump of the standard scene: one JSON line per checkpoint with every body's bits.
#[wasm_bindgen]
pub fn dump(bodies: u32, origin_m: f64) -> String {
    let bodies = if bodies == 0 { BODIES } else { bodies };
    match run(bodies, origin_m, TICKS, EVERY, true) {
        Ok(outcome) => outcome.dump.join("\n"),
        Err(error) => format!("{{\"error\":{error:?}}}"),
    }
}

/// The report of `bodies` boxes stepped `ticks` ticks without checkpoints (`every` 0): what
/// the Node driver times.
#[wasm_bindgen]
pub fn timed(bodies: u32, ticks: u32) -> String {
    let bodies = if bodies == 0 { BODIES } else { bodies };
    match run(bodies, 0.0, u64::from(ticks), 0, false) {
        Ok(outcome) => report_json(&outcome, 0.0),
        Err(error) => format!("{{\"error\":{error:?}}}"),
    }
}
