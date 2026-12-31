//! `query.placement`: whether a prefab may stand at a place, and if not, why
//! ([`Session::placement`], [`gamecraft_sim::placement`]). The one rule for whoever places
//! something: the window's game master asks it for the ghost under the cursor, `prefab.spawn`
//! with `if_fits` before it places, and an agent before it chooses where.

use crate::error::{CommandError, bad};
use crate::params::Params;
use crate::session::{Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, param, spec};
use gamecraft_sim::placement::{
    KERB_M, MAX_GAP_M, MAX_SLOPE_DEG, MAX_WATER_M, Placement, Refusal, TOUCH_M,
};
use gamecraft_world::{Spawn, World};
use serde_json::{Map, Value, json};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[Registration {
    spec: placement_spec,
    handler: Handler::Query(placement),
}];

fn placement_spec() -> CommandSpec {
    spec(
        "query.placement",
        "Placement",
        &format!(
            "Whether a prefab may stand at a place, turned `yaw_deg`, and if not, why: the \
             first of these that fails. `outside`: no ground under a part of its footprint. \
             `water`: water deeper than {MAX_WATER_M} m under it (`depth_m`). `off_ground`: \
             its base is more than {MAX_GAP_M} m over the ground, or under it (`gap_m`, below \
             0). `steep`: the ground under its footprint slopes more than {MAX_SLOPE_DEG} \
             degrees (`slope_deg`), wherever in it. `occupied`: a collider of it stands in \
             one of the world's (`by` and `name`: the entity at the top of what it met; \
             `part`, when that is another, the one it met). The prefab is tested part by \
             part, children included, against what is solid, at its own height: the ground \
             under a wire is free, and so is the opening of a door. What is not solid, what \
             somebody carries, a loose item a character steps over and a plant are in nobody's \
             way, and up to {TOUCH_M} m into each other is touching. A floor or a deck is \
             ground as the terrain is: give `position` to stand on one, since `at` takes the \
             terrain. A collider no higher than {KERB_M} m over the base (a kerb) is ground \
             too: the base comes on top of it, and `position` says where. Nothing stands within \
             a closed collision mesh; one with an opening in it has no inside. Nothing of the \
             engine floats, so a boat is refused in deep water as anything is. A prefab without a collider (`parts` 0) may stand anywhere. The same answer \
             on the document and on a running world, there as it is at this tick. Changes \
             nothing; prefab.spawn with `if_fits` asks this before it places."
        ),
        vec![
            param("prefab", T::String, "The prefab's id.").required(),
            param(
                "at",
                T::Point2,
                "Where it would stand, [x, z], its base on the terrain there. Give this or \
                 `position`.",
            )
            .unit("m"),
            param(
                "position",
                T::Point3,
                "Where its base would stand, [x, y, z]. Give this or `at`.",
            )
            .unit("m"),
            param(
                "yaw_deg",
                T::Number,
                "Its turn about +Y, counter-clockwise seen from above; 0 faces north (-Z), as \
                 `rotation_y_deg` of prefab.spawn.",
            )
            .unit("deg")
            .default(json!(0)),
            param(
                "debug",
                T::Boolean,
                "Also the work it took (`work`): samples of the ground, entries of the \
                 spatial index looked at, entities whose colliders were made, pairs of \
                 colliders tested and triangles looked at.",
            )
            .default(json!(false)),
        ],
        "{ok: true, position: [x, y, z], parts, slope_deg, water_depth_m, work?} or {ok: \
         false, reason: \"outside\" | \"water\" | \"off_ground\" | \"steep\" | \"occupied\", \
         message, at?: [x, z], depth_m?, max_depth_m?, gap_m?, max_gap_m?, slope_deg?, \
         max_slope_deg?, rise_m?, by?, name?, part?: {id, name}, work?}",
        json!({"prefab": "marker", "at": [4, 4], "yaw_deg": 45}),
    )
    .query()
}

/// The name of an entity in a sentence: its own, or its id where it has none.
fn called(name: &str, id: u64) -> String {
    if name.trim().is_empty() {
        format!("entity {id}")
    } else {
        format!("`{name}` ({id})")
    }
}

/// The sentence that says `refusal`, met in `world`: what was met and the most that is allowed.
pub(crate) fn said(world: &World, refusal: &Refusal) -> String {
    match refusal {
        Refusal::Outside { at: [x, z] } => {
            format!("there is no ground under it at [{x:.2}, {z:.2}]")
        }
        Refusal::Water {
            depth_m,
            at: [x, z],
        } => format!(
            "the water under it is {depth_m:.2} m deep at [{x:.2}, {z:.2}], and it stands in \
             {MAX_WATER_M} m at the most"
        ),
        Refusal::OffGround { gap_m, .. } if *gap_m < 0.0 => format!(
            "its base would lie {:.2} m under the ground, and {MAX_GAP_M} m is the most",
            -gap_m
        ),
        Refusal::OffGround { gap_m, .. } => format!(
            "its base would hang {gap_m:.2} m over the ground, and {MAX_GAP_M} m is the most"
        ),
        Refusal::Steep {
            slope_deg,
            at: [x, z],
            ..
        } => format!(
            "the ground under it slopes {slope_deg:.1} degrees at [{x:.2}, {z:.2}], and \
             {MAX_SLOPE_DEG} is the most"
        ),
        Refusal::Occupied { by, .. } => {
            let name = world.entity(*by).map_or("", |e| e.name.as_str());
            format!("{} stands in the way", called(name, by.0))
        }
    }
}

/// The values a refusal met, as the answer gives them.
fn met(world: &World, refusal: &Refusal, out: &mut Map<String, Value>) {
    let mut put = |key: &str, value: Value| out.insert(key.to_string(), value);
    match refusal {
        Refusal::Outside { at } => {
            put("at", json!(at));
        }
        Refusal::Water { depth_m, at } => {
            put("depth_m", json!(depth_m));
            put("max_depth_m", json!(MAX_WATER_M));
            put("at", json!(at));
        }
        Refusal::OffGround { gap_m, at } => {
            put("gap_m", json!(gap_m));
            put("max_gap_m", json!(MAX_GAP_M));
            put("at", json!(at));
        }
        Refusal::Steep {
            slope_deg,
            rise_m,
            at,
        } => {
            put("slope_deg", json!(slope_deg));
            put("max_slope_deg", json!(MAX_SLOPE_DEG));
            put("rise_m", json!(rise_m));
            put("at", json!(at));
        }
        Refusal::Occupied { part, by } => {
            let name = |id| world.entity(id).map_or("", |e| e.name.as_str());
            put("by", json!(by.0));
            put("name", json!(name(*by)));
            if part != by {
                put("part", json!({"id": part.0, "name": name(*part)}));
            }
        }
    }
}

fn placement(session: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let world = session.current_world();
    let prefab = crate::prefab_cmds::prefab_id(p, "prefab")?;
    if world.prefab(prefab).is_none() {
        return Err(crate::prefab_cmds::unknown(world, prefab));
    }
    let yaw_deg = p.f64("yaw_deg")?.unwrap_or(0.0);
    let found = match (p.point3("position")?, p.point2("at")?) {
        (Some(_), Some(_)) => {
            return Err(bad(
                "give `position` or `at`, not both: `at` puts the base on the terrain",
            ));
        }
        (None, None) => {
            return Err(bad(
                "missing `at` ([x, z], on the terrain) or `position` ([x, y, z]); give one of them",
            ));
        }
        (Some(position), None) => {
            let spawn = Spawn {
                position,
                rotation_y_deg: yaw_deg,
                ..Spawn::default()
            };
            Some(session.placement(prefab, spawn)?)
        }
        (None, Some(at)) => session.placement_at(prefab, at, yaw_deg)?,
    };
    let Some(found) = found else {
        // `at` where there is no terrain: refused whatever the prefab is.
        let at = p.point2("at")?.unwrap_or_default();
        let refusal = Refusal::Outside { at };
        return Ok(json!({
            "ok": false, "reason": refusal.reason(), "message": said(world, &refusal), "at": at,
        }));
    };
    let mut out = Map::new();
    out.insert("ok".into(), json!(found.refusal.is_none()));
    if let Some(refusal) = &found.refusal {
        out.insert("reason".into(), json!(refusal.reason()));
        out.insert("message".into(), json!(said(world, refusal)));
        met(world, refusal, &mut out);
    } else {
        out.insert("slope_deg".into(), json!(found.slope_deg));
        out.insert("water_depth_m".into(), json!(found.water_depth_m));
    }
    out.insert("position".into(), json!(found.position));
    out.insert("parts".into(), json!(found.parts));
    if p.bool("debug")?.unwrap_or(false) {
        let work = found.work;
        out.insert(
            "work".into(),
            json!({
                "samples": work.samples,
                "looked": work.looked,
                "entities": work.entities,
                "pairs": work.pairs,
                "triangles": work.triangles,
            }),
        );
    }
    Ok(Value::Object(out))
}

impl Session {
    /// Whether `prefab`, placed as `spawn` says, may stand in the current world, and if not,
    /// why ([`gamecraft_sim::placement`]): the running world as it is at this tick while
    /// playing, else the document as its queries read it ([`Session::with_query_world`]). What
    /// `query.placement` and `prefab.spawn` with `if_fits` answer, for a host that asks with
    /// every move of a cursor. An error for a prefab the world does not have or a place no
    /// entity can have.
    pub fn placement(&self, prefab: &str, spawn: Spawn) -> Result<Placement, CommandError> {
        match self.live() {
            Some(sim) => sim.placement(prefab, spawn),
            None => self.with_document_gathered(|world, index, gathered| {
                gamecraft_sim::placement::Document {
                    world,
                    index,
                    heights: self.current_heights(),
                    characters: &gathered.characters,
                    waters: &gathered.waters,
                    pools: &|x, z| self.current_runoff(x, z).0,
                }
                .placement(prefab, spawn)
            }),
        }
        .map_err(|e| bad(e.to_string()))
    }

    /// [`Session::placement`] with the base on the terrain at `at`, `[x, z]`, turned `yaw_deg`,
    /// as `prefab.spawn` with `at` places it. `None` where there is no terrain: outside,
    /// whatever the prefab is.
    pub fn placement_at(
        &self,
        prefab: &str,
        at: [f64; 2],
        yaw_deg: f64,
    ) -> Result<Option<Placement>, CommandError> {
        let ground = self
            .current_heights()
            .and_then(|h| h.height_at(at[0], at[1]))
            .filter(|h| h.is_finite());
        let Some(y) = ground else {
            return Ok(None);
        };
        let spawn = Spawn {
            position: [at[0], y, at[1]],
            rotation_y_deg: yaw_deg,
            ..Spawn::default()
        };
        self.placement(prefab, spawn).map(Some)
    }
}
