#!/usr/bin/env python3
"""Mirror Garden: the rules as one source, the level generator and the board builder.

The rules of the game are the Rhai scripts of the world document. This file writes them from the
same formulas, so the Python here is the twin of the scripts there: `Level` grows a level
with the same draws as they do, `Level.moves` plays it, and `build` writes `build.json`
(the commands the CLI turns into `world.gamecraft`). Run from anywhere:

    python3 examples/mirror-garden/tools/garden.py

It rewrites `build.json`, `playthrough.json` (three levels won) and `first-move.json`, and
refuses to write a script longer than the engine takes (2000 characters).
"""

import json
import math
import re
import pathlib
import sys

HERE = pathlib.Path(__file__).resolve().parent.parent

# The board: a hexagon of radius 4 cells, pointy-top, 61 cells. A cell is one number:
# (q + 5) * 11 + r + 5 on the axial grid `q` east, `r` south-east; every neighbour of a cell
# has a number too, and its variable says -1 when it is off the board. A side is 0 east, 1
# south-east, 2 south-west, 3 west, 4 north-west, 5 north-east: clockwise on the screen.
RADIUS = 4
MOD = 2147483647
MUL = 48271
DQ = (1, 0, -1, -1, 0, 1)
DR = (0, 1, 1, 0, -1, -1)
SQRT3 = math.sqrt(3.0)


def qr(i):
    return (i // 11 - 5, i % 11 - 5)


def on_board(q, r):
    return abs(q) <= RADIUS and abs(r) <= RADIUS and abs(q + r) <= RADIUS


def ring(q, r):
    return max(abs(q), abs(r), abs(q + r))


def index(q, r):
    return (q + 5) * 11 + r + 5


VALID = [index(q, r) for q in range(-4, 5) for r in range(-4, 5) if on_board(q, r)]
RIM = [i for i in VALID if ring(*qr(i)) == RADIUS]


def neighbour(i, d):
    q, r = qr(i)
    q += DQ[d]
    r += DR[d]
    return index(q, r) if on_board(q, r) else -1


def cell_xz(i):
    q, r = qr(i)
    return (SQRT3 * (q + r / 2), 1.5 * r)


def yaw(x, z):
    """The Y rotation in degrees that turns local +Z (or a box's long axis) towards (x, z)."""
    return math.degrees(math.atan2(x, z))


# What a cell holds, in its code: an empty cell is 0 and one off the board -1. The last two
# digits name the kind (1 mirror, 2 prism, 3 crystal, 4 emitter) and its orientation or side;
# the hundreds name the pool piece: mirror n is 100 n, prism n is 100 (n + 8), crystal q is
# 100 (q + 1). An emitter's code is 40 + its side.
RED, GREEN, BLUE = 1, 2, 4
# The code of a cell a ray passed straight through: nothing may be placed there any more,
# so the solved board replays the light the generator grew.
PATH = 5


def kind_o(code):
    return (code % 100) // 10, code % 10


def mirror(n, corner):
    """The code of mirror n; like a crystal's and a prism's, its number starts at 1."""
    return 100 * n + 10 + corner


def prism(n, stem):
    return 100 * (n + 8) + 20 + stem


def crystal(q, want):
    """The code of crystal q: its last digit is the colour it asks for."""
    return 100 * (q + 1) + 30 + want


def piece_of(code):
    """The pool piece of a mirror, a prism or a crystal: 0..7, 0..2 or 0..4. The generator
    numbers all three from 1; the pool's names start at 0."""
    n = code // 100
    return n - 8 if kind_o(code)[0] == 2 else n - 1

# The Park-Miller draw the scripts make: whole numbers, the same natively and as wasm.
def draw(rng):
    return (rng * MUL) % MOD


class Params:
    def __init__(self, level):
        lv = max(1, level)
        self.emitters = 2 if lv == 1 else 3
        self.prisms = 0 if lv == 1 else min(lv - 1, 2)
        self.mirrors = min(2 + 2 * lv, 8)
        self.maxlen = min(4 + lv, 7)


class Level:
    """A level as the scripts grow it: the emitters, the pieces, the crystals and the turns."""

    def __init__(self, seed, level):
        self.level = level
        self.p = Params(level)
        self.rng = ((seed + level) * MUL) % MOD
        self.cells = {i: -1 for i in range(121)}
        for i in VALID:
            self.cells[i] = 0
        self.want = {i: 0 for i in VALID}
        self.emitters = []
        self.crystals = []
        self.turnable = []
        self.solution = {}
        self.tries = 0
        self.cut = False
        # A level whose light is too long to trace (or opens lit twice over) is grown again,
        # from where the generator's numbers stand: at most three times, as the scripts do.
        self.regen = 0
        while True:
            self.cells = {i: -1 for i in range(121)}
            for i in VALID:
                self.cells[i] = 0
            self.want = {i: 0 for i in VALID}
            self.emitters = []
            self.crystals = []
            self.turnable = []
            self.solution = {}
            self.tries = 0
            self._emitters()
            self._grow()
            self._scramble()
            if not (self.cut or self.trivial) or self.regen >= 3:
                break
            self.regen += 1

    def _draw(self):
        self.rng = draw(self.rng)
        return self.rng

    def _emitters(self):
        used = []
        for j in range(self.p.emitters):
            ix = self._draw() % 24
            u = self._draw()
            while RIM[ix] in used:
                ix = (ix + 1) % len(RIM)
            cell = RIM[ix]
            used.append(cell)
            q, r = qr(cell)
            inward = [
                d for d in range(6) if ring(q + DQ[d], r + DR[d]) <= RADIUS - 1
            ]
            d = inward[u % len(inward)]
            self.emitters.append((cell, d, 1 << j))
            self.cells[cell] = 40 + d

    def _walk(self, stack):
        """One ray of the growth: every cell it is the first to reach is one draw."""
        p = self.p
        counts = self.counts
        branches = self.branches
        # A ray can circle for ever through pieces that existed before it: at most 40 hops.
        hops = 40
        while stack and hops > 0:
            hops -= 1
            c0, d, colour, length = stack.pop()
            length += 1
            q, r = qr(c0)
            q += DQ[d]
            r += DR[d]
            j = index(q, r)
            code = self.cells[j]
            if code < 0:
                continue
            s = (d + 3) % 6
            kind, o = kind_o(code)
            goes_on = True
            if kind == 4:
                goes_on = False
            elif kind == 3:
                self.want[j] |= colour
                self.cells[j] = code - o + (o | colour)
                goes_on = False
            elif kind == 1:
                if s == o:
                    d = (o + 1) % 6
                elif s == (o + 1) % 6:
                    d = o
            elif kind == 2:
                if s == o:
                    # The scripts keep a ray's stack in an integer of three frames.
                    if len(stack) < 3:
                        stack.append((j, (o + 2) % 6, colour, length))
                    d = (o + 4) % 6
                else:
                    d = o
            elif code == 0:
                # The first ray here decides what the cell becomes; a later one passes.
                self.cells[j] = PATH
                u = self._draw()
                a = u % 10
                end = False
                if (
                    self.cells[index(q + DQ[d], r + DR[d])] < 0
                    or length >= p.maxlen
                ):
                    end = True
                elif a < 2:
                    end = length >= 2
                elif counts["mirror"] == 0 or (a < 5 and counts["mirror"] < p.mirrors):
                    t = (u // 10) % 2
                    counts["mirror"] += 1
                    d = (s + 1 + 4 * t) % 6
                    self.cells[j] = mirror(counts["mirror"], (s + 5 * t) % 6)
                elif a == 5 and counts["prism"] < p.prisms and len(branches) < 2:
                    counts["prism"] += 1
                    self.cells[j] = prism(counts["prism"], s)
                    branches.append((j, (s + 4) % 6, colour, length))
                    d = (s + 2) % 6
                if end:
                    goes_on = False
                    counts["crystal"] += 1
                    self.cells[j] = crystal(counts["crystal"] - 1, colour)
                    self.want[j] = colour
                    self.crystals.append(j)
            if goes_on and len(stack) < 3:
                stack.append((j, d, colour, length))

    def _grow(self):
        self.counts = {"mirror": 0, "prism": 0, "crystal": 0}
        self.branches = []
        for emitter, first, colour in self.emitters:
            self._walk([(emitter, first, colour, 0)])
        # The branches a prism split off grow in a script of their own, after the three rays,
        # each in turn as the scripts read them: a prism a branch places splits off one more.
        n = 0
        while n < len(self.branches):
            self._walk([self.branches[n]])
            n += 1

    def _scramble(self):
        for i in VALID:
            if kind_o(self.cells[i])[0] in (1, 2):
                u = self._draw()
                code = self.cells[i]
                self.solution[i] = code % 10
                self.cells[i] = code - code % 10 + (code % 10 + u % 5 + 1) % 6
                self.turnable.append(i)
        # A level that is lit as it opens is turned, every piece one step, twice at most;
        # still lit then, it is grown again (`__init__`).
        while self.won() and self.tries < 2 and self.turnable:
            for i in self.turnable:
                code = self.cells[i]
                self.cells[i] = code - code % 10 + (code % 10 + 1) % 6
            self.tries += 1
        self.trivial = self.won()

    def trace(self, cells=None):
        """The light of a board: `{cell: colour lit}`, as the scripts trace it."""
        cells = self.cells if cells is None else cells
        stamps = {}
        lit = {}
        steps = 54
        self.cut = False
        for emitter, first, colour in self.emitters:
            stack = [(emitter, first, colour)]
            n = steps
            while stack and n > 0:
                n -= 1
                c0, d, colour = stack.pop()
                q, r = qr(c0)
                j = index(q + DQ[d], r + DR[d])
                if cells[j] < 0:
                    continue
                s = (d + 3) % 6
                old = stamps.get((j, s), 0)
                if old | colour == old:
                    continue
                stamps[(j, s)] = old | colour
                kind, o = kind_o(cells[j])
                if kind == 3:
                    lit[j] = lit.get(j, 0) | colour
                    continue
                if kind == 4:
                    continue
                if kind == 1:
                    if s == o:
                        d = (o + 1) % 6
                    elif s == (o + 1) % 6:
                        d = o
                elif kind == 2:
                    if s == o:
                        # Four frames of thirteen bits at most, as the scripts' integer holds.
                        if len(stack) < 4:
                            stack.append((j, (o + 2) % 6, colour))
                        d = (o + 4) % 6
                    else:
                        d = o
                if len(stack) < 4:
                    stack.append((j, d, colour))
            if n == 0:
                self.cut = True
        return lit

    def won(self, cells=None):
        lit = self.trace(cells)
        return bool(self.crystals) and all(
            lit.get(c, 0) == self.want[c] for c in self.crystals
        )

    def moves(self):
        """The presses that solve the level: select each piece, turn it to its solution."""
        out = []
        sel = 0
        for n, i in enumerate(self.turnable):
            out += ["select_next"] * ((n - sel) % len(self.turnable))
            sel = n
            need = (self.solution[i] - self.cells[i] % 10) % 6
            back = (6 - need) % 6
            out += ["turn_cw"] * need if need <= back else ["turn_ccw"] * back
        return out


TURNS = "let MY = @MY@; let PY = @PY@;"


def fill(template, **fields):
    out = template
    values = dict(fields)
    values.update(TURNS=TURNS)
    for key, value in values.items():
        out = out.replace("@%s@" % key, value)
    for key, value in (("DQDR", DQDR), ("MY", MY), ("PY", PY), ("HEXG", HEXG), ("TURNS", TURNS)):
        out = out.replace("@%s@" % key, value)
    assert "@" not in out, template
    return out


def js(value):
    return json.dumps(value, separators=(",", ":"))


DQDR = "let DQ = [1, 0, -1, -1, 0, 1]; let DR = [0, 1, 1, 0, -1, -1];"


def pos(expr_q, expr_r, y=0.2):
    return "[1.7320508 * (%s + (%s) * 0.5), %s, 1.5 * (%s)]" % (expr_q, expr_r, y, expr_r)


def pos_i(y=0.2):
    """The position of the cell `i`."""
    return pos("i / 11 - 5", "i % 11 - 5", y)



UNIT = [(math.cos(math.radians(60 * d)), math.sin(math.radians(60 * d))) for d in range(6)]
# A mirror of corner k (between sides k and k+1) shows its face to that corner: local -Z.
MIRROR_YAW = []
for k in range(6):
    cx = UNIT[k][0] + UNIT[(k + 1) % 6][0]
    cz = UNIT[k][1] + UNIT[(k + 1) % 6][1]
    MIRROR_YAW.append(round(math.degrees(math.atan2(-cx, -cz)), 4))
# A prism whose stem is side o points its apex (local +X) that way.
PRISM_YAW = [round(math.degrees(math.atan2(-math.sin(math.radians(60 * o)), math.cos(math.radians(60 * o)))), 4) for o in range(6)]
EMITTER_YAW = [round(math.degrees(math.atan2(u[0], u[1])), 4) for u in UNIT]
MY = js(MIRROR_YAW)
PY = js(PRISM_YAW)


def hexagon(radius):
    return [
        [round(radius * math.cos(math.radians(30 + 60 * k)), 4),
         round(radius * math.sin(math.radians(30 + 60 * k)), 4)]
        for k in range(6)
    ]


HEXG = js(hexagon(0.3))
MIRROR_OUTLINE = js([[-0.5, 0.0], [0.5, 0.0], [0.5, 0.1], [0.0, 0.18], [-0.5, 0.1]])
PRISM_OUTLINE = js([[0.72, 0.0], [-0.34, 0.62], [-0.34, -0.62]])


def rhai_array(values):
    return js(values)


# The board's edges, each once: a cell and its first three sides. `e` is the number the
# scripts know an edge by (the cell times six plus the side).
EDGES = [(c, s, neighbour(c, s)) for c in VALID for s in range(3) if neighbour(c, s) >= 0]
EDGE_VARS = [c * 6 + s for c, s, _ in EDGES]
# A script's own copy of what it writes on the board: one array of 61 slots, a cell's slot
# being `SR[column] + row - SO[column]` (the board's columns hold 5, 6, 7, 8, 9, 8, 7, 6, 5
# cells).
# A literal holds at most 64 items in the engine's Rhai, and a nested one counts every item.
COLUMN_FIRST = [0] * 9
n = 0
for q in range(-4, 5):
    COLUMN_FIRST[q + 4] = n
    n += sum(ring(q, r) <= RADIUS for r in range(-4, 5))
# A column's lowest row, counted from the board's lowest (r = -4).
COLUMN_RMIN4 = [max(-4, -4 - q) + 4 for q in range(-4, 5)]
assert n == len(VALID) == 61
SR = rhai_array(COLUMN_FIRST)
SO = rhai_array(COLUMN_RMIN4)
Z61 = "[" + ",".join(["0"] * 61) + "]"
SLOT = "SR[j / 11 - 1] + j % 11 - 1 - SO[j / 11 - 1]"


# A script's commands apply only once it ends, so it keeps its own copy of what it changes:
# `V` the cells it wrote (0 for untouched), `w` the generator's numbers. A ray's stack is an
# integer of 16-bit frames (cell, direction, colour, length), three at most.
GROWTH = R"""let v = whole(variable("ct"));
  let z = whole(variable("cps"));
  let w = whole(variable("rng"));
  let V = @Z61@;
  let SR = @SR@;
  let SO = @SO@;
  let F = 1 << 48;
  let M = v % 16;
  let P = (v / 16) % 16;
  let K = v / 256;
  let A = z % 16;
  let B = (z / 16) % 16;
  let T = z / 256;
  @DQDR@
  let BR = @BRINIT@;
  @OPEN@
    let st = @STACK@;
    let n = 40;
    while st > 0 && n > 0 {
      n -= 1;
      let f = st % 65536;
      st = st / 65536;
      let L = f / 8192 + 1;
      let C = (f / 1024) % 8;
      let d = (f / 128) % 8;
      let c = f % 128;
      let j = (c / 11 + DQ[d]) * 11 + c % 11 + DR[d];
      let y = @SLOT@;
      let x = V[y];
      if x == 0 { x = whole(variable("c" + text(j))); }
      if x < 0 { continue; }
      let s = (d + 3) % 6;
      let k = (x % 100) / 10;
      let o = x % 10;
      if k == 4 { continue; }
      if k == 3 {
        if (o | C) != o { x = x - o + (o | C); V[y] = x; emit("var.set", #{name: "c" + text(j), value: x}); }
        continue;
      }
      if k == 1 {
        if s == o { d = (o + 1) % 6; } else if s == (o + 1) % 6 { d = o; }
      } else if k == 2 {
        if s == o { if st < F { st = st * 65536 + (j + 128 * ((o + 2) % 6 + 8 * (C + 8 * L))); } d = (o + 4) % 6; }
        else { d = o; }
      }
      if x == 0 {
        w = w * 48271 % 2147483647;
        let a = w % 10;
        let X = whole(variable("c" + text(j + 11 * DQ[d] + DR[d]))) < 0 || L >= T || a < 2 && L >= 2;
        if X {
          K += 1;
          x = 100 * K + 30 + C;
        } else if a > 1 && (M == 0 || (a < 5 && M < A)) {
          let t = (w / 10) % 2;
          M += 1;
          d = (s + 1 + 4 * t) % 6;
          x = 100 * M + 10 + (s + 5 * t) % 6;
        } else if a == 5 && P < B {
          P += 1;
          x = 100 * (P + 8) + 20 + s;
          BR[P - 1] = j + 128 * ((s + 4) % 6 + 8 * (C + 8 * L));
          emit("var.set", #{name: "br" + text(P - 1), value: BR[P - 1]});
          d = (s + 2) % 6;
        } else { x = 5; }
        V[y] = x;
        emit("var.set", #{name: "c" + text(j), value: x});
        if (x % 100) / 10 == 3 { continue; }
      }
      if st < F { st = st * 65536 + (j + 128 * (d + 8 * (C + 8 * L))); }
    }
  @CLOSE@
  emit("var.set", #{name: "ct", value: M + 16 * P + 256 * K});
  emit("var.set", #{name: "rng", value: w});
  emit("var.set", #{name: "@NEXT@", value: @NEXT_VALUE@});
  @TAIL@

"""

# A ray on the stack is 13 bits: its cell (7), its direction (3) and its colour (3), four frames
# at most. The light that entered a cell is one variable: the trace it was lit in (`tc` counts
# the traces of a level) and, in three bits a side, the colours that entered through each of its
# six sides. A script keeps its own copy of the stamps (`V`) and of the crystals' light (`L`),
# and adds to what the traces of the same round already wrote into a crystal's light (`l`).
TRACE = R"""if variable("@FLAG@") == 1 {
  emit("var.set", #{name: "@FLAG@", value: 0});
  @CUT@
  let t = @TC@;
  @TCSET@
  @DQDR@
  let V = @Z61@;
  let SR = @SR@;
  let SO = @SO@;
  let Q = [1,8,64,512,4096,32768];
  let F = 1 << 52;
  let L = [0,0,0,0,0,0,0,0];
  let mk = whole(variable("em@E@"));
  let st = whole(variable("es@E@"));
  let n = 54;
  while st > 0 && n > 0 {
    n -= 1;
    let f = st % 8192;
    st = st / 8192;
    let col = f / 1024;
    let d = (f / 128) % 8;
    let c0 = f % 128;
    let j = (c0 / 11 + DQ[d]) * 11 + c0 % 11 + DR[d];
    let x = whole(variable("c" + text(j)));
    if x < 0 { continue; }
    let s = (d + 3) % 6;
    let y = @SLOT@;
    let v = V[y];
    if v == 0 { v = whole(variable("s" + text(j))); }
    let b = Q[s];
    if v / 262144 != t { v = 0; }
    let cur = (v / b) % 8;
    if (cur | col) == cur { continue; }
    v = t * 262144 + v % 262144 - cur * b + (cur | col) * b;
    V[y] = v;
    mk = mk | (1 << y);
    emit("var.set", #{name: "s" + text(j), value: v});
    let k = (x % 100) / 10;
    let o = x % 10;
    if k == 3 {
      let b = (x / 100) % 10 - 1;
      let y = whole(variable("l" + text(j)));
      if y / 8 != t { y = 0; }
      let ll = L[b] | y % 8;
      if (ll | col) != ll { L[b] = ll | col; emit("var.set", #{name: "l" + text(j), value: t * 8 + (ll | col)}); }
      continue;
    }
    if k == 4 { continue; }
    if k == 1 {
      if s == o { d = (o + 1) % 6; } else if s == (o + 1) % 6 { d = o; }
    } else if k == 2 {
      if s == o { if st < F { st = st * 8192 + (j + 128 * ((o + 2) % 6 + 8 * col)); } d = (o + 4) % 6; }
      else { d = o; }
    }
    if st < F { st = st * 8192 + (j + 128 * (d + 8 * col)); }
  }
  if n == 0 { emit("var.set", #{name: "cut", value: 1}); }
  emit("var.set", #{name: "msk@E@", value: mk});
  @NEXT@
}
"""

# Every draw script listens to the one flag `dr` and runs beside the others, in the order of
# their ids. Each owns five cells (a run of slots): it reads a cell only when that cell was
# touched by this trace or by the one before (`pv`, the run of slots it touched last time; a
# cell lit both times may carry other edges now), so a pass costs what the light is, not what
# the board is. While a level is being built (`wp`) the same pass hides the light of the level
# before instead and forgets it (`pv`).
DRAW_GROUPS = 13
DRAW_CELLS = 5
DRAW = R"""  let t = whole(variable("tc"));
  let Q = [1,8,64,512,4096,32768];
  let L = @CELLS@;
  let n = ((whole(variable("msk0")) | whole(variable("msk1")) | whole(variable("msk2"))) >> @BASE@) & @MASK@;
  let p = whole(variable("pv@K@"));
  if whole(variable("wp")) == 1 {
    for k in 0..@COUNT@ {
      if ((p >> k) & 1) == 1 {
        for s in 0..3 {
          let e = L[k * 4] * 3 + s;
          if L[k * 4 + s + 1] >= 0 {
            let o = whole(variable("y" + text(e)));
            if o != 0 {
              let b = "b" + text(L[k * 4]) + "_" + text(s);
              if o % 2 == 1 { emit("entity.set", #{id: b + "r", visible: false}); }
              if (o / 2) % 2 == 1 { emit("entity.set", #{id: b + "g", visible: false}); }
              if o / 4 == 1 { emit("entity.set", #{id: b + "b", visible: false}); }
              emit("var.set", #{name: "y" + text(e), value: 0});
            }
          }
        }
      }
    }
    @LAST@
    emit("var.set", #{name: "pv@K@", value: 0});
  } else {
  let g = n | p;
  for k in 0..@COUNT@ {
    if ((g >> k) & 1) == 1 {
      let c = L[k * 4];
      let v = whole(variable("s" + text(c)));
      if v / 262144 != t { v = 0; }
      for s in 0..3 {
        let m = L[k * 4 + s + 1];
        if m >= 0 {
          let u = whole(variable("s" + text(m)));
          let a = (v / Q[s]) % 8;
          if u / 262144 == t { a = a | ((u / Q[s + 3]) % 8); }
          let e = c * 3 + s;
          let o = whole(variable("y" + text(e)));
          if a != o {
            let b = "b" + text(c) + "_" + text(s);
            if a % 2 != o % 2 { emit("entity.set", #{id: b + "r", visible: a % 2 == 1}); }
            if (a / 2) % 2 != (o / 2) % 2 { emit("entity.set", #{id: b + "g", visible: (a / 2) % 2 == 1}); }
            if a / 4 != o / 4 { emit("entity.set", #{id: b + "b", visible: a / 4 == 1}); }
            emit("var.set", #{name: "y" + text(e), value: a});
          }
        }
      }
    }
  }
  emit("var.set", #{name: "pv@K@", value: n});
  }
"""


def scripts():
    """The rules of the game: `{id: (when, source)}`, every script within the engine's limit."""
    valid = rhai_array(VALID)
    rim = rhai_array(RIM)
    out = {}
    tables = {"SR": SR, "SO": SO, "Z61": Z61, "SLOT": SLOT}

    out["gen0"] = ("var:do_gen", fill(R"""if variable("do_gen") == 1 {
  emit("var.set", #{name: "do_gen", value: 0});
  emit("var.set", #{name: "gen", value: variable("gen") + 1});
  if whole(variable("regen")) == 0 {
    emit("var.set", #{name: "rng", value: (whole(variable("seed")) + whole(variable("level"))) * 48271 % 2147483647});
  }
  emit("var.set", #{name: "es0", value: 0});
  emit("var.set", #{name: "es1", value: 0});
  emit("var.set", #{name: "es2", value: 0});
  let lv = whole(variable("level"));
  emit("var.set", #{name: "cps", value: min(2 + 2 * lv, 8) + 16 * min(lv - 1, 2) + 256 * min(4 + lv, 7)});
  emit("var.set", #{name: "ct", value: 0});
  emit("var.set", #{name: "tries", value: 0});
  emit("var.set", #{name: "building", value: 1});
  emit("var.set", #{name: "solved", value: 0});
  emit("var.set", #{name: "moves", value: 0});
  emit("objective.set", #{id: "light", status: "open"});
  emit("var.set", #{name: "br0", value: 0});
  emit("var.set", #{name: "br1", value: 0});
  // The light of the level before is hidden once the level is grown (`wp`), in proportion to
  // what was lit; the level's own light is drawn on the tick that places its pieces.
  emit("var.set", #{name: "wp", value: 1});
  emit("var.set", #{name: "gc", value: 1});
}"""))

    out["gc"] = ("var:gc", fill(R"""if variable("gc") == 1 {
  emit("var.set", #{name: "gc", value: 0});
  for i in @VALID@ { emit("var.set", #{name: "c" + text(i), value: 0}); }
  emit("var.set", #{name: "gh0", value: 1});
}""", VALID=valid))

    # Hiding the pool takes 50 commands: three scripts, each with a third of the names.
    names = (
        [f"m{i}" for i in range(8)]
        + [f"p{i}" for i in range(3)]
        + [f"k{i}{s}" for i in range(5) for s in ("", "wr", "wg", "wb", "lr", "lg", "lb")]
        + [f"e{i}" for i in range(3)]
        + ["cursor"]
    )
    for n in range(3):
        nxt = f"gh{n + 1}" if n < 2 else "gp"
        out[f"gh{n}"] = (f"var:gh{n}", fill(R"""if variable("@FLAG@") == 1 {
  emit("var.set", #{name: "@FLAG@", value: 0});
  for e in @POOL@ { emit("entity.set", #{id: e, visible: false}); }
  emit("var.set", #{name: "@NEXT@", value: 1});
}""", FLAG=f"gh{n}", POOL=rhai_array(names[n::3]), NEXT=nxt))

    out["gp"] = ("var:gp", fill(R"""if variable("gp") == 1 {
  emit("var.set", #{name: "gp", value: 0});
  @DQDR@
  let RIM = @RIM@;
  let SR = @SR@;
  let SO = @SO@;
  let COLS = [[0.95, 0.12, 0.08], [0.1, 0.9, 0.15], [0.15, 0.35, 1.0]];
  let YAW = @EY@;
  let ne = 3;
  if whole(variable("level")) == 1 { ne = 2; }
  let used = [-1, -1, -1];
  let w = whole(variable("rng"));
  for j in 0..ne {
    let a = w * 48271 % 2147483647;
    w = a * 48271 % 2147483647;
    let ix = a % 24;
    let busy = 1;
    while busy == 1 {
      busy = 0;
      for k in 0..ne { if used[k] == RIM[ix] { busy = 1; } }
      if busy == 1 { ix = (ix + 1) % 24; }
    }
    let i = RIM[ix];
    used[j] = i;
    let q = i / 11 - 5;
    let r = i % 11 - 5;
    let tot = 0;
    for e in 0..6 {
      let a = q + DQ[e];
      let b = r + DR[e];
      if a >= -3 && a <= 3 && b >= -3 && b <= 3 && a + b >= -3 && a + b <= 3 { tot += 1; }
    }
    let m = w % tot;
    let d = 0;
    for e in 0..6 {
      let a = q + DQ[e];
      let b = r + DR[e];
      if a >= -3 && a <= 3 && b >= -3 && b <= 3 && a + b >= -3 && a + b <= 3 {
        if m == 0 { d = e; }
        m -= 1;
      }
    }
    let bit = 1;
    for t in 0..j { bit *= 2; }
    emit("var.set", #{name: "ec" + text(j), value: i});
    emit("var.set", #{name: "ed" + text(j), value: d});
    emit("var.set", #{name: "ek" + text(j), value: bit});
    emit("var.set", #{name: "es" + text(j), value: i + 128 * (d + 8 * bit)});
    emit("var.set", #{name: "em" + text(j), value: 1 << (SR[i / 11 - 1] + i % 11 - 1 - SO[i / 11 - 1])});
    emit("var.set", #{name: "c" + text(i), value: 40 + d});
    emit("entity.set", #{id: "e" + text(j), position: @POSQ@, rotation_y_deg: YAW[d], visible: true});
    emit("entity.set_component", #{id: "e" + text(j), component: #{type: "shape", kind: "box", size: [0.5, 0.34, 0.7], color: COLS[j]}});
  }
  if ne < 3 { emit("entity.set", #{id: "e2", visible: false}); }
  emit("var.set", #{name: "rng", value: w});
  emit("var.set", #{name: "g0", value: variable("gen")});
}""", RIM=rim, EY=js(EMITTER_YAW), POSQ=pos("q", "r", 0.37), **tables))

    # A script's commands apply only once it ends, so the one that grows the branches a prism
    # split off keeps its own list of them (`BR`): a prism a branch places adds to it at once.
    for e in range(3):
        stack = f'whole(variable("es{e}"))'
        out[f"g{e}"] = (f"var:g{e}", fill(
            GROWTH, NEXT=f"g{e + 1}", NEXT_VALUE='whole(variable("gen"))', STACK=stack,
            BRINIT="[0,0,0]", OPEN="", CLOSE="", TAIL="", **tables))
    # The grown level asks for its turn (`request_turn()`, docs/design/turns.md): the next
    # step gives the tick whose `a-light` places, turns and lights the pieces, with no key
    # pressed (the light of the level before is hidden once the level is grown; a wipe the
    # budget cuts off is repaired by the next light pass, which reads the cells it skipped).
    out["g3"] = ("var:g3", fill(
        GROWTH, NEXT="lit", NEXT_VALUE="1", BRINIT='[whole(variable("br0")),whole(variable("br1")),0]',
        TAIL='emit("var.set", #{name: "dr", add: 1}); request_turn();', **tables,
        OPEN='for e in 0..3 { let b = BR[e]; if b > 0 {',
        CLOSE="} }",
        STACK="b"))

    out["gs"] = ("var:gs", fill(R"""if variable("gs") == 1 {
  emit("var.set", #{name: "gs", value: 0});
  @TURNS@
  let tn = 0;
  let f = 0;
  let w = whole(variable("rng"));
  for i in @VALID@ {
    let c = whole(variable("c" + text(i)));
    let k = (c % 100) / 10;
    if k == 1 || k == 2 {
      w = w * 48271 % 2147483647;
      let o = ((c % 10) + (w % 5) + 1) % 6;
      emit("var.set", #{name: "c" + text(i), value: c - c % 10 + o});
      let p = c / 100;
      if k == 2 { emit("entity.set", #{id: "p" + text(p - 8), position: @POSI@, rotation_y_deg: PY[o], visible: true}); }
      else { emit("entity.set", #{id: "m" + text(p - 1), position: @POSI@, rotation_y_deg: MY[o], visible: true}); }
      if tn == 0 { f = i; }
      emit("var.set", #{name: "t" + text(tn), value: i});
      tn += 1;
    } else if k == 3 {
      emit("var.set", #{name: "cr" + text(c / 100), value: i});
    }
  }
  emit("var.set", #{name: "tn", value: tn});
  emit("var.set", #{name: "rng", value: w});
  emit("var.set", #{name: "sel", value: 0});
  if tn > 0 {
    let i = f;
    emit("entity.set", #{id: "cursor", position: @POSC@, visible: true});
  }
  emit("var.set", #{name: "gd", value: 1});
}""", VALID=valid, POSI=pos_i(), POSC=pos_i(0.36)))

    # A crystal's gem shows the light it receives (dark until any does), so it opens dark; its
    # pips are entities of their own, placed with it (the scramble wrote each crystal's cell
    # into `cr1..`, so this pass does not walk the whole board): a row in front (towards the player, +z)
    # for the colours it asks, one behind for those it receives, red, green, blue from left to
    # right (+x).
    out["gd"] = ("var:gd", fill(R"""if variable("gd") == 1 {
  emit("var.set", #{name: "gd", value: 0});
  let S = ["wr", "wg", "wb", "lr", "lg", "lb"];
  let P = [[-0.2, 0.5], [0, 0.5], [0.2, 0.5], [-0.2, -0.5], [0, -0.5], [0.2, -0.5]];
  for q in 1..(whole(variable("ct")) / 256 + 1) {
    let i = whole(variable("cr" + text(q)));
    let c = whole(variable("c" + text(i)));
    if (c % 100) / 10 == 3 {
      let w = c % 10;
      let id = "k" + text(c / 100 - 1);
      let p = @POSI@;
      emit("entity.set", #{id: id, position: p, visible: true});
      emit("entity.set_component", #{id: id, component: #{type: "shape", kind: "prism", outline: @HEXG@, height_m: 0.3, color: [0.12, 0.12, 0.12], solid: false}});
      for n in 0..6 { emit("entity.set", #{id: id + S[n], position: [p[0] + P[n][0], 0.225, p[2] + P[n][1]]}); }
      emit("entity.set", #{id: id + "wr", visible: w % 2 == 1});
      emit("entity.set", #{id: id + "wg", visible: (w / 2) % 2 == 1});
      emit("entity.set", #{id: id + "wb", visible: w / 4 == 1});
      emit("var.set", #{name: "z" + text(i), value: 0});
    }
  }
  emit("var.set", #{name: "pend", value: 1});
  emit("var.set", #{name: "tr0", value: 1});
}""", HEXG=HEXG, POSI=pos_i()))

    for e in range(3):
        nxt = f'emit("var.set", #{{name: "tr{e + 1}", value: 1}});' if e < 2 else 'emit("var.set", #{name: "ck", value: 1});'
        out[f"trace{e}"] = (
            f"var:tr{e}",
            fill(
                TRACE,
                E=str(e),
                FLAG=f"tr{e}",
                NEXT=nxt,
                TC='whole(variable("tc")) + 1' if e == 0 else 'whole(variable("tc"))',
                TCSET='emit("var.set", #{name: "tc", value: t});' if e == 0 else "",
                CUT='emit("var.set", #{name: "cut", value: 0});' if e == 0 else "",
                **tables,
            ),
        )

    # A cell's literal: the cell and its neighbours at its first three sides (-1 off the board).
    cells = []
    for c in VALID:
        cells.append([c] + [neighbour(c, s) for s in range(3)])
    groups = [cells[n:n + DRAW_CELLS] for n in range(0, len(cells), DRAW_CELLS)]
    for n, group in enumerate(groups):
        base = n * DRAW_CELLS
        out[f"draw{n:02}"] = (
            "var:dr",
            fill(
                DRAW,
                CELLS=rhai_array([v for cell in group for v in cell]),
                BASE=str(base),
                MASK=str((1 << len(group)) - 1),
                COUNT=str(len(group)),
                K=f"{n:02}",
                # The last of them ends the wipe.
                LAST='emit("var.set", #{name: "wp", value: 0});' if n == len(groups) - 1 else "",
            ),
        )

    out["check"] = ("var:ck", fill(R"""if variable("ck") == 1 {
  emit("var.set", #{name: "ck", value: 0});
  let t = whole(variable("tc"));
  let all = 1;
  for i in @VALID@ {
    let c = whole(variable("c" + text(i)));
    if (c % 100) / 10 == 3 {
      let y = whole(variable("l" + text(i)));
      let lit = 0;
      if y / 8 == t { lit = y % 8; }
      if lit != c % 10 { all = 0; }
      if whole(variable("z" + text(i))) != lit {
        let id = "k" + text(c / 100 - 1);
        emit("entity.set", #{id: id + "lr", visible: lit % 2 == 1});
        emit("entity.set", #{id: id + "lg", visible: (lit / 2) % 2 == 1});
        emit("entity.set", #{id: id + "lb", visible: lit / 4 == 1});
        emit("entity.set_component", #{id: id, component: #{type: "shape", kind: "prism", outline: @HEXG@, height_m: 0.3, color: [0.12 + 0.88 * (lit % 2), 0.12 + 0.88 * ((lit / 2) % 2), 0.12 + 0.88 * (lit / 4)], solid: false}});
        emit("var.set", #{name: "z" + text(i), value: lit});
      }
    }
  }
  if all == 1 {
    if variable("solved") != 1 { emit("var.set", #{name: "solved", value: 1}); }
  } else if variable("solved") != 0 { emit("var.set", #{name: "solved", value: 0}); }
  emit("var.set", #{name: "dr", value: variable("dr") + 1});
  emit("var.set", #{name: "fin", value: 1});
}""", VALID=valid))

    out["fin"] = ("var:fin", fill(R"""if variable("fin") == 1 {
  emit("var.set", #{name: "fin", value: 0});
  if variable("building") == 1 {
    if (variable("cut") == 1 || (variable("solved") == 1 && whole(variable("tries")) >= 2)) && whole(variable("regen")) < 3 {
      emit("var.set", #{name: "regen", value: variable("regen") + 1});
      emit("var.set", #{name: "rg", value: 1});
      request_turn();
    } else if variable("solved") == 1 && whole(variable("tries")) < 2 {
      @TURNS@
      for n in 0..whole(variable("tn")) {
        let i = whole(variable("t" + text(n)));
        let c = whole(variable("c" + text(i)));
        let o = (c % 10 + 1) % 6;
        emit("var.set", #{name: "c" + text(i), value: c - c % 10 + o});
        if (c % 100) / 10 == 2 { emit("entity.set", #{id: "p" + text(c / 100 - 8), rotation_y_deg: PY[o]}); }
        else { emit("entity.set", #{id: "m" + text(c / 100 - 1), rotation_y_deg: MY[o]}); }
      }
      emit("var.set", #{name: "tries", value: variable("tries") + 1});
      emit("var.set", #{name: "solved", value: 0});
      emit("var.set", #{name: "re", value: 1});
      request_turn();
    } else {
      emit("var.set", #{name: "building", value: 0});
    }
  }
  emit("var.set", #{name: "pend", value: 0});
}"""))

    out["keys"] = ("tick", fill(R"""if variable("phase") == 1 && variable("building") == 0 {
  let tn = whole(variable("tn"));
  if tn > 0 {
    let sel = whole(variable("sel"));
    if action("Player", "select_next") == 1 { sel = (sel + 1) % tn; }
    if action("Player", "select_prev") == 1 { sel = (sel + tn - 1) % tn; }
    if sel != whole(variable("sel")) {
      emit("var.set", #{name: "sel", value: sel});
      let i = whole(variable("t" + text(sel)));
      emit("entity.set", #{id: "cursor", position: @POSI@, visible: true});
    }
    let d = 0;
    if action("Player", "turn_cw") == 1 { d = 1; }
    if action("Player", "turn_ccw") == 1 { d = 5; }
    if d > 0 {
      let i = whole(variable("t" + text(sel)));
      let c = whole(variable("c" + text(i)));
      let o = (c % 10 + d) % 6;
      emit("var.set", #{name: "c" + text(i), value: c - c % 10 + o});
      @TURNS@
      if (c % 100) / 10 == 2 { emit("entity.set", #{id: "p" + text(c / 100 - 8), rotation_y_deg: PY[o]}); }
      else { emit("entity.set", #{id: "m" + text(c / 100 - 1), rotation_y_deg: MY[o]}); }
      emit("var.set", #{name: "moves", value: variable("moves") + 1});
      emit("var.set", #{name: "tr0", value: 1});
    }
  }
}""", POSI=pos_i(0.36)))

    out["next"] = ("var:next", R"""if variable("next") == 1 {
  emit("var.set", #{name: "next", value: 0});
  emit("var.set", #{name: "level", value: variable("level") + 1});
  emit("var.set", #{name: "phase", value: 1});
  emit("var.set", #{name: "regen", value: 0});
  emit("var.set", #{name: "do_gen", value: 1});
}""")
    # A level is built over two ticks, each within the operation budget of its own. The chain
    # of variable rules that `do_gen` starts grows the level, and its last script asks for the
    # turn (`request_turn()`) on which the pieces are placed, lit, checked and drawn: no key
    # is pressed for it (before 2026-12-07 the player's first press brought that tick). This
    # rule runs first on every tick, before `keys`, so a press that brings a tick still lands
    # in a level that is ready. A tail the budget cut off (`pend`) waits for the next tick (a
    # press: the script that would ask for it was refused); a level that opens lit (`re`) or
    # has to be grown again (`rg`) asks for it in `fin`.
    out["a-light"] = ("tick", R"""if variable("rg") == 1 {
  emit("var.set", #{name: "rg", value: 0});
  emit("var.set", #{name: "do_gen", value: 1});
} else if variable("re") == 1 {
  emit("var.set", #{name: "re", value: 0});
  emit("var.set", #{name: "tr0", value: 1});
} else if variable("building") == 1 {
  if whole(variable("lit")) == 1 {
    emit("var.set", #{name: "lit", value: 0});
    emit("var.set", #{name: "gs", value: 1});
  } else if whole(variable("pend")) == 1 {
    emit("var.set", #{name: "tr0", value: 1});
  }
}""")
    out["again"] = ("var:again", R"""if variable("again") == 1 {
  emit("var.set", #{name: "again", value: 0});
  emit("var.set", #{name: "phase", value: 1});
  emit("var.set", #{name: "regen", value: 0});
  emit("var.set", #{name: "do_gen", value: 1});
}""")

    for id, (when, source) in out.items():
        if len(source) > 2000:
            # One line, no indentation, no space round a bracket or a semicolon (no string of
            # a script holds a space next to one): the readable form is this file's.
            source = " ".join(line.strip() for line in source.splitlines() if line.strip())
            source = re.sub(r" *([{};(),=]) *", r"\1", source)
            out[id] = (when, source)
            assert not re.search(r"[{};(),=]", "".join(re.findall(r'"[^"]*"', source))), id
        assert len(source) <= 2000, f"{id}: {len(source)} characters"
    return out


def when_of(when):
    if when == "tick":
        return {"event": "tick", "period_ticks": 1}
    return {"event": "var", "name": when.split(":", 1)[1]}


def variables():
    """Every variable the scripts name, with its value in the document."""
    out = {"seed": 11, "level": 1, "phase": 0}
    for i in range(121):
        out[f"c{i}"] = 0 if i in VALID else -1
    for i in VALID:
        out[f"z{i}"] = 0
        out[f"l{i}"] = 0
    for i in VALID:
        out[f"s{i}"] = 0
    for c, s, _m in EDGES:
        out[f"y{c * 3 + s}"] = 0
    for n in range(DRAW_GROUPS):
        out[f"pv{n:02}"] = 0
    for e in range(3):
        out[f"msk{e}"] = 0
        out[f"em{e}"] = 0
    for name in (
        "gen rng cps ct tries building solved moves cut tn sel regen tc "
        "ec0 ec1 ec2 ed0 ed1 ed2 ek0 ek1 ek2 es0 es1 es2 br0 br1 "
        "do_gen gc gh0 gh1 gh2 gp g0 g1 g2 g3 gs gd tr0 tr1 tr2 ck fin dr next again lit wp rg re pend cr1 cr2 cr3 cr4 cr5"
    ).split():
        out[name] = 0
    for n in range(12):
        out[f"t{n}"] = 0
    return out


def shape_box(size, color, solid=True):
    return {"type": "shape", "kind": "box", "size": size, "color": color, "solid": solid}


def build():
    """The commands that build the garden: the board, the pool, the variables, the rules."""
    out = []

    def add(command, params):
        out.append([command, params])

    add("terrain.set", {"kind": "flat", "size_m": 64, "cell_m": 2})
    add("environment.set", {
        "time_of_day_h": 15.5, "day_of_year": 172, "cloud_cover": 0.25, "wind_speed_mps": 1.0,
    })
    add("camera.set", {
        "mode": "fixed", "projection": "orthographic", "height_m": 15.4,
        "position": [0, 24, 9], "look_at": [0, 0, 0],
    })
    add("view.set", {"turn_based": True})

    # The soil the tiles lie on, a slab a little wider than the board.
    add("entity.add", {
        "position": [0, 0.06, 0],
        "components": [shape_box([14.4, 0.12, 13.2], [0.13, 0.2, 0.11])],
    })
    # The 61 tiles: flat hexagons, two greens by checkerboard.
    tile_hex = hexagon(0.94)
    for n, i in enumerate(VALID):
        q, r = qr(i)
        x, z = cell_xz(i)
        green = [0.38, 0.56, 0.3] if (q - r) % 2 == 0 else [0.33, 0.5, 0.27]
        add("entity.add", {
            "name": f"tile{i}",
            "position": [round(x, 4), 0.0, round(z, 4)],
            "components": [{
                "type": "shape", "kind": "prism", "outline": tile_hex, "height_m": 0.2,
                "color": green, "solid": True,
            }],
        })
    # The light: for every edge of the board three bars (red, green, blue), hidden until lit.
    lane = 0.075
    bar_len = 1.30
    for c, s, m in EDGES:
        x0, z0 = cell_xz(c)
        x1, z1 = cell_xz(m)
        ex, ez = x1 - x0, z1 - z0
        norm = math.hypot(ex, ez)
        ex, ez = ex / norm, ez / norm
        mx, mz = (x0 + x1) / 2, (z0 + z1) / 2
        # A bar's long axis is its z: turn it across the line from centre to centre.
        theta = round(yaw(-ez, ex), 4)
        for colour, offset in (("r", -lane), ("g", 0.0), ("b", lane)):
            name = f"b{c}_{s}{colour}"
            add("entity.add", {
                "name": name,
                "position": [round(mx - ez * offset, 4), 0.225, round(mz + ex * offset, 4)],
                "rotation_y_deg": theta,
                "components": [shape_box([0.07, 0.045, bar_len], {
                    "r": [1.0, 0.16, 0.07], "g": [0.15, 1.0, 0.2], "b": [0.2, 0.42, 1.0],
                }[colour])],
            })
            add("entity.set", {"id": name, "visible": False})
    # The pool: eight mirrors, three prisms, five crystals (a gem and two rows of pips, which the
    # level's drawing places beside their gem),
    # three emitters and the cursor, all hidden until a level shows them.
    def hidden(name, position, components):
        add("entity.add", {"name": name, "position": position, "components": components})
        add("entity.set", {"id": name, "visible": False})

    def prism_shape(outline, height, color):
        return {"type": "shape", "kind": "prism", "outline": outline, "height_m": height,
                "color": color, "solid": True}

    for n in range(8):
        hidden(f"m{n}", [24 + n, 0, -28], [prism_shape(json.loads(MIRROR_OUTLINE), 0.12, [0.92, 0.95, 1.0])])
    for n in range(3):
        hidden(f"p{n}", [24 + n, 0, -27], [prism_shape(json.loads(PRISM_OUTLINE), 0.14, [0.55, 0.88, 0.97])])
    for n in range(5):
        gem = prism_shape(json.loads(HEXG), 0.3, [0.6, 0.6, 0.66])
        gem["solid"] = False
        hidden(f"k{n}", [24 + n, 0, -26], [gem])
        for suffix, dz, dx, colour in (
            ("wr", 0.5, -0.2, [1.0, 0.16, 0.07]), ("wg", 0.5, 0.0, [0.15, 1.0, 0.2]),
            ("wb", 0.5, 0.2, [0.2, 0.42, 1.0]),
            ("lr", -0.5, -0.2, [1.0, 0.45, 0.3]), ("lg", -0.5, 0.0, [0.4, 1.0, 0.45]),
            ("lb", -0.5, 0.2, [0.5, 0.65, 1.0]),
        ):
            hidden(f"k{n}{suffix}", [24 + n + dx, 0.225, -26 + dz], [shape_box([0.15, 0.05, 0.15], colour)])
    for n in range(3):
        hidden(f"e{n}", [24 + n, 0.37, -25], [shape_box([0.5, 0.34, 0.7], [0.3, 0.3, 0.3])])
    hidden("cursor", [28, 0.36, -28], [{
        "type": "shape", "kind": "prism", "outline": hexagon(1.0), "holes": [hexagon(0.86)[::-1]],
        "height_m": 0.04, "color": [1.0, 0.86, 0.25], "solid": True,
    }])
    add("entity.add", {"name": "Player", "at": [28, 28], "components": [{"type": "character"}]})

    for name, value in variables().items():
        add("var.set", {"name": name, "value": value})
    add("objective.add", {"id": "light", "title": "Light every crystal with the colour it asks"})
    add("trigger.add", {
        "id": "start", "when": {"event": "start"}, "once": True,
        "do": [{"command": "var.set", "params": {"name": "do_gen", "value": 1}}],
    })
    for event in ("solved", "building"):
        # The second hears a level that opens already lit: the end of its generation.
        add("trigger.add", {
            "id": f"won-{event}",
            "when": {"event": "var", "name": event},
            "once": False,
            "if": {"all": [{"var": "solved", "op": "==", "value": 1},
                           {"var": "building", "op": "==", "value": 0}]},
            "do": [
                {"command": "objective.set", "params": {"id": "light", "status": "done"}},
                {"command": "var.set", "params": {"name": "phase", "value": 3}},
            ],
        })
    for id, (when, source) in sorted(scripts().items()):
        add("script.add", {"id": id, "when": when_of(when), "source": source})
    return out


def press(action):
    return ["sim.input", {"entity": "Player", "actions": {action: 1}}]


def playthrough(seed=11, levels=3):
    """The presses that win `levels` levels in a row: the first move after a level's change
    is the tick its rules wait for."""
    out = [["var.set", {"name": "phase", "value": 1}]]
    solved = [Level(seed, n) for n in range(1, levels + 1)]
    for n, level in enumerate(solved):
        if n:
            out.append(["var.set", {"name": "next", "value": 1}])
        for move in level.moves():
            out.append(press(move))
            out.append(["sim.step", {"ticks": 1}])
    return out, solved


SEEDS = (11, 1234, 777, 20261206)
LEVELS = 24


def boards():
    """The board of every level the twin grows: `{seed: [[the 61 cells' codes of a level]]}`,
    the cells in `VALID`'s order. The engine's tests grow the same levels and compare."""
    return {
        seed: [[Level(seed, n).cells[i] for i in VALID] for n in range(1, LEVELS + 1)]
        for seed in SEEDS
    }


def main():
    rules = scripts()
    built = build()
    (HERE / "build.json").write_text(json.dumps(built, indent=1) + "\n")
    play, levels = playthrough()
    (HERE / "playthrough.json").write_text(json.dumps(play, separators=(",", ":")) + "\n")
    long_play, _ = playthrough(11, LEVELS)
    (HERE / "playthrough-24.json").write_text(json.dumps(long_play, separators=(",", ":")) + "\n")
    (HERE / "levels.json").write_text(json.dumps(boards(), separators=(",", ":")) + "\n")
    first = [play[0], press("select_next"), ["sim.step", {"ticks": 1}]]
    (HERE / "first-move.json").write_text(json.dumps(first, separators=(",", ":")) + "\n")
    undo = first + [press("turn_cw"), ["sim.step", {"ticks": 1}], ["sim.undo", {}]]
    (HERE / "undo.json").write_text(json.dumps(undo, separators=(",", ":")) + "\n")
    print("scripts:", len(rules), "longest:", max(len(s) for _, s in rules.values()))
    print("commands in build.json:", len(built))
    print("presses:", sum(1 for step in play if step[0] == "sim.input"))
    for level in levels:
        print(
            f"level {level.level}: emitters {level.emitters} pieces {len(level.turnable)} "
            f"crystals {len(level.crystals)} moves {len(level.moves())} "
            f"solved by its solution: {level.won({**level.cells, **{i: level.cells[i] - level.cells[i] % 10 + level.solution[i] for i in level.turnable}})} "
            f"cut: {level.cut}" + ("  (opens lit)" if level.trivial else ""),
        )
        assert not level.trivial or level.tries == 2, "a scrambled level is solved"
    return 0


if __name__ == "__main__":
    sys.exit(main())
