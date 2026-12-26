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
    let ask = match gamecraft::opening::Ask::of(&args) {
        Ok(ask) => ask,
        Err(e) => {
            gamecraft::say!("gamecraft: {e}");
            return ExitCode::from(2);
        }
    };
    match gamecraft::app::run_native(ask, args) {
        Ok(gamecraft::app::Ended::Closed) => ExitCode::SUCCESS,
        Ok(gamecraft::app::Ended::Refused) => ExitCode::from(2),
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
