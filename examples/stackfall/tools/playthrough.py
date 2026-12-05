#!/usr/bin/env python3
"""Plays Stackfall well enough to win, and writes the playthrough: the list of steps
(`examples/stackfall/playthrough.json`) that clears five lines when `gamecraft-cli play`
runs it, as the test in `apps/gamecraft-cli/tests/prototypes.rs` checks.

The play is planned by a simulation of the rules the scripts implement (`generate.py`): the
same pieces, the same seeded order, the same fall, the same ticks. Each tick the script
`control` reads the buttons, then `gravity` falls or locks, then `key_left` and `key_right`
move; a turn or a lock runs its own script at once. A piece is placed by turning it (one
tick a turn), sliding it (one tick a column) and dropping it hard (one tick), from the row
it spawns at: fewer ticks than the fall's shortest interval, so it does not fall meanwhile.
While a cleared line's shift runs (a tick a row) the scripts take no key, and nothing falls.

    python3 examples/stackfall/tools/playthrough.py
"""

import json
import pathlib

from generate import (
    COLUMNS,
    FALL_LEAST,
    FALL_STEP,
    FALL_TICKS,
    LINES_A_LEVEL,
    PIECES,
    ROWS,
    SEED,
    SPAWN_X,
    SPAWN_Y,
    WON_LINES,
)

ROOT = pathlib.Path(__file__).resolve().parents[1]
RNG_START = 20261205

ACTIONS = ["shift_left", "shift_right", "rotate", "soft_drop", "hard_drop"]


def cells_at_rest(kind):
    """The piece's cells padded to five, as the scripts keep them."""
    cells = [tuple(c) for c in PIECES[kind]["cells"]]
    while len(cells) < 5:
        cells.append(cells[-1])
    return cells


def turned(cells, kind):
    """A quarter turn clockwise in the piece's box."""
    n = PIECES[kind]["size"]
    return [(n - 1 - y, x) for x, y in cells]


def fits(cells, rows, px, py):
    for dx, dy in cells:
        x, y = px + dx, py + dy
        if x < 0 or x >= COLUMNS or y < 0:
            return False
        if y < ROWS and rows[y][x]:
            return False
    return True


def fall_ticks(level):
    return max(FALL_LEAST, FALL_TICKS - FALL_STEP * level)


class Game:
    """The rules, tick by tick: what the scripts do, in the order they run."""

    def __init__(self):
        self.rows = [[0] * COLUMNS for _ in range(ROWS)]
        self.rng = RNG_START
        self.phase = 1
        self.score = 0
        self.lines = 0
        self.level = 1
        self.fall = FALL_TICKS
        self.shifting = 0  # ticks the shift still runs
        self.pending_full = []  # rows to clear, lowest first, after the current shift
        self.actions = {name: False for name in ACTIONS}
        self.went_on = {name: False for name in ACTIONS}
        self.held = {"shift_left": 0, "shift_right": 0}
        self.spawn()

    def spawn(self):
        self.kind = self.rng % len(PIECES)
        self.rng = (self.rng * 48271) % 2147483647
        self.cells = cells_at_rest(self.kind)
        self.px, self.py = SPAWN_X, SPAWN_Y
        self.fall = fall_ticks(self.level)
        if not fits(self.cells, self.rows, self.px, self.py):
            self.phase = 2

    def full_rows(self):
        return [y for y in range(ROWS) if all(self.rows[y])]

    def lock(self):
        for dx, dy in self.cells:
            x, y = self.px + dx, self.py + dy
            if 0 <= y < ROWS:
                self.rows[y][x] = self.kind + 1
        self.pending_full = self.full_rows()
        self.first_clear = True
        self.check()
        self.spawn()

    def lock_and_shift(self):
        """A lock, then the shift's first row: the script `shift` runs in the lock's tick too,
        after `gravity` and `lock`."""
        self.lock()
        if self.shifting:
            self.shift_step()

    def check(self):
        """The script `check`: the lowest full row goes out; scored the first time."""
        full = self.full_rows()
        if not full:
            return
        if self.first_clear:
            cnt = len(full)
            self.first_clear = False
            self.lines += cnt
            self.level = 1 + self.lines // LINES_A_LEVEL
            self.score += 100 * self.level * cnt * cnt
            if self.lines >= WON_LINES:
                self.phase = 3
        y0 = full[0]
        del self.rows[y0]
        self.rows.append([0] * COLUMNS)
        self.shifting = ROWS - y0

    def tick(self, actions):
        """One tick with `actions` held during it."""
        self.went_on = {n: actions[n] and not self.actions[n] for n in ACTIONS}
        self.actions = dict(actions)
        if self.phase != 1:
            if self.shifting:
                self.shift_step()
            return
        # control: a turn is its own script, which runs during a shift too; the keys that
        # move and the fall wait for it.
        want_rot = self.went_on["rotate"]
        drop = self.went_on["hard_drop"]
        if self.shifting:
            self.turn(want_rot)
            self.shift_step()
            return
        # gravity
        self.fall -= 1
        if drop or self.fall <= 0:
            if drop:
                while fits(self.cells, self.rows, self.px, self.py - 1):
                    self.py -= 1
                self.lock_and_shift()
                return
            if fits(self.cells, self.rows, self.px, self.py - 1):
                self.py -= 1
                self.fall = fall_ticks(self.level)
            else:
                self.lock_and_shift()
                return
        # key_left, key_right
        for name, dx in (("shift_left", -1), ("shift_right", 1)):
            go = False
            if self.went_on[name]:
                go = True
                self.held[name] = 0
            elif actions[name]:
                self.held[name] += 1
                if self.held[name] >= 15 and self.held[name] % 5 == 0:
                    go = True
            if go and fits(self.cells, self.rows, self.px + dx, self.py):
                self.px += dx
        # rotate (its own script, asked by control)
        self.turn(want_rot)

    def turn(self, want_rot):
        if want_rot:
            turned_cells = turned(self.cells, self.kind)
            if fits(turned_cells, self.rows, self.px, self.py):
                self.cells = turned_cells

    def shift_step(self):
        self.shifting -= 1
        if self.shifting == 0:
            self.first_clear = False
            self.check()


def landing(cells, rows, px):
    """The row the piece's origin ends at when dropped in column `px`, or None when it does
    not fit at the spawn row."""
    py = SPAWN_Y
    if not fits(cells, rows, px, py):
        return None
    while fits(cells, rows, px, py - 1):
        py -= 1
    return py


def place_score(rows, cells, px, py, kind):
    """What a placement is worth: cleared lines first, then a low, even stack without
    holes."""
    board = [list(r) for r in rows]
    for dx, dy in cells:
        x, y = px + dx, py + dy
        if 0 <= y < ROWS:
            board[y][x] = kind + 1
    cleared = sum(1 for r in board if all(r))
    board = [r for r in board if not all(r)]
    board = [[0] * COLUMNS for _ in range(ROWS - len(board))] + board
    heights = []
    holes = 0
    for x in range(COLUMNS):
        col = [board[y][x] for y in range(ROWS)]
        top = next((y for y in range(ROWS - 1, -1, -1) if col[y]), -1)
        heights.append(top + 1)
        holes += sum(1 for y in range(top) if not col[y])
    bump = sum(abs(heights[i] - heights[i + 1]) for i in range(COLUMNS - 1))
    return (cleared * 1000 - sum(heights) * 2 - holes * 20 - bump, cleared)


def plan(game):
    """The turns and the column for the piece in play: the best placement."""
    best = None
    cells = game.cells
    for turns in range(4):
        for px in range(COLUMNS):
            py = landing(cells, game.rows, px)
            if py is None:
                continue
            worth = place_score(game.rows, cells, px, py, game.kind)
            if best is None or worth > best[0]:
                best = (worth, turns, px)
        cells = turned(cells, game.kind)
    return best[1], best[2]


def wait(game, steps, ticks):
    steps.append(["sim.step", {"ticks": ticks}])
    for _ in range(ticks):
        game.tick(game.actions)


def press(game, steps, **actions):
    held = {name: actions.get(name, False) for name in ACTIONS}
    steps.append(["sim.input", {"entity": "Player", "actions": held}])
    steps.append(["sim.step", {"ticks": 1}])
    game.tick(held)


def tap(game, steps, **actions):
    """A key down one tick and up the next: the scripts read a key the tick it goes down,
    so two presses need the release between them."""
    press(game, steps, **actions)
    press(game, steps)


def main():
    steps = [["var.set", {"name": "phase", "value": 1}]]
    game = Game()
    pieces = 0
    while game.phase == 1 and pieces < 200:
        while game.shifting and game.phase == 1:
            wait(game, steps, game.shifting)
        if game.phase != 1:
            break
        turns, px = plan(game)
        pieces += 1
        for _ in range(turns):
            tap(game, steps, rotate=True)
        for _ in range(COLUMNS):
            if game.px == px or game.phase != 1:
                break
            if game.shifting:
                wait(game, steps, game.shifting)
                continue
            tap(game, steps, **{"shift_left" if px < game.px else "shift_right": True})
        while game.shifting and game.phase == 1:
            wait(game, steps, game.shifting)
        if game.phase != 1:
            break
        tap(game, steps, hard_drop=True)
    # The last clear's shift and the won screen follow.
    wait(game, steps, 90)
    out = ROOT / "playthrough.json"
    out.write_text(json.dumps(steps, indent=1) + "\n")
    print(
        f"wrote {out}: {pieces} pieces, {game.lines} lines, score {game.score}, "
        f"phase {game.phase}, {sum(s[1]['ticks'] for s in steps if s[0] == 'sim.step')} ticks"
    )


if __name__ == "__main__":
    main()
