//! Prints the native report of the scenarios as one line of JSON, for `cargo xtask wasm-hash`.
//! With a scenario's name, prints that one's outcome alone (its hashes, to pin them). With
//! `--time`, says on standard error how long each scenario took (`cargo xtask wasm-hash
//! --time`): a number for the report, never compared.

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let time = args.iter().any(|arg| arg == "--time");
    let named = args.iter().find(|arg| !arg.starts_with("--"));
    if let Some(name) = named {
        match gamecraft_wasmcheck::run_named(name) {
            Ok(outcome) => println!("{}", gamecraft_wasmcheck::outcome_json(&outcome)),
            Err(why) => {
                eprintln!("{why}");
                std::process::exit(2);
            }
        }
        return;
    }
    let report = if time {
        // Timed: each scenario's wall time on standard error, the report as ever on stdout.
        let scenarios: Vec<serde_json::Value> = gamecraft_wasmcheck::SCENARIOS
            .iter()
            .map(|scenario| {
                let start = std::time::Instant::now();
                let outcome = gamecraft_wasmcheck::run_scenario(scenario);
                eprintln!(
                    "time native {}: {:.0} ms",
                    scenario.name,
                    start.elapsed().as_secs_f64() * 1000.0
                );
                gamecraft_wasmcheck::outcome_json(&outcome)
            })
            .collect();
        serde_json::json!({ "scenarios": scenarios }).to_string()
    } else {
        gamecraft_wasmcheck::report_json()
    };
    println!("{report}");
}
