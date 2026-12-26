//! The player's settings of the picture as a window takes them up (`docs/design/ui.md`, *The
//! player's settings in a menu*): what the session's settings ask of the renderer, the surface
//! and the window ([`Display`]), the frames a second at most ([`FrameLimiter`]), and what a
//! window tells the session it can change ([`host_settings`]).

use gamecraft_engine::Session;
use gamecraft_project::player::size_parse;
use gamecraft_project::{HostOffer, HostSettings, PlayerSetting, PlayerValue};
use gamecraft_render::{LiveTuning, Quality};
use std::time::Duration;
use web_time::Instant;

/// How the window lies on the display.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WindowMode {
    /// A window among the others.
    #[default]
    Windowed,
    /// Over the whole display, in the display's own mode.
    Borderless,
    /// The display is the window's, in a mode of the size asked.
    Fullscreen,
}

/// What the settings ask of the window and its picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Display {
    /// The effects of the live frames.
    pub quality: Quality,
    /// What lies over the quality's own.
    pub tuning: LiveTuning,
    /// A frame waits for the display.
    pub vsync: bool,
    /// Frames a second at most.
    pub frame_limit: Option<u32>,
    /// How the window lies on the display.
    pub mode: WindowMode,
    /// The size asked; `None`: as it is.
    pub resolution: Option<[u32; 2]>,
}

impl Display {
    /// What the session's settings ask now.
    pub fn of(session: &Session) -> Display {
        // What the browser or the display decides is as it is, whatever a kept file says.
        let value = |setting| {
            session
                .player_fixed(setting)
                .is_none()
                .then(|| session.player_value(setting))
                .flatten()
        };
        // Only what the player or the game asked lies over the quality: its own share stays the
        // quality's.
        let asked = |setting| session.setting_given(setting);
        let quality_of = |value: Option<&PlayerValue>| {
            value
                .and_then(PlayerValue::name)
                .and_then(|name| Quality::parse(name).ok())
        };
        Display {
            quality: quality_of(value(PlayerSetting::Quality).as_ref()).unwrap_or_default(),
            tuning: LiveTuning {
                render_scale: asked(PlayerSetting::RenderScale).and_then(PlayerValue::number),
                shadows: quality_of(asked(PlayerSetting::Shadows)),
                draw_distance: asked(PlayerSetting::DrawDistance)
                    .and_then(PlayerValue::number)
                    .unwrap_or(1.0),
            },
            vsync: value(PlayerSetting::Vsync)
                .and_then(|v| v.switch())
                .unwrap_or(true),
            frame_limit: value(PlayerSetting::FrameLimit)
                .and_then(|v| v.name()?.parse().ok())
                .filter(|n| *n > 0),
            mode: match value(PlayerSetting::WindowMode)
                .as_ref()
                .and_then(PlayerValue::name)
            {
                Some("borderless") => WindowMode::Borderless,
                Some("fullscreen") => WindowMode::Fullscreen,
                _ => WindowMode::Windowed,
            },
            resolution: value(PlayerSetting::Resolution).and_then(|v| size_parse(v.name()?)),
        }
    }
}

/// What a window tells the session of the settings: what each is while nobody chose one, the
/// `sizes` of its display, and what it cannot change. `in_browser`: the page lies in a tab
/// whose size and frames are the browser's.
pub fn host_settings(display: &Display, sizes: &[[u32; 2]], in_browser: bool) -> HostSettings {
    let now = |value| HostOffer {
        now: Some(value),
        ..HostOffer::default()
    };
    let name = |quality: Quality| PlayerValue::Name(quality.name().to_string());
    let mut out = HostSettings::from([
        (
            PlayerSetting::RenderScale,
            now(PlayerValue::Number(display.quality.render_scale())),
        ),
        (
            PlayerSetting::Shadows,
            now(name(display.quality.shadow_level())),
        ),
        // VisionCraft has one detail for every plant (`docs/roadmap.md`).
        (
            PlayerSetting::Plants,
            HostOffer::fixed("setting.fixed.renderer"),
        ),
        (
            PlayerSetting::Resolution,
            HostOffer {
                choices: sizes.iter().map(|[w, h]| format!("{w}x{h}")).collect(),
                ..HostOffer::default()
            },
        ),
    ]);
    if in_browser {
        for setting in [
            PlayerSetting::WindowMode,
            PlayerSetting::Resolution,
            PlayerSetting::Vsync,
            PlayerSetting::FrameLimit,
        ] {
            out.insert(setting, HostOffer::fixed("setting.fixed.browser"));
        }
    } else if display.mode == WindowMode::Borderless {
        out.insert(
            PlayerSetting::Resolution,
            HostOffer::fixed("setting.fixed.borderless"),
        );
    }
    out
}

/// Holds the frames to a number a second.
#[derive(Debug, Default)]
pub struct FrameLimiter {
    /// When the next frame may begin.
    next: Option<Instant>,
}

impl FrameLimiter {
    /// Whether a frame may begin at `now` with `limit` frames a second at most: `None`, and the
    /// next one is counted from it; else when it may. A frame that came late is not caught up.
    pub fn wait_until(&mut self, now: Instant, limit: Option<u32>) -> Option<Instant> {
        let Some(limit) = limit.filter(|n| *n > 0) else {
            self.next = None;
            return None;
        };
        let period = Duration::from_secs(1) / limit;
        if let Some(next) = self.next.filter(|next| now < *next) {
            return Some(next);
        }
        let from = self
            .next
            .filter(|next| now.saturating_duration_since(*next) < period)
            .unwrap_or(now);
        self.next = Some(from + period);
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_world::World;
    use serde_json::json;

    fn session() -> Session {
        Session::new(World::new("display", 1))
    }

    #[test]
    fn a_limit_of_frames_is_kept_and_a_late_frame_is_not_caught_up() {
        let start = Instant::now();
        let at = |ms: f64| start + Duration::from_secs_f64(ms / 1000.0);
        let mut limiter = FrameLimiter::default();
        // A loop that comes round every tenth of a millisecond for a second.
        let frames = (0..10_000)
            .filter(|i| {
                limiter
                    .wait_until(at(f64::from(*i) * 0.1), Some(60))
                    .is_none()
            })
            .count();
        assert!((59..=61).contains(&frames), "{frames}");
        // Half a second without a frame: one frame, and then the period again.
        assert_eq!(limiter.wait_until(at(1500.0), Some(60)), None);
        assert!(limiter.wait_until(at(1501.0), Some(60)).is_some());
        // No limit: every frame at once.
        assert_eq!(limiter.wait_until(at(1501.1), None), None);
        assert_eq!(limiter.wait_until(at(1501.2), None), None);
    }

    #[test]
    fn the_settings_reach_the_picture_and_only_what_was_asked_lies_over_the_quality() {
        let mut session = session();
        let plain = Display::of(&session);
        assert_eq!(plain.quality, Quality::Medium);
        assert_eq!(plain.tuning, LiveTuning::default());
        assert!(plain.vsync && plain.frame_limit.is_none() && plain.resolution.is_none());
        session.set_host_settings(host_settings(&plain, &[], false));
        assert_eq!(
            Display::of(&session),
            plain,
            "what the window says changes nothing"
        );
        session
            .run(
                "ui.setting",
                &json!({"quality": "high", "render_scale": 0.7, "shadows": "low",
                    "draw_distance": 1.5, "vsync": false, "frame_limit": 120,
                    "window_mode": "fullscreen", "resolution": "1600x900"}),
            )
            .unwrap();
        let asked = Display::of(&session);
        assert_eq!(asked.quality, Quality::High);
        assert_eq!(asked.tuning.render_scale, Some(0.7));
        assert_eq!(asked.tuning.shadows, Some(Quality::Low));
        assert_eq!(asked.tuning.draw_distance, 1.5);
        assert!(!asked.vsync);
        assert_eq!(asked.frame_limit, Some(120));
        assert_eq!(asked.mode, WindowMode::Fullscreen);
        assert_eq!(asked.resolution, Some([1600, 900]));
        // In a browser the file's own window is left alone, and a change is refused.
        session.set_host_settings(host_settings(&asked, &[], true));
        let page = Display::of(&session);
        assert_eq!(page.mode, WindowMode::Windowed);
        assert_eq!((page.resolution, page.frame_limit), (None, None));
        let e = session
            .run("ui.setting", &json!({"vsync": true}))
            .unwrap_err()
            .to_string();
        assert!(e.contains("`vsync`") && e.contains("browser"), "{e}");
    }

    #[test]
    fn a_window_lists_the_sizes_of_its_display_and_none_over_the_whole_of_it() {
        let mut session = session();
        let display = Display::of(&session);
        session.set_host_settings(host_settings(&display, &[[800, 600], [1024, 768]], false));
        let row = |session: &Session, name: &str| session.settings_view().player[name].clone();
        assert_eq!(
            row(&session, "resolution").choices,
            [json!("800x600"), json!("1024x768")]
        );
        assert!(row(&session, "plants").fixed.is_some());
        let borderless = Display {
            mode: WindowMode::Borderless,
            ..display
        };
        session.set_host_settings(host_settings(&borderless, &[[800, 600]], false));
        assert_eq!(
            row(&session, "resolution").fixed.as_deref(),
            Some("setting.fixed.borderless")
        );
    }

    #[test]
    fn a_game_s_own_defaults_are_the_window_s_until_the_player_or_the_run_says_otherwise() {
        let mut session = Session::new(gamecraft_world::World::new("test", 1));
        session.set_setting_defaults(
            [
                (PlayerSetting::Quality, PlayerValue::Name("high".into())),
                (PlayerSetting::DrawDistance, PlayerValue::Number(1.5)),
                (PlayerSetting::Vsync, PlayerValue::Switch(false)),
            ]
            .into(),
        );
        let display = Display::of(&session);
        assert_eq!(display.quality, Quality::High);
        assert_eq!(display.tuning.draw_distance, 1.5);
        assert!(!display.vsync);
        session
            .run(
                "ui.setting",
                &serde_json::json!({"draw_distance": 1, "vsync": true}),
            )
            .unwrap();
        session.set_setting_over(
            PlayerSetting::Quality,
            Some(PlayerValue::Name("low".into())),
        );
        let display = Display::of(&session);
        assert_eq!(display.quality, Quality::Low);
        assert_eq!(display.tuning.draw_distance, 1.0);
        assert!(display.vsync);
    }
}
