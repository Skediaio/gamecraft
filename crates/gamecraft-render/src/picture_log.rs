//! Counts the work of the renderers of a process when `GAMECRAFT_PICTURE_LOG` names a file
//! (native only): one line per picture, live frame, world sync, clock advance and renderer
//! made, with the size and the time each took. Work is counted, not guessed (`AGENTS.md`,
//! rule 18): a test binary's log says how many pictures it drew, at what size, and where its
//! seconds went, which a picture test on a software adapter needs (a 1280x720 picture costs
//! seconds there, a renderer its pipelines).
//!
//! A line is `t=<microseconds since the log opened> <kind> [<width>x<height>]
//! us=<microseconds> thr=<thread>`, with the kinds `adapter`, `renderer`, `sync`, `advance`,
//! `picture` and `frame`. Nothing is written unless the variable is set, and then it cannot
//! fail: a file that cannot be written is said once on stderr and nothing more is counted.

use std::time::Instant;

/// The environment variable that names the log: a path that is appended to.
pub const ENV: &str = "GAMECRAFT_PICTURE_LOG";

/// One piece of work, timed from [`scope`] until dropped: the line is written when it ends,
/// however the function it times returns.
pub(crate) struct Scope {
    kind: &'static str,
    size: Option<(u32, u32)>,
    started: Option<Instant>,
}

impl Scope {
    /// `None` while nothing is logged.
    #[cfg(test)]
    pub(crate) fn timing(&self) -> bool {
        self.started.is_some()
    }
}

impl Drop for Scope {
    fn drop(&mut self) {
        if let Some(started) = self.started {
            write(self.kind, self.size, started.elapsed());
        }
    }
}

/// Times a piece of work of `kind`, a picture or a frame of `size`.
pub(crate) fn scope(kind: &'static str, size: Option<(u32, u32)>) -> Scope {
    #[cfg(target_arch = "wasm32")]
    {
        Scope {
            kind,
            size,
            started: None,
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        native::scope(kind, size)
    }
}

/// Writes the line of a piece of work that took `elapsed`.
#[cfg(target_arch = "wasm32")]
fn write(_kind: &str, _size: Option<(u32, u32)>, _elapsed: std::time::Duration) {}

#[cfg(not(target_arch = "wasm32"))]
use native::write;

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use super::{ENV, Scope};
    use std::fs::{File, OpenOptions};
    use std::io::Write as _;
    use std::path::{Path, PathBuf};
    use std::sync::{Mutex, PoisonError};
    use std::time::{Duration, Instant};

    /// Where the lines go.
    enum Sink {
        /// The variable was not read yet.
        Unasked,
        /// The variable is not set.
        Off,
        /// The variable names a file that could not be written: said once.
        Failed,
        Open {
            path: PathBuf,
            file: Option<File>,
            since: Instant,
        },
    }

    static SINK: Mutex<Sink> = Mutex::new(Sink::Unasked);

    pub(crate) fn scope(kind: &'static str, size: Option<(u32, u32)>) -> Scope {
        let started = match &*lock() {
            Sink::Open { .. } => Some(Instant::now()),
            Sink::Off | Sink::Failed => None,
            Sink::Unasked => {
                ask();
                match &*lock() {
                    Sink::Open { .. } => Some(Instant::now()),
                    _ => None,
                }
            }
        };
        Scope {
            kind,
            size,
            started,
        }
    }

    fn lock() -> std::sync::MutexGuard<'static, Sink> {
        SINK.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Reads the variable once and opens the file.
    fn ask() {
        let mut sink = lock();
        if matches!(&*sink, Sink::Unasked) {
            *sink = match std::env::var_os(ENV).map(PathBuf::from) {
                Some(path) => open(&path),
                None => Sink::Off,
            };
        }
    }

    /// The sink for `path`, opened to be appended to; [`Sink::Failed`] when it cannot be.
    fn open(path: &Path) -> Sink {
        match OpenOptions::new().create(true).append(true).open(path) {
            Ok(file) => Sink::Open {
                path: path.to_path_buf(),
                file: Some(file),
                since: Instant::now(),
            },
            Err(e) => {
                eprintln!(
                    "{ENV}: cannot write `{}`: {e}; nothing is counted",
                    path.display()
                );
                Sink::Failed
            }
        }
    }

    pub(crate) fn write(kind: &str, size: Option<(u32, u32)>, elapsed: Duration) {
        let mut sink = lock();
        let Sink::Open { path, file, since } = &mut *sink else {
            return;
        };
        let Some(handle) = file.as_mut() else {
            return;
        };
        let (width, height) = size.unwrap_or((0, 0));
        let line = format!(
            "t={} {kind} {width}x{height} us={} thr={:?}\n",
            since.elapsed().as_micros(),
            elapsed.as_micros(),
            std::thread::current().id()
        );
        if let Err(e) = handle.write_all(line.as_bytes()) {
            eprintln!(
                "{ENV}: cannot write `{}`: {e}; nothing more is counted",
                path.display()
            );
            *file = None;
        }
    }

    /// The log of the tests: [`super::scope`] counts into `path` until the guard is dropped.
    #[cfg(test)]
    pub(crate) struct TestLog {
        before: Sink,
    }

    #[cfg(test)]
    impl Drop for TestLog {
        fn drop(&mut self) {
            *lock() = std::mem::replace(&mut self.before, Sink::Unasked);
        }
    }

    #[cfg(test)]
    pub(crate) fn open_for_test(path: &Path) -> TestLog {
        let mut sink = lock();
        let before = std::mem::replace(&mut *sink, Sink::Unasked);
        *sink = open(path);
        TestLog { before }
    }

    /// A log that counts nothing, whatever the variable says.
    #[cfg(test)]
    pub(crate) fn off_for_test() -> TestLog {
        let mut sink = lock();
        let before = std::mem::replace(&mut *sink, Sink::Off);
        TestLog { before }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// The tests share the one sink: one at a time.
    static SERIAL: Mutex<()> = Mutex::new(());

    /// A path for a log of this test, in the temporary directory.
    fn temp_log(name: &str) -> std::path::PathBuf {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        std::env::temp_dir().join(format!(
            "gamecraft-picture-log-{}-{name}-{unique}.log",
            std::process::id()
        ))
    }

    #[test]
    fn a_scope_writes_its_line() {
        let _serial = SERIAL
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let path = temp_log("lines");
        let _log = native::open_for_test(&path);
        assert!(scope("picture", Some((320, 240))).timing());
        scope("picture", Some((320, 240)));
        drop(scope("sync", None));
        drop(scope("frame", Some((1920, 1080))));
        let text = std::fs::read_to_string(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 3, "{text}");
        for (line, kind) in lines.iter().zip(["picture", "sync", "frame"]) {
            assert!(
                line.starts_with("t=")
                    && line.contains(&format!(" {kind} "))
                    && line.contains(" us="),
                "{line}"
            );
            assert!(line.contains("thr=ThreadId("), "{line}");
        }
        assert!(lines[0].contains(" picture 320x240 us="), "{text}");
        assert!(lines[1].contains(" sync 0x0 us="), "{text}");
        assert!(lines[2].contains(" frame 1920x1080 us="), "{text}");
    }

    #[test]
    fn a_file_that_cannot_be_written_is_said_once_and_nothing_panics() {
        let _serial = SERIAL
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let path = std::env::temp_dir().join("no-such-folder-7f3a/picture.log");
        let _log = native::open_for_test(&path);
        // The sink failed: a scope counts nothing and still drops.
        assert!(!scope("picture", Some((1280, 720))).timing());
        drop(scope("picture", Some((1280, 720))));
        assert!(!path.exists());
    }

    #[test]
    fn nothing_is_counted_while_the_log_is_off() {
        let _serial = SERIAL
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let _log = native::off_for_test();
        assert!(!scope("picture", None).timing());
        drop(scope("renderer", None));
    }
}
