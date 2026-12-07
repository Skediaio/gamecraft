//! `project new|open|info|export|query|bake|bake-terrain|import-geodata`: projects on disk
//! from the command line.

use crate::args::Args;
use crate::commands::{absolute, exec, folder, host, opened, print, print_json};
use crate::script::{Script, Step};
use crate::{CliError, Res, help};
use gamecraft_project::{BakeRecord, DEFAULT_CELL_SIZE_M};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// How many steps between two lines of progress on stderr.
const PROGRESS_EVERY: usize = 5000;

/// `project <action> ...`.
pub fn project(raw: &[String]) -> Res {
    let Some((action, rest)) = raw.split_first() else {
        return print(help::PROJECT);
    };
    match action.as_str() {
        "--help" | "-h" => print(help::PROJECT),
        "new" => new(rest),
        "open" => open(rest, false),
        "info" => open(rest, true),
        "export" => export(rest),
        "query" => query(rest),
        "bake" => bake(rest),
        "bake-terrain" => bake_terrain(rest),
        "import-geodata" => import_geodata(rest),
        other => Err(CliError::Usage(format!(
            "unknown action `{other}`; the actions are: new, open, info, export, query, bake, \
             bake-terrain, import-geodata"
        ))),
    }
}

/// The project folder of the first positional, and the folder that holds it.
fn project_dir(a: &Args, what: &str) -> Result<(String, PathBuf), CliError> {
    let dir = a.required_file(what)?.to_string();
    let parent = folder(&absolute(&dir)?);
    Ok((dir, parent))
}

/// `project new DIR --id ID --name NAME [--world W] [--from FILE]`.
fn new(raw: &[String]) -> Res {
    let a = Args::parse(
        raw,
        &["--id", "--name", "--world", "--from", "--cell-size-m"],
        &[],
    )?;
    if a.help() {
        return print(help::PROJECT);
    }
    let dir = absolute(a.required_file("the project folder DIR to make")?)?;
    let id = a
        .value("--id")?
        .ok_or_else(|| CliError::Usage("give the pack's id with --id ID".into()))?;
    let name = a.value("--name")?.unwrap_or(id);
    let from = a.value("--from")?.map(absolute).transpose()?;
    let mut host = host(from.as_deref().map(folder), Some(folder(&dir)));
    if let Some(file) = &from {
        exec(
            &mut host,
            "file.open",
            &json!({"path": file.display().to_string()}),
        )?;
    }
    let mut params = json!({"path": dir.display().to_string(), "id": id, "name": name});
    if let (Some(world), Some(map)) = (a.value("--world")?, params.as_object_mut()) {
        map.insert("world".into(), json!(world));
    }
    if let Some(size) = a.value("--cell-size-m")? {
        let size: f64 = size.parse().map_err(|_| {
            CliError::Usage(format!(
                "`--cell-size-m {size}`: the side of a cell in metres, 16 to 16384 (512 is usual)"
            ))
        })?;
        if let Some(map) = params.as_object_mut() {
            map.insert("cell_size_m".into(), json!(size));
        }
    }
    print_json(&exec(&mut host, "project.new", &params)?)
}

/// `project open DIR` (what opened) and `project info DIR` (project.info).
fn open(raw: &[String], info: bool) -> Res {
    let a = Args::parse(raw, &["--world"], &[])?;
    if a.help() {
        return print(help::PROJECT);
    }
    let (dir, parent) = project_dir(&a, "the project folder DIR")?;
    // The folder that holds the project is the read root (dependencies beside it are found)
    // and the write root (the index goes into the project's .gamecraft-index).
    let mut host = host(Some(parent.clone()), Some(parent));
    let mut params = json!({"path": absolute(&dir)?.display().to_string()});
    if let (Some(world), Some(map)) = (a.value("--world")?, params.as_object_mut()) {
        map.insert("world".into(), json!(world));
    }
    let opened = exec(&mut host, "project.open", &params)?;
    if info {
        return print_json(&exec(&mut host, "project.info", &json!({}))?);
    }
    print_json(&opened)
}

/// `project export DIR --out FILE [--with-assets]`.
fn export(raw: &[String]) -> Res {
    let a = Args::parse(raw, &["--out"], &["--with-assets"])?;
    if a.help() {
        return print(help::PROJECT);
    }
    let dir = a.required_file("the project folder DIR")?;
    let out = absolute(
        a.value("--out")?
            .ok_or_else(|| CliError::Usage("give the file to write with --out FILE".into()))?,
    )?;
    let mut host = opened(dir, Some(folder(&out)), None)?;
    let mut params = json!({
        "path": out.display().to_string(),
        "overwrite": true,
        "with_assets": a.has("--with-assets"),
    });
    if let Some(map) = params.as_object_mut() {
        map.retain(|_, v| !matches!(v, Value::Bool(false)));
    }
    print_json(&exec(&mut host, "project.export", &params)?)
}

/// `project bake-terrain DIR [--world W]`.
///
/// Bakes the project's terrain edits into its heightmap and saves, in one step: `terrain.bake`
/// (the ground as it is becomes the world's heightmap, one sample per node of the height field,
/// and the sculpt edits go; paint stays), then `project.save`, which writes the tiles that
/// changed. Prints what both answer.
fn bake_terrain(raw: &[String]) -> Res {
    let a = Args::parse(raw, &["--world"], &[])?;
    if a.help() {
        return print(help::PROJECT);
    }
    let (dir, parent) = project_dir(&a, "the project folder DIR whose terrain is baked")?;
    let mut host = host(Some(parent.clone()), Some(parent));
    let mut params = json!({"path": absolute(&dir)?.display().to_string()});
    if let (Some(world), Some(map)) = (a.value("--world")?, params.as_object_mut()) {
        map.insert("world".into(), json!(world));
    }
    let path = params.get("path").cloned().unwrap_or(Value::Null);
    let opened = exec(&mut host, "project.open", &params)?;
    let world = text_of(&opened, "world", "project.open")?;
    let bake = exec(&mut host, "terrain.bake", &json!({}))?;
    let saved = exec(&mut host, "project.save", &json!({}))?;
    let said = |key: &str| saved.get(key).cloned().unwrap_or(Value::Null);
    print_json(&json!({
        "path": path,
        "world": world,
        "bake": bake,
        "written": said("written"),
        "removed": said("removed"),
        "unchanged": said("unchanged"),
        "heightmap_tiles_written": said("heightmap_tiles_written"),
    }))
}

/// The flags of `project import-geodata` that take a value.
const GEODATA_FLAGS: &[&str] = &[
    "--dem",
    "--osm",
    "--into",
    "--id",
    "--name",
    "--world",
    "--cell-size-m",
    "--window-m",
    "--origin",
    "--origin-utm",
    "--building-height-m",
    "--road-width",
    "--layer",
    "--dem-licence",
    "--dem-author",
    "--dem-source",
    "--dem-title",
    "--dem-changes",
    "--dem-copyright",
    "--osm-licence",
    "--osm-author",
    "--osm-source",
    "--osm-title",
    "--osm-changes",
    "--osm-copyright",
];

/// `project import-geodata --dem FILE [--osm FILE.osm | FILE.osm.pbf] --into DIR --id ID [--name NAME]
/// [--world W] [--cell-size-m M] [--window-m M] [--origin LON,LAT | --origin-utm E,N]
/// [--building-height-m M] [--road-width CLASS=M ...] [--layer KIND=NAME ...]
/// --dem-licence ID --dem-author TEXT --dem-source URL [--dem-title TEXT]
/// [--dem-changes TEXT] [--dem-copyright TEXT] [--osm-licence ID --osm-author TEXT
/// --osm-source URL ...]`.
///
/// Makes a new project from a digital elevation model (a GeoTIFF in WGS 84 / UTM) and an
/// OpenStreetMap extract (`.osm` in XML or `.osm.pbf`) with `geodata.import`: the terrain,
/// roads, buildings and water, and
/// a record of each source beside the licence the user gives (the importer assumes none:
/// OpenStreetMap's is ODbL-1.0, credited to OpenStreetMap contributors). Prints what the
/// command answers, and the seconds it took.
fn import_geodata(raw: &[String]) -> Res {
    let a = Args::parse(raw, GEODATA_FLAGS, &[])?;
    if a.help() {
        return print(help::PROJECT);
    }
    a.positional(0)?;
    let required = |flag: &str, what: &str| -> Result<String, CliError> {
        a.value(flag)?
            .map(str::to_string)
            .ok_or_else(|| CliError::Usage(format!("give {what} with {flag}")))
    };
    let dem = absolute(&required("--dem", "the elevation model, a GeoTIFF")?)?;
    let osm = a.value("--osm")?.map(absolute).transpose()?;
    let into = absolute(&required("--into", "the project folder to make")?)?;
    let id = required("--id", "the pack's id")?;
    let name = a.value("--name")?.unwrap_or(&id).to_string();
    let started = Instant::now();

    // The read root: the folder that holds the files (the deepest one they share); the write
    // root: the folder the project is made in.
    let mut files = vec![dem.clone(), into.clone()];
    files.extend(osm.iter().cloned());
    let read = common_folder(&files);
    let mut host = host(Some(read), Some(folder(&into)));

    let metres = |flag: &str| -> Result<Option<f64>, CliError> {
        a.value(flag)?
            .map(|text| {
                text.parse::<f64>().map_err(|_| {
                    CliError::Usage(format!(
                        "`{flag} {text}`: a number of metres (a point is written with a point)"
                    ))
                })
            })
            .transpose()
    };
    let pair = |flag: &str| -> Result<Option<Vec<f64>>, CliError> {
        a.value(flag)?
            .map(|text| {
                let parts: Vec<&str> = text.split(',').map(str::trim).collect();
                match parts.as_slice() {
                    [x, y] => Ok(vec![
                        x.parse::<f64>().map_err(|_| {
                            CliError::Usage(format!(
                                "`{flag} {text}`: two numbers separated by a comma, e.g. 3.0,51.0"
                            ))
                        })?,
                        y.parse::<f64>().map_err(|_| {
                            CliError::Usage(format!(
                                "`{flag} {text}`: two numbers separated by a comma, e.g. 3.0,51.0"
                            ))
                        })?,
                    ]),
                    _ => Err(CliError::Usage(format!(
                        "`{flag} {text}`: two numbers separated by a comma, e.g. 3.0,51.0"
                    ))),
                }
            })
            .transpose()
    };
    let origin = pair("--origin")?;
    let origin_utm = pair("--origin-utm")?;
    if origin.is_some() && origin_utm.is_some() {
        return Err(CliError::Usage(
            "give `--origin` or `--origin-utm`, not both".into(),
        ));
    }
    // The repeated flags: a road class's width and a feature's layer, each once.
    let mut road_widths = serde_json::Map::new();
    let mut layers = serde_json::Map::new();
    for (flag, target) in [("--road-width", &mut road_widths), ("--layer", &mut layers)] {
        for value in a
            .flags
            .iter()
            .filter(|(f, _)| f.as_str() == flag)
            .filter_map(|(_, v)| v.as_deref())
        {
            let value = value.trim();
            let Some((key, rest)) = value.split_once('=') else {
                return Err(CliError::Usage(format!(
                    "`{flag} {value}`: NAME=VALUE, e.g. {}",
                    if flag == "--layer" {
                        "roads=streets"
                    } else {
                        "secondary=12"
                    }
                )));
            };
            let entry = if flag == "--layer" {
                if !matches!(key, "roads" | "buildings" | "water") {
                    return Err(CliError::Usage(format!(
                        "`{flag} {value}`: the features are roads, buildings and water"
                    )));
                }
                json!(rest)
            } else {
                let width: f64 = rest.parse().map_err(|_| {
                    CliError::Usage(format!("`{flag} {value}`: the width in metres"))
                })?;
                json!(width)
            };
            if target.insert(key.to_string(), entry).is_some() {
                return Err(CliError::Usage(format!(
                    "`{flag} {key}=...` is given twice"
                )));
            }
        }
    }
    let cell = metres("--cell-size-m")?;
    let window = metres("--window-m")?;
    let building_height = metres("--building-height-m")?;
    // A licence record: its id, author and source; the texts are optional.
    let record = |which: &str| -> Result<Value, CliError> {
        let flag = |suffix: &str| format!("--{which}-{suffix}");
        let text = |suffix: &str| -> Result<String, CliError> {
            a.value(&flag(suffix))?
                .map(str::to_string)
                .ok_or_else(|| CliError::Usage(format!("give {} with {}", suffix, flag(suffix))))
        };
        let mut record = json!({
            "license": text("licence")?,
            "author": text("author")?,
            "source_url": text("source")?,
        });
        for suffix in ["title", "changes", "copyright"] {
            if let (Some(value), Some(map)) = (a.value(&flag(suffix))?, record.as_object_mut()) {
                map.insert(suffix.into(), json!(value));
            }
        }
        Ok(record)
    };
    let dem_license = record("dem")?;
    let osm_license = if osm.is_some() || a.has("--osm-licence") {
        Some(record("osm")?)
    } else {
        None
    };

    let mut params = json!({
        "dem": dem.display().to_string(),
        "path": into.display().to_string(),
        "id": id,
        "name": name,
        "dem_license": dem_license,
    });
    let mut map = params.as_object_mut();
    let mut put = |key: &str, value: Value| {
        if let Some(map) = map.as_mut() {
            map.insert(key.into(), value);
        }
    };
    if let Some(osm) = osm {
        put("osm", json!(osm.display().to_string()));
    }
    if let Some(record) = osm_license {
        put("osm_license", record);
    }
    if let Some(world) = a.value("--world")? {
        put("world", json!(world));
    }
    if let Some(size) = cell {
        put("cell_size_m", json!(size));
    }
    if let Some(window) = window {
        put("window_m", json!(window));
    }
    if let Some(height) = building_height {
        put("building_height_m", json!(height));
    }
    if let Some(origin) = origin {
        put("origin_lon_lat", json!(origin));
    }
    if let Some(origin) = origin_utm {
        put("origin_easting_northing", json!(origin));
    }
    if !road_widths.is_empty() {
        put("road_widths_m", Value::Object(road_widths));
    }
    if !layers.is_empty() {
        put("layers", Value::Object(layers));
    }
    let mut answer = exec(&mut host, "geodata.import", &params)?;
    if let Some(map) = answer.as_object_mut() {
        map.insert("seconds".into(), json!(started.elapsed().as_secs_f64()));
    }
    print_json(&answer)
}

/// The deepest folder that holds every path (the folder itself when it is one of them).
fn common_folder(paths: &[PathBuf]) -> PathBuf {
    let mut root: PathBuf = paths
        .first()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."));
    while !paths.iter().all(|p| p.starts_with(&root)) {
        // Up one folder, until the root of the file system.
        if !root.pop() {
            break;
        }
    }
    root
}

/// `project query DIR SQL [--limit N]`.
fn query(raw: &[String]) -> Res {
    let a = Args::parse(raw, &["--limit"], &[])?;
    if a.help() {
        return print(help::PROJECT);
    }
    let (Some(dir), Some(sql)) = (a.positionals.first(), a.positionals.get(1)) else {
        return Err(CliError::Usage(
            "give the project folder and one SELECT: project query DIR \"SELECT ...\"".into(),
        ));
    };
    if a.positionals.len() > 2 {
        return Err(CliError::Usage(
            "give the SQL as one argument, in quotes".into(),
        ));
    }
    let parent = folder(&absolute(dir)?);
    let mut host = host(Some(parent.clone()), Some(parent));
    exec(
        &mut host,
        "project.open",
        &json!({"path": absolute(dir)?.display().to_string()}),
    )?;
    let mut params = json!({"sql": sql});
    if let Some(limit) = a.value("--limit")? {
        let limit: u64 = limit.parse().map_err(|_| {
            CliError::Usage(format!(
                "`--limit {limit}` must be a whole number from 1 to 1000"
            ))
        })?;
        if let Some(map) = params.as_object_mut() {
            map.insert("limit".into(), json!(limit));
        }
    }
    print_json(&exec(&mut host, "project.query", &params)?)
}

/// `project bake SCRIPT --into DIR [--cell-size-m M] [--id ID --name NAME --world W]`.
///
/// Runs the script (the JSON list of steps `run --script` takes, read one step at a time) and
/// saves the result as a project of cells in one step: a new project DIR (which needs `--id`)
/// made after every step succeeded, or an existing one where the bake replaces only what a
/// script owns (recorded in `worlds/<world>/bake.json`): the layers its steps add entities to,
/// the prefabs its steps make and the terrain edits it added, so hand edits in other layers and
/// hand prefabs survive. A prefab the previous bake made is made again by replacing it; one the
/// script no longer makes is removed when nothing places it. Nothing is written while a step
/// can still fail.
fn bake(raw: &[String]) -> Res {
    let a = Args::parse(
        raw,
        &["--into", "--cell-size-m", "--id", "--name", "--world"],
        &[],
    )?;
    if a.help() {
        return print(help::PROJECT);
    }
    let script = absolute(a.required_file("the script FILE to bake")?)?;
    let script = script.display().to_string();
    let into = absolute(
        a.value("--into")?
            .ok_or_else(|| CliError::Usage("give the project folder with --into DIR".into()))?,
    )?;
    let cell = match a.value("--cell-size-m")? {
        Some(text) => text.parse::<f64>().map_err(|_| {
            CliError::Usage(format!(
                "`--cell-size-m {text}`: the side of a cell in metres, 16 to 16384 (512 is usual)"
            ))
        })?,
        None => DEFAULT_CELL_SIZE_M,
    };
    let (id, name, world) = (a.value("--id")?, a.value("--name")?, a.value("--world")?);
    if into.exists() && !into.is_dir() {
        return Err(CliError::Failed(format!(
            "`{}` is not a folder",
            into.display()
        )));
    }
    let exists = into.join("pack.json").is_file();
    if !exists && id.is_none() {
        return Err(CliError::Usage(format!(
            "`{}` does not exist yet: give the pack's id with --id ID to make the project there",
            into.display()
        )));
    }
    let parent = folder(&into);
    let mut host = host(Some(parent.clone()), Some(parent));
    let started = Instant::now();

    // What the script owns: every layer a step names (the default layer is added below), and
    // every prefab a step makes.
    let mut owned = BTreeSet::new();
    let mut made = BTreeSet::new();
    let mut reader = Script::open(&script)?;
    while let Some((_, _, step)) = reader.next_step()? {
        if let Some(layer) = step.params.get("layer").and_then(Value::as_str) {
            owned.insert(layer.to_string());
        }
        if step.id == "prefab.add"
            && let Some(id) = step.params.get("id").and_then(Value::as_str)
        {
            made.insert(id.to_string());
        }
    }
    drop(reader);

    let mut world_name = String::new();
    let mut before = 0usize;
    let mut record_path = None;
    // What the last bake left, when there was one.
    let mut previous: Option<BakeRecord> = None;
    // Where commands that name no layer put their entities: a new project's default layer is
    // `main`.
    let mut default_layer = "main".to_string();
    if exists {
        let mut params = json!({"path": into.display().to_string()});
        if let (Some(world), Some(map)) = (world, params.as_object_mut()) {
            map.insert("world".into(), json!(world));
        }
        let opened = exec(&mut host, "project.open", &params)?;
        world_name = text_of(&opened, "world", "project.open")?;
        let info = exec(&mut host, "project.info", &json!({}))?;
        default_layer = text_of(&info, "default_layer", "project.info")?;
        // What the last bake left: its layers are owned too, its prefabs are its own, and its
        // terrain edits go first.
        record_path = Some(BakeRecord::path(&into.join("worlds").join(&world_name)));
        previous = match record_path.as_deref().filter(|p| p.is_file()) {
            Some(path) => {
                let text = std::fs::read(path).map_err(|e| {
                    CliError::Failed(format!("cannot read `{}`: {e}", path.display()))
                })?;
                Some(BakeRecord::parse(&text).map_err(CliError::Failed)?)
            }
            None => None,
        };
        let edits_now = edit_count(&mut host)?;
        match &previous {
            Some(record) => {
                owned.extend(record.layers.iter().cloned());
                let [first, last] = record.terrain_edits;
                if edits_now != last {
                    return Err(CliError::Failed(format!(
                        "the project has {edits_now} terrain edits where the last bake left \
                         {last}: a re-run would stack its own edits on edits made since. \
                         Remove them with terrain.remove_edit, or bake into another folder"
                    )));
                }
                for index in (first..last).rev() {
                    exec(&mut host, "terrain.remove_edit", &json!({"index": index}))?;
                }
                before = first;
            }
            None => before = edits_now,
        }
        remove_owned(&mut host, &owned, &default_layer)?;
    }
    owned.insert(default_layer);
    // The prefabs of the last bake: the ones this script makes again are replaced while it
    // runs; the others are removed now, when nothing places them. A record of the first
    // format does not say which ones the last bake made: a bake could not run into a project
    // holding a prefab of an id it makes, so every one there that this script makes again is
    // taken as the last bake's (one made by hand since, with such an id, cannot be told apart).
    let mut replaced = BTreeSet::new();
    let mut unmade = Vec::new();
    match previous.as_ref().map(|record| record.prefabs.as_deref()) {
        Some(Some(prefabs)) => {
            for id in prefabs {
                if made.contains(id) {
                    replaced.insert(id.clone());
                } else {
                    unmade.push(id.as_str());
                }
            }
        }
        // A record of the first format: every prefab there that this script makes again.
        Some(None) => replaced.extend(made.iter().cloned()),
        None => {}
    }
    remove_unmade(&mut host, &unmade)?;

    // The script, one step at a time; a failing step names its line and leaves nothing written.
    let mut reader = Script::open(&script)?;
    let mut steps = 0usize;
    while let Some((index, line, step)) = reader.next_step()? {
        let instead = replacement(&host, &step, &mut replaced);
        let run = instead.as_ref().unwrap_or(&step);
        host.execute(&run.id, &run.params).map_err(|e| {
            CliError::Failed(format!("{script}:{line}: step {index} `{}`: {e}", step.id))
        })?;
        steps += 1;
        if steps.is_multiple_of(PROGRESS_EVERY)
            && let Err(e) = writeln!(std::io::stderr(), "gamecraft-cli: bake: {steps} steps")
        {
            return Err(CliError::Failed(format!("cannot write the progress: {e}")));
        }
    }
    drop(reader);
    // A prefab the script no longer makes may have been held until now by one it replaced.
    remove_unmade(&mut host, &unmade)?;
    let after = edit_count(&mut host)?;
    let entities = host.session().document().entity_count();

    let (written, removed, unchanged) = if exists {
        let saved = exec(&mut host, "project.save", &json!({"cell_size_m": cell}))?;
        (
            saved.get("written").cloned().unwrap_or(Value::Null),
            saved.get("removed").cloned().unwrap_or(Value::Null),
            saved.get("unchanged").cloned().unwrap_or(Value::Null),
        )
    } else {
        let world = world.unwrap_or("main");
        world_name = world.to_string();
        let id = id.unwrap_or_default();
        let params = json!({
            "path": into.display().to_string(),
            "id": id,
            "name": name.unwrap_or(id),
            "world": world,
            "cell_size_m": cell,
        });
        let created = exec(&mut host, "project.new", &params)?;
        let path = created.get("files").cloned().unwrap_or(Value::Null);
        (path, Value::Array(Vec::new()), Value::Bool(false))
    };

    // The record of what this bake owns, beside the world's world.json.
    let record = BakeRecord::new(
        owned.iter().cloned().collect(),
        made.iter().cloned().collect(),
        before,
        after,
    );
    let record_at =
        record_path.unwrap_or_else(|| BakeRecord::path(&into.join("worlds").join(&world_name)));
    std::fs::write(&record_at, record.to_text()).map_err(|e| {
        CliError::Failed(format!(
            "cannot write the bake record `{}`: {e}",
            record_at.display()
        ))
    })?;
    print_json(&json!({
        "path": into.display().to_string(),
        "world": world_name,
        "cell_size_m": cell,
        "steps": steps,
        "entities": entities,
        "layers": owned.iter().cloned().collect::<Vec<_>>(),
        "prefabs": made.iter().cloned().collect::<Vec<_>>(),
        "terrain_edits": [before, after],
        "written": written,
        "removed": removed,
        "unchanged": unchanged,
        "record": record_at.display().to_string(),
        "seconds": started.elapsed().as_secs_f64(),
    }))
}

/// A text field of a command's answer, or the error that it is missing.
fn text_of(answer: &Value, field: &str, command: &str) -> Result<String, CliError> {
    answer
        .get(field)
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| {
            CliError::Failed(format!(
                "{command} did not say `{field}`; the project cannot be baked into"
            ))
        })
}

/// How many terrain edits the world shown has.
fn edit_count(host: &mut gamecraft_automation::Host) -> Result<usize, CliError> {
    let edits = exec(host, "terrain.edits", &json!({}))?;
    Ok(edits
        .get("edits")
        .and_then(Value::as_array)
        .map_or(0, Vec::len))
}

/// Removes every entity of the owned layers (an entity that names no layer is in the
/// project's `default_layer`) with one command, so that the world is walked once, not once
/// per entity: a generated layer holds a hundred thousand.
fn remove_owned(
    host: &mut gamecraft_automation::Host,
    owned: &BTreeSet<String>,
    default_layer: &str,
) -> Result<(), CliError> {
    let ids: Vec<u64> = host
        .session()
        .document()
        .entities()
        .filter(|e| owned.contains(e.layer.as_deref().unwrap_or(default_layer)))
        .map(|e| e.id.0)
        .collect();
    if ids.is_empty() {
        return Ok(());
    }
    exec(host, "entity.remove_many", &json!({"ids": ids}))?;
    Ok(())
}

/// The step run in place of a `prefab.add` of the script when the last bake made that prefab
/// and it is still in the project: `prefab.set` with what the step says, its defaults filled
/// in (`name`, `components`, `children`), so the prefab is replaced as a whole and whatever was
/// placed from it follows, also in a layer the bake does not own. `None` for every other step:
/// a prefab the last bake did not make is not the bake's to replace, so `prefab.add` refuses it
/// as it does anywhere, and one the script adds a second time is refused too (its id leaves
/// `replaced` here).
fn replacement(
    host: &gamecraft_automation::Host,
    step: &Step,
    replaced: &mut BTreeSet<String>,
) -> Option<Step> {
    if step.id != "prefab.add" {
        return None;
    }
    let Value::Object(params) = &step.params else {
        return None;
    };
    let id = params.get("id")?.as_str()?;
    if !replaced.remove(id) || host.session().document().prefab(id).is_none() {
        return None;
    }
    let mut params = params.clone();
    for (key, default) in [
        ("name", json!("")),
        ("components", json!([])),
        ("children", json!([])),
    ] {
        if matches!(params.get(key), None | Some(Value::Null)) {
            params.insert(key.into(), default);
        }
    }
    Some(Step {
        id: "prefab.set".to_string(),
        params: Value::Object(params),
    })
}

/// Removes the prefabs the last bake made and this script no longer makes, when nothing
/// places them: no entity is placed from one and no prefab has it as a child. One that a hand
/// layer still places, or a prefab that stays, is kept, and is no longer the bake's. A prefab
/// may be held only by one that goes first, so the list is walked again while something was
/// removed.
fn remove_unmade(host: &mut gamecraft_automation::Host, unmade: &[&str]) -> Result<(), CliError> {
    let mut left: Vec<&str> = unmade.to_vec();
    while !left.is_empty() {
        // The ones nothing places now; the world is borrowed only inside this block.
        let free: Vec<&str> = {
            let world = host.session().document();
            let placed: BTreeSet<&str> = world
                .entities()
                .filter_map(|e| e.prefab.as_deref())
                .collect();
            let mut free = Vec::new();
            left.retain(|id| {
                if world.prefab(id).is_none() {
                    return false; // gone by hand
                }
                let child = world
                    .prefabs
                    .iter()
                    .any(|p| p.children.iter().any(|c| c.prefab.as_deref() == Some(*id)));
                if placed.contains(id) || child {
                    return true;
                }
                free.push(*id);
                false
            });
            free
        };
        if free.is_empty() {
            return Ok(());
        }
        for id in free {
            exec(host, "prefab.remove", &json!({"id": id}))?;
        }
    }
    Ok(())
}
