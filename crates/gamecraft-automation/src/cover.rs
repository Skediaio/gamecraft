//! What a window shows of a game while its project is read (`docs/design/hud.md`, *The window
//! opens first*): the pack's own loading screen, in its languages and fonts, under the world's
//! name. A handful of small files, read in a few milliseconds before the project itself.

use crate::host::Access;
use crate::projects::{What, read_packs};
use gamecraft_project::loading::Catalog;
use gamecraft_project::locale::Table;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Largest image a loading screen draws that is read for the cover, bytes; a larger one comes
/// with the project's own files.
const MAX_IMAGE_BYTES: u64 = 32 * 1024 * 1024;

/// The cover of a project, with the files its loading screen draws.
#[derive(Clone, Debug, Default)]
pub struct Cover {
    /// The name of the world that opens; `None` when nothing says.
    pub title: Option<String>,
    /// The packs' loading screens under the engine's own.
    pub loading: Catalog,
    /// The language files of the packs, in load order.
    pub locale: Vec<BTreeMap<String, Table>>,
    /// The interface's fonts, the body's and the titles', by their paths inside `assets/`.
    pub fonts: Option<(String, Option<String>)>,
    /// The files of those fonts and of the default loading screen's images, by their paths
    /// inside `assets/`.
    pub files: Vec<(String, Vec<u8>)>,
}

/// Reads the cover of the project in `dir`, inside the read root of `access`, for the world
/// `world` names (`None`: the one that opens). A file that cannot be read is left out: the
/// open of the project says what is wrong with it.
pub fn read(access: &Access, dir: &Path, world: Option<&str>) -> Result<Cover, String> {
    let dir = std::fs::canonicalize(dir)
        .map_err(|e| format!("the project {} cannot be opened: {e}", dir.display()))?;
    let read = read_packs(access, &dir, What::Cover, false)?;
    let small = gamecraft_project::cover::Cover::of(&read.root, &read.packs, world)
        .map_err(|e| e.to_string())?;
    let folder = |id: &String| {
        let source = read.packs.get(id)?;
        Some(PathBuf::from(&source.location).join(gamecraft_project::ASSETS_DIR))
    };
    let folders: Vec<PathBuf> = small.packs.iter().filter_map(folder).collect();
    let mut files = Vec::new();
    // A later pack's file is drawn over an earlier one's of the same path.
    for image in small.loading.chosen(None).images() {
        let found = folders
            .iter()
            .rev()
            .find_map(|assets| inside(assets, &image, MAX_IMAGE_BYTES));
        if let Some(bytes) = found {
            files.push((image, bytes));
        }
    }
    let mut fonts = None;
    if let Some((pack, spec)) = &small.fonts
        && let Some(assets) = folder(pack)
    {
        let mut font = |id: &str| {
            let (path, bytes) = ["ttf", "otf"].iter().find_map(|kind| {
                let path = format!("{}/{id}.{kind}", gamecraft_project::fonts::FONTS_DIR);
                let bytes = inside(&assets, &path, gamecraft_project::fonts::MAX_FONT_BYTES)?;
                gamecraft_project::fonts::check(&bytes).ok()?;
                Some((path, bytes))
            })?;
            files.push((path.clone(), bytes));
            Some(path)
        };
        if let Some(body) = font(&spec.body) {
            fonts = Some((body, spec.title.as_deref().and_then(&mut font)));
        }
    }
    Ok(Cover {
        title: small.title,
        loading: small.loading,
        locale: small.locale,
        fonts,
        files,
    })
}

/// The bytes of `path` inside the folder `assets`, when it is a file of at most `most` bytes
/// that lies there.
fn inside(assets: &Path, path: &str, most: u64) -> Option<Vec<u8>> {
    let assets = std::fs::canonicalize(assets).ok()?;
    let real = std::fs::canonicalize(assets.join(path)).ok()?;
    let meta = std::fs::metadata(&real).ok()?;
    if !real.starts_with(&assets) || !meta.is_file() || meta.len() > most {
        return None;
    }
    std::fs::read(&real).ok()
}
