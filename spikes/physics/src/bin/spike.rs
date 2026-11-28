//! The native runner of the physics spike.
//!
//! ```text
//! physics-spike report <bodies> [origin_m]   hashes every 60 ticks of 600, and the step times
//! physics-spike dump <bodies> [origin_m]     one JSON line per checkpoint: every body's bits
//! physics-spike bench <bodies> <ticks>       the step times of a run at the origin, no checkpoints
//! ```
//!
//! `<bodies>` 0 is the standard 200. The report goes to standard output as one JSON line.

use gamecraft_physics_spike::{BODIES, EVERY, TICKS, report_json, run};

/// Reads argument `n` as a number, or `fallback`: the body count, the origin, the ticks.
fn number(args: &[String], n: usize, fallback: f64) -> Result<f64, String> {
    match args.get(n) {
        None => Ok(fallback),
        Some(text) => text.parse::<f64>().map_err(|_| {
            format!("`{text}` is not a number; see the usage in the source of the runner")
        }),
    }
}

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command: &str = match args.first() {
        Some(command) => command,
        None => {
            return Err(
                "usage: physics-spike report|dump <bodies> [origin_m] | bench <bodies> <ticks>"
                    .to_owned(),
            );
        }
    };
    let bodies = (number(&args, 1, f64::from(BODIES))?.round() as u32).max(1);
    match command {
        "report" => {
            let origin_m = number(&args, 2, 0.0)?;
            let outcome = run(bodies, origin_m, TICKS, EVERY, false)?;
            println!("{}", report_json(&outcome, origin_m));
        }
        "dump" => {
            let origin_m = number(&args, 2, 0.0)?;
            let outcome = run(bodies, origin_m, TICKS, EVERY, true)?;
            for line in outcome.dump {
                println!("{line}");
            }
        }
        "bench" => {
            let ticks = (number(&args, 2, TICKS as f64)?.round() as u64).max(1);
            let outcome = run(bodies, 0.0, ticks, 0, false)?;
            println!("{}", report_json(&outcome, 0.0));
        }
        other => {
            return Err(format!(
                "`{other}` is not a command of the runner: report, dump or bench"
            ));
        }
    }
    Ok(())
}
