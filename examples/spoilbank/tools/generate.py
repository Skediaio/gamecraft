#!/usr/bin/env python3
"""Writes everything of the Spoilbank example except its world and its sounds.

    python3 examples/spoilbank/tools/generate.py

Writes, under examples/spoilbank:

    build.json                       the commands that build the world and its rules (what
                                     `run --new --script build.json` makes of it is
                                     world.gamecraft, written by tools/make_project.sh)
    pack.json, controls.json, hud/, menus/, lang/

The world's commands are tools/quarry.py's and its machines tools/machines.py's, so every
tool builds the same world. Every number is fixed in the code: the same script writes the
same files every time, so the committed world is what the script builds. The sounds are
tools/make_sounds.py's; the player's model is a copy of the engine's mannequin.
"""

import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
GAME = os.path.abspath(os.path.join(HERE, ".."))
sys.path.insert(0, HERE)
import machines  # noqa: E402
import quarry  # noqa: E402

HUD_ID = "spoilbank"


def build():
    return quarry.all_commands()


# ---------------------------------------------------------------------------------------------
# The pack's files


def controls():
    """The keys of the game. The driving keys are the engine's own, installed while the
    player sits in a driver's seat (`design/controls.md`, *Driving*): the pack repeats them
    to add the arrow keys, and unbinds what of a walker's, a shooter's and a map's the game
    does not use. Getting in and out is E (the engine also binds F, a tool's key here).
    The pack's own actions are the four axes that drive the machines' tools from the
    driver's seat, two keys each (`machines.ACTIONS`: the seats' `controls` name them), the
    job board (`jobs`) and the shop (`shop`)."""
    off = {name: [] for name in (
        "move_forward", "move_right", "run", "jump", "vault", "crouch", "prone", "stance_cycle",
        "stance_up", "stance_down", "stance_adjust", "pace_adjust", "lean_left", "lean_right",
        "lean_adjust", "fire", "aim", "focus", "reload", "fire_mode", "zero_up", "zero_down",
        "hold_breath", "flashlight", "weapon_switch", "weapon_previous", "weapon_slot_1",
        "weapon_slot_2", "weapon_slot_3", "weapon_slot_4", "weapon_slot_5", "weapon_slot_6",
        "weapon_slot_7", "weapon_slot_8", "raise_held", "toggle_view", "gear_up", "gear_down",
        "clutch", "inventory", "inventory_take", "inventory_take_all", "inventory_drop",
        "inventory_fold", "inventory_split", "map", "map_tool", "map_erase", "game_master")}
    off.update({
        "throttle": [{"input": "KeyW", "scale": 1}, {"input": "ArrowUp", "scale": 1},
                     {"input": "KeyS", "scale": -1}, {"input": "ArrowDown", "scale": -1},
                     {"input": "PadLeftStickY", "scale": 1}],
        "steer": [{"input": "KeyA", "scale": 1}, {"input": "ArrowLeft", "scale": 1},
                  {"input": "KeyD", "scale": -1}, {"input": "ArrowRight", "scale": -1},
                  {"input": "PadLeftStickX", "scale": -1}],
        "brake": [{"input": "Space", "scale": 1}, {"input": "PadSouth", "scale": 1}],
        # H is the bucket's now: the handbrake keeps Left Shift and the pad.
        "handbrake": [{"input": "ShiftLeft", "scale": 1}, {"input": "PadRightThumb", "scale": 1}],
        "interact": [{"input": "KeyE"}, {"input": "PadWest"}],
    })
    pads = {"tool_lift": "PadRightStickY", "swing": "PadRightStickX"}
    tools = []
    for name, label, up, down in machines.ACTIONS:
        keys = [{"input": up, "scale": 1}, {"input": down, "scale": -1}]
        if name in pads:
            keys.append({"input": pads[name], "scale": -1 if name == "swing" else 1})
        tools.append({"name": name, "kind": "axis", "label": label, "group": "vehicles",
                      "bindings": keys})
    return {
        "gamecraft_controls": 1,
        "actions": tools + [
            {"name": "jobs", "kind": "button", "label": "The job board",
             "group": "interface", "bindings": [{"input": "KeyJ"}, {"input": "PadEast"}]},
            {"name": "shop", "kind": "button", "label": "The shop",
             "group": "interface", "bindings": [{"input": "KeyK"}, {"input": "PadLeftThumb"}]},
        ],
        "bindings": off,
    }


def hud():
    """The HUD of the working site: the money, the job on hand and how far it is, the
    machine's readings, what its tool holds and the keys of its tool. Everything is drawn
    from world variables, so the same numbers are in `world.inspect` and in the state
    hash."""
    white = [1, 1, 1, 1]
    soft = [0.93, 0.95, 0.98, 0.85]
    orange = [1.0, 0.62, 0.18, 1]
    yellow = [0.98, 0.80, 0.22, 1]
    ink = [0, 0, 0, 0.41]
    working = {"bind": "var.phase", "op": "==", "value": 1}

    def when(*conditions):
        return {"all": [working, *conditions]}

    def v(name, op, value):
        return {"bind": f"var.{name}", "op": op, "value": value}

    def bound(name):
        return {"bind": f"var.{name}"}

    def text(anchor, offset, size, color, key, args=None, conditions=(), backing=None,
             **more):
        words = {"key": key}
        if args:
            words["args"] = args
        widget = {"kind": "text", "anchor": anchor, "offset": offset, "size": size,
                  "when": when(*conditions), "color": color, "format": words}
        if backing:
            widget["backing"] = backing
        widget.update(more)
        return widget

    on_foot = v("machine", "==", "")
    driving = v("machine", "!=", "")
    hint = [0.08, 0.1, 0.16, 0.6]
    gear = {"kind": "text", "anchor": "bottom_right", "offset": [-0.03, -0.115], "size": 0.034,
            "bind": "vehicle.gear", "when": when(driving), "color": soft, "backing": ink,
            "format": "{0}", "bands": [
                [0.5, {"key": "hud.gear_forward", "args": {"gear": {"bind": "vehicle.gear"}}}],
                [-0.5, {"key": "hud.gear_neutral"}], [-1.5, {"key": "hud.gear_reverse"}]]}
    return {
        "gamecraft_hud": 1, "id": HUD_ID, "name": "Spoilbank",
        "inventory_rounds": False,
        "widgets": [
            # The money, always while the site works.
            text("top_right", [-0.03, 0.04], 0.04, yellow, "sb.hud_cash", {"cash": bound("cash")},
                 backing=ink),
            # The job on hand and how far it is; without one, where the board is.
            text("top_left", [0.03, 0.04], 0.036, soft, "sb.hud_job1", conditions=(v("job", "==", 1),)),
            text("top_left", [0.03, 0.04], 0.036, soft, "sb.hud_job2", conditions=(v("job", "==", 2),)),
            text("top_left", [0.03, 0.04], 0.036, soft, "sb.hud_job3", conditions=(v("job", "==", 3),)),
            text("top_left", [0.03, 0.04], 0.036, soft, "sb.hud_nojob", conditions=(v("job", "==", 0),)),
            text("top_left", [0.03, 0.085], 0.03, orange, "sb.hud_prog1", {"n": bound("hauled_m3")},
                 conditions=(v("job", "==", 1),)),
            text("top_left", [0.03, 0.085], 0.03, orange, "sb.hud_prog2", {"n": bound("level_ok")},
                 conditions=(v("job", "==", 2),)),
            text("top_left", [0.03, 0.085], 0.03, orange, "sb.hud_prog3", {"n": bound("filled_m3")},
                 conditions=(v("job", "==", 3),)),
            # The machine's readings: the speed, the gear and the engine (the engine's
            # dashboard), and what is on board.
            {"kind": "text", "anchor": "bottom_right", "offset": [-0.03, -0.04], "size": 0.07,
             "bind": "vehicle.speed_kmh", "when": when(driving), "color": white,
             "format": "{0} km/h", "backing": ink},
            gear,
            {"kind": "bar", "anchor": "bottom_right", "offset": [-0.03, -0.16], "size": 0.012,
             "bind": "vehicle.engine_rpm", "when": when(driving), "range": [0, 2300],
             "length": 0.2, "color": [0.95, 0.45, 0.12, 0.95], "back_color": [0.08, 0.09, 0.14, 0.6]},
            # What the machine's tool holds and how it stands (the rules read it from the
            # world six times a second): the bucket's fill, the body's load and tip, the
            # blade's height over the ground.
            text("bottom_left", [0.03, -0.04], 0.034, soft, "sb.hud_bucket",
                 {"pct": bound("fill_pct"), "m3": bound("load_m3")},
                 conditions=(v("kind", "==", 1),), backing=ink),
            text("bottom_left", [0.03, -0.04], 0.034, soft, "sb.hud_load",
                 {"m3": bound("load_m3")}, conditions=(v("kind", "==", 2),), backing=ink),
            text("bottom_left", [0.03, -0.085], 0.034, soft, "sb.hud_tip",
                 {"deg": bound("tip_deg")}, conditions=(v("kind", "==", 2),), backing=ink),
            text("bottom_left", [0.03, -0.04], 0.034, soft, "sb.hud_blade",
                 {"cm": bound("blade_cm")}, conditions=(v("kind", "==", 3),), backing=ink),
            # The keys of this machine's tool (the rules' `hint`).
            text("bottom", [0.0, -0.11], 0.03, orange, "sb.hint1", conditions=(v("hint", "==", 1),),
                 backing=hint),
            text("bottom", [0.0, -0.11], 0.03, orange, "sb.hint2", conditions=(v("hint", "==", 2),),
                 backing=hint),
            text("bottom", [0.0, -0.11], 0.03, orange, "sb.hint3", conditions=(v("hint", "==", 3),),
                 backing=hint),
            text("bottom", [0.0, -0.11], 0.034, soft, "sb.hint5", conditions=(v("hint", "==", 5),),
                 backing=hint),
            # The notices of the rules, under the job block (its second line ends at 0.13 of
            # the height): a hint over it hid the job's progress in the first stills.
            {"kind": "notices", "anchor": "top", "offset": [0.0, 0.145], "size": 0.03, "lines": 3,
             "fade_s": 0.5, "backing": [0.08, 0.1, 0.16, 0.55]},
        ],
    }


def button(item_id, key, act, when=None, **more):
    out = {"kind": "button", "id": item_id, "text": {"key": key}, "act": act}
    if when:
        out["when"] = when
    out.update(more)
    return out


def text_item(item_id, key, args=None, when=None, **more):
    words = {"key": key}
    if args:
        words["args"] = args
    out = {"kind": "text", "id": item_id, "text": words}
    if when:
        out["when"] = when
    out.update(more)
    return out


def var(name):
    return {"bind": f"var.{name}"}


def command(command, **params):
    return {"op": "command", "command": command, "params": params}


def set_var(name, value):
    return command("var.set", name=name, value=value)


def var_is(name, op, value):
    return {"var": name, "op": op, "value": value}


def all_of(*conditions):
    return {"all": list(conditions)}


def screen(menu_id, title, items, card=False, tint=None, foot=None, widths=None):
    columns = []
    if widths is None:
        columns.append({"items": items})
    else:
        for width, column in zip(widths, items):
            columns.append({"width": width, "items": column})
    out = {"id": menu_id, "title": {"key": title}, "columns": columns}
    if card:
        out["card"] = True
    if tint:
        out["tint"] = tint
    out["foot"] = {"refusal": True, "items": foot or []}
    return out


def menu(menu_id, opens=None, screens=()):
    out = {"gamecraft_menu": 1, "id": menu_id, "pause": True, "screens": list(screens)}
    if opens:
        out["opens"] = opens
    return out


JOB_LINES = ("sb.job1", "sb.job2", "sb.job3")
JOB_STATE = ("sb.job_state1", "sb.job_state2", "sb.job_state3")
JOB_PROGRESS = ({"n": var("hauled_m3")}, {"n": var("level_ok")}, {"n": var("filled_m3")})


def jobs_menu():
    items = [text_item("intro", "sb.jobs_intro")]
    for n in (1, 2, 3):
        items.append(text_item(f"job{n}", JOB_LINES[n - 1], space=1))
        items.append(text_item(f"state{n}", JOB_STATE[n - 1], JOB_PROGRESS[n - 1],
                               when=all_of(var_is("job", "==", n), var_is(f"job{n}_done", "==", 0))))
        items.append(text_item(f"done{n}", "sb.job_is_done",
                               when=var_is(f"job{n}_done", "==", 1)))
        items.append(button(f"take{n}", "sb.take", set_var("pick", n),
                            when=all_of(var_is(f"job{n}_done", "==", 0), var_is("job", "!=", n))))
        items.append(button(f"quit{n}", "sb.quit_job", set_var("quit", 1),
                            when=all_of(var_is("job", "==", n), var_is(f"job{n}_done", "==", 0))))
    items.append(button("shop", "sb.to_shop", set_var("open_shop", 1), space=1))
    # Back: to the machines from the working site; to the machines past the paid card.
    items.append(button("back", "sb.back", set_var("screen", 0), when=var_is("phase", "==", 1)))
    items.append(button("back-paid", "sb.back", set_var("phase", 1),
                        when=all_of(var_is("phase", "==", 2), var_is("screen", "==", 0))))
    return menu("jobs", var_is("screen", "==", 1),
                [screen("jobs", "sb.jobs_title", items)])


def shop_menu():
    items = [
        text_item("cash", "sb.cash", {"cash": var("cash")}),
        text_item("hd", "sb.hd_name", space=1),
        text_item("price", "sb.hd_price", {"price": machines.DUMPER_HD_PRICE}),
        button("buy", "sb.buy", set_var("buy", 1), when=var_is("owned_hd", "==", 0)),
        text_item("owned", "sb.owned", when=var_is("owned_hd", "==", 1)),
        text_item("refused", "sb.shop_refused", when=var_is("shop_refused", "==", 1)),
        button("jobs", "sb.to_jobs", set_var("open_jobs", 1), space=1),
        button("back", "sb.back", set_var("screen", 0), when=var_is("phase", "==", 1)),
        button("back-paid", "sb.back", set_var("phase", 1),
               when=all_of(var_is("phase", "==", 2), var_is("screen", "==", 0))),
    ]
    return menu("shop", var_is("screen", "==", 2), [screen("shop", "sb.shop_title", items)])


# The colour of a paid or done card's title band: the job last paid names it (the judge
# writes its id into `paid_job`; a tint is named by a text, so a number such as the pay
# itself names none). Without an `else`: a card is tinted once a job was paid, and only then
# one shows.
JOB_TINT = {"bind": "var.paid_job", "colors": {"haul": [0.95, 0.75, 0.25], "level": [0.55, 0.75, 0.45],
                                               "fill": [0.85, 0.5, 0.3]}}


def paid_menu():
    items = [
        text_item("line", "sb.paid_line", {"pay": var("last_pay")}),
        text_item("cash", "sb.paid_cash", {"cash": var("cash")}),
        text_item("left", "sb.paid_jobs_left", {"n": var("jobs_done")}),
    ]
    return menu("paid", var_is("phase", "==", 2), [
        screen("paid", "sb.paid_title", items, card=True,
               tint=JOB_TINT,
               foot=[button("jobs", "sb.paid_jobs", set_var("open_jobs", 1)),
                     button("work", "sb.back_to_work", set_var("phase", 1))])])


def done_menu():
    items = [text_item("line", "sb.done_line"), text_item("cash", "sb.done_cash", {"cash": var("cash")})]
    return menu("done", var_is("phase", "==", 3), [
        screen("done", "sb.done_title", items, card=True,
               tint=JOB_TINT,
               foot=[button("work", "sb.keep_working", set_var("phase", 1)),
                     button("jobs", "sb.to_jobs", set_var("open_jobs", 1)),
                     button("again", "sb.new_site", {"op": "restart"})])])


def start_menu():
    items = [
        text_item("rules1", "sb.rules1", {"haul": quarry.HAUL_M3, "fill": quarry.FILL_M3}),
        text_item("rules2", "sb.rules2"),
        text_item("keys", "sb.keys"),
        button("play", "sb.play", set_var("phase", 1), space=1),
        {"kind": "saves", "id": "saves", "heading": {"key": "sb.saves_heading"}},
    ]
    return menu("start", var_is("phase", "==", 0), [
        screen("start", "sb.title", items,
               foot=[button("settings", "menu.settings", {"op": "open", "menu": "settings"}),
                     button("quit", "menu.quit", {"op": "quit"})])])


def pause_menu():
    quit_ = button("quit", "menu.quit", {"op": "quit"})
    left = [
        button("resume", "menu.resume", {"op": "resume"}),
        {"kind": "choice", "id": "language", "setting": "language",
         "heading": {"key": "menu.language"}, "max_rows": 6, "min_rows": 2},
        {"kind": "choice", "id": "hud_profile", "setting": "hud_profile",
         "heading": {"key": "menu.hud_profile"}},
    ]
    middle = [
        text_item("save-heading", "sb.save_heading", space=1),
        button("save1", "sb.save_slot", command("sim.save", slot="1"),
               text_args={"n": 1}),
        button("save2", "sb.save_slot", command("sim.save", slot="2"), text_args={"n": 2}),
        button("save3", "sb.save_slot", command("sim.save", slot="3"), text_args={"n": 3}),
        {"kind": "saves", "id": "saves", "heading": {"key": "sb.saves_heading"}, "max_rows": 3},
    ]
    right = [
        {"kind": "choice", "id": "text_size", "setting": "text_size",
         "heading": {"key": "menu.text_size"}},
        {"kind": "choice", "id": "palette", "setting": "palette", "heading": {"key": "menu.colours"}},
        {"kind": "choice", "id": "reduce_motion", "setting": "reduce_motion",
         "heading": {"key": "menu.reduce_motion"}},
        {"kind": "slider", "id": "master", "bus": "master"},
        {"kind": "slider", "id": "music", "bus": "music"},
        {"kind": "slider", "id": "effects", "bus": "effects"},
        {"kind": "slider", "id": "ui", "bus": "ui"},
        {"kind": "bindings", "id": "controls", "heading": {"key": "menu.controls"},
         "bound_only": True},
    ]
    for item in middle:
        args = item.pop("text_args", None)
        if args:
            item["text"]["args"] = args
    return menu("pause", None, [
        screen("pause", "menu.paused", [left, middle, right], widths=[0.26, 0.34, 0.4],
               foot=[button("again", "sb.new_site", {"op": "restart"}), quit_])])


def menus():
    return {"start": start_menu(), "pause": pause_menu(), "jobs": jobs_menu(), "shop": shop_menu(),
            "paid": paid_menu(), "done": done_menu()}


LANG = {
    "en": {
        "sb.back": "Back to the machines",
        "sb.back_to_work": "Back to work",
        "sb.buy": "Buy the Dumper HD",
        "sb.cash": "Cash: €{cash}",
        "sb.done_cash": "Earned on this site: €{cash}",
        "sb.done_line": "All three jobs are done. The ground is as you left it: save it if you want to go on from here another day.",
        "sb.done_title": "The site is done",
        "sb.hd_name": "Dumper HD: a 16 m³ bed, a stronger engine. It stands at the dealer's yellow plate.",
        "sb.hd_price": "Price: €{price}",
        "sb.hint1": "R / F boom  ·  T / G stick  ·  Y / H bucket  ·  Z / X swing",
        "sb.hint2": "R / F tip the body  ·  Shift handbrake",
        "sb.hint3": "R / F raise or lower the blade",
        "sb.hint5": "E: get into a machine",
        "sb.hud_blade": "Blade: {cm} cm over the ground",
        "sb.hud_bucket": "Bucket: {pct}% full ({m3} m³)",
        "sb.hud_cash": "€{cash}",
        "sb.hud_gear": "Gear {value}",
        "sb.hud_job1": "Job: haul gravel to the crusher",
        "sb.hud_job2": "Job: level the building pad",
        "sb.hud_job3": "Job: fill the hollow",
        "sb.hud_load": "In the body: {m3} m³",
        "sb.hud_nojob": "No job on hand: J opens the job board",
        "sb.hud_prog1": "{n} of 6 m³ at the crusher",
        "sb.hud_prog2": "{n} of 9 stakes level",
        "sb.hud_prog3": "{n} of 20 m³ in the hollow",
        "sb.hud_tip": "Body tipped: {deg}°",
        "sb.job1": "1. Haul 6 m³ of gravel to the crusher. Pays €1200.",
        "sb.job2": "2. Level the building pad round the nine stakes, within 12 cm of its height. Pays €900.",
        "sb.job3": "3. Fill the hollow at the building site with 20 m³. Pays €1800.",
        "sb.job_is_done": "Done.",
        "sb.job_state1": "On hand: {n} of 6 m³ at the crusher.",
        "sb.job_state2": "On hand: {n} of 9 stakes level.",
        "sb.job_state3": "On hand: {n} of 20 m³ in the hollow.",
        "sb.jobs_intro": "Take a job. The ground says how far it is: what lies at the crusher or in the hollow, and how level the pad is by its stakes.",
        "sb.jobs_title": "Job board",
        "sb.keep_working": "Keep working on the site",
        "sb.keys": "W / S or Up / Down: drive and reverse.  A / D or Left / Right: steer.  Space: brake.  Left Shift: handbrake.  R / F: boom, body or blade up and down.  T / G: the excavator's stick out and in.  Y / H: its bucket open and curled.  Z / X: swing it left and right.  E: get in or out.  J: job board.  K: shop.  Esc: pause.",
        "sb.msg_bought": "The Dumper HD is yours. It stands at the dealer's plate.",
        "sb.msg_in_1": "The excavator: dig with the bucket, then swing over a dumper's body and open the bucket.",
        "sb.msg_in_2": "The dumper: drive the load where it goes and tip the body with R. F lowers it again.",
        "sb.msg_in_3": "The dozer: lower the blade to the ground with F and push the heaps flat.",
        "sb.msg_job_1": "Job on hand: haul 6 m³ of gravel to the crusher. Dig it from the stockpile in the pit, load a dumper and tip it by the crusher.",
        "sb.msg_job_2": "Job on hand: level the building pad. Push the heaps into the low spots by the stakes with the dozer.",
        "sb.msg_job_3": "Job on hand: fill the hollow at the building site with 20 m³. Tip what a dumper brings into it.",
        "sb.msg_job_done_already": "That job is done already.",
        "sb.msg_job_quit": "The job is back on the board. What you tipped stays where it lies.",
        "sb.msg_locked": "Locked. Buy the Dumper HD in the shop (K) for €{price} first.",
        "sb.msg_paid_fill": "The hollow is filled. Paid: €{pay}.",
        "sb.msg_paid_haul": "The gravel is at the crusher. Paid: €{pay}.",
        "sb.msg_paid_level": "The pad is level. Paid: €{pay}.",
        "sb.msg_welcome": "You sit in the excavator. J is the job board, K the shop, E gets you out.",
        "sb.new_site": "A new site (from the start)",
        "sb.owned": "You own the Dumper HD.",
        "sb.paid_cash": "Cash: €{cash}",
        "sb.paid_jobs": "Job board",
        "sb.paid_jobs_left": "Jobs done on this site: {n} of 3.",
        "sb.paid_line": "Paid: €{pay}",
        "sb.paid_title": "Job done",
        "sb.play": "Start work",
        "sb.quit_job": "Put this job back on the board",
        "sb.rules1": "A small quarry and a building site are yours. Take jobs from the board: haul {haul} m³ of gravel to the crusher, level the building pad round nine stakes, fill a hollow with {fill} m³. Every job done pays.",
        "sb.rules2": "Every machine works for real: the excavator digs with its bucket and loads a dumper, a dumper carries the load and tips it, the dozer pushes the ground flat. What you tip stays where it falls.",
        "sb.save_heading": "Save the site by slot",
        "sb.save_slot": "Save in slot {n}",
        "sb.saves_heading": "Saved sites (click to load)",
        "sb.shop_refused": "Not enough money yet: finish a job first.",
        "sb.shop_title": "The dealer",
        "sb.take": "Take this job",
        "sb.title": "Spoilbank",
        "sb.to_jobs": "Job board",
        "sb.to_shop": "Shop",
    },
    "nl-BE": {
        "sb.back": "Terug naar de machines",
        "sb.back_to_work": "Aan het werk",
        "sb.buy": "Koop de Dumper HD",
        "sb.cash": "Kas: €{cash}",
        "sb.done_cash": "Verdiend op deze site: €{cash}",
        "sb.done_line": "De drie klussen zijn geklaard. De grond ligt zoals je hem achterliet: sla hem op als je morgen verder wil.",
        "sb.done_title": "De site is klaar",
        "sb.hd_name": "Dumper HD: een bak van 16 m³ en een sterkere motor. Hij staat bij het gele bord van de dealer.",
        "sb.hd_price": "Prijs: €{price}",
        "sb.hint1": "R / F giek  ·  T / G arm  ·  Y / H bak  ·  Z / X zwenken",
        "sb.hint2": "R / F kiep de bak  ·  Shift handrem",
        "sb.hint3": "R / F schild omhoog of omlaag",
        "sb.hint5": "E: stap in een machine",
        "sb.hud_blade": "Schild: {cm} cm boven de grond",
        "sb.hud_bucket": "Graafbak: {pct}% vol ({m3} m³)",
        "sb.hud_cash": "€{cash}",
        "sb.hud_gear": "Versnelling {value}",
        "sb.hud_job1": "Klus: grind naar de breker rijden",
        "sb.hud_job2": "Klus: het bouwterrein effenen",
        "sb.hud_job3": "Klus: de kuil vullen",
        "sb.hud_load": "In de laadbak: {m3} m³",
        "sb.hud_nojob": "Geen klus op handen: J opent het klussenbord",
        "sb.hud_prog1": "{n} van 6 m³ bij de breker",
        "sb.hud_prog2": "{n} van 9 paaltjes egaal",
        "sb.hud_prog3": "{n} van 20 m³ in de kuil",
        "sb.hud_tip": "Laadbak gekiept: {deg}°",
        "sb.job1": "1. Rijd 6 m³ grind naar de breker. Betaalt €1200.",
        "sb.job2": "2. Effen het bouwterrein rond de negen paaltjes, binnen 12 cm van zijn hoogte. Betaalt €900.",
        "sb.job3": "3. Vul de kuil op het bouwterrein met 20 m³. Betaalt €1800.",
        "sb.job_is_done": "Klaar.",
        "sb.job_state1": "Op handen: {n} van 6 m³ bij de breker.",
        "sb.job_state2": "Op handen: {n} van 9 paaltjes egaal.",
        "sb.job_state3": "Op handen: {n} van 20 m³ in de kuil.",
        "sb.jobs_intro": "Neem een klus. De grond zegt hoe ver ze staat: wat er bij de breker of in de kuil ligt, en hoe egaal het terrein bij zijn paaltjes is.",
        "sb.jobs_title": "Klussenbord",
        "sb.keep_working": "Verder werken op de site",
        "sb.keys": "W / S of Omhoog / Omlaag: rijden en achteruit.  A / D of Links / Rechts: sturen.  Spatie: rem.  Linker Shift: handrem.  R / F: giek, laadbak of schild op en neer.  T / G: de arm van de graafmachine uit en in.  Y / H: zijn bak open en dicht.  Z / X: hem naar links en rechts zwenken.  E: in- en uitstappen.  J: klussenbord.  K: winkel.  Esc: pauze.",
        "sb.msg_bought": "De Dumper HD is van jou. Hij staat bij het gele bord van de dealer.",
        "sb.msg_in_1": "De graafmachine: graaf met de bak, zwenk dan boven de laadbak van een dumper en open de bak.",
        "sb.msg_in_2": "De dumper: rij de lading waar ze moet zijn en kiep de bak met R. F laat hem weer zakken.",
        "sb.msg_in_3": "De bulldozer: laat het schild met F tot op de grond zakken en duw de hopen plat.",
        "sb.msg_job_1": "Klus op handen: rijd 6 m³ grind naar de breker. Graaf het uit de hoop in de groeve, laad een dumper en kiep hem bij de breker.",
        "sb.msg_job_2": "Klus op handen: effen het bouwterrein. Duw de hopen met de bulldozer in de lage plekken bij de paaltjes.",
        "sb.msg_job_3": "Klus op handen: vul de kuil op het bouwterrein met 20 m³. Kiep er wat een dumper brengt in.",
        "sb.msg_job_done_already": "Die klus is al geklaard.",
        "sb.msg_job_quit": "De klus ligt terug op het bord. Wat je kiepte blijft liggen waar het ligt.",
        "sb.msg_locked": "Op slot. Koop de Dumper HD eerst in de winkel (K) voor €{price}.",
        "sb.msg_paid_fill": "De kuil is gevuld. Betaald: €{pay}.",
        "sb.msg_paid_haul": "Het grind ligt bij de breker. Betaald: €{pay}.",
        "sb.msg_paid_level": "Het terrein is egaal. Betaald: €{pay}.",
        "sb.msg_welcome": "Je zit in de graafmachine. J is het klussenbord, K de winkel, E om uit te stappen.",
        "sb.new_site": "Een nieuwe site (vanaf het begin)",
        "sb.owned": "De Dumper HD is van jou.",
        "sb.paid_cash": "Kas: €{cash}",
        "sb.paid_jobs": "Klussenbord",
        "sb.paid_jobs_left": "Klussen geklaard op deze site: {n} van 3.",
        "sb.paid_line": "Betaald: €{pay}",
        "sb.paid_title": "Klus geklaard",
        "sb.play": "Aan het werk",
        "sb.quit_job": "Leg deze klus terug op het bord",
        "sb.rules1": "Een kleine groeve en een bouwterrein zijn van jou. Neem klussen van het bord: rijd {haul} m³ grind naar de breker, effen het bouwterrein rond negen paaltjes, vul een kuil met {fill} m³. Elke geklaarde klus betaalt.",
        "sb.rules2": "Elke machine werkt echt: de graafmachine graaft met haar bak en laadt een dumper, een dumper rijdt de lading en kiept ze, de bulldozer duwt de grond plat. Wat je kiept blijft liggen waar het valt.",
        "sb.save_heading": "Sla de site op per sleuf",
        "sb.save_slot": "Sla op in sleuf {n}",
        "sb.saves_heading": "Opgeslagen sites (klik om te laden)",
        "sb.shop_refused": "Niet genoeg geld: klaar eerst een klus.",
        "sb.shop_title": "De dealer",
        "sb.take": "Neem deze klus",
        "sb.title": "Spoilbank",
        "sb.to_jobs": "Klussenbord",
        "sb.to_shop": "Winkel",
    },
}

def pack():
    sounds = {}
    for event, level in (("scoop", 94.0), ("dump", 96.0), ("level", 90.0), ("cash", 98.0),
                         ("bought", 96.0)):
        sounds[f"spoilbank.{event}"] = {
            "loudness_db": level,
            "layers": [{"name": event, "files": [f"assets/audio/{event}.wav"],
                        "distance_m": [0, 0, 60, 90]}],
        }
    return {
        "gamecraft_pack": 1, "id": "spoilbank", "name": "Spoilbank",
        "version": "0.1.0", "worlds": ["quarry"], "license": "MIT",
        "hud": {"profiles": [f"hud/{HUD_ID}.json"], "default": HUD_ID},
        "sounds": {"events": sounds},
    }


def write_json(path, value):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8") as out:
        json.dump(value, out, indent=2, ensure_ascii=False)
        out.write("\n")


def main():
    # One JSON array, a command on each line: it reads as a script of commands.
    with open(os.path.join(GAME, "build.json"), "w", encoding="utf-8") as out:
        out.write("[\n" + ",\n".join(" " + json.dumps(c) for c in build()) + "\n]\n")
    write_json(os.path.join(GAME, "pack.json"), pack())
    write_json(os.path.join(GAME, "controls.json"), controls())
    write_json(os.path.join(GAME, "hud", f"{HUD_ID}.json"), hud())
    for menu_id, value in menus().items():
        write_json(os.path.join(GAME, "menus", menu_id + ".json"), value)
    for lang, messages in LANG.items():
        write_json(os.path.join(GAME, "lang", lang + ".json"),
                   {"gamecraft_lang": 1, "lang": lang, "messages": messages})
    print("wrote build.json and the pack's files")


if __name__ == "__main__":
    main()
