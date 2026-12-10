#!/usr/bin/env node
// Browser smoke check of the GameCraft window in a network session (`?net=`,
// docs/design/networking.md, *As built: step 5, the rest*): starts a served world
// (`gamecraft-cli serve --net`), serves a Trunk build and the same world file, opens the page
// with `?world=` and `?net=` in headless Chromium on WebGPU, waits until the server gave the
// page a seat, holds W, and fails on console errors, WebGPU validation messages, panics, the
// page's error card, a page that is never seated, a walk that changes nothing. The server's
// `net.state` must then know the seat and its inputs. Node 22 or later, no packages.
// The scaffolding is that of smoke.mjs.
//
//   node apps/gamecraft/browser-smoke/net-smoke.mjs --dist apps/gamecraft/dist \
//     --cli target/debug/gamecraft-cli --file examples/hearthward/world.gamecraft \
//     [--chrome /usr/bin/chromium-browser] [--out out] [--size 640x360] [--software-gpu] \
//     [--walk 6000] [--timeout 300]
//
// Writes <out>/window-browser-joined.png (once seated) and <out>/window-browser-net-walked.png.
// Exits 1 when a check failed. --software-gpu is for a machine without a GPU (CI).
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';

const args = process.argv.slice(2);
const opt = (name, dflt) => {
  const i = args.indexOf(`--${name}`);
  return i < 0 ? dflt : args[i + 1];
};
const DIST = path.resolve(opt('dist', 'apps/gamecraft/dist'));
const CLI = path.resolve(opt('cli', 'target/debug/gamecraft-cli'));
const WORLD = path.resolve(opt('file', 'examples/hearthward/world.gamecraft'));
const CHROME = opt('chrome', '/usr/bin/chromium-browser');
const OUT = path.resolve(opt('out', 'out'));
const [W, H] = opt('size', '640x360').split('x').map(Number);
const TIMEOUT_S = Number(opt('timeout', 240));
// Six seconds: on SwiftShader a frame takes a second or two, and the walk needs a few.
const WALK_MS = Number(opt('walk', 6000));
const SOFTWARE_GPU = args.includes('--software-gpu');
fs.mkdirSync(OUT, { recursive: true });

const sleep = ms => new Promise(r => setTimeout(r, ms));
const t0 = Date.now();
const log = (...m) => console.log(`[${((Date.now() - t0) / 1000).toFixed(1)}s]`, ...m);

// --- the server: the world played and served on a port of this machine ---
const server = spawn(CLI, ['serve', '--file', WORLD, '--net', '127.0.0.1:0', '--ticks', '200000'], { stdio: ['pipe', 'pipe', 'pipe'] });
const world = fs.readFileSync(WORLD);
const url = await new Promise((resolve, reject) => {
  let text = '';
  const timer = setTimeout(() => reject(new Error(`the server said no address in 30 s:\n${text}`)), 30_000);
  server.stderr.on('data', chunk => {
    text += chunk;
    const found = text.split(/\s+/).find(word => word.startsWith('ws://'));
    if (found) { clearTimeout(timer); resolve(found); }
  });
  server.on('exit', code => { clearTimeout(timer); reject(new Error(`the server exited (${code}):\n${text}`)); });
});
log('server at', url);
const replies = [];
server.stdout.on('data', chunk => replies.push(...chunk.toString().split('\n').filter(Boolean)));

// --- static server: the build at /, the world at /world.gamecraft ---
const TYPES = { '.html': 'text/html', '.js': 'text/javascript', '.wasm': 'application/wasm', '.json': 'application/json' };
const missing = [];
const statics = http.createServer((req, res) => {
  const pathname = decodeURIComponent(new URL(req.url, 'http://x').pathname);
  if (pathname === '/world.gamecraft') {
    res.writeHead(200, { 'content-type': 'application/json', 'content-length': world.length });
    res.end(world);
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
const PAGE = `${origin}/?quality=low&world=${encodeURIComponent(`${origin}/world.gamecraft`)}&net=${encodeURIComponent(url)}`;

// --- Chromium over the DevTools protocol (smoke.mjs's flags) ---
const profile = fs.mkdtempSync(path.join(os.tmpdir(), 'gamecraft-net-smoke-'));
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
  chrome.kill();
  for (let i = 0; i < 40 && !exited; i++) await sleep(250);
  if (!exited) chrome.kill('SIGKILL');
  statics.close();
  server.kill();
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
// What the page says of its session (`window.__gcNet`, src/web.rs `net_state`).
const net = () => evaluate("(() => { try { return JSON.parse(window.__gcNet); } catch { return null; } })()");
const waitFor = async (probe, seconds) => {
  const deadline = Date.now() + seconds * 1000;
  let found;
  while (Date.now() < deadline) {
    found = await probe();
    if (found) return found;
    await sleep(250);
  }
  return found;
};

log('opening', PAGE);
await cdp('Page.navigate', { url: PAGE });
let state = { frames: 0, failed: false };
try {
  state = await waitFor(async () => {
    const s = await evaluate('({ frames: window.__gcFrames, failed: !!window.__gcFailed })');
    return s.failed || s.frames >= 10 ? s : null;
  }, TIMEOUT_S);
} catch { /* the page was not ready to answer yet */ }
if (!state) {
  // Neither frames nor the error card: say what the page is doing before the checks fail it.
  const seen = await evaluate("({ ready: document.readyState, card: document.getElementById('gc-card').innerText, " +
    "net: window.__gcNet ?? null, failed: window.__gcFailed ?? false, frames: window.__gcFrames ?? null })").catch(e => ({ error: String(e) }));
  log('the page after the timeout:', JSON.stringify(seen).slice(0, 600));
  state = { frames: Number(seen?.frames) || 0, failed: !!seen?.failed };
}
check('the page shows no error card', !state.failed,
  state.failed ? await evaluate("document.getElementById('gc-card').innerText").catch(() => '') : '');
const adapter = await evaluate("(async () => { const a = await navigator.gpu.requestAdapter(); " +
  "return a ? `${a.info.vendor} / ${a.info.architecture}${a.info.isFallbackAdapter ? ' (fallback)' : ''}` : 'none'; })()").catch(() => 'none');
log('adapter:', adapter);

// Seated: the server gave the page's seat a character, and its simulation runs.
const seated = await waitFor(async () => {
  const n = await net();
  return n && n.role === 'client' && n.joined === true && Number.isSafeInteger(n.tick) && n.tick > 0 ? n : null;
}, TIMEOUT_S);
check('the page joined and the server gave its seat a character', !!seated, JSON.stringify(await net()));
if (!seated) {
  const bad = consoleLines.filter(isBad);
  check('no errors in the console', bad.length === 0, bad.map(l => `${l.level}: ${l.text}`).join(' | ').slice(0, 2000));
  log('console:', consoleLines.map(l => `${l.level}: ${l.text}`).join('\n  '));
  await finish(1);
}
const at = seated.position;
check('the seat plays a character that stands somewhere', Array.isArray(at) && at.length === 3 && at.every(Number.isFinite), JSON.stringify(at));
const first = await screenshot('window-browser-joined.png');

// Walk: hold W for WALK_MS, as smoke.mjs does.
const key = (type, key, code, virtualKeyCode) => cdp('Input.dispatchKeyEvent', {
  type, key, code, windowsVirtualKeyCode: virtualKeyCode, nativeVirtualKeyCode: virtualKeyCode,
});
const before = await frames();
await key('keyDown', 'w', 'KeyW', 87);
await sleep(WALK_MS);
await key('keyUp', 'w', 'KeyW', 87);
const walkedFrames = (await frames()) - before;
check('frames kept coming during the walk', walkedFrames >= 2, `${walkedFrames} frames in ${WALK_MS / 1000} s`);
const after = (await waitFor(async () => { const n = await net(); return n && n.tick > seated.tick ? n : null; }, 30)) ?? seated;
const moved = at && after.position ? Math.hypot(...at.map((v, i) => v - after.position[i])) : 0;
check('the character walked in the session', moved > 0.3, `${moved.toFixed(2)} m from ${JSON.stringify(at)} to ${JSON.stringify(after.position)}, tick ${seated.tick} to ${after.tick}`);
const second = await screenshot('window-browser-net-walked.png');
check('the walk changed the picture', first !== second);

// The server knows the seat and took its inputs: asked on its standard input.
const had = replies.length;
server.stdin.write(`${JSON.stringify({ id: 1, method: 'engine.execute', params: { command: 'net.state', params: {} } })}\n`);
const reply = await waitFor(() => replies.slice(had).map(line => { try { return JSON.parse(line); } catch { return null; } }).find(r => r && r.id === 1), 30);
const seat = reply?.result?.seats?.find(s => s.state === 'connected');
log('the server is at tick', reply?.result?.tick, 'and the page at', (await net())?.tick);
check('the server knows the seat and took its inputs',
  !!seat && (seat.inputs?.taken ?? 0) > 0 && (seat.inputs?.applied ?? 0) > 0,
  JSON.stringify(seat ? { seat: seat.seat, name: seat.name, role: seat.role, inputs: seat.inputs, rtt_ms: seat.rtt_ms, entities: seat.entities, joined_tick: seat.joined_tick, echoes: seat.echoes, replication: { packets_received: seat.replication?.packets_received, stale_inputs: seat.replication?.stale_inputs }, link: seat.link } : reply));

const bad = consoleLines.filter(isBad);
check('no errors in the console', bad.length === 0,
  [...bad.map(l => `${l.level}: ${l.text}`), ...missing.map(m => `the page asked for a file the build has not: ${m}`)]
    .join(' | ').slice(0, 2000));
log('console:', consoleLines.map(l => `${l.level}: ${l.text}`).join('\n  '));
const failed = checks.filter(c => !c.ok);
log(failed.length ? `${failed.length} checks failed` : 'all checks passed');
await finish(failed.length ? 1 : 0);
