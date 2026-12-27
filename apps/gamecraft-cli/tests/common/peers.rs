//! What two headless peers of a session (`gamecraft-cli join --peers`) must end on, whatever the
//! machine they run on. Peers play in real time: one the machine holds up falls behind the
//! others and gives the empty record for the ticks it missed (`ungiven_ticks`), so the round it
//! plays is another round than its script says. The oracle is therefore what the peers really
//! gave: the log of the session (`--log`), stepped by a session alone. Only when no peer missed
//! a tick is it the script's round, and then its pinned hash holds too.

use gamecraft_automation::{Access, Host};
use gamecraft_engine::rollback::TickInputs;
use gamecraft_sim::{Face, Input};
use gamecraft_world::World;
use serde_json::{Value, json};
use std::path::Path;
#[cfg(unix)]
use std::process::{Child, Command};
#[cfg(unix)]
use std::time::Duration;

/// The log a peer wrote.
pub fn log_of(path: &Path) -> Vec<TickInputs> {
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// The ticks a peer gave the empty record for.
pub fn ungiven(report: &Value) -> u64 {
    report["net"]["ungiven_ticks"].as_u64().unwrap()
}

/// The world file `world` in a session alone, started: opened with the pack above it, as the
/// peers open it.
pub fn started(world: &Path) -> Host {
    let world = std::fs::canonicalize(world).unwrap();
    let folder = world.parent().unwrap();
    let mut host = Host::new(
        World::new("Untitled", 0),
        Access {
            read_root: Some(folder.to_path_buf()),
            write_root: None,
            max_world_bytes: None,
            cache_beside_files: false,
        },
    );
    host.execute("file.open", &json!({"path": world.display().to_string()}))
        .unwrap();
    host.execute("sim.start", &json!({})).unwrap();
    host
}

/// The state hash of a session alone that plays the world file `world` for `ticks` ticks on the
/// records of `log`, each given before the tick it was stepped on.
pub fn alone(world: &Path, log: &[TickInputs], ticks: u64) -> String {
    let mut host = started(world);
    let mut log = log.iter().peekable();
    for tick in 1..=ticks {
        while let Some(changes) = log.next_if(|changes| changes.tick <= tick) {
            for record in &changes.records {
                let mut params = params_of(&record.input);
                params["entity"] = json!(record.entity.0);
                // A point it faces already is not given again: a character may stand on it by
                // now, where the command takes no such point, and the record keeps it anyway.
                let faced = host.session().live().unwrap().input(record.entity);
                if record.input.face.is_some()
                    && faced.is_some_and(|stored| stored.face == record.input.face)
                {
                    params.as_object_mut().unwrap().remove("face");
                }
                host.execute("sim.input", &params).unwrap();
                // Nothing of the record may be lost on the way: a field `params_of` does not
                // pass on is a failure here, not another hash.
                let session = host.session();
                let stored = session.live().unwrap().input(record.entity).unwrap();
                let mut given = record.input.clone();
                if given.face.is_some() {
                    // Where it faces is taken anew from where it stands, every tick.
                    given.yaw_deg = stored.yaw_deg;
                }
                assert_eq!(*stored, given, "the record of tick {tick}");
            }
        }
        host.execute("sim.step", &json!({"ticks": 1})).unwrap();
    }
    let state = host.execute("sim.state", &json!({})).unwrap();
    state["hash"].as_str().unwrap().to_string()
}

/// The parameters of `sim.input` that store `input` whole, for the controls the peers' scripts
/// use ([`alone`] refuses a record with more).
fn params_of(input: &Input) -> Value {
    let mut params = json!({
        "forward": input.forward,
        "right": input.right,
        "run": input.run,
        "jump": input.jump,
        "interact": input.interact,
        "pitch_deg": input.pitch_deg,
        "face": null,
    });
    match input.face {
        Some(Face::Point(point)) => params["face"] = json!(point),
        Some(Face::Entity { .. }) => panic!("no script faces an entity: {input:?}"),
        None => params["yaw_deg"] = json!(input.yaw_deg),
    }
    params
}

/// Whether the round of two reports ended early only because a tick was missed: a peer's own
/// script gave a record the simulation refuses in the round as it went (its character stands
/// elsewhere than the script expects), and it left saying so. Such a round decides nothing. A
/// refusal in a round of which no peer missed a tick is a fault of the script or the engine,
/// and two hashes of one tick or a record beyond the window are one of the session: never this.
pub fn refused_after_a_miss(reports: [&Value; 2]) -> bool {
    let refused = |report: &Value| {
        report["ended"]
            .as_str()
            .is_some_and(|why| why.starts_with("the record for tick ") && why.contains("sim.input"))
    };
    reports.iter().any(|report| refused(report))
        && reports.iter().any(|report| ungiven(report) > 0)
        && reports.iter().all(|report| {
            (report["ended"].is_null() || refused(report))
                && report["net"]["desync"].is_null()
                && report["net"]["beyond_window"].is_null()
        })
}

/// Both peers ended on the hash of a session alone that steps the records they really gave
/// (`log`, one peer's); and when neither missed a tick, on `pin`, the hash of the scripts.
pub fn assert_end_as_one(
    world: &Path,
    log: &[TickInputs],
    ticks: u64,
    pin: &str,
    reports: [&Value; 2],
) {
    let one = alone(world, log, ticks);
    for (seat, report) in reports.into_iter().enumerate() {
        assert_eq!(
            report["hash"],
            json!(one),
            "peer {seat} ended on another hash than one session of the records the peers gave"
        );
    }
    let missed = reports.map(ungiven);
    if missed == [0, 0] {
        assert_eq!(
            one, pin,
            "no peer missed a tick, and yet it is another hash than one session of the scripts"
        );
    } else {
        println!(
            "the peers gave no input for {missed:?} ticks: the round is another than the \
             scripts', and its pin is not asked"
        );
    }
}

/// Holds a running peer up for `time`, as a machine under load does.
#[cfg(unix)]
pub fn hold_up(peer: &Child, time: Duration) {
    let signal = |name: &str| {
        let sent = Command::new("kill")
            .args([name, &peer.id().to_string()])
            .status()
            .unwrap();
        assert!(sent.success(), "{name}");
    };
    signal("-STOP");
    std::thread::sleep(time);
    signal("-CONT");
}
