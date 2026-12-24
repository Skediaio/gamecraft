"""Makes the test clips of a reload the body plays:
``crates/gamecraft-render/tests/fixtures/reload.clip.json`` and ``reload-empty.clip.json``.

    python3 tools/characters/reload_clip.py crates/gamecraft-render/tests/fixtures

The clips are test data, not assets the engine plays by default. Both move the arms of the
mannequin and nothing else (clavicles, upper arms, forearms, hands), so the legs, the spine and
the look are whatever plays under them. The weapon is brought up and tilted in front of the
chest; the left hand leaves the handguard for the magazine, draws it, takes it to the left hip,
comes back with it, seats it, and, in the empty one, goes on to the charging handle and pulls it,
then goes back to the handguard. The places on the weapon are those of the weapon of boxes in
``crates/gamecraft-render/tests/common/boxes.rs`` (``GRIP`` to ``HANDLE`` below): the hands
are solved onto them, key by key, with two bones an arm. The times the left hand holds what are
said by the clip list of the test, not in these files. Nothing is captured and nothing is copied:
the key poses are this script's own. Licence CC0-1.0 (``ATTRIBUTION.md``).

The clip file is ``gamecraft_clip`` 1 (``docs/design/mocap.md``), as ``get_up_clip.py`` writes it,
whose maths this script uses.
"""

import json
import sys

from get_up_clip import IDENTITY, MANNEQUIN, Glb, Rig, qaxis, qconj, qmul, qnorm, qpow, qrot, rounded, vadd, vsub

STEP_S = 0.05
SIDES = (("l", -1.0), ("r", 1.0))

# The weapon of boxes, in its own axes (metres; -Z is the muzzle): the frame of its grip and of the
# left palm on each part, as its sockets have them (a place and a turning).
HALF = 0.5
SQ = 0.7071067811865476
GRIP = ([0.0, 0.05, 0.045], IDENTITY)
HANDGUARD = ([0.0, 0.09, -0.25], [-HALF, -HALF, HALF, HALF])
MAGAZINE = ([-0.02, -0.03, -0.08], [-SQ, 0.0, 0.0, SQ])
HANDLE = ([-0.06, 0.13, -0.04], [-SQ, 0.0, 0.0, SQ])


def times(a, b):
    """The frame `b` in the frame `a`, each a place and a turning."""
    return (vadd(a[0], qrot(a[1], b[0])), qnorm(qmul(a[1], b[1])))


def inverse(a):
    q = qconj(a[1])
    return ([-c for c in qrot(q, a[0])], q)


def between(a, b, u):
    """Between two frames, eased at both ends."""
    u = u * u * (3.0 - 2.0 * u)
    d = qmul(b[1], qconj(a[1]))
    if d[3] < 0.0:
        d = [-c for c in d]
    return ([x + (y - x) * u for x, y in zip(a[0], b[0])], qnorm(qmul(qpow(d, u), a[1])))


def moved(frame, by):
    return (vadd(frame[0], by), frame[1])


def weapon(grip_at, yaw, pitch, roll):
    """The weapon's frame with its grip at `grip_at` (the model's axes), turned."""
    q = qmul(qmul(qaxis([0, 1, 0], yaw), qaxis([1, 0, 0], pitch)), qaxis([0, 0, 1], roll))
    return (vsub(grip_at, qrot(q, GRIP[0])), qnorm(q))


READY = weapon([0.08, 1.22, -0.20], 30.0, -8.0, 0.0)
UP = weapon([0.08, 1.25, -0.25], 28.0, 26.0, -24.0)
OUT = [0.0, -0.17, 0.0]
POUCH = [-0.12, -0.34, 0.16]

# Time, the weapon, and the left palm in the weapon's axes.
SWAP = [
    (0.0, READY, HANDGUARD),
    (0.15, UP, HANDGUARD),
    (0.4, UP, MAGAZINE),
    (0.55, UP, moved(MAGAZINE, OUT)),
    (0.75, UP, moved(MAGAZINE, POUCH)),
    (0.95, UP, moved(MAGAZINE, OUT)),
    (1.1, UP, MAGAZINE),
]
PARTIAL = SWAP + [(1.35, UP, HANDGUARD), (1.6, READY, HANDGUARD)]
EMPTY = SWAP + [
    (1.35, UP, HANDLE),
    (1.5, UP, moved(HANDLE, [0.0, 0.0, 0.08])),
    (1.6, UP, HANDLE),
    (1.85, UP, HANDGUARD),
    (2.1, READY, HANDGUARD),
]


def at(keys, t):
    for (t0, w0, p0), (t1, w1, p1) in zip(keys, keys[1:]):
        if t <= t1:
            u = max(0.0, (t - t0) / (t1 - t0))
            return between(w0, w1, u), between(p0, p1, u)
    return keys[-1][1], keys[-1][2]


def pose_at(rig, sockets, keys, t):
    held, palm = at(keys, t)
    pose = {}
    for side, sign in SIDES:
        rig.set_world_rotation(pose, rig.by_name[f"clavicle_{side}"], list(IDENTITY))
        on = GRIP if side == "r" else palm
        hand = times(times(held, on), inverse(sockets[side]))
        names = [rig.by_name[f"{bone}_{side}"] for bone in ("upperarm", "lowerarm", "hand")]
        rig.solve(pose, *names, hand[0], [0.45 * sign, -1.0, 0.35])
        rig.set_world_rotation(pose, names[2], hand[1])
        off = vsub(rig.forward(pose)[names[2]][0], hand[0])
        assert max(abs(c) for c in off) < 1e-3, f"the {side} hand does not reach at {t}: {off}"
    return pose


def clip(rig, sockets, name, keys):
    steps = round(keys[-1][0] / STEP_S)
    ts = [round(k * STEP_S, 6) for k in range(steps + 1)]
    poses = [pose_at(rig, sockets, keys, t) for t in ts]
    tracks = []
    for bone in ("clavicle", "upperarm", "lowerarm", "hand"):
        for side, _ in SIDES:
            node = rig.by_name[f"{bone}_{side}"]
            tracks.append({"joint": f"{bone}_{side}", "rotation": [rounded(p[node]["r"]) for p in poses]})
    return {
        "gamecraft_clip": 1,
        "name": name,
        "speed_mps": 0.0,
        "turn_rate_deg": 0.0,
        "loop": False,
        "times": ts,
        "tracks": tracks,
    }


def main():
    folder = sys.argv[1]
    rig = Rig(Glb(MANNEQUIN))
    sockets = {}
    for side, _ in SIDES:
        rest = rig.rest[rig.by_name[f"socket_hand_{side}"]]
        sockets[side] = (rest["t"], rest["r"])
    for file, name, keys in (("reload", "reload_rifle", PARTIAL), ("reload-empty", "reload_rifle_empty", EMPTY)):
        with open(f"{folder}/{file}.clip.json", "w", encoding="utf-8") as out:
            json.dump(clip(rig, sockets, name, keys), out, separators=(",", ":"))
            out.write("\n")


if __name__ == "__main__":
    main()
