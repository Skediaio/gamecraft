// The waits of page-wait.mjs against a page of its own that answers as a browser's does: one
// frame presented each time it is asked (a software adapter's pace, in miniature), saying what
// it is told to. What is checked is what the browser checks rest on: ten frames of a loading
// screen are not the world, a failed page ends a wait at once, and a wait that runs out says
// what the page was doing.
//
//   node --test apps/gamecraft/browser-smoke/page-wait.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  FIRST_FRAME, KEYS_SHOWN, PAGE_FRAMES, PAGE_STATE, pageSays, waitFor, waitForFrames, waitForKeys, waitForWorld,
} from './page-wait.mjs';

// A page: `state` is what PAGE_STATE would read, and each ask presents a frame.
const page = (over = {}) => {
  const state = {
    ready: 'complete', title: 'GameCraft: Hearthward', card: true, cardText: 'Hearthward\n12 / 40 files in',
    files: '12 / 40 files in', bar: 0.3, keys: false, frames: 0, failed: false, net: null, ...over,
  };
  const asks = { count: 0 };
  const evaluate = async expression => {
    asks.count++;
    state.frames++;
    if (expression === PAGE_FRAMES) return { frames: state.frames, failed: state.failed };
    if (expression === PAGE_STATE) return { ...state };
    if (expression === 'window.__gcFrames') return state.frames;
    if (expression.includes(KEYS_SHOWN)) return { frames: state.frames, failed: state.failed, keys: state.keys };
    throw new Error(`the page was not asked ${expression}`);
  };
  return { state, asks, evaluate };
};
// The page says it drew the world once it presented its `at`-th frame.
const saysFirstFrameAt = (p, lines, at) => {
  const ask = p.evaluate;
  p.evaluate = async expression => {
    const answer = await ask(expression);
    if (p.state.frames >= at && !lines.length) {
      lines.push({ level: 'log', text: `${FIRST_FRAME}${p.state.frames * 2000} ms after the window started to open: model files 10 ms, the scene 500 ms (built and uploaded), drawn in 900 ms` });
    }
    return answer;
  };
};

test('ten frames of a loading screen are not the world: the wait goes on until the page says it drew its first frame', async () => {
  const p = page();
  const lines = [];
  saysFirstFrameAt(p, lines, 14);
  const w = await waitForWorld({ evaluate: p.evaluate, consoleLines: lines, seconds: 5, every: 5 });
  assert.equal(w.drawn, true, 'the world is drawn once the page says so');
  assert.equal(w.failed, false);
  assert.ok(w.at >= 14, `counted from the world's first frame: ${w.at}`);
  assert.equal(w.stage, '', 'nothing to say when the world came');
  assert.equal(lines.length, 1);
});

test('a page that presents its ten frames and says nothing of the world is not accepted', async () => {
  const p = page();
  const w = await waitForWorld({ evaluate: p.evaluate, consoleLines: [], seconds: 0.3, every: 5 });
  assert.equal(w.drawn, false);
  assert.equal(w.at, null);
  assert.ok(w.frames >= 10, `${w.frames} frames came, and the wait went on`);
  assert.match(w.stage, /did not say it drew the first frame of the world/);
});

test('a page that failed ends the wait at once, and its card is said', async () => {
  const p = page();
  const ask = p.evaluate;
  p.evaluate = async expression => {
    const answer = await ask(expression);
    p.state.failed = true;
    p.state.cardText = 'GameCraft needs WebGPU, and this browser does not offer it\nThis browser has no WebGPU (navigator.gpu is missing).';
    return answer;
  };
  const w = await waitForWorld({ evaluate: p.evaluate, consoleLines: [], seconds: 30, every: 250 });
  assert.equal(w.failed, true);
  assert.equal(w.drawn, false);
  assert.ok(w.ms < 2000, `at once: ${w.ms} ms`);
  assert.match(w.stage, /its error card is up: GameCraft needs WebGPU/);
  assert.ok(p.asks.count <= 3, `${p.asks.count} asks`);
});

test('a wait that runs out says what the page was doing: its card, its files, its bar, its keys and the last it said', async () => {
  const p = page({ card: false, cardText: null, keys: false });
  const lines = [{ level: 'log', text: 'The page joins the session at ws://127.0.0.1:9000 once its frames run steady' },
    { level: 'log', text: 'GameCraft: following `Keeper`' }];
  const w = await waitForWorld({ evaluate: p.evaluate, consoleLines: lines, seconds: 0.1, every: 5 });
  assert.equal(w.drawn, false);
  assert.match(w.stage, /^the page was its card is gone, \d+ frames presented, it did not say it drew the first frame of the world, its line of keys is hidden/);
  assert.match(w.stage, /the last it said: The page joins the session .* \| GameCraft: following `Keeper`$/);
  const card = page();
  const withCard = await waitForWorld({ evaluate: card.evaluate, consoleLines: [], seconds: 0.1, every: 5 });
  assert.match(withCard.stage, /the page was its card is up: Hearthward 12 \/ 40 files in, the bar at 30 %/);
  assert.equal(pageSays({ error: 'the page went away' }), 'the page did not answer: the page went away');
});

test("the world's frames are counted from its first frame", async () => {
  const p = page();
  const w = await waitForFrames({ evaluate: p.evaluate, from: 40, count: 5, seconds: 5, every: 5 });
  assert.equal(w.ok, true);
  assert.ok(w.frames >= 45, `${w.frames}`);
  const none = await waitForFrames({ evaluate: async () => { throw new Error('no answer'); }, from: 0, count: 5, seconds: 0.1, every: 5 });
  assert.equal(none.ok, false);
  assert.equal(none.frames, 0, 'the count it started from');
});

test('a page that fails while its frames are waited for ends that wait at once too, and its card is said', async () => {
  const p = page({ card: false, cardText: null });
  const ask = p.evaluate;
  p.evaluate = async expression => {
    const answer = await ask(expression);
    p.state.failed = true;
    p.state.card = true;
    p.state.cardText = 'GameCraft: the render device was lost\nThe adapter is gone; the page is done.';
    return answer;
  };
  const w = await waitForFrames({ evaluate: p.evaluate, from: 0, count: 5, seconds: 30, every: 250 });
  assert.equal(w.ok, false, 'five frames never came');
  assert.equal(w.failed, true, 'the wait saw the failure');
  assert.ok(w.ms < 2000, `at once: ${w.ms} ms`);
  assert.match(w.stage, /its error card is up: GameCraft: the render device was lost/);
  assert.ok(p.asks.count <= 3, `${p.asks.count} asks`);
});

test("a frames wait that runs out says what the page said, with the lines it was given", async () => {
  const p = page({ card: false, cardText: null, keys: false });
  const lines = [{ level: 'log', text: `${FIRST_FRAME}1200 ms after the window started to open: drawn in 900 ms` },
    { level: 'log', text: 'GameCraft: the pause menu is open' }];
  const w = await waitForFrames({ evaluate: p.evaluate, consoleLines: lines, from: 1000, count: 5, seconds: 0.1, every: 5 });
  assert.equal(w.ok, false);
  assert.match(w.stage, /it said it drew the first frame of the world/, 'the world is drawn: the lines say so');
  assert.doesNotMatch(w.stage, /did not say it drew the first frame/, 'and not the opposite');
  assert.match(w.stage, /the last it said: .*the pause menu is open$/);
  // Without the lines, as a menu's wait may be called: the sentence is the page's own, not a guess.
  const bare = await waitForFrames({ evaluate: p.evaluate, from: 1000, count: 5, seconds: 0.1, every: 5 });
  assert.match(bare.stage, /it did not say it drew the first frame of the world/);
});

test("Play on a game's own start menu: the wait is for the page's line of keys, and says what the page did without it", async () => {
  const p = page({ card: false, cardText: null });
  const ask = p.evaluate;
  let asks = 0;
  p.evaluate = async expression => {
    const answer = await ask(expression);
    if (++asks >= 4) p.state.keys = true;
    return answer;
  };
  const w = await waitForKeys({ evaluate: p.evaluate, consoleLines: [], seconds: 5, every: 5 });
  assert.equal(w.shown, true);
  assert.equal(w.failed, false);
  assert.ok(w.ms < 2000, `${w.ms} ms`);
  const never = page({ card: false, cardText: null, keys: false });
  const n = await waitForKeys({ evaluate: never.evaluate, consoleLines: [], seconds: 0.1, every: 5 });
  assert.equal(n.shown, false);
  assert.match(n.stage, /its line of keys is hidden \(it loads, a menu is open or the game begins\)/);
});

test('waitFor says what the page does at its first miss and every five seconds, and gives what the probe found', async () => {
  let said = 0;
  let probes = 0;
  const found = await waitFor(async () => (++probes === 6 ? 'there' : null), 5, { every: 5, say: async () => { said++; } });
  assert.equal(found, 'there');
  assert.equal(said, 1, 'said at the first miss; the six probes take far less than five seconds');
  const late = await waitFor(async () => null, 0.05, { every: 5 });
  assert.equal(late, null, 'at the limit: what the probe last gave, which is nothing');
});
