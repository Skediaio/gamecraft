//! The determinism check across targets (AGENTS.md rule 3, `docs/architecture.md`,
//! *Determinism*).
//!
//! A fixed set of deterministic scenarios, each giving a list of labelled hashes: the example
//! world played for 600 ticks with scripted input, the Lantern, Skirmish and Hollow Bell prototypes,
//! the Courier, Tumble, Stackfall and Skyllop examples played
//! through to the end, `query.aim` solutions, a 4 km noise terrain's height field, a
//! scatter, a road that levels the ground under it, the navigation mesh of a built world and
//! characters walking it and steering towards what moves on it, a burst through walls and off
//! a plate (materials, penetration and ricochet), soldiers with hit zones, plates and a round
//! through one into the next, a launcher's sight and zero (the elevation it is solved to, bit
//! for bit), a world that hears by level (the `heard` events with their levels,
//! `sound.audible` behind a wall), a supersonic round's crack before its blast (at a
//! character and at the host's ear, with the softer steps of a slower pace), and the scene of
//! the physics spike: 200 rigid bodies stepped
//! through the simulation's physics adapter (`gamecraft_sim::physics`), the oracle that the
//! physics library gives the same bits on every target, and rigid bodies through the simulation
//! itself (`bodies-600-ticks`: entities a `body` component makes dynamic, thrown onto a
//! terrain and driven by the body commands, hashed every 60 ticks). `cargo xtask wasm-hash`
//! terrain and driven by the body commands, hashed every 60 ticks), and the expressions of
//! triggers: the facade's transcendental functions on hard arguments, as a platform's maths that
//! slips in is caught (`scenarios::EXPR_PROBES`). `cargo xtask wasm-hash` runs them
//! natively (the binary of this crate) and as
//! WebAssembly in Node (the export [`wasm_hash_report`], built with wasm-bindgen) and compares
//! every hash. The plays are hashed every 60 ticks, so a difference names the first second
//! in which the two targets part.
//!
//! The scatter on a slope (`entity.scatter {align: "slope"}`) turns its copies through the
//! maths crate's own trigonometry and inverse trigonometry: its scenario hashes the three
//! angles of every copy as the document writes them.
//!
//! The vault (`vault-wall`) walks the arc of a move over a wall and onto a block through the
//! commands, hashing every ten ticks.
//!
//! The doors (`door-patrol`) swing a door and a locked gate open and closed through the
//! commands, hashing every ten ticks, the refusals and the events, the door as `door.inspect`
//! reads it at each end; then a patrol ordered through the gate, round through the door while
//! it is locked and through it, opened by the patrol, once it is not.
//!
//! The doors that close (`door-close`): a door with `close_after_s` closes by itself two
//! seconds after it stood open (never on a character in its sweep: it waits, held by it), a
//! patrol with `close_behind` closes a door behind itself, and a key holder is ordered
//! through a locked gate, which it unlocks and opens; every ten ticks, the events and the
//! doors as `door.inspect` reads them.
//!
//! The actions (`actions-pressed`) step a launcher's fire modes and zeroes by presses, hold a
//! breath past its limit, switch a flashlight twice and turn a pack's action on and off
//! (a trigger and an expression read it), hashing after each.
//!
//! The weapons (`weapon-switched`) fire a round of a rifle in a slot, switch to the sidearm
//! by `weapon: "next"` (a trigger on the `weapon` event counts it), fire it, and draw the
//! rifle again by index, hashing after each and the state read at the end.
//!
//! The weapons as items (`weapon-kit`): a rifleman with a rifle and a pistol in weapon slots
//! and magazines in a vest fires a burst, reloads from the vest, switches to the pistol by key,
//! fires it and back, and empties the rifle so its magazine is dropped, hashing after each.
//!
//! The chambered rifle (`weapon-kit-chamber`, 2026-12-04): the same rifleman with `chamber` on
//! its rifle. Five shots with the chamber fed after each, a reload that keeps the chambered
//! round (31 rounds), five more, a switch to the pistol with the trigger held through it
//! (nothing fires until it is pressed again) and the slot being left pressed while the rifle is
//! drawn again, hashing after each.
//!
//! The plate that wears (`plate-worn`) takes four rounds through the commands: stopped and
//! worn at one spot, through it at that spot, stopped beside it and failed by the energy it
//! took in all, and unprotected after, hashing after each shot and the state read at the end.
//!
//! The treatments (`treat-wounds`) dress, splint, heal, tie and untie through the commands.
//!
//! The leaves and the season (`leaves-and-season`): a bush of its species' density, one with a
//! density of its own and an evergreen yew, asked of `query.line_of_sight` and `query.raycast
//! {leaves: true}` in leaf, bare and at half; then the leaves fall on a running world and a
//! guard engages the character it could not see through the bush.
//!
//! Down, revive and die (`revive-downed`): two soldiers with the `incapacitation` block of
//! their `health` on are shot down and alive on a clock; a medic stabilises one with a
//! tourniquet, unstabilises it, heals it and revives it through the commands, while the other
//! dies of its clock: a hash after each, every event and the state of the revived and the dead.
//!
//! Everything here is pure: the prototype worlds and playthroughs are included at compile
//! time, so the WebAssembly module needs no file system.

mod physics_scene;
mod save_resume;
mod scenarios;

pub use scenarios::{Hashes, slope_limit_deg};

use gamecraft_math::StateHasher;
use serde_json::{Value, json};

/// One scenario: a name and the function that plays it.
pub struct Scenario {
    /// The name the comparison reports.
    pub name: &'static str,
    /// Plays the scenario, pushing its labelled hashes in order; `Err` is the sentence that
    /// says why it stopped (the hashes pushed before stay).
    pub run: fn(&mut Hashes) -> Result<(), String>,
}

/// What one scenario gave on this target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    /// The scenario's name.
    pub name: String,
    /// The labelled checkpoints in order: `("tick 60", "0123456789abcdef")`, ...
    pub hashes: Vec<(String, String)>,
    /// Why the scenario stopped, when it did; the hashes up to that point are kept.
    pub error: Option<String>,
}

/// Every scenario, in the order they run.
pub const SCENARIOS: &[Scenario] = &[
    Scenario {
        name: "example-600-ticks",
        run: scenarios::example_play,
    },
    Scenario {
        name: "lantern-playthrough",
        run: scenarios::lantern,
    },
    Scenario {
        name: "skirmish-playthrough",
        run: scenarios::skirmish,
    },
    Scenario {
        name: "hollow-bell-playthrough",
        run: scenarios::hollow_bell,
    },
    Scenario {
        name: "courier-playthrough",
        run: scenarios::courier,
    },
    Scenario {
        name: "tumble-playthrough",
        run: scenarios::tumble,
    },
    Scenario {
        name: "tumble-person",
        run: scenarios::tumble_person,
    },
    Scenario {
        name: "stackfall-playthrough",
        run: scenarios::stackfall,
    },
    Scenario {
        name: "skyllop-playthrough",
        run: scenarios::skyllop,
    },
    Scenario {
        name: "query-aim",
        run: scenarios::aim,
    },
    Scenario {
        name: "terrain-4km",
        run: scenarios::terrain,
    },
    Scenario {
        name: "scatter",
        run: scenarios::scatter,
    },
    Scenario {
        name: "road-flatten",
        run: scenarios::road_flatten,
    },
    Scenario {
        name: "navigation",
        run: scenarios::navigation,
    },
    Scenario {
        name: "walk-the-mesh",
        run: scenarios::walking,
    },
    Scenario {
        name: "steer-the-mesh",
        run: scenarios::steering,
    },
    Scenario {
        name: "steer-offmesh",
        run: scenarios::offmesh,
    },
    Scenario {
        name: "loot-and-load",
        run: scenarios::looting,
    },
    Scenario {
        name: "physics-600-ticks",
        run: scenarios::physics,
    },
    Scenario {
        name: "scatter-slope",
        run: scenarios::scatter_slope,
    },
    Scenario {
        name: "zeroed-shot",
        run: scenarios::zeroed,
    },
    Scenario {
        name: "penetration-burst",
        run: scenarios::penetration,
    },
    Scenario {
        name: "hit-zones",
        run: scenarios::hit_zones,
    },
    Scenario {
        name: "sound-heard",
        run: scenarios::sound,
    },
    Scenario {
        name: "bodies-600-ticks",
        run: scenarios::bodies,
    },
    Scenario {
        name: "joints-hinge-rope-chain",
        run: scenarios::joints,
    },
    Scenario {
        name: "vehicles-straight-turn-stop",
        run: scenarios::vehicles,
    },
    Scenario {
        name: "vehicle-suspension-drop",
        run: scenarios::suspension,
    },
    Scenario {
        name: "vehicle-seats",
        run: scenarios::vehicle_seats,
    },
    Scenario {
        name: "vehicle-slope",
        run: scenarios::vehicle_slope,
    },
    Scenario {
        name: "character-body-lanes",
        run: scenarios::character_bodies,
    },
    Scenario {
        name: "vault-wall",
        run: scenarios::vault,
    },
    Scenario {
        name: "door-patrol",
        run: scenarios::door_patrol,
    },
    Scenario {
        name: "door-close",
        run: scenarios::door_close,
    },
    Scenario {
        name: "hurting-fall",
        run: scenarios::hurting_fall,
    },
    Scenario {
        name: "swim-across",
        run: scenarios::swim_across,
    },
    Scenario {
        name: "expressions",
        run: scenarios::expressions,
    },
    Scenario {
        name: "tick-scripts",
        run: scenarios::tick_scripts,
    },
    Scenario {
        name: "sound-crack",
        run: scenarios::sound_crack,
    },
    Scenario {
        name: "actions-pressed",
        run: scenarios::actions,
    },
    Scenario {
        name: "weapon-switched",
        run: scenarios::weapon_switch,
    },
    Scenario {
        name: "weapon-kit",
        run: scenarios::weapon_kit,
    },
    Scenario {
        name: "weapon-kit-chamber",
        run: scenarios::weapon_kit_chamber,
    },
    Scenario {
        name: "weapon-downed",
        run: scenarios::lowered,
    },
    Scenario {
        name: "plate-worn",
        run: scenarios::plate_worn,
    },
    Scenario {
        name: "ai-skill",
        run: scenarios::ai_skill,
    },
    Scenario {
        name: "treat-wounds",
        run: scenarios::treat_wounds,
    },
    Scenario {
        name: "ai-teams",
        run: scenarios::ai_teams,
    },
    Scenario {
        name: "ai-vegetation",
        run: scenarios::ai_vegetation,
    },
    Scenario {
        name: "leaves-and-season",
        run: scenarios::leaves_and_season,
    },
    Scenario {
        name: "revive-downed",
        run: scenarios::revive_downed,
    },
    Scenario {
        name: "behaviour-graph",
        run: scenarios::behaviour_graph,
    },
    Scenario {
        name: "save-resume",
        run: save_resume::scenario,
    },
];

/// Plays one scenario.
pub fn run_scenario(scenario: &Scenario) -> Outcome {
    let mut hashes = Vec::new();
    let error = (scenario.run)(&mut hashes).err();
    Outcome {
        name: scenario.name.to_owned(),
        hashes,
        error,
    }
}

/// Plays every scenario.
pub fn report() -> Vec<Outcome> {
    SCENARIOS.iter().map(run_scenario).collect()
}

/// Every scenario's outcome as JSON: `{"scenarios": [{"name", "error", "hashes": [[label,
/// hash], ...]}]}`. Hashes are 16 lowercase hex digits (strings: a JSON number cannot hold a
/// `u64` exactly).
pub fn report_json() -> String {
    let scenarios: Vec<Value> = report()
        .iter()
        .map(|o| {
            let hashes: Vec<Value> = o.hashes.iter().map(|(l, h)| json!([l, h])).collect();
            json!({"name": o.name, "error": o.error, "hashes": hashes})
        })
        .collect();
    json!({ "scenarios": scenarios }).to_string()
}

/// The report of [`report_json`], exported to JavaScript for the WebAssembly run in Node.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn wasm_hash_report() -> String {
    report_json()
}

/// A hash as 16 lowercase hex digits.
fn hex(hash: u64) -> String {
    format!("{hash:016x}")
}

/// The hash of a text (its length and UTF-8 bytes).
fn hash_text(text: &str) -> String {
    let mut h = StateHasher::new();
    h.write_str(text);
    hex(h.finish())
}
