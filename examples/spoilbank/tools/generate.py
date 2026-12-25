#!/usr/bin/env python3
"""Writes the Spoilbank example except its world, its sounds, its menus and its languages.

    python3 examples/spoilbank/tools/generate.py

Writes, under examples/spoilbank:

    build.json                       the commands that build the world and its rules (what
                                     `run --new --script build.json` makes of it is
                                     world.gamecraft, written by tools/make_project.sh)
    pack.json, controls.json, hud/

The menus and the languages (menus/, lang/) are written by hand: this script leaves them alone.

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
    does not use, and of a driver's the seats' keys and the differential's lock: every
    machine has one seat and no differential its driver may lock, and R, T and G work the arm.
    Getting in and out is E (the engine also binds F, a tool's key here).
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
        "clutch", "diff_lock", "seat_next", "seat_previous", "inventory", "inventory_take",
        "inventory_take_all", "inventory_drop", "inventory_fold", "inventory_split", "map",
        "map_tool", "map_erase", "game_master")}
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
        # The right stick works the arm (below): the view looks round with the mouse only.
        "look_x": [{"input": "MouseX", "scale": 1}],
        "look_y": [{"input": "MouseY", "scale": 1}],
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
            {"name": "crane", "kind": "button", "label": "Call the crane",
             "group": "vehicles", "bindings": [{"input": "KeyB"}, {"input": "PadNorth"}]},
        ],
        "bindings": off,
    }


def hud():
    """The HUD of the working site: the money, the job on hand and how far it is, the
    machine's readings, what its tool holds and the keys of its tool. Everything is drawn
    from world variables, so the same numbers are in `world.inspect` and in the state
    hash. The words may be half as large again (`ui.setting`, `ui_scale` 1.5) and the offsets do
    not grow with them: each line stands clear of the next at that size too."""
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
    gear = {"kind": "text", "anchor": "bottom_right", "offset": [-0.03, -0.145], "size": 0.034,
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
            text("top_left", [0.03, 0.105], 0.03, orange, "sb.hud_prog1", {"n": bound("hauled_m3")},
                 conditions=(v("job", "==", 1),)),
            text("top_left", [0.03, 0.105], 0.03, orange, "sb.hud_prog2", {"n": bound("level_ok")},
                 conditions=(v("job", "==", 2),)),
            text("top_left", [0.03, 0.105], 0.03, orange, "sb.hud_prog3", {"n": bound("filled_m3")},
                 conditions=(v("job", "==", 3),)),
            # The machine's readings: the speed, the gear and the engine (the engine's
            # dashboard), and what is on board.
            {"kind": "text", "anchor": "bottom_right", "offset": [-0.03, -0.04], "size": 0.055,
             "bind": "vehicle.speed_kmh", "when": when(driving), "color": white,
             "format": "{0} km/h", "backing": ink},
            gear,
            {"kind": "bar", "anchor": "bottom_right", "offset": [-0.03, -0.21], "size": 0.012,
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
            text("bottom_left", [0.03, -0.105], 0.034, soft, "sb.hud_tip",
                 {"deg": bound("tip_deg")}, conditions=(v("kind", "==", 2),), backing=ink),
            text("bottom_left", [0.03, -0.04], 0.034, soft, "sb.hud_blade",
                 {"cm": bound("blade_cm")}, conditions=(v("kind", "==", 3),), backing=ink),
            # The keys of this machine's tool (the rules' `hint`).
            text("bottom", [0.0, -0.24], 0.03, orange, "sb.hint1", conditions=(v("hint", "==", 1),),
                 backing=hint),
            text("bottom", [0.0, -0.24], 0.03, orange, "sb.hint2", conditions=(v("hint", "==", 2),),
                 backing=hint),
            text("bottom", [0.0, -0.24], 0.03, orange, "sb.hint3", conditions=(v("hint", "==", 3),),
                 backing=hint),
            text("bottom", [0.0, -0.24], 0.034, soft, "sb.hint5", conditions=(v("hint", "==", 5),),
                 backing=hint),
            # The arm out to the side of an excavator that drives.
            text("bottom", [0.0, -0.31], 0.034, orange, "sb.hud_arm_out",
                 conditions=(v("arm_out", "==", 1),), backing=hint),
            # A machine that lies over, and the crane that sets it up again.
            text("bottom", [0.0, -0.24], 0.034, orange, "sb.hint6",
                 {"machine": bound("over"), "price": quarry.CRANE_PRICE},
                 conditions=(v("hint", "==", 6),), backing=hint),
            text("bottom", [0.0, -0.24], 0.034, orange, "sb.hint7", conditions=(v("hint", "==", 7),),
                 backing=hint),
            # The notices of the rules, under the job block (its second line ends at 0.16 of
            # the height with the largest words): a hint over it hid the job's progress in the
            # first stills.
            {"kind": "notices", "anchor": "top", "offset": [0.0, 0.17], "size": 0.03, "lines": 3,
             "fade_s": 0.5, "backing": [0.08, 0.1, 0.16, 0.55]},
        ],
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
    print("wrote build.json and the pack's files")


if __name__ == "__main__":
    main()
