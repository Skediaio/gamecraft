//! Sheets in the world on the CPU: where the quad of a `sprite` component lies, where the
//! grid of a `tilemap` component lies, and what VisionCraft's sprite and tile passes
//! ([`crate::renderer`]) take from them. GPU-free and tested without one; uploading is
//! `renderer.rs`'s job.
//!
//! The entity's position is the sprite's pivot and the map's corner of cell (0, 0); the
//! entity's turn turns both and its scale stretches them, in its own frame. So what is drawn
//! is what `query.tile` answers for: a cell's centre here is the point the world's
//! `TileMap::cell_centre` gives, turned and scaled the same way.

use gamecraft_math::{DQuat, DVec3};
use gamecraft_world::{
    EMPTY_TILE, Entity, Sheet, Sprite, SpriteAlpha, SpriteFacing, SpriteFilter, TileMap,
};
use visioncraft_render as vc;

/// Texels under this alpha of the sheet (times the tint's) are left out by a `cutout` sprite
/// or map: the decals' threshold.
pub const CUTOUT_ALPHA: f32 = crate::decals::CUTOUT_ALPHA;

/// The quad of a sprite in world axes: its pivot, its right and down axes (the image's) and
/// its size, already stretched by the entity's scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    /// Where the image's pivot lies: the entity's position.
    pub pivot: DVec3,
    /// The image's right and down in the world (unit).
    pub right: DVec3,
    pub down: DVec3,
    /// Width and height (m).
    pub size_m: [f64; 2],
}

/// The entity's stretch along its own axes: finite and positive on each, or `None`.
fn stretch(entity: &Entity) -> Option<DVec3> {
    let s = entity.scale;
    (s.x.is_finite() && s.x > 0.0 && s.y.is_finite() && s.y > 0.0 && s.z.is_finite() && s.z > 0.0)
        .then_some(DVec3::new(s.x, s.y, s.z))
}

fn unit(v: DVec3) -> Option<DVec3> {
    let length = v.length();
    (length.is_finite() && length > 1e-12).then_some(v / length)
}

fn finite(v: DVec3) -> bool {
    v.x.is_finite() && v.y.is_finite() && v.z.is_finite()
}

/// Where the quad of `sprite` on `entity` lies: an upright quad in the entity's own plane
/// (its right the entity's +x, its image's up the entity's +y, facing the entity's +z),
/// `size_m` stretched by the entity's scale along those axes, its pivot at the entity's
/// position. A sprite turned to the eye or the camera stands by its pivot and size alone
/// ([`vc_sprite`]). `None` when a number is not finite or a size is not positive: the sprite
/// is not drawn.
pub fn place(entity: &Entity, sprite: &Sprite) -> Option<Placed> {
    let stretch = stretch(entity)?;
    let pivot = DVec3::from_array(entity.position);
    let size_m = [sprite.size_m[0] * stretch.x, sprite.size_m[1] * stretch.y];
    let turn: DQuat = entity.orientation().quaternion();
    let placed = Placed {
        pivot,
        right: turn * DVec3::X,
        down: turn * DVec3::NEG_Y,
        size_m,
    };
    (finite(pivot)
        && finite(placed.right)
        && finite(placed.down)
        && size_m.iter().all(|s| s.is_finite() && *s > 0.0)
        && unit(placed.right).is_some()
        && unit(placed.down).is_some())
    .then_some(placed)
}

fn facing(facing: SpriteFacing) -> vc::SpriteFacing {
    match facing {
        SpriteFacing::World => vc::SpriteFacing::World,
        SpriteFacing::Cylindrical => vc::SpriteFacing::Cylindrical,
        SpriteFacing::Camera => vc::SpriteFacing::Camera,
    }
}

fn filter(filter: SpriteFilter) -> vc::SpriteFilter {
    match filter {
        SpriteFilter::Linear => vc::SpriteFilter::Linear,
        SpriteFilter::Nearest => vc::SpriteFilter::Nearest,
    }
}

fn alpha(alpha: SpriteAlpha) -> vc::SpriteAlpha {
    match alpha {
        SpriteAlpha::Blend => vc::SpriteAlpha::Blend,
        SpriteAlpha::Cutout => vc::SpriteAlpha::Cutout {
            threshold: CUTOUT_ALPHA,
        },
    }
}

fn f32s(v: DVec3) -> [f32; 3] {
    [v.x as f32, v.y as f32, v.z as f32]
}

/// Whether the frames of `sheet` are cells of one image, which are sampled half a texel in
/// from their edges so that no neighbour bleeds into them; a sheet that is one image is
/// sampled whole.
pub fn inset(sheet: &Sheet) -> bool {
    sheet.frames() > 1
}

/// The sprite as VisionCraft draws it: frame `frame` of `sheet`, with the sprite's pivot,
/// flips, tint, opacity, alpha and filter, on the texture the caller names (a renderer's own
/// id, [`visioncraft_render::Renderer::add_texture`]; the placeholder until it is set).
pub fn vc_sprite(
    placed: &Placed,
    sprite: &Sprite,
    sheet: &Sheet,
    frame: u32,
    texture: vc::TextureId,
) -> vc::Sprite {
    let mut v = describe(placed, sprite, sheet, frame);
    v.sheet = texture;
    v
}

fn describe(placed: &Placed, sprite: &Sprite, sheet: &Sheet, frame: u32) -> vc::Sprite {
    vc::Sprite {
        position: f32s(placed.pivot),
        size_m: [placed.size_m[0] as f32, placed.size_m[1] as f32],
        pivot: [sprite.pivot[0] as f32, sprite.pivot[1] as f32],
        facing: facing(sprite.facing),
        right: f32s(placed.right),
        down: f32s(placed.down),
        sheet: vc::Sprite::default().sheet,
        rect: vc::frame_rect(sheet.grid, frame),
        flip: [sprite.flip_x, sprite.flip_y],
        inset: inset(sheet),
        tint: [
            sprite.tint[0],
            sprite.tint[1],
            sprite.tint[2],
            sprite.opacity as f32,
        ],
        alpha: alpha(sprite.alpha),
        filter: filter(sprite.filter),
    }
}

/// The tile map of `entity` as VisionCraft draws it: the grid in the entity's own plane
/// ([`gamecraft_world::TilePlane`]: the ground's or upright), its corner at the entity's
/// position, turned by the entity and stretched along the plane's axes by its scale; the
/// sheet's frames are the tiles, on the texture the caller names. `None` when a number is not
/// finite or a cell would not be positive in size: the map is not drawn.
pub fn vc_tile_map(
    entity: &Entity,
    map: &TileMap,
    sheet: &Sheet,
    texture: vc::TextureId,
) -> Option<vc::TileMap> {
    let mut v = describe_map(entity, map, sheet)?;
    v.atlas = texture;
    Some(v)
}

fn describe_map(entity: &Entity, map: &TileMap, sheet: &Sheet) -> Option<vc::TileMap> {
    let stretch = stretch(entity)?;
    let origin = DVec3::from_array(entity.position);
    if !finite(origin) || ![map.cell_m[0], map.cell_m[1]].iter().all(|c| c.is_finite()) {
        return None;
    }
    let (right, down) = map.axes();
    let (right, down) = (stretch * DVec3::from(right), stretch * DVec3::from(down));
    let cell_m = [
        map.cell_m[0] * right.length(),
        map.cell_m[1] * down.length(),
    ];
    let turn: DQuat = entity.orientation().quaternion();
    let (right, down) = (unit(turn * right)?, unit(turn * down)?);
    Some(vc::TileMap {
        atlas: vc::TileMap::default().atlas,
        tiles: sheet.grid,
        cells: map.cells,
        cell_m: [cell_m[0] as f32, cell_m[1] as f32],
        origin: f32s(origin),
        right: f32s(right),
        down: f32s(down),
        tint: [map.tint[0], map.tint[1], map.tint[2], map.opacity as f32],
        alpha: alpha(map.alpha),
        filter: filter(map.filter),
        inset: inset(sheet),
    })
}

/// Whether two descriptions of one tile map stand at the same place (their origin and axes):
/// a map whose entity moved is set again where it stands, its cells uploaded once more.
pub fn same_place(a: &vc::TileMap, b: &vc::TileMap) -> bool {
    a.origin == b.origin && a.right == b.right && a.down == b.down
}

/// The tiles of `map` as VisionCraft numbers them: an empty cell is its `EMPTY_TILE`.
pub fn vc_tiles(map: &TileMap) -> Vec<u32> {
    map.tiles
        .iter()
        .map(|&t| {
            if t == EMPTY_TILE {
                vc::EMPTY_TILE
            } else {
                t as u32
            }
        })
        .collect()
}

/// What of a tile map rebuilds the scene: everything but the content of its tiles (a changed
/// tile costs its chunk alone, [`crate::renderer::WorldRenderer::refresh_tiles`]). The map
/// with no tiles.
pub fn head(map: &TileMap) -> TileMap {
    TileMap {
        tiles: Vec::new(),
        ..map.clone()
    }
}

/// Whether two tile maps are the same for the scene: every field but their tiles and whether
/// they are shown. A changed tile costs its chunk alone, and a map shown or hidden is only
/// added to or removed from the tile pass ([`crate::renderer::WorldRenderer::refresh_tiles`]):
/// neither rebuilds, so the scene's key does not see either.
pub fn same_head(a: &TileMap, b: &TileMap) -> bool {
    a.sheet == b.sheet
        && a.plane == b.plane
        && a.cells == b.cells
        && a.cell_m == b.cell_m
        && a.tint == b.tint
        && a.opacity == b.opacity
        && a.alpha == b.alpha
        && a.filter == b.filter
}

/// Whether two sprites are the same picture for the scene: every field but whether they are
/// shown. A sprite shown or hidden is only added to or removed from the sprite pass
/// ([`crate::renderer::WorldRenderer::move_sprites`]): that rebuilds nothing, so the scene's
/// key does not see it.
pub fn same_picture(a: &Sprite, b: &Sprite) -> bool {
    a.sheet == b.sheet
        && a.size_m == b.size_m
        && a.frame == b.frame
        && a.fps == b.fps
        && a.pivot == b.pivot
        && a.facing == b.facing
        && a.tint == b.tint
        && a.opacity == b.opacity
        && a.alpha == b.alpha
        && a.filter == b.filter
        && a.flip_x == b.flip_x
        && a.flip_y == b.flip_y
}

/// The cells of `now` that differ from `before` (maps of the same grid, `columns` wide) and
/// their tiles as VisionCraft numbers them: what `set_tiles` is given. Same-length maps only;
/// of other lengths every cell is returned.
pub fn cell_changes(before: &[i32], now: &[i32], columns: u32) -> (Vec<[u32; 2]>, Vec<u32>) {
    let columns = columns.max(1) as usize;
    let mut cells = Vec::new();
    let mut tiles = Vec::new();
    if before.len() != now.len() {
        for (i, &t) in now.iter().enumerate() {
            cells.push([(i % columns) as u32, (i / columns) as u32]);
            tiles.push(if t == EMPTY_TILE {
                vc::EMPTY_TILE
            } else {
                t as u32
            });
        }
        return (cells, tiles);
    }
    for (i, (&was, &is)) in before.iter().zip(now).enumerate() {
        if was != is {
            cells.push([(i % columns) as u32, (i / columns) as u32]);
            tiles.push(if is == EMPTY_TILE {
                vc::EMPTY_TILE
            } else {
                is as u32
            });
        }
    }
    (cells, tiles)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_math::Orientation;
    use gamecraft_world::{EntityDraft, TilePlane, World};

    fn entity(position: [f64; 3], orientation: Orientation, scale: f64, sprite: Sprite) -> Entity {
        let mut world = World::new("sheets", 1);
        let id = world
            .add_entity(EntityDraft {
                name: "One".into(),
                position,
                rotation_y_deg: orientation.yaw_deg,
                pitch_deg: orientation.pitch_deg,
                roll_deg: orientation.roll_deg,
                scale: gamecraft_world::Scale {
                    x: scale,
                    y: scale,
                    z: scale,
                },
                components: vec![gamecraft_world::Component::Sprite(sprite)],
                ..EntityDraft::default()
            })
            .unwrap();
        world.entity(id).unwrap().clone()
    }

    fn close(a: DVec3, b: DVec3) -> bool {
        (a - b).length() < 1e-9
    }

    #[test]
    fn a_sprite_stands_on_its_entity_pivot_right_and_down_and_stretched() {
        let sprite = Sprite::new("town", 0, [2.0, 1.0]);
        let e = entity(
            [3.0, 0.5, -2.0],
            Orientation::default(),
            1.0,
            sprite.clone(),
        );
        let p = place(&e, &sprite).unwrap();
        assert_eq!(p.pivot, DVec3::new(3.0, 0.5, -2.0));
        assert_eq!(p.right, DVec3::X);
        assert_eq!(p.down, DVec3::NEG_Y);
        assert_eq!(p.size_m, [2.0, 1.0]);
        // Turned a right angle (its right is -z) and stretched twice: the pivot stays, the
        // size follows.
        let e = entity(
            [3.0, 0.5, -2.0],
            Orientation {
                yaw_deg: 90.0,
                ..Orientation::default()
            },
            2.0,
            sprite.clone(),
        );
        let p = place(&e, &sprite).unwrap();
        assert_eq!(p.pivot, DVec3::new(3.0, 0.5, -2.0));
        assert!(close(p.right, DVec3::NEG_Z), "{:?}", p.right);
        assert_eq!(p.down, DVec3::NEG_Y);
        assert_eq!(p.size_m, [4.0, 2.0]);
        // A number that is not one (the world refuses such an entity; a renderer still draws
        // nothing of one it is handed): not drawn.
        let mut bad = entity([0.0; 3], Orientation::default(), 1.0, sprite.clone());
        bad.position[0] = f64::NAN;
        assert!(place(&bad, &sprite).is_none());
        bad.position[0] = 0.0;
        bad.scale.x = 0.0;
        assert!(place(&bad, &sprite).is_none());
        bad.scale.x = 1.0;
        bad.rotation_y_deg = f64::NAN;
        assert!(place(&bad, &sprite).is_none());
        bad.rotation_y_deg = 0.0;
        bad.sprite_mut().expect("the entity shows a sprite").size_m[0] = 0.0;
        let zero = bad.sprite().expect("the entity shows a sprite").clone();
        assert!(place(&bad, &zero).is_none());
    }

    #[test]
    fn the_visioncraft_sprite_shows_the_frame_of_the_clock_with_the_flips_and_tint() {
        let sheet = Sheet::new("sprites/town.png", [4, 2]);
        let sprite = Sprite::new("town", 2, [2.0, 1.0])
            .at([0.0, 1.0])
            .facing(SpriteFacing::Cylindrical);
        let e = entity([0.0; 3], Orientation::default(), 1.0, sprite.clone());
        let p = place(&e, &sprite).unwrap();
        let mut s = sprite.clone();
        s.flip_x = true;
        s.tint = [1.0, 0.75, 0.5];
        s.opacity = 0.9;
        s.alpha = SpriteAlpha::Cutout;
        s.filter = SpriteFilter::Nearest;
        s.fps = 8.0;
        let texture = vc::Sprite::default().sheet;
        let v = describe(&p, &s, &sheet, sheet.frame_at(s.frame, s.fps, 0.25));
        // A quarter of a second at 8 frames a second: two frames on, then round the sheet.
        assert_eq!(sheet.frame_at(2, 8.0, 0.25), 4);
        assert_eq!(
            sheet.frame_at(2, 8.0, 10.0),
            2,
            "a flip-book loops over the sheet"
        );
        assert_eq!(sheet.frame_at(5, 0.0, 10.0), 5, "no rate: the frame itself");
        assert_eq!(
            sheet.frame_at(5, 8.0, -1.0),
            5,
            "before the start: the frame itself"
        );
        assert_eq!(v.position, [0.0; 3]);
        assert_eq!(v.size_m, [2.0, 1.0]);
        assert_eq!(v.pivot, [0.0, 1.0]);
        assert_eq!(v.facing, vc::SpriteFacing::Cylindrical);
        assert_eq!(v.sheet, texture);
        // Frame 4 of a 4 x 2 sheet: the first of the second row.
        assert_eq!(v.rect, [0.0, 0.5, 0.25, 1.0]);
        assert_eq!(v.flip, [true, false]);
        assert!(v.inset, "the frames are cells of one image");
        assert_eq!(v.tint, [1.0, 0.75, 0.5, 0.9]);
        assert_eq!(v.alpha, vc::SpriteAlpha::Cutout { threshold: 0.5 });
        assert_eq!(v.filter, vc::SpriteFilter::Nearest);
        // One image: sampled whole, blended, linear.
        let one = Sheet::new("sprites/crown.png", [1, 1]);
        let v = describe(&p, &sprite, &one, 0);
        assert!(!v.inset);
        assert_eq!(v.alpha, vc::SpriteAlpha::Blend);
        assert_eq!(v.filter, vc::SpriteFilter::Linear);
        assert_eq!(v.rect, [0.0, 0.0, 1.0, 1.0]);
    }

    #[test]
    fn a_tile_map_lies_where_query_tile_answers_for_it() {
        let sheet = Sheet::new("sprites/town.png", [8, 1]);
        let map = TileMap::empty("town", TilePlane::Ground, [4, 3], [0.5, 0.25]);
        for (yaw, scale) in [(0.0, 1.0), (180.0, 2.0), (37.0, 0.5)] {
            let e = entity(
                [10.0, 0.0, -4.0],
                Orientation {
                    yaw_deg: yaw,
                    ..Orientation::default()
                },
                scale,
                Sprite::new("town", 0, [1.0, 1.0]),
            );
            let v = describe_map(&e, &map, &sheet).unwrap();
            assert_eq!(v.atlas, vc::TileMap::default().atlas);
            assert_eq!(v.tiles, [8, 1]);
            assert_eq!(v.cells, [4, 3]);
            assert_eq!(v.cell_m, [0.5 * scale as f32, 0.25 * scale as f32]);
            assert_eq!(v.origin, [10.0, 0.0, -4.0]);
            let turn: DQuat = e.orientation().quaternion();
            let axis = |v: DVec3| {
                let w = turn * v;
                [w.x as f32, w.y as f32, w.z as f32]
            };
            assert_eq!(v.right, axis(DVec3::X));
            assert_eq!(v.down, axis(DVec3::Z));
            // The centre of a cell as drawn is the centre query.tile answers for.
            let wide = |a: [f32; 3]| DVec3::new(f64::from(a[0]), f64::from(a[1]), f64::from(a[2]));
            for cell in [[0u32, 0u32], [3, 2], [1, 1]] {
                let local = DVec3::from(map.cell_centre(cell).unwrap()) * scale;
                let by_query = DVec3::from(e.position) + turn * local;
                let by_draw = wide(v.origin)
                    + wide(v.right) * (f64::from(cell[0]) + 0.5) * f64::from(v.cell_m[0])
                    + wide(v.down) * (f64::from(cell[1]) + 0.5) * f64::from(v.cell_m[1]);
                assert!(
                    (by_query - by_draw).length() < 1e-4,
                    "{cell:?} at {yaw}, {scale}: {by_query} against {by_draw}"
                );
            }
        }
        // A wall stands upright: its rows run down.
        let wall = TileMap::empty("town", TilePlane::Wall, [4, 3], [0.5, 0.5]);
        let e = entity(
            [0.0; 3],
            Orientation::default(),
            1.0,
            Sprite::new("town", 0, [1.0, 1.0]),
        );
        let v = describe_map(&e, &wall, &sheet).unwrap();
        assert_eq!(v.right, [1.0, 0.0, 0.0]);
        assert_eq!(v.down, [0.0, -1.0, 0.0]);
        // Stretched twice along the columns only.
        let mut e = entity(
            [0.0; 3],
            Orientation::default(),
            1.0,
            Sprite::new("town", 0, [1.0, 1.0]),
        );
        e.scale.x = 2.0;
        let v = describe_map(&e, &wall, &sheet).unwrap();
        assert_eq!(v.cell_m, [1.0, 0.5]);
        assert!(v.inset);
        // Not finite: not drawn.
        e.scale.y = f64::NAN;
        assert!(describe_map(&e, &wall, &sheet).is_none());
    }

    #[test]
    fn tiles_are_numbered_as_visioncraft_numbers_them_and_changes_name_their_cells() {
        let mut map = TileMap::empty("town", TilePlane::Ground, [3, 2], [1.0, 1.0]);
        assert_eq!(vc_tiles(&map), vec![vc::EMPTY_TILE; 6]);
        map.tiles = vec![0, -1, 2, 3, 4, 5];
        assert_eq!(vc_tiles(&map), vec![0, vc::EMPTY_TILE, 2, 3, 4, 5]);
        let mut now = map.clone();
        now.tiles[1] = 7;
        now.tiles[5] = -1;
        assert_eq!(
            cell_changes(&map.tiles, &now.tiles, 3),
            (vec![[1, 0], [2, 1]], vec![7, vc::EMPTY_TILE])
        );
        now.tiles[5] = 5;
        assert_eq!(cell_changes(&map.tiles, &now.tiles, 3).0, vec![[1, 0]]);
        assert_eq!(cell_changes(&map.tiles, &map.tiles, 3), (vec![], vec![]));
        // Another grid: every cell.
        let (cells, tiles) = cell_changes(&map.tiles, &[1, 2], 3);
        assert_eq!(cells, vec![[0, 0], [1, 0]]);
        assert_eq!(tiles, vec![1, 2]);
        // What the scene's key sees: neither the tiles nor whether it is shown.
        let mut hidden = map.clone();
        hidden.visible = false;
        hidden.tiles = vec![9; 6];
        assert!(same_head(&map, &hidden));
        hidden.cells = [2, 3];
        assert!(!same_head(&map, &hidden));
        let (mut a, mut b) = (
            Sprite::new("town", 0, [1.0, 1.0]),
            Sprite::new("town", 0, [1.0, 1.0]),
        );
        assert!(same_picture(&a, &b));
        b.visible = false;
        assert!(same_picture(&a, &b));
        b.frame = 1;
        assert!(!same_picture(&a, &b));
        a.frame = 1;
        b.visible = true;
        b.flip_y = true;
        assert!(!same_picture(&a, &b));
        // The head is the map without the content of its tiles, and two maps of one head
        // differ only there.
        assert!(head(&map).tiles.is_empty());
        assert_eq!(head(&map), head(&now));
        let mut other = map.clone();
        other.sheet = "road".into();
        assert_ne!(head(&map), head(&other));
        other = map.clone();
        other.cells = [2, 3];
        assert_ne!(head(&map), head(&other));
    }
}
