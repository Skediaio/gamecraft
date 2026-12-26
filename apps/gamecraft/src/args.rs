//! The native command line:
//! `gamecraft [world.gamecraft] [--stdin] [--control PATH] [--quality low|medium|high]
//! [--shadow-filter F] [--view first|third] [--follow NAME] [--fov DEG] [--volume V] [--mute]
//! [--lang TAG] [--ui-scale S] [--palette P] [--reduce-motion] [--play] [--net URL]
//! [--plan FILE]`. [`parse_fov`] also reads the browser's `?fov=`; the settings flags have `?lang=`,
//! `?ui_scale=`, `?palette=` and `?reduce_motion=` there (`docs/design/locale.md`), and
//! `?play=` skips the start menu as `--play` does.

use gamecraft_project::{Settings, lang_parse, palette_parse, reduce_motion_parse, ui_scale_parse};
use gamecraft_render::{Quality, ShadowFilter};
use gamecraft_world::ViewMode;
use gamecraft_world::limits::{VIEW_FOV_MAX_DEG, VIEW_FOV_MIN_DEG};
use std::path::PathBuf;

/// The usage, as `--help` prints it.
pub const USAGE: &str = "\
Usage: gamecraft [world.gamecraft | PROJECT] [--stdin] [--control PATH] [--quality low|medium|high]
                  [--view first|third] [--follow NAME] [--fov DEG] [--pack DIR]
                  [--shadow-filter hard|pcf4|pcf9|pcf16|pcss [--shadow-radius M]]
                  [--volume 0..1] [--mute] [--lang TAG] [--ui-scale S] [--palette P]
                  [--reduce-motion] [--play] [--net URL] [--plan FILE]

Opens a window in which you walk a character of the world: the first character (by id), or the
one --follow names. The window starts in the view the world names (its `view` setting), or in
the one --view names. A folder is a project: its packs are layered and its models drawn from
their assets. A world file's models come from the nearest pack.json above it, from the assets/
beside it (`project export --with-assets` wrote it), or from --pack DIR. Without a world, the
game an export put beside the program opens (game.gamecraft.json, docs/releasing.md,
Exporting a game), else the engine's example valley.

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
  --fov <deg>        your own vertical field of view, 30 to 120 degrees, in both views (default:
                     the world's, `view.fov_y_deg`, else 70)
  --volume <v>       how loud the window sounds what its listener hears, 0 to 1 (default: the
                     Master volume the pause menu kept, else 1);
                     M mutes and unmutes while it runs
  --mute             start muted
  --lang <tag>       the language of the interface, a tag such as nl-BE, for this run only: it
                     is not kept (default: the system's, else en); --lang system takes it back
  --ui-scale <s>     the size of the HUD, the menus and their text, 0.75 to 2 (default 1)
  --palette <p>      the colours of the interface: default, deuteranopia, protanopia,
                     tritanopia or high_contrast
  --reduce-motion    no camera kick for effect; --no-reduce-motion turns it off
  --play             start playing at once, over the start menu (which waits for Play)
  --net URL          join, as a client, the session a server serves at URL (ws://HOST:PORT/),
                     which serves this world (`gamecraft-cli serve --net` or a window's
                     net.host): the window plays the character the server gives its seat, in
                     the server's world, until net.leave
  --plan FILE        with --net: follow a seat's plan (docs/design/networking.md, *As built:
                     step 10*), a JSON list of steps an agent playing this seat does (walk to,
                     take, put down, wait until near, send a command), against what the window
                     is shown; its input is the window's while it runs, and the keys are back
                     once it is done. The page reads one from `?plan=<url>`
  --help             print this
  --version          print the version and stop, before a window opens

Keys: W/S forward and back, A/D strafe, Shift run, Space jump, E or F interact (beside a
vehicle: get in; seated: get out), mouse look (click the window to lock the pointer, Esc
releases it), F1 first or third person (where the world allows the third), F5 quick save, F9
quick load, F6 restart, P pause, M mute, F3 what the frames cost (in the title bar).
Seated: W drives, S brakes then reverses once
stopped, A/D steer, Space handbrake, R/T next and previous seat.
Gamepad: left stick walks, right stick looks, stick click or left trigger runs, south button
jumps, west interacts, right trigger fires, start pauses, select switches the view.";

/// The flags it knows, for the nearest name in an error.
const FLAGS: [&str; 22] = [
    "--stdin",
    "--control",
    "--quality",
    "--invert-look",
    "--view",
    "--follow",
    "--fov",
    "--lang",
    "--ui-scale",
    "--palette",
    "--reduce-motion",
    "--no-reduce-motion",
    "--pack",
    "--shadow-filter",
    "--shadow-radius",
    "--volume",
    "--mute",
    "--play",
    "--net",
    "--plan",
    "--help",
    "--version",
];

/// What the command line asks for.
#[derive(Clone, Debug, PartialEq)]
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
    /// Whether `--quality` was given: it lies over the player's own for the run.
    pub quality_asked: bool,
    /// How the sun's shadows are filtered in live frames, over the quality's own; `None` as
    /// the quality does.
    pub shadow_filter: Option<ShadowFilter>,
    /// A gamepad's right stick pushed up looks down.
    pub invert_look: bool,
    /// The view to start in (`--view`); `None` is the view the world says it starts in.
    pub view: Option<ViewMode>,
    /// The character to follow by name (`--follow`); `None` is the first character by id.
    pub follow: Option<String>,
    /// The player's own vertical field of view in degrees (`--fov`), over the world's
    /// (`view.fov_y_deg`); `None` is the world's.
    pub fov: Option<f64>,
    /// The language of the interface (`--lang`), over the player's settings; `None` leaves
    /// them. `--lang system` is `Some(None)`: the system's language.
    pub lang: Option<Option<String>>,
    /// The size of the text (`--ui-scale`), over the player's settings; `None` leaves them.
    pub ui_scale: Option<f64>,
    /// The colour palette (`--palette`), over the player's settings; `None` leaves them.
    pub palette: Option<gamecraft_project::Palette>,
    /// Reduced motion (`--reduce-motion`), over the player's settings; `None` leaves them.
    pub reduce_motion: Option<bool>,
    /// How loud the window sounds what its listener hears, 0 to 1 (`--volume`), over the
    /// player's own saved Master volume (the pause menu's slider); `None` is the saved one,
    /// else 1.
    pub volume: Option<f32>,
    /// Start muted.
    pub mute: bool,
    /// Play at once, over the start menu (`--play`).
    pub play: bool,
    /// Join, as a client, the server at this address (`--net`, `ws://HOST:PORT/`); `None`
    /// plays the window's own world.
    pub net: Option<String>,
    /// Follow a seat's plan in the joined session (`--plan FILE`); `None` plays the keys.
    pub plan: Option<PathBuf>,
    /// Print the usage and stop.
    pub help: bool,
    /// Print the version and stop, before a window opens (`--version` or `-V`).
    pub version: bool,
}

impl Default for Args {
    /// Nothing asked for: the example world, the medium quality, the sound at full volume.
    fn default() -> Args {
        Args {
            world: None,
            pack: None,
            stdin: false,
            control: None,
            quality: Quality::default(),
            quality_asked: false,
            shadow_filter: None,
            invert_look: false,
            view: None,
            follow: None,
            fov: None,
            lang: None,
            ui_scale: None,
            palette: None,
            reduce_motion: None,
            volume: None,
            mute: false,
            play: false,
            net: None,
            plan: None,
            help: false,
            version: false,
        }
    }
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
            "--mute" => out.mute = true,
            "--play" => out.play = true,
            "--plan" => {
                let value = args.next().ok_or_else(|| {
                    "--plan needs a value: the file of a seat's plan, like --plan \
                     examples/hearthward/plans/first-keeper.json"
                        .to_string()
                })?;
                out.plan = Some(PathBuf::from(value));
            }
            "--net" => {
                let value = args.next().ok_or_else(|| {
                    "--net needs a value: the address of the server, like --net \
                     ws://127.0.0.1:7000/"
                        .to_string()
                })?;
                out.net = Some(value);
            }
            "--volume" => {
                let value = args.next().ok_or_else(|| {
                    "--volume needs a value: 0 to 1, like --volume 0.5".to_string()
                })?;
                let volume: f32 = value
                    .parse()
                    .map_err(|_| format!("--volume {value} must be a number from 0 to 1"))?;
                if !(0.0..=1.0).contains(&volume) {
                    return Err(format!("--volume {value} must be from 0 to 1"));
                }
                out.volume = Some(volume);
            }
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
            "--fov" => {
                let value = args.next().ok_or_else(|| {
                    format!(
                        "--fov needs a value: the vertical field of view in degrees, \
                         {VIEW_FOV_MIN_DEG} to {VIEW_FOV_MAX_DEG}, like --fov 90"
                    )
                })?;
                out.fov = Some(parse_fov(&value).map_err(|e| format!("--fov {e}"))?);
            }
            "--lang" => {
                let value = args.next().ok_or_else(|| {
                    "--lang needs a value: a language tag such as nl-BE, or system".to_string()
                })?;
                out.lang = Some(parse_lang(&value).map_err(|e| format!("--lang {e}"))?);
            }
            "--ui-scale" => {
                let value = args.next().ok_or_else(|| {
                    "--ui-scale needs a value: a number from 0.75 to 2, like --ui-scale 1.5"
                        .to_string()
                })?;
                out.ui_scale = Some(ui_scale_parse(&value).map_err(|e| format!("--ui-scale {e}"))?);
            }
            "--palette" => {
                let value = args.next().ok_or_else(|| {
                    "--palette needs a value: default, deuteranopia, protanopia, tritanopia or \
                     high_contrast"
                        .to_string()
                })?;
                out.palette = Some(palette_parse(&value).map_err(|e| format!("--palette {e}"))?);
            }
            "--reduce-motion" => out.reduce_motion = Some(true),
            "--no-reduce-motion" => out.reduce_motion = Some(false),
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
                out.quality_asked = true;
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

/// A language from text (the native `--lang` and the browser's `?lang=`): a tag such as
/// `nl-BE`, canonical, or `system` for the system's own language (`None`). The error says what
/// is wrong and what is allowed.
pub fn parse_lang(text: &str) -> Result<Option<String>, String> {
    let value = text.trim();
    if value.eq_ignore_ascii_case("system") {
        return Ok(None);
    }
    lang_parse(value).map(Some)
}

impl Args {
    /// Gives `game` the player's own controls, volumes and settings, and lays what the flags
    /// ask for this run over them: `--volume` over the saved Master volume, `--quality` over
    /// the player's own.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn dress(&self, game: &mut crate::game::Game) {
        game.load_user_controls();
        game.load_player_mix(self.volume);
        game.load_user_settings();
        match self.settings_over(game.session().settings()) {
            Ok(settings) => game.session_mut().set_settings(settings),
            Err(e) => crate::app::tell(&e),
        }
        if self.quality_asked {
            game.set_quality_over(self.quality);
        }
    }

    /// The settings the flags ask for, over `settings`; what no flag names stays. The error
    /// names the setting.
    pub fn settings_over(&self, settings: &Settings) -> Result<Settings, String> {
        let mut out = settings.clone();
        if let Some(lang) = &self.lang {
            out.set_lang(lang.as_deref())?;
        }
        if let Some(scale) = self.ui_scale {
            out.set_ui_scale(scale)?;
        }
        if let Some(palette) = self.palette {
            out.palette = palette;
        }
        if let Some(on) = self.reduce_motion {
            out.reduce_motion = on;
        }
        Ok(out)
    }
}

/// The settings the page's address asks for (`?lang=`, `?ui_scale=`, `?palette=`,
/// `?reduce_motion=`; `get` reads a parameter), over `settings`. A value that is wrong is told
/// (the second of the pair, one line each, naming the parameter) and leaves the setting.
pub fn settings_from_query(
    get: &dyn Fn(&str) -> Option<String>,
    settings: &Settings,
) -> (Settings, Vec<String>) {
    let mut out = settings.clone();
    let mut told = Vec::new();
    if let Some(text) = get("lang") {
        match parse_lang(&text) {
            Ok(lang) => out.lang = lang,
            Err(e) => told.push(format!("?lang={e}; the player's own language is used")),
        }
    }
    if let Some(text) = get("ui_scale") {
        match ui_scale_parse(&text) {
            Ok(scale) => out.ui_scale = scale,
            Err(e) => told.push(format!("?ui_scale={e}; the player's own size is used")),
        }
    }
    if let Some(text) = get("palette") {
        match palette_parse(&text) {
            Ok(palette) => out.palette = palette,
            Err(e) => told.push(format!("?palette={e}; the player's own palette is used")),
        }
    }
    if let Some(text) = get("reduce_motion") {
        match reduce_motion_parse(&text) {
            Ok(on) => out.reduce_motion = on,
            Err(e) => told.push(format!(
                "?reduce_motion={e}; the player's own setting is used"
            )),
        }
    }
    (out, told)
}

/// A vertical field of view in degrees, 30 to 120, from text (the native `--fov` and the
/// browser's `?fov=`). The error says what is wrong and what is allowed.
pub fn parse_fov(text: &str) -> Result<f64, String> {
    let value = text.trim();
    match value.parse::<f64>() {
        Ok(degrees)
            if degrees.is_finite() && (VIEW_FOV_MIN_DEG..=VIEW_FOV_MAX_DEG).contains(&degrees) =>
        {
            Ok(degrees)
        }
        Ok(_) => Err(format!(
            "{value} must be from {VIEW_FOV_MIN_DEG} to {VIEW_FOV_MAX_DEG} degrees, like 90"
        )),
        Err(_) => Err(format!(
            "`{value}` is not a number of degrees; give {VIEW_FOV_MIN_DEG} to \
             {VIEW_FOV_MAX_DEG}, like 90"
        )),
    }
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
    use gamecraft_project::Settings;

    #[test]
    fn the_usage_names_every_flag() {
        for flag in FLAGS {
            assert!(USAGE.contains(flag), "the usage does not name {flag}");
        }
    }

    #[test]
    fn the_plan_flag_names_a_file_and_the_net_flag_an_address() {
        let args = parse(
            [
                "--net",
                "ws://127.0.0.1:7000/",
                "--plan",
                "plans/first-keeper.json",
            ]
            .map(str::to_owned),
        )
        .unwrap();
        assert_eq!(args.net.as_deref(), Some("ws://127.0.0.1:7000/"));
        assert_eq!(
            args.plan.as_deref(),
            Some(std::path::Path::new("plans/first-keeper.json"))
        );
        assert_eq!(parse(Vec::new()).unwrap().plan, None, "no plan by default");
        for (raw, said) in [
            (vec!["--plan"], "--plan needs a value"),
            (vec!["--net"], "--net needs a value"),
        ] {
            let e = parse(raw.iter().map(|arg| (*arg).to_owned())).unwrap_err();
            assert!(e.contains(said), "{raw:?}: {e}");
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

    #[test]
    fn the_field_of_view_flag_is_read_and_refused_when_wrong() {
        let args = parse(["--fov", "90"].map(str::to_owned)).unwrap();
        assert_eq!(args.fov, Some(90.0));
        let args = parse(["world.gamecraft", "--fov", " 30 "].map(str::to_owned)).unwrap();
        assert_eq!(args.fov, Some(30.0));
        assert_eq!(parse(Vec::new()).unwrap().fov, None, "the world's own");
        assert_eq!(super::parse_fov("120").unwrap(), 120.0);
        for raw in [
            vec!["--fov"],
            vec!["--fov", "wide"],
            vec!["--fov", "29"],
            vec!["--fov", "121"],
            vec!["--fov", "nan"],
        ] {
            let e = parse(raw.iter().map(|arg| (*arg).to_owned())).unwrap_err();
            assert!(
                e.starts_with("--fov ") && e.contains("30 to 120"),
                "{raw:?}: {e}"
            );
        }
        for (text, said) in [
            ("200", "200 must be from 30 to 120 degrees"),
            ("wide", "`wide` is not a number of degrees; give 30 to 120"),
        ] {
            let e = super::parse_fov(text).unwrap_err();
            assert!(e.contains(said), "{text}: {e}");
        }
    }

    #[test]
    fn the_settings_flags_are_read_and_lay_over_the_players_settings() {
        let args = parse(
            [
                "--lang",
                "nl-be",
                "--ui-scale",
                "1.5",
                "--palette",
                "tritanopia",
                "--reduce-motion",
            ]
            .map(str::to_owned),
        )
        .unwrap();
        assert_eq!(args.lang, Some(Some("nl-BE".into())));
        assert_eq!(args.ui_scale, Some(1.5));
        assert_eq!(args.palette, Some(gamecraft_project::Palette::Tritanopia));
        assert_eq!(args.reduce_motion, Some(true));
        let over = args.settings_over(&Settings::default()).unwrap();
        assert_eq!(over.lang.as_deref(), Some("nl-BE"));
        assert_eq!(over.ui_scale, 1.5);
        assert!(over.reduce_motion);
        // Nothing named leaves the player's settings; `system` takes the language back.
        let args = parse(Vec::new()).unwrap();
        let kept = Settings {
            lang: Some("fr".into()),
            ui_scale: 2.0,
            ..Settings::default()
        };
        assert_eq!(args.settings_over(&kept).unwrap(), kept);
        let args = parse(["--lang", "system", "--no-reduce-motion"].map(str::to_owned)).unwrap();
        assert_eq!(args.lang, Some(None));
        let over = args.settings_over(&kept).unwrap();
        assert_eq!(over.lang, None);
        assert_eq!(over.ui_scale, 2.0);
        for (raw, said) in [
            (vec!["--lang"], "--lang needs a value"),
            (vec!["--lang", "dutch language"], "--lang `dutch language`"),
            (vec!["--ui-scale"], "--ui-scale needs a value"),
            (
                vec!["--ui-scale", "3"],
                "--ui-scale 3 must be from 0.75 to 2",
            ),
            (vec!["--palette"], "--palette needs a value"),
            (
                vec!["--palette", "sepia"],
                "--palette `sepia` is not a palette",
            ),
        ] {
            let e = parse(raw.iter().map(|arg| (*arg).to_owned())).unwrap_err();
            assert!(e.contains(said), "{raw:?}: {e}");
        }
        assert_eq!(super::parse_lang(" System ").unwrap(), None);
        assert_eq!(
            super::parse_lang("EN").unwrap(),
            Some("en".to_string()),
            "a tag is canonical"
        );
    }

    #[test]
    fn the_sound_flags_are_read_and_refused_when_wrong() {
        let args = parse(["--mute", "--volume", "0.25"].map(str::to_owned)).unwrap();
        assert!(args.mute);
        assert!(!args.play, "the start menu waits for Play by default");
        let play = parse(["--play"].map(str::to_owned)).unwrap();
        assert!(play.play);
        assert_eq!(args.volume, Some(0.25));
        let args = parse(Vec::new()).unwrap();
        assert_eq!(args.volume, None);
        assert!(!args.mute);
        for raw in [
            vec!["--volume"],
            vec!["--volume", "loud"],
            vec!["--volume", "1.5"],
            vec!["--volume", "-1"],
        ] {
            let e = parse(raw.iter().map(|arg| (*arg).to_owned())).unwrap_err();
            assert!(e.contains("--volume"), "{raw:?}: {e}");
        }
    }
}
