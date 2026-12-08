//! Junction patches: where three or more roads that flatten the ground meet, one level
//! surface blended into each road's flattening (`crate::flatten`, *Junction patches*).
//!
//! **Found from the roads, never stored.** The ends of every flattening road and the points
//! where two of them cross are gathered into places: points within
//! [`ROAD_JUNCTION_TOLERANCE_M`] of one another are one place, and a road whose centre line
//! passes within that distance of the place's centre meets there too. Where three or more roads
//! meet at one place it is a junction ([`RoadJunction`]): its patch is the disc round the
//! centre that covers every end that meets there, its roads are in id order, and the patch is
//! drawn with the look of the road among them that draws on top (the highest tier, the lowest
//! id on a tie). Two roads that meet keep the tier rule: no patch.
//!
//! **The ground.** [`crate::flatten`] levels the patch to one height, the mean of its roads'
//! profiles at the centre, and blends from that level into the ground the roads made over the
//! widest shoulder among them. The patch's disc and that blend lie inside the zone of every
//! road that meets there ([`crate::flatten::Flattener::zone`]), so a change to any of them
//! makes the whole patch's tiles dirty.
//!
//! **The surface.** [`RoadJunction::drape`] gives the patch as a surface over the terrain's
//! triangles, a tier's step above every road that meets and the paint on each of them, with
//! the texture coordinates of an image laid on the ground plane: the roads pass under its rim,
//! so their meshes join it without a gap and never lie in its plane.

use crate::flatten::Flattener;
use crate::limits::{
    MARKING_LIFT_M, ROAD_JUNCTION_EDGES, ROAD_JUNCTION_ROADS_MAX, ROAD_JUNCTION_TOLERANCE_M,
    ROAD_TIER_STEP_M, ROAD_TILE_ALONG_M,
};
use crate::road::drape_patch;
use crate::road::{Road, RoadMaterial};
use crate::{DrapeStats, DrapedPolygon, EntityId, HeightField, RoadMesh, World, WorldError};
use gamecraft_math::Portable;
use std::collections::BTreeMap;

/// Where three or more roads that flatten the ground meet: a junction patch. Found by
/// [`World::road_junctions`] and [`crate::flatten::Plan`], never stored.
#[derive(Clone, Debug, PartialEq)]
pub struct RoadJunction {
    /// The centre of the patch, world `[x, z]`.
    pub centre: [f64; 2],
    /// The radius of the level patch, metres: it covers every end that meets here.
    pub radius: f64,
    /// The roads that meet, in id order.
    pub roads: Vec<EntityId>,
    /// The road whose look the patch takes: the one that draws on top where they meet.
    pub top: EntityId,
    /// The metres the surface lies above the ground: above every road that meets (its lift
    /// and its tier's step) and the paint on each of them.
    pub offset: f64,
    /// How far beyond the patch the ground blends into what the roads made, metres: the
    /// widest shoulder among the roads.
    pub shoulder: f64,
    /// The most the patch may raise or lower the ground, metres: the widest limit among the
    /// roads, none when any of them has none.
    pub max_cut_m: Option<f64>,
    /// The roads that meet, each with the station of the foot of the centre on its centre
    /// line: where its profile is read for the patch's level.
    pub(crate) meetings: Vec<Meeting>,
    /// The look of the top road: the tile of its material on the ground plane.
    pub(crate) tile: [f64; 2],
}

/// A road at a junction: where the patch's centre lies on its centre line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Meeting {
    /// The road.
    pub road: EntityId,
    /// The station of the foot of the centre on the centre line, metres from its start.
    pub s: f64,
}

/// A point where roads meet: the end of a road, or where two cross.
struct Place {
    at: [f64; 2],
    /// Half the width of the widest road at the point, metres.
    half: f64,
    /// The roads, by their index among the flatteners.
    roads: Vec<usize>,
}

impl RoadJunction {
    /// How far the patch reaches: the disc and the blend beyond it, metres.
    pub(crate) fn reach(&self) -> f64 {
        self.radius + self.shoulder
    }

    /// The box round the patch and its blend, `(min [x, z], max [x, z])`.
    pub(crate) fn box_(&self) -> ([f64; 2], [f64; 2]) {
        let r = self.reach();
        (
            [self.centre[0] - r, self.centre[1] - r],
            [self.centre[0] + r, self.centre[1] + r],
        )
    }

    /// The level patch's surface over the terrain `field`, handed to `emit` polygon by
    /// polygon as a road's surface is ([`crate::Road::drape`]): convex, counter-clockwise seen
    /// from above, every vertex at the ground plus [`Self::offset`], with the terrain's
    /// interpolated normal and the texture coordinates of the top road's image laid on the
    /// ground plane: `u` the metres along x over the tile's, `v` the metres along z over its
    /// across. Beyond the terrain the patch is not drawn. An error, before anything is
    /// emitted, when it would take more than [`crate::limits::ROAD_DRAPE_WORK_MAX`] clips.
    pub fn drape(
        &self,
        field: &HeightField,
        emit: &mut dyn FnMut(&DrapedPolygon<'_>),
    ) -> Result<DrapeStats, WorldError> {
        let step = core::f64::consts::TAU / ROAD_JUNCTION_EDGES as f64;
        let mut ring = Vec::with_capacity(ROAD_JUNCTION_EDGES);
        for k in 0..ROAD_JUNCTION_EDGES {
            let (sin, cos) = (step * k as f64).psin_cos();
            ring.push([
                self.centre[0] + self.radius * cos,
                self.centre[1] + self.radius * sin,
            ]);
        }
        drape_patch(
            &ring,
            self.centre,
            self.tile,
            self.offset,
            self.top,
            field,
            emit,
        )
    }

    /// The patch as one indexed mesh ([`Self::drape`], each polygon a fan).
    pub fn mesh(&self, field: &HeightField) -> Result<RoadMesh, WorldError> {
        let mut mesh = RoadMesh::default();
        mesh.stats = self.drape(field, &mut |p| mesh.push(p))?;
        Ok(mesh)
    }
}

/// Every junction among `flatteners` (any order), with their roads' `roads` by entity for
/// the look and the height of the patch: in a fixed order, by centre, then radius, then roads.
pub(crate) fn junctions_of(
    flatteners: &[Flattener],
    roads: &BTreeMap<EntityId, &Road>,
) -> Vec<RoadJunction> {
    let places = places_of(flatteners);
    let mut out: Vec<RoadJunction> = Vec::new();
    for group in groups_of(&places) {
        if let Some(junction) = junction_of(flatteners, roads, &places, &group) {
            out.push(junction);
        }
    }
    out.sort_by(|a, b| {
        a.centre[0]
            .total_cmp(&b.centre[0])
            .then(a.centre[1].total_cmp(&b.centre[1]))
            .then(a.radius.total_cmp(&b.radius))
            .then(a.roads.cmp(&b.roads))
    });
    out
}

/// Gives every flattener the junctions it meets, in the order of [`junctions_of`], and grows
/// its zone over them. The order of `flatteners` stays.
pub(crate) fn attach(
    flatteners: &mut [Flattener],
    roads: &BTreeMap<EntityId, &Road>,
) -> Vec<RoadJunction> {
    let junctions = junctions_of(flatteners, roads);
    for f in flatteners.iter_mut() {
        f.junctions = junctions
            .iter()
            .filter(|j| j.roads.contains(&f.id))
            .cloned()
            .collect();
        for j in &f.junctions {
            let (lo, hi) = j.box_();
            f.zone = (
                [f.zone.0[0].min(lo[0]), f.zone.0[1].min(lo[1])],
                [f.zone.1[0].max(hi[0]), f.zone.1[1].max(hi[1])],
            );
        }
    }
    junctions
}

impl World {
    /// The junction patches of the roads that flatten the ground: where three or more of them
    /// meet ([`RoadJunction`]), in a fixed order. Nothing is stored: the patches follow from
    /// the roads alone.
    pub fn road_junctions(&self) -> Vec<RoadJunction> {
        let roads: BTreeMap<EntityId, &Road> = self
            .entities()
            .filter_map(|e| e.road().map(|r| (e.id, r)))
            .collect();
        junctions_of(&self.flatteners(), &roads)
    }
}

/// The tile of a road's material on the ground plane: the metres its image spans along x
/// (`u`) and along z (`v`). Its `repeat_m` when it names one; else [`ROAD_TILE_ALONG_M`]
/// along and the road's own `width` across, as the road's own texture coordinates do; a road
/// without a material spans [`ROAD_TILE_ALONG_M`] both ways.
pub(crate) fn planar_tile(material: Option<&RoadMaterial>, width: f64) -> [f64; 2] {
    let positive = |v: f64, fallback: f64| {
        if v.is_finite() && v > 0.0 {
            v
        } else {
            fallback
        }
    };
    match material {
        None => [ROAD_TILE_ALONG_M; 2],
        Some(m) => match m.repeat_m {
            Some([along, across]) => [
                positive(along, ROAD_TILE_ALONG_M),
                positive(across, ROAD_TILE_ALONG_M),
            ],
            None => [ROAD_TILE_ALONG_M, positive(width, ROAD_TILE_ALONG_M)],
        },
    }
}

/// Every end of every flattener and every point where two of them cross.
fn places_of(flatteners: &[Flattener]) -> Vec<Place> {
    let mut places: Vec<Place> = Vec::new();
    for (k, f) in flatteners.iter().enumerate() {
        for (at, half) in f.ends() {
            places.push(Place {
                at,
                half,
                roads: vec![k],
            });
        }
    }
    for a in 0..flatteners.len() {
        let Some(fa) = flatteners.get(a) else {
            continue;
        };
        for b in a + 1..flatteners.len() {
            let Some(fb) = flatteners.get(b) else {
                continue;
            };
            if !boxes_meet(fa.zone, fb.zone) {
                continue;
            }
            for (at, half) in fa.crossings(fb) {
                places.push(Place {
                    at,
                    half,
                    roads: vec![a, b],
                });
            }
        }
    }
    places
}

/// The places in groups: every two points within the tolerance of each other are in one group
/// (a point joins every group it lies near, and those groups become one).
fn groups_of(places: &[Place]) -> Vec<Vec<usize>> {
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for (i, p) in places.iter().enumerate() {
        let near = |group: &Vec<usize>| {
            group.iter().any(|&q| {
                places
                    .get(q)
                    .is_some_and(|o| distance(p.at, o.at) <= ROAD_JUNCTION_TOLERANCE_M)
            })
        };
        let hits: Vec<usize> = groups
            .iter()
            .enumerate()
            .filter_map(|(g, group)| near(group).then_some(g))
            .collect();
        let Some(&at) = hits.first() else {
            groups.push(vec![i]);
            continue;
        };
        let mut merged = vec![i];
        for &g in &hits {
            if let Some(group) = groups.get(g) {
                merged.extend_from_slice(group);
            }
        }
        for &g in hits.iter().rev() {
            groups.remove(g);
        }
        groups.insert(at, merged);
    }
    groups
}

/// The junction at the points of `group`, if three or more roads meet there.
fn junction_of(
    flatteners: &[Flattener],
    by_id: &BTreeMap<EntityId, &Road>,
    places: &[Place],
    group: &[usize],
) -> Option<RoadJunction> {
    let mut centre = [0.0; 2];
    let mut count = 0.0;
    for &i in group {
        if let Some(p) = places.get(i) {
            centre[0] += p.at[0];
            centre[1] += p.at[1];
            count += 1.0;
        }
    }
    if count == 0.0 {
        return None;
    }
    centre[0] /= count;
    centre[1] /= count;
    // The roads with a point here, then every road whose centre line passes within the
    // tolerance of the centre.
    let mut roads: Vec<usize> = Vec::new();
    for &i in group {
        if let Some(p) = places.get(i) {
            for &r in &p.roads {
                if !roads.contains(&r) {
                    roads.push(r);
                }
            }
        }
    }
    for (r, f) in flatteners.iter().enumerate() {
        let d = f.distance(centre[0], centre[1]).0;
        if d <= ROAD_JUNCTION_TOLERANCE_M && !roads.contains(&r) {
            roads.push(r);
        }
    }
    roads.sort_unstable();
    if roads.len() < 3 || roads.len() > ROAD_JUNCTION_ROADS_MAX {
        return None;
    }
    let mut radius = 0.0f64;
    for &i in group {
        if let Some(p) = places.get(i) {
            radius = radius.max(distance(p.at, centre) + p.half);
        }
    }
    let mut meetings = Vec::with_capacity(roads.len());
    let mut ids = Vec::with_capacity(roads.len());
    let mut offset = 0.0f64;
    let mut shoulder = 0.0f64;
    let mut max_cut: Option<f64> = Some(0.0);
    // The flatteners are in tier order (the higher tier later), so the last road is the one
    // that draws on top.
    let mut top: Option<(&Road, EntityId)> = None;
    for &r in &roads {
        let f = flatteners.get(r)?;
        let road = by_id.get(&f.id).copied()?;
        let (_, s) = f.distance(centre[0], centre[1]);
        radius = radius.max(f.half_at(s));
        meetings.push(Meeting { road: f.id, s });
        ids.push(f.id);
        offset = offset.max(road.surface_offset_m());
        shoulder = shoulder.max(f.flatten().shoulder_m);
        max_cut = match (max_cut, f.flatten().max_cut_m) {
            (None, _) | (_, None) => None,
            (Some(a), Some(b)) => Some(a.max(b)),
        };
        top = Some((road, f.id));
    }
    let (top, top_id) = top?;
    Some(RoadJunction {
        centre,
        radius,
        roads: ids,
        top: top_id,
        offset: offset + MARKING_LIFT_M + ROAD_TIER_STEP_M,
        shoulder,
        max_cut_m: max_cut,
        meetings,
        tile: planar_tile(top.material.as_ref(), top.width_m),
    })
}

fn distance(a: [f64; 2], b: [f64; 2]) -> f64 {
    ((a[0] - b[0]) * (a[0] - b[0]) + (a[1] - b[1]) * (a[1] - b[1])).sqrt()
}

use crate::flatten::boxes_meet;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tile_follows_the_material() {
        assert_eq!(planar_tile(None, 7.0), [ROAD_TILE_ALONG_M; 2]);
        let plain = RoadMaterial::default();
        assert_eq!(planar_tile(Some(&plain), 7.0), [ROAD_TILE_ALONG_M, 7.0]);
        let tiled = RoadMaterial {
            repeat_m: Some([2.0, 3.0]),
            ..RoadMaterial::default()
        };
        assert_eq!(planar_tile(Some(&tiled), 7.0), [2.0, 3.0]);
    }
}
