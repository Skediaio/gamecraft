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
            gamecraft::say!("gamecraft: {e}");
            return ExitCode::from(2);
        }
    };
    if args.help {
        return print_line(gamecraft::args::USAGE);
    }
    if args.version {
        return print_line(&format!("gamecraft {}", env!("CARGO_PKG_VERSION")));
    }
    if let (Some(path), Some(pack)) = (&args.world, &args.pack)
        && path.is_dir()
    {
        gamecraft::say!(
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
        // The loading screen shows while it starts; a session joined at once needs it playing.
        slices: args.net.is_none(),
    };
    // A bundled game (`src/bundled.rs`): without a world, the game an export put beside the
    // program, named by its marker.
    let bundled = match &args.world {
        Some(_) => None,
        None => match gamecraft::bundled::beside_program() {
            Ok(bundled) => bundled,
            Err(e) => {
                gamecraft::say!("gamecraft: {e}");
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
            gamecraft::say!("gamecraft: {e}");
            return ExitCode::from(2);
        }
    };
    match gamecraft::app::run_native(game, &args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            gamecraft::say!("gamecraft: {e}");
            ExitCode::FAILURE
        }
    }
}

/// The usage or the version on standard output, which a shell may stop reading
/// (`gamecraft --version | head -c 0`). A write that fails is told on standard error and ends
/// the program with 1: `println!` panicked there (`failed printing to stdout`,
/// `tests/stderr_pipe.rs`, 2026-12-18).
#[cfg(not(target_arch = "wasm32"))]
fn print_line(text: &str) -> std::process::ExitCode {
    use std::io::Write;
    use std::process::ExitCode;
    let mut stdout = std::io::stdout().lock();
    let written = stdout
        .write_all(text.as_bytes())
        .and_then(|()| stdout.write_all(b"\n"))
        .and_then(|()| stdout.flush());
    match written {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            gamecraft::say!("gamecraft: cannot write to standard output: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(target_arch = "wasm32")]
fn main() {
    console_error_panic_hook::set_once();
    gamecraft::app::run_web();
}
