//! Surfaces: what a tyre finds on what the world is made of
//! (`docs/design/vehicle-dynamics.md`, *Step 2: grip per surface*).
//!
//! A world's `surfaces` ([`World::surfaces`]) is a table by the name of a material, the names
//! the terrain, a road, an entity's `material` component and the collider nodes of a model
//! give ([`crate::material`]). An entry says how much of a tyre's grip the surface leaves
//! ([`Surface::friction`]) and its rolling resistance, in place of the vehicle's own.
//!
//! The engine knows the surfaces every world has, by name ([`Surface::named`]): a world that
//! says its terrain is `ice` needs no entry for a car to slide on it. An entry of the world's
//! replaces the engine's, so a pack tunes a surface in play. A material of neither says full
//! grip and no rolling resistance of its own, so a world without a table drives as it did.

use crate::error::Ctx;
use crate::limits::{
    MAX_MATERIAL_NAME_CHARS, SURFACE_FRICTION_MAX, SURFACE_ROLLING_RESISTANCE_MAX,
};
use crate::{World, WorldError, material::is_material_name};
use serde::{Deserialize, Serialize};

fn is_full(friction: &f64) -> bool {
    *friction == 1.0
}

/// What a tyre finds on a surface made of one material: how much of its grip the surface
/// leaves, and how hard it is to roll on.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Surface {
    /// The share of a tyre's peak friction the surface leaves it: above 0 and at most
    /// [`SURFACE_FRICTION_MAX`]. Asphalt and concrete, dry: 1; gravel 0.6; grass 0.45; mud and
    /// sand 0.35; packed snow 0.25; ice 0.1. Default 1; written only when it is not 1.
    #[serde(default = "one", skip_serializing_if = "is_full")]
    pub friction: f64,
    /// The surface's rolling resistance, a share of the weight against the way a wheel rolls,
    /// 0 to [`SURFACE_ROLLING_RESISTANCE_MAX`], in place of the vehicle's own
    /// (`rolling_resistance`) for a wheel that stands on it. Asphalt 0.012, gravel 0.025,
    /// grass 0.065, mud and sand 0.2, snow 0.03, ice 0.01. Left out: the vehicle's own. Not
    /// written when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rolling_resistance: Option<f64>,
}

fn one() -> f64 {
    1.0
}

impl Surface {
    /// Full grip, and the vehicle's own rolling resistance: what a material of neither table
    /// gives.
    pub const FULL: Surface = Surface {
        friction: 1.0,
        rolling_resistance: None,
    };

    /// A surface of a share `friction` and no rolling resistance of its own.
    pub const fn grip(friction: f64) -> Surface {
        Surface {
            friction,
            rolling_resistance: None,
        }
    }

    /// The engine's numbers for a surface every world has, by the name of its material
    /// (`vehicle-dynamics-research.md`, *2.7*, after Gillespie 1992, chapter 4, and Wong 2008,
    /// chapter 3): `None` for any other name. Wet asphalt is dry asphalt under rain, which the
    /// simulation reads from the environment ([`crate::environment::Environment::rain`]).
    pub fn named(name: &str) -> Option<Surface> {
        let surface = match name {
            "asphalt" | "concrete" => Surface {
                friction: 1.0,
                rolling_resistance: Some(0.012),
            },
            "gravel" => Surface {
                friction: 0.6,
                rolling_resistance: Some(0.025),
            },
            "grass" => Surface {
                friction: 0.45,
                rolling_resistance: Some(0.065),
            },
            "mud" | "sand" => Surface {
                friction: 0.35,
                rolling_resistance: Some(0.2),
            },
            "snow" => Surface {
                friction: 0.25,
                rolling_resistance: Some(0.03),
            },
            "ice" => Surface {
                friction: 0.1,
                rolling_resistance: Some(0.01),
            },
            _ => return None,
        };
        Some(surface)
    }

    /// The same surface under rain: its friction times `1 - rain * [`RAIN_GRIP_LOSS`]`, its
    /// rolling resistance as it was. `rain` is the environment's, 0 to 1.
    pub fn wet(self, rain: f64) -> Surface {
        let rain = if rain.is_finite() {
            rain.clamp(0.0, 1.0)
        } else {
            0.0
        };
        Surface {
            friction: self.friction * (1.0 - RAIN_GRIP_LOSS * rain),
            rolling_resistance: self.rolling_resistance,
        }
    }

    /// Checks the fields' ranges; `at` is where the surface sits in the document
    /// (`surfaces.ice`), so an error names `surfaces.ice.friction`.
    pub(crate) fn validate(&self, ctx: Ctx, at: &str) -> Result<(), WorldError> {
        if !(self.friction.is_finite()
            && self.friction > 0.0
            && self.friction <= SURFACE_FRICTION_MAX)
        {
            return Err(ctx.invalid(
                format!("{at}.friction"),
                self.friction,
                format!("it must be a finite number above 0 and at most {SURFACE_FRICTION_MAX}"),
            ));
        }
        if let Some(rolling) = self.rolling_resistance {
            ctx.range(
                format!("{at}.rolling_resistance"),
                rolling,
                0.0,
                SURFACE_ROLLING_RESISTANCE_MAX,
                "",
            )?;
        }
        Ok(())
    }
}

/// How much of a surface's grip rain takes at its fullest: wet asphalt keeps 0.7 of dry
/// (0.6 to 0.8 in the research's table).
pub const RAIN_GRIP_LOSS: f64 = 0.3;

impl World {
    /// The surface a tyre finds where the world is made of `material` (`None`: of nothing it
    /// names): the world's `surfaces` entry of that name, else the engine's
    /// ([`Surface::named`]), else [`Surface::FULL`].
    pub fn surface(&self, material: Option<&str>) -> Surface {
        material
            .and_then(|name| {
                self.surfaces
                    .get(name)
                    .copied()
                    .or_else(|| Surface::named(name))
            })
            .unwrap_or(Surface::FULL)
    }

    /// The `surfaces` table: at most [`crate::limits::MAX_SURFACES`], every name a plain
    /// name, every surface's fields in range. A name need not be in `materials`: a surface
    /// is named where a projectile never meets it.
    pub(crate) fn check_surfaces(&self) -> Result<(), WorldError> {
        let ctx = Ctx::WORLD;
        if self.surfaces.len() > crate::limits::MAX_SURFACES {
            return Err(ctx.invalid(
                "surfaces",
                format!("a table of {}", self.surfaces.len()),
                format!(
                    "a world defines at most {} surfaces",
                    crate::limits::MAX_SURFACES
                ),
            ));
        }
        for (name, surface) in &self.surfaces {
            if !is_material_name(name) {
                return Err(ctx.invalid(
                    "surfaces",
                    name,
                    format!(
                        "a surface's name is 1 to {MAX_MATERIAL_NAME_CHARS} ASCII letters, \
                         digits, `-` and `_`, such as \"concrete_block\""
                    ),
                ));
            }
            surface.validate(ctx, &format!("surfaces.{name}"))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_named_surfaces_are_the_research_table_and_any_other_name_is_no_surface() {
        for (name, friction, rolling) in [
            ("asphalt", 1.0, 0.012),
            ("concrete", 1.0, 0.012),
            ("gravel", 0.6, 0.025),
            ("grass", 0.45, 0.065),
            ("mud", 0.35, 0.2),
            ("sand", 0.35, 0.2),
            ("snow", 0.25, 0.03),
            ("ice", 0.1, 0.01),
        ] {
            let surface = Surface::named(name).unwrap();
            assert_eq!(
                (surface.friction, surface.rolling_resistance),
                (friction, Some(rolling)),
                "{name}"
            );
        }
        assert_eq!(Surface::named("Asphalt"), None);
        assert_eq!(Surface::named("steel"), None);
        assert_eq!(Surface::named(""), None);
    }

    fn world(json: &str) -> Result<World, WorldError> {
        let json = if json.is_empty() {
            String::new()
        } else {
            format!(", {json}")
        };
        World::from_json(&format!(
            r#"{{"gamecraft": 1, "name": "T", "seed": 1, "next_entity_id": 1{json}}}"#
        ))
    }

    #[test]
    fn a_world_s_surfaces_are_read_by_name_override_the_engine_s_and_write_only_when_given() {
        let plain = world("").unwrap();
        assert_eq!(plain.surfaces.len(), 0);
        assert!(
            !plain.to_json().unwrap().contains("surfaces"),
            "a world without surfaces writes none"
        );
        assert_eq!(plain.surface(Some("ice")), Surface::named("ice").unwrap());
        assert_eq!(plain.surface(Some("steel")), Surface::FULL);
        assert_eq!(plain.surface(None), Surface::FULL);

        let own = world(
            r#""surfaces": {"ice": {"friction": 0.2}, "steel": {"rolling_resistance": 0.03}}"#,
        )
        .unwrap();
        let ice = own.surface(Some("ice"));
        // The world's entry replaces the engine's whole: its ice rolls as the vehicle says.
        assert_eq!((ice.friction, ice.rolling_resistance), (0.2, None));
        let steel = own.surface(Some("steel"));
        assert_eq!(
            (steel.friction, steel.rolling_resistance),
            (1.0, Some(0.03))
        );
        assert_eq!(
            own.surface(Some("gravel")),
            Surface::named("gravel").unwrap()
        );
        let text = own.to_json().unwrap();
        let written: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(
            written["surfaces"],
            serde_json::json!({"ice": {"friction": 0.2}, "steel": {"rolling_resistance": 0.03}}),
            "{text}"
        );
        assert_eq!(World::from_json(&text).unwrap().surfaces, own.surfaces);
    }

    #[test]
    fn a_surface_out_of_range_or_misnamed_is_refused_by_name() {
        let error = world(r#""surfaces": {"ice": {"friction": 0.0}}"#).unwrap_err();
        let text = error.to_string();
        assert!(
            text.contains("surfaces.ice.friction") && text.contains("0"),
            "{text}"
        );
        let error = world(r#""surfaces": {"mud": {"friction": 6.0}}"#).unwrap_err();
        assert!(
            error.to_string().contains("surfaces.mud.friction"),
            "{error}"
        );
        let error = world(r#""surfaces": {"mud": {"rolling_resistance": 1.5}}"#).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("surfaces.mud.rolling_resistance"),
            "{error}"
        );
        let error = world(r#""surfaces": {"wet mud": {"friction": 0.2}}"#).unwrap_err();
        assert!(error.to_string().contains("surfaces"), "{error}");
        let error = world(r#""surfaces": {"ice": {"grip": 0.2}}"#).unwrap_err();
        assert!(error.to_string().contains("grip"), "{error}");
    }

    #[test]
    fn rain_takes_a_share_of_the_grip_and_leaves_the_rolling_resistance() {
        let ice = Surface::named("ice").unwrap();
        let wet = ice.wet(1.0);
        assert!((wet.friction - 0.07).abs() < 1e-12, "{}", wet.friction);
        assert_eq!(wet.rolling_resistance, Some(0.01));
        assert_eq!(ice.wet(0.0), ice);
        assert_eq!(ice.wet(f64::NAN), ice);
        assert_eq!(ice.wet(5.0), wet);
    }
}
