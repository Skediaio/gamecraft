//! Road surfaces as meshes for the renderer, GPU-free: every `road` of a world draped on its
//! terrain ([`gamecraft_world::Road::drape`]) and merged into one mesh per terrain chunk of
//! [`mesh::TERRAIN_CHUNK_CELLS`] cells, look ([`RoadLook`]: a flat colour, or a material) and,
//! for a road with `ruts`, band (the sunk wheel tracks, darkened: [`RutLook`]), so a city of
//! thousands of roads is a few dozen draws that the renderer culls chunk by chunk. A road with
//! a `material` or `wear` gets texture coordinates in tiles of its image
//! ([`gamecraft_world::Road::drape_textured`]); the images themselves are uploaded by
//! [`crate::road_surface`]. A road without a `material`, `wear` and `ruts` is the mesh it
//! always was.

use crate::mesh::{self, MeshData};
use gamecraft_world::{HeightField, Road, World};
use std::collections::BTreeMap;

/// What the surfaces of one chunk look like: a flat colour, or images with a tint and wear.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum RoadLook {
    /// The road's `color` and nothing else: no images, no texture coordinates.
    Flat([u32; 3]),
    /// A road material: every road that names the same images, tile, tint and wear shares it.
    Textured(RoadSurface),
}

/// A road material as the renderer tells surfaces apart: the images a road's `material`
/// names, with its tile and tint and its `wear`, all by value (floating-point numbers as
/// their bits, so roads that look the same share one material whatever their ids).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct RoadSurface {
    /// The base colour image's path inside `assets/`, if any.
    pub base: Option<String>,
    /// The normal map's path inside `assets/`, if any.
    pub normal: Option<String>,
    /// The road's `color`, each channel's bits: the surface colour without a base image.
    pub color: [u32; 3],
    /// The tint, each channel's bits.
    pub tint: [u32; 3],
    /// The tile along the road, metres, as bits.
    pub along_m: u64,
    /// The tile across the road, metres, as bits: `repeat_m`'s, else the road's `width_m` (the
    /// place across is 0 to 1 there, however wide the road is).
    pub across_m: u64,
    /// The wear: the strength's and the scale's bits.
    pub wear: Option<(u64, u64)>,
}

impl RoadLook {
    /// The look of a road: flat without a `material` and `wear`, else its material.
    pub fn of(road: &Road) -> RoadLook {
        if road.material.is_none() && road.wear.is_none() {
            return RoadLook::Flat(road.color.map(f32::to_bits));
        }
        RoadLook::Textured(RoadSurface::of(road))
    }
}

impl RoadSurface {
    /// The surface of a road with a `material` or `wear`.
    pub fn of(road: &Road) -> RoadSurface {
        let material = road.material.as_ref();
        let tint = material.map_or([1.0; 3], |m| m.tint);
        let [along, across] = material.map_or(
            [gamecraft_world::limits::ROAD_TILE_ALONG_M, road.width_m],
            |m| m.tile_m(road.width_m),
        );
        RoadSurface {
            base: material.and_then(|m| m.base.clone()),
            normal: material.and_then(|m| m.normal.clone()),
            color: road.color.map(f32::to_bits),
            tint: tint.map(f32::to_bits),
            along_m: along.to_bits(),
            across_m: across.to_bits(),
            wear: road
                .wear
                .as_ref()
                .map(|w| (w.strength.to_bits(), w.scale_m.to_bits())),
        }
    }

    /// The paths inside `assets/` of the images it reads: the base image, then the normal map.
    pub fn files(&self) -> impl Iterator<Item = &str> {
        self.base.iter().chain(&self.normal).map(String::as_str)
    }

    /// The tile, metres: `[along, across]`.
    pub fn tile_m(&self) -> [f64; 2] {
        [f64::from_bits(self.along_m), f64::from_bits(self.across_m)]
    }

    /// The wear it was baked for, if any.
    pub fn wear(&self) -> Option<gamecraft_world::RoadWear> {
        self.wear
            .map(|(strength, scale_m)| gamecraft_world::RoadWear {
                strength: f64::from_bits(strength),
                scale_m: f64::from_bits(scale_m),
            })
    }

    /// The linear RGB the base colour map is multiplied by: the tint, times the road's color
    /// without a base image.
    pub fn factor(&self) -> [f32; 4] {
        let tint = self.tint.map(f32::from_bits);
        let factor = if self.base.is_some() {
            tint
        } else {
            let color = self.color.map(f32::from_bits);
            [tint[0] * color[0], tint[1] * color[1], tint[2] * color[2]]
        };
        [factor[0], factor[1], factor[2], 1.0]
    }

    /// For a sentence: the image it is known by.
    pub fn name(&self) -> &str {
        self.base
            .as_deref()
            .or(self.normal.as_deref())
            .unwrap_or("")
    }
}

/// The ruts of a road as their bands are drawn and told apart: the linear factor its look is
/// darkened by, as the bits of an `f32` ([`gamecraft_world::RoadRuts::shade`]). `None` for
/// the rest of the road.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct RutLook(u32);

impl RutLook {
    /// The ruts of a road, by how they darken it; `None` without ruts.
    pub fn of(road: &Road) -> Option<RutLook> {
        road.ruts
            .as_ref()
            .map(|r| RutLook((r.shade() as f32).to_bits()))
    }

    /// The linear factor the ruts darken the surface with.
    pub fn shade(&self) -> f32 {
        f32::from_bits(self.0)
    }
}

/// Where a polygon of a road's surface goes: its terrain chunk (row, column), its look and
/// the ruts it lies in.
type Place = ((usize, usize), RoadLook, Option<RutLook>);

/// The surfaces of one look in one terrain chunk.
#[derive(Clone, Debug, PartialEq)]
pub struct RoadChunk {
    /// The chunk: its column and row, in chunks of [`mesh::TERRAIN_CHUNK_CELLS`] cells.
    pub chunk: [usize; 2],
    /// What it looks like: a colour, or a material.
    pub look: RoadLook,
    /// The ruts the polygons lie in, when they do: the look darkened. `None` for the rest of
    /// the road and for a road without ruts.
    pub ruts: Option<RutLook>,
    /// The polygons as fans, world positions; texture coordinates for a material.
    pub mesh: MeshData,
}

/// Every road of a world as meshes, with what it took.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RoadMeshes {
    /// In (chunk row, chunk column, look) order.
    pub chunks: Vec<RoadChunk>,
    /// Roads drawn.
    pub roads: u64,
    /// Triangles of all chunks.
    pub triangles: u64,
    /// Terrain triangles the roads were clipped against (the work, AGENTS.md rule 18).
    pub clips: u64,
    /// Roads that are not drawn, as sentences.
    pub problems: Vec<String>,
}

/// The meshes of every road of `world` over `field` (`None`: the world has no terrain, and
/// roads are not drawn, with a problem line). Deterministic: the same world and field give
/// the same meshes, to the bit. A road without a `material` and `wear` is the mesh it always
/// was (no texture coordinates); one with either has them, in tiles of its image.
pub fn road_meshes(world: &World, field: Option<&HeightField>) -> RoadMeshes {
    let mut out = RoadMeshes::default();
    let roads: Vec<_> = world
        .entities()
        .filter_map(|e| Some((e, e.road()?)))
        .collect();
    if roads.is_empty() {
        return out;
    }
    let Some(field) = field else {
        out.problems.push(format!(
            "{} roads are not drawn: a road lies on the terrain and the world has none; add one \
             with terrain.set",
            roads.len()
        ));
        return out;
    };
    // The mesh of each (chunk, look), each at its own place, its key looked up once: a road's
    // polygons come in order along it, so the mesh written last is nearly always the next
    // one's too, and is asked for its key before the map is. The same polygons go to the same
    // meshes in the same order as when every one looked its mesh up.
    let mut meshes: Vec<MeshData> = Vec::new();
    // The mesh of each (chunk, look, ruts).
    let mut places: BTreeMap<Place, usize> = BTreeMap::new();
    let mut last: Option<(Place, usize)> = None;
    for (e, road) in roads {
        let look = RoadLook::of(road);
        // The ruts' look for a polygon in one of the tracks, none for the rest of the road.
        let ruts = RutLook::of(road);
        let mut emit = &mut |p: &gamecraft_world::DrapedPolygon<'_>| {
            let ruts = ruts.filter(|_| p.rut.is_some());
            let chunk = (
                p.row / mesh::TERRAIN_CHUNK_CELLS,
                p.col / mesh::TERRAIN_CHUNK_CELLS,
            );
            let kept = last
                .as_ref()
                .filter(|((at, of, in_ruts), _)| *at == chunk && *of == look && *in_ruts == ruts)
                .map(|(_, place)| *place);
            let place = match kept {
                Some(place) => place,
                None => {
                    let place = *places
                        .entry((chunk, look.clone(), ruts))
                        .or_insert_with(|| {
                            meshes.push(MeshData::default());
                            meshes.len() - 1
                        });
                    last = Some(((chunk, look.clone(), ruts), place));
                    place
                }
            };
            let Some(m) = meshes.get_mut(place) else {
                return;
            };
            let Ok(base) = u32::try_from(m.positions.len()) else {
                return;
            };
            let Ok(n) = u32::try_from(p.positions.len()) else {
                return;
            };
            if base.checked_add(n).is_none() {
                return;
            }
            m.positions
                .extend(p.positions.iter().map(|v| v.map(|c| c as f32)));
            m.normals
                .extend(p.normals.iter().map(|v| v.map(|c| c as f32)));
            if let RoadLook::Textured(_) = look {
                let uvs = m.uvs.get_or_insert_with(Vec::new);
                uvs.extend(p.uvs.iter().take(n as usize).map(|v| v.map(|c| c as f32)));
            }
            for i in 1..n.saturating_sub(1) {
                m.indices.extend([base, base + i, base + i + 1]);
            }
        };
        let result = match road.uv_scale() {
            None => road.drape(e, field, &mut emit),
            Some(uv) => road.drape_textured(e, field, uv, &mut emit),
        };
        match result {
            Ok(stats) => {
                out.roads += 1;
                out.triangles += stats.triangles;
                out.clips += stats.clips;
            }
            Err(err) => out.problems.push(format!(
                "The road of entity {} ({:?}) is not drawn: {err}.",
                e.id, e.name
            )),
        }
    }
    for (((row, col), look, ruts), place) in places {
        // A mesh without triangles (pieces of less than three points) is no chunk.
        let Some(mesh) = meshes.get_mut(place).map(std::mem::take) else {
            continue;
        };
        if !mesh.indices.is_empty() {
            out.chunks.push(RoadChunk {
                chunk: [col, row],
                look,
                ruts,
                mesh,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_world::{Component, EntityDraft, Road, Terrain, TerrainSource};

    /// A slope of 1 in 12 rising to the north with a cross slope, 256 m at 2 m cells.
    fn sloped() -> (World, HeightField) {
        let cols = 17u32;
        let heights: Vec<f64> = (0..cols * cols)
            .map(|i| {
                let (c, r) = (f64::from(i % cols), f64::from(i / cols));
                (16.0 - r) * 16.0 / 12.0 + c * 0.3 + if i % 4 == 0 { 0.8 } else { 0.0 }
            })
            .collect();
        let terrain = Terrain::new(
            256.0,
            2.0,
            TerrainSource::Grid {
                cols,
                rows: cols,
                heights: heights.into(),
            },
        );
        let field = terrain.build().unwrap();
        let mut world = World::new("roads", 1);
        world.terrain = Some(terrain);
        (world, field)
    }

    fn add(world: &mut World, road: Road) {
        world
            .add_entity(EntityDraft {
                components: vec![Component::Road(road)],
                ..EntityDraft::default()
            })
            .unwrap();
    }

    #[test]
    fn roads_are_merged_per_chunk_and_colour_and_counted() {
        let (mut world, field) = sloped();
        add(&mut world, Road::new(vec![[0.0, 120.0], [0.0, -120.0]]));
        add(
            &mut world,
            Road {
                tier: 1,
                ..Road::new(vec![[-120.0, 3.0], [120.0, -3.0]])
            },
        );
        add(
            &mut world,
            Road {
                color: [0.2, 0.15, 0.1],
                tier: 2,
                ..Road::new(vec![[-100.0, -100.0], [100.0, 100.0]])
            },
        );
        let built = road_meshes(&world, Some(&field));
        assert!(built.problems.is_empty(), "{:?}", built.problems);
        assert_eq!(built.roads, 3);
        // 64-cell chunks of 2 m: a 2 by 2 grid of chunks, the roads crossing at its centre, so
        // each chunk holds asphalt and a corner of the brown diagonal.
        let chunks: Vec<([usize; 2], bool)> = built
            .chunks
            .iter()
            .map(|c| {
                let color = match c.look {
                    RoadLook::Flat(color) => color.map(f32::from_bits),
                    RoadLook::Textured(_) => panic!("a flat road is not textured"),
                };
                (c.chunk, color == [0.2, 0.15, 0.1])
            })
            .collect();
        assert_eq!(
            chunks,
            [
                ([0, 0], false),
                ([0, 0], true),
                ([1, 0], false),
                ([1, 0], true),
                ([0, 1], false),
                ([0, 1], true),
                ([1, 1], false),
                ([1, 1], true),
            ]
        );
        let triangles: usize = built.chunks.iter().map(|c| c.mesh.triangle_count()).sum();
        assert_eq!(triangles as u64, built.triangles);
        // Each road on its own gives the same triangles.
        let alone: u64 = world
            .entities()
            .map(|e| e.road().unwrap().mesh(e, &field).unwrap().stats.triangles)
            .sum();
        assert_eq!(alone, built.triangles);
        assert!(built.clips >= built.triangles / 4, "{built:?}");
        // Every vertex lies the road's offset above the ground (f32 at the GPU boundary).
        for c in &built.chunks {
            // A flat road carries no texture coordinates: the mesh it always was.
            assert!(c.mesh.uvs.is_none());
            for p in &c.mesh.positions {
                let ground = field.height_at(f64::from(p[0]), f64::from(p[2])).unwrap();
                let above = f64::from(p[1]) - ground;
                assert!(above > 0.029 && above < 0.051, "{p:?}: {above}");
            }
        }
        // The same world, the same bytes.
        assert_eq!(road_meshes(&world, Some(&field)), built);
    }

    #[test]
    fn without_terrain_or_too_big_a_road_says_why() {
        let (mut world, field) = sloped();
        add(&mut world, Road::new(vec![[0.0, 10.0], [0.0, -10.0]]));
        let mut bare = world.clone();
        bare.terrain = None;
        let none = road_meshes(&bare, None);
        assert!(none.chunks.is_empty());
        assert!(
            none.problems[0].contains("terrain.set"),
            "{:?}",
            none.problems
        );
        // 200 m wide, corner to corner 64 times: far more clipping than one road may take.
        let zigzag = (0..64)
            .map(|i| {
                if i % 2 == 0 {
                    [-120.0, -120.0]
                } else {
                    [120.0, 120.0]
                }
            })
            .collect();
        add(
            &mut world,
            Road {
                width_m: 200.0,
                ..Road::new(zigzag)
            },
        );
        let built = road_meshes(&world, Some(&field));
        assert_eq!(built.roads, 1, "the small road is still drawn");
        assert!(
            built.problems[0].contains("entity 2"),
            "{:?}",
            built.problems
        );
    }

    /// An asphalt material: images, a tile of 2 by 4 m and a tint.
    fn asphalt() -> Road {
        let mut r = Road::new(vec![[-100.0, 0.0], [100.0, 4.0]]);
        r.material = Some(gamecraft_world::RoadMaterial {
            base: Some("roads/asphalt.png".into()),
            normal: Some("roads/asphalt_n.png".into()),
            repeat_m: Some([2.0, 4.0]),
            tint: [0.9, 0.9, 0.8],
        });
        r
    }

    /// A dirt lane with wear only: its own colour, shaded.
    fn lane() -> Road {
        let mut r = Road::new(vec![[-60.0, 60.0], [60.0, -60.0]]);
        r.color = [0.25, 0.2, 0.12];
        r.wear = Some(gamecraft_world::RoadWear {
            strength: 0.5,
            scale_m: 3.0,
        });
        r
    }

    #[test]
    fn a_road_with_a_material_or_wear_is_textured_in_tiles_of_its_image() {
        let (mut world, field) = sloped();
        let (asphalt, lane) = (asphalt(), lane());
        add(&mut world, asphalt.clone());
        // The same images and numbers on a road of another width: the same look.
        let mut twin = Road::new(vec![[0.0, -100.0], [0.0, 100.0]]);
        twin.width_m = 9.0;
        twin.material = asphalt.material.clone();
        add(&mut world, twin);
        add(&mut world, lane.clone());
        add(&mut world, Road::new(vec![[0.0, 50.0], [0.0, 90.0]]));
        let built = road_meshes(&world, Some(&field));
        assert!(built.problems.is_empty(), "{:?}", built.problems);
        assert_eq!(built.roads, 4);
        let flat = RoadLook::Flat([0.05f32, 0.05, 0.055].map(f32::to_bits));
        let asphalt_look = RoadLook::Textured(RoadSurface::of(&asphalt));
        let lane_look = RoadLook::Textured(RoadSurface::of(&lane));
        assert_ne!(asphalt_look, lane_look);
        for c in &built.chunks {
            let known = [&flat, &asphalt_look, &lane_look];
            assert!(known.contains(&&c.look), "{:?} in {:?}", c.look, c.chunk);
            if let RoadLook::Textured(_) = c.look {
                let n = c.mesh.positions.len();
                let uvs = c.mesh.uvs.as_ref().expect("a textured chunk has uvs");
                assert_eq!(uvs.len(), n);
                // In tiles: 4 m across on the 6 m road (0 to 1.5) and on its 9 m twin (0 to 2.25).
                let bad = uvs.iter().find(|uv| {
                    !uv.iter().all(|c| c.is_finite()) || !(-1e-4..=2.25 + 1e-4).contains(&uv[1])
                });
                assert!(bad.is_none(), "{bad:?}");
            } else {
                assert!(c.mesh.uvs.is_none(), "a flat road is not textured");
            }
        }
        for look in [&flat, &asphalt_look, &lane_look] {
            assert!(
                built.chunks.iter().any(|c| &c.look == look),
                "{look:?} has no chunk"
            );
        }
        let keys: std::collections::BTreeSet<([usize; 2], String)> = built
            .chunks
            .iter()
            .map(|c| (c.chunk, format!("{:?}", c.look)))
            .collect();
        assert_eq!(keys.len(), built.chunks.len(), "a look once per chunk");
        // In tiles. The asphalt (6 m wide by default) repeats every 2 m along and every 4 m
        // across: v runs 0 to 0.75 on its south side (and on to 1.5 at the north edge).
        let chunk = &built
            .chunks
            .iter()
            .find(|c| {
                c.look == asphalt_look
                    && c.mesh.positions.iter().any(|p| p[2] < 0.0 && p[0] < -40.0)
            })
            .unwrap();
        let length = (200.0f64 * 200.0 + 16.0).sqrt();
        let uvs = chunk.mesh.uvs.as_ref().unwrap();
        for (i, (p, uv)) in chunk.mesh.positions.iter().zip(uvs).enumerate() {
            if p[2] >= 0.0 || p[0] >= -40.0 {
                continue;
            }
            // On the south side the road runs from z = (x + 100) / 50 - 3 to that minus 0.
            let (x, z) = (f64::from(p[0]) + 100.0, f64::from(p[2]));
            // Before the first point (the round start) u is 0.
            let along = (x * (200.0 / length) + z * (4.0 / length)).max(0.0);
            assert!(
                (f64::from(uv[0]) - along / 2.0).abs() < 0.01,
                "{p:?} {uv:?}"
            );
            // The left of the road is +z: the lateral offset is the projection on perp(u).
            let across = (z * 200.0 - x * 4.0) / length;
            let want = (0.5 + across / 6.0) * 6.0 / 4.0;
            assert!(
                (f64::from(uv[1]) - want).abs() < 0.01,
                "{p:?} {uv:?}: across {across}, v {want} (vertex {i})"
            );
        }
        // The lane, 6 m wide with the tile left out: once across, 4 m along.
        let chunk = &built.chunks.iter().find(|c| c.look == lane_look).unwrap();
        for (p, uv) in chunk
            .mesh
            .positions
            .iter()
            .zip(chunk.mesh.uvs.as_ref().unwrap())
        {
            assert!((-1e-5..=1.0 + 1e-5).contains(&uv[1]), "{p:?} {uv:?}");
            // The distance walked along the centre line, from (-60, 60) to (60, -60).
            let (x, z) = (f64::from(p[0]) + 60.0, 60.0 - f64::from(p[2]));
            let along = (x + z) / 2f64.sqrt();
            assert!(
                (f64::from(uv[0]) - (along / 4.0).max(0.0)).abs() < 0.01,
                "{p:?} {uv:?}"
            );
        }
        // The look's fields: the tile, the wear, the factor the image is multiplied by.
        let RoadLook::Textured(surface) = &asphalt_look else {
            panic!()
        };
        assert_eq!(surface.tile_m(), [2.0, 4.0]);
        assert_eq!(surface.wear(), None);
        assert_eq!(surface.factor(), [0.9, 0.9, 0.8, 1.0]);
        assert_eq!(
            surface.files().collect::<Vec<_>>(),
            ["roads/asphalt.png", "roads/asphalt_n.png"]
        );
        let RoadLook::Textured(surface) = &lane_look else {
            panic!()
        };
        assert_eq!(surface.tile_m(), [4.0, 6.0]);
        assert_eq!(
            surface.wear(),
            Some(gamecraft_world::RoadWear {
                strength: 0.5,
                scale_m: 3.0
            })
        );
        assert_eq!(surface.base, None);
        assert!((surface.factor()[0] - 0.25).abs() < 1e-6);
        assert_eq!(surface.name(), "");
        // The same world, the same bits.
        assert_eq!(road_meshes(&world, Some(&field)), built);
    }
}
