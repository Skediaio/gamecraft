//! The determinism check across targets (AGENTS.md rule 3, `docs/architecture.md`,
//! *Determinism*).
//!
//! A fixed set of deterministic scenarios, each giving a list of labelled hashes: the example
//! world played for 600 ticks with scripted input, the Lantern, Skirmish and Hollow Bell prototypes,
//! the Courier, Tumble, Stackfall, Skyllop and Burrow Keeper
//! examples played through to the end, an item dropped on a table, thrown across the room
//! and a crate dropped on a ramp (`item-tumble`: it falls, tumbles and lies still as a rigid
//! body, the same bits on every target), `query.aim` solutions, a 4 km noise terrain's height
//! field, a scatter, a road that levels the ground under it, the navigation mesh of a built
//! world and
//! characters walking it and steering towards what moves on it, a burst through walls and off
//! a plate (materials, penetration and ricochet), soldiers with hit zones, plates and a round
//! through one into the next, a launcher's sight and zero (the elevation it is solved to, bit
//! for bit), a world that hears by level (the `heard` events with their levels,
//! `sound.audible` behind a wall), a supersonic round's crack before its blast (at a
//! character and at the host's ear, with the softer steps of a slower pace), and the scene of
//! the physics spike: 200 rigid bodies stepped
//! through the simulation's physics adapter (`gamecraft_sim::physics`), the oracle that the
//! physics library gives the same bits on every target; the pile of the physics' budget
//! (`physics-pile`: 1,000 rigid bodies through the simulation, hashed every second with the
//! work of that tick in the label); and rigid bodies through the simulation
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
//! A plate's width and a band per side (`plate-width`, 2026-12-09): a plate 24 cm wide over a
//! thorax stops a round 10 cm beside the axis and leaves one 12.5 cm beside it to the zone; a
//! high-cut helmet stops a round at the brow and lets one to the temple through, hashing after
//! each shot and the events at the end.
//!
//! The materials table while the world plays (`material-live`, 2026-12-07): a board, a plate
//! and the ground take a round each, `material.set` changes each of their materials between
//! two shots, and `material.remove` is refused while the board names its material and takes
//! one nothing names; a hash after each shot and each change, the refusal's text, then the
//! events and the table at the end.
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
//! Ischaemia (`limb-ischaemia`, 2026-12-11): a medic ties a tourniquet on a soldier's thigh,
//! whose zone says the limb suffers after 60 s without blood and is lost after 180 s, and
//! takes it off a tick too late; the hash after each, the checkpoints every second, every
//! event and the `sim.state` of the limb's count.
//!
//! Felling and breaking (`felling-and-breaking`, 2026-12-20): an oak cut with `plant.fell`
//! falls about its stump's edge, is released and lies still, read tick by tick while it
//! hangs; a boulder with a `breakable` component is broken with `entity.break` and its pieces
//! fly and lie; the hash every second and after the break, then where the trunk lies and the
//! pieces. So a fall about a hinge, its release, the settling of a cylinder and a breaking's
//! layout from its seed are the same bits on every target.
//!
//! Reperfusion (`limb-reperfusion`, 2026-12-11): the same thigh says a release costs the body
//! nothing for 30 s and half its health from 60 s on; the medic takes the tourniquet off at
//! 45 s (a quarter of the health), off again after ten seconds (nothing: the load started
//! over) and off after a minute and a half (half); the hash after each, the checkpoints
//! every second, every event and the `sim.state` of what a release would cost.
//!
//! Recoil and the sway of the sight line (`recoil-and-sway`, 2026-12-06): a rifleman whose
//! rifle kicks 2 mrad a shot, back over 0.25 s, fires fifteen rounds, a shot every six ticks,
//! with the sight line every standing character has; the state hash and what `sim.state` reads
//! of the kick and the wander every fifteen ticks, the kick checked against the closed form of
//! the stacking, nothing a quarter of a second after the last shot; then the breath held on the
//! sights for half a second and let go.
//!
//! The hulls (`convex-hulls`, 2026-12-07): two models with the `convex` collider whose hulls
//! the host hands over, a wedge and a ramp; two characters stop a radius from a face of the
//! wedge, one square at its slanted face; a ball rolls off the ramp's sloped face; and three
//! rays cross the wedge's empty corner and meet its slanted face and the ramp's roof. The hash every second for ten seconds, then
//! the stops, the ball and the rays. So the hull a platform builds from a mesh is the same
//! hull on every target: its own quickhull decides where a character stops.
//!
//! The prism with a body (`prism-body`, 2026-12-08): on a slope of 12 degrees a prism on the
//! terrain meets a character and a ray down to the ground under its base, a rigid prism pushed
//! high up tips over and lies on a side face, and the ground is made steeper under them while
//! the world plays. The hash every second, then where each ended and the ray. So a
//! convex hull a platform builds from an extrusion, and the walls a platform takes down to the
//! ground, are the same on every target.
//! The handbrake turn (`handbrake-turn`, 2026-12-09): two cars with tyres, a handbrake on the
//! rear and a `steering` block drive at full throttle for four and a half seconds and turn
//! left for a second and a half, one with the handbrake: its locked rear slides and it swings
//! further round. Both let go of their steering for three seconds and the tyres' self-aligning
//! moment brings the plain car's back towards straight, then both brake to a standstill. The hash every second and
//! after each command, then the headings, the steerings, the speeds and the problems. So the
//! steering's own step and the slide of a locked contact are the same on every target.
//! The tracked machine (`tracked-turn`, 2026-12-22): thirty tonnes on two bands of five road
//! wheels each pivots from rest, the bands counter-driven, brakes, drives straight, turns
//! at half a steer and brakes. The hash every second and after each command, then the
//! heading after the pivot, the speed and both sprockets after the straight run, the heading
//! turned at half a steer, the speed at the end and the problems. So the bands' shear, wound
//! and renewed per station, and the engine's split between the two bands are the same on
//! every target.
//!
//! The surface that dries (`surface-dries`, 2026-12-09): a car on asphalt in a world whose
//! ground wets in five seconds and dries in ten. The rain comes on, and the car is stopped
//! by locked brakes four times: while the ground wets, once it is soaked, when it is half
//! dry after the rain, and when it is dry. The hash every second and after each command,
//! then the wetness, the grip of a tyre at the start of each stop, how far each one slid
//! and the problems. So the ground's wetting and drying are the same on every target, and a
//! tyre reads the wetness and not the rain.
//!
//! The triangles (`trimesh-walls`, 2026-12-08): two models with the `trimesh` collider whose
//! triangles the host hands over, an L-shaped wall and an arch; a character rests in the L's
//! inner corner, where the box around it had no room, and one walks through the arch's
//! opening; a ball is driven at the wall of a second L and held by it; two rounds, one
//! through the opening and one at the pier; and four rays. The hash every second for ten seconds, then
//! the stops, the ball, the rounds and the rays. So the way the physics and the simulation's
//! own maths meet a mesh is the same on every target.
//!
//! The convex parts (`decomposed-crate`, 2026-12-09): a crate open on top with the
//! `decomposed` collider, whose triangles the host hands over and whose parts the simulation
//! makes itself; one such crate is a body, and a ball dropped over it comes to rest on its
//! floor, inside, where the hull of its mesh had a lid; a second is fixed and turned, and a
//! character stops a radius from its wall, a ray through its open top meets its floor and one
//! from the side its wall. The hash every second for ten seconds, then the parts each crate
//! says it has, the ball, the stop and the rays. So the parts a platform splits a mesh into
//! are the same on every target, and its physics meets them the same.

//!
//! The ring mount (`ring-mount`, 2026-12-07): a car with a gunner's seat that has a mount; the
//! gunner looks 90 degrees to the left and the ring turns at its rate and stops there in three
//! seconds; an order beyond the sector and one above the cradle's limit are refused by name; an
//! order at a character 100 m ahead brings the ring back; and a burst fired as `query.aim` says
//! hits the character. The hash at every second and after each order.
//!
//! The zones under a mount (`ring-zones`, 2026-12-26): the same car with a shield under its
//! ring's node and two guns ahead of it and behind it; the front gun's round stops in the
//! shield at rest, the gunner turns the ring half way round by an order, the rear gun's round is
//! stopped where the shield stands now and the front gun's goes through its bare back; the
//! engine of the hull is met where it was. The hash after every shot and order, every second,
//! and the kept document's text.
//!
//! The hydraulics (`hydraulics`, 2026-12-20; the ramp and the stick, 2026-12-21): an
//! excavator's slewing ring, boom, stick and bucket, a dumper's bed, a loader's arms and
//! shovel and a dozer's blade, each a joint with an actuator (ramping its speed) driven by
//! `sim.input` through the commands; the excavator swings its arm round 30 degrees with a
//! crate on the bucket, then lifts the crate in two stages, boom and bucket together and
//! then stick and bucket, keeping the bucket level, the
//! dumper's crate stays on the bed at 20 degrees and slides off at 40 (`tan phi = mu`), and a
//! crane with 200 N·m under 981 stalls. The hash at every second, after each order and at
//! each end; the scenario checks the positions, the stalls, the assemblies (`body.assembly`)
//! and where the crate landed.
//!
//! Held back by what the mesh does not know (`held-back`, 2026-12-06): a crate dropped on a
//! scout's way after the mesh was built holds it, it says so by that crate and is got round
//! it; a guard in the only gate holds a second one and its order fails. Hashes every second,
//! the two orders, the state at the arrival and at the failure.
//!
//! A guard behind a low wall (`ai-low-wall`, 2026-12-11): the place behind the wall as
//! `query.cover` offers it on the document, then the cover cycle itself, hashed every half
//! second with the guard's stance at each, the checkpoints down and hidden, up at its peek
//! and on its way, and the work of the cover queries of the run.
//!
//! A bound along the relief (`ai-relief-bound`, 2026-12-11): a team of four bounds over three
//! crests from fold to fold, under the eyes of an enemy on a plateau, hashed every half second
//! for 150 s, with the folds every soldier was down behind, when it reached the last one, and
//! that none was seen at its cover.
//!
//! A report in words (`ai-report`, 2026-12-11): a guard's `report` of one enemy and then of
//! two, its words in English and in Flemish, the radio's notices and a trigger's count, hashed
//! tick by tick to the reports and then every second.
//!
//! Bodies that fall (`docs/design/death.md`): `corpse-falls` (2026-12-25), one over a ledge,
//! one on a slope, one before a door that opens onto it and one in the open, every ten ticks
//! with what `collapse.inspect` says of each; and `corpse-pile` beside `dead-pile`
//! (2026-12-26), sixty-five deaths in one tick, with the block and without, hashed every half
//! second with how many bodies fall, settle and rest: the choice and the settling at their
//! caps, and what a fallen body costs a tick on each side under `cargo xtask wasm-hash --time`.
//!
//! What arrives (`arrivals`, 2026-12-31; `docs/design/scenarios.md`, *What arrives*): a crate
//! placed while the world plays is filled by a trigger on its `spawned` event in the next tick,
//! and a script answers its own markers until the chain of rules ends; the hash before and after
//! that tick and at the end, and every `spawned` event.
//!
//! Everything here is pure: the prototype worlds and playthroughs are included at compile
//! time, so the WebAssembly module needs no file system.

mod arrivals_scene;
mod physics_scene;
mod rollback_scene;
mod save_resume;
mod save_site;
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
        name: "kindle-isle-round",
        run: scenarios::kindle_isle,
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
        name: "burrow-keeper-playthrough",
        run: scenarios::burrow_keeper,
    },
    Scenario {
        name: "burrow-keeper-lost",
        run: scenarios::burrow_keeper_lost,
    },
    Scenario {
        name: "mirror-garden-playthrough",
        run: scenarios::mirror_garden,
    },
    Scenario {
        name: "mirror-garden-24-levels",
        run: scenarios::mirror_garden_long,
    },
    Scenario {
        name: "mirror-garden-undo",
        run: scenarios::mirror_garden_undo,
    },
    Scenario {
        name: "lamplighter-playthrough",
        run: scenarios::lamplighter,
    },
    Scenario {
        name: "lamplighter-crash",
        run: scenarios::lamplighter_crash,
    },
    Scenario {
        name: "ridgeback-run-playthrough",
        run: scenarios::ridgeback,
    },
    Scenario {
        name: "ridgeback-run-roofed",
        run: scenarios::ridgeback_roofed,
    },
    Scenario {
        name: "spoilbank-haul",
        run: scenarios::spoilbank_haul,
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
        name: "road-junctions",
        run: scenarios::road_junctions,
    },
    Scenario {
        name: "soil-dig-dump",
        run: scenarios::soil_dig_dump,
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
        name: "held-back",
        run: scenarios::held_back,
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
        name: "drag-body",
        run: scenarios::drag_body,
    },
    Scenario {
        name: "item-tumble",
        run: scenarios::item_tumble,
    },
    Scenario {
        name: "physics-600-ticks",
        run: scenarios::physics,
    },
    Scenario {
        name: "physics-pile",
        run: scenarios::physics_pile,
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
        name: "rollback-seesaw",
        run: rollback_scene::rollback_seesaw,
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
        name: "ring-mount",
        run: scenarios::ring_mount,
    },
    Scenario {
        name: "ring-zones",
        run: scenarios::ring_zones,
    },
    Scenario {
        name: "hydraulics",
        run: scenarios::hydraulics,
    },
    Scenario {
        name: "tool-dig",
        run: scenarios::tool_dig,
    },
    Scenario {
        name: "vehicle-drivetrain",
        run: scenarios::vehicle_drivetrain,
    },
    Scenario {
        name: "vehicle-soft-ground",
        run: scenarios::vehicle_soft_ground,
    },
    Scenario {
        name: "vehicle-loose-soil",
        run: scenarios::vehicle_loose_soil,
    },
    Scenario {
        name: "vehicle-compaction",
        run: scenarios::vehicle_compaction,
    },
    Scenario {
        name: "vehicle-damage",
        run: scenarios::vehicle_damage,
    },
    Scenario {
        name: "vehicle-wear",
        run: scenarios::vehicle_wear,
    },
    Scenario {
        name: "handbrake-turn",
        run: scenarios::handbrake_turn,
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
        name: "recoil-and-sway",
        run: scenarios::recoil_and_sway,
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
        name: "corpse-falls",
        run: scenarios::corpse_falls,
    },
    Scenario {
        name: "corpse-pile",
        run: scenarios::corpse_pile,
    },
    Scenario {
        name: "dead-pile",
        run: scenarios::dead_pile,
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
        name: "material-live",
        run: scenarios::material_live,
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
        name: "ai-bound-depth",
        run: scenarios::ai_bound_depth,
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
        name: "prism-footprint",
        run: scenarios::prism_footprint,
    },
    Scenario {
        name: "prism-body",
        run: scenarios::prism_body,
    },
    Scenario {
        name: "convex-hulls",
        run: scenarios::convex_hulls,
    },
    Scenario {
        name: "trimesh-walls",
        run: scenarios::trimesh_walls,
    },
    Scenario {
        name: "decomposed-crate",
        run: scenarios::decomposed_crate,
    },
    Scenario {
        name: "save-resume",
        run: save_resume::scenario,
    },
    Scenario {
        name: "barrel-velocity",
        run: scenarios::barrel_velocity,
    },
    Scenario {
        name: "attachment-body",
        run: scenarios::attachment_body,
    },
    Scenario {
        name: "water-flow",
        run: scenarios::water_flow,
    },
    Scenario {
        name: "ai-hedge-trunk",
        run: scenarios::ai_hedge_trunk,
    },
    Scenario {
        name: "river-carry",
        run: scenarios::river_carry,
    },
    Scenario {
        name: "river-narrows",
        run: scenarios::river_narrows,
    },
    Scenario {
        name: "river-bed",
        run: scenarios::river_bed,
    },
    Scenario {
        name: "fall-into-water",
        run: scenarios::fall_into_water,
    },
    Scenario {
        name: "drowned-float",
        run: scenarios::drowned_float,
    },
    Scenario {
        name: "sight-water",
        run: scenarios::sight_water,
    },
    Scenario {
        name: "plate-width",
        run: scenarios::plate_width,
    },
    Scenario {
        name: "centre-of-mass",
        run: scenarios::centre_of_mass,
    },
    Scenario {
        name: "surface-dries",
        run: scenarios::surface_dries,
    },
    Scenario {
        name: "run-water",
        run: scenarios::run_water,
    },
    Scenario {
        name: "wet-dig",
        run: scenarios::wet_dig,
    },
    Scenario {
        name: "ai-low-wall",
        run: scenarios::ai_low_wall,
    },
    Scenario {
        name: "ai-relief-bound",
        run: scenarios::ai_relief_bound,
    },
    Scenario {
        name: "ai-report",
        run: scenarios::ai_report,
    },
    Scenario {
        name: "limb-ischaemia",
        run: scenarios::limb_ischaemia,
    },
    Scenario {
        name: "limb-reperfusion",
        run: scenarios::limb_reperfusion,
    },
    Scenario {
        name: "felling-and-breaking",
        run: scenarios::felling_and_breaking,
    },
    Scenario {
        name: "dump-body",
        run: scenarios::dump_body,
    },
    Scenario {
        name: "dig-coarse",
        run: scenarios::dig_coarse,
    },
    Scenario {
        name: "save-site",
        run: save_site::scenario,
    },
    Scenario {
        name: "tracked-turn",
        run: scenarios::tracked_turn,
    },
    Scenario {
        name: "arrivals",
        run: arrivals_scene::scenario,
    },
    Scenario {
        name: "burst-between",
        run: rollback_scene::burst_between,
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

/// Plays the scenario called `name` ([`run_scenario`]); `Err` when there is none, naming the
/// nearest one there is. For a run of one scenario: its hashes to pin, or its time
/// (`cargo xtask wasm-hash --time`).
pub fn run_named(name: &str) -> Result<Outcome, String> {
    let scenario = SCENARIOS
        .iter()
        .find(|scenario| scenario.name == name)
        .ok_or_else(|| format!("no scenario is called `{name}`; {}", nearest(name)))?;
    Ok(run_scenario(scenario))
}

/// The names of every scenario, in the order they run.
pub fn scenario_names() -> Vec<&'static str> {
    SCENARIOS.iter().map(|s| s.name).collect()
}

/// The scenario names nearest to `name`, as a sentence (`did you mean physics-600-ticks, ...`).
fn nearest(name: &str) -> String {
    let mut near: Vec<(usize, &str)> = SCENARIOS
        .iter()
        .map(|s| (edit_distance(name, s.name), s.name))
        .collect();
    near.sort();
    let names: Vec<&str> = near.iter().take(3).map(|(_, name)| *name).collect();
    if names.is_empty() {
        "there is none".to_owned()
    } else {
        format!("did you mean {}?", names.join(", "))
    }
}

/// The Levenshtein distance between `a` and `b`, over their characters.
fn edit_distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut next = vec![i + 1];
        for (j, cb) in b.iter().enumerate() {
            let substitute = row.get(j).copied().unwrap_or(0) + usize::from(ca != cb);
            let insert = next.get(j).copied().unwrap_or(0) + 1;
            let delete = row.get(j + 1).copied().unwrap_or(0) + 1;
            next.push(substitute.min(insert).min(delete));
        }
        row = next;
    }
    row.get(b.len()).copied().unwrap_or(0)
}

/// Plays every scenario.
pub fn report() -> Vec<Outcome> {
    SCENARIOS.iter().map(run_scenario).collect()
}

/// One scenario's outcome as JSON: `{"name", "error", "hashes": [[label, hash], ...]}`.
pub fn outcome_json(outcome: &Outcome) -> Value {
    let hashes: Vec<Value> = outcome.hashes.iter().map(|(l, h)| json!([l, h])).collect();
    json!({"name": outcome.name, "error": outcome.error, "hashes": hashes})
}

/// Every scenario's outcome as JSON: `{"scenarios": [{"name", "error", "hashes": [[label,
/// hash], ...]}]}`. Hashes are 16 lowercase hex digits (strings: a JSON number cannot hold a
/// `u64` exactly).
pub fn report_json() -> String {
    let scenarios: Vec<Value> = report().iter().map(outcome_json).collect();
    json!({ "scenarios": scenarios }).to_string()
}

/// The report of [`report_json`], exported to JavaScript for the WebAssembly run in Node.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn wasm_hash_report() -> String {
    report_json()
}

/// The names of every scenario ([`scenario_names`]), exported for Node: the timing run of
/// `cargo xtask wasm-hash --time` plays them one by one.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn wasm_scenario_names() -> Vec<String> {
    scenario_names().into_iter().map(str::to_owned).collect()
}

/// One scenario's outcome as [`outcome_json`] gives it, exported for Node: a run (and a
/// timing) of one scenario without running the others.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn wasm_hash_scenario(name: String) -> String {
    match run_named(&name) {
        Ok(outcome) => outcome_json(&outcome).to_string(),
        Err(why) => json!({ "name": name, "error": why, "hashes": [] }).to_string(),
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scenario_runs_by_its_name_as_it_runs_in_the_report() {
        let names = scenario_names();
        assert_eq!(names.len(), SCENARIOS.len());
        assert!(names.contains(&"physics-pile"));
        // A cheap scenario, twice: by its name as from the list.
        let named = run_named("expressions").unwrap();
        let listed = SCENARIOS.iter().find(|s| s.name == "expressions").unwrap();
        assert_eq!(named, run_scenario(listed));
        let json = outcome_json(&named);
        assert_eq!(json["name"], "expressions");
        assert_eq!(json["error"], Value::Null);
        assert!(json["hashes"].is_array());
    }

    #[test]
    fn a_name_that_is_no_scenario_names_the_nearest_ones() {
        let said = run_named("physics-pile-600-ticks").unwrap_err();
        assert!(
            said.starts_with("no scenario is called `physics-pile-600-ticks`; did you mean "),
            "{said}"
        );
        assert!(said.contains("physics-pile"), "{said}");
        assert!(said.contains("physics-600-ticks"), "{said}");
        assert_eq!(edit_distance("", ""), 0);
        assert_eq!(edit_distance("abc", "abc"), 0);
        assert_eq!(edit_distance("kitten", "sitting"), 3);
        assert_eq!(edit_distance("", "abc"), 3);
        assert_eq!(edit_distance("abc", ""), 3);
    }
}
