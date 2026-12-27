//! `cargo xtask appimage --tag <tag> --out <dir>`: the AppImage of a release, one file that runs
//! the window and the CLI on a Linux desktop (docs/releasing.md, *The AppImage*).
//!
//! The AppDir is built here, from the release binaries of the workspace. The packer (appimagetool)
//! and the runtime it embeds are downloaded from their releases once, checked against the
//! sha256 pinned here and run: the release workflow and a local run pack the same way.

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The usage, as the error of a missing or unknown argument prints it.
const USAGE: &str = "\
usage: cargo xtask appimage --tag <tag> --out <dir>
  --tag <tag>    the release tag, as in the workflow: v0.1.0; it names the file
  --out <dir>    the folder for gamecraft-<tag>-x86_64.AppImage, dist/ in the workflow

Needs the release binaries of this workspace
(`cargo build --locked --release -p gamecraft-cli -p gamecraft`), `file`,
`desktop-file-validate` and `sha256sum`; `curl` for the first download. The downloads are kept
in `$XDG_CACHE_HOME/gamecraft`; GAMECRAFT_APPIMAGETOOL and GAMECRAFT_APPIMAGE_RUNTIME name
copies of the two files instead.";

/// The architecture of the AppImage: the label of the file, the machine of the binaries and of
/// the pinned packer and runtime.
pub(crate) const ARCH: &str = "x86_64";

/// The packer, appimagetool 1.9.1 for x86_64 (AppImage/appimagetool, MIT). It is an AppImage
/// itself, with its own squashfs tools; `file` and `desktop-file-validate` it runs on the system.
const TOOL: Pinned = Pinned {
    file: "appimagetool-1.9.1-x86_64.AppImage",
    url: "https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage",
    sha256: "ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0",
    env: "GAMECRAFT_APPIMAGETOOL",
};

/// The runtime the AppImage starts with, the type 2 runtime of release 20251108
/// (AppImage/type2-runtime, MIT). appimagetool would fetch the moving `continuous` build of it
/// and check nothing: this one is pinned, and given to the tool with `--runtime-file`.
const RUNTIME: Pinned = Pinned {
    file: "type2-runtime-20251108-x86_64",
    url: "https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64",
    sha256: "2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d",
    env: "GAMECRAFT_APPIMAGE_RUNTIME",
};

/// What appimagetool runs on the system (`file`, `desktop-file-validate`) and this command reads
/// a hash with (`sha256sum`), with the package that holds each on Debian, Ubuntu and Fedora.
const PROGRAMS: [(&str, &str); 3] = [
    ("file", "file"),
    ("desktop-file-validate", "desktop-file-utils"),
    ("sha256sum", "coreutils"),
];

/// `AppRun`, the entry point of the AppImage: `cli` as the first argument runs the command line
/// beside the window, anything else runs the window (docs/releasing.md, *The AppImage*).
fn engine_app_run() -> String {
    let mut run = String::from(
        "\
#!/bin/sh
# AppRun of the GameCraft AppImage: the window and the command line in one file.
#   ./gamecraft-<tag>-x86_64.AppImage                   the window, the engine's example world
#   ./gamecraft-<tag>-x86_64.AppImage WORLD             the window, a world file or a project
#   ./gamecraft-<tag>-x86_64.AppImage cli COMMAND ...   the command line (gamecraft-cli --help)
# `cli` is reserved as the first argument: a world of your own called `cli` is given as a path.
here=$(dirname \"$0\")
if [ \"${1-}\" = cli ]; then
  shift
  exec \"$here/usr/bin/gamecraft-cli\" \"$@\"
fi
",
    );
    run.push_str(&window_start("GameCraft"));
    run
}

/// The end of every `AppRun`: it starts the window. From a terminal the window runs in its
/// place, as it always did. Started without one (from a file manager), the window's messages
/// would go nowhere, so they go to `last-run.log` in `$XDG_STATE_HOME/gamecraft`; when it ends
/// with an error (a library the system lacks is exit 127 of the loader, before any code of
/// ours runs), the end of that log is shown in a dialog: `zenity`, else `kdialog`, else
/// `notify-send`, whichever the desktop has. `name` is what the dialog calls the program.
pub(crate) fn window_start(name: &str) -> String {
    format!(
        "\
title={title}
if [ -t 2 ]; then
  exec \"$here/usr/bin/gamecraft\" \"$@\"
fi
log_dir=\"${{XDG_STATE_HOME:-${{HOME:-/tmp}}/.local/state}}/gamecraft\"
mkdir -p \"$log_dir\" 2>/dev/null || log_dir=\"${{TMPDIR:-/tmp}}\"
log=\"$log_dir/last-run.log\"
\"$here/usr/bin/gamecraft\" \"$@\" 2>\"$log\"
status=$?
if [ \"$status\" -ne 0 ]; then
  message=\"$title could not run (exit code $status). The end of $log:

$(tail -n 15 \"$log\")\"
  if command -v zenity >/dev/null 2>&1; then
    zenity --error --no-markup --title \"$title\" --text \"$message\"
  elif command -v kdialog >/dev/null 2>&1; then
    kdialog --title \"$title\" --error \"$message\"
  elif command -v notify-send >/dev/null 2>&1; then
    notify-send \"$title could not run\" \"$message\"
  fi
fi
exit \"$status\"
",
        title = sh_quote(name)
    )
}

/// `text` as one word of a POSIX shell, in single quotes (a `'` inside closes the quotes,
/// is escaped and opens them again).
fn sh_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// The engine's own desktop entry: what a desktop environment shows and runs for the
/// engine's AppImage.
#[cfg(test)]
fn engine_desktop_file() -> String {
    desktop_file(
        "gamecraft",
        "GameCraft",
        "Build, walk through and play game worlds",
    )
}

/// The icon of the window, 256 x 256, drawn for this repository (`apps/gamecraft/icon`).
pub(crate) const ICON: &[u8] = include_bytes!("../../apps/gamecraft/icon/gamecraft.png");

/// The command line of `appimage`: `--tag <tag> --out <dir>`.
pub fn main<I: IntoIterator<Item = String>>(args: I) -> Result<(), String> {
    let mut tag = None;
    let mut out = None;
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--tag" => tag = Some(argument(&mut args, "--tag")?),
            "--out" => out = Some(argument(&mut args, "--out")?),
            other if other.starts_with('-') => {
                return Err(format!("{USAGE}\nunknown option `{other}`"));
            }
            other => {
                return Err(format!(
                    "{USAGE}\n`{other}` is neither `--tag` nor `--out`; the tag is given as `--tag {other}`"
                ));
            }
        }
    }
    let tag = tag.ok_or_else(|| format!("{USAGE}\nthe tag is missing, as in `--tag v0.1.0`"))?;
    let out =
        out.ok_or_else(|| format!("{USAGE}\nthe output folder is missing, as in `--out dist`"))?;
    run(&tag, &out)
}

/// The value of the flag just read; the error names the flag.
fn argument(args: &mut impl Iterator<Item = String>, flag: &str) -> Result<String, String> {
    args.next()
        .ok_or_else(|| format!("{USAGE}\n`{flag}` needs a value"))
}

/// Packs the release binaries of this workspace into `out/gamecraft-<tag>-x86_64.AppImage`.
pub fn run(tag: &str, out: &str) -> Result<(), String> {
    check_tag(tag)?;
    if std::env::consts::OS != "linux" {
        return Err(
            "The AppImage is a Linux format, and the pinned packer and runtime are x86_64 Linux \
             programs: run `cargo xtask appimage` on Linux."
                .to_owned(),
        );
    }
    for (program, package) in PROGRAMS {
        need(program, package)?;
    }
    let target = crate::wasm_hash::target_dir(&crate::cargo())?;
    let binaries = binaries(&target)?;
    let out = absolute(Path::new(out))?;
    create_dir_all(&out)?;
    let output = out.join(file_name(tag));
    let bytes = pack(&target, &binaries, &engine_desktop(), &output, tag)?;
    println!(
        "appimage: wrote {} ({} MB)",
        output.display(),
        megabytes(bytes)
    );
    Ok(())
}

/// The AppImage of the AppDir `desktop` describes over the release `binaries`, packed into
/// `output` (absolute paths; the folder exists): the AppDir is built in a scratch folder of
/// the target directory and removed once the image is written, which a failed run leaves for
/// a look. Returns the bytes of the image. The same binaries and files give the same bytes:
/// every file and folder of the AppDir has a fixed mode, and the image's times are the
/// fixed epoch ([`export::zip::FIXED_TIME`]) through `SOURCE_DATE_EPOCH`.
pub(crate) fn pack(
    target: &Path,
    binaries: &[PathBuf; 2],
    desktop: &Desktop,
    output: &Path,
    version: &str,
) -> Result<u64, String> {
    let scratch = Scratch::new(target, "appimage")?;
    let appdir = scratch.path().join(format!("{}.AppDir", desktop.id));
    write_appdir(&appdir, binaries, desktop)?;
    let tool = TOOL.file()?;
    let runtime = RUNTIME.file()?;
    println!("appimage: {} into {}", appdir.display(), output.display());
    let mut command = pack_command(&tool, &runtime, &appdir, output, version);
    command.env(
        "SOURCE_DATE_EPOCH",
        crate::export::zip::FIXED_EPOCH.to_string(),
    );
    let status = command
        .status()
        .map_err(|e| format!("Could not start `{}`: {e}.", tool.display()))?;
    if !status.success() {
        return Err(format!(
            "appimagetool failed ({status}); the AppDir it was given is in `{}`.",
            scratch.path().display()
        ));
    }
    let bytes = fs::metadata(output)
        .map_err(|e| {
            format!(
                "appimagetool ended well, but `{}` is not there to read: {e}.",
                output.display()
            )
        })?
        .len();
    fs::remove_dir_all(scratch.path()).map_err(|e| {
        format!(
            "The AppImage is written, but the AppDir `{}` could not be removed: {e}.",
            scratch.path().display()
        )
    })?;
    Ok(bytes)
}

/// The engine's own AppImage: the window and the command line, the engine's icon and name,
/// no game beside them.
fn engine_desktop() -> Desktop {
    Desktop {
        id: "gamecraft".to_string(),
        name: "GameCraft".to_string(),
        comment: "Build, walk through and play game worlds".to_string(),
        icon: ICON.to_vec(),
        app_run: engine_app_run(),
        files: Vec::new(),
    }
}

/// The tag names the file, so it is kept to what a file name holds: one to sixty-four letters,
/// digits, `.`, `-` or `_`, starting with a letter or a digit.
fn check_tag(tag: &str) -> Result<(), String> {
    let taken = (1..=64).contains(&tag.len())
        && tag.starts_with(|c: char| c.is_ascii_alphanumeric())
        && tag
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'));
    if taken {
        Ok(())
    } else {
        Err(format!(
            "`--tag {tag}` is not a name for the AppImage: give the release tag, as in `--tag \
             v0.1.0` (letters, digits, `.`, `-` and `_`, starting with a letter or a digit)."
        ))
    }
}

/// The file: `gamecraft-<tag>-x86_64.AppImage`, lowercase as the machine names are.
fn file_name(tag: &str) -> String {
    format!("gamecraft-{tag}-{ARCH}.AppImage")
}

/// The release binaries, `gamecraft` and `gamecraft-cli`, where the release build of this
/// workspace put them.
pub(crate) fn binaries(target: &Path) -> Result<[PathBuf; 2], String> {
    let release = target.join("release");
    let paths = [release.join("gamecraft"), release.join("gamecraft-cli")];
    for path in &paths {
        if !path.is_file() {
            return Err(format!(
                "`{}` is not there. Build the release binaries first, with `cargo build --locked \
                 --release -p gamecraft-cli -p gamecraft` in this workspace.",
                path.display()
            ));
        }
        check_x86_64_elf(path)?;
    }
    Ok(paths)
}

/// Whether `path` starts as a 64-bit little-endian ELF program for x86_64: the file says so, as
/// the label of the AppImage and the pinned runtime do.
fn check_x86_64_elf(path: &Path) -> Result<(), String> {
    let not = || {
        format!(
            "`{}` does not start as an x86_64 ELF program. The AppImage holds the Linux x86_64 \
             release binaries: build them with `cargo build --locked --release -p gamecraft-cli \
             -p gamecraft` in this workspace.",
            path.display()
        )
    };
    let mut file =
        File::open(path).map_err(|e| format!("Could not read `{}`: {e}.", path.display()))?;
    let mut header = [0u8; 20];
    if file.read_exact(&mut header).is_err() {
        return Err(not());
    }
    let is = header.starts_with(&[0x7f, b'E', b'L', b'F'])
        && header.get(4) == Some(&2)
        && header.get(5) == Some(&1)
        && header.get(18) == Some(&0x3e)
        && header.get(19) == Some(&0);
    if is { Ok(()) } else { Err(not()) }
}

/// What an AppImage shows and starts besides its binaries: the desktop entry and the icon at
/// the root of the AppDir (both named after `id`), `AppRun`, and the files that lie beside
/// them (a game an export bundled: `export.rs`).
pub(crate) struct Desktop {
    /// The desktop entry's name, `<id>.desktop`, and its icon's, `<id>.png`: ASCII letters,
    /// digits, `-` and `_`, starting with a letter.
    pub id: String,
    /// `Name=` of the desktop entry: the window's, or the game's.
    pub name: String,
    /// `Comment=` of the desktop entry.
    pub comment: String,
    /// The icon, a PNG.
    pub icon: Vec<u8>,
    /// `AppRun`, the script the AppImage starts.
    pub app_run: String,
    /// The files at the root of the AppDir beside `AppRun`, in path order: the marker, the
    /// project folder and the credits of a bundled game.
    pub files: Vec<(String, Vec<u8>)>,
}

/// Builds the AppDir in `dir`: the window and the CLI in `usr/bin`, `AppRun`, the desktop file,
/// the icon with its `.DirIcon` link, [`Desktop::files`] at the root, and the licences of the
/// window and of the runtime.
pub(crate) fn write_appdir(
    dir: &Path,
    binaries: &[PathBuf; 2],
    desktop: &Desktop,
) -> Result<(), String> {
    let Desktop {
        id,
        name,
        comment,
        icon,
        app_run,
        files,
    } = desktop;
    if !id
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        || !id.starts_with(|c: char| c.is_ascii_alphabetic())
    {
        return Err(format!(
            "`{id}` is not a name for a desktop entry: ASCII letters, digits, `-` and `_`, \
             starting with a letter"
        ));
    }
    let [window, cli] = binaries;
    let bin = dir.join("usr").join("bin");
    create_dir_all(&bin)?;
    copy_binary(window, &bin.join("gamecraft"))?;
    copy_binary(cli, &bin.join("gamecraft-cli"))?;
    write_file(&dir.join("AppRun"), app_run)?;
    executable(&dir.join("AppRun"))?;
    write_file(
        &dir.join(format!("{id}.desktop")),
        desktop_file(id, name, comment),
    )?;
    write_file(&dir.join(format!("{id}.png")), icon)?;
    link(&dir.join(".DirIcon"), &format!("{id}.png"))?;
    for (path, bytes) in files {
        let target = dir.join(path);
        if let Some(folder) = target.parent() {
            create_dir_all(folder)?;
        }
        write_file(&target, bytes)?;
    }
    let licences = dir.join("usr").join("share").join("licenses");
    create_dir_all(&licences.join("gamecraft"))?;
    create_dir_all(&licences.join("type2-runtime"))?;
    write_file(
        &licences.join("gamecraft").join("LICENSE"),
        include_str!("../../LICENSE"),
    )?;
    write_file(
        &licences.join("type2-runtime").join("LICENSE"),
        include_str!("../licenses/type2-runtime.LICENSE"),
    )?;
    Ok(())
}

/// The desktop entry: `Exec=gamecraft`, the window in `usr/bin`; `%F` gives a world file
/// dropped on the launcher to the window as its argument.
fn desktop_file(id: &str, name: &str, comment: &str) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName={name}\nComment={comment}\nExec=gamecraft \
         %F\nIcon={id}\nTerminal=false\nCategories=Game;\n"
    )
}

/// The command that runs appimagetool on the AppDir.
fn pack_command(tool: &Path, runtime: &Path, appdir: &Path, output: &Path, tag: &str) -> Command {
    let mut command = Command::new(tool);
    command
        // The tool is an AppImage: this runs it from a temporary extraction, where FUSE is
        // missing too (a container, a build server).
        .arg("--appimage-extract-and-run")
        // There is no AppStream metadata; the tool would only warn.
        .arg("--no-appstream")
        // An AppImage keeps no extended attributes: the labels and access lists of the build
        // machine's filesystem (SELinux, POSIX ACLs) are not the application's.
        .arg("--mksquashfs-opt")
        .arg("-no-xattrs")
        // The pinned runtime, not the one the tool would fetch.
        .arg("--runtime-file")
        .arg(runtime)
        .arg(appdir)
        .arg(output)
        // The tool reads the architecture from the shared libraries of an AppDir, and this one
        // bundles none: it is told.
        .env("ARCH", ARCH)
        // Written into the desktop file as X-AppImage-Version.
        .env("VERSION", tag);
    command
}

/// A pinned download: a release asset, its sha256, and the name it is kept under between runs.
struct Pinned {
    /// Its file name in the cache.
    file: &'static str,
    /// The release asset.
    url: &'static str,
    /// Its sha256: a file that has another one is not used.
    sha256: &'static str,
    /// The environment variable that names a copy of the file instead of the cached download.
    env: &'static str,
}

impl Pinned {
    /// The file: the copy the environment variable names, else the cached download, fetched the
    /// first time. Either has the pinned sha256 when it is returned.
    fn file(&self) -> Result<PathBuf, String> {
        let path = match std::env::var_os(self.env) {
            Some(path) => {
                let path = PathBuf::from(path);
                self.check(&path)?;
                path
            }
            None => {
                let path = cache()?.join(self.file);
                if path.is_file() {
                    self.check(&path).map_err(|e| {
                        format!(
                            "{e}\nDelete `{}` and run again to download it anew.",
                            path.display()
                        )
                    })?;
                } else {
                    self.download(&path)?;
                }
                path
            }
        };
        executable(&path)?;
        Ok(path)
    }

    /// Downloads the asset into `path` with curl, kept only when it has the pinned sha256.
    fn download(&self, path: &Path) -> Result<(), String> {
        need("curl", "curl")?;
        if let Some(dir) = path.parent() {
            create_dir_all(dir)?;
        }
        let partial = path.with_extension("partial");
        println!("appimage: downloading {}", self.url);
        let status = Command::new("curl")
            .args([
                "--fail",
                "--location",
                "--silent",
                "--show-error",
                "--retry",
                "3",
                "--output",
            ])
            .arg(&partial)
            .arg(self.url)
            .status()
            .map_err(|e| format!("Could not start `curl`: {e}."))?;
        if !status.success() {
            let _ = fs::remove_file(&partial);
            return Err(format!(
                "`curl` could not download {} ({status}). Download it yourself and point {} at \
                 the file.",
                self.url, self.env
            ));
        }
        if let Err(e) = self.check(&partial) {
            let _ = fs::remove_file(&partial);
            return Err(format!(
                "{e}\nThe download was deleted. Check the pin in xtask/src/appimage.rs, or \
                 download the file yourself and point {} at it.",
                self.env
            ));
        }
        fs::rename(&partial, path).map_err(|e| {
            format!(
                "Could not move `{}` to `{}`: {e}.",
                partial.display(),
                path.display()
            )
        })
    }

    /// Whether `path` has the pinned sha256.
    fn check(&self, path: &Path) -> Result<(), String> {
        let found = sha256(path)?;
        if found == self.sha256 {
            Ok(())
        } else {
            Err(format!(
                "`{}` has sha256 {found}, not the pinned {} of {} ({}). The download is corrupt, \
                 or the file is another program: it was not used.",
                path.display(),
                self.sha256,
                self.file,
                self.url
            ))
        }
    }
}

/// The folder the downloads are kept in: `$XDG_CACHE_HOME/gamecraft`, else
/// `$HOME/.cache/gamecraft`.
fn cache() -> Result<PathBuf, String> {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|value| !value.is_empty())
                .map(|home| PathBuf::from(home).join(".cache"))
        });
    match base {
        Some(base) => Ok(base.join("gamecraft")),
        None => Err(format!(
            "Neither XDG_CACHE_HOME nor HOME is set, so there is no folder for the downloads. \
             Download {} and {} yourself and point {} and {} at them.",
            TOOL.url, RUNTIME.url, TOOL.env, RUNTIME.env
        )),
    }
}

/// The sha256 of `path`, read from `sha256sum`.
fn sha256(path: &Path) -> Result<String, String> {
    let out = Command::new("sha256sum")
        .arg(path)
        .output()
        .map_err(|e| format!("Could not start `sha256sum`: {e}."))?;
    if !out.status.success() {
        return Err(format!(
            "`sha256sum {}` failed: {}",
            path.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    parse_sha256sum(&String::from_utf8_lossy(&out.stdout))
}

/// The hash in the one line `sha256sum` prints for a file: `<64 hex digits>  <file>`.
fn parse_sha256sum(line: &str) -> Result<String, String> {
    let first = line.split_whitespace().next().unwrap_or("");
    if first.len() == 64 && first.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(first.to_ascii_lowercase())
    } else {
        Err(format!(
            "`sha256sum` did not print a hash first, but: {}",
            line.trim()
        ))
    }
}

/// Whether `program` is on `PATH`; the error names the package that holds it.
pub(crate) fn need(program: &str, package: &str) -> Result<(), String> {
    find_program(program).map(|_| ()).ok_or_else(|| {
        format!(
            "`{program}` is not on PATH. Install it (`sudo apt install {package}` on Debian and \
             Ubuntu, `sudo dnf install {package}` on Fedora), or put it on PATH."
        )
    })
}

/// Where a program is on `PATH`; `None` when it is not there.
pub(crate) fn find_program(program: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(program))
        .find(|file| is_executable(file))
}

/// Whether `path` is a file that can be run.
pub(crate) fn is_executable(path: &Path) -> bool {
    let Ok(metadata) = fs::metadata(path) else {
        return false;
    };
    if !metadata.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// The folder the AppDir is built in: `<target>/appimage`, emptied at the start of a run and at
/// the end of a successful one. A failed run leaves it, to be looked at.
pub(crate) struct Scratch(PathBuf);

impl Scratch {
    /// The folder, new and empty, whatever an earlier run left.
    pub(crate) fn new(target: &Path, name: &str) -> Result<Self, String> {
        let dir = target.join(name);
        match fs::remove_dir_all(&dir) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return Err(format!(
                    "Could not remove what an earlier run left in `{}`: {e}.",
                    dir.display()
                ));
            }
            _ => {}
        }
        create_dir_all(&dir)?;
        Ok(Self(dir))
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

/// `path` made absolute: the packer runs from an extraction of its own, and a relative AppDir or
/// output would then be looked for in the wrong place.
pub(crate) fn absolute(path: &Path) -> Result<PathBuf, String> {
    if path.is_absolute() {
        return Ok(path.to_path_buf());
    }
    let cwd = std::env::current_dir()
        .map_err(|e| format!("Could not read the current directory: {e}."))?;
    Ok(cwd.join(path))
}

/// `bytes` in megabytes with two decimals.
fn megabytes(bytes: u64) -> String {
    format!("{}.{:02}", bytes / 1_000_000, (bytes % 1_000_000) / 10_000)
}

/// The mode of a program in an AppImage, of a folder and of a file: fixed, so that the image
/// does not depend on the umask or the access lists of the machine it is built on.
pub(crate) const PROGRAM_MODE: u32 = 0o755;
const FOLDER_MODE: u32 = 0o755;
pub(crate) const FILE_MODE: u32 = 0o644;

/// Creates `dir` and the parents it needs, each with [`FOLDER_MODE`]. Folders that are there
/// already (the build folder, its parents) are left as they are.
pub(crate) fn create_dir_all(dir: &Path) -> Result<(), String> {
    if dir.as_os_str().is_empty() || dir.is_dir() {
        return Ok(());
    }
    if let Some(parent) = dir.parent() {
        create_dir_all(parent)?;
    }
    match fs::create_dir(dir) {
        Ok(()) => set_mode(dir, FOLDER_MODE),
        // Made in the meantime, or there as a file: a folder now is good, a file is not.
        Err(_) if dir.is_dir() => set_mode(dir, FOLDER_MODE),
        Err(e) => Err(format!("Could not create `{}`: {e}.", dir.display())),
    }
}

/// Writes `bytes` to `path`, a read-only file ([`FILE_MODE`]).
pub(crate) fn write_file(path: &Path, bytes: impl AsRef<[u8]>) -> Result<(), String> {
    fs::write(path, bytes).map_err(|e| format!("Could not write `{}`: {e}.", path.display()))?;
    set_mode(path, FILE_MODE)
}

/// Copies a release binary into the AppDir, executable by everyone.
pub(crate) fn copy_binary(from: &Path, to: &Path) -> Result<(), String> {
    fs::copy(from, to).map_err(|e| {
        format!(
            "Could not copy `{}` to `{}`: {e}.",
            from.display(),
            to.display()
        )
    })?;
    set_mode(to, PROGRAM_MODE)
}

/// Sets the permission bits of `path` to `mode`.
#[cfg(unix)]
pub(crate) fn set_mode(path: &Path, mode: u32) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).map_err(|e| {
        format!(
            "Could not set the permissions of `{}` to {mode:o}: {e}.",
            path.display()
        )
    })
}

/// Nothing to set: not a Unix system, and the AppImage is not built on one.
#[cfg(not(unix))]
fn set_mode(_path: &Path, _mode: u32) -> Result<(), String> {
    Ok(())
}

/// Marks `path` a program for everyone ([`PROGRAM_MODE`]).
pub(crate) fn executable(path: &Path) -> Result<(), String> {
    set_mode(path, PROGRAM_MODE)
}

/// Makes `link` a symbolic link to `target`, a name beside it.
#[cfg(unix)]
pub(crate) fn link(link: &Path, target: &str) -> Result<(), String> {
    std::os::unix::fs::symlink(target, link)
        .map_err(|e| format!("Could not link `{}` to `{target}`: {e}.", link.display()))
}

/// No symbolic links: not a Unix system, and the AppImage is not built on one.
#[cfg(not(unix))]
fn link(_link: &Path, _target: &str) -> Result<(), String> {
    Err("A .DirIcon link needs a Unix system.".to_owned())
}

/// How many times more [`output_again_while_busy`] starts the program again while the system
/// says it is busy: with [`BUSY_WAIT`] between two tries, at most a second.
#[cfg(all(test, unix))]
const BUSY_TRIES: u32 = 100;

/// How long [`output_again_while_busy`] waits between two tries.
#[cfg(all(test, unix))]
const BUSY_WAIT: std::time::Duration = std::time::Duration::from_millis(10);

/// Runs `command` for a test and gives its output, again while the system says the program is
/// busy. Another test thread that forks while a script is open for writing holds it open in its
/// child for a moment after the writing thread closed it, and in that moment the script a test
/// wrote refuses to run (`Text file busy`, ETXTBSY): the system's moment, not the script's. At
/// most a second is waited for it ([`BUSY_TRIES`] of [`BUSY_WAIT`]); what is still busy then is
/// the error, as any other failure to start is: a test unwraps it where it stands, for clippy
/// allows `unwrap` in a test only, and does not know `all(test, unix)` for one. Only under
/// unix: the file held busy is a shell script, a program by its permission bits there, and only
/// a unix kernel answers `Text file busy`.
#[cfg(all(test, unix))]
pub(crate) fn output_again_while_busy(
    command: &mut Command,
) -> std::io::Result<std::process::Output> {
    let mut tries = 0;
    loop {
        match command.output() {
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy && tries < BUSY_TRIES => {
                tries += 1;
                std::thread::sleep(BUSY_WAIT);
            }
            result => return result,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// [`output_again_while_busy`], as the tests below call it (all of them under unix).
    #[cfg(unix)]
    use super::output_again_while_busy as output;

    /// The command line, as the binary gets it.
    fn cli(args: &[&str]) -> Result<(), String> {
        main(args.iter().map(|arg| (*arg).to_owned()))
    }

    /// Writes an executable shell script: under unix only, where a file is a program by its
    /// permission bits and a script starts from its `#!` line (Windows has neither).
    #[cfg(unix)]
    fn script(path: &Path, text: &str) {
        use std::os::unix::fs::PermissionsExt;
        fs::write(path, text).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    // `Text file busy` is a unix kernel's answer for a program held open for writing: unix only.
    #[test]
    #[cfg(unix)]
    fn a_script_runs_once_the_child_that_holds_it_busy_lets_go() {
        // Another execution context holds the script open for writing, as a forked child of
        // another test thread does for a moment after the script was written and closed:
        // until it lets go the system says the program is busy, and `Command::output` fails.
        let temp = Temp::new("busy");
        let run = temp.path().join("busy.sh");
        script(&run, "#!/bin/sh\necho ran\n");
        let held = File::options().write(true).open(&run).unwrap();
        let error = Command::new(&run).output().unwrap_err();
        assert_eq!(
            error.kind(),
            std::io::ErrorKind::ExecutableFileBusy,
            "{error}"
        );
        // The helper waits for the holder, which lets go a moment from now.
        let (give, take) = std::sync::mpsc::channel::<File>();
        std::thread::spawn(move || {
            let held = take.recv().unwrap();
            std::thread::sleep(std::time::Duration::from_millis(150));
            drop(held);
        });
        give.send(held).unwrap();
        let started = std::time::Instant::now();
        let out = output(&mut Command::new(&run)).unwrap();
        assert!(
            started.elapsed() >= std::time::Duration::from_millis(100),
            "it did not wait for the holder"
        );
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&out.stdout), "ran\n");
    }

    // AppRun is a shell script, run beside a stand-in for zenity found on `PATH`: unix only.
    #[test]
    #[cfg(unix)]
    fn a_window_that_cannot_start_without_a_terminal_says_so_in_a_dialog() {
        // The AppImage as a file manager starts it: no terminal on stderr. The window is a
        // stand-in that fails as the loader does when the system's glibc is too old, and
        // `zenity` a stand-in that writes down what it was asked to show.
        let temp = Temp::new("dialog");
        let here = temp.0.join("AppDir");
        let bin = temp.0.join("bin");
        fs::create_dir_all(here.join("usr/bin")).unwrap();
        fs::create_dir_all(&bin).unwrap();
        script(
            &here.join("usr/bin/gamecraft"),
            "#!/bin/sh\necho \"gamecraft: /lib64/libm.so.6: version GLIBC_2.43 not found\" >&2\nexit 127\n",
        );
        script(
            &bin.join("zenity"),
            &format!(
                "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\n",
                temp.0.join("dialog.txt").display()
            ),
        );
        let run = here.join("AppRun");
        script(&run, &engine_app_run());
        let path = format!(
            "{}:{}",
            bin.display(),
            std::env::var("PATH").unwrap_or_default()
        );
        let out = output(
            std::process::Command::new(&run)
                .env("PATH", path)
                .env("XDG_STATE_HOME", temp.0.join("state")),
        )
        .unwrap();
        assert_eq!(
            out.status.code(),
            Some(127),
            "the window's exit code is kept"
        );
        let dialog = fs::read_to_string(temp.0.join("dialog.txt")).unwrap();
        assert!(dialog.contains("--error"), "{dialog}");
        assert!(
            dialog.contains("GameCraft could not run (exit code 127)"),
            "{dialog}"
        );
        assert!(dialog.contains("GLIBC_2.43 not found"), "{dialog}");
        let log = fs::read_to_string(temp.0.join("state/gamecraft/last-run.log")).unwrap();
        assert!(log.contains("GLIBC_2.43 not found"), "{log}");
    }

    // AppRun is a shell script, a program by its permission bits: unix only.
    #[test]
    #[cfg(unix)]
    fn a_window_that_ends_well_shows_no_dialog_and_a_name_is_quoted() {
        let temp = Temp::new("no-dialog");
        let here = temp.0.join("AppDir");
        let bin = temp.0.join("bin");
        fs::create_dir_all(here.join("usr/bin")).unwrap();
        fs::create_dir_all(&bin).unwrap();
        script(&here.join("usr/bin/gamecraft"), "#!/bin/sh\nexit 0\n");
        script(
            &bin.join("zenity"),
            &format!(
                "#!/bin/sh\ntouch '{}'\n",
                temp.0.join("dialog.txt").display()
            ),
        );
        let run = here.join("AppRun");
        let text = format!(
            "#!/bin/sh\nhere=$(dirname \"$0\")\n{}",
            window_start("It's \"$HOME\"; `x`")
        );
        assert!(text.contains("title='It'\\''s \"$HOME\"; `x`'"), "{text}");
        script(&run, &text);
        let path = format!(
            "{}:{}",
            bin.display(),
            std::env::var("PATH").unwrap_or_default()
        );
        let out = output(
            std::process::Command::new(&run)
                .env("PATH", path)
                .env("XDG_STATE_HOME", temp.0.join("state")),
        )
        .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(!temp.0.join("dialog.txt").exists());
    }

    /// A folder of its own under the temporary folder, removed when dropped.
    struct Temp(PathBuf);

    impl Temp {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("xtask-appimage-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Temp(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// A file that starts as an ELF executable of a machine (`0x3e` is x86_64).
    fn elf(path: &Path, machine: u8, bytes: &[u8]) -> PathBuf {
        let mut header = vec![0x7f, b'E', b'L', b'F', 2, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        header.extend_from_slice(&[2, 0, machine, 0]);
        header.extend_from_slice(bytes);
        fs::write(path, header).unwrap();
        path.to_path_buf()
    }

    #[test]
    fn a_tag_names_the_file_and_a_strange_one_is_refused() {
        for tag in ["v0.1.0", "v0.1.0-rc.1", "v0.1.0_showcase.8", "1.2.3"] {
            check_tag(tag).unwrap_or_else(|e| panic!("{tag} was refused: {e}"));
        }
        assert_eq!(file_name("v0.1.0"), "gamecraft-v0.1.0-x86_64.AppImage");
        for tag in ["", "-v0.1.0", ".v0.1.0", "v0.1.0/x", "v0 1", "v0.1.0\n"] {
            let err = check_tag(tag).expect_err("the tag was taken");
            assert!(
                err.contains(tag.trim()),
                "the error does not name the tag: {err}"
            );
        }
        let long = "v".repeat(65);
        assert!(
            check_tag(&long).is_err(),
            "a tag of 65 characters was taken"
        );
    }

    #[test]
    fn the_elf_header_tells_the_architecture() {
        let temp = Temp::new("elf");
        let x86_64 = elf(&temp.path().join("x86_64"), 0x3e, b"window");
        let aarch64 = elf(&temp.path().join("aarch64"), 0xb7, b"window");
        let script = temp.path().join("script");
        fs::write(&script, b"#!/bin/sh\n").unwrap();
        let short = temp.path().join("short");
        fs::write(&short, b"\x7fELF").unwrap();
        let missing = temp.path().join("missing");
        check_x86_64_elf(&x86_64).unwrap();
        for path in [aarch64, script, short, missing] {
            let err = check_x86_64_elf(&path).expect_err("the file was taken");
            assert!(
                err.contains(path.to_str().unwrap()),
                "the error does not name the file: {err}"
            );
        }
    }

    // An AppDir carries unix permission bits and a `.DirIcon` that is a symbolic link: unix only.
    #[test]
    #[cfg(unix)]
    fn the_appdir_holds_the_window_the_cli_the_launcher_the_desktop_file_and_the_icon() {
        use std::os::unix::fs::PermissionsExt;
        let temp = Temp::new("appdir");
        let release = temp.path().join("release");
        fs::create_dir_all(&release).unwrap();
        let window = elf(&release.join("gamecraft"), 0x3e, b"window");
        let cli = elf(&release.join("gamecraft-cli"), 0x3e, b"cli");
        let appdir = temp.path().join("gamecraft.AppDir");
        write_appdir(&appdir, &[window.clone(), cli.clone()], &engine_desktop()).unwrap();

        assert_eq!(
            fs::read(appdir.join("usr/bin/gamecraft")).unwrap(),
            fs::read(&window).unwrap()
        );
        assert_eq!(
            fs::read(appdir.join("usr/bin/gamecraft-cli")).unwrap(),
            fs::read(&cli).unwrap()
        );
        for program in ["usr/bin/gamecraft", "usr/bin/gamecraft-cli", "AppRun"] {
            let mode = fs::metadata(appdir.join(program))
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o755, "{program} is not a program for everyone");
        }
        // Whatever the build machine's umask: a file of an AppImage is read-only, a folder is.
        for file in [
            "gamecraft.desktop",
            "gamecraft.png",
            "usr/share/licenses/gamecraft/LICENSE",
            "usr/share/licenses/type2-runtime/LICENSE",
        ] {
            let mode = fs::metadata(appdir.join(file))
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o644, "{file} is writable");
        }
        for folder in [
            "usr",
            "usr/bin",
            "usr/share",
            "usr/share/licenses",
            "usr/share/licenses/gamecraft",
            "usr/share/licenses/type2-runtime",
        ] {
            let mode = fs::metadata(appdir.join(folder))
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o755, "{folder} is writable");
        }
        let run = fs::read_to_string(appdir.join("AppRun")).unwrap();
        assert!(run.contains("\"$here/usr/bin/gamecraft-cli\""), "{run}");
        assert!(run.contains("\"$here/usr/bin/gamecraft\""), "{run}");
        assert!(
            run.contains("\"${1-}\" = cli"),
            "AppRun does not dispatch on `cli`: {run}"
        );
        assert!(
            run.starts_with("#!/bin/sh\n"),
            "AppRun is not a shell script: {run}"
        );

        let desktop = fs::read_to_string(appdir.join("gamecraft.desktop")).unwrap();
        for line in [
            "[Desktop Entry]",
            "Type=Application",
            "Name=GameCraft",
            "Exec=gamecraft %F",
            "Icon=gamecraft",
            "Terminal=false",
            "Categories=Game;",
        ] {
            assert!(
                desktop.lines().any(|l| l == line),
                "the desktop file has no `{line}`:\n{desktop}"
            );
        }
        assert_eq!(
            fs::read_link(appdir.join(".DirIcon")).unwrap(),
            Path::new("gamecraft.png")
        );

        let icon = fs::read(appdir.join("gamecraft.png")).unwrap();
        assert_eq!(&icon[..8], b"\x89PNG\r\n\x1a\n", "the icon is not a PNG");
        let width = u32::from_be_bytes(icon[16..20].try_into().unwrap());
        let height = u32::from_be_bytes(icon[20..24].try_into().unwrap());
        assert_eq!(
            (width, height),
            (256, 256),
            "the icon is {width} x {height}"
        );

        let licences = appdir.join("usr/share/licenses");
        assert!(
            fs::read_to_string(licences.join("gamecraft/LICENSE"))
                .unwrap()
                .starts_with("MIT License")
        );
        assert!(
            fs::read_to_string(licences.join("type2-runtime/LICENSE"))
                .unwrap()
                .contains("Copyright (c) 2004-23 probonopd")
        );
    }

    #[test]
    fn the_desktop_file_passes_desktop_file_validate() {
        let file = engine_desktop_file();
        assert!(
            file.starts_with("[Desktop Entry]"),
            "there is no desktop file: {file:?}"
        );
        let Some(validate) = find_program("desktop-file-validate") else {
            eprintln!("desktop-file-validate is not on PATH: skipped");
            return;
        };
        let temp = Temp::new("validate");
        let path = temp.path().join("gamecraft.desktop");
        fs::write(&path, &file).unwrap();
        let out = Command::new(validate).arg(&path).output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            out.stderr.is_empty(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    #[test]
    fn the_hash_is_read_from_the_first_field_of_sha256sum() {
        assert_eq!(
            parse_sha256sum(
                "BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD  file\n"
            )
            .unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        for text in [
            "",
            "sha256sum: file: No such file\n",
            "ba78 file\n",
            "ba7816bf8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015ADG  file\n",
        ] {
            assert!(
                parse_sha256sum(text).is_err(),
                "`{text}` was taken as a hash"
            );
        }
        if find_program("sha256sum").is_none() {
            eprintln!("sha256sum is not on PATH: the rest is skipped");
            return;
        }
        let temp = Temp::new("sha256");
        let path = temp.path().join("abc");
        fs::write(&path, b"abc").unwrap();
        assert_eq!(
            sha256(&path).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let missing = temp.path().join("missing");
        assert!(sha256(&missing).is_err());
    }

    #[test]
    fn a_file_of_another_hash_is_refused() {
        let temp = Temp::new("pinned");
        let path = temp.path().join("abc");
        fs::write(&path, b"abc").unwrap();
        let pinned = Pinned {
            file: "abc",
            url: "https://example.invalid/abc",
            sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            env: "GAMECRAFT_TEST",
        };
        pinned.check(&path).unwrap();
        fs::write(&path, b"abd").unwrap();
        let err = pinned.check(&path).expect_err("another content was taken");
        assert!(
            err.contains("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"),
            "{err}"
        );
        assert!(
            err.contains("a52d159f262b2c6ddb724a61840befc36eb30c88877a4030b65cbe86298449c9"),
            "{err}"
        );
        assert!(err.contains("https://example.invalid/abc"), "{err}");
    }

    #[test]
    fn the_command_line_needs_a_tag_and_a_folder() {
        let err = cli(&[]).expect_err("no arguments were taken");
        assert!(err.contains("the tag is missing"), "{err}");
        let err = cli(&["--tag"]).expect_err("a tag without a value was taken");
        assert!(err.contains("`--tag` needs a value"), "{err}");
        let err = cli(&["--out", "dist"]).expect_err("a command without a tag was taken");
        assert!(err.contains("the tag is missing"), "{err}");
        let err = cli(&["--tag", "v0.1.0"]).expect_err("a command without a folder was taken");
        assert!(err.contains("the output folder is missing"), "{err}");
        let err = cli(&["--tag", "v0.1.0", "--out", "dist", "--sign"])
            .expect_err("an unknown option was taken");
        assert!(err.contains("unknown option `--sign`"), "{err}");
        let err = cli(&["v0.1.0"]).expect_err("a bare tag was taken");
        assert!(err.contains("`v0.1.0` is neither"), "{err}");
    }

    #[test]
    fn a_strange_tag_is_refused_before_a_file_is_read() {
        let err = run("../v0.1.0", "dist").expect_err("a path was taken as a tag");
        assert!(err.contains("not a name"), "{err}");
    }

    #[test]
    fn a_missing_binary_says_how_it_is_built() {
        let temp = Temp::new("missing-binary");
        let err = binaries(temp.path()).expect_err("binaries without a build were found");
        assert!(
            err.contains("cargo build --locked --release -p gamecraft-cli -p gamecraft"),
            "{err}"
        );
    }

    #[test]
    fn a_program_of_the_path_is_found_and_another_is_not() {
        assert!(find_program("sh").is_some(), "`sh` was not found on PATH");
        assert!(find_program("gamecraft-no-such-program").is_none());
    }

    #[test]
    fn a_missing_program_names_its_package() {
        let err = need("gamecraft-no-such-program", "some-package")
            .expect_err("a missing program was found");
        assert!(
            err.contains("`gamecraft-no-such-program` is not on PATH"),
            "{err}"
        );
        assert!(err.contains("some-package"), "{err}");
    }

    #[test]
    fn the_packer_is_told_the_architecture_the_version_and_the_runtime() {
        let command = pack_command(
            Path::new("/cache/appimagetool"),
            Path::new("/cache/runtime"),
            Path::new("/target/appimage/gamecraft.AppDir"),
            Path::new("/repo/dist/gamecraft-v0.1.0-x86_64.AppImage"),
            "v0.1.0",
        );
        let args = command
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        assert_eq!(
            args,
            [
                "--appimage-extract-and-run",
                "--no-appstream",
                "--mksquashfs-opt",
                "-no-xattrs",
                "--runtime-file",
                "/cache/runtime",
                "/target/appimage/gamecraft.AppDir",
                "/repo/dist/gamecraft-v0.1.0-x86_64.AppImage",
            ]
        );
        assert_eq!(
            command
                .get_envs()
                .find(|(k, _)| *k == "ARCH")
                .map(|(_, v)| v.map(|v| v.to_string_lossy().into_owned())),
            Some(Some("x86_64".into()))
        );
        assert_eq!(
            command
                .get_envs()
                .find(|(k, _)| *k == "VERSION")
                .map(|(_, v)| v.map(|v| v.to_string_lossy().into_owned())),
            Some(Some("v0.1.0".into()))
        );
        assert_eq!(command.get_program(), "/cache/appimagetool");
    }
}
