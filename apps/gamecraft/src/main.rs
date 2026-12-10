//! `gamecraft [world.gamecraft | PROJECT] [--stdin] [--quality low|medium|high]
//! [--invert-look] [--shadow-filter F] [--view first|third] [--follow NAME] [--fov DEG]`: the
//! window natively, and the game an export put beside it when no world is given
//! (`src/bundled.rs`); the same binary built for `wasm32-unknown-unknown` is the page Trunk
//! serves.

#[cfg(not(target_arch = "wasm32"))]
fn main() -> std::process::ExitCode {
    use std::process::ExitCode;
    let args = match gamecraft::args::parse(std::env::args().skip(1)) {
        Ok(args) => args,
        Err(e) => {
            eprintln!("gamecraft: {e}");
            return ExitCode::from(2);
        }
    };
    if args.help {
        println!("{}", gamecraft::args::USAGE);
        return ExitCode::SUCCESS;
    }
    if args.version {
        println!("gamecraft {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    if let (Some(path), Some(pack)) = (&args.world, &args.pack)
        && path.is_dir()
    {
        eprintln!(
            "gamecraft: {} is a project folder, which brings its own assets; --pack {} goes \
             with a world file",
            path.display(),
            pack.display()
        );
        return ExitCode::from(2);
    }
    // How the window is asked to start; the world's own view and first character otherwise.
    let start = gamecraft::game::Start {
        view: args.view,
        follow: args.follow.clone(),
        fov: args.fov,
        volume: args.volume,
        // `--play` and `--net` start at once; the start menu waits otherwise.
        muted: args.mute,
        menu: !args.play && args.net.is_none(),
    };
    // A bundled game (`src/bundled.rs`): without a world, the game an export put beside the
    // program, named by its marker.
    let bundled = match &args.world {
        Some(_) => None,
        None => match gamecraft::bundled::beside_program() {
            Ok(bundled) => bundled,
            Err(e) => {
                eprintln!("gamecraft: {e}");
                return ExitCode::from(2);
            }
        },
    };
    let game = match (&args.world, &bundled) {
        (Some(path), _) if path.is_dir() => gamecraft::game::Game::from_project(path, &start),
        (Some(path), _) => {
            gamecraft::game::Game::from_world_file(path, args.pack.as_deref(), &start)
        }
        (None, Some((marker, game))) => gamecraft::game::Game::from_bundle(marker, game, &start),
        (None, None) => gamecraft::game::Game::open(gamecraft_engine::example_world(), &start),
    };
    let game = match game {
        Ok(game) => game,
        Err(e) => {
            eprintln!("gamecraft: {e}");
            return ExitCode::from(2);
        }
    };
    match gamecraft::app::run_native(game, &args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("gamecraft: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(target_arch = "wasm32")]
fn main() {
    console_error_panic_hook::set_once();
    gamecraft::app::run_web();
}
