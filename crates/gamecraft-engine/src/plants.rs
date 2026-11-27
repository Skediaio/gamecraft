//! The plant library: VisionCraft's built-in species, behind GameCraft's own types.
//!
//! This is the only module that uses `visioncraft-flora` (AGENTS.md rule 13): no VisionCraft
//! type leaves it.

use visioncraft_flora::{Category, Form, Species, species};

/// One species of the plant library.
#[derive(Clone, Debug, PartialEq)]
pub struct SpeciesInfo {
    /// The id a `plant` component names (`quercus-robur`).
    pub id: String,
    /// The English common name (`English oak`).
    pub common_name: String,
    /// The botanical name (`Quercus robur`).
    pub botanical_name: String,
    /// `tree`, `conifer`, `palm`, `shrub`, `hedge`, `perennial`, `fern`, `grass`,
    /// `ground_cover` or `climber`.
    pub category: String,
    /// Height of a mature plant, metres.
    pub mature_height_m: f64,
    /// Width of a mature plant, metres.
    pub mature_width_m: f64,
    /// Whether it keeps its leaves in winter.
    pub evergreen: bool,
}

/// The trunk of a species as a ray hits it ([`trunk`]): an upright cylinder of `radius_m`
/// about the plant's position, from the ground to `height_m`, for a mature plant (the plant's
/// growth and the entity's scale are applied by the caller).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Trunk {
    /// Radius at the base, metres.
    pub radius_m: f64,
    /// Height of the trunk, metres.
    pub height_m: f64,
}

/// The trunk of the species `id`, from the species' own parameters where it has one: a
/// single-stemmed tree's stem, as wide at the base as its trunk radius ratio says and up to
/// its crown base (where the lowest limbs leave it, at most 0.6 of the height); a conifer's,
/// the same up to its lowest whorl; a palm's, `trunk_radius_m` wide and up to its crown (as
/// its generator places it: the height minus the reach of the upright fronds, at least 0.3 of
/// the height). `None` for a plant without a trunk of its own: a shrub of several stems,
/// grass, a hedge, a climber, a perennial. A ray then hits the cylinder around the whole
/// plant instead ([`crate::geometry_cmds::plant_cylinder`]).
pub fn trunk(id: &str) -> Option<Trunk> {
    let s = Species::by_id(id)?;
    let h = f64::from(s.mature_height_m);
    let valid = |t: Trunk| {
        (t.radius_m.is_finite() && t.height_m.is_finite() && t.radius_m > 0.0 && t.height_m > 0.0)
            .then_some(t)
    };
    match &s.params.form {
        Form::Branching(b) if b.stems == 1 => valid(Trunk {
            radius_m: h * f64::from(b.trunk_radius_ratio),
            height_m: (h * f64::from(b.crown_base)).min(0.6 * h),
        }),
        Form::Conifer(k) => valid(Trunk {
            radius_m: h * f64::from(k.trunk_radius_ratio),
            height_m: h * f64::from(k.crown_base),
        }),
        Form::Palm(p) => {
            let crown_reach = 0.75 * f64::from(p.blade_m + p.petiole_m);
            valid(Trunk {
                radius_m: f64::from(p.trunk_radius_m),
                height_m: (h - crown_reach).max(0.3 * h),
            })
        }
        _ => None,
    }
}

fn category_name(c: Category) -> &'static str {
    match c {
        Category::Tree => "tree",
        Category::Conifer => "conifer",
        Category::Palm => "palm",
        Category::Shrub => "shrub",
        Category::Hedge => "hedge",
        Category::Perennial => "perennial",
        Category::Fern => "fern",
        Category::Grass => "grass",
        Category::GroundCover => "ground_cover",
        Category::Climber => "climber",
    }
}

fn info(s: &Species) -> SpeciesInfo {
    SpeciesInfo {
        id: s.id.to_string(),
        common_name: s.common_name.to_string(),
        botanical_name: s.botanical_name.to_string(),
        category: category_name(s.category).to_string(),
        mature_height_m: f64::from(s.mature_height_m),
        mature_width_m: f64::from(s.mature_width_m),
        evergreen: s.evergreen,
    }
}

/// Every species of the library, in the library's order.
pub fn species_list() -> Vec<SpeciesInfo> {
    species().iter().map(info).collect()
}

/// The species `id` (exact match); `None` when the library does not know it.
pub fn species_info(id: &str) -> Option<SpeciesInfo> {
    Species::by_id(id).map(info)
}

/// The mature size of every species, by id: `[width, height]` in metres. What the engine hands
/// a world as derived data ([`gamecraft_world::World::set_plant_sizes`]) for a ray that hits
/// plants and for the spatial index.
pub fn mature_sizes() -> std::collections::BTreeMap<String, [f64; 2]> {
    species()
        .iter()
        .map(|s| {
            (
                s.id.to_string(),
                [f64::from(s.mature_width_m), f64::from(s.mature_height_m)],
            )
        })
        .collect()
}

/// Whether `id` is a species of the library (exact match).
pub fn species_exists(id: &str) -> bool {
    Species::by_id(id).is_some()
}

/// The species id with the smallest edit distance to `id` (ignoring case); `None` only when
/// the library is empty.
pub fn nearest_species(id: &str) -> Option<String> {
    let wanted: String = id.to_lowercase().chars().take(100).collect();
    species()
        .iter()
        .map(|s| (crate::spec::edit_distance(&wanted, s.id), s.id))
        .min_by_key(|(d, _)| *d)
        .map(|(_, id)| id.to_string())
}
