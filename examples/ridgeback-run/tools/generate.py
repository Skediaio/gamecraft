#!/usr/bin/env python3
"""Writes everything of the Ridgeback Run example except its world and its car's model.

    python3 examples/ridgeback-run/tools/generate.py

Writes, under examples/ridgeback-run:

    build.json                       the commands that build the world and its rules (what
                                     `run --new --script build.json` makes of it is
                                     world.gamecraft, written by tools/make_project.sh)
    project/pack.json, controls.json, hud/, menus/, lang/

The world's commands are tools/course.py's, so every tool builds the same world; the car's
model is tools/make_car.py's. Every number is fixed in the code: the same script writes the
same files every time, so the committed world is what the script builds.
"""

import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
GAME = os.path.abspath(os.path.join(HERE, ".."))
PROJECT = os.path.join(GAME, "project")
sys.path.insert(0, HERE)
import course  # noqa: E402


def build():
    return course.all_commands()


# ---------------------------------------------------------------------------------------------
# The pack's files


def controls():
    """The keys of the game. The driving keys are the engine's own (installed while the
    player sits in a driver's seat, `design/controls.md`, *Driving*): the pack repeats them to
    add the arrow keys to the throttle and the steering (a rule for an action replaces the
    one under it), unbinds the gears the automatic gearbox shifts by itself and the clutch
    pedal it has not, and unbinds what of a walker's and a shooter's the game does not use
    (Space is the brake, not a jump), and the map, the quick saves and the restart key. The
    look stays as the engine binds it; the camera takes none. What is left beside the driving
    keys is the pause key, the mute key and the release of the mouse. `reset` is the pack's own action: the car back on the road (`tools/rules/reset.rhai`)."""
    return {
        "gamecraft_controls": 1,
        "actions": [
            {"name": "reset", "kind": "button", "label": "Put the car back on the road",
             "group": "vehicles", "bindings": [{"input": "KeyR"}, {"input": "PadWest"}]},
        ],
        "bindings": {
            "throttle": [{"input": "KeyW", "scale": 1}, {"input": "ArrowUp", "scale": 1},
                         {"input": "KeyS", "scale": -1}, {"input": "ArrowDown", "scale": -1},
                         {"input": "PadLeftStickY", "scale": 1}],
            "steer": [{"input": "KeyA", "scale": 1}, {"input": "ArrowLeft", "scale": 1},
                      {"input": "KeyD", "scale": -1}, {"input": "ArrowRight", "scale": -1},
                      {"input": "PadLeftStickX", "scale": -1}],
            "brake": [{"input": "Space", "scale": 1}, {"input": "PadSouth", "scale": 1}],
            "handbrake": [{"input": "KeyH", "scale": 1}, {"input": "ShiftLeft", "scale": 1},
                          {"input": "PadRightThumb", "scale": 1}],
            "gear_up": [],
            "gear_down": [],
            "clutch": [],
            "seat_next": [],
            # Nothing of a walker's, a soldier's or a shooter's: the player drives.
            "move_forward": [],
            "move_right": [],
            "run": [],
            "jump": [],
            "vault": [],
            "pace_adjust": [],
            "interact": [],
            "fire": [],
            "aim": [],
            "focus": [],
            "flashlight": [],
            "weapon_switch": [],
            "weapon_slot_1": [],
            "weapon_slot_2": [],
            "weapon_slot_3": [],
            "weapon_slot_4": [],
            "weapon_slot_5": [],
            "weapon_slot_6": [],
            "weapon_slot_7": [],
            "weapon_slot_8": [],
            "raise_held": [],
            "toggle_view": [],
            # ... nor what of the engine's screens and shortcuts a time trial has no use for:
            # no map, no saving, and Drive again is a button of its menus.
            "map": [],
            "map_tool": [],
            "map_erase": [],
            "restart": [],
            "quick_save": [],
            "quick_load": [],
        },
    }


def hud():
    white = [1, 1, 1, 1]
    soft = [0.93, 0.95, 0.98, 0.85]
    orange = [1.0, 0.62, 0.18, 1]
    racing = {"bind": "var.phase", "op": "==", "value": 1}
    gates = course.GATE_COUNT

    def widget(kind, anchor, offset, size, bind=None, **more):
        w = {"kind": kind, "anchor": anchor, "offset": offset, "size": size}
        if bind:
            w["bind"] = bind
        w.update(more)
        return w

    return {
        "gamecraft_hud": 1, "id": "ridgeback", "name": "Ridgeback Run",
        "inventory_rounds": False,
        "widgets": [
            # The clock of the race, and the gate that counts.
            widget("text", "top", [0.0, 0.03], 0.06, "var.clock_text", when=racing, color=white),
            widget("text", "top_left", [0.03, 0.04], 0.034, "var.next", color=soft,
                   when={"all": [racing, {"bind": "var.next", "op": "<=", "value": gates}]},
                   format={"key": "rr.hud_gate", "args": {"n": {"bind": "var.next"}, "count": gates}}),
            widget("text", "top_left", [0.03, 0.04], 0.034, "var.next", color=orange,
                   when={"all": [racing, {"bind": "var.next", "op": ">", "value": gates}]},
                   format={"key": "rr.hud_finish"}),
            # The player's best time in this weather, once there is one.
            widget("text", "top_right", [-0.03, 0.04], 0.03, "var.best_text", color=soft,
                   when={"all": [racing, {"bind": "var.has_best", "op": "==", "value": 1}]},
                   format={"key": "rr.hud_best", "args": {"best": {"bind": "var.best_text"}}}),
            # The dashboard: the speed, the gear, the engine's turns.
            widget("text", "bottom_right", [-0.03, -0.04], 0.07, "vehicle.speed_kmh", when=racing,
                   color=white, format="{0} km/h"),
            widget("text", "bottom_right", [-0.03, -0.115], 0.034, "vehicle.gear", when=racing,
                   color=soft, format={"key": "rr.hud_gear"}),
            widget("bar", "bottom_right", [-0.03, -0.16], 0.012, "vehicle.engine_rpm", when=racing,
                   range=[0, 6500], length=0.2, color=[0.95, 0.45, 0.12, 0.95],
                   back_color=[0.08, 0.09, 0.14, 0.6]),
            # On its roof: the way out, and how long there is.
            widget("text", "center", [0.0, -0.12], 0.04, "var.rolled_since", color=orange,
                   when={"bind": "var.rolled_since", "op": ">", "value": 0},
                   format={"key": "rr.msg_rolled"}),
            widget("notices", "top", [0.0, 0.12], 0.03, lines=3, fade_s=0.5,
                   backing=[0.08, 0.1, 0.16, 0.55]),
        ],
    }


def button(item_id, key, act, **more):
    out = {"kind": "button", "id": item_id, "text": {"key": key}, "act": act}
    out.update(more)
    return out


def text(item_id, key, args=None):
    """A text of a menu by its key, with the arguments its placeholders take (a number, or a
    binding's: `{"bind": "var.time_text"}`)."""
    by_key = {"key": key}
    if args:
        by_key["args"] = args
    return {"kind": "text", "id": item_id, "text": by_key}


def var(name):
    return {"bind": f"var.{name}"}


def menus():
    gates = course.GATE_COUNT
    penalty = course.PENALTY_S
    again = button("again", "rr.again", {"op": "restart"})
    quit_ = button("quit", "menu.quit", {"op": "quit"})
    # Two ways to start: on a dry afternoon or in the rain. The rain's Play sets `wet`; the
    # weather script then begins the race (tools/rules/weather.rhai).
    start = menu("start", "rr.title", [
        text("rules1", "rr.rules1", args={"gates": gates, "penalty": penalty}),
        text("rules2", "rr.rules2"), text("rules3", "rr.rules3", args={"penalty": penalty}),
        text("keys", "rr.keys"),
        button("play", "rr.play_dry", {"op": "command", "command": "var.set",
                                       "params": {"name": "phase", "value": 1}}, space=1),
        # A move: the rule `weather` ends this menu, and the game waits while it is open.
        button("play_wet", "rr.play_wet", {"op": "command", "command": "var.set", "move": True,
                                           "params": {"name": "wet", "value": 1}}),
        button("settings", "menu.settings", {"op": "open", "menu": "settings"}),
    ], opens={"var": "phase", "op": "==", "value": 0}, foot=[quit_])
    pause = {
        "gamecraft_menu": 1, "id": "pause", "pause": True,
        "screens": [{
            "id": "pause", "title": {"key": "menu.paused"},
            "columns": [
                {"width": 0.3, "items": [
                    button("resume", "menu.resume", {"op": "resume"}),
                    {"kind": "choice", "id": "language", "setting": "language",
                     "heading": {"key": "menu.language"}, "max_rows": 6, "min_rows": 2}]},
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
                    {"kind": "slider", "id": "effects", "bus": "effects"}]},
                {"width": 0.3, "items": [
                    {"kind": "bindings", "id": "controls", "heading": {"key": "menu.controls"},
                     "bound_only": True}]},
            ],
            "foot": {"refusal": True, "items": [again, quit_]},
        }],
    }
    won = menu("won", "rr.won", [
        text("time", "rr.won_time", args={"time": var("time_text")}),
        text("best", "rr.won_best", args={"best": var("best_text")}),
        text("penalty", "rr.won_penalty", args={"p": var("penalty_s")}),
        again, quit_,
    ], opens={"var": "phase", "op": "==", "value": 3})
    # Two screens for a lost race, by the reason (`lost_reason`: 1 on its roof for too long,
    # 2 the clock ran out): the first menu whose condition holds is opened.
    lost = lambda reason: {"all": [{"var": "phase", "op": "==", "value": 4},
                                   {"var": "lost_reason", "op": "==", "value": reason}]}  # noqa: E731
    taken = var("gate")
    lost_rolled = menu("lost-rolled", "rr.lost_rolled", [
        text("why", "rr.lost_why_rolled", args={"penalty": penalty}),
        text("gates", "rr.lost_gates", args={"n": taken, "count": gates}), again, quit_,
    ], opens=lost(1))
    lost_time = menu("lost-time", "rr.lost_time", [
        text("why", "rr.lost_why_time", args={"minutes": course.LIMIT_S // 60}),
        text("gates", "rr.lost_gates", args={"n": taken, "count": gates}), again, quit_,
    ], opens=lost(2))
    return {"start": start, "pause": pause, "won": won, "lost-rolled": lost_rolled,
            "lost-time": lost_time}


def menu(menu_id, title, items, opens=None, foot=None):
    out = {"gamecraft_menu": 1, "id": menu_id, "pause": True}
    if opens:
        out["opens"] = opens
    screen = {"id": menu_id, "title": {"key": title}, "columns": [{"items": items}]}
    if foot:
        screen["foot"] = {"refusal": True, "items": foot}
    out["screens"] = [screen]
    return out


LANG = {
    "en": {
        "rr.again": "Drive again",
        "rr.hud_best": "Best {best}",
        "rr.hud_finish": "To the finish!",
        "rr.hud_gate": "Gate {n} of {count}",
        "rr.hud_gear": "Gear {value}",
        "rr.keys": "W / S or Up / Down: throttle and reverse.  A / D or Left / Right: steer.  Space: brake.  H: handbrake.  R: back on the road.  Esc: pause.",
        "rr.lost_gates": "Gates taken: {n} of {count}",
        "rr.lost_rolled": "The Ridgeback is on its back",
        "rr.lost_time": "The clock ran out",
        "rr.lost_why_rolled": "It lay on its side or its roof for ten seconds. R would have put it back on the road at a cost of {penalty} seconds: press it sooner next time.",
        "rr.lost_why_time": "{minutes} minutes are over. The gates are still there: drive again.",
        "rr.msg_go": "Through all eight gates, as fast as you can",
        "rr.msg_gate": "Gate {n} of {count}",
        "rr.msg_missed": "Gate {n} missed: +{penalty} s",
        "rr.msg_reset": "Back on the road: +{penalty} s",
        "rr.msg_rolled": "On your roof: R puts you back on the road (+10 s). Ten seconds lying here and the race is lost.",
        "rr.msg_won": "The course is done!",
        "rr.play_dry": "Drive",
        "rr.play_wet": "Drive in the rain",
        "rr.reset": "Put the car back on the road",
        "rr.rules1": "Drive the Ridge course through all {gates} gates and over the finish before the clock runs out. The gates count in their order: miss one and it costs {penalty} seconds.",
        "rr.rules2": "The hollow is mud, the basin holds a ford, and the ridge has a jump.",
        "rr.rules3": "On your roof? Press R: the car goes back to the last gate you took and costs {penalty} seconds. Lie there ten seconds and the race is lost.",
        "rr.title": "Ridgeback Run",
        "rr.won": "The course is done",
        "rr.won_best": "Best in this weather: {best}",
        "rr.won_penalty": "Penalties: {p} s",
        "rr.won_time": "Your time: {time}",
    },
    "nl-BE": {
        "rr.again": "Opnieuw rijden",
        "rr.hud_best": "Beste {best}",
        "rr.hud_finish": "Naar de finish!",
        "rr.hud_gate": "Poort {n} van {count}",
        "rr.hud_gear": "Versnelling {value}",
        "rr.keys": "W / S of Omhoog / Omlaag: gas en achteruit.  A / D of Links / Rechts: sturen.  Spatie: rem.  H: handrem.  R: terug op de weg.  Esc: pauze.",
        "rr.lost_gates": "Poorten genomen: {n} van {count}",
        "rr.lost_rolled": "De Ridgeback ligt op zijn rug",
        "rr.lost_time": "De klok is af gelopen",
        "rr.lost_why_rolled": "Hij lag tien seconden op zijn zijkant of zijn dak. R had hem terug op de weg gezet voor {penalty} strafseconden: druk dat de volgende keer vroeger.",
        "rr.lost_why_time": "{minutes} minuten zijn om. De poorten staan er nog: rij nog eens.",
        "rr.msg_go": "Langs alle acht de poorten, zo snel als je kunt",
        "rr.msg_gate": "Poort {n} van {count}",
        "rr.msg_missed": "Poort {n} overgeslagen: +{penalty} s",
        "rr.msg_reset": "Terug op de weg: +{penalty} s",
        "rr.msg_rolled": "Op je dak: R zet je terug op de weg (+10 s). Tien seconden blijven liggen en de race is verloren.",
        "rr.msg_won": "Het parcours is klaar!",
        "rr.play_dry": "Rijden",
        "rr.play_wet": "Rijden in de regen",
        "rr.reset": "Zet de auto terug op de weg",
        "rr.rules1": "Rijd het Ridgeparcours langs alle {gates} poorten en over de finish voor de klok afloopt. De poorten tellen in volgorde: sla je er een over, dan kost dat {penalty} seconden.",
        "rr.rules2": "De kuil is modder, in het bekken staat water en op de rug staat een sprong.",
        "rr.rules3": "Op je dak? Druk R: de auto staat terug bij de poort die je als laatste nam, en dat kost {penalty} seconden. Blijf je tien seconden liggen, dan is de race verloren.",
        "rr.title": "Ridgeback Run",
        "rr.won": "Het parcours is klaar",
        "rr.won_best": "Beste bij dit weer: {best}",
        "rr.won_penalty": "Strafseconden: {p} s",
        "rr.won_time": "Jouw tijd: {time}",
    },
}


def pack():
    return {
        "gamecraft_pack": 1, "id": "ridgeback-run", "name": "Ridgeback Run",
        "version": "0.1.0", "worlds": ["course"], "license": "MIT",
        "hud": {"profiles": ["hud/ridgeback.json"], "default": "ridgeback"},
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
    write_json(os.path.join(PROJECT, "pack.json"), pack())
    write_json(os.path.join(PROJECT, "controls.json"), controls())
    write_json(os.path.join(PROJECT, "hud", "ridgeback.json"), hud())
    for menu_id, value in menus().items():
        write_json(os.path.join(PROJECT, "menus", menu_id + ".json"), value)
    for lang, messages in LANG.items():
        write_json(os.path.join(PROJECT, "lang", lang + ".json"),
                   {"gamecraft_lang": 1, "lang": lang, "messages": messages})
    print("wrote build.json and the pack's files")


if __name__ == "__main__":
    main()
