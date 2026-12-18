//! What the command line says on standard error: diagnostics, for whoever reads them. Nobody
//! reading is not an error of the command, so a write that fails is let go. `eprintln!` is not
//! used for them: it panics when the write fails (`failed printing to stderr`), and a server
//! whose standard error is a pipe nobody reads died on its second line, between the line that
//! said where it is served and the first client's connection (`net_play`'s
//! `a_server_nobody_reads_the_standard_error_of_keeps_serving`, 2026-12-18).

use std::fmt;
use std::io::Write;

/// Writes `args` and a newline to standard error; a write that fails is let go, whatever the
/// error (a broken pipe, a closed descriptor, a full disk): a diagnostic nobody can read is not
/// a reason to stop. Said through the crate's `say!`.
pub fn say(args: fmt::Arguments<'_>) {
    let mut stderr = std::io::stderr().lock();
    let _ = stderr.write_fmt(args);
    let _ = stderr.write_all(b"\n");
}
