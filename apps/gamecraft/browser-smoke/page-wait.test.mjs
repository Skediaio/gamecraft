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
  FIRST_FRAME, KEYS_SHOWN, PAGE_FRAMES, PAGE_STATE, pageSays, roundFrames, waitFor, waitForFrames, waitForKeys, waitForWorld,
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

test("two pages' frames over a round: judged, not judged when too slow, and a failure when a page drew none", () => {
  // A second a frame, 40 frames over 40 s: every frame too long to steer in.
  const slow = Array.from({ length: 41 }, (_, k) => 1000 + k * 1000);
  // Twenty frames a second, the same round.
  const quick = Array.from({ length: 801 }, (_, k) => 1000 + k * 50);
  const round = [[1000, 41_000], [1000, 41_000]];
  const none0 = [[], []];   // no screenshot on either page
  const tooSlow = roundFrames([slow, quick], round, none0);
  assert.equal(tooSlow.verdict, 'not judged');
  // The script's own sentence, as it wrote it before the measurement moved here.
  const folded = tooSlow.why.replace(/the long ones [\d,]+ ms/, 'the long ones <40> ms');
  assert.equal(folded, 'page 1 drew 100 % of the round in frames over 800 ms (the machine framed too slowly for a page to steer: page 1: 41 frames, the longest 1000 ms, the long ones <40> ms; page 2: 801 frames, the longest 50 ms)');
  assert.equal(tooSlow.rounds[0].slow, 1, 'every gap of the slow page is over 800 ms');
  assert.equal(tooSlow.rounds[1].slow, 0, 'none of the quick page');
  // A frame a screenshot fell in is the screenshot's: its gap is left out of both counts. A gap
  // from a to b is the screenshot's when the two overlap, so the screenshot of 1500 to 9500
  // holds the slow page's gaps that start at 1000, 2000, ... 9000 (nine) and the quick page's
  // that start from 1000 up to 9450 (170): the share is taken over the whole span, as before.
  const shots = [[1500, 9500]];
  const withShot = roundFrames([slow, quick], round, [shots, shots]);
  assert.equal(withShot.verdict, 'not judged', withShot.why);
  assert.equal(withShot.rounds[0].frames, 41, 'every frame in the window is counted');
  assert.equal(withShot.rounds[0].longFrames.split(',').length, 31, 'the nine gaps of the screenshot are not among the long ones');
  assert.ok(withShot.rounds[0].longFrames.split(',').every(ms => ms === '1000'), 'what stays is a slow gap');
  assert.equal(withShot.rounds[1].longFrames, '', 'the quick page has no long gap');
  // A quick round with one screenshot: judged, the screenshot's long gap not held against it.
  const quickShot = roundFrames([quick, quick], round, [shots, shots]);
  assert.equal(quickShot.verdict, 'judged', quickShot.why);
  // A page that presented no frame in the round's window: the script's own order failed.
  // The quiet run of 2026-12-28: the plans failed seven seconds in, and page 1's window held
  // no frame, while page 2, seated long after it, drew its own.
  const drawing = Array.from({ length: 15 }, (_, k) => 200_000 + k * 500);
  const none = roundFrames([[], drawing], [[200_000, 207_000], [200_000, 207_000]], none0);
  assert.equal(none.verdict, 'no frames');
  assert.match(none.why, /^the round had no frames: page 1 presented no frame between the round's beginning and its end; the script's own order failed \(a page seated long before the other, its plan run out\)$/);
  assert.equal(none.rounds[1].frames, 15, 'page 2 drew; it is not named');
  // A page whose frame times could not be read is the same failure.
  const unread = roundFrames([null, quick], round, none0);
  assert.equal(unread.verdict, 'no frames');
  assert.match(unread.why, /^the round had no frames: page 1 presented no frame .*; the script's own order failed/);
  // Both pages empty: both are named.
  const both = roundFrames([[], []], round, none0);
  assert.match(both.why, /^the round had no frames: page 1 and page 2 presented no frame/);
  // A page with exactly one frame in the window: there is no span to take a share of, and one
  // frame in a whole round is no round one can judge. Not judged, as the script gave it before
  // the measurement moved here (review 3).
  const one = roundFrames([[30_000], quick], round, none0);
  assert.equal(one.verdict, 'not judged', one.why);
  assert.match(one.why, /^page 1 drew 100 % of the round in frames over 800 ms .*page 1: 1 frames, the longest null ms; page 2: 801 frames, the longest 50 ms\)$/);
  assert.equal(one.rounds[0].slow, 1);
  // A frame a page drew before the round began, or after it ended, is not in it: its round is
  // the window's, so here three frames of 100 ms, the other four its own business.
  const late = roundFrames([[500, 1000, 30_000, 30_100, 30_200, 41_000, 60_000], quick], [[30_000, 30_200], [1000, 41_000]], none0);
  assert.equal(late.verdict, 'judged', late.why);
  assert.equal(late.rounds[0].frames, 3, `${late.rounds[0].frames}`);
  assert.equal(late.rounds[0].longest_ms, 100, 'the gaps inside the window');
});
