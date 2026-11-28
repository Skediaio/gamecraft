//! `terrain.bake`: the terrain's height edits become its heightmap.
//!
//! The ground of the current world as it stands, the height field the session shows, becomes
//! the terrain's source: a heightmap of one sample per node of the field
//! (`gamecraft_world::Terrain::bake`), carried in the terrain and named in the document by its
//! shape and content. The height edits go; paint edits, layers and rules stay over the same
//! heights. The samples are the session's until the document is saved: a project's
//! `project.save` writes them to `worlds/<world>/terrain/heightmap/` with the `world.json` that
//! names them, so a project on disk never names tiles it does not hold.

use crate::error::{CommandError, bad, failed};
use crate::params::Params;
use crate::session::{Edit, Handler, Registration};
use crate::spec::{CommandSpec, spec};
use gamecraft_world::{Ground, TerrainSource};
use serde_json::{Value, json};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[Registration {
    spec: bake_spec,
    handler: Handler::World(bake),
}];

fn bake_spec() -> CommandSpec {
    spec(
        "terrain.bake",
        "Bake Terrain Edits",
        "Bakes the terrain's height edits into its source: the ground as it is now (the \
         source with every sculpt edit applied, at the height field's own resolution: one \
         sample per node, cell_m apart) becomes a heightmap, the terrain's new source, and \
         the height edits go; paint edits, painted layers and rules stay. Every sample of the \
         ground is the same to the bit: the answer says where it is not, and by how much (a \
         cell size that is not a binary fraction puts a node a few ulps off its sample, a \
         difference far below a micrometre). A flat, noise or grid terrain gets a heightmap of \
         its own; a heightmap finer than the height field is baked at the field's resolution, \
         so lower cell_m first to keep such detail. One undo step while editing; works on a \
         running world, which has no history (undo says which). The samples live in the \
         session: project.save writes them to worlds/<world>/terrain/heightmap/ with the \
         world.json that names them, rewriting only the tiles that changed (gamecraft-cli \
         project bake-terrain does both).",
        vec![],
        "{source_before, cols, rows, content, cell_m, edits_baked, edits_kept, edits, tiles, \
         tiles_changed, samples, samples_differing, max_difference_m, min_height_m, \
         max_height_m, undo: \"step\" | \"none\"}",
        json!({}),
    )
}

fn bake(edit: &mut Edit<'_>, _p: Params<'_>) -> Result<Value, CommandError> {
    let Some(terrain) = edit.world.terrain.clone() else {
        return Err(failed(
            "the world has no terrain to bake; add one with terrain.set first",
        ));
    };
    if terrain.needs_samples() {
        return Err(failed(
            "the terrain's heightmap has no samples yet, so there is no ground to bake; the \
             host hands them over (terrain.import over gamecraft-cli, or project.open)",
        ));
    }
    // The terrain's own ground is what a bake turns into a heightmap: the ground the session
    // shows when no road flattens it, else the terrain's field (a levelled road bed is derived
    // and stays so: baked into the source it would be levelled again, and twice is not once).
    let natural = match edit.ground_before() {
        Some(g) => g.natural.as_deref().unwrap_or(&g.field).clone(),
        None => terrain.build().map_err(failed)?,
    };
    let baked = terrain.bake(&natural).map_err(|e| bad(e.to_string()))?;
    let TerrainSource::Heightmap {
        cols,
        rows,
        content,
        ..
    } = &baked.terrain.source
    else {
        // `Terrain::bake` makes a heightmap of the source; the edit is dropped on this path.
        return Err(failed(
            "the bake left the terrain without a heightmap (a bug); nothing changed",
        ));
    };
    let (cols, rows, content) = (*cols, *rows, content.clone());
    let tiles = baked.terrain.heightmap().map_or(0, |m| m.tiles().len());
    let (cell_m, edits) = (baked.terrain.cell_m, baked.terrain.edits.len());
    // A bake that changes nothing (a heightmap without height edits) is no step in the
    // history; a running world has none.
    let undo = if baked.terrain != terrain && !edit.is_playing() {
        "step"
    } else {
        "none"
    };
    edit.world.terrain = Some(baked.terrain);
    // The ground after: the terrain's own (the same samples, as the bake answers), then the
    // roads that flatten it.
    let ground = Ground::over(&edit.world, baked.field).map_err(|e| bad(e.to_string()))?;
    edit.built = Some(ground.clone());
    let (low, high) = ground.field.height_range();
    Ok(json!({
        "source_before": baked.source_before,
        "cols": cols,
        "rows": rows,
        "content": content,
        "cell_m": cell_m,
        "edits_baked": baked.edits_baked,
        "edits_kept": baked.edits_kept,
        "edits": edits,
        "tiles": tiles,
        "tiles_changed": baked.tiles_changed,
        "samples": u64::from(cols) * u64::from(rows),
        "samples_differing": baked.samples_differing,
        "max_difference_m": baked.max_difference_m,
        "min_height_m": f64::from(low),
        "max_height_m": f64::from(high),
        "undo": undo,
    }))
}
