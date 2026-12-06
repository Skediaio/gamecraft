//! Sheets, sprites and tile maps through the commands (`docs/design/sprites.md`).
//!
//! A **sheet** is an image of a pack cut into frames; the world's `sheets` table holds them
//! by name, and `sheet.add`, `sheet.set`, `sheet.remove`, `sheet.list` and `sheet.get` manage
//! it. A **sprite** is a component: `entity.add`, `entity.set_component`,
//! `entity.remove_component` and `entity.find` take it as any other. A **tile map** is a
//! component too, with commands of its own because its cells change while a world is built
//! and played: `tilemap.add`, `tilemap.update`, `tilemap.set_cells`, `tilemap.get` and
//! `tilemap.remove`, and `query.tile` says which cell a point of the world is on.
//!
//! Both are decoration: nothing collides with them and no ray hits them. While a world plays
//! these commands change what is drawn and the state hash (the hash of the world's text), and
//! nothing else of the simulation.

use crate::error::{CommandError, bad, failed};
use crate::params::Params;
use crate::session::{Edit, Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, excerpt, kind_of, nearest, param, spec};
use gamecraft_world::limits::{
    MAX_SHEET_NAME_CHARS, SHEET_GRID_MAX, TILEMAP_CELLS_MAX, TILEMAP_SIDE_MAX,
};
use gamecraft_world::{
    Component, EMPTY_TILE, EntityId, Sheet, SpriteAlpha, SpriteFilter, TileMap, TilePlane,
    is_sheet_name,
};
use serde_json::{Value, json};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[
    Registration {
        spec: sheet_add_spec,
        handler: Handler::World(sheet_add),
    },
    Registration {
        spec: sheet_set_spec,
        handler: Handler::World(sheet_set),
    },
    Registration {
        spec: sheet_remove_spec,
        handler: Handler::World(sheet_remove),
    },
    Registration {
        spec: sheet_list_spec,
        handler: Handler::Query(sheet_list),
    },
    Registration {
        spec: sheet_get_spec,
        handler: Handler::Query(sheet_get),
    },
    Registration {
        spec: tilemap_add_spec,
        handler: Handler::World(tilemap_add),
    },
    Registration {
        spec: tilemap_update_spec,
        handler: Handler::World(tilemap_update),
    },
    Registration {
        spec: tilemap_set_cells_spec,
        handler: Handler::World(tilemap_set_cells),
    },
    Registration {
        spec: tilemap_get_spec,
        handler: Handler::Query(tilemap_get),
    },
    Registration {
        spec: tilemap_remove_spec,
        handler: Handler::World(tilemap_remove),
    },
    Registration {
        spec: tile_spec,
        handler: Handler::Query(tile),
    },
];

const NAME_DOC: &str = "The sheet's name: 1 to 64 ASCII letters, digits, `-` and `_`, such as \
     \"town\"; a `sprite` or a `tilemap` names it by this name.";
const IMAGE_DOC: &str = "The image: a path inside the pack's assets/ folder ending in .png, \
     .jpg or .jpeg (sprites/town.png), an asset of its own with its licence record (asset.import \
     writes it; asset.list, asset.credits), not under textures/, the models' store.";
const GRID_DOC: &str = "How the image is cut into frames, [columns, rows], 1 to 1024 each and \
     at most 65536 frames together; a frame is width / columns by height / rows pixels. The \
     frames run in rows from the top-left. Default [1, 1], one frame.";
const SHEET_OF_MAP_DOC: &str = "The sheet whose frames are the tiles, by name (sheet.list); a \
     tile is a frame of it, by number in rows from the top-left.";
const CELLS_DOC: &str = "The grid's columns and rows, [columns, rows], 1 to 1024 each and at \
     most 262144 cells together.";
const CELL_M_DOC: &str = "A cell's width along the columns and height along the rows, [w, h] \
     metres, 0.01 to 1000 each, before the entity's scale.";
const TILES_DOC: &str = "The tile of every cell, row-major from cell (0, 0): a frame of the \
     sheet, or -1 for a cell that shows nothing; exactly columns x rows of them. Left out: \
     every cell empty (tilemap.set_cells fills them).";
const TINT_DOC: &str = "Linear RGB the frames are multiplied with, each channel 0 to 1. Default \
     white [1, 1, 1].";
const OPACITY_DOC: &str = "How opaque it is, 0 to 1, on top of the frames' own alpha. Default 1.";
const ALPHA_DOC: &str = "blend: blended over what is behind it, soft edges, drawn back to \
     front; cutout: cut below half alpha and drawn whole above it, a hard edge (pixel art). \
     Default blend.";
const FILTER_DOC: &str = "linear: smooth, with the image's own mip chain; nearest: the nearest \
     texel, crisp pixel art when it is magnified. Default linear.";
const PLANE_DOC: &str = "How the grid lies in the entity's own frame: ground is flat, columns \
     to +x and rows to +z (a plan read from above, north up the screen); wall stands upright, \
     columns to +x and rows down, facing +z (whoever the entity faces sees it mirrored). \
     Default ground.";
/// How far off a map's plane a point may be for `query.tile`, metres.
const TILE_WITHIN_DEFAULT_M: f64 = 0.5;
const WITHIN_DOC: &str = "How far off the map's plane the point may be, metres, 0 to 100; \
     nearer cells count, farther ones do not. Default 0.5.";

const SHEET_RESULT: &str = "{name, image, grid: [columns, rows], frames}";
// ---- sheets -------------------------------------------------------------------------------

/// The name a sheet is given by the `name` parameter, cut to what a sentence shows.
fn sheet_name(p: &Params<'_>) -> Result<String, CommandError> {
    let name = p
        .str("name")?
        .ok_or_else(|| bad("missing `name`: the sheet's name"))?;
    let shown = excerpt(name);
    if !is_sheet_name(name) {
        return Err(bad(format!(
            "`name` is \"{shown}\"; a sheet's name is 1 to {MAX_SHEET_NAME_CHARS} ASCII \
             letters, digits, `-` and `_`, such as \"town\""
        )));
    }
    Ok(name.to_owned())
}

/// `[columns, rows]` or `[w, h]`: two whole numbers from `lo` to `hi` each.
fn whole_pair(
    p: &Params<'_>,
    name: &str,
    what: &str,
    lo: u64,
    hi: u64,
) -> Result<Option<[u32; 2]>, CommandError> {
    let Some(v) = p.value(name) else {
        return Ok(None);
    };
    let Some(items) = v.as_array().filter(|a| a.len() == 2) else {
        return Err(bad(format!(
            "`{name}` must be {what}, two whole numbers from {lo} to {hi}; got {}",
            kind_of(v)
        )));
    };
    let mut out = [0u32; 2];
    for (i, slot) in out.iter_mut().enumerate() {
        *slot = items
            .get(i)
            .and_then(Value::as_u64)
            .filter(|n| *n >= lo && *n <= hi)
            .and_then(|n| u32::try_from(n).ok())
            .ok_or_else(|| {
                bad(format!(
                    "`{name}[{i}]` must be a whole number from {lo} to {hi}; got {}",
                    kind_of(items.get(i).unwrap_or(&Value::Null))
                ))
            })?;
    }
    Ok(Some(out))
}

/// The image path of a sheet command when given: the world's own rule, in a sentence of the
/// command.
fn image_of(p: &Params<'_>) -> Result<Option<String>, CommandError> {
    let Some(image) = p.str("image")? else {
        return Ok(None);
    };
    let shown = excerpt(image);
    if !gamecraft_world::is_image_path(image) {
        return Err(bad(format!(
            "`image` is \"{shown}\"; it must be a path inside the pack's assets/ folder ending \
             in .png, .jpg or .jpeg, 1 to {} ASCII letters, digits, `-`, `_`, `.` and `/`, \
             without `..`, such as \"sprites/town.png\"",
            gamecraft_world::MAX_ASSET_PATH_CHARS
        )));
    }
    Ok(Some(image.to_owned()))
}

/// A sheet as the commands give it.
fn shown_sheet(
    name: &str,
    sheet: &Sheet,
    users: Vec<EntityId>,
    world: &gamecraft_world::World,
) -> Value {
    let users: Vec<Value> = users
        .iter()
        .filter_map(|id| world.entity(*id))
        .map(|e| json!({"id": e.id.0, "name": e.name}))
        .collect();
    json!({
        "name": name,
        "image": sheet.image,
        "grid": sheet.grid,
        "frames": sheet.frames(),
        "users": users,
    })
}

fn sheet_add(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let name = sheet_name(&p)?;
    let image = image_of(&p)?
        .ok_or_else(|| bad("missing `image`: the path of the image inside the pack"))?;
    let grid =
        whole_pair(&p, "grid", "[columns, rows]", 1, u64::from(SHEET_GRID_MAX))?.unwrap_or([1, 1]);
    if let Some(old) = edit.world.sheet(&name) {
        return Err(failed(format!(
            "a sheet named \"{name}\" is already in the world (image {}, grid [{}, {}]); \
             sheet.set changes it, or give another name",
            old.image, old.grid[0], old.grid[1]
        )));
    }
    let sheet = Sheet::new(image, grid);
    edit.world.sheets.insert(name.clone(), sheet.clone());
    Ok(shown_sheet(&name, &sheet, Vec::new(), &edit.world))
}

fn sheet_set(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let name = sheet_name(&p)?;
    let Some(old) = edit.world.sheet(&name).cloned() else {
        return Err(no_sheet(&name, edit.world.sheets.keys().cloned()));
    };
    let image = image_of(&p)?.unwrap_or(old.image);
    let grid = whole_pair(&p, "grid", "[columns, rows]", 1, u64::from(SHEET_GRID_MAX))?
        .unwrap_or(old.grid);
    let sheet = Sheet::new(image, grid);
    edit.world.sheets.insert(name.clone(), sheet.clone());
    let users = edit.world.sheet_users(&name);
    Ok(shown_sheet(&name, &sheet, users, &edit.world))
}

fn sheet_remove(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let name = sheet_name(&p)?;
    if edit.world.sheet(&name).is_none() {
        return Err(no_sheet(&name, edit.world.sheets.keys().cloned()));
    }
    let users = edit.world.sheet_users(&name);
    if !users.is_empty() {
        let shown: Vec<String> = users
            .iter()
            .filter_map(|id| edit.world.entity(*id))
            .take(10)
            .map(|e| format!("{} \"{}\"", e.id, e.name))
            .collect();
        return Err(failed(format!(
            "the sheet \"{name}\" is shown by {} {}: {}; take their `sprite` or `tilemap` \
             component off first, or point them at another sheet",
            users.len(),
            if users.len() == 1 {
                "entity"
            } else {
                "entities"
            },
            shown.join(", ")
        )));
    }
    edit.world.sheets.remove(&name);
    Ok(Value::Null)
}

/// The error for a sheet the world does not have, naming the nearest one.
fn no_sheet(name: &str, known: impl Iterator<Item = String>) -> CommandError {
    let known: Vec<String> = known.take(10).collect();
    let what = if known.is_empty() {
        "no sheet has that name; the world's `sheets` is empty (sheet.add adds one)".to_string()
    } else {
        let hint = nearest(name, known.iter().map(String::as_str))
            .map(|n| format!("; did you mean \"{n}\"?"))
            .unwrap_or_default();
        format!(
            "no sheet has that name{hint}; the sheets are: {}",
            known.join(", ")
        )
    };
    failed(format!("`name` is \"{name}\": {what}"))
}

fn sheet_list(session: &Session, _p: Params<'_>) -> Result<Value, CommandError> {
    let world = session.current_world();
    let sheets: Vec<Value> = world
        .sheets
        .iter()
        .map(|(name, sheet)| shown_sheet(name, sheet, world.sheet_users(name), world))
        .collect();
    Ok(json!({ "sheets": sheets }))
}

fn sheet_get(session: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let name = sheet_name(&p)?;
    let world = session.current_world();
    let Some(sheet) = world.sheet(&name) else {
        return Err(no_sheet(&name, world.sheets.keys().cloned()));
    };
    Ok(shown_sheet(&name, sheet, world.sheet_users(&name), world))
}

fn sheet_add_spec() -> CommandSpec {
    spec(
        "sheet.add",
        "Add Sheet",
        "Adds a sheet to the world's `sheets`: an image of a pack cut into equal frames in \
         rows from the top-left (a flip-book's frames, a tile atlas), which a `sprite` \
         component or a `tilemap` shows by name. The image is an asset of its own with its \
         licence record, not one of the models' texture store. The same commands act on a \
         running world (AGENTS.md rule 6): a sheet added while the world plays can be shown \
         from the next picture on.",
        vec![
            param("name", T::String, NAME_DOC).required(),
            param("image", T::String, IMAGE_DOC).required(),
            param("grid", T::Array, GRID_DOC).default(json!([1, 1])),
        ],
        SHEET_RESULT,
        json!({"name": "town", "image": "sprites/town.png", "grid": [8, 4]}),
    )
}

fn sheet_set_spec() -> CommandSpec {
    spec(
        "sheet.set",
        "Set Sheet",
        "Changes the image or the frame grid of a sheet; only the fields given change. A \
         grid with fewer frames is refused while a sprite's `frame` or a tile map's tile \
         falls past the last, naming the entity and the field.",
        vec![
            param("name", T::String, NAME_DOC).required(),
            param("image", T::String, IMAGE_DOC),
            param("grid", T::Array, GRID_DOC),
        ],
        &format!("{SHEET_RESULT}, users: [{{id, name}}]"),
        json!({"name": "town", "grid": [8, 1]}),
    )
}

fn sheet_remove_spec() -> CommandSpec {
    spec(
        "sheet.remove",
        "Remove Sheet",
        "Removes a sheet from the world. Refused, naming them, while a sprite or a tile map \
         shows it: take that component off first.",
        vec![param("name", T::String, NAME_DOC).required()],
        "null",
        json!({"name": "town"}),
    )
}

fn sheet_list_spec() -> CommandSpec {
    spec(
        "sheet.list",
        "List Sheets",
        "Lists the sheets of the current world: name, image, frame grid and how many frames \
         it holds, and which entities show it.",
        vec![],
        &format!("{{sheets: [{{{SHEET_RESULT}, users: [{{id, name}}]}}]}}"),
        json!({}),
    )
    .query()
}

fn sheet_get_spec() -> CommandSpec {
    spec(
        "sheet.get",
        "Get Sheet",
        "Gives one sheet: its image, its frame grid and how many frames it holds, and the \
         entities that show it. The error names the nearest sheet when `name` is misspelt.",
        vec![param("name", T::String, NAME_DOC).required()],
        &format!("{SHEET_RESULT}, users: [{{id, name}}]"),
        json!({"name": "town"}),
    )
    .query()
}

// ---- tile maps ----------------------------------------------------------------------------

/// The `tiles` parameter, a list: exactly `count` tiles.
fn tiles_of(list: &[Value], count: usize, cells: [u32; 2]) -> Result<Vec<i32>, CommandError> {
    if list.len() > TILEMAP_CELLS_MAX as usize {
        return Err(bad(format!(
            "`tiles` holds {} tiles; a tile map has at most {TILEMAP_CELLS_MAX} cells",
            list.len()
        )));
    }
    if list.len() != count {
        return Err(bad(format!(
            "`tiles` holds {} tiles for a {} x {} map (expected {count}); -1 for an empty cell",
            list.len(),
            cells[0],
            cells[1]
        )));
    }
    list.iter()
        .enumerate()
        .map(|(i, t)| tile_of(t, &format!("tiles[{i}]")))
        .collect()
}

/// The map the parameters give over `current` (the map there is, or a blank one): `sheet`,
/// `plane`, `cells`, `cell_m`, `tiles`, `tint`, `opacity`, `alpha` and `filter`, each as it
/// is when left out. Without `tiles` the map keeps the tiles of `current` that fit the grid,
/// row-major, and empties the rest. The world checks the fields' ranges with the entity
/// ([`gamecraft_world::TileMap::validate`]); this reads their shape.
fn map_from(p: &Params<'_>, current: &TileMap) -> Result<TileMap, CommandError> {
    let sheet = match p.str("sheet")? {
        Some(s) => {
            if !is_sheet_name(s) {
                return Err(bad(format!(
                    "`sheet` is {:?}; it must name a sheet: 1 to {MAX_SHEET_NAME_CHARS} ASCII \
                     letters, digits, `-` and `_`, such as \"town\"",
                    excerpt(s)
                )));
            }
            s.to_owned()
        }
        None => current.sheet.clone(),
    };
    let plane = match p.str("plane")? {
        Some("ground") => TilePlane::Ground,
        Some("wall") => TilePlane::Wall,
        Some(other) => {
            return Err(bad(format!(
                "`plane` is {:?}; it must be \"ground\" or \"wall\"",
                excerpt(other)
            )));
        }
        None => current.plane,
    };
    let cells = whole_pair(
        p,
        "cells",
        "[columns, rows]",
        1,
        u64::from(TILEMAP_SIDE_MAX),
    )?
    .unwrap_or(current.cells);
    let count = cells[0].saturating_mul(cells[1]);
    if count > TILEMAP_CELLS_MAX {
        return Err(bad(format!(
            "`cells` is [{}, {}]: {count} cells together, and a tile map holds at most \
             {TILEMAP_CELLS_MAX}",
            cells[0], cells[1]
        )));
    }
    let count = count as usize;
    let cell_m = match p.pair("cell_m")? {
        Some(given) => given,
        None => current.cell_m,
    };
    let tiles = if let Some(v) = p.value("tiles") {
        let Some(list) = v.as_array() else {
            return Err(bad(format!(
                "`tiles` must be a list of tiles such as [0, 1, -1], one per cell in rows from \
                 cell (0, 0); got {}",
                kind_of(v)
            )));
        };
        tiles_of(list, count, cells)?
    } else {
        current
            .tiles
            .iter()
            .copied()
            .chain(std::iter::repeat(EMPTY_TILE))
            .take(count)
            .collect()
    };
    let mut map = TileMap::new(sheet, plane, cells, cell_m, tiles);
    if let Some(tint) = p.rgb("tint")? {
        map.tint = [tint[0] as f32, tint[1] as f32, tint[2] as f32];
    }
    if let Some(opacity) = p.f64("opacity")? {
        map.opacity = opacity;
    }
    map.alpha = match p.str("alpha")? {
        Some("blend") => SpriteAlpha::Blend,
        Some("cutout") => SpriteAlpha::Cutout,
        Some(other) => {
            return Err(bad(format!(
                "`alpha` is {:?}; it must be \"blend\" or \"cutout\"",
                excerpt(other)
            )));
        }
        None => current.alpha,
    };
    map.filter = match p.str("filter")? {
        Some("linear") => SpriteFilter::Linear,
        Some("nearest") => SpriteFilter::Nearest,
        Some(other) => {
            return Err(bad(format!(
                "`filter` is {:?}; it must be \"linear\" or \"nearest\"",
                excerpt(other)
            )));
        }
        None => current.filter,
    };
    Ok(map)
}

/// The answer of the commands that add or change a map.
fn map_answer(id: EntityId, map: &TileMap) -> Value {
    json!({
        "id": id.0,
        "cells": map.cells,
        "cell_m": map.cell_m,
        "filled": map.filled(),
    })
}

/// The tile map of the entity `id`, to change; the error says what the entity has when it
/// has none.
fn map_mut<'w>(edit: &'w mut Edit<'_>, id: EntityId) -> Result<&'w mut TileMap, CommandError> {
    let entity = edit
        .world
        .entity_mut(id)
        .ok_or_else(|| failed(format!("no entity has the id {id}")))?;
    if entity.tile_map().is_none() {
        let has: Vec<&str> = entity.components.iter().map(Component::kind).collect();
        return Err(failed(format!(
            "entity {id} has no `tilemap` component to change; its components: {} (tilemap.add \
             with `entity` adds one)",
            if has.is_empty() {
                "none".to_owned()
            } else {
                has.join(", ")
            }
        )));
    }
    entity
        .tile_map_mut()
        .ok_or_else(|| failed(format!("entity {id} has no `tilemap` component")))
}

/// The tile of `value` in `field`: a whole number that fits an `i32`.
fn tile_of(value: &Value, field: &str) -> Result<i32, CommandError> {
    value
        .as_i64()
        .and_then(|n| i32::try_from(n).ok())
        .ok_or_else(|| {
            bad(format!(
                "`{field}` must be a tile, a whole number (a frame of the sheet, or -1 for an \
             empty cell); got {}",
                kind_of(value)
            ))
        })
}

fn tilemap_add(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let existing = p.entity_named("entity", &edit.world)?;
    // On an entity that exists, or on a new one placed as entity.add places one.
    // A blank map: what the fields left out start from (the sheet and the grid are given).
    let blank = TileMap::empty("town", TilePlane::Ground, [1, 1], [1.0, 1.0]);
    let map = map_from(&p, &blank)?;
    let id = match existing {
        Some(id) => {
            for key in [
                "name",
                "position",
                "at",
                "offset_m",
                "rotation_y_deg",
                "pitch_deg",
                "roll_deg",
                "scale",
                "layer",
            ] {
                if p.has(key) {
                    return Err(bad(format!(
                        "`{key}` places a new entity; with `entity` the map stands on that \
                         entity as it is. Give `entity` or a placement, not both"
                    )));
                }
            }
            let entity = edit
                .world
                .entity_mut(id)
                .ok_or_else(|| failed(format!("no entity has the id {id}")))?;
            if entity.tile_map().is_some() {
                return Err(failed(format!(
                    "entity {id} already has a `tilemap` component; tilemap.update changes it"
                )));
            }
            entity
                .store_component(Component::TileMap(map))
                .map_err(|e| bad(e.to_string()))?;
            id
        }
        None => {
            let position = crate::entity_cmds::placement(edit, &p)?.ok_or_else(|| {
                bad(
                    "missing `position` or `at` (or `entity`, to put the tile map on an entity \
                     that exists); give one of them",
                )
            })?;
            let orientation = crate::entity_cmds::new_orientation(&p)?.unwrap_or_default();
            let draft = gamecraft_world::EntityDraft {
                name: p.str("name")?.unwrap_or("").to_owned(),
                position,
                rotation_y_deg: orientation.yaw_deg,
                pitch_deg: orientation.pitch_deg,
                roll_deg: orientation.roll_deg,
                scale: crate::entity_cmds::scale_of(&p)?.unwrap_or(gamecraft_world::Scale::ONE),
                components: vec![Component::TileMap(map)],
                layer: crate::entity_cmds::layer_of(p)?.flatten(),
            };
            edit.world
                .add_entity(draft)
                .map_err(|e| bad(e.to_string()))?
        }
    };
    let map = map_mut(edit, id)?;
    Ok(map_answer(id, map))
}

fn tilemap_update(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let id = p.required_entity("entity", &edit.world)?;
    let current = map_mut(edit, id)?.clone();
    let map = map_from(&p, &current)?;
    let slot = map_mut(edit, id)?;
    *slot = map;
    Ok(map_answer(id, slot))
}

fn tilemap_set_cells(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let id = p.required_entity("entity", &edit.world)?;
    let empty: Vec<Value> = Vec::new();
    let list = p.value("cells").and_then(Value::as_array).unwrap_or(&empty);
    if list.is_empty() || list.len() > TILEMAP_CELLS_MAX as usize {
        return Err(bad(format!(
            "`cells` holds {} cells; give 1 to {TILEMAP_CELLS_MAX} of [[column, row, tile]]",
            list.len()
        )));
    }
    // The grid and the sheet's frames before anything changes: what a cell and a tile must
    // fit.
    let (columns, rows, sheet) = {
        let map = map_mut(edit, id)?;
        let [columns, rows] = map.cells;
        (columns, rows, map.sheet.clone())
    };
    let frames = edit
        .world
        .sheet(&sheet)
        .map_or(0, Sheet::frames)
        .min(i32::MAX as u32);
    let mut changes = Vec::with_capacity(list.len());
    for (i, v) in list.iter().enumerate() {
        let field = format!("cells[{i}]");
        let Some(triple) = v.as_array().filter(|t| t.len() == 3) else {
            return Err(bad(format!(
                "`{field}` must be [column, row, tile], such as [0, 0, 3] or [1, 0, -1]; got {}",
                kind_of(v)
            )));
        };
        let mut cell = [0u32; 2];
        for (k, slot) in cell.iter_mut().enumerate() {
            *slot = triple
                .get(k)
                .and_then(Value::as_u64)
                .and_then(|n| u32::try_from(n).ok())
                .ok_or_else(|| {
                    bad(format!(
                        "`{field}` must be [column, row, tile] of whole numbers; got {}",
                        kind_of(v)
                    ))
                })?;
        }
        let tile = tile_of(triple.get(2).unwrap_or(&Value::Null), &field)?;
        if cell[0] >= columns || cell[1] >= rows {
            return Err(bad(format!(
                "`{field}` is [{}, {}, {}]: the map has {columns} column{} and {rows} row{}, so \
                 the column must be 0 to {} and the row 0 to {}",
                cell[0],
                cell[1],
                tile,
                if columns == 1 { "" } else { "s" },
                if rows == 1 { "" } else { "s" },
                columns.saturating_sub(1),
                rows.saturating_sub(1)
            )));
        }
        if tile < EMPTY_TILE {
            return Err(bad(format!(
                "`{field}` is [{}, {}, {tile}]: a tile is a frame of the sheet, or -1 for an \
                 empty cell",
                cell[0], cell[1]
            )));
        }
        if tile != EMPTY_TILE && tile >= frames as i32 {
            let last = frames.saturating_sub(1);
            return Err(bad(format!(
                "`{field}` is [{}, {}, {tile}]: past the last frame of sheet \"{sheet}\" (it \
                 holds {frames} frame{}, 0 to {last}); use a frame in that range, or -1 for an \
                 empty cell",
                cell[0],
                cell[1],
                if frames == 1 { "" } else { "s" }
            )));
        }
        changes.push((cell, tile));
    }
    let map = map_mut(edit, id)?;
    let mut changed = 0usize;
    for (cell, tile) in changes {
        let index = cell[1] as usize * columns as usize + cell[0] as usize;
        if let Some(old) = map.tiles.get_mut(index)
            && *old != tile
        {
            *old = tile;
            changed += 1;
        }
    }
    Ok(json!({"id": id.0, "changed": changed}))
}

fn tilemap_get(session: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let world = session.current_world();
    let id = p.required_entity("entity", world)?;
    let Some(entity) = world.entity(id) else {
        return Err(failed(format!("no entity has the id {id}")));
    };
    let Some(map) = entity.tile_map() else {
        return Err(failed(format!(
            "entity {id} has no `tilemap` component; entity.find with `component: \
             \"tilemap\"` lists the tile maps"
        )));
    };
    Ok(json!({
        "id": entity.id.0,
        "name": entity.name,
        "position": entity.position,
        "rotation_y_deg": entity.rotation_y_deg,
        "pitch_deg": entity.pitch_deg,
        "roll_deg": entity.roll_deg,
        "scale": entity.scale,
        "tilemap": map,
        "filled": map.filled(),
    }))
}

fn tilemap_remove(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let id = p.required_entity("entity", &edit.world)?;
    // That there is one to remove, with the sentence of the others when there is not.
    map_mut(edit, id)?;
    let entity = edit
        .world
        .entity_mut(id)
        .ok_or_else(|| failed(format!("no entity has the id {id}")))?;
    entity.remove_component("tilemap");
    Ok(Value::Null)
}

fn tile(session: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let world = session.current_world();
    let id = p.required_entity("entity", world)?;
    let point = p
        .point3("point")?
        .ok_or_else(|| bad("missing `point`: [x, y, z] in the world, metres"))?;
    let within_m = p.f64("within_m")?.unwrap_or(TILE_WITHIN_DEFAULT_M);
    if !(0.0..=100.0).contains(&within_m) {
        return Err(bad(format!(
            "`within_m` must be from 0 to 100 metres; got {within_m}"
        )));
    }
    let Some(entity) = world.entity(id) else {
        return Err(failed(format!("no entity has the id {id}")));
    };
    let Some(map) = entity.tile_map() else {
        return Err(failed(format!(
            "entity {id} has no `tilemap` component; query.tile says which cell of a tile map \
             a point is on"
        )));
    };
    let cell = map.cell_at_world(entity, point, within_m);
    let tile = cell.and_then(|c| map.tile_at(c));
    let centre = cell.and_then(|c| map.cell_centre(c));
    Ok(json!({
        "entity": entity.id.0,
        "sheet": map.sheet,
        "plane": map.plane.name(),
        "cells": map.cells,
        "cell": cell,
        "tile": tile,
        "centre_m": centre,
    }))
}

fn tilemap_add_spec() -> CommandSpec {
    spec(
        "tilemap.add",
        "Add Tile Map",
        "Adds a tile map: a grid of cells, each showing a frame of a sheet (the ground of a \
         level seen from above, the walls of a side view, a layer of parallax). It is a new \
         entity placed as entity.add places one (the entity's position is the corner of cell \
         (0, 0)), or, with `entity`, a component on an entity that exists. Every cell is \
         empty until `tiles` or tilemap.set_cells fills it. Decoration: nothing collides with \
         it and no ray hits it; the ground a character walks on is the terrain's, a wall is a \
         `shape`. The same command acts on a running world.",
        vec![
            param(
                "entity",
                T::Entity,
                "Puts the tile map on an entity that exists (its position, turn and scale \
                 are the map's); give this or a placement, not both. The entity must have no \
                 `tilemap` yet (tilemap.update changes one).",
            ),
            param("name", T::String, "The new entity's name, at most 200 characters; need not be unique.").default(json!("")),
            crate::entity_cmds::position_param(),
            crate::entity_cmds::at_param(),
            crate::entity_cmds::offset_param(),
            param("rotation_y_deg", T::Number, "Turn about +Y, counter-clockwise seen from above; 0 faces north (-Z). Applied first, then `pitch_deg`, then `roll_deg`.").unit("deg").default(json!(0)),
            crate::entity_cmds::pitch_param(Some(json!(0))),
            crate::entity_cmds::roll_param(Some(json!(0))),
            param("scale", T::Scale, &crate::entity_cmds::scale_param_doc()).default(json!(1)),
            crate::entity_cmds::layer_param("The layer the new entity belongs to."),
            param("sheet", T::String, SHEET_OF_MAP_DOC).required(),
            param("plane", T::String, PLANE_DOC).default(json!("ground")),
            param("cells", T::Array, CELLS_DOC).required(),
            param("cell_m", T::Point2, CELL_M_DOC).unit("m").required(),
            param("tiles", T::Array, TILES_DOC),
            param("tint", T::Color, TINT_DOC),
            param("opacity", T::Number, OPACITY_DOC).default(json!(1)),
            param("alpha", T::String, ALPHA_DOC).default(json!("blend")),
            param("filter", T::String, FILTER_DOC).default(json!("linear")),
        ],
        "{id, cells: [columns, rows], cell_m: [w, h], filled}",
        json!({
            "name": "Pavement",
            "position": [2.0, 0.0, -3.0],
            "sheet": "town",
            "cells": [4, 2],
            "cell_m": [1, 1],
            "tiles": [0, 1, 1, 0, 1, -1, -1, 1]
        }),
    )
}

fn tilemap_update_spec() -> CommandSpec {
    spec(
        "tilemap.update",
        "Update Tile Map",
        "Changes the tile map of an entity: its sheet, plane, grid, cell size, tiles, tint, \
         opacity, alpha mode or filter; only the fields given change, the rest as they are. A \
         new grid keeps the tiles that fit (row-major) and empties the rest unless `tiles` \
         gives them all. The same command acts on a running world.",
        vec![
            param(
                "entity",
                T::Entity,
                "The entity of the tile map: its id as a number, or its name as a string.",
            )
            .required(),
            param("sheet", T::String, SHEET_OF_MAP_DOC),
            param("plane", T::String, PLANE_DOC),
            param("cells", T::Array, CELLS_DOC),
            param("cell_m", T::Point2, CELL_M_DOC).unit("m"),
            param("tiles", T::Array, TILES_DOC),
            param("tint", T::Color, TINT_DOC),
            param("opacity", T::Number, OPACITY_DOC),
            param("alpha", T::String, ALPHA_DOC),
            param("filter", T::String, FILTER_DOC),
        ],
        "{id, cells: [columns, rows], cell_m: [w, h], filled}",
        json!({"entity": "Ground", "tint": [0.8, 0.9, 1.0], "opacity": 0.9}),
    )
}

fn tilemap_set_cells_spec() -> CommandSpec {
    spec(
        "tilemap.set_cells",
        "Set Tile Map Cells",
        "Sets tiles of a tile map, many at once: each `[column, row, tile]` names a cell \
         and the frame of the sheet it shows, or -1 to empty it; the answer counts the cells \
         that changed. One undo step, checked once, for a whole row or a painted region. A \
         cell outside the grid, or a tile past the sheet's last frame, is an error naming it, \
         and nothing changes. The same command acts on a running world: a game master paves \
         a road while the world plays.",
        vec![
            param(
                "entity",
                T::Entity,
                "The entity of the tile map: its id as a number, or its name as a string.",
            )
            .required(),
            param(
                "cells",
                T::Array,
                "[[column, row, tile], ...]: 1 to 262144 of them; the column 0 to one below \
                 the grid's columns, the row 0 to one below its rows, the tile a frame of the \
                 sheet or -1.",
            )
            .required(),
        ],
        "{id, changed}",
        json!({"entity": "Ground", "cells": [[3, 5, 1], [4, 5, 1], [5, 5, 1]]}),
    )
}

fn tilemap_get_spec() -> CommandSpec {
    spec(
        "tilemap.get",
        "Get Tile Map",
        "Gives the tile map of an entity: where its entity stands and every field of the \
         map, its tiles in rows from cell (0, 0), and how many cells are filled. The error \
         names the entity's components when it has none.",
        vec![
            param(
                "entity",
                T::Entity,
                "The entity of the tile map: its id as a number, or its name as a string.",
            )
            .required(),
        ],
        "{id, name, position, rotation_y_deg, pitch_deg, roll_deg, scale, tilemap: {sheet, \
         plane, cells, cell_m, tiles, tint?, opacity?, alpha?, filter?}, filled}",
        json!({"entity": "Ground"}),
    )
    .query()
}

fn tilemap_remove_spec() -> CommandSpec {
    spec(
        "tilemap.remove",
        "Remove Tile Map",
        "Removes the `tilemap` component of an entity; the entity stays, with its other \
         components. The same command acts on a running world.",
        vec![
            param(
                "entity",
                T::Entity,
                "The entity of the tile map: its id as a number, or its name as a string.",
            )
            .required(),
        ],
        "null",
        json!({"entity": "Ground"}),
    )
}

fn tile_spec() -> CommandSpec {
    spec(
        "query.tile",
        "Tile at a Point",
        "Says which cell of a tile map a point of the world is on, and the tile it shows: \
         for a character that walks onto a tile, a click on the map, a trigger that asks \
         what lies under a point. The point is taken into the map's entity's own frame (its \
         position, turn and scale); `within_m` is how far off the map's plane it may be. \
         Off the grid, off the plane or at a number that is not one, the cell and the tile \
         are null.",
        vec![
            param(
                "entity",
                T::Entity,
                "The entity of the tile map: its id as a number, or its name as a string.",
            )
            .required(),
            param(
                "point",
                T::Point3,
                "The point in the world, [x, y, z] metres.",
            )
            .unit("m")
            .required(),
            param("within_m", T::Number, WITHIN_DOC)
                .unit("m")
                .default(json!(0.5)),
        ],
        "{entity, sheet, plane, cells: [columns, rows], cell: [column, row] | null, tile | \
         null, centre_m: [x, y, z] | null (the cell's centre in the world)}",
        json!({"entity": "Ground", "point": [3.2, 0.1, 5.7]}),
    )
    .query()
}
