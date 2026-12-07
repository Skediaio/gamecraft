//! The glow component: an emissive quad of its own (the `glow` component), for a lit window, a
//! lamp, a sign or an indicator light that is no model.
//!
//! **The recipe** is a size, a colour and a strength: `size_m` `[w, h]` is the quad in metres,
//! centred on the entity's position (times its scale, turned as the entity is) and facing the
//! entity's front (-Z), `color` its linear RGB and `strength` how brightly it glows, in the
//! units of a model's `emissive` (`model::Emissive`: a colour of 1 at strength 1 is a surface
//! of 1000 cd/m2, a lit window a few units, a lamp tens); `two_sided` draws it from behind
//! too. With `interior` the pane shows a room behind it ([`Interior`]: how deep, and a seed
//! that varies the room), lit by the glow's own colour and strength. Nothing else is stored.
//!
//! **A glow is decoration.** It takes no part in the simulation: nothing collides with it, no
//! ray, line of sight or projectile hits it, and nothing stands on it, so a world simulates the
//! same with glows as without (the state hash is the hash of the world's text, so a glow moves
//! it as a decal does; a world without glows keeps its hash). It follows its entity as a
//! shape does. To light what stands around it there is a `light` component; to make a whole model
//! glow there is the `model` component's `emissive`.
//!
//! How it is drawn (a quad with an emissive material, one draw item per material with an
//! instance per glow; a room behind the pane where the renderer offers one, else the plain
//! pane and a problem line) is the renderer's, in `gamecraft-render`.

use crate::WorldError;
use crate::error::Ctx;
use crate::limits::{
    GLOW_COLOR_DEFAULT, GLOW_INTERIOR_DEPTH_DEFAULT_M, GLOW_INTERIOR_DEPTH_MAX_M,
    GLOW_INTERIOR_DEPTH_MIN_M, GLOW_INTERIOR_SEED_DEFAULT, GLOW_SIZE_DEFAULT_M, GLOW_SIZE_MAX_M,
    GLOW_SIZE_MIN_M, GLOW_STRENGTH_DEFAULT, GLOW_STRENGTH_MAX,
};
use serde::{Deserialize, Serialize};

fn default_size() -> [f64; 2] {
    GLOW_SIZE_DEFAULT_M
}

fn default_color() -> [f32; 3] {
    GLOW_COLOR_DEFAULT
}

fn default_strength() -> f64 {
    GLOW_STRENGTH_DEFAULT
}

fn default_two_sided() -> bool {
    false
}

/// Bit equality, so that every other value, -0 included, is written and reads back the same.
fn is_default_size(v: &[f64; 2]) -> bool {
    v.iter()
        .zip(&GLOW_SIZE_DEFAULT_M)
        .all(|(x, y)| x.to_bits() == y.to_bits())
}

fn is_default_color(v: &[f32; 3]) -> bool {
    v.iter()
        .zip(&GLOW_COLOR_DEFAULT)
        .all(|(x, y)| x.to_bits() == y.to_bits())
}

fn is_default_strength(v: &f64) -> bool {
    v.to_bits() == GLOW_STRENGTH_DEFAULT.to_bits()
}

fn is_false(v: &bool) -> bool {
    !*v
}

fn default_depth() -> f64 {
    GLOW_INTERIOR_DEPTH_DEFAULT_M
}

fn default_seed() -> u64 {
    GLOW_INTERIOR_SEED_DEFAULT
}

fn is_default_depth(v: &f64) -> bool {
    v.to_bits() == GLOW_INTERIOR_DEPTH_DEFAULT_M.to_bits()
}

fn is_default_seed(v: &u64) -> bool {
    *v == GLOW_INTERIOR_SEED_DEFAULT
}

/// A room behind the pane of a [`Glow`]: what the pane shows besides its own light, so that a
/// lit window reads as a room behind glass and not as a flat bright pane. No room is modelled:
/// the renderer casts the eye's ray through the pane into a box as wide and high as the pane
/// and `depth_m` deep, and colours the pixel by the wall, floor or ceiling the ray meets.
/// `seed` varies the room from pane to pane (the tint of its walls, whether its lamp is lit
/// and how bright) and is the same room for the same seed; the glow's own `color` and
/// `strength` are the room's light. It is data only: the simulation never reads it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Interior {
    /// How deep the room behind the pane is, in metres, 0.1 to 100: a niche, a room of a
    /// house, a hall. Default 4; written only when it is not that.
    #[serde(default = "default_depth", skip_serializing_if = "is_default_depth")]
    pub depth_m: f64,
    /// Which room it is: any whole number from 0 on, the same room for the same seed (the
    /// walls' tint, a lit or a dark room, the lamp's brightness). Default 0; written only when
    /// it is not that.
    #[serde(default = "default_seed", skip_serializing_if = "is_default_seed")]
    pub seed: u64,
}

impl Default for Interior {
    /// A room 4 m deep, seed 0.
    fn default() -> Self {
        Interior {
            depth_m: default_depth(),
            seed: default_seed(),
        }
    }
}

impl Interior {
    /// A room `depth_m` metres deep, varied by `seed`.
    pub fn new(depth_m: f64, seed: u64) -> Interior {
        Interior { depth_m, seed }
    }
}

/// A quad that glows: a lit window behind the glass, a lamp, a lit sign, an indicator light,
/// without a model of its own. `size_m` `[w, h]` is its width and height in metres, before the
/// entity's scale; it is centred on the entity's position, in the entity's own x-y plane,
/// turned as the entity is (yaw, pitch and roll), and shows its front to the entity's front
/// (-Z): whoever the entity faces sees it. With `two_sided` it shows its back too. With
/// `interior` it shows a room behind it ([`Interior`]). It collides with nothing and is hit by
/// no ray. Its strength is a model's `emissive` strength ([`crate::Emissive`]): a colour of 1
/// at 1 is a surface of 1000 cd/m2.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Glow {
    /// The quad's width and height in metres, 0.01 to 1000 each, before the entity's scale.
    /// Default `[1, 1]`; written only when it is not that.
    #[serde(default = "default_size", skip_serializing_if = "is_default_size")]
    pub size_m: [f64; 2],
    /// Linear RGB, each channel 0 to 1. Default a warm white `[1, 0.85, 0.6]`; written only
    /// when it is not that.
    #[serde(default = "default_color", skip_serializing_if = "is_default_color")]
    pub color: [f32; 3],
    /// How strongly it glows, 0 to 1000: a colour of 1 at 1 is a surface of 1000 cd/m2, so a
    /// lit window is a few units and a lamp tens. Default 3; written only when it is not that.
    #[serde(
        default = "default_strength",
        skip_serializing_if = "is_default_strength"
    )]
    pub strength: f64,
    /// Whether the quad is drawn from behind as well as from the front. Default false;
    /// written only when it is true.
    #[serde(default = "default_two_sided", skip_serializing_if = "is_false")]
    pub two_sided: bool,
    /// A room behind the pane ([`Interior`]): how deep, and a seed that varies it. Left out:
    /// no room, a pane of the glow's own light; written only when it is set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interior: Option<Interior>,
    /// Whether the pane is drawn. Default true; written only when it is false.
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub visible: bool,
}

fn default_true() -> bool {
    true
}

fn is_true(v: &bool) -> bool {
    *v
}

impl Default for Glow {
    /// A warm white pane of 1 m by 1 m, strength 3, seen from the front only, with no room.
    fn default() -> Self {
        Glow {
            size_m: default_size(),
            color: default_color(),
            strength: default_strength(),
            two_sided: false,
            interior: None,
            visible: true,
        }
    }
}

impl Glow {
    /// A glow of `size_m` `[w, h]` metres, `color` and `strength`, seen from the front only.
    pub fn new(size_m: [f64; 2], color: [f32; 3], strength: f64) -> Glow {
        Glow {
            size_m,
            color,
            strength,
            two_sided: false,
            interior: None,
            visible: true,
        }
    }

    /// The same glow, drawn from behind too.
    pub fn two_sided(mut self) -> Glow {
        self.two_sided = true;
        self
    }

    /// The same glow, showing a room behind the pane: `depth_m` metres deep, varied by `seed`
    /// ([`Interior`]).
    pub fn interior(mut self, depth_m: f64, seed: u64) -> Glow {
        self.interior = Some(Interior::new(depth_m, seed));
        self
    }

    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        for (axis, &v) in self.size_m.iter().enumerate() {
            ctx.range(
                || format!("glow.size_m[{axis}]"),
                v,
                GLOW_SIZE_MIN_M,
                GLOW_SIZE_MAX_M,
                " metres",
            )?;
        }
        for (channel, &c) in self.color.iter().enumerate() {
            ctx.range(
                || format!("glow.color[{channel}]"),
                f64::from(c),
                0.0,
                1.0,
                " (linear RGB)",
            )?;
        }
        ctx.range("glow.strength", self.strength, 0.0, GLOW_STRENGTH_MAX, "")?;
        if let Some(room) = &self.interior {
            ctx.range(
                "glow.interior.depth_m",
                room.depth_m,
                GLOW_INTERIOR_DEPTH_MIN_M,
                GLOW_INTERIOR_DEPTH_MAX_M,
                " metres",
            )?;
        }
        Ok(())
    }
}
