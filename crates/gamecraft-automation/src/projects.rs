//! Projects on disk (not in the browser): `project.new`, `project.open`, `project.save`,
//! `project.export`, `project.info`, `pack.add_dependency` and `project.query`
//! (`docs/design/projects.md`).
//!
//! The host reads a pack's files into a map of path to text and hands them to
//! `gamecraft-project`, which layers them into one world; saving goes the other way. Every
//! file read lies inside its pack's folder (a link out is refused) and every pack inside the
//! read root; every file written lies inside the project's folder, inside the write root.
//!
//! A **world file** finds its pack too (`file.open`): the nearest `pack.json` above the file,
//! the pack the command names, or the host's own; all that chain gives beside its worlds is
//! read then (assets, sounds, languages, interface and catalogs) ([`open_pack_assets`], [`find_pack_above`]). Last of
//! all it finds the `assets/` folder an export wrote beside it with `with_assets`
//! ([`beside_assets`], [`EXPORT_MARKER`]), which stands for a pack without a `pack.json`
//! ([`open_beside_assets`]); the languages the export wrote beside the file (`lang/<tag>.json`,
//! the project's, layered) are that pack's (`docs/design/locale.md`, *A bundle*).

use crate::commands::{host_spec, strip_owner};
use crate::fields::Fields;
use crate::files::{Direction, RAISE_CAP, mb, resolve, write_whole};
use crate::host::{Access, Host, ProjectIndex};
use gamecraft_engine::{CommandSpec, ParamType as T, param};
use gamecraft_project::{
    Cell, MAX_PACKS, Manifest, PackSource, Project, Saving, textures::content_hash,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::path::{Component, Path, PathBuf};

/// Most bytes all the files of one project may hold together, unless the host's world-file
/// cap ([`Access::max_world_bytes`]) is higher.
pub(crate) const MAX_PROJECT_BYTES: u64 = 512 * 1024 * 1024;
/// The file that marks the `assets/` folder `project.export` wrote with `with_assets` beside a
/// world file: opened, the file takes its models from that folder, as from a pack. A dot-file
/// is no asset, so the licence gate does not see it; its presence is also what makes the
/// folder the export's own, the only one an export writes over.
const EXPORT_MARKER: &str = ".gamecraft-export";
/// The id of the pack an export's `assets/` folder stands for (in `file.open`'s `pack` and in
/// the asset listings).
const EXPORT_PACK_ID: &str = "export";
/// Most files read from one pack.
const MAX_PACK_FILES: usize = 100_000;
/// Rows `project.query` returns when `limit` is left out, and at most.
pub(crate) const MAX_QUERY_ROWS: u64 = 1000;

/// A project as the host just loaded it, before it is taken as the open project
/// ([`Host::take_project`]).
struct Loaded<'a> {
    project: Project,
    /// The root pack's folder (resolved).
    dir: PathBuf,
    world: gamecraft_world::World,
    /// Whether the document is the one the project was made from (`project.new`): the
    /// heightmap's samples are the session's then, not the folder's.
    from_session: bool,
    /// The files it was loaded from: they say whether an index on disk already holds their
    /// world.
    packs: &'a BTreeMap<String, PackSource>,
    /// The first step of an open in two steps: the cells round a view were read and loaded,
    /// the rest is not read yet (`Host::project_open` with `near`). The index waits for the
    /// whole. `Some(parts, None)` while the rest is unread; `Some(parts, Some(ms))` for the
    /// whole, once it was read.
    parts: Option<Parts>,
}

/// A project opened with the cells round a view read first, and the rest before the first
/// command that is not a picture (`docs/design/streaming.md`, *Opening from the cells' files*).
#[derive(Clone, Debug, Default)]
pub(crate) struct Parts {
    /// The cells that were read first, nearest first.
    pub near: Vec<Cell>,
    /// Where the view stands, `[x, z]`.
    pub at: [f64; 2],
    /// How far the round reached, metres.
    pub radius_m: f64,
    /// How long reading the rest and opening the whole took, in milliseconds (as JSON: the
    /// clock's answer); `None` while the rest is unread.
    pub rest_ms: Option<Value>,
}

/// A project opened with the cells round a view read first ([`Host::project_open`] with
/// `near`), whose other cell files are not read yet ([`Host::finish_open`]): before any command
/// but a picture they are read and the project is opened whole, with the world a whole open
/// gives. Nothing but a picture runs on the part, so no edit is made on it and no id of the
/// part is handed out by a command that changes something.
pub(crate) struct Opening {
    /// The root pack's id.
    pub(crate) root: String,
    /// The world.
    pub(crate) world: String,
    /// The packs as read so far, by id: the rest is read into them.
    pub(crate) packs: BTreeMap<String, PackSource>,
    /// The cell files not read yet, nearest first: the pack's id and the file.
    pub(crate) rest: Vec<(String, CellFile)>,
    /// What may still be read of the project, in bytes, and the most one file may be.
    pub(crate) budget: u64,
    pub(crate) cap: u64,
    /// What the answer of the open said of the round, for `project.info` once it is whole.
    pub(crate) parts: Parts,
}

/// A project the host has open.
pub(crate) struct OpenProject {
    pub project: Project,
    /// The root pack's folder (resolved).
    pub dir: PathBuf,
    pub index: Option<Box<dyn ProjectIndex>>,
    /// The view revision the index was brought up to date at.
    pub indexed: Option<u64>,
    /// What the rows describe, when that is a project's files: the host's number for them
    /// ([`index_content`]). `None` when they are the session's world (changed since the
    /// project was loaded, or playing) or when nothing says (just saved, or nothing built).
    pub indexed_content: Option<u64>,
    /// The view revision when the project was loaded: while it is still the session's, the
    /// world shown is the one the files load as.
    pub loaded_view: Option<u64>,
    /// Why the project has no index, as the open said it (`index.error`); `None` when it has
    /// one, or when the host has no indexer at all.
    pub index_problem: Option<String>,
    /// The terrain tiles the cache folder holds, by key, as last written or checked.
    pub terrain_keys: crate::terrain_cache::Keys,
    /// A project opened with the cells round a view read first, and how that went; `None` for
    /// a project opened whole.
    pub parts: Option<Parts>,
}

/// The text of a `cell_size_m` parameter.
const CELL_SIZE_DOC: &str = "Save the world's layers in cells of this side (16 to 16384 m; 512 \
    is usual for a map of several km), one file per cell (layers/<layer>/<cx>_<cz>.json), or 0 \
    for one file per layer. Left out: as the project's world.json says.";

/// `cell_size_m` of `p`: `None` left out, `Some(None)` for 0 (one file per layer).
pub(crate) fn cell_size_param(p: &Fields) -> Result<Option<Option<f64>>, String> {
    match p.get("cell_size_m") {
        None | Some(Value::Null) => Ok(None),
        Some(v) => {
            let n = v.as_f64().ok_or(
                "`cell_size_m` must be a number: the side of a cell in metres (512 is usual), \
                 or 0 for one file per layer",
            )?;
            if n == 0.0 {
                return Ok(Some(None));
            }
            gamecraft_project::cells::check_cell_size(n, "`cell_size_m`")
                .map_err(|e| e.to_string())?;
            Ok(Some(Some(n)))
        }
    }
}

/// `cells` of `p`: a list of `[cx, cz]` whole numbers.
fn cells_param(p: &Fields) -> Result<Option<BTreeSet<Cell>>, String> {
    let Some(value) = p.get("cells").filter(|v| !v.is_null()) else {
        return Ok(None);
    };
    let list = value
        .as_array()
        .ok_or("`cells` must be a list of cells, [[cx, cz], ...]")?;
    if list.len() > gamecraft_project::cells::MAX_AREA_CELLS {
        return Err(format!(
            "`cells` lists {} cells; give at most {}",
            list.len(),
            gamecraft_project::cells::MAX_AREA_CELLS
        ));
    }
    let mut out = BTreeSet::new();
    for (i, item) in list.iter().enumerate() {
        let pair = item.as_array().filter(|a| a.len() == 2);
        let index = |k: usize| {
            pair.and_then(|a| a.get(k))
                .and_then(Value::as_i64)
                .and_then(|n| i32::try_from(n).ok())
        };
        let (Some(x), Some(z)) = (index(0), index(1)) else {
            return Err(format!(
                "`cells[{i}]` must be [cx, cz], two whole numbers (project.cells lists them)"
            ));
        };
        out.insert(Cell { x, z });
    }
    Ok(Some(out))
}

/// A point `[x, z]` of `p`, `None` when left out.
fn point2(p: &Fields, name: &str) -> Result<Option<[f64; 2]>, String> {
    let Some(value) = p.get(name).filter(|v| !v.is_null()) else {
        return Ok(None);
    };
    match value.as_array().map(Vec::as_slice) {
        Some([x, z]) => match (x.as_f64(), z.as_f64()) {
            (Some(x), Some(z)) if x.is_finite() && z.is_finite() => Ok(Some([x, z])),
            _ => Err(format!("`{name}` must be [x, z], two numbers in metres")),
        },
        _ => Err(format!("`{name}` must be [x, z], two numbers in metres")),
    }
}

/// The specs of this module.
pub(crate) fn project_specs() -> Vec<CommandSpec> {
    vec![
        host_spec(
            "project.new",
            "New Project",
            "Makes a new project folder inside the write root from the current document: a pack \
             `id` with pack.json, the world as `worlds/<world>/` (world.json and one file per \
             layer, entities without a layer in `main`) and one file per prefab. The folder must \
             not exist yet or be empty. The project is then open, with nothing to save.",
            vec![
                param(
                    "path",
                    T::String,
                    "The new project folder, inside the write root.",
                )
                .required(),
                param(
                    "id",
                    T::String,
                    "The pack's id: 1 to 64 ASCII letters, digits, `-` and `_`.",
                )
                .required(),
                param("name", T::String, "The pack's name for people.").required(),
                param(
                    "world",
                    T::String,
                    "The world's folder name (a plain name).",
                )
                .default(json!("main")),
                param("cell_size_m", T::Number, CELL_SIZE_DOC).unit("m"),
            ],
            "{path, id, world, files: [paths written], index, terrain}",
            json!({"path": "valley", "id": "valley", "name": "Green valley"}),
        ),
        host_spec(
            "project.open",
            "Open Project",
            "Opens the project folder `path` (with a pack.json) inside the read root and its \
             dependencies (a dependency's `path` relative to the pack that names it, else the \
             project's packs/<id>), layers the packs into one world and makes it the document, \
             with a new history; a running simulation stops. Remembers which file every \
             entity, prefab and world field came from, and builds the index. The terrain is \
             built from the root pack's tile cache (worlds/<world>/terrain/cache, ignored by \
             git): current tiles are read, missing or stale ones built (and written when the \
             folder is inside the write root). A pack that is missing, a cycle, a file that is \
             not valid or a link out of a pack is an error, and the session stays as it was.",
            vec![
                param(
                    "path",
                    T::String,
                    "The project folder, inside the read root.",
                )
                .required(),
                param(
                    "world",
                    T::String,
                    "The world to open; the root pack's first world when left out.",
                ),
                param(
                    "cells",
                    T::Array,
                    "Load only these cells of layers split into cells, [[cx, cz], ...] \
                     (project.cells finds the cells of an area); layers that are one file load \
                     whole. Such a project cannot be saved. Left out: everything.",
                ),
                param(
                    "near",
                    T::Array,
                    "\\[x, z]: open in two steps, for a large world saved in cells. The \
                     cell files within `radius_m` of this place on the ground are read first, \
                     nearest first, and loaded, so that a picture can be drawn at once; the \
                     rest of the cells is read before the next command that is not a picture \
                     (view.render, view.screenshot, view.streaming), and the project is then \
                     whole, with the world a whole open gives, and saves as any other. Until \
                     then nothing is edited, and a picture names no entity by id (its id in the \
                     part is not the whole's): by name. Not with `cells`.",
                ),
                param(
                    "at_start",
                    T::Boolean,
                    "Open in two steps as `near` does, round the world's own start view: the \
                     place its world.json records as `start` (project.save writes it for a \
                     world saved in cells: where the player's character stands, the first \
                     character in id order, else the place of the camera the world names). \
                     What a window does when it opens a project. A world that records no \
                     start opens whole, with a warning. Not with `near` or `cells`.",
                )
                .default(json!(false)),
                param(
                    "radius_m",
                    T::Number,
                    "How far round `near` (or the start) cells are read first, 16 to 20000 \
                     metres.",
                )
                .unit("m")
                .default(json!(gamecraft_project::DEFAULT_RADIUS_M)),
            ],
            "{path, root, world, worlds, packs: [ids in load order], entities, cell_size_m, \
             cells: null | [[cx, cz]], near: null | {at, from: near | start, radius_m, \
             read_first: [[cx, cz]], unread}, warnings, index, terrain: null | {tiles, from_cache, built, written, \
             cache, problem, ms, heightmap: null | {tiles, content, from, written, error}}, \
             timings_ms: {packs, cells, assets, heightmap, terrain, document, index, total}}; \
             `near` says which cells round the view were read first and how many cell files \
             wait (`unread`: 0 when every cell was read, the project being whole at once), and \
             `index` is {deferred} until then",
            json!({"path": "skirmish-night-mod"}),
        ),
        host_spec(
            "project.save",
            "Save Project",
            "Writes what changed in the document (never the running world) since the project \
             was opened or saved, each change to the file it belongs to in the root pack: one \
             line of a layer file for an edited entity, a prefab file, world.json as a patch \
             over the dependencies, terrain/edits.json for the terrain's edits. A change to \
             something a dependency brought is written to the root pack as an override or a \
             removal, never to the dependency. Nothing changed: nothing is written. The terrain \
             tiles whose recipe changed are written to the tile cache. Needs the project folder \
             inside the write root. With `cell_size_m` the layers are from now on saved in \
             cells of that size (layers/<layer>/<cx>_<cz>.json, each entity in the cell of the \
             entity at the top of its parents), or with 0 in one file per layer; the old files \
             are removed. Refused for a project opened with only some `cells`.",
            vec![param("cell_size_m", T::Number, CELL_SIZE_DOC).unit("m")],
            "{path, written: [paths], removed: [paths], unchanged, terrain_tiles_written}",
            json!({}),
        ),
        host_spec(
            "project.cells",
            "Cells of an Area",
            "The cells that intersect an area, for loading a large world near a place \
             (project.open with `cells`): the area from `min` to `max`, or the square around \
             `center` reaching `radius_m`. Cell (cx, cz) covers cx * size <= x < (cx + 1) * size \
             and the same for z. The cell size is the open project's, or `cell_size_m`.",
            vec![
                param("min", T::Point2, "One corner of the area, [x, z] metres.").unit("m"),
                param("max", T::Point2, "The other corner, [x, z] metres.").unit("m"),
                param(
                    "center",
                    T::Point2,
                    "The middle of the area, [x, z] metres.",
                )
                .unit("m"),
                param(
                    "radius_m",
                    T::Number,
                    "How far the area reaches from `center`.",
                )
                .unit("m"),
                param(
                    "cell_size_m",
                    T::Number,
                    "The cell size, 16 to 16384; the open project's when left out.",
                )
                .unit("m"),
            ],
            "{cell_size_m, count, cells: [[cx, cz]]}",
            json!({"center": [0, 0], "radius_m": 600, "cell_size_m": 512}),
        ),
        host_spec(
            "project.export",
            "Export Project",
            "Writes the open project's world (the document, never the running world) as one \
             .gamecraft file inside the write root, entities with its layers. The file refers to \
             its models by their paths inside a pack's assets/ folder: `pack` is the pack that \
             has them (open the file with --pack DIR, or keep it inside that pack, to draw \
             them), `needs` the files it needs of a pack and `missing` the models no pack has. \
             With `with_assets` those files are also copied, at the same paths, into an assets/ \
             folder beside the file, licence records included, with the fonts of the project's \
             interface and their records (`design/ui.md`, *Fonts*; `fonts` names them beside \
             the file, for the window's page), the sounds of every pack as a pack.json beside \
             the file (`sounds`), the project's languages, layered, as lang/<tag>.json beside \
             the file (`languages`; `design/locale.md`, *A bundle*: a world file opened there speaks \
             them), the HUD profiles and the menus of the packs, layered, as hud/<id>.json and \
             menus/<id>.json beside the file, the profiles and the one a window starts with named \
             in that pack.json (`interface`; `design/hud.md`, *A bundle*: a world file opened there \
             draws them), what else the packs give, layered, in the files a pack has it in \
             (`catalogs`: map sheets, rounds, road markings, effect presets, controls, \
             inventory, state machines, loading screens), the assets that prefabs, icons, \
             menus, triggers and scripts name for later, and the tiles of the world's \
             heightmap into terrain/heightmap/ beside it: opened there, the file draws its \
             models from it (render FILE, run FILE and the window need no pack then), and the \
             window's page in the browser takes its ground from the tiles. `warnings` says what the \
             export cannot know, such as an asset name a script makes up: list such files in \
             the pack's `named_in_play` (`design/projects.md`). Replacing an \
             existing file needs `overwrite`; it also lets the export replace the files of its \
             own earlier export (the folder holds a .gamecraft-export marker), never those of \
             any other folder.",
            vec![
                param(
                    "path",
                    T::String,
                    "A .gamecraft file inside the write root.",
                )
                .required(),
                param("overwrite", T::Boolean, "Replace an existing file.").default(json!(false)),
                param(
                    "with_assets",
                    T::Boolean,
                    "Copy what the world needs beside the file, so it draws and plays without a \
                     pack: the files its models need into assets/, and the tiles of its heightmap \
                     into terrain/heightmap/. Refused while the terrain names a heightmap whose \
                     samples are not loaded (the file would have no ground: project.open says \
                     what is wrong with them).",
                )
                .default(json!(false)),
            ],
            "{path, bytes, entities, pack: {path, id, packs}, needs: [files inside the pack's \
             folder], missing: [assets no pack has], assets: null | {dir, files: [the paths in \
             that folder, as `needs`], written: [paths written now]}, heightmap: null | {dir, \
             files, written}, fonts: null | {body: assets/fonts/<file>, title: assets/fonts/<file> \
             | null}, sounds: null | {manifest: pack.json | null, files, packs}, languages: null | \
             {dir, files: [lang/<tag>.json], written}, interface: null | {manifest: pack.json | \
             null, profiles: [hud/<id>.json], default: id | null, menus: [menus/<id>.json], written}, \
             catalogs: null | {manifest: pack.json, files, written}, measured: null | \
             measured.bin, warnings: [sentences]}",
            json!({"path": "skirmish.gamecraft", "with_assets": true}),
        ),
        host_spec(
            "project.info",
            "Project Info",
            "Describes the open project: its packs in load order, its worlds, the layers of the \
             current world with their entity counts, the prefabs with the pack each came from, \
             the font files of its packs with their licence and which of them the interface is \
             written in (`use`: body, title or null; `design/ui.md`, *Fonts*), and what changed \
             since it was opened or saved (the files project.save would write).",
            vec![],
            "{path, root, world, worlds, default_layer, packs: [{id, name, version, location, \
             depends, worlds, root}], layers: [{name, entities, default}], prefabs: [{id, pack, \
             instances}], fonts: [{path, pack, license, author, source_url, title, bytes, use}], \
             entities, changes: {entities_added, entities_changed, \
             entities_removed, prefabs_changed, world_fields_changed, files, removes}, \
             warnings, index}",
            json!({}),
        ),
        host_spec(
            "pack.add_dependency",
            "Add Dependency",
            "Makes the open project's root pack depend on the pack `id` in the folder `path` \
             (relative to the root pack's folder), writes its pack.json and opens the project \
             again with it layered below. Refused while the document has unsaved changes \
             (project.save first) and when the pack is missing, has another id or makes a \
             cycle; then pack.json stays as it was.",
            vec![
                param("id", T::String, "The pack's id, as its pack.json gives it.").required(),
                param(
                    "path",
                    T::String,
                    "The pack's folder, relative to the root pack's folder (`../skirmish`).",
                )
                .required(),
            ],
            "{id, path, packs: [ids in load order], entities}",
            json!({"id": "skirmish", "path": "../skirmish/project"}),
        ),
    ]
}

/// The folder `given` inside the root of `direction`: `..` is refused, a relative path is
/// inside the root, and the existing folder (or, when `must_exist` is false and it does not
/// exist yet, its parent) is resolved with its links and must lie inside the root.
pub(crate) fn resolve_dir(
    access: &Access,
    given: &str,
    direction: Direction,
    must_exist: bool,
) -> Result<PathBuf, String> {
    let (root, verb, flag) = match direction {
        Direction::Read => (&access.read_root, "read", "--automation-read-root"),
        Direction::Write => (&access.write_root, "write", "--automation-write-root"),
    };
    let Some(root) = root else {
        return Err(format!(
            "this server may not {verb} files: no {verb} root is set; start it with {flag} DIR"
        ));
    };
    if given.trim().is_empty() {
        return Err(format!(
            "`path` is empty; give a folder inside the {verb} root"
        ));
    }
    let path = Path::new(given);
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(format!(
            "`{given}`: `..` is not allowed in a path; give a folder inside the {verb} root"
        ));
    }
    let real_root = fs::canonicalize(root)
        .map_err(|e| format!("the {verb} root `{}` cannot be used: {e}", root.display()))?;
    let joined = if path.is_relative() {
        real_root.join(path)
    } else {
        path.to_path_buf()
    };
    let outside = || {
        format!(
            "`{given}` is outside the {verb} root `{}`; give a folder inside it",
            root.display()
        )
    };
    match fs::canonicalize(&joined) {
        Ok(real) => {
            if !real.starts_with(&real_root) {
                return Err(outside());
            }
            if !real.is_dir() {
                return Err(format!("`{given}` is a file, not a project folder"));
            }
            Ok(real)
        }
        Err(_) if must_exist => Err(format!(
            "`{given}`: the folder does not exist inside the {verb} root"
        )),
        Err(_) => {
            let (Some(name), Some(parent)) = (joined.file_name(), joined.parent()) else {
                return Err(format!("`{given}` names no folder"));
            };
            let real_parent = fs::canonicalize(parent).map_err(|_| {
                format!(
                    "`{given}`: the folder `{}` does not exist; create it first",
                    parent.display()
                )
            })?;
            if !real_parent.starts_with(&real_root) {
                return Err(outside());
            }
            Ok(real_parent.join(name))
        }
    }
}

/// Whether `dir` lies inside the write root.
pub(crate) fn writable(access: &Access, dir: &Path) -> bool {
    access
        .write_root
        .as_ref()
        .and_then(|r| fs::canonicalize(r).ok())
        .is_some_and(|root| dir.starts_with(root))
}

/// Reads the files of the pack in `dir` (resolved, inside `real_root`). Only `pack.json`, `ammo.json`,
/// `markings.json`, `effects.json`, `materials.json`,
/// `prefabs/*.json`, `worlds/*/world.json`, `worlds/*/layers/*.json`,
/// `worlds/*/terrain/edits.json`, `ui/inventory.json`, `lang/*.json`, the HUD profiles the
/// manifest lists and (for the licence gate) the asset records, the `.gltf` documents and
/// the JSON chunks of the `.glb` models are read, and the font files of the interface whole
/// (`assets/fonts/*.ttf`, `docs/design/ui.md`, *Fonts*) (the terrain's tile cache is read
/// when the world is built); a file or folder that is a link leading out of the pack is
/// refused.
/// How much of that is read is `what`'s to say ([`What`]).
fn read_pack(
    dir: &Path,
    budget: &mut u64,
    cap: u64,
    what: What,
    list: Option<&mut Vec<CellFile>>,
) -> Result<(PackSource, Manifest), String> {
    if !dir.join("pack.json").exists() {
        return Err(format!(
            "`{}` is not a pack: it has no pack.json ({{\"gamecraft_pack\": 1, \"id\": ..., \
             \"name\": ...}})",
            dir.display()
        ));
    }
    let mut source = PackSource {
        location: dir.display().to_string(),
        files: BTreeMap::new(),
        assets: BTreeMap::new(),
        binary: BTreeMap::new(),
    };
    read_pack_text(dir, cap, "pack.json", &mut source, budget)?;
    let manifest = Manifest::parse(
        source.files.get("pack.json").map_or("", String::as_str),
        &format!("{}/pack.json", dir.display()),
    )
    .map_err(|e| e.to_string())?;
    if what == What::Cover {
        read_languages(dir, &mut source, budget, cap)?;
        read_loading(dir, &mut source, budget, cap)?;
        for world in &manifest.worlds {
            let path = gamecraft_project::world_path(world);
            if dir.join(&path).is_file() {
                read_pack_text(dir, cap, &path, &mut source, budget)?;
            }
        }
        return Ok((source, manifest));
    }
    for (index, sheet) in manifest.maps.iter().enumerate() {
        if let Some(path) = sheet.vector_path()
            && !source.files.contains_key(path)
        {
            read_pack_text(
                dir,
                cap.min(gamecraft_project::map::MAX_MAP_VECTOR_BYTES as u64),
                path,
                &mut source,
                budget,
            )
            .map_err(|e| format!("maps[{index}].vector: {e}"))?;
        }
    }
    // The HUD profiles the manifest lists (`docs/design/hud.md`): small text files, read with
    // the rest, for a world file's pack too: the file draws its game's HUD. A missing one is
    // left for the project to name when it parses the pack.
    if let Some(spec) = &manifest.hud {
        for (index, path) in spec.profiles.iter().enumerate() {
            if source.files.contains_key(path) || !dir.join(path).is_file() {
                continue;
            }
            read_pack_text(
                dir,
                cap.min(gamecraft_project::hud::MAX_PROFILE_BYTES as u64),
                path,
                &mut source,
                budget,
            )
            .map_err(|e| format!("hud.profiles[{index}]: {e}"))?;
        }
    }
    // The pack's language files (`lang/<bcp47>.json`, docs/design/locale.md) and its other
    // catalogs: read for a world file's pack too, whose world may name anything in them.
    read_languages(dir, &mut source, budget, cap)?;
    read_catalogs(dir, &mut source, budget, cap)?;
    // The menus the pack gives (`docs/design/ui.md`): `menus/<id>.json`, the same way.
    read_menus(dir, &mut source, budget, cap)?;
    read_loading(dir, &mut source, budget, cap)?;
    read_pack_rest(dir, &mut source, budget, cap, what == What::Worlds, list)?;
    Ok((source, manifest))
}

/// The small files a pack has at a fixed place, each when it is there: its rounds, its kinds
/// of road marking, its effect presets, its materials, its controls, the layout of the inventory
/// screen and its state machines (`graphs/<id>.json`). They are checked when the packs are layered.
fn read_catalogs(
    dir: &Path,
    source: &mut PackSource,
    budget: &mut u64,
    cap: u64,
) -> Result<(), String> {
    use gamecraft_engine::controls::{CONTROLS_FILE, MAX_CONTROLS_BYTES};
    use gamecraft_project::graphs::{GRAPHS_DIR, MAX_GRAPH_BYTES, graph_path};
    use gamecraft_project::inventory_ui::{LAYOUT_FILE, MAX_LAYOUT_BYTES};
    let small = |most: usize| cap.min(most as u64);
    for (path, most) in [
        (gamecraft_project::AMMO_FILE, cap),
        (gamecraft_project::MARKINGS_FILE, cap),
        (gamecraft_project::EFFECTS_FILE, cap),
        (gamecraft_project::MATERIALS_FILE, cap),
        (CONTROLS_FILE, small(MAX_CONTROLS_BYTES)),
        (LAYOUT_FILE, small(MAX_LAYOUT_BYTES)),
    ] {
        if dir.join(path).is_file() {
            read_pack_text(dir, most, path, source, budget)?;
        }
    }
    for name in json_files(&dir.join(GRAPHS_DIR))? {
        if let Some(id) = name.strip_suffix(".json") {
            read_pack_text(dir, small(MAX_GRAPH_BYTES), &graph_path(id), source, budget)?;
        }
    }
    Ok(())
}

/// The `menus/<id>.json` files of the pack (or of the folder an export wrote beside a world
/// file) in `dir`: small text files, read with the rest. The layering parses them.
pub(crate) fn read_menus(
    dir: &Path,
    source: &mut PackSource,
    budget: &mut u64,
    cap: u64,
) -> Result<(), String> {
    for name in json_files(&dir.join(gamecraft_project::menu::MENUS_DIR))? {
        let Some(id) = name.strip_suffix(".json") else {
            continue;
        };
        read_pack_text(
            dir,
            // One longer than a menu may be is read and said by the catalog, not refused.
            cap,
            &gamecraft_project::menu::menu_path(id),
            source,
            budget,
        )?;
    }
    Ok(())
}

/// The `loading/<id>.json` files of the pack (or of the folder an export wrote beside a world
/// file) in `dir`: small text files, read with the rest. The catalog parses them, and one that
/// cannot be read falls back to the engine's screen with a sentence
/// (`gamecraft_project::loading::Catalog::add_pack`).
fn read_loading(
    dir: &Path,
    source: &mut PackSource,
    budget: &mut u64,
    cap: u64,
) -> Result<(), String> {
    let folder = dir.join(gamecraft_project::loading::LOADING_DIR);
    if !folder.is_dir() {
        return Ok(());
    }
    for name in json_files(&folder)?
        .into_iter()
        .take(gamecraft_project::loading::MAX_SCREENS.saturating_add(1))
    {
        let Some(id) = name.strip_suffix(".json") else {
            continue;
        };
        read_pack_text(
            dir,
            cap.min(gamecraft_project::loading::MAX_LOADING_BYTES as u64),
            &gamecraft_project::loading::loading_path(id),
            source,
            budget,
        )?;
    }
    Ok(())
}

/// The prefabs and worlds of the pack in `dir` (with `worlds`) and, always, its assets: every
/// file under `assets/` is listed with its size, the licence records and the glTF documents
/// are read for the licence gate. The same for the folder an export wrote its `assets/` to,
/// which has no pack.json ([`open_beside_assets`]).
fn read_pack_rest(
    dir: &Path,
    source: &mut PackSource,
    budget: &mut u64,
    cap: u64,
    worlds: bool,
    list: Option<&mut Vec<CellFile>>,
) -> Result<(), String> {
    if worlds {
        read_worlds(
            dir,
            source,
            budget,
            &|relative, source, budget| read_pack_text(dir, cap, relative, source, budget),
            list,
        )?;
    }
    let mut listed = Vec::new();
    list_assets(dir, "assets", 0, &mut listed)?;
    for (relative, size) in listed {
        if source.assets.len() + source.files.len() >= MAX_PACK_FILES {
            return Err(format!(
                "the pack `{}` has more than {MAX_PACK_FILES} files",
                dir.display()
            ));
        }
        // The licence records, the .gltf documents and the clip lists beside the models are
        // read for the licence gate (`docs/design/mocap.md`); of a .glb only its JSON chunk
        // (the whole file when a renderer or the measure needs it).
        if relative.ends_with(gamecraft_project::RECORD_SUFFIX)
            || relative.ends_with(".gltf")
            || relative.ends_with(gamecraft_project::retarget::LIST_SUFFIX)
        {
            read_pack_text(dir, cap, &relative, source, budget)?;
        } else if is_inside(&relative, gamecraft_project::ASSETS_DIR)
            && gamecraft_project::is_font_path(inside_assets(&relative))
        {
            // A font file of the interface, whole: the project checks it (`fonts::check`). One
            // over the engine's cap is left to the project to refuse, naming the file.
            if size <= gamecraft_project::fonts::MAX_FONT_BYTES {
                let bytes = read_pack_bytes(dir, cap, &relative, source, budget)?;
                source.binary.insert(relative.clone(), bytes);
            }
        } else if relative.ends_with(".glb") {
            let json = glb_json(&dir.join(&relative), cap.min(*budget))?;
            *budget -= json.len() as u64;
            source.files.insert(relative.clone(), json);
        }
        source.assets.insert(relative, size);
    }
    Ok(())
}

/// The `lang/<tag>.json` files of the pack (or of the folder an export wrote beside a world
/// file) in `dir`: small text files, read with the rest; a file with another name there is not
/// read. The layering parses them ([`gamecraft_project::locale::pack_tables`]).
pub(crate) fn read_languages(
    dir: &Path,
    source: &mut PackSource,
    budget: &mut u64,
    cap: u64,
) -> Result<(), String> {
    for (name, is_dir) in entries(&dir.join(gamecraft_project::LANG_DIR))? {
        if is_dir || !name.ends_with(".json") {
            continue;
        }
        let relative = format!("{}/{}", gamecraft_project::LANG_DIR, name);
        read_pack_text(
            dir,
            cap.min(gamecraft_project::MAX_LANG_BYTES as u64),
            &relative,
            source,
            budget,
        )
        .map_err(|e| format!("{relative}: {e}"))?;
    }
    Ok(())
}

/// The folder a dependency is looked up in: `path` relative to the folder of the pack that
/// depends on it, else `packs/<id>` in the project; in both without `.` and `..`
/// ([`lexical`]). The folder of a pack is the file system's own answer to `canonicalize`,
/// so a `..` in `path` is that folder's physical parent, and the path given to the file
/// system has no `..` in it.
fn dependency_dir(pack_dir: &Path, project: &Path, id: &str, path: Option<&str>) -> PathBuf {
    lexical(&match path {
        Some(path) => pack_dir.join(path),
        None => project.join("packs").join(id),
    })
}

/// `path` without its `.` and `..` parts, by its components alone. On Windows `canonicalize`
/// answers with a verbatim path (`\\?\D:\...`), which the file system takes as it is: a `..`
/// behind that prefix is refused, where on Unix the file system resolves it. A folder that
/// exists is the same folder either way, as long as no link is crossed on the way: none is,
/// under a folder that is canonical.
fn lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

/// Reads the pack file `relative` of the pack in `dir` into `source`: a link out of the pack
/// is refused, as is a file over `cap` bytes or past the `budget`.
/// Whether `relative` lies in the pack's folder `dir` (`assets/...`).
fn is_inside(relative: &str, dir: &str) -> bool {
    relative
        .strip_prefix(dir)
        .is_some_and(|rest| rest.starts_with('/'))
}

/// `relative` without its leading `assets/` (the path of an asset inside the folder).
fn inside_assets(relative: &str) -> &str {
    relative
        .strip_prefix(gamecraft_project::ASSETS_DIR)
        .and_then(|rest| rest.strip_prefix('/'))
        .unwrap_or(relative)
}

/// Reads the bytes of the pack file `relative` of the pack in `dir` into `source`: a link
/// out of the pack is refused, as is a file over `cap` bytes or past the `budget`.
fn read_pack_bytes(
    dir: &Path,
    cap: u64,
    relative: &str,
    source: &mut PackSource,
    budget: &mut u64,
) -> Result<Vec<u8>, String> {
    let path = dir.join(relative);
    let shown = path.display().to_string();
    let real = fs::canonicalize(&path).map_err(|e| format!("cannot read `{shown}`: {e}"))?;
    if !real.starts_with(dir) {
        return Err(format!(
            "`{shown}` is a link that leads out of its pack `{}`; a pack's files lie inside \
             its folder",
            dir.display()
        ));
    }
    let meta = fs::metadata(&real).map_err(|e| format!("cannot read `{shown}`: {e}"))?;
    if !meta.is_file() {
        return Err(format!("`{shown}` is not a file"));
    }
    if meta.len() > cap || meta.len() > *budget {
        return Err(format!(
            "`{shown}` is too large: this host reads pack files of at most {} MB, and a \
             project of at most {} MB together ({RAISE_CAP})",
            mb(cap),
            mb(cap.max(MAX_PROJECT_BYTES))
        ));
    }
    *budget -= meta.len();
    if source.files.len() + source.binary.len() >= MAX_PACK_FILES {
        return Err(format!(
            "the pack `{}` has more than {MAX_PACK_FILES} files",
            dir.display()
        ));
    }
    fs::read(&real).map_err(|e| format!("cannot read `{shown}`: {e}"))
}

// Every file the host read on this thread, in order, as `folder/path` (test code: the order
// a project's cells are read in is counted, AGENTS.md rule 18).
#[cfg(test)]
thread_local! {
    static READ_LOG: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// [`read_pack_bytes`] as text: the file must be UTF-8.
fn read_pack_text(
    dir: &Path,
    cap: u64,
    relative: &str,
    source: &mut PackSource,
    budget: &mut u64,
) -> Result<(), String> {
    let shown = dir.join(relative).display().to_string();
    let bytes = read_pack_bytes(dir, cap, relative, source, budget)?;
    let text = String::from_utf8(bytes)
        .map_err(|_| format!("`{shown}` is not UTF-8 text, so it is no pack file"))?;
    source.files.insert(relative.to_string(), text);
    #[cfg(test)]
    READ_LOG.with_borrow_mut(|log| log.push(format!("{}/{}", dir.display(), relative)));
    Ok(())
}

/// A cell file of a pack on disk, as the host listed it before reading any of it: the cells
/// round a view are read first and the rest after ([`Host::project_open`] with `near`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CellFile {
    /// Its path, relative to the pack.
    pub path: String,
    /// The world it is a cell of.
    pub world: String,
    /// Its layer.
    pub layer: String,
    /// Its cell.
    pub cell: Cell,
}

/// The prefabs and worlds of the pack in `dir`: `prefabs/*.json`, `worlds/*/world.json`, each
/// layer file and `worlds/*/terrain/edits.json`. With `list`, the cell files of a layer split
/// into cells are not read: each is listed instead, in the order of its folder.
fn read_worlds(
    dir: &Path,
    source: &mut PackSource,
    budget: &mut u64,
    read: &dyn Fn(&str, &mut PackSource, &mut u64) -> Result<(), String>,
    mut list: Option<&mut Vec<CellFile>>,
) -> Result<(), String> {
    for name in json_files(&dir.join("prefabs"))? {
        read(&format!("prefabs/{name}"), source, budget)?;
    }
    for world in sub_folders(&dir.join("worlds"))? {
        let base = format!("worlds/{world}");
        if dir.join(&base).join("world.json").exists() {
            read(&format!("{base}/world.json"), source, budget)?;
        }
        for name in json_files(&dir.join(&base).join("layers"))? {
            read(&format!("{base}/layers/{name}"), source, budget)?;
        }
        // A layer split into cells: layers/<layer>/<cx>_<cz>.json.
        for layer in sub_folders(&dir.join(&base).join("layers"))? {
            for name in json_files(&dir.join(&base).join("layers").join(&layer))? {
                let path = format!("{base}/layers/{layer}/{name}");
                // A cell file is listed for an open that reads the cells round a view first.
                // A file of the folder that is not named as a cell is read, and the project
                // refuses it, naming it.
                let cell = name.strip_suffix(".json").and_then(Cell::parse);
                match (&mut list, cell) {
                    (Some(list), Some(cell)) => list.push(CellFile {
                        path,
                        world: world.clone(),
                        layer: layer.clone(),
                        cell,
                    }),
                    _ => read(&path, source, budget)?,
                }
            }
        }
        if dir.join(&base).join("terrain").join("edits.json").exists() {
            read(&format!("{base}/terrain/edits.json"), source, budget)?;
        }
    }
    Ok(())
}

/// The JSON chunk of the GLB file `path`, at most `cap` bytes, for the licence gate: only the
/// chunk is read, not the whole model.
fn glb_json(path: &Path, cap: u64) -> Result<String, String> {
    use std::io::Read;
    let shown = path.display().to_string();
    let mut file = fs::File::open(path).map_err(|e| format!("cannot read `{shown}`: {e}"))?;
    let len = fs::metadata(path)
        .map_err(|e| format!("cannot read `{shown}`: {e}"))?
        .len();
    let mut head = [0u8; 20];
    file.read_exact(&mut head)
        .map_err(|e| format!("`{shown}` is cut short: {e}"))?;
    let json_len = gamecraft_project::model::glb_json_len(&head, len)
        .map_err(|e| format!("`{shown}` is not a GLB model: {e}"))?;
    if json_len as u64 > cap {
        return Err(format!(
            "`{shown}` has a JSON chunk of {} MB; this host reads pack files of at most {} MB",
            mb(json_len as u64),
            mb(cap)
        ));
    }
    let mut json = vec![0u8; json_len];
    file.read_exact(&mut json)
        .map_err(|e| format!("`{shown}` is cut short: {e}"))?;
    String::from_utf8(json)
        .map_err(|_| format!("`{shown}` has a JSON chunk that is not UTF-8 text"))
}

/// Deepest folder below `assets/` that is listed.
const MAX_ASSET_DEPTH: usize = 16;

/// Every file under the pack-relative folder `relative` of the pack in `dir` with its size,
/// sorted; a file or folder that is a link out of the pack is refused.
fn list_assets(
    dir: &Path,
    relative: &str,
    depth: usize,
    out: &mut Vec<(String, u64)>,
) -> Result<(), String> {
    let folder = dir.join(relative);
    if depth > MAX_ASSET_DEPTH {
        return Err(format!(
            "`{}` lies more than {MAX_ASSET_DEPTH} folders deep in assets/",
            folder.display()
        ));
    }
    for (name, _) in entries(&folder)? {
        if name.starts_with('.') {
            continue;
        }
        let path = folder.join(&name);
        let shown = path.display().to_string();
        let real = fs::canonicalize(&path).map_err(|e| format!("cannot read `{shown}`: {e}"))?;
        if !real.starts_with(dir) {
            return Err(format!(
                "`{shown}` is a link that leads out of its pack `{}`; a pack's files lie inside \
                 its folder",
                dir.display()
            ));
        }
        let child = format!("{relative}/{name}");
        let meta = fs::metadata(&real).map_err(|e| format!("cannot read `{shown}`: {e}"))?;
        if meta.is_dir() {
            list_assets(dir, &child, depth + 1, out)?;
        } else if meta.is_file() {
            out.push((child, meta.len()));
            if out.len() > MAX_PACK_FILES {
                return Err(format!(
                    "the pack `{}` has more than {MAX_PACK_FILES} files",
                    dir.display()
                ));
            }
        }
    }
    Ok(())
}

/// The names of the entries of `dir` (none when it does not exist), sorted.
fn entries(dir: &Path) -> Result<Vec<(String, bool)>, String> {
    let Ok(list) = fs::read_dir(dir) else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for entry in list {
        let entry = entry.map_err(|e| format!("cannot list `{}`: {e}", dir.display()))?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            return Err(format!(
                "`{}` holds a file name that is not UTF-8; pack files have plain names",
                dir.display()
            ));
        };
        let is_dir = entry.path().is_dir();
        out.push((name.to_string(), is_dir));
    }
    out.sort();
    Ok(out)
}

pub(crate) fn json_files(dir: &Path) -> Result<Vec<String>, String> {
    Ok(entries(dir)?
        .into_iter()
        .filter(|(n, d)| !d && n.ends_with(".json") && !n.starts_with('.'))
        .map(|(n, _)| n)
        .collect())
}

fn sub_folders(dir: &Path) -> Result<Vec<String>, String> {
    Ok(entries(dir)?
        .into_iter()
        .filter(|(n, d)| *d && !n.starts_with('.'))
        .map(|(n, _)| n)
        .collect())
}

/// Most folders [`find_pack_above`] climbs: deeper than any path it is given.
const MAX_PACK_CLIMB: usize = 255;

/// The nearest pack above the folder `from`: the first ancestor (itself included) that holds
/// a `pack.json`, resolved with its links; the climb stops at `up_to` (inclusive) and at the
/// root of the file system. As most engines find the project a scene belongs to.
pub fn find_pack_above(from: &Path, up_to: Option<&Path>) -> Option<PathBuf> {
    let mut at = Some(from);
    let mut climbs = 0usize;
    while let Some(dir) = at {
        if dir.join("pack.json").is_file()
            && let Ok(real) = fs::canonicalize(dir)
            && real.is_dir()
        {
            return Some(real);
        }
        if up_to.is_some_and(|top| dir == top) || climbs >= MAX_PACK_CLIMB {
            return None;
        }
        climbs += 1;
        at = dir.parent();
    }
    None
}

/// The deepest folder that holds both `a` and `b`: their common ancestor (either when one
/// holds the other, `/` when they share nothing).
pub fn common_ancestor(a: &Path, b: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for (x, y) in a.components().zip(b.components()) {
        if x != y {
            break;
        }
        out.push(x.as_os_str());
    }
    if out.as_os_str().is_empty() {
        PathBuf::from("/")
    } else {
        out
    }
}

/// What opening a pack's assets gives: the host's catalog, the root pack's id, the ids of the
/// packs in load order, the controls layer their `controls.json` files make together
/// ([`crate::controls::of_packs`]) with a warning per file that is not used, the root
/// sounds, layered ([`gamecraft_project::SoundCatalog`]), and the packs' languages.
pub(crate) struct PackAssets {
    /// The models measured, by asset path.
    pub catalog: crate::assets::Catalog,
    /// The root pack's id.
    pub root: String,
    /// The ids of the packs in load order.
    pub ids: Vec<String>,
    /// The `controls.json` files of the packs, merged.
    pub controls: gamecraft_engine::controls::Layer,
    /// The packs whose `controls.json` is not used, and why.
    pub warnings: Vec<String>,
    /// The other catalogs of the packs, layered: the rounds, the kinds of road marking, the
    /// state machines, the inventory screen's layout, the map sheets and the fonts
    /// ([`Host::set_catalogs`]), as a project open hands them over.
    pub catalogs: gamecraft_project::PackCatalogs,
    /// The `sounds` of the packs, layered by id, and the pack each of their files is read
    /// from ([`gamecraft_project::pack_layer`]): the ambience is the session's
    /// (`audio.ambience.state`) and the whole a window's bank (`Host::sound_files`).
    pub sounds: gamecraft_project::SoundCatalog,
    /// The effect presets of the packs' `effects.json` files, layered by id
    /// ([`gamecraft_project::effects::of_packs`]): what the world's effects name beside the
    /// engine's.
    pub presets: Vec<gamecraft_world::EffectPreset>,
    /// The language files of the packs, in load order (a language tag to its texts; an empty
    /// layer for a pack without them): what the session layers over the engine's own
    /// ([`gamecraft_engine::Session::set_locale_tables`]), as a project open does.
    pub locale: Vec<BTreeMap<String, gamecraft_project::locale::Table>>,
    /// The HUD profiles of the packs, layered by id, and the one a window starts with
    /// ([`gamecraft_engine::Session::set_hud_catalog`]), as a project open hands them over.
    pub hud: gamecraft_project::hud::HudCatalog,
    /// The menus of the packs under the engine's own
    /// ([`gamecraft_engine::Session::set_menus`]).
    pub menus: gamecraft_project::menu::Catalog,
    /// The loading screens of the packs under the engine's own
    /// ([`gamecraft_engine::Session::set_loading_screens`]).
    pub loading: gamecraft_project::loading::Catalog,
    /// The packs' folders, by id, in load order: whose menu files are read again
    /// ([`Host::poll_menu_files`]).
    pub folders: Vec<(String, PathBuf)>,
}

/// Each pack's id with its folder, in the order of `packs`.
fn folders_of(packs: &BTreeMap<String, PackSource>) -> Vec<(String, PathBuf)> {
    packs
        .iter()
        .map(|(id, source)| (id.clone(), PathBuf::from(&source.location)))
        .collect()
}

/// The assets of the pack in `dir` (resolved, inside the read root) and of every pack it
/// depends on: the host's catalog, the models measured, as for an open project. Only the
/// packs' manifests, assets and controls are read ([`PackAssets`]).
pub(crate) fn open_pack_assets(access: &Access, dir: &Path) -> Result<PackAssets, String> {
    let Read { root, packs, .. } = read_packs(access, dir, What::Assets, false)?;
    let layered = gamecraft_project::pack_layer(&root, &packs).map_err(|e| e.to_string())?;
    let ids = packs.keys().cloned().collect();
    let (controls, warnings) = crate::controls::of_packs(&packs);
    Ok(PackAssets {
        catalog: crate::assets::catalog_of(&layered.assets),
        root,
        ids,
        controls,
        warnings,
        catalogs: layered.catalogs,
        sounds: layered.sounds,
        presets: layered.presets,
        locale: layered.locale,
        hud: layered.hud,
        menus: layered.menus,
        loading: layered.loading,
        folders: folders_of(&packs),
    })
}

/// The folder a world file in `folder` finds beside it: itself, when `assets/` in it was
/// written by an export ([`EXPORT_MARKER`]). It then stands for a pack whose assets are that
/// folder's, read as any pack's.
pub(crate) fn beside_assets(folder: &Path) -> Option<PathBuf> {
    let marked = folder
        .join(gamecraft_project::ASSETS_DIR)
        .join(EXPORT_MARKER)
        .is_file();
    marked.then(|| folder.to_path_buf())
}

/// The `assets/` folder an export wrote beside a world file in `folder`, as the pack it stands
/// for ([`EXPORT_PACK_ID`]: no worlds, no dependencies, every file through the licence gate),
/// and the languages the export wrote beside the file (`lang/<tag>.json`: the project's,
/// layered): the catalog, the pack's id and its id in load order, as [`open_pack_assets`]
/// gives them.
pub(crate) fn open_beside_assets(access: &Access, folder: &Path) -> Result<PackAssets, String> {
    let cap = access.max_world_bytes();
    let mut budget = cap.max(MAX_PROJECT_BYTES);
    let mut source = PackSource {
        location: folder.display().to_string(),
        files: BTreeMap::new(),
        assets: BTreeMap::new(),
        binary: BTreeMap::new(),
    };
    // The manifest the layering reads: the folder has no pack.json of its own.
    let manifest = Manifest::new(EXPORT_PACK_ID, "The assets beside a world file", Vec::new());
    let text = serde_json::to_string(&manifest).map_err(|e| e.to_string())?;
    source.files.insert("pack.json".into(), text);
    read_pack_rest(folder, &mut source, &mut budget, cap, false, None)?;
    read_languages(folder, &mut source, &mut budget, cap)?;
    read_catalogs(folder, &mut source, &mut budget, cap)?;
    read_menus(folder, &mut source, &mut budget, cap)?;
    read_loading(folder, &mut source, &mut budget, cap)?;
    let packs = BTreeMap::from([(EXPORT_PACK_ID.to_string(), source)]);
    let layered =
        gamecraft_project::pack_layer(EXPORT_PACK_ID, &packs).map_err(|e| e.to_string())?;
    let (controls, warnings) = crate::controls::of_packs(&packs);
    Ok(PackAssets {
        catalog: crate::assets::catalog_of(&layered.assets),
        root: EXPORT_PACK_ID.to_string(),
        ids: vec![EXPORT_PACK_ID.to_string()],
        controls,
        warnings,
        catalogs: layered.catalogs,
        sounds: layered.sounds,
        presets: layered.presets,
        locale: layered.locale,
        hud: layered.hud,
        menus: layered.menus,
        loading: layered.loading,
        folders: folders_of(&packs),
    })
}

/// How much of a pack is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum What {
    /// What a window shows while the rest is read ([`crate::cover`]): the manifest, the
    /// languages, the loading screens and each world's `world.json`.
    Cover,
    /// Everything but the prefabs and worlds: a world file inside the pack needs its assets,
    /// its sounds and its languages only.
    Assets,
    /// Everything.
    Worlds,
}

/// Reads `what` of the root pack in `dir` and of every pack it depends on, directly or not.
pub(crate) fn read_packs(
    access: &Access,
    dir: &Path,
    what: What,
    list_cells: bool,
) -> Result<Read, String> {
    let real_root = access
        .read_root
        .as_ref()
        .and_then(|r| fs::canonicalize(r).ok())
        .ok_or("this server may not read files: no read root is set")?;
    let cap = access.max_world_bytes();
    let mut budget = cap.max(MAX_PROJECT_BYTES);
    let mut listed = Vec::new();
    let (root_source, root_manifest) = read_pack(
        dir,
        &mut budget,
        cap,
        what,
        list_cells.then_some(&mut listed),
    )?;
    let root_id = root_manifest.id.clone();
    let mut packs = BTreeMap::from([(root_id.clone(), root_source)]);
    let mut cells = BTreeMap::from([(root_id.clone(), listed)]);
    let mut queue = VecDeque::from([root_manifest]);
    while let Some(manifest) = queue.pop_front() {
        let id = manifest.id;
        let Some(source) = packs.get(&id) else {
            continue;
        };
        let pack_dir = PathBuf::from(&source.location);
        for dep in manifest.depends {
            if packs.contains_key(&dep.id) {
                continue;
            }
            if packs.len() >= MAX_PACKS {
                return Err(format!("a project loads at most {MAX_PACKS} packs"));
            }
            let wanted = dependency_dir(&pack_dir, dir, &dep.id, dep.path.as_deref());
            // A pack that is not there is reported by the layering, with the chain that needs it.
            let Ok(real) = fs::canonicalize(&wanted) else {
                continue;
            };
            if !real.starts_with(&real_root) {
                return Err(format!(
                    "the pack `{}` that `{}` depends on is at `{}`, outside the read root `{}`",
                    dep.id,
                    id,
                    real.display(),
                    real_root.display()
                ));
            }
            if !real.join("pack.json").is_file() {
                continue;
            }
            let mut listed = Vec::new();
            let (source, manifest) = read_pack(
                &real,
                &mut budget,
                cap,
                what,
                list_cells.then_some(&mut listed),
            )?;
            if manifest.id == dep.id {
                queue.push_back(manifest);
            }
            packs.insert(dep.id.clone(), source);
            cells.insert(dep.id, listed);
        }
    }
    Ok(Read {
        root: root_id,
        packs,
        budget,
        cells,
    })
}

/// The cell files of `listed` (each pack's, by id) in the order a host reads them for a view
/// at `at` on the ground: those of `world` within `round` come first, in the round's order
/// ([`gamecraft_project::cells_round`]); then the other cells of that world, nearest first and
/// as near as each other by x then z; then the cells of other worlds, as listed. Files of one
/// cell in two packs come in load order, then by path. Without a round every file is listed.
fn cell_order(
    round: Option<&[Cell]>,
    at: [f64; 2],
    cell_m: f64,
    world: &str,
    load_order: &[String],
    listed: &BTreeMap<String, Vec<CellFile>>,
) -> Vec<(String, CellFile)> {
    // The square of the distance from the view to the nearest point of a cell on the ground.
    let near_sq = |cell: &Cell| {
        let (lo_x, hi_x) = (f64::from(cell.x) * cell_m, f64::from(cell.x + 1) * cell_m);
        let (lo_z, hi_z) = (f64::from(cell.z) * cell_m, f64::from(cell.z + 1) * cell_m);
        let dx = (lo_x - at[0]).max(at[0] - hi_x).max(0.0);
        let dz = (lo_z - at[1]).max(at[1] - hi_z).max(0.0);
        (dx * dx + dz * dz).to_bits()
    };
    let mut out: Vec<(ReadKey, (String, CellFile))> = Vec::new();
    for (id, files) in listed {
        let place = load_order
            .iter()
            .position(|p| p == id)
            .unwrap_or(usize::MAX);
        for file in files {
            let rank = round.and_then(|r| r.iter().position(|c| *c == file.cell));
            let key = match (file.world == world, rank) {
                (true, Some(rank)) => (0, rank as u64, 0, 0, place, file.path.clone()),
                (true, None) => (
                    1,
                    near_sq(&file.cell),
                    file.cell.x,
                    file.cell.z,
                    place,
                    file.path.clone(),
                ),
                (false, _) => (2, 0, 0, 0, place, file.path.clone()),
            };
            out.push((key, (id.clone(), file.clone())));
        }
    }
    out.sort_by(|a, b| std::cmp::Ord::cmp(&a.0, &b.0));
    out.into_iter().map(|(_, file)| file).collect()
}

/// How soon a cell file is read: the cells of the round by their place in it, then the other
/// cells of the world by the square of their distance (as bits: a non-negative `f64` sorts as
/// its bits), by x and by z; other worlds last; then the pack's place in load order and the path.
type ReadKey = (u8, u64, i32, i32, usize, String);

/// What waits for the rest of an open in two steps: the world, the cell files not read yet,
/// what may still be read of the project in bytes, and the most one file may be.
type Unread = (String, Vec<(String, CellFile)>, u64, u64);

/// Reads the cell files `files` (the pack's id and the file) into the packs, in order.
fn read_cells(
    packs: &mut BTreeMap<String, PackSource>,
    files: &[(String, CellFile)],
    cap: u64,
    budget: &mut u64,
) -> Result<(), String> {
    for (id, file) in files {
        let source = packs
            .get_mut(id)
            .ok_or_else(|| format!("the pack `{id}` is missing"))?;
        let pack_dir = PathBuf::from(&source.location);
        read_pack_text(&pack_dir, cap, &file.path, source, budget)?;
    }
    Ok(())
}

/// [`read_cells`] for one file, and checks that it is a layer file
/// ([`gamecraft_project::check_layer_file`]): the rest of an open is checked as it is read,
/// since a command runs on the whole right after. A file that is not a layer file is not read
/// (its bytes are given back to the budget), so the error is the read's and a later command
/// reads it again.
fn read_cell_file(
    packs: &mut BTreeMap<String, PackSource>,
    id: &str,
    file: &CellFile,
    cap: u64,
    budget: &mut u64,
) -> Result<(), String> {
    let source = packs
        .get_mut(id)
        .ok_or_else(|| format!("the pack `{id}` is missing"))?;
    let pack_dir = PathBuf::from(&source.location);
    read_pack_text(&pack_dir, cap, &file.path, source, budget)?;
    let failed = source
        .files
        .get(&file.path)
        .map(|text| {
            let shown = format!("{}/{}", source.location, file.path);
            let failed = gamecraft_project::check_layer_file(text, &shown).err();
            failed.map(|e| (e, text.len() as u64))
        })
        .ok_or_else(|| format!("`{}/{}` was not read", source.location, file.path))?;
    if let Some((e, bytes)) = failed {
        *budget += bytes;
        source.files.remove(&file.path);
        return Err(e.to_string());
    }
    Ok(())
}

/// What [`read_packs`] read.
pub(crate) struct Read {
    /// The root pack's id.
    pub(crate) root: String,
    /// The packs by id.
    pub(crate) packs: BTreeMap<String, PackSource>,
    /// What may still be read of the project, in bytes.
    budget: u64,
    /// With `list_cells`, the cell files of every pack (by id) that were listed and not read;
    /// empty otherwise.
    cells: BTreeMap<String, Vec<CellFile>>,
}

/// What an index of the project is made from, as one number: the root pack, the world and the
/// cells it was loaded with, and of every pack (in id order) every file the host read (its path
/// and its content), each mixed into the number so far with FNV-1a. Two loads of the same files
/// give the same number whatever the files' times and sizes say; any other content, world or
/// cells gives another.
fn index_content(packs: &BTreeMap<String, PackSource>, project: &Project) -> u64 {
    let mut mix = Mix::default();
    mix.text(project.root());
    mix.text(project.world());
    // 0 for every cell, else how many: the cells themselves follow.
    mix.u64(project.partial().map_or(0, |cells| cells.len() as u64 + 1));
    if let Some(cells) = project.partial() {
        for cell in cells {
            mix.u64(cell.x as u64);
            mix.u64(cell.z as u64);
        }
    }
    for (id, source) in packs {
        mix.text(id);
        for (path, text) in &source.files {
            mix.text(path);
            mix.u64(content_hash(text.as_bytes()));
        }
    }
    mix.0
}

/// A number that grows by parts: each part is hashed with FNV-1a into the number so far, with
/// the number and the part's byte length in front, so that `"ab", "c"` and `"a", "bc"`
/// differ. The parts are short (ids, paths, a file's content hash): a file's bytes are hashed
/// on their own first.
#[derive(Default)]
struct Mix(u64);

impl Mix {
    fn part(&mut self, part: &[u8]) {
        let mut bytes = Vec::with_capacity(16 + part.len());
        bytes.extend_from_slice(&self.0.to_le_bytes());
        bytes.extend_from_slice(&(part.len() as u64).to_le_bytes());
        bytes.extend_from_slice(part);
        self.0 = content_hash(&bytes);
    }

    fn text(&mut self, text: &str) {
        self.part(text.as_bytes());
    }

    fn u64(&mut self, n: u64) {
        self.part(&n.to_le_bytes());
    }
}

/// Writes a save plan into `dir`, creating folders as needed. Paths come from the project
/// crate; each is checked to stay inside `dir` all the same.
fn write_plan(dir: &Path, saving: &Saving) -> Result<(Vec<String>, Vec<String>), String> {
    let inside = |relative: &str| -> Result<PathBuf, String> {
        let p = Path::new(relative);
        if relative.is_empty()
            || p.is_absolute()
            || p.components().any(|c| !matches!(c, Component::Normal(_)))
        {
            return Err(format!(
                "`{relative}` is not a path inside the project (a bug)"
            ));
        }
        Ok(dir.join(p))
    };
    let mut written = Vec::new();
    for (relative, text) in &saving.plan.writes {
        let target = inside(relative)?;
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("cannot create the folder `{}`: {e}", parent.display()))?;
            let real = fs::canonicalize(parent)
                .map_err(|e| format!("cannot use the folder `{}`: {e}", parent.display()))?;
            if !real.starts_with(dir) {
                return Err(format!(
                    "`{}` is a link that leads out of the project; it is not written",
                    parent.display()
                ));
            }
        }
        if fs::symlink_metadata(&target).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(format!(
                "`{}` is a link; a project's files are written in place, not through links",
                target.display()
            ));
        }
        write_whole(&target, text.as_bytes())?;
        written.push(relative.clone());
    }
    let mut removed = Vec::new();
    for relative in &saving.plan.removes {
        let target = inside(relative)?;
        if target.exists() {
            fs::remove_file(&target)
                .map_err(|e| format!("cannot remove `{}`: {e}", target.display()))?;
        }
        removed.push(relative.clone());
    }
    Ok((written, removed))
}

/// A file to copy beside an exported world file, by the path it has there
/// ([`check_copies`], [`copy_beside`]).
enum Beside<'a> {
    /// A file of a pack, at the same path inside the folder `from` of that pack.
    Pack(&'a Path),
    /// Bytes the document holds: a tile of the heightmap it names ([`heightmap_tiles`]).
    Held(Vec<u8>),
}

impl Beside<'_> {
    /// Its size in bytes.
    fn len(&self, relative: &str) -> Result<u64, String> {
        match self {
            Beside::Pack(from) => fs::metadata(from.join(relative))
                .map(|m| m.len())
                .map_err(|e| {
                    format!(
                        "cannot read `{relative}` in the pack `{}`: {e}",
                        from.display()
                    )
                }),
            Beside::Held(bytes) => Ok(bytes.len() as u64),
        }
    }

    /// Whether the bytes `existing` are this file's.
    fn matches(&self, relative: &str, existing: &[u8]) -> bool {
        match self {
            Beside::Pack(from) => fs::read(from.join(relative)).is_ok_and(|b| b == existing),
            Beside::Held(bytes) => bytes == existing,
        }
    }

    /// Its bytes, a pack's file read as every pack's file is.
    fn read(&self, relative: &str) -> Result<Vec<u8>, String> {
        match self {
            Beside::Pack(from) => crate::assets::read_pack_file(from, relative),
            Beside::Held(bytes) => Ok(bytes.clone()),
        }
    }
}

/// Files as an export carries them beside the world file: the path they have there, and
/// their bytes.
type Carried = Vec<(String, Vec<u8>)>;

/// The tiles of the heightmap the terrain of the world `world` names, as files to copy
/// beside an exported world file ([`Beside::Held`]: their paths there,
/// [`gamecraft_project::tile_path`], and their bytes, by their places); `None` for a terrain
/// of another kind or none. An error for a heightmap whose samples the document does not
/// hold (a file never keeps them): the exported file would have no ground. The samples must
/// be the ones the document names (a terrain checks): tiles of another heightmap beside the
/// file would leave it without ground.
fn heightmap_tiles(world: &gamecraft_world::World) -> Option<Result<Carried, String>> {
    let terrain = world.terrain.as_ref()?;
    let gamecraft_world::TerrainSource::Heightmap { cols, rows, .. } = &terrain.source else {
        return None;
    };
    let Some(map) = terrain.heightmap().filter(|m| !m.is_empty()) else {
        return Some(Err(format!(
            "the terrain names a heightmap of {cols} x {rows} samples whose samples the \
             document does not hold, so the file has no ground; project.open says what is wrong \
             with the project's tiles (terrain.heightmap.error), terrain.import makes them \
             again"
        )));
    };
    let mut named = terrain.clone();
    Some(
        named
            .set_heightmap(map.clone())
            .map_err(|e| format!("the heightmap's samples are not exported: {e}"))
            .map(|()| {
                gamecraft_project::encode_tiles(map)
                    .into_iter()
                    .map(|((tx, tz), bytes)| (gamecraft_project::tile_path(tx, tz), bytes))
                    .collect()
            }),
    )
}

/// Checks the copy of each file of `sources` into the folder beside the world file `target`
/// (a model's file into its `assets/` folder, a heightmap tile into `terrain/heightmap/`),
/// before anything is written. A file that exists with the same bytes is left alone. One that
/// exists with other bytes is replaced only with `overwrite`, and only in an export's own
/// folder (it holds [`EXPORT_MARKER`]): a pack's or a hand-made folder is never written over.
/// Returns the folder beside the file and whether its `assets/` is an export's own.
fn check_copies(
    target: &Path,
    overwrite: bool,
    sources: &BTreeMap<String, Beside>,
) -> Result<(PathBuf, bool), String> {
    let folder = target
        .parent()
        .ok_or_else(|| {
            format!(
                "`{}` has no folder beside it for the assets",
                target.display()
            )
        })?
        .to_path_buf();
    let shown = |p: &Path| {
        p.strip_prefix(&folder)
            .map(|r| r.display().to_string())
            .unwrap_or_else(|_| p.display().to_string())
    };
    let ours = folder
        .join(gamecraft_project::ASSETS_DIR)
        .join(EXPORT_MARKER)
        .is_file();
    for (relative, source) in sources {
        let to = folder.join(relative);
        if fs::symlink_metadata(&to).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(format!(
                "`{}` beside the exported file is a link; the files are written in place, not \
                 through links",
                shown(&to)
            ));
        }
        let len = source.len(relative)?;
        let existing = match fs::metadata(&to) {
            Err(_) => None,
            Ok(m) if m.is_file() => Some(m),
            Ok(_) => {
                return Err(format!(
                    "`{}` beside the exported file is a folder, not a file; remove it, or \
                     export into another folder",
                    shown(&to)
                ));
            }
        };
        let same = existing.as_ref().is_some_and(|m| {
            m.len() == len && fs::read(&to).is_ok_and(|old| source.matches(relative, &old))
        });
        if same || existing.is_none() {
            continue;
        }
        if !ours {
            return Err(format!(
                "`{}` beside the exported file exists with other bytes, and that folder is not \
                 an export's own (it has no `{}/{EXPORT_MARKER}`): export into another folder, \
                 or remove the file",
                shown(&to),
                gamecraft_project::ASSETS_DIR
            ));
        }
        if !overwrite {
            return Err(format!(
                "`{}` beside the exported file exists with other bytes; give overwrite: true \
                 to replace it",
                shown(&to)
            ));
        }
    }
    Ok((folder, ours))
}

/// What [`EXPORT_MARKER`] says.
const EXPORT_MARKER_TEXT: &str = "The assets beside a world file, written by project.export with \
    with_assets.\nKeep this folder beside the .gamecraft file: opened, the file draws its models \
    from it.\n";

/// Copies the files of `sources` into the folder beside the world file in `folder` (made
/// when missing: its `assets/`, with the marker, and `terrain/heightmap/` for the tiles): a
/// file that is there with the same bytes is left alone, each other is read from its pack or
/// taken from the document and written whole; the marker is written into a new folder and
/// into an export's own (`ours`). Returns the paths written, in order.
fn copy_beside(
    folder: &Path,
    ours: bool,
    sources: &BTreeMap<String, Beside>,
) -> Result<Vec<String>, String> {
    let dir = folder.join(gamecraft_project::ASSETS_DIR);
    let new = !dir.exists();
    let mut written = Vec::new();
    if new {
        // Also for a world without models: the marker alone says the folder is the export's.
        fs::create_dir_all(&dir)
            .map_err(|e| format!("cannot create the folder `{}`: {e}", dir.display()))?;
    }
    for (relative, source) in sources {
        let to = folder.join(relative);
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("cannot create the folder `{}`: {e}", parent.display()))?;
            let real = fs::canonicalize(parent)
                .map_err(|e| format!("cannot use the folder `{}`: {e}", parent.display()))?;
            if !real.starts_with(folder) {
                return Err(format!(
                    "`{}` is a link that leads out of the folder beside the world file; it is \
                     not written",
                    parent.display()
                ));
            }
        }
        let bytes = source.read(relative)?;
        if fs::read(&to).is_ok_and(|existing| existing == bytes) {
            continue;
        }
        write_whole(&to, &bytes)?;
        written.push(relative.clone());
    }
    if new || ours {
        write_whole(&dir.join(EXPORT_MARKER), EXPORT_MARKER_TEXT.as_bytes())?;
    }
    Ok(written)
}

/// Milliseconds since `clock` started, as JSON; the clock starts again, so consecutive laps
/// time consecutive phases.
fn lap(clock: &mut crate::commands::Stopwatch) -> Value {
    let ms = clock.ms();
    *clock = crate::commands::Stopwatch::start();
    ms
}

/// The phases of an open, `total` included; a phase the open did not have (no heightmap, no
/// terrain, no indexer) is null.
fn timings_after(timings: &serde_json::Map<String, Value>, total: Value) -> Value {
    let mut out = serde_json::Map::new();
    for phase in [
        "packs",
        "cells",
        "assets",
        "heightmap",
        "terrain",
        "document",
        "index",
    ] {
        out.insert(
            phase.into(),
            timings.get(phase).cloned().unwrap_or(Value::Null),
        );
    }
    out.insert("total".into(), total);
    Value::Object(out)
}

/// A sentence for every material that `world`'s models and breakables name and that neither it
/// nor a pack gives ([`gamecraft_world::World::unknown_materials`]).
pub(crate) fn unknown_materials(world: &gamecraft_world::World) -> Vec<Value> {
    let unknown = world.unknown_materials(world.entities());
    unknown.iter().map(|u| json!(u.to_string())).collect()
}

impl Host {
    /// Opens an index for the project in `dir` (on disk when the folder is writable, where
    /// it keeps its rows from an earlier open); `null` without an indexer. What it holds is
    /// brought up to date by [`Host::refresh_index`].
    fn index_project(&mut self, dir: &Path) -> (Option<Box<dyn ProjectIndex>>, Value) {
        let on_disk = writable(&self.access, dir).then_some(dir);
        let Some(indexer) = self.indexer.as_mut() else {
            return (None, Value::Null);
        };
        match indexer.open(on_disk) {
            Ok(index) => (Some(index), Value::Null),
            Err(e) => (None, json!({"error": e})),
        }
    }

    /// Brings the index of the open project up to date when the world changed since it was
    /// made. `content` is what the project's files load as ([`index_content`]) at an open;
    /// `None` later. Rows no command of this session made may be the files' already (another
    /// open of the same files): then they are reused. Otherwise the rows are brought up to
    /// date with the world shown; they are made for the files only while that world is still
    /// the one they loaded as. `clock` started when the index phase of the command did (the
    /// files' number is part of it).
    fn refresh_index(
        &mut self,
        content: Option<u64>,
        clock: crate::commands::Stopwatch,
    ) -> Result<Value, String> {
        let revision = self.session.view_revision();
        let world = self.session.current_world();
        let Some(open) = self.project.as_mut() else {
            return Ok(Value::Null);
        };
        let Some(index) = open.index.as_mut() else {
            return Ok(Value::Null);
        };
        if open.indexed == Some(revision) {
            return Ok(json!({"location": index.location(), "rebuilt": false}));
        }
        let mut report = json!({"location": index.location(), "rebuilt": false, "reused": false});
        let asked = open.indexed.is_none() && open.indexed_content.is_none();
        let current = match (asked, content) {
            (true, Some(content)) => index.is_current(content).unwrap_or(false),
            _ => false,
        };
        let reused = if current {
            open.indexed = Some(revision);
            open.indexed_content = content;
            true
        } else {
            // The rows are the session's world from here (one that could not be read is
            // repaired now). They are what the files load as only while the world shown is
            // still the one they loaded as, and only the files of an open are known.
            let files = content.filter(|_| open.loaded_view == Some(revision));
            let mut done = index.rebuild(world, &open.project, files)?;
            open.indexed = Some(revision);
            open.indexed_content = files;
            if let Some(map) = done.as_object_mut() {
                map.insert("location".into(), json!(index.location()));
                map.insert("rebuilt".into(), json!(true));
                report = done;
            }
            false
        };
        if let Some(map) = report.as_object_mut() {
            map.insert("reused".into(), json!(reused));
            if let Some(warning) = index.take_warning() {
                map.insert("warning".into(), json!(warning));
            }
            map.insert("ms".into(), clock.ms());
        }
        Ok(report)
    }

    /// `menus` with the buttons that send a command neither the engine nor the host has among
    /// its problems. Never a refusal: such a button says so when it is pressed.
    pub(crate) fn with_commands_checked(
        &self,
        mut menus: gamecraft_project::menu::Catalog,
    ) -> gamecraft_project::menu::Catalog {
        let host = crate::commands::host_specs();
        let engine = self.session.specs();
        let changing = engine
            .iter()
            .filter(|spec| spec.scope == gamecraft_engine::Scope::World)
            .map(|spec| spec.name.as_str())
            .collect();
        let commands = engine
            .into_iter()
            .chain(&host)
            .map(|spec| spec.name.as_str())
            .collect();
        let mut problems = menus.command_problems(&commands);
        problems.extend(menus.restart_problems(&changing, &commands));
        menus.problems.extend(problems);
        menus
    }

    /// Makes the loaded project and its world the open project and the document; the
    /// terrain is built with the tile cache. Returns the index's report and the terrain's,
    /// and adds to `timings` the milliseconds of each phase since the one before (`assets`:
    /// the models read and measured; `heightmap`; `terrain`: the tile cache; `document`;
    /// `index`), timed with `clock`.
    fn take_project(
        &mut self,
        loaded: Loaded<'_>,
        clock: &mut crate::commands::Stopwatch,
        timings: &mut serde_json::Map<String, Value>,
    ) -> (Value, Value) {
        let Loaded {
            project,
            dir,
            world,
            from_session,
            packs,
            parts,
        } = loaded;
        // The first step of an open in two steps: the index waits for the whole, which the
        // next command that is not a picture brings.
        let part = parts.as_ref().is_some_and(|p| p.rest_ms.is_none());
        // What was open before, a rest of cells waiting included, is gone from here.
        self.opening = None;
        let assets = crate::assets::catalog(&project);
        let mut world = world;
        let catalogs = project.catalogs();
        catalogs.give(project.effect_presets(), &mut world);
        self.set_catalogs(catalogs, project.effect_presets().to_vec());
        self.session.set_hud_catalog(project.hud_catalog());
        // The ambience layers of every pack, layered, are the session's to report from now
        // on, as the window hands them over from its bank (`Session::set_ambience`): a
        // dependency's layer sounds when the root pack does not override it.
        let sounds = project.sound_catalog().clone();
        self.session.set_ambience(sounds.sounds().ambience.clone());
        self.session.set_locale_tables(&project.locale_tables());
        let menus = self.with_commands_checked(project.menu_catalog());
        self.session.set_menus(menus);
        self.watch_menu_files(
            project
                .packs()
                .iter()
                .map(|pack| (pack.manifest.id.clone(), PathBuf::from(&pack.location)))
                .collect(),
        );
        // A loading screen that cannot be read is kept as a sentence of the catalog, and
        // the engine's is shown: `view.loading` says it.
        self.session.set_loading_screens(project.loading_catalog());
        world.set_model_bounds(crate::assets::bounds(&assets));
        crate::assets::give_colliders(&mut world, &assets);
        world.set_model_sockets(crate::assets::sockets(&assets));
        world.set_model_holds(crate::assets::held(&assets));
        world.set_model_nodes(crate::assets::nodes(&assets));
        let clips = crate::assets::clips(&assets, &|p| self.read_inside(p).ok());
        world.set_model_clips(clips);
        timings.insert("assets".into(), lap(clock));
        // The heightmap's samples: the session's when they are the ones this world names (a
        // project made from the session), else the folder's.
        let heightmap = crate::heightmap::load(
            self.session.document(),
            &dir,
            project.world(),
            &mut world,
            writable(&self.access, &dir),
            from_session,
        );
        // A phase the project does not have is null (no heightmap), and still moves the clock.
        let elapsed = lap(clock);
        if heightmap != Value::Null {
            timings.insert("heightmap".into(), elapsed);
        }
        let mut terrain_keys = crate::terrain_cache::Keys::new();
        let world_has_terrain = world.terrain.is_some();
        // Without the heightmap's samples the derived cache is not used either: the next
        // change would rebuild from nothing.
        let samples_missing = heightmap.get("error").is_some_and(|e| !e.is_null());
        let cached = if samples_missing {
            None
        } else {
            world.terrain.as_ref().map(|terrain| {
                crate::terrain_cache::load(
                    &dir,
                    project.world(),
                    terrain,
                    writable(&self.access, &dir),
                )
            })
        };
        // The tile cache and the document are timed apart: the document is replaced between
        // the two marks.
        let document_clock = crate::commands::Stopwatch::start();
        let mut terrain = if samples_missing {
            self.session.replace_document(world);
            json!({ "error": heightmap.get("error").cloned().unwrap_or(Value::Null) })
        } else {
            match cached {
                Some(Ok(loaded)) => {
                    terrain_keys = loaded.on_disk;
                    self.session
                        .replace_document_with_heights(world, loaded.field);
                    loaded.report
                }
                Some(Err(e)) => {
                    self.session.replace_document(world);
                    json!({"error": e})
                }
                None => {
                    self.session.replace_document(world);
                    Value::Null
                }
            }
        };
        let document = document_clock.ms();
        let elapsed = lap(clock);
        if world_has_terrain {
            timings.insert("terrain".into(), elapsed);
        }
        timings.insert("document".into(), document);
        let terrain = if heightmap == Value::Null {
            terrain
        } else if let Some(map) = terrain.as_object_mut() {
            map.insert("heightmap".into(), heightmap);
            terrain
        } else {
            json!({"heightmap": heightmap})
        };
        self.path = None;
        self.saved_revision = self.session.revision();
        self.assets = assets;
        self.sounds = Some(sounds);
        self.provided.clear();
        self.looks.forget();
        self.pack = Some(dir.clone());
        // A project opened round a view while the rest of its cells is unread makes no index:
        // the rows of the part would be rebuilt at once when the whole comes.
        let (index, problem) = if part {
            (None, Value::Null)
        } else {
            self.index_project(&dir)
        };
        let index_problem = problem
            .get("error")
            .and_then(Value::as_str)
            .map(str::to_string);
        let clock = crate::commands::Stopwatch::start();
        // An index in memory keeps nothing from one open to the next: its files are not hashed.
        let content = index
            .as_ref()
            .filter(|i| i.location().is_some())
            .map(|_| index_content(packs, &project));
        let loaded_view = Some(self.session.view_revision());
        self.project = Some(OpenProject {
            project,
            dir,
            index,
            indexed: None,
            indexed_content: None,
            loaded_view,
            index_problem,
            terrain_keys,
            parts,
        });
        let index = if part {
            json!({
                "deferred": "the project was opened with the cells round the view read first; \
                             the index is made when the rest of the cells is read, before the \
                             next command that is not a picture"
            })
        } else if problem.is_null() {
            self.refresh_index(content, clock)
                .unwrap_or_else(|e| json!({"error": e}))
        } else {
            problem
        };
        timings.insert(
            "index".into(),
            index.get("ms").cloned().unwrap_or(Value::Null),
        );
        (index, terrain)
    }

    /// Writes the terrain tiles of the document whose key changed since they were written.
    fn save_terrain_cache(&mut self) -> Value {
        let Some(open) = self.project.as_mut() else {
            return Value::Null;
        };
        // The terrain's own tiles: a road's levelled bed is derived and is not cached with
        // them.
        let (Some(terrain), Some(field)) = (
            self.session.document().terrain.as_ref(),
            self.session.document_natural_heights(),
        ) else {
            return Value::Null;
        };
        let cache = crate::terrain_cache::cache_dir(&open.dir, open.project.world());
        let written = terrain
            .tile_keys()
            .map_err(|e| e.to_string())
            .and_then(|keys| {
                crate::terrain_cache::write_tiles(
                    &open.dir,
                    &cache,
                    field,
                    &keys,
                    &mut open.terrain_keys,
                )
            });
        match written {
            Ok(n) => json!(n),
            Err(e) => json!({"error": e}),
        }
    }

    pub(crate) fn project_new(&mut self, p: &Fields) -> Result<Value, String> {
        let given = p.required_str("path").map_err(strip_owner)?;
        let id = p.required_str("id").map_err(strip_owner)?;
        let name = p.required_str("name").map_err(strip_owner)?;
        let world_name = p.str("world").map_err(strip_owner)?.unwrap_or("main");
        let dir = resolve_dir(&self.access, given, Direction::Write, false)?;
        if fs::symlink_metadata(&dir).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(format!("`{given}` is a link; give a plain folder"));
        }
        if dir.exists()
            && fs::read_dir(&dir)
                .map(|mut d| d.next().is_some())
                .unwrap_or(true)
        {
            return Err(format!(
                "`{given}` exists and is not empty; a new project needs a new or empty folder"
            ));
        }
        let cell_size = cell_size_param(p)?.flatten();
        // The new project has none of the packs that are open now: what the world names of
        // their materials goes with it.
        let document = gamecraft_project::standalone(self.session.document());
        let (mut project, saving) =
            Project::create_cells(id, name, world_name, &document, cell_size)
                .map_err(|e| e.to_string())?;
        fs::create_dir_all(&dir)
            .map_err(|e| format!("cannot create the folder `{}`: {e}", dir.display()))?;
        let dir = fs::canonicalize(&dir)
            .map_err(|e| format!("cannot use the folder `{}`: {e}", dir.display()))?;
        let (written, _) = write_plan(&dir, &saving)?;
        project.finish_save(saving);
        // Reload from the files: the document gets the ids and layers a later open gives.
        let packs = read_packs(
            &Access {
                read_root: Some(dir.clone()),
                write_root: None,
                max_world_bytes: self.access.max_world_bytes,
                cache_beside_files: self.access.cache_beside_files,
            },
            &dir,
            What::Worlds,
            false,
        )?
        .packs;
        // A new project's packs have no controls yet; whatever was open before is forgotten.
        let _ = self.take_pack_controls(&packs);
        let (project, world) =
            Project::load(id, &packs, Some(world_name)).map_err(|e| e.to_string())?;
        let mut timings = serde_json::Map::new();
        let whole = crate::commands::Stopwatch::start();
        let (index, terrain) = self.take_project(
            Loaded {
                project,
                dir: dir.clone(),
                world,
                from_session: true,
                packs: &packs,
                parts: None,
            },
            &mut crate::commands::Stopwatch::start(),
            &mut timings,
        );
        Ok(json!({
            "path": dir.display().to_string(),
            "id": id,
            "world": world_name,
            "files": written,
            "index": index,
            "terrain": terrain,
            "timings_ms": timings_after(&timings, whole.ms()),
        }))
    }

    pub(crate) fn project_open(&mut self, p: &Fields) -> Result<Value, String> {
        let given = p.required_str("path").map_err(strip_owner)?;
        let world = p.str("world").map_err(strip_owner)?;
        let dir = resolve_dir(&self.access, given, Direction::Read, true)?;
        let cells = cells_param(p)?;
        let near = point2(p, "near")?;
        let radius_m = p.number("radius_m").map_err(strip_owner)?;
        if let (Some(_), Some(_)) = (&cells, &near) {
            return Err(
                "give `cells` or `near`, not both: `cells` loads those cells only (the project \
                 then cannot be saved), `near` reads the cells round a view first and the rest \
                 before any other command"
                    .into(),
            );
        }
        let at_start = p.bool("at_start").map_err(strip_owner)?.unwrap_or(false);
        if at_start && (cells.is_some() || near.is_some()) {
            return Err(
                "give `at_start` alone, not with `near` or `cells`: `at_start` reads the cells \
                 round the start the world records first, `near` those round the place you \
                 give, and `cells` loads those cells only"
                    .into(),
            );
        }
        let two_steps = near.is_some() || at_start;
        // Each phase is timed: reading the files, resolving the cells into one world, then
        // what `take_project` times (the models, the heightmap, the tile cache, the document,
        // the index).
        let whole = crate::commands::Stopwatch::start();
        let mut clock = crate::commands::Stopwatch::start();
        let mut timings = serde_json::Map::new();
        let Read {
            root,
            mut packs,
            budget,
            cells: listed,
        } = read_packs(&self.access, &dir, What::Worlds, two_steps)?;
        // What is still to be done, for a window that counts it: the files to parse and the
        // models to measure.
        let count = |source: &PackSource| {
            let models = source
                .assets
                .keys()
                .filter(|path| path.ends_with(".glb") || path.ends_with(".gltf"))
                .count();
            source.files.len().saturating_add(models)
        };
        let whole_count = packs.values().map(count).sum::<usize>();
        let cells_count = listed.values().map(Vec::len).sum::<usize>();
        gamecraft_project::steps::expect(whole_count.saturating_add(cells_count) as u64);
        // The controls of the packs, before anything else can fail: a bad file is a warning.
        let mut warnings = self.take_pack_controls(&packs);
        timings.insert("packs".into(), lap(&mut clock));
        // An open in two steps: the cells round the view are read now, nearest first, and
        // loaded; the rest waits for the next command that is not a picture.
        let mut parts: Option<Parts> = None;
        let mut near_said = Value::Null;
        // The world, the cell files not read yet, and what may still be read, for the rest.
        let mut pending: Option<Unread> = None;
        let (project, loaded) = match two_steps {
            false => {
                let (project, loaded) = Project::load_cells(&root, &packs, world, cells.as_ref())
                    .map_err(|e| e.to_string())?;
                (project, loaded)
            }
            true => {
                // Which world opens, the side of its cells and where it starts, from the
                // small files alone: the grid is known before any cell is read.
                let which = Project::opening(&root, &packs, world).map_err(|e| e.to_string())?;
                let radius_m = radius_m.unwrap_or(gamecraft_project::DEFAULT_RADIUS_M);
                // The view: the place given, else the start the world records.
                let view = near.or(which.start);
                let from = if near.is_some() { "near" } else { "start" };
                let at = view.unwrap_or_default();
                // The cells round the view, nearest first: the order their files are read in.
                let round = match (which.cell_size_m, view) {
                    (Some(size), Some(at)) => Some(
                        gamecraft_project::cells_round([at[0], 0.0, at[1]], radius_m, size)
                            .map_err(|e| e.to_string())?,
                    ),
                    (Some(_), None) => {
                        warnings.push(format!(
                            "the world `{}` records no start (`start` in its world.json, which \
                             project.save writes for a world in cells that has a character or \
                             a camera with a position), so there was no place to read cells \
                             round first: the project was opened whole (nothing is lost by \
                             it); save it once, or give `near`",
                            which.world
                        ));
                        None
                    }
                    (None, _) => {
                        warnings.push(format!(
                            "the world `{}` is not saved in cells, so there were no cells to \
                             read round the view first: the project was opened whole (nothing \
                             is lost by it)",
                            which.world
                        ));
                        None
                    }
                };
                // Every cell file in the order it is read: those of this world within the
                // round first, the others after.
                let order = cell_order(
                    round.as_deref(),
                    at,
                    which.cell_size_m.unwrap_or_default(),
                    &which.world,
                    &which.packs,
                    &listed,
                );
                let in_round = |file: &CellFile| {
                    file.world == which.world
                        && round.as_ref().is_some_and(|r| r.contains(&file.cell))
                };
                let (read_now, rest): (Vec<_>, Vec<_>) = if round.is_some() {
                    order.into_iter().partition(|(_, file)| in_round(file))
                } else {
                    (order, Vec::new())
                };
                // The cells of the round that have a file, in the round's order.
                let near: Vec<Cell> = round
                    .iter()
                    .flatten()
                    .filter(|cell| {
                        read_now
                            .iter()
                            .any(|(_, f)| in_round(f) && f.cell == **cell)
                    })
                    .copied()
                    .collect();
                let mut budget = budget;
                let cap = self.access.max_world_bytes();
                read_cells(&mut packs, &read_now, cap, &mut budget)?;
                // A world not saved in cells opened whole: nothing was read first.
                if round.is_some() {
                    near_said = json!({
                        "at": at,
                        "from": from,
                        "radius_m": radius_m,
                        "read_first": near.iter().map(|c| [c.x, c.z]).collect::<Vec<_>>(),
                        "unread": rest.len(),
                    });
                }
                parts = round.is_some().then(|| Parts {
                    near: near.clone(),
                    at,
                    radius_m,
                    rest_ms: None,
                });
                // With cells left to read the project opens with the round only; every cell
                // file read, it is whole at once.
                let (project, loaded) = if rest.is_empty() {
                    Project::load(&root, &packs, Some(&which.world))
                } else {
                    let only: BTreeSet<Cell> = near.iter().copied().collect();
                    Project::load_cells(&root, &packs, Some(&which.world), Some(&only))
                }
                .map_err(|e| e.to_string())?;
                if !rest.is_empty() {
                    pending = Some((which.world.clone(), rest, budget, cap));
                }
                (project, loaded)
            }
        };
        // A broken menu file never refuses the project: another menu is shown, and it is said.
        warnings.extend(self.with_commands_checked(project.menu_catalog()).problems);
        timings.insert("cells".into(), lap(&mut clock));
        warnings.extend(project.warnings().iter().cloned());
        let far_levels_dir = crate::far_cache::cache_dir(&dir, project.world());
        let far_writable = crate::far_cache::may_write(&self.access, &dir);
        let mut result = json!({
            "path": dir.display().to_string(),
            "root": root,
            "world": project.world(),
            "worlds": project.worlds(),
            "packs": project.packs().iter().map(|p| p.manifest.id.clone()).collect::<Vec<_>>(),
            "entities": loaded.entity_count(),
            "warnings": warnings,
            // The cooked far levels of the world (`docs/design/projects.md`): the folder, how
            // many files it holds and whether this host keeps them. The renderer reads them
            // when it builds the scene, after the open: `view.render`'s `stats.far_levels`
            // says what it loaded.
            "far_levels": {
                "cache": far_levels_dir.display().to_string(),
                "writable": far_writable,
                "files": crate::far_cache::files(&far_levels_dir),
            },
        });
        if let Some(map) = result.as_object_mut() {
            map.insert("cell_size_m".into(), json!(project.cell_size()));
            map.insert(
                "cells".into(),
                cells.map_or(Value::Null, |c| {
                    Value::Array(c.iter().map(|c| json!([c.x, c.z])).collect())
                }),
            );
            // The cells round `near` that were read first, and how many cell files wait for
            // the next command that is not a picture (`docs/design/streaming.md`).
            map.insert("near".into(), near_said);
        }
        let parts_of_the_open = parts.clone();
        let (index, terrain) = self.take_project(
            Loaded {
                project,
                dir,
                world: loaded,
                from_session: false,
                packs: &packs,
                parts,
            },
            &mut clock,
            &mut timings,
        );
        // The rest of the cells is read before the next command that is not a picture.
        self.opening = pending.map(|(world, rest, budget, cap)| Opening {
            parts: parts_of_the_open.unwrap_or_default(),
            root,
            world,
            packs,
            rest,
            budget,
            cap,
        });
        if let Some(map) = result.as_object_mut() {
            // Known once the pack's models are measured. A part made of what nothing gives stops
            // every round: said, not refused.
            let unknown = unknown_materials(self.session.document());
            if let Some(Value::Array(warnings)) = map.get_mut("warnings") {
                warnings.extend(unknown);
            }
            map.insert("index".into(), index);
            map.insert("terrain".into(), terrain);
            map.insert("timings_ms".into(), timings_after(&timings, whole.ms()));
        }
        Ok(result)
    }

    /// Reads the rest of the cells of a project opened round a view ([`Host::project_open`]
    /// with `near`) and opens it whole: the document is replaced by the whole, with the ids a
    /// whole open gives, and the project saves as any other. Nothing is lost, since nothing
    /// but a picture ran on the part. Called before any command but a picture. When a file
    /// cannot be read, the project stays as it was, part and all, and the files from the one
    /// that failed on stay waiting: the next command that is not a picture tries again and
    /// says the same error, so nothing else runs on the part until the file is mended. A whole
    /// that does not load once every file is read fails the same way each time, until the
    /// project is opened again.
    pub(crate) fn finish_open(&mut self) -> Result<(), String> {
        let Some(mut opening) = self.opening.take() else {
            return Ok(());
        };
        let mut clock = crate::commands::Stopwatch::start();
        let mut read = 0;
        let mut failed = None;
        for (id, file) in &opening.rest {
            match read_cell_file(
                &mut opening.packs,
                id,
                file,
                opening.cap,
                &mut opening.budget,
            ) {
                Ok(()) => read += 1,
                Err(e) => {
                    failed = Some(format!(
                        "the rest of the project's cells cannot be read: {e}"
                    ));
                    break;
                }
            }
        }
        if let Some(e) = failed {
            // What was read stays read; the next command goes on from there.
            opening.rest.drain(..read);
            self.opening = Some(opening);
            return Err(e);
        }
        // Every cell file is read now: a whole that does not load fails the same way again.
        opening.rest.clear();
        let whole = Project::load(&opening.root, &opening.packs, Some(&opening.world))
            .map_err(|e| e.to_string());
        let (project, loaded) = match whole {
            Ok(loaded) => loaded,
            Err(e) => {
                self.opening = Some(opening);
                return Err(e.to_string());
            }
        };
        let dir = self
            .project
            .as_ref()
            .map(|open| open.dir.clone())
            .ok_or_else(|| "no project is open; open one with project.open".to_string())?;
        let Opening {
            root: _,
            world: _,
            packs,
            mut parts,
            ..
        } = opening;
        parts.rest_ms = Some(clock.ms());
        let mut timings = serde_json::Map::new();
        let _ = self.take_project(
            Loaded {
                project,
                dir,
                world: loaded,
                from_session: false,
                packs: &packs,
                parts: Some(parts),
            },
            &mut clock,
            &mut timings,
        );
        Ok(())
    }

    fn open_project(&self) -> Result<&OpenProject, String> {
        self.project.as_ref().ok_or_else(|| {
            "no project is open; open one with project.open or make one with project.new"
                .to_string()
        })
    }

    pub(crate) fn project_save(&mut self, p: &Fields) -> Result<Value, String> {
        let cell_size = cell_size_param(p)?;
        let open = self.open_project()?;
        if !writable(&self.access, &open.dir) {
            return Err(format!(
                "the project folder `{}` is not inside the write root; start the server with \
                 --automation-write-root set to a folder that holds it",
                open.dir.display()
            ));
        }
        // A new cell size is tried on a copy, so a save that fails changes nothing.
        let resized = match cell_size {
            Some(size) => {
                let mut copy = open.project.clone();
                copy.set_cell_size(size).map_err(|e| e.to_string())?;
                Some(copy)
            }
            None => None,
        };
        let saving = resized
            .as_ref()
            .unwrap_or(&open.project)
            .plan_save(self.session.document())
            .map_err(|e| format!("the document cannot be saved: {e}"))?;
        let dir = open.dir.clone();
        let (written, removed) = write_plan(&dir, &saving)?;
        // The heightmap's samples the document holds go with it (an import into a project
        // that could not be written until now).
        let heightmap_tiles = match self
            .session
            .document()
            .terrain
            .as_ref()
            .and_then(|t| t.heightmap())
            .filter(|m| !m.is_empty())
        {
            Some(map) => crate::heightmap::write(&dir, open.project.world(), map).map(|w| w.0)?,
            None => 0,
        };
        if let Some(open) = self.project.as_mut() {
            if let Some(copy) = resized {
                open.project = copy;
            }
            open.project.finish_save(saving);
            if !(written.is_empty() && removed.is_empty()) {
                // Other files now, and other string ids in the rows: they are brought up to
                // date at the next query, for no files. A save that wrote nothing keeps them.
                open.indexed = None;
                open.indexed_content = None;
                open.loaded_view = None;
            }
        }
        self.saved_revision = self.session.revision();
        let unchanged = written.is_empty() && removed.is_empty();
        let tiles = self.save_terrain_cache();
        Ok(json!({
            "path": dir.display().to_string(),
            "written": written,
            "removed": removed,
            "unchanged": unchanged,
            "terrain_tiles_written": tiles,
            "heightmap_tiles_written": heightmap_tiles,
        }))
    }

    pub(crate) fn project_export(&mut self, p: &Fields) -> Result<Value, String> {
        let open = self.open_project()?;
        let overwrite = p.bool("overwrite").map_err(strip_owner)?.unwrap_or(false);
        let with_assets = p.bool("with_assets").map_err(strip_owner)?.unwrap_or(false);
        let given = p.required_str("path").map_err(strip_owner)?;
        let target = resolve(&self.access, given, Direction::Write, "gamecraft")?;
        if target.exists() && !overwrite {
            return Err(format!(
                "`{}` exists; give overwrite: true to replace it",
                target.display()
            ));
        }
        let text = gamecraft_project::standalone(self.session.document())
            .to_json()
            .map_err(|e| format!("the document cannot be written: {e}"))?;
        // What the exported world needs to draw its models: the files, inside a pack's
        // folder, and the pack that has them now. And the fonts of its interface, with their
        // records (`docs/design/ui.md`, *Fonts*): the page fetches them beside the file.
        let (mut pack_files, mut missing) =
            crate::assets::needed_sources(self.session.document(), &self.assets);
        // And what it comes to name once it is played.
        let named =
            crate::named_files::named_in_play(self.session.document(), &open.project, &self.assets);
        pack_files.extend(crate::assets::sources_of(&named.assets, &self.assets));
        // A page fetches a model named only in play when it is named, and must collide with it
        // from the first tick as a host that has the pack does: what was measured of it goes
        // beside the file.
        let mut measured_file = BTreeMap::new();
        if with_assets && let Some(measured) = self.measured_in_play(&named.assets) {
            let bytes = measured.to_bytes().map_err(|e| e.to_string())?;
            measured_file.insert(gamecraft_world::MEASURED_FILE.to_owned(), bytes);
        }
        if let Some(fonts) = open.project.fonts() {
            pack_files.extend(crate::assets::font_sources(fonts, &self.assets));
        }
        // The sounds of every layer the world uses (`docs/design/sound.md`, *The samples a
        // pack gives*): the files the packs' `sounds` name, each from the pack that has it,
        // and the files of the world's music tracks. With `with_assets` the layered sounds are
        // written as a manifest beside the file too (`pack.json`, the pack `export`): the
        // page of a web export reads its bank from it, and a native host opening the file
        // finds it above it, as a world file inside a pack finds that pack.
        let catalog = open.project.sound_catalog().clone();
        pack_files.extend(crate::assets::sound_sources(&catalog));
        let (music, music_missing) =
            crate::assets::music_sources(self.session.document(), &self.assets);
        pack_files.extend(music);
        missing.extend(music_missing);
        // The interface of every pack, layered (`docs/design/hud.md`, *A bundle*): with
        // `with_assets` each HUD profile is written beside the file as `hud/<id>.json` and
        // each menu as `menus/<id>.json`, with the text its file has in its pack, and the
        // manifest beside the file names the profiles and the one a window starts with. The
        // page fetches them, and a native host finds them through the pack the folder stands
        // for. The images a profile or a menu names are copied with the models' files.
        let interface = match with_assets {
            true => open.project.interface_files(),
            false => gamecraft_project::InterfaceFiles::default(),
        };
        // The packs as the one pack `export` ([`EXPORT_PACK_ID`]): its manifest, a `pack.json`
        // beside the world file, and its catalogs in the files a pack has them in
        // (`docs/design/projects.md`, *An export*), with the controls. Opened there, the world
        // file finds that pack above it; the page of a web export reads the same files.
        let bundle = match with_assets {
            true => Some(
                open.project
                    .bundle(EXPORT_PACK_ID, "The assets beside a world file")
                    .map_err(|e| format!("the packs cannot be written beside the file: {e}"))?,
            ),
            false => None,
        };
        let mut catalog_files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        let mut shown = BTreeSet::new();
        let mut manifest = None;
        if let Some(bundle) = &bundle {
            let texts = bundle.files.iter();
            catalog_files.extend(texts.map(|(path, text)| (path.clone(), text.clone().into())));
            let controls = self.controls.pack();
            if !controls.is_empty() {
                let path = gamecraft_engine::controls::CONTROLS_FILE.to_owned();
                catalog_files.insert(path, controls.to_text().into_bytes());
            }
            if !(bundle.is_empty() && controls.is_empty()) {
                let text = bundle.manifest.to_text().map_err(|e| e.to_string())?;
                manifest = Some(("pack.json".to_owned(), text.into_bytes()));
            }
            shown.extend(bundle.assets.iter().cloned());
            shown.extend(open.project.hud_catalog().images());
            shown.extend(open.project.menu_catalog().images().into_keys());
        }
        pack_files.extend(crate::assets::sources_of(&shown, &self.assets));
        // The images the reticles of all those models' lenses show.
        let reticles = crate::assets::reticle_images(&pack_files, &self.assets);
        pack_files.extend(crate::assets::sources_of(&reticles, &self.assets));
        let interface_files: BTreeMap<String, Vec<u8>> = interface
            .profiles
            .iter()
            .chain(&interface.menus)
            .map(|(path, text)| (path.clone(), text.clone().into_bytes()))
            .collect();
        // The languages of every pack, layered (`docs/design/locale.md`, *A bundle*): with
        // `with_assets` they are written beside the file too, one `lang/<tag>.json` a
        // language (the packs' texts, a later pack's key over an earlier one's; the engine's
        // own strings stay in the engine), which the page fetches and a native host finds
        // through the folder that stands for a pack. Checked against a language file's limits
        // before anything is written: the texts of many packs can be more than one file holds.
        let mut language_files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        if with_assets {
            let layered = gamecraft_project::locale::packs_layered(&open.project.locale_tables());
            for (tag, messages) in &layered {
                let path = gamecraft_project::locale::language_file(tag);
                let text = gamecraft_project::locale::LangFile {
                    lang: tag.clone(),
                    messages: messages.clone(),
                }
                .to_text(&path)
                .map_err(|e| {
                    format!("the language `{tag}` of the project's packs cannot be written beside the file: {e}")
                })?;
                language_files.insert(path, text.into_bytes());
            }
        }
        let needs: Vec<String> = pack_files.keys().cloned().collect();
        let sound_files: Vec<String> = crate::assets::sound_sources(&catalog)
            .keys()
            .cloned()
            .collect();
        // The fonts beside the file, as the page fetches them (`gamecraft::bundled`).
        let beside = |path: &str| format!("{}/{}", gamecraft_project::ASSETS_DIR, path);
        let fonts = match open.project.fonts() {
            Some(f) => json!({
                "body": beside(&f.body.path),
                "title": f.title.as_ref().map(|t| json!(beside(&t.path))),
            }),
            None => Value::Null,
        };
        // With `with_assets`, all of it is copied beside the world file, checked first, so an
        // error leaves nothing written: the models' files into `assets/`, and the tiles of
        // the heightmap into `terrain/heightmap/`, where the window's page looks for them.
        let tiles = match with_assets {
            true => heightmap_tiles(self.session.document()).transpose()?,
            false => None,
        };
        let sources: BTreeMap<String, Beside> = pack_files
            .iter()
            .map(|(path, from)| (path.clone(), Beside::Pack(from)))
            .chain(
                tiles
                    .iter()
                    .flatten()
                    .map(|(path, bytes)| (path.clone(), Beside::Held(bytes.clone()))),
            )
            .chain(
                manifest
                    .iter()
                    .map(|(path, bytes)| (path.clone(), Beside::Held(bytes.clone()))),
            )
            .chain(
                language_files
                    .iter()
                    .chain(&interface_files)
                    .chain(&catalog_files)
                    .chain(&measured_file)
                    .map(|(path, bytes)| (path.clone(), Beside::Held(bytes.clone()))),
            )
            .collect();
        let copies = match with_assets {
            true => Some(check_copies(&target, overwrite, &sources)?),
            false => None,
        };
        let written = match &copies {
            Some((folder, ours)) => copy_beside(folder, *ours, &sources)?,
            None => Vec::new(),
        };
        write_whole(&target, text.as_bytes())?;
        let tile_paths: BTreeSet<&str> = tiles
            .iter()
            .flatten()
            .map(|(path, _)| path.as_str())
            .collect();
        let manifest_path = manifest.as_ref().map(|(path, _)| path.as_str());
        let text_paths: BTreeSet<&str> = language_files
            .keys()
            .chain(interface_files.keys())
            .chain(catalog_files.keys())
            .chain(measured_file.keys())
            .map(String::as_str)
            .collect();
        let files = |tiles: bool| -> Vec<&String> {
            written
                .iter()
                .filter(|path| {
                    tile_paths.contains(path.as_str()) == tiles
                        && Some(path.as_str()) != manifest_path
                        && (tiles || !text_paths.contains(path.as_str()))
                })
                .collect()
        };
        let assets = copies.as_ref().map(|(folder, _)| {
            json!({
                "dir": folder.join(gamecraft_project::ASSETS_DIR).display().to_string(),
                "files": needs,
                "written": files(false),
            })
        });
        let heightmap = match (copies.as_ref(), tiles.as_ref()) {
            (Some((folder, _)), Some(tiles)) => Some(json!({
                "dir": folder.join(gamecraft_project::TILES_DIR).display().to_string(),
                "files": tiles.iter().map(|(path, _)| path).collect::<Vec<&String>>(),
                "written": files(true),
            })),
            _ => None,
        };
        let packs: Vec<String> = open
            .project
            .packs()
            .iter()
            .map(|p| p.manifest.id.clone())
            .collect();
        let root = open.project.root().to_string();
        let dir = open.dir.display().to_string();
        // The languages beside the file, as a web export's marker names them
        // (`gamecraft::bundled`) and a host reads them: `null` when none were written.
        let languages = match (copies.as_ref(), language_files.is_empty()) {
            (Some((folder, _)), false) => {
                let written: Vec<&String> = written
                    .iter()
                    .filter(|path| language_files.contains_key(path.as_str()))
                    .collect();
                json!({
                    "dir": folder.join(gamecraft_project::LANG_DIR).display().to_string(),
                    "files": language_files.keys().collect::<Vec<&String>>(),
                    "written": written,
                })
            }
            _ => Value::Null,
        };
        // The interface beside the file, as a web export's marker names it and a host reads
        // it: `null` when the packs give none or nothing was written beside the file.
        let interface_answer = match (copies.as_ref(), interface.is_empty()) {
            (Some(_), false) => {
                let written: Vec<&String> = written
                    .iter()
                    .filter(|path| interface_files.contains_key(path.as_str()))
                    .collect();
                json!({
                    "manifest": bundle.as_ref().and_then(|b| b.manifest.hud.as_ref()).and(manifest_path),
                    "profiles": interface.profiles.keys().collect::<Vec<&String>>(),
                    "default": interface.default,
                    "menus": interface.menus.keys().collect::<Vec<&String>>(),
                    "written": written,
                })
            }
            _ => Value::Null,
        };
        // The catalogs beside the file, as a web export's marker names them for its page:
        // `null` when the packs give none, and declare no map sheets in the manifest either.
        let sheets = bundle.as_ref().is_some_and(|b| !b.manifest.maps.is_empty());
        let catalogs_answer = match (manifest_path, sheets || !catalog_files.is_empty()) {
            (Some(manifest), true) => json!({
                "manifest": manifest,
                "files": catalog_files.keys().collect::<Vec<&String>>(),
                "written": written.iter().filter(|p| catalog_files.contains_key(p.as_str())).collect::<Vec<_>>(),
            }),
            _ => Value::Null,
        };
        Ok(json!({
            "path": target.display().to_string(),
            "bytes": text.len(),
            "entities": self.session.document().entity_count(),
            "pack": {"path": dir, "id": root, "packs": packs},
            "needs": needs,
            "missing": missing,
            "warnings": named.warnings,
            "assets": assets,
            "heightmap": heightmap,
            "fonts": fonts,
            "languages": languages,
            "interface": interface_answer,
            "catalogs": catalogs_answer,
            "measured": measured_file.keys().next(),
            "sounds": if catalog.is_empty() {
                Value::Null
            } else {
                json!({
                    "manifest": manifest_path,
                    "files": sound_files,
                    "packs": catalog.packs().iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
                })
            },
        }))
    }

    pub(crate) fn project_info(&mut self) -> Result<Value, String> {
        let open = self.open_project()?;
        let mut info = open
            .project
            .info(self.session.document())
            .map_err(|e| e.to_string())?;
        let dir = open.dir.display().to_string();
        let location = open.index.as_ref().map(|i| i.location());
        let parts = open.parts.as_ref().map(|parts| {
            json!({
                "near": parts.near.iter().map(|c| [c.x, c.z]).collect::<Vec<_>>(),
                "at": parts.at,
                "radius_m": parts.radius_m,
                "rest_ms": parts.rest_ms,
            })
        });
        if let Some(map) = info.as_object_mut() {
            map.insert("path".into(), json!(dir));
            // How this project was opened in two steps, when it was.
            map.insert("opened_in_parts".into(), parts.unwrap_or(Value::Null));
            map.insert(
                "index".into(),
                match location {
                    None => Value::Null,
                    Some(l) => json!({"location": l}),
                },
            );
        }
        Ok(info)
    }

    pub(crate) fn add_dependency(&mut self, p: &Fields) -> Result<Value, String> {
        let id = p.required_str("id").map_err(strip_owner)?;
        let path = p.required_str("path").map_err(strip_owner)?;
        let open = self.open_project()?;
        if self.is_dirty() {
            return Err(
                "the document has unsaved changes; save them with project.save first, since \
                 the project is opened again with the new dependency"
                    .into(),
            );
        }
        if !writable(&self.access, &open.dir) {
            return Err(format!(
                "the project folder `{}` is not inside the write root, so its pack.json cannot \
                 be written",
                open.dir.display()
            ));
        }
        let dir = open.dir.clone();
        let world = open.project.world().to_string();
        let manifest_path = dir.join("pack.json");
        let old = fs::read_to_string(&manifest_path)
            .map_err(|e| format!("cannot read `{}`: {e}", manifest_path.display()))?;
        let mut manifest = Manifest::parse(&old, &manifest_path.display().to_string())
            .map_err(|e| e.to_string())?;
        manifest
            .add_dependency(id, path)
            .map_err(|e| e.to_string())?;
        let text = manifest.to_text().map_err(|e| e.to_string())?;
        write_whole(&manifest_path, text.as_bytes())?;
        let reopened = read_packs(&self.access, &dir, What::Worlds, false).and_then(|read| {
            let Read { root, packs, .. } = read;
            // The controls of the packs as they are now (the new one may bring some).
            let (controls, _) = crate::controls::of_packs(&packs);
            Project::load(&root, &packs, Some(&world))
                .map(|loaded| (packs, controls, loaded))
                .map_err(|e| e.to_string())
        });
        let (sources, project, loaded) = match reopened {
            Ok((packs, controls, done)) => {
                self.controls.set_pack(controls);
                (packs, done.0, done.1)
            }
            Err(e) => {
                write_whole(&manifest_path, old.as_bytes())?;
                return Err(format!("{e}; pack.json is left as it was"));
            }
        };
        let packs: Vec<String> = project
            .packs()
            .iter()
            .map(|p| p.manifest.id.clone())
            .collect();
        let entities = loaded.entity_count();
        let _ = self.take_project(
            Loaded {
                project,
                dir,
                world: loaded,
                from_session: false,
                packs: &sources,
                parts: None,
            },
            &mut crate::commands::Stopwatch::start(),
            &mut serde_json::Map::new(),
        );
        Ok(json!({"id": id, "path": path, "packs": packs, "entities": entities}))
    }

    pub(crate) fn project_cells(&mut self, p: &Fields) -> Result<Value, String> {
        let size = match p.get("cell_size_m").filter(|v| !v.is_null()) {
            Some(v) => v.as_f64().ok_or(
                "`cell_size_m` must be a number: the side of a cell in metres, 16 to 16384",
            )?,
            None => self
                .project
                .as_ref()
                .and_then(|o| o.project.cell_size())
                .ok_or(
                    "no cell size: the open project's world is not saved in cells (or no \
                     project is open); give `cell_size_m`",
                )?,
        };
        let (min, max) = match (point2(p, "min")?, point2(p, "max")?, point2(p, "center")?) {
            (Some(a), Some(b), None) => (a, b),
            (None, None, Some(c)) => {
                let r = p
                    .get("radius_m")
                    .and_then(Value::as_f64)
                    .filter(|r| r.is_finite() && *r >= 0.0)
                    .ok_or("`radius_m` must be a number of metres, at least 0, with `center`")?;
                ([c[0] - r, c[1] - r], [c[0] + r, c[1] + r])
            }
            _ => {
                return Err(
                    "give the area as `min` and `max` ([x, z] corners), or as `center` and \
                     `radius_m`"
                        .into(),
                );
            }
        };
        let cells = gamecraft_project::cells_in_area(min, max, size).map_err(|e| e.to_string())?;
        Ok(json!({
            "cell_size_m": size,
            "count": cells.len(),
            "cells": cells.iter().map(|c| [c.x, c.z]).collect::<Vec<_>>(),
        }))
    }

    pub(crate) fn project_query(&mut self, p: &Fields) -> Result<Value, String> {
        let sql = p.required_str("sql").map_err(strip_owner)?;
        let limit = match p.get("limit") {
            None => MAX_QUERY_ROWS,
            Some(v) => v
                .as_u64()
                .filter(|n| (1..=MAX_QUERY_ROWS).contains(n))
                .ok_or_else(|| {
                    format!("`limit` must be a whole number from 1 to {MAX_QUERY_ROWS}")
                })?,
        };
        let open = self.open_project()?;
        if open.index.is_none() {
            return Err(match &open.index_problem {
                // Another process may hold the index (it was open when this project opened):
                // that is what the open answered, and it is why there is none.
                Some(why) => format!(
                    "the project has no index: it could not be opened with the project ({why}); \
                     when another process holds it, wait for it or share one session"
                ),
                None => "this host has no project index; gamecraft-cli builds one (with Turso) \
                         when a project opens"
                    .into(),
            });
        }
        let refreshed = self.refresh_index(None, crate::commands::Stopwatch::start())?;
        let Some(index) = self.project.as_mut().and_then(|o| o.index.as_mut()) else {
            return Err("the project has no index".into());
        };
        let mut answer = index.query(sql, usize::try_from(limit).unwrap_or(1000))?;
        if let Some(map) = answer.as_object_mut() {
            map.insert("index".into(), refreshed);
        }
        Ok(answer)
    }
}

#[cfg(test)]
mod dependency_tests {
    use super::*;

    /// A mod names the game it changes beside it (`../skirmish/project`). The folder it is
    /// looked up in holds no `..` then: the pack's own folder is the file system's answer to
    /// `canonicalize`, which on Windows is a verbatim path (`\\?\D:\...`), and the file system
    /// refuses `..` behind that prefix where on Unix it resolves it.
    #[test]
    fn a_dependency_s_folder_is_resolved_from_the_pack_s_without_a_parent_component() {
        let pack = Path::new("/games/mods/night");
        let beside = dependency_dir(pack, pack, "skirmish", Some("../skirmish/project"));
        assert_eq!(beside, PathBuf::from("/games/mods/skirmish/project"));
        assert!(
            !beside
                .components()
                .any(|c| matches!(c, Component::ParentDir)),
            "{beside:?}"
        );
        let in_packs = dependency_dir(pack, pack, "nature", None);
        assert_eq!(in_packs, PathBuf::from("/games/mods/night/packs/nature"));
        let dot = dependency_dir(pack, pack, "skirmish", Some("././skirmish"));
        assert_eq!(dot, PathBuf::from("/games/mods/night/skirmish"));
        // Above the root a `..` is the root.
        let root = dependency_dir(Path::new("/"), Path::new("/"), "x", Some("../../x"));
        assert_eq!(root, PathBuf::from("/x"));
    }
}

#[cfg(test)]
mod open_cells_tests {
    use super::*;
    use gamecraft_world::{Component, EntityDraft, Shape, World};
    use serde_json::json;

    /// A folder of this test's own, removed when it ends.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(tag: &str) -> Scratch {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.subsec_nanos());
            let dir = std::env::temp_dir().join(format!(
                "gamecraft-automation-open-cells-{tag}-{}-{nanos}",
                std::process::id()
            ));
            fs::create_dir_all(&dir).unwrap();
            Scratch(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// A block at the centre of each cell of a 5 x 5 grid of 64 m cells.
    fn blocks() -> World {
        let mut world = World::new("Blocks", 7);
        for cx in -2..=2 {
            for cz in -2..=2 {
                world
                    .add_entity(EntityDraft {
                        name: format!("Block {cx} {cz}"),
                        position: [
                            f64::from(cx) * 64.0 + 32.0,
                            0.0,
                            f64::from(cz) * 64.0 + 32.0,
                        ],
                        components: vec![Component::Shape(Shape::default())],
                        ..EntityDraft::default()
                    })
                    .unwrap();
            }
        }
        world
    }

    fn host_in(dir: &Path) -> Host {
        Host::new(
            gamecraft_engine::example_world(),
            Access {
                read_root: Some(dir.to_path_buf()),
                write_root: Some(dir.to_path_buf()),
                max_world_bytes: None,
                cache_beside_files: false,
            },
        )
    }

    fn log() -> Vec<String> {
        READ_LOG.with_borrow(std::clone::Clone::clone)
    }

    /// The cells round the view are read nearest first, after every other file of the pack and
    /// before the project is loaded; the rest waits for the next command that is not a picture
    /// and is read in the same order. Counted on disk, file by file.
    #[test]
    fn the_cells_round_the_view_are_read_nearest_first_and_the_rest_before_the_next_command() {
        let scratch = Scratch::new("order");
        let dir = scratch.0.join("game");
        let (_, saving) =
            Project::create_cells("game", "Game", "main", &blocks(), Some(64.0)).unwrap();
        for (path, text) in &saving.plan.writes {
            let file = dir.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        }
        let mut h = host_in(&scratch.0);
        READ_LOG.with_borrow_mut(Vec::clear);
        let opened = h
            .execute(
                "project.open",
                &json!({"path": "game", "near": [32, 32], "radius_m": 80}),
            )
            .unwrap();
        assert_eq!(opened["entities"], 9);
        let cell =
            |cx: i32, cz: i32| format!("{}/worlds/main/layers/main/{cx}_{cz}.json", dir.display());
        let round = [
            cell(0, 0),
            cell(-1, 0),
            cell(0, -1),
            cell(0, 1),
            cell(1, 0),
            cell(-1, -1),
            cell(-1, 1),
            cell(1, -1),
            cell(1, 1),
        ];
        let mut expected = vec![
            format!("{}/pack.json", dir.display()),
            format!("{}/worlds/main/world.json", dir.display()),
        ];
        expected.extend(round.iter().cloned());
        assert_eq!(log(), expected, "the small files, then the round");
        // A picture reads nothing more.
        let _ = h.execute("view.render", &json!({}));
        assert_eq!(log().len(), expected.len());
        // The next command reads the rest, nearest first, before it runs.
        let info = h.execute("project.info", &json!({})).unwrap();
        assert_eq!(info["entities"], 25);
        let rest = [
            cell(-2, 0),
            cell(0, -2),
            cell(0, 2),
            cell(2, 0),
            cell(-2, -1),
            cell(-2, 1),
            cell(-1, -2),
            cell(-1, 2),
            cell(1, -2),
            cell(1, 2),
            cell(2, -1),
            cell(2, 1),
            cell(-2, -2),
            cell(-2, 2),
            cell(2, -2),
            cell(2, 2),
        ];
        expected.extend(rest.iter().cloned());
        assert_eq!(log(), expected, "the whole project, each cell file once");
        // Whole now: nothing is read again.
        let _ = h.execute("project.info", &json!({}));
        assert_eq!(log().len(), expected.len());
    }
}
