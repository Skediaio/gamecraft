//! The native command line:
//! `gamecraft [world.gamecraft] [--stdin] [--control PATH] [--quality low|medium|high]
//! [--shadow-filter F] [--view first|third] [--follow NAME]`.

use gamecraft_render::{Quality, ShadowFilter};
use gamecraft_world::ViewMode;
use std::path::PathBuf;

/// The usage, as `--help` prints it.
pub const USAGE: &str = "\
Usage: gamecraft [world.gamecraft | PROJECT] [--stdin] [--control PATH] [--quality low|medium|high]
                  [--view first|third] [--follow NAME] [--pack DIR]
                  [--shadow-filter hard|pcf4|pcf9|pcf16|pcss [--shadow-radius M]]

Opens a window in which you walk a character of the world: the first character (by id), or the
one --follow names. The window starts in the view the world names (its `view` setting), or in
the one --view names. A folder is a project: its packs are layered and its models drawn from
their assets. A world file's models come from the nearest pack.json above it, from the assets/
beside it (`project export --with-assets` wrote it), or from --pack DIR. Without a world, the
engine's example valley opens.

  --stdin            read JSON-lines requests on stdin (the protocol of `gamecraft-cli serve`),
                     run them between frames and answer on stdout
  --control PATH     listen on a Unix domain socket at PATH (over a stale one) and answer the
                     same JSON-lines requests there, one connection at a time; an MCP client
                     attaches with `gamecraft-cli mcp --bridge PATH`
  --pack DIR         with a world file: the pack whose assets/ holds its models (a folder with
                     a pack.json), instead of the nearest pack.json above the file or the
                     assets/ beside it
  --quality <q>      live frames' effects: low, medium (default) or high
  --shadow-filter F  how the sun's shadows are filtered, over the quality's own: hard, pcf4,
                     pcf9, pcf16 (16 taps over --shadow-radius metres, 0.03 by default) or pcss
                     (soft shadows: a penumbra that grows with the distance to the occluder, at
                     most --shadow-radius metres, 0.15 by default)
  --shadow-radius M  with --shadow-filter pcf16 or pcss: the penumbra's radius in the world, 0 to 1
  --invert-look      a gamepad's right stick pushed up looks down
  --view <v>         first or third person, whatever view the world starts in; a world that
                     forbids the third person (its `view` setting) refuses --view third
  --follow NAME      the character the camera follows, by its name (default: the first
                     character by id); a name no character has is refused
  --help             print this
  --version          print the version and stop, before a window opens

Keys: W/S forward and back, A/D strafe, Shift run, Space jump, E interact, mouse look (click
the window to lock the pointer, Esc releases it), F1 first or third person (where the world
allows the third), F5 restart (in the starting view again), P pause.
Gamepad: left stick walks, right stick looks, stick click or left trigger runs, south button
jumps, west interacts, right trigger fires, start pauses, select switches the view.";

/// The flags it knows, for the nearest name in an error.
const FLAGS: [&str; 11] = [
    "--stdin",
    "--control",
    "--quality",
    "--invert-look",
    "--view",
    "--follow",
    "--pack",
    "--shadow-filter",
    "--shadow-radius",
    "--help",
    "--version",
];

/// What the command line asks for.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Args {
    /// The world file or project folder; `None` opens the example world.
    pub world: Option<PathBuf>,
    /// With a world file: the pack whose assets hold its models; `None` is the nearest
    /// `pack.json` above the file.
    pub pack: Option<PathBuf>,
    /// Read the control protocol on stdin.
    pub stdin: bool,
    /// Listen on a Unix domain socket at this path for the control protocol (native, Unix);
    /// `None` for no socket.
    pub control: Option<PathBuf>,
    /// The live frames' quality.
    pub quality: Quality,
    /// How the sun's shadows are filtered in live frames, over the quality's own; `None` as
    /// the quality does.
    pub shadow_filter: Option<ShadowFilter>,
    /// A gamepad's right stick pushed up looks down.
    pub invert_look: bool,
    /// The view to start in (`--view`); `None` is the view the world says it starts in.
    pub view: Option<ViewMode>,
    /// The character to follow by name (`--follow`); `None` is the first character by id.
    pub follow: Option<String>,
    /// Print the usage and stop.
    pub help: bool,
    /// Print the version and stop, before a window opens (`--version` or `-V`).
    pub version: bool,
}

/// Reads the arguments (without the program's name). The error names the argument and what is
/// allowed.
pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Args, String> {
    let mut out = Args::default();
    let (mut shadow_filter, mut shadow_radius) = (None, None);
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--stdin" => out.stdin = true,
            "--invert-look" => out.invert_look = true,
            "--control" => {
                let value = args.next().ok_or_else(|| {
                    "--control needs a value: the path of the socket to listen on, for example                      /tmp/gamecraft.sock"
                        .to_string()
                })?;
                out.control = Some(PathBuf::from(value));
            }
            "--view" => {
                let value = args
                    .next()
                    .ok_or_else(|| "--view needs a value: first or third".to_string())?;
                out.view = Some(
                    ViewMode::parse(&value)
                        .ok_or_else(|| format!("`--view {value}` must be first or third"))?,
                );
            }
            "--follow" => {
                let value = args.next().ok_or_else(|| {
                    "--follow needs a value: the name of a character of the world".to_string()
                })?;
                out.follow = Some(value);
            }
            "--pack" => {
                let value = args
                    .next()
                    .ok_or_else(|| "--pack needs a value: the folder of a pack".to_string())?;
                out.pack = Some(PathBuf::from(value));
            }
            "--help" | "-h" => out.help = true,
            "--version" | "-V" => out.version = true,
            "--quality" => {
                let value = args
                    .next()
                    .ok_or_else(|| "--quality needs a value: low, medium or high".to_string())?;
                out.quality = Quality::parse(&value)?;
            }
            "--shadow-filter" => {
                let value = args.next().ok_or_else(|| {
                    "--shadow-filter needs a value: hard, pcf4, pcf9, pcf16 or pcss".to_string()
                })?;
                shadow_filter = Some(value);
            }
            "--shadow-radius" => {
                let value = args.next().ok_or_else(|| {
                    "--shadow-radius needs a value: metres from 0 to 1".to_string()
                })?;
                let radius: f64 = value.parse().map_err(|_| {
                    format!("--shadow-radius {value} must be a number of metres from 0 to 1")
                })?;
                shadow_radius = Some(radius);
            }
            flag if flag.starts_with('-') => {
                let nearest = FLAGS
                    .iter()
                    .min_by_key(|f| distance(f, flag))
                    .map(|f| format!("; did you mean {f}?"))
                    .unwrap_or_default();
                return Err(format!("unknown option {flag}{nearest} (see --help)"));
            }
            path => {
                if let Some(first) = &out.world {
                    return Err(format!(
                        "a second world {path} was given after {}; open one world at a time",
                        first.display()
                    ));
                }
                out.world = Some(PathBuf::from(path));
            }
        }
    }
    if shadow_filter.is_none() && shadow_radius.is_some() {
        return Err(
            "--shadow-radius goes with --shadow-filter pcf16 or pcss; name one of those".into(),
        );
    }
    if let Some(name) = shadow_filter {
        // The filter's errors name the protocol's parameters; here they are flags.
        out.shadow_filter = Some(ShadowFilter::parse(&name, shadow_radius).map_err(|e| {
            e.replace("`shadow_radius_m`", "--shadow-radius")
                .replace("`shadow_filter`", "--shadow-filter")
        })?);
    }
    Ok(out)
}

/// Edit distance between two short strings.
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut previous = row.first().copied().unwrap_or(0);
        if let Some(first) = row.first_mut() {
            *first = i + 1;
        }
        for (j, cb) in b.iter().enumerate() {
            let above = row.get(j + 1).copied().unwrap_or(usize::MAX);
            let left = row.get(j).copied().unwrap_or(usize::MAX);
            let diagonal = previous + usize::from(ca != *cb);
            previous = above;
            if let Some(cell) = row.get_mut(j + 1) {
                *cell = diagonal
                    .min(above.saturating_add(1))
                    .min(left.saturating_add(1));
            }
        }
    }
    row.last().copied().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::{FLAGS, USAGE, parse};

    #[test]
    fn the_usage_names_every_flag() {
        for flag in FLAGS {
            assert!(USAGE.contains(flag), "the usage does not name {flag}");
        }
    }

    #[test]
    fn the_version_is_printed_before_a_window_opens() {
        for raw in [
            vec!["--version"],
            vec!["-V"],
            vec!["--quality", "low", "--version"],
        ] {
            let args = parse(raw.iter().map(|arg| (*arg).to_owned())).unwrap();
            assert!(args.version, "{raw:?} does not ask for the version");
            assert!(!args.help, "{raw:?} is not --help");
        }
        for raw in [vec!["--help"], vec![], vec!["world.gamecraft"]] {
            let args = parse(raw.iter().map(|arg| (*arg).to_owned())).unwrap();
            assert!(!args.version, "{raw:?} asks for the version");
        }
    }
}
