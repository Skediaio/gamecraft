//! A game as it is read from its files, apart from the window that plays it: reading is
//! seconds of work for a large project, so a window does it on a thread of its own
//! ([`crate::opening`]), and what was read ([`ReadGame`]) is plain data that moves to the
//! window's thread. The constructors that open a game in one go ([`Game::from_project`],
//! [`Game::from_bundle`], [`Game::from_world_file`]) are the same two steps.

use super::{Follow, Game, Start, resolve};
use crate::audio::Bank;
use crate::rig::ViewMode;
use gamecraft_automation::{Access, Detached, Host, SoundFiles};
use gamecraft_world::World;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use web_time::Instant;

/// The interface's fonts by their paths inside `assets/`: the body's and the titles'.
type FontPaths = (String, Option<String>);

/// A game read from its files, for [`ReadGame::into_game`] on the thread that plays it.
pub struct ReadGame {
    host: Detached,
    /// `timings_ms` of the project's open; `None` for a world that is no project.
    project: Option<Value>,
    open_ms: f64,
    follow: Follow,
    asked: Option<ViewMode>,
    /// The cells read first, as the open said it.
    near: Option<Value>,
    /// The samples of the packs' sounds, decoded, and the reader of their music; `None` for a
    /// world that was not read, which is silent.
    sound: Option<(Bank, Option<SoundFiles>)>,
    told: Vec<String>,
    /// The name the window is titled with, when a bundle gives one.
    title: Option<String>,
    /// The world file of a bundle whose fonts lie beside it, and those fonts.
    fonts: Option<(PathBuf, Option<FontPaths>)>,
    save_root: Option<PathBuf>,
}

/// The access of a window's host: it reads inside `read_root` and writes nothing.
fn reads_in(read_root: PathBuf) -> Access {
    Access {
        read_root: Some(read_root),
        write_root: None,
        max_world_bytes: None,
        cache_beside_files: false,
    }
}

/// The folder a file or a folder lies in; itself at the top.
fn folder_of(path: &Path) -> PathBuf {
    path.parent().unwrap_or(path).to_path_buf()
}

/// `dir` resolved, and the access a window reads its project with: the folder that holds it,
/// where a dependency beside it lies.
pub(crate) fn project_access(dir: &Path) -> Result<(PathBuf, Access), String> {
    let dir = std::fs::canonicalize(dir)
        .map_err(|e| format!("the project {} cannot be opened: {e}", dir.display()))?;
    let access = reads_in(folder_of(&dir));
    Ok((dir, access))
}

/// The world file `path` resolved, the pack its models come from (`pack`, else the nearest
/// above it) and the access a window reads both with.
pub(crate) fn world_file_access(
    path: &Path,
    pack: Option<&Path>,
) -> Result<(PathBuf, Option<PathBuf>, Access), String> {
    let path = std::fs::canonicalize(path)
        .map_err(|e| format!("the world {} cannot be opened: {e}", path.display()))?;
    let pack_dir = match pack {
        Some(dir) if !dir.is_dir() => {
            return Err(format!(
                "the pack `{}` does not exist; --pack names the folder of a pack (it has a \
                 pack.json whose assets/ holds the world's models)",
                dir.display()
            ));
        }
        Some(dir) => Some(
            std::fs::canonicalize(dir)
                .map_err(|e| format!("the pack {} cannot be opened: {e}", dir.display()))?,
        ),
        None => gamecraft_automation::find_pack_above(&folder_of(&path), None),
    };
    let read_root = match &pack_dir {
        Some(pack) => gamecraft_automation::common_ancestor(&folder_of(&path), &folder_of(pack)),
        None => folder_of(&path),
    };
    Ok((path, pack_dir, reads_in(read_root)))
}

impl ReadGame {
    /// What `host` read, with its sounds decoded, for a game that starts as `start` asks.
    fn of(host: Host, open_ms: f64, start: &Start) -> Result<ReadGame, String> {
        let (follow, asked) = resolve(start, host.session().current_world())?;
        let sounds = host.sound_files();
        let bank = sounds.as_ref().map_or_else(Bank::own, |files| {
            Bank::with_pack(files.sounds(), |path| files.read(path))
        });
        Ok(ReadGame {
            host: host.detach(),
            project: None,
            open_ms,
            follow,
            asked,
            near: None,
            sound: Some((bank, sounds)),
            told: Vec::new(),
            title: None,
            fonts: None,
            save_root: None,
        })
    }

    /// The world `world`, made and not read.
    pub fn world(world: World, start: &Start) -> Result<ReadGame, String> {
        let mut read = ReadGame::of(Host::new(world, Access::default()), 0.0, start)?;
        read.sound = None;
        Ok(read)
    }

    /// The project in the folder `dir`, with the world `world` names or the one it opens
    /// ([`Game::from_project_world`]).
    pub fn project(dir: &Path, world: Option<&str>, start: &Start) -> Result<ReadGame, String> {
        let (dir, access) = project_access(dir)?;
        let mut host = Host::new(World::new("Untitled", 0), access);
        let clock = Instant::now();
        let mut params = json!({"path": dir.display().to_string()});
        if let (Some(world), Some(map)) = (world, params.as_object_mut()) {
            map.insert("world".into(), json!(world));
        }
        // The cells round the world's start view are read first (`project.open` with
        // `at_start`; `docs/design/streaming.md`, *A window opens at the world's start*): the
        // start is the player's character, the first in id order, so a window told to follow
        // another character opens whole.
        if let (None, Some(map)) = (&start.follow, params.as_object_mut()) {
            map.insert("at_start".into(), json!(true));
        }
        let opened = host.execute("project.open", &params)?;
        // A game plays the whole document: the rest of the cells is read before it starts.
        host.read_the_rest()?;
        let mut read = ReadGame::of(host, clock.elapsed().as_secs_f64() * 1000.0, start)?;
        read.project = opened.get("timings_ms").cloned();
        read.near = opened.get("near").filter(|near| !near.is_null()).cloned();
        Ok(read)
    }

    /// The world file `path`, with the pack `pack` names or finds ([`Game::from_world_file`]).
    pub fn world_file(path: &Path, pack: Option<&Path>, start: &Start) -> Result<ReadGame, String> {
        let (path, pack_dir, access) = world_file_access(path, pack)?;
        let mut host = Host::new(World::new("Untitled", 0), access);
        // Only a pack given (--pack) is the host's own; one found above the file is that
        // file's.
        if let (Some(dir), Some(_)) = (pack_dir, pack) {
            host = host.with_pack(dir);
        }
        let clock = Instant::now();
        let opened = host
            .execute("file.open", &json!({"path": path.display().to_string()}))
            .map_err(|e| format!("the world {}: {e}", path.display()))?;
        let mut read = ReadGame::of(host, clock.elapsed().as_secs_f64() * 1000.0, start)?;
        // A world file whose ground could not be read beside it (a tile of its heightmap
        // missing or bad): told once, naming the tile; the simulation's own error follows.
        if let Some(error) = opened
            .get("heightmap")
            .and_then(|h| h.get("error"))
            .and_then(Value::as_str)
        {
            read.told
                .push(format!("The ground of this world is missing: {error}"));
        }
        Ok(read)
    }

    /// The game the bundle `game` names, its marker at `marker` ([`Game::from_bundle`]).
    pub fn bundle(
        marker: &Path,
        game: &crate::bundled::Game,
        start: &Start,
    ) -> Result<ReadGame, String> {
        let folder = folder_of(marker);
        let mut read = match (&game.project, &game.file) {
            (Some(project), _) => {
                ReadGame::project(&folder.join(project), game.world.as_deref(), start)?
            }
            (None, Some(file)) => {
                // The interface's fonts beside the world file (`assets/fonts/`), as a web
                // export's page fetches them.
                let path = folder.join(file);
                let mut read = ReadGame::world_file(&path, None, start)?;
                read.fonts = Some((path, game.fonts()));
                read
            }
            (None, None) => {
                return Err(format!(
                    "{}: the game bundle names neither a project nor a file",
                    marker.display()
                ));
            }
        };
        read.title = Some(game.name.clone());
        let host = read.host.attach();
        read.save_root = Game::exported_save_root(&host, game);
        read.host = host.detach();
        Ok(read)
    }

    /// The game, on the thread that plays it, starting as `start` asks.
    pub fn into_game(self, start: &Start) -> Game {
        let mut game = Game::with_host(
            self.host.attach(),
            self.project,
            self.open_ms,
            self.follow,
            self.asked,
            start,
        );
        game.start.near = self.near;
        if let Some((bank, files)) = self.sound {
            game.sound_from(bank, files);
        }
        game.told.extend(self.told);
        if let Some((file, fonts)) = self.fonts {
            game.bundle_font_files(&file, fonts);
        }
        if let Some(root) = self.save_root {
            game.host_mut().set_save_root(Some(root));
        }
        match self.title {
            Some(title) => game.titled(title),
            None => game,
        }
    }
}
