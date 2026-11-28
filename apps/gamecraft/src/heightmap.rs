//! The heightmap of a world shown without a project, as the browser loads it
//! ([`crate::web`]): the tiles the terrain names, kept beside the world file as a project
//! keeps them beside its world (`terrain/heightmap/`), each fetched once and decoded by the
//! reader of a native host ([`gamecraft_project::read_tiles`]), then handed to the world, so
//! the page has the ground the window has from a project and the simulation starts. How a
//! file is fetched is the caller's (the browser fetches over HTTP); the loading itself is
//! plain and is tested natively.

use gamecraft_world::{Heightmap, World};
use std::collections::BTreeMap;
use std::future::Future;

/// The folder of the world file at `url`, ending in `/` (nothing for a file in the page's
/// own folder): the tiles of its heightmap are fetched under it, at the paths a project has
/// under `worlds/<world>/` ([`gamecraft_project::tile_path`]).
pub fn world_folder(url: &str) -> String {
    url.rsplit_once('/')
        .map_or(String::new(), |(folder, _)| format!("{folder}/"))
}

/// What loading the heightmap gave ([`load`]).
#[derive(Debug, Default, PartialEq)]
pub struct Ground {
    /// The tiles handed to the world; 0 when the terrain names no heightmap or the tiles
    /// could not be had.
    pub tiles: usize,
    /// Why the world has no ground, as a sentence that names the tile's file: `None` when the
    /// terrain names no heightmap or when its samples were handed over.
    pub problem: Option<String>,
    /// Each tile that could not be fetched: its path beside the world file, and why.
    pub failed: Vec<(String, String)>,
}

/// Loads the heightmap the terrain of `world` names through `fetch`, which gives the bytes of
/// a tile's path beside the world file (`terrain/heightmap/tile_<tx>_<tz>.bin`; the caller
/// prefixes the folder they are served from) or says why it cannot, and hands the samples to
/// the world ([`World::set_heightmap`]): only what the document names is taken. A world whose
/// terrain names no heightmap, or that already holds its samples, fetches nothing. A tile
/// that cannot be fetched is in [`Ground::failed`], with its file. A tile that cannot be
/// fetched or read leaves the ground missing ([`Ground::problem`] says which file and what is
/// wrong with it): nothing panics and the world is as it was.
pub async fn load<F, Fut>(world: &mut World, mut fetch: F) -> Ground
where
    F: FnMut(String) -> Fut,
    Fut: Future<Output = Result<Vec<u8>, String>>,
{
    let Some(terrain) = world.terrain.as_ref().filter(|t| t.needs_samples()) else {
        return Ground::default();
    };
    let gamecraft_world::TerrainSource::Heightmap { cols, rows, .. } = &terrain.source else {
        return Ground::default();
    };
    let (tx, tz) = Heightmap::tiles_of(*cols, *rows);
    // Every tile is fetched first (a fetch is awaited; the reader asks for a tile's bytes
    // without awaiting), row-major from (0, 0); then all of them go through the one reader.
    let mut fetched: BTreeMap<(i32, i32), Result<Vec<u8>, String>> = BTreeMap::new();
    let mut failed = Vec::new();
    for tz_i in 0..tz {
        for tx_i in 0..tx {
            let place = (tx_i as i32, tz_i as i32);
            let file = gamecraft_project::tile_path(place.0, place.1);
            let got = fetch(file.clone()).await;
            if let Err(why) = &got {
                failed.push((file, why.clone()));
            }
            fetched.insert(place, got);
        }
    }
    let mut ground = Ground {
        tiles: 0,
        problem: None,
        failed,
    };
    let read = gamecraft_project::read_tiles(terrain, |place| {
        fetched.get(&place).cloned().unwrap_or_else(|| {
            Err(format!(
                "tile ({}, {}) ({}) was not fetched",
                place.0,
                place.1,
                gamecraft_project::tile_file_name(place.0, place.1)
            ))
        })
    });
    let map = match read {
        Ok(map) => map,
        Err(why) => {
            ground.problem = Some(why);
            return ground;
        }
    };
    ground.tiles = map.tiles().len();
    if let Err(e) = world.set_heightmap(map) {
        ground.tiles = 0;
        ground.problem = Some(e.to_string());
    }
    ground
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::Game;
    use gamecraft_world::{Terrain, TerrainSource};
    use serde_json::json;
    use std::cell::RefCell;
    use std::rc::Rc;

    /// The samples of the test's heightmap at `(c, r)`: a 257 x 129 map on 1024 m, so its
    /// nodes are 4 m apart along x and 8 m along z, and every node is a node of the field
    /// (cells of 2 m): the ground asked at a node is that sample.
    const COLS: u32 = 257;
    const ROWS: u32 = 129;

    /// The sample `(c, r)` as the field stores it: an `f32` (the heightmap's own precision).
    fn sample(c: u32, r: u32) -> f64 {
        f64::from(((c * 7 + r * 3) as f64 / 10.0 - 20.0) as f32)
    }

    fn x(c: u32) -> f64 {
        -512.0 + 4.0 * f64::from(c)
    }

    fn z(r: u32) -> f64 {
        -512.0 + 8.0 * f64::from(r)
    }

    /// A world whose terrain names the heightmap `map` and holds no samples yet, as a world
    /// file read by the page is.
    fn naming(map: &Heightmap) -> World {
        let mut world = World::new("Hill", 7);
        world.terrain = Some(Terrain::new(
            1024.0,
            2.0,
            TerrainSource::Heightmap {
                cols: map.cols(),
                rows: map.rows(),
                content: Heightmap::content_text(map.content_hash()),
                tiles: Heightmap::new(),
            },
        ));
        world
    }

    /// The folder beside the world file as a page serves it: which files were asked for.
    struct Server {
        files: BTreeMap<String, Vec<u8>>,
        asked: Vec<String>,
    }

    /// `fetch` for [`load`] over a [`Server`]: its file, or "answered 404 Not Found".
    fn fetch_from(
        server: Rc<RefCell<Server>>,
    ) -> impl FnMut(String) -> std::future::Ready<Result<Vec<u8>, String>> {
        move |file: String| {
            let answer = {
                let mut server = server.borrow_mut();
                server.asked.push(file.clone());
                server
                    .files
                    .get(&file)
                    .cloned()
                    .ok_or_else(|| format!("{file} answered 404 Not Found"))
            };
            std::future::ready(answer)
        }
    }

    /// A page serving the tiles of `map` beside the world file.
    fn serving(map: &Heightmap) -> Rc<RefCell<Server>> {
        let files = gamecraft_project::encode_tiles(map)
            .into_iter()
            .map(|((tx, tz), bytes)| (gamecraft_project::tile_path(tx, tz), bytes))
            .collect();
        Rc::new(RefCell::new(Server {
            files,
            asked: Vec::new(),
        }))
    }

    #[test]
    fn the_tiles_beside_the_world_file_become_the_ground_and_the_simulation_starts() {
        let map = Heightmap::from_samples(COLS, ROWS, sample).unwrap();
        let page = serving(&map);
        let mut world = naming(&map);
        assert!(
            world.heightmap().is_some_and(Heightmap::is_empty),
            "a file never keeps the samples"
        );
        let ground = pollster::block_on(load(&mut world, fetch_from(page.clone())));
        assert_eq!(
            ground,
            Ground {
                tiles: 2,
                problem: None,
                failed: Vec::new(),
            }
        );
        // Asked for by their paths beside the world file, row-major from (0, 0), each once.
        assert_eq!(
            page.borrow().asked,
            [
                "terrain/heightmap/tile_0_0.bin",
                "terrain/heightmap/tile_1_0.bin"
            ]
            .map(String::from)
        );
        // The samples the document names, exactly.
        let given = world.heightmap().expect("the samples").clone();
        assert_eq!(given.content_hash(), map.content_hash());
        // The window starts the simulation on them, and the ground is the heightmap's.
        let mut game = Game::new(world);
        assert!(
            game.session().live().is_some(),
            "sim.start ran; the window told: {:?}",
            game.take_notices()
        );
        let ground_at = |game: &mut Game, c: u32, r: u32| {
            game.session_mut()
                .run("query.ground_height", &json!({"x": x(c), "z": z(r)}))
                .unwrap()["height_m"]
                .as_f64()
                .unwrap()
        };
        for (c, r) in [(0, 0), (256, 0), (0, 128), (256, 128), (73, 101), (128, 1)] {
            assert_eq!(ground_at(&mut game, c, r), sample(c, r), "node ({c}, {r})");
        }
    }

    #[test]
    fn the_tiles_of_a_world_file_are_asked_for_under_its_folder() {
        // What the page asks for, relative to where it is served: the world file's folder,
        // then the tile's path as a project has it under its world's folder (what [`load`]
        // names a tile by), nothing doubled.
        let asked = |world: &str, tx: i32, tz: i32| {
            format!(
                "{}{}",
                world_folder(world),
                gamecraft_project::tile_path(tx, tz)
            )
        };
        assert_eq!(
            asked("skirmish.gamecraft", 0, 0),
            "terrain/heightmap/tile_0_0.bin"
        );
        assert_eq!(
            asked("builds/x/skirmish.gamecraft", 1, 0),
            "builds/x/terrain/heightmap/tile_1_0.bin"
        );
        assert_eq!(
            asked("/x/y/skirmish.gamecraft", 0, 1),
            "/x/y/terrain/heightmap/tile_0_1.bin"
        );
    }

    #[test]
    fn a_world_that_already_has_its_ground_or_names_none_fetches_nothing() {
        let map = Heightmap::from_samples(COLS, ROWS, sample).unwrap();
        let page = serving(&map);
        // A terrain of another kind.
        let mut world = World::new("Plain", 1);
        world.terrain = Some(Terrain::new(
            64.0,
            1.0,
            TerrainSource::Flat { height_m: 2.0 },
        ));
        let ground = pollster::block_on(load(&mut world, fetch_from(page.clone())));
        assert_eq!(ground, Ground::default());
        // A heightmap whose samples were handed over already.
        let mut world = naming(&map);
        world.set_heightmap(map.clone()).unwrap();
        let ground = pollster::block_on(load(&mut world, fetch_from(page.clone())));
        assert_eq!(ground, Ground::default());
        assert!(world.heightmap().is_some_and(|m| !m.is_empty()));
        assert!(page.borrow().asked.is_empty(), "nothing was fetched");
    }

    #[test]
    fn a_tile_that_cannot_be_had_leaves_the_ground_missing_and_names_the_file() {
        let map = Heightmap::from_samples(COLS, ROWS, sample).unwrap();
        // Not served: said with its file, and the world is as it was, so the simulation does
        // not start on it. The other tile was asked for too.
        let mut world = naming(&map);
        let page = serving(&map);
        page.borrow_mut()
            .files
            .remove("terrain/heightmap/tile_1_0.bin");
        let ground = pollster::block_on(load(&mut world, fetch_from(page.clone())));
        assert_eq!(
            ground.failed,
            [(
                "terrain/heightmap/tile_1_0.bin".to_string(),
                "terrain/heightmap/tile_1_0.bin answered 404 Not Found".to_string(),
            )]
        );
        assert_eq!(
            ground.problem.as_deref(),
            Some("terrain/heightmap/tile_1_0.bin answered 404 Not Found")
        );
        assert_eq!(ground.tiles, 0);
        assert_eq!(
            page.borrow().asked,
            [
                "terrain/heightmap/tile_0_0.bin",
                "terrain/heightmap/tile_1_0.bin"
            ]
            .map(String::from)
        );
        assert!(world.heightmap().is_some_and(Heightmap::is_empty));
        let game = Game::new(world);
        assert!(game.session().live().is_none(), "no ground, no simulation");

        // Served, but not a tile: the same, naming the file.
        let mut world = naming(&map);
        let page = serving(&map);
        page.borrow_mut().files.insert(
            "terrain/heightmap/tile_1_0.bin".to_string(),
            b"not a tile".to_vec(),
        );
        let ground = pollster::block_on(load(&mut world, fetch_from(page)));
        assert!(ground.failed.is_empty(), "{:?}", ground.failed);
        assert_eq!(ground.tiles, 0);
        let problem = ground.problem.expect("the ground is missing");
        assert!(
            problem.starts_with("tile (1, 0) (`tile_1_0.bin`): ") && problem.contains("GCHEIGHT1"),
            "{problem}"
        );
        assert!(world.heightmap().is_some_and(Heightmap::is_empty));
    }

    /// A folder of its own under the system's temporary folder, removed when dropped.
    struct Folder(std::path::PathBuf);

    impl Folder {
        fn new(tag: &str) -> Folder {
            let path = std::env::temp_dir().join(format!(
                "gamecraft-window-heightmap-{tag}-{}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Folder(path)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A world file naming the heightmap `map`, its tiles beside it as an export with its
    /// assets leaves them.
    fn exported(tag: &str, map: &Heightmap) -> Folder {
        let folder = Folder::new(tag);
        std::fs::write(
            folder.0.join("map.gamecraft"),
            naming(map).to_json().unwrap(),
        )
        .unwrap();
        let tiles = folder.0.join(gamecraft_project::TILES_DIR);
        std::fs::create_dir_all(&tiles).unwrap();
        for ((tx, tz), bytes) in gamecraft_project::encode_tiles(map) {
            std::fs::write(tiles.join(gamecraft_project::tile_file_name(tx, tz)), bytes).unwrap();
        }
        folder
    }

    /// The window over a world file (`gamecraft FILE`, which opens through `file.open`): the
    /// tiles beside the file are its ground and the simulation starts on them; without them
    /// the world opens, the simulation does not start, and the console says which tile is
    /// missing.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn the_window_opens_a_world_file_on_the_tiles_beside_it() {
        use crate::game::{Game, Start};
        let map = Heightmap::from_samples(COLS, ROWS, sample).unwrap();
        let export = exported("window", &map);
        let mut game =
            Game::from_world_file(&export.0.join("map.gamecraft"), None, &Start::default())
                .unwrap();
        assert!(
            game.session().live().is_some(),
            "sim.start ran; the window told: {:?}",
            game.take_notices()
        );
        assert!(game.take_notices().is_empty());
        for (c, r) in [(0u32, 0u32), (256, 0), (73, 101), (256, 128)] {
            let ground = game
                .session_mut()
                .run("query.ground_height", &json!({"x": x(c), "z": z(r)}))
                .unwrap()["height_m"]
                .as_f64()
                .unwrap();
            assert_eq!(ground, sample(c, r), "node ({c}, {r})");
        }

        // Without the tiles beside the file: the world is shown, nothing plays, and the
        // missing tile is told with the reason there is no simulation.
        std::fs::remove_dir_all(export.0.join("terrain")).unwrap();
        let mut game =
            Game::from_world_file(&export.0.join("map.gamecraft"), None, &Start::default())
                .unwrap();
        assert!(game.session().live().is_none(), "no ground, no simulation");
        let lines = game.take_notices();
        assert!(
            lines.iter().any(|l| l.starts_with(
                "The ground of this world is missing: tile (0, 0) (`tile_0_0.bin`): "
            )),
            "{lines:?}"
        );
        assert!(
            lines.iter().any(|l| l.contains("heightmap has no samples")),
            "{lines:?}"
        );
    }
}
