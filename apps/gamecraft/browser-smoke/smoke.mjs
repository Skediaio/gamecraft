#!/usr/bin/env node
// Browser smoke check of the GameCraft window: serves a Trunk build, opens it in headless
// Chromium on WebGPU, waits for the world, holds W, and fails on console errors, WebGPU validation
// messages, panics, the page's error card, a world that is never drawn, a canvas that is not the window's size (a uniform
// picture), a walk that changes nothing. Node 22 or later (built-in WebSocket and fetch), no
// packages. Adapted from VisionCraft's apps/visioncraft/browser-smoke/smoke.mjs (MIT).
//
//   node apps/gamecraft/browser-smoke/smoke.mjs --dist apps/gamecraft/dist \
//     [--chrome /usr/bin/chromium-browser] [--out out] [--size 1280x720] [--query "quality=low"] \
//     [--software-gpu] [--frames 60] [--walk 2000] [--timeout 240] [--title "GameCraft: "]
//
// A bundled game that opens with a start menu of its own is started first as a player starts it,
// with the keys (Tab to the menu's first entry, Enter), and then checked like any other. What is
// waited for is what the page says (page-wait.mjs, beside this script): the line it writes when it
// first drew the world, and after Play its line of keys, shown once the game plays.
//
// With `--query "memory=<MiB>"` the page streams its cells within that memory budget
// (`window.__gcStream`); `memory=0` streams none.
//
// Writes <out>/window-browser.png (after the first frames), <out>/window-browser-walked.png
// (after the walk) and <out>/window-browser-loaded.png (after loading a quick save).
// Exits 1 when a check failed. --software-gpu is for a machine without a GPU
// (CI): Chromium then draws everything with SwiftShader, a frame every second or two.
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { sleep, waitFor, waitForFrames, waitForKeys, waitForWorld } from './page-wait.mjs';

const args = process.argv.slice(2);
const opt = (name, dflt) => {
  const i = args.indexOf(`--${name}`);
  return i < 0 ? dflt : args[i + 1];
};
const DIST = path.resolve(opt('dist', 'apps/gamecraft/dist'));
const CHROME = opt('chrome', '/usr/bin/chromium-browser');
const OUT = path.resolve(opt('out', 'out'));
const QUERY = opt('query', '');
// `?memory=<MiB>` of the query, if any: the page's memory budget, 0 for none.
const MEMORY = (QUERY.match(/(?:^|&)memory=([^&]*)/) || [])[1];
const [W, H] = opt('size', '1280x720').split('x').map(Number);
const LOAD_TIMEOUT_S = Number(opt('timeout', '240'));
// What the title starts with once the window runs: `GameCraft: <world>`; a bundled game (an
// export made with `cargo xtask export --target web`) is titled with its name, so its check
// passes `--title "<name>"`.
const TITLE = opt('title', 'GameCraft: ');
const FRAMES = Number(opt('frames', '60'));
// With --software-gpu Chromium draws with SwiftShader on every path (a machine without a GPU).
const SOFTWARE_GPU = args.includes('--software-gpu');
// How long W is held, milliseconds; the walk must still present more than ten frames.
const WALK_MS = Number(opt('walk', '2000'));
fs.mkdirSync(OUT, { recursive: true });
// What the page asked for and the build has not: each is a 404 in the console too, and the
// check names the file, which the console's line does not.
const missing = [];

const t0 = Date.now();
const log = (...m) => console.log(`[${((Date.now() - t0) / 1000).toFixed(1)}s]`, ...m);

// --- static server: the build at / ---
const TYPES = { '.html': 'text/html', '.js': 'text/javascript', '.wasm': 'application/wasm', '.json': 'application/json',
  '.gamecraft': 'application/json' };
const server = http.createServer((req, res) => {
  const url = decodeURIComponent(new URL(req.url, 'http://x').pathname);
  const file = path.join(DIST, url === '/' ? 'index.html' : url);
  if (!file.startsWith(DIST)) { res.writeHead(403).end(); return; }
  fs.stat(file, (err, st) => {
    if (err || !st.isFile()) { missing.push(`${req.method} ${url}`); res.writeHead(404).end(); return; }
    res.writeHead(200, { 'content-type': TYPES[path.extname(file)] ?? 'application/octet-stream', 'content-length': st.size });
    fs.createReadStream(file).pipe(res);
  });
});
await new Promise(r => server.listen(0, '127.0.0.1', r));
const PAGE = `http://127.0.0.1:${server.address().port}/${QUERY ? `?${QUERY}` : ''}`;

// --- Chromium over the DevTools protocol ---
const profile = fs.mkdtempSync(path.join(os.tmpdir(), 'gamecraft-smoke-'));
const PORT = 9300 + Math.floor(Math.random() * 600);
const chrome = spawn(CHROME, ['--headless=new', '--no-sandbox', `--user-data-dir=${profile}`, `--remote-debugging-port=${PORT}`,
  '--enable-unsafe-webgpu', '--enable-features=Vulkan', `--use-angle=${SOFTWARE_GPU ? 'swiftshader' : 'vulkan'}`,
  '--ignore-gpu-blocklist',
  // --software-gpu: the GPU process composites on SwiftShader too. Without a GPU, Chrome offers
  // WebGPU on SwiftShader only (never on lavapipe), and it shows a WebGPU canvas only when GL
  // and compositing run on SwiftShader as well; on lavapipe the canvas stays blank.
  ...(SOFTWARE_GPU ? ['--use-vulkan=swiftshader'] : []),
  // A headless page is never in front: keep its animation frames and timers running.
  '--disable-renderer-backgrounding', '--disable-background-timer-throttling', '--disable-backgrounding-occluded-windows',
  `--window-size=${W},${H}`, '--no-first-run', 'about:blank'], { stdio: 'ignore' });
let exited = false;
chrome.on('exit', () => { exited = true; });
const finish = async code => {
  chrome.kill();
  // Chromium writes into its profile until it is gone: removing it earlier fails (ENOTEMPTY),
  // and a run that passed every check would still end on that error.
  for (let i = 0; i < 40 && !exited; i++) await sleep(250);
  if (!exited) chrome.kill('SIGKILL');
  server.close();
  fs.rmSync(profile, { recursive: true, force: true, maxRetries: 20, retryDelay: 100 });
  process.exit(code);
};
// Stopped from outside (a time limit): the browser goes too.
for (const signal of ['SIGTERM', 'SIGINT', 'SIGHUP']) process.on(signal, () => { log(`stopped (${signal})`); finish(1); });
// A check that throws ends the run as a failed one: the browser goes too.
process.on('uncaughtException', e => { log('FAIL', e?.stack ?? e); finish(1); });
let tabs;
for (let i = 0; i < 80 && !tabs; i++) {
  try { tabs = await (await fetch(`http://127.0.0.1:${PORT}/json`)).json(); } catch { await sleep(250); }
}
if (!tabs) { log('FAIL Chromium did not start:', CHROME); await finish(1); }
const ws = new WebSocket(tabs.find(t => t.type === 'page').webSocketDebuggerUrl);
await new Promise(r => { ws.onopen = r; });
let nextId = 0;
const pending = new Map();
const listeners = [];
ws.onmessage = e => {
  const m = JSON.parse(e.data);
  if (m.id && pending.has(m.id)) { pending.get(m.id)(m); pending.delete(m.id); } else if (m.method) listeners.forEach(l => l(m));
};
const cdp = (method, params = {}) => new Promise((resolve, reject) => {
  pending.set(++nextId, m => (m.error ? reject(new Error(`${method}: ${m.error.message}`)) : resolve(m.result)));
  ws.send(JSON.stringify({ id: nextId, method, params }));
});
const evaluate = async expression => {
  const r = await cdp('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true });
  if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description ?? r.exceptionDetails.text);
  return r.result.value;
};

// --- what the page says ---
const consoleLines = [];
listeners.push(m => {
  if (m.method === 'Runtime.consoleAPICalled') {
    const text = m.params.args.map(a => a.value ?? a.description ?? '').join(' ');
    consoleLines.push({ level: m.params.type, text });
  } else if (m.method === 'Runtime.exceptionThrown') {
    consoleLines.push({ level: 'exception', text: m.params.exceptionDetails.exception?.description ?? m.params.exceptionDetails.text });
  } else if (m.method === 'Log.entryAdded') {
    consoleLines.push({ level: m.params.entry.level, text: `[${m.params.entry.source}] ${m.params.entry.text}` });
  }
});
// Errors: anything the page logs as an error, a panic, or WebGPU complaining.
const BAD = /panicked|RuntimeError|unreachable|Validation Error|GPUValidationError|GPU error|device was lost|out of memory|OperationError/i;
const isBad = l => l.level === 'error' || l.level === 'exception' || BAD.test(l.text);

await cdp('Runtime.enable');
await cdp('Log.enable');
await cdp('Page.enable');
await cdp('Emulation.setDeviceMetricsOverride', { width: W, height: H, deviceScaleFactor: 1, mobile: false });
await cdp('Emulation.setFocusEmulationEnabled', { enabled: true });
// Frames: each presented frame takes one canvas texture.
await cdp('Page.addScriptToEvaluateOnNewDocument', { source: `
  window.__gcFrames = 0;
  if (window.GPUCanvasContext) {
    const get = GPUCanvasContext.prototype.getCurrentTexture;
    GPUCanvasContext.prototype.getCurrentTexture = function () { window.__gcFrames++; return get.call(this); };
  }` });

const checks = [];
const check = (name, ok, detail = '') => { checks.push({ name, ok, detail }); log(ok ? 'ok  ' : 'FAIL', name, detail); };
const screenshot = async name => {
  const { data } = await cdp('Page.captureScreenshot', { format: 'png' });
  const file = path.join(OUT, name);
  fs.writeFileSync(file, Buffer.from(data, 'base64'));
  log('wrote', file);
  return data;
};
const frames = () => evaluate('window.__gcFrames');

log('opening', PAGE);
await cdp('Page.navigate', { url: PAGE });
// What the page says is waited for (page-wait.mjs): the loading screen presents frames too,
// minutes of them where a software adapter compiles the pipelines, and the page streams its
// cells before that. The frames presented when the world was first seen drawn are the loading
// screen's: the world's are counted from there. Each answer from the page waits for a frame,
// 20 s on a software adapter: the limit is by the clock.
const world = await waitForWorld({ evaluate, consoleLines, seconds: LOAD_TIMEOUT_S });
check('the page shows no error card', !world.failed,
  world.failed ? await evaluate("document.getElementById('gc-card').innerText") : '');
check('the world was drawn', world.drawn, world.drawn
  ? `${world.at} frames until then, ${Math.round(world.ms / 1000)} s`
  : `not in ${LOAD_TIMEOUT_S} s: ${world.stage}`);
const more = world.drawn
  ? await waitForFrames({ evaluate, consoleLines, from: world.at, count: FRAMES, seconds: Math.max(1, LOAD_TIMEOUT_S - world.ms / 1000) })
  : { ok: false, frames: world.at ?? 0, stage: 'the world was not drawn' };
const worldFrames = world.drawn ? more.frames - world.at : 0;
check(`at least ${FRAMES} frames of the world were presented`, more.ok,
  more.ok ? `${worldFrames} frames` : `${worldFrames} frames in the time: ${more.stage}`);
const title = await evaluate('document.title');
check('the title names the game', title.startsWith(TITLE), JSON.stringify(title));
// The page streams its cells within a memory budget (docs/design/streaming.md, The browser):
// `window.__gcStream` is what view.streaming answers, as JSON text. What the resident cells
// hold on the GPU is counted, never timed, and stays within the budget and the largest a cell
// was told to hold (the view's own cell comes in whatever it holds).
const streamText = await evaluate("window.__gcStream ?? ''");
let stream = null;
try { stream = JSON.parse(streamText); } catch { /* no report: told below */ }
if (MEMORY === '0') {
  check('the page streams no cells with ?memory=0', stream === null, streamText.slice(0, 600));
} else {
  const askedOk = !MEMORY || Number(MEMORY) * 1048576 === stream?.memory?.bytes;
  check('the page streams within a memory budget',
    !!stream && stream.on === true && stream.memory?.bytes >= 1 && askedOk
      && stream.radius_in_force_m <= stream.radius_m
      && stream.resident_bytes <= stream.memory.bytes + stream.memory.largest_cell_bytes
      && stream.memory.known_cells >= 1,
    streamText.slice(0, 600));
}
// Which adapter drew: a fallback adapter (SwiftShader) where there is no GPU.
const adapter = await evaluate("(async () => { const a = await navigator.gpu.requestAdapter(); " +
  "return a ? `${a.info.vendor} / ${a.info.architecture}${a.info.isFallbackAdapter ? ' (fallback)' : ''}` : 'none'; })()").catch(() => 'none');
log('adapter:', adapter);
// A canvas of the window's size: in the browser a window can keep the 1x1 it configured before
// its first resize event arrived, and then shows one stretched pixel.
const [canvasW, canvasH] = await evaluate("(() => { const c = document.getElementById('gamecraft_canvas'); return c ? [c.width, c.height] : [0, 0]; })()");
const canvasOk = canvasW >= W && canvasH >= H;
check('the canvas has the window\'s size', canvasOk, canvasOk ? `${canvasW}x${canvasH}`
  : `${canvasW}x${canvasH} for a ${W}x${H} window: the window missed a resize (apps/gamecraft/src/app.rs, Gpu::new and Screen)`);
let first = await screenshot('window-browser.png');

// Walk: hold W for WALK_MS. No click: the keys work without the pointer lock (the page
// focuses the canvas), and the walk is what is checked here, not the mouse look.
const key = (type, key, code, virtualKeyCode) => cdp('Input.dispatchKeyEvent', {
  type, key, code, windowsVirtualKeyCode: virtualKeyCode, nativeVirtualKeyCode: virtualKeyCode,
});
const pressKey = async (name, virtualKeyCode) => {
  await key('rawKeyDown', name, name, virtualKeyCode);
  await key('keyUp', name, name, virtualKeyCode);
};
// A game's own start menu: `?play=1` skips the engine's, but a menu of the bundle that `opens`
// by a rule of the game holds it paused at its first tick until its start entry is pressed. The
// keys start on the first row that can be pressed, which is that entry in every game with one.
// Pressing it must do something: the paused picture under the ring changes. What is waited for
// is what the page says: after Tab the menu's frames (five more of the page's), and after Enter
// its line of keys at the foot, shown once no menu is open and nothing loads
// (`Game::keys_line_shows`): Play may begin a loading screen of its own (docs/design/hud.md,
// Start), whose frames are nobody's, so the game's frames are counted from where the page
// says it plays.
const ownStartMenu = () => {
  const read = file => JSON.parse(fs.readFileSync(path.join(DIST, file), 'utf8'));
  if (!fs.existsSync(path.join(DIST, 'game.gamecraft.json'))) return false;
  const { menus = [] } = read('game.gamecraft.json');
  return menus.includes('start') && 'opens' in read('menus/start.json');
};
if (ownStartMenu()) {
  await pressKey('Tab', 9);
  const menuFrames = await waitForFrames({ evaluate, consoleLines, from: await frames(), count: 5, seconds: LOAD_TIMEOUT_S });
  if (!menuFrames.ok) log('the menu did not answer Tab in time:', menuFrames.stage);
  const menuShot = await screenshot('window-browser-menu.png');
  await pressKey('Enter', 13);
  const playing = await waitForKeys({ evaluate, consoleLines, seconds: LOAD_TIMEOUT_S });
  check('the game plays after its start entry (the page shows its line of keys)', playing.shown, playing.shown
    ? `${Math.round(playing.ms / 1000)} s after Enter, the page at ${playing.frames} frames`
    : `not in ${LOAD_TIMEOUT_S} s after Enter: ${playing.stage}`);
  const started = playing.shown
    ? await waitForFrames({ evaluate, consoleLines, from: playing.frames, count: 20, seconds: LOAD_TIMEOUT_S })
    : { ok: false, frames: playing.frames, stage: playing.stage };
  if (!started.ok) log('the game did not present its frames after Play in time:', started.stage);
  first = await screenshot('window-browser-started.png');
  check('the start menu starts the game', first !== menuShot);
}

const before = await frames();
await key('keyDown', 'w', 'KeyW', 87);
await sleep(WALK_MS);
await key('keyUp', 'w', 'KeyW', 87);
await sleep(500);
const walkedFrames = (await frames()) - before;
check('frames kept coming during the walk', walkedFrames > 10, `${walkedFrames} frames in ${(WALK_MS + 500) / 1000} s`);
const second = await screenshot('window-browser-walked.png');
check('the walk changed the picture', first !== second);

// Save after the walk so the HUD does not affect the walk's screenshot comparison. Chromium
// starts with a fresh profile: the first F5 must create exactly one world-scoped slot. The
// world's index of its slots (`gamecraft.saves.<world>.slots`) is kept beside them and is not one;
// F5 writes the slot `quick`.
const saveSlot = () => evaluate(`(() => {
  const keys = Object.keys(localStorage)
    .filter(key => key.startsWith('gamecraft.saves.') && !key.endsWith('.slots'));
  if (keys.length !== 1) return null;
  const [key] = keys;
  const {gamecraft_save: version, tick, hash} = JSON.parse(localStorage.getItem(key));
  return {key, version, tick, hash};
})()`);
await pressKey('F5', 116);
const slot = await waitFor(saveSlot, 30);
const saved = !!slot && /^gamecraft\.saves\.[0-9a-f]{16}\.quick$/.test(slot.key)
  && slot.version === 1 && Number.isSafeInteger(slot.tick) && slot.tick > 0
  && /^[0-9a-f]{16}$/.test(slot.hash);
check('F5 creates a world-scoped checkpoint in local storage', saved, JSON.stringify(slot));
if (saved) {
  // Put more frames between the checkpoint and F9, so loading actually rewinds play.
  const atSave = await frames();
  const advanced = await waitFor(async () => (await frames()) >= atSave + 3, 30);
  check('the game keeps stepping after saving', !!advanced);
  const from = consoleLines.length;
  await pressKey('F9', 120);
  const loaded = await waitFor(() => consoleLines.slice(from)
    .some(line => line.text === `Loaded at tick ${slot.tick}`), 30);
  check('F9 loads the saved tick', !!loaded, `tick ${slot.tick}`);
  if (loaded) await screenshot('window-browser-loaded.png');
}

const bad = consoleLines.filter(isBad);
check('no errors in the console', bad.length === 0,
  [...bad.map(l => `${l.level}: ${l.text}`), ...missing.map(m => `the page asked for a file the build has not: ${m}`)]
    .join(' | ').slice(0, 2000));
log('console:', consoleLines.map(l => `${l.level}: ${l.text}`).join('\n  '));
const failed = checks.filter(c => !c.ok);
log(failed.length ? `${failed.length} checks failed` : 'all checks passed');
await finish(failed.length ? 1 : 0);
