//! The browser's side: the page's query, fetching a world with its models and the tiles of
//! its heightmap, the console and the page's status card (`index.html`).

use crate::files_bar;
use gamecraft_engine::example_world;
use gamecraft_world::World;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

/// Writes a line to the browser's console.
pub fn console(line: &str) {
    web_sys::console::log_1(&JsValue::from_str(line));
}

/// Sets the page's title.
pub fn set_title(title: &str) {
    if let Some(document) = web_sys::window().and_then(|w| w.document()) {
        document.set_title(title);
    }
}

/// How long ago the page's event that is being handled happened, milliseconds, by the event's
/// own time: a page that draws a slow frame hears of a key only after it. `None` outside an
/// event's handling.
pub fn event_age_ms() -> Option<f64> {
    let window = web_sys::window()?;
    let event = window.event().dyn_into::<web_sys::Event>().ok()?;
    Some(window.performance()?.now() - event.time_stamp())
}

/// Where the page keeps the user's own controls overrides (`docs/design/controls.md`).
pub const CONTROLS_KEY: &str = "gamecraft.controls";
/// The local storage's key of the player's settings (`docs/design/locale.md`).
pub const SETTINGS_KEY: &str = "gamecraft.settings";
/// The local storage's key of the records of the player's runs beside the world
/// (`docs/design/records.md`).
pub const RECORDS_KEY: &str = "gamecraft.records";

/// What the page's local storage keeps under `key`: `None` when there is nothing, or no
/// local storage (a private page that refuses it).
pub fn local_storage_get(key: &str) -> Option<String> {
    let storage = web_sys::window()?.local_storage().ok()??;
    storage.get_item(key).ok().flatten()
}

/// Keeps `text` under `key` in the page's local storage; the error says why it could not.
pub fn local_storage_set(key: &str, text: &str) -> Result<(), String> {
    let storage = web_sys::window()
        .and_then(|w| w.local_storage().ok().flatten())
        .ok_or("this page has no local storage")?;
    storage.set_item(key, text).map_err(|e| {
        format!(
            "the page's local storage could not keep the data: {}",
            describe(&e)
        )
    })
}

/// The browser's language (`navigator.language`, a tag such as `nl-BE`): the interface's when
/// the player chose none.
pub fn navigator_language() -> Option<String> {
    web_sys::window()?
        .navigator()
        .language()
        .filter(|tag| gamecraft_project::locale::is_language_tag(tag))
}

/// A parameter of the page's address (`?world=...`).
pub fn query(name: &str) -> Option<String> {
    let search = web_sys::window()?.location().search().ok()?;
    web_sys::UrlSearchParams::new_with_str(&search)
        .ok()?
        .get(name)
}

// The world file of the game an export bundled into the page's folder (`bundled_world`, kept
// by `load_world`); `?world=` comes first. Its interface's fonts, as its marker names them
// (paths inside `assets/`, `fonts/round.ttf`; `docs/design/ui.md`, *Fonts*), fetched beside
// its models and handed to the window the same way.
thread_local! {
    static WORLD_URL: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
    static BUNDLE_FONTS: std::cell::RefCell<Option<(String, Option<String>)>> =
        const { std::cell::RefCell::new(None) };
    /// The manifest of the bundled game's sounds, as its marker names it (`pack.json` beside
    /// the page), when its packs name any.
    static BUNDLE_SOUNDS: std::cell::RefCell<Option<String>> =
        const { std::cell::RefCell::new(None) };
    /// The languages of the bundled game, as its marker names them (`lang/<tag>.json` beside
    /// the page), when its packs give any.
    static BUNDLE_LANGS: std::cell::RefCell<Vec<String>> =
        const { std::cell::RefCell::new(Vec::new()) };
    /// The interface of the bundled game, as its marker names it: the HUD profiles
    /// (`hud/<id>.json` beside the page) with the one a window starts with, and the ids of
    /// its menus (`menus/<id>.json`).
    static BUNDLE_INTERFACE: std::cell::RefCell<(Option<gamecraft_project::hud::HudSpec>, Vec<String>)> =
        const { std::cell::RefCell::new((None, Vec::new())) };
    /// The manifest and the catalogs of the bundled game, as its marker names them.
    static BUNDLE_CATALOGS: std::cell::RefCell<Vec<String>> =
        const { std::cell::RefCell::new(Vec::new()) };
    /// The file of measurements of the bundled game, as its marker names it.
    static BUNDLE_MEASURED: std::cell::RefCell<Option<String>> =
        const { std::cell::RefCell::new(None) };
}

/// The languages of the bundled game's interface, as its marker names them ([`load_world`]).
pub fn bundle_languages() -> Vec<String> {
    BUNDLE_LANGS.with_borrow(Clone::clone)
}

/// The fonts of the bundled game's interface, as its marker names them ([`load_world`]).
pub fn bundle_fonts() -> Option<(String, Option<String>)> {
    BUNDLE_FONTS.with_borrow(Clone::clone)
}

/// The world the page shows, as a URL: `?world=<url>`, else the world file of the game an
/// export bundled into the page's folder. Its `assets/` and `terrain/heightmap/` are looked
/// for beside it.
pub fn world_url() -> Option<String> {
    query("world").or_else(|| WORLD_URL.with_borrow(Clone::clone))
}

/// The page's canvas, `gamecraft_canvas`.
pub fn canvas() -> Option<web_sys::HtmlCanvasElement> {
    web_sys::window()?
        .document()?
        .get_element_by_id("gamecraft_canvas")?
        .dyn_into()
        .ok()
}

/// A JavaScript error as text.
pub(crate) fn describe(e: &JsValue) -> String {
    e.as_string()
        .or_else(|| {
            e.dyn_ref::<js_sys::Error>()
                .map(|e| String::from(e.message()))
        })
        .unwrap_or_else(|| format!("{e:?}"))
}

/// Calls `window[name](...args)` if the page defines it.
fn call(name: &str, args: &[&str]) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let Ok(f) = js_sys::Reflect::get(&window, &JsValue::from_str(name)) else {
        return;
    };
    let Ok(f) = f.dyn_into::<js_sys::Function>() else {
        return;
    };
    let list: js_sys::Array = args.iter().map(|a| JsValue::from_str(a)).collect();
    let _ = f.apply(&JsValue::NULL, &list);
}

/// Shows the page's error card.
pub fn fail(title: &str, detail: &str) {
    call("gcFail", &[title, detail]);
}

/// Hides the page's status card: the game runs.
pub fn ready() {
    call("gcHide", &[]);
}

/// Shows a panel of plain text in the corner of the page, a line each (the game master's
/// mode while it is on, `gamecraft-gm`), or hides it when `text` is empty. The page is told
/// again only when the text changed.
pub fn hud(text: &str) {
    thread_local! {
        static SHOWN: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
    }
    SHOWN.with_borrow_mut(|shown| {
        if shown != text {
            *shown = text.to_string();
            call("gcHud", &[text]);
        }
    });
}

/// Shows the page's line of keys at its foot, or hides it: an open menu has its Back and Quit
/// there, and a loading screen its bar. The page is told again only when it changes.
pub fn keys(shown: bool) {
    thread_local! {
        static SHOWN: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    }
    if SHOWN.replace(Some(shown)) != Some(shown) {
        call("gcKeys", &[if shown { "on" } else { "" }]);
    }
}

/// Tells the page what the game is in the network session (`?net=`): `window.__gcNet` holds
/// the last text, for a test or a tool that reads the page. The page is told again only when
/// the text changed.
pub fn net_state(text: &str) {
    thread_local! {
        static SHOWN: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
    }
    SHOWN.with_borrow_mut(|shown| {
        if shown != text {
            *shown = text.to_string();
            call("gcNet", &[text]);
        }
    });
}

/// Shows what the network session said on the page, in a note over the game (a session of
/// peers the page joins with `?relay=`: a refusal at the handshake, a peer that comes or
/// goes, a session that ends), as plain text a line each: what a native window prints. The
/// note fades after a while; `window.__gcNote` holds the last text, for a test or a tool
/// that reads the page.
pub fn note(text: &str) {
    call("gcNote", &[text]);
}

/// Tells the page how the window streams its cells: `window.__gcStream` holds the last text,
/// what `view.streaming` answers as JSON, for a test or a tool that reads the page. The page
/// is told again only when the text changed.
pub fn stream_state(text: &str) {
    thread_local! {
        static SHOWN: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
    }
    SHOWN.with_borrow_mut(|shown| {
        if shown != text {
            *shown = text.to_string();
            call("gcStream", &[text]);
        }
    });
}

/// What the browser says of the device's memory, GiB (`navigator.deviceMemory`: Chromium
/// only, in a secure context, rounded down to a power of two and no more than 8); `None`
/// when the browser says nothing usable.
pub fn device_memory_gib() -> Option<f64> {
    let navigator = web_sys::window()?.navigator();
    let value = js_sys::Reflect::get(&navigator, &JsValue::from_str("deviceMemory")).ok()?;
    let gib = value.as_f64()?;
    (gib.is_finite() && gib > 0.0).then_some(gib)
}

/// Keeps the page's status card over the running game, saying that the world has no ground
/// and why (`detail`: the tile's file and what is wrong with it). The game runs as the window
/// does natively without the samples: nothing stands until the tiles are beside the file.
pub fn ground_missing(detail: &str) {
    call("gcGround", &[detail]);
}

/// The page's connection to a server or a relay of the network session: a WebSocket behind
/// the `Link` the sockets and the loopback are (`crates/gamecraft-net/src/link.rs`) and the
/// [`Transport`] a joined window and a peer ask why it ended (`crates/gamecraft-net/src/
/// transport.rs`), so the same client and the same peer's end run over it. What comes in is
/// queued between two frames: nothing waits on the socket.
pub(crate) struct WebLink {
    socket: web_sys::WebSocket,
    /// The packets that came, in the order they came.
    inbox: Packets,
    /// The packets written before the browser made the connection; they go out once it did.
    /// A socket's `connect` returns when the handshake is done, a page's does not wait.
    outbox: Packets,
    /// Set when the connection ended, from either side, with why.
    ended: std::rc::Rc<std::cell::RefCell<Option<String>>>,
    /// What the connection counted, packets and bytes both ways.
    counters: std::rc::Rc<std::cell::RefCell<gamecraft_net::link::Counters>>,
    /// Kept so the browser keeps calling them; dropped, the socket calls none of them.
    handlers: Vec<wasm_bindgen::closure::Closure<dyn FnMut(JsValue)>>,
    /// A peer's hello at a relay ([`gamecraft_net::Transport::greet`]): it goes out as soon
    /// as the relay's first frame, its card, came, without a frame of the page's.
    hello: std::rc::Rc<std::cell::RefCell<Option<Vec<u8>>>>,
}

impl WebLink {
    /// Opens the connection to the server at `url` (`ws://HOST:PORT/`). The browser makes the
    /// handshake's key and the frames' masks itself: `seed` is not used here.
    pub(crate) fn connect(url: &str, seed: u64) -> Result<WebLink, gamecraft_net::NetError> {
        let _ = seed;
        let address = gamecraft_net::parse_url(url)?;
        let socket = web_sys::WebSocket::new(&address.to_string()).map_err(|e| {
            gamecraft_net::NetError::Session(format!(
                "cannot open a WebSocket to {address}: {}",
                describe(&e)
            ))
        })?;
        socket.set_binary_type(web_sys::BinaryType::Arraybuffer);
        let mut link = WebLink {
            socket,
            inbox: Default::default(),
            outbox: Default::default(),
            ended: Default::default(),
            counters: Default::default(),
            handlers: Vec::new(),
            hello: Default::default(),
        };
        link.listen();
        Ok(link)
    }

    /// Takes the socket's events off it, so none reaches a handler that is about to be dropped
    /// (the browser would throw on it).
    fn detach(&mut self) {
        self.socket.set_onopen(None);
        self.socket.set_onmessage(None);
        self.socket.set_onclose(None);
        self.socket.set_onerror(None);
        self.handlers.clear();
    }

    /// Hooks the socket's events: a packet is queued, the end is remembered, and the packets
    /// written while the connection was made go out once it is.
    fn listen(&mut self) {
        let outbox = self.outbox.clone();
        let ended = self.ended.clone();
        let counters = self.counters.clone();
        let socket = self.socket.clone();
        let on_open =
            wasm_bindgen::closure::Closure::<dyn FnMut(JsValue)>::new(move |_event: JsValue| {
                flush(&socket, &outbox, &ended, &counters);
            });
        self.socket
            .set_onopen(Some(on_open.as_ref().unchecked_ref()));
        self.handlers.push(on_open);

        let inbox = self.inbox.clone();
        let ended = self.ended.clone();
        let counters = self.counters.clone();
        let hello = self.hello.clone();
        let hello_socket = self.socket.clone();
        let on_message =
            wasm_bindgen::closure::Closure::<dyn FnMut(JsValue)>::new(move |event: JsValue| {
                let data = event.unchecked_into::<web_sys::MessageEvent>().data();
                let bytes = if let Some(buffer) = data.dyn_ref::<js_sys::ArrayBuffer>() {
                    Some(js_sys::Uint8Array::new(buffer).to_vec())
                } else {
                    data.dyn_ref::<js_sys::Uint8Array>()
                        .map(js_sys::Uint8Array::to_vec)
                };
                if let Some(len) = bytes.as_ref().map(Vec::len) {
                    counters.borrow_mut().received(len);
                }
                let mut queue = inbox.borrow_mut();
                // A page that shows no frame reads nothing: the connection ends there, as a
                // socket's reader waits, instead of memory growing without end. What is
                // queued stays, the welcome of a seat among it, which a page that returns
                // needs; what comes now is dropped.
                if queue.len() >= QUEUED_PACKETS {
                    ended.borrow_mut().get_or_insert_with(|| {
                        "the page did not read its packets in time".to_string()
                    });
                } else if let Some(bytes) = bytes {
                    queue.push_back(bytes);
                }
                drop(queue);
                // The relay's card came: a peer's hello goes out now, not on the page's next
                // frame, which a software adapter draws seconds later.
                let pending = hello.borrow_mut().take();
                if let Some(frame) = pending {
                    match hello_socket.send_with_u8_array(&frame) {
                        Ok(()) => counters.borrow_mut().sent(frame.len()),
                        Err(e) => {
                            *hello.borrow_mut() = Some(frame);
                            ended.borrow_mut().get_or_insert_with(|| {
                                format!("the connection was lost on a write: {}", describe(&e))
                            });
                        }
                    }
                }
            });
        self.socket
            .set_onmessage(Some(on_message.as_ref().unchecked_ref()));
        self.handlers.push(on_message);

        let ended = self.ended.clone();
        let on_close =
            wasm_bindgen::closure::Closure::<dyn FnMut(JsValue)>::new(move |event: JsValue| {
                let event = event.unchecked_into::<web_sys::CloseEvent>();
                ended.borrow_mut().get_or_insert_with(|| {
                    format!(
                        "the server closed the connection (code {}, {})",
                        event.code(),
                        event.reason()
                    )
                });
            });
        self.socket
            .set_onclose(Some(on_close.as_ref().unchecked_ref()));
        self.handlers.push(on_close);

        let ended = self.ended.clone();
        let on_error =
            wasm_bindgen::closure::Closure::<dyn FnMut(JsValue)>::new(move |_event: JsValue| {
                ended
                    .borrow_mut()
                    .get_or_insert_with(|| "the connection to the server failed".to_string());
            });
        self.socket
            .set_onerror(Some(on_error.as_ref().unchecked_ref()));
        self.handlers.push(on_error);
    }

    /// Why the connection ended, once it did; a socket that closed without saying why says
    /// so now.
    pub(crate) fn ended(&self) -> Option<String> {
        if let Some(why) = self.ended.borrow().as_ref() {
            return Some(why.clone());
        }
        match self.socket.ready_state() {
            web_sys::WebSocket::CLOSED | web_sys::WebSocket::CLOSING => Some(
                self.ended
                    .borrow_mut()
                    .get_or_insert_with(|| "the connection to the server was closed".to_string())
                    .clone(),
            ),
            _ => None,
        }
    }

    /// Closes the connection; one that is gone already is closed all the same.
    pub(crate) fn close(&mut self) -> Result<(), gamecraft_net::NetError> {
        self.ended
            .borrow_mut()
            .get_or_insert_with(|| "closed by the window".to_string());
        self.outbox.borrow_mut().clear();
        self.hello.borrow_mut().take();
        let _ = self.socket.close();
        self.detach();
        Ok(())
    }
}

/// Writes the packets kept while the connection was made; a write that fails ends the
/// connection there, as one does in `send`.
fn flush(
    socket: &web_sys::WebSocket,
    outbox: &Packets,
    ended: &std::cell::RefCell<Option<String>>,
    counters: &std::cell::RefCell<gamecraft_net::link::Counters>,
) {
    while let Some(frame) = outbox.borrow_mut().pop_front() {
        if let Err(e) = socket.send_with_u8_array(&frame) {
            *ended.borrow_mut() = Some(format!(
                "the connection was lost on a write: {}",
                describe(&e)
            ));
            outbox.borrow_mut().clear();
        } else {
            counters.borrow_mut().sent(frame.len());
        }
    }
}

impl gamecraft_net::Link for WebLink {
    fn send(&mut self, _now: u64, frame: Vec<u8>) -> Result<(), gamecraft_net::NetError> {
        if frame.len() > gamecraft_net::MAX_PACKET_BYTES {
            return Err(gamecraft_net::NetError::TooLarge {
                what: "a packet on a WebSocket, in bytes,",
                size: frame.len(),
                max: gamecraft_net::MAX_PACKET_BYTES,
            });
        }
        if self.ended().is_some() {
            return Err(gamecraft_net::NetError::Session(
                "the connection is closed; net.join connects again".to_string(),
            ));
        }
        if self.socket.ready_state() != web_sys::WebSocket::OPEN {
            // The browser is still making the connection: the packet goes out once it is made,
            // unless the server is never reached and the queue is full.
            let mut outbox = self.outbox.borrow_mut();
            if outbox.len() >= QUEUED_PACKETS {
                *self.ended.borrow_mut() =
                    Some("the server was not reached: its connection was never made".to_string());
                outbox.clear();
                return Err(gamecraft_net::NetError::Session(
                    "the connection to the server was never made; net.join connects again"
                        .to_string(),
                ));
            }
            outbox.push_back(frame);
            return Ok(());
        }
        self.socket
            .send_with_u8_array(&frame)
            .inspect(|_| self.counters.borrow_mut().sent(frame.len()))
            .map_err(|e| {
                self.ended.borrow_mut().get_or_insert_with(|| {
                    format!("the connection was lost on a write: {}", describe(&e))
                });
                gamecraft_net::NetError::Session(
                    "the connection to the server was lost on a write".to_string(),
                )
            })
    }

    fn receive(&mut self, _now: u64) -> Option<Vec<u8>> {
        self.inbox.borrow_mut().pop_front()
    }
}

/// What a joined window and a peer ask the connection besides its packets
/// (`crates/gamecraft-net/src/transport.rs`).
impl gamecraft_net::Transport for WebLink {
    fn ended(&self) -> Option<String> {
        WebLink::ended(self)
    }

    fn close(&mut self) -> Result<(), gamecraft_net::NetError> {
        WebLink::close(self)
    }

    fn counters(&self) -> gamecraft_net::link::Counters {
        *self.counters.borrow()
    }

    fn greet(&mut self, hello: Vec<u8>) -> bool {
        *self.hello.borrow_mut() = Some(hello);
        true
    }
}

impl Drop for WebLink {
    fn drop(&mut self) {
        let _ = self.socket.close();
        self.detach();
    }
}

/// A queue of packets the handlers fill and the game empties.
type Packets = std::rc::Rc<std::cell::RefCell<std::collections::VecDeque<Vec<u8>>>>;

/// The most packets the page's connection keeps for the game between two frames, and the
/// most it keeps for the server while the connection is made.
const QUEUED_PACKETS: usize = 512;

/// Waits for the page's WebGPU check (`window.__gcReady`); its error says what is missing.
pub async fn wait_for_webgpu() -> Result<(), String> {
    let window = web_sys::window().ok_or("the page has no window")?;
    let ready =
        js_sys::Reflect::get(&window, &JsValue::from_str("__gcReady")).map_err(|e| describe(&e))?;
    if let Ok(promise) = ready.dyn_into::<js_sys::Promise>() {
        JsFuture::from(promise)
            .await
            .map_err(|e| format!("WebGPU is not available: {}", describe(&e)))?;
    }
    Ok(())
}

/// How long a server may take to begin its answer: after it a file counts as one that cannot be
/// had, so that a silent server never holds the page for ever.
const ANSWER_MS: i32 = 30_000;

/// Fetches `url`: the response once the server answers, or an error after [`ANSWER_MS`].
fn answered(window: &web_sys::Window, url: &str) -> js_sys::Promise {
    let silent = js_sys::Promise::new(&mut |_, reject| {
        let why = JsValue::from_str("the server did not answer within 30 seconds");
        let _ =
            window.set_timeout_with_callback_and_timeout_and_arguments_1(&reject, ANSWER_MS, &why);
    });
    js_sys::Promise::race(&js_sys::Array::of2(&window.fetch_with_str(url), &silent))
}

/// Fetches `url` as text.
pub(crate) async fn fetch_text(url: &str) -> Result<String, String> {
    let window = web_sys::window().ok_or("the page has no window")?;
    let response = JsFuture::from(answered(&window, url))
        .await
        .map_err(|e| format!("the world {url} could not be fetched: {}", describe(&e)))?;
    let response: web_sys::Response = response
        .dyn_into()
        .map_err(|_| format!("fetching {url} gave no response"))?;
    if !response.ok() {
        return Err(format!(
            "fetching the world {url} answered {} {}",
            response.status(),
            response.status_text()
        ));
    }
    let text = response
        .text()
        .map_err(|e| format!("the world {url} could not be read: {}", describe(&e)))?;
    JsFuture::from(text)
        .await
        .map_err(|e| format!("the world {url} could not be read: {}", describe(&e)))?
        .as_string()
        .ok_or_else(|| format!("the world {url} is not text"))
}

/// Fetches `url` as bytes: a step of the page's bar while it opens ([`files_bar`]).
async fn fetch_bytes(url: &str) -> Result<Vec<u8>, String> {
    let bytes = fetch(url).await;
    files_bar::came();
    bytes
}

/// Shows the bar of the files the page fetches before its window opens, in the page's card:
/// those `world` and the bundled game's marker name. Gives how many `world` names, for
/// [`expect_named`].
/// `name` is the game's, as its loading screen says it; the world's without one.
pub fn begin_files(world: &World, name: Option<&str>) -> usize {
    let named = named_by(world);
    let (hud, menus) = BUNDLE_INTERFACE.with_borrow(|(hud, menus)| {
        (
            hud.as_ref().map_or(0, |hud| hud.profiles.len()),
            menus.len(),
        )
    });
    let fonts = bundle_fonts().map_or(0, |(_, title)| 1 + usize::from(title.is_some()));
    let measured = usize::from(BUNDLE_MEASURED.with_borrow(Option::is_some));
    let catalogs = BUNDLE_CATALOGS.with_borrow(Vec::len);
    let languages = bundle_languages().len();
    let beside = hud + menus + fonts + measured + catalogs + languages;
    let words = files_bar::words(&player_languages());
    let name = name.unwrap_or(&world.name).to_owned();
    files_bar::begin(named + beside, move |bar| {
        let text = format!("{words} {} / {}", bar.done, bar.total);
        let fraction = bar.fraction * files_bar::SHARE;
        call("gcFiles", &[&name, &text, &fraction.to_string()]);
    });
    named
}

/// The languages of the player before there is a game to ask, the first one first: the
/// address's, the one the page kept, the browser's.
fn player_languages() -> Vec<String> {
    let kept = local_storage_get(SETTINGS_KEY)
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .and_then(|settings| settings.get("lang")?.as_str().map(str::to_owned));
    let tags = [query("lang"), kept, navigator_language()];
    tags.into_iter().flatten().collect()
}

/// The files `world` names beyond the `before` it named when the bar began
/// ([`begin_files`]): the catalogs it was given since name some (a round its case).
pub fn expect_named(world: &World, before: usize) {
    files_bar::expect(named_by(world).saturating_sub(before));
}

/// How many files of its assets `world` names; none are fetched for a page without assets.
fn named_by(world: &World) -> usize {
    if assets_base().is_none() {
        return 0;
    }
    let tracks = world.audio.iter().flat_map(|audio| &audio.music);
    let music: usize = tracks.map(|track| track.files.len()).sum();
    crate::late::Wanted::of_world(world).paths().len() + music
}

/// Fetches `url` as bytes, for [`fetch_bytes`].
async fn fetch(url: &str) -> Result<Vec<u8>, String> {
    let window = web_sys::window().ok_or("the page has no window")?;
    let response = JsFuture::from(answered(&window, url))
        .await
        .map_err(|e| format!("{url} could not be fetched: {}", describe(&e)))?;
    let response: web_sys::Response = response
        .dyn_into()
        .map_err(|_| format!("fetching {url} gave no response"))?;
    if !response.ok() {
        return Err(format!(
            "fetching {url} answered {} {}",
            response.status(),
            response.status_text()
        ));
    }
    let buffer = response
        .array_buffer()
        .map_err(|e| format!("{url} could not be read: {}", describe(&e)))?;
    let buffer = JsFuture::from(buffer)
        .await
        .map_err(|e| format!("{url} could not be read: {}", describe(&e)))?;
    Ok(js_sys::Uint8Array::new(&buffer).to_vec())
}

/// Where the assets of the page's world are: `?assets=<url>`, else the `assets/` folder beside
/// the file of `?world=<url>` (a world exported into its pack's folder), else none.
fn assets_base() -> Option<String> {
    if let Some(base) = query("assets") {
        return Some(if base.ends_with('/') {
            base
        } else {
            format!("{base}/")
        });
    }
    let world = world_url()?;
    let folder = world.rsplit_once('/').map_or("", |(folder, _)| folder);
    Some(if folder.is_empty() {
        "assets/".to_string()
    } else {
        format!("{folder}/assets/")
    })
}

/// Fetches the files `world` names ([`crate::late::Wanted::of_world`]: its models with
/// attachments, gear, weapon slots and the cases of its rounds, its images, and its prefabs',
/// placed or not) from [`assets_base`]: the models through [`crate::assets::load`], which also
/// fetches the files each refers to (a `.gltf`'s, and the textures of the pack's store by
/// `../textures/...`, each once), measures each model and gives `world` their bounding boxes,
/// collision parts and sockets, as a native host does from a project (so solid models collide
/// in the browser too). A file that cannot be fetched or read is told on the console and left
/// out: the renderer draws its stand-in. Gives the files, and what fetches those that `world`
/// comes to name while it plays ([`fetch_late`]): `None` for a page without assets.
pub async fn load_assets(
    world: &mut World,
) -> (Vec<(String, Vec<u8>)>, Option<crate::late::LateFiles>) {
    let Some(base) = assets_base() else {
        return (Vec::new(), None);
    };
    let base = base.as_str();
    let wanted = crate::late::Wanted::of_world(world);
    let late = crate::late::LateFiles::new(wanted.paths());
    let loaded = crate::assets::load(wanted.models, |path: String| async move {
        fetch_bytes(&format!("{base}{path}")).await
    })
    .await;
    for (asset, why) in &loaded.failed {
        console(&format!("The model {asset} is not loaded: {why}"));
    }
    // First what the export measured of the models that the game names only while it is
    // played: they come late, and must collide from the first tick as on a native host.
    let mut measured = load_measurements().await;
    measured.extend(loaded.measured);
    measured.give(world);
    let mut files = loaded.files;
    files.extend(load_images(wanted.images).await);
    (files, Some(late))
}

/// The measurements the bundled game's marker names ([`gamecraft_world::ModelMeasurements`]),
/// from beside the world file; none when it names none or they cannot be had, which is told on
/// the console.
async fn load_measurements() -> gamecraft_world::ModelMeasurements {
    let Some(path) = BUNDLE_MEASURED.with_borrow(Clone::clone) else {
        return Default::default();
    };
    let base = crate::heightmap::world_folder(&world_url().unwrap_or_default());
    let read = fetch_bytes(&format!("{base}{path}"))
        .await
        .and_then(|bytes| {
            gamecraft_world::ModelMeasurements::from_bytes(&bytes).map_err(|why| why.to_string())
        });
    read.unwrap_or_else(|why| {
        console(&format!(
            "The models that come while the game runs collide with nothing: {why}"
        ));
        Default::default()
    })
}

/// Fetches `images` (paths inside `assets/`) from [`assets_base`], for the view
/// ([`crate::Game::provide_assets`]): those of a bundled game's HUD and menus, and those a
/// world names. One that cannot be fetched is told on the console and left out.
pub async fn load_images(images: impl IntoIterator<Item = String>) -> Vec<(String, Vec<u8>)> {
    let mut files = Vec::new();
    let Some(base) = assets_base() else {
        return files;
    };
    for image in images {
        match fetch_bytes(&format!("{base}{image}")).await {
            Ok(bytes) => files.push((image, bytes)),
            Err(why) => console(&format!("The image {image} is not loaded: {why}")),
        }
    }
    files
}

/// Where the answers to the asks of a running page wait for its next frame, by ask.
pub type Arrived = std::rc::Rc<std::cell::RefCell<Vec<(u64, crate::late::Fetched)>>>;

/// Fetches what ask `number` of a running page wants, while its frames go on; what came is put
/// in `arrived`, each file counted in `came`.
pub fn fetch_late(
    number: u64,
    wanted: crate::late::Wanted,
    came: std::rc::Rc<std::cell::Cell<u64>>,
    arrived: Arrived,
) {
    wasm_bindgen_futures::spawn_local(async move {
        let base = assets_base().unwrap_or_default();
        let (base, came) = (base.as_str(), &came);
        let fetched = crate::late::fetch(wanted, |path: String| async move {
            let file = fetch(&format!("{base}{path}")).await;
            came.set(came.get().saturating_add(1));
            file
        })
        .await;
        arrived.borrow_mut().push((number, fetched));
    });
}

/// Fetches the fonts of the bundled game's interface ([`bundle_fonts`]) from beside the world
/// file, for the view ([`crate::Game::provide_assets`]). A file that cannot be fetched is
/// told on the console and left out: the engine's font is used for it.
pub async fn load_bundle_fonts() -> Vec<(String, Vec<u8>)> {
    let mut files = Vec::new();
    let (Some(base), Some((body, title))) = (assets_base(), bundle_fonts()) else {
        return files;
    };
    for path in std::iter::once(body).chain(title) {
        match fetch_bytes(&format!("{base}{path}")).await {
            Ok(bytes) => files.push((path.clone(), bytes)),
            Err(why) => console(&format!("The font {path} is not loaded: {why}")),
        }
    }
    files
}

/// The interface of the bundled game, as its marker names it: each `hud/<id>.json` and
/// `menus/<id>.json` fetched from beside the world file and read into the catalogs for the
/// session ([`crate::bundled::interface`]; `docs/design/hud.md`, *A bundle*). `None` when the
/// bundle names none, or when a file cannot be fetched or read: that is told on the console
/// and the page keeps the engine's own HUD and menus, whole, rather than half a game's.
pub async fn load_bundle_interface() -> Option<(
    gamecraft_project::hud::HudCatalog,
    gamecraft_project::menu::Catalog,
)> {
    let (hud, menus) = BUNDLE_INTERFACE.with_borrow(Clone::clone);
    if hud.is_none() && menus.is_empty() {
        return None;
    }
    let base = crate::heightmap::world_folder(&world_url().unwrap_or_default());
    let base = base.as_str();
    let read = async {
        let mut profiles = Vec::new();
        for path in hud.iter().flat_map(|spec| spec.profiles.iter()) {
            let bytes = fetch_bytes(&format!("{base}{path}")).await?;
            let text = String::from_utf8(bytes).map_err(|why| format!("{path}: {why}"))?;
            profiles.push((path.clone(), text));
        }
        let mut texts = Vec::new();
        for id in &menus {
            let path = gamecraft_project::menu::menu_path(id);
            let bytes = fetch_bytes(&format!("{base}{path}")).await?;
            let text = String::from_utf8(bytes).map_err(|why| format!("{path}: {why}"))?;
            texts.push((id.clone(), text));
        }
        let default = hud.as_ref().and_then(|spec| spec.default.as_deref());
        crate::bundled::interface(&profiles, default, &texts)
    };
    match read.await {
        Ok((hud, menus)) => {
            for problem in &menus.problems {
                console(problem);
            }
            Some((hud, menus))
        }
        Err(why) => {
            console(&format!(
                "The HUD and the menus of the bundled game are not loaded: {why}"
            ));
            None
        }
    }
}

/// The catalogs of the bundled game, as its marker names them, fetched from beside the world
/// file ([`crate::bundled::Catalogs`]). `None` when the bundle names none, or when one cannot
/// be fetched or read: that is told on the console, and the page has none of them.
pub async fn load_bundle_catalogs() -> Option<crate::bundled::Catalogs> {
    let paths = BUNDLE_CATALOGS.with_borrow(Clone::clone);
    if paths.is_empty() {
        return None;
    }
    let base = crate::heightmap::world_folder(&world_url().unwrap_or_default());
    let read = async {
        let mut files = Vec::with_capacity(paths.len());
        for path in paths {
            let bytes = fetch_bytes(&format!("{base}{path}")).await?;
            let text = String::from_utf8(bytes).map_err(|why| format!("{path}: {why}"))?;
            files.push((path, text));
        }
        crate::bundled::Catalogs::read(files)
    };
    match read.await {
        Ok(catalogs) => Some(catalogs),
        Err(why) => {
            console(&format!(
                "The catalogs of the bundled game are not loaded: {why}"
            ));
            None
        }
    }
}

/// The languages of the bundled game, as its marker names them ([`bundle_languages`]): each
/// `lang/<tag>.json` fetched from beside the world file and read into one layer for the
/// session ([`crate::bundled::language_tables`], over the engine's own, as the pack of a world
/// file gives them to a native host; `docs/design/locale.md`, *A bundle*). `None` when the
/// bundle names none. A file that cannot be fetched or read is told on the console and left
/// out: its keys show as themselves, the rest of the languages still speak.
pub async fn load_bundle_languages()
-> Option<std::collections::BTreeMap<String, gamecraft_project::locale::Table>> {
    let tags = bundle_languages();
    if tags.is_empty() {
        return None;
    }
    let base = crate::heightmap::world_folder(&world_url().unwrap_or_default());
    let base = base.as_str();
    let mut tables = std::collections::BTreeMap::new();
    for tag in &tags {
        let path = gamecraft_project::locale::language_file(tag);
        let url = format!("{base}{path}");
        let read = match fetch_bytes(&url).await {
            Ok(bytes) => String::from_utf8(bytes)
                .map_err(|why| why.to_string())
                .and_then(|text| crate::bundled::language_tables(&[(tag.clone(), text)])),
            Err(why) => Err(why),
        };
        match read {
            Ok(one) => tables.extend(one),
            Err(why) => console(&format!(
                "The language {path} of the bundled game is not loaded: {why}"
            )),
        }
    }
    Some(tables)
}

/// Fetches the tiles of the heightmap the terrain of `world` names, beside the world file
/// (under its `terrain/heightmap/`, where `project.export` with `with_assets` writes them;
/// [`crate::heightmap::load`], [`crate::heightmap::TILES_IN_FLIGHT`] requests in flight at a
/// time), and hands the samples to the world, so `sim.start` has ground: a world without a
/// heightmap fetches nothing. A tile that cannot be fetched or read is told on the console,
/// naming its file, in tile order whatever order the answers came in. Returns why the ground
/// is missing when it is (the page's status says it, [`ground_missing`]); `None` when the
/// world has its ground or needs none.
pub async fn load_heightmap(world: &mut World) -> Option<String> {
    // `None` without `?world=` and without a bundled game: the example world names no heightmap.
    let base = crate::heightmap::world_folder(&world_url()?);
    let base = base.as_str();
    let name = world.name.clone();
    let ground = crate::heightmap::load(world, |file: String| async move {
        fetch_bytes(&format!("{base}{file}")).await
    })
    .await;
    for (file, why) in &ground.failed {
        console(&format!(
            "The heightmap tile {base}{file} is not loaded: {why}"
        ));
    }
    // A tile that was fetched but is not one, or samples of another heightmap than the
    // document names: one sentence with what is wrong (it names the file).
    if ground.failed.is_empty()
        && let Some(problem) = &ground.problem
    {
        console(&format!("The world `{name}` has no ground: {problem}"));
    }
    ground.problem
}

/// The files of the world's music tracks (`audio.music`, under `assets/`), fetched from
/// beside the models ([`assets_base`]): what the window reads a track from. A file that
/// cannot be fetched is told on the console; the track is told again when it plays.
pub async fn load_music(world: &World) -> Vec<(String, Vec<u8>)> {
    let Some(base) = assets_base() else {
        return Vec::new();
    };
    let Some(audio) = world.audio.as_ref() else {
        return Vec::new();
    };
    let mut files = Vec::new();
    for path in audio.music.iter().flat_map(|t| t.files.iter()) {
        match fetch_bytes(&crate::assets::url(&base, path)).await {
            Ok(bytes) => files.push((path.clone(), bytes)),
            Err(why) => console(&format!("The music {path} is not loaded: {why}")),
        }
    }
    files
}

/// The samples of `?sounds=<url of a pack.json>`, else of the bundled game's manifest (the
/// `sounds` of its marker: the `sounds` of every pack of its project, layered, which the
/// export wrote beside the world file): the manifest's `sounds` and every file it names,
/// fetched from beside that manifest (a pack's `assets/`, or the export's). A file that cannot
/// be fetched is told on the console and left out: the window's own sample sounds in its
/// place. `None` when nothing names a manifest or when it cannot be read (told on the
/// console).
pub async fn load_sounds() -> Option<(gamecraft_project::Sounds, Vec<(String, Vec<u8>)>)> {
    let url = query("sounds").or_else(|| BUNDLE_SOUNDS.with_borrow(Clone::clone))?;
    let text = match fetch_text(&url).await {
        Ok(text) => text,
        Err(why) => {
            console(&why);
            return None;
        }
    };
    let manifest = match gamecraft_project::Manifest::parse(&text, &url) {
        Ok(manifest) => manifest,
        Err(why) => {
            console(&format!("{why}"));
            return None;
        }
    };
    let folder = url.rsplit_once('/').map_or("", |(folder, _)| folder);
    let mut files = Vec::new();
    files_bar::expect(manifest.sounds.paths().len());
    for path in manifest.sounds.paths() {
        let file_url = if folder.is_empty() {
            path.to_owned()
        } else {
            format!("{folder}/{path}")
        };
        match fetch_bytes(&file_url).await {
            Ok(bytes) => files.push((path.to_owned(), bytes)),
            Err(why) => console(&why),
        }
    }
    Some((manifest.sounds, files))
}

/// The world of `?world=<url>`, else the world file of the game bundled in the page's folder
/// (the marker the page's head names, `bundled::page_marker`, as `cargo xtask export --target
/// web` writes it: a world file with its `assets/`, which is what the page opens), else the
/// example world. Also gives the bundled game's name, for the page's title. A bundled file
/// becomes the page's world URL (`world_url`), so its assets and its ground are looked for
/// beside it.
pub async fn load_world() -> Result<(World, Option<String>), String> {
    let Some(url) = query("world") else {
        return match bundled_world().await? {
            Some(bundled) => {
                WORLD_URL.with_borrow_mut(|kept| *kept = Some(bundled.file.clone()));
                BUNDLE_FONTS.with_borrow_mut(|kept| *kept = bundled.game.fonts());
                BUNDLE_SOUNDS
                    .with_borrow_mut(|kept| *kept = bundled.game.sounds().map(str::to_owned));
                BUNDLE_LANGS.with_borrow_mut(|kept| *kept = bundled.game.languages.clone());
                BUNDLE_CATALOGS.with_borrow_mut(|kept| *kept = bundled.game.catalogs.clone());
                BUNDLE_MEASURED.with_borrow_mut(|kept| *kept = bundled.game.measured.clone());
                BUNDLE_INTERFACE.with_borrow_mut(|kept| {
                    *kept = (bundled.game.hud.clone(), bundled.game.menus.clone());
                });
                let text = fetch_text(&bundled.file).await?;
                let world = World::from_json(&text)
                    .map_err(|e| format!("the world {} is not a valid world: {e}", bundled.file))?;
                Ok((world, Some(bundled.game.name)))
            }
            None => Ok((example_world(), None)),
        };
    };
    let text = fetch_text(&url).await?;
    let world = World::from_json(&text)
        .map_err(|e| format!("the world {url} is not a valid world: {e}"))?;
    Ok((world, None))
}

/// A game bundled in the page's folder and the URL of the world file it names.
struct Bundled {
    game: crate::bundled::Game,
    file: String,
}

/// The game bundled in the page's folder: the marker its head names
/// (`crate::bundled::page_marker`), beside the page. `Ok(None)` when the page names none: the
/// window's own page bundles no game, and it asks for nothing, since a request for a marker
/// that is not there would be a 404 in the browser's console. A marker that is named and cannot
/// be fetched, read or parsed is an error naming it: the bundle is broken, and it is told,
/// never skipped as if it were not a bundle.
async fn bundled_world() -> Result<Option<Bundled>, String> {
    let Some(marker) = crate::bundled::page_marker() else {
        return Ok(None);
    };
    let base = crate::bundled::page_folder();
    let url = format!("{base}{marker}");
    let window = web_sys::window().ok_or("the page has no window")?;
    let response = JsFuture::from(answered(&window, &url)).await.map_err(|e| {
        format!(
            "the game bundle {url} could not be fetched: {}",
            describe(&e)
        )
    })?;
    let response: web_sys::Response = response
        .dyn_into()
        .map_err(|_| format!("fetching {url} gave no response"))?;
    if !response.ok() {
        return Err(format!(
            "the page starts the game of the bundle {url}, which the server answered with {} \
             {}: the bundle is incomplete; export the game again",
            response.status(),
            response.status_text()
        ));
    }
    let text = response
        .text()
        .map_err(|e| format!("the game bundle {url} could not be read: {}", describe(&e)))?;
    let text = JsFuture::from(text)
        .await
        .map_err(|e| format!("the game bundle {url} could not be read: {}", describe(&e)))?
        .as_string()
        .ok_or_else(|| format!("the game bundle {url} is not text"))?;
    let game = crate::bundled::Game::parse(&text, &url)?;
    let file = game.file.clone().ok_or_else(|| {
        format!("{url}: the bundle names no world file; a web export is made with a `file`")
    })?;
    Ok(Some(Bundled {
        game,
        file: format!("{base}{file}"),
    }))
}
