//! The cooked far levels of a project on disk (not in the browser):
//! `worlds/<world>/far-levels/cache/` in the root pack's folder, one file per far level (a
//! cell's, a block's of the horizon level; `gamecraft-render` has the format and the names),
//! with a `.gitignore` that keeps it out of git.
//!
//! Derived data, like the terrain tile cache beside it: the merged meshes of the far levels of
//! the world as it stands. The renderer asks for a level's file when it is about to merge the
//! level and hands over the bytes of one it merged; a file that is missing, stale or damaged
//! is merged again, and `gamecraft_render::WorldRenderer::far_level_cache_stats` says how many
//! were. Reading needs nothing but the read root the project was opened with. A file is kept
//! when the project's folder is inside the write root, or the host owns its files
//! (`Access::cache_beside_files`, the command line); deleting the folder loses nothing.

use crate::files::write_whole;
use std::fs;
use std::path::{Path, PathBuf};

/// The cache folder's name in a world of a project (beside `terrain/cache`, the tile cache).
pub const CACHE_DIR: &str = "far-levels/cache";

/// The largest file of a far level read or kept, bytes: a block of sixteen full cells holds far
/// less (a block of the play test's town is a few MB). A larger one is left alone: the level is
/// merged, never read into memory whole.
const MAX_FILE_BYTES: u64 = 1024 * 1024 * 1024;

/// The cache folder of `world` in the pack folder `dir`.
pub fn cache_dir(dir: &Path, world: &str) -> PathBuf {
    dir.join("worlds").join(world).join(CACHE_DIR)
}

/// Whether the cooked far levels of `dir`'s project are kept: the folder is inside the write
/// root, or the host owns its files.
pub(crate) fn may_write(access: &crate::host::Access, dir: &Path) -> bool {
    crate::projects::writable(access, dir) || access.cache_beside_files
}

/// The root pack's folder of a cache folder made by [`cache_dir`], resolved: four levels up.
fn pack_of(cache: &Path) -> Option<PathBuf> {
    fs::canonicalize(cache.ancestors().nth(4)?).ok()
}

/// The bytes of the file `name` of the cache folder `cache` ([`cache_dir`]): `None` when there
/// is none, when it is not a plain file inside the project's pack (a link out) or when it is
/// larger than a far level is read whole.
pub fn load(cache: &Path, name: &str) -> Option<Vec<u8>> {
    let pack = pack_of(cache)?;
    let real = fs::canonicalize(cache.join(name)).ok()?;
    let plain_file = fs::metadata(&real).is_ok_and(|m| m.is_file() && m.len() <= MAX_FILE_BYTES);
    if !plain_file || !real.starts_with(pack) {
        return None;
    }
    fs::read(real).ok()
}

/// Keeps `bytes` as the file `name` of the cache folder `cache` ([`cache_dir`]), whole (a
/// temporary file beside it and a rename), with the folder and its `.gitignore`. `Err` says why
/// and is never fatal: the level is merged again at the next open.
pub fn store(cache: &Path, name: &str, bytes: &[u8]) -> Result<(), String> {
    let Some(pack) = pack_of(cache) else {
        return Err(format!(
            "`{}` is not a world's cache folder of a project",
            cache.display()
        ));
    };
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(format!(
            "the file `{name}` is {} MB, more than a cooked far level is kept whole",
            crate::files::mb(bytes.len() as u64)
        ));
    }
    // The nearest folder of the path that exists, resolved, must be the pack's own: a cache
    // folder that is (or lies under) a link out of the project gets nothing, not even a folder.
    let mut existing = cache.to_path_buf();
    while !existing.exists() {
        let Some(parent) = existing.parent() else {
            return Err(format!(
                "`{}` is no folder of this machine",
                cache.display()
            ));
        };
        existing = parent.to_path_buf();
    }
    let real = fs::canonicalize(&existing)
        .map_err(|e| format!("cannot use the folder `{}`: {e}", existing.display()))?;
    if !real.starts_with(&pack) {
        return Err(format!(
            "`{}` is a link that leads out of the project; the far levels are not kept there",
            cache.display()
        ));
    }
    fs::create_dir_all(cache)
        .map_err(|e| format!("cannot create the folder `{}`: {e}", cache.display()))?;
    let real = fs::canonicalize(cache)
        .map_err(|e| format!("cannot use the folder `{}`: {e}", cache.display()))?;
    if !real.starts_with(&pack) {
        return Err(format!(
            "`{}` is a link that leads out of the project; the far levels are not kept there",
            cache.display()
        ));
    }
    let ignore = real.join(".gitignore");
    if !ignore.exists() {
        write_whole(
            &ignore,
            b"# The cooked far levels: derived data, merged again when missing or stale.\n*\n",
        )?;
    }
    let target = real.join(name);
    if fs::symlink_metadata(&target).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(format!(
            "`{}` is a link; the far level is not kept there",
            target.display()
        ));
    }
    write_whole(&target, bytes)
}

/// How many files the cache folder `cache` holds, for the answer of `project.open`.
pub(crate) fn files(cache: &Path) -> usize {
    fs::read_dir(cache)
        .map(|entries| {
            entries
                .flatten()
                .filter(|e| e.file_name().to_string_lossy().ends_with(".bin"))
                .count()
        })
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::Access;

    /// A temporary folder, removed when it goes.
    struct Temp(PathBuf);

    impl Temp {
        fn new(tag: &str) -> Temp {
            static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "gamecraft-far-cache-{tag}-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Temp(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_far_level_is_kept_whole_and_read_back_from_the_worlds_folder() {
        let dir = Temp::new("store");
        let pack = fs::canonicalize(dir.path()).unwrap();
        let cache = cache_dir(&pack, "main");
        assert_eq!(
            cache,
            pack.join("worlds")
                .join("main")
                .join("far-levels")
                .join("cache")
        );
        assert_eq!(load(&cache, "cell_0_0.bin"), None, "nothing yet");
        store(&cache, "cell_0_0.bin", b"GCFARLVL...").unwrap();
        assert_eq!(load(&cache, "cell_0_0.bin").unwrap(), b"GCFARLVL...");
        assert_eq!(files(&cache), 1);
        let ignore = fs::read_to_string(cache.join(".gitignore")).unwrap();
        assert_eq!(
            ignore,
            "# The cooked far levels: derived data, merged again when missing or stale.\n*\n"
        );
        // Over written whole: no temporary file is left beside it.
        store(&cache, "cell_0_0.bin", b"again").unwrap();
        assert_eq!(load(&cache, "cell_0_0.bin").unwrap(), b"again");
        let names: Vec<String> = fs::read_dir(&cache)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names.len(), 2, "{names:?}");
        // A missing file is nothing; so is a folder named like one.
        assert_eq!(load(&cache, "cell_1_0.bin"), None);
        assert_eq!(store(&cache, "cell_1_0.bin", b"x").unwrap(), ());
        fs::remove_file(cache.join("cell_1_0.bin")).unwrap();
        fs::create_dir(cache.join("cell_1_0.bin")).unwrap();
        assert_eq!(load(&cache, "cell_1_0.bin"), None, "a folder is no file");
    }

    #[test]
    fn the_cache_stays_inside_the_pack() {
        let dir = Temp::new("inside");
        let pack = fs::canonicalize(dir.path()).unwrap();
        let outside = Temp::new("outside");
        // A cache folder that is a link out of the pack: nothing is read from it or kept in it.
        let worlds = pack.join("worlds").join("main");
        fs::create_dir_all(&worlds).unwrap();
        std::os::unix::fs::symlink(outside.path(), worlds.join("far-levels")).unwrap();
        let cache = cache_dir(&pack, "main");
        let err = store(&cache, "cell_0_0.bin", b"x").unwrap_err();
        assert!(err.contains("link that leads out"), "{err}");
        assert!(!outside.path().join("far-levels").join("cache").exists());
        fs::write(outside.path().join("cell_9_9.bin"), b"elsewhere").unwrap();
        assert_eq!(load(&cache, "cell_9_9.bin"), None, "a link out is not read");
        assert!(
            !outside.path().join("cache").exists(),
            "nothing was made outside the pack"
        );
        // A file that is a link out of the pack is not read either.
        fs::remove_file(worlds.join("far-levels")).unwrap();
        let cache = cache_dir(&pack, "main");
        store(&cache, "cell_0_0.bin", b"inside").unwrap();
        std::os::unix::fs::symlink(
            outside.path().join("cell_9_9.bin"),
            cache.join("cell_1_1.bin"),
        )
        .unwrap();
        assert_eq!(load(&cache, "cell_1_1.bin"), None, "a link out is not read");
        assert_eq!(load(&cache, "cell_0_0.bin").unwrap(), b"inside");
        let err = store(&cache, "cell_1_1.bin", b"no").unwrap_err();
        assert!(err.contains("is a link"), "{err}");
        assert_eq!(
            fs::read(outside.path().join("cell_9_9.bin")).unwrap(),
            b"elsewhere",
            "the link's target is left as it was"
        );
    }

    #[test]
    fn the_far_levels_are_kept_where_the_host_may_write_or_owns_its_files() {
        let dir = Temp::new("write");
        let pack = fs::canonicalize(dir.path()).unwrap();
        let elsewhere = Temp::new("elsewhere");
        let access = |write_root: Option<&Path>, beside: bool| Access {
            read_root: Some(pack.clone()),
            write_root: write_root.map(Path::to_path_buf),
            max_world_bytes: None,
            cache_beside_files: beside,
        };
        assert!(may_write(&access(Some(&pack), false), &pack));
        assert!(
            may_write(&access(Some(dir.path()), false), &pack),
            "inside it"
        );
        assert!(!may_write(&access(Some(elsewhere.path()), false), &pack));
        assert!(
            !may_write(&access(None, false), &pack),
            "the window's own automation"
        );
        assert!(may_write(&access(None, true), &pack), "the command line");
        // The folder of a project is the root pack's, resolved.
        let cache = cache_dir(&pack, "village");
        store(&cache, "block_0_0.bin", b"block").unwrap();
        assert_eq!(files(&cache), 1);
        assert_eq!(files(&pack), 0, "a folder without the cache");
    }
}
