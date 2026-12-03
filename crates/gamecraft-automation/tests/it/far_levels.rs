//! The cooked far levels of a project as the host speaks of them: `project.open` says where
//! they are kept, whether this host keeps them and how many files there are, and the host
//! tells its pictures the folder before a picture, as it hands over the model files.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{PNG_1X1, TempDir, host_in, ok};
use gamecraft_automation::{Access, Host, Pictures, RenderRequest, Rendered};
use gamecraft_engine::example_world;
use gamecraft_world::{HeightField, World};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// A host that may read in `dir` and write nothing, as a window's automation does.
fn reader_in(dir: &TempDir, beside: bool) -> Host {
    Host::new(
        example_world(),
        Access {
            read_root: Some(dir.path().to_path_buf()),
            write_root: None,
            max_world_bytes: None,
            cache_beside_files: beside,
        },
    )
}

/// What a fake renderer was told of the cooked far levels: the folder and whether it may
/// write there.
type Given = Rc<RefCell<Vec<(Option<PathBuf>, bool)>>>;

/// A fake renderer that remembers the folder of cooked far levels it was last given.
struct FolderPictures {
    given: Given,
}

impl Pictures for FolderPictures {
    fn render(
        &mut self,
        _world: &World,
        _heights: Option<&HeightField>,
        _view_revision: u64,
        _request: &RenderRequest,
    ) -> Result<Rendered, String> {
        Ok(Rendered {
            png: PNG_1X1.to_vec(),
            info: json!({"renderer": "fake"}),
        })
    }

    fn set_far_level_cache(&mut self, cache: Option<&Path>, writable: bool) {
        self.given
            .borrow_mut()
            .push((cache.map(Path::to_path_buf), writable));
    }
}

#[test]
fn opening_a_project_says_where_its_far_levels_are_kept() {
    let dir = TempDir::new("far-levels-open");
    let mut h = host_in(&dir);
    ok(
        &mut h,
        "project.new",
        json!({"path": "game", "id": "game", "name": "Game", "world": "village"}),
    );
    let opened = ok(&mut h, "project.open", json!({"path": "game"}));
    let cache = dir.path().join("game/worlds/village/far-levels/cache");
    assert_eq!(
        opened["far_levels"],
        json!({"cache": cache.display().to_string(), "writable": true, "files": 0}),
        "{opened}"
    );
    assert_eq!(
        h.far_level_cache(),
        Some((cache.clone(), true)),
        "for a window that draws for itself"
    );
    // A file kept by a picture is counted at the next open.
    std::fs::create_dir_all(&cache).unwrap();
    std::fs::write(cache.join("cell_0_0.bin"), b"GCFARLVL").unwrap();
    std::fs::write(cache.join(".gitignore"), "*").unwrap();
    let opened = ok(&mut h, "project.open", json!({"path": "game"}));
    assert_eq!(
        opened["far_levels"]["files"], 1,
        "the .gitignore is no level: {opened}"
    );
    assert_eq!(
        opened["far_levels"]["cache"],
        json!(cache.display().to_string())
    );
    // A host that may write nothing there only reads; one that owns its files keeps them.
    let mut reader = reader_in(&dir, false);
    ok(&mut reader, "project.open", json!({"path": "game"}));
    assert_eq!(reader.far_level_cache(), Some((cache.clone(), false)));
    let mut owner = reader_in(&dir, true);
    let opened = ok(&mut owner, "project.open", json!({"path": "game"}));
    assert_eq!(opened["far_levels"]["writable"], true, "{opened}");
    assert_eq!(owner.far_level_cache(), Some((cache.clone(), true)));
    // Without an open project there is no folder.
    assert_eq!(host_in(&dir).far_level_cache(), None);
}

#[test]
fn the_host_tells_its_pictures_the_folder_before_a_picture() {
    let dir = TempDir::new("far-levels-pictures");
    let given = Rc::new(RefCell::new(Vec::new()));
    let mut h = host_in(&dir).with_pictures(Box::new(FolderPictures {
        given: Rc::clone(&given),
    }));
    // A picture of a world that is no project: no folder.
    ok(&mut h, "view.render", json!({"width": 16, "height": 16}));
    assert_eq!(*given.borrow(), vec![(None, false)]);
    ok(
        &mut h,
        "project.new",
        json!({"path": "game", "id": "game", "name": "Game", "world": "village"}),
    );
    let cache = dir.path().join("game/worlds/village/far-levels/cache");
    ok(&mut h, "view.render", json!({"width": 16, "height": 16}));
    assert_eq!(
        given.borrow().as_slice(),
        [(None, false), (Some(cache.clone()), true)],
        "the folder of the open project, which this host may write"
    );
    // Said again with every picture (as the model files are handed over again): a renderer
    // that opened since, or another project, gets the current one.
    ok(&mut h, "view.render", json!({"width": 16, "height": 16}));
    assert_eq!(given.borrow().len(), 3);
    let _: Value = ok(&mut h, "project.info", json!({}));
}
