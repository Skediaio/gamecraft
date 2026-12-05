#!/usr/bin/env python3
"""Writes Stackfall's build script, `examples/stackfall/build.json`: the commands that build
the world (`gamecraft-cli run --new '{"name": "Stackfall", "seed": 8}' --script build.json`).

The rules of the game are the scripts this writes, in Rhai (`docs/design/scenarios.md`), so
everything a rule needs is here once: the well, the pieces, the scoring, the fall.

    python3 examples/stackfall/tools/generate.py
"""

import json
import pathlib

ROOT = pathlib.Path(__file__).resolve().parents[1]
SEED = 8

# The well: columns 0..9 from the left, rows 0..19 from the floor. A cell is a metre; a block
# is a little smaller so the grid shows.
COLUMNS = 10
ROWS = 20
BLOCK = 0.92
SPAWN_X = 3
SPAWN_Y = 16

# The pieces, original to this game: cells [dx, dy] from the piece's origin, dy up, in the
# box of `size` × `size` they turn in (a quarter turn clockwise moves (x, y) to
# (size - 1 - y, x)). Padded to five cells by repeating the last one, so a rule reads ten
# numbers for any piece.
PIECES = [
    {"name": "Dash", "size": 3, "cells": [[0, 1], [1, 1], [2, 1]],
     "color": [0.95, 0.70, 0.15]},
    {"name": "Corner", "size": 2, "cells": [[0, 0], [1, 0], [0, 1]],
     "color": [0.95, 0.40, 0.35]},
    {"name": "Step", "size": 3, "cells": [[0, 0], [1, 0], [1, 1], [2, 1]],
     "color": [0.30, 0.85, 0.55]},
    {"name": "Block", "size": 2, "cells": [[0, 0], [1, 0], [0, 1], [1, 1]],
     "color": [0.35, 0.65, 0.98]},
    {"name": "Tee", "size": 3, "cells": [[0, 1], [1, 1], [2, 1], [1, 0]],
     "color": [0.65, 0.45, 0.95]},
    {"name": "Plus", "size": 3, "cells": [[1, 0], [0, 1], [1, 1], [2, 1], [1, 2]],
     "color": [0.95, 0.50, 0.75]},
    {"name": "Hook", "size": 4, "cells": [[0, 0], [0, 1], [0, 2], [0, 3], [1, 3]],
     "color": [0.60, 0.90, 0.25]},
]

# The scoring and the fall, as the README tells them: a line is 100 × level × lines², a hard
# drop 2 a cell; the level rises every 10 lines; the fall is 45 ticks less 5 a level, 3 at
# the least (60 ticks a second).
LINES_A_LEVEL = 10
FALL_TICKS = 45
FALL_STEP = 5
FALL_LEAST = 3

WON_LINES = 5


def padded_cells():
    """The ten numbers of each piece at rest: its cells padded to five."""
    table = []
    for piece in PIECES:
        cells = list(piece["cells"])
        while len(cells) < 5:
            cells.append(cells[-1])
        table.append([v for cell in cells for v in cell])
    return table


def colors():
    return [piece["color"] for piece in PIECES]


def rhai_array(values):
    return json.dumps(values, separators=(",", ":"))


# ----------------------------------------------------------------------------- the scripts

CELLS = (
    "let c = ["
    + ", ".join(f'whole(variable("c{i}{axis}"))' for i in range(5) for axis in "xy")
    + "];"
)


def fits(arr, px, py, declare=True):
    """Whether the piece whose ten numbers are `arr` fits with its origin at (`px`, `py`),
    as statements that leave the answer in `f`: declared here, or assigned to the `f` of the
    scope around (in a loop, where a `let` would make a new one each time round)."""
    return f"""{'let f' if declare else 'f'} = 1;
for i in 0..5 {{
  let x = {px} + {arr}[i * 2];
  let y = {py} + {arr}[i * 2 + 1];
  if x < 0 || x > {COLUMNS - 1} || y < 0 {{ f = 0; }}
  else if y < {ROWS} {{
    let row = whole(variable("r" + text(y)));
    if (row / whole(pow(10, x))) % 10 != 0 {{ f = 0; }}
  }}
}}"""


def draw(arr, px, py):
    """Shows the piece's five blocks where its ten numbers `arr` put them around (`px`, `py`)."""
    return (
        f'for i in 0..5 {{ emit("entity.set", #{{id: "p" + text(i), '
        f"position: [{px} + {arr}[i * 2] - {(COLUMNS - 1) / 2}, {py} + {arr}[i * 2 + 1] + 0.5, 0.0]}}); }}"
    )


def cell_command(x, y, what):
    return f'emit("entity.set", #{{id: "b" + text({x}) + "_" + text({y}), {what}}});'


def color_component(color):
    return (
        f'component: #{{type: "shape", kind: "box", size: [{BLOCK}, {BLOCK}, {BLOCK}], '
        f"color: {color}}}"
    )


COLORS = "let colors = " + rhai_array(colors()) + ";"
SIZES = "let sizes = " + rhai_array([p["size"] for p in PIECES]) + ";"
# The table as seven ten-digit numbers (a cell's two digits a place): an array of arrays
# is over Rhai's limit of 64 items for a literal, a number a place is not.
TABLE = (
    "let table = ["
    + ", ".join(
        str(int("".join(str(v) for v in ten))) + ".0" for ten in padded_cells()
    )
    + "];"
)


def cells_of_table():
    """Statements that put the ten numbers of piece `k` of `table` into the array `c`."""
    return """let t = whole(table[k]);
let c = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
for j in 0..10 { c[j] = (t / whole(pow(10, 9 - j))) % 10; }"""


def script_control():
    """Every tick: the buttons that ask for something (a turn, a hard drop) and the soft
    drop, which speeds the fall ten cells a second."""
    return f"""if variable("phase") == 1 {{
  if action_went_on("Player", "rotate") == 1 {{ emit("var.set", #{{name: "want_rot", value: 1}}); }}
  if action_went_on("Player", "hard_drop") == 1 {{ emit("var.set", #{{name: "drop", value: 1}}); }}
  if action("Player", "soft_drop") == 1 {{
    let sd = whole(variable("sd")) + 1;
    emit("var.set", #{{name: "sd", value: sd}});
    if sd % 6 == 0 {{ emit("var.set", #{{name: "fall", value: 0}}); }}
  }} else if variable("sd") != 0 {{ emit("var.set", #{{name: "sd", value: 0}}); }}
}}"""


def script_key(action, var, dx):
    """Every tick: `action` moves the piece one column the tick it turns on, then after a
    hold of 15 ticks every 5th tick, as far as it fits."""
    return f"""if variable("phase") == 1 && variable("shifting") == 0 {{
  let mv = 0;
  if action_went_on("Player", "{action}") == 1 {{ mv = 1; emit("var.set", #{{name: "{var}", value: 0}}); }}
  else if action("Player", "{action}") == 1 {{
    let h = whole(variable("{var}")) + 1;
    emit("var.set", #{{name: "{var}", value: h}});
    if h >= 15 && h % 5 == 0 {{ mv = 1; }}
  }}
  if mv == 1 {{
    let px = whole(variable("px")) - {dx};
    let py = whole(variable("py"));
    {CELLS}
    {fits("c", "px", "py")}
    if f == 1 {{
      emit("var.set", #{{name: "px", value: px}});
      {draw("c", "px", "py")}
    }}
  }}
}}"""


def script_rotate():
    """On `want_rot`: a quarter turn clockwise in the piece's box, when the piece fits where
    that puts it (no kick: a turn against a wall is refused)."""
    return f"""if variable("want_rot") == 1 {{
  emit("var.set", #{{name: "want_rot", value: 0}});
  {SIZES}
  let n = sizes[whole(variable("pk"))];
  {CELLS}
  let d = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
  for i in 0..5 {{
    d[i * 2] = n - 1 - c[i * 2 + 1];
    d[i * 2 + 1] = c[i * 2];
  }}
  let px = whole(variable("px"));
  let py = whole(variable("py"));
  {fits("d", "px", "py")}
  if f == 1 {{
    for i in 0..5 {{
      emit("var.set", #{{name: "c" + text(i) + "x", value: d[i * 2]}});
      emit("var.set", #{{name: "c" + text(i) + "y", value: d[i * 2 + 1]}});
    }}
    {draw("d", "px", "py")}
  }}
}}"""


def script_gravity():
    """Every tick, while no shift runs: the fall. The piece goes down a row when its time
    comes (or when the soft drop asks), and a hard drop runs to the floor at once, scoring 2
    a cell. A piece that cannot go down asks `do_lock`."""
    return f"""if variable("phase") == 1 && variable("shifting") == 0 {{
  let px = whole(variable("px"));
  let py = whole(variable("py"));
  {CELLS}
  let drop = whole(variable("drop"));
  let t = {FALL_TICKS} - {FALL_STEP} * whole(variable("level"));
  if t < {FALL_LEAST} {{ t = {FALL_LEAST}; }}
  let fall = whole(variable("fall")) - 1;
  emit("var.set", #{{name: "fall", value: fall}});
  if drop == 1 || fall <= 0 {{
    let y = py;
    let f = 1;
    while f == 1 {{
      {fits("c", "px", "y - 1", declare=False)}
      if f == 1 {{ y = y - 1; if drop != 1 {{ f = 0; }} }}
    }}
    let moved = py - y;
    if moved > 0 {{
      emit("var.set", #{{name: "py", value: y}});
      emit("var.set", #{{name: "fall", value: t}});
      {draw("c", "px", "y")}
      if drop == 1 {{
        emit("var.set", #{{name: "drop", value: 0}});
        emit("var.set", #{{name: "score", value: variable("score") + 2 * moved}});
      }}
    }}
    if moved == 0 || drop == 1 {{ emit("var.set", #{{name: "do_lock", value: 1}}); }}
  }}
}}"""


def script_lock():
    """On `do_lock`: the piece becomes part of the stack. Its cells go into the rows (a digit
    a column: the piece's kind + 1) and its blocks show in the well; then `do_check` looks
    for full rows and `do_spawn` brings the next piece."""
    return f"""if variable("do_lock") == 1 {{
  emit("var.set", #{{name: "do_lock", value: 0}});
  {COLORS}
  let px = whole(variable("px"));
  let py = whole(variable("py"));
  {CELLS}
  let k = whole(variable("pk"));
  for yy in 0..4 {{
    let ry = py + yy;
    if ry >= 0 && ry < {ROWS} {{
      let old = whole(variable("r" + text(ry)));
      let nr = old;
      for i in 0..5 {{
        if c[i * 2 + 1] == yy {{
          let p = whole(pow(10, px + c[i * 2]));
          nr = nr - (nr / p) % 10 * p + (k + 1) * p;
        }}
      }}
      if nr != old {{ emit("var.set", #{{name: "r" + text(ry), value: nr}}); }}
    }}
  }}
  for i in 0..5 {{
    let x = px + c[i * 2];
    let y = py + c[i * 2 + 1];
    emit("entity.set_component", #{{id: "b" + text(x) + "_" + text(y), {color_component("colors[k]")} }});
    {cell_command("x", "y", "visible: true")}
  }}
  emit("var.set", #{{name: "pending", value: 1}});
  emit("var.set", #{{name: "do_check", value: 1}});
  emit("var.set", #{{name: "do_spawn", value: 1}});
}}"""


def script_shift():
    """Every tick while a clear's shift runs: one row of the well's blocks is brought in line
    with the rows (from the cleared row up), a row a tick; at the top the shift ends and the
    rows are looked at again, for a second full one. It runs on after a win (`phase` 3), so
    the last clear finishes behind the won screen."""
    return f"""if (variable("phase") == 1 || variable("phase") == 3) && variable("shifting") == 1 {{
  {COLORS}
  let st = whole(variable("st"));
  let row = whole(variable("r" + text(st)));
  for x in 0..{COLUMNS} {{
    let d = (row / whole(pow(10, x))) % 10;
    if d != 0 {{
      emit("entity.set_component", #{{id: "b" + text(x) + "_" + text(st), {color_component("colors[d - 1]")} }});
      {cell_command("x", "st", "visible: true")}
    }}
  }}
  let sf = whole(variable("sf"));
  if sf < {ROWS} {{ for x in 0..{COLUMNS} {{ {cell_command("x", "sf", "visible: false")} }} }}
  if st == {ROWS - 1} {{
    emit("var.set", #{{name: "shifting", value: 0}});
    emit("var.set", #{{name: "do_check", value: 1}});
  }} else {{
    emit("var.set", #{{name: "st", value: st + 1}});
    emit("var.set", #{{name: "sf", value: sf + 1}});
  }}
}}"""


def script_check():
    """On `do_check`: the lowest full row goes out of the rows (the rows above come down one),
    and a shift starts that brings the well's blocks in line with the rows, one row a tick.
    The lines a locked piece made are scored here, once: 100 × level × lines², and the level
    rises every ten lines."""
    return f"""if variable("do_check") == 1 {{
  emit("var.set", #{{name: "do_check", value: 0}});
  let cnt = 0;
  let y0 = -1;
  for yy in 0..{ROWS} {{
    let row = whole(variable("r" + text(yy)));
    let full = 1;
    for x in 0..{COLUMNS} {{ if (row / whole(pow(10, x))) % 10 == 0 {{ full = 0; }} }}
    if full == 1 {{ cnt = cnt + 1; if y0 < 0 {{ y0 = yy; }} }}
  }}
  if cnt > 0 {{
    if variable("pending") == 1 {{
      emit("var.set", #{{name: "pending", value: 0}});
      let lines = whole(variable("lines")) + cnt;
      let level = 1 + lines / {LINES_A_LEVEL};
      emit("var.set", #{{name: "lines", value: lines}});
      emit("var.set", #{{name: "level", value: level}});
      emit("var.set", #{{name: "score", value: variable("score") + 100 * level * cnt * cnt}});
    }}
    for yy in y0..{ROWS - 1} {{
      emit("var.set", #{{name: "r" + text(yy), value: variable("r" + text(yy + 1))}});
    }}
    emit("var.set", #{{name: "r{ROWS - 1}", value: 0}});
    emit("var.set", #{{name: "shifting", value: 1}});
    emit("var.set", #{{name: "st", value: y0}});
    emit("var.set", #{{name: "sf", value: y0 + 1}});
  }}
}}"""


def script_spawn():
    """On `do_spawn`: the next piece of the seeded order comes in at the spawn, its blocks
    shown in its colour; the piece that does not fit there ends the game (`phase` 2)."""
    return f"""if variable("do_spawn") == 1 {{
  emit("var.set", #{{name: "do_spawn", value: 0}});
  let r = whole(variable("rng"));
  let k = r % {len(PIECES)};
  r = (r * 48271) % 2147483647;
  {TABLE}
  {cells_of_table()}
  let px = {SPAWN_X};
  let py = {SPAWN_Y};
  {fits("c", "px", "py")}
  for i in 0..5 {{
    emit("var.set", #{{name: "c" + text(i) + "x", value: c[i * 2]}});
    emit("var.set", #{{name: "c" + text(i) + "y", value: c[i * 2 + 1]}});
  }}
  emit("var.set", #{{name: "pk", value: k}});
  emit("var.set", #{{name: "px", value: px}});
  emit("var.set", #{{name: "py", value: py}});
  emit("var.set", #{{name: "rng", value: r}});
  let t = {FALL_TICKS} - {FALL_STEP} * whole(variable("level"));
  if t < {FALL_LEAST} {{ t = {FALL_LEAST}; }}
  emit("var.set", #{{name: "fall", value: t}});
  {COLORS}
  let col = colors[k];
  for i in 0..5 {{
    emit("entity.set", #{{id: "p" + text(i), position: [px + c[i * 2] - {(COLUMNS - 1) / 2}, py + c[i * 2 + 1] + 0.5, 0.0]}});
    emit("entity.set_component", #{{id: "p" + text(i), {color_component("col")} }});
    emit("entity.set", #{{id: "p" + text(i), visible: true}});
  }}
  if f == 0 {{ emit("var.set", #{{name: "phase", value: 2}}); }}
}}"""


def scripts():
    """The rules: id, when, source. A tick's scripts run in id order."""
    return [
        ("check", {"event": "var", "name": "do_check"}, script_check()),
        ("control", {"event": "tick", "period_ticks": 1}, script_control()),
        ("gravity", {"event": "tick", "period_ticks": 1}, script_gravity()),
        ("lock", {"event": "var", "name": "do_lock"}, script_lock()),
        ("shift", {"event": "tick", "period_ticks": 1}, script_shift()),
        ("key_left", {"event": "tick", "period_ticks": 1},
         script_key("shift_left", "rl", 1)),
        ("key_right", {"event": "tick", "period_ticks": 1},
         script_key("shift_right", "rr", -1)),
        ("rotate", {"event": "var", "name": "want_rot"}, script_rotate()),
        ("spawn", {"event": "var", "name": "do_spawn"}, script_spawn()),
    ]


# ----------------------------------------------------------------------------- the world


def box(position, size, color, solid=True, name=None):
    entity = {"position": position, "components": [
        {"type": "shape", "kind": "box", "size": size, "color": color, "solid": solid}]}
    if name:
        entity["name"] = name
    return ["entity.add", entity]


def build():
    out = []
    out.append(["terrain.set", {"kind": "flat", "size_m": 64, "cell_m": 2}])
    # The sun high behind the camera: the blocks' shadows fall under them, not across the well.
    out.append(["environment.set", {"time_of_day_h": 12.5, "day_of_year": 172,
                                    "cloud_cover": 0.2, "wind_speed_mps": 1.0}])
    out.append(["camera.set", {"mode": "fixed", "projection": "orthographic",
                               "height_m": 23.0, "position": [0, 10.5, 40],
                               "look_at": [0, 10.5, 0]}])
    # The well: a floor slab, two walls and a dark back panel. A box stands on its base (the
    # entity's origin is the base of its shape), so the slab's top, the cells' floor, is at
    # y = 0.5 and the walls and the panel rise from there.
    out.append(box([0, -0.5, 0], [COLUMNS + 2, 1, 1.4], [0.22, 0.24, 0.30]))
    out.append(box([-(COLUMNS + 1) / 2, 0.5, 0], [1, ROWS, 1.4], [0.30, 0.33, 0.42]))
    out.append(box([(COLUMNS + 1) / 2, 0.5, 0], [1, ROWS, 1.4], [0.30, 0.33, 0.42]))
    out.append(box([0, 0.5, -0.7], [COLUMNS, ROWS, 0.1], [0.07, 0.08, 0.12],
                   solid=False))
    # A cell of the well: one block an entity, shown while a piece fills the cell.
    for y in range(ROWS):
        for x in range(COLUMNS):
            name = f"b{x}_{y}"
            out.append(box([x - (COLUMNS - 1) / 2, y + 0.5, 0], [BLOCK, BLOCK, BLOCK],
                           [1, 1, 1], solid=False, name=name))
            out.append(["entity.set", {"id": name, "visible": False}])
    # The falling piece: five blocks that the scripts move.
    for i in range(5):
        name = f"p{i}"
        out.append(box([0, -10, 0], [BLOCK, BLOCK, BLOCK], [1, 1, 1], solid=False, name=name))
        out.append(["entity.set", {"id": name, "visible": False}])
    # The player's character, far to the side and out of the picture: the one whose actions
    # the scripts read.
    out.append(["entity.add", {"name": "Player", "at": [28, 28], "components": [
        {"type": "character"}]}])
    # The state: a digit a column in a number a row (0 empty, the piece's kind + 1 filled).
    vars_ = {"phase": 0, "score": 0, "lines": 0, "level": 1, "rng": 20261205,
             "px": SPAWN_X, "py": SPAWN_Y, "pk": 0, "fall": FALL_TICKS, "drop": 0,
             "want_rot": 0, "do_check": 0, "do_spawn": 0, "do_lock": 0, "pending": 0,
             "sd": 0,
             "rl": 0, "rr": 0, "shifting": 0, "st": 0, "sf": 0}
    for i in range(5):
        vars_[f"c{i}x"] = 0
        vars_[f"c{i}y"] = 0
    for y in range(ROWS):
        vars_[f"r{y}"] = 0
    for name, value in vars_.items():
        out.append(["var.set", {"name": name, "value": value}])
    # The game: `phase` 0 at the start screen, 1 playing, 2 lost (a piece could not enter),
    # 3 won (five lines). The menus a condition opens read it (`project/menus/`).
    out.append(["objective.add", {"id": "five",
                                  "title": f"Clear {WON_LINES} lines before the stack reaches the top"}])
    out.append(["trigger.add", {"id": "start", "when": {"event": "start"},
                                "do": [{"command": "var.set",
                                        "params": {"name": "do_spawn", "value": 1}}]}])
    out.append(["trigger.add", {
        "id": "won", "when": {"event": "var", "name": "lines"},
        "if": {"var": "lines", "op": ">=", "value": WON_LINES},
        "do": [{"command": "objective.set", "params": {"id": "five", "status": "done"}},
               {"command": "var.set", "params": {"name": "phase", "value": 3}}]}])
    out.append(["trigger.add", {
        "id": "lost", "when": {"event": "var", "name": "phase"},
        "if": {"var": "phase", "op": "==", "value": 2},
        "do": [{"command": "objective.set", "params": {"id": "five", "status": "failed"}}]}])
    for id_, when, source in scripts():
        out.append(["script.add", {"id": id_, "when": when, "source": source}])
    return out


def main():
    for id_, _, source in scripts():
        assert len(source) <= 2000, f"script {id_} is {len(source)} characters (at most 2000)"
    path = ROOT / "build.json"
    path.write_text(json.dumps(build(), indent=1) + "\n")
    print(f"wrote {path} ({len(build())} steps)")


if __name__ == "__main__":
    main()
