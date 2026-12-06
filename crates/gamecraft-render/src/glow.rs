//! Glows on the CPU: where the quad of a `glow` component lies in the world, what glows share
//! a draw item and the material they are drawn with. GPU-free and tested without one;
//! uploading is `renderer.rs`'s job.
//!
//! **The quad** is centred on the entity's position, `size_m` `[w, h]` wide and high along the
//! entity's own x and y (times its scale), turned as the entity is (yaw, pitch and roll), and
//! shows its front to the entity's front (-Z): whoever the entity faces sees it. A `two_sided`
//! glow shows its back too. A number that is not finite draws nothing.
//!
//! **The material** is VisionCraft's emissive: the glow's colour at its strength, read as a
//! model's emissive is (a colour of 1 at 1 is 1000 cd/m2,
//! [`crate::renderer::GLTF_EMISSIVE_CD_M2`]), over a dark matte surface of the same colour, so
//! a pane reads as a pane in sunlight and as a light at dusk. One item per colour, strength and
//! sides, an instance per glow: a street of windows that glow alike is one draw.
//!
//! **A room behind the pane** ([`Glow::interior`]) is drawn with VisionCraft's interior
//! surface ([`visioncraft_render::Surface::Interior`]). The quad's texture coordinates span the
//! pane once, so the room's box is as wide and high as the pane and `depth_m` deep: per
//! fragment the eye's ray is cast into it, meets the back wall, a side wall, the floor or the
//! ceiling, and the texel it meets is read from an atlas the engine makes from the room's seed
//! ([`crate::interior`]): the room's walls and what stands against them, each face lit by the
//! room's lamp. A texel is a share of the glow's own colour and strength, so the pane's light
//! is the room's; clear glass over it reflects the sky. A room is of the key ([`RoomKey`]):
//! glows that share a colour, a strength, their sides, a depth and a room are one draw.

use gamecraft_world::{Entity, Glow};
use glam::{DVec3, Mat3, Mat4, Vec3};

/// The share of its colour a glow's surface reflects under light (its base colour): dark, so
/// that by day a pane is a tinted pane and not a white card, and at dusk the glow rules.
pub const ALBEDO: f32 = 0.25;

/// The roughness of a glow's surface: matte, so the sun leaves no highlight on a pane.
pub const ROUGHNESS: f32 = 0.9;

/// The roughness of the clear glass of a pane with a room behind it: the room is not blurred,
/// and the sky leaves a glint on it.
pub const PANE_ROUGHNESS: f32 = 0.06;

/// What glows share a draw item for: the bits of their colour and strength, their sides, and
/// the room behind the pane when there is one ([`RoomKey`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Key {
    /// The colour's bits.
    pub color: [u32; 3],
    /// The strength's bits.
    pub strength: u64,
    /// Whether they are drawn from both sides.
    pub two_sided: bool,
    /// The room behind the pane: `None` for a plain glow.
    pub room: Option<RoomKey>,
}

/// The room of a glow's key: the bits of its depth as the renderer takes it, and which of the
/// engine's rooms ([`crate::interior::slot`]) its seed names. Two seeds that name the same room
/// and agree on the depth share an item.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct RoomKey {
    /// The bits of `depth_m` as an `f32`.
    pub depth_m: u32,
    /// The room's slot.
    pub slot: usize,
}

impl Key {
    /// The key of `glow`.
    pub fn of(glow: &Glow) -> Key {
        Key {
            color: glow.color.map(f32::to_bits),
            strength: glow.strength.to_bits(),
            two_sided: glow.two_sided,
            room: glow.interior.as_ref().map(|room| RoomKey {
                depth_m: (room.depth_m as f32).to_bits(),
                slot: crate::interior::slot(room.seed),
            }),
        }
    }
}

/// The quad's transform in the world: centred on the entity's position, `size_m` along the
/// entity's own x and y (times its scale, so the entity's z scale does nothing to it), turned as
/// the entity is. `None` when a number is not finite or a side scaled is not above 0: the glow
/// is not drawn.
pub fn matrix(e: &Entity, glow: &Glow) -> Option<Mat4> {
    let [w, h] = glow.size_m;
    let scale = [w * e.scale.x, h * e.scale.y, 1.0];
    if !scale.iter().all(|v| v.is_finite()) || scale[0] <= 0.0 || scale[1] <= 0.0 {
        return None;
    }
    let m: Mat4 = crate::renderer::placement_of(e, scale);
    let finite = m.to_cols_array().iter().all(|v| v.is_finite());
    finite.then_some(m)
}

/// The quad's corners in the world, for a test or a measurement: `[bottom-left, bottom-right,
/// top-right, top-left]` as seen from the front, in metres. `None` where [`matrix`] is.
pub fn corners(e: &Entity, glow: &Glow) -> Option<[DVec3; 4]> {
    let m = matrix(e, glow)?;
    let axes = Mat3::from_mat4(m);
    let at = m.w_axis.truncate();
    // Seen from the front (from -Z), the entity's +x is the viewer's left.
    let corners = [[0.5, -0.5], [-0.5, -0.5], [-0.5, 0.5], [0.5, 0.5]];
    Some(corners.map(|[x, y]| {
        let c = at + axes * Vec3::new(x, y, 0.0);
        DVec3::new(f64::from(c.x), f64::from(c.y), f64::from(c.z))
    }))
}

/// The renderer material of a glow: its colour as the emissive colour and its strength in
/// cd/m2, over a dark matte surface of the same colour ([`ALBEDO`], [`ROUGHNESS`]); drawn from
/// both sides when the glow is `two_sided`. With a room behind the pane and the room's atlas
/// uploaded, the pane is VisionCraft's interior surface, `depth_m` deep, reading the room from
/// `atlas` through clear glass ([`PANE_ROUGHNESS`]); without an atlas (it could not be
/// uploaded) the room is not drawn and the material is the plain glow's.
pub(crate) fn material(
    glow: &Glow,
    atlas: Option<visioncraft_render::TextureId>,
) -> visioncraft_render::Material {
    let [r, g, b] = glow.color;
    let mut material = visioncraft_render::Material {
        base_color: [r * ALBEDO, g * ALBEDO, b * ALBEDO, 1.0],
        roughness: ROUGHNESS,
        emissive: glow.color,
        emissive_strength: glow.strength as f32 * crate::renderer::GLTF_EMISSIVE_CD_M2,
        double_sided: glow.two_sided,
        ..Default::default()
    };
    if let (Some(room), Some(atlas)) = (glow.interior, atlas) {
        material.surface = visioncraft_render::Surface::Interior {
            depth_m: room.depth_m as f32,
        };
        material.emissive_map = Some(atlas);
        material.roughness = PANE_ROUGHNESS;
    }
    material
}

/// How many glows [`atlas_not_uploaded`] names at most.
pub const MAX_NAMED: usize = 8;

/// The problem line about the glows `names` (each as `2 ("Middle window")`), which have a room
/// behind them whose atlas could not be uploaded (`why`: the renderer's error): what is drawn
/// instead, so that no window vanishes.
pub fn atlas_not_uploaded(names: &[String], why: &str) -> String {
    let (subject, has, its, drawn) = if names.len() > 1 {
        ("Glows", "have", "their", "they are")
    } else {
        ("Glow", "has", "its", "it is")
    };
    let named: Vec<&str> = names.iter().take(MAX_NAMED).map(String::as_str).collect();
    let more = match names.len().saturating_sub(MAX_NAMED) {
        0 => String::new(),
        n => format!(" and {n} more"),
    };
    format!(
        "{subject} {}{} {has} a room behind {its} pane whose atlas could not be uploaded \
         ({}), so {drawn} drawn as plain glows of {its} own colour and strength.",
        named.join(", "),
        more,
        why.trim_end_matches('.')
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_world::{EntityDraft, Scale, World};

    fn world_with(glow: Glow, scale: [f64; 3]) -> (World, gamecraft_world::EntityId) {
        let mut w = World::new("glow", 1);
        let id = w
            .add_entity(EntityDraft {
                name: "Pane".into(),
                position: [10.0, 1.5, -4.0],
                rotation_y_deg: 90.0,
                scale: Scale::per_axis(scale[0], scale[1], scale[2]),
                components: vec![gamecraft_world::Component::Glow(glow)],
                ..EntityDraft::default()
            })
            .unwrap();
        (w, id)
    }

    #[test]
    fn a_glow_quads_corners_follow_its_entity() {
        let (w, id) = world_with(Glow::new([2.0, 1.0], [1.0, 0.5, 0.25], 4.0), [1.0; 3]);
        let e = w.entity(id).unwrap();
        let g = e.glow().unwrap();
        // Turned 90 degrees (counter-clockwise from above): the entity's front (-Z) faces +X
        // now... its own x points to -Z (north), so the quad lies in the plane x = 10.
        let c = corners(e, g).unwrap();
        let near = |got: DVec3, want: DVec3| (got - want).length() < 1e-6;
        // Seen from the front (the entity faces -X here, the viewer's right is +Z): the
        // bottom-left corner lies at -Z.
        assert!(near(c[0], DVec3::new(10.0, 1.0, -5.0)), "{c:?}");
        assert!(near(c[1], DVec3::new(10.0, 1.0, -3.0)), "{c:?}");
        assert!(near(c[2], DVec3::new(10.0, 2.0, -3.0)), "{c:?}");
        assert!(near(c[3], DVec3::new(10.0, 2.0, -5.0)), "{c:?}");
        // The quad faces the entity's front: its normal is the entity's forward.
        let m = matrix(e, g).unwrap();
        let front = Mat3::from_mat4(m) * Vec3::NEG_Z;
        let front = DVec3::new(f64::from(front.x), f64::from(front.y), f64::from(front.z));
        assert!(
            near(front.normalize(), DVec3::new(-1.0, 0.0, 0.0)),
            "{front:?}"
        );
        // The entity's scale stretches the quad along its own width and height only.
        let (mut w, id) = world_with(Glow::new([2.0, 1.0], [1.0; 3], 1.0), [3.0, 2.0, 5.0]);
        let glow = w.entity(id).unwrap().glow().unwrap().clone();
        let c = corners(w.entity(id).unwrap(), &glow).unwrap();
        assert!(near(c[1] - c[0], DVec3::new(0.0, 0.0, 6.0)), "{c:?}");
        assert!(near(c[3] - c[0], DVec3::new(0.0, 2.0, 0.0)), "{c:?}");
        // A tilted entity tilts its quad: pitched 90 degrees on its side, its height lies
        // along the world's +x here (its own up, turned by the yaw of 90 and the pitch).
        w.entity_mut(id).unwrap().pitch_deg = 90.0;
        let c = corners(w.entity(id).unwrap(), &glow).unwrap();
        assert!(near(c[3] - c[0], DVec3::new(2.0, 0.0, 0.0)), "{c:?}");
    }

    #[test]
    fn a_glow_with_a_number_that_is_not_finite_draws_nothing() {
        let (mut w, id) = world_with(Glow::new([2.0, 1.0], [1.0; 3], 1.0), [1.0; 3]);
        let e = w.entity(id).unwrap();
        assert!(matrix(e, e.glow().unwrap()).is_some());
        w.entity_mut(id).unwrap().position[0] = f64::NAN;
        let e = w.entity(id).unwrap();
        assert!(matrix(e, e.glow().unwrap()).is_none());
        w.entity_mut(id).unwrap().position[0] = 10.0;
        w.entity_mut(id).unwrap().scale = Scale::per_axis(0.0, 1.0, 1.0);
        let e = w.entity(id).unwrap();
        assert!(matrix(e, e.glow().unwrap()).is_none(), "a width of 0");
    }

    #[test]
    fn glows_that_agree_share_a_key_and_the_material_glows() {
        let a = Glow::new([1.0, 1.0], [1.0, 0.5, 0.25], 4.0);
        let b = Glow::new([2.0, 3.0], [1.0, 0.5, 0.25], 4.0);
        assert_eq!(Key::of(&a), Key::of(&b), "the size is not of the key");
        assert_ne!(Key::of(&a), Key::of(&a.clone().two_sided()));
        assert_ne!(
            Key::of(&a),
            Key::of(&Glow::new([1.0, 1.0], [1.0, 0.5, 0.25], 5.0))
        );
        let m = material(&Glow::new([1.0, 1.0], [1.0, 0.5, 0.25], 4.0), None);
        assert_eq!(m.emissive, [1.0, 0.5, 0.25]);
        assert_eq!(
            m.emissive_strength,
            4.0 * crate::renderer::GLTF_EMISSIVE_CD_M2
        );
        assert_eq!(m.base_color, [0.25, 0.125, 0.0625, 1.0]);
        assert!(!m.double_sided);
        assert!(material(&Glow::default().two_sided(), None).double_sided);
        assert_eq!(m.alpha_mode, visioncraft_render::AlphaMode::Opaque);
        assert_eq!(m.surface, visioncraft_render::Surface::Standard);
        assert_eq!(m.emissive_map, None);
    }

    #[test]
    fn a_room_is_of_the_key_and_without_its_atlas_the_glow_is_plain() {
        let plain = Glow::new([1.2, 1.5], [1.0, 0.85, 0.6], 4.0);
        let room = plain.clone().interior(5.0, 7);
        assert_ne!(Key::of(&plain), Key::of(&room), "the room is of the key");
        assert_eq!(Key::of(&room).room.map(|r| r.slot), Some(7));
        // The depth is of the key, as the renderer takes it; two seeds that name the same room
        // are one.
        assert_ne!(
            Key::of(&room),
            Key::of(&plain.clone().interior(6.0, 7)),
            "the depth is of the key"
        );
        assert_eq!(
            Key::of(&room),
            Key::of(&plain.clone().interior(5.0, 7 + crate::interior::ROOMS)),
            "the same room"
        );
        assert_ne!(Key::of(&room), Key::of(&plain.clone().interior(5.0, 8)));
        // Without its atlas the room is not drawn: the material is the plain glow's.
        assert_eq!(material(&plain, None), material(&room, None));
        // The rest of the glow is not of the key: a room of another size is the same item.
        assert_eq!(
            Key::of(&room),
            Key::of(&Glow::new([2.0, 1.0], [1.0, 0.85, 0.6], 4.0).interior(5.0, 7))
        );
    }

    #[test]
    fn a_room_whose_atlas_cannot_be_uploaded_is_named_in_a_line() {
        let one = atlas_not_uploaded(&["2 (\"Middle window\")".into()], "the device is lost.");
        assert_eq!(
            one,
            "Glow 2 (\"Middle window\") has a room behind its pane whose atlas could not be \
             uploaded (the device is lost), so it is drawn as plain glows of its own colour and \
             strength."
        );
        let many = atlas_not_uploaded(
            &[
                "2 (\"Middle window\")".into(),
                "3 (\"East window\")".into(),
                "4 (\"North window\")".into(),
            ],
            "out of memory",
        );
        assert!(
            many.starts_with(
                "Glows 2 (\"Middle window\"), 3 (\"East window\"), 4 (\"North window\") have a \
                 room behind their pane whose atlas could not be uploaded (out of memory), so \
                 they are drawn as plain glows"
            ),
            "{many}"
        );
        // Eight are named, the rest counted.
        let dozen: Vec<String> = (1..=12).map(|i| format!("{i} (\"W{i}\")")).collect();
        let line = atlas_not_uploaded(&dozen, "no");
        assert!(line.contains("8 (\"W8\") and 4 more"), "{line}");
        assert!(!line.contains("W9"), "{line}");
    }
}
