//! What can be put in a world: `species.list` (the plant library) and `component.list` (the
//! component types with their fields, defaults and an example).

use crate::error::{CommandError, bad, failed};
use crate::example::EXAMPLE_SPECIES;
use crate::params::Params;
use crate::plants::species_list;
use crate::session::{Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, param, spec};
use gamecraft_world::{Character, Component};
use serde_json::{Value, json};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[
    Registration {
        spec: species_spec,
        handler: Handler::Query(species),
    },
    Registration {
        spec: components_spec,
        handler: Handler::Query(components),
    },
];

/// The categories of the plant library, as `species.list` names them.
const CATEGORIES: [&str; 10] = [
    "tree",
    "conifer",
    "palm",
    "shrub",
    "hedge",
    "perennial",
    "fern",
    "grass",
    "ground_cover",
    "climber",
];

/// Most species one `species.list` lists.
const MAX_SPECIES_LIMIT: u64 = 1000;
/// Species `species.list` lists when `limit` is left out.
const DEFAULT_SPECIES_LIMIT: u64 = 100;

fn species_spec() -> CommandSpec {
    spec(
        "species.list",
        "List Species",
        "Lists the species of the plant library, the ids a `plant` component names, in the \
         library's order; `total` counts all matches, also those beyond `limit`. `crown_base_m` \
         is where the leaves begin above the base of a mature plant (the top of its trunk; 0 \
         for a bush or grass) and `leaf_density_per_m` how thick they are against a line of \
         sight: the visibility left after `d` metres in the leaves is exp(-leaf_density_per_m \
         * d), what a character's sight is scaled by (design/ballistics.md, Perception), unless \
         a plant says a density of its own (the plant component's leaf_density_per_m). \
         `deciduous` says the species drops its leaves in winter (`evergreen` that it keeps \
         them; a grass is neither: it keeps its blades, and is not thinned): the world's leaf \
         fraction (environment.set) then thins what its crown hides.",
        vec![
            param(
                "filter",
                T::String,
                "Part of the id, the common name or the botanical name, in any case (`oak`).",
            ),
            param("category", T::String, "Only species of this category.").allowed(&CATEGORIES),
            param("limit", T::Integer, "Most species listed, 1 to 1000.").default(json!(100)),
        ],
        "{total, species: [{id, common_name, botanical_name, category, mature_height_m, \
         mature_width_m, evergreen, deciduous, crown_base_m, leaf_density_per_m}]}",
        json!({"filter": "oak", "category": "tree"}),
    )
    .query()
}

fn species(_session: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let filter = p.str("filter")?.map(str::to_lowercase);
    let category = p.str("category")?;
    let limit = p.u64("limit")?.unwrap_or(DEFAULT_SPECIES_LIMIT);
    if !(1..=MAX_SPECIES_LIMIT).contains(&limit) {
        return Err(bad(format!(
            "`limit` is {limit}; it must be from 1 to {MAX_SPECIES_LIMIT}"
        )));
    }
    let matches: Vec<_> = species_list()
        .into_iter()
        .filter(|s| category.is_none_or(|c| s.category == c))
        .filter(|s| {
            filter.as_ref().is_none_or(|f| {
                [&s.id, &s.common_name, &s.botanical_name]
                    .iter()
                    .any(|text| text.to_lowercase().contains(f.as_str()))
            })
        })
        .collect();
    let total = matches.len();
    let take = usize::try_from(limit).unwrap_or(usize::MAX);
    let list: Vec<Value> = matches
        .into_iter()
        .take(take)
        .map(|s| {
            json!({
                "id": s.id,
                "common_name": s.common_name,
                "botanical_name": s.botanical_name,
                "category": s.category,
                "mature_height_m": s.mature_height_m,
                "mature_width_m": s.mature_width_m,
                "evergreen": s.evergreen,
                "deciduous": s.deciduous,
                "crown_base_m": s.crown_base_m,
                "leaf_density_per_m": s.leaf_density_per_m,
            })
        })
        .collect();
    Ok(json!({"total": total, "species": list}))
}

/// One field of a component: name, type as in the spec notation, unit, doc. Its default is
/// read from the component with every field left out.
struct Field {
    name: &'static str,
    ty: &'static str,
    unit: Option<&'static str>,
    doc: &'static str,
}

const fn field(
    name: &'static str,
    ty: &'static str,
    unit: Option<&'static str>,
    doc: &'static str,
) -> Field {
    Field {
        name,
        ty,
        unit,
        doc,
    }
}

/// A component type as `component.list` describes it.
struct Kind {
    kind: &'static str,
    summary: &'static str,
    fields: &'static [Field],
    /// The component with only its required fields given: the others take their defaults.
    minimal: fn() -> Value,
    example: fn() -> Value,
}

const SHAPE_FIELDS: &[Field] = &[
    field(
        "kind",
        "\"box\"|\"sphere\"|\"cylinder\"|\"prism\"",
        None,
        "Required. A box (turned with the entity), a sphere, an upright cylinder, or a prism: an \
         outline extruded over height_m. A prism stands upright, unless it has a `body`: a \
         convex outline without holes is then a rigid body, the hull of its extrusion, and \
         tumbles as it is pushed.",
    ),
    field(
        "size",
        "[x, y, z]",
        Some("m"),
        "Extent before the entity's scale, 0.001 to 10000 each. A sphere needs all three equal \
         (its diameter); a cylinder needs x == z (its diameter), y is its height; a prism reads \
         none of it (its width is its outline's).",
    ),
    field(
        "height_m",
        "number",
        Some("m"),
        "A prism's height, 0.001 to 10000, before the entity's y scale: it stands on the \
         entity's position. Only a prism has it.",
    ),
    field(
        "base",
        "\"flat\"|\"terrain\"",
        None,
        "Where the bottom of a prism is; only a prism has it. flat (the default, left out): on \
         the entity's base. terrain: the bottom follows the ground under each corner of the \
         outline and of its holes, and the roof stays at height_m, so a building on a hillside \
         neither floats over its low corner nor sinks at its high one. The world must then have \
         a terrain, and the prism stands still (no `body`: a rigid prism has a flat bottom).",
    ),
    field(
        "outline",
        "[[x, z], ...]",
        Some("m"),
        "A prism's outline: 3 to 256 points in the entity's own frame, a simple closed ring of \
         at least 0.01 m2 whose consecutive points are at least 0.01 m apart, running \
         counter-clockwise as the algebra counts it in (x, z) (one given the other way round is \
         stored reversed).",
    ),
    field(
        "holes",
        "[[[x, z], ...], ...]",
        Some("m"),
        "A prism's holes (its courtyards), each an outline inside it, clockwise, not touching it \
         or another hole; at most 16, and 512 points in the outline and the holes together.",
    ),
    field(
        "color",
        "[r, g, b]",
        None,
        "Linear RGB, each channel 0 to 1.",
    ),
    field(
        "solid",
        "boolean",
        None,
        "Whether characters collide with it. Rays hit it either way.",
    ),
    field(
        "visible",
        "boolean",
        None,
        "Whether it is drawn. false: a collision helper inside a model, drawn nowhere (not in \
         the far levels of a cell either) that still collides and counts for rays.",
    ),
];

const PLANT_FIELDS: &[Field] = &[
    field(
        "species",
        "string",
        None,
        "Required. A species id of the plant library (see species.list).",
    ),
    field(
        "seed",
        "integer",
        None,
        "Seed of this individual's shape: another seed grows another plant of the species.",
    ),
    field(
        "growth",
        "number",
        None,
        "Growth stage above 0 and at most 1; 1 is mature.",
    ),
    field(
        "leaf_density_per_m",
        "number",
        Some("1/m"),
        "How thick the leaves of this one plant are against a line of sight, 0 to 100, in \
         place of its species' density (species.list; a hedge clipped thin, a see-through \
         bush): the visibility left after d metres in its crown is exp(-leaf_density_per_m * \
         d); 0 hides nothing. Default null (written only when set): the species' own.",
    ),
    field(
        "felled",
        "{direction_deg, trunk, hinged?}|null",
        None,
        "The felling of the plant, once its trunk was cut (design/physics.md, Felling and \
         breaking): `direction_deg`, the way the trunk was felled to fall (its top's); `trunk`, \
         the id of the entity the trunk became, or null once the trunk is gone; `hinged`, \
         whether the trunk still hangs on the stump (the simulation sets it false once the \
         trunk lies; written only when false). plant.fell writes it. Default null (written only \
         when set): the plant stands whole.",
    ),
];

const CHARACTER_FIELDS: &[Field] = &[
    field("height_m", "number", Some("m"), "Standing height, above 0."),
    field(
        "radius_m",
        "number",
        Some("m"),
        "Capsule radius, above 0 and at most half the height.",
    ),
    field(
        "eye_height_m",
        "number",
        Some("m"),
        "Eye height above the feet, above 0 and at most the height.",
    ),
    field(
        "walk_speed_mps",
        "number",
        Some("mps"),
        "Walking speed, above 0.",
    ),
    field(
        "run_speed_mps",
        "number",
        Some("mps"),
        "Running speed, above 0.",
    ),
    field(
        "jump_speed_mps",
        "number",
        Some("mps"),
        "Upward speed at the start of a jump, above 0.",
    ),
    field(
        "max_slope_deg",
        "number",
        Some("deg"),
        "Steepest walkable slope, 1 to 89.",
    ),
    field(
        "max_drop_m",
        "number",
        Some("m"),
        "The deepest jump down the character takes off a ledge on its way over the navigation \
         mesh, 0.01 to 10. Left out: 2.",
    ),
    field(
        "can",
        "[kind]",
        None,
        "The kinds of off-mesh link the character crosses on its way over the mesh, any of \
         \"drop\", \"ladder\", \"vault\", each once. Left out or []: it only walks (and a jump \
         down of at most max_drop_m).",
    ),
    field(
        "swim",
        "{enabled?, speed_mps?, float_depth_m?, breath_s?}|null",
        None,
        "That the character swims (design/water.md, Swimming): with `enabled` (left out: false) \
        it floats in water deeper than it wades, at the surface, and crosses it at `speed_mps` \
         (0.1 to 10; left out: 1), its body hanging `float_depth_m` under the surface (0.1 to \
         5, under eye_height_m, so the eye stays over it; left out: 1.5, the deepest water it \
         wades). It does not lie down, sprint or fire while it swims, and a fall into deep \
         water lands on the surface. The crouch input takes it under and the jump brings it up \
         (design/water.md, Diving and breath), and under water it spends its breath, `breath_s` \
         in all (0.1 to 3600; left out: 30): out of breath it loses health until it goes down \
         by drowning. Left out: it does not swim, and deep water is refused. Reported as \
         `swimming` by sim.state and sim.step while the block is there, and as `diving` while \
         it keeps a breath.",
    ),
    field(
        "jump",
        "{coyote_ticks?, rise_gravity_mps2?, fall_gravity_mps2?}|null",
        None,
        "How its jump feels, for a platformer (design/falls.md, A platformer's jump): with \
         `coyote_ticks` (0 to 60; left out: 0) a press of `jump` within that many ticks after \
         its feet left the ground by walking off an edge still jumps, once; while it rises with \
         the button let go it slows by `rise_gravity_mps2` (0.1 to 200; left out: the world's \
         gravity, so a tap and a held button jump alike), and while it falls it speeds up by \
         `fall_gravity_mps2` (the same range; left out: the world's). Left out altogether: it \
         jumps only while grounded, under the world's gravity, as every character did before \
         the block existed.",
    ),
    field(
        "throw",
        "{max_mass_kg?, min_speed_mps?, max_speed_mps?, charge_s?, up_bias_deg?, drop_on_jump?, \
         drop_on_bump_mps?}|null",
        None,
        "That it takes a light rigid body in its hands and throws it (design/physics.md, Pick \
         up and throw): a press of `interact` takes the nearest dynamic body it reaches and \
         faces, at most `max_mass_kg` (0.1 to 100; left out: 20), and with a body in its hands \
         the primary action (`fire`) charges a throw and letting it go throws the body along \
         the look, raised by `up_bias_deg` (0 to 89; left out: 10), at `min_speed_mps` for a \
         tap to `max_speed_mps` after `charge_s` of holding (0.1 to 60 m/s; left out: 5 to 18 \
         over 1 s; at most 10 s). While it holds a body its launcher fires nothing. With \
         `drop_on_jump` (left out: false) a jump lets it go, and with `drop_on_bump_mps` (0.5 to \
         30 m/s; left out: never) so does another character charging it at that speed. Left out: \
         it takes nothing, as every character did before the block existed. Reported as `held` \
         by sim.state while it holds one.",
    ),
    field(
        "reach_m",
        "number|null",
        Some("m"),
        "How far the character reaches for inventory moves, pick ups and drops, from its eye to \
         the nearest point of the target, 0.1 to 10. Left out: 2.",
    ),
    field(
        "load",
        "{exclude_tags?, curve}|null",
        None,
        "What the carried mass does to the character: `exclude_tags` (items with such a tag do \
         not count their own mass, e.g. clothing) and `curve`, 1 to 32 points \
         `{kg, speed?, sway?, fatigue?}` rising in `kg`, linear between points and clamped at \
         the ends. `speed` (0 to 1) multiplies walk and run speed, `sway` (0 to 10) the sway, \
         `fatigue` (0 to 10) how fast a held breath wears; each defaults to 1. Left out: no \
         effect. Reported as `load` by entity.get and sim.step.",
    ),
    field(
        "transfers",
        "[{kind, item, count?, to?, at?, speed_mps?, toward?, done_tick}, ...]",
        None,
        "The character's moves, pick ups and drops under way, at most 8, in order; instance \
         data that inventory.move, inventory.pickup and inventory.drop with `who` write and a \
         running simulation lands at `done_tick`. A throw has `speed_mps` (how fast it leaves \
         the hand, 0.1 to 60 m/s) and may have `toward` (a world point `[x, y, z]` it goes by; \
         left out, the character's look). Left out: none.",
    ),
    field(
        "sway",
        "{stand_mrad?, crouch_mrad?, prone_mrad?, after_run?, fade_s?, moving?}|null",
        None,
        "How far its sight line wanders while it holds a launcher (design/ballistics.md, The \
         sway of the sight line): `stand_mrad`, `crouch_mrad` and `prone_mrad` the amplitude by \
         stance, milliradians, 0 to 500 (left out: 2, 1.2 and 0.5); `after_run` a factor right \
         after a long run, 1 to 10 (left out: 2.5); `fade_s` the seconds that share takes to \
         build up and to wear off, above 0 to 600 (left out: 10); `moving` a factor at the \
         walking speed, 1 to 10 (left out: 1, a walk sways as standing does), below it in the \
         share of the walking speed moved at on the ground, eased over 0.2 s. Left out: the \
         engine's numbers.",
    ),
    field(
        "vault",
        "{max_height_m?, reach_m?, room_beyond_m?}|null",
        None,
        "What it vaults or climbs onto (design/vault.md): the highest top `max_height_m` above \
         its feet, metres, 0.1 to 3 (left out: 1.3); the obstacle found within `reach_m` ahead \
         of it, 0.1 to 5 (left out: 0.8); gone over when there is standing room within \
         `room_beyond_m` beyond it, 0.1 to 20 (left out: 1.5), else climbed onto. With the \
         block a press of `jump` in front of such an obstacle vaults too. Left out: the \
         engine's numbers, on a press of `vault` alone.",
    ),
    field(
        "collapse",
        "{style?, mass_kg?, push?}|null",
        None,
        "That its body falls when it goes down, dead or alive (design/death.md): the way the hit \
         had it, stopped by walls, railings and doors, to lie on the ground or the slope under \
         it, where rounds and hands then meet it. `style` is `clip`, the fall of its model's \
         clips or the engine's own; `mass_kg` what it weighs, 10 to 300 (left out: 80); `push` \
         multiplies the momentum of the round that downed it, 0 to 50 (left out: 1, what a \
         round really gives: almost nothing). `{}` is all of the defaults. Left out: it lies on \
         its left side at once, whatever is there. collapse.inspect says how a fall is chosen.",
    ),
    field(
        "lies",
        "{fall?, on, at, rotation, size}",
        None,
        "Where a kept world has the body of a character that is down lie: sim.stop with `keep: \
         true` writes it and sim.start lays the body there again, at rest. `fall` is the clip \
         whose last pose it lies in, or the engine's own fall by name (`fall_back`, \
         `fall_front`, `fall_left`, `fall_right`, `slump`; a file that keeps no name has the \
         engine's own), `on` what it lies on \
         (`prone`, `supine` or `side`), `at` the middle of the box around it, `rotation` that \
         box as a quaternion [x, y, z, w] (its y from sole to crown, its -z out of the chest) \
         and `size` across the body, sole to crown and back to chest. Nothing without \
         `collapse`, or for one that is up. While the world plays it is the simulation's (the \
         `fallen` of entity.get), not the document's.",
    ),
    field(
        "visible",
        "boolean",
        None,
        "Whether it is drawn: its model, else its capsule. false draws nothing, and it still \
         walks, collides, sits in a vehicle and is followed by the camera (the unseen driver of \
         a car). Written only when false. Default true.",
    ),
    field(
        "seated",
        "{vehicle, seat}",
        None,
        "Where a kept world has the character sit (since 2026-12-20): the vehicle and the seat \
         by its id. sim.stop with `keep: true` writes it for every character the run left in a \
         seat, and sim.start seats the character there again, posed and seen from the seat as \
         before, its input driving at once. The vehicle must have that seat and one seat holds \
         one character, or the document is refused naming this field. Left out: it sits \
         nowhere. While the world plays who sits where is the simulation's (the `seated` of \
         entity.get and sim.state), not the document's.",
    ),
    field(
        "drag",
        "{speed_share?, slack_m?}|null",
        None,
        "That it takes hold of a body that is down and drags it (design/physics.md, Dragging a \
         body): a press of `grab` takes hold of the nearest such body in its reach and in \
         front of it, or lets go of the one it drags. It walks backwards, bent over the body, \
         at `speed_share` of its walking speed (0.1 to 1; left out: the engine's default), and \
         the hold ends when the body's shoulders are further from it than `slack_m` (left out: \
         the default). Left out: it takes hold of nothing. Reported as `dragging` by \
         entity.get and sim.state while it drags one.",
    ),
    field(
        "dragging",
        "id|null",
        None,
        "The body it drags, while a kept world holds the hold (since 2026-12-29; \
         design/physics.md, Dragging a body): the character it has taken hold of, by id. \
         sim.stop with `keep: true` writes it for every character the run left dragging, and \
         sim.start takes hold again where the run stopped. The body must be a character of the \
         world, not the one that drags it, and a body is dragged by one character, or the \
         document is refused naming this field. Left out: it drags nothing. While the world \
         plays who drags whom is the simulation's (the `dragging` of entity.get and sim.state), \
         not the document's.",
    ),
];

const AUDIO_ZONE_FIELDS: &[Field] = &[
    field(
        "shape",
        "\"box\"|\"polygon\"",
        None,
        "A box turned with the entity, or a polygon on the ground. Left out: `box`.",
    ),
    field(
        "size",
        "[x, z]",
        Some("m"),
        "Extent of a box (a polygon ignores it), 0.001 to 10000 each, times the entity's scale. \
         Left out: [4, 4].",
    ),
    field(
        "polygon",
        "[[x, z], ...]",
        Some("m"),
        "The corners of a polygon on the ground, 3 to 64, in metres from the entity's position \
         in its own frame, each from -10000 to 10000, times the entity's scale. Left out: none.",
    ),
    field(
        "height_m",
        "number",
        Some("m"),
        "Height above the entity's position, 0.001 to 10000, times the entity's scale. Left \
         out: 3.",
    ),
    field(
        "depth_m",
        "number",
        Some("m"),
        "Depth below the entity's position, 0 to 10000 (a cellar, a floor below). Left out: 0.",
    ),
    field(
        "environment",
        "string",
        None,
        "The environment, 1 to 64 ASCII letters, digits, `-`, `_` and `.`, as a pack's sound \
         event tags its layers (`street`, `interior_small`). Required.",
    ),
    field(
        "priority",
        "integer",
        None,
        "Of the zones holding a point, the highest priority names its environment; on a tie \
         the lower entity id. Left out: 0.",
    ),
];

const ZONE_FIELDS: &[Field] = &[
    field(
        "shape",
        "\"circle\"|\"box\"",
        None,
        "An upright cylinder, or a box turned with the entity.",
    ),
    field(
        "radius_m",
        "number",
        Some("m"),
        "Radius of a circle (a box ignores it), 0.001 to 10000, times the entity's scale.",
    ),
    field(
        "size",
        "[x, z]",
        Some("m"),
        "Extent of a box (a circle ignores it), 0.001 to 10000 each, times the entity's scale.",
    ),
    field(
        "height_m",
        "number",
        Some("m"),
        "Height above the entity's position, 0.001 to 10000, times the entity's scale. A \
         character whose body overlaps it in height and whose position is in the footprint \
         is inside.",
    ),
];

const INTERACTABLE_FIELDS: &[Field] = &[
    field(
        "reach_m",
        "number",
        Some("m"),
        "How far from a character's eye it can be reached, above 0 and at most 100; measured \
         to the nearest point between its position and the top of its shape.",
    ),
    field(
        "prompt",
        "string",
        None,
        "What a player is told they can do, at most 2000 characters.",
    ),
];

const LIGHT_FIELDS: &[Field] = &[
    field(
        "color",
        "[r, g, b]",
        None,
        "Linear RGB, each channel 0 to 1.",
    ),
    field(
        "intensity_cd",
        "number",
        Some("cd"),
        "Luminous intensity, 0 to 1e7 candela: of a point light over the whole sphere, of a spot \
         along the middle of its beam. One of `intensity_cd` and `lumens`, not both.",
    ),
    field(
        "lumens",
        "number",
        Some("lm"),
        "Luminous flux, 0 to 1e8 lumens, instead of `intensity_cd`: over the whole sphere for a \
         point light, inside its cone for a spot, where the candela along the beam are the flux \
         over the cone's solid angle (a weapon light of 65 lm in a 10 degree cone is 5400 cd). \
         Written only when set.",
    ),
    field(
        "range_m",
        "number",
        Some("m"),
        "Distance beyond which it lights nothing, above 0 and at most 10000.",
    ),
    field(
        "on",
        "boolean",
        None,
        "Whether it shines. While the world plays, the `flashlight` action switches it, and the \
         simulation's word stands over this from then on.",
    ),
    field(
        "cone_deg",
        "number",
        Some("deg"),
        "The full angle of a spot's cone, above 1 and at most 179: full intensity inside half \
         of it, fading to nothing at its edge, shining along the entity's facing (a character's \
         look while it plays). Written only when set: a point light shines every way.",
    ),
    field(
        "offset_m",
        "[x, y, z]",
        Some("m"),
        "Where the light sits from the entity's position, metres in its own axes (x right, y \
         up, -z forward), each -1000 to 1000. Written only when set: a spot on a character \
         then sits at its eye height, anything else as the renderer places it (a lantern at \
         the hand, over the top of a shape, a metre over the base).",
    ),
];

const CAMERA_FIELDS: &[Field] = &[
    field(
        "fov_y_deg",
        "number",
        Some("deg"),
        "Vertical field of view, 5 to 150. Default 60.",
    ),
    field(
        "pitch_deg",
        "number",
        Some("deg"),
        "How far the view tilts up from level, -85 to 85 (negative looks down), on top of \
         the entity's rotation_y_deg. Default 0; written only when it is not 0.",
    ),
    field(
        "exposure",
        "number",
        Some("stops"),
        "Exposure compensation in stops on top of the automatic exposure (+1 is one stop \
         brighter), -8 to 8. Kept and listed; no picture uses it yet. Default none; written \
         only when it is set.",
    ),
];

const TAGS_FIELDS: &[Field] = &[field(
    "tags",
    "[string]",
    None,
    "Free labels (`beacon`, `team:red`), each once, at most 64; matched exactly by \
     \"who\": \"tag:<tag>\" in triggers and by entity.find.",
)];

const MODEL_FIELDS: &[Field] = &[
    field(
        "asset",
        "string",
        None,
        "Required. The glTF asset's path inside the pack's assets/ folder, ending in .glb or \
         .gltf (`models/crate.glb`); asset.list lists them.",
    ),
    field(
        "scale",
        "number",
        None,
        "Uniform scale of the asset on top of the entity's scale, 0.001 to 1000.",
    ),
    field(
        "solid",
        "boolean",
        None,
        "Whether characters are blocked by its collider (a `box`: the asset's bounding box, \
         turned by the entity's yaw).",
    ),
    field(
        "collider",
        "string | {shape, from?, resolution?, max_parts?}",
        None,
        "What the model meets as. `box`: the asset's bounding box (rays hit it, and with \
         `solid` characters are blocked). `mesh`: the asset's own geometry, a box per \
         `*_collider` or `*-collider` node else per mesh, so a doorway is walked through and a \
         balcony stood on (its bounding box until the host measured it). `convex`, or \
         {shape: convex, from: mesh}: the convex hull of every collision mesh of the asset, or \
         of the one `from` names (a node's or mesh's name without its `_LOD<n>` suffix), so a \
         ramp is met at its faces and not at the box around it (its bounding box until the \
         host measured it, and for a mesh with no hull). `decomposed`, or {shape: decomposed, \
         resolution?: number, max_parts?: number}: every collision mesh split into convex \
         parts, for a model that moves: a body of a crate with an open top keeps its hollow \
         where the hull had a lid (resolution: 8 to 64 voxels along the longest side, 32 left \
         out; max_parts: 1 to 32, 8 left out; made by the simulation from the triangles the \
         host measured for `trimesh`, the same on every platform; its bounding box until they \
         are made, and for a mesh that is flat or has no triangle, said in sim.state). \
         `trimesh`: the triangles of every \
         collision mesh, so a ruin, an arch or an L-shaped wall is met at its own faces and a \
         bridge deck is walked on; fixed only: a model with a body is refused it (its bounding \
         box until the host measured it, and for a mesh over the triangle cap, which asset.list \
         says). `none`: nothing. Left out (`auto`): \
         the collider the asset's file declares in asset.extras.gamecraft.collider, else `box`.",
    ),
    field(
        "lod_distances_m",
        "[number, ...]",
        Some("m"),
        "Where the asset's levels of detail give way to the next, from the camera: the first \
         ends the finest level, each farther than the one before, and the last nearer than \
         draw_distance_m. At most one fewer than the asset has levels; the ones left out \
         follow the asset (asset.list shows its levels and distances), else a rule from its \
         size. Left out: the asset's own.",
    ),
    field(
        "draw_distance_m",
        "number",
        Some("m"),
        "How far away the model is drawn; beyond it nothing of it is drawn. Left out: the \
         asset's own, else from its size (about 234 times its extent: a crate vanishes \
         sooner than a house).",
    ),
    field(
        "visible",
        "boolean",
        None,
        "Whether it is drawn, with its attachments. false: drawn nowhere (not in the far levels \
         of a cell either) while it still collides and counts for rays.",
    ),
    field(
        "wears",
        "[{mesh, slot, layer, mount, hides, covers, wants_variant, variants, first_person}, ...]",
        None,
        "The gear a character wears, a plain list in the order it was put on (at most 32): \
         `mesh` (required: the item's glTF), `slot` (one item per slot), `layer` (a higher layer \
         covers a lower one; left out, the slot's usual one: a shirt 20, armour 40), `mount` \
         (`skeleton`, the default, for a skinned item, or a socket of the character's model such \
         as `socket_head` for a rigid one), `hides` (the body regions it covers fully, by name: \
         `body_torso`; not drawn in the body nor in any lower layer while it is worn), `covers` \
         (sockets whose lower items are dropped), \
         `provides_sockets`, `wants_variant` (`{uniform_top: deflated}`), `variants` (name to \
         mesh) and `first_person` (`both` or `third_only`); the keys of a pack's `items.json` \
         item, whose other keys are ignored. A skinned item follows every pose of the body, a \
         rigid one follows the joint of its mount. Default none; written only when there is \
         one.",
    ),
    field(
        "emissive",
        "{color: [r, g, b], strength}",
        None,
        "What this one entity glows with, in place of the emissive colour and strength of \
         every material of its asset: `color` linear RGB, 0 to 1 a channel; `strength` 0 to \
         1000 (as in the file, a colour of 1 at 1 is 1000 cd/m2: a window a few units, a lamp \
         tens). Left out: the asset's own; written only when set. It lights nothing around it: \
         that is a `light`. Its attachments keep their own materials.",
    ),
];

const ROAD_FIELDS: &[Field] = &[
    field(
        "points",
        "[[x, z], ...]",
        Some("m"),
        "Required. The centre line as offsets from the entity's position (turned by its \
         rotation_y_deg, times its scale), 2 to 4096 points, consecutive points at least \
         0.01 m apart; road.add takes world points and makes the offsets.",
    ),
    field(
        "width_m",
        "number",
        Some("m"),
        "Width, 0.1 to 200 (times the entity's scale).",
    ),
    field(
        "widths_m",
        "[number, ...]",
        Some("m"),
        "A width per point, each 0.1 to 200, replacing width_m; [] (none) or one per point.",
    ),
    field(
        "color",
        "[r, g, b]",
        None,
        "Surface colour, linear RGB 0 to 1.",
    ),
    field(
        "lift_m",
        "number",
        Some("m"),
        "Height of the surface above the ground, 0.005 to 1.",
    ),
    field(
        "tier",
        "integer",
        None,
        "Which road is on top where roads overlap, 0 to 7; each tier lies 0.01 m higher. \
         road.add picks the lowest one free.",
    ),
    field(
        "ends",
        "\"round\"|\"flat\"",
        None,
        "A half disc at each end (roads meeting end to end leave no gap) or a square cut.",
    ),
    field(
        "material",
        "{base?, normal?, repeat_m?, tint?}",
        None,
        "Images of the pack's assets on the surface, in tiles with a tint; left out, the flat \
         color. base: the path inside assets/ of a colour image (PNG or JPEG); normal: the path \
         of a normal map; repeat_m: [along, across] metres one tile covers (0.05 to 1000; left \
         out [4, the road's width], so the image's edge lines stay at the road's edges); tint: \
         [r, g, b] linear 0 to 1 the colours are multiplied by (left out [1, 1, 1]). base or \
         normal is required; each image is an asset with its own licence record (asset.import \
         adds one, asset.list and asset.credits list it).",
    ),
    field(
        "wear",
        "{strength, scale_m}",
        None,
        "Wear along the wheel tracks: strength 0 to 1 (how dark and smooth two bands a quarter \
         of the width from each edge get; nothing at the edges), scale_m the size of its \
         patches, 0.05 to 1000. The same on every run; repeats with the image's tile.",
    ),
    field(
        "flatten",
        "{shoulder_m, max_cut_m?, profile?, max_grade?, balance_window_m?, wall?, shoulder_layer?}",
        None,
        "Level the ground under the road: shoulder_m (0 to 1000) is how far beyond each edge \
         the ground blends back to the terrain, max_cut_m (0 to 1000, left out: no limit) the \
         most the ground may be raised or lowered; the ground takes the height of the centre \
         line across the road's width, smoothed along the road (road.flatten); profile \
         \"balanced\" takes the mean ground over balance_window_m (default 100 m) as the \
         centre line's height, brought under max_grade percent (default 8) so cut and fill \
         balance; wall {above_m, color?, material?} holds the ground beside a deeper cut or \
         higher fill and stands a retaining wall in between; shoulder_layer paints the terrain \
         layer of that name on the shoulder. Written only when set.",
    ),
    field(
        "ruts",
        "{depth_m, width_m}",
        None,
        "Ruts along the wheel tracks: depth_m (0.001 to 0.5, at most lift_m: the surface lies \
         above the ground and may not sink below it) is how deep the surface is sunk on the \
         centres of two tracks a quarter of the width in from each edge, width_m (0.02 to 100, \
         at most half the road's width) how wide each is; the surface rises back to the lift at \
         the track's edges and is darker the deeper it is. Rays meet the sunk surface and the \
         markings follow it; nothing sinks into a rut. Written only when set.",
    ),
    field(
        "markings",
        "[{kind, offset_m?, from_m?, to_m?}, ...]",
        None,
        "Road markings, at most 16, drawn in this order. kind: the id of a kind of road marking \
         (marking.list: the engine's centre, centre-dashed, lane-dashed, edge-left and \
         edge-right, or a pack's markings.json); offset_m: metres across the road from where \
         the kind measures it (its offset_from, the centre line by default), -200 to 200; \
         from_m, to_m: where along the road it runs, metres from the first point, 0 to the \
         road's length. The paint is derived on the road (on its surface, in its ruts too, a \
         lift above it, cut where a road of a higher tier lies on top) and never stored.",
    ),
];

const DECAL_FIELDS: &[Field] = &[
    field(
        "image",
        "string",
        None,
        "Required. The image: a path inside the pack's assets/ folder ending in .png, .jpg or \
         .jpeg (decals/dirt.png), an asset of its own with its licence record (asset.import \
         writes it; asset.list, asset.credits), not under textures/, the models' store.",
    ),
    field(
        "size_m",
        "[w, h]",
        Some("m"),
        "Required. The quad's width and height in metres, 0.01 to 1000 each, before the \
         entity's scale.",
    ),
    field(
        "offset",
        "[x, y, z]",
        Some("m"),
        "The quad's centre from the entity's position, in its frame (times its scale, turned \
         as the entity is: by its rotation_y_deg, and by its pitch_deg and roll_deg when it is \
         tilted). Default [0, 0, 0].",
    ),
    field(
        "normal",
        "[x, y, z]",
        None,
        "The side the decal faces, in the entity's frame, normalised when drawn: [0, 1, 0] lies \
         on the ground facing up, [0, 0, 1] hangs on a wall facing +Z. Any length above \
         1e-6. Default [0, 1, 0].",
    ),
    field(
        "rotation_deg",
        "number",
        Some("deg"),
        "A turn of the image about its normal, right-handed (counter-clockwise seen from the \
         side the decal faces; on the ground the same way as a positive yaw). Default 0.",
    ),
    field(
        "tint",
        "[r, g, b]",
        None,
        "Linear RGB the image is multiplied with, each channel 0 to 1. Default [1, 1, 1].",
    ),
    field(
        "opacity",
        "number",
        None,
        "How opaque the decal is, 0 to 1, on top of the image's own alpha. Default 1.",
    ),
    field(
        "blend",
        "\"alpha\" | \"cutout\"",
        None,
        "alpha: blended over what is behind it, soft edges (stains); cutout: cut below 0.5 \
         alpha, hard edges (a poster, a bullet pock). Default alpha.",
    ),
    field(
        "repeat_m",
        "[rw, rh]",
        Some("m"),
        "The size of one repeat of the image along the quad's width and height, metres, \
         before the entity's scale: the image is shown again at every multiple of it, so a \
         stain size_m [30, 0.6] with repeat_m [1, 0.6] repeats its image 30 times along a \
         wall's foot and shows it once from the ground up. 0.01 to 1000 each, and at most \
         4096 repeats along a side (size_m over repeat_m). Default none: the image once over \
         the quad.",
    ),
];

const GLOW_FIELDS: &[Field] = &[
    field(
        "size_m",
        "[w, h]",
        Some("m"),
        "The quad's width and height in metres, 0.01 to 1000 each, before the entity's scale. \
         Default [1, 1].",
    ),
    field(
        "color",
        "[r, g, b]",
        None,
        "Linear RGB, each channel 0 to 1. Default [1, 0.85, 0.6], a warm white.",
    ),
    field(
        "strength",
        "number",
        None,
        "How strongly it glows, 0 to 1000: as a model's emissive, a colour of 1 at 1 is 1000 \
         cd/m2, so a lit window is a few units and a lamp tens. Default 3.",
    ),
    field(
        "two_sided",
        "boolean",
        None,
        "Drawn from behind as well as from the front. Default false; written only when true.",
    ),
    field(
        "interior",
        "{depth_m: number, seed: integer}",
        None,
        "A room behind the pane, so that a lit window reads as a room behind glass and not as a \
         flat bright pane: `depth_m` how deep the room is in metres, 0.1 to 100 (Default 4); \
         `seed` which room, any whole number from 0 on (the walls' tint, a lit or a dark room, the \
         lamp's brightness; the same seed is the same room; Default 0); the glow's own `color` and \
         `strength` are the room's light. No room is modelled and nothing collides with it. Left \
         out: no room; written only when set, its fields only when they are not the defaults. \
         Drawn as a room behind glass: the engine makes the room's picture from the seed (one \
         of 64 rooms; seeds that differ by a multiple of 64 are the same room) and the pane \
         shows it, lit by the glow's own color and strength (`decisions.md`, *A room behind a \
         `glow`*).",
    ),
    field(
        "visible",
        "boolean",
        None,
        "Whether the pane is drawn. Default true; false draws nothing (what entity.set with \
         `visible` changes). Written only when it is false.",
    ),
];

const EFFECT_FIELDS: &[Field] = &[
    field(
        "preset",
        "\"smoke\" | \"dust\" | \"sparks\" | \"splash\"",
        None,
        "The emitter it starts from; every other field is that preset's unless given over it. \
         Default smoke, written only when it is not that.",
    ),
    field(
        "per_s",
        "number",
        Some("1/s"),
        "The particles a standing effect lets out a second, above 0 and at most 1000. The \
         rate of smoke is 18; dust, sparks and splash are bursts, so a standing effect of them \
         needs `per_s`. Written only when set.",
    ),
    field(
        "duration_s",
        "number",
        Some("s"),
        "How long it lets particles out, 0.05 to 3600; left out: as long as the entity has the \
         component. Written only when set.",
    ),
    field(
        "offset_m",
        "[x, y, z]",
        Some("m"),
        "Where it stands from the entity's position, in its frame, each -1e6 to 1e6: a fire on \
         a cart's bed. Default the entity's position; written only when it is not that.",
    ),
    field(
        "direction",
        "[x, y, z]",
        None,
        "The way its particles go, in the entity's frame; any length (it is normalised). Default \
         the preset's ([0, 1, 0] for smoke). Written only when set.",
    ),
    field(
        "shape",
        "\"point\" | \"sphere\" | \"cone\" | \"box\"",
        None,
        "Where a particle is born and, for a cone, within what angle of `direction` it goes. \
         Default the preset's. Written only when set.",
    ),
    field(
        "radius_m",
        "number",
        Some("m"),
        "Of a sphere or a cone: the radius particles are born in, 0 to 100. Default the \
         preset's. Written only when set.",
    ),
    field(
        "box_m",
        "[x, y, z]",
        Some("m"),
        "Of a box: its sides, 0 to 100 each, centred on the emitter. Default the preset's. \
         Written only when set.",
    ),
    field(
        "angle_deg",
        "number",
        Some("deg"),
        "Of a cone: its half-angle, 0 to 90. Default the preset's. Written only when set.",
    ),
    field(
        "lifetime_s",
        "[from, to]",
        Some("s"),
        "How long a particle lives, each 0.05 to 60. Default the preset's. Written only when \
         set.",
    ),
    field(
        "speed_mps",
        "[from, to]",
        Some("m/s"),
        "How fast a particle leaves, each 0 to 1000. Default the preset's. Written only when \
         set.",
    ),
    field(
        "spread_deg",
        "number",
        Some("deg"),
        "How much a particle's direction may stray from the emitter's, 0 to 180. Default the \
         preset's. Written only when set.",
    ),
    field(
        "gravity",
        "number",
        Some("g"),
        "How hard gravity pulls a particle, -10 to 10: negative, it rises. Default the \
         preset's. Written only when set.",
    ),
    field(
        "drag",
        "number",
        Some("1/s"),
        "How fast a particle takes the speed of the air, 0 to 50. Default the preset's. \
         Written only when set.",
    ),
    field(
        "wind",
        "number",
        None,
        "How much of the wind a particle follows, 0 to 1. Default the preset's. Written only \
         when set.",
    ),
    field(
        "size_m",
        "[from, to]",
        Some("m"),
        "A particle's size at its birth and at its end, each 0.01 to 100 (it may shrink). \
         Default the preset's. Written only when set.",
    ),
    field(
        "color",
        "[[r, g, b, a], ...]",
        None,
        "Its colour and opacity over its life: 1 to 16 keys, spread evenly from birth to end, \
         each 0 to 1. Default the preset's. Written only when set.",
    ),
    field(
        "spin_degps",
        "number",
        Some("deg/s"),
        "The most a particle turns, either way, 0 to 2864. Default the preset's. Written only \
         when set.",
    ),
    field(
        "blend",
        "\"alpha\" | \"additive\"",
        None,
        "alpha: a puff over what is behind it; additive: a glow that brightens it (sparks). \
         Default the preset's. Written only when set.",
    ),
    field(
        "sprite",
        "\"puff\" | \"dot\"",
        None,
        "puff: a soft round cloud; dot: a sharp small point. Default the preset's. Written only \
         when set.",
    ),
    field(
        "lit",
        "boolean",
        None,
        "Lit by the sun and the sky, its colour an albedo (dust, smoke), or shown as it is \
         (sparks). Default the preset's. Written only when set.",
    ),
    field(
        "seed",
        "integer",
        None,
        "The seed of its chances: the same seed, place and time give the same particles. Any \
         whole number; every emitter naming none looks the same. Written only when set.",
    ),
    field(
        "count",
        "integer",
        None,
        "The particles of one burst, 1 to 4096: for effect.burst and a material's effect, not \
         for a standing effect (it is a rate: give `per_s`). Written only when set.",
    ),
];

const WATER_FIELDS: &[Field] = &[
    field(
        "level_m",
        "number",
        Some("m"),
        "Height of the surface above the entity's position, within ±1000000. Default 0.          water.add places the entity on the surface, so this stays 0 there.",
    ),
    field(
        "outline",
        "[[x, z], ...]",
        Some("m"),
        "The outline of the area as offsets from the entity's position (turned by its          rotation_y_deg, times its scale), 3 to 64 points, consecutive points (the last and          the first included) at least 0.01 m apart; left out: water everywhere (the sea).          water.add takes world points and makes the offsets.",
    ),
    field(
        "flow",
        "[x, z]",
        Some("m/s"),
        "How the water moves over the ground: its velocity on the world's x and z, each -20 to \
         20. It carries what is in it: a swimming character at the whole flow, a wading one by \
         a share that grows with the depth, a loose rigid body by drag. Left out (or [0, 0]): \
         still water, which carries nothing.",
    ),
    field(
        "river",
        "{points, levels_m, width_m?, speed_mps?, widths_m?, bed?}|null",
        None,
        "A river instead of an area. points: the course, [[x, z], ...] offsets from the entity's \
         position (turned by its rotation_y_deg, times its scale along x and z), 2 to 256 \
         points from the source to the mouth, consecutive points at least 0.01 m apart. \
         levels_m: the height of the surface above the entity's position (times its scale along \
         y) at each point of the course, one per point, each at most the one before it (a river \
         falls or stays level). width_m: 0.1 to 500 metres, default 6 (times the middle of the \
         scale). speed_mps: how fast the water runs in mid-stream, 0 to 20 metres per second, \
         default 0 (still water); a quarter of it at the banks. Water lies within half the width \
         of the course, and its level and flow there follow the nearest piece of the course. \
         With a river, level_m is 0, the outline is empty and the flow is [0, 0]: a water is an \
         area or a river, never both. water.add takes world points and makes the offsets. bed: \
         null, or {depth_m: 0 to 1000 metres of water over the centre line, bank_slope? = 2, \
         blend_m? = 2}: the river cuts its bed into the ground under its water, a profile \
         across its width that is `depth_m` deep in mid-stream and comes up to the water's edge \
         at the bank; the ground beside it blends back to the terrain over `blend_m`. Derived, \
         never stored: every reader of the ground sees it (query.ground_height, characters, \
         vehicles, nav.path, the picture). Without a `bed` the river cuts nothing. Left \
         out: the water is an area.",
    ),
];

const CABLE_FIELDS: &[Field] = &[
    field(
        "from_entity",
        "integer",
        None,
        "The entity the cable starts from, by id: its position plus from. Left out: the \
         cable's own entity.",
    ),
    field(
        "from",
        "[x, y, z]",
        Some("m"),
        "Where the cable starts: an offset from that entity's position in its frame (times its \
         scale along its own axes, turned as the entity is: by its rotation_y_deg, and by its \
         pitch_deg and roll_deg when it is tilted), each within ±1000000.",
    ),
    field(
        "to_entity",
        "integer",
        None,
        "The entity the cable ends at, by id: its position plus to. Left out: the cable's own \
         entity.",
    ),
    field(
        "to",
        "[x, y, z]",
        Some("m"),
        "Where the cable ends: an offset in that entity's frame, as from. The two ends must \
         not be one entity and one offset.",
    ),
    field(
        "sag_m",
        "number",
        Some("m"),
        "How far the cable hangs below the middle of the line between its ends, 0 to 1000 \
         (times the cable entity's scale); 0 is taut.",
    ),
    field(
        "radius_m",
        "number",
        Some("m"),
        "Radius of its tube, 0.001 to 10 (times the cable entity's scale).",
    ),
    field(
        "color",
        "[r, g, b]",
        None,
        "Linear RGB, each channel 0 to 1.",
    ),
];

const NAV_LINK_FIELDS: &[Field] = &[
    field(
        "kind",
        "\"ladder\"|\"vault\"",
        None,
        "What crosses it: a ladder is climbed, a vault is leapt over an obstacle. A jump down \
         is not declared: the mesh finds those at ledges.",
    ),
    field(
        "from",
        "[x, y, z]",
        Some("m"),
        "Where the character stands before the link: an offset from the entity's position in \
         its frame (turned by its rotation_y_deg, times its scale), each within ±1000000, on \
         the ground it stands on.",
    ),
    field(
        "to",
        "[x, y, z]",
        Some("m"),
        "Where the character stands after it: an offset in the same frame, on the ground it \
         lands on, within 64 m of from and not the same place.",
    ),
    field(
        "both_ways",
        "boolean",
        None,
        "The link can be crossed back too. Left out: true.",
    ),
];

const TEAM_FIELDS: &[Field] = &[
    field(
        "leader",
        "id",
        None,
        "Who leads: a member's id. While it is a member that is there and standing it leads; \
         else the next member by id does, round the file. Left out: the first member.",
    ),
    field(
        "members",
        "[id, ...]",
        None,
        "Required. The members, by entity id, 1 to 32, none twice: characters of one side, in \
         no other team. Out of contact they keep their spacing behind the leader; in contact \
         the squad bounds.",
    ),
    field(
        "spacing_m",
        "number",
        Some("m"),
        "How far each follower keeps behind the one in front of it, 1 to 100. Left out: 3.",
    ),
    field(
        "share_delay_s",
        "number",
        Some("s"),
        "Seconds after a member first knew an enemy before the others are told, 0 to 3600. \
         Left out: 2.",
    ),
    field(
        "share_loss",
        "number",
        None,
        "What a told knowledge loses against the member that knows it, 0 to 1 (0.2: told at \
         80 %). Left out: 0.2.",
    ),
    field(
        "bound_s",
        "number",
        Some("s"),
        "The step of the bounding overwatch, seconds: how long one half moves while the other \
         holds, 1 to 3600. Left out: 20.",
    ),
    field(
        "formation",
        "string",
        None,
        "The shape the followers keep out of contact: \"file\" (each behind the one in front \
         of it), \"wedge\" (in pairs behind the leader, a spacing farther back and out each) or \
         \"line\" (in pairs beside the leader). Left out: \"file\"; written only when it is not \
         the file.",
    ),
    field(
        "report_moved_m",
        "number",
        Some("m"),
        "How far from where it was reported an enemy must stand for a member to report it \
         again, 1 to 1000 (design/ai.md, Reporting what was seen). Left out: 50; written only \
         when it is not 50.",
    ),
    field(
        "report_every_s",
        "number",
        Some("s"),
        "The least time between two reports of the team, 0.1 to 3600: a move, a changed count \
         or an enemy down is said when it is up; a new enemy does not wait. Left out: 5; \
         written only when it is not 5.",
    ),
    field(
        "report_down",
        "boolean",
        None,
        "Whether a member reports that an enemy the team reported went down. Left out: true; \
         written only when it is false.",
    ),
];

const LAUNCHER_FIELDS: &[Field] = &[
    field(
        "muzzle_velocity_mps",
        "number",
        Some("mps"),
        "Speed of the launcher's own projectile leaving the muzzle (the bore), above 0 and at \
        most 3000: at reference_barrel_m where that is set with velocity_per_barrel_m, and \
        taken at barrel_m. A launcher that names ammunition fires the round's card instead, at \
        its barrel.",
    ),
    field(
        "barrel_m",
        "number",
        Some("m"),
        "Length of the launcher's rifled barrel, above 0 and at most 20: the barrel the round's \
        speed is taken at, where the round's card says at which barrel its number holds and how \
        it changes (a suppressor adds no rifled length). Left out: the card's reference barrel, \
        and the speed is as it always was.",
    ),
    field(
        "reference_barrel_m",
        "number",
        Some("m"),
        "The barrel muzzle_velocity_mps is given at, above 0 and at most 20 (the launcher's own \
        round). Left out, or set without velocity_per_barrel_m: the speed does not change with \
        the barrel.",
    ),
    field(
        "velocity_per_barrel_m",
        "number",
        Some("mps/m"),
        "How much the speed of the launcher's own round changes per metre of barrel, signed \
        (a rifle's round loses some 40 m/s from a 0.51 m barrel to a 0.37 m one at -300), from \
        reference_barrel_m; it needs it. Left out: the speed does not change with the barrel.",
    ),
    field(
        "mass_kg",
        "number",
        Some("kg"),
        "Mass of one projectile, above 0 and at most 1000.",
    ),
    field(
        "ballistic_coefficient",
        "number",
        Some("kg/m2"),
        "G7 ballistic coefficient in kg/m2 (mass over form factor times pi d^2 / 4): the usual \
         G7 figure in lb/in2 times 895.2. Above 0 and at most 100000.",
    ),
    field(
        "dispersion_mrad",
        "number",
        Some("mrad"),
        "Spread of the shots (radius of a uniform cone), 0 to 500; seeded, so deterministic.",
    ),
    field(
        "rate_s",
        "number",
        Some("s"),
        "Seconds between two shots while firing is held, above 0 and at most 3600.",
    ),
    field(
        "magazine",
        "integer",
        None,
        "Shots before a reload, 1 to 100000.",
    ),
    field(
        "reload_s",
        "number",
        Some("s"),
        "Seconds a reload takes once the magazine is empty, 0 to 3600.",
    ),
    field(
        "damage_per_joule",
        "number",
        None,
        "Damage per joule of kinetic energy at the hit, 0 to 1e6 (a hit takes energy times \
         this, less the target's armor).",
    ),
    field(
        "muzzle_height_m",
        "number",
        Some("m"),
        "Height above the entity's position of the point its shots are aimed from (its sight \
         line), 0 to 10000; a character aims from its eyes instead. The bore is \
         sight_height_m below it.",
    ),
    field(
        "max_flight_s",
        "number",
        Some("s"),
        "Longest flight of a projectile, above 0 and at most 600.",
    ),
    field(
        "sound_range_m",
        "number",
        Some("m"),
        "Characters within this distance of the muzzle hear a shot (`heard`), 0 to 100000, in a \
         world without `sound` settings (sound.set).",
    ),
    field(
        "sound_db",
        "number",
        Some("dB"),
        "Sound pressure level of a shot at 1 m from the muzzle, 0 to 200; a suppressor is a \
         mount's `silences_db` (attachment.add). Heard by this level, the distance, the air and \
         the solids between in a world with `sound` settings. Left out: 160, a rifle of about \
         5.56 to 7.62 mm (design/sound.md). Written only when set.",
    ),
    field(
        "sound_event",
        "string",
        None,
        "The sound event of this launcher's shot in a pack's `sounds.events` (`rifle.shot`): the \
         layers the window mixes where it hears the shot, by distance, environment and listener \
         (design/sound.md, Layers). Left out: the one sample the pack gives for the weapon at \
         the distance band. Written only when set.",
    ),
    field(
        "sight_height_m",
        "number",
        Some("m"),
        "Height of the sight line over the bore, 0 to 1: the shot leaves this far below the \
         point the launcher aims from (a character's eyes). Left out: no sight. Written only \
         when set.",
    ),
    field(
        "zero_m",
        "number",
        Some("m"),
        "The far zero, above 0 and at most 2000: with sight_height_m, the range at which the \
         shot crosses the sight line again in still standard air; the bore is raised over the \
         aim by the elevation that does it (solved once per launcher). Beyond what the round \
         reaches it raises nothing. Left out: no elevation. Written only when set.",
    ),
    field(
        "diameter_mm",
        "number",
        Some("mm"),
        "The round's diameter: the front it meets a material with, above 0 and at most 1000. \
         With it the round goes through what its energy lets it and bounces off a surface it \
         meets at a grazing angle (design/ballistics.md); without it it stops at the first \
         thing it meets.",
    ),
    field(
        "penetrator",
        "number",
        None,
        "How well the round gets through hard materials (steel, concrete), where mass per front \
         says more than energy: 0 to 100, 1 a lead-core ball round, 0.6 a light round with a \
         steel tip, 1.9 a steel-core round, 3 an armour-piercing core. Soft materials take \
         energy only. Default 1.",
    ),
    field(
        "tissue_depth_m",
        "number",
        Some("m"),
        "How far the round goes through a body before it stops: its own depth in tissue, above \
         0 and at most 5 (0.25 a 5.56 with a steel tip, 0.60 a steel-core 7.62x39, 0.65 a 7.62 \
         NATO ball). With it the round goes through a limb or a body and on into what is \
         behind, leaving its energy in proportion to its path; without it it stops in the first \
         zone of a body it enters (design/ballistics.md, Bodies). Left out: not said.",
    ),
    field(
        "penetration_mm",
        "number",
        Some("mm"),
        "The round's penetration of armour at the speed `penetration_ref_mps` names, above 0 \
         and at most 1000, in millimetres of rolled homogeneous armour equivalent: its card. \
         Against armour it goes `penetration_mm x (speed / penetration_ref_mps)^2` deep, by \
         its energy as through a material (design/physics.md, *Vehicle damage*). Both together \
         or neither. Left out: the round goes through no armour. Written only when set.",
    ),
    field(
        "penetration_ref_mps",
        "number",
        Some("m/s"),
        "The speed the round's `penetration_mm` is given at, above 0 and at most 3000. Needs \
         `penetration_mm`. Left out with it. Written only when set.",
    ),
    field(
        "fragmentation",
        "{reliable_above_mps, none_below_mps, after_depth_m, fragments, point_share, spread_m, \
         fragment_depth_m}",
        None,
        "How the round breaks up in a body, written only when set: a round that enters a body \
         faster than `none_below_mps` breaks after `after_depth_m` metres of tissue, with a \
         chance that rises linearly to 1 at `reliable_above_mps` (metres per second, at most \
         3000; the usual figures for a 5.56 are 762 and 823); `fragments` pieces leave its \
         base (1 to 16), each with its share of `(1 - point_share)` of the energy, spread \
         `spread_m` wide at the end of `fragment_depth_m` metres through tissue (the spread \
         less than the depth), and the point goes on with `point_share` (above 0 and below 1, \
         0.6) of the energy. The fragments stay in the body; a `fragment` event says where \
         (design/ballistics.md, Bodies).",
    ),
    field(
        "fire_modes",
        "[safe | semi | burst | auto]",
        None,
        "The fire modes of the launcher, 1 to 4, each once, in the order the `fire_mode` action \
         steps through them (around to the first); it starts on the first. `safe` fires \
         nothing, `semi` one shot for each press of `fire`, `burst` its `burst_shots` for each \
         press, `auto` while `fire` is held. Written only when set: without a list the launcher \
         fires while `fire` is held and `fire_mode` changes nothing \
         (design/ballistics.md, Fire modes and zeroes).",
    ),
    field(
        "burst_shots",
        "integer",
        None,
        "Shots of one press in the `burst` mode, 1 to 1000; written only when set. Default 3.",
    ),
    field(
        "zeros_m",
        "[m, ...]",
        None,
        "The settings of the sight's zero, metres, 1 to 32, each above 0 and at most 2000 and \
         each further than the one before: `zero_up` and `zero_down` step through them, one \
         setting a tick while held, and the bore is raised over the aim by the elevation of the \
         one chosen. A character starts on the setting that is its `zero_m` when the list has \
         it, else on the first. Written only when set: without a list `zero_m` stands, fixed.",
    ),
    field(
        "chamber",
        "boolean",
        None,
        "Whether the weapon keeps one round in its chamber besides the magazine's (30 and one \
         make 31): fired first, fed from the magazine again after every shot; the state reports \
         it as `chambered`. Only a launcher on an item with a magazine well (a container slot \
         named `well`) has a chamber; on any other it does nothing. Written only when set. Default false.",
    ),
    field(
        "reload_empty_s",
        "number",
        Some("s"),
        "Seconds a reload takes when the weapon is empty (no round in the magazine or the \
         chamber), 0 to 3600; a reload with rounds left takes `reload_s`. Only a launcher on an \
         item with a magazine well uses it. Written only when set. Default `reload_s`.",
    ),
    field(
        "raise_s",
        "number",
        Some("s"),
        "Seconds the weapon takes to come up, from lowered or from the run's pose: nothing \
         fires until it is up, and a shot asked meanwhile fires once it is. Above 0 and at \
         most 3600. Written only when set. Default 0.25.",
    ),
    field(
        "start_mode",
        "safe | semi | burst | auto",
        None,
        "The fire mode the launcher starts on, one of its `fire_modes`: the list keeps its \
         selector's order (safe first) and the character still fires. Written only when set. \
         Left out: the first of `fire_modes`.",
    ),
    field(
        "recoil",
        "{up_min_mrad, up_max_mrad, side_mrad, recovery_s}",
        None,
        "The kick of each shot to the aim of whoever fires it (design/ballistics.md, Recoil): \
         up, drawn between `up_min_mrad` and `up_max_mrad` (milliradians, 0 to 100, the second \
         no less than the first), sideways within `side_mrad` to either side (0 to 100), and \
         back to nothing over `recovery_s` seconds from the latest shot (above 0 and at most \
         3600); what is left of earlier kicks adds up. An attachment's `recoil_scale` and the \
         launcher's `rest` leave a share of it. Written only when set. Left out: no kick.",
    ),
    field(
        "rest",
        "{stances, recoil_scale?, sway_scale?}",
        None,
        "What is left of the kick and of the sway while whoever holds the weapon is on its feet \
         or on the ground, still, in one of `stances` (1 to 3 of \"stand\", \"crouch\", \
         \"prone\", each once; required): `recoil_scale` of each shot's kick and `sway_scale` of \
         the wander of the sight line, each 0.1 to 1 (left out: 1). They multiply with what the \
         mounts leave, the product no less than 0.1, and `rested` in sim.state says whether it \
         is (design/ballistics.md, A rested weapon). Written only when set. Left out: it handles \
         the same in every stance.",
    ),
    field(
        "ammo",
        "string",
        None,
        "The id of the round it fires, from the ammunition catalog of the project's packs: the \
         round's card then gives speed, mass, drag and what it does at the hit \
         (design/ballistics.md, The round in the shot). Written only when set. Left out: the \
         launcher's own projectile.",
    ),
    field(
        "loadout",
        "[{ammo, n}, ...]",
        None,
        "The rounds in firing order, once through: runs of `n` (1 to 1000) rounds of the id \
         `ammo`, 1 to 100000 runs. Not together with `pattern`. Written only when set. Left \
         out: `ammo` for every round.",
    ),
    field(
        "pattern",
        "[{ammo, n}, ...]",
        None,
        "The rounds in firing order, repeated through the magazine (four ball and a tracer): \
         runs as in `loadout`, and not together with it. Written only when set. Left out: \
         `ammo` for every round.",
    ),
    field(
        "parts",
        "{cover?, bolt?, selector?}",
        None,
        "The parts of its model that hold a pose (design/clips.md, Held part states): `cover` \
         (states closed and open: the port's cover, open from the first shot) and `bolt` (home \
         and back: held back on an empty magazine), each `{node, states?}`, and `selector` \
         `{node, at_start, states?}`, the lever that follows the fire mode, `at_start` the mode \
         it stands at where none is said. `node` is the node's base name and `states` maps a \
         state to the clip whose last pose it is, null for the rest pose. launcher.part sets \
         one by hand while the world plays. Written only when set. Left out: none.",
    ),
    field(
        "ejects",
        "{node, socket, speed_mps, spread_deg?, spin_rps?, mass_kg, life_s}",
        None,
        "What it throws out on every shot, a spent case (design/clips.md, Loose parts): the \
         model's `node` out of the named `socket` along its +X at `speed_mps` (0 to 100 m/s) \
         within a cone of `spread_deg` (half-angle, 0 to 90 degrees; left out: 0), tumbling at \
         `spin_rps` (0 to 7 turns per second; left out: 0), a body of `mass_kg` (0.001 kg and \
         up) that lies there for `life_s` (above 0 and at most 600 s). Written only when set. \
         Left out: nothing comes loose.",
    ),
    field(
        "drops",
        "{node, on?, socket?, mass_kg, life_s}",
        None,
        "What it lets fall on a reload, its magazine (design/clips.md, Loose parts): the \
         model's `node` out of `socket` (left out: magazine_well) on the reload `on` names \
         (reload_empty, the only one and the default), a body of `mass_kg` (0.001 kg and up) \
         that lies there for `life_s` (above 0 and at most 600 s). Written only when set. Left \
         out: nothing is dropped.",
    ),
];

const HEALTH_FIELDS: &[Field] = &[
    field(
        "max",
        "number",
        None,
        "Full health, above 0 and at most 1e9.",
    ),
    field(
        "current",
        "number",
        None,
        "Health now, 0 to max; at 0 the entity is down (a character stops and takes no input).",
    ),
    field(
        "armor",
        "number",
        None,
        "Damage every hit loses before it counts, 0 to 1e9.",
    ),
    field(
        "incapacitation",
        "{enabled, bleed_out_s, revive_health, die_above_damage?}",
        None,
        "Written only when set: whether a character that goes down is down and alive on a clock \
         instead of dead at once. `enabled`, a boolean; off, the block does nothing. With it on, \
         a character whose health reaches 0 is down and alive for `bleed_out_s` seconds (above 0 \
         and at most 3600): another character brings it back with a revive, with `revive_health` \
         (above 0 and at most 1) of its `max` health; a hit on it while it is down that hurts \
         more than `die_above_damage` health points (left out: any hit that hurts) finishes it \
         at once, and so does the clock when it runs out. A `down` event says it went down, a \
         `died` event of what it died, a `revived` event when it is up again; sim.state lists its \
         clock (design/ballistics.md, Down, revive and die).",
    ),
];

const BEHAVIOUR_FIELDS: &[Field] = &[
    field(
        "mode",
        "\"idle\"|\"patrol\"|\"guard\"",
        None,
        "What it does when nothing caught its attention: stand, walk its route, or hold its \
         post (where it stood at the start).",
    ),
    field(
        "route",
        "[[x, z], ...]",
        Some("m"),
        "The patrol's points, at most 256; a patrol needs one at least.",
    ),
    field(
        "path",
        "\"straight\"|\"nav\"",
        None,
        "How it walks to the points of its route: in a straight line, or over the navigation \
         mesh, round walls and through gates, with its own radius, height and slope.",
    ),
    field(
        "close_behind",
        "boolean",
        None,
        "Whether it closes a door it opened on its way once it is through and clear of the \
         panel's sweep (the `door_closed` event names it). Written only when true.",
    ),
    field(
        "team",
        "string",
        None,
        "Its side; characters of another non-empty team (a behaviour's team or a tag \
         `team:<name>`) are enemies. Empty: no side.",
    ),
    field(
        "view_range_m",
        "number",
        Some("m"),
        "How far it sees in daylight and clear air, above 0 and at most 10000; night, mist and \
         rain shorten it.",
    ),
    field(
        "fov_deg",
        "number",
        Some("deg"),
        "Field of view, above 0 and at most 360.",
    ),
    field(
        "engage_range_m",
        "number",
        Some("m"),
        "It fires at a seen enemy within this distance and runs towards one farther away, \
         above 0 and at most 10000.",
    ),
    field(
        "aim_error_mrad",
        "number",
        Some("mrad"),
        "Aim error (radius of a uniform cone, drawn per shot), 0 to 1000.",
    ),
    field(
        "reaction_s",
        "number",
        Some("s"),
        "Seconds between first seeing an enemy and firing, 0 to 3600.",
    ),
    field(
        "search_s",
        "number",
        Some("s"),
        "Seconds it searches after losing sight of an enemy or hearing a shot, 0 to 3600.",
    ),
    field(
        "skill",
        "number",
        None,
        "General skill, 0 to 1: scales the reaction and spot times and how often it looks for \
         cover again (1: as given, 0: twice as long). Left out: 1. Written only when set.",
    ),
    field(
        "precision",
        "number",
        None,
        "Aim precision, 0 to 1: scales the aim error only (1: as given, 0: four times as \
         large). Left out: 1. Written only when set.",
    ),
    field(
        "spot_time_s",
        "number",
        Some("s"),
        "Seconds an enemy in plain view at half the view range takes to be fully known \
         (spotted), 0 to 3600; closer, moving or firing it is known sooner, in darkness, \
         mist or leaves later. 0: known at first sight. Default 0.",
    ),
    field(
        "aim_settle_s",
        "number",
        Some("s"),
        "Seconds of keeping a target in view over which its aim error falls from \
         `aim_error_mrad` to `aim_error_floor_mrad`, 0 to 3600. 0: the aim does not settle. \
         Default 0.",
    ),
    field(
        "aim_error_floor_mrad",
        "number",
        Some("mrad"),
        "The aim error of a settled aim, 0 to 1000 (at most `aim_error_mrad`). Default 0.",
    ),
    field(
        "courage",
        "number",
        None,
        "Courage against the stress of near misses, 0 to 1 (1: a round passing close does \
         not stress it). Left out: 1. Written only when set.",
    ),
    field(
        "cover_search_m",
        "number",
        Some("m"),
        "How far around it looks for cover in combat, 0 to 100: above 0 it runs to the best \
         cover from the threats it knows, hides, steps out to fire and goes back down; \
         under fire (stressed) it stays down. 0: it fights in the open. Default 0.",
    ),
    field(
        "calm_s",
        "number",
        Some("s"),
        "Seconds without contact in which what it knows of an enemy out of sight fades \
         away, 0 to 3600; at 0 it is forgotten at once. Left out: 30. Written only when set.",
    ),
    field(
        "alertness",
        "\"safe\"|\"aware\"|\"combat\"",
        None,
        "The alertness it is put in and keeps at least: `safe`, `aware` (it searches, knows \
         an enemy, is stressed or heard a shot) or `combat` (it reacts to an enemy). Left \
         out: safe. Written only when set (`design/ai.md`).",
    ),
    field(
        "graph",
        "string",
        None,
        "The id of the state machine it decides with: a graph of graph.list with `behaviour: \
         true` (every state names what it does: idle, patrol, guard, alert, engage, search or \
         return), or `behaviour` for the engine's own. Left out: the engine's own. Written \
         only when set (`design/state-machines.md`).",
    ),
    field(
        "concealment_weight",
        "number",
        None,
        "How much the leaves of the plants count against a wall in its choice of a cover, 0 to \
         1 (a candidate scores protection + concealment_weight * concealment; 0.5: a bush that \
         hides it fully is worth half a wall; 0: it never hides in vegetation). With \
         cover_search_m. Default 0.5.",
    ),
    field(
        "concealed_fire_range_m",
        "number",
        Some("m"),
        "From how close to an enemy it fires out of concealment (hidden in vegetation, no \
         cover), 0 to 10000: a shot shows the shooter, so farther off it holds its fire until \
         the enemy fires or a round misses it close. Default 20.",
    ),
    field(
        "wounded_below",
        "number",
        None,
        "The share of its health below which it stays down behind the cover it reached instead \
         of stepping out to fire, 0 (never) to 1 (from the first wound). With cover_search_m. \
         Default 0.3. Written only when set.",
    ),
    field(
        "close_fight_m",
        "number",
        Some("m"),
        "How close an enemy it sees from behind its cover is for it to stay and fight there \
         instead of leaving for a better cover, and how near one it hears outside its view for it \
         to turn to him, 0 to 10000. With cover_search_m. Default 20. \
         Written only when set.",
    ),
    field(
        "cover_tries",
        "number",
        None,
        "How many times in a row it leaves a cover where an enemy sees it for a better one \
         before it fights from where it is, a whole number 0 to 10; counted anew once a cover \
         hid it. With cover_search_m. Default 2. Written only when set.",
    ),
    field(
        "wary_at",
        "\"safe\"|\"aware\"|\"combat\"",
        None,
        "The alertness from which a patrol is wary: it walks at wary_pace, stands \
         wary_pause_s at each corner of its route and looks towards the last shot it heard or \
         the enemy it last knew. Default aware. Written only when set.",
    ),
    field(
        "alert_at",
        "\"safe\"|\"aware\"|\"combat\"",
        None,
        "The alertness from which a patrol leaves its route to search where it last knew an \
         enemy or heard a shot, for search_s, and returns (at least wary_at). Default combat. \
         Written only when set.",
    ),
    field(
        "wary_pace",
        "number",
        None,
        "The pace of a wary patrol, a share of its walking speed, 0.25 to 1. Default 0.5.",
    ),
    field(
        "wary_pause_s",
        "number",
        Some("s"),
        "How long a wary patrol stands at each corner of its route, looking, 0 to 3600. \
         Default 2.",
    ),
    field(
        "wary_s",
        "number",
        Some("s"),
        "How long a patrol remembers a shot it heard, and is wary of it, 0 to 3600 (a \
         behaviour without the AI numbers searches towards the shot instead). Default 15.",
    ),
    field(
        "crouch_when_wary",
        "boolean",
        None,
        "Whether a patrol, or a guard (2026-12-11), crouches while it is wary or alert, from \
        wary_at until it is calm again, in whatever state it is; a stance ordered with \
        gm.order wins, and so does a cover that names a stance (a fallen trunk's, a low \
        wall's). One of the AI numbers: a behaviour that sets only this one knows its enemies \
        gradually. Default false; written only when true.",
    ),
];

const MATERIAL_FIELDS: &[Field] = &[field(
    "material",
    "string",
    None,
    "Required. The name of a material of the world's `materials` (an entry that must exist), \
         such as \"concrete_block\".",
)];
const BODY_FIELDS: &[Field] = &[
    field(
        "mass_kg",
        "number",
        Some("kg"),
        "The body's mass, 0.001 to 1e9 kilograms. Left out: the mass of its shape's volume at \
         500 kg/m3 (dry wood: a box of 1 m is 500 kg, a cube of half a metre 62.5 kg). Written \
         only when set.",
    ),
    field(
        "friction",
        "number",
        None,
        "Coulomb friction, 0 (no grip) to 2 (rubber on concrete is about 1.2). Left out: 0.5. \
         Written only when set.",
    ),
    field(
        "restitution",
        "number",
        None,
        "Restitution, 0 (no bounce) to 1 (bounces back to where it fell from). Left out: 0. \
         Written only when set.",
    ),
    field(
        "events",
        "boolean",
        None,
        "Whether a contact of its collider raises `hit` events (once a tick and a pair, on the \
         tick a contact begins; a body resting on the ground is silent): for a breakable crate, \
         a pane, a sensor. Left out: false. Written only when true.",
    ),
    field(
        "events_above_impulse_ns",
        "number",
        Some("N.s"),
        "The impulse a contact of a tick must carry for its event; a softer contact is silent. \
         0 to 1e9. Left out: 50 (heavier than the touch of a resting body, lighter than a box of \
         10 kg falling from a metre). Written only when set.",
    ),
    field(
        "centre_of_mass_offset_m",
        "[x, y, z]",
        Some("m"),
        "How far the body's centre of mass lies from where its shape and what is mounted on it \
         put it: an offset along the body's own axes (x right, y up, z back), each -100 to 100. \
         The mass and the inertia about the centre stay the same. A vehicle's body with its \
         centre lowered (`[0, -0.3, 0]`) pitches less under braking. The simulation leaves out \
         a body whose centre would lie more than 1 m outside the box around its colliders \
         (`problems` say so). Left out: `[0, 0, 0]`, the centre the physics derives. Written \
         only when it is not zero.",
    ),
    field(
        "carry",
        "\"one_hand\" | \"two_hands\"",
        None,
        "How a character carries it in its hands (`body.pick_up`): `one_hand`, in its left so \
         its right keeps its weapon (a lantern, a canister), or `two_hands` before the chest (a \
         crate). Left out: one hand for a light, small body (at most 5 kg, reaching at most 0.2 \
         m from its centre), else both hands. The picture puts the hands on it where the \
         simulation holds it (`sim.state`: the character's `held.carry`). Written only when set.",
    ),
];

const VEHICLE_FIELDS: &[Field] = &[
    field(
        "wheels",
        "[{position, radius_m, suspension_m, stiffness, damping, friction_slip, drive, steer, \
        spring_n_per_m, bump_n_s_per_m, rebound_n_s_per_m, travel_m, bump_stop_m, \
        wheel_mass_kg, tyre_pressure_kpa, tyre_width_m, tyre_sidewall_m, \
        tyre_damping_n_s_per_m, peak_friction, load_sensitivity, reference_load_n, \
        cornering_stiffness_n_per_rad, slip_stiffness, relaxation_length_m, lateral_shape, \
        lateral_curvature, longitudinal_shape, longitudinal_curvature, pneumatic_trail_m}]",
        None,
        "Required, 1 to 32. The wheels in the entity's own frame: `position` [x, y, z] from \
         its base (required); `radius_m` 0.01 to 50 (left out 0.35); `suspension_m` the \
         spring's rest length, 0.01 to 50 (0.3): the wheel hangs that far and its radius below \
         its position, and the spring travels as far each way; `stiffness` above 0 to 10000, \
         newtons per kilogram of body per metre of compression (30); `damping` 0 to 500 per \
         metre per second (5); `friction_slip` above 0 to 100 (10.5), no longer read: a tyre's \
         grip follows from its slip since step 2; `drive` the engine turns it (false); `steer` \
         it steers (false). A wheel \
         is a ray and a spring until it is given a tyre: `wheel_mass_kg` 1 to 2000 (35), \
         `tyre_pressure_kpa` 0 to 1500 (220), `tyre_width_m` 0.05 to 2 (0.205), \
         `tyre_sidewall_m` 0.02 to 1, below the radius (0.123) and `tyre_damping_n_s_per_m` 0 \
         to 5000 (200); any of them gives it one, and its strut then takes `spring_n_per_m` \
         above 0 to 1e8 (the stiffness for each kilogram of the body), `bump_n_s_per_m` and \
         `rebound_n_s_per_m` 0 to 1e6 (the damping for each kilogram), `travel_m` above 0 to \
         50 (the rest length) and `bump_stop_m` above 0 and below the travel (0.05): over that \
         distance before full compression the spring stiffens up to twenty times. The tyre's \
         grip is on any wheel: `peak_friction` 0.01 to 5 (1.0), the friction's peak at the \
         reference load `reference_load_n` 100 to 1e6 newtons (4000), less `load_sensitivity` 0 \
         to 1 (0.1) for each unit of load over it; `cornering_stiffness_n_per_rad` 100 to 1e7 \
         (46000) the sideways force per radian of slip angle there, `slip_stiffness` 0.1 to \
         500 (20) the lengthways force per unit of slip ratio and newton of load, \
         `relaxation_length_m` 0.01 to 5 m (0.2) how far it rolls before its sideways force \
         follows a new slip, and `lateral_shape`, `longitudinal_shape` 1 to 2 (1.3, 1.65) and \
         `lateral_curvature`, `longitudinal_curvature` -5 to 0.9 (0), the shape of its two \
         force curves (`design/vehicle-dynamics.md`, *Step 2*); and `pneumatic_trail_m` 0 to \
         5 m (0.08 of the wheel's radius), how far behind the centre of its contact its \
         sideways force acts while it hardly slides, the self-aligning moment of a steering \
         wheel (`design/vehicle-dynamics.md`, *Step 8*). A wheel rolls towards the \
         entity's -z, its facing.",
    ),
    field(
        "max_steer_deg",
        "number",
        Some("deg"),
        "How far the steering wheels turn at a full steer, 0 to 90. Left out: 45.",
    ),
    field(
        "engine_force_n",
        "number",
        Some("N"),
        "The engine's force at a full throttle, 0 to 1e8; a negative throttle reverses it. \
         Left out: 5000.",
    ),
    field(
        "brake_force_n",
        "number",
        Some("N"),
        "The brakes' force at a full brake, 0 to 1e8. Left out: 10000.",
    ),
    field(
        "rolling_resistance",
        "number",
        None,
        "What holds a wheel on the ground back, as a share of the weight, 0 to 1 (0.015 is a \
         car tyre on tarmac). Left out: 0.015.",
    ),
    field(
        "drag",
        "number",
        Some("N/(m/s)^2"),
        "What holds the vehicle back over its speed squared, 0 to 1e4. Left out: 0.5.",
    ),
    field(
        "seats",
        "[{id, role, position, exit, yaw_deg, camera, eye, door, weapons, posture, cushion, feet, clip, hands, steering_wheel, mount, controls}]",
        None,
        "0 to 16. Where characters sit: `id` names the seat to vehicle.enter; `role` is \
         driver, gunner, passenger or a pack's own (passenger), and only a driver's seat \
         drives the vehicle with its occupant's input (sim.input `throttle`, `steer`, `brake`) \
         and takes ai.drive; `position` and `exit` are [x, y, z] in the entity's own frame \
         (where the occupant sits and where it steps out); `yaw_deg` -180 to 180 (0) turns it \
         from the entity's facing; `camera` is what the player seated there sees, in the world \
         camera's format (design/camera.md), its points in the entity's frame; `eye` is [x, y, \
         z] in the entity's frame, where the seated player's eyes are (its first-person camera \
         stands there; left out, a standing eye over `position`); `door` (true) says the seat \
         is entered from outside, through its door at `exit`: the nearest free one with a door \
         is taken, and one without (a gunner's on the roof) from inside, by sim.input's \
         `seat_next`; `posture` (sit) is `sit` or `stand`; `cushion` and `feet` are [x, y, z] \
         in the entity's frame, where the hips' joints rest (above 0 to 1.5 m over the floor) \
         and where the soles do; `clip` (1 to 200 characters) names a clip of the occupant's \
         model that poses it instead of the engine's pose; `hands` {left?, right?} is where \
         its palms go, each {at, on?}: `at` in the entity's frame with every part at rest (at \
         most 4 m from `position`), `on` vehicle (the default), ring, cradle or \
         steering_wheel, the part that carries it; `steering_wheel` {at, axis, turn_deg?, \
         node?} is the wheel's centre, the axis out of it towards the driver, its turn at \
         full lock (0 to 1440 degrees, 360) and the model's node that turns; `mount` is the \
         ring mount the one seated here serves, a gunner's \
         (design/physics.md, *A ring mount*): {ring, cradle, trunnion, muzzle, launcher, \
         ring_axis, traverse, elevation, traverse_deg_s, elevation_deg_s}, the nodes of the \
         model that turn, where the cradle's pivot, the muzzle and (left out: the trunnion's) \
         the ring's axis are in the entity's own frame, a `launcher` \
         block, the ring's sector and the cradle's limits in degrees and their rates in degrees \
         per second; its occupant turns it with its look (sim.input) or vehicle.aim, and fires it \
         with `fire`. Left out: nobody can enter. Not written while empty.",
    ),
    field(
        "enter_reach_m",
        "number",
        Some("m"),
        "How far from a seat a character may be to take it, above 0 to 100. Left out: 3. \
         Only written when set.",
    ),
    field(
        "enter_prompt",
        "string",
        None,
        "What a player beside the vehicle is shown for `interact`, at most 2000 characters. \
         Left out: \"Get in\". Only written when set.",
    ),
    field(
        "wheel_substeps",
        "number",
        None,
        "How many steps the wheels take in each tick of the simulation, 1 to 32: the springs, \
         the dampers and the tyres are stepped this many times between two steps of the body, \
         so a stiffer spring or a heavier wheel can be stable. Left out: 8. Written only when \
         not the default.",
    ),
    field(
        "anti_roll",
        "[{wheels, n_per_m}]",
        None,
        "The anti-roll bars, 0 to 16: `wheels` the places [i, j] of the two wheels of an axle \
         in `wheels`, a wheel on at most one bar; `n_per_m` 0 to 1e8, the force the bar adds to \
         each of its two wheels, in newtons per metre their springs are compressed \
         differently. Left out: none. Not written while empty.",
    ),
    field(
        "drivetrain",
        "{engine: {torque_curve: [{rpm, torque_nm}], idle_rpm?, limiter_rpm?, inertia_kg_m2?, \
        braking_nm?}, clutch: {torque_nm?}, gearbox: {ratios?, reverse?, final_drive?, mode?, \
        shift_up_rpm?, shift_down_rpm?, shift_time_s?}, axles?: [{wheels, differential?}], \
        transfer?}",
        None,
        "The engine behind the wheels with `drive` true, a torque curve over a clutch, a \
         gearbox and differentials (design/vehicle-dynamics.md, *Step 3*); then `engine_force_n` \
         is not read and `throttle` is a share of the curve. `{}` is a small car's: 130 N·m at \
         3000 rpm from an idle of 800 to a limiter of 6500, a flywheel of 0.2 kg·m², 40 N·m of \
         engine braking, a clutch of 300 N·m, five gears (3.5 to 0.8) over a final drive of 3.9, \
         shifting by itself; the driven wheels at the same place along the vehicle on one open \
         axle. An axle's `wheels` are the places of its one or two driven wheels, its \
         `differential` {kind: open, locked or limited_slip, bias_ratio 1 to 20 (2) of a \
         limited-slip one, lockable: `diff_lock` may lock it while driving}; `transfer` is the \
         differential between two axles or more. A manual `mode` shifts with `gear_up` and \
         `gear_down`. Every number is checked, and refused by name. Left out: none, the engine \
         is `engine_force_n`. Written only when given.",
    ),
    field(
        "brakes",
        "{torque_nm?, bias?, front_wheels?, handbrake_wheels?, handbrake_torque_nm?, \
         parking_brake?}",
        None,
        "The brakes as a torque on each wheel (design/vehicle-dynamics.md, *Step 3*); then \
         `brake_force_n` is not read. `torque_nm` 1 to 1e5, a front wheel's at a full brake \
         (900: a small car stops in 0.7 g); `bias` 0.1 to 0.9, the front's share of the whole \
         (0.65), over `front_wheels`, the places [i, j] of the front wheels in `wheels`, or \
         the wheels that steer where none are named; \
         `handbrake_wheels`, the places of the wheels the handbrake holds (left out, the wheels \
         furthest back), each with \
         `handbrake_torque_nm` 0 to 1e5 at a full handbrake (twice the brake's torque). \
         `parking_brake` (left out, true): the vehicle has a parking brake, which comes on \
         when the last driver gets out and holds it where it was left \
         (design/vehicle-dynamics.md, *The parking brake*); false for a trailer. Left out: \
         the brake is `brake_force_n`. Written only when given.",
    ),
    field(
        "steering",
        "{rate_dps, half_rate_mps?, inertia_kg_m2?, damping_nm_s?}",
        None,
        "The steering: how fast the steering wheels move towards the angle asked of them, \
         falling with the speed (design/physics.md, *Vehicles*), and how their tyres bring \
         them back once let go (design/vehicle-dynamics.md, *Step 8*): `rate_dps` 1 to 720, \
         degrees of road wheel per second at a standstill (50 takes a 25-degree lock from the \
         centre in half a second), halved at `half_rate_mps` 0.5 to 100 m/s (10); asked \
         nothing, the wheels come back towards straight by their tyres' self-aligning moment \
         as the vehicle rolls, against `inertia_kg_m2` 0.05 to 1000 (4.29) and `damping_nm_s` 0 \
         to 1e5 newton-metre-seconds (200). Left out: they take the asked angle at once and \
         keep it. Written only when given.",
    ),
    field(
        "tracks",
        "{left: {wheels, length_m?, width_m?, sprocket_radius_m?, peak_friction?, shear_m?, \
relaxation_length_m?}, right: {the same}}",
        None,
        "Two bands under its wheels, a tracked vehicle rather than one on tyres \
(design/vehicle-dynamics.md, *Tracks*): `left` and `right`, each over `wheels`, the places of \
its road wheels in `wheels`, 1 to 32 of them (a road wheel is on one band only and has no \
tyre: it takes the grip of its band). `length_m` 0.2 to 20 (4) and `width_m` 0.05 to 2 (0.4), \
the band on the ground, which puts the vehicle's weight over `2 x length x width` on the \
ground, a third of what a tyre puts; `sprocket_radius_m` 0.02 to 2 (0.25): the sprocket's turn \
lays the band over the ground; `peak_friction` 0.01 to 5 (0.8), the band's grip as a share of \
what it carries; `shear_m` 0.0001 to 0.05 (0.002), how far the band slides before its grip is \
whole; `relaxation_length_m` 0.01 to 5 (0.3), how far it rolls before its shear follows a new \
slip. `steer` is then a skid steer, a speed difference between the bands: the inner band's \
share of the engine falls as `1 - 2 x |steer|`, undriven at half a steer and driven backwards \
from there, so that at full steer the vehicle pivots about its centre; the brakes act on the \
sprockets. vehicle.inspect reads each band (`bands`). Left out: the wheels are on tyres. \
Written only when given.",
    ),
    field(
        "zones",
        "[{name, wheel | box: {at, size} | node, on?, opens?, part?, armour_mm?, faces_mm?, ricochet_deg?, \
health?, torque_at_health?, puncture_below?, leak_kpa_per_s?, capacity_l?, leak_l_per_s?, health_now?, \
fuel_l?, tyre_pressure_kpa?}]",
        None,
        "The vehicle's hit zones, 0 to 32: the parts a round can meet, each with its armour \
and its health (design/physics.md, *Vehicle damage*). `name` is how the events and \
vehicle.repair name it (1 to 64 characters, a lowercase letter, then lowercase letters, \
digits and `_`). A zone is a wheel's tyre (`wheel`: its place in `wheels`) or `box` {at, \
size}: a box in the entity's own frame, `at` its centre and `size` its extent, metres; or \
`node`: a named node of the entity's model (`engine`, or `engine_collider` where the model \
follows the convention of its collision nodes), the box around its triangles as the host \
measured the asset, placed as the model is (a node the asset does not have gives no shape to \
meet). Exactly one of the three. `opens` (a box or a node; since 2026-12-27) makes the zone \
an opening in the wall of the zone it names, one other zone of the vehicle: a windscreen in \
a cab's wall, a port in a gun shield. Where a round crosses a face of that wall at a point that \
lies in the opening (which must stand within 5 cm of the face, flush, a hair proud or sunk in \
it), and the round's own line meets the opening within the wall (no further along its path than \
the slant makes of those 5 cm), the wall's armour is not paid and the opening's own is, once, \
whichever way the round goes, in or out; a round that goes through it goes on into the zone \
whatever its `part`, and an opening shot out is a hole a round goes through for nothing. A \
slanted round that crosses within the footprint and passes a sunk pane beside its edge pays \
the wall, as does a round from the side that meets a side wall beside the pane's thickness. \
Outside the opening the wall is what it was, right up to its edge. Never with `wheel`, never the zone itself, never a zone that \
is an opening itself (a pane in a pane), and never a name more than one zone has; a change \
that renames the wall or takes it away is refused. `on` hangs a box or a node zone under the node of a seat's \
mount it names, its `ring` or its `cradle`: the zone's shape is as the model rests and turns as \
that node does while the mount is served (with the ring's bearing, and with the cradle's \
elevation under `cradle`), so a gunner's shield turns with the mount when it points back; one \
node of one mount of the vehicle, never with `wheel`; left out, the zone is the hull's and does \
not turn. `part` is what it is for: `engine` (no torque at no health), `fuel` (a tank at no health \
leaks `leak_l_per_s` litres per second, 0 to 100, 0.1, of the `capacity_l` litres it starts \
full with, above 0 to 1e5; at 0 the engine gives no torque) or `crew` (a round that goes \
through goes on into the cabin); any other text is a pack's own. `armour_mm` 0 to 1000, \
millimetres of rolled homogeneous armour equivalent (0), on every face `faces_mm` does not \
name: {front, back, left, right, top, bottom} in the entity's own frame (front is -z, right \
+x). A round meets the armour of the face it enters, thicker along its path as the path is \
more oblique (`thickness / cos(angle)`): it goes through what its launcher's card lets at \
its speed (`penetration_mm`), and stops otherwise; below `ricochet_deg` (0 to 90, 20) \
between its path and the surface it bounces off. A round that goes in takes `health` (above \
0 to 1e6, 100) off the zone; at 0 the zone is disabled. A vehicle with zones is not a wall to \
a round: the round meets its zones and passes where there is none. A zone is hurt before it \
is at 0 too (*Partial damage*): an `engine` zone's `torque_at_health`, 1 to 16 points of \
`[health, torque]` as shares 0 to 1 (linear between them, through [1, 1]), makes the engine's \
torque fall with its health, and the tyre of a wheel's zone with `leak_kpa_per_s` (above 0 \
to 1500) loses that many kilopascals a second below `puncture_below` (0 to 1, 1: any loss) of \
its health until it is flat. `health_now` (0 to `health`), a tank's `fuel_l` and a punctured \
tyre's `tyre_pressure_kpa` are what a kept run leaves (`sim.stop` with `keep`), and start the \
zone where they say. Left out: none. Not written while empty.",
    ),
    field(
        "sound",
        "{engine?: {loops: [{rpm, on_load?, off_load?}], level_db?, off_load_level_db?, \
        fade_s?, starter?, starter_level_db?, start_s?, shutdown?, shift?, shift_level_db?, \
        position?, start?, bus?}, cabin?: {lowpass_hz?, volume_db?}, tyres?: [{file, surface?, \
        full_mps?, level_db?, bus?}]}",
        None,
        "How it sounds (design/sound.md, *Engines*): the engine as loops recorded at engine \
        speeds (`rpm`, rising), the two nearest the engine's speed crossfaded with equal \
        power and each pitched by the speed over its own, on load and off load by the load, \
        over `fade_s` (0.2); a `starter`, a `shutdown` and a gear change's `shift` as \
        one-shots; the loops rising under the starter over `start_s` (1); where it sounds \
        from (`position`, metres in the vehicle; [0, 1, 0]); who starts it (`start`: `driver`, \
        the default, or `run`); its `bus` (effects). The `cabin` is what a seat inside hears \
        it through: a low-pass (`lowpass_hz`, 1500) and a volume in decibels (0). The `tyres` \
        are loops by the ground under the wheels (`surface`) and the speed, whole at \
        `full_mps` (15). Every file is a path under assets/ to a .wav or an .ogg. Left out: \
        it does not sound. Written only when given.",
    ),
];

const JOINT_FIELDS: &[Field] = &[
    field(
        "kind",
        "\"fixed\"|\"revolute\"|\"prismatic\"|\"spherical\"|\"distance\"",
        None,
        "Required. What the joint lets the two bodies do: `fixed` nothing (no other field); \
         `revolute` a hinge about `axis`, within `limits_deg` when given, with a `motor` when \
         given; `prismatic` a slider along `axis`, within `limits_m` `[min, max]` in metres \
         when given; `spherical` a ball that turns every way about the anchors, within \
         `cone_deg` (its half-angle, degrees, 0 to 180) of `axis` (left out, the entity's own y) \
         when a cone is given; `distance` the anchors stay `min_m` (metres, left out 0) to \
         `max_m` (metres, required) apart: a rope. A field of another kind is refused.",
    ),
    field(
        "other",
        "id",
        None,
        "The entity whose `body` is the other side, by id. Left out: the world, and \
         `other_anchor` is a point of the world. Not on the entity itself. Written only when \
         set.",
    ),
    field(
        "anchor",
        "[x, y, z]",
        Some("m"),
        "The joint's point in this entity's own frame, metres from its base (a door's hinge: \
         the middle of its bottom edge, on the hinge side). Left out: [0, 0, 0]. Written only \
         when not 0.",
    ),
    field(
        "other_anchor",
        "[x, y, z]",
        Some("m"),
        "The same point in the other entity's own frame, or in the world. Left out: the point \
         that meets `anchor` where the two bodies stand when the simulation makes the joint, \
         so nothing jumps. Written only when set.",
    ),
    field(
        "axis",
        "[x, y, z]",
        None,
        "Of a hinge or a slider (required): a unit vector in the entity's own frame, turned \
         with it. Of a ball joint (optional): the middle of its cone. Written only when set.",
    ),
    field(
        "limits_deg",
        "[min, max]",
        Some("deg"),
        "Of a hinge: how far it turns each way from the pose it was made at, -360 to 360 each, \
         the first above the second. Left out: it turns freely. Written only when set.",
    ),
    field(
        "motor",
        "{target_dps, max_torque_nm}",
        None,
        "Of a hinge: turns the entity toward `target_dps` degrees per second (-2700 to 2700), \
         its relative to what holds it, pulling with at most `max_torque_nm` newton-metres (up \
         to 1e9). Left out: none. Written only when set.",
    ),
    field(
        "actuator",
        "{speed_dps, max_torque_nm, accel_dps2?} | {speed_mps, max_force_n, accel_mps2?}",
        None,
        "Of a hinge (`{speed_dps, max_torque_nm, accel_dps2?}`) or a slider (`{speed_mps, \
         max_force_n, accel_mps2?}`): driven toward a target by input, as a slewing ring or a \
         hydraulic cylinder is, at up to `speed_dps` (2700) or `speed_mps` (50), pushing with \
         at most its torque (1e9 newton-metres) or force (1e8 newtons): it holds its target \
         under less and stalls under more. Its speed ramps at `accel_dps2` (`accel_mps2`; \
         above 0, up to 162000, 3000), up and down alike; left out, it reaches its speed in \
         half a second. Not with `motor`. Left out: none. Written only when set.",
    ),
];

const COLLISION_FIELDS: &[Field] = &[
    field(
        "layer",
        "string",
        None,
        "The collision layer its colliders are on: a name of the world's `physics.layers` \
         (physics.set). Left out: `default`. Written only when set.",
    ),
    field(
        "collides_with",
        "[string]",
        None,
        "The layers its colliders collide with: names of the world's `physics.layers`. Two \
         colliders meet only when each lets the other through. Left out: every layer. `[]`: \
         none (a ghost). Written only when set.",
    ),
];

const DOOR_FIELDS: &[Field] = &[
    field(
        "open",
        "boolean",
        None,
        "Whether the panel stands open (turned `swing_deg` about its hinge) or closed (the \
         entity's pose). A door on its way is the one it goes to. Written only when true.",
    ),
    field(
        "locked",
        "boolean",
        None,
        "Whether only a character holding `key` can open it (a character's interact, a \
         behaviour at the door or door.open with `who`); door.unlock opens it for everyone. \
         Written only when true.",
    ),
    field(
        "open_s",
        "number",
        Some("s"),
        "How long the swing takes, 0.05 to 60. Left out: 1. Written only when not 1.",
    ),
    field(
        "close_after_s",
        "number",
        Some("s"),
        "How long after it stood open the door closes by itself, the same swing back: 0.05 to \
         3600. It never closes on a character standing where the panel sweeps (it waits, and \
         door.inspect says who holds it), nor before a behaviour that opened it on its way has \
         passed it. Left out: it stays open until somebody closes it. Written only when set.",
    ),
    field(
        "swing_deg",
        "number",
        Some("deg"),
        "How far the panel turns from its closed pose, -180 to 180 and never 0: positive \
         into the entity's front (-z) on a left hinge and into its back (+z) on a right hinge, \
         negative the other way. Left out: 90. Written only when not 90.",
    ),
    field(
        "hinge",
        "\"left\"|\"right\"",
        None,
        "The vertical edge of the panel that stays: `left` its -x edge, seen from the entity's \
         own front; `right` its +x edge. Left out: `left`. Written only when `right`.",
    ),
    field(
        "key",
        "id",
        None,
        "The item that unlocks the door while it is locked, by id: an entity with an `item` \
         component, which a character holds when the item is inside a container it holds. Left \
         out: nothing unlocks it but door.unlock. Written only when set.",
    ),
];

const TASK_FIELDS: &[Field] = &[
    field(
        "kind",
        "text",
        None,
        "Required. What work it is: a word of the pack's, 1 to 32 of a-z, 0-9 and _ (dig, \
         haul, rest). A worker takes the task when the kind is among its `jobs`.",
    ),
    field(
        "duration_s",
        "number",
        Some("s"),
        "How long one work takes, 0 to 3600. Default 1.",
    ),
    field(
        "repeat",
        "boolean",
        None,
        "Whether there is work again once one is done. Default false: a worker that finishes \
         the task uses it up until this component changes.",
    ),
    field(
        "slots",
        "number",
        None,
        "How many workers may hold the task at once, 1 to 32. Default 1.",
    ),
];

const WORKER_FIELDS: &[Field] = &[
    field(
        "jobs",
        "[text, ...]",
        None,
        "The kinds of work it takes, each 1 to 32 of a-z, 0-9 and _, at most 16: a worker \
         takes the nearest task whose `kind` is among them that has a slot free. Default [] \
         (it takes none; give them with `worker.set`).",
    ),
    field(
        "reach_m",
        "number",
        Some("m"),
        "How far from a task's position it works from, 0.5 to 5. Default 2.",
    ),
];

const RUNOFF_SOURCE_FIELDS: &[Field] = &[field(
    "rate_m3_per_s",
    "number",
    Some("m3/s"),
    "Required. How much water comes out onto the ground under the entity, above 0 and at \
         most 100: a fire hose gives 0.05, a tank truck emptying 1, a burst main 5. While the \
         world plays the water runs downhill over the terrain, gathers in puddles, soaks in \
         and dries (design/run-water.md).",
)];

const BREAKABLE_FIELDS: &[Field] = &[
    field(
        "count",
        "integer",
        None,
        "How many pieces it breaks into, 1 to 64. Default 8.",
    ),
    field(
        "seed",
        "integer",
        None,
        "The seed the pieces are laid out and their volumes shared out from: the same seed \
         gives the same pieces, to the bit. Default 0.",
    ),
    field(
        "material",
        "text",
        None,
        "The name of a material of the world's `materials` the pieces are made of: each \
         piece gets it as its `material` and weighs its density. Left out, or a material the \
         world does not have: the pieces weigh 500 kg/m3 and name none. Written only when set.",
    ),
];

const KINDS: &[Kind] = &[
    Kind {
        kind: "shape",
        summary: "A simple solid standing on the entity's position (its base is the bottom \
                  centre): box, sphere or cylinder.",
        fields: SHAPE_FIELDS,
        minimal: || json!({"type": "shape", "kind": "box"}),
        example: || json!({"type": "shape", "kind": "box", "size": [2, 1, 1], "color": [0.6, 0.4, 0.2], "solid": true, "visible": false}),
    },
    Kind {
        kind: "plant",
        summary: "A plant grown deterministically by the plant library from its species and \
                  seed.",
        fields: PLANT_FIELDS,
        minimal: || json!({"type": "plant", "species": EXAMPLE_SPECIES}),
        example: || json!({"type": "plant", "species": EXAMPLE_SPECIES, "seed": 3, "growth": 0.8, "leaf_density_per_m": 2.0, "felled": {"direction_deg": 90, "trunk": null, "hinged": false}}),
    },
    Kind {
        kind: "character",
        summary: "A character: a capsule that walks, runs and jumps, driven by input records \
                  (sim.input) while playing.",
        fields: CHARACTER_FIELDS,
        minimal: || {
            serde_json::to_value(Component::Character(Character::default())).unwrap_or(Value::Null)
        },
        example: || json!({"type": "character", "height_m": 1.7, "walk_speed_mps": 1.4, "max_drop_m": 2.5, "can": ["drop", "ladder"], "reach_m": 2, "swim": {"enabled": true, "speed_mps": 1.2, "float_depth_m": 1.4, "breath_s": 40}, "jump": {"coyote_ticks": 8, "rise_gravity_mps2": 28, "fall_gravity_mps2": 20}, "throw": {"max_mass_kg": 20, "min_speed_mps": 5, "max_speed_mps": 18, "charge_s": 1, "up_bias_deg": 10}, "load": {"exclude_tags": ["clothing"], "curve": [{"kg": 0, "speed": 1, "sway": 1, "fatigue": 1}, {"kg": 30, "speed": 0.8, "sway": 1.3, "fatigue": 1.8}]}, "transfers": [{"kind": "move", "item": 7, "to": {"container": 3, "slot": "pouch"}, "done_tick": 120}], "seated": {"vehicle": 12, "seat": "driver"}, "drag": {}, "dragging": 5, "sway": {"stand_mrad": 2, "crouch_mrad": 1.2, "prone_mrad": 0.5, "after_run": 2.5, "fade_s": 10, "moving": 2}, "vault": {"max_height_m": 1.2, "reach_m": 0.7, "room_beyond_m": 1.5}, "collapse": {"style": "clip", "mass_kg": 85, "push": 2}, "lies": {"fall": "fall_left", "on": "side", "at": [0, 0.3, 0.9], "rotation": [0.5, 0.5, 0.5, 0.5], "size": [0.6, 1.8, 0.25]}, "visible": false}),
    },
    Kind {
        kind: "zone",
        summary: "A volume standing on the entity's position that produces `enter` and \
                  `leave` events when characters come in and go out, for triggers.",
        fields: ZONE_FIELDS,
        minimal: || json!({"type": "zone"}),
        example: || json!({"type": "zone", "shape": "circle", "radius_m": 4, "height_m": 3}),
    },
    Kind {
        kind: "interactable",
        summary: "Something a character can interact with (sim.input `interact`): the \
                  nearest one within reach that the character faces gets an `interact` event.",
        fields: INTERACTABLE_FIELDS,
        minimal: || json!({"type": "interactable"}),
        example: || json!({"type": "interactable", "reach_m": 2, "prompt": "Open the gate"}),
    },
    Kind {
        kind: "light",
        summary: "A light at the entity's position (it moves with a character): a point light, \
                  or with cone_deg a spot along its facing. Its strength is intensity_cd (candela, \
                  100 by default) or lumens, never both. The `flashlight` action switches it \
                  while the world plays; a trigger can turn it on and off in the document.",
        fields: LIGHT_FIELDS,
        minimal: || json!({"type": "light"}),
        example: || json!({"type": "light", "color": [1.0, 0.6, 0.2], "lumens": 76, "range_m": 20, "on": false, "cone_deg": 40, "offset_m": [0.1, 1.6, -0.2]}),
    },
    Kind {
        kind: "tags",
        summary: "Free labels that triggers and entity.find filter by.",
        fields: TAGS_FIELDS,
        minimal: || json!({"type": "tags"}),
        example: || json!({"type": "tags", "tags": ["beacon", "team:red"]}),
    },
    Kind {
        kind: "launcher",
        summary: "Something that fires projectiles (a rifle, a bow, a mortar): on a character \
                  while its input holds `fire`, on anything with sim.fire. Projectiles fly with \
                  gravity, G7 drag, air density and wind, and hit terrain, shapes and characters.",
        fields: LAUNCHER_FIELDS,
        minimal: || json!({"type": "launcher"}),
        example: || json!({"type": "launcher", "chamber": true, "reload_empty_s": 2.5, "raise_s": 0.3, "muzzle_velocity_mps": 790, "barrel_m": 0.508, "reference_barrel_m": 0.508, "velocity_per_barrel_m": 300, "mass_kg": 0.0109, "ballistic_coefficient": 200, "dispersion_mrad": 0.3, "rate_s": 1.2, "magazine": 5, "reload_s": 3, "sight_height_m": 0.065, "zero_m": 300, "zeros_m": [100, 300], "fire_modes": ["semi", "auto"], "burst_shots": 3, "diameter_mm": 5.7, "penetrator": 0.6, "tissue_depth_m": 0.25, "penetration_mm": 20, "penetration_ref_mps": 800, "sound_db": 160, "fragmentation": {"reliable_above_mps": 823, "none_below_mps": 762, "after_depth_m": 0.12, "fragments": 4, "point_share": 0.6, "spread_m": 0.07, "fragment_depth_m": 0.08}, "sound_event": "rifle.shot"}),
    },
    Kind {
        kind: "weapons",
        summary: "The weapons a character carries, one of them in its hands: 1 to 8 named slots, \
                  each with its own launcher (the same fields as a `launcher` component), an \
                  optional model and the sockets it is held at and stowed on. `active` is the slot \
                  in the hands. A character has either a `launcher` or `weapons`, never both. On a \
                  character only.",
        fields: WEAPONS_FIELDS,
        minimal: || json!({"type": "weapons", "slots": [{"name": "rifle", "launcher": {}}]}),
        example: || json!({"type": "weapons", "slots": [{"name": "rifle", "launcher": {"muzzle_velocity_mps": 920, "magazine": 30}, "model": "models/rifle.glb", "held_socket": "hands", "stowed_socket": "back"}, {"name": "pistol", "launcher": {"muzzle_velocity_mps": 360, "magazine": 15}, "stowed_socket": "hip"}], "active": 0}),
    },
    Kind {
        kind: "health",
        summary: "What hits take away; at 0 the entity is down (`down` event) and a character \
                  stops, dead at once unless its `incapacitation` block is on: then it is down and \
                  alive on a clock, to be revived.",
        fields: HEALTH_FIELDS,
        minimal: || json!({"type": "health"}),
        example: || json!({"type": "health", "max": 100, "current": 100, "armor": 5, "incapacitation": {"enabled": true, "bleed_out_s": 300, "revive_health": 0.4}}),
    },
    Kind {
        kind: "behaviour",
        summary: "A small state machine for a character: patrol, guard or idle; on seeing an \
                  enemy it reacts and fires, on hearing a shot it searches, then returns (the \
                  engine's own graph, or the one `graph` names, as data). It \
                  writes the same inputs a player does; sim.input takes it over until \
                  sim.release. With the AI numbers (skill, precision, spot_time_s, courage, \
                  cover_search_m, ...) it knows its enemies gradually, settles its aim, feels \
                  near misses, fights from cover or hides in vegetation, and a patrol follows \
                  its alertness (design/ai.md); ai.set sets them, ai.inspect shows what it \
                  knows.",
        fields: BEHAVIOUR_FIELDS,
        minimal: || json!({"type": "behaviour"}),
        example: || json!({"type": "behaviour", "mode": "patrol", "route": [[0, -20], [15, -20]], "path": "nav", "close_behind": true, "team": "red", "reaction_s": 0.8, "skill": 0.7, "precision": 0.8, "spot_time_s": 1.5, "aim_settle_s": 3, "aim_error_mrad": 6, "aim_error_floor_mrad": 2, "courage": 0.6, "cover_search_m": 12, "concealment_weight": 0.4, "calm_s": 20, "alertness": "aware", "wary_at": "safe", "alert_at": "aware", "wary_pace": 0.6, "wary_pause_s": 3, "wary_s": 10, "crouch_when_wary": true, "concealed_fire_range_m": 12, "wounded_below": 0.4, "close_fight_m": 15, "cover_tries": 1, "graph": "behaviour"}),
    },
    Kind {
        kind: "model",
        summary: "A glTF model of a pack (`assets/<asset>`), drawn with its PBR materials and \
                  textures, standing on the entity's position, at the level of detail its \
                  distance asks for and not beyond its draw distance. With `solid` its \
                  bounding box (from the asset, turned by the entity's yaw) blocks characters \
                  like a box.",
        fields: MODEL_FIELDS,
        minimal: || json!({"type": "model", "asset": "models/crate.glb"}),
        example: || json!({"type": "model", "asset": "models/crate.glb", "scale": 1, "solid": true, "collider": "box", "visible": false, "lod_distances_m": [40, 150], "draw_distance_m": 800, "emissive": {"color": [1.0, 0.5, 0.25], "strength": 4}, "wears": [{"mesh": "gear/helmet.glb", "id": "helmet", "slot": "helmet", "layer": 50, "mount": "socket_head", "first_person": "third_only"}]}),
    },
    Kind {
        kind: "road",
        summary: "A road lying on the terrain: a centre line with a width. Its surface is \
                  draped on the terrain's triangles a few centimetres above them, drawn, and \
                  hit by rays and lines of sight (with the road's id); where roads overlap the \
                  higher tier is on top. Characters walk on the terrain beneath it.",
        fields: ROAD_FIELDS,
        minimal: || json!({"type": "road", "points": [[0, 0], [20, 0]]}),
        example: || json!({"type": "road", "points": [[0, 0], [20, 0], [35, 12]], "width_m": 7, "widths_m": [], "color": [0.05, 0.05, 0.055], "lift_m": 0.05, "tier": 0, "ends": "round", "material": {"base": "roads/asphalt.png", "normal": "roads/asphalt_n.jpg", "repeat_m": [4, 7], "tint": [0.9, 0.9, 0.8]}, "wear": {"strength": 0.3, "scale_m": 2}, "flatten": {"shoulder_m": 4}, "ruts": {"depth_m": 0.04, "width_m": 0.5}, "markings": [{"kind": "centre-dashed"}, {"kind": "edge-left"}, {"kind": "edge-right"}]}),
    },
    Kind {
        kind: "water",
        summary: "An area covered by a flat water surface at one level, over an outline of the \
                  ground plane or everywhere (the sea); or, with `river`, a strip of water along \
                  a course whose surface falls from point to point and whose water runs along \
                  it. A character whose feet are under it wades, slower by the depth, and water \
                  deeper than 1.5 m is refused (or swum); rays pass through it and rounds are \
                  slowed in it. A `flow`, or a river's `speed_mps`, makes it carry what is in it: \
                  a swimmer, a wader, a loose body. Drawn as the renderer's water: the sea, each \
                  area as a pond and each river as a strip along its course.",
        fields: WATER_FIELDS,
        minimal: || json!({"type": "water"}),
        example: || json!({"type": "water", "level_m": 0.25, "outline": [[-5, -5], [5, -5], [5, 5], [-5, 5]], "flow": [0.5, 0]}),
    },
    Kind {
        kind: "camera",
        summary: "A fixed camera on the entity's position, looking where the entity faces \
                  (rotation_y_deg), tilted by pitch_deg: view.render takes a picture from it \
                  with {\"camera\": {\"entity\": id or name}}. It is world data, moved and \
                  changed with the entity commands. It changes nothing in the simulation.",
        fields: CAMERA_FIELDS,
        minimal: || json!({"type": "camera"}),
        example: || json!({"type": "camera", "fov_y_deg": 55, "pitch_deg": -12, "exposure": -0.5}),
    },
    Kind {
        kind: "cable",
        summary: "A thin tube hanging between two points (a wire between poles, a service \
                  drop, a rope). Each end is an entity's position plus an offset, so the cable \
                  follows an end's entity that moves. It hangs by sag_m below the line between \
                  its ends, is drawn as a tube, collides with nothing, and no ray hits it.",
        fields: CABLE_FIELDS,
        minimal: || json!({"type": "cable"}),
        example: || json!({"type": "cable", "from_entity": 3, "from": [0, 7, 0], "to_entity": 5, "to": [0, 7, 0], "sag_m": 1.5, "radius_m": 0.02, "color": [0.05, 0.05, 0.05]}),
    },
    Kind {
        kind: "nav_link",
        summary: "An off-mesh link for the navigation mesh: a ladder or a vault between two \
                  points, each on walkable ground, crossed by a character whose `can` names \
                  the kind. Placed on the tile of its start, where it snaps to the ground \
                  within 1 m; the end snaps the same way, and a link that cannot be placed is \
                  listed under `rejected` by nav.links. Its cost on a path is its length times \
                  3 (ladder) or 2 (vault) a metre of walking.",
        fields: NAV_LINK_FIELDS,
        minimal: || json!({"type": "nav_link", "kind": "ladder"}),
        example: || json!({"type": "nav_link", "kind": "ladder", "from": [0, 0, 0], "to": [0, 3, 0], "both_ways": false}),
    },
    Kind {
        kind: "decal",
        summary: "A flat image lying on a surface: a stain, a poster, a bullet pock, a tide \
                  mark repeating along a wall's foot (repeat_m). An image of the pack, size_m \
                  [w, h], centred on the entity's position and facing `normal` (+Y: on the \
                  ground; a wall: facing out of it), following its entity. Drawn lifted off \
                  its surface by what the depth buffer resolves at its distance, as far as a \
                  model of its size (a decal a metre square until 331 m), one draw item per \
                  image and repeat count. It collides with nothing: no ray, line of sight or \
                  projectile hits it, and nothing stands on it.",
        fields: DECAL_FIELDS,
        minimal: || json!({"type": "decal", "image": "decals/dirt.png", "size_m": [2, 1]}),
        example: || json!({"type": "decal", "image": "decals/poster.png", "size_m": [0.6, 0.9], "offset": [0, 1.6, 0.51], "normal": [0, 0, 1], "rotation_deg": 90, "tint": [0.5, 0.25, 1], "opacity": 0.8, "blend": "cutout", "repeat_m": [0.3, 0.45]}),
    },
    Kind {
        kind: "material",
        summary: "What the entity's surfaces are made of where a projectile meets them: its \
                  shape, and its model's collider where a part of the asset names none. It names \
                  an entry of the world's `materials`, which says how hard it is to go through \
                  and whether it bounces a round off at a grazing angle. Without it, and on a \
                  round without a diameter, a surface stops every round.",
        fields: MATERIAL_FIELDS,
        minimal: || json!({"type": "material", "material": "concrete_block"}),
        example: || json!({"type": "material", "material": "concrete_block"}),
    },
    Kind {
        kind: "hit_zones",
        summary: "Where a round hits a character and what a hit costs there: the zones of its \
                  body, capsules along it where its posture puts them, those that differ from \
                  the defaults (head, thorax, abdomen, pelvis, arm_left, arm_right, leg_left, \
                  leg_right). With it, or with `plates`, a round asks which zone it enters and \
                  takes that zone's share of the damage; without both the character is hit as \
                  one volume. On a character only.",
        fields: HIT_ZONES_FIELDS,
        minimal: || json!({"type": "hit_zones"}),
        example: || json!({"type": "hit_zones", "zones": [{"name": "head", "from": 0.84, "to": 1.0, "radius": 0.45, "damage": 5, "down_above_j": 60}, {"name": "leg_right", "from": 0.05, "to": 0.47, "radius": 0.4, "offset": 0.35, "damage": 0.6, "limb": "leg_right", "bone_radius": 0.25, "fracture_above_j": 50, "bleed_ml_per_min": 200}, {"name": "groin", "from": 0.47, "to": 0.50, "radius": 0.5, "junctional": true, "bleed_ml_per_min": 300}]}),
    },
    Kind {
        kind: "plates",
        summary: "The armour a character wears over zones of its body: plates of materials of \
                  the world's `materials`, each with a thickness, on the sides and over the \
                  band of the zone it names. A round meets the plate before the zone under it \
                  and stops in it, goes through it or bounces off it as it would with a wall of \
                  that material; what stops there costs the body a tenth of its damage; where \
                  the plate does not cover (the face under a helmet) the zone takes the round. A \
                  character with plates has hit zones. On a character only.",
        fields: PLATES_FIELDS,
        minimal: || json!({"type": "plates"}),
        example: || json!({"type": "plates", "plates": [{"zone": "thorax", "facing": "front", "material": "sheet_steel", "thickness_m": 0.006}, {"zone": "thorax", "facing": "back", "material": "sheet_steel", "thickness_m": 0.006}, {"zone": "thorax", "facing": ["left", "right"], "material": "sheet_steel", "thickness_m": 0.006}, {"zone": "head", "facing": "front", "material": "sheet_steel", "thickness_m": 0.002, "from": 0.6}, {"zone": "head", "facing": ["back", "left", "right"], "material": "sheet_steel", "thickness_m": 0.002, "from": 0.45}]}),
    },
    Kind {
        kind: "body",
        summary: "A rigid body: while a simulation runs the physics moves the entity's `shape` \
                  (a box, a cylinder, a sphere, or a convex prism without holes) or, without one, \
                  its `model`'s bounding box. It \
                  falls, tumbles, lands and sleeps, and every tick its position and three angles \
                  are written back into the entity. body.add, body.set_velocity, body.impulse and \
                  body.teleport drive it while playing. Not on a character (one stands upright), nor \
                  on any child (a parent moves it). Its children ride with it; below it none \
                  of them may hold a collider or be a character.",
        fields: BODY_FIELDS,
        minimal: || json!({"type": "body"}),
        example: || json!({"type": "body", "mass_kg": 20, "friction": 0.7, "restitution": 0.1, "events": true, "events_above_impulse_ns": 80, "centre_of_mass_offset_m": [0, -0.1, 0], "carry": "two_hands"}),
    },
    Kind {
        kind: "audio_zone",
        summary: "A volume with an environment tag (`street`, `open`, `interior_small`): a \
                  listener inside it hears the layers of a pack's sound event that are tagged \
                  with it (design/sound.md, Zones). A box turned with the entity, or a polygon \
                  on the ground. Where zones overlap the highest priority wins; outside every \
                  zone the world's `audio_environment` names the environment. The simulation \
                  does not read it: no character reacts and no hash moves.",
        fields: AUDIO_ZONE_FIELDS,
        minimal: || json!({"type": "audio_zone", "environment": "street"}),
        example: || json!({"type": "audio_zone", "shape": "polygon", "polygon": [[-6, -8], [6, -8], [6, 8], [-6, 8]], "height_m": 3, "depth_m": 0.2, "environment": "interior_small", "priority": 2}),
    },
    Kind {
        kind: "item",
        summary: "What a thing is as something to carry: its mass and volume, its tags (what a \
                  slot's accept rule matches) and how it stacks. An item definition is a prefab \
                  with this component; an instance differs by overrides. An item is in the world, \
                  or in a slot of a container, where it has no position: it is not drawn, not hit \
                  by rays or projectiles and not found by spatial queries. inventory.spawn, \
                  inventory.move and inventory.get work with items.",
        fields: ITEM_FIELDS,
        minimal: || json!({"type": "item"}),
        example: || json!({"type": "item", "mass_kg": 0.117, "volume_l": 0.25, "tags": ["magazine", "mag.a"], "stack_max": 1, "count": 1, "icon": "ui/icons/mag-a.png", "pickup_prompt": "Take", "hold": {"draw_s": 1.2, "holster_s": 1.0}, "starts_folded": true}),
    },
    Kind {
        kind: "magazine",
        summary: "The ordered rounds of a magazine or a belt, on an item: a run list whose first \
                  entry fires first, at most `capacity` rounds. The mass of its rounds is added \
                  to the item's, from each round's `cartridge_mass_kg` in the ammunition catalog. \
                  Put into the `well` slot of a weapon item, it is the magazine its launcher fires \
                  from: a shot takes the front round and flies with its card.",
        fields: MAGAZINE_FIELDS,
        minimal: || json!({"type": "magazine"}),
        example: || json!({"type": "magazine", "capacity": 30, "rounds": [{"ammo": "ball", "n": 25}, {"ammo": "tracer", "n": 5}], "feed": "belt", "pattern": [{"ammo": "ball", "n": 4}, {"ammo": "tracer", "n": 1}]}),
    },
    Kind {
        kind: "container",
        summary: "Named slots that hold items: a worn vest, a backpack, a crate, a character's \
                  body. Each slot says which items it accepts (by tag), how much it holds in \
                  count, litres and kilograms, and lists the ids of the items in it, which is the \
                  one place an item's position is kept. Containers nest up to 4 deep and never \
                  inside themselves. inventory.get lists one. One with `stock: endless` never \
                  runs out: taking an item out lands a copy and the item stays.",
        fields: CONTAINER_FIELDS,
        minimal: || json!({"type": "container"}),
        example: || json!({"type": "container", "slots": [{"name": "mag_1", "accepts": {"all": ["mag.a"]}, "max_count": 2, "access_s": 0.8}, {"name": "primary", "weapon_key": 1}, {"name": "main", "accepts": {"none": ["worn"]}, "max_volume_l": 25, "max_mass_kg": 20, "access_s": 4, "lootable_slot": true}], "held": "primary", "reload_from": ["mag_1"], "reload_empty": "keep", "lootable": "always", "stock": "endless", "loot_prompt": "Search", "pickup_order": ["main", "mag_1"]}),
    },
    Kind {
        kind: "collision",
        summary: "On which collision layer the entity's colliders are and which layers they \
                  collide with: read for a rigid body (its `shape`, or its `model`'s bounding \
                  box), a solid `shape` or `model`, and the capsule of a `character`. The names \
                  are layers of the world's `physics.layers` (physics.set). Two colliders meet \
                  only when each lets the other through; without the component an entity is on \
                  `default` and collides with every layer. Queries take the same names in \
                  `layers`.",
        fields: COLLISION_FIELDS,
        minimal: || json!({"type": "collision"}),
        example: || json!({"type": "collision", "layer": "props", "collides_with": ["default", "fx"]}),
    },
    Kind {
        kind: "treatment",
        summary: "What treating with an item does: its kind (a tourniquet, a dressing, a splint, \
                  a heal or a revive), the zones of a body it goes on, how long the application takes and \
                  its effect. On an item a pack declares; a character treats with it through the \
                  `treat` of sim.input, naming the item, and one unit is used up when the \
                  application is done. A tourniquet can also be applied by kind alone, in seconds \
                  the game gives. The numbers are the pack's: how fast, how much.",
        fields: TREATMENT_FIELDS,
        minimal: || json!({"type": "treatment", "kind": "heal", "duration_s": 10, "health_per_s": 5}),
        example: || json!({"type": "treatment", "kind": "dressing", "applies_to": ["limb", "junctional", "truncal"], "duration_s": 4, "stop_share": 0.9}),
    },
    Kind {
        kind: "team",
        summary: "A squad that acts together, of one side: a leader, its members by id and a \
                  spacing. Out of contact the followers keep their places in the formation, a \
                  spacing apart, and the leader waits for a follower that falls more than 15 m \
                  behind its place; what one member knows of an enemy is told to the others \
                  after share_delay_s, less share_loss, and a contact event says when the squad \
                  first knows an enemy and a member reports what it sees, again when the \
                  contact changed (report_moved_m, report_every_s, report_down); in contact the \
                  squad bounds, one half from cover to cover while the other holds and fires, \
                  swapping every bound_s. Its entity is the team itself: it collides with \
                  nothing and is drawn nowhere.",
        fields: TEAM_FIELDS,
        minimal: || json!({"type": "team", "members": [3]}),
        example: || json!({"type": "team", "leader": 3, "members": [3, 4, 5, 6], "spacing_m": 4, "share_delay_s": 1, "share_loss": 0.5, "bound_s": 12, "report_moved_m": 25, "report_every_s": 10, "report_down": false, "formation": "wedge"}),
    },
    Kind {
        kind: "joint",
        summary: "A joint holds the entity's `body` to the `body` of `other`, or to the world, \
                  while a simulation runs: made satisfied where the two bodies stand, so a \
                  hinge's angle, a slider's offset and a cone's swing count from that pose. The \
                  entity needs a `body`, and so does `other`. joint.add, joint.set, joint.remove \
                  and joint.inspect drive it while playing; joint.add and joint.set also give \
                  the sound of its actuator (`sound`: the `actuator_sound` component). Taking \
                  the entity or its `other` away takes the joint and that sound along.",
        fields: JOINT_FIELDS,
        minimal: || json!({"type": "joint", "kind": "fixed"}),
        example: || json!({"type": "joint", "kind": "revolute", "anchor": [-0.5, 0.0, 0.0], "axis": [0.0, 1.0, 0.0], "limits_deg": [0.0, 90.0], "motor": {"target_dps": 45.0, "max_torque_nm": 30.0}}),
    },
    Kind {
        kind: "vehicle",
        summary: "A vehicle carries the entity's `body` on wheels that are data, while a \
                  simulation runs: each wheel below its position on a spring and a damper that \
                  push the body, a ray without a tyre, or a wheel of its own mass on a pneumatic \
                  tyre that squashes under its load and grips for it. The entity needs a `body`, \
                  and its shape or model is the chassis. sim.input drives it by its own id with \
                  `throttle`, `steer` and `brake`, or a character seated in a driver's seat \
                  (vehicle.enter, vehicle.exit); with a `drivetrain` the `handbrake`, the \
                  `clutch` pedal and the gearbox's and differentials' buttons as well. A \
                  seat's `mount` is a ring mount its gunner traverses and fires (vehicle.aim). \
                  vehicle.add, vehicle.set, vehicle.remove and \
                  vehicle.inspect drive it while playing. Its `zones` are where a round can \
                  hurt it: each with armour and health; a wheel at no health goes flat, an \
                  engine gives no torque, a tank leaks, and vehicle.repair mends them. Taking \
                  the entity or its body away \
                  takes the vehicle, its seats and its input along.",
        fields: VEHICLE_FIELDS,
        minimal: || json!({"type": "vehicle", "wheels": [{"position": [0.0, 0.0, -1.0]}]}),
        example: || {
            let tyre = json!({"tyre_pressure_kpa": 240.0, "wheel_mass_kg": 30.0, "tyre_width_m": 0.225,
                "tyre_sidewall_m": 0.11, "tyre_damping_n_s_per_m": 200.0, "spring_n_per_m": 36000.0,
                "bump_n_s_per_m": 4000.0, "rebound_n_s_per_m": 5000.0, "travel_m": 0.25,
                "bump_stop_m": 0.05});
            let wheel = |position: [f64; 3], steer: bool, drive: bool| {
                let mut wheel = tyre.clone();
                if let Some(object) = wheel.as_object_mut() {
                    object.insert("position".to_string(), json!(position));
                    object.insert("steer".to_string(), json!(steer));
                    object.insert("drive".to_string(), json!(drive));
                }
                wheel
            };
            json!({"type": "vehicle", "wheels": [
                wheel([-0.8, 0.0, -1.3], true, false),
                wheel([0.8, 0.0, -1.3], true, false),
                wheel([-0.8, 0.0, 1.3], false, true),
                wheel([0.8, 0.0, 1.3], false, true)
            ], "max_steer_deg": 35.0, "engine_force_n": 4000.0, "brake_force_n": 8000.0, "rolling_resistance": 0.02, "drag": 40.0, "wheel_substeps": 12, "anti_roll": [
                {"wheels": [0, 1], "n_per_m": 60000.0}
            ], "seats": [
                {"id": "driver", "role": "driver", "position": [-0.4, 0.1, -0.5], "exit": [-1.6, 0.0, -0.5],
                  "eye": [-0.4, 0.75, -0.6]},
                {"id": "passenger", "position": [0.4, 0.1, -0.5], "exit": [1.6, 0.0, -0.5], "yaw_deg": 15.0},
                {"id": "gunner", "role": "gunner", "position": [0.0, 1.9, 0.3], "exit": [0.0, 1.9, 0.3],
                 "door": false, "camera": {"mode": "first_person"},
                 "mount": {"ring": "ring", "cradle": "cradle", "trunnion": [0.0, 2.3, 0.3],
                           "muzzle": [0.0, 2.35, -0.4],
                           "launcher": {"muzzle_velocity_mps": 850.0, "magazine": 100}}}
            ], "enter_reach_m": 3.5, "enter_prompt": "Board the truck", "drivetrain": {
                "engine": {"torque_curve": [
                    {"rpm": 700, "torque_nm": 260.0}, {"rpm": 1400, "torque_nm": 480.0},
                    {"rpm": 2200, "torque_nm": 520.0}, {"rpm": 3200, "torque_nm": 400.0}],
                    "inertia_kg_m2": 0.6, "braking_nm": 90.0},
                "clutch": {"torque_nm": 650.0},
                "gearbox": {"ratios": [4.2, 2.4, 1.5, 1.0, 0.72], "reverse": 3.8, "final_drive": 4.1,
                    "mode": "manual", "shift_time_s": 0.35},
                "axles": [{"wheels": [2, 3], "differential": {"kind": "limited_slip", "bias_ratio": 2.5, "lockable": true}}]
            }, "brakes": {"torque_nm": 1500.0, "bias": 0.55, "handbrake_wheels": [2, 3],
                "handbrake_torque_nm": 2500.0, "parking_brake": true}, "steering": {"rate_dps": 50.0}, "zones": [
                {"name": "front_left", "wheel": 0, "puncture_below": 0.8, "leak_kpa_per_s": 20.0},
                {"name": "engine", "box": {"at": [0.0, 0.9, -1.6], "size": [1.4, 0.8, 1.0]},
                 "part": "engine", "armour_mm": 6.0, "health": 800.0,
                 "torque_at_health": [[0.0, 0.0], [0.5, 0.6]]},
                {"name": "tank", "box": {"at": [-0.5, 0.7, 1.4], "size": [0.8, 0.6, 0.8]},
                 "part": "fuel", "armour_mm": 6.0, "capacity_l": 95.0, "leak_l_per_s": 0.2},
                {"name": "cabin", "box": {"at": [0.0, 1.2, -0.5], "size": [1.8, 0.9, 1.8]},
                 "part": "crew", "armour_mm": 10.0, "faces_mm": {"front": 12.0},
                 "ricochet_deg": 25.0},
                {"name": "windscreen", "box": {"at": [0.0, 1.35, -1.3915], "size": [1.4, 0.5, 0.017]},
                 "opens": "cabin", "armour_mm": 6.0},
                {"name": "shield", "box": {"at": [0.0, 2.45, -0.25], "size": [1.0, 0.5, 0.04]},
                 "faces_mm": {"front": 6.0}, "on": "ring"}
            ],
            "sound": {"engine": {"loops": [
                {"rpm": 800, "off_load": "assets/sounds/veh/idle_off.wav",
                 "on_load": "assets/sounds/veh/idle_on.wav"},
                {"rpm": 3000, "on_load": "assets/sounds/veh/3000_on.wav"}],
            "starter": "assets/sounds/veh/starter.wav", "shutdown": "assets/sounds/veh/shutdown.wav",
            "shift": "assets/sounds/veh/shift.wav", "position": [0, 1.1, 0]},
            "cabin": {"lowpass_hz": 1500, "volume_db": -3},
            "tyres": [{"file": "assets/sounds/veh/tyres.wav"},
                      {"file": "assets/sounds/veh/tyres_gravel.wav", "surface": "gravel", "full_mps": 12}]}})
        },
    },
    Kind {
        kind: "door",
        summary: "A door is an entity whose solid box `shape` is the panel, standing upright \
                  in its closed pose; the entity's pose is that pose. While a simulation runs \
                  the panel swings about one of its edges over `open_s` seconds when a \
                  character interacts with it, a behaviour reaches it on its route or door.open \
                  asks for it, and stops before a character in its way. Closed, it blocks \
                  walking, rays, lines of sight and shots as its box does; open, it does not \
                  block the doorway. A locked door opens only for a character holding `key`. \
                  door.add, door.set, door.remove, door.open, door.close, door.lock, \
                  door.unlock and door.inspect drive it. An entity with a body, a joint, a \
                  vehicle or a character cannot be a door.",
        fields: DOOR_FIELDS,
        minimal: || json!({"type": "door"}),
        example: || json!({"type": "door", "open": true, "locked": true, "open_s": 0.6, "swing_deg": -90.0, "hinge": "right", "key": 12, "close_after_s": 5}),
    },
    Kind {
        kind: "glow",
        summary: "A quad that glows: a lit window, a lamp, a lit sign, an indicator light \
                  without a model of its own. size_m [w, h], centred on the entity's position \
                  (times its scale, turned as the entity is), showing its front to the entity's \
                  front (-z); two_sided draws it from behind too. One draw item per colour and \
                  strength with an instance per glow, drawn as far as the far plane and casting \
                  no shadow. It collides with nothing: no ray, line of sight or projectile hits \
                  it, and nothing stands on it. It lights nothing around it: that is a `light`; \
                  a whole model glows through the model's `emissive`.",
        fields: GLOW_FIELDS,
        minimal: || json!({"type": "glow"}),
        example: || json!({"type": "glow", "size_m": [1.2, 0.8], "color": [1.0, 0.5, 0.25], "strength": 4, "two_sided": true, "interior": {"depth_m": 5, "seed": 7}, "visible": false}),
    },
    Kind {
        kind: "effect",
        summary: "Particles let out where the entity stands, for as long as it has the \
                  component: a camp fire's smoke, a leaking pipe's spray, steam, a column of \
                  dust. It starts from a preset (smoke, dust, sparks, splash) with the fields \
                  given over it. A decoration the simulation never reads: nothing collides with \
                  it, it is in no state hash, and it is not in a picture unless a host steps the \
                  particles (the window and view.render do, with the renderer's particles). The \
                  particles follow the entity as it moves. For a burst at a moment, effect.burst; \
                  for what a hit or a wheel raises, a material's effect.",
        fields: EFFECT_FIELDS,
        minimal: || json!({"type": "effect"}),
        example: || json!({"type": "effect", "preset": "dust", "per_s": 12, "duration_s": 30, "offset_m": [0, 0.5, 0], "direction": [0, 1, 0], "shape": "cone", "radius_m": 0.3, "box_m": [1, 0.2, 1], "angle_deg": 50, "lifetime_s": [0.8, 1.8], "speed_mps": [1.5, 4.5], "spread_deg": 60, "gravity": -0.12, "drag": 2.2, "wind": 1.0, "size_m": [0.12, 0.7], "color": [[0.6, 0.5, 0.36, 0.55], [1.0, 1.0, 1.0, 0.0]], "spin_degps": 45, "blend": "additive", "sprite": "dot", "lit": false, "seed": 7}),
    },
    Kind {
        kind: "task",
        summary: "Work to do at this entity's place, in its general form (`design/tasks.md`): a \
                  `kind` (a word of the pack's), how long one work takes (`duration_s`), whether \
                  there is work again once one is done (`repeat`) and how many workers may work \
                  on it at once (`slots`). A character with a `worker` component goes to the \
                  nearest task whose kind is among its jobs, and works there; what the work does \
                  is the pack's: scripts on `task_started` and `task_done`. While a simulation \
                  runs, a task that does not repeat is used up once a worker finished it, until \
                  this component changes. It collides with nothing and is drawn nowhere.",
        fields: TASK_FIELDS,
        minimal: || json!({"type": "task", "kind": "dig"}),
        example: || json!({"type": "task", "kind": "dig", "duration_s": 4, "repeat": true, "slots": 2}),
    },
    Kind {
        kind: "worker",
        summary: "A character that does tasks (`design/tasks.md`): each tick it takes the nearest \
                  open task whose `kind` is among its `jobs`, goes there over the navigation mesh \
                  when its behaviour asks for it (straight otherwise), and works within `reach_m` \
                  for the task's duration. Its behaviour's own states do not run while it is a \
                  worker. `task.add` adds a task; `worker.set` makes a character a worker. \
                  Only on a character.",
        fields: WORKER_FIELDS,
        minimal: || json!({"type": "worker"}),
        example: || json!({"type": "worker", "jobs": ["dig", "haul"], "reach_m": 2.5}),
    },
    Kind {
        kind: "sprite",
        summary: "A picture in the world: one frame of a sheet on a quad at the entity's \
                  position, or a flip-book of frames (a character's walk cycle, a flickering \
                  flame). size_m [w, h] before the entity's scale, its pivot at the position, in \
                  the entity's own plane or turned to the eye or the camera. Drawn unlit in its \
                  own colours, sorted back to front and depth-tested. It collides with nothing: \
                  no ray, line of sight or projectile hits it, and nothing stands on it. The sheet \
                  is one of the world's `sheets` (sheet.add). For the ground or the walls of a \
                  level, a `tilemap`.",
        fields: SPRITE_FIELDS,
        minimal: || json!({"type": "sprite", "sheet": "town", "size_m": [1, 1]}),
        example: || json!({"type": "sprite", "sheet": "hero", "frame": 2, "fps": 8.0, "size_m": [0.8, 1.7], "pivot": [0.5, 1.0], "facing": "cylindrical", "tint": [1.0, 0.75, 0.5], "opacity": 0.9, "alpha": "cutout", "filter": "nearest", "flip_x": true, "flip_y": true, "visible": false}),
    },
    Kind {
        kind: "tilemap",
        summary: "A grid of cells, each showing a frame of a sheet: the ground of a level seen \
                  from above, the walls and roofs of a side view, a layer of parallax. The \
                  entity's position is the corner of cell (0, 0); plane `ground` lays the grid \
                  flat (columns to +x, rows to +z) and `wall` stands it upright (rows down), \
                  turned as the entity is and scaled with it. Drawn unlit in its own colours, \
                  one draw item per sheet; a changed cell costs its chunk of cells alone. It \
                  collides with nothing: no ray, line of sight or projectile hits it, and nothing \
                  stands on it (the ground a character walks on is the terrain's; a wall is a \
                  `shape`). tilemap.add, tilemap.update, tilemap.set_cells, tilemap.get and \
                  tilemap.remove drive it; query.tile says which cell a point is on.",
        fields: TILEMAP_FIELDS,
        minimal: || json!({"type": "tilemap", "sheet": "town", "cells": [2, 1], "cell_m": [1, 1], "tiles": [-1, -1]}),
        example: || json!({"type": "tilemap", "sheet": "town", "plane": "wall", "cells": [4, 2], "cell_m": [1.0, 0.5], "tiles": [0, 1, 2, 3, 4, 5, 6, 7], "tint": [0.75, 0.75, 1.0], "opacity": 0.95, "alpha": "cutout", "filter": "nearest", "visible": false}),
    },
    Kind {
        kind: "load",
        summary: "A load of soil the entity carries (`design/soil.md`): how much, of which soil, \
                  and what it weighs. soil.take with `into` fills it and soil.put with `from` \
                  empties it; a load that holds nothing is removed. A rigid body weighs its load, \
                  and what a character carries counts it. On any entity.",
        fields: LOAD_FIELDS,
        minimal: || json!({"type": "load", "volume_m3": 1, "soil": "earth"}),
        example: || json!({"type": "load", "volume_m3": 2.5, "soil": "sand", "mass_kg": 4000.0}),
    },
    Kind {
        kind: "runoff_source",
        summary: "A source of water that runs over the terrain (design/run-water.md): while \
                  the world plays, water comes out of the entity onto the ground under it, \
                  wherever it stands, and runs downhill, gathers in puddles, soaks in and dries. \
                  water.source places one; water.pour puts a volume on the ground at once; \
                  query.water_depth says what stands there.",
        fields: RUNOFF_SOURCE_FIELDS,
        minimal: || json!({"type": "runoff_source", "rate_m3_per_s": 20.0}),
        example: || json!({"type": "runoff_source", "rate_m3_per_s": 0.05}),
    },
    Kind {
        kind: "breakable",
        summary: "What the entity breaks into (design/physics.md, Felling and breaking): when \
                  `entity.break` breaks it, or a hit takes its `health` to 0, the simulation \
                  takes it out of the world and puts `count` cubes in its place as rigid \
                  bodies, laid out and their volumes shared out from `seed` (the same seed gives \
                  the same pieces, to the bit, on every platform), whose volumes add up to the \
                  entity's. The pieces take its colour, and `material` when it is given (each \
                  piece is made of it and weighs its density). The entity needs a `shape` that is \
                  a box, a sphere or a cylinder; not on a character.",
        fields: BREAKABLE_FIELDS,
        minimal: || json!({"type": "breakable"}),
        example: || json!({"type": "breakable", "count": 12, "seed": 4, "material": "granite"}),
    },
    Kind {
        kind: "tool",
        summary: "A bucket, a blade or a body on the entity's rigid body (`design/soil.md`, \
                  *Tools* and *Bodies that carry*): its edge, the two ends of a line in the \
                  entity's own frame. While the world plays, each tick a bucket or a blade cuts \
                  the ground under the edge's way down to the edge, as far as the joints' \
                  drives the body hangs from can push; a bucket keeps what it cuts as its \
                  `load`, up to `capacity_m3`, and lets it go when it tilts past `dump_deg`; a \
                  blade sets what it cuts down ahead of itself; a body cuts nothing: its edge is \
                  its tail, a bucket that dumps over it fills it up to `capacity_m3`, and tipped \
                  past `dump_deg` with the tail down, or pressed toward its tail down a slope \
                  past its soil's angle of repose, it lets its load out through the tail; the \
                  walls of a bucket or a body stand `wall_m` above its floor, and what the load \
                  carries above them spills over the side it presses on most. A \
                  bucket pushed into rock stalls. tool.add adds one, tool.set changes it, \
                  tool.remove takes it off, tool.inspect reads what it met, and its `sound` \
                  block says how it sounds while it works (audio.tool.state; \
                  design/sound.md, *Tools and actuators*). Only on an entity with a `body`.",
        fields: TOOL_FIELDS,
        minimal: || json!({"type": "tool", "edge": [[-0.6, 0, 0.6], [0.6, 0, 0.6]]}),
        example: || json!({"type": "tool", "kind": "blade", "edge": [[-1.2, 0, -0.6], [1.2, 0, -0.6]]}),
    },
    Kind {
        kind: "actuator_sound",
        summary: "How the entity's actuator sounds while the world plays (`design/sound.md`, \
                  *Tools and actuators*): a `loop` by how fast the drive moves over its rated \
                  speed, a `strain` layer by what it carries of its limit toward the stall, and \
                  an `end_stop` clunk as it comes to a limit of its joint at speed. It stands \
                  beside the `joint`, whose `actuator` it sounds: joint.add and joint.set give \
                  it as the joint's `sound`, joint.remove and an actuator taken away take it \
                  along, and audio.actuator.state says what sounds. Only on an entity whose \
                  `joint` has an `actuator`.",
        fields: ACTUATOR_SOUND_FIELDS,
        minimal: || json!({"type": "actuator_sound", "loop": {"file": "assets/sounds/excavator/hydraulics.wav"}}),
        example: || json!({"type": "actuator_sound", "loop": {"file": "assets/sounds/excavator/hydraulics.wav", "bus": "vehicle"}, "strain": {"file": "assets/sounds/excavator/relief.wav", "from": 0.6}, "end_stop": {"file": "assets/sounds/excavator/clunk.wav"}, "fade_s": 0.3}),
    },
];

/// An example of a component, as the catalog lists it.
type Example = fn() -> Value;

/// More examples of a component, by kind: for one whose fields exclude one another, so
/// that no single valid example shows them all (a launcher's `loadout` and `pattern`, a
/// treatment's effect belongs to its kind, a prism's outline and height to its kind), one of
/// each; for a vehicle, whose `tracks` block makes another machine of it than the car on
/// tyres its example shows; and for an item, where what is looked through and what goes off
/// are other things than the magazine of its example. Listed by `component.list` as
/// `examples`, after `example`; nothing for a component that has none.
const MORE_EXAMPLES: &[(&str, &[Example])] = &[
    // A machine gun by its own numbers, with its kick, its bipod and its moving parts; and two
    // by the rounds of a pack's catalog, a `loadout` and a `pattern` excluding one another.
    (
        "launcher",
        &[
            || {
                json!({
                    "type": "launcher", "rate_s": 0.08, "magazine": 100,
                    "fire_modes": ["safe", "auto"], "start_mode": "auto",
                    "recoil": {"up_min_mrad": 1.5, "up_max_mrad": 2.5, "side_mrad": 0.9, "recovery_s": 0.25},
                    "rest": {"stances": ["prone"], "recoil_scale": 0.4, "sway_scale": 0.3},
                    "parts": {
                        "cover": {"node": "port_cover", "states": {"closed": null, "open": "cover_open"}},
                        "bolt": {"node": "bolt", "states": {"home": null, "back": "bolt_hold"}},
                        "selector": {"node": "selector", "at_start": "safe", "states": {"safe": null, "auto": "selector_auto"}},
                    },
                    "ejects": {"node": "case", "socket": "eject_port", "speed_mps": 3, "spread_deg": 8, "spin_rps": 5, "mass_kg": 0.012, "life_s": 20},
                    "drops": {"node": "magazine", "on": "reload_empty", "socket": "magazine_well", "mass_kg": 0.12, "life_s": 60},
                })
            },
            || json!({"type": "launcher", "magazine": 30, "ammo": "ball", "loadout": [{"ammo": "tracer", "n": 3}, {"ammo": "ball", "n": 27}]}),
            || json!({"type": "launcher", "magazine": 100, "ammo": "ball", "pattern": [{"ammo": "ball", "n": 4}, {"ammo": "tracer", "n": 1}]}),
        ],
    ),
    // Binoculars, which one looks through, and a charge that goes off after a throw.
    (
        "item",
        &[
            || {
                json!({
                    "type": "item", "mass_kg": 0.65, "volume_l": 0.9, "tags": ["optic"],
                    "icon": "ui/icons/binoculars.png", "pickup_prompt": "Take",
                    "held_view": {"fov_deg": 8.0, "overlay": "ui/binocular_reticle.png"},
                })
            },
            || {
                json!({
                    "type": "item", "mass_kg": 0.4, "volume_l": 0.2, "tags": ["charge"],
                    "fuze": {"after_s": [4.0, 5.0], "burst": {
                        "pressure": {"charge_kg": 0.2, "end_m": 8},
                        "fragments": {"count": 200, "mass_kg": 0.0005, "speed_mps": 900, "ballistic_coefficient": 12},
                        "effect": "dust",
                        "sound": {"level_db": 160},
                    }},
                })
            },
        ],
    ),
    // A bucket's capacity and dump angle are not a blade's, whose kind is written: one
    // example of each; and a body's tail is neither's. The walls' height is written only
    // where it is set: the body's example sets it.
    (
        "tool",
        &[
            || json!({"type": "tool", "edge": [[-0.6, 0, 0.6], [0.6, 0, 0.6]], "capacity_m3": 0.8, "dump_deg": 95}),
            || json!({"type": "tool", "kind": "body", "edge": [[-1.2, 0.1, 2.8], [1.2, 0.1, 2.8]], "capacity_m3": 4, "wall_m": 1.2}),
            // The sound block is written only where it is set: one of a bucket that sounds.
            || json!({"type": "tool", "edge": [[-0.6, 0, 0.6], [0.6, 0, 0.6]], "sound": {"cut": [{"file": "assets/sounds/excavator/cut_sand.wav", "soil": "sand"}, {"file": "assets/sounds/excavator/cut.wav"}], "dump": {"file": "assets/sounds/excavator/dump.wav"}, "spill": {"file": "assets/sounds/excavator/spill.ogg"}, "scrape": {"file": "assets/sounds/excavator/scrape.wav"}}}),
        ],
    ),
    // A burst is not a standing effect's, but the field is the component's: what a material's
    // effect or effect.burst takes.
    (
        "effect",
        &[|| json!({"type": "effect", "preset": "sparks", "count": 24})],
    ),
    (
        "shape",
        &[
            || {
                json!({
                    "type": "shape",
                    "kind": "prism",
                    "height_m": 3,
                    "outline": [[0.0, 0.0], [8.0, 0.0], [8.0, 6.0], [0.0, 6.0]],
                    "holes": [[[2.0, 2.0], [2.0, 4.0], [6.0, 4.0], [6.0, 2.0]]],
                })
            },
            || {
                json!({
                    "type": "shape",
                    "kind": "prism",
                    "height_m": 3,
                    "base": "terrain",
                    "outline": [[0.0, 0.0], [8.0, 0.0], [8.0, 6.0], [0.0, 6.0]],
                })
            },
        ],
    ),
    (
        "treatment",
        &[
            || json!({"type": "treatment", "kind": "splint", "applies_to": ["limb"], "duration_s": 8, "function_share": 0.5}),
            || json!({"type": "treatment", "kind": "heal", "duration_s": 10, "health_per_s": 5, "blood_ml_per_s": 20, "up_to": 0.75}),
            || json!({"type": "treatment", "kind": "tourniquet", "applies_to": ["limb", "junctional"], "duration_s": 5}),
            || json!({"type": "treatment", "kind": "revive", "duration_s": 6, "revive_health": 0.5}),
        ],
    ),
    (
        "joint",
        &[
            || json!({"type": "joint", "kind": "prismatic", "axis": [0.0, 1.0, 0.0], "limits_m": [0.0, 0.6]}),
            || json!({"type": "joint", "kind": "spherical", "cone_deg": 30.0, "axis": [0.0, 1.0, 0.0]}),
            // A hinge with an actuator, driven toward its target by input: at its speed in
            // half a second, or at the acceleration it is given.
            || json!({"type": "joint", "kind": "revolute", "axis": [0.0, 0.0, 1.0], "limits_deg": [-80.0, 60.0], "actuator": {"speed_dps": 30, "max_torque_nm": 6000}}),
            || json!({"type": "joint", "kind": "revolute", "axis": [0.0, 0.0, 1.0], "actuator": {"speed_dps": 30, "max_torque_nm": 6000, "accel_dps2": 20}}),
            || json!({"type": "joint", "kind": "distance", "min_m": 1.0, "max_m": 2.5}),
        ],
    ),
    // A tracked machine rides two bands: its road wheels are wheels without tyres, each on one
    // band, and it steers by a speed difference between the bands. The example is a car on
    // tyres; this one thirty tonnes on two bands of 4.2 x 0.5 m.
    (
        "vehicle",
        &[|| {
            let wheel = |x: f64, z: f64| json!({"position": [x, 0.0, z], "drive": true});
            json!({
                "type": "vehicle",
                "wheels": [
                    wheel(-1.25, -1.68),
                    wheel(-1.25, -0.84),
                    wheel(-1.25, 0.0),
                    wheel(-1.25, 0.84),
                    wheel(-1.25, 1.68),
                    wheel(1.25, -1.68),
                    wheel(1.25, -0.84),
                    wheel(1.25, 0.0),
                    wheel(1.25, 0.84),
                    wheel(1.25, 1.68)
                ],
                "engine_force_n": 176000,
                "brake_force_n": 235000,
                "tracks": {
                    "left": {"wheels": [0, 1, 2, 3, 4], "length_m": 4.2, "width_m": 0.5,
                             "sprocket_radius_m": 0.3},
                    "right": {"wheels": [5, 6, 7, 8, 9], "length_m": 4.2, "width_m": 0.5,
                              "sprocket_radius_m": 0.3}
                }
            })
        }],
    ),
    // A water is an area or a river: the example shows an area, this one a river that cuts its
    // bed a metre deep into the ground.
    (
        "water",
        &[|| {
            json!({
                "type": "water",
                "river": {
                    "points": [[0.0, 0.0], [40.0, -2.0], [90.0, 4.0]],
                    "levels_m": [0.0, -0.6, -1.5],
                    "width_m": 5.0,
                    "speed_mps": 1.2,
                    "bed": {"depth_m": 1.0, "blend_m": 3.0},
                },
            })
        }],
    ),
];

/// The more examples of the component `kind` ([`MORE_EXAMPLES`]).
fn more_examples(kind: &str) -> &'static [Example] {
    MORE_EXAMPLES
        .iter()
        .find(|(k, _)| *k == kind)
        .map_or(&[], |(_, more)| more)
}

const ITEM_FIELDS: &[Field] = &[
    field(
        "mass_kg",
        "number",
        Some("kg"),
        "The item's own mass per unit, 0 to 10000. What it holds is added (inventory.get). Left \
         out: 0.",
    ),
    field(
        "volume_l",
        "number",
        Some("l"),
        "The space one unit takes in a slot, 0 to 10000; fixed, also when it holds things. Left \
         out: 0.",
    ),
    field(
        "tags",
        "[string]",
        None,
        "Free labels that accept rules match: at most 32, each 1 to 64 characters of a-z, 0-9, \
         `.`, `_` and `-`, each once. Left out: none.",
    ),
    field(
        "stack_max",
        "integer",
        None,
        "1 for a single item; above 1 for what stacks (loose rounds, bandages), at most 100000. \
         Left out: 1.",
    ),
    field(
        "count",
        "integer",
        None,
        "Units this instance is, 1 to `stack_max`; mass and volume are per unit. Left out: 1.",
    ),
    field(
        "pickup_prompt",
        "string|null",
        None,
        "The prompt of this item lying on the ground (\"Take\"): it is interactable without an \
         `interactable` component, and a character within reach picks it up with \
         inventory.pickup. Left out: none.",
    ),
    field(
        "icon",
        "string|null",
        None,
        "A pack image for a HUD or a screen, a relative path; left out or null: none. Written \
         only when set.",
    ),
    field(
        "hold",
        "{draw_s, holster_s}",
        Some("s"),
        "How long it takes to bring it to the hands and to put it away, each 0 to 30 (default \
         0.5): for items a weapon slot holds. Written only when set.",
    ),
    field(
        "starts_folded",
        "boolean|null",
        None,
        "Whether the inventory screen starts with this item's slots folded, when the item is \
         also a container inside one: one row with a count of what it holds, until a press \
         unfolds it (ui.act fold). true: folded; false: its slots show from the start. Left out: \
         true. Written only when set.",
    ),
    field(
        "held_view",
        "{fov_deg | zoom, overlay?, raise_s?, needle?, readouts?, font?}",
        None,
        "A view of its own to look through while the item is in a character's hands (taken \
         from a weapon slot): the data an attachment's held_view takes (attachment.add), with \
         the same checks under item.held_view. The window's raise_held raises it and its \
         compass lies on the map (design/held-weapon.md, Held view). Left out or null: none. \
         Written only when set.",
    ),
    field(
        "fuze",
        "{after_s: [least, most], on_drop?, burst}",
        Some("s"),
        "What goes off a time after the item left a hand by inventory.throw, with on_drop also \
         by a drop: `after_s` from 0 to 3600 seconds, `burst` as burst.set_off takes it \
         (design/burst.md). Only with stack_max 1. Left out: nothing goes off. Written only \
         when set.",
    ),
];

const MAGAZINE_FIELDS: &[Field] = &[
    field(
        "capacity",
        "integer",
        None,
        "How many rounds it holds when full, 1 to 100000. Left out: 30.",
    ),
    field(
        "rounds",
        "[{ammo, n}]",
        None,
        "The rounds in firing order, run-length: the first entry fires first, `ammo` is an id of \
         the pack's ammunition catalog, `n` from 1 to `capacity`; the sum of the `n` is at most \
         `capacity`; `[]` is an empty magazine. Left out: filled from `pattern` when there is \
         one (inventory.spawn writes the expansion into the instance), else empty. Written only \
         when set.",
    ),
    field(
        "feed",
        "\"magazine\"|\"belt\"",
        None,
        "`magazine` or `belt`. Left out: `magazine`. Written only when it is `belt`.",
    ),
    field(
        "pattern",
        "[{ammo, n}]",
        None,
        "A run list repeated to fill `capacity` (a belt of four ball rounds and one tracer \
         repeated), expanded into `rounds` at spawn; `rounds` wins when both are given. Written \
         only when set.",
    ),
];

const CONTAINER_FIELDS: &[Field] = &[
    field(
        "slots",
        "[{name, accepts?, max_count?, max_volume_l?, max_mass_kg?, access_s?, worn?, weapon_key?, \
         hidden?, items?}, ...]",
        None,
        "The named places that hold items, at most 64. Each: `name` (unique in the container, 1 \
         to 64 characters of a-z, 0-9, `.`, `_` and `-`); `accepts`, an accept rule \
         `{all?: [tags], any?: [tags], none?: [tags]}` (the item must have every tag of `all`, at \
         least one of `any` when it lists any, and none of `none`; `{}`, the default, accepts \
         everything); `max_count` (units, a stack counts its `count`), `max_volume_l` (the \
         items' own volumes added, not recursive) and `max_mass_kg` (their carried masses, \
         contents included), each left out for no limit; `access_s` (seconds a character needs \
         to put in or take out one item, default 0); `worn`; `weapon_key` (1 to 8, a weapon \
         slot); `hidden` (a screen leaves it out); `items`, the ids of the items in it in order, \
         which is where an item is (instance data: inventory.move and inventory.spawn write it); \
         `lootable_slot` (true lets another character take from a worn slot of a body that is \
         lootable, default false). Default none.",
    ),
    field(
        "loot_prompt",
        "string|null",
        None,
        "The prompt of a lootable body or crate (\"Search\"): a down character with it, or a \
         container that is lootable now, is interactable without an `interactable` component. \
         Left out: none.",
    ),
    field(
        "pickup_order",
        "[string]",
        None,
        "The slot names inventory.pickup tries, in order, when it is given no `to`; each must be \
         a slot of this container. Left out: the slots in order.",
    ),
    field(
        "held",
        "string|null",
        None,
        "The weapon slot (a slot with a `weapon_key`) whose item is in the hands, by name: held \
         is a state, the item stays in its slot. Left out: empty hands. The simulation sets it \
         when a switch ends. Written only when set.",
    ),
    field(
        "reload_from",
        "[name, ...]",
        None,
        "The slots a reload takes a magazine from, searched in this order: the character's own \
         slot of that name, then those of the items it wears (a vest's pouches). Names, not \
         ids; at most 64, each once. Default none.",
    ),
    field(
        "reload_empty",
        "\"drop\"|\"keep\"",
        None,
        "What a reload does with an empty magazine: `drop` lets it fall (an item on the ground), \
         `keep` puts it away like any other. Written only when it is `keep`. Default `drop`.",
    ),
    field(
        "lootable",
        "\"never\"|\"down\"|\"always\"",
        None,
        "Who may take things out: never, others while the owner is down (the default of a \
         character), always (a crate). Left out: `never` for anything but a character. Written \
         only when set.",
    ),
    field(
        "stock",
        "\"limited\"|\"endless\"",
        None,
        "Whether its stock runs out. `limited`: taking an item out moves it (the default). \
         `endless`: taking an item out lands a copy of it and of everything it holds, every \
         entity under a fresh id, and the item stays in its slot (a supply crate, a shop); a \
         copy is at most 256 entities. A container inside an endless one is endless only if it \
         says so. Left out: `limited`. Written only when it is `endless`.",
    ),
];

const WEAPONS_FIELDS: &[Field] = &[
    field(
        "slots",
        "[{name, launcher, model?, attachments?, held_socket?, stowed_socket?, switch_s?}, ...]",
        None,
        "1 to 8 carried weapons. Each: `name` (1 to 32 characters, unique), `launcher` (a launcher \
         component's fields), `model` (an asset path) with `attachments` (what is mounted on that \
         model's own sockets, as a model component's `attachments`: written only when there is \
         one; picture only), `held_socket` and `stowed_socket` (socket names on the character; a \
         slot held without a `held_socket` is at `hand_r`), `switch_s` (how long drawing it \
         takes, 0.8 by default). Required.",
    ),
    field(
        "active",
        "integer",
        None,
        "The index of the slot in the hands. Left out: 0.",
    ),
];

const HIT_ZONES_FIELDS: &[Field] = &[field(
    "zones",
    "[{name, from, to, radius, offset?, damage?, down_above_j?, down_after_s?, \
     down_after_above_j?, limb?, bone_radius?, fracture_above_j?, bleed_ml_per_min?, \
     bleed_above_j?, junctional?, ischaemia?}, ...]",
    None,
    "The zones that replace a default of the same name or add one, at most 24 beside the \
     eight defaults. Each: `name` (a plain name, at most 32 characters: the events say it and \
     a plate names its zone by it); `from` and `to`, the band of the body's length it covers \
     from the soles (0) to the crown (1), `to` above `from`; `radius` and `offset`, its width \
     and how far its axis is to the body's right, as shares of the body's radius (radius above \
     0; radius plus the offset at most 1); `damage`, what a hit there counts beside \
     `damage_per_joule` (0 to 100, default 1); `down_above_j`, a hit that leaves at least this \
     many joules there downs the character at once; `limb`, `arm_left`, `arm_right`, `leg_left` \
     or `leg_right`: a round that goes through it lowers that limb's function; `bone_radius`, on \
     a limb's zone only, a bone on the zone's axis this wide as a share of the zone's radius \
     (above 0 and at most 1; 0.25 for a femur in a thigh) that a round passing within it breaks: \
     the limb's function is gone at once, and a broken leg keeps the body prone; \
     `fracture_above_j`, the energy the round must still carry when it reaches the bone (default \
     0: any round that reaches it; a pack sets it higher to let pistol rounds leave the bone \
     whole), refused without `bone_radius`; `down_after_s` and `down_after_above_j`, a clock \
     that downs the character so many seconds after a hit that leaves that much there; \
     `bleed_ml_per_min` and `bleed_above_j`, how fast a hit that leaves that much there bleeds \
     (design/ballistics.md, Bodies, A wound's clock and Bleeding); `junctional`, true for a zone \
     of the body's junctions (the groin, the axilla, the neck) that a dressing made for them is \
     for: without a `limb` such a zone is truncal otherwise. Default false; written only when \
     true (design/ballistics.md, Treatment and healing); `ischaemia`, on a zone with a `limb` \
     only, `{suffers_after_s, lost_after_s, reperfusion?: {above_s, worst_at_s, takes}}`: how \
     long the limb is without blood under a \
     tourniquet before it loses function, in a straight line to 0, and before it is lost for \
     good (seconds above 0 and at most a day, the second at least the first). Left out, a \
     limb under a tourniquet loses nothing. `reperfusion`, what taking the tourniquet off \
     costs the body once the limb was long without blood, at once: nothing up to `above_s`, a \
     straight line up to `takes` of its `max` health (above 0 and at most 1) at `worst_at_s` \
     (seconds above 0 and at most a day, at least `above_s`), and no more after; a `reperfused` \
     event says it, and a character that loses its last health to it goes down with the cause \
     `reperfusion` (design/ballistics.md, Reperfusion). Left out, a release costs nothing. \
     Written only when given; refused on a zone without \
     a `limb` (design/ballistics.md, Treatment and healing).",
)];

const TREATMENT_FIELDS: &[Field] = &[
    field(
        "kind",
        "\"tourniquet\"|\"dressing\"|\"splint\"|\"heal\"|\"revive\"",
        None,
        "What it does. A tourniquet stops its zone's bleeding whole and can be taken off; a \
         dressing stops a share of it; a splint raises a limb's function; a heal restores health \
         and blood; a revive stands a character that is down and alive up with a share of its \
         `max` health (design/ballistics.md, Treatment and healing; Down, revive and die).",
    ),
    field(
        "applies_to",
        "[\"limb\" | \"junctional\" | \"truncal\", ...]",
        None,
        "The zones it goes on, each site once: `limb`, a zone with a `limb`; `junctional`, a zone \
         marked `junctional`; `truncal`, a zone without a `limb` that is not junctional. Left out \
         only for a heal or a revive (the whole body). A tourniquet cannot name `truncal`, a splint names \
         `limb` only. Written only when set.",
    ),
    field(
        "duration_s",
        "number",
        Some("s"),
        "How long the application takes, 0 to 600 seconds: whole ticks, rounded up.",
    ),
    field(
        "stop_share",
        "number",
        None,
        "A dressing: the share of what the zone's wounds bleed when it is applied that it stops, \
         above 0 and at most 1 (0.9: a tenth goes on). A wound opened later bleeds in full. \
         Written only when set.",
    ),
    field(
        "function_share",
        "number",
        None,
        "A splint: the share of its function the limb is raised to, above 0 and at most 1; a \
         broken bone included. Written only when set.",
    ),
    field(
        "health_per_s",
        "number",
        Some("1/s"),
        "A heal: the health it restores a second, 0 to 10000. Written only when set.",
    ),
    field(
        "blood_ml_per_s",
        "number",
        Some("mL/s"),
        "A heal: the blood it restores a second, 0 to 1000 millilitres; never beyond what the \
         character lost. Written only when set.",
    ),
    field(
        "up_to",
        "number",
        None,
        "A heal: the share of its `max` health it restores up to, above 0 and at most 1. Left \
         out: 1. Written only when set.",
    ),
    field(
        "revive_health",
        "number",
        None,
        "A revive: the share of the character's `max` health it comes back with, above 0 and at \
         most 1. Left out: the `revive_health` of the character's own `incapacitation` block. \
         Refused on any other kind. Written only when set.",
    ),
];

const PLATES_FIELDS: &[Field] = &[field(
    "plates",
    "[{zone, facing?, material, thickness_m, from?, to?, width_m?, bands?}, ...]",
    Some("m"),
    "The plates worn, at most 16. Each: `zone`, a zone of this character's body by name; \
     `facing`, the sides of the zone it lies on: `front`, `back`, `left`, `right` or `all`, or \
     a list of them such as `[\"left\", \"right\"]` (side plates; `all` alone), default \
     `front`; a point of the zone is on the side its surface faces most (within 45 degrees of \
     that side's axis), so a front plate does not cover the flanks nor side plates the face; \
     `material`, a material of the world's `materials`; \
     `thickness_m`, above 0 and at most 0.2 (a rifle plate is 6 mm of steel or 20 mm of \
     ceramic, a helmet 2 mm of steel); `from` and `to`, the band of the zone it covers as \
     shares of the zone's own band, from its lower end (0) to its upper end (1), `to` above \
     `from` and at most 1: left out, the whole zone. A combat helmet on the default `head` is \
     two plates: `front` from 0.6 (its rim at the brow, 1.70 m on a 1.8 m body: the eyes and the \
     face open) and `[back, left, right]` from 0.45 (the openings of the ears and the occiput). \
     `width_m` (since 2026-12-09), above 0 and at most 2: how wide the plate is across the \
     zone's axis, centred on each side it lies on (a medium SAPI 0.241 on the thorax: 10 cm \
     beside the axis is under it, 15 cm is the open flank); left out, the quadrant of each \
     side; not with `all`. `bands` (since 2026-12-09): a band per side, `{side: {from?, to?}}` \
     for sides the plate lies on (with `all`, any of front, back, left, right), each value left \
     out the plate's own: a high-cut helmet is `all` from 0.6 with `{\"left\": {\"from\": \
     0.8}, \"right\": {\"from\": 0.8}}`, the ears open. \
     Where a plate does not cover, the round meets the zone as if it wore nothing; plates may \
     share a zone (a helmet and a visor below it, from 0.2 to 0.6) \
     (design/ballistics.md, Bodies).",
)];

const SPRITE_FIELDS: &[Field] = &[
    field(
        "sheet",
        "string",
        None,
        "Required. The sheet the frame comes from: a name of the world's `sheets` (sheet.add, \
         sheet.list), 1 to 64 ASCII letters, digits, `-` and `_`, such as \"town\".",
    ),
    field(
        "size_m",
        "[w, h]",
        Some("m"),
        "Required. The quad's width and height in metres, 0.01 to 1000 each, before the \
         entity's scale (its x scale stretches the width, its y scale the height).",
    ),
    field(
        "frame",
        "integer",
        None,
        "The frame shown, 0 to one below the sheet's frame count (a sheet cut into `grid` \
         [columns, rows] holds columns x rows frames, in rows from the top-left); with `fps`, \
         the first of the flip-book. Default 0.",
    ),
    field(
        "fps",
        "number",
        Some("Hz"),
        "A flip-book: frames a second, above 0 and at most 120, from `frame`, looping over \
         the sheet's frames, on the clock of the picture (a window and an offscreen picture at \
         the same time show the same frame; the simulation does not step it). Default 0, a \
         still picture.",
    ),
    field(
        "pivot",
        "[u, v]",
        None,
        "The frame's point that stands at the entity's position, 0 to 1 from the frame's \
         top-left: [0.5, 0.5] its centre, [0.5, 1] its bottom (feet on the ground), [0, 0] its \
         top-left. Default [0.5, 0.5].",
    ),
    field(
        "facing",
        "\"world\" | \"cylindrical\" | \"camera\"",
        None,
        "How it stands: world, fixed in the entity's own x-y plane and turned as the entity is \
         (yaw, pitch and roll; its front to the entity's front, -Z); cylindrical, upright and \
         turned about world up to face the eye (a tree card: the entity's yaw, pitch and roll \
         are not taken, its position and scale are); camera, in the plane of the screen, \
         whatever the camera's roll. Default world.",
    ),
    field(
        "tint",
        "[r, g, b]",
        None,
        "Linear RGB the frame is multiplied with, each channel 0 to 1. Default [1, 1, 1].",
    ),
    field(
        "opacity",
        "number",
        None,
        "How opaque the sprite is, 0 to 1, on top of the frame's own alpha. Default 1.",
    ),
    field(
        "alpha",
        "\"blend\" | \"cutout\"",
        None,
        "blend: blended over what is behind it, soft edges, drawn back to front; cutout: cut \
         below half alpha and drawn whole above it, a hard edge (pixel art, a leaf). Default \
         blend.",
    ),
    field(
        "filter",
        "\"linear\" | \"nearest\"",
        None,
        "How the sheet is sampled: linear, smooth with the image's own mip chain; nearest, the \
         nearest texel, crisp pixel art when it is magnified. Default linear.",
    ),
    field(
        "flip_x",
        "boolean",
        None,
        "The frame mirrored left to right about its pivot. Default false.",
    ),
    field(
        "flip_y",
        "boolean",
        None,
        "The frame mirrored top to bottom about its pivot. Default false.",
    ),
    field(
        "visible",
        "boolean",
        None,
        "Whether the sprite is drawn. Default true; false draws nothing (what entity.set with \
         `visible` changes). Written only when it is false.",
    ),
];

const LOAD_FIELDS: &[Field] = &[
    field(
        "volume_m3",
        "number",
        Some("m3"),
        "Required. How much loose soil the entity holds, above 0 and at most 1e6. A load that \
         holds nothing has no component.",
    ),
    field(
        "soil",
        "string",
        None,
        "Required. The soil, by name: one of earth, topsoil, sand, gravel, clay, snow, or a name \
         the world's `soils` table adds (soil.define).",
    ),
    field(
        "mass_kg",
        "number",
        Some("kg"),
        "What it weighs, above 0. Left out: the soil's density_kg_m3 times volume_m3. A load \
         soil.take filled keeps the mass of what it took, a mix.",
    ),
];

const TOOL_FIELDS: &[Field] = &[
    field(
        "kind",
        "string",
        None,
        "`bucket`, `blade` or `body`. Default bucket. A bucket holds what it cuts and dumps it \
         past `dump_deg`; a blade sets what it cuts down ahead of itself, as a ridge; a body \
         cuts nothing, holds what a bucket dumps over it and tips its load out through its \
         edge past `dump_deg`. Written only when it is not a bucket.",
    ),
    field(
        "edge",
        "[[x, y, z], [x, y, z]]",
        Some("m"),
        "Required. The two ends of the cutting edge (a body's: of its tail), each in metres from \
         the entity's base along its own axes (x right, y up, z back); 0.05 to 16 m apart, such \
         as [[-0.6, 0, 0.6], [0.6, 0, 0.6]] for a 1.2 m bucket whose edge is at the front of \
         its bottom.",
    ),
    field(
        "capacity_m3",
        "number",
        Some("m3"),
        "What a bucket or a body holds, above 0 and at most 1e4. Default 1. Past a bucket's \
         the edge pushes what it cuts ahead, as a blade does; past a body's what is dumped \
         over it falls beside it. Not for a blade. Written only when it is set.",
    ),
    field(
        "dump_deg",
        "number",
        Some("deg"),
        "How far a bucket tilts before it lets its load go, or a body before it tips its load \
         out, in degrees between its own up and the world's: above 0 and at most 180. Default \
         100 for a bucket, 35 for a body. Not for a blade. Written only when it is not the \
         kind's default.",
    ),
    field(
        "wall_m",
        "number",
        Some("m"),
        "How high the walls of a bucket or a body stand above its floor: above 0 and at most \
         20. Default: the height at which they hold `capacity_m3` when the load lies level, \
         over the entity's footprint (its shape's box). What the load carries above the walls \
         is a heap, and it spills over the side it presses on most once the soil's slope that \
         way passes its angle of repose. Not for a blade. Written only when it is set.",
    ),
    field(
        "sound",
        "{cut?, dump?, spill?, scrape?}",
        None,
        "How the tool sounds while the world plays (design/sound.md, *Tools and actuators*; \
         audio.tool.state): `cut` up to 16 of {file, soil?, full_m3s?, level_db?, bus?}, loops \
         of the cutting edge by the soil it meets, heard by the volume cut a second and whole \
         at `full_m3s` (0.5 m3/s), pitched by the soil's resistance to cutting (`level_db` 85); \
         `dump` and `spill`, {file, level_db?, bus?}, sound once as a load leaves and as a heap \
         spills over the walls, by the volume (95 and 90 dB for a cubic metre); `scrape`, {file, \
         level_db?, bus?} (80), as an empty tool comes to ground it does not cut. Every file a \
         path under assets/ to a .wav or an .ogg; every bus effects. Default none: it does not \
         sound. Written only when it is set.",
    ),
];

const ACTUATOR_SOUND_FIELDS: &[Field] = &[
    field(
        "loop",
        "{file, level_db?, bus?}",
        None,
        "The oil through the drive: a loop heard by how fast the actuator moves over its rated \
         speed (whole at it, and pitched by it; whole while it is stalled), at `level_db` at 1 m \
         (85) on `bus` (effects). `file` is required: a path under assets/ to a .wav or an \
         .ogg. Left out: none. Written only when it is set.",
    ),
    field(
        "strain",
        "{file, level_db?, from?, bus?}",
        None,
        "What the drive carries of its limit: a layer heard from `from` (0 to 1 of the limit; \
         0.5) and whole at the stall, at `level_db` at 1 m at the stall (80) on `bus` \
         (effects). `file` is required. Left out: none. Written only when it is set.",
    ),
    field(
        "end_stop",
        "{file, level_db?, bus?}",
        None,
        "A clunk as the drive comes to a limit of its joint at speed: a one-shot at `level_db` \
         at 1 m (95) on `bus` (effects). `file` is required. Left out: none. Written only when \
         it is set.",
    ),
    field(
        "fade_s",
        "number",
        Some("s"),
        "How long the loop and the strain take to follow what the drive does: 0 to 60. Default \
         0.2. Written only when it is set.",
    ),
];

const TILEMAP_FIELDS: &[Field] = &[
    field(
        "sheet",
        "string",
        None,
        "Required. The sheet whose frames are the tiles: a name of the world's `sheets` \
         (sheet.add, sheet.list), its frames by number in rows from the top-left.",
    ),
    field(
        "plane",
        "\"ground\" | \"wall\"",
        None,
        "How the grid lies in the entity's own frame: ground, flat with the columns to +x and \
         the rows to +z (a plan read from above, north up the screen), at the entity's height; \
         wall, upright with the columns to +x and the rows down, facing +z (whoever the entity \
         faces sees it mirrored). Both are turned as the entity is. Default ground.",
    ),
    field(
        "cells",
        "[columns, rows]",
        None,
        "Required. The grid's columns and rows, 1 to 1024 each and at most 262144 cells \
         together. The entity's position is the corner of cell (0, 0).",
    ),
    field(
        "cell_m",
        "[w, h]",
        Some("m"),
        "Required. A cell's width along the columns and height along the rows in metres, 0.01 \
         to 1000 each, before the entity's scale.",
    ),
    field(
        "tiles",
        "[tile, ...]",
        None,
        "Required. The tile of every cell, row-major from cell (0, 0): a frame of the sheet, or \
         -1 for a cell that shows nothing; exactly columns x rows of them. tilemap.set_cells \
         changes them one region at a time.",
    ),
    field(
        "tint",
        "[r, g, b]",
        None,
        "Linear RGB every tile is multiplied with, each channel 0 to 1. Default [1, 1, 1].",
    ),
    field(
        "opacity",
        "number",
        None,
        "How opaque the map is, 0 to 1, on top of the frames' own alpha. Default 1.",
    ),
    field(
        "alpha",
        "\"blend\" | \"cutout\"",
        None,
        "blend: blended over what is behind it, soft edges, drawn back to front; cutout: cut \
         below half alpha and drawn whole above it, a hard edge (pixel art). Default blend.",
    ),
    field(
        "filter",
        "\"linear\" | \"nearest\"",
        None,
        "How the sheet is sampled: linear, smooth with the image's own mip chain; nearest, the \
         nearest texel, crisp pixel art when it is magnified. Default linear.",
    ),
    field(
        "visible",
        "boolean",
        None,
        "Whether the map is drawn. Default true; false draws nothing (what entity.set with \
         `visible` changes). Written only when it is false.",
    ),
];

/// The component with every optional field at its default, as JSON.
fn defaults(kind: &Kind) -> Result<Value, CommandError> {
    let component: Component = serde_json::from_value((kind.minimal)()).map_err(|e| {
        failed(format!(
            "the defaults of the `{}` component could not be read: {e}",
            kind.kind
        ))
    })?;
    serde_json::to_value(component).map_err(failed)
}

fn components_spec() -> CommandSpec {
    spec(
        "component.list",
        "List Components",
        "Describes every component type an entity can carry: its fields with their types, \
         units, defaults (null for a required field) and docs, and an example as entity.add \
         and entity.set_component take it.",
        vec![],
        "{components: [{type, summary, fields: [{name, type, unit, default, doc}], example}]}",
        json!({}),
    )
    .query()
}

fn components(_session: &Session, _p: Params<'_>) -> Result<Value, CommandError> {
    let mut list = Vec::new();
    for kind in KINDS {
        let defaults = defaults(kind)?;
        let fields: Vec<Value> = kind
            .fields
            .iter()
            .map(|f| {
                let required = f.doc.starts_with("Required.");
                let default = if required {
                    Value::Null
                } else {
                    defaults.get(f.name).cloned().unwrap_or(Value::Null)
                };
                json!({"name": f.name, "type": f.ty, "unit": f.unit, "default": default, "doc": f.doc})
            })
            .collect();
        let mut listed = json!({
            "type": kind.kind,
            "summary": kind.summary,
            "fields": fields,
            "example": (kind.example)(),
        });
        let more = more_examples(kind.kind);
        if !more.is_empty()
            && let Value::Object(fields) = &mut listed
        {
            fields.insert(
                "examples".to_owned(),
                Value::Array(more.iter().map(|example| example()).collect()),
            );
        }
        list.push(listed);
    }
    Ok(json!({"components": list}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_documented_fields_are_exactly_the_component_fields() {
        let names: Vec<&str> = KINDS.iter().map(|k| k.kind).collect();
        assert_eq!(names, Component::KINDS);
        for kind in KINDS {
            let d = defaults(kind).unwrap();
            let mut keys: Vec<&str> = d
                .as_object()
                .unwrap()
                .keys()
                .map(String::as_str)
                .filter(|k| *k != "type")
                .collect();
            keys.sort_unstable();
            let mut documented: Vec<&str> = kind.fields.iter().map(|f| f.name).collect();
            documented.sort_unstable();
            // A field the component leaves out when it is not set is not among the
            // defaults: it must then be in the example, which shows every field.
            let unset: Vec<&str> = documented
                .iter()
                .copied()
                .filter(|f| !keys.contains(f))
                .collect();
            let examples: Vec<Value> = std::iter::once((kind.example)())
                .chain(more_examples(kind.kind).iter().map(|example| example()))
                .collect();
            for field in &unset {
                assert!(
                    examples.iter().any(|e| e.get(*field).is_some()),
                    "{}: `{field}` is neither written by default nor in an example",
                    kind.kind
                );
                keys.push(field);
            }
            keys.sort_unstable();
            assert_eq!(keys, documented, "{}", kind.kind);
            // Every example parses; what it sets is written back, and reads the same again.
            for example in examples {
                let parsed: Component = serde_json::from_value(example.clone()).unwrap();
                assert_eq!(parsed.kind(), kind.kind);
                let written = serde_json::to_value(&parsed).unwrap();
                for field in &unset {
                    // (Numbers may come back as 1.0 for 1: what was set is there.)
                    if example.get(*field).is_some() {
                        assert!(written.get(*field).is_some(), "{}.{}", kind.kind, field);
                    }
                }
                let again: Component = serde_json::from_value(written).unwrap();
                assert_eq!(again, parsed, "{}", kind.kind);
            }
        }
    }

    #[test]
    fn the_categories_are_the_library_s() {
        for s in species_list() {
            assert!(CATEGORIES.contains(&s.category.as_str()), "{}", s.category);
        }
    }
}
