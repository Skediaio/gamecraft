//! `asset.reimport`: the images a pack's models kept for their own (embedded in a `.glb`, in a
//! buffer file, as `data:` URIs, or as files beside a `.gltf`) go into the pack's texture
//! store, exactly as `asset.import` ([`crate::assets`]) puts them there for a new model
//! (`gamecraft_project::textures`): the same content hash, a licence record of its own per
//! texture with the model's licence, author and source, an image the pack has reused once its
//! file holds that very image, and any other bytes under that name refused. It is for the packs
//! from before the store existed.
//!
//! The run plans everything first and writes nothing until every model in scope was read: one
//! model that cannot be rewritten refuses the run. Then the files are written as a whole (each
//! first as a temporary file, all renamed once every one of them is there) and the files
//! removed. With `dry_run` nothing is written. The document does not change, and a model reads
//! the same after the run (the import checks it), so the bounds, the parts and the sockets the
//! session holds stay right: only the catalog is read again, through the licence gate.

use crate::assets::{Catalog, read_pack_file};
use crate::commands::{host_spec, strip_owner};
use crate::fields::{Fields, shorten};
use crate::host::Host;
use crate::projects;
use gamecraft_engine::{CommandSpec, ParamType as T, param};
use gamecraft_project::model::{folder_of, resolve_uri};
use gamecraft_project::textures::{self, Imported, is_texture};
use gamecraft_project::{ASSETS_DIR, AssetRecord, PackAsset, record_path};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

/// The spec of this module.
pub(crate) fn specs() -> Vec<CommandSpec> {
    vec![host_spec(
        "asset.reimport",
        "Reimport Assets",
        "Takes the images the pack's models kept for their own into the pack's texture store \
         (assets/textures/<content-hash>.<png | jpg>), as asset.import does for a new model: \
         for the model `path`, or for every .glb and .gltf model of the pack whose assets are \
         open (the open project's root pack, or the pack of the open world file). Each image \
         is stored once under its content hash, with a licence record of its own (the model's \
         licence, author and source); an image the pack has is reused when its file holds that \
         image, and any other bytes under that name are an error. The models are rewritten in \
         place to refer to the store and draw exactly as before; a model whose images are in \
         the store already, or that has none, is left byte for byte. An image file beside a \
         .gltf that no model reads any more is removed (its bytes are in the store; one with a \
         record of its own, or one another model still reads, stays). Every model is read \
         before anything is written: one that cannot be rewritten refuses the run and nothing \
         changes. With dry_run the answer says what would be written, removed and saved, and \
         nothing changes. The document does not change. Needs the pack folder inside the write \
         root.",
        vec![
            param(
                "path",
                T::String,
                "One model of the pack, by its path inside assets/ (models/crate.glb); left \
                 out, every .glb and .gltf model of the pack.",
            ),
            param(
                "dry_run",
                T::Boolean,
                "Answer what would be written and removed, and change nothing.",
            )
            .default(json!(false)),
        ],
        "{pack, dry_run, models: [{path, changed, reason, bytes_before, bytes_after, textures: \
         [{path, bytes, stored, record}], files, removed}], textures: [{path, bytes, stored, \
         record}], files: [paths written], removed: [paths deleted], bytes_before, \
         bytes_after, bytes_saved}",
        json!({"dry_run": true}),
    )]
}

/// A texture the run met.
#[derive(Clone)]
struct Met {
    /// Its path inside `assets/` (`textures/<name>`).
    path: String,
    /// Whether this run stores it (`false`: the pack has it, or an earlier model of the run
    /// stored it).
    stored: bool,
    /// Its size in bytes.
    bytes: usize,
    /// The path inside the pack of its licence record.
    record: String,
}

/// What the run does with one model of the pack.
struct Model {
    /// Its path inside `assets/`.
    path: String,
    /// Why it is left as it is; `None` when it is rewritten.
    unchanged: Option<&'static str>,
    /// Its own files before: itself and the buffer files the run rewrites.
    before: u64,
    /// The same after.
    after: u64,
    /// Its images, each once, in the order of its `images`.
    textures: Vec<Met>,
    /// What the run writes for it: the new textures and their records, a rewritten buffer
    /// file, the model.
    written: Vec<String>,
    /// The image files beside it that the run removes.
    removed: Vec<String>,
}

/// The whole run, planned before anything is written.
struct Plan {
    pack: String,
    models: Vec<Model>,
    /// Every texture met, once, in the order met.
    textures: Vec<Met>,
    /// The files to write, in order: the path inside the pack and the bytes.
    writes: Vec<(String, Vec<u8>)>,
    /// The files to delete, inside the pack.
    removes: Vec<String>,
    /// The bytes on disk before the run, over what changes: the rewritten models' own files,
    /// the files removed.
    before: u64,
    /// The same after: the rewritten models' own files, the new textures and their records.
    after: u64,
}

/// The error of a model the run cannot take: the run stops, and nothing is written.
fn refuses(relative: &str, e: String) -> String {
    format!("`{relative}` cannot be reimported: {e}; nothing is written")
}

/// The error for a `path` that names no model of the open pack.
fn not_a_model(path: &str, why: &str) -> String {
    format!(
        "`path` {:?} {why}; give the path of a model inside assets/, as asset.list lists it \
         (\"models/crate.glb\")",
        shorten(path)
    )
}

/// Plans the reimport of `scope` (models of the pack in `dir`, in path order) as the host's
/// catalog `open` knows the pack: reads every model and the store, writes nothing. An error
/// names the model and says that nothing is written.
fn plan(
    dir: &Path,
    pack: &str,
    scope: &[(String, PackAsset)],
    open: &Catalog,
) -> Result<Plan, String> {
    let mut plan = Plan {
        pack: pack.to_string(),
        models: Vec::with_capacity(scope.len()),
        textures: Vec::new(),
        writes: Vec::new(),
        removes: Vec::new(),
        before: 0,
        after: 0,
    };
    // The textures this run stores, by their file in the pack (a later model that meets the
    // same image reuses them); the rewritten models and the files they keep; the image files
    // beside a rewritten model, with the models that named them.
    let mut stored: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut kept: BTreeSet<String> = BTreeSet::new();
    let mut beside: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    let size = |inside: &str| fs::metadata(dir.join(inside)).map_or(0, |m| m.len());
    for (path, asset) in scope {
        let relative = format!("{ASSETS_DIR}/{path}");
        let bytes = read_pack_file(dir, &relative).map_err(|e| refuses(&relative, e))?;
        let own = bytes.len() as u64;
        if !textures::has_embedded_images(&bytes, path).map_err(|e| refuses(&relative, e))? {
            plan.models.push(Model {
                path: path.clone(),
                unchanged: Some("its images are textures of the store already, or it has none"),
                before: own,
                after: own,
                textures: Vec::new(),
                written: Vec::new(),
                removed: Vec::new(),
            });
            continue;
        }
        let index = plan.models.len();
        let sources = textures::image_sources(&bytes, path).map_err(|e| refuses(&relative, e))?;
        let folder = folder_of(path);
        let resource = |r: &str| {
            resolve_uri(folder, r)
                .ok()
                .and_then(|inside| read_pack_file(dir, &format!("{ASSETS_DIR}/{inside}")).ok())
        };
        let Imported {
            model,
            textures,
            files,
            ..
        } = textures::import(&bytes, &resource, path).map_err(|e| refuses(&relative, e))?;
        // The record of a texture this run stores: as asset.import writes it for a model
        // imported without `textures`, the model's licence, author and source.
        let record = AssetRecord {
            gamecraft_asset_record: gamecraft_project::RECORD_VERSION,
            license: asset.record.license.clone(),
            author: asset.record.author.clone(),
            source_url: asset.record.source_url.clone(),
            title: None,
            changes: None,
            copyright: None,
        };
        record.validate().map_err(|e| {
            refuses(
                &relative,
                format!("the record of the model cannot be a texture's: {e}"),
            )
        })?;
        let mut written: Vec<String> = Vec::new();
        let mut met: Vec<Met> = Vec::with_capacity(textures.len());
        for texture in &textures {
            let file = format!("{ASSETS_DIR}/{}", texture.path);
            let record_file = record_path(&texture.path);
            let is_new = match stored.get(&file) {
                // The same image, stored by an earlier model of this run.
                Some(earlier) if *earlier == texture.bytes => false,
                // Another image with the same content hash: refused, as a file of the store
                // that holds other bytes is.
                Some(_) => {
                    return Err(format!(
                        "the image `{}` of `{relative}` has the content hash of another image \
                         this run stores; nothing is written",
                        texture.path
                    ));
                }
                None => {
                    if dir.join(&file).exists() {
                        let existing = read_pack_file(dir, &file)
                            .map_err(|e| format!("{e}; nothing is written"))?;
                        if existing != texture.bytes {
                            return Err(format!(
                                "`{file}` exists already in the pack's texture store but holds \
                                 other bytes than the image of `{relative}` it is named after (it \
                                 was replaced or renamed by hand): remove it and its record, then \
                                 reimport again; nothing is written"
                            ));
                        }
                        if !dir.join(&record_file).exists() {
                            return Err(format!(
                                "`{file}` exists already in the pack's texture store without its \
                                 licence record `{record_file}`; add it, then reimport again; \
                                 nothing is written"
                            ));
                        }
                        false
                    } else {
                        if dir.join(&record_file).exists() {
                            return Err(format!(
                                "`{record_file}` is the record of `{file}`, which does not exist; \
                                 remove the record, then reimport again; nothing is written"
                            ));
                        }
                        let text = record.to_text();
                        plan.after = plan
                            .after
                            .saturating_add((texture.bytes.len() + text.len()) as u64);
                        stored.insert(file.clone(), texture.bytes.clone());
                        plan.writes.push((file.clone(), texture.bytes.clone()));
                        plan.writes.push((record_file.clone(), text.into_bytes()));
                        true
                    }
                }
            };
            let row = Met {
                path: texture.path.clone(),
                stored: is_new,
                bytes: texture.bytes.len(),
                record: record_file.clone(),
            };
            if is_new {
                written.push(file.clone());
                written.push(record_file);
            }
            if !plan.textures.iter().any(|t| t.path == row.path) {
                plan.textures.push(row.clone());
            }
            met.push(row);
        }
        // The model's own files: itself, and the buffer files the import rebuilt (one that
        // lost nothing is left as it is on disk).
        let mut before = own;
        let mut after = model.len() as u64;
        for file in &files {
            if let Some(data) = &file.bytes {
                let target = format!("{ASSETS_DIR}/{}", file.path);
                before = before.saturating_add(size(&target));
                after = after.saturating_add(data.len() as u64);
                plan.writes.push((target.clone(), data.clone()));
                written.push(target);
            }
            kept.insert(file.path.clone());
        }
        plan.writes.push((relative.clone(), model));
        written.push(relative.clone());
        kept.insert(path.clone());
        plan.before = plan.before.saturating_add(before);
        plan.after = plan.after.saturating_add(after);
        for source in sources.into_iter().flatten() {
            if !is_texture(&source) {
                beside.entry(source).or_default().push(index);
            }
        }
        plan.models.push(Model {
            path: path.clone(),
            unchanged: None,
            before,
            after,
            textures: met,
            written,
            removed: Vec::new(),
        });
    }
    for (inside, readers) in beside {
        // An image file beside a model stays when it is an asset of its own (a record of its
        // own) or when a model still reads it: one the run rewrites (a buffer file of it) or
        // one out of scope. Else nothing covers it and nothing reads it: the pack would not
        // open, so it goes; its bytes are in the store.
        let file = format!("{ASSETS_DIR}/{inside}");
        let still_read = kept.contains(&inside)
            || open
                .iter()
                .any(|(path, a)| !kept.contains(path) && a.asset.files.contains(&file));
        if still_read || open.contains_key(&inside) {
            continue;
        }
        plan.before = plan.before.saturating_add(size(&file));
        plan.removes.push(file.clone());
        for index in readers {
            if let Some(m) = plan.models.get_mut(index) {
                m.removed.push(file.clone());
            }
        }
    }
    Ok(plan)
}

impl Plan {
    /// The command's answer: the same for a dry run and for the run that did it.
    fn answer(&self, dry_run: bool) -> Value {
        let met = |t: &Met| json!({"path": t.path, "bytes": t.bytes, "stored": t.stored, "record": t.record});
        let models: Vec<Value> = self
            .models
            .iter()
            .map(|m| {
                json!({
                    "path": m.path,
                    "changed": m.unchanged.is_none(),
                    "reason": m.unchanged,
                    "bytes_before": m.before,
                    "bytes_after": m.after,
                    "textures": m.textures.iter().map(met).collect::<Vec<_>>(),
                    "files": m.written,
                    "removed": m.removed,
                })
            })
            .collect();
        json!({
            "pack": self.pack,
            "dry_run": dry_run,
            "models": models,
            "textures": self.textures.iter().map(met).collect::<Vec<_>>(),
            "files": self.writes.iter().map(|(file, _)| file).collect::<Vec<_>>(),
            "removed": self.removes,
            "bytes_before": self.before,
            "bytes_after": self.after,
            "bytes_saved": self.before as i64 - self.after as i64,
        })
    }
}

/// Writes every file of `writes` (its path inside the pack in `dir`, and its bytes) as a
/// whole: each first as a temporary file beside its target, and each renamed over its target
/// once all of them are written. A write that fails before the renames leaves every target as
/// it was and no temporary file behind (a rename that fails midway is an I/O error of the
/// disk: the targets renamed before it are the new files, the rest the old). A folder that
/// does not exist is made; one that is a link out of the pack refuses the write before
/// anything is written.
fn write_all(dir: &Path, writes: &[(String, Vec<u8>)]) -> Result<(), String> {
    let mut staged: Vec<(PathBuf, PathBuf)> = Vec::with_capacity(writes.len());
    let result = (|| -> Result<(), String> {
        for (index, (file, bytes)) in writes.iter().enumerate() {
            let target = dir.join(file);
            if let Some(parent) = target.parent() {
                let real = fs::create_dir_all(parent)
                    .and_then(|()| fs::canonicalize(parent))
                    .map_err(|e| {
                        format!(
                            "cannot create or use the folder `{}`: {e}",
                            parent.display()
                        )
                    })?;
                if !real.starts_with(dir) {
                    return Err(format!(
                        "`{}` is a link that leads out of the pack; nothing is written",
                        parent.display()
                    ));
                }
            }
            let name = target
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            let temp = target.with_file_name(format!(".{name}.{}.{index}.tmp", std::process::id()));
            fs::write(&temp, bytes)
                .map_err(|e| format!("cannot write `{}`: {e}", target.display()))?;
            staged.push((temp, target));
        }
        for (temp, target) in &staged {
            fs::rename(temp, target)
                .map_err(|e| format!("cannot write `{}`: {e}", target.display()))?;
        }
        Ok(())
    })();
    if result.is_err() {
        // What was not renamed over its target goes: a temporary file is not an asset.
        for (temp, _) in &staged {
            let _ = fs::remove_file(temp);
        }
    }
    result
}

impl Host {
    /// `asset.reimport`: [`plan`] over the models in scope, then (unless `dry_run`) the files
    /// written and removed, and the catalog read again from the files as they are now. The
    /// renderer is handed the rewritten models again: their files changed.
    pub(crate) fn asset_reimport(&mut self, p: &Fields) -> Result<Value, String> {
        let one = p.str("path").map_err(strip_owner)?.map(str::to_string);
        let dry_run = p.bool("dry_run").map_err(strip_owner)?.unwrap_or(false);
        let Some(dir) = self.pack.clone() else {
            return Err(
                "no project is open and no world file found its pack; open one with \
                 project.open, or a world file inside a pack with file.open: a pack's models \
                 are reimported into its own store"
                    .into(),
            );
        };
        if !projects::writable(&self.access, &dir) {
            return Err(format!(
                "the pack folder `{}` is not inside the write root, so nothing in it can be \
                 reimported",
                dir.display()
            ));
        }
        let pack = match self.project.as_ref() {
            Some(o) => o.project.root().to_string(),
            None => self
                .assets
                .values()
                .find(|a| a.dir == dir)
                .map_or_else(String::new, |a| a.pack.clone()),
        };
        // The models in scope, in path order: the one `path` names, or every model of the pack.
        let mut scope: Vec<(String, PackAsset)> = Vec::new();
        match one.as_deref() {
            Some(path) => {
                let a = self
                    .assets
                    .get(path)
                    .ok_or_else(|| not_a_model(path, "is not an asset of the open pack"))?;
                if !a.asset.is_model() {
                    return Err(not_a_model(
                        path,
                        &format!(
                            "is not a model but a {}; asset.reimport takes a .glb or a .gltf",
                            a.asset.kind()
                        ),
                    ));
                }
                if a.dir != dir {
                    return Err(not_a_model(
                        path,
                        &format!(
                            "belongs to the pack `{}`, a dependency of `{pack}`; asset.reimport \
                             changes the models of the open pack only",
                            a.pack
                        ),
                    ));
                }
                scope.push((path.to_string(), a.asset.clone()));
            }
            None => scope.extend(
                self.assets
                    .iter()
                    .filter(|(_, a)| a.asset.is_model() && a.dir == dir)
                    .map(|(path, a)| (path.clone(), a.asset.clone())),
            ),
        }
        let run = plan(&dir, &pack, &scope, &self.assets)?;
        if dry_run {
            return Ok(run.answer(true));
        }
        write_all(&dir, &run.writes)?;
        let mut left: Vec<String> = Vec::new();
        for file in &run.removes {
            if let Err(e) = fs::remove_file(dir.join(file)) {
                left.push(format!("`{file}` ({e})"));
            }
        }
        if !left.is_empty() {
            return Err(format!(
                "the files are written, but an image file no model reads any more could not be \
                 removed, and the pack does not open while it has no record: {}; delete {} by \
                 hand",
                left.join(", "),
                if left.len() == 1 { "it" } else { "them" }
            ));
        }
        // The catalog from the files as they are now, through the licence gate: it says so
        // when the run left the pack in a state that does not open.
        let opened = projects::open_pack_assets(&self.access, &dir)
            .map_err(|e| format!("the files are written but the pack does not open: {e}"))?;
        self.controls.set_pack(opened.controls);
        self.assets = opened.catalog;
        self.sounds = Some(opened.sounds);
        for model in run.models.iter().filter(|m| m.unchanged.is_none()) {
            self.provided.remove(&model.path);
        }
        Ok(run.answer(false))
    }
}
