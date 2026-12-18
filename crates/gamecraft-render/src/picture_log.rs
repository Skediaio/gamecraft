//! Counts the work of the renderers of a process when `GAMECRAFT_PICTURE_LOG` names a file
//! (native only): one line per picture, live frame, world sync, clock advance and renderer
//! made, with the size and the time each took. Work is counted, not guessed (`AGENTS.md`,
//! rule 18): a test binary's log says how many pictures it drew, at what size, and where its
//! seconds went, which a picture test on a software adapter needs (a 1280x720 picture costs
//! seconds there, a renderer its pipelines).
//!
//! A line is `t=<microseconds since the log opened> <kind> <width>x<height>
//! us=<microseconds> pid=<process> thr=<thread>` (a size of `0x0` for what draws nothing),
//! with the kinds `adapter`, `renderer`, `sync`, `advance`, `pose`, `picture` and `frame`.
//! Nothing is written unless the variable is set, and then it cannot fail: a file that cannot
//! be written is said once on stderr and nothing more is counted.

use std::time::Instant;

/// The environment variable that names the log: a path that is appended to. Native only:
/// on wasm32 nothing is counted, so nothing reads it.
#[cfg(not(target_arch = "wasm32"))]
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
    use std::sync::{Mutex, MutexGuard, PoisonError};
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

    /// The path the tests give in place of the variable.
    #[cfg(test)]
    static TEST_PATH: Mutex<Option<PathBuf>> = Mutex::new(None);

    pub(crate) fn scope(kind: &'static str, size: Option<(u32, u32)>) -> Scope {
        let unasked = matches!(&*lock(), Sink::Unasked);
        if unasked {
            ask();
        }
        let started = match &*lock() {
            Sink::Open { .. } => Some(Instant::now()),
            Sink::Off | Sink::Failed | Sink::Unasked => None,
        };
        Scope {
            kind,
            size,
            started,
        }
    }

    fn lock() -> MutexGuard<'static, Sink> {
        SINK.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The file the variable names, once. A test gives it in place of the variable.
    fn asked_path() -> Option<PathBuf> {
        #[cfg(test)]
        if let Some(path) = TEST_PATH
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
        {
            return Some(path);
        }
        std::env::var_os(ENV).map(PathBuf::from)
    }

    /// Reads the variable once and opens the file.
    fn ask() {
        let mut sink = lock();
        if matches!(&*sink, Sink::Unasked) {
            *sink = match asked_path() {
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
            "t={} {kind} {width}x{height} us={} pid={} thr={:?}\n",
            since.elapsed().as_micros(),
            elapsed.as_micros(),
            std::process::id(),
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

    /// The log of the tests: [`super::scope`] counts as the guard says until it is dropped.
    #[cfg(test)]
    pub(crate) struct TestLog {
        before: Sink,
    }

    #[cfg(test)]
    impl TestLog {
        /// Nothing asked yet, and the variable gives `path`: the way of a process started
        /// with the variable set.
        pub(crate) fn unasked_for_test(path: &Path) -> TestLog {
            *TEST_PATH.lock().unwrap_or_else(PoisonError::into_inner) = Some(path.to_path_buf());
            let mut sink = lock();
            let before = std::mem::replace(&mut *sink, Sink::Unasked);
            drop(sink);
            TestLog { before }
        }

        /// A log that counts nothing, whatever the variable says.
        pub(crate) fn off_for_test() -> TestLog {
            let mut sink = lock();
            let before = std::mem::replace(&mut *sink, Sink::Off);
            drop(sink);
            TestLog { before }
        }
    }

    #[cfg(test)]
    impl Drop for TestLog {
        fn drop(&mut self) {
            *TEST_PATH.lock().unwrap_or_else(PoisonError::into_inner) = None;
            *lock() = std::mem::replace(&mut self.before, Sink::Unasked);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;

    /// The tests share the one sink: one at a time.
    static SERIAL: Mutex<()> = Mutex::new(());

    fn serial() -> std::sync::MutexGuard<'static, ()> {
        SERIAL
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// A path for a log of this test, in the temporary directory.
    fn temp_log(name: &str) -> PathBuf {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        std::env::temp_dir().join(format!(
            "gamecraft-picture-log-{}-{name}-{unique}.log",
            std::process::id()
        ))
    }

    /// Whether each field of a line is what it should be: `t=<n> <kind> <w>x<h> us=<n>
    /// pid=<n> thr=ThreadId(<n>)`.
    fn check(line: &str, kind: &str, size: &str) {
        let body = line
            .strip_prefix("t=")
            .and_then(|l| l.strip_suffix(')'))
            .unwrap_or_else(|| panic!("not a line of the log: {line}"));
        let fields: Vec<&str> = body.split_whitespace().collect();
        assert_eq!(fields.len(), 6, "{line}");
        assert_eq!((fields[1], fields[2]), (kind, size), "{line}");
        assert!(
            fields[0].parse::<u128>().is_ok(),
            "{line}: the time since the log opened"
        );
        assert!(
            fields[3]
                .strip_prefix("us=")
                .is_some_and(|us| us.parse::<u128>().is_ok()),
            "{line}: the time the work took"
        );
        assert_eq!(
            fields[4],
            format!("pid={}", std::process::id()),
            "{line}: the process"
        );
        assert!(
            fields[5]
                .strip_prefix("thr=ThreadId(")
                .is_some_and(|n| n.parse::<u64>().is_ok()),
            "{line}: the thread"
        );
    }

    /// The way of a process started with the variable set: the first piece of work opens the
    /// file, and every line names its kind, its size, its time and its thread. The kinds that
    /// draw have a size; the others `0x0`.
    #[test]
    fn the_variable_names_the_log_and_every_line_says_its_work() {
        let _serial = serial();
        let path = temp_log("asked");
        let _log = native::TestLog::unasked_for_test(&path);
        assert!(!path.exists(), "nothing is written before work is done");
        assert!(scope("picture", Some((320, 240))).timing());
        // (That look was a piece of work too: the first of the eight lines.)
        scope("picture", Some((320, 240)));
        drop(scope("sync", None));
        drop(scope("frame", Some((1920, 1080))));
        drop(scope("renderer", None));
        drop(scope("advance", None));
        drop(scope("adapter", None));
        drop(scope("pose", Some((64, 64))));
        let text = std::fs::read_to_string(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 8, "{text}");
        for (line, (kind, size)) in lines.iter().zip([
            ("picture", "320x240"),
            ("picture", "320x240"),
            ("sync", "0x0"),
            ("frame", "1920x1080"),
            ("renderer", "0x0"),
            ("advance", "0x0"),
            ("adapter", "0x0"),
            ("pose", "64x64"),
        ]) {
            check(line, kind, size);
        }
    }

    /// A file that cannot be written is said once on stderr, nothing is counted, and a piece
    /// of work still ends.
    #[test]
    fn a_file_that_cannot_be_written_counts_nothing_and_nothing_hangs() {
        let _serial = serial();
        let path = Path::new("no-such-folder-7f3a").join("picture.log");
        let _log = native::TestLog::unasked_for_test(&std::env::temp_dir().join(path));
        assert!(!scope("picture", Some((1280, 720))).timing());
        drop(scope("picture", Some((1280, 720))));
        drop(scope("sync", None));
    }

    /// Without the variable nothing is counted and no time is taken.
    #[test]
    fn nothing_is_counted_while_nothing_is_asked() {
        let _serial = serial();
        let _log = native::TestLog::off_for_test();
        assert!(!scope("picture", None).timing());
        drop(scope("renderer", None));
    }
}
