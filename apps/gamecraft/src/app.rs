//! The window: winit around a [`Game`] and its [`GameView`], natively and in the browser
//! (WebGPU only). Keys and the mouse go to the game, frames to the surface, the scenario's
//! messages to its player to the console and the newest one into the title.
//!
//! Natively, `--stdin` and `--control` take the control protocol's JSON lines (on stdin, and
//! on a Unix domain socket that `gamecraft-cli mcp --bridge` attaches to), run each through
//! the same session between two frames and answer where it came from (AGENTS.md rules 1 and
//! 5: an agent drives the window a person is watching). A line that runs `view.screenshot`
//! gets the window's frame, drawn again offscreen ([`take_picture`]). Everything else the
//! window says goes to stderr, so stdout carries only replies.

#[cfg(target_arch = "wasm32")]
use crate::audio::{Audio, Bank};
#[cfg(not(target_arch = "wasm32"))]
use crate::control::Control;
use crate::display::{Display, host_settings};
#[cfg(not(target_arch = "wasm32"))]
use crate::display::{FrameLimiter, WindowMode};
use crate::game::{Follows, Game};
use crate::gamepads::Pads;
use crate::input::Action;
#[cfg(not(target_arch = "wasm32"))]
use crate::opening::{News, Opening};
use crate::pad::PadConfig;
use crate::view::GameView;
#[cfg(not(target_arch = "wasm32"))]
use gamecraft_automation::Rendered;
use gamecraft_engine::controls::{Input, Seen};
#[cfg(not(target_arch = "wasm32"))]
use gamecraft_render::locomotion::LocomotionReport;
use gamecraft_render::{Quality, ShadowFilter};
#[cfg(not(target_arch = "wasm32"))]
use gamecraft_world::EntityId;
#[cfg(not(target_arch = "wasm32"))]
use std::collections::BTreeMap;
use std::sync::Arc;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Duration;
use web_time::Instant;
use winit::application::ApplicationHandler;
use winit::event::{
    DeviceEvent, DeviceId, ElementState, MouseButton, MouseScrollDelta, WindowEvent,
};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
#[cfg(not(target_arch = "wasm32"))]
use winit::window::Fullscreen;
use winit::window::{CursorGrabMode, Window, WindowId};

/// The key that says what the last frames cost in the title bar
/// ([`GameView::stats_line`], `view.stats`): F3, where no controls file binds it.
pub const STATS_KEY: Input = Input::F3;

/// Whether a key event is the press that switches the frame line on or off: [`STATS_KEY`]
/// going down, no repeat of a held key, and no controls file that binds the key (then the
/// game has it). A window without a game has no controls: the key is the window's.
fn asks_stats(game: Option<&Game>, key: &PhysicalKey, pressed: bool, repeat: bool) -> bool {
    pressed
        && !repeat
        && *key == PhysicalKey::Code(KeyCode::F3)
        && !game.is_some_and(|game| game.controls().map().binds(STATS_KEY))
}

/// Frames after the pointer locks during which mouse movement is ignored: a browser can
/// report the jump to the locked position as one large movement.
const SETTLE_FRAMES: u8 = 2;
/// Scroll pixels that make one notch of the wheel (a mouse that reports pixels, as a
/// touchpad does); a mouse that reports lines gives one notch per line.
const WHEEL_PIXELS_PER_NOTCH: f64 = 120.0;
/// How long the window waits for the GPU to finish a frame it takes for `view.screenshot`
/// ([`take_picture`]), seconds: a GPU that does not answer is told, not waited for.
#[cfg(not(target_arch = "wasm32"))]
const PICTURE_WAIT_S: u64 = 10;
/// The window's first size natively, logical pixels.
#[cfg(not(target_arch = "wasm32"))]
const START_SIZE: (f64, f64) = (1280.0, 720.0);

/// The controls' input of a mouse button.
fn mouse_input(button: MouseButton) -> Option<Input> {
    Some(match button {
        MouseButton::Left => Input::MouseLeft,
        MouseButton::Right => Input::MouseRight,
        MouseButton::Middle => Input::MouseMiddle,
        MouseButton::Back => Input::MouseBack,
        MouseButton::Forward => Input::MouseForward,
        MouseButton::Other(_) => return None,
    })
}

/// Milliseconds since `clock`.
fn ms_since(clock: Instant) -> f64 {
    clock.elapsed().as_secs_f64() * 1000.0
}

/// Tells a line to the person: standard error natively, the browser's console on the web, a
/// write that fails let go ([`crate::diag::say`]).
pub fn tell(line: &str) {
    crate::diag::say(format_args!("{line}"));
}

/// What the window asks of an adapter beyond its defaults: BC texture compression,
/// `INDIRECT_FIRST_INSTANCE` (the first instance of an indirect draw, which VisionCraft's
/// batched draws will point into their instance pool) and, natively, `TIMESTAMP_QUERY` (the
/// GPU's own time by pass for `view.stats`: VisionCraft's renderer reads timestamp queries
/// when the device has them, and never asks for them itself; the browser has none), each
/// only when the adapter has it. An adapter without any is asked for nothing it lacks, so it
/// still gives a device.
pub(crate) fn wanted_features(has: wgpu::Features) -> wgpu::Features {
    let wanted = wgpu::Features::TEXTURE_COMPRESSION_BC | wgpu::Features::INDIRECT_FIRST_INSTANCE;
    #[cfg(not(target_arch = "wasm32"))]
    let wanted = wanted | wgpu::Features::TIMESTAMP_QUERY;
    has & wanted
}

/// The limits the window asks of an adapter that reports `has` ([`wgpu::Adapter::limits`]):
/// wgpu's defaults, with the three buffer limits set to what the adapter has, and nothing
/// else. A device creates no buffer over `max_buffer_size`, and binds no range of one over
/// the two binding sizes; the renderer binds a large world's gather in one range, so with
/// wgpu's defaults (128 MiB for a storage binding, 64 KiB for a uniform one, 256 MiB for a
/// buffer) it fails where the adapter could have drawn. Each of the three is taken as the
/// adapter reports it, above the default or below: an adapter is asked for nothing it lacks,
/// so it still gives a device. The other limits stay at the defaults, as the renderer's
/// layouts and textures are built against them: followed per machine, a world would pass on
/// one and fail on the next.
pub(crate) fn wanted_limits(has: wgpu::Limits) -> wgpu::Limits {
    wgpu::Limits {
        max_buffer_size: has.max_buffer_size,
        max_storage_buffer_binding_size: has.max_storage_buffer_binding_size,
        max_uniform_buffer_binding_size: has.max_uniform_buffer_binding_size,
        ..wgpu::Limits::default()
    }
}

/// The adapter's device and queue, asked for `required` and `limits`, and nothing more.
pub(crate) async fn device_of(
    adapter: &wgpu::Adapter,
    required: wgpu::Features,
    limits: wgpu::Limits,
) -> Result<(wgpu::Device, wgpu::Queue), String> {
    adapter
        .request_device(&wgpu::DeviceDescriptor {
            label: Some("gamecraft"),
            required_features: required,
            required_limits: limits,
            ..Default::default()
        })
        .await
        .map_err(|e| format!("the graphics adapter gave no device: {e}"))
}

/// The device, the window's surface and the game's view.
struct Gpu {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    view: GameView,
}

/// Says which files the view uploaded already, while anything waits to be asked again for
/// the threads ([`crate::game::Game::note_uploaded`]): a frame's cost only then.
fn tell_uploaded(gpu: &mut Gpu, game: &mut Game) {
    if game.has_deferred() {
        game.note_uploaded(gpu.view.uploaded_images());
    }
}

impl Gpu {
    /// A device for `window`'s surface, the surface configured, the renderer made.
    async fn new(
        window: Arc<Window>,
        quality: Quality,
        shadow_filter: Option<ShadowFilter>,
    ) -> Result<Gpu, String> {
        let size = window.inner_size();
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let surface = instance
            .create_surface(window)
            .map_err(|e| format!("the window has no drawing surface: {e}"))?;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                ..Default::default()
            })
            .await
            .map_err(|e| format!("no graphics adapter can draw into the window: {e}"))?;
        let (device, queue) = device_of(
            &adapter,
            wanted_features(adapter.features()),
            wanted_limits(adapter.limits()),
        )
        .await?;
        // A GPU error is told, never a crash (wgpu's default handler panics).
        device.on_uncaptured_error(Arc::new(|e| tell(&format!("GPU error: {e}"))));
        // The view and the picture renderer share their pipelines on this device.
        gamecraft_render::adopt_device(&device);
        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| f.is_srgb())
            .or_else(|| caps.formats.first().copied())
            .ok_or_else(|| "the window's surface offers no format to draw in".to_string())?;
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode: wgpu::PresentMode::AutoVsync,
            desired_maximum_frame_latency: 2,
            alpha_mode: caps
                .alpha_modes
                .first()
                .copied()
                .unwrap_or(wgpu::CompositeAlphaMode::Auto),
            view_formats: Vec::new(),
            color_space: wgpu::SurfaceColorSpace::Auto,
        };
        surface.configure(&device, &config);
        let mut view = GameView::new(
            device.clone(),
            queue.clone(),
            quality,
            shadow_filter,
            (config.width, config.height),
        );
        view.compile_beside(crate::pipelines::threads(), queue.clone());
        Ok(Gpu {
            surface,
            device,
            queue,
            config,
            view,
        })
    }

    /// Draws a frame of `game` into the surface and presents it; false when the surface had
    /// to be configured again and nothing was drawn. The frame began at `started` (the game's
    /// frame, [`App::frame`]): when it is presented the view is told how it went, stage by
    /// stage ([`GameView::frame_over`]).
    fn draw(&mut self, game: &mut Game, started: Instant) -> bool {
        // The world's loading, a slice of it, before the frame ([`crate::loading`]): the
        // loading screen is drawn in the frame's place while it shows.
        game.slice_for(self.view.slice_ms());
        let joining = game.joining();
        let files = game.assets_progress();
        let step = self.view.load_step(game, joining, files);
        game.hold_ticks(self.view.starting());
        game.hold_input(self.view.loading_unseen());
        self.show(game, step, started)
    }

    /// Draws what `step` says of `game` into the surface and presents it ([`Self::draw`]).
    fn show(&mut self, game: &mut Game, step: crate::loading::LoadStep, started: Instant) -> bool {
        let wait_clock = Instant::now();
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(t)
            | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.surface.configure(&self.device, &self.config);
                self.view.frame_dropped();
                return false;
            }
            _ => {
                self.view.frame_dropped();
                return false;
            }
        };
        // How long the surface took to give its frame: the wait of the vsync, or for a GPU
        // that is behind.
        self.view.waited(ms_since(wait_clock));
        let target = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("gamecraft frame"),
            });
        let drawn = match step {
            crate::loading::LoadStep::Screen => self
                .view
                .draw_loading(game, &target, &mut encoder)
                .map(|()| Vec::new()),
            crate::loading::LoadStep::Idle | crate::loading::LoadStep::Hold => {
                self.view.draw(game, &target, &mut encoder)
            }
        };
        match drawn {
            Ok(problems) => problems.iter().for_each(|p| tell(p)),
            Err(e) => tell(&e.to_string()),
        }
        let present_clock = Instant::now();
        self.queue.submit([encoder.finish()]);
        self.queue.present(frame);
        if step == crate::loading::LoadStep::Screen {
            self.view.screen_took(ms_since(wait_clock));
        }
        self.view
            .frame_over(ms_since(present_clock), ms_since(started));
        true
    }
}

/// What [`Screen`] sizes: the size it draws at, and a way to change it.
pub(crate) trait Resizable {
    /// The size it was last given.
    fn size(&self) -> (u32, u32);
    /// Draws at `width` x `height` from now on; a zero side is ignored.
    fn resize(&mut self, width: u32, height: u32);
}

impl Resizable for Gpu {
    fn size(&self) -> (u32, u32) {
        (self.config.width, self.config.height)
    }

    fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        self.config.width = width;
        self.config.height = height;
        self.surface.configure(&self.device, &self.config);
        self.view.resize(width, height);
    }
}

/// The GPU side of the window, once it exists, and the size it draws at.
///
/// The window reports a size before there is a GPU to give it to. In the browser
/// [`Window::inner_size`] is 0x0 until the first `Resized` event; that event can land while
/// the device is still being requested, after the surface was configured for 1x1, and no
/// other one follows, so the canvas stayed 1x1 and showed one stretched pixel for the whole
/// session. The newest size is therefore kept here, also while there is no GPU, and given
/// to the GPU as soon as there is one.
pub(crate) struct Screen<G> {
    gpu: Option<G>,
    /// The newest size the window reported that was not 0x0.
    wanted: Option<(u32, u32)>,
}

impl<G> Default for Screen<G> {
    fn default() -> Self {
        Screen {
            gpu: None,
            wanted: None,
        }
    }
}

impl<G: Resizable> Screen<G> {
    /// The GPU side exists from now on: it draws at the size the window last reported,
    /// when it does not already.
    pub(crate) fn set(&mut self, gpu: G) {
        self.gpu = Some(gpu);
        self.fit();
    }

    /// The window has this size now: a `Resized` event, or what `inner_size()` says before
    /// a frame. A zero side is a window that is not laid out yet or is minimised: not a size
    /// to draw at, so the last real one stands.
    pub(crate) fn resized(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        self.wanted = Some((width, height));
        self.fit();
    }

    /// Gives the GPU the size the window last reported, when it draws at another.
    fn fit(&mut self) {
        let Some(size) = self.wanted else {
            return;
        };
        let Some(gpu) = &mut self.gpu else {
            return;
        };
        if gpu.size() != size {
            gpu.resize(size.0, size.1);
        }
    }

    /// The GPU side, from when it exists.
    pub(crate) fn gpu(&mut self) -> Option<&mut G> {
        self.gpu.as_mut()
    }

    /// The GPU side, from when it exists, as it is.
    pub(crate) fn gpu_ref(&self) -> Option<&G> {
        self.gpu.as_ref()
    }
}

/// What the browser's start-up hands the window once it is done.
#[cfg(target_arch = "wasm32")]
struct Started {
    game: Game,
    gpu: Gpu,
    /// Why the world has no ground, when its heightmap's tiles could not be loaded: the page
    /// says it ([`crate::web::ground_missing`]).
    ground: Option<String>,
    /// The session the page names with `?net=`, which it joins once its frames run steady
    /// ([`LateJoin`]). Read once, here: the address is not asked of the page's URL again
    /// after the join, or a page would join again each frame.
    net: Option<String>,
    /// The session of peers at a relay the page names with `?relay=` ([`PeerJoin`]), which it
    /// joins once its frames run steady, the same way.
    peer: Option<PeerJoin>,
    /// The frame the page joins at instead, `?join-at=K` ([`join_frame_from_query`]).
    join_at: Option<u32>,
}

/// A session of peers at a relay the page names with
/// `?relay=ws://host:port&seat=K&peers=N&name=X` (`docs/design/rollback.md`, *As built: the
/// page as a peer*): it plays the character `seat` of its world there, once its frames run
/// steady ([`LateJoin`], [`Game::join_peers`]). Seat 0 opens the session, any other joins it.
#[derive(Clone, Debug, PartialEq)]
struct PeerJoin {
    seat: u8,
    peers: u8,
    name: String,
}

/// The most a page's `?join-at=` names: the frame it joins its session at.
#[cfg(any(target_arch = "wasm32", test))]
const LATEST_NAMED_JOIN_FRAME: u32 = 100_000;

/// The page's `?join-at=K`: the frame it joins its session at, instead of when its frames
/// run steady, for a test that must have the other peers in place first. `None` without
/// it; what is wrong with a value is said, naming the parameter.
#[cfg(any(target_arch = "wasm32", test))]
fn join_frame_from_query(query: &dyn Fn(&str) -> Option<String>) -> Result<Option<u32>, String> {
    let Some(value) = query("join-at") else {
        return Ok(None);
    };
    match value.trim().parse::<u32>() {
        Ok(frame) if (1..=LATEST_NAMED_JOIN_FRAME).contains(&frame) => Ok(Some(frame)),
        Ok(_) => Err(format!(
            "?join-at={value}: a frame to join at is 1 to {LATEST_NAMED_JOIN_FRAME}"
        )),
        Err(_) => Err(format!("?join-at={value}: not a whole number")),
    }
}

/// The page's `?relay=`, `?seat=`, `?peers=` and `?name=` as a join of a session of peers
/// ([`PeerJoin`]): `None` when the page names no relay. What is wrong with a value is said,
/// naming the parameter; the relay and the engine refuse what they refuse with their own
/// sentences at the handshake.
#[cfg(any(target_arch = "wasm32", test))]
fn peer_join_from_query(
    query: &dyn Fn(&str) -> Option<String>,
) -> Result<Option<PeerJoin>, String> {
    let Some(url) = query("relay") else {
        return Ok(None);
    };
    if !url.trim().starts_with("ws://") {
        return Err(format!(
            "?relay={url}: a relay's address starts with ws:// (ws://host:port)"
        ));
    }
    let whole = |name: &str, text: &str| {
        text.trim()
            .parse::<u64>()
            .map_err(|_| format!("?{name}={text}: not a whole number"))
    };
    let peers = match query("peers") {
        None => 2,
        Some(text) => {
            let peers = whole("peers", &text)?;
            if !(2..=4).contains(&peers) {
                return Err(format!("?peers={peers}: a session has 2 to 4 peers"));
            }
            u8::try_from(peers)
                .map_err(|_| format!("?peers={peers}: a session has 2 to 4 peers"))?
        }
    };
    let seat = query("seat").ok_or_else(|| {
        "?relay=..: `seat` is missing; give the seat this page plays (?seat=0 to ?seat=3)"
            .to_string()
    })?;
    let seat = whole("seat", &seat)?;
    if seat >= u64::from(peers) {
        return Err(format!(
            "?seat={seat}: a seat of a session of {peers} peers is 0 to {}",
            peers - 1
        ));
    }
    let seat = u8::try_from(seat).map_err(|_| format!("?seat={seat}: a seat is 0 to 3"))?;
    let name = match query("name") {
        None => "page".to_string(),
        Some(text) if text.trim().is_empty() => {
            return Err("?name=: a peer has a name at the relay, 1 to 64 characters".to_string());
        }
        Some(text) if text.trim().chars().count() > 64 => {
            return Err(format!(
                "?name={}: a peer has a name at the relay, 1 to 64 characters",
                text.trim()
            ));
        }
        Some(text) => text.trim().to_string(),
    };
    Ok(Some(PeerJoin { seat, peers, name }))
}

#[cfg(target_arch = "wasm32")]
type Pending = std::rc::Rc<std::cell::RefCell<Option<Result<Started, String>>>>;

/// A frame this short, three in a row, says a page's frames run steady.
const STEADY_FRAME_S: f64 = 0.5;
const STEADY_FRAMES: u32 = 3;
/// The frame by which a page joins its session, however slow its frames are.
const LATEST_JOIN_FRAME: u32 = 12;

/// A session a page names with `?net=` or `?relay=` and joins once its frames run steady
/// ([`App::frame`]). The first frames of a page compile the pipelines it draws with, in one
/// frame of 55 to 150 seconds on a software adapter, and a seat that sends nothing for
/// `timeout_ticks` (ten seconds) is let go: a page that joins at once is out of the round
/// before it drew one. Three frames in a row under half a second, or the twelfth frame: a
/// slow machine joins too, and returns to its seat when the server lets it go
/// ([`Game::join_returning`]), or plays its character in the session of peers
/// ([`Game::join_peers`]). With `?join-at=K` it joins at frame `K` instead, whatever its
/// frames' pace.
#[derive(Default)]
struct LateJoin {
    /// The session's address, until the page joined it.
    url: Option<String>,
    /// Set when the session is one of peers at a relay ([`PeerJoin`]): then `url` is the
    /// relay's address.
    peer: Option<PeerJoin>,
    /// The frame the page joins at, `?join-at=K`: then the frames' pace is not looked at.
    at: Option<u32>,
    frames: u32,
    fast: u32,
}

impl LateJoin {
    /// Counts a frame that took `frame_s` seconds: the address to join, once the frames run
    /// steady or the frame `?join-at=` names came; `None` while neither, and once joined.
    fn wants(&mut self, frame_s: f64) -> Option<&str> {
        self.url.as_deref().filter(|_| {
            self.frames = self.frames.saturating_add(1);
            if let Some(at) = self.at {
                return self.frames >= at;
            }
            self.fast = if frame_s.is_finite() && frame_s <= STEADY_FRAME_S {
                self.fast.saturating_add(1)
            } else {
                0
            };
            self.fast >= STEADY_FRAMES || self.frames >= LATEST_JOIN_FRAME
        })
    }

    /// The page joined: nothing is asked again.
    fn joined(&mut self) {
        self.url = None;
    }

    /// What a page that started with `net` (`?net=`), or a session of peers `peer` at the
    /// relay `relay` (`?relay=`, read by [`peer_join_from_query`]), joins once its frames run
    /// steady: the address is the server's, or else the relay's when the page named one it
    /// can join. A page that named neither, or a relay it cannot join (said on the page
    /// already), joins nothing.
    #[cfg(any(target_arch = "wasm32", test))]
    fn for_page(
        net: Option<String>,
        peer: Option<PeerJoin>,
        relay: Option<String>,
        at: Option<u32>,
    ) -> LateJoin {
        let relay = relay.filter(|_| peer.is_some());
        LateJoin {
            url: net.or(relay),
            peer,
            at,
            ..LateJoin::default()
        }
    }
}

/// Keeps the cursor of `window` inside it, visible and free to move, while `on` (the game
/// master's camera looks with a drag of the right button, so a long drag must not leave the
/// window), and lets it go again: `confined` says whether it is now. A locked pointer
/// (`captured`) is never touched; a platform that cannot confine (the web) goes without, and
/// the drag ends at the edge.
fn confine_cursor(window: &Window, captured: bool, confined: &mut bool, on: bool) {
    if on == *confined || captured {
        return;
    }
    let asked = if on {
        window.set_cursor_grab(CursorGrabMode::Confined)
    } else {
        window.set_cursor_grab(CursorGrabMode::None)
    };
    *confined = on && asked.is_ok();
}

/// Lays the window as the player asked: in a window of the size named, over the whole display,
/// or full screen in a mode of that size, the one with the most frames a second. A display
/// without such a mode, or a desktop that gives none away (`never_exclusive`), is covered
/// borderless, and the console says so.
#[cfg(not(target_arch = "wasm32"))]
fn lay_window(window: &Window, asked: &Display, never_exclusive: bool) {
    match asked.mode {
        WindowMode::Windowed => {
            window.set_fullscreen(None);
            if let Some([w, h]) = asked.resolution {
                let _ = window.request_inner_size(winit::dpi::PhysicalSize::new(w, h));
            }
        }
        WindowMode::Borderless => window.set_fullscreen(Some(Fullscreen::Borderless(None))),
        WindowMode::Fullscreen => {
            let mode = window
                .current_monitor()
                .filter(|_| !never_exclusive)
                .and_then(|monitor| {
                    let size = asked
                        .resolution
                        .map_or(monitor.size(), |[w, h]| winit::dpi::PhysicalSize::new(w, h));
                    monitor
                        .video_modes()
                        .filter(|mode| mode.size() == size)
                        .max_by_key(|mode| mode.refresh_rate_millihertz())
                });
            window.set_fullscreen(Some(match mode {
                Some(mode) => Fullscreen::Exclusive(mode),
                None => {
                    tell(
                        "Full screen: the display has no mode of that size to give; the window \
                         covers it without a border instead",
                    );
                    Fullscreen::Borderless(None)
                }
            }));
        }
    }
}

/// The sizes the window's display has a mode of, from the smallest a menu is drawn at up,
/// each once.
#[cfg(not(target_arch = "wasm32"))]
fn display_sizes(window: &Window) -> Vec<[u32; 2]> {
    let sizes: std::collections::BTreeSet<[u32; 2]> = window
        .current_monitor()
        .into_iter()
        .flat_map(|monitor| monitor.video_modes().collect::<Vec<_>>())
        .map(|mode| [mode.size().width, mode.size().height])
        .filter(|[w, h]| *w >= 640 && *h >= 480)
        .collect();
    sizes.into_iter().collect()
}

/// The window application.
struct App {
    quality: Quality,
    /// What the player's settings asked of the window and its picture at the last frame
    /// ([`App::follow_settings`]); `None` before the first.
    display: Option<Display>,
    #[cfg(not(target_arch = "wasm32"))]
    limiter: FrameLimiter,
    /// The desktop gives no window a display mode of its own (Wayland): full screen is
    /// borderless there.
    #[cfg(not(target_arch = "wasm32"))]
    never_exclusive: bool,
    /// The live frames' sun shadow filter, over the quality's own.
    shadow_filter: Option<ShadowFilter>,
    game: Option<Game>,
    /// The gamepads; opened with the window.
    pads: Option<Pads>,
    /// How a pad is read (`--invert-look`).
    pad_config: PadConfig,
    screen: Screen<Gpu>,
    window: Option<Arc<Window>>,
    /// Whether the pointer is locked to the window (mouse look).
    captured: bool,
    /// Whether the cursor is kept inside the window without being locked (the game master's
    /// camera looks with a drag of the right button).
    confined: bool,
    /// Frames left in which mouse movement is ignored after locking ([`SETTLE_FRAMES`]).
    settling: u8,
    /// Scroll lines not yet a whole notch ([`WHEEL_PIXELS_PER_NOTCH`]).
    wheel_lines: f64,
    last_frame: Option<Instant>,
    title: String,
    /// What was last told about whom the camera follows, so it is told once and again only
    /// when it changes.
    follows: Option<Follows>,
    /// When the window's start began ([`run_native`]): the first frame's line says how long
    /// that took.
    started: Option<Instant>,
    /// Whether the first frame's line was printed.
    first_frame_told: bool,
    /// Whether the title says what the last frames cost ([`STATS_KEY`]).
    show_stats: bool,
    /// Why the window could not start (natively: the exit's reason).
    failure: Option<String>,
    /// The game being read, while the window shows its loading screen
    /// ([`crate::opening`]); `None` once it is there.
    #[cfg(not(target_arch = "wasm32"))]
    opening: Option<Opening>,
    /// What the command line asks of the game that comes.
    #[cfg(not(target_arch = "wasm32"))]
    args: crate::args::Args,
    /// Whether the game was told what this window can change of its settings.
    host_told: bool,
    /// The game asked the window to close (the pause menu's Quit): the loop ends before the
    /// next frame.
    closing: bool,
    /// The control lines of `--stdin` and `--control` ([`Control`]).
    #[cfg(not(target_arch = "wasm32"))]
    control: Option<Control>,
    #[cfg(target_arch = "wasm32")]
    pending: Pending,
    /// The session the page joins once its frames run steady (`?net=`, `?relay=`).
    late_join: LateJoin,
    /// Where the cursor is, in the surface's pixels: a click on a failed loading's Back
    /// button ([`crate::loading`]).
    cursor_px: Option<[f32; 2]>,
}

impl App {
    fn new(
        quality: Quality,
        shadow_filter: Option<ShadowFilter>,
        game: Option<Game>,
        pad_config: PadConfig,
    ) -> App {
        App {
            quality,
            display: None,
            #[cfg(not(target_arch = "wasm32"))]
            limiter: FrameLimiter::default(),
            #[cfg(not(target_arch = "wasm32"))]
            never_exclusive: false,
            shadow_filter,
            game,
            pads: None,
            pad_config,
            screen: Screen::default(),
            window: None,
            captured: false,
            confined: false,
            settling: 0,
            wheel_lines: 0.0,
            last_frame: None,
            title: String::new(),
            follows: None,
            started: None,
            first_frame_told: false,
            show_stats: false,
            failure: None,
            #[cfg(not(target_arch = "wasm32"))]
            opening: None,
            #[cfg(not(target_arch = "wasm32"))]
            args: crate::args::Args::default(),
            host_told: false,
            closing: false,
            #[cfg(not(target_arch = "wasm32"))]
            control: None,
            #[cfg(target_arch = "wasm32")]
            pending: Pending::default(),
            late_join: LateJoin::default(),
            cursor_px: None,
        }
    }

    /// Back on a loading screen ([`crate::loading`]): a failed loading is left or given up, a
    /// join is left. True when it did something. A window whose game cannot be opened has
    /// nothing to go back to: it closes.
    fn loading_back(&mut self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        if self.opening.as_ref().is_some_and(Opening::failed) {
            self.closing = true;
            return true;
        }
        let (Some(game), Some(gpu)) = (&mut self.game, self.screen.gpu()) else {
            return false;
        };
        gpu.view.loading_back(game)
    }

    /// Whether Escape is Back now: a loading that failed, or the screen of a join, which
    /// nobody may have to sit out (`GameView::loading_has_back`).
    fn loading_has_back(&mut self) -> bool {
        self.screen
            .gpu()
            .is_some_and(|gpu| gpu.view.loading_has_back())
    }

    /// Whether a failed loading shows its Back button now.
    fn loading_failed(&mut self) -> bool {
        self.screen
            .gpu()
            .is_some_and(|gpu| gpu.view.loading_failed())
    }

    /// Takes up what the player's settings ask of the window and its picture, when it changed
    /// since the last frame, and tells the session what this window can change.
    fn follow_settings(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        let opening = self.opening.as_mut().map(Opening::shown);
        #[cfg(target_arch = "wasm32")]
        let opening = None;
        let (Some(game), Some(gpu), Some(window)) = (
            self.game.as_mut().or(opening),
            self.screen.gpu(),
            &self.window,
        ) else {
            return;
        };
        let asked = Display::of(game.session());
        if self.display == Some(asked) && self.host_told {
            return;
        }
        self.host_told = true;
        let before = self.display.replace(asked);
        gpu.view.set_live(asked.quality, asked.tuning);
        if before.map_or(!asked.vsync, |b| b.vsync != asked.vsync) {
            gpu.config.present_mode = if asked.vsync {
                wgpu::PresentMode::AutoVsync
            } else {
                wgpu::PresentMode::AutoNoVsync
            };
            gpu.surface.configure(&gpu.device, &gpu.config);
        }
        #[cfg(not(target_arch = "wasm32"))]
        let sizes = {
            let was = before.map_or((WindowMode::Windowed, None), |b| (b.mode, b.resolution));
            if was != (asked.mode, asked.resolution) {
                lay_window(window, &asked, self.never_exclusive);
            }
            display_sizes(window)
        };
        #[cfg(target_arch = "wasm32")]
        let sizes = {
            let _ = window;
            Vec::new()
        };
        game.session_mut().set_host_settings(host_settings(
            &asked,
            &sizes,
            cfg!(target_arch = "wasm32"),
        ));
    }

    fn capture(&mut self) {
        let Some(window) = &self.window else { return };
        let locked = window
            .set_cursor_grab(CursorGrabMode::Locked)
            .or_else(|_| window.set_cursor_grab(CursorGrabMode::Confined));
        if locked.is_ok() {
            window.set_cursor_visible(false);
            self.captured = true;
            self.confined = false;
            self.settling = SETTLE_FRAMES;
        }
    }

    fn release(&mut self) {
        if let Some(window) = &self.window {
            let _ = window.set_cursor_grab(CursorGrabMode::None);
            window.set_cursor_visible(true);
        }
        self.captured = false;
        self.confined = false;
        if let Some(game) = &mut self.game {
            game.release_mouse();
        }
    }

    /// One frame: the game's ticks, what it tells, the title and the picture. The control
    /// lines ran before it ([`App::about_to_wait`]).
    fn frame(&mut self) {
        #[cfg(target_arch = "wasm32")]
        self.adopt();
        #[cfg(not(target_arch = "wasm32"))]
        if self.opening.is_some() {
            self.opening_frame();
            return;
        }
        self.settling = self.settling.saturating_sub(1);
        let now = Instant::now();
        let frame_s = self
            .last_frame
            .map_or(0.0, |t| now.duration_since(t).as_secs_f64());
        self.last_frame = Some(now);
        let Some(game) = &mut self.game else { return };
        // `?net=`: the page joins once its frames run steady ([`LateJoin`]), and returns to
        // its seat when the server lets it go. `?relay=`: it becomes a peer of the session of
        // peers at the relay, the same way.
        if let Some(url) = self.late_join.wants(frame_s).map(str::to_string) {
            let peer = self.late_join.peer.take();
            self.late_join.joined();
            match peer {
                None => {
                    tell(&format!(
                        "The page's frames run steady; it joins the session at {url}"
                    ));
                    if let Err(e) = game.join_returning(&url) {
                        tell(&format!("?net={e}"));
                    }
                }
                Some(peer) => {
                    tell(&format!(
                        "The page's frames run steady; it joins the session of peers at {url} \
                         as seat {} ({})",
                        peer.seat, peer.name
                    ));
                    if let Err(e) = game.join_peers(&url, peer.seat, peer.peers, &peer.name) {
                        tell(&format!("?relay={e}"));
                        #[cfg(target_arch = "wasm32")]
                        crate::web::note(&format!(
                            "The page could not join the session of peers: {e}"
                        ));
                    }
                }
            }
        }
        // Opened on the first frame: the browser reports pads only once the page is running.
        let steps = self.pads.get_or_insert_with(Pads::new).poll();
        game.set_pad_config(self.pad_config);
        game.pad_steps(&steps, frame_s);
        // The pad's Back button is Back on a join's screen and on a failed loading, as
        // Escape is (`App::window_event`): the window leaves it below, once the frame is
        // stepped (the game is borrowed by the frame until then).
        let back = game.pad_back()
            && self
                .screen
                .gpu_ref()
                .is_some_and(|gpu| gpu.view.loading_has_back());
        let tick_clock = Instant::now();
        let stepped =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| game.frame(frame_s)));
        if stepped.is_err() {
            tell("Error: internal error (a bug) while stepping the game; it carries on.");
        }
        // The first stage of the frame: the game's ticks ([`GameView::stats`]).
        let ticks = stepped.unwrap_or(0);
        let tick_ms = ms_since(tick_clock);
        for line in game.take_notices() {
            tell(&line);
        }
        // What the network session said since the last frame is shown on the page (a refusal
        // at the handshake, a peer that comes or goes, a session that ends), for a test or a
        // tool that reads the page too; and the session's state.
        #[cfg(target_arch = "wasm32")]
        {
            let mut lines = game.take_net_lines();
            lines.extend(game.take_peer_lines());
            if !lines.is_empty() {
                crate::web::note(&lines.join("\n"));
            }
            crate::web::net_state(&game.net_brief().to_string());
        }
        // Quit on the pause menu: the window closes as when its own close button is used.
        if game.take_quit() {
            self.closing = true;
        }
        // Play again on a menu of the game's: from the document, as its own restart (F5).
        if let Some(then) = game.take_restart() {
            game.restart_then(&then);
        }
        // A screen the game opened by itself (the inventory on `interact`) wants the pointer.
        let free_now = game.pointer_is_free();
        // The map screen closed and took the pointer at its opening: the window has it
        // again, without a click first (`Game::take_pointer_back`); a screen that is open
        // meanwhile keeps it.
        let pointer_back = game.take_pointer_back();
        if free_now && self.captured {
            self.release();
        }
        if pointer_back && !free_now && !self.captured {
            self.capture();
        }
        // The pad's Back button on a join's screen or a failed loading leaves it, as Escape
        // does: said here, where the game is no longer borrowed by the frame above.
        if back {
            self.loading_back();
        }
        let Some(game) = &mut self.game else { return };
        // The game master's panel, in the corner of the page (a native window has no text in
        // its picture yet: its title bar and its console carry the mode).
        #[cfg(target_arch = "wasm32")]
        crate::web::hud(&game.hud_text());
        #[cfg(target_arch = "wasm32")]
        crate::web::keys(
            game.keys_line_shows() && self.screen.gpu().is_none_or(|gpu| !gpu.view.loading()),
        );
        if let Some(window) = &self.window {
            confine_cursor(
                window,
                self.captured,
                &mut self.confined,
                game.pointer_confined(),
            );
        }
        // Whom the camera follows, or why the whole world is framed: told at the first frame
        // and whenever it changes (F1, a character added or removed, F6 or F9).
        let follows = game.follows();
        if self.follows.as_ref() != Some(&follows) {
            tell(&follows.to_string());
            self.follows = Some(follows);
        }
        let mut title = game.title();
        if self.show_stats
            && let Some(gpu) = self.screen.gpu()
        {
            title.push_str(" | ");
            title.push_str(&gpu.view.stats_line());
        }
        if title != self.title {
            if let Some(window) = &self.window {
                window.set_title(&title);
            }
            // winit's web window leaves the page's title alone.
            #[cfg(target_arch = "wasm32")]
            crate::web::set_title(&title);
            self.title = title;
        }
        // The first frame is the dearest (the model files read, the scene built and
        // uploaded): how long it took is said once, in its parts.
        let clock = Instant::now();
        // A live frame takes the files that are in and never reads one: the reader's threads
        // do (`asset_reader`). The first frame alone waits for them, so that a window opens
        // on the whole picture (its `model files` time below is that wait).
        // The first frame does not wait for them either: the loading screen shows the files
        // coming in, and the scene is built when they are all in ([`crate::loading`]).
        let files = game.poll_assets();
        let files_ms = clock.elapsed().as_secs_f64() * 1000.0;
        self.follow_settings();
        let Some(game) = &mut self.game else { return };
        // The surface draws at the window's size before the frame, also when the resize came
        // before the GPU existed, or when no event told it (`Screen`).
        let size = self.window.as_ref().map(|window| window.inner_size());
        if let Some(size) = size {
            self.screen.resized(size.width, size.height);
        }
        if let Some(gpu) = self.screen.gpu() {
            tell_uploaded(gpu, game);
            gpu.view.provide_assets(files);
            gpu.view.provide_models_ahead(game.take_models_ahead());
            gpu.view.provide_variants_ahead(game.take_variants_ahead());
            gpu.view.provide_decoded_ahead(game.take_decoded_ahead());
            gpu.view.ticked(ticks, tick_ms);
            let drew = gpu.draw(game, now);
            if drew && !self.first_frame_told && !gpu.view.loading() {
                self.first_frame_told = true;
                let (scene_ms, draw_ms) = gpu.view.last_timings();
                let since = self
                    .started
                    .map_or(0.0, |t| t.elapsed().as_secs_f64() * 1000.0);
                tell(&format!(
                    "GameCraft: the first frame {since:.0} ms after the window started to open: \
                     model files {files_ms:.0} ms, the scene {scene_ms:.0} ms (built and \
                     uploaded), drawn in {draw_ms:.0} ms"
                ));
            }
        }
    }

    /// One frame of a window whose game is being read ([`crate::opening`]): the loading screen
    /// with how far that is, the pack's own as soon as its small files are read. When the game
    /// is there it is the window's, and its first frame follows; when it cannot be opened the
    /// screen says why, until the window is closed.
    #[cfg(not(target_arch = "wasm32"))]
    fn opening_frame(&mut self) {
        let now = Instant::now();
        self.last_frame = Some(now);
        let Some(opening) = &mut self.opening else {
            return;
        };
        match opening.news() {
            News::Nothing => {}
            News::Cover => {
                self.args.dress(opening.shown());
                self.host_told = false;
                if let (Some(window), Some(title)) = (&self.window, opening.title()) {
                    window.set_title(&title);
                    self.title = title;
                }
            }
            News::Refused(why) => {
                tell(&format!("gamecraft: {why}"));
                self.release();
                // Whoever drives the window through its control channel sees no screen.
                if self.control.as_ref().is_some_and(Control::is_driven) {
                    self.closing = true;
                }
            }
            News::Game(game) => {
                self.opening = None;
                self.take_game(*game);
                self.frame();
                return;
            }
        }
        self.follow_settings();
        let size = self.window.as_ref().map(|window| window.inner_size());
        if let Some(size) = size {
            self.screen.resized(size.width, size.height);
        }
        let (Some(gpu), Some(opening)) = (self.screen.gpu(), &mut self.opening) else {
            return;
        };
        let step = gpu.view.open_step(opening.progress(), opening.why());
        let shown = opening.shown();
        gpu.view.provide_assets(shown.poll_assets());
        gpu.show(shown, step, now);
    }

    /// The game was read: it is the window's from now on, with the player's own settings and
    /// what the command line asks of it.
    #[cfg(not(target_arch = "wasm32"))]
    fn take_game(&mut self, mut game: Game) {
        // Said before the scene is there, which a large world takes long to build: a person
        // then knows whom the window will follow, or why it frames the whole world.
        let follows = game.follows();
        tell(&follows.to_string());
        self.follows = Some(follows);
        if let Some(control) = &self.control {
            // The window's frame for `view.screenshot`, kept by the control and read by the host.
            game.set_frame(Box::new(control.frame().clone()));
        }
        // The user's own controls, settings and volumes are kept whenever they change.
        self.args.dress(&mut game);
        game.persist_controls(true);
        game.persist_quick_saves();
        game.persist_settings(true);
        // `--net URL`: the window joins the session a server serves there, as a client, and
        // plays the character the server gives its seat; it returns to the seat when the server
        // lets it go.
        if let Some(url) = &self.args.net
            && let Err(e) = game.join_returning(url)
        {
            tell(&format!("--net {e}"));
        }
        // `--plan FILE`: with `--net`, the seat's plan the window follows once it is seated.
        if let Some(path) = &self.args.plan {
            follow_plan(&mut game, path);
        }
        // How long the open took, phase by phase.
        tell(&game.open_line());
        // The pointer may have come to rest while the game was read.
        if let (Some([x, y]), Some(window)) = (self.cursor_px, &self.window) {
            let scale = window.scale_factor();
            let at = winit::dpi::PhysicalPosition::new(x, y).to_logical::<f64>(scale);
            let size = window.inner_size().to_logical::<f64>(scale);
            game.cursor(at.x, at.y, size.width, size.height);
        }
        self.host_told = false;
        // The reader's threads and the renderer share one budget for what waits decoded.
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(gpu) = self.screen.gpu() {
            gpu.view.share_decode_budget(game.decode_budget());
        }
        self.game = Some(game);
    }

    /// Goes on with a loading while the browser gives no frame, and says whether there is more to
    /// do so. After the first frame it gives none for seconds: its graphics process compiles
    /// the pipelines. The page has no threads to make the plants meanwhile.
    #[cfg(target_arch = "wasm32")]
    fn load_between_frames(&mut self) -> bool {
        let (Some(game), Some(gpu)) = (&mut self.game, self.screen.gpu()) else {
            return false;
        };
        if !gpu.view.has_loading_work() {
            return false;
        }
        if game.start_progress().is_some() {
            // No time passes: a slice of the start's commands runs.
            game.frame(0.0);
        }
        tell_uploaded(gpu, game);
        gpu.view.provide_assets(game.poll_assets());
        gpu.view.provide_models_ahead(game.take_models_ahead());
        gpu.view.provide_variants_ahead(game.take_variants_ahead());
        gpu.view.provide_decoded_ahead(game.take_decoded_ahead());
        let _ = gpu
            .view
            .load_step(game, game.joining(), game.assets_progress());
        gpu.view.has_loading_work()
    }

    /// The control lines that arrived since the loop last ran (`--stdin`, `--control`), each
    /// through the session between two frames: a tick boundary, so the journal and the hash
    /// stay as they are. A line that runs `view.screenshot` gets the window's frame, drawn
    /// again offscreen; one that runs `graph.state` gets what the latest frame played, and one
    /// that runs `view.stats` what the last frames cost.
    #[cfg(not(target_arch = "wasm32"))]
    fn serve_control(&mut self) {
        let (Some(control), Some(game)) = (&mut self.control, &mut self.game) else {
            return;
        };
        let mut out = std::io::stdout().lock();
        match self.screen.gpu() {
            // The model files that arrived go to the view first, so a frame taken now shows
            // what the next frame shows.
            Some(gpu) => {
                tell_uploaded(gpu, game);
                gpu.view.provide_assets(game.poll_assets());
                gpu.view.provide_models_ahead(game.take_models_ahead());
                gpu.view.provide_variants_ahead(game.take_variants_ahead());
                gpu.view.provide_decoded_ahead(game.take_decoded_ahead());
                control.serve(game, &mut Frames { gpu }, &mut out);
            }
            None => {
                control.serve(game, &mut NoGpu, &mut out);
            }
        }
    }

    /// Takes over the game and the GPU once the browser's start-up finished.
    #[cfg(target_arch = "wasm32")]
    fn adopt(&mut self) {
        let Some(result) = self.pending.borrow_mut().take() else {
            return;
        };
        match result {
            Ok(Started {
                game,
                gpu,
                ground,
                net,
                peer,
                join_at,
            }) => {
                self.late_join = LateJoin::for_page(net, peer, crate::web::query("relay"), join_at);
                self.game = Some(game);
                self.screen.set(gpu);
                crate::web::ready();
                // Over the running game: nothing stands without the ground.
                if let Some(why) = ground {
                    crate::web::ground_missing(&why);
                }
            }
            Err(why) => {
                tell(&why);
                crate::web::fail("GameCraft could not start", &why);
                self.failure = Some(why);
            }
        }
    }

    /// One notch of the wheel reached the game.
    fn notch(&mut self, up: bool) {
        if let Some(game) = &mut self.game
            && game.wheel(up) == Some(Action::Release)
        {
            self.release();
        }
    }

    /// Tells the game when the event being handled happened, since the last frame's start.
    /// winit gives an event no time: the page's own event has one, and natively what came
    /// during a frame is handed over at its end, so it happened between that frame's start
    /// and now.
    fn date_event(&mut self) {
        let Some(game) = &mut self.game else { return };
        let elapsed_ms = self.last_frame.map_or(0.0, ms_since);
        #[cfg(target_arch = "wasm32")]
        let age_ms = crate::web::event_age_ms();
        #[cfg(not(target_arch = "wasm32"))]
        let age_ms = None;
        game.happened(Seen::handed_over(elapsed_ms, age_ms));
    }

    /// The window's attributes on this platform.
    fn attributes() -> winit::window::WindowAttributes {
        let attributes = Window::default_attributes().with_title("GameCraft");
        #[cfg(not(target_arch = "wasm32"))]
        let attributes =
            attributes.with_inner_size(winit::dpi::LogicalSize::new(START_SIZE.0, START_SIZE.1));
        #[cfg(target_arch = "wasm32")]
        let attributes = {
            use winit::platform::web::WindowAttributesExtWebSys;
            attributes
                .with_canvas(crate::web::canvas())
                .with_prevent_default(true)
        };
        attributes
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() || self.failure.is_some() {
            return;
        }
        let window = match event_loop.create_window(App::attributes()) {
            Ok(w) => Arc::new(w),
            Err(e) => {
                let why = format!("the window could not be opened: {e}");
                tell(&why);
                #[cfg(target_arch = "wasm32")]
                crate::web::fail("GameCraft could not start", &why);
                self.failure = Some(why);
                event_loop.exit();
                return;
            }
        };
        self.window = Some(window.clone());
        #[cfg(target_os = "linux")]
        {
            use winit::platform::wayland::ActiveEventLoopExtWayland;
            self.never_exclusive = event_loop.is_wayland();
        }
        #[cfg(not(target_arch = "wasm32"))]
        match pollster::block_on(Gpu::new(window.clone(), self.quality, self.shadow_filter)) {
            Ok(gpu) => self.screen.set(gpu),
            Err(why) => {
                self.failure = Some(why);
                event_loop.exit();
                return;
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            let pending = self.pending.clone();
            let quality = self.quality;
            let shadow_filter = self.shadow_filter;
            let window = window.clone();
            wasm_bindgen_futures::spawn_local(async move {
                let started = async {
                    crate::web::wait_for_webgpu().await?;
                    let (mut world, game_name) = crate::web::load_world().await?;
                    let named = crate::web::begin_files(&world, game_name.as_deref());
                    // The bundled game's catalogs before the files its world names: a round,
                    // a kind of road marking and an effect are named by id.
                    let catalogs = crate::web::load_bundle_catalogs().await;
                    if let Some(catalogs) = &catalogs {
                        catalogs.give(&mut world);
                        crate::web::expect_named(&world, named);
                    }
                    let (mut files, late) = crate::web::load_assets(&mut world).await;
                    // The bundled game's fonts, beside its models (`design/ui.md`, *Fonts*).
                    files.extend(crate::web::load_bundle_fonts().await);
                    // The world's music tracks, fetched like the models, and the samples of
                    // `?sounds=` (a pack.json).
                    let music_files = crate::web::load_music(&world).await;
                    let sounds = crate::web::load_sounds().await;
                    // Before the game starts: the simulation needs the ground.
                    let ground = crate::web::load_heightmap(&mut world).await;
                    let mut gpu = Gpu::new(window.clone(), quality, shadow_filter).await?;
                    // The plants this browser kept at an earlier visit, before the world is
                    // built ([`crate::plant_shelf`]).
                    if let Some(plants) = crate::web_plants::open(&world).await {
                        gpu.view.keep_plants(plants);
                    }
                    // The page streams its cells within a memory budget: a page has far less
                    // memory than a native host (`docs/design/streaming.md`, *The browser*).
                    // An eighth of what the browser says the device has, `?memory=<MiB>` over
                    // it and `?memory=0` for none; what was decided is told on the console.
                    let (budget, decided) = crate::stream_budget::page_budget(
                        crate::web::query("memory").as_deref(),
                        crate::web::device_memory_gib(),
                    );
                    for line in &decided {
                        tell(line);
                    }
                    if let Some(bytes) = budget.bytes
                        && let Err(e) = gpu.view.stream_within_memory(bytes)
                    {
                        tell(&e);
                    }
                    // The start menu first, the simulation waiting for Play; `?play=` starts
                    // at once. A bundled game (`web::bundled_world`): the page is titled with
                    // its name.
                    // `?net=` or `?relay=` joins a session, which plays at once too.
                    let start = crate::game::Start {
                        menu: crate::web::query("play").is_none()
                            && crate::web::query("net").is_none()
                            && crate::web::query("relay").is_none(),
                        slices: crate::web::query("net").is_none()
                            && crate::web::query("relay").is_none(),
                        ..crate::game::Start::default()
                    };
                    let mut game = match game_name {
                        Some(name) => Game::open(world, &start)?.titled(name),
                        None => Game::open(world, &start)?,
                    };
                    game.set_bundle_fonts(crate::web::bundle_fonts());
                    if let Some(catalogs) = catalogs {
                        // The images first: the loading screen is the first picture.
                        let images = catalogs.read.images();
                        crate::files_bar::expect(images.len());
                        game.provide_assets(crate::web::load_images(images).await);
                        game.set_bundle_catalogs(catalogs);
                    }
                    // The bundled game's languages, beside its world file (`design/locale.md`,
                    // *A bundle*): one layer over the engine's own, before the first frame, so
                    // the HUD and the messages by key speak them.
                    if let Some(tables) = crate::web::load_bundle_languages().await {
                        game.session_mut().set_locale_tables(&[tables]);
                    }
                    // Its HUD profiles and its menus, beside its world file too
                    // (`design/hud.md`, *A bundle*): the page draws the game's own interface,
                    // as a native window of the bundle does through `file.open`.
                    if let Some((hud, menus)) = crate::web::load_bundle_interface().await {
                        // Their images first, so that the start menu is drawn with its own.
                        let images = hud.images().into_iter().chain(menus.images().into_keys());
                        let images: Vec<String> = images.collect();
                        crate::files_bar::expect(images.len());
                        game.provide_assets(crate::web::load_images(images).await);
                        game.set_bundle_interface(hud, menus);
                    }
                    crate::files_bar::over();
                    gpu.view.loading_goes_on_from(crate::files_bar::SHARE);
                    // `?fov=<degrees>`: the player's own field of view, over the world's. A value
                    // that is not one from 30 to 120 is told on the console; the world's is
                    // used.
                    match crate::web::query("fov").map(|text| crate::args::parse_fov(&text)) {
                        Some(Ok(degrees)) => game.set_fov(Some(degrees)),
                        Some(Err(e)) => {
                            tell(&format!("?fov={e}; the world's field of view is used"));
                        }
                        None => {}
                    }
                    // The user's own controls, volumes and settings the page kept, the
                    // browser's language, and `?lang=`, `?ui_scale=`, `?palette=`,
                    // `?reduce_motion=` over them for this page (`docs/design/locale.md`).
                    // `?net=ws://host:port/`: the page joins the session a server serves there
                    // (`gamecraft-cli serve --net`, a native window's `net.host`) and plays
                    // the character the server gives its seat: once its frames run steady
                    // (`App::frame`, [`LateJoin`]). A server that refuses is told on the
                    // console, and the page plays its own world.
                    let net = crate::web::query("net");
                    if let Some(url) = &net {
                        tell(&format!(
                            "The page joins the session at {url} once its frames run steady"
                        ));
                    }
                    // `?relay=ws://host:port&seat=K&peers=N&name=X`: the page becomes a peer
                    // of the session of peers at the relay (`gamecraft-cli serve --relay`),
                    // the character `seat` of its world to play, once its frames run steady
                    // (`App::frame`, [`LateJoin`], `Game::join_peers`): the same handshake as
                    // the command line's, and the same refusals, shown on the page
                    // (`web::note`). `?script=<url>` gives its input by tick
                    // (`Game::follow_script`) and `?ticks=N` the tick it holds at
                    // (`Game::hold_at`), as the command line's `--script` and `--ticks`.
                    let peer = match peer_join_from_query(&|name| crate::web::query(name)) {
                        Ok(peer) => peer,
                        Err(e) => {
                            tell(&e);
                            crate::web::note(&e);
                            None
                        }
                    };
                    // `?join-at=K`: the page joins at its K-th frame instead of when its
                    // frames run steady.
                    let join_at = match join_frame_from_query(&|name| crate::web::query(name)) {
                        Ok(frame) => frame,
                        Err(e) => {
                            tell(&e);
                            crate::web::note(&e);
                            None
                        }
                    };
                    if let Some(join) = &peer {
                        tell(&format!(
                            "The page joins the session of peers at {} as seat {} ({}) {}",
                            crate::web::query("relay").unwrap_or_default(),
                            join.seat,
                            join.name,
                            match join_at {
                                Some(frame) => format!("at frame {frame}"),
                                None => "once its frames run steady".to_string(),
                            }
                        ));
                        if let Some(url) = crate::web::query("script") {
                            match crate::web::fetch_text(&url).await {
                                Ok(text) => {
                                    match serde_json::from_str::<serde_json::Value>(&text) {
                                        Ok(script) => {
                                            if let Err(e) = game.follow_script(&script) {
                                                tell(&format!("?script={e}"));
                                                crate::web::note(&e);
                                            }
                                        }
                                        Err(e) => {
                                            let e = format!("?script={url}: it is not JSON: {e}");
                                            tell(&e);
                                            crate::web::note(&e);
                                        }
                                    }
                                }
                                Err(e) => {
                                    tell(&format!("?script={e}"));
                                    crate::web::note(&format!("?script={e}"));
                                }
                            }
                        }
                        match crate::web::query("ticks").map(|text| text.trim().parse::<u64>()) {
                            None => {}
                            Some(Ok(tick)) => game.hold_at(Some(tick)),
                            Some(Err(_)) => {
                                let e = format!(
                                    "?ticks={}: not a whole number of ticks; the page holds at \
                                     no tick",
                                    crate::web::query("ticks").unwrap_or_default()
                                );
                                tell(&e);
                                crate::web::note(&e);
                            }
                        }
                    }
                    // `?plan=<url>`: with `?net=`, the seat's plan the page follows once it is
                    // seated (`Game::follow_plan`, as `--plan` natively).
                    if let Some(url) = crate::web::query("plan") {
                        match crate::web::fetch_text(&url).await {
                            Ok(text) => match serde_json::from_str::<serde_json::Value>(&text) {
                                Ok(plan) => {
                                    if let Err(e) = game.follow_plan(&plan) {
                                        tell(&format!("?plan={e}"));
                                    }
                                }
                                Err(e) => tell(&format!("?plan={url}: it is not JSON: {e}")),
                            },
                            Err(e) => tell(&format!("?plan={e}")),
                        }
                    }
                    game.read_user_controls(crate::web::local_storage_get(
                        crate::web::CONTROLS_KEY,
                    ));
                    game.load_player_mix(None);
                    game.persist_controls(true);
                    game.persist_quick_saves();
                    game.read_user_settings(crate::web::local_storage_get(
                        crate::web::SETTINGS_KEY,
                    ));
                    game.read_system_language(crate::web::navigator_language());
                    game.persist_settings(true);
                    let (settings, told) = crate::args::settings_from_query(
                        &|name| crate::web::query(name),
                        game.session().settings(),
                    );
                    for line in told {
                        tell(&line);
                    }
                    game.session_mut().set_settings(settings);
                    if crate::web::query("quality").is_some() {
                        game.set_quality_over(quality);
                    }
                    game.provide_assets(files);
                    game.fetch_late_files(late);
                    // The page's Web Audio; a browser that gives none is told on the console.
                    let bank = match &sounds {
                        Some((named, files)) => crate::audio::bank_of(named, |path| {
                            files
                                .iter()
                                .find(|(name, _)| name == path)
                                .map(|(_, bytes)| bytes.clone())
                                .ok_or_else(|| format!("{path} was not fetched"))
                        }),
                        None => Bank::own(),
                    };
                    let mut audio = match crate::audio::backend::WebAudio::new() {
                        Ok(backend) => Audio::new(bank, Box::new(backend)),
                        Err(why) => {
                            crate::web::console(&format!("sound: {why}"));
                            Audio::silent(bank)
                        }
                    };
                    // The music is read from the files the page fetched.
                    audio.set_music_loader(Box::new(move |path: &str| {
                        music_files
                            .iter()
                            .find(|(name, _)| name == path)
                            .map(|(_, bytes)| bytes.clone())
                            .ok_or_else(|| format!("{path} was not fetched"))
                    }));
                    game.set_audio(audio);
                    Ok(Started {
                        game,
                        gpu,
                        ground,
                        net,
                        peer,
                        join_at,
                    })
                }
                .await;
                *pending.borrow_mut() = Some(started);
                window.request_redraw();
            });
        }
        window.request_redraw();
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        if matches!(
            event,
            WindowEvent::KeyboardInput { .. }
                | WindowEvent::ModifiersChanged(_)
                | WindowEvent::MouseInput { .. }
                | WindowEvent::MouseWheel { .. }
        ) {
            self.date_event();
        }
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => self.screen.resized(size.width, size.height),
            WindowEvent::KeyboardInput { event, .. } => {
                // F3 says the frame's cost in the title bar; a controls file that binds F3
                // has the key, as the game's.
                if asks_stats(
                    self.game.as_ref(),
                    &event.physical_key,
                    event.state == ElementState::Pressed,
                    event.repeat,
                ) {
                    self.show_stats = !self.show_stats;
                    return;
                }
                // Escape is Back on a join's screen and on a failed loading; Enter too on a
                // failed one, whose button it presses.
                let back = match event.physical_key {
                    PhysicalKey::Code(KeyCode::Escape) => self.loading_has_back(),
                    PhysicalKey::Code(KeyCode::Enter) => self.loading_failed(),
                    _ => false,
                };
                if event.state == ElementState::Pressed && back {
                    self.loading_back();
                    return;
                }
                let Some(game) = &mut self.game else {
                    return;
                };
                let pressed = event.state == ElementState::Pressed;
                let (release, confined) = {
                    let release = crate::keys::key_event(
                        game,
                        &event.physical_key,
                        pressed,
                        event.repeat,
                        event.text.as_deref(),
                    );
                    (release, game.pointer_confined())
                };
                if release {
                    self.release();
                }
                if let Some(window) = &self.window {
                    confine_cursor(window, self.captured, &mut self.confined, confined);
                }
            }
            WindowEvent::ModifiersChanged(modifiers) => {
                // A modifier key's own event does not reach every window; this does, so the
                // keys are pressed and let go from it too (`keys::modifiers_changed`).
                let Some(game) = &mut self.game else {
                    return;
                };
                let state = modifiers.state();
                let (release, confined) = {
                    let release = crate::keys::modifiers_changed(
                        game,
                        state.control_key(),
                        state.shift_key(),
                        state.alt_key(),
                    );
                    (release, game.pointer_confined())
                };
                if release {
                    self.release();
                }
                if let Some(window) = &self.window {
                    confine_cursor(window, self.captured, &mut self.confined, confined);
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let pressed = state == ElementState::Pressed;
                // A failed loading's Back button takes the click.
                if pressed && button == MouseButton::Left && self.loading_failed() {
                    let size = self.screen.gpu().map(|gpu| {
                        let (w, h) = gpu.view.size();
                        ([w as f32, h as f32], gpu.view.theme())
                    });
                    if let (Some(at), Some((size, theme))) = (self.cursor_px, size)
                        && gamecraft_render::loading::on_back(at, size, &theme)
                    {
                        self.loading_back();
                    }
                    return;
                }
                // Before there is a game the pointer is nobody's.
                let free = self.game.as_ref().is_none_or(Game::pointer_is_free);
                if pressed && !self.captured && !free {
                    // The click that locks the pointer does nothing else.
                    self.capture();
                } else if let (Some(input), Some(game)) = (mouse_input(button), &mut self.game) {
                    // The game master's camera has the pointer: a click selects and orders, a
                    // drag of the right button looks, and the pointer stays free.
                    let _ = game.input(input, pressed);
                    let confined = game.pointer_confined();
                    if let Some(window) = &self.window {
                        confine_cursor(window, self.captured, &mut self.confined, confined);
                    }
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor_px = Some([position.x as f32, position.y as f32]);
                // The cursor and the window in the same pixels (logical): the game wants their
                // ratio, to send a ray through what the person points at.
                if let (Some(game), Some(window)) = (&mut self.game, &self.window) {
                    let scale = window.scale_factor();
                    let at = position.to_logical::<f64>(scale);
                    let size = window.inner_size().to_logical::<f64>(scale);
                    game.cursor(at.x, at.y, size.width, size.height);
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                // Whole notches only: a line as it comes, 120 pixels each (a touchpad).
                let lines = match delta {
                    MouseScrollDelta::LineDelta(_, lines) => f64::from(lines),
                    MouseScrollDelta::PixelDelta(pixels) => pixels.y / WHEEL_PIXELS_PER_NOTCH,
                };
                if lines.is_finite() {
                    self.wheel_lines += lines;
                }
                while self.wheel_lines >= 1.0 {
                    self.wheel_lines -= 1.0;
                    self.notch(true);
                }
                while self.wheel_lines <= -1.0 {
                    self.wheel_lines += 1.0;
                    self.notch(false);
                }
            }
            WindowEvent::Focused(false) => {
                if let Some(game) = &mut self.game {
                    game.release_keys();
                    game.release_mouse();
                }
                self.release();
            }
            WindowEvent::RedrawRequested => self.frame(),
            _ => {}
        }
    }

    fn device_event(&mut self, _: &ActiveEventLoop, _: DeviceId, event: DeviceEvent) {
        if let (DeviceEvent::MouseMotion { delta: (dx, dy) }, true, 0, Some(game)) =
            (event, self.captured, self.settling, &mut self.game)
        {
            game.look(dx, dy);
        }
    }

    /// Between two frames: the control lines, then the next frame.
    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.closing {
            event_loop.exit();
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        self.serve_control();
        // The game is read beside these pictures, which leave it the machine: as few of them as
        // of a loading's slices.
        #[cfg(not(target_arch = "wasm32"))]
        if self.opening.is_some()
            && let (Some(last), Some(gpu)) = (self.last_frame, self.screen.gpu())
        {
            let next = last + Duration::from_secs_f64(gpu.view.slice_ms() / 1000.0);
            if Instant::now() < next {
                event_loop.set_control_flow(ControlFlow::WaitUntil(next));
                return;
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let limit = self.display.and_then(|display| display.frame_limit);
            if let Some(at) = self.limiter.wait_until(Instant::now(), limit) {
                event_loop.set_control_flow(ControlFlow::WaitUntil(at));
                return;
            }
            event_loop.set_control_flow(ControlFlow::Wait);
        }
        #[cfg(target_arch = "wasm32")]
        event_loop.set_control_flow(if self.load_between_frames() {
            ControlFlow::Poll
        } else {
            ControlFlow::Wait
        });
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }
}

/// How a window that ran came to its end.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    /// It was closed.
    Closed,
    /// Its game could not be opened, which it said.
    Refused,
}

/// Opens the window natively on what `ask` names and runs until it is closed. The game is read
/// on a thread of its own while the window shows its loading screen ([`crate::opening`]). With
/// `--stdin`, a thread reads control lines; with `--control`, a socket takes them: the frames
/// run them between two of them once the game is there, and a reader wakes the window for each
/// line. `args` say how the window is, and what the game is asked for when it is there.
#[cfg(not(target_arch = "wasm32"))]
pub fn run_native(ask: crate::opening::Ask, args: crate::args::Args) -> Result<Ended, String> {
    let started = Instant::now();
    let event_loop = EventLoop::new()
        .map_err(|e| format!("no window can be opened here ({e}); GameCraft needs a display"))?;
    // A control line wakes the window, which answers it between two frames
    // (`App::about_to_wait`): a window that is hidden still answers.
    let wake = event_loop.create_proxy();
    let waker = move || {
        let _ = wake.send_event(());
    };
    let mut control = Control::new(crate::control::LatestFrame::new());
    if args.stdin {
        control = control.with_stdin(Control::read_stdin(waker.clone()));
    }
    #[cfg(unix)]
    if let Some(path) = &args.control {
        let socket = gamecraft_automation::ControlSocket::listen(path, waker)?;
        tell(&format!(
            "GameCraft: the control socket is {} (an agent attaches with `gamecraft-cli mcp \
             --bridge {}`)",
            path.display(),
            path.display()
        ));
        control = control.with_socket(socket);
    }
    #[cfg(not(unix))]
    if args.control.is_some() {
        return Err(
            "--control is not supported on this platform yet: the control socket is a Unix \
             domain socket (a named pipe is planned for Windows, docs/decisions.md)"
                .to_string(),
        );
    }
    let mut opening = Opening::begin(ask)?;
    args.dress(opening.shown());
    let mut app = App::new(
        args.quality,
        args.shadow_filter,
        None,
        PadConfig {
            invert_look: args.invert_look,
            ..PadConfig::default()
        },
    );
    app.opening = Some(opening);
    app.args = args;
    app.started = Some(started);
    app.control = Some(control);
    event_loop
        .run_app(&mut app)
        .map_err(|e| format!("the window stopped: {e}"))?;
    match app.failure {
        Some(why) => Err(why),
        None if app.opening.as_ref().is_some_and(Opening::failed) => Ok(Ended::Refused),
        None => Ok(Ended::Closed),
    }
}

/// Gives `game` the plan in the file `path` to follow, or tells why not.
#[cfg(not(target_arch = "wasm32"))]
fn follow_plan(game: &mut Game, path: &std::path::Path) {
    let followed = std::fs::read_to_string(path)
        .map_err(|e| format!("it cannot be read: {e}"))
        .and_then(|text| {
            serde_json::from_str::<serde_json::Value>(&text)
                .map_err(|e| format!("it is not JSON: {e}"))
        })
        .and_then(|plan| game.follow_plan(&plan));
    match followed {
        Ok(()) => tell(&format!(
            "GameCraft: following the plan {} once the server gives this window a seat",
            path.display()
        )),
        Err(e) => tell(&format!("--plan {}: {e}", path.display())),
    }
}

/// The window the control asks for a frame or for what the latest frame played
/// ([`crate::control::Window`]): its device, and the view that drew the frame.
#[cfg(not(target_arch = "wasm32"))]
struct Frames<'a> {
    gpu: &'a mut Gpu,
}

#[cfg(not(target_arch = "wasm32"))]
impl crate::control::Window for Frames<'_> {
    fn picture(&mut self, game: &mut Game) -> Result<Rendered, String> {
        // A picture on demand shows the world with every file in: it waits for the reader,
        // so what it shows never depends on how far the reading was.
        if game.has_deferred() {
            game.note_uploaded(self.gpu.view.uploaded_images());
        }
        self.gpu.view.provide_assets(game.take_assets());
        self.gpu.view.provide_models_ahead(game.take_models_ahead());
        self.gpu
            .view
            .provide_variants_ahead(game.take_variants_ahead());
        self.gpu
            .view
            .provide_decoded_ahead(game.take_decoded_ahead());
        take_picture(game, self.gpu)
    }

    fn played(&self) -> BTreeMap<EntityId, LocomotionReport> {
        self.gpu.view.played()
    }

    fn streaming(
        &mut self,
        game: &mut Game,
        ask: gamecraft_automation::StreamingAsk,
    ) -> Result<Option<gamecraft_render::StreamingReport>, String> {
        self.gpu.view.streaming(game, ask)
    }

    fn stats(&mut self, game: &mut Game, reset: bool) -> Result<serde_json::Value, String> {
        if game.has_deferred() {
            game.note_uploaded(self.gpu.view.uploaded_images());
        }
        self.gpu.view.provide_assets(game.take_assets());
        self.gpu.view.provide_models_ahead(game.take_models_ahead());
        self.gpu
            .view
            .provide_variants_ahead(game.take_variants_ahead());
        self.gpu
            .view
            .provide_decoded_ahead(game.take_decoded_ahead());
        let out = self.gpu.view.stats();
        if reset {
            self.gpu.view.reset_stats();
        }
        Ok(out)
    }

    fn loading(&mut self, game: &mut Game, back: bool) -> Result<serde_json::Value, String> {
        if back && !self.gpu.view.loading_back(game) {
            return Err(
                "`back`: nothing failed to load, so there is nothing to leave; view.loading \
                 says what loads"
                    .to_string(),
            );
        }
        Ok(self.gpu.view.loading_state(game))
    }
}

/// A window without a graphics device: no frame, and nothing played.
#[cfg(not(target_arch = "wasm32"))]
struct NoGpu;

#[cfg(not(target_arch = "wasm32"))]
impl crate::control::Window for NoGpu {
    fn picture(&mut self, _game: &mut Game) -> Result<Rendered, String> {
        Err("the window has no graphics device, so it drew no frame".to_string())
    }

    fn played(&self) -> BTreeMap<EntityId, LocomotionReport> {
        BTreeMap::new()
    }

    fn stats(&mut self, _game: &mut Game, _reset: bool) -> Result<serde_json::Value, String> {
        Err("the window has no graphics device, so it drew no frame".to_string())
    }
}

/// The window's frame for `view.screenshot`: the frame path draws `game` again, offscreen
/// into a texture that can be copied, and the pixels come back as a PNG. What the window
/// shows now: its camera, the poses between the last two ticks, its crosshair and effects.
#[cfg(not(target_arch = "wasm32"))]
fn take_picture(game: &mut Game, gpu: &mut Gpu) -> Result<Rendered, String> {
    let (width, height) = (gpu.config.width, gpu.config.height);
    let size = wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    };
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("gamecraft frame to take"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let target = texture.create_view(&wgpu::TextureViewDescriptor::default());
    let mut encoder = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("gamecraft frame to take"),
        });
    let problems = gpu
        .view
        .redraw(game, &target, &mut encoder)
        .map_err(|e| format!("the window's frame could not be drawn: {e}"))?;
    problems.iter().for_each(|p| tell(p));
    // Rows are copied out padded to the copy alignment; the picture takes them without it.
    let wide = || "the window is too wide for a picture".to_string();
    let row = usize::try_from(width)
        .ok()
        .and_then(|w| w.checked_mul(4))
        .ok_or_else(wide)?;
    let align = u64::from(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT).max(1);
    let padded = u64::try_from(row).map_err(|_| wide())?.div_ceil(align) * align;
    let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("gamecraft frame read back"),
        size: padded.saturating_mul(u64::from(height)),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(u32::try_from(padded).map_err(|_| wide())?),
                rows_per_image: Some(height),
            },
        },
        size,
    );
    gpu.queue.submit([encoder.finish()]);
    let (done, finished) = std::sync::mpsc::channel();
    buffer
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            let _ = done.send(result.is_ok());
        });
    // Waited for in steps, up to a limit: a GPU that does not answer is told of, not waited
    // for.
    let deadline = Instant::now() + Duration::from_secs(PICTURE_WAIT_S);
    loop {
        let poll = wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_millis(100)),
        };
        let _ = gpu.device.poll(poll);
        match finished.try_recv() {
            Ok(true) => break,
            Ok(false) | Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                return Err("the GPU gave the frame back unreadable".to_string());
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "the GPU did not finish the frame in {PICTURE_WAIT_S} s"
            ));
        }
    }
    let data = buffer
        .slice(..)
        .get_mapped_range()
        .map_err(|e| format!("the GPU's frame could not be read: {e}"))?;
    let padded = usize::try_from(padded).map_err(|_| wide())?;
    let rows = usize::try_from(height).map_err(|_| wide())?;
    let mut rgba = Vec::with_capacity(row.saturating_mul(rows));
    for y in 0..rows {
        let from = y.saturating_mul(padded);
        let line = data
            .get(from..from.saturating_add(row))
            .ok_or_else(|| "the GPU gave less than one frame".to_string())?;
        rgba.extend_from_slice(line);
    }
    drop(data);
    buffer.unmap();
    let png = gamecraft_render::encode_png(&rgba, width, height)
        .map_err(|e| format!("the window's frame could not be written as a PNG: {e}"))?;
    let (view, followed) = match game.follows() {
        Follows::Character { id, view, .. } => (
            match view {
                crate::rig::ViewMode::FirstPerson => "first_person",
                crate::rig::ViewMode::ThirdPerson => "third_person",
            },
            Some(id),
        ),
        Follows::Configured { mode, target } => (
            match mode {
                gamecraft_world::CameraMode::Fixed => "fixed",
                gamecraft_world::CameraMode::Follow => "follow",
                gamecraft_world::CameraMode::TopDown => "top_down",
                gamecraft_world::CameraMode::FirstPerson => "first_person",
                gamecraft_world::CameraMode::ThirdPerson => "third_person",
            },
            target,
        ),
        Follows::GameMaster => ("game_master", game.player()),
        _ => ("framing", game.player()),
    };
    Ok(Rendered {
        png,
        info: serde_json::json!({
            "view": view,
            "followed": followed.map(|id| id.0),
            "time_s": game.time_s(),
        }),
    })
}

/// Reads a `.gamecraft` file; the error names the file and what is wrong.
#[cfg(not(target_arch = "wasm32"))]
pub fn load_world_file(path: &std::path::Path) -> Result<gamecraft_world::World, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("the world {} cannot be read: {e}", path.display()))?;
    gamecraft_world::World::from_json(&text)
        .map_err(|e| format!("the world {} is not a valid world: {e}", path.display()))
}

/// Starts the window in the browser: the canvas `gamecraft_canvas`, the world of `?world=<url>`
/// (else the example world), the quality of `?quality=` (else medium).
#[cfg(target_arch = "wasm32")]
pub fn run_web() {
    use winit::platform::web::EventLoopExtWebSys;
    let quality = match crate::web::query("quality") {
        Some(name) => Quality::parse(&name).unwrap_or_else(|e| {
            tell(&e);
            Quality::default()
        }),
        None => Quality::default(),
    };
    // `?shadow_filter=pcss&shadow_radius=0.1`: the sun's shadow filter, over the quality's.
    // A name that is not known, or a radius that does not go with it, is told on the console
    // and the quality's own filter stays.
    let shadow_filter = crate::web::query("shadow_filter").and_then(|name| {
        let radius = crate::web::query("shadow_radius").and_then(|r| r.parse::<f64>().ok());
        ShadowFilter::parse(&name, radius)
            .map_err(|e| {
                tell(
                    &e.replace("`shadow_filter`", "?shadow_filter")
                        .replace("`shadow_radius_m`", "?shadow_radius"),
                );
            })
            .ok()
    });
    match EventLoop::new() {
        Ok(event_loop) => event_loop.spawn_app(App::new(
            quality,
            shadow_filter,
            None,
            PadConfig {
                invert_look: crate::web::query("invert_look").is_some_and(|v| v != "0"),
                ..PadConfig::default()
            },
        )),
        Err(e) => crate::web::fail("GameCraft could not start", &e.to_string()),
    }
}

#[cfg(test)]
mod stats_key_tests {
    use super::*;

    /// F3 pressed switches the frame line: not a repeat of the held key, not its release,
    /// not another key, and not once a controls file binds F3 (the game has the key then).
    #[test]
    fn f3_switches_the_frame_line_unless_the_game_binds_it() {
        let f3 = PhysicalKey::Code(KeyCode::F3);
        assert!(asks_stats(None, &f3, true, false));
        let mut game = Game::new(gamecraft_engine::example_world());
        assert!(asks_stats(Some(&game), &f3, true, false));
        assert!(!asks_stats(Some(&game), &f3, true, true), "a repeat");
        assert!(!asks_stats(Some(&game), &f3, false, false), "let go");
        assert!(!asks_stats(
            Some(&game),
            &PhysicalKey::Code(KeyCode::F4),
            true,
            false
        ));
        let reply = game
            .control(
                r#"{"id": 1, "method": "engine.execute", "params": {"command": "input.bind",
                "params": {"action": "reload", "binding": "F3"}}}"#,
            )
            .unwrap_or_default();
        assert!(reply.contains("\"ok\":true"), "{reply}");
        // The window's controls take the host's map at the next key event.
        game.input(Input::F4, true);
        game.input(Input::F4, false);
        assert!(
            !asks_stats(Some(&game), &f3, true, false),
            "bound: the game's"
        );
    }
}

#[cfg(test)]
mod late_join_tests {
    use super::*;

    /// The first frame of `frames` at which a page with a session to join joins it.
    fn joins_at(frames: &[f64]) -> Option<usize> {
        joins_at_with(
            LateJoin {
                url: Some("ws://127.0.0.1:1/".to_string()),
                ..LateJoin::default()
            },
            frames,
        )
    }

    /// The first frame of `frames` at which the page `late` joins its session.
    fn joins_at_with(mut late: LateJoin, frames: &[f64]) -> Option<usize> {
        frames
            .iter()
            .position(|frame_s| late.wants(*frame_s).is_some())
    }

    #[test]
    fn a_page_joins_once_its_frames_run_steady_and_by_the_twelfth_frame_at_the_latest() {
        // A machine with a GPU: the third quick frame.
        assert_eq!(joins_at(&[0.0; 20]), Some(2));
        // A software adapter, a second a frame: the twelfth frame, never one sooner.
        assert_eq!(joins_at(&[1.2; 20]), Some(11));
        // One long frame (a pipeline compiled) starts the count again; the frames before
        // it promised nothing.
        assert_eq!(joins_at(&[0.1, 0.1, 2.0, 0.1, 0.1, 0.1, 0.1]), Some(5));
        assert_eq!(joins_at(&[0.1, 0.1, 0.49]), Some(2));
        assert_eq!(joins_at(&[0.1, 0.1, 0.51, 0.1, 0.1, 0.1]), Some(5));
        // A frame without a number is not a quick one.
        assert_eq!(joins_at(&[f64::NAN, 0.1, 0.1, 0.1]), Some(3));
        // Without a session to join nothing is asked, nor after the join.
        let mut none = LateJoin::default();
        assert!(none.wants(0.1).is_none());
        let mut late = LateJoin {
            url: Some("ws://127.0.0.1:1/".to_string()),
            ..LateJoin::default()
        };
        assert!(late.wants(0.1).is_none() && late.wants(0.1).is_none());
        assert_eq!(late.wants(0.1), Some("ws://127.0.0.1:1/"));
        late.joined();
        assert!(late.wants(0.1).is_none() && late.url.is_none());
    }

    /// A page that names a frame with `?join-at=K` joins at that frame, however quick or slow
    /// its frames are: a test that must have the other peers in place first counts on it.
    #[test]
    fn a_page_that_names_a_frame_joins_at_it_however_quick_its_frames_are() {
        let join = Some(PeerJoin {
            seat: 1,
            peers: 2,
            name: "page".into(),
        });
        let relay = Some("ws://127.0.0.1:2/".to_string());
        for frames in [[0.0; 40], [1.2; 40], [f64::NAN; 40]] {
            let page = LateJoin::for_page(None, join.clone(), relay.clone(), Some(30));
            assert_eq!(joins_at_with(page, &frames), Some(29));
        }
        // The first frame is frame 1.
        let first = LateJoin::for_page(None, join, relay, Some(1));
        assert_eq!(joins_at_with(first, &[0.0; 3]), Some(0));
        let none = |_: &str| None;
        assert_eq!(join_frame_from_query(&none), Ok(None));
        let of =
            |value: &'static str| move |name: &str| (name == "join-at").then(|| value.to_string());
        assert_eq!(join_frame_from_query(&of("30")), Ok(Some(30)));
        assert_eq!(join_frame_from_query(&of(" 30 ")), Ok(Some(30)));
        for (value, said) in [
            ("0", "?join-at=0: a frame to join at is 1 to 100000"),
            (
                "100001",
                "?join-at=100001: a frame to join at is 1 to 100000",
            ),
            ("soon", "?join-at=soon: not a whole number"),
        ] {
            assert_eq!(join_frame_from_query(&of(value)), Err(said.to_string()));
        }
    }

    /// A page that names a relay joins its session of peers from the same frame on as a page
    /// that names a server: the frames are counted for the relay's address too. Until
    /// 2026-12-19 they were not, and a page with `?relay=` alone never joined (the browser
    /// smoke `relay-smoke.mjs` found it: `window.__gcNet` stayed `null` for 600 frames).
    #[test]
    fn a_page_that_names_a_relay_joins_its_session_once_its_frames_run_steady() {
        let join = |seat| PeerJoin {
            seat,
            peers: 2,
            name: "page".into(),
        };
        let relay = Some("ws://127.0.0.1:2/".to_string());
        let server = Some("ws://127.0.0.1:1/".to_string());
        // A relay alone: its address is the one joined, in a page that names no server.
        let page = LateJoin::for_page(None, Some(join(1)), relay.clone(), None);
        assert_eq!(page.url.as_deref(), Some("ws://127.0.0.1:2/"));
        assert!(page.peer.is_some());
        assert_eq!(joins_at_with(page, &[1.2; 20]), Some(11));
        // The server's address comes first when the page names both.
        let both = LateJoin::for_page(server.clone(), Some(join(1)), relay.clone(), None);
        assert_eq!(both.url.as_deref(), Some("ws://127.0.0.1:1/"));
        assert!(both.peer.is_some());
        // No server and no relay the page can join: nothing is joined, whatever the address
        // says (a bad `?relay=` was said on the page).
        for mut neither in [
            LateJoin::for_page(None, None, None, None),
            LateJoin::for_page(None, None, relay.clone(), None),
        ] {
            assert!(neither.url.is_none() && neither.peer.is_none());
            assert!(neither.wants(0.1).is_none());
        }
    }

    /// The page's `?relay=`, `?seat=`, `?peers=` and `?name=`: defaults where they are left
    /// out, and what is wrong with a value named.
    #[test]
    fn a_relay_in_the_address_is_read_with_its_seat_peers_and_name() {
        let none = |_: &str| None;
        assert_eq!(peer_join_from_query(&none), Ok(None));
        let of = |pairs: Vec<(&str, &str)>| {
            let pairs: Vec<(String, String)> = pairs
                .into_iter()
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect();
            move |name: &str| {
                pairs
                    .iter()
                    .find(|(key, _)| key == name)
                    .map(|(_, value)| value.clone())
            }
        };
        assert_eq!(
            peer_join_from_query(&of(vec![("relay", "ws://127.0.0.1:8080"), ("seat", "1")])),
            Ok(Some(PeerJoin {
                seat: 1,
                peers: 2,
                name: "page".to_string(),
            }))
        );
        assert_eq!(
            peer_join_from_query(&of(vec![
                ("relay", "ws://relay.example:443/"),
                ("seat", "0"),
                ("peers", "4"),
                ("name", "Ann"),
            ])),
            Ok(Some(PeerJoin {
                seat: 0,
                peers: 4,
                name: "Ann".to_string(),
            }))
        );
        for (pairs, said) in [
            (
                vec![("relay", "http://127.0.0.1:8080")],
                "starts with ws://",
            ),
            (vec![("relay", "ws://r:1")], "`seat` is missing"),
            (
                vec![("relay", "ws://r:1"), ("seat", "one")],
                "?seat=one: not a whole number",
            ),
            (
                vec![("relay", "ws://r:1"), ("seat", "300")],
                "?seat=300: a seat of a session of 2 peers is 0 to 1",
            ),
            (
                vec![("relay", "ws://r:1"), ("seat", "3"), ("peers", "3")],
                "?seat=3: a seat of a session of 3 peers is 0 to 2",
            ),
            (
                vec![("relay", "ws://r:1"), ("seat", "1"), ("peers", "1")],
                "?peers=1: a session has 2 to 4 peers",
            ),
            (
                vec![("relay", "ws://r:1"), ("seat", "1"), ("peers", "9")],
                "?peers=9: a session has 2 to 4 peers",
            ),
            (
                vec![("relay", "ws://r:1"), ("seat", "1"), ("peers", "many")],
                "?peers=many: not a whole number",
            ),
            (
                vec![("relay", "ws://r:1"), ("seat", "1"), ("name", " ")],
                "?name=: a peer has a name",
            ),
            (
                vec![
                    ("relay", "ws://r:1"),
                    ("seat", "1"),
                    ("name", "Ann".repeat(25).as_str()),
                ],
                "a peer has a name at the relay, 1 to 64 characters",
            ),
        ] {
            let e = peer_join_from_query(&of(pairs)).unwrap_err();
            assert!(e.contains(said), "{e}");
        }
    }
}
