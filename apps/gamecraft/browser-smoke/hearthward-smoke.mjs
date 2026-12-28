#!/usr/bin/env node
// Browser smoke check of Hearthward in two pages (docs/design/networking.md, *As built: the
// example in two pages and a window*): starts the example's world served (`gamecraft-cli
// serve --net`), serves an exported web bundle beside the world file and the two keepers'
// plans, opens two pages, each in its own headless Chromium on WebGPU (two browsers, as two
// players would), each the bundle's own page with `?net=` and `?plan=` (its bundled world, so
// the fingerprint it promises is the built world's), and lets them play the round: the warden's commands go to the server's standard
// input (Play first), the two pages follow the keepers' plans against what their clients
// show. It fails on console errors, WebGPU validation messages, panics, the page's error
// card, a page that is never seated, a plan that fails or never ends, a round the server
// does not say is won, an interest check that differed and was not repaired, and a seat most
// of whose inputs came after their tick. Exits 1 when a check failed, 2 when the round could
// not be judged because the machine framed too slowly for a page to steer (below). Node 22 or
// later, no packages. The scaffolding is that of smoke.mjs and net-smoke.mjs, and what is
// waited for is what each page says (page-wait.mjs): the line it writes when it first drew the
// world, never a number of its frames (a page joins at its twelfth frame at the latest, under
// its loading screen). The frames a page is asked for are counted from the world's first.
//
// **The round begins when both pages are seated, not when both worlds are drawn.** Both pages
// join at load (`?net=`), the server's welcome seats them seconds later, and a seat's plan
// begins with the seating (`gamecraft_net::plan::Plan::tick_with`), each step given its ticks
// of the server's clock (the first `take` of the ember, 3600: a minute). Nothing but a page's
// own start can give it a plan (`Game::follow_plan`, by `?plan=` or `--plan`: no command of the
// server's channel does, and the page exposes no way), so the plans cannot be begun once both
// worlds are drawn; what the script orders instead is the warden: it plays (Play, then the ember
// placed) as soon as both are seated, and the worlds are waited for meanwhile. Until
// 2026-12-28 the warden waited for both worlds, minutes apart on a software adapter: the plan
// seated first ran out before the ember was there, and the round was lost three times.
// A page that presented no frame during the round is a failure of this order, `the round had
// frames to be judged on`, never "not judged".
//
//   node apps/gamecraft/browser-smoke/hearthward-smoke.mjs --dist <an exported web bundle> \
//     --cli target/debug/gamecraft-cli --file examples/hearthward/world.gamecraft \
//     --plans examples/hearthward/plans \
//     [--chrome /usr/bin/chromium-browser] [--out out] [--size 320x180] [--software-gpu] \
//     [--timeout 240] [--quality low]
//
// Writes <out>/hearthward-pages-<n>-<moment>.png: both pages once seated (start), while the
// first keeper carries the ember (carry), and at the end (end). Exits 1 when a check failed,
// 2 when the round could not be judged on this machine.
// --software-gpu is for a machine without a GPU (CI).
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { PAGE_STATE, pageSays, roundFrames, sleep, waitFor, waitForWorld } from './page-wait.mjs';

const args = process.argv.slice(2);
const opt = (name, dflt) => {
  const i = args.indexOf(`--${name}`);
  return i < 0 ? dflt : args[i + 1];
};
const DIST = path.resolve(opt('dist', 'apps/gamecraft/dist'));
const CLI = path.resolve(opt('cli', 'target/debug/gamecraft-cli'));
const WORLD = path.resolve(opt('file', 'examples/hearthward/world.gamecraft'));
const PLANS = path.resolve(opt('plans', 'examples/hearthward/plans'));
const CHROME = opt('chrome', '/usr/bin/chromium-browser');
const OUT = path.resolve(opt('out', 'out'));
const QUALITY = opt('quality', 'low');
// 320x180 by default: on a software adapter a page frames in about half a second at this
// size, within what its lead steers (design/networking.md, *What a slow page can steer*);
// at 640x360 it frames in one to two, and the keepers overshoot their marks.
const [W, H] = opt('size', '320x180').split('x').map(Number);
// The pages' first minute on a software adapter is shader compilation: the timeout counts
// from the opening of the pages, twice (once to be seated, once for the round).
const TIMEOUT_S = Number(opt('timeout', 480));
const SOFTWARE_GPU = args.includes('--software-gpu');
fs.mkdirSync(OUT, { recursive: true });

const t0 = Date.now();
const log = (...m) => console.log(`[${((Date.now() - t0) / 1000).toFixed(1)}s]`, ...m);

// --- the server: the example's world played and served on a port of this machine ---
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
// Asks the server's own session something over its standard input, and waits for the reply.
let requestId = 0;
const ask = async (command, params = {}) => {
  const id = ++requestId;
  const had = replies.length;
  server.stdin.write(`${JSON.stringify({ id, method: 'engine.execute', params: { command, params } })}\n`);
  const deadline = Date.now() + 30_000;
  while (Date.now() < deadline) {
    const reply = replies.slice(had).map(line => { try { return JSON.parse(line); } catch { return null; } }).find(r => r && r.id === id);
    if (reply) return reply;
    await sleep(50);
  }
  throw new Error(`the server did not answer ${command}`);
};

// --- static server: the bundle at /, the world at /world.gamecraft, the plans at /plans/ ---
const TYPES = { '.html': 'text/html', '.js': 'text/javascript', '.wasm': 'application/wasm', '.json': 'application/json' };
const missing = [];
const statics = http.createServer((req, res) => {
  const pathname = decodeURIComponent(new URL(req.url, 'http://x').pathname);
  if (pathname === '/world.gamecraft') {
    res.writeHead(200, { 'content-type': 'application/json', 'content-length': world.length });
    res.end(world);
    return;
  }
  if (pathname.startsWith('/plans/')) {
    const file = path.join(PLANS, pathname.slice('/plans/'.length));
    if (!file.startsWith(PLANS) || !fs.existsSync(file)) { res.writeHead(404).end(); return; }
    const body = fs.readFileSync(file);
    res.writeHead(200, { 'content-type': 'application/json', 'content-length': body.length });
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
// The bundle's own page: no `?world=` (the world file is served beside it only for a person
// who wants to compare).
const pageUrl = keeper => `${origin}/?quality=${QUALITY}&net=${encodeURIComponent(url)}&plan=${encodeURIComponent(`${origin}/plans/${keeper}.json`)}`;

// --- two Chromium processes over the DevTools protocol (smoke.mjs's flags): one per page, so
// the two software adapters do not wait on each other's shaders (SwiftShader compiles a
// pipeline on one core, and a page's first minute is that) ---
const PORT0 = 9300 + Math.floor(Math.random() * 500);
const exited = new Set();
const startChrome = async (port, w, h) => {
  const profile = fs.mkdtempSync(path.join(os.tmpdir(), 'gamecraft-hearthpages-'));
  const chrome = spawn(CHROME, ['--headless=new', '--no-sandbox', `--user-data-dir=${profile}`, `--remote-debugging-port=${port}`,
    '--enable-unsafe-webgpu', '--enable-features=Vulkan', `--use-angle=${SOFTWARE_GPU ? 'swiftshader' : 'vulkan'}`,
    '--ignore-gpu-blocklist',
    ...(SOFTWARE_GPU ? ['--use-vulkan=swiftshader'] : []),
    '--disable-renderer-backgrounding', '--disable-background-timer-throttling', '--disable-backgrounding-occluded-windows',
    `--window-size=${w},${h}`, '--no-first-run', 'about:blank'], { stdio: 'ignore' });
  chrome.on('exit', () => { exited.delete(chrome); });
  exited.add(chrome);
  let tabs;
  for (let i = 0; i < 120 && !tabs; i++) {
    try { tabs = await (await fetch(`http://127.0.0.1:${port}/json`)).json(); } catch { await sleep(250); }
  }
  if (!tabs) { chrome.kill('SIGKILL'); throw new Error(`Chromium did not start on port ${port}: ${CHROME}`); }
  return { chrome, tabs, profile, port };
};
const browsers = [];
const consoles = [[], []];
const pages = [];
const killAll = async () => {
  for (const { chrome } of browsers) chrome.kill();
  for (let i = 0; i < 40 && exited.size; i++) await sleep(250);
  for (const { chrome, profile } of browsers) { if (exited.has(chrome)) chrome.kill('SIGKILL'); fs.rmSync(profile, { recursive: true, force: true, maxRetries: 20, retryDelay: 100 }); }
};
const finish = async code => {
  await killAll();
  statics.close();
  server.kill();
  process.exit(code);
};

// A run that is stopped (a timeout, a Ctrl-C) takes its browsers and its server with it.
for (const signal of ['SIGTERM', 'SIGINT', 'SIGHUP']) process.on(signal, () => { log(`stopped (${signal})`); finish(1); });

// One DevTools connection per page, with its own listeners (that page's console lines).
const connect = async (wsUrl, consoleLines) => {
  const ws = new WebSocket(wsUrl);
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
  return { cdp, listeners, close: () => ws.close() };
};

for (const [i, keeper] of ['first-keeper', 'second-keeper'].entries()) {
  try {
    browsers.push(await startChrome(PORT0 + i, W, H));
  } catch (e) { log('FAIL', String(e)); await finish(1); }
  pages.push(await connect(browsers[i].tabs.find(t => t.type === 'page').webSocketDebuggerUrl, consoles[i]));
}
const BAD = /panicked|RuntimeError|unreachable|Validation Error|GPUValidationError|GPU error|device was lost|out of memory|OperationError/i;
const isBad = l => l.level === 'error' || l.level === 'exception' || BAD.test(l.text);

for (const page of pages) {
  await page.cdp('Runtime.enable');
  await page.cdp('Log.enable');
  await page.cdp('Network.enable');
  await page.cdp('Page.enable');
  await page.cdp('Emulation.setDeviceMetricsOverride', { width: W, height: H, deviceScaleFactor: 1, mobile: false });
  await page.cdp('Emulation.setFocusEmulationEnabled', { enabled: true });
  await page.cdp('Page.addScriptToEvaluateOnNewDocument', { source: `
    window.__gcFrames = 0;
    window.__gcFrameTimes = [];
    if (window.GPUCanvasContext) {
      const get = GPUCanvasContext.prototype.getCurrentTexture;
      GPUCanvasContext.prototype.getCurrentTexture = function () {
        window.__gcFrames++;
        window.__gcFrameTimes.push(performance.now());
        if (window.__gcFrameTimes.length > 2000) window.__gcFrameTimes.shift();
        return get.call(this);
      };
    }` });
}

const checks = [];
const check = (name, ok, detail = '') => { checks.push({ name, ok, detail }); log(ok ? 'ok  ' : 'FAIL', name, detail); };
// A check this run cannot make: its subject depends on how fast the machine framed, and it
// framed too slowly (`STEER_FRAME_MS`). Neither passed nor failed: the run exits 2.
const withheld = (name, why) => { checks.push({ name, ok: true, withheld: why }); log('NOT JUDGED', name, why); };
// A page steers what its lead covers: two ticks, its round trip (at least its frame) and its
// frame, at most 1.67 s (`MAX_LEAD_TICKS`). A frame longer than this leaves ticks unsteered
// whatever the engine does, and on a loaded machine (a software adapter, other builds on the
// same host) a page's frames grow past it: measured 0.5 s a frame at 320x180 on a quiet host,
// 1.2 s under a load of 47. When more than a quarter of the round was drawn in such frames
// the plans, the round, the interest checks and the inputs are not judged
// (`STEER_FRAME_MS` and `MOST_SLOW_SHARE`, page-wait.mjs).
// The page's clock (performance.now()) around each screenshot, of every page: a screenshot is
// drawn by the page's compositor, and on a software adapter the page's clock stands still for
// seconds (measured 2.7 to 5.0), and the other page's frames lengthen meanwhile, both drawing
// on the same cores. Those frames are not the game's, and are left out of what the round is
// judged on, for both pages. (The pages' clocks start together, within a frame: the windows
// are read on the page shot, and count for the other beside it.)
const shotWindows = [];
const screenshot = async (page, name) => {
  const from = await evaluateOn(page, 'performance.now()').catch(() => 0);
  const { data } = await page.cdp('Page.captureScreenshot', { format: 'png' });
  const to = await evaluateOn(page, 'performance.now()').catch(() => from);
  shotWindows.push([from, to]);
  const file = path.join(OUT, name);
  fs.writeFileSync(file, Buffer.from(data, 'base64'));
  log('wrote', file, `(the page's clock stood still ${Math.round(to - from)} ms for it)`);
  return data;
};
// What a page says of its session (`window.__gcNet`, src/web.rs `net_state`).
const net = page => evaluateOn(page, "(() => { try { return JSON.parse(window.__gcNet); } catch { return null; } })()");
const frames = page => evaluateOn(page, 'window.__gcFrames');
// The frames of the last `seconds` per second, from the frame times the page noted.
const frameRate = async (page, seconds = 10) => {
  const times = await evaluateOn(page, 'window.__gcFrameTimes');
  if (!Array.isArray(times) || times.length < 2) return null;
  const since = times.at(-1) - seconds * 1000;
  const recent = times.filter(t => t >= since);
  return { per_s: recent.length / Math.max(seconds, (times.at(-1) - recent[0]) / 1000), ms: recent.length > 1 ? (times.at(-1) - recent[0]) / (recent.length - 1) : null, frames: times.length };
};
const evaluateOn = (page, expression) => page.cdp('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true }).then(r => {
  if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description ?? r.exceptionDetails.text);
  return r.result.value;
});
// What both pages' links and predictions counted, for the log: every `seconds` during the
// round.
const linkLog = async seconds => {
  let last = 0;
  for (;;) {
    await sleep(seconds * 1000);
    const states = await Promise.all(pages.map(net));
    if (Date.now() - last >= seconds * 1000) {
      last = Date.now();
      for (const [i, n] of states.entries()) {
        log(`page ${i + 1} link:`, JSON.stringify({ tick: n?.tick, position: n?.position, plan: n?.plan && { step: n.plan.step, done: n.plan.done, failed: n.plan.failed }, link: n?.link }));
      }
    }
  }
};
const bothSeated = async () => {
  const states = await Promise.all(pages.map(net));
  return states.every(n => n && n.role === 'client' && n.joined === true && Number.isSafeInteger(n.tick) && n.tick > 0) ? states : null;
};

// --- open both pages, each in its own browser ---
const opened = [];
for (const [i, keeper] of ['first-keeper', 'second-keeper'].entries()) {
  log(`opening page ${i + 1} (${keeper.replace('-keeper', ' keeper')}):`, pageUrl(keeper));
  opened.push(pages[i].cdp('Page.navigate', { url: pageUrl(keeper) }));
}
await Promise.all(opened);

// Seated first, and at once: the server's welcome seats a page (its client is `Seated` the
// moment the welcome comes), and a seat's plan begins with the seating, each step given its
// ticks of the server's clock (the first `take`, 3600: a minute). So the round must begin here,
// and does: the warden plays below as soon as both are seated. The worlds are waited for after
// that (page-wait.mjs), for the pictures and the round's frames, while the round runs on.
const seated = await waitFor(bothSeated, TIMEOUT_S);
check('both pages joined and the server gave each seat a character', !!seated, JSON.stringify(await Promise.all(pages.map(net))));
if (!seated) {
  for (const [i, page] of pages.entries()) {
    const bad = consoles[i].filter(isBad);
    check(`no errors in the console of page ${i + 1}`, bad.length === 0, bad.map(l => `${l.level}: ${l.text}`).join(' | ').slice(0, 2000));
    log(`page ${i + 1} console:`, consoles[i].map(l => `${l.level}: ${l.text}`).join('\n  '));
  }
  await finish(1);
}
check('the two seats play two different characters', seated[0].character !== seated[1].character, JSON.stringify(seated.map(n => n.character)));
for (const [i, n] of seated.entries()) {
  check(`page ${i + 1} follows its plan`, !!n.plan && n.plan.steps >= 5 && n.plan.done === false, JSON.stringify(n.plan));
}
// The page's clock when the round begins, for the frames it drew during it: the warden's Play
// is the round's first tick, and it comes next. The plans' end is watched from here.
const roundFrom = await Promise.all(pages.map(page => evaluateOn(page, 'performance.now()')));
let carryShot = false;
const roundEnd = waitFor(async () => {
  const states = await Promise.all(pages.map(net));
  if (!carryShot && states[0]?.plan?.step >= 2) {
    carryShot = true;
    await screenshot(pages[0], 'hearthward-pages-1-carry.png');
    await screenshot(pages[1], 'hearthward-pages-2-carry.png');
  }
  return states.every(n => n?.plan?.done === true || n?.plan?.failed) ? states : null;
}, TIMEOUT_S);

// --- the warden, at the server's control channel: Play, then its plan's commands ---
// The server steps sixty ticks a second, so a wait of so many ticks is so many sixtieths.
const wardenPlan = JSON.parse(fs.readFileSync(path.join(PLANS, 'warden.json'), 'utf8'));
let waitTicks = 0;
const wardenLines = [{ command: 'var.set', params: { name: 'phase', value: 1 }, after: 0 }];
for (const step of wardenPlan) {
  if (typeof step.wait === 'number') waitTicks += step.wait;
  if (typeof step.request === 'string') {
    wardenLines.push({ command: step.request, params: step.params ?? {}, after: Math.max(waitTicks, 1) });
    waitTicks = 0;
  }
}
log('the warden plays:', wardenLines.map(l => `${l.after} ticks: ${l.command}`).join(', '));
const linking = linkLog(20);
let wardenTick = 0;
const warden = (async () => {
  for (const line of wardenLines) {
    const waitMs = Math.max(0, line.after - wardenTick) * (1000 / 60);
    await sleep(waitMs);
    wardenTick += line.after;
    const reply = await ask(line.command, line.params);
    log(`warden: ${line.command} ${JSON.stringify(line.params)} ->`, JSON.stringify(reply.result ?? reply.error).slice(0, 300));
  }
})();

// The round's end is watched from the round's first tick (its poll reads what a page says of its
// session, which a page still loading answers): the carry pictures are taken while the first
// keeper carries, whenever that is. What each page says is waited for meanwhile (page-wait.mjs),
// not ten frames of its loading screen: a page that failed ends its wait at once, and a wait
// that runs out says what the page was doing. Both start pictures are of the world.
const worlds = await Promise.all(pages.map((page, i) => waitForWorld({
  evaluate: expression => evaluateOn(page, expression), consoleLines: consoles[i], seconds: TIMEOUT_S,
  say: async () => log(`page ${i + 1} waits for the world:`, pageSays(await evaluateOn(page, PAGE_STATE).catch(e => ({ error: String(e) })), consoles[i])),
})));
for (const [i, page] of pages.entries()) {
  const world = worlds[i];
  check(`page ${i + 1} shows no error card`, !world.failed,
    world.failed ? await evaluateOn(page, "document.getElementById('gc-card').innerText").catch(() => '') : '');
  check(`page ${i + 1} drew its world`, world.drawn, world.drawn
    ? `${world.at} frames until then, ${Math.round(world.ms / 1000)} s`
    : `not in ${TIMEOUT_S} s: ${world.stage}`);
  const adapter = await evaluateOn(page, "(async () => { const a = await navigator.gpu.requestAdapter(); " +
    "return a ? `${a.info.vendor} / ${a.info.architecture}${a.info.isFallbackAdapter ? ' (fallback)' : ''}` : 'none'; })()").catch(() => 'none');
  log(`page ${i + 1} adapter:`, adapter);
}
await screenshot(pages[0], 'hearthward-pages-1-start.png');
await screenshot(pages[1], 'hearthward-pages-2-start.png');

// --- the round: the plans end, the server says it is won ---
const end = await roundEnd;
const roundTo = await Promise.all(pages.map(page => evaluateOn(page, 'performance.now()')));
// How much of the round each page drew in frames too long to steer, and whether the round can
// be judged on it (page-wait.mjs `roundFrames`). The screenshots are both pages': one stalls
// the clock of the other page too, both drawing on the same cores.
const roundTimes = await Promise.all(pages.map(page => evaluateOn(page, 'window.__gcFrameTimes').catch(() => null)));
const framesSaid = roundFrames(roundTimes, roundFrom.map((from, i) => [from, roundTo[i]]), pages.map(() => shotWindows));
const slowRounds = framesSaid.rounds;
const unjudged = framesSaid.verdict === 'not judged' ? framesSaid.why : '';
if (unjudged) log('not judged:', unjudged);
// A page that presented no frame during the round is the script's own order gone wrong (a page
// seated long before the other, its plan run out: 2026-12-28, hidden three times as "not
// judged"): a failure, never "not judged". It is a check of its own, and the checks that hang
// on the round's frames fail with it.
const noFrames = framesSaid.verdict === 'no frames';
if (noFrames) check('the round had frames to be judged on', false, framesSaid.why);
const judged = (name, ok, detail) => (noFrames ? check(name, false, `${detail} | ${framesSaid.why}`)
  : unjudged ? withheld(name, unjudged) : check(name, ok, detail));
judged('both keepers\' plans ended', !!end && end.every(n => n.plan.done === true), JSON.stringify(end?.map(n => n.plan)));
if (!end || end.some(n => n.plan.done !== true)) {
  const state = await ask('sim.state', { hash: false }).catch(e => ({ error: String(e) }));
  log('the server says:', JSON.stringify(state.result?.objectives ?? state).slice(0, 400));
}
const serverState = await ask('sim.state', { hash: false });
const objective = serverState.result?.objectives?.find(o => o.id === 'hearth');
judged('the server says the round is won', objective?.status === 'done', JSON.stringify(serverState.result?.objectives ?? serverState));
for (const [i, page] of pages.entries()) {
  log(`page ${i + 1} at the end:`, JSON.stringify(await net(page)));
}
await warden;
await screenshot(pages[0], 'hearthward-pages-1-end.png');
await screenshot(pages[1], 'hearthward-pages-2-end.png');
for (const [i, page] of pages.entries()) {
  const rate = await frameRate(page, 20);
  // From the world's first frame, not the page's: the loading screen's frames are not the game's.
  const drew = (await frames(page)) - (worlds[i].at ?? (await frames(page)));
  check(`page ${i + 1} kept drawing`, worlds[i].drawn && drew >= 20, `${drew} frames of the world, ${rate ? `${rate.per_s.toFixed(2)} a second over the last 20 s (${rate.ms?.toFixed(0)} ms a frame)` : 'no rate'}`);
}

// The server's view of the round: each seat's interest checks agreed (a page answers a
// check a frame late, after more of the server's records came than the check's tick knew:
// as in the window's test of a page a second, at most a quarter differ, each repaired, none
// missed in a row), most of its inputs arrived (the ticks of frames longer than its lead
// have none), and no packet was refused.
const netState = await ask('net.state');
const seats = netState.result?.seats ?? [];
check('the server has two seats that stayed', seats.length === 2 && seats.every(s => s.state === 'connected'), JSON.stringify(seats.map(s => ({ seat: s.seat, state: s.state, name: s.name, entities: s.entities }))));
for (const seat of seats) {
  const interest = seat.interest ?? {};
  const sent = interest.checks_sent ?? 0;
  const differed = interest.differed ?? 0;
  const matched = interest.matched ?? 0;
  const repairs = interest.repairs ?? 0;
  judged(`seat ${seat.seat}'s interest checks agreed, each difference repaired`,
    sent >= 5 && sent - matched - differed <= 1 && differed * 4 <= sent && repairs <= differed && interest.misses_in_a_row === 0,
    JSON.stringify(interest));
  const applied = seat.inputs?.applied ?? 0;
  const missing = seat.inputs?.missing ?? 1;
  judged(`seat ${seat.seat}'s inputs arrived`, applied > 600 && applied * 5 > (applied + missing) * 4 && (seat.inputs?.too_far ?? 1) === 0, JSON.stringify(seat.inputs));
  check(`seat ${seat.seat} was sent nothing it refused`, (seat.bad_packets ?? 1) === 0 && (seat.bad_messages ?? 1) === 0, JSON.stringify({ bad_packets: seat.bad_packets, bad_messages: seat.bad_messages }));
}
const ember = await ask('entity.get', { id: 'Ember' });
log('the ember at the end:', JSON.stringify(ember.result ?? ember.error).slice(0, 400));
for (const [i, page] of pages.entries()) {
  const bad = consoles[i].filter(isBad);
  check(`no errors in the console of page ${i + 1}`, bad.length === 0,
    [...bad.map(l => `${l.level}: ${l.text}`), ...missing.map(m => `a page asked for a file the build has not: ${m}`)]
      .join(' | ').slice(0, 2000));
  log(`page ${i + 1} console:`, consoles[i].map(l => `${l.level}: ${l.text}`).join('\n  '));
}
const failed = checks.filter(c => !c.ok);
const notJudged = checks.filter(c => c.ok && c.withheld);
log(failed.length ? `${failed.length} checks failed` : notJudged.length ? `all judged checks passed; ${notJudged.length} could not be judged on this machine` : 'all checks passed');
await finish(failed.length ? 1 : notJudged.length ? 2 : 0);
