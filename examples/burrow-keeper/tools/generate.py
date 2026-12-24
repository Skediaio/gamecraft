#!/usr/bin/env python3
"""Writes everything of the Burrow Keeper pack except its world files: `build.json` (the
world as engine commands), the scripts that play it (`playthrough.json`, won with the keys
a person has; `lose.json`, a colony left alone) and the project's `pack.json`,
`controls.json`, `hud/burrow-keeper.json`, `menus/*.json` and `lang/*.json`.

    python3 examples/burrow-keeper/tools/generate.py

The hill, the colony and the seasons are data below; the rules are the pack's scripts and
triggers, written here as the engine takes them (`docs/design/scenarios.md`,
`docs/design/tasks.md`). The world files under `project/worlds` come from the built world
(`tools/make_project.sh`).
"""

import json
import os
import string

HERE = os.path.dirname(os.path.abspath(__file__))
PACK = os.path.join(HERE, "..")
PROJECT = os.path.join(PACK, "project")

NAME = "Burrow Keeper"
ID = "burrow-keeper"
SEED = 10
TICK_HZ = 60

# The hill: a disc of 9 by 9 cells seen from above, 2 m a cell, its centre (4, 4). A cell
# under the hill is earth (a block) or open; the colony starts in a chamber of three by three.
N = 9
CENTRE = 4
CELL_M = 2.0
HILL_R2 = 20
CHAMBER = range(3, 6)
CHAMBER_CELLS = [(i, j) for i in CHAMBER for j in CHAMBER]


def in_hill(i, j):
    return (i - CENTRE) ** 2 + (j - CENTRE) ** 2 <= HILL_R2


def block_h(i, j):
    """How high the block of a cell stands: the hill rises towards its middle."""
    d2 = (i - CENTRE) ** 2 + (j - CENTRE) ** 2
    return 1.4 if d2 <= 4 else (1.05 if d2 <= 10 else 0.7)


HILL = [(i, j) for i in range(N) for j in range(N) if in_hill(i, j)]
assert len(CHAMBER_CELLS) == 9 and all(c in HILL for c in CHAMBER_CELLS)

# The colony.
WORKERS = 6
NEST = (5, 4)
STORE = (3, 4)
WORKER_AT = [(-0.7, -0.7), (0.7, -0.7), (-0.7, 0.7), (0.7, 0.7), (0.0, -1.4), (0.0, 1.4)]

# The year and the work, as the README tells them: a day is 12 s, a season three days, the
# year four; a root feeds two workers a day and every root the store lacks at a meal costs
# a worker; a worker tires after six works and rests 8 s. The chamber alone (nine cells) grows
# too little for six workers: a colony that does not digs starves; the ring round it dug, it
# lives.
DAY_TICKS = 720
DAYS_PER_SEASON = 3
SEASONS = 4
TOTAL_DAYS = DAYS_PER_SEASON * SEASONS
FOOD_START = 4
FED_BY_A_ROOT = 2
WORKERS_LEAST = 4
TIRED_MAX = 6
SPROUT_PCT = 20
SPROUT_TILLED_PCT = 50
DIG_S = 4.0
HAUL_S = 1.0
DELIVER_S = 1.0
FARM_S = 2.0
REST_S = 8.0


def world_x(i):
    return (i - CENTRE) * CELL_M


def world_z(j):
    return (j - CENTRE) * CELL_M


def rgb(hex_text):
    """sRGB as `rrggbb` to the linear [r, g, b] the shapes take."""
    def linear(c):
        c = c / 255.0
        return c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4
    text = hex_text.lstrip("#")
    return [round(linear(int(text[i:i + 2], 16)), 4) for i in (0, 2, 4)]


MEADOW = rgb("6f8f4a")
EARTH_LOW = rgb("8a6a4b")
EARTH_MID = rgb("7a5a3e")
EARTH_HIGH = rgb("6a4c34")
MARKED = rgb("c9a24a")
SOIL = rgb("4a3526")
ROOT = rgb("7fd34a")
STRAW = rgb("d9b95c")
TEAL = rgb("3f9a94")
WOOD = rgb("a0713f")
AMBER = rgb("ffb62e")
CYAN = rgb("5ce8ff")


def earth_color(i, j):
    d2 = (i - CENTRE) ** 2 + (j - CENTRE) ** 2
    return EARTH_HIGH if d2 <= 4 else (EARTH_MID if d2 <= 10 else EARTH_LOW)


def j3(values):
    return json.dumps(values)


# ------------------------------------------------------------------------ the scripts (Rhai)


class Rhai(string.Template):
    """A script with `$name` replaced by a value (`$$` a dollar)."""
    delimiter = "$"


def block_shape(i, j, colour):
    return {"type": "shape", "kind": "box", "size": [1.9, block_h(i, j), 1.9], "color": colour}


def ring_height_rhai():
    """The height of the block of the cell (`i`, `j`), as statements that leave it in `h`."""
    return Rhai("""let d2 = (i - $c) * (i - $c) + (j - $c) * (j - $c);
let h = 0.7;
if d2 <= 10 { h = 1.05; }
if d2 <= 4 { h = 1.4; }""").substitute(c=CENTRE)


def earth_color_rhai():
    return Rhai("""let col = $low;
if d2 <= 10 { col = $mid; }
if d2 <= 4 { col = $high; }""").substitute(low=j3(EARTH_LOW), mid=j3(EARTH_MID), high=j3(EARTH_HIGH))


def script_start():
    """When the simulation starts: the workers' own state, named by their ids. They gather
    by themselves until the keeper gives them other jobs."""
    return Rhai("""for k in 1..$workers1 {
  let w = "Worker " + text(k);
  emit("var.set", #{name: "job_" + text(id(w)), value: 2});
  emit("var.set", #{name: "tired_" + text(id(w)), value: 0});
}""").substitute(workers1=WORKERS + 1)


def script_control():
    """Every tick: the keeper's buttons ask for a mark, a cancel, a job for the selected
    worker, or the next worker."""
    return Rhai("""if variable("phase") == 1 {
  if action_went_on("Keeper", "mark") == 1 { emit("var.set", #{name: "do_mark", value: 1}); }
  if action_went_on("Keeper", "cancel") == 1 { emit("var.set", #{name: "do_cancel", value: 1}); }
  if action_went_on("Keeper", "job_dig") == 1 { emit("var.set", #{name: "want_job", value: 1}); }
  if action_went_on("Keeper", "job_haul") == 1 { emit("var.set", #{name: "want_job", value: 2}); }
  if action_went_on("Keeper", "job_farm") == 1 { emit("var.set", #{name: "want_job", value: 3}); }
  if action_went_on("Keeper", "job_rest") == 1 { emit("var.set", #{name: "want_job", value: 4}); }
  if action_went_on("Keeper", "next_worker") == 1 {
    let s = whole(variable("sel"));
    let found = 0;
    for t in 0..$workers1 {
      if found == 0 {
        s = s + 1;
        if s > $workers_1 { s = 0; }
        if variable("alive_" + text(s + 1)) == 1 { found = 1; }
      }
    }
    emit("var.set", #{name: "sel", value: s});
  }
}""").substitute(workers1=WORKERS + 1, workers_1=WORKERS - 1)


def axis(axis_name, hold_var, cell_var, high, suffix):
    """The cursor along one axis: a cell the tick the axis turns on, then after a hold of
    15 ticks every 5th tick, as far as the grid goes. `suffix` tells the axis's locals
    apart (a script names each once)."""
    return Rhai("""
  let v$sfx = action("Keeper", "$axis");
  let h$sfx = whole(variable("$hold"));
  let m$sfx = 0;
  if v$sfx > 0.5 || v$sfx < -0.5 {
    h$sfx = h$sfx + 1;
    if h$sfx == 1 || (h$sfx >= 15 && h$sfx % 5 == 0) { m$sfx = 1; }
  } else { h$sfx = 0; }
  emit("var.set", #{name: "$hold", value: h$sfx});
  if m$sfx == 1 {
    let c$sfx = whole(variable("$cell"));
    if v$sfx < 0 { c$sfx = c$sfx - 1; } else { c$sfx = c$sfx + 1; }
    if c$sfx < 0 { c$sfx = 0; }
    if c$sfx > $high { c$sfx = $high; }
    emit("var.set", #{name: "$cell", value: c$sfx});
  }""").substitute(axis=axis_name, hold=hold_var, cell=cell_var, high=high, sfx=suffix)


def script_cursor():
    """Every tick: the keeper's cursor over the grid, one axis a stick or a pair of keys."""
    return ("if variable(\"phase\") == 1 {" + axis("cursor_x", "hx", "cx", N - 1, "")
            + axis("cursor_y", "hy", "cy", N - 1, "2") + "\n}")


def script_mark():
    """On `do_mark`: earth next to an open cell is marked for digging (a task for the
    diggers); open ground gets a patch a farmer tills."""
    return Rhai("""if variable("do_mark") == 1 {
  emit("var.set", #{name: "do_mark", value: 0});
  let i = whole(variable("cx"));
  let j = whole(variable("cy"));
  let cell = "s" + text(i) + "_" + text(j);
  let s = whole(variable(cell));
  let name = "Block " + text(i) + "_" + text(j);
  if s == 0 {
    let a = whole(variable("s" + text(i - 1) + "_" + text(j)));
    let b = whole(variable("s" + text(i + 1) + "_" + text(j)));
    let c = whole(variable("s" + text(i) + "_" + text(j - 1)));
    let d = whole(variable("s" + text(i) + "_" + text(j + 1)));
    if a > 0 || b > 0 || c > 0 || d > 0 {
      emit("task.add", #{entity: name, kind: "dig", duration_s: $dig_s});
      emit("var.set", #{name: cell, value: 6});
      $height
      emit("entity.set_component", #{id: name, component: #{type: "shape", kind: "box", size: [1.9, h, 1.9], color: $marked}});
    } else {
      emit("message.show", #{text: #{key: "burrow.msg_closed"}, seconds: 2.5, role: "warning"});
    }
  }
  if s == 1 {
    let patch = "Patch " + text(i) + "_" + text(j);
    emit("entity.add", #{name: patch, position: [(i - $c) * 2.0, 0.0, (j - $c) * 2.0], components: [
      #{type: "shape", kind: "box", size: [1.8, 0.05, 1.8], color: $soil, solid: false},
      #{type: "task", kind: "farm", duration_s: $farm_s}]});
    emit("entity.set", #{id: patch, visible: false});
    emit("var.set", #{name: cell, value: 5});
  }
}""").substitute(dig_s=DIG_S, farm_s=FARM_S, c=CENTRE, marked=j3(MARKED), soil=j3(SOIL),
                 height=ring_height_rhai())


def script_cancel():
    """On `do_cancel`: a block marked for digging is left alone, a patch asked for is
    taken back."""
    return Rhai("""if variable("do_cancel") == 1 {
  emit("var.set", #{name: "do_cancel", value: 0});
  let i = whole(variable("cx"));
  let j = whole(variable("cy"));
  let cell = "s" + text(i) + "_" + text(j);
  let s = whole(variable(cell));
  if s == 6 {
    let name = "Block " + text(i) + "_" + text(j);
    emit("task.remove", #{entity: name});
    emit("var.set", #{name: cell, value: 0});
    $height
    $colour
    emit("entity.set_component", #{id: name, component: #{type: "shape", kind: "box", size: [1.9, h, 1.9], color: col}});
  }
  if s == 5 {
    emit("entity.remove", #{id: "Patch " + text(i) + "_" + text(j)});
    emit("var.set", #{name: cell, value: 1});
  }
}""").substitute(height=ring_height_rhai(), colour=earth_color_rhai())


def script_job():
    """On `want_job`: the selected worker gets the job, and keeps it as its own."""
    return Rhai("""if variable("want_job") > 0 {
  let j = whole(variable("want_job"));
  emit("var.set", #{name: "want_job", value: 0});
  let s = whole(variable("sel")) + 1;
  if variable("alive_" + text(s)) == 1 {
    let w = "Worker " + text(s);
    let jobs = ["haul"];
    if j == 1 { jobs = ["dig"]; }
    if j == 3 { jobs = ["farm"]; }
    if j == 4 { jobs = ["rest"]; }
    emit("worker.set", #{entity: w, jobs: jobs});
    emit("var.set", #{name: "job_" + text(id(w)), value: j});
  }
}""").substitute()


def script_done():
    """On `task_done`: a block dug is removed and its cell is open, a patch tilled shows, a
    root harvested goes to the store, a delivery feeds it, a rest clears the tiredness.
    Work tires: after six works a worker rests by itself, then takes its job again."""
    return Rhai("""let k = event.kind;
let who = event.who;
let wt = "tired_" + text(who);
let p = position(event.target);
let i = whole(round(p[0] / 2.0)) + $c;
let j = whole(round(p[2] / 2.0)) + $c;
let cell = "s" + text(i) + "_" + text(j);
if k == "dig" {
  emit("entity.remove", #{id: event.target});
  emit("var.set", #{name: cell, value: 1});
  emit("sound.emit", #{entity: who, level_db: 88.0, event: "burrow.dug"});
}
if k == "farm" {
  emit("entity.set", #{id: event.target, visible: true});
  emit("var.set", #{name: cell, value: 3});
}
if k == "haul" {
  emit("entity.remove", #{id: event.target});
  emit("var.set", #{name: cell, value: whole(variable(cell)) - 1});
  emit("worker.set", #{entity: who, jobs: ["deliver"]});
}
let jn = "haul";
let aj = whole(variable("job_" + text(who)));
if aj == 1 { jn = "dig"; }
if aj == 3 { jn = "farm"; }
if aj == 4 { jn = "rest"; }
if k == "deliver" {
  emit("var.set", #{name: "food", add: 1});
  emit("sound.emit", #{entity: who, level_db: 78.0, event: "burrow.stored"});
  if whole(variable(wt)) >= $tired {
    emit("worker.set", #{entity: who, jobs: ["rest"]});
  } else {
    emit("worker.set", #{entity: who, jobs: [jn]});
  }
}
if k == "rest" {
  emit("var.set", #{name: wt, value: 0});
  emit("worker.set", #{entity: who, jobs: [jn]});
}
if k == "dig" || k == "haul" || k == "farm" { emit("var.set", #{name: wt, add: 1}); }
if (k == "dig" || k == "farm") && whole(variable(wt)) + 1 >= $tired {
  emit("worker.set", #{entity: who, jobs: ["rest"]});
}""").substitute(c=CENTRE, tired=TIRED_MAX)


def script_day():
    """Every day: the colony eats (a root feeds two workers a day). Every root the store
    lacks at the meal costs a worker; with the last one, or with fewer than four left, the
    burrow is lost. The day after the last of the winter is the year's end: won."""
    return Rhai("""if variable("phase") == 1 {
  let day = whole(variable("day")) + 1;
  emit("var.set", #{name: "day", value: day});
  emit("var.set", #{name: "season", value: (day - 1) / $dps});
  let alive = whole(variable("alive"));
  let food = whole(variable("food")) - (alive + $fed - 1) / $fed;
  if food < 0 {
    let short = -food;
    let lost = 0;
    for k in 1..$workers1 {
      if short > 0 && variable("alive_" + text(k)) == 1 {
        emit("entity.remove", #{id: "Worker " + text(k)});
        emit("var.set", #{name: "alive_" + text(k), value: 0});
        short = short - 1;
        lost = lost + 1;
      }
    }
    food = 0;
    alive = alive - lost;
    if lost == 1 { emit("message.show", #{text: #{key: "burrow.msg_starved"}, seconds: 4, role: "warning"}); }
    if lost > 1 { emit("message.show", #{text: #{key: "burrow.msg_starved_many"}, seconds: 4, role: "warning"}); }
    emit("sound.emit", #{entity: "Store", level_db: 96.0, event: "burrow.starved"});
  }
  emit("var.set", #{name: "food", value: food});
  emit("var.set", #{name: "alive", value: alive});
  if alive <= 0 {
    emit("var.set", #{name: "over_reason", value: 1});
    emit("var.set", #{name: "phase", value: 2});
  } else if alive < $least {
    emit("var.set", #{name: "over_reason", value: 2});
    emit("var.set", #{name: "phase", value: 2});
  } else if day >= $days {
    emit("var.set", #{name: "phase", value: 3});
  }
}""").substitute(dps=DAYS_PER_SEASON, workers1=WORKERS + 1, days=TOTAL_DAYS, least=WORKERS_LEAST,
                 fed=FED_BY_A_ROOT)


def script_sprout():
    """Every day: in spring, summer and autumn a root sprouts on open ground by a seeded
    cast of the day and the cell, twice as often on tilled ground; the first morning of the
    winter the roots still standing wither. The cast mixes the day, the cell and the seed
    three times over (a prime modulus): one round kept the days too much alike, and the same
    three cells of the chamber sprouted every day."""
    return Rhai("""if variable("phase") == 1 {
  let day = whole(variable("day"));
  let season = (day - 1) / $dps;
  for i in 0..$n {
    for j in 0..$n {
      let cell = "s" + text(i) + "_" + text(j);
      let s = whole(variable(cell));
      let root = "Root " + text(i) + "_" + text(j);
      if season == 3 && (day - 1) % $dps == 0 && (s == 2 || s == 4) {
        emit("entity.remove", #{id: root});
        emit("var.set", #{name: cell, value: s - 1});
      }
      if season < 3 && (s == 1 || s == 3) {
        let h = (day * 7919 + i * 131 + j * 389 + $seed) % 2147483647;
        h = (h * 48271) % 2147483647;
        h = ((h ^ (h >> 15)) * 69621) % 2147483647;
        h = ((h ^ (h >> 13)) * 48271) % 2147483647;
        let chance = $sprout;
        if s == 3 { chance = $tilled; }
        if h % 100 < chance {
          emit("entity.add", #{name: root, position: [(i - $c) * 2.0, 0.0, (j - $c) * 2.0], components: [
            #{type: "shape", kind: "cylinder", size: [0.22, 0.5, 0.22], color: $root, solid: false},
            #{type: "task", kind: "haul", duration_s: $haul_s}]});
          emit("var.set", #{name: cell, value: s + 1});
        }
      }
    }
  }
}""").substitute(dps=DAYS_PER_SEASON, n=N, seed=SEED, sprout=SPROUT_PCT, tilled=SPROUT_TILLED_PCT,
                 c=CENTRE, root=j3(ROOT), haul_s=HAUL_S)


def script_hud():
    """Six times a second: what the HUD says of the selected worker, the halo over it, and
    the cursor's height over a block or over open ground."""
    return Rhai("""let s = whole(variable("sel"));
emit("var.set", #{name: "sel_num", value: s + 1});
if variable("alive_" + text(s + 1)) == 1 {
  let w = "Worker " + text(s + 1);
  emit("var.set", #{name: "sel_job", value: variable("job_" + text(id(w)))});
  emit("var.set", #{name: "sel_tired", value: variable("tired_" + text(id(w)))});
  let p = position(w);
  emit("entity.set", #{id: "Halo", position: [p[0], 1.15, p[2]], visible: true});
} else {
  emit("entity.set", #{id: "Halo", visible: false});
}
if variable("phase") == 1 {
  let i = whole(variable("cx"));
  let j = whole(variable("cy"));
  let s2 = whole(variable("s" + text(i) + "_" + text(j)));
  let y = 0.05;
  if s2 == 0 || s2 == 6 {
    $height
    y = h + 0.05;
  }
  emit("entity.set", #{id: "Cursor", position: [(i - $c) * 2.0, y, (j - $c) * 2.0]});
}""").substitute(height=ring_height_rhai(), c=CENTRE)


def script_phase():
    """On `phase`: the game's own words for its start and its end."""
    return Rhai("""if variable("phase") == 1 {
  emit("message.show", #{text: #{key: "burrow.msg_go"}, seconds: 4, role: "objective"});
}
if variable("phase") == 2 {
  emit("objective.set", #{id: "year", status: "failed"});
  emit("sound.emit", #{entity: "Store", level_db: 96.0, event: "burrow.lost"});
}
if variable("phase") == 3 {
  emit("objective.set", #{id: "year", status: "done"});
  emit("sound.emit", #{entity: "Store", level_db: 96.0, event: "burrow.won"});
}""").substitute()


def scripts():
    """The rules: id, when, source. A tick's scripts run in id order."""
    return [
        ("control", {"event": "tick", "period_ticks": 1}, script_control()),
        ("cursor", {"event": "tick", "period_ticks": 1}, script_cursor()),
        ("day", {"event": "tick", "period_ticks": DAY_TICKS}, script_day()),
        ("done", {"event": "task_done"}, script_done()),
        ("hud", {"event": "tick", "period_ticks": 6}, script_hud()),
        ("cancel", {"event": "var", "name": "do_cancel"}, script_cancel()),
        ("job", {"event": "var", "name": "want_job"}, script_job()),
        ("mark", {"event": "var", "name": "do_mark"}, script_mark()),
        ("phase", {"event": "var", "name": "phase"}, script_phase()),
        ("sprout", {"event": "tick", "period_ticks": DAY_TICKS}, script_sprout()),
        ("start", {"event": "start"}, script_start()),
    ]


# --------------------------------------------------------------------------------- the world


def step(command, **params):
    return [command, params]


def box(name, position, size, colour, solid=True, visible=None, tags=None):
    components = [{"type": "shape", "kind": "box", "size": size, "color": colour, "solid": solid}]
    if tags:
        components.append({"type": "tags", "tags": tags})
    entity = {"name": name, "position": position, "components": components}
    out = [step("entity.add", **entity)]
    if visible is False:
        out.append(step("entity.set", id=name, visible=False))
    return out


def world_commands():
    out = []
    # Noon on a summer's day: the sun high, short shadows.
    out.append(step("terrain.set", kind="flat", size_m=64, cell_m=2))
    out.append(step("environment.set", time_of_day_h=12.5, day_of_year=172, cloud_cover=0.25,
                    wind_speed_mps=1.0))
    out.append(step("sound.set", enabled=True))
    # From above, the whole hill and the meadow round it.
    out.append(step("entity.add", name="Hill", position=[0.0, 0.0, 0.0]))
    out.append(step("camera.set", mode="top_down", target="Hill", projection="orthographic",
                    height_m=25.0))
    # The meadow the hill stands on: a thin green slab over the flat ground.
    out += box("Meadow", [0.0, -0.01, 0.0], [64.0, 0.02, 64.0], MEADOW, solid=False)

    # The hill: a block of earth a cell, higher towards the middle, the chamber open.
    for i, j in HILL:
        if (i, j) in CHAMBER_CELLS:
            continue
        out += box(f"Block {i}_{j}", [world_x(i), 0.0, world_z(j)], [1.9, block_h(i, j), 1.9],
                   earth_color(i, j), tags=["earth"])

    # The nest where the workers rest, and the store they bring the roots to.
    nx, nz = world_x(NEST[0]), world_z(NEST[1])
    out.append(step("entity.add", name="Nest pad", position=[nx, 0.0, nz], components=[
        {"type": "shape", "kind": "cylinder", "size": [1.8, 0.06, 1.8], "color": STRAW,
         "solid": False}]))
    out.append(step("entity.add", name="Nest", position=[nx, 0.0, nz], components=[
        {"type": "shape", "kind": "cylinder", "size": [0.9, 0.22, 0.9], "color": STRAW},
        {"type": "tags", "tags": ["nest"]},
        {"type": "task", "kind": "rest", "duration_s": REST_S, "repeat": True, "slots": WORKERS}]))
    sx, sz = world_x(STORE[0]), world_z(STORE[1])
    out.append(step("entity.add", name="Store pad", position=[sx, 0.0, sz], components=[
        {"type": "shape", "kind": "cylinder", "size": [1.8, 0.06, 1.8], "color": TEAL,
         "solid": False}]))
    out.append(step("entity.add", name="Store", position=[sx, 0.0, sz], components=[
        {"type": "shape", "kind": "box", "size": [0.8, 0.5, 0.8], "color": WOOD},
        {"type": "tags", "tags": ["store"]},
        {"type": "task", "kind": "deliver", "duration_s": DELIVER_S, "repeat": True,
         "slots": WORKERS}]))

    # The colony: six small workers that walk the hill over the navigation mesh. They
    # gather by themselves (`start` gives them the job) until the keeper says otherwise.
    for k, (dx, dz) in enumerate(WORKER_AT, start=1):
        out.append(step("entity.add", name=f"Worker {k}", position=[dx, 0.0, dz], components=[
            {"type": "character", "height_m": 0.9, "radius_m": 0.3, "eye_height_m": 0.7,
             "walk_speed_mps": 4.0, "run_speed_mps": 4.0, "max_slope_deg": 45.0},
            {"type": "behaviour", "path": "nav"},
            {"type": "worker", "jobs": ["haul"], "reach_m": 2.0},
            {"type": "tags", "tags": ["worker"]}]))
    # The keeper: the one whose keys the scripts read. Out of the picture.
    out.append(step("entity.add", name="Keeper", position=[40.0, 0.0, 40.0], components=[
        {"type": "character"}]))

    # The cursor over the grid and the halo over the selected worker.
    out += box("Cursor", [0.0, 0.05, 0.0], [1.96, 0.04, 1.96], AMBER, solid=False)
    out.append(step("entity.add", name="Halo", position=[WORKER_AT[0][0], 1.15, WORKER_AT[0][1]],
                    components=[{"type": "shape", "kind": "cylinder", "size": [0.9, 0.04, 0.9],
                                 "color": CYAN, "solid": False}]))

    # The rules' state. A cell: -1 off the hill, 0 earth, 1 open, 2 open with a root, 3
    # tilled, 4 tilled with a root, 5 a patch a farmer is asked to till, 6 marked for digging.
    # The cells round the grid are named too, so a neighbour is always a variable.
    vars_ = {"phase": 0, "day": 0, "season": 0, "food": FOOD_START, "alive": WORKERS,
             "cx": CENTRE, "cy": CENTRE, "hx": 0, "hy": 0, "sel": 0, "sel_num": 1, "sel_job": 2,
             "sel_tired": 0, "over_reason": 0, "do_mark": 0, "do_cancel": 0, "want_job": 0}
    for i in range(-1, N + 1):
        for j in range(-1, N + 1):
            state = -1
            if in_hill(i, j):
                state = 1 if (i, j) in CHAMBER_CELLS else 0
            vars_[f"s{i}_{j}"] = state
    for k in range(1, WORKERS + 1):
        vars_[f"alive_{k}"] = 1
    for name, value in vars_.items():
        out.append(step("var.set", name=name, value=value))

    out.append(step("objective.add", id="year",
                    title="Last a year: four seasons, four workers or more"))
    for id_, when, source in scripts():
        out.append(step("script.add", id=id_, when=when, source=source))
    return out


# ------------------------------------------------------------------------------- the plays


class Keeper:
    """The keeper's keys, as `sim.input` gives them to the character the scripts read: the
    same records the window sends for the bindings. A key is down for one tick and up the
    next, so a cursor axis moves its cell once and a button turns on once."""

    def __init__(self):
        self.lines = []
        self.cx, self.cy = CENTRE, CENTRE
        self.sel = 0

    def tap(self, action, value=True):
        self.lines.append(step("sim.input", entity="Keeper", actions={action: value}))
        self.lines.append(step("sim.step", ticks=1))
        self.lines.append(step("sim.input", entity="Keeper", actions={}))
        self.lines.append(step("sim.step", ticks=1))

    def move_to(self, i, j):
        while self.cx != i:
            self.tap("cursor_x", 1.0 if i > self.cx else -1.0)
            self.cx += 1 if i > self.cx else -1
        while self.cy != j:
            self.tap("cursor_y", 1.0 if j > self.cy else -1.0)
            self.cy += 1 if j > self.cy else -1

    def select(self, k):
        while self.sel != k:
            self.tap("next_worker")
            self.sel = (self.sel + 1) % WORKERS


def dig_order():
    """The hill's earth, from the chamber outwards: nearer the centre first."""
    return sorted((c for c in HILL if c not in CHAMBER_CELLS),
                  key=lambda c: ((c[0] - CENTRE) ** 2 + (c[1] - CENTRE) ** 2, c))


def beside_open(cell, open_cells):
    i, j = cell
    return any((i + di, j + dj) in open_cells for di, dj in ((1, 0), (-1, 0), (0, 1), (0, -1)))


def till_order():
    """Ground for the farmer: the chamber first, then what the diggers open."""
    return CHAMBER_CELLS[:] + dig_order()


def playthrough():
    """A game won with the keys: two diggers open the hill from the chamber outwards, three
    workers gather by themselves, a farmer tills what is open; the winter is waited out.
    Each day three blocks are marked, each next to ground dug the day before."""
    lines = [step("var.set", name="phase", value=1)]
    k = Keeper()
    k.select(0)
    k.tap("job_dig")
    k.select(1)
    k.tap("job_dig")
    k.select(5)
    k.tap("job_farm")
    lines += k.lines
    k.lines = []
    open_cells = set(CHAMBER_CELLS)
    earth = dig_order()
    ground = till_order()
    dug = []
    tilled = []
    for day in range(TOTAL_DAYS):
        marked = []
        for cell in earth:
            if len(marked) == 3 or day >= 9:
                break
            if cell not in dug and beside_open(cell, open_cells):
                marked.append(cell)
        for cell in marked:
            k.move_to(*cell)
            k.tap("mark")
        dug += marked
        if day >= 2:
            done = []
            for cell in ground:
                if len(done) == 2 or cell in tilled:
                    continue
                if cell in open_cells and (day >= 6 or cell not in dug):
                    k.move_to(*cell)
                    k.tap("mark")
                    done.append(cell)
            tilled += done
        lines += k.lines
        k.lines = []
        lines.append(step("sim.step", ticks=DAY_TICKS))
        open_cells |= set(marked)
    return lines


def lose():
    """A colony left alone: nobody digs, the chamber's few roots do not feed six workers."""
    return [step("var.set", name="phase", value=1),
            step("sim.step", ticks=DAY_TICKS * (TOTAL_DAYS + 1))]


# ------------------------------------------------------------------------- the project


def var_eq(name, value):
    return {"var": name, "op": "==", "value": value}


def sound_event(loudness_db, name, file):
    """A sound the pack's scripts start at a thing (`sound.emit`), heard over the hill."""
    return {"loudness_db": loudness_db,
            "layers": [{"name": name, "files": [file], "distance_m": [0, 0, 40, 60]}]}


# Play again: the world from its file, straight into play (`phase` 1 is what Play sets).
PLAY_AGAIN = {"op": "restart", "then": [
    {"command": "var.set", "params": {"name": "phase", "value": 1}}]}


def project_files():
    files = {}
    files["pack.json"] = {
        "gamecraft_pack": 1,
        "id": ID,
        "name": NAME,
        "version": "0.1.0",
        "worlds": ["hill"],
        "license": "MIT",
        "hud": {"profiles": [f"hud/{ID}.json"], "default": ID},
        # What is heard (`tools/make_sounds.py` writes the files): a block dug out, a root
        # brought in, a meal the store came up short of, the year won, the burrow lost.
        "sounds": {"events": {
            "burrow.dug": sound_event(88.0, "crunch", "assets/audio/dug.wav"),
            "burrow.stored": sound_event(78.0, "pop", "assets/audio/stored.wav"),
            "burrow.starved": sound_event(96.0, "sink", "assets/audio/starved.wav"),
            "burrow.won": sound_event(96.0, "jingle", "assets/audio/won.wav"),
            "burrow.lost": sound_event(96.0, "womp", "assets/audio/lost.wav"),
        }},
    }
    # The keys: the pack's own actions over the grid, and the engine's own actions unbound
    # (a keeper walks nowhere): the pause menu lists the pack's (`bound_only`).
    actions = [
        ("cursor_x", "axis", "Move the cursor east and west",
         [{"input": "KeyD", "scale": 1}, {"input": "KeyA", "scale": -1}, {"input": "PadLeftStickX"}]),
        ("cursor_y", "axis", "Move the cursor north and south",
         [{"input": "KeyS", "scale": 1}, {"input": "KeyW", "scale": -1},
          {"input": "PadLeftStickY", "scale": -1}]),
        ("mark", "button", "Mark earth to dig, or ground to till",
         [{"input": "Space"}, {"input": "PadSouth"}]),
        ("cancel", "button", "Take a mark back", [{"input": "KeyX"}, {"input": "PadEast"}]),
        ("job_dig", "button", "The selected worker digs", [{"input": "Digit1"}, {"input": "PadNorth"}]),
        ("job_haul", "button", "The selected worker hauls roots", [{"input": "Digit2"}]),
        ("job_farm", "button", "The selected worker tills ground", [{"input": "Digit3"}]),
        ("job_rest", "button", "The selected worker rests", [{"input": "Digit4"}]),
        ("next_worker", "button", "Select the next worker",
         [{"input": "Tab"}, {"input": "KeyQ"}, {"input": "PadRightTrigger"}]),
    ]
    unbound = ["aim", "fire", "flashlight", "focus", "interact", "map", "map_erase", "map_tool",
               "move_forward", "move_right", "pace_adjust", "raise_held", "toggle_view", "vault",
               "run", "jump"] + [f"weapon_slot_{n}" for n in range(1, 9)] + ["weapon_switch"]
    files["controls.json"] = {
        "gamecraft_controls": 1,
        "actions": [{"name": name, "kind": kind, "label": label, "group": "burrow", "bindings": bindings}
                    for name, kind, label, bindings in actions],
        "bindings": {name: [] for name in unbound},
    }

    hud_colour = [1, 1, 1, 1]
    soft = [0.93, 0.95, 0.98, 0.85]
    playing = {"bind": "var.phase", "op": "==", "value": 1}

    def text(anchor, offset, size, bind, fmt=None, when=None, colour=None):
        w = {"kind": "text", "anchor": anchor, "offset": offset, "size": size, "bind": bind}
        if fmt is not None:
            w["format"] = fmt
        if when is not None:
            w["when"] = when
        w["color"] = colour or soft
        return w

    def season(number, key):
        return text("top_left", [0.03, 0.115], 0.028, "var.season", {"key": key},
                    {"all": [playing, {"bind": "var.season", "op": "==", "value": number}]})

    def job(number, key):
        # Offsets are shares of the frame's height: "Worker 6: " ends at 0.23 of it.
        return text("bottom_left", [0.25, -0.05], 0.03, "var.sel_job", {"key": key},
                    {"all": [playing, {"bind": "var.sel_job", "op": "==", "value": number}]})

    files[f"hud/{ID}.json"] = {
        "gamecraft_hud": 1,
        "id": ID,
        "name": NAME,
        "inventory_rounds": False,
        "widgets": [
            text("top_left", [0.03, 0.05], 0.05, "var.day", {"key": "burrow.hud_day"}, playing,
                 hud_colour),
            season(0, "burrow.season0"), season(1, "burrow.season1"),
            season(2, "burrow.season2"), season(3, "burrow.season3"),
            text("top_right", [-0.03, 0.05], 0.05, "var.food", {"key": "burrow.hud_food"},
                 playing, hud_colour),
            text("top_right", [-0.03, 0.115], 0.028, "var.alive", {"key": "burrow.hud_workers"},
                 playing),
            text("bottom_left", [0.03, -0.05], 0.034, "var.sel_num",
                 {"key": "burrow.hud_selected"}, playing, hud_colour),
            job(1, "burrow.job1"), job(2, "burrow.job2"), job(3, "burrow.job3"),
            job(4, "burrow.job4"),
            text("bottom_right", [-0.03, -0.05], 0.03, "var.sel_tired",
                 {"key": "burrow.hud_tired"}, playing, soft),
            # The hint has a line of its own, under the row of the selected worker.
            text("bottom", [0.0, -0.1], 0.027, "var.day", {"key": "burrow.hud_hint"}, playing),
            {"kind": "notices", "anchor": "top", "offset": [0.0, 0.2], "size": 0.03,
             "lines": 3, "fade_s": 0.5, "backing": [0.08, 0.1, 0.16, 0.55]},
        ],
    }

    rules = [f"burrow.rules{k}" for k in range(1, 7)]
    files["menus/start.json"] = {
        "gamecraft_menu": 1,
        "id": "start",
        "pause": True,
        "opens": var_eq("phase", 0),
        "screens": [{
            "id": "start",
            "title": {"key": "burrow.title"},
            "columns": [{"width": 0.8, "items":
                         [{"kind": "text", "id": f"rules{k}", "text": {"key": key}}
                          for k, key in enumerate(rules, start=1)] +
                         [{"kind": "button", "id": "play", "text": {"key": "menu.play"}, "space": 1,
                           "act": {"op": "command", "command": "var.set",
                                   "params": {"name": "phase", "value": 1}}},
                          {"kind": "button", "id": "settings", "text": {"key": "menu.settings"},
                           "act": {"op": "open", "menu": "settings"}}]}],
            "foot": {"refusal": True, "items": [
                {"kind": "button", "id": "quit", "text": {"key": "menu.quit"},
                 "act": {"op": "quit"}}]},
        }],
    }
    files["menus/pause.json"] = {
        "gamecraft_menu": 1,
        "id": "pause",
        "pause": True,
        "screens": [{
            "id": "pause",
            "title": {"key": "menu.paused"},
            "columns": [
                {"width": 0.3, "items": [
                    {"kind": "button", "id": "resume", "text": {"key": "menu.resume"},
                     "act": {"op": "resume"}},
                    {"kind": "choice", "id": "language", "setting": "language",
                     "heading": {"key": "menu.language"}, "max_rows": 6, "min_rows": 2},
                ]},
                {"width": 0.4, "items": [
                    {"kind": "choice", "id": "text_size", "setting": "text_size",
                     "heading": {"key": "menu.text_size"}},
                    {"kind": "choice", "id": "palette", "setting": "palette",
                     "heading": {"key": "menu.colours"}},
                    {"kind": "choice", "id": "reduce_motion", "setting": "reduce_motion",
                     "heading": {"key": "menu.reduce_motion"}},
                    {"kind": "slider", "id": "master", "bus": "master",
                     "heading": {"key": "menu.volume"}},
                    {"kind": "slider", "id": "music", "bus": "music"},
                    {"kind": "slider", "id": "effects", "bus": "effects"},
                ]},
                {"width": 0.3, "items": [
                    {"kind": "bindings", "id": "controls", "heading": {"key": "menu.controls"},
                     "bound_only": True},
                ]},
            ],
            "foot": {"refusal": True, "items": [
                {"kind": "button", "id": "again", "text": {"key": "burrow.again"},
                 "act": PLAY_AGAIN},
                {"kind": "button", "id": "quit", "text": {"key": "menu.quit"},
                 "act": {"op": "quit"}},
            ]},
        }],
    }
    files["menus/won.json"] = {
        "gamecraft_menu": 1,
        "id": "won",
        "pause": True,
        "opens": var_eq("phase", 3),
        "screens": [{
            "id": "won",
            "title": {"key": "burrow.won"},
            "columns": [{"items": [
                {"kind": "text", "id": "score",
                 "text": {"key": "burrow.won_score",
                          "args": {"food": {"bind": "var.food"}, "workers": {"bind": "var.alive"}}}},
                {"kind": "button", "id": "again", "text": {"key": "burrow.again"},
                 "act": PLAY_AGAIN},
                {"kind": "button", "id": "quit", "text": {"key": "menu.quit"},
                 "act": {"op": "quit"}},
            ]}],
        }],
    }

    def gameover(menu_id, reason, why_key):
        return {
            "gamecraft_menu": 1,
            "id": menu_id,
            "pause": True,
            "opens": {"all": [var_eq("phase", 2), var_eq("over_reason", reason)]},
            "screens": [{
                "id": menu_id,
                "title": {"key": "burrow.over"},
                "columns": [{"items": [
                    {"kind": "text", "id": "why", "text": {"key": why_key}},
                    {"kind": "button", "id": "again", "text": {"key": "burrow.again"},
                     "act": PLAY_AGAIN},
                    {"kind": "button", "id": "quit", "text": {"key": "menu.quit"},
                     "act": {"op": "quit"}},
                ]}],
            }],
        }

    files["menus/gameover.json"] = gameover("gameover", 1, "burrow.over_starved")
    files["menus/gameover-few.json"] = gameover("gameover-few", 2, "burrow.over_few")

    en = {
        "_lang": "en",
        "burrow.title": NAME,
        "burrow.rules1": "A colony of six workers lives in a chamber under a hill.",
        "burrow.rules2": "Roots sprout on dug ground in spring, summer and autumn; haulers bring them to the store.",
        "burrow.rules3": "Mark earth next to your tunnels to dig it out: more ground, more roots.",
        "burrow.rules4": "Mark open ground to till it: twice the roots there.",
        "burrow.rules5": "A root feeds two workers a day. Each root the store lacks at a meal costs a worker.",
        "burrow.rules6": "Last four seasons. Below four workers the burrow is lost. Nothing grows in winter.",
        "burrow.again": "Play again",
        "burrow.won": "The year is over",
        "burrow.won_score": "The colony lasted: {workers} workers and {food} roots left",
        "burrow.over": "The burrow is lost",
        "burrow.over_starved": "The last worker starved",
        "burrow.over_few": "Fewer than four workers were left",
        "burrow.hud_day": "Day {value} of 12",
        "burrow.season0": "Spring",
        "burrow.season1": "Summer",
        "burrow.season2": "Autumn",
        "burrow.season3": "Winter",
        "burrow.hud_food": "Store {value}",
        "burrow.hud_workers": "Workers {value}",
        "burrow.hud_selected": "Worker {value}:",
        "burrow.job1": "digs",
        "burrow.job2": "hauls roots",
        "burrow.job3": "tills ground",
        "burrow.job4": "rests",
        "burrow.hud_tired": "tired {value} of 6",
        "burrow.hud_hint": "WASD: cursor · Space: dig or till · 1–4: job · Tab: next worker",
        "burrow.msg_go": "Mark earth next to the chamber. Your workers gather roots by themselves.",
        "burrow.msg_closed": "Dig next to an open cell",
        "burrow.msg_starved": "The store came up short: a worker starved",
        "burrow.msg_starved_many": "The store came up short: workers starved",
    }
    nl = {
        "_lang": "nl-BE",
        "burrow.title": NAME,
        "burrow.rules1": "Een kolonie van zes werkers leeft in een kamer onder een heuvel.",
        "burrow.rules2": "Wortels groeien op uitgegraven grond in lente, zomer en herfst; halers brengen ze naar het depot.",
        "burrow.rules3": "Markeer aarde naast je gangen om uit te graven: meer grond, meer wortels.",
        "burrow.rules4": "Markeer open grond om om te spitten: daar tweemaal zoveel wortels.",
        "burrow.rules5": "Een wortel voedt twee werkers per dag. Elke wortel die het depot tekortkomt bij een maaltijd kost een werker.",
        "burrow.rules6": "Overleef vier seizoenen. Minder dan vier werkers: de burcht is verloren. In de winter groeit niets.",
        "burrow.again": "Opnieuw spelen",
        "burrow.won": "Het jaar is om",
        "burrow.won_score": "De kolonie heeft het gered: {workers} werkers en {food} wortels over",
        "burrow.over": "De burcht is verloren",
        "burrow.over_starved": "De laatste werker is verhongerd",
        "burrow.over_few": "Minder dan vier werkers over",
        "burrow.hud_day": "Dag {value} van 12",
        "burrow.season0": "Lente",
        "burrow.season1": "Zomer",
        "burrow.season2": "Herfst",
        "burrow.season3": "Winter",
        "burrow.hud_food": "Depot {value}",
        "burrow.hud_workers": "Werkers {value}",
        "burrow.hud_selected": "Werker {value}:",
        "burrow.job1": "graaft",
        "burrow.job2": "haalt wortels",
        "burrow.job3": "spit grond om",
        "burrow.job4": "rust",
        "burrow.hud_tired": "moe {value} van 6",
        "burrow.hud_hint": "WASD: cursor · Spatie: graven of spitten · 1–4: job · Tab: volgende werker",
        "burrow.msg_go": "Markeer aarde naast de kamer. Je werkers halen wortels vanzelf.",
        "burrow.msg_closed": "Graaf naast een open cel",
        "burrow.msg_starved": "Het depot kwam tekort: een werker is verhongerd",
        "burrow.msg_starved_many": "Het depot kwam tekort: werkers zijn verhongerd",
    }
    files["lang/en.json"] = {"gamecraft_lang": 1, "lang": en.pop("_lang"), "messages": en}
    files["lang/nl-BE.json"] = {"gamecraft_lang": 1, "lang": nl.pop("_lang"), "messages": nl}
    return files


def write_json(path, value):
    """JSON with two spaces of indent, or one command a line for a list of `[command, params]`."""
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8") as f:
        if isinstance(value, list) and value and isinstance(value[0], list):
            f.write("[\n")
            for i, (command, params) in enumerate(value):
                comma = "," if i + 1 < len(value) else ""
                f.write(" " + json.dumps([command, params], ensure_ascii=False) + comma + "\n")
            f.write("]\n")
        else:
            json.dump(value, f, indent=2, ensure_ascii=False)
            f.write("\n")


def main():
    for id_, _, source in scripts():
        assert len(source) <= 2000, f"script {id_} is {len(source)} characters (at most 2000)"
    write_json(os.path.join(PACK, "build.json"), world_commands())
    write_json(os.path.join(PACK, "playthrough.json"), playthrough())
    write_json(os.path.join(PACK, "lose.json"), lose())
    for rel, value in project_files().items():
        write_json(os.path.join(PROJECT, rel), value)
    sizes = ", ".join(f"{i} {len(s)}" for i, _, s in scripts())
    print(f"wrote build.json ({len(world_commands())} steps), playthrough.json, lose.json and"
          f" the project's pack files; scripts: {sizes}")


if __name__ == "__main__":
    main()
