#!/usr/bin/env node
// Browser oracle of a page as a rollback peer at a relay (`?relay=`, docs/design/rollback.md,
// *As built: the page as a peer*): serves a Trunk build and the scene files `tests/relay_page.rs`
// keeps in `out/relay-page/`, opens the page in headless Chromium on WebGPU, and plays the two
// scenes of that test with the page itself as a peer and a native peer of the command line
// (`gamecraft-cli join`) over a real relay (`gamecraft-cli serve --relay`) with delay, jitter,
// loss and duplicates:
//
//   1. the seesaw: the page (seat 1) follows the scene's script (`?script=`) and holds at tick
//      180 (`?ticks=180`), the native peer (seat 0) follows the other's; both must end on the
//      hash of a session alone that steps the records they really gave (`join --log`), each
//      confirmed through 180 by the other. A peer the machine holds up gives the empty record
//      for the ticks it missed, and its round is another than its script's: only when neither
//      missed a tick is that also the scene's pinned hash `138825fe3854d3c8`;
//   2. the late join: the native peer starts the session alone, and the page, opened once the
//      relay seated it, joins at its fifteenth frame (`?join-at=15`), replays the confirmed
//      ticks, catches up and ends on the native peer's hash at tick 60, confirmed through 60.
//
// Fails on console errors, WebGPU validation messages, panics, the page's error card, a peer
// that ends elsewhere, a hash that differs, a page that was never confirmed. The scaffolding is
// that of net-smoke.mjs. Node 22 or later, no packages. Before each picture is waited for what
// the page says (page-wait.mjs): the line it writes when it first drew the world. No scene
// counts the page's frames to time anything by: `?join-at=` counts them from the page's first
// frame, its loading screen's as a rule (the engine's parameter), so the late join orders the
// two hellos by what the relay says instead.
//
//   node apps/gamecraft/browser-smoke/relay-smoke.mjs --dist apps/gamecraft/dist \
//     --cli target/debug/gamecraft-cli --dir out/relay-page \
//     [--chrome /usr/bin/chromium-browser] [--out out] [--size 960x540] [--software-gpu] \
//     [--timeout 900]
//
// Writes <out>/window-browser-relay-seesaw.png and <out>/window-browser-relay-late.png.
// Exits 1 when a check failed. --software-gpu is for a machine without a GPU (CI): Chromium
// then draws everything with SwiftShader, a frame every second or two, so the page plays its
// ticks a few per frame.
import { spawn, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { pageStage, sleep, waitFor, waitForWorld } from './page-wait.mjs';

const args = process.argv.slice(2);
const opt = (name, dflt) => {
  const i = args.indexOf(`--${name}`);
  return i < 0 ? dflt : args[i + 1];
};
const DIST = path.resolve(opt('dist', 'apps/gamecraft/dist'));
const CLI = path.resolve(opt('cli', 'target/debug/gamecraft-cli'));
const DIR = path.resolve(opt('dir', 'out/relay-page'));
const CHROME = opt('chrome', '/usr/bin/chromium-browser');
const OUT = path.resolve(opt('out', 'out'));
const [W, H] = opt('size', '960x540').split('x').map(Number);
const TIMEOUT_S = Number(opt('timeout', 900));
const SOFTWARE_GPU = args.includes('--software-gpu');
fs.mkdirSync(OUT, { recursive: true });
// The scene files the page and the native peer play (`tests/relay_page.rs` keeps them).
const SCENES = ['seesaw.gamecraft', 'a.json', 'b.json', 'walkers.gamecraft'];
for (const name of SCENES) {
  if (!fs.existsSync(path.join(DIR, name))) {
    console.error(`relay-smoke: ${path.join(DIR, name)} is not there: it is kept by \`cargo test -p gamecraft --test relay_page\` (run it first)`);
    process.exit(2);
  }
}

const t0 = Date.now();
const log = (...m) => console.log(`[${((Date.now() - t0) / 1000).toFixed(1)}s]`, ...m);
const children = new Set();
// A process whose lines are kept, and ended when the smoke ends.
const run = (name, command, argv) => {
  const child = spawn(command, argv, { stdio: ['ignore', 'pipe', 'pipe'] });
  const state = { name, child, out: '', err: '', exit: null };
  child.stdout.on('data', chunk => { state.out += chunk.toString(); });
  child.stderr.on('data', chunk => { state.err += chunk.toString(); });
  child.on('exit', code => { state.exit = code; children.delete(child); });
  children.add(child);
  return state;
};
const end = async () => {
  for (const child of children) child.kill();
  for (let i = 0; i < 40 && children.size; i++) {
    await sleep(250);
    for (const child of [...children]) if (child.exitCode !== null) children.delete(child);
  }
  for (const child of children) child.kill('SIGKILL');
};

// A relay (`serve --relay`): its address is the first word of its standard error.
const relay = (file, argv) => {
  const state = run('relay', CLI, ['serve', '--relay', '--world', path.join(DIR, file), '--net', '127.0.0.1:0', ...argv]);
  state.url = new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(`the relay said no address in 30 s:\n${state.err}`)), 30_000);
    const look = () => {
      const found = state.err.split(/\s+/).find(word => word.startsWith('ws://'));
      if (found) { clearTimeout(timer); resolve(found); }
    };
    state.child.stderr.on('data', look);
    state.child.on('exit', code => { clearTimeout(timer); reject(new Error(`the relay exited (${code}):\n${state.err}`)); });
  });
  return state;
};
// A native peer (`join`): one JSON object on its standard output when it ends.
const native = (url, file, argv) => run('peer', CLI, [
  'join', url, '--file', path.join(DIR, file), '--peers', '2', '--seat', '0', '--name', 'peer0', '--wait', '36000', ...argv,
]);
const report = state => JSON.parse(state.out);

// --- static server: the build at /, the scene files at /<name> ---
const TYPES = { '.html': 'text/html', '.js': 'text/javascript', '.wasm': 'application/wasm', '.json': 'application/json', '.gamecraft': 'application/json' };
const missing = [];
const statics = http.createServer((req, res) => {
  const pathname = decodeURIComponent(new URL(req.url, 'http://x').pathname);
  const scene = path.join(DIR, pathname.slice(1));
  if (SCENES.includes(pathname.slice(1))) {
    const body = fs.readFileSync(scene);
    res.writeHead(200, { 'content-type': TYPES[path.extname(scene)], 'content-length': body.length });
    res.end(body);
    return;
  }
  const file = path.join(DIST, pathname === '/' ? 'index.html' : pathname);
  if (!file.startsWith(DIST)) { res.writeHead(403).end(); return; }
  fs.stat(file, (err, st) => {
    if (err || !st.isFile()) { missing.push(`${req.method} ${pathname}`); res.writeHead(404).end(); return; }
    res.writeHead(200, { 'content-type': TYPES[path.extname(file)] ?? 'application/octet-stream', 'content-length': st.size });
    fs.createReadStream(file).pipe(res);
  });
});
await new Promise(r => statics.listen(0, '127.0.0.1', r));
const origin = `http://127.0.0.1:${statics.address().port}`;

// --- Chromium over the DevTools protocol (smoke.mjs's flags) ---
const profile = fs.mkdtempSync(path.join(os.tmpdir(), 'gamecraft-relay-smoke-'));
const PORT = 9300 + Math.floor(Math.random() * 600);
const chrome = spawn(CHROME, ['--headless=new', '--no-sandbox', `--user-data-dir=${profile}`, `--remote-debugging-port=${PORT}`,
  '--enable-unsafe-webgpu', '--enable-features=Vulkan', `--use-angle=${SOFTWARE_GPU ? 'swiftshader' : 'vulkan'}`,
  '--ignore-gpu-blocklist',
  ...(SOFTWARE_GPU ? ['--use-vulkan=swiftshader'] : []),
  '--disable-renderer-backgrounding', '--disable-background-timer-throttling', '--disable-backgrounding-occluded-windows',
  `--window-size=${W},${H}`, '--no-first-run', 'about:blank'], { stdio: 'ignore' });
let exited = false;
chrome.on('exit', () => { exited = true; });
const finish = async code => {
  await end();
  chrome.kill();
  for (let i = 0; i < 40 && !exited; i++) await sleep(250);
  if (!exited) chrome.kill('SIGKILL');
  statics.close();
  fs.rmSync(profile, { recursive: true, force: true, maxRetries: 20, retryDelay: 100 });
  process.exit(code);
};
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
let sceneConsole = 0;
listeners.push(m => {
  if (m.method === 'Runtime.consoleAPICalled') {
    const text = m.params.args.map(a => a.value ?? a.description ?? '').join(' ');
    consoleLines.push({ level: m.params.type, text });
  } else if (m.method === 'Runtime.exceptionThrown') {
    consoleLines.push({ level: 'exception', text: m.params.exceptionDetails.exception?.description ?? m.params.exceptionDetails.text });
  } else if (m.method === 'Log.entryAdded') {
    const { source, text, url } = m.params.entry;
    consoleLines.push({ level: m.params.entry.level, text: `[${source}] ${text}${url ? ` (${url})` : ''}` });
  } else if (m.method === 'Network.responseReceived' && m.params.response.status >= 400) {
    consoleLines.push({ level: 'error', text: `[network] HTTP ${m.params.response.status} ${m.params.response.url}` });
  } else if (m.method === 'Network.loadingFailed' && !m.params.canceled) {
    consoleLines.push({ level: 'error', text: `[network] ${m.params.errorText} (${m.params.type})` });
  }
});
const BAD = /panicked|RuntimeError|unreachable|Validation Error|GPUValidationError|GPU error|device was lost|out of memory|OperationError/i;
const isBad = l => l.level === 'error' || l.level === 'exception' || BAD.test(l.text);

await cdp('Runtime.enable');
await cdp('Log.enable');
await cdp('Network.enable');
await cdp('Page.enable');
await cdp('Emulation.setDeviceMetricsOverride', { width: W, height: H, deviceScaleFactor: 1, mobile: false });
await cdp('Emulation.setFocusEmulationEnabled', { enabled: true });
// The page's frames, counted as the canvas gets its textures (net-smoke.mjs), from zero at
// every navigation.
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
};
const frames = () => evaluate('window.__gcFrames').catch(() => 0);
// What the page says of its session (`window.__gcNet`, src/web.rs `net_state`): `peer` is the
// session of peers (`holding` and `hash` once the window holds at its tick).
// `null` while the page has no context yet (a navigation under way).
const net = () => evaluate("(() => { try { return JSON.parse(window.__gcNet); } catch { return null; } })()").catch(() => null);
// Opens the page with a query, and waits for its first frames.
const open = async query => {
  sceneConsole = consoleLines.length;
  const url = `${origin}/?quality=low&${query}`;
  log('opening', url);
  await cdp('Page.navigate', { url });
  // The new document first (its frame count starts at zero), then its first frame: the page's
  // own count, which `?join-at=` counts with, from its start (its loading screen's, as a rule).
  // The world's first frame is waited for before each picture, below.
  await waitFor(() => evaluate(`location.href === ${JSON.stringify(url)} && document.readyState !== 'loading'`).catch(() => false), 60);
  const state = await waitFor(async () => {
    const s = await evaluate('({ frames: window.__gcFrames, failed: !!window.__gcFailed })').catch(() => null);
    return s && (s.failed || s.frames >= 1) ? s : null;
  }, TIMEOUT_S, { say: async () => {
    const s = await evaluate("({ frames: window.__gcFrames ?? null, failed: window.__gcFailed ?? false, card: document.getElementById('gc-card')?.innerText ?? null })").catch(e => ({ error: String(e) }));
    log('the page so far:', JSON.stringify(s).slice(0, 400));
  } });
  check('the page shows no error card', !!state && !state.failed,
    !state ? `no frame in ${TIMEOUT_S} s: ${await pageStage(evaluate, consoleLines)}`
      : state.failed ? await evaluate("document.getElementById('gc-card').innerText").catch(() => '') : '');
  if (state) log('the page presented its first frame', state.failed ? 'and failed' : "(its loading screen's, as a rule: the world's first frame is waited for before each picture)");
  return state ?? { frames: 0, failed: true };
};
const pageErrors = scene => {
  const bad = consoleLines.slice(sceneConsole).filter(isBad);
  check(`${scene}: no errors in the page's console`, bad.length === 0,
    [...bad.map(l => `${l.level}: ${l.text}`), ...missing.filter(m => !bad.some(b => b.text.includes(m))).map(m => `the page asked for a file the build has not: ${m}`)]
      .join(' | ').slice(0, 2000));
};

const PINNED = '138825fe3854d3c8';
// The hash of a session alone (`serve`, the JSON lines) that steps the world `file` for `ticks`
// ticks on the records of a peer's log, each given before the tick it was stepped on, as
// `apps/gamecraft-cli/tests/common/peers.rs` does.
const alone = (file, records, ticks) => {
  const lines = [];
  const say = (command, params) => lines.push(JSON.stringify({ id: lines.length + 1, method: 'engine.execute', params: { command, params } }));
  say('sim.start', {});
  let next = 0;
  for (let tick = 1; tick <= ticks; tick++) {
    for (; next < records.length && records[next].tick <= tick; next++) {
      for (const { entity, input } of records[next].records) {
        const { forward, right, run, jump, interact, pitch_deg, yaw_deg, face } = input;
        const look = face ? { face: face.point } : { face: null, yaw_deg };
        say('sim.input', { entity, forward, right, run, jump, interact, pitch_deg, ...look });
      }
    }
    say('sim.step', { ticks: 1 });
  }
  say('sim.state', {});
  const served = spawnSync(CLI, ['serve', '--file', path.join(DIR, file)], { input: `${lines.join('\n')}\n`, encoding: 'utf8', maxBuffer: 1 << 28 });
  const replies = served.stdout.split('\n').filter(Boolean).map(line => JSON.parse(line));
  const refused = replies.find(reply => !reply.ok);
  if (refused || replies.length !== lines.length) throw new Error(`the session alone did not play the log: ${refused?.error ?? served.stderr}`);
  return replies.at(-1).result.hash;
};
// What the page says the relay counted: empty when no bad frame, else the count.
const badFrames = n => {
  const bad = n?.peer?.relay?.bad_frames;
  return bad === undefined ? 'the page says no relay' : bad === 0 ? '' : `${bad} bad frames at the relay`;
};

// --- 1. the seesaw: the page and a native peer over a lossy relay, to the pinned hash ---
{
  const seesaw = relay('seesaw.gamecraft', ['--delay', '3', '--jitter', '2', '--loss', '100', '--dup', '20', '--start-wait', '36000']);
  const url = await seesaw.url;
  log('relay at', url);
  const sessionLog = path.join(OUT, 'relay-seesaw-log.json');
  // `--pace 2`: the native peer steps only while the page stands no more than two ticks
  // behind it. A peer that is behind the present by more than two ticks gives no input (it
  // catches up first), and a frame every two seconds beside a peer at sixty ticks a second is
  // behind for good: the page's script would never play. Two is the threshold itself: neither
  // peer is ever behind it, and the scene is the pinned one.
  const peer = native(url, 'seesaw.gamecraft', ['--ticks', '180', '--settle', '3600', '--pace', '2', '--script', path.join(DIR, 'a.json'), '--log', sessionLog]);
  await open(new URLSearchParams({
    world: `${origin}/seesaw.gamecraft`, relay: url, seat: '1', peers: '2', name: 'page',
    script: `${origin}/b.json`, ticks: '180',
  }).toString().replaceAll('+', '%20'));
  const adapter = await evaluate("(async () => { const a = await navigator.gpu.requestAdapter(); " +
    "return a ? `${a.info.vendor} / ${a.info.architecture}${a.info.isFallbackAdapter ? ' (fallback)' : ''}` : 'none'; })()").catch(() => 'none');
  log('adapter:', adapter);
  const before = await frames();
  await sleep(5000);
  log('the page draws', (((await frames()) - before) / 5).toFixed(2), 'frames a second');
  const done = await waitFor(async () => {
    const n = await net();
    return n?.peer?.phase === 'running' && n.peer.tick === 180 && n.peer.confirmed_tick === 180 && n.peer.holding === true ? n : null;
  }, TIMEOUT_S, { say: async () => {
    const n = await net();
    const note = await evaluate('window.__gcNote ?? null').catch(() => null);
    log('page:', JSON.stringify(n?.peer ? { tick: n.peer.tick, confirmed: n.peer.confirmed_tick, phase: n.peer.phase, rollbacks: n.peer.rollbacks, late: n.peer.late_inputs, note } : n));
  } });
  check('the page played the seesaw to tick 180 as a peer and was confirmed through 180', !!done, JSON.stringify(done?.peer && { tick: done.peer.tick, confirmed: done.peer.confirmed_tick, start_tick: done.peer.start_tick, rollbacks: done.peer.rollbacks }));
  // The picture: a click locks the pointer, and the mouse turns the view (0.12 degrees a
  // pixel) a quarter turn to the left and down as far as the third person's camera goes, so
  // the plank lies across the picture from the page's peer to the other one, instead of
  // pointing away from the camera with one character in front of the other.
  const cx = W / 2, cy = H / 2;
  await cdp('Input.dispatchMouseEvent', { type: 'mousePressed', x: cx, y: cy, button: 'left', clickCount: 1 });
  await cdp('Input.dispatchMouseEvent', { type: 'mouseReleased', x: cx, y: cy, button: 'left', clickCount: 1 });
  await sleep(300);
  for (let k = 1; k <= 6; k++) {
    const [x, y] = [cx - 125 * k, cy + 57 * k];
    await cdp('Input.dispatchMouseEvent', { type: 'mouseMoved', x, y, button: 'none' });
    await sleep(60);
  }
  await sleep(2000);
  // The picture is of the world: the page says when it first drew it (page-wait.mjs). The page
  // holds at its tick meanwhile.
  const world = await waitForWorld({ evaluate, consoleLines: () => consoleLines.slice(sceneConsole), seconds: TIMEOUT_S });
  check('the seesaw: the world was drawn', world.drawn, world.drawn
    ? `${world.at} frames until then, ${Math.round(world.ms / 1000)} s`
    : `not in ${TIMEOUT_S} s: ${world.stage}`);
  await screenshot('window-browser-relay-seesaw.png');
  const left = await waitFor(() => peer.exit !== null, TIMEOUT_S, { say: async () => log('the native peer settles at', (peer.err.split('\n').at(-2) ?? '').slice(0, 160), '| the page stands at tick', (await net())?.peer?.tick) });
  check('the native peer ended by itself', left !== undefined && peer.exit === 0, `${peer.exit}: ${peer.err.split('\n').slice(-3).join(' | ')}`);
  const said = report(peer);
  log('native:', JSON.stringify(said).slice(0, 900));
  const one = alone('seesaw.gamecraft', JSON.parse(fs.readFileSync(sessionLog, 'utf8')), 180);
  check('both peers end on the hash of one session of the records they gave', done?.peer?.hash === one && said.hash === one,
    JSON.stringify({ page: done?.peer?.hash, native: said.hash, alone: one }));
  const missed = [said.net?.ungiven_ticks, done?.peer?.ungiven_ticks];
  if (missed.every(ticks => ticks === 0)) check('no peer missed a tick: it is the pinned hash', one === PINNED, one);
  else log(`the peers gave no input for ${JSON.stringify(missed)} ticks: the round is another than the scripts', and its pin is not asked`);
  check('the native peer was confirmed through tick 180', said.net?.tick === 180 && said.net?.confirmed_tick === 180 && said.ended === null,
    JSON.stringify({ hash: said.hash, tick: said.net?.tick, confirmed: said.net?.confirmed_tick, ended: said.ended }));
  check('the relay seated both peers', /Peer 0 \(`peer0`\) is seated/.test(seesaw.err) && /Peer 1 \(`page`\) is seated/.test(seesaw.err), seesaw.err.split('\n').filter(l => /seated|starts/.test(l)).join(' | '));
  check('the relay counted no bad frame', badFrames(done) === '', badFrames(done));
  pageErrors('seesaw');
  check('the page\'s script is done at the held tick', done?.script?.done === true, JSON.stringify(done?.script));
  const refused = consoleLines.slice(sceneConsole).find(l => /refused|cannot|lost|Error:/i.test(l.text));
  check('the page was told nothing amiss', !refused, refused?.text ?? '');
  for (const child of [seesaw.child, peer.child]) child.kill();
  seesaw.child.on('exit', () => {});
}

// --- 2. the late join: the page joins a session the native peer started alone ---
{
  const walkers = relay('walkers.gamecraft', ['--start-wait', '60', '--delay', '2', '--jitter', '1', '--loss', '50']);
  const url = await walkers.url;
  log('relay at', url);
  // The native peer first, as the window's own test plays it (tests/relay_page.rs): the relay
  // seats it, the session starts with it alone a second later (`--start-wait 60`), it plays its
  // sixty ticks and settles for at most a minute (`--settle 3600`). What is waited for is what
  // the relay says. Then the page opens and joins at its fifteenth frame (`?join-at=15`): late,
  // whatever the pace of its frames. Before, the page opened first and the peer started at the
  // page's twenty-sixth frame so that the peer's hello came first: a count of the page's frames
  // from its start, loading screen or not, which a quick page outran (measured: thirty frames in
  // five seconds once the pipelines were compiled; the debugger's CPU throttle, applied then,
  // came too late for frames already made), and the page said hello first.
  const peer = native(url, 'walkers.gamecraft', ['--ticks', '60', '--settle', '3600', '--pace', '2', '--walk', '90']);
  const seated = await waitFor(() => /Peer 0 \(`peer0`\) is seated/.test(walkers.err), TIMEOUT_S, {
    say: async () => log('the native peer is not seated yet:', (peer.err.split('\n').at(-2) ?? '').slice(0, 160)),
  });
  check('the relay seated the native peer before the page opened', !!seated,
    walkers.err.split('\n').filter(l => /seated|starts|late|refused/.test(l)).join(' | '));
  await open(new URLSearchParams({
    world: `${origin}/walkers.gamecraft`, relay: url, seat: '1', peers: '2', name: 'page', ticks: '60', 'join-at': '15',
  }).toString().replaceAll('+', '%20'));
  const done = await waitFor(async () => {
    const n = await net();
    return n?.peer?.phase === 'running' && n.peer.tick === 60 && n.peer.confirmed_tick === 60 ? n : null;
  }, TIMEOUT_S, { say: async () => {
    const n = await net();
    log('page:', JSON.stringify(n?.peer ? { tick: n.peer.tick, confirmed: n.peer.confirmed_tick, phase: n.peer.phase, start_tick: n.peer.start_tick, catch_up: n.peer.catch_up_ticks } : n));
  } });
  check('the page joined the running session and was confirmed through tick 60', !!done, JSON.stringify(done?.peer && { tick: done.peer.tick, confirmed: done.peer.confirmed_tick, start_tick: done.peer.start_tick }));
  check('the page joined late, after the session started', (done?.peer?.start_tick ?? 0) > 0,
    `start tick ${done?.peer?.start_tick}${(done?.peer?.start_tick ?? 0) > 0 ? '' : ' (the page said hello before the native peer, or with it)'}`);
  // The picture is of the world (page-wait.mjs), as the seesaw's.
  const world = await waitForWorld({ evaluate, consoleLines: () => consoleLines.slice(sceneConsole), seconds: TIMEOUT_S });
  check('the late join: the world was drawn', world.drawn, world.drawn
    ? `${world.at} frames until then, ${Math.round(world.ms / 1000)} s`
    : `not in ${TIMEOUT_S} s: ${world.stage}`);
  await screenshot('window-browser-relay-late.png');
  const left = await waitFor(() => peer.exit !== null, TIMEOUT_S);
  check('the native peer ended by itself', left !== undefined && peer.exit === 0, `${peer.exit}: ${peer.err.split('\n').slice(-3).join(' | ')}`);
  const said = report(peer);
  log('native:', JSON.stringify(said).slice(0, 900));
  check('the page ends on the native peer\'s hash at tick 60', done?.peer?.hash === said.hash && said.net?.tick === 60 && said.net?.confirmed_tick === 60 && said.ended === null,
    JSON.stringify({ page: done?.peer?.hash, native: said.hash, confirmed: said.net?.confirmed_tick, ended: said.ended }));
  check('the relay seated the native peer, then the page late', /Peer 0 \(`peer0`\) is seated/.test(walkers.err) && /Peer 1 joined late and stands at tick/.test(walkers.err), walkers.err.split('\n').filter(l => /seated|starts|late|refused/.test(l)).join(' | '));
  pageErrors('late join');
  for (const child of [walkers.child, peer.child]) child.kill();
  walkers.child.on('exit', () => {});
}

log('console:', consoleLines.map(l => `${l.level}: ${l.text}`).join('\n  '));
const failed = checks.filter(c => !c.ok);
log(failed.length ? `${failed.length} checks failed` : 'all checks passed');
await finish(failed.length ? 1 : 0);
