//! What the window says outside its window: diagnostics on standard error, for whoever reads
//! them (a terminal, a log, a test). Nobody reading is not an error of the window, so a write
//! that fails is let go. `eprintln!` is not used for them: it panics when the write fails
//! (`failed printing to stderr`), and a window whose standard error was a pipe nobody reads
//! died on its first diagnostic with exit 101, on an option it did not know or a world it could
//! not open (`tests/stderr_pipe.rs`, 2026-12-18). In the browser a line goes to the console,
//! where the window's lines go.

use std::fmt;

/// Writes `args` and a newline to standard error; a write that fails is let go, whatever the
/// error (a broken pipe, a closed descriptor, a full disk): a diagnostic nobody can read is
/// not a reason to stop. Said through the crate's `say!`. The browser's console on the web.
pub fn say(args: fmt::Arguments<'_>) {
    #[cfg(target_arch = "wasm32")]
    crate::web::console(&args.to_string());
    #[cfg(not(target_arch = "wasm32"))]
    line_to(&mut std::io::stderr().lock(), args);
}

/// `args` and a newline to `writer`, the failure of a write let go: the newline is tried
/// whether or not the line was written.
#[cfg(not(target_arch = "wasm32"))]
fn line_to(writer: &mut dyn std::io::Write, args: fmt::Arguments<'_>) {
    let _ = writer.write_fmt(args);
    let _ = writer.write_all(b"\n");
}

/// Says a line on standard error, and lets a failed write go: a diagnostic nobody reads is not
/// a reason to stop (`diag`).
#[macro_export]
macro_rules! say {
    ($($arg:tt)*) => {
        $crate::diag::say(format_args!($($arg)*))
    };
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::line_to;
    use std::io::{self, Write};

    /// A writer every write to fails, as a pipe whose reader is gone does; it counts what was
    /// tried.
    struct Closed(usize);

    impl Write for Closed {
        fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
            self.0 += 1;
            Err(io::ErrorKind::BrokenPipe.into())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_line_nobody_reads_is_let_go_and_the_next_one_is_tried() {
        let mut closed = Closed(0);
        line_to(
            &mut closed,
            format_args!("sound: {why}", why = "no output device"),
        );
        assert_eq!(
            closed.0, 2,
            "the line's write failed, and its newline was tried anyway"
        );
    }
}
