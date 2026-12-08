//! Water in the picture: the `water` components of a world as VisionCraft's water.
//!
//! Water everywhere is the sea (`visioncraft_render::Sea`, one per scene: the first such area
//! in id order). Every outlined area (a lake, a pond, a river's disc) is a pond: a flat mesh
//! at its level with a water material, one item per area, ranked by VisionCraft against the
//! others and the sea for the planar reflections (`Quality::water_planes`: how many planes get
//! a mirrored pass each frame, the rest reflecting the screen or the sky). What each surface
//! was reflected by is in the statistics ([`crate::WaterStats`]), matched by its item. Where
//! the simulation says there is water and how deep ([`gamecraft_world::water`]) is independent
//! of what is drawn; here an outline is a simple polygon, cut into triangles by ear clipping
//! ([`crate::mesh::water_polygon`]).
//!
//! The sea's waves follow the wind as a fully developed sea does (Pierson-Moskowitz: a
//! significant wave height of 0.21 U²/g for a wind of U m/s), at most sea state 6 (5 m); the
//! peak wavelength is 39 times the height (at most 3 m). A pond's ripples are the renderer's
//! own (the wind's tilt). The colour is open coastal water's deep blue, foam as for the sea
//! state. A sea that flows hands its flow to VisionCraft (`Sea.flow`: drawn as a river); an
//! outlined area that flows is drawn as the pond it is, still: a pond's material has no flow.

use crate::light::wind_towards;
use gamecraft_world::{EntityId, Environment, WaterArea, World, water_areas};
use visioncraft_render as vc;

/// Gravity, m/s2, in the wave formulas.
const GRAVITY_MPS2: f32 = 9.81;
/// The share of the wind's squared speed that is a fully developed sea's significant wave
/// height (Pierson-Moskowitz).
const WAVE_HEIGHT_PER_WIND_SQ: f32 = 0.21;
/// The most significant wave height drawn: WMO sea state 6.
const SEA_STATE_MAX_M: f32 = 5.0;
/// Peak wavelength per metre of wave height: a fully developed sea's is about 39 Hs.
const SEA_WAVELENGTH_PER_HEIGHT: f32 = 39.0;
/// Shortest peak wavelength drawn at sea, metres.
const SEA_WAVELENGTH_MIN_M: f32 = 3.0;
/// Linear RGB of deep water: open coastal water on a clear day (VisionCraft's default).
const DEEP_WATER_COLOR: [f32; 3] = [0.004, 0.026, 0.075];
/// How clear the water is, 0 (murky) to 1 (clear): VisionCraft's turbidity is 1 minus it.
const CLARITY: f32 = 0.75;
/// Foam on the crests and along the shore, 0 to 1.
const FOAM: f32 = 0.5;

/// An outlined area of water, drawn as a pond: one item with a water material.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Pond {
    /// The entity with the `water` component.
    pub entity: EntityId,
    /// Its name.
    pub name: String,
    /// The height of its surface, metres.
    pub level: f64,
    /// Its outline in world axes.
    pub outline: Vec<[f64; 2]>,
}

/// What a world's water becomes in the scene.
pub(crate) struct WaterPlan {
    /// The sea: water everywhere (the first such area in id order); `None` without one.
    pub sea: Option<vc::Sea>,
    /// The sea's entity and name, for the statistics.
    pub sea_of: Option<(EntityId, String)>,
    /// Every outlined area with three points or more, in id order.
    pub ponds: Vec<Pond>,
    /// How many water areas the world holds, drawn or not.
    pub areas: usize,
    /// What is not drawn and why, in one sentence.
    pub problems: Vec<String>,
}

/// The name of an entity in a sentence: `"Name"`, or `entity 12` without a name.
pub(crate) fn named(world: &World, id: EntityId) -> String {
    world
        .entity(id)
        .filter(|e| !e.name.is_empty())
        .map_or_else(|| format!("entity {id}"), |e| format!("\"{}\"", e.name))
}

/// The water of `world`: the sea, a pond per outlined area, and what is not drawn.
pub(crate) fn plan(world: &World, env: &Environment) -> WaterPlan {
    let areas = water_areas(world);
    let sea = areas.iter().find(|a| a.outline.is_empty());
    let mut ponds = Vec::new();
    let mut not_drawn: Vec<String> = Vec::new();
    for area in &areas {
        let named = named(world, area.entity);
        if area.outline.is_empty() {
            if sea.is_some_and(|s| s.entity != area.entity) {
                not_drawn.push(format!(
                    "{named} (a second area of water everywhere: one sea per scene)"
                ));
            }
        } else if area.outline.len() >= 3 {
            ponds.push(Pond {
                entity: area.entity,
                name: world.entity(area.entity).map_or_default(|e| e.name.clone()),
                level: area.level,
                outline: area.outline.clone(),
            });
        } else {
            not_drawn.push(format!(
                "{named} (an outline of fewer than three points covers nothing)"
            ));
        }
    }
    let problems = if not_drawn.is_empty() {
        Vec::new()
    } else {
        vec![format!(
            "{} water {} not drawn: {}",
            not_drawn.len(),
            if not_drawn.len() == 1 {
                "area is"
            } else {
                "areas are"
            },
            not_drawn.join(", ")
        )]
    };
    WaterPlan {
        sea: sea.map(|area| surface(area, env)),
        sea_of: sea.map(|area| {
            (
                area.entity,
                world.entity(area.entity).map_or_default(|e| e.name.clone()),
            )
        }),
        ponds,
        areas: areas.len(),
        problems,
    }
}

/// VisionCraft's material of a pond: flat water, deep coastal colour, as clear as the sea.
pub(crate) fn pond_material() -> vc::Material {
    vc::Material {
        base_color: [
            DEEP_WATER_COLOR[0],
            DEEP_WATER_COLOR[1],
            DEEP_WATER_COLOR[2],
            1.0 - CLARITY,
        ],
        roughness: 0.05,
        surface: vc::Surface::Water,
        ..vc::Material::default()
    }
}

/// VisionCraft's sea: water everywhere, its waves from the wind (Pierson-Moskowitz: a fully
/// developed sea's height for that wind, at most sea state 6), travelling with it. The area's
/// `flow` goes with it as it is, on the world's axes: VisionCraft draws a sea that flows as a
/// river.
fn surface(area: &WaterArea, env: &Environment) -> vc::Sea {
    let wind = if env.wind_speed_mps.is_finite() {
        (env.wind_speed_mps.max(0.0) as f32).min(100.0)
    } else {
        0.0
    };
    let height = (WAVE_HEIGHT_PER_WIND_SQ * wind * wind / GRAVITY_MPS2).min(SEA_STATE_MAX_M);
    let [flow_x, flow_z] = area.flow;
    let [towards_x, _, towards_z] = wind_towards(env.wind_direction_deg);
    vc::Sea {
        level: area.level as f32,
        wave_height_m: height,
        peak_wavelength_m: (SEA_WAVELENGTH_PER_HEIGHT * height).max(SEA_WAVELENGTH_MIN_M),
        direction: [towards_x as f32, towards_z as f32],
        color: DEEP_WATER_COLOR,
        turbidity: 1.0 - CLARITY,
        flow: [flow_x as f32, flow_z as f32],
        foam: FOAM,
        // The sea never freezes (still inland water did, when it was drawn as a sea).
        freezes: false,
        outline: Vec::new(),
        coast: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_world::{Component, EntityDraft, Water};

    fn env(wind: f64, _temperature: f64) -> Environment {
        Environment {
            wind_speed_mps: wind,
            ..Environment::default()
        }
    }

    fn pond(name: &str, level: f64, outline: Vec<[f64; 2]>) -> EntityDraft {
        EntityDraft {
            name: name.into(),
            position: [0.0, level, 0.0],
            components: vec![Component::Water(Water::new(0.0, outline))],
            ..EntityDraft::default()
        }
    }

    #[test]
    fn without_water_nothing_is_drawn() {
        let world = World::new("dry", 1);
        let planned = plan(&world, &env(3.0, 15.0));
        assert!(planned.sea.is_none() && planned.ponds.is_empty());
        assert!(planned.sea_of.is_none() && planned.problems.is_empty());
        assert_eq!(planned.areas, 0);
    }

    #[test]
    fn the_sea_is_water_everywhere_with_waves_from_the_wind() {
        let mut world = World::new("sea", 1);
        let sea = world
            .add_entity(EntityDraft {
                name: "Sea".into(),
                position: [0.0, -2.5, 0.0],
                components: vec![Component::Water(Water::default())],
                ..EntityDraft::default()
            })
            .unwrap();
        let planned = plan(&world, &env(3.0, 15.0));
        let sea_surface = planned.sea.as_ref().expect("a sea");
        assert!(planned.ponds.is_empty() && planned.problems.is_empty());
        assert_eq!(planned.sea_of, Some((sea, "Sea".into())));
        assert_eq!(planned.areas, 1);
        assert!((sea_surface.level + 2.5).abs() < 1e-6);
        assert!(
            (sea_surface.wave_height_m - 0.21 * 9.0 / 9.81).abs() < 1e-6,
            "{}",
            sea_surface.wave_height_m
        );
        assert!((sea_surface.peak_wavelength_m - 39.0 * sea_surface.wave_height_m).abs() < 1e-4);
        assert!(sea_surface.outline.is_empty() && !sea_surface.freezes);
        // A gale is cut at sea state 6; glassy calm keeps 3 m waves of no height; the sea never
        // freezes.
        let gale = plan(&world, &env(30.0, 15.0)).sea.unwrap();
        assert_eq!(gale.wave_height_m, SEA_STATE_MAX_M);
        let calm = plan(&world, &env(0.0, -20.0)).sea.unwrap();
        assert_eq!(
            (calm.wave_height_m, calm.peak_wavelength_m),
            (0.0, SEA_WAVELENGTH_MIN_M)
        );
        assert!(!calm.freezes, "the sea never freezes");
        // Hostile numbers give a sea that can be drawn.
        for env in [
            env(f64::NAN, f64::NAN),
            env(-5.0, f64::MAX),
            env(1e300, 15.0),
        ] {
            let sea = plan(&world, &env).sea.unwrap();
            assert!(
                sea.level.is_finite()
                    && sea.wave_height_m.is_finite()
                    && sea.peak_wavelength_m.is_finite()
                    && sea.direction.iter().all(|c| c.is_finite()),
                "{sea:?}"
            );
        }
    }

    #[test]
    fn every_outlined_area_is_a_pond_in_id_order_whatever_its_level() {
        let mut world = World::new("lakes", 1);
        let small = vec![[-2.0, -2.0], [2.0, -2.0], [2.0, 2.0], [-2.0, 2.0]];
        let large = vec![[-10.0, -10.0], [10.0, -10.0], [10.0, 10.0], [-10.0, 10.0]];
        world
            .add_entity(pond("Small pond", 12.0, small.clone()))
            .unwrap();
        let big = world.add_entity(pond("Lake", 3.0, large.clone())).unwrap();
        world
            .add_entity(pond("Lake twin", 4.0, large.clone()))
            .unwrap();
        // A turned, scaled entity: the outline is in world axes, as the simulation sees it.
        let mut turned = pond(
            "Turned pool",
            5.0,
            vec![[-1.0, -4.0], [1.0, -4.0], [1.0, 4.0], [-1.0, 4.0]],
        );
        turned.position = [100.0, 5.0, -50.0];
        turned.rotation_y_deg = 90.0;
        world.add_entity(turned).unwrap();
        let planned = plan(&world, &env(10.0, -5.0));
        assert!(planned.sea.is_none() && planned.problems.is_empty());
        assert_eq!(planned.areas, 4);
        let names: Vec<&str> = planned.ponds.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Small pond", "Lake", "Lake twin", "Turned pool"]);
        let levels: Vec<f64> = planned.ponds.iter().map(|p| p.level).collect();
        assert_eq!(levels, [12.0, 3.0, 4.0, 5.0]);
        assert_eq!(planned.ponds[1].entity, big);
        // The turned pool's outline followed its entity: 4 m along x became 4 m along z.
        let pool = planned.ponds.last().unwrap();
        let (xs, zs): (Vec<f64>, Vec<f64>) = pool.outline.iter().map(|p| (p[0], p[1])).unzip();
        assert!((xs.iter().cloned().fold(f64::MAX, f64::min) - 96.0).abs() < 1e-9);
        assert!((zs.iter().cloned().fold(f64::MAX, f64::min) - (-51.0)).abs() < 1e-9);
        // A sea among them comes first, as the sea; the ponds stay.
        let sea = world.add_entity(pond("Sea", 0.0, Vec::new())).unwrap();
        let planned = plan(&world, &env(1.0, 15.0));
        assert_eq!(planned.sea_of, Some((sea, "Sea".into())));
        assert_eq!(planned.ponds.len(), 4);
        assert!(planned.problems.is_empty());
    }

    #[test]
    fn what_is_not_drawn_is_said_in_one_line() {
        // The world refuses an outline of fewer than three points, so only a second area of
        // water everywhere can be left out (one sea per scene).
        let mut world = World::new("odd", 1);
        world.add_entity(pond("Sea", 0.0, Vec::new())).unwrap();
        let mut nameless = pond("", 1.0, Vec::new());
        nameless.name.clear();
        let other = world.add_entity(nameless).unwrap();
        let planned = plan(&world, &env(1.0, 15.0));
        assert!(planned.sea.is_some() && planned.ponds.is_empty());
        assert_eq!(planned.areas, 2);
        assert_eq!(planned.problems.len(), 1, "{:?}", planned.problems);
        assert_eq!(
            planned.problems[0],
            format!(
                "1 water area is not drawn: entity {other} (a second area of water everywhere: \
                 one sea per scene)"
            )
        );
        // A pond's material is VisionCraft's water, as clear as the sea.
        let material = pond_material();
        assert_eq!(material.surface, vc::Surface::Water);
        assert!((material.base_color[3] - (1.0 - CLARITY)).abs() < 1e-6);
    }

    #[test]
    fn a_flowing_sea_hands_its_flow_to_visioncraft_and_a_still_one_carries_none() {
        let mut world = World::new("current", 1);
        world
            .add_entity(EntityDraft {
                name: "Sea".into(),
                position: [0.0, -1.0, 0.0],
                components: vec![Component::Water(Water::default().with_flow([1.2, -0.5]))],
                ..EntityDraft::default()
            })
            .unwrap();
        let [fx, fz] = plan(&world, &env(3.0, 15.0)).sea.unwrap().flow;
        assert!(
            (fx - 1.2).abs() < 1e-6 && (fz + 0.5).abs() < 1e-6,
            "{fx} {fz}"
        );
        // An outlined area that flows is a pond: flat and still, as VisionCraft draws a pond.
        let mut river = pond(
            "River",
            0.0,
            vec![[-40.0, -2.0], [40.0, -2.0], [40.0, 2.0], [-40.0, 2.0]],
        );
        river.components = vec![Component::Water(
            Water::new(
                0.0,
                vec![[-40.0, -2.0], [40.0, -2.0], [40.0, 2.0], [-40.0, 2.0]],
            )
            .with_flow([1.0, 0.0]),
        )];
        world.add_entity(river).unwrap();
        let planned = plan(&world, &env(3.0, 15.0));
        assert_eq!(planned.ponds.len(), 1, "{:?}", planned.problems);
        assert!(planned.problems.is_empty());
        // Still water is passed on as no flow at all.
        let mut still = World::new("still", 1);
        still.add_entity(pond("Sea", 0.0, Vec::new())).unwrap();
        assert_eq!(plan(&still, &env(3.0, 15.0)).sea.unwrap().flow, [0.0; 2]);
    }
}
