// The waits of the browser smoke checks on what the page says, for smoke.mjs, plants-smoke.mjs,
// net-smoke.mjs, relay-smoke.mjs and hearthward-smoke.mjs: no script takes a number of frames for
// the world being there.
//
// The page presents frames while it still loads: its card while it fetches its files, then the
// loading screen and the steps of the build (docs/design/hud.md, Loading screens), minutes of
// them where a software adapter compiles the pipelines. What it says itself is (index.html,
// apps/gamecraft/src/app.rs and src/web.rs):
//   - `window.__gcFailed`: its error card is up (`gcFail`), and the page is done;
//   - the console line "GameCraft: the first frame ...": the first frame of the world was drawn
//     (`App::frame`), told once a page;
//   - `#gc-keys`, its line of keys at the foot: shown once nothing loads, no menu is open and
//     the game does not begin (`Game::keys_line_shows`): the page says the game plays;
//   - its card (`#gc-status`): the game's name and how many of its files are in (`#gc-files`,
//     `#gc-bar`), shown until the window runs and again when something is wrong.
// Every wait here has a limit, ends at once when the page failed, and says what the page was
// doing when its limit came.
//
//   node --test apps/gamecraft/browser-smoke/page-wait.test.mjs

/// The line the page writes when it first drew the world (app.rs). Neither a count of frames
/// nor `window.__gcStream` says the world is there.
export const FIRST_FRAME = 'GameCraft: the first frame ';

/// `consoleLines` (an array of `{ level, text }`, or a function that gives it) holds the line
/// of the world's first frame.
export const worldDrawn = consoleLines => {
  const lines = typeof consoleLines === 'function' ? consoleLines() : consoleLines;
  return lines.some(l => l.text.startsWith(FIRST_FRAME));
};

/// What the page counts and whether it failed: one answer that costs no DOM.
export const PAGE_FRAMES = '({ frames: window.__gcFrames, failed: window.__gcFailed === true })';

/// What the page says of itself, read at once: its card and its files, its frames, its line of
/// keys, and what it says of a network session (`window.__gcNet`, src/web.rs `net_state`).
export const PAGE_STATE = `(() => {
  const el = id => document.getElementById(id);
  const shown = id => { const e = el(id); return !!e && !e.hidden; };
  let net = null;
  try { net = JSON.parse(window.__gcNet); } catch { /* the page plays no session */ }
  return {
    ready: document.readyState,
    title: document.title,
    card: shown('gc-status'),
    cardText: el('gc-card') ? el('gc-card').innerText : null,
    files: el('gc-files') ? el('gc-files').textContent : null,
    bar: el('gc-bar') ? el('gc-bar').value : null,
    keys: shown('gc-keys'),
    frames: window.__gcFrames ?? null,
    failed: window.__gcFailed === true,
    net: net && typeof net === 'object' ? { role: net.role ?? null, joined: net.joined ?? null, tick: net.tick ?? null } : null,
  };
})()`;

/// The page's line of keys is shown: nothing loads, no menu is open and the game does not begin.
export const KEYS_SHOWN = "!document.getElementById('gc-keys').hidden";

export const sleep = ms => new Promise(r => setTimeout(r, ms));

/// `text` on one line, at most `n` characters.
export const clip = (text, n) => {
  const one = String(text ?? '').replace(/\s+/g, ' ').trim();
  return one.length > n ? `${one.slice(0, n - 1)}…` : one;
};

/// What the page was doing, as a sentence for a check that ran out of time: `state` is what
/// [`PAGE_STATE`] gave (or `{ error }` when the page did not answer), `consoleLines` what it
/// said (`[{ level, text }]`).
export const pageSays = (state, consoleLines = []) => {
  if (!state || state.error) return `the page did not answer: ${state?.error ?? 'nothing was read'}`;
  const parts = [];
  if (state.failed) parts.push(`its error card is up: ${clip(state.cardText, 300) || 'no text'}`);
  else if (state.card) {
    const files = state.files && !state.cardText?.includes(state.files) ? `; ${state.files}` : '';
    const bar = Number.isFinite(state.bar) ? `, the bar at ${Math.round(state.bar * 100)} %` : '';
    parts.push(`its card is up: ${clip(state.cardText, 120)}${clip(files, 80)}${bar}`);
  } else parts.push('its card is gone');
  parts.push(state.frames === null ? 'no frame count was read (a navigation under way)' : `${state.frames} frames presented`);
  parts.push(worldDrawn(consoleLines) ? 'it said it drew the first frame of the world' : 'it did not say it drew the first frame of the world');
  parts.push(state.keys ? 'its line of keys shows (nothing loads, no menu is open)' : 'its line of keys is hidden (it loads, a menu is open or the game begins)');
  if (state.net) parts.push(`its session is ${JSON.stringify(state.net)}`);
  if (state.ready !== 'complete') parts.push(`its document is ${state.ready}`);
  const said = consoleLines.slice(-3).map(l => clip(l.text, 160));
  return `the page was ${parts.join(', ')}; the last it said: ${said.length ? said.join(' | ') : 'nothing'}`;
};

/// Calls `evaluate` with [`PAGE_STATE`] and says what the page was doing; a page that does not
/// answer is said so too.
export const pageStage = async (evaluate, consoleLines = []) =>
  pageSays(await evaluate(PAGE_STATE).catch(e => ({ error: String(e?.message ?? e) })), consoleLines);

/// Waits until `probe()` gives something true, at most `seconds`; `say()` is awaited at the
/// first miss and then every five seconds (what the page is doing), `every` is the pause
/// between two probes. Gives what the probe gave, or what it last gave (nothing) at the limit.
export const waitFor = async (probe, seconds, { say = null, every = 250 } = {}) => {
  const deadline = Date.now() + seconds * 1000;
  let found;
  let lastSaid = 0;
  for (;;) {
    found = await probe();
    if (found) return found;
    const left = deadline - Date.now();
    if (left <= 0) break;
    if (say && Date.now() - lastSaid >= 5000) { lastSaid = Date.now(); await say(); }
    await sleep(Math.min(every, left));
  }
  return found;
};

/// Waits for the world: until the page says it drew its first frame, or its error card comes,
/// or `seconds` pass. `evaluate` is the script's (one expression, one value); `consoleLines`
/// what the page said. Gives `{ drawn, failed, frames, at, ms, stage }`: `at` is the frame
/// count when the world was first seen drawn (the frames before it are the loading screen's:
/// count the world's frames from there), `ms` how long the wait took, `frames` the page's count
/// at its end, and `stage` what the page was doing, said when the world did not come.
export const waitForWorld = async ({ evaluate, consoleLines, seconds, say = null, every = 250 }) => {
  const start = Date.now();
  const deadline = start + seconds * 1000;
  let state = null;
  let lastSaid = 0;
  for (;;) {
    state = await evaluate(PAGE_FRAMES).catch(() => null);
    if (state && (state.failed || worldDrawn(consoleLines))) break;
    const left = deadline - Date.now();
    if (left <= 0) break;
    if (say && Date.now() - lastSaid >= 5000) { lastSaid = Date.now(); await say(); }
    await sleep(Math.min(every, left));
  }
  const ms = Date.now() - start;
  const drawn = !!state && worldDrawn(consoleLines);
  const stage = drawn ? '' : await pageStage(evaluate, consoleLines);
  return { drawn, failed: !!state?.failed, frames: state?.frames ?? 0, at: drawn ? state.frames : null, ms, stage };
};

/// Waits for `count` frames more than `from` (the page's own count), at most `seconds`, and
/// ends at once when the page failed (as every wait here): gives `{ ok, failed, frames, ms,
/// stage }`, the stage said when the frames did not come, from the `consoleLines` given.
export const waitForFrames = async ({ evaluate, consoleLines = [], from, count, seconds, say = null, every = 250 }) => {
  const start = Date.now();
  const deadline = start + seconds * 1000;
  const until = from + count;
  let state = null;
  let lastSaid = 0;
  for (;;) {
    state = await evaluate(PAGE_FRAMES).catch(() => null);
    if (state && (state.failed || state.frames >= until)) break;
    const left = deadline - Date.now();
    if (left <= 0) break;
    if (say && Date.now() - lastSaid >= 5000) { lastSaid = Date.now(); await say(); }
    await sleep(Math.min(every, left));
  }
  const ms = Date.now() - start;
  const ok = !!state && !state.failed && state.frames >= until;
  const stage = ok ? '' : await pageStage(evaluate, consoleLines);
  return { ok, failed: !!state?.failed, frames: state?.frames ?? from, ms, stage };
};

/// Waits for the page to say the game plays: its line of keys ([`KEYS_SHOWN`]), shown once
/// nothing loads, no menu is open and the game does not begin: what Play on a game's own start
/// menu comes to, whose loading screen is its own. Ends at once when the page failed. Gives
/// `{ shown, failed, frames, ms, stage }`.
export const waitForKeys = async ({ evaluate, consoleLines, seconds, say = null, every = 250 }) => {
  const start = Date.now();
  const deadline = start + seconds * 1000;
  let state = null;
  let lastSaid = 0;
  for (;;) {
    state = await evaluate(`({ frames: window.__gcFrames, failed: window.__gcFailed === true, keys: ${KEYS_SHOWN} })`).catch(() => null);
    if (state && (state.failed || state.keys === true)) break;
    const left = deadline - Date.now();
    if (left <= 0) break;
    if (say && Date.now() - lastSaid >= 5000) { lastSaid = Date.now(); await say(); }
    await sleep(Math.min(every, left));
  }
  const ms = Date.now() - start;
  const shown = !!state && state.keys === true;
  const stage = shown ? '' : await pageStage(evaluate, consoleLines);
  return { shown, failed: !!state?.failed, frames: state?.frames ?? 0, ms, stage };
};

/// A frame longer than this leaves ticks unsteered whatever the engine does: a page's lead
/// covers two ticks, its round trip and its frame. On a software adapter a page's frames grow
/// past it when the machine is loaded or still compiling.
export const STEER_FRAME_MS = 800;
/// When more than this share of a round was drawn in such frames, the round is not judged.
export const MOST_SLOW_SHARE = 0.25;

/// What the frames of a round of pages say (hearthward-smoke.mjs): `times` is, for each page
/// in order, its frame times (`window.__gcFrameTimes`; `null` when they could not be read),
/// `windows` the round's `[from, to]` on each page's own clock, `shots` for each page the
/// `[from, to]` of every screenshot (a frame one fell in is the screenshot's, not the game's).
/// Gives `{ verdict, why, rounds }`: `judged`; `not judged` when a page drew more than
/// [`MOST_SLOW_SHARE`] of the round in frames over [`STEER_FRAME_MS`] (the machine's, exit 2),
/// or drew just one frame in the whole window (no span to take a share of: one frame is no
/// round one can judge, and the share is 1, as the script gave it); or `no frames` when a page
/// presented no frame in the round's window, which is a failure of the script's own order (a
/// page seated long before the other, its plan run out), never "not judged": so that fault
/// cannot hide again.
export const roundFrames = (times, windows, shots) => {
  const rounds = windows.map(([from, to], i) => {
    const all = times[i];
    if (!Array.isArray(all)) return { page: i + 1, none: true, slow: 0, frames: 0, longest_ms: null, longFrames: '' };
    const inRound = all.filter(t => t >= from && t <= to);
    let slow = 0;
    let longest = 0;
    const longFrames = [];
    for (let k = 1; k < inRound.length; k++) {
      const [a, b] = [inRound[k - 1], inRound[k]];
      const took = b - a;
      const shot = (shots[i] ?? []).some(([s, e]) => s <= b && e >= a);
      if (took > STEER_FRAME_MS && !shot) {
        slow += took;
        longFrames.push(Math.round(took));
      }
      if (!shot) longest = Math.max(longest, took);
    }
    const span = inRound.length > 1 ? inRound.at(-1) - inRound[0] : 0;
    return {
      page: i + 1, none: inRound.length === 0,
      slow: span > 0 ? slow / span : 1, frames: inRound.length,
      longest_ms: longest || null, longFrames: longFrames.join(','),
    };
  });
  const said = rounds.map(r => `page ${r.page}: ${r.frames} frames, the longest ${r.longest_ms} ms${r.longFrames ? `, the long ones ${r.longFrames} ms` : ''}`).join('; ');
  const empty = rounds.filter(r => r.none);
  if (empty.length) {
    const which = empty.map(r => `page ${r.page}`).join(' and ');
    return {
      verdict: 'no frames', rounds,
      why: `the round had no frames: ${which} presented no frame between the round's beginning and its end; the script's own order failed (a page seated long before the other, its plan run out)`,
    };
  }
  const tooSlow = rounds.filter(r => r.slow > MOST_SLOW_SHARE);
  if (tooSlow.length) {
    return {
      verdict: 'not judged', rounds,
      why: `page ${tooSlow.map(r => r.page).join(', ')} drew ${tooSlow.map(r => `${Math.round(r.slow * 100)} %`).join(' and ')} of the round in frames over ${STEER_FRAME_MS} ms (the machine framed too slowly for a page to steer: ${said})`,
    };
  }
  return { verdict: 'judged', why: '', rounds };
};
