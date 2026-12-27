//! The search for cover as it was before its lines were made fewer and cheaper: kept for the
//! tests only, as the reference the search of today is compared with
//! (`proof::it_answers_what_it_did`), answer for answer: place, score and order. It is the
//! picker of the 24th of December 2026 with its counting taken out and nothing else; it
//! counts nowhere and is in no build that is not a test of this crate.

use super::*;

/// The whole query as it was: [`evaluate`] without its lines memory and without counting.
pub(crate) fn evaluate_reference(
    world: &World,
    heights: Option<&HeightField>,
    standing: Option<Standing<'_>>,
    solids: &Solids,
    plants: &BTreeMap<String, PlantSpecies>,
    ask: &CoverAsk<'_>,
) -> Vec<CoverPoint> {
    let threats: Vec<Threat> = ask
        .threats
        .iter()
        .filter(|t| t.point.iter().all(|v| v.is_finite()))
        .take(MAX_COVER_THREATS)
        .copied()
        .collect();
    let sane = ask.feet.iter().all(|v| v.is_finite())
        && [
            ask.height_m,
            ask.chest_m,
            ask.eye_m,
            ask.radius_m,
            ask.search_m,
        ]
        .iter()
        .all(|v| v.is_finite() && *v >= 0.0)
        && ask.search_m > 0.0;
    if threats.is_empty() || !sane {
        return Vec::new();
    }
    let seated = ask
        .seated
        .filter(|body| body.eye.iter().chain(&body.chest).all(|v| v.is_finite()));
    let picker = OldPicker {
        world,
        heights,
        index: standing.map(|s| s.index),
        standing,
        solids,
        plants,
        ask,
        threats: &threats,
        seated,
        stopped: Cell::new(None),
    };
    picker.run()
}

struct OldPicker<'a> {
    world: &'a World,
    heights: Option<&'a HeightField>,
    index: Option<&'a SpatialIndex>,
    /// The index as the lines of this query ask it.
    standing: Option<Standing<'a>>,
    solids: &'a Solids,
    plants: &'a BTreeMap<String, PlantSpecies>,
    ask: &'a CoverAsk<'a>,
    threats: &'a [Threat],
    /// The character's body where it sits, for the candidate where it is ([`CoverAsk::seated`]).
    seated: Option<SeatedBody>,
    /// What the last line of [`Picker::sees`] that was blocked stopped at: the next one, a step
    /// aside, often stops there too.
    stopped: Cell<Option<EntityId>>,
}

impl OldPicker<'_> {
    fn run(&self) -> Vec<CoverPoint> {
        let candidates = self.candidates();
        let mut points: Vec<CoverPoint> = candidates
            .into_iter()
            .filter_map(|seed| match seed {
                Seed::Point { xz, source, around } => {
                    // Where it sits, it sits: a seated body is weighed as it sits there.
                    let body = match (source, self.seated) {
                        (CoverSource::Here, Some(seated)) => Body::as_seated(self.ask, seated),
                        _ => Body::as_asked(self.ask),
                    };
                    match around {
                        // Behind a solid: the place for the body that fits behind it (a low
                        // wall hides a crouched body where it sees a standing one).
                        Some(owner) => self.behind_a_wall(xz, source, owner),
                        None => self.weigh(xz, source, None, &body),
                    }
                }
                Seed::Trunk { at, trunk, owner } => self.trunk_place(at, trunk, owner),
            })
            .collect();
        sort_best_first(&mut points);
        let search = self.ask.search_m;
        let w = self.concealment_weight();
        let checked = self.checked(&points);
        for &i in &checked {
            let Some(c) = points.get_mut(i) else {
                continue;
            };
            let (reachable, via, length) = self.way(c.point);
            c.reachable = Some(reachable);
            c.via = via;
            c.distance_m = length;
            c.score = W_PROTECTION * (c.protection + w * c.concealment)
                - W_DISTANCE * length / search
                - W_CROWDING * c.crowding
                - if reachable { 0.0 } else { UNREACHABLE_PENALTY };
        }
        sort_best_first(&mut points);
        // The peeks, best first, of the candidates whose way was checked and that can be
        // reached: at most [`MAX_PEEK_CHECKS`], and with a `towards` every one of them (the
        // budget of a bound is at most twice the cycle's).
        let mut order: Vec<(f64, usize)> = checked
            .into_iter()
            .filter_map(|i| points.get(i).map(|c| (score_key(c), i)))
            .collect();
        order.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        for (_, i) in order {
            let Some(c) = points.get_mut(i) else {
                continue;
            };
            if c.reachable != Some(true) {
                continue;
            }
            // It stands up to fire: behind a trunk, where it hides crouched or lying, its eyes
            // in the peek are a standing character's.
            let eye_m = if c.stance == Stance::Stand {
                self.ask.eye_m
            } else {
                Body::in_stance(self.ask, Stance::Stand).eye_rise
            };
            c.peek = self.peek(c.point, eye_m);
            if c.peek.is_some() {
                c.score += W_PEEK;
            }
        }
        sort_best_first(&mut points);
        points
    }

    /// The place at `xz` by the solid `owner` for the body that fits behind it (the module
    /// docs), `None` where it cannot stand. Weighed as the character is, the place is what it
    /// always was while that body is fully hidden there and stands tall. A body that is down
    /// (ordered into a stance, or on its way into one: a character is asked with the posture
    /// it has) is hidden where a standing one is seen, so the place is weighed again for the
    /// body standing tall, and where that one is hidden it is cover standing, as for anybody.
    /// Where the standing body is seen there, the place is weighed for the crouched body
    /// ([`Body::in_stance`]) and is the crouched body's when that is hidden there at least as
    /// well as the character is (a low wall); else it is the place as it was, in the stance
    /// the character is in. A fallen trunk says the stance of its places by its own rule
    /// ([`Picker::trunk_place`]) and the places around it are left as they were.
    fn behind_a_wall(
        &self,
        xz: [f64; 2],
        source: CoverSource,
        owner: EntityId,
    ) -> Option<CoverPoint> {
        let found = self.weigh(xz, source, Some(owner), &Body::as_asked(self.ask))?;
        if self.world.entity(owner).and_then(trunk).is_some() {
            return Some(found);
        }
        let down = self.ask.upright.is_finite() && self.ask.upright < 1.0;
        if found.protection >= 1.0 && !down {
            return Some(found);
        }
        if down {
            // A wall, whoever asks: standing where it hides a standing body.
            let standing = self.weigh(
                xz,
                source,
                Some(owner),
                &Body::in_stance(self.ask, Stance::Stand),
            );
            if let Some(s) = standing.filter(|s| s.protection >= 1.0) {
                return Some(if found.protection >= 1.0 { found } else { s });
            }
        }
        match self.weigh(
            xz,
            source,
            Some(owner),
            &Body::in_stance(self.ask, Stance::Crouch),
        ) {
            // Hidden as it is and crouched, a body that is down has the crouch's place: it
            // rises to fire from it as a standing body does.
            Some(c) if c.protection > found.protection || (down && found.protection >= 1.0) => {
                Some(c)
            }
            _ => Some(found),
        }
    }

    /// Whether a candidate is a cover to bound to: a place that rings a solid and lies at
    /// least [`crate::teams::BOUND_BEHIND_M`] behind the solid's centre as `threat` sees it
    /// (that it is protected is asked in the score, and by the member that chooses), or a
    /// place the relief hides ([`CoverPoint::hidden_by_the_relief`], 2026-12-11: before, only
    /// a solid's places had their way looked for for a bound, and where more than eight
    /// candidates were hidden the dead ground ahead was never among the eight best by score,
    /// so it could not be reached). A point on the enemy's side of a wall is protected too
    /// where a further row shades it, and by progress it comes first: a bound there is a
    /// bound past the row, into the open.
    fn a_bound_cover(&self, c: &CoverPoint, threat: [f64; 3]) -> bool {
        c.hidden_by_the_relief()
            || (c.around.is_some()
                && shelter_m(self.world, self.solids, c, threat)
                    .is_some_and(|s| s >= crate::teams::BOUND_BEHIND_M))
    }

    /// The candidates whose way is checked (and whose peek is looked for when they can be
    /// reached): the [`MAX_PATH_CHECKS`] best by score, and, when the ask names a `towards`
    /// (the next cover of a team's bound), as many more among the covers to bound to
    /// ([`Picker::a_bound_cover`]: behind a solid, or hidden by the relief) that gain the
    /// most ground towards it: by step of [`crate::teams::BOUND_BAND_M`] of progress, of
    /// equal step the nearer, then the order they were made in. The best by score are the
    /// nearest: with cover in depth, the row ahead was never among them, and its way was
    /// never checked (2026-12-07).
    fn checked(&self, points: &[CoverPoint]) -> Vec<usize> {
        let mut checked: Vec<usize> = (0..points.len().min(MAX_PATH_CHECKS)).collect();
        let Some(towards) = self.ask.towards.filter(|p| p.iter().all(|v| v.is_finite())) else {
            return checked;
        };
        let Some(bearing) = bearing(self.ask.feet, towards) else {
            return checked;
        };
        let progress = |c: &CoverPoint| {
            (c.point[0] - self.ask.feet[0]) * bearing[0]
                + (c.point[2] - self.ask.feet[2]) * bearing[1]
        };
        // Progress in steps of [`crate::teams::BOUND_BAND_M`]: covers that gain as much count
        // as equals, and the nearest is checked first, as the member chooses (a bound takes
        // the shorter way, the taking of cover the nearest). Not by score: a member's own wall
        // points, crowded by the covers next to them, lost the forward set to the far ones
        // (2026-12-07).
        let band = |p: f64| (p / crate::teams::BOUND_BAND_M).floor();
        let mut forward: Vec<(f64, f64, usize)> = points
            .iter()
            .enumerate()
            .filter(|(_, c)| self.a_bound_cover(c, towards))
            .map(|(i, c)| (band(progress(c)), c.distance_m, i))
            .collect();
        forward.sort_by(|a, b| {
            b.0.total_cmp(&a.0)
                .then(a.1.total_cmp(&b.1))
                .then(a.2.cmp(&b.2))
        });
        for (_, _, i) in forward.into_iter().take(MAX_PATH_CHECKS) {
            if !checked.contains(&i) {
                checked.push(i);
            }
        }
        checked.sort_unstable();
        checked
    }

    /// The candidates, in the order of the module docs.
    fn candidates(&self) -> Vec<Seed> {
        let [fx, _, fz] = self.ask.feet;
        let search = self.ask.search_m;
        let mut out = vec![Seed::Point {
            xz: [fx, fz],
            source: CoverSource::Here,
            around: None,
        }];
        let clearance = self.ask.radius_m + COVER_CLEARANCE_M;
        // The solids nearest the character first (equals: the lower id). Where more solids
        // are near than the cap has points for, it is the farthest that go without, not the
        // ones made last (2026-12-07: the last row of a team's three rows of walls was made
        // last, and was never a candidate). Asked for a bound ([`CoverAsk::towards`]), a solid
        // counts nearer by half of how far it lies on towards the place to make progress
        // towards: from behind the second of three rows every wall of the two rows behind and
        // beside was nearer than the row ahead, took the whole cap, and the query never saw
        // the cover to bound to (2026-12-07).
        let bearing = self.ask.towards.and_then(|t| bearing(self.ask.feet, t));
        let around = match self.index {
            Some(index) => self.solids.ringed(index, [fx, fz], search, clearance),
            None => self.solids.with_owners().collect(),
        };
        let mut near: Vec<(f64, EntityId, &Solid)> = around
            .into_iter()
            .filter_map(|(id, s)| {
                let [cx, cz] = s.centre();
                let d = horizontal(self.ask.feet, [cx, self.ask.feet[1], cz]);
                let d = match bearing {
                    Some([ux, uz]) if d.is_finite() => d - ((cx - fx) * ux + (cz - fz) * uz) / 2.0,
                    _ => d,
                };
                d.is_finite().then_some((d, id, s))
            })
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let mut trunks = 0usize;
        let mut trunk_done: BTreeSet<EntityId> = BTreeSet::new();
        for (_, owner, s) in near {
            let [cx, cz] = s.centre();
            let (dx, dz) = (cx - fx, cz - fz);
            if (dx * dx + dz * dz).sqrt() > search + s.reach() + clearance {
                continue;
            }
            for p in s.around(clearance) {
                if out.len() >= MAX_COVER_CANDIDATES {
                    return out;
                }
                if self.within(p) {
                    out.push(Seed::Point {
                        xz: p,
                        source: CoverSource::Solid,
                        around: Some(owner),
                    });
                }
            }
            // A lying trunk: the places along its axis, each weighed for the body that fits
            // behind it ([`Picker::trunk_place`]). A solid is listed once per part, and a
            // shape is one part: the trunk is taken once.
            if trunks >= MAX_TRUNK_PLACES
                || out.len() >= MAX_COVER_CANDIDATES
                || !trunk_done.insert(owner)
            {
                continue;
            }
            let Some(t) = self.world.entity(owner).and_then(trunk) else {
                continue;
            };
            let (ax, az) = (t.from[0], t.from[2]);
            let (ex, ez) = (t.to[0] - ax, t.to[2] - az);
            let length = (ex * ex + ez * ez).sqrt();
            if !length.is_finite() {
                continue;
            }
            let steps = (length / LINE_PLACE_STEP_M).ceil().max(1.0);
            for k in 0..=steps as usize {
                if trunks >= MAX_TRUNK_PLACES || out.len() >= MAX_COVER_CANDIDATES {
                    break;
                }
                let share = k as f64 / steps;
                out.push(Seed::Trunk {
                    at: [ax + ex * share, az + ez * share],
                    trunk: t,
                    owner,
                });
                trunks += 1;
            }
        }
        // In and behind the plants whose crown covers a chest: concealment (the module docs).
        // A weight of 0 leaves the leaves out of it altogether: the list is the one without a
        // table of species.
        if !self.plants.is_empty()
            && self.concealment_weight() > 0.0
            && let Some(index) = self.index
        {
            let hedges = vegetation::has_hedges(self.plants);
            let mut plants = 0;
            for id in index.near([fx, fz], search) {
                if plants >= MAX_PLANT_CANDIDATES || out.len() >= MAX_COVER_CANDIDATES {
                    break;
                }
                let Some(e) = self.world.entity(id) else {
                    continue;
                };
                let Some((centre, axes)) = self.bush(e) else {
                    continue;
                };
                // A plant that stands in a hedge is one line of leaves with its neighbours:
                // its places are the hedge's, below.
                if hedges
                    && !vegetation::hedge_neighbours(self.world, self.index, e, self.plants)
                        .is_empty()
                {
                    continue;
                }
                plants += 1;
                let mut points = vec![[e.position[0], e.position[2]]];
                if let Some(t) = self.threats.first() {
                    // Behind the crown, as the first threat sees it: just clear of the leaves.
                    if let Some(p) = self.behind([centre[0], centre[2]], axes[0], t) {
                        points.push(p);
                    }
                }
                for p in points {
                    if out.len() >= MAX_COVER_CANDIDATES {
                        return out;
                    }
                    if self.within(p) {
                        out.push(Seed::Point {
                            xz: p,
                            source: CoverSource::Plant,
                            around: None,
                        });
                    }
                }
            }
            // Behind the hedges near it, as behind a wall: behind each plant of the row as
            // the first threat sees it, and across the gap to the next one, where the leaves
            // of the two are taken as one slab (the module docs). Each gap once, from its
            // plant of the lower id.
            if hedges {
                let mut places = 0usize;
                for id in index.near([fx, fz], search + vegetation::HEDGE_GAP_M) {
                    if places >= MAX_HEDGE_PLACES || out.len() >= MAX_COVER_CANDIDATES {
                        break;
                    }
                    let Some(e) = self.world.entity(id) else {
                        continue;
                    };
                    let neighbours =
                        vegetation::hedge_neighbours(self.world, self.index, e, self.plants);
                    if neighbours.is_empty() {
                        continue;
                    }
                    let Some((centre, axes)) = self.bush(e) else {
                        continue;
                    };
                    places += 1;
                    let Some(t) = self.threats.first() else {
                        break;
                    };
                    let own = [e.position[0], e.position[2]];
                    let mut points = Vec::new();
                    if let Some(p) = self.behind([centre[0], centre[2]], axes[0], t) {
                        points.push((p, 0usize));
                    }
                    // Where the other plants of the hedge stand.
                    let row: Vec<(EntityId, [f64; 2])> = neighbours
                        .iter()
                        .filter_map(|&n| {
                            self.world
                                .entity(n)
                                .map(|o| (n, [o.position[0], o.position[2]]))
                        })
                        .collect();
                    for &(n, at) in row.iter().filter(|(n, _)| *n > e.id) {
                        let (dx, dz) = (at[0] - own[0], at[1] - own[1]);
                        let gap = (dx * dx + dz * dz).sqrt();
                        if !(gap.is_finite() && gap > LINE_PLACE_STEP_M) {
                            continue;
                        }
                        let Some(other) = self.world.entity(n) else {
                            continue;
                        };
                        // No wider than the narrower crown of the two.
                        let width = other
                            .plant()
                            .and_then(|p| self.plants.get(&p.species))
                            .and_then(|s| vegetation::crown(other, s))
                            .map_or(axes[0], |(_, a)| axes[0].min(a[0]));
                        // The gap to the next plant of the row only: a plant two along is a
                        // neighbour too, but where one stands over the slab between the two (a
                        // row planted tighter than the step) the middle of that "gap" is that
                        // plant's own place, made above. Until 2026-12-09 it was made a second
                        // time, and a long tight row spent its places on doubles.
                        let stands_over = |between: [f64; 2]| {
                            crate::ai::segment_distance(
                                [own[0], 0.0, own[1]],
                                [at[0], 0.0, at[1]],
                                [between[0], 0.0, between[1]],
                            ) <= width
                        };
                        if row.iter().any(|&(o, at_o)| o != n && stands_over(at_o)) {
                            continue;
                        }
                        let steps = (gap / LINE_PLACE_STEP_M).ceil();
                        for k in 1..steps as usize {
                            let share = k as f64 / steps;
                            if let Some(p) =
                                self.behind([own[0] + dx * share, own[1] + dz * share], width, t)
                            {
                                points.push((p, 1usize));
                            }
                        }
                    }
                    for (p, cost) in points {
                        if places >= MAX_HEDGE_PLACES || out.len() >= MAX_COVER_CANDIDATES {
                            break;
                        }
                        if self.within(p) {
                            out.push(Seed::Point {
                                xz: p,
                                source: CoverSource::Hedge,
                                around: None,
                            });
                            places += cost;
                        }
                    }
                }
            }
        }
        for r in [search / 2.0, search] {
            for i in 0..RING_SAMPLES {
                if out.len() >= MAX_COVER_CANDIDATES {
                    return out;
                }
                let angle = std::f64::consts::TAU * i as f64 / RING_SAMPLES as f64;
                let (s, c) = angle.psin_cos();
                out.push(Seed::Point {
                    xz: [fx + r * c, fz + r * s],
                    source: CoverSource::Ring,
                    around: None,
                });
            }
        }
        out
    }

    /// The crown of `e` where a character can hide: a plant of a species the table knows whose
    /// crown covers a standing character's chest (it begins at or below the chest and ends at
    /// or above it), as `(centre, semi-axes)`.
    fn bush(&self, e: &gamecraft_world::Entity) -> Option<([f64; 3], [f64; 3])> {
        let known = e
            .plant()
            .and_then(|plant| self.plants.get(&plant.species))?;
        let (centre, axes) = vegetation::crown(e, known)?;
        let chest = e.position[1] + self.ask.chest_m;
        (centre[1] - axes[1] <= chest && centre[1] + axes[1] >= chest).then_some((centre, axes))
    }

    /// The weight of concealment in the score: the ask's, within 0 to 1; a number that is not
    /// one is the default.
    fn concealment_weight(&self) -> f64 {
        let w = self.ask.concealment_weight;
        if w.is_finite() {
            w.clamp(0.0, 1.0)
        } else {
            DEFAULT_CONCEALMENT_WEIGHT
        }
    }

    /// The feet at `[x, z]`: on the terrain, or at the character's height without one.
    fn stand(&self, [x, z]: [f64; 2]) -> [f64; 3] {
        let y = self
            .heights
            .and_then(|h| h.height_at(x, z))
            .unwrap_or(self.ask.feet[1]);
        [x, y, z]
    }

    /// The highest ground on the ring of `within` around `feet`, eight points, when it is
    /// higher than the ground `feet` stands on: where a character that stops short of a place
    /// may stand instead. `None` on ground as high or lower, and without a terrain.
    fn highest_ground_within(&self, feet: [f64; 3], within: f64) -> Option<[f64; 3]> {
        let heights = self.heights?;
        let mut highest = feet;
        for step in 1..8 {
            let angle = f64::from(step) * (core::f64::consts::FRAC_PI_2 / 2.0);
            let (dx, dz) = (within * angle.pcos(), within * angle.psin());
            let at = [feet[0] + dx, feet[2] + dz];
            if at.iter().any(|v| !v.is_finite()) {
                continue;
            }
            if let Some(y) = heights.height_at(at[0], at[1])
                && y > highest[1]
            {
                highest = [at[0], y, at[1]];
            }
        }
        (highest[1] > feet[1]).then_some(highest)
    }

    /// Whether a character `height_m` tall standing at `feet` overlaps a solid.
    fn blocked(&self, feet: [f64; 3], height_m: f64) -> bool {
        let [x, y, z] = feet;
        let mut meets = |s: &Solid| s.push([x, z], self.ask.radius_m, y, height_m).is_some();
        match self.standing {
            Some(standing) => {
                let wide = self.ask.radius_m + TOUCH_MARGIN_M;
                standing.any_in(
                    [x - wide, y, z - wide],
                    [x + wide, y + height_m, z + wide],
                    |id| self.solids.of_owner(id).any(&mut meets),
                )
            }
            None => self.solids.with_owners().any(|(_, s)| meets(s)),
        }
    }

    /// Whether a point on the ground lies within the search radius of where the character
    /// stands.
    fn within(&self, p: [f64; 2]) -> bool {
        let (dx, dz) = (p[0] - self.ask.feet[0], p[1] - self.ask.feet[2]);
        (dx * dx + dz * dz).sqrt() <= self.ask.search_m
    }

    /// The unit bearing on the ground from a point `[x, z]` towards the first threat; `None`
    /// where the threat is not a finite point or stands exactly there.
    fn facing(&self, xz: [f64; 2]) -> Option<[f64; 2]> {
        let t = self.threats.first()?;
        let (dx, dz) = (t.point[0] - xz[0], t.point[2] - xz[1]);
        let d = (dx * dx + dz * dz).sqrt();
        (d.is_finite() && d > 0.0).then_some([dx / d, dz / d])
    }

    /// The point clear of a crown of half-width `clear_of` whose centre on the ground is `at`:
    /// on the side of it away from the threat `t`, just clear of the leaves (behind it as the
    /// threat sees it). `None` where the threat stands in the crown.
    fn behind(&self, at: [f64; 2], clear_of: f64, t: &Threat) -> Option<[f64; 2]> {
        let (dx, dz) = (at[0] - t.point[0], at[1] - t.point[2]);
        let d = (dx * dx + dz * dz).sqrt();
        if !(d.is_finite() && d > 0.0) {
            return None;
        }
        let clear = clear_of + self.ask.radius_m + COVER_CLEARANCE_M;
        Some([at[0] + dx / d * clear, at[1] + dz / d * clear])
    }

    /// The place by a lying trunk, on its axis at `at`, for the body that fits behind it (the
    /// module docs): standing where the trunk hides a standing character (taller than a man:
    /// a wall); else the better of crouched close behind the wood and lying with its head end
    /// at it, where that hides anything; `None` where neither is a place it can stand within
    /// the search radius.
    fn trunk_place(&self, at: [f64; 2], trunk: Trunk, owner: EntityId) -> Option<CoverPoint> {
        let face = self.facing(at)?;
        let back = [-face[0], -face[1]];
        let clear = trunk.radius + COVER_CLEARANCE_M;
        let beside = |from_axis: f64| [at[0] + back[0] * from_axis, at[1] + back[1] * from_axis];
        let near = beside(clear + self.ask.radius_m);
        let lying = Body::in_stance(self.ask, Stance::Prone);
        // Lying, its head end as far ahead of its feet as the body is long: the feet that far
        // behind the wood.
        let far = beside(clear + lying.eye_ahead + self.ask.radius_m);
        let standing = self
            .within(near)
            .then(|| {
                self.weigh(
                    near,
                    CoverSource::Trunk,
                    Some(owner),
                    &Body::in_stance(self.ask, Stance::Stand),
                )
            })
            .flatten();
        if standing.as_ref().is_some_and(|c| c.protection >= 1.0) {
            return standing;
        }
        let crouched = self
            .within(near)
            .then(|| {
                self.weigh(
                    near,
                    CoverSource::Trunk,
                    Some(owner),
                    &Body::in_stance(self.ask, Stance::Crouch),
                )
            })
            .flatten();
        let prone = self
            .within(far)
            .then(|| self.weigh(far, CoverSource::Trunk, Some(owner), &lying))
            .flatten();
        match (crouched, prone) {
            (Some(c), Some(p)) => Some(if p.protection > c.protection { p } else { c }),
            (c, p) => c.or(p),
        }
    }

    /// A candidate with its stance, protection, the shape that gives it, crowding and first
    /// score, the character's body being `body`; `None` where it cannot stand. A line is
    /// cast per threat to the eyes, one to the chest where the eyes are hidden, and two more per
    /// threat the relief hides it from, from the highest ground within [`ARRIVAL_SLACK_M`]
    /// when that is higher than the place: a query stays well within its budget
    /// ([`MAX_COVER_CANDIDATES`] candidates, [`MAX_COVER_THREATS`] threats).
    fn weigh(
        &self,
        xz: [f64; 2],
        source: CoverSource,
        around: Option<EntityId>,
        body: &Body,
    ) -> Option<CoverPoint> {
        let feet = self.stand(xz);
        if !feet.iter().all(|v| v.is_finite()) || self.blocked(feet, body.height_m) {
            return None;
        }
        // A lying body lies along the way to the threat: its head end towards it.
        let face = self.facing(xz).unwrap_or([0.0; 2]);
        let chest = body.chest(feet, face);
        let eyes = body.eyes(feet, face);
        // Seen as the simulation sees a character: by its eyes or by its chest. What hides
        // one only is no cover. Of a threat it is hidden from, the solid that hides it: the
        // one in the way of the line to its eyes, else the one in the way of the line to its
        // chest.
        let mut hidden = 0usize;
        let mut blockers: BTreeMap<EntityId, usize> = BTreeMap::new();
        // The threats the relief hides it from (no solid in the way), one bit each.
        let mut by_relief = 0u32;
        for (i, t) in self.threats.iter().enumerate() {
            // Hidden as `sees` is false: blocked by a solid or by the relief, or a line too
            // far to measure.
            let hidden_from =
                |s: &Option<ray::Sight>| !s.as_ref().is_some_and(|s| s.blocked_by.is_none());
            // Seen by the eyes it is no cover, whatever hides the chest: no line to that.
            let to_eyes = self.sight(t, eyes);
            if !hidden_from(&to_eyes) {
                continue;
            }
            let to_chest = self.sight(t, chest);
            if !hidden_from(&to_chest) {
                continue;
            }
            hidden += 1;
            // The solid in the way of the line to its eyes, else of the line to its chest;
            // none where the relief of the terrain blocks.
            let blocker = to_eyes
                .as_ref()
                .and_then(|s| s.blocked_by.as_ref())
                .or_else(|| to_chest.as_ref().and_then(|s| s.blocked_by.as_ref()))
                .and_then(|found| found.entity);
            if let Some(id) = blocker {
                *blockers.entry(id).or_default() += 1;
            } else if let Some(bit) = u32::try_from(i).ok().and_then(|i| 1u32.checked_shl(i)) {
                by_relief |= bit;
            }
        }
        // Dead ground is where the arriving character is hidden, not the point alone: from
        // the highest ground within the arrival slack, the lines the relief blocked must be
        // blocked still (2026-12-11).
        if by_relief != 0
            && let Some(short) = self.highest_ground_within(feet, ARRIVAL_SLACK_M)
        {
            let eyes_short = body.eyes(short, face);
            let chest_short = body.chest(short, face);
            for (i, t) in self.threats.iter().enumerate() {
                let Some(bit) = u32::try_from(i).ok().and_then(|i| 1u32.checked_shl(i)) else {
                    continue;
                };
                if by_relief & bit != 0 && (self.sees(t, eyes_short) || self.sees(t, chest_short)) {
                    hidden = hidden.saturating_sub(1);
                }
            }
        }
        let protection = hidden as f64 / self.threats.len().max(1) as f64;
        let protected_by = blockers
            .iter()
            .max_by(|(id_a, a), (id_b, b)| a.cmp(b).then(id_b.cmp(id_a)))
            .map(|(id, _)| *id);
        // The leaves, from the eyes over the chest as the character's sight counts them;
        // for a body that lies along the ground, from where its eyes are.
        let concealment = if body.eye_ahead == 0.0 {
            self.concealment(chest, None)
        } else {
            self.concealment(chest, Some(eyes))
        };
        let crowding: f64 = self
            .ask
            .friends
            .iter()
            .map(|f| {
                let d = horizontal(feet, [f[0], 0.0, f[1]]);
                (1.0 - d / FRIEND_SPACING_M).max(0.0)
            })
            .sum();
        let distance_m = horizontal(self.ask.feet, feet);
        let score = W_PROTECTION * (protection + self.concealment_weight() * concealment)
            - W_DISTANCE * distance_m / self.ask.search_m
            - W_CROWDING * crowding;
        Some(CoverPoint {
            point: feet,
            source,
            stance: body.stance,
            protection,
            concealment,
            distance_m,
            via: [None, None],
            reachable: None,
            peek: None,
            crowding,
            score,
            protected_by,
            around,
        })
    }

    /// The threat's line of sight to `to` ([`ray::line_of_sight_in`]): the solid in the way,
    /// if a shape or model blocks it. The threat and the character itself block nothing.
    fn sight(&self, t: &Threat, to: [f64; 3]) -> Option<ray::Sight> {
        let me = self.ask.me;
        ray::line_of_sight_standing(self.world, self.heights, self.standing, t.point, to, |id| {
            Some(id) == me || Some(id) == t.entity
        })
    }

    /// Whether the threat sees `to`: a clear line of sight, the threat and the character
    /// itself blocking nothing.
    fn sees(&self, t: &Threat, to: [f64; 3]) -> bool {
        let Some(standing) = self.standing else {
            return self.sight(t, to).is_some_and(|s| s.blocked_by.is_none());
        };
        let me = self.ask.me;
        let skip = |id| Some(id) == me || Some(id) == t.entity;
        let mut stopped = self.stopped.get();
        let open = is_open(
            self.world,
            self.heights,
            standing,
            [t.point, to],
            &skip,
            &mut stopped,
        );
        self.stopped.set(stopped);
        open
    }

    /// What the plants take away from the threats' sight of a character with its chest at
    /// `chest` (the module docs): the mean over the threats of `1 - visibility`, the
    /// visibility of the better of the lines from the threat's point to its eyes and to its
    /// chest, as a character's sight counts the leaves; 0 without a table of species. The eyes
    /// are `eyes` where they do not stand over the chest (a lying body), else a standing
    /// body's over it.
    fn concealment(&self, chest: [f64; 3], eyes: Option<[f64; 3]>) -> f64 {
        if self.plants.is_empty() {
            return 0.0;
        }
        let eyes = eyes.unwrap_or([
            chest[0],
            chest[1] + self.ask.eye_m - self.ask.chest_m,
            chest[2],
        ]);
        let sum: f64 = self
            .threats
            .iter()
            .map(|t| {
                let seen = [eyes, chest]
                    .into_iter()
                    .map(|to| {
                        vegetation::visibility(self.world, self.index, self.plants, t.point, to)
                    })
                    .fold(0.0, f64::max);
                if seen.is_finite() { 1.0 - seen } else { 0.0 }
            })
            .sum();
        let mean = sum / self.threats.len().max(1) as f64;
        if mean.is_finite() {
            mean.clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    /// Whether the way from feet `a` to feet `b` at knee height is clear of solids; else the
    /// entity of the solid in the way, `None` when the line could not be measured.
    fn clear(&self, a: [f64; 3], b: [f64; 3]) -> Result<(), Option<EntityId>> {
        let me = self.ask.me;
        let from = [a[0], a[1] + KNEE_HEIGHT_M, a[2]];
        let to = [b[0], b[1] + KNEE_HEIGHT_M, b[2]];
        match ray::line_of_sight_standing(self.world, None, self.standing, from, to, |id| {
            Some(id) == me || self.solids.of_owner(id).next().is_none()
        }) {
            Some(s) => match s.blocked_by {
                None => Ok(()),
                Some(found) => Err(found.entity),
            },
            None => Err(None),
        }
    }

    /// Whether [`Picker::clear`] finds the way clear, without what is in it: done at the first
    /// solid. `stopped` is as [`is_open`] has it.
    fn is_clear(&self, a: [f64; 3], b: [f64; 3], stopped: &mut Option<EntityId>) -> bool {
        let Some(standing) = self.standing else {
            return self.clear(a, b).is_ok();
        };
        let me = self.ask.me;
        let skip = |id| Some(id) == me || self.solids.of_owner(id).next().is_none();
        let line = [a, b].map(|p| [p[0], p[1] + KNEE_HEIGHT_M, p[2]]);
        is_open(self.world, None, standing, line, &skip, stopped)
    }

    /// Whether it can walk to `to`, round which corners (one or two of the solid in the way),
    /// and how far that is. The shortest way wins; on a tie the first found.
    fn way(&self, to: [f64; 3]) -> (bool, [Option<[f64; 3]>; 2], f64) {
        let from = self.ask.feet;
        let straight = horizontal(from, to);
        let in_the_way = match self.clear(from, to) {
            Ok(()) => return (true, [None, None], straight),
            Err(None) => return (false, [None, None], straight),
            Err(Some(id)) => id,
        };
        let clearance = self.ask.radius_m + COVER_CLEARANCE_M;
        let corners: Vec<[f64; 3]> = self
            .solids
            .of_owner(in_the_way)
            .flat_map(|s| s.around(clearance).into_iter().skip(4))
            .map(|c| self.stand(c))
            .filter(|c| !self.blocked(*c, self.ask.height_m))
            .collect();
        type Way = Option<([Option<[f64; 3]>; 2], f64)>;
        let mut best: Way = None;
        let consider = |best: &mut Way, via: [Option<[f64; 3]>; 2], length: f64| {
            if best.is_none_or(|(_, l)| length < l) {
                *best = Some((via, length));
            }
        };
        // What stood in the way of the whole way stands in that of most to its corners.
        let mut stopped = Some(in_the_way);
        let mut open = |a: [f64; 3], b: [f64; 3]| self.is_clear(a, b, &mut stopped);
        let from_ok: Vec<bool> = corners.iter().map(|c| open(from, *c)).collect();
        let to_ok: Vec<bool> = corners.iter().map(|c| open(*c, to)).collect();
        for (i, c) in corners.iter().enumerate() {
            if from_ok.get(i) == Some(&true) && to_ok.get(i) == Some(&true) {
                consider(
                    &mut best,
                    [Some(*c), None],
                    horizontal(from, *c) + horizontal(*c, to),
                );
            }
        }
        if best.is_none() {
            for (i, a) in corners.iter().enumerate() {
                if from_ok.get(i) != Some(&true) {
                    continue;
                }
                for (j, b) in corners.iter().enumerate() {
                    if i == j || to_ok.get(j) != Some(&true) || !open(*a, *b) {
                        continue;
                    }
                    consider(
                        &mut best,
                        [Some(*a), Some(*b)],
                        horizontal(from, *a) + horizontal(*a, *b) + horizontal(*b, to),
                    );
                }
            }
        }
        match best {
            Some((via, length)) => (true, via, length),
            None => (false, [None, None], straight),
        }
    }

    /// Where it steps from cover at `p` to see the first threat: `p` itself when its eyes
    /// see it there, else the first point stepped sideways from which the eyes see it, tested
    /// [`PEEK_MARGIN_M`] short of the step (the threat's view of the eyes is the eyes' view
    /// of the threat), with its eyes `eye_m` above its feet.
    fn peek(&self, p: [f64; 3], eye_m: f64) -> Option<[f64; 3]> {
        let t = self.threats.first()?;
        let eye = |f: [f64; 3]| [f[0], f[1] + eye_m, f[2]];
        if self.sees(t, eye(p)) {
            return Some(p);
        }
        let (dx, dz) = (t.point[0] - p[0], t.point[2] - p[2]);
        let d = (dx * dx + dz * dz).sqrt();
        if !(d.is_finite() && d > 0.0) {
            return None;
        }
        let side = [-dz / d, dx / d];
        for step in PEEK_STEPS_M {
            for sign in [1.0, -1.0] {
                let q = self.stand([p[0] + sign * step * side[0], p[2] + sign * step * side[1]]);
                let short = (step - PEEK_MARGIN_M).max(0.0);
                let r = self.stand([p[0] + sign * short * side[0], p[2] + sign * short * side[1]]);
                if !q.iter().all(|v| v.is_finite())
                    || !r.iter().all(|v| v.is_finite())
                    || self.blocked(q, self.ask.height_m)
                    || self.blocked(r, self.ask.height_m)
                    || !self.is_clear(p, q, &mut None)
                {
                    continue;
                }
                if self.sees(t, eye(r)) {
                    return Some(q);
                }
            }
        }
        None
    }
}

/// Whether nothing stands on the line `[from, to]` but those `skip` names: yes or no, done at the
/// first thing it stops at ([`ray::is_blocked`]). `stopped` is what a line like it stopped at,
/// asked first, and is left as what this one stopped at.
fn is_open(
    world: &World,
    heights: Option<&HeightField>,
    standing: Standing<'_>,
    [from, to]: [[f64; 3]; 2],
    skip: &dyn Fn(EntityId) -> bool,
    stopped: &mut Option<EntityId>,
) -> bool {
    let between = ray::Between {
        skip,
        everywhere: standing.everywhere,
        last: *stopped,
        solids: None,
    };
    let (blocked, by, _) = ray::is_blocked(world, heights, standing.index, from, to, &between);
    if by.is_some() {
        *stopped = by;
    }
    !blocked
}

/// The proof that the search answers what it did: seeded searches over every kind of ground,
/// compared with [`evaluate_reference`] candidate for candidate, place, score and order.
#[cfg(test)]
mod proof {
    use super::*;
    use crate::Sim;
    use crate::collapse::FallStage;
    use gamecraft_math::Rng;
    use gamecraft_world::{
        Collapse, Component, EntityDraft, Health, Plant, Shape, Terrain, TerrainSource,
    };
    use std::sync::Arc;

    /// Worlds of each kind.
    const SEEDS: u64 = 4;
    /// Searches a world: fewer in a debug build, where a search is ten times slower.
    const ASKS: usize = if cfg!(debug_assertions) { 100 } else { 160 };

    /// The species of the wood: two bushes, a hedge kind and a tree.
    fn species() -> BTreeMap<String, PlantSpecies> {
        BTreeMap::from([
            (
                "bush".to_string(),
                PlantSpecies {
                    size_m: [3.0, 3.0],
                    crown_base_m: 0.0,
                    trunk_radius_m: None,
                    density_per_m: 4.0,
                    deciduous: false,
                    hedge: false,
                },
            ),
            (
                "thin".to_string(),
                PlantSpecies {
                    size_m: [2.0, 1.5],
                    crown_base_m: 0.2,
                    trunk_radius_m: None,
                    density_per_m: 2.0,
                    deciduous: true,
                    hedge: false,
                },
            ),
            (
                "hedge".to_string(),
                PlantSpecies {
                    size_m: [0.6, 1.8],
                    crown_base_m: 0.0,
                    trunk_radius_m: None,
                    density_per_m: 6.0,
                    deciduous: false,
                    hedge: true,
                },
            ),
            (
                "tree".to_string(),
                PlantSpecies {
                    size_m: [6.0, 9.0],
                    crown_base_m: 3.0,
                    trunk_radius_m: Some(0.3),
                    density_per_m: 3.0,
                    deciduous: false,
                    hedge: false,
                },
            ),
        ])
    }

    /// A world of one kind, with its ground, the men of a shape that move between the
    /// searches, the shapes made once and the index.
    struct Scene {
        world: World,
        species: BTreeMap<String, PlantSpecies>,
        field: Option<HeightField>,
        men: Vec<EntityId>,
    }

    impl Scene {
        /// The ground under `[x, z]`, from the world's own height field.
        fn ground(&self, x: f64, z: f64) -> f64 {
            self.field
                .as_ref()
                .and_then(|f| f.height_at(x, z))
                .unwrap_or(0.0)
        }

        fn add(&mut self, draft: EntityDraft) -> EntityId {
            self.world.add_entity(draft).unwrap()
        }

        /// A solid shape at `[x, z]`, on the ground, turned by `yaw`, tipped by `pitch`.
        #[allow(clippy::too_many_arguments)]
        fn solid(
            &mut self,
            kind: ShapeKind,
            size: [f64; 3],
            x: f64,
            z: f64,
            yaw: f64,
            pitch: f64,
            roll: f64,
        ) -> EntityId {
            let at = [x, self.ground(x, z), z];
            self.add(EntityDraft {
                name: "solid".to_string(),
                position: at,
                rotation_y_deg: yaw,
                pitch_deg: pitch,
                roll_deg: roll,
                components: vec![Component::Shape(Shape {
                    kind,
                    size,
                    solid: true,
                    ..Shape::default()
                })],
                ..EntityDraft::default()
            })
        }

        /// A plant of `species` at `[x, z]`.
        fn plant(&mut self, species: &str, x: f64, z: f64) -> EntityId {
            let at = [x, self.ground(x, z), z];
            self.add(EntityDraft {
                name: species.to_string(),
                position: at,
                components: vec![Component::Plant(Plant {
                    species: species.to_string(),
                    seed: 0,
                    growth: 1.0,
                    leaf_density_per_m: None,
                    felled: None,
                })],
                ..EntityDraft::default()
            })
        }

        /// A man with a shape of his own, as a soldier of a game has a model: a character
        /// that a line stops at.
        fn man(&mut self, x: f64, z: f64) -> EntityId {
            let at = [x, self.ground(x, z), z];
            self.add(EntityDraft {
                name: "man".to_string(),
                position: at,
                components: vec![
                    Component::Character(Character::default()),
                    Component::Shape(Shape {
                        kind: ShapeKind::Box,
                        size: [0.5, 1.8, 0.3],
                        solid: false,
                        ..Shape::default()
                    }),
                ],
                ..EntityDraft::default()
            })
        }
    }

    /// A world of `kind`: flat ground with walls, rolling hills with walls on them, a wood
    /// with hedges and fallen trunks, ruins strewn with solids of every kind, and ground where
    /// men with a shape stand thick.
    fn scene(kind: &'static str, seed: u64) -> Scene {
        let mut world = World::new(kind, seed);
        let source = match kind {
            "hills" => TerrainSource::Noise {
                seed,
                relief_m: 12.0,
                feature_m: 60.0,
                octaves: 3,
                roughness: 0.5,
            },
            _ => TerrainSource::Flat { height_m: 0.0 },
        };
        world.terrain = Some(Terrain {
            size_m: 512.0,
            cell_m: 2.0,
            source,
            ..Default::default()
        });
        world.environment.time_of_day_h = 12.0;
        world.environment.wind_speed_mps = 0.0;
        let field = world.terrain.as_ref().and_then(|t| t.build().ok());
        let species = match kind {
            "wood" => species(),
            _ => BTreeMap::new(),
        };
        let mut s = Scene {
            world,
            species,
            field,
            men: Vec::new(),
        };
        let mut rng = Rng::new(seed.wrapping_mul(7919));
        let (walls, men) = match kind {
            "flat" => (24, 6),
            "hills" => (16, 6),
            "wood" => (10, 6),
            "ruins" => (170, 6),
            _ => (30, 45),
        };
        for i in 0..walls {
            let x = rng.range(-70.0, 70.0);
            let z = rng.range(-70.0, 70.0);
            let yaw = rng.range(0.0, 360.0);
            match i % 7 {
                // A wall: low (cover crouched) or tall.
                0 | 1 => {
                    let tall = if rng.range(0.0, 1.0) < 0.5 {
                        rng.range(0.7, 1.3)
                    } else {
                        rng.range(1.8, 3.2)
                    };
                    s.solid(
                        ShapeKind::Box,
                        [rng.range(2.0, 9.0), tall, rng.range(0.3, 0.6)],
                        x,
                        z,
                        yaw,
                        0.0,
                        0.0,
                    );
                }
                // A crate.
                2 => {
                    s.solid(
                        ShapeKind::Box,
                        [rng.range(0.8, 2.4); 3],
                        x,
                        z,
                        yaw,
                        0.0,
                        0.0,
                    );
                }
                // A column.
                3 => {
                    let wide = rng.range(0.4, 1.4);
                    s.solid(
                        ShapeKind::Cylinder,
                        [wide, rng.range(1.0, 3.5), wide],
                        x,
                        z,
                        yaw,
                        0.0,
                        0.0,
                    );
                }
                // A ball.
                4 => {
                    s.solid(
                        ShapeKind::Sphere,
                        [rng.range(0.6, 1.6); 3],
                        x,
                        z,
                        yaw,
                        0.0,
                        0.0,
                    );
                }
                // A fallen trunk.
                5 => {
                    let round = rng.range(0.4, 0.9);
                    s.solid(
                        ShapeKind::Cylinder,
                        [round, rng.range(3.0, 8.0), round],
                        x,
                        z,
                        yaw,
                        90.0,
                        0.0,
                    );
                }
                // A beam tipped.
                _ => {
                    s.solid(
                        ShapeKind::Box,
                        [1.0, rng.range(3.0, 7.0), 1.0],
                        x,
                        z,
                        yaw,
                        rng.range(15.0, 45.0),
                        0.0,
                    );
                }
            }
        }
        if kind == "wood" {
            for i in 0..150 {
                let which = match i % 4 {
                    0 | 1 => "bush",
                    2 => "thin",
                    _ => "tree",
                };
                s.plant(which, rng.range(-70.0, 70.0), rng.range(-70.0, 70.0));
            }
            // Three hedges: segments a metre apart, with a gap of three in the middle row.
            for row in 0..3 {
                let (x0, z0) = (rng.range(-50.0, 20.0), -30.0 + 25.0 * f64::from(row));
                let along: [f64; 2] = if row == 1 { [1.0, 0.0] } else { [0.0, 1.0] };
                for k in 0..24 {
                    if row == 1 && (10..13).contains(&k) {
                        continue;
                    }
                    s.plant(
                        "hedge",
                        x0 + along[0] * f64::from(k),
                        z0 + along[1] * f64::from(k),
                    );
                }
            }
        }
        for _ in 0..men {
            let id = s.man(rng.range(-70.0, 70.0), rng.range(-70.0, 70.0));
            s.men.push(id);
        }
        s
    }

    /// The first place two lists differ, candidate for candidate.
    fn first_difference(old: &[CoverPoint], new: &[CoverPoint]) -> Option<String> {
        if old.len() != new.len() {
            return Some(format!("{} candidates against {}", old.len(), new.len()));
        }
        old.iter()
            .zip(new)
            .enumerate()
            .find(|(_, (a, b))| a != b)
            .map(|(i, (a, b))| format!("candidate {i}:\n  was {a:?}\n  is  {b:?}"))
    }

    /// Over some thousands of seeded searches (flat ground, hills, a wood, ruins, men with
    /// a shape that move between the searches; one to eight threats; a bound's `towards`, a
    /// body that is down, a seat, friends and every weight of the leaves), the search of
    /// today answers what the search of the 24th of December 2026 did: the same candidates,
    /// place, score and order, to the bit.
    #[test]
    fn it_answers_what_it_did() {
        let (mut searches, mut candidates) = (0usize, 0usize);
        for kind in ["flat", "hills", "wood", "ruins", "bodies"] {
            let mut rng = Rng::new(99);
            for seed in 1..=SEEDS {
                let mut s = scene(kind, seed);
                let kept = CoverWorld::of(&s.world);
                let index = SpatialIndex::build_with_plants(&s.world, Arc::new(s.species.clone()));
                let field = s.field.clone();
                for k in 0..ASKS {
                    // Men walk between the searches: two of them to new places, one of those
                    // often on the way from the character to a threat.
                    let mut feet = [rng.range(-60.0, 60.0), 0.0, rng.range(-60.0, 60.0)];
                    feet[1] = s.ground(feet[0], feet[2]);
                    for _ in 0..2 {
                        let men = s.men.len();
                        if men == 0 {
                            continue;
                        }
                        let man = s.men[rng.range(0.0, men as f64) as usize % men];
                        let at = if rng.range(0.0, 1.0) < 0.4 {
                            let share = rng.range(0.2, 0.8);
                            let threat = [feet[0] + 40.0, feet[1], feet[2] + 20.0];
                            [
                                feet[0] + (threat[0] - feet[0]) * share,
                                0.0,
                                feet[2] + (threat[2] - feet[2]) * share,
                            ]
                        } else {
                            [
                                feet[0] + rng.range(-25.0, 25.0),
                                0.0,
                                feet[2] + rng.range(-25.0, 25.0),
                            ]
                        };
                        let y = s.ground(at[0], at[2]);
                        if let Some(e) = s.world.entity_mut(man) {
                            e.position = [at[0], y, at[2]];
                        }
                    }
                    // One to eight threats, one of them sometimes a man.
                    let n = 1 + k % 8;
                    let threats: Vec<Threat> = (0..n)
                        .map(|i| {
                            let angle = 360.0 * (i as f64 + rng.range(0.0, 0.5)) / n as f64;
                            let d = rng.range(6.0, 130.0);
                            let (sine, cosine) = angle.psin_cos();
                            let x = feet[0] + d * cosine;
                            let z = feet[2] + d * sine;
                            let y = s.ground(x, z) + rng.range(0.8, 2.6);
                            let a_man = i == 0 && rng.range(0.0, 1.0) < 0.3;
                            let entity = if a_man { s.men.first().copied() } else { None };
                            Threat {
                                point: [x, y, z],
                                entity,
                            }
                        })
                        .collect();
                    let friends: Vec<[f64; 2]> = (0..k % 7)
                        .map(|_| {
                            [
                                feet[0] + rng.range(-8.0, 8.0),
                                feet[2] + rng.range(-8.0, 8.0),
                            ]
                        })
                        .collect();
                    let first = threats[0].point;
                    let towards = (k % 2 == 0).then(|| {
                        [
                            first[0] + (first[0] - feet[0]) * 0.3,
                            first[1],
                            first[2] + (first[2] - feet[2]) * 0.3,
                        ]
                    });
                    let eye_m = rng.range(1.35, 1.75);
                    let chest_m = eye_m - rng.range(0.35, 0.6);
                    let upright = match k % 7 {
                        5 => 0.6,
                        6 => 0.3,
                        _ => 1.0,
                    };
                    let seated = (k % 11 == 3).then(|| SeatedBody {
                        eye: [feet[0] + 0.2, feet[1] + 1.2, feet[2]],
                        chest: [feet[0] + 0.2, feet[1] + 0.8, feet[2]],
                    });
                    let me = if k % 2 == 1 {
                        s.men.first().copied()
                    } else {
                        None
                    };
                    let ask = CoverAsk {
                        me,
                        feet,
                        height_m: rng.range(1.6, 2.0),
                        chest_m,
                        eye_m,
                        radius_m: rng.range(0.25, 0.4),
                        search_m: rng.range(5.0, 25.0),
                        threats: &threats,
                        friends: &friends,
                        concealment_weight: [0.0, 0.25, 0.5, 1.0][k % 4],
                        towards,
                        upright,
                        seated,
                    };
                    let everywhere = index.standing_everywhere(&s.world);
                    let standing = Standing {
                        index: &index,
                        everywhere: &everywhere,
                    };
                    let heights = field.as_ref();
                    let was = evaluate_reference(
                        &s.world,
                        heights,
                        Some(standing),
                        &kept.solids,
                        &s.species,
                        &ask,
                    );
                    let mut work = CoverWork::ZERO;
                    let is = evaluate(
                        &s.world,
                        heights,
                        Some(standing),
                        &kept.solids,
                        &s.species,
                        &ask,
                        &mut work,
                    );
                    if let Some(why) = first_difference(&was, &is) {
                        panic!("{kind}, seed {seed}, search {k}: {why}; {ask:?}");
                    }
                    // Every line is one question.
                    assert_eq!(
                        work.sight + work.relief + work.leaf + work.way + work.peek + work.seen,
                        work.rays,
                        "{work:?}"
                    );
                    searches += 1;
                    candidates += was.len();
                }
            }
        }
        println!("PROOF {searches} searches, {candidates} candidates, every one as it was");
        assert!(searches >= 2000, "{searches} searches");
        assert!(candidates >= 20_000, "{candidates} candidates");
    }

    /// The men of `s` fall, and lie: each gets the block and is downed and dead of it at once
    /// on the run (health 0, so the record stays with the run and the body does not breathe),
    /// and the run is stepped until every body rests. The entities stand as they stood, over
    /// their feet; where each body lies is in its posture alone (`Posture::laid`).
    fn fallen(s: Scene) -> Sim {
        let men = s.men.clone();
        let mut sim = Sim::new(s.world).unwrap();
        sim.step(1);
        {
            let mut next = sim.world().clone();
            for id in &men {
                let e = next.entity_mut(*id).unwrap();
                e.character_mut().unwrap().collapse = Some(Collapse::default());
                e.set_component(Component::Health(Health {
                    max: 100.0,
                    current: 0.0,
                    armor: 0.0,
                    blood_volume_ml: None,
                    bleed_down_share: None,
                    incapacitation: None,
                }));
            }
            sim.replace_world(next).unwrap();
        }
        for _ in 0..900 {
            let rests = sim
                .all_fallen()
                .values()
                .all(|f| f.stage == FallStage::Resting);
            if rests && sim.all_fallen().len() == men.len() {
                return sim;
            }
            sim.step(1);
        }
        panic!(
            "every body rests within 900 ticks: {:?}",
            sim.all_fallen()
                .values()
                .map(|f| f.stage)
                .collect::<Vec<_>>()
        );
    }

    /// Whether `world` is one in which every man is down and lies where his fall left him.
    fn lies_everywhere(sim: &Sim, men: &[EntityId]) -> bool {
        men.iter().all(|id| {
            sim.world().entity(*id).is_some_and(|e| e.is_down())
                && sim.fallen(*id).is_some()
                && sim.posture(*id).is_some_and(|p| p.laid.is_some())
        })
    }

    /// The cover search's lines are asked of bodies that fell (`docs/design/death.md`; the
    /// merge line of the 27th of December 2026, question b). A fall puts where the body lies in
    /// the posture alone: the entity keeps its place, its shape and its model's collider as it
    /// stood, and a line of the search meets a character by those, never by the capsule a round
    /// meets ([`Posture::body_capsule`], `cells`). So the box made beforehand for a fallen man
    /// is the box of what the line tests, and the search of today answers what the search of the
    /// 24th did with bodies on the ground: place, score and order, to the bit.
    #[test]
    fn with_fallen_bodies_the_search_answers_what_it_did() {
        let (mut searches, mut candidates) = (0usize, 0usize);
        for kind in ["flat", "hills", "wood", "ruins", "bodies"] {
            for seed in 1..=SEEDS {
                let s = scene(kind, seed);
                let (men, species, field) = (s.men.clone(), s.species.clone(), s.field.clone());
                let sim = fallen(s);
                assert!(lies_everywhere(&sim, &men), "{kind}, seed {seed}");
                let world = sim.world();
                let index = SpatialIndex::build(world);
                let kept = CoverWorld::of(world);
                let everywhere = index.standing_everywhere(world);
                let standing = Standing {
                    index: &index,
                    everywhere: &everywhere,
                };
                let heights = field.as_ref();
                let mut rng = Rng::new(seed.wrapping_mul(104_729));
                for k in 0..ASKS {
                    // Around the bodies: the lines of the search cross where they lie.
                    let near = men[rng.range(0.0, men.len() as f64) as usize % men.len()];
                    let c = world.entity(near).map_or([0.0; 3], |e| e.position);
                    let mut feet = [
                        c[0] + rng.range(-12.0, 12.0),
                        0.0,
                        c[2] + rng.range(-12.0, 12.0),
                    ];
                    feet[1] = heights
                        .and_then(|f| f.height_at(feet[0], feet[2]))
                        .unwrap_or(0.0);
                    let n = 1 + k % 4;
                    let threats: Vec<Threat> = (0..n)
                        .map(|i| {
                            let angle = 360.0 * (i as f64 + rng.range(0.0, 0.5)) / n as f64;
                            let d = rng.range(6.0, 40.0);
                            let (sine, cosine) = angle.psin_cos();
                            let x = feet[0] + d * cosine;
                            let z = feet[2] + d * sine;
                            let y = heights.and_then(|f| f.height_at(x, z)).unwrap_or(0.0)
                                + rng.range(0.8, 2.6);
                            // One threat in three is a man, down or not: a body on the ground.
                            let entity = (i == 0 && rng.range(0.0, 1.0) < 0.34)
                                .then(|| men[(k + seed as usize) % men.len()]);
                            Threat {
                                point: [x, y, z],
                                entity,
                            }
                        })
                        .collect();
                    let friends: Vec<[f64; 2]> = (0..k % 5)
                        .map(|_| {
                            [
                                feet[0] + rng.range(-8.0, 8.0),
                                feet[2] + rng.range(-8.0, 8.0),
                            ]
                        })
                        .collect();
                    let first = threats[0].point;
                    let towards = (k % 2 == 0).then(|| {
                        [
                            first[0] + (first[0] - feet[0]) * 0.3,
                            first[1],
                            first[2] + (first[2] - feet[2]) * 0.3,
                        ]
                    });
                    let eye_m = rng.range(1.35, 1.75);
                    let ask = CoverAsk {
                        me: None,
                        feet,
                        height_m: rng.range(1.6, 2.0),
                        chest_m: eye_m - rng.range(0.35, 0.6),
                        eye_m,
                        radius_m: rng.range(0.25, 0.4),
                        search_m: rng.range(5.0, 25.0),
                        threats: &threats,
                        friends: &friends,
                        concealment_weight: [0.0, 0.25, 0.5, 1.0][k % 4],
                        towards,
                        upright: 1.0,
                        seated: None,
                    };
                    let was = evaluate_reference(
                        world,
                        heights,
                        Some(standing),
                        &kept.solids,
                        &species,
                        &ask,
                    );
                    let mut work = CoverWork::ZERO;
                    let is = evaluate(
                        world,
                        heights,
                        Some(standing),
                        &kept.solids,
                        &species,
                        &ask,
                        &mut work,
                    );
                    if let Some(why) = first_difference(&was, &is) {
                        panic!("{kind}, seed {seed}, search {k}: {why}; {ask:?}");
                    }
                    searches += 1;
                    candidates += was.len();
                }
            }
        }
        println!(
            "PROOF {searches} searches over fallen bodies, {candidates} candidates, every one as \
             it was"
        );
        assert!(searches >= 2000, "{searches} searches");
        assert!(candidates >= 20_000, "{candidates} candidates");
    }

    /// One man on flat ground, downed, his fall at rest: a line of sight at the height of his
    /// chest passes over the body as it lies and through his shape as it stands, and both
    /// searches' lines stop at him: the box made beforehand for him says the line may meet him,
    /// [`crate::ray::is_blocked`] (the search of today) stops at him, and so does the line the
    /// reference casts. A fallen body is left out by neither.
    #[test]
    fn a_line_through_a_fallen_body_stops_at_it_in_both_searches() {
        use crate::ray::{Between, is_blocked, line_of_sight_standing};
        let mut world = World::new("fallen", 1);
        world.terrain = Some(Terrain {
            size_m: 64.0,
            cell_m: 1.0,
            source: TerrainSource::Flat { height_m: 0.0 },
            ..Default::default()
        });
        world.environment.wind_speed_mps = 0.0;
        let field = world.terrain.as_ref().and_then(|t| t.build().ok());
        let mut s = Scene {
            world,
            species: BTreeMap::new(),
            field,
            men: Vec::new(),
        };
        let who = s.man(0.0, 0.0);
        s.men.push(who);
        let sim = fallen(s);
        assert!(lies_everywhere(&sim, &[who]));
        let world = sim.world();
        let [x, y, z] = world.entity(who).unwrap().position;
        // The body lies ahead of his feet, on the ground; the line is a metre up.
        let laid = sim.posture(who).and_then(|p| p.laid).expect("it lies");
        assert!(
            laid.up[1].abs() < 0.2,
            "the box it lies in is no longer upright: sole to crown {:?}",
            laid.up
        );
        println!(
            "COUNT a fallen body: feet {x} {y} {z}; the middle of its sole {:?} from there, sole \
             to crown {:?}, {:?} across, sole to crown, back to chest; the line is 1 m up",
            laid.sole, laid.up, laid.size
        );
        let index = SpatialIndex::build(world);
        let everywhere = index.standing_everywhere(world);
        let (_, reach) = everywhere
            .iter()
            .find(|(id, _)| *id == who)
            .expect("a character is found everywhere");
        let (from, to) = ([x - 6.0, y + 1.0, z], [x + 6.0, y + 1.0, z]);
        assert!(
            reach.met_by(from, [1.0, 0.0, 0.0], 12.0),
            "the box made beforehand for him says the line may meet him"
        );
        let (blocked, by, looked) = is_blocked(
            world,
            None,
            &index,
            from,
            to,
            &Between {
                skip: &|_: EntityId| false,
                everywhere: &everywhere,
                last: None,
                solids: None,
            },
        );
        println!("COUNT is_blocked: {blocked} {by:?} {looked:?}");
        assert_eq!(
            (blocked, by),
            (true, Some(who)),
            "the line of today stops at him"
        );
        let standing = Standing {
            index: &index,
            everywhere: &everywhere,
        };
        let sight = line_of_sight_standing(world, None, Some(standing), from, to, |_| false)
            .expect("the line is measured");
        assert_eq!(
            sight.blocked_by.map(|f| f.entity),
            Some(Some(who)),
            "and the line the reference casts"
        );
    }
}
