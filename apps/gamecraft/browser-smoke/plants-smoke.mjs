#!/usr/bin/env node
// Browser check of the kept plants (src/plant_shelf.rs, src/web_plants.rs): serves a web export
// of a game with plants, opens it again and again in headless Chromium on WebGPU, and checks
// what the browser's storage holds after each visit: kept at the first, read at the second (no
// plant is generated, so nothing is written), written again when the record is damaged, the
// records of older generators gone, and the world drawn all the same when the storage is full,
// refuses, is missing or never answers. Node 22 or later, no packages. The harness is
// smoke.mjs's, and what is waited for is what the page says (page-wait.mjs): the line it
// writes when it first drew the world, never a number of its frames.
//
//   node apps/gamecraft/browser-smoke/plants-smoke.mjs --dist out/skirmish-web \
//     [--chrome /usr/bin/chromium-browser] [--size 640x360] [--query "quality=low&play=1"] \
//     [--software-gpu] [--timeout 240]
//
// Exits 1 when a check failed.
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { sleep, waitForWorld } from './page-wait.mjs';

const args = process.argv.slice(2);
const opt = (name, dflt) => {
  const i = args.indexOf(`--${name}`);
  return i < 0 ? dflt : args[i + 1];
};
const DIST = path.resolve(opt('dist', 'apps/gamecraft/dist'));
const CHROME = opt('chrome', '/usr/bin/chromium-browser');
const QUERY = opt('query', 'quality=low&play=1');
const [W, H] = opt('size', '1280x720').split('x').map(Number);
const LOAD_TIMEOUT_S = Number(opt('timeout', '240'));
// With --software-gpu Chromium draws with SwiftShader on every path (a machine without a GPU).
const SOFTWARE_GPU = args.includes('--software-gpu');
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

const end = async () => {
  const failed = checks.filter(c => !c.ok).length;
  log(failed ? `${failed} checks FAILED` : 'all checks passed');
  await finish(failed ? 1 : 0);
};

// What a visit does to the storage before the page's own scripts run: `mode` is set by the test.
await cdp('Page.addScriptToEvaluateOnNewDocument', { source: `
  window.__puts = 0;
  const mode = new URL(location.href).searchParams.get('storage');
  const put = IDBObjectStore.prototype.put;
  IDBObjectStore.prototype.put = function (...a) {
    window.__puts++;
    if (mode === 'full') throw new DOMException('no room', 'QuotaExceededError');
    return put.apply(this, a);
  };
  if (mode === 'refused') IDBFactory.prototype.open = () => { throw new DOMException('not here', 'SecurityError'); };
  if (mode === 'silent') IDBFactory.prototype.open = () => new EventTarget();
  if (mode === 'none') Object.defineProperty(window, 'indexedDB', { value: undefined });
` });
// The storage as a page of ours sees it, between two visits.
const storage = body => evaluate(`(async () => {
  const ask = r => new Promise((ok, no) => { r.onsuccess = () => ok(r.result); r.onerror = () => no(r.error); });
  const open = indexedDB.open('gamecraft.plants', 1);
  open.onupgradeneeded = () => open.result.createObjectStore('records');
  const db = await ask(open);
  const records = () => db.transaction('records', 'readwrite').objectStore('records');
  try { return await (${body})(records, ask); } finally { db.close(); }
})()`);
const sizes = () => storage(`async (records, ask) => {
  const names = await ask(records().getAllKeys()), blobs = await ask(records().getAll());
  return Object.fromEntries(names.map((n, i) => [n, blobs[i].size]));
}`);
const visit = async mode => {
  const from = consoleLines.length;
  await cdp('Page.navigate', { url: `${PAGE}&storage=${mode}` });
  // The page says when it first drew the world itself (app.rs). The loading screen presents
  // frames too, minutes of them where a software adapter compiles the pipelines, and the page
  // streams its cells before that: neither a count of frames nor `window.__gcStream` says the
  // world is there. A page that failed ends the wait at once; one that runs out says its stage.
  const world = await waitForWorld({ evaluate, consoleLines: () => consoleLines.slice(from), seconds: LOAD_TIMEOUT_S });
  const ms = world.ms;
  // The plants are handed to the storage with the first frame of the world, which a software
  // adapter draws in seconds.
  const drawn = await evaluate('window.__gcFrames');
  for (let i = 0; i < 240 && (await evaluate('window.__gcFrames')) < drawn + 3; i++) await sleep(250);
  await sleep(3000);
  const puts = await evaluate('window.__puts');
  const lines = consoleLines.slice(from);
  check(`${mode}: the world is drawn without an error`, world.drawn && !world.failed && !lines.some(isBad),
    [`${ms} ms`, ...lines.filter(isBad).map(l => l.text.slice(0, 200)), ...(world.drawn ? [] : [world.stage])].join(' | '));
  return { puts, said: lines.filter(l => /plants/.test(l.text)).map(l => l.text) };
};

let seen = await visit('first');
const first = await sizes();
const [name] = Object.keys(first);
check('the first visit keeps the plants in one record', Object.keys(first).length === 1 && seen.puts === 1 && first[name] > 1000, JSON.stringify(first));
// Every visit after it is about that record.
if (!name) await end();
seen = await visit('second');
check('the second visit generates none', seen.puts === 0, `${seen.puts} writes`);

const version = Number(name.split('|')[0]);
await storage(`async (records, ask) => {
  const whole = await ask(records().get(${JSON.stringify(name)}));
  await ask(records().put(whole.slice(0, whole.size - 1), ${JSON.stringify(name)}));
  await ask(records().put(new Blob(['old']), '${version - 1}|/another/|World'));
}`);
seen = await visit('damaged');
let after = await sizes();
check('a damaged record is generated again and kept', seen.puts === 1 && after[name] === first[name], JSON.stringify(after));
check('a record of an older generator is gone', Object.keys(after).length === 1, Object.keys(after).join(', '));

await storage("async (records, ask) => { await ask(records().clear()); }");
seen = await visit('full');
check('a full storage is told once', seen.said.length === 1 && Object.keys(await sizes()).length === 0, seen.said.join(' | '));
for (const mode of ['refused', 'none', 'silent']) {
  seen = await visit(mode);
  check(`${mode}: told once, nothing kept`, seen.said.length === 1 && seen.puts === 0, seen.said.join(' | '));
}
await end();
