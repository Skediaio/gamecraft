//! The heightmap of a world shown without a project, as the browser loads it
//! ([`crate::web`]): the tiles the terrain names, kept beside the world file as a project
//! keeps them beside its world (`terrain/heightmap/`), each fetched once and decoded by the
//! reader of a native host ([`gamecraft_project::read_tiles`]), then handed to the world, so
//! the page has the ground the window has from a project and the simulation starts. How a
//! file is fetched is the caller's (the browser fetches over HTTP, a few tiles in flight at a
//! time through [`crate::limited`]); the loading itself is plain and is tested natively.
//! Whatever order the answers come in, what is said of the tiles keeps their order.

use gamecraft_world::{Heightmap, World};
use std::collections::BTreeMap;
use std::future::Future;

/// How many tiles of a heightmap are in flight at once (asked for and not yet answered):
/// eight of them share a slow link where one after another waits for each, and the next
/// starts as one of them answers ([`crate::limited::map`]). A tile is about 66 KB; a
/// 1025 x 1025 map has 64 of them (8 by 8), 1153 x 1153 has 81.
pub const TILES_IN_FLIGHT: usize = 8;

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
/// terrain names no heightmap, or that already holds its samples, fetches nothing. The tiles
/// are asked for in their order, [`TILES_IN_FLIGHT`] at a time, and every one is asked for;
/// the answers may come in any order. A tile that cannot be fetched is in [`Ground::failed`]
/// with its file, in tile order. A tile that cannot be fetched or read leaves the ground
/// missing ([`Ground::problem`] says which file and what is wrong with it: the first bad tile
/// by tile order): nothing panics and the world is as it was.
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
    // Every tile is fetched first (the reader asks for a tile's bytes without awaiting):
    // row-major from (0, 0), a few in flight at a time, so each is asked for in tile order
    // and the answers come in whatever order the link gives. Then all of them go through
    // the one reader, which sees them in tile order.
    let places: Vec<(i32, i32)> = (0..tz)
        .flat_map(|tz_i| (0..tx).map(move |tx_i| (tx_i as i32, tz_i as i32)))
        .collect();
    crate::files_bar::expect(places.len());
    let answers = crate::limited::map(places.clone(), TILES_IN_FLIGHT, |place| {
        fetch(gamecraft_project::tile_path(place.0, place.1))
    })
    .await;
    let fetched: BTreeMap<(i32, i32), Result<Vec<u8>, String>> =
        places.iter().copied().zip(answers).collect();
    // Each tile that could not be fetched, with its file: in tile order, not arrival order.
    let failed = places
        .iter()
        .filter_map(|&place| {
            let why = fetched.get(&place)?.as_ref().err()?;
            Some((gamecraft_project::tile_path(place.0, place.1), why.clone()))
        })
        .collect();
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
    use crate::limited::slow::{Log, Slow, answered, asked, at, most_in_flight};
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

    /// A wide map for the tests of fetching a few tiles at a time: 1026 x 2 samples are nine
    /// tiles in a row (a tile holds 128 cells: 129 samples are one tile, 130 are two).
    const WIDE_COLS: u32 = 1026;
    const WIDE_TILES: usize = 9;

    /// The nine tiles of the wide map as a page serves them, by tile; `None` is a tile the
    /// page does not serve.
    fn wide_tiles() -> (Heightmap, Vec<Option<Vec<u8>>>) {
        // More tiles than are in flight at once, or nothing would wait for a place.
        const { assert!(WIDE_TILES > TILES_IN_FLIGHT) };
        let map = Heightmap::from_samples(WIDE_COLS, 2, sample).unwrap();
        assert_eq!(Heightmap::tiles_of(map.cols(), map.rows()), (WIDE_TILES, 1));
        let files: Vec<Option<Vec<u8>>> = gamecraft_project::encode_tiles(&map)
            .into_values()
            .map(Some)
            .collect();
        assert_eq!(files.len(), WIDE_TILES);
        (map, files)
    }

    /// `fetch` for [`load`] over `files` (by tile, row-major from 0), each tile answering
    /// `waits(tile)` polls after it was asked for, noted in `log`.
    fn slow_page(
        files: Vec<Option<Vec<u8>>>,
        log: Log,
        waits: impl Fn(usize) -> usize,
    ) -> impl FnMut(String) -> Slow {
        let mut tile = 0;
        move |file: String| {
            let answer = files
                .get(tile)
                .cloned()
                .flatten()
                .ok_or_else(|| format!("{file} answered 404 Not Found"));
            let fetch = Slow::new(tile, waits(tile), answer, log.clone());
            tile += 1;
            fetch
        }
    }

    #[test]
    fn the_tiles_are_fetched_a_few_at_a_time_and_asked_for_in_tile_order() {
        // A slow link: tile n answers n + 1 polls after it was asked for.
        let (map, files) = wide_tiles();
        let log: Log = Rc::new(RefCell::new(Vec::new()));
        let mut world = naming(&map);
        let ground = pollster::block_on(load(&mut world, slow_page(files, log.clone(), |n| n + 1)));
        // The ground is the heightmap the document names, as it is one tile at a time.
        assert_eq!(
            ground,
            Ground {
                tiles: WIDE_TILES,
                problem: None,
                failed: Vec::new(),
            }
        );
        assert_eq!(
            world.heightmap().map(Heightmap::content_hash),
            Some(map.content_hash())
        );
        assert!(Game::new(world).session().live().is_some(), "sim.start ran");
        // Asked for in tile order, each once.
        assert_eq!(asked(&log), (0..WIDE_TILES).collect::<Vec<_>>());
        // At most TILES_IN_FLIGHT in flight (asked for and not answered), and that many at
        // the busiest.
        assert_eq!(most_in_flight(&log), TILES_IN_FLIGHT, "{:?}", log.borrow());
        // The ninth tile waited for a free place: it is asked for once the first answered.
        let (ninth, first) = (
            at(&log, &format!("ask {}", WIDE_TILES - 1)),
            at(&log, "answer 0"),
        );
        assert!(
            matches!((ninth, first), (Some(n), Some(f)) if n > f),
            "ninth asked at {ninth:?}, first answered at {first:?}: {:?}",
            log.borrow()
        );
    }

    #[test]
    fn however_the_answers_arrive_the_failed_tiles_and_the_first_problem_are_in_tile_order() {
        // Tile n answers 8 - n polls after it was asked for: the later the tile, the sooner its
        // answer comes, so the answers do not arrive in tile order.
        // Tile 5 is not served; tile 2 is served, but is not a tile. Both come before tile 0.
        let (map, mut files) = wide_tiles();
        files.get_mut(5).unwrap().take();
        files[2] = Some(b"not a tile".to_vec());
        let log: Log = Rc::new(RefCell::new(Vec::new()));
        let mut world = naming(&map);
        let ground = pollster::block_on(load(&mut world, slow_page(files, log.clone(), |n| 8 - n)));
        // The answers did not arrive in tile order.
        assert_ne!(
            answered(&log),
            (0..WIDE_TILES).collect::<Vec<_>>(),
            "{:?}",
            log.borrow()
        );
        // What is said keeps the tile order: each tile that could not be fetched, with its
        // file; and the first bad tile by tile order is the problem (2 comes before 5),
        // whatever arrived first. The ground is still missing.
        assert_eq!(
            ground.failed,
            [(
                "terrain/heightmap/tile_5_0.bin".to_string(),
                "terrain/heightmap/tile_5_0.bin answered 404 Not Found".to_string(),
            )]
        );
        let problem = ground.problem.as_deref().unwrap();
        assert!(
            problem.starts_with("tile (2, 0) (`tile_2_0.bin`): ") && problem.contains("GCHEIGHT1"),
            "{problem}"
        );
        assert_eq!(ground.tiles, 0);
        assert!(world.heightmap().is_some_and(Heightmap::is_empty));
        assert!(
            Game::new(world).session().live().is_none(),
            "no ground, no simulation"
        );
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
        let mut game = Game::from_world_file(
            &export.0.join("map.gamecraft"),
            None,
            &Start {
                menu: false,
                ..Start::default()
            },
        )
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
        let mut game = Game::from_world_file(
            &export.0.join("map.gamecraft"),
            None,
            &Start {
                menu: false,
                ..Start::default()
            },
        )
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
