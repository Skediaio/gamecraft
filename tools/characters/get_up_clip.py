"""Makes the test clip of a get-up: ``crates/gamecraft-render/tests/fixtures/get-up.clip.json``.

    python3 tools/characters/get_up_clip.py > crates/gamecraft-render/tests/fixtures/get-up.clip.json

The clip is test data, not an asset the engine plays by default: a body gets up from prone
as one really does, over 2.4 s, in nine keys: lying; pushed up on both hands with the toes on
the ground (all fours, where a push-off starts); then in five keys from up on both knees,
sitting back on the heels with the hands off the ground, to standing over the feet, the feet
pivoting over their toes as they are drawn forward; almost up, the knees still bent; standing
tall. It starts in the
mannequin's own ``pose_prone`` and ends in its ``pose_stand`` (both read from
``examples/characters/mannequin.glb``), so it fits that model and no other; the joints in
between are aimed by hand at positions in metres in the model's frame (Y up, facing -Z, the
left side towards -X), the legs and arms solved with two bones. Nothing is captured and
nothing is copied: the key poses are this script's own. Licence CC0-1.0 (``ATTRIBUTION.md``).

The clip file is ``gamecraft_clip`` 1 (``docs/design/mocap.md``): a joint's rotation keys are
its local rotation in its parent's frame, the root's translation keys its place in the model's
frame. The mannequin's rest pose has identity rotations everywhere, so a joint's world
rotation is the product of the locals up its chain.
"""

import json
import math
import struct
import sys

MANNEQUIN = "examples/characters/mannequin.glb"
TIMES = [0.0, 0.45, 1.0, 1.15, 1.3, 1.45, 1.6, 2.0, 2.4]
NAME = "get_up"

CT = {5120: ("b", 1), 5121: ("B", 1), 5122: ("h", 2), 5123: ("H", 2), 5125: ("I", 4), 5126: ("f", 4)}
NC = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4, "MAT4": 16}


# ---- quaternions and vectors (x, y, z, w) -----------------------------------------------------------------


def qmul(a, b):
    ax, ay, az, aw = a
    bx, by, bz, bw = b
    return [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]


def qconj(q):
    return [-q[0], -q[1], -q[2], q[3]]


def qnorm(q):
    n = math.sqrt(sum(c * c for c in q))
    return [c / n for c in q]


def qaxis(axis, deg):
    h = math.radians(deg) * 0.5
    s = math.sin(h)
    return [axis[0] * s, axis[1] * s, axis[2] * s, math.cos(h)]


def qrot(q, v):
    t = qmul(qmul(q, [v[0], v[1], v[2], 0.0]), qconj(q))
    return [t[0], t[1], t[2]]


def qbetween(a, b):
    """The shortest rotation taking the unit vector `a` to the unit vector `b`."""
    d = max(-1.0, min(1.0, vdot(a, b)))
    if d < -1.0 + 1e-9:
        # Opposite: a half turn about any axis square to `a`.
        axis = vcross(a, [1.0, 0.0, 0.0])
        if vlen(axis) < 1e-6:
            axis = vcross(a, [0.0, 0.0, 1.0])
        return qaxis(vunit(axis), 180.0)
    axis = vcross(a, b)
    s = math.sqrt((1.0 + d) * 2.0)
    return qnorm([axis[0] / s, axis[1] / s, axis[2] / s, 0.5 * s])


def vadd(a, b):
    return [a[0] + b[0], a[1] + b[1], a[2] + b[2]]


def vsub(a, b):
    return [a[0] - b[0], a[1] - b[1], a[2] - b[2]]


def vscale(a, s):
    return [a[0] * s, a[1] * s, a[2] * s]


def vdot(a, b):
    return a[0] * b[0] + a[1] * b[1] + a[2] * b[2]


def vcross(a, b):
    return [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]


def vlen(v):
    return math.sqrt(vdot(v, v))


def vunit(v):
    n = vlen(v)
    return [c / n for c in v]


IDENTITY = [0.0, 0.0, 0.0, 1.0]


# ---- the mannequin -----------------------------------------------------------------------------------------


class Glb:
    def __init__(self, path):
        data = open(path, "rb").read()
        magic, _version, length = struct.unpack_from("<III", data, 0)
        assert magic == 0x46546C67, "not a GLB"
        off = 12
        self.doc = None
        self.bin = b""
        while off < length:
            clen, ctype = struct.unpack_from("<II", data, off)
            chunk = data[off + 8 : off + 8 + clen]
            if ctype == 0x4E4F534A:
                self.doc = json.loads(chunk.decode("utf-8").rstrip("\x00 "))
            elif ctype == 0x004E4942:
                self.bin = chunk
            off += 8 + clen
        self.nodes = self.doc["nodes"]
        self.parent = {}
        for i, n in enumerate(self.nodes):
            for c in n.get("children", []):
                self.parent[c] = i
        self.by_name = {n.get("name"): i for i, n in enumerate(self.nodes) if n.get("name")}

    def accessor(self, index):
        a = self.doc["accessors"][index]
        view = self.doc["bufferViews"][a["bufferView"]]
        fmt, size = CT[a["componentType"]]
        n = NC[a["type"]]
        start = view.get("byteOffset", 0) + a.get("byteOffset", 0)
        stride = view.get("byteStride", size * n)
        return [
            list(struct.unpack_from("<" + fmt * n, self.bin, start + k * stride))
            for k in range(a["count"])
        ]

    def clip_locals(self, anim_name):
        """{node: {"t": [x, y, z], "r": [x, y, z, w]}} of a one-key stance clip, every node it moves."""
        anim = next(a for a in self.doc["animations"] if a.get("name") == anim_name)
        out = {}
        for ch in anim["channels"]:
            node = ch["target"]["node"]
            path = ch["target"]["path"]
            values = self.accessor(anim["samplers"][ch["sampler"]]["output"])
            out.setdefault(node, {})[path[0]] = values[0]
        return out

    def rest(self, i):
        n = self.nodes[i]
        return {
            "t": list(n.get("translation", [0.0, 0.0, 0.0])),
            "r": list(n.get("rotation", [0.0, 0.0, 0.0, 1.0])),
            "s": list(n.get("scale", [1.0, 1.0, 1.0])),
        }


class Rig:
    """The mannequin's joints in parents-first order, with a pose over them."""

    def __init__(self, glb):
        self.glb = glb
        self.order = []
        seen = set()

        def visit(i):
            if i in seen:
                return
            seen.add(i)
            self.order.append(i)
            for c in glb.nodes[i].get("children", []):
                visit(c)

        for i in range(len(glb.nodes)):
            if i not in glb.parent:
                visit(i)
        self.by_name = glb.by_name
        self.rest = {i: glb.rest(i) for i in self.order}
        self.rest_world = self.forward({i: self.rest[i] for i in self.order})

    def forward(self, pose):
        """{node: (world position, world rotation)} of a pose {node: {"t", "r"}} (rest where absent)."""
        out = {}
        for i in self.order:
            own = pose.get(i, {})
            at = own.get("t", self.rest[i]["t"])
            turn = own.get("r", self.rest[i]["r"])
            p = self.glb.parent.get(i)
            if p is None:
                out[i] = (list(at), list(turn))
            else:
                pp, pq = out[p]
                out[i] = (vadd(pp, qrot(pq, at)), qnorm(qmul(pq, turn)))
        return out

    def bone(self, joint, child):
        """The unit direction from `joint` to its child `child` at rest, in the model's frame."""
        a = self.rest_world[joint][0]
        b = self.rest_world[child][0]
        return vunit(vsub(b, a))

    def length(self, joint, child):
        return vlen(vsub(self.rest_world[child][0], self.rest_world[joint][0]))

    def set_aim(self, pose, joint, child, wanted):
        """Turns `joint` so that its bone to `child` points along `wanted` (model frame), with the
        rest of its turn as little as possible."""
        world = self.forward(pose)
        rest_q = self.rest_world[joint][1]
        delta = qbetween(qrot(rest_q, self.bone(joint, child)), vunit(wanted))
        q = qnorm(qmul(delta, rest_q))
        parent = self.glb.parent.get(joint)
        pq = world[parent][1] if parent is not None else IDENTITY
        pose[joint] = {"t": list(self.rest[joint]["t"]), "r": qnorm(qmul(qconj(pq), q))}

    def set_world_rotation(self, pose, joint, wanted):
        """Turns `joint` to the world rotation `wanted` (model frame)."""
        world = self.forward(pose)
        parent = self.glb.parent.get(joint)
        pq = world[parent][1] if parent is not None else IDENTITY
        pose[joint] = {"t": list(self.rest[joint]["t"]), "r": qnorm(qmul(qconj(pq), wanted))}

    def solve(self, pose, upper, lower, end, target, pole):
        """Two bones from `upper` (through `lower`, to `end` at rest) so that `end` reaches
        `target`: the middle joint bends towards `pole` (a direction in the model's frame)."""
        l1 = self.length(upper, lower)
        l2 = self.length(lower, end)
        world = self.forward(pose)
        root = world[upper][0]
        to = vsub(target, root)
        dist = min(max(vlen(to), abs(l1 - l2) + 1e-4), l1 + l2 - 1e-4)
        direction = vunit(to)
        along = (l1 * l1 - l2 * l2 + dist * dist) / (2.0 * dist)
        height = math.sqrt(max(l1 * l1 - along * along, 0.0))
        side = vsub(pole, vscale(direction, vdot(pole, direction)))
        if vlen(side) < 1e-6:
            side = vcross(direction, [0.0, 1.0, 0.0])
        middle = vadd(vadd(root, vscale(direction, along)), vscale(vunit(side), height))
        self.set_aim(pose, upper, lower, vsub(middle, root))
        self.set_aim(pose, lower, end, vsub(target, middle))


# ---- the key poses -----------------------------------------------------------------------------------------


def pose_from(locals, rig):
    """A pose of every node a stance clip moves, from its locals."""
    return {i: {"t": list(v.get("t", rig.rest[i]["t"])), "r": list(v.get("r", [0.0, 0.0, 0.0, 1.0]))} for i, v in locals.items()}


def pelvis_at(pose, rig, at, pitch_deg, roll_deg=0.0):
    rig.set_world_rotation(pose, rig.by_name["pelvis"], qnorm(qmul(qaxis([0, 0, 1], roll_deg), qaxis([1, 0, 0], pitch_deg))))
    pose[rig.by_name["pelvis"]]["t"] = list(at)


def spine(pose, rig, pitches):
    """Each joint of the spine bends by its share, about its parent's X (the sagittal plane)."""
    for name, deg in zip(["spine_01", "spine_02", "spine_03", "spine_04", "spine_05"], pitches):
        node = rig.by_name[name]
        pose[node] = {"t": list(rig.rest[node]["t"]), "r": qaxis([1, 0, 0], deg)}


def head_level(pose, rig, pitch_deg, lift_deg=0.0):
    """The neck and the head take the torso's pitch back between them, so the face is level
    (`lift_deg` above it)."""
    left = pitch_deg - lift_deg
    for name, share in (("neck_01", 0.35), ("neck_02", 0.3), ("neck_03", 0.15), ("head", 0.2)):
        node = rig.by_name[name]
        pose[node] = {"t": list(rig.rest[node]["t"]), "r": qaxis([1, 0, 0], left * share)}


def aim(pose, rig, joint, child, wanted):
    rig.set_aim(pose, rig.by_name[joint], rig.by_name[child], wanted)


def towards(pose, rig, joint, child, point):
    """Turns `joint` so that its bone to `child` points from where `joint` is at `point`."""
    at = rig.forward(pose)[rig.by_name[joint]][0]
    aim(pose, rig, joint, child, vsub(point, at))


def solve(pose, rig, upper, lower, end, target, pole):
    rig.solve(pose, rig.by_name[upper], rig.by_name[lower], rig.by_name[end], target, pole)


def hands_and_toes(rig):
    """All fours: pushed up on both hands under the shoulders, the toes on the ground, the
    hips low and the back lifted: where a push-off starts."""
    prone = pose_from(glb_prone(rig), rig)
    pose = prone
    pelvis_at(pose, rig, [0.0, 0.30, -0.84], -65.0)
    spine(pose, rig, [3.0, 3.0, 3.0, 3.0, 3.0])
    head_level(pose, rig, -65.0 + 15.0, 20.0)
    for side, sign in (("l", -1.0), ("r", 1.0)):
        solve(pose, rig, f"upperarm_{side}", f"lowerarm_{side}", f"hand_{side}",
              [0.25 * sign, 0.06, -1.22], [0.7 * sign, 0.3, 0.6])
        rig.set_world_rotation(pose, rig.by_name[f"hand_{side}"], qnorm(qmul(qaxis([1, 0, 0], -75.0), qaxis([0, 0, 1], 8.0 * sign))))
        solve(pose, rig, f"thigh_{side}", f"calf_{side}", f"foot_{side}",
              [0.12 * sign, 0.085, 0.0], [0.0, -1.0, 0.3])
        aim(pose, rig, f"foot_{side}", f"ball_{side}", [0.0, -0.5, 0.87])
    return pose


def glb_prone(rig):
    return rig.glb.clip_locals("pose_prone")


def mix(a, b, u):
    return [x + (y - x) * u for x, y in zip(a, b)]


def turn(a, b, u):
    """The unit vector `a` turned towards the unit vector `b` by the share `u` of the arc."""
    return qrot(qbetween(a, b) if u >= 1.0 else qpow(qbetween(a, b), u), a)


def qpow(q, u):
    """A rotation to the power `u`: the same axis, the angle times `u`."""
    n = math.sqrt(q[0] * q[0] + q[1] * q[1] + q[2] * q[2])
    if n < 1e-9:
        return list(IDENTITY)
    h = math.atan2(n, q[3]) * u
    s = math.sin(h) / n
    return [q[0] * s, q[1] * s, q[2] * s, math.cos(h)]


TOES_BACK = [0.0, -0.35, 0.94]
FLAT = [0.0, -0.31, -0.95]


def rising(rig, u):
    """From up on the knees (u = 0) to standing over the feet (u = 1): the body lifts and comes
    back over its legs, the knees come up off the ground, and the feet are drawn forward
    under it, pivoting over their toes (which stay on the ground) and coming flat. The
    ankles rise on the way so that the toes do not go through the ground."""
    pose = pose_from({}, rig)
    pelvis_at(pose, rig, mix([0.02, 0.42, -0.42], [0.01, 0.76, -0.20], u), mix([-32.0], [-8.0], u)[0])
    spine(pose, rig, mix([5.0, 5.0, 5.0, 4.0, 4.0], [2.0, 2.0, 2.0, 1.0, 1.0], u))
    pitch = mix([-32.0 + 23.0], [-8.0 + 8.0], u)[0]
    head_level(pose, rig, pitch, 0.0)
    toes = turn(TOES_BACK, FLAT, u)
    for side, sign in (("l", -1.0), ("r", 1.0)):
        # The knee bends towards where it is at the start (on the ground, behind and below
        # the hip) and at the end (before and below it).
        pole = mix([0.0, -0.36, 0.32], [0.02 * sign, -0.36, -0.06], u)
        ankle = mix([0.16 * sign, 0.085, 0.24], [0.15 * sign, 0.085, -0.02], u)
        ankle[1] += 0.13 * math.sin(math.pi * u)
        solve(pose, rig, f"thigh_{side}", f"calf_{side}", f"foot_{side}", ankle, pole)
        aim(pose, rig, f"foot_{side}", f"ball_{side}", toes)
        solve(pose, rig, f"upperarm_{side}", f"lowerarm_{side}", f"hand_{side}",
              mix([0.26 * sign, 0.50, -0.46], [0.27 * sign, 0.80, -0.34], u), [0.35 * sign, 0.0, 1.0])
        rig.set_world_rotation(pose, rig.by_name[f"hand_{side}"],
                               qnorm(qmul(qaxis([1, 0, 0], mix([-20.0], [-5.0], u)[0]), qaxis([0, 0, 1], mix([15.0], [12.0], u)[0] * sign))))
    return pose


def half_squat(rig):
    """Almost up: the feet where they stand, the knees still bent, the body a little low and
    forward. Between this and standing tall the legs straighten without the toes going under
    the ground."""
    pose = pose_from({}, rig)
    pelvis_at(pose, rig, [0.0, 0.86, -0.05], -3.0)
    spine(pose, rig, [1.0, 1.0, 1.0, 0.5, 0.5])
    head_level(pose, rig, -3.0 + 4.0, 0.0)
    for side, sign in (("l", -1.0), ("r", 1.0)):
        solve(pose, rig, f"thigh_{side}", f"calf_{side}", f"foot_{side}",
              [0.21 * sign, 0.08, 0.0], [0.02 * sign, -0.4, -0.1])
        rig.set_world_rotation(pose, rig.by_name[f"foot_{side}"], list(IDENTITY))
        solve(pose, rig, f"upperarm_{side}", f"lowerarm_{side}", f"hand_{side}",
              [0.30 * sign, 0.92, -0.30], [0.3 * sign, 0.0, 1.0])
        rig.set_world_rotation(pose, rig.by_name[f"hand_{side}"], qnorm(qmul(qaxis([1, 0, 0], -3.0), qaxis([0, 0, 1], 8.0 * sign))))
    return pose


def rounded(values, digits=6):
    return [round(v, digits) for v in values]


def main():
    glb = Glb(MANNEQUIN)
    rig = Rig(glb)
    prone = pose_from(glb.clip_locals("pose_prone"), rig)
    stand = pose_from(glb.clip_locals("pose_stand"), rig)
    keys = [prone, hands_and_toes(rig)]
    keys += [rising(rig, k / 4.0) for k in range(5)]
    keys += [half_squat(rig), stand]
    nodes = sorted(prone, key=lambda i: rig.order.index(i))
    tracks = []
    root = glb.by_name["pelvis"]
    tracks.append({"joint": "pelvis", "translation": [rounded(keys[k][root]["t"]) for k in range(len(TIMES))]})
    for i in nodes:
        name = glb.nodes[i].get("name")
        if name == "pelvis":
            tracks.append({"joint": name, "rotation": [rounded(qnorm(keys[k][i]["r"])) for k in range(len(TIMES))]})
            continue
        tracks.append({"joint": name, "rotation": [rounded(qnorm(keys[k].get(i, rig.rest[i])["r"])) for k in range(len(TIMES))]})
    clip = {
        "gamecraft_clip": 1,
        "name": NAME,
        "speed_mps": 0.0,
        "turn_rate_deg": 0.0,
        "loop": False,
        "times": TIMES,
        "tracks": tracks,
    }
    json.dump(clip, sys.stdout, indent=1)
    sys.stdout.write("\n")


if __name__ == "__main__":
    main()
