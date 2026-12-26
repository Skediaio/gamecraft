//! A window that shows its loading screen while its game is read (`docs/design/hud.md`, *The
//! window opens first*). A large project takes seconds to read, so a thread of its own does it
//! ([`crate::game::ReadGame`]): first the cover, the few small files that say what the loading
//! screen looks like, then the project. Meanwhile the window draws the screen of a game
//! without a world ([`Opening::shown`]), in the engine's look for as long as the cover is not
//! read, and says on it why a game cannot be opened.

use crate::args::Args;
use crate::game::{Game, ReadGame, Start, project_access, world_file_access};
use gamecraft_automation::cover::{self, Cover};
use gamecraft_project::steps::{Steps, count_into};
use gamecraft_world::World;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::time::Duration;

/// How long the first picture waits for the cover, so that a window does not open on the
/// engine's look and change to the pack's a moment later: the cover is some small files.
const COVER_PATIENCE: Duration = Duration::from_millis(150);

/// What a window is asked to open, and how it starts.
#[derive(Clone, Debug)]
pub struct Ask {
    what: What,
    start: Start,
}

#[derive(Clone, Debug)]
enum What {
    /// The project in a folder.
    Project(PathBuf),
    /// A world file, with the pack that was named for it.
    File(PathBuf, Option<PathBuf>),
    /// The game a bundle's marker names, and where the marker is.
    Bundle(PathBuf, Box<crate::bundled::Game>),
    /// The marker beside the program is broken, for this reason.
    BrokenBundle(String),
    /// The engine's own example.
    Example,
}

impl Ask {
    /// What the command line asks: a project's folder, a world file, or the game an export put
    /// beside the program. An error is wrong with the command line itself.
    pub fn of(args: &Args) -> Result<Ask, String> {
        let what = match (&args.world, &args.pack) {
            (Some(path), Some(pack)) if path.is_dir() => {
                return Err(format!(
                    "{} is a project folder, which brings its own assets; --pack {} goes with a \
                     world file",
                    path.display(),
                    pack.display()
                ));
            }
            (Some(path), _) if path.is_dir() => What::Project(path.clone()),
            (Some(path), pack) => {
                std::fs::metadata(path)
                    .map_err(|e| format!("the world {} cannot be opened: {e}", path.display()))?;
                What::File(path.clone(), pack.clone())
            }
            (None, _) => match crate::bundled::beside_program() {
                Ok(Some((marker, game))) => What::Bundle(marker, Box::new(game)),
                Ok(None) => What::Example,
                Err(why) => What::BrokenBundle(why),
            },
        };
        let start = Start {
            view: args.view,
            follow: args.follow.clone(),
            fov: args.fov,
            volume: args.volume,
            muted: args.mute,
            // `--play` and `--net` start at once; the start menu waits otherwise.
            menu: !args.play && args.net.is_none(),
            // The loading screen shows while it starts; a session joined at once needs it
            // playing.
            slices: args.net.is_none(),
        };
        Ok(Ask { what, start })
    }

    /// The cover of the game; what cannot be read of it is the engine's.
    fn cover(&self) -> Cover {
        let project = |dir: &Path, world: Option<&str>| {
            let (dir, access) = project_access(dir)?;
            cover::read(&access, &dir, world)
        };
        // A world file has the look of the pack beside or above it, and no name before the
        // whole of it is read.
        let file = |path: &Path, pack: Option<&Path>| {
            let (_, pack, access) = world_file_access(path, pack)?;
            let dir = pack.ok_or("a world without a pack")?;
            cover::read(&access, &dir, None).map(|cover| Cover {
                title: None,
                ..cover
            })
        };
        let read: Result<Cover, String> = match &self.what {
            What::Project(dir) => project(dir, None),
            What::File(path, pack) => file(path, pack.as_deref()),
            What::Bundle(marker, game) => {
                let folder = marker.parent().unwrap_or(marker);
                let read = match (&game.project, &game.file) {
                    (Some(dir), _) => project(&folder.join(dir), game.world.as_deref()),
                    (None, Some(path)) => file(&folder.join(path), None),
                    (None, None) => Ok(Cover::default()),
                };
                Ok(Cover {
                    title: Some(game.name.clone()),
                    ..read.unwrap_or_default()
                })
            }
            What::BrokenBundle(_) | What::Example => Ok(Cover::default()),
        };
        read.unwrap_or_default()
    }

    /// The folder the game lies in, as errors write it before a file's name.
    fn home(&self) -> Option<String> {
        let path = match &self.what {
            What::Project(path) | What::File(path, _) | What::Bundle(path, _) => path,
            What::BrokenBundle(_) | What::Example => return None,
        };
        let path = std::fs::canonicalize(path).ok()?;
        Some(format!("{}/", path.parent()?.display()))
    }

    /// Reads the game.
    fn read(&self) -> Result<ReadGame, String> {
        let start = &self.start;
        match &self.what {
            What::Project(dir) => ReadGame::project(dir, None, start),
            What::File(path, pack) => ReadGame::world_file(path, pack.as_deref(), start),
            What::Bundle(marker, game) => ReadGame::bundle(marker, game, start),
            What::BrokenBundle(why) => Err(why.clone()),
            What::Example => ReadGame::world(gamecraft_engine::example_world(), start),
        }
    }
}

/// What the reading thread says.
enum Word {
    Cover(Box<Cover>),
    Game(Result<Box<ReadGame>, String>),
}

/// What a frame hears of the reading ([`Opening::news`]).
pub enum News {
    /// Nothing since the last frame.
    Nothing,
    /// The look of the loading screen is known: [`Opening::shown`] is another game.
    Cover,
    /// The game is there.
    Game(Box<Game>),
    /// It cannot be opened, for this reason. Said once.
    Refused(String),
}

/// A game being read, and the one without a world whose loading screen the window shows.
pub struct Opening {
    words: Receiver<Word>,
    steps: Arc<Steps>,
    start: Start,
    shown: Game,
    /// Whether the cover came or was waited for.
    waited: bool,
    home: Option<String>,
    why: Option<String>,
}

impl Opening {
    /// Begins to read what `ask` names, on a thread of its own.
    pub fn begin(ask: Ask) -> Result<Opening, String> {
        let (sender, words) = channel();
        let steps = Arc::new(Steps::default());
        let (start, home) = (ask.start.clone(), ask.home());
        let counted = Arc::clone(&steps);
        std::thread::Builder::new()
            .name("read the game".into())
            .spawn(move || read(&ask, counted, &sender))
            .map_err(|e| format!("no thread to read the game can be started: {e}"))?;
        Ok(Opening {
            words,
            steps,
            start,
            shown: covered(Cover::default())?,
            waited: false,
            home,
            why: None,
        })
    }

    /// What the thread said since the last frame. The first call waits a moment for the cover.
    pub fn news(&mut self) -> News {
        if self.why.is_some() {
            return News::Nothing;
        }
        let patience = if std::mem::replace(&mut self.waited, true) {
            Duration::ZERO
        } else {
            COVER_PATIENCE
        };
        let word = if patience.is_zero() {
            self.words.try_recv()
        } else {
            self.words.recv_timeout(patience).map_err(|e| match e {
                RecvTimeoutError::Timeout => TryRecvError::Empty,
                RecvTimeoutError::Disconnected => TryRecvError::Disconnected,
            })
        };
        let refused = match word {
            Err(TryRecvError::Empty) => return News::Nothing,
            Ok(Word::Cover(cover)) => {
                return match covered(*cover) {
                    Ok(game) => {
                        self.shown = game;
                        News::Cover
                    }
                    Err(_) => News::Nothing,
                };
            }
            Ok(Word::Game(Ok(read))) => return News::Game(Box::new(read.into_game(&self.start))),
            Ok(Word::Game(Err(why))) => why,
            Err(TryRecvError::Disconnected) => "the reading of the game stopped".to_string(),
        };
        self.why = Some(brief(&refused, self.home.as_deref()));
        News::Refused(refused)
    }

    /// How much of the game is read, of how much; `(0, 0)` while that is not known.
    pub fn progress(&self) -> (u64, u64) {
        self.steps.progress()
    }

    /// The game whose loading screen shows: one without a world.
    pub fn shown(&mut self) -> &mut Game {
        &mut self.shown
    }

    /// The title of the window, once the name of the game is known.
    pub fn title(&self) -> Option<String> {
        (!self.shown.game_name().is_empty()).then(|| self.shown.title())
    }

    /// Why the game cannot be opened, once that is known, as the screen says it: the files by
    /// their paths from the folder the game lies in.
    pub fn why(&self) -> Option<&str> {
        self.why.as_deref()
    }

    /// Whether the game cannot be opened.
    pub fn failed(&self) -> bool {
        self.why.is_some()
    }
}

/// The work of the thread: the cover, then the game. A window that is gone hears nothing.
fn read(ask: &Ask, steps: Arc<Steps>, words: &Sender<Word>) {
    let guarded = |work: &mut dyn FnMut()| {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).is_ok()
    };
    let mut cover = Cover::default();
    if !guarded(&mut || cover = ask.cover()) {
        cover = Cover::default();
    }
    if words.send(Word::Cover(Box::new(cover))).is_err() {
        return;
    }
    count_into(Some(steps));
    let mut game = Err("internal error (a bug) while reading the game".to_string());
    guarded(&mut || game = ask.read());
    let _ = words.send(Word::Game(game.map(Box::new)));
}

/// `why` for a small panel: without the command that said it, and without the folder `home`.
fn brief(why: &str, home: Option<&str>) -> String {
    let commands = ["project.open: ", "file.open: "];
    let said = commands.iter().find_map(|c| why.strip_prefix(c));
    let said = said.unwrap_or(why);
    match home.filter(|home| home.len() > 1) {
        Some(home) => said.replace(home, ""),
        None => said.to_string(),
    }
}

/// A game without a world that has the look `cover` says.
fn covered(cover: Cover) -> Result<Game, String> {
    let Cover {
        title,
        loading,
        locale,
        fonts,
        files,
    } = cover;
    let world = World::new(title.as_deref().unwrap_or_default(), 0);
    let mut game = Game::open(world, &Start::default())?;
    let session = game.session_mut();
    session.set_loading_screens(loading);
    session.set_locale_tables(&locale);
    game.set_bundle_fonts(fonts);
    game.provide_assets(files);
    Ok(game)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    /// A project of one pack in a folder of its own, removed at the end.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str, files: &[(&str, &str)]) -> Folder {
            let dir = std::env::temp_dir().join(format!("gc-{name}-{}", std::process::id()));
            for (path, text) in files {
                let path = dir.join(path);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, text).unwrap();
            }
            Folder(dir)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const PACK: (&str, &str) = (
        "pack.json",
        r#"{"gamecraft_pack": 1, "id": "tiny", "name": "Tiny", "version": "1.0.0",
            "worlds": ["main"]}"#,
    );
    const WORLD: (&str, &str) = (
        "worlds/main/world.json",
        r#"{"name": "Tiny Isle", "seed": 3}"#,
    );
    const SCREEN: (&str, &str) = (
        "loading/default.json",
        r#"{"gamecraft_loading": 1, "id": "default", "background": {"color": [0.5, 0, 0, 1]},
            "widgets": []}"#,
    );

    fn ask(dir: &Path) -> Ask {
        Ask::of(&Args {
            world: Some(dir.to_path_buf()),
            ..Args::default()
        })
        .unwrap()
    }

    /// The news that is not `Nothing`.
    fn next(opening: &mut Opening) -> News {
        let clock = Instant::now();
        loop {
            match opening.news() {
                News::Nothing if clock.elapsed() < Duration::from_secs(60) => {
                    std::thread::sleep(Duration::from_millis(1));
                }
                news => return news,
            }
        }
    }

    #[test]
    fn the_look_and_the_name_come_before_the_game_and_are_the_games_own() {
        let folder = Folder::new("opening", &[PACK, WORLD, SCREEN]);
        let mut opening = Opening::begin(ask(&folder.0)).unwrap();
        assert_eq!(opening.title(), None);
        let engine = opening.shown().session().loading_screen(None);
        assert!(matches!(next(&mut opening), News::Cover));
        let shown = opening.shown().session().loading_screen(None);
        assert_ne!(*shown, *engine);
        let title = opening.title();
        let News::Game(game) = next(&mut opening) else {
            panic!("the game is read");
        };
        assert_eq!(*game.session().loading_screen(None), *shown);
        assert_eq!(game.game_name(), "Tiny Isle");
        assert_eq!(Some(game.title()), title);
        let (done, total) = opening.progress();
        assert!(done == total && total >= 3, "{done} of {total}");
        // The same game as one opened in one go.
        let start = Start {
            slices: true,
            ..Start::default()
        };
        let whole = Game::from_project(&folder.0, &start).unwrap();
        assert_eq!(
            game.session().current_world(),
            whole.session().current_world()
        );
    }

    #[test]
    fn a_game_that_cannot_be_opened_is_refused_once_under_its_own_look() {
        let layer = ("worlds/main/layers/base.json", "{ not json");
        let folder = Folder::new("refused", &[PACK, WORLD, SCREEN, layer]);
        let mut opening = Opening::begin(ask(&folder.0)).unwrap();
        assert!(matches!(next(&mut opening), News::Cover));
        assert!(opening.title().is_some_and(|t| t.contains("Tiny Isle")));
        assert!(!opening.failed());
        let News::Refused(why) = next(&mut opening) else {
            panic!("the layer is refused");
        };
        assert!(why.contains("base.json"), "{why}");
        // The console says it whole, the screen what is wrong from the game's folder on.
        let home = std::fs::canonicalize(&folder.0).unwrap();
        let home = home.parent().unwrap().display().to_string();
        assert!(why.contains(&home), "{why}");
        let shown = opening.why().unwrap();
        assert!(shown.starts_with("`gc-refused-"), "{shown}");
        assert!(
            !shown.contains(&home) && shown.contains("base.json"),
            "{shown}"
        );
        assert!(opening.failed());
        assert!(matches!(opening.news(), News::Nothing));
    }

    #[test]
    fn a_path_that_is_not_there_is_wrong_with_the_command_line() {
        let args = Args {
            world: Some("no-such-dir/none.gamecraft".into()),
            ..Args::default()
        };
        assert!(Ask::of(&args).unwrap_err().contains("none.gamecraft"));
    }
}
