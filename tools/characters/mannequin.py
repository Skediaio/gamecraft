#!/usr/bin/env python3
"""Make the engine's mannequin: `examples/characters/mannequin.glb`.

A neutral mannequin that looks clothed (smooth shapes, no anatomical detail) on the canonical
humanoid skeleton of `docs/design/skeleton.md`, for the tests of skins, poses and gear. It
replaces the base body as the body the engine's tests draw (`tools/characters/README.md`).
Run headless with the Blender the repository pins (5.2 LTS):

    blender -b --factory-startup --python-exit-code 1 --python tools/characters/mannequin.py -- \
        --out examples/characters/mannequin.glb [--report /tmp/mannequin.json]

`--check` measures the body and its clips and writes nothing.

What it makes, in glTF's frame (Y up, metres, facing -Z):

- the 74 joints of `canonical-humanoid.json`, in palette order under the table's parents, each
  where the table's `rest` says (the base body's A-pose) and each at rest with the identity
  rotation, so a joint's rest transform is a translation and its inverse bind matrix the
  opposite translation;
- 16 body region meshes (`body_head`, `body_torso`, ...), each a closed smooth shape skinned
  to the one skin: a smooth head without features, a shirt-like trunk, a seat of trousers, sleeves and
  legs that are lofted tubes with a ball at the shoulder, the elbow and the knee, shoes with
  a flat sole, gloved hands with five fingers. A part that bends (a sleeve under a shoulder,
  a leg under the seat) starts inside the part it comes out of, so no pose opens a gap;
- the 8 bone sockets, by the rules of `docs/design/skeleton.md` on this body's surface;
- the stance clips and the locomotion clips the base body has (`pose_stand`, `pose_crouch`,
  `pose_prone`, `pose_prone_flat`, `idle`, `walk`, `run`, `crouch_idle`, `crouch_walk`,
  `prone_idle`, `crawl`), made
  by the same maths (`base_body.py`: its `Rig`, `stance_clips` and `locomotion_clips`, pure
  numpy) on this body's soles, and measured on this body's mesh by the same gates.

Blender makes the meshes, the skin and the normals; its exporter samples armature animation
at whole frames, which would resample a gait's 33 keys, orders joints by bone name and turns
a bone's frame to Blender's axes. So the script exports the still model and then writes the
skeleton's conventions and the clips into the file itself (`finish`): the joints' nodes, the
skin's joints and inverse bind matrices, the sockets under their joints, and the animations.
The result is the same bytes on every run (checked with `cmp`).
"""

from __future__ import annotations

import argparse
import hashlib
import json
import math
import pathlib
import struct
import sys
import tempfile

import numpy as np

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import base_body as gait  # noqa: E402  (the pose and gait maths of the base body, pure numpy)

TABLE = HERE / "canonical-humanoid.json"

# ---------------------------------------------------------------------------------------
# The shape, in glTF's frame: metres.

STAND_HEIGHT_M = 1.80
"""To the top of the head: the engine's default character height."""

CLOTH_RGBA = [0.50, 0.48, 0.45, 1.0]
"""One material for the whole mannequin: a neutral cloth grey."""

HEAD = [
    (1.572, 0.030, -0.085, 0.000), (1.582, 0.046, -0.100, 0.016), (1.596, 0.058, -0.112, 0.030),
    (1.612, 0.066, -0.122, 0.038), (1.630, 0.071, -0.132, 0.044), (1.650, 0.075, -0.140, 0.050),
    (1.672, 0.078, -0.145, 0.054), (1.696, 0.078, -0.145, 0.056), (1.720, 0.076, -0.140, 0.055),
    (1.742, 0.072, -0.130, 0.052), (1.762, 0.065, -0.115, 0.046), (1.780, 0.052, -0.090, 0.036),
    (1.794, 0.032, -0.060, 0.020),
]
HEAD_POWER = 2.3
HEAD_TOP = (STAND_HEIGHT_M, -0.020)
"""The head as horizontal sections like the trunk's (height, half width, front z, back z): a
narrow chin over the neck, widening to the skull at the eyes' height and closing in a flattened
crown whose pole (`HEAD_TOP`: height, z) is the stand height. The face has no features."""

# The trunk and the seat as horizontal sections: (height, half width, front z, back z). The
# collar sits round the neck's joints, which lean forward from the shoulders to the head, so
# the upper back stands further back than the neck's line by the width of a collar.
TORSO = [
    (1.000, 0.160, -0.135, 0.105), (1.021, 0.163, -0.138, 0.106), (1.080, 0.164, -0.142, 0.108),
    (1.160, 0.170, -0.152, 0.106), (1.240, 0.178, -0.168, 0.097), (1.300, 0.184, -0.190, 0.088),
    (1.326, 0.185, -0.196, 0.085), (1.380, 0.190, -0.194, 0.082), (1.420, 0.192, -0.180, 0.078),
    (1.455, 0.185, -0.158, 0.078), (1.480, 0.150, -0.118, 0.082), (1.505, 0.108, -0.088, 0.078),
    (1.525, 0.095, -0.078, 0.066),
]
PELVIS = [
    (0.830, 0.206, -0.100, 0.090), (0.880, 0.206, -0.118, 0.104), (0.930, 0.200, -0.126, 0.110),
    (0.956, 0.192, -0.128, 0.112), (1.000, 0.182, -0.134, 0.110), (1.021, 0.168, -0.136, 0.108),
    (1.040, 0.158, -0.134, 0.104),
]
TRUNK_POWER = 2.6
"""The exponent of a section's superellipse: 2 an ellipse, more a rounded rectangle."""

# A limb's tube: (distance from its first joint along the limb, half width[, half depth]).
# Negative distances run back over the joint, inside the part the limb comes out of.
SHOULDER_BALL_M = 0.058
ELBOW_BALL_M = 0.048
KNEE_BALL_M = 0.052
"""The balls over the shoulder, the elbow and the knee: a limb bends about their centre. The
knee's is as wide as the leg there: a deeper crouch walk folds the knee to 4 cm over the
ground, and what is rounder than that would go under."""
KNEE_SHARE = 0.5
"""How much of the knee's rings turns with the thigh at the joint itself, the rest with the
shin: the fold of a deep squat then keeps the knee's front over the ground."""
UPPER_ARM = [(0.0, 0.056), (0.08, 0.054), (0.16, 0.050), (0.22, 0.047), (0.265, 0.044),
             (0.2945, 0.041)]
FOREARM = [(0.0, 0.047), (0.06, 0.044), (0.12, 0.041), (0.18, 0.038), (0.22, 0.036, 0.029),
           (0.245, 0.034, 0.0235), (0.2721, 0.033, 0.0215), (0.284, 0.032, 0.0208)]
THIGH = [(-0.100, 0.046), (-0.060, 0.048), (-0.030, 0.050), (-0.020, 0.056), (-0.010, 0.064),
         (0.0, 0.070), (0.06, 0.074), (0.116, 0.073), (0.20, 0.076), (0.28, 0.073),
         (0.34, 0.066), (0.38, 0.058), (0.4258, 0.050), (0.441, 0.049)]
SHIN = [(-0.030, 0.046), (0.0, 0.050), (0.05, 0.052), (0.12, 0.055), (0.22, 0.052),
        (0.32, 0.048), (0.40, 0.044), (0.4576, 0.041), (0.4928, 0.039)]

# A shoe as sections across it, from the heel forward: (z from the ankle, half width, top
# height, sole height). The sole is flat on the ground under the ankle, as the base body's is.
SHOE = [(0.085, 0.036, 0.050, 0.004), (0.060, 0.043, 0.068, 0.0), (0.030, 0.046, 0.080, 0.0),
        (0.000, 0.048, 0.085, 0.0), (-0.040, 0.050, 0.082, 0.0), (-0.080, 0.051, 0.073, 0.0),
        (-0.120, 0.051, 0.062, 0.0), (-0.156, 0.050, 0.052, 0.0), (-0.190, 0.046, 0.044, 0.0),
        (-0.220, 0.038, 0.036, 0.002), (-0.240, 0.027, 0.028, 0.005), (-0.250, 0.012, 0.020, 0.008)]
SHOE_POWER = 3.0
HEEL_DOME_M = 0.012
TOE_DOME_M = 0.008

# A palm as sections along the hand: (distance from the wrist, half width, half thickness).
PALM = [(0.0, 0.034, 0.022), (0.030, 0.038, 0.020), (0.070, 0.041, 0.017), (0.117, 0.043, 0.014),
        (0.125, 0.040, 0.012)]
PALM_DOME_M = 0.006
# A finger's radii at its three joints, by finger.
FINGER_RADIUS = {"thumb": (0.0120, 0.0105, 0.0090), "index": (0.0095, 0.0085, 0.0075),
                 "middle": (0.0100, 0.0090, 0.0080), "ring": (0.0090, 0.0080, 0.0070),
                 "pinky": (0.0080, 0.0070, 0.0060)}
FINGERS = {"thumb": ("thumb_01", "thumb_02", "thumb_03"),
           "index": ("index_01", "index_02", "index_03"),
           "middle": ("middle_01", "middle_02", "middle_03"),
           "ring": ("ring_01", "ring_02", "ring_03"),
           "pinky": ("pinky_01", "pinky_02", "pinky_03")}

N_TRUNK = 40
"""Points around a section of the trunk or the seat."""
N_LIMB = 20
"""Points around a limb's tube."""
N_HEAD = 28
N_FOOT = 24
N_HAND = 16
N_FINGER = 8

X, Y, Z = np.array([1.0, 0.0, 0.0]), np.array([0.0, 1.0, 0.0]), np.array([0.0, 0.0, 1.0])


# ---------------------------------------------------------------------------------------
# Building blocks: every part is a closed surface of rings bridged by triangles.

class Part:
    """One body region: its vertices (glTF's frame), its triangles and each vertex's weights
    (a dict of joint index to weight)."""

    def __init__(self, name):
        self.name = name
        self.v = []
        self.f = []
        self.w = []

    def vertex(self, p, weights):
        self.v.append(np.asarray(p, float))
        self.w.append(dict(weights))
        return len(self.v) - 1

    def ring(self, points, weights):
        """Adds a ring of points, all with `weights` (a dict, or one per point); its first index."""
        first = len(self.v)
        ws = weights if isinstance(weights, list) else [weights] * len(points)
        for p, w in zip(points, ws):
            self.vertex(p, w)
        return first

    def bridge(self, a, b, n):
        for k in range(n):
            k2 = (k + 1) % n
            self.f.append((a + k, a + k2, b + k2))
            self.f.append((a + k, b + k2, b + k))

    def cap(self, a, n, centre, weights, at_end):
        """A flat cap over ring `a` (a fan to a vertex at `centre`)."""
        c = self.vertex(centre, weights)
        for k in range(n):
            k2 = (k + 1) % n
            if at_end:
                self.f.append((a + k, a + k2, c))
            else:
                self.f.append((a + k, c, a + k2))

    def orient(self):
        """Faces outwards: a closed surface whose signed volume is negative is flipped."""
        v = np.array(self.v)
        f = np.array(self.f)
        a, b, c = v[f[:, 0]], v[f[:, 1]], v[f[:, 2]]
        volume = float(np.sum(np.einsum("ij,ij->i", a, np.cross(b, c))) / 6.0)
        if volume < 0:
            self.f = [(t[0], t[2], t[1]) for t in self.f]


def unit(v):
    n = float(np.linalg.norm(v))
    return v / n if n > 1e-12 else np.array([0.0, -1.0, 0.0])


def superellipse(n, power):
    """`n` points round the unit superellipse |x|^power + |y|^power = 1, evenly spread in
    angle: their x and y. 2 is a circle, more a rounded square."""
    t = 2.0 * math.pi * np.arange(n) / n
    ct, st = np.cos(t), np.sin(t)
    e = 2.0 / power
    return np.sign(ct) * np.abs(ct) ** e, np.sign(st) * np.abs(st) ** e


def ring_points(centre, u, v, a, b, n, power=2.0):
    """`n` points around `centre`: `a` along `u`, `b` along `v`, an ellipse or a superellipse."""
    cx, sy = superellipse(n, power)
    return centre[None, :] + np.outer(cx * a, u) + np.outer(sy * b, v)


def frame(tangent, ref):
    """Two unit vectors square to `tangent` and to each other, `u` along `ref` as near as may
    be, with u x v = tangent (so a ring runs counter-clockwise seen from before the tangent)."""
    u = unit(np.cross(tangent, ref))
    if not np.isfinite(u).all() or float(np.linalg.norm(np.cross(tangent, ref))) < 1e-6:
        u = unit(np.cross(tangent, X if abs(tangent[0]) < 0.9 else Y))
    v = unit(np.cross(tangent, u))
    return u, v


def mix_of(station):
    """A station's weights: a joint (all of it) or a dict of joints."""
    return station if isinstance(station, dict) else {station: 1.0}


def station_weights(t, stations):
    """The weights at `t` of stations [(t_i, joint or dict of joints)]: a station's own on it,
    blending linearly to the next's; clamped at the ends."""
    if t <= stations[0][0]:
        return dict(mix_of(stations[0][1]))
    if t >= stations[-1][0]:
        return dict(mix_of(stations[-1][1]))
    for (ta, wa), (tb, wb) in zip(stations, stations[1:]):
        if ta <= t <= tb:
            u = (t - ta) / (tb - ta)
            out = {}
            for j, x in mix_of(wa).items():
                out[j] = out.get(j, 0.0) + x * (1.0 - u)
            for j, x in mix_of(wb).items():
                out[j] = out.get(j, 0.0) + x * u
            return out
    return dict(mix_of(stations[-1][1]))


def dome(part, centre, u, v, a, b, depth, direction, n, weights, power=2.0, rings=4):
    """A rounded end over a ring of half axes `a`, `b` at `centre`, bulging `depth` along
    `direction`: rings at shrinking radii, then the pole. Their vertex indices in the order
    of the surface, the pole as one index repeated `n` times (a degenerate ring)."""
    out = []
    for j in range(1, rings):
        phi = (math.pi / 2.0) * (1.0 - j / rings)
        c = centre + direction * depth * math.sin(math.pi / 2.0 - phi)
        ws = weights(c) if callable(weights) else weights
        out.append(part.ring(ring_points(c, u, v, a * math.cos(math.pi / 2.0 - phi),
                                        b * math.cos(math.pi / 2.0 - phi), n, power), ws))
    pole = centre + direction * depth
    ws = weights(pole) if callable(weights) else weights
    out.append([part.vertex(pole, ws)] * n)
    return out


def tube(part, points, sizes, params, stations, n, ref=Z, power=2.0, start=None, end=None,
         per_point_weights=None):
    """A lofted tube through `points` (the path), each ring of half axes `sizes[i]` (a scalar or
    (a, b)) square to the path, its weights those of `stations` at `params[i]`. `start` and
    `end` are None (open), "flat" (a fan to the centre) or a depth in metres (a rounded end).
    `per_point_weights(i, points)` gives the weights of ring `i` point by point instead."""
    # A ring is its first vertex index; a rounded end's pole a list of one index repeated.
    points = np.asarray(points, float)
    count = len(points)

    def weights_at(i, point):
        if per_point_weights is None:
            return station_weights(params[i], stations)
        return per_point_weights(i, point[None, :])[0]

    def end_weights(i, centre, direction):
        """The weights of a rounded end beyond ring `i`: its own, wherever the bulge goes."""
        if per_point_weights is None:
            return lambda p: station_weights(params[i] + float(np.dot(p - centre, direction)), stations)
        return lambda p: per_point_weights(i, p[None, :])[0]

    tangents = []
    for i in range(count):
        if i == 0:
            t = points[1] - points[0]
        elif i == count - 1:
            t = points[-1] - points[-2]
        else:
            t = unit(points[i + 1] - points[i]) + unit(points[i] - points[i - 1])
        tangents.append(unit(t))
    rings = []
    for i in range(count):
        u, v = frame(tangents[i], ref)
        size = sizes[i]
        a, b = (size, size) if np.isscalar(size) else size
        if per_point_weights is not None:
            pts = ring_points(points[i], u, v, a, b, n, power)
            ws = per_point_weights(i, pts)
            rings.append(part.ring(pts, ws))
        else:
            rings.append(part.ring(ring_points(points[i], u, v, a, b, n, power),
                                   station_weights(params[i], stations)))
    # A rounded start goes first, so the surface runs on from its pole.
    if isinstance(start, float):
        u, v = frame(tangents[0], ref)
        a, b = (sizes[0], sizes[0]) if np.isscalar(sizes[0]) else sizes[0]
        cap = dome(part, points[0], u, v, a, b, start, -tangents[0], n,
                   end_weights(0, points[0], -tangents[0]), power)
        rings = [cap[-1]] + cap[:-1] + rings
    for a, b in zip(rings, rings[1:]):
        if isinstance(a, list):
            fan_out(part, a[0], b, n, at_end=False)
        elif isinstance(b, list):
            fan_out(part, b[0], a, n, at_end=True)
        else:
            part.bridge(a, b, n)
    if isinstance(end, float):
        u, v = frame(tangents[-1], ref)
        a, b = (sizes[-1], sizes[-1]) if np.isscalar(sizes[-1]) else sizes[-1]
        cap = dome(part, points[-1], u, v, a, b, end, tangents[-1], n,
                   end_weights(count - 1, points[-1], tangents[-1]), power)
        prev = rings[-1]
        for r in cap:
            if isinstance(r, list):
                fan_out(part, r[0], prev, n, at_end=True)
            else:
                part.bridge(prev, r, n)
                prev = r
    elif end == "flat":
        part.cap(rings[-1], n, points[-1], weights_at(count - 1, points[-1]), at_end=True)
    if start == "flat":
        part.cap(rings[0], n, points[0], weights_at(0, points[0]), at_end=False)


def fan_out(part, pole, ring, n, at_end):
    """Triangles from a pole vertex to a ring."""
    for k in range(n):
        k2 = (k + 1) % n
        if at_end:
            part.f.append((ring + k, ring + k2, pole))
        else:
            part.f.append((ring + k, pole, ring + k2))


def straight(start, end, distances):
    """Points along the line from `start` toward `end` at the signed `distances` from it."""
    d = unit(np.asarray(end, float) - np.asarray(start, float))
    return [np.asarray(start, float) + d * t for t in distances]


# ---------------------------------------------------------------------------------------
# The skeleton.

def skeleton():
    """The joint names in palette order, their parents (-1 for the root) and their rest
    positions, from the table."""
    table = json.loads(TABLE.read_text())["joints"]
    names = [j["name"] for j in table]
    parents = [names.index(j["parent"]) if j["parent"] else -1 for j in table]
    pos = np.array([j["rest"] for j in table], float)
    return names, parents, pos


# ---------------------------------------------------------------------------------------
# The sixteen regions.

def build_body(names, parents, pos):
    """Every region as a Part, in `gait.REGIONS` order, and the joint index by name."""
    idx = {n: i for i, n in enumerate(names)}
    J = {n: pos[i] for i, n in enumerate(names)}
    parts = {}

    def trunk(part, sections, n, power, weights_of, top_pole=None):
        """Horizontal superellipse sections bridged into a closed shape: a flat cap at the
        bottom and, at the top, a flat cap or a pole at (height, z)."""
        cs, sy = superellipse(n, power)
        rings = []
        for i, (y, a, zf, zb) in enumerate(sections):
            c = np.array([0.0, y, (zf + zb) / 2.0])
            pts = c[None, :] + np.outer(cs * a, X) + np.outer(sy * (zb - zf) / 2.0, Z)
            rings.append(part.ring(pts, weights_of(i, pts)))
        for a, b in zip(rings, rings[1:]):
            part.bridge(a, b, n)
        part.cap(rings[0], n, np.array([0.0, sections[0][0], (sections[0][2] + sections[0][3]) / 2.0]),
                 weights_of(0, None), at_end=False)
        last = len(sections) - 1
        if top_pole is None:
            part.cap(rings[-1], n,
                     np.array([0.0, sections[-1][0], (sections[-1][2] + sections[-1][3]) / 2.0]),
                     weights_of(last, None), at_end=True)
        else:
            fan_out(part, part.vertex(np.array([0.0, top_pole[0], top_pole[1]]), weights_of(last, None)),
                    rings[-1], n, at_end=True)

    # The head: lofted sections from the chin to the crown, the pole the stand height.
    head = Part("body_head")
    trunk(head, HEAD, N_HEAD, HEAD_POWER, lambda i, pts: {idx["head"]: 1.0}, top_pole=HEAD_TOP)
    parts[head.name] = head

    # The neck: a tube through the neck joints, from inside the collar into the head.
    neck = Part("body_neck")
    neck_len = float(np.linalg.norm(J["neck_03"] - J["neck_01"]))
    path = straight(J["neck_01"], J["neck_03"],
                    [-0.075, -0.035, 0.0, neck_len * 0.5, neck_len, neck_len + 0.022])
    spine_stations = [(float(J[n][1]), idx[n]) for n in ("spine_05", "neck_01", "neck_02", "neck_03")]
    spine_stations.append((float(J["neck_03"][1]) + 0.020, idx["head"]))
    tube(neck, path, [0.058, 0.056, 0.054, 0.052, 0.050, 0.046], [float(p[1]) for p in path],
         spine_stations, N_LIMB, start="flat", end="flat")
    parts[neck.name] = neck

    # The trunk: the spine's joints by height, the shoulder caps towards the clavicles.
    torso = Part("body_torso")
    spine = [(float(J[n][1]), idx[n]) for n in ("spine_01", "spine_02", "spine_03", "spine_04", "spine_05")]
    spine.append((float(J["neck_01"][1]), idx["neck_01"]))

    def torso_weights(i, pts):
        def one(p):
            w = station_weights(float(p[1]), spine)
            side = min(max((abs(float(p[0])) - 0.12) / 0.05, 0.0), 1.0)
            lift = min(max((float(p[1]) - 1.39) / 0.05, 0.0), 1.0)
            lift *= min(max((1.505 - float(p[1])) / 0.03, 0.0), 1.0)
            c = side * lift
            if c <= 0.0:
                return w
            cl = idx["clavicle_l" if p[0] < 0 else "clavicle_r"]
            out = {j: v * (1.0 - c) for j, v in w.items()}
            out[cl] = out.get(cl, 0.0) + c
            return {j: v for j, v in out.items() if v > 1e-6}
        if pts is None:
            return station_weights(float(TORSO[i][0]), spine)
        return [one(p) for p in pts]

    trunk(torso, TORSO, N_TRUNK, TRUNK_POWER, torso_weights)
    parts[torso.name] = torso

    # The seat of the trousers: rigid on the pelvis.
    pelvis = Part("body_pelvis")
    trunk(pelvis, PELVIS, N_TRUNK, TRUNK_POWER, lambda i, pts: {idx["pelvis"]: 1.0})
    parts[pelvis.name] = pelvis

    # Limbs: each built from its own side's joints, so the right is the left mirrored by the
    # table's own places.
    for s in ("l", "r"):
        def limb(name, a, b, profile, stations, start, ref=Z):
            """A tube from joint `a` toward joint `b`: a rounded end of `start` metres over the
            joint (a ball), or a flat cap ("flat")."""
            part = Part(name)
            A, B = J[a], J[b]
            distances = [p[0] for p in profile]
            sizes = [p[1] if len(p) == 2 else (p[1], p[2]) for p in profile]
            tube(part, straight(A, B, distances), sizes, distances, stations, N_LIMB,
                 ref=ref, start=start, end="flat")
            parts[name] = part

        E, W = J[f"lowerarm_{s}"], J[f"hand_{s}"]
        ua, uat = idx[f"upperarm_{s}"], idx[f"upperarm_twist_01_{s}"]
        la, lat, hand = idx[f"lowerarm_{s}"], idx[f"lowerarm_twist_01_{s}"], idx[f"hand_{s}"]
        limb(f"body_upperarm_{s}", f"upperarm_{s}", f"lowerarm_{s}", UPPER_ARM,
             [(0.0, ua), (0.08, ua), (0.17, uat), (0.25, uat), (0.2945, la)], SHOULDER_BALL_M)
        # The forearm turns thin towards the wrist, square to the palm: its frame is the hand's.
        d = unit(J[f"middle_01_{s}"] - W)
        k = unit(J[f"pinky_01_{s}"] - J[f"index_01_{s}"])
        limb(f"body_forearm_{s}", f"lowerarm_{s}", f"hand_{s}", FOREARM,
             [(0.0, la), (0.09, la), (0.17, lat), (0.24, lat), (0.278, hand)], ELBOW_BALL_M,
             ref=np.cross(k, unit(W - E)))
        A, B_ = J[f"foot_{s}"], J[f"ball_{s}"]
        th, tht, ca, cat = (idx[f"thigh_{s}"], idx[f"thigh_twist_01_{s}"], idx[f"calf_{s}"],
                            idx[f"calf_twist_01_{s}"])
        ft, ba = idx[f"foot_{s}"], idx[f"ball_{s}"]
        # Over the knee the leg turns half with the thigh and half with the shin (`at_knee`),
        # so the fold of a deep squat keeps the knee over the ground; the rings past the
        # knee are the shin's and lie in its ball.
        at_knee = {tht: KNEE_SHARE, ca: 1.0 - KNEE_SHARE}
        limb(f"body_thigh_{s}", f"thigh_{s}", f"calf_{s}", THIGH,
             [(-0.100, idx["pelvis"]), (-0.020, idx["pelvis"]), (0.14, th), (0.26, tht),
              (0.3758, at_knee), (0.4408, ca)], "flat")
        limb(f"body_shin_{s}", f"calf_{s}", f"foot_{s}", SHIN,
             [(-KNEE_BALL_M, tht), (-0.004, at_knee), (0.030, ca), (0.10, ca), (0.24, cat),
              (0.36, cat), (0.398, cat), (0.4516, ft), (0.4928, ft)], KNEE_BALL_M)

        # The shoe: sections across the foot along the ankle-to-ball line, from a rounded heel
        # to a rounded toe; the frame is square to the ground, so the sole is flat.
        foot = Part(f"body_foot_{s}")
        fwd = unit(np.array([B_[0] - A[0], 0.0, B_[2] - A[2]]))
        centres = []
        sizes = []
        for dz, hw, top, sole in SHOE:
            along = A + fwd * (dz / fwd[2])
            centres.append(np.array([along[0], (top + sole) / 2.0, along[2]]))
            sizes.append((hw, (top - sole) / 2.0))
        ball_dz = float(B_[2] - A[2])
        tube(foot, centres, sizes, [dz for dz, _, _, _ in SHOE],
             [(SHOE[0][0], ft), (ball_dz + 0.035, ft), (ball_dz - 0.02, ba), (SHOE[-1][0], ba)],
             N_FOOT, ref=Y, power=SHOE_POWER, start=HEEL_DOME_M, end=TOE_DOME_M)
        parts[foot.name] = foot

        # The hand: a palm from the wrist to the knuckles, the front of it towards the
        # metacarpals of the fingers over it, and the five fingers along their joints.
        hand_part = Part(f"body_hand_{s}")
        fingers = ("index", "middle", "ring", "pinky")
        metacarpals = [idx[f"{f}_metacarpal_{s}"] for f in fingers]
        ks = [float(np.dot(J[f"{f}_01_{s}"] - W, k)) for f in fingers]
        knuckle_t = float(np.linalg.norm(J[f"middle_01_{s}"] - W))

        def palm_weights(i, pts):
            t = PALM[i][0] / knuckle_t
            u = min(max((t - 0.6) / 0.4, 0.0), 1.0)
            out = []
            for p in pts:
                along = float(np.dot(p - W, k))
                zone = sum(1 for z_i in range(1, 4) if along >= (ks[z_i - 1] + ks[z_i]) / 2.0)
                out.append({hand: 1.0 - u, metacarpals[zone]: u} if u > 0.0 else {hand: 1.0})
            return out

        tube(hand_part, [W + d * t for t, _, _ in PALM], [(hw, ht) for _, hw, ht in PALM],
             [t for t, _, _ in PALM], [(0.0, hand), (knuckle_t, hand)], N_HAND, ref=np.cross(k, d),
             power=3.0, start="flat", end=PALM_DOME_M, per_point_weights=palm_weights)

        for finger, (p1, p2, p3) in FINGERS.items():
            P1, P2, P3 = J[f"{p1}_{s}"], J[f"{p2}_{s}"], J[f"{p3}_{s}"]
            root = J[f"hand_{s}"] if finger == "thumb" else J[f"{finger}_metacarpal_{s}"]
            base = idx[f"hand_{s}"] if finger == "thumb" else idx[f"{finger}_metacarpal_{s}"]
            j1, j2, j3 = idx[f"{p1}_{s}"], idx[f"{p2}_{s}"], idx[f"{p3}_{s}"]
            r1, r2, r3 = FINGER_RADIUS[finger]
            path = [P1 - unit(P1 - root) * 0.012, P1]
            path += [P1 + (P2 - P1) * u for u in (0.34, 0.67)]
            path += [P2, P2 + (P3 - P2) * 0.5, P3]
            s_of = [0.0]
            for a, b in zip(path, path[1:]):
                s_of.append(s_of[-1] + float(np.linalg.norm(b - a)))
            sP1, sP2, sP3 = s_of[1], s_of[4], s_of[6]
            stations = [(0.0, base), (sP1 + 0.004, j1), (sP2 - 0.006, j1), (sP2 + 0.006, j2),
                        (sP3 - 0.004, j2), (sP3 + 0.002, j3), (s_of[-1], j3)]
            sizes = [r1 * 0.95, r1, r1 * 0.97, r1 * 0.94, r2, (r2 + r3) / 2.0, r3]
            tube(hand_part, path, sizes, s_of, stations, N_FINGER, start="flat", end=r3 * 1.1)
        parts[hand_part.name] = hand_part

    for part in parts.values():
        part.orient()
    assert sorted(parts) == sorted(gait.REGIONS), sorted(set(parts) ^ set(gait.REGIONS))
    return [parts[n] for n in gait.REGIONS], idx


def assemble(parts, names, pos):
    """The whole body as the gates and the writer want it: vertices, triangles, the region of
    each triangle, four influences per vertex."""
    v = np.concatenate([np.array(p.v) for p in parts])
    faces, region = [], []
    weights = []
    base = 0
    for r, p in enumerate(parts):
        for f in p.f:
            faces.append([i + base for i in f])
            region.append(r)
        weights.extend(p.w)
        base += len(p.v)
    faces = np.array(faces, dtype=np.int64)
    region = np.array(region, dtype=np.int64)
    n = len(v)
    joints4 = np.zeros((n, 4), dtype=np.uint8)
    weights4 = np.zeros((n, 4), dtype=np.float32)
    for i, w in enumerate(weights):
        top = sorted(w.items(), key=lambda kv: -kv[1])[:4]
        s = sum(x for _, x in top)
        for k, (j, x) in enumerate(top):
            joints4[i, k] = j
            weights4[i, k] = x / s if s > 0 else 0.0
    return v, faces, region, joints4, weights4


# ---------------------------------------------------------------------------------------
# The clips and the gates, the base body's.

def measure(names, parents, pos, v, faces, region, joints4, weights4):
    """The sockets, the stance clips and the locomotion clips on this body, measured as the
    engine skins it: (sockets, clips, locomotion, a report, the gates' refusals)."""
    idx = {n: i for i, n in enumerate(names)}
    rig = gait.Rig(names, parents, pos)
    stand_height = float(v[:, 1].max())
    eyes = pos[idx["eyes"]]
    head = pos[idx["head"]]
    head_centre = np.array([head[0], eyes[1], head[2]])
    head_radius = stand_height - eyes[1]
    # The soles of the mannequin's own shoes, for the ankle under a pitch.
    soles = []
    for side in ("l", "r"):
        ankle = pos[idx[f"foot_{side}"]]
        vi = np.unique(faces[region == gait.REGIONS.index(f"body_foot_{side}")].ravel())
        rel = v[vi] - ankle
        soles.append(rel[rel[:, 1] <= 0.015][:, [1, 2]])
    gait.SOLE = np.concatenate(soles)
    # The sockets are measured on the skin of the trunk and the head: the limbs' hidden ends
    # lie inside them.
    outer = [gait.REGIONS.index(r) for r in ("body_head", "body_neck", "body_torso", "body_pelvis")]
    vi = np.unique(np.concatenate([faces[region == r].ravel() for r in outer]))
    body = {"vertices": v[vi]}
    sock = gait.sockets(body, names, pos)
    every = np.arange(len(v))

    def lowest(q, t):
        """The body's lowest vertex under a pose, as the engine skins it."""
        return float(gait.skin_under(gait.palette_of(rig, q, t, pos), joints4, weights4, v, every)[:, 1].min())

    clips = gait.stance_clips(rig, stand_height, head_centre - head, head_radius, lowest)
    locomotion = gait.locomotion_clips(rig, clips)
    measured, refused = gait.check_clips(rig, clips, locomotion, pos, joints4, weights4, v, faces,
                                         region, head_centre - head, head_radius)
    return sock, clips, locomotion, {
        "stand_height_m": round(stand_height, 4),
        "head_centre": [round(float(x), 4) for x in head_centre],
        "head_radius_m": round(float(head_radius), 4),
        "measured": measured,
    }, refused


# ---------------------------------------------------------------------------------------
# Blender: the meshes, the skin and the normals.

BONE_LENGTH_M = 0.01
"""Every bone is this long and points straight up (Blender's +Z) with no roll: its frame is the
armature's, so its rest rotation is the identity in the file."""


def bone_name(i, name):
    """A bone's name in Blender: its palette index first, so the exporter, which walks a bone's
    children by name, lists the joints in palette order."""
    return f"{i:02d}_{name}"


def to_blender(x, y, z):
    """glTF's frame to Blender's: x right, y up, z back becomes x right, y forward, z up."""
    return (x, -z, y)


def q_to_blender(q):
    x, y, z, w = q
    return (w, x, -z, y)


def build_scene(names, parents, pos, parts, sockets):
    """The armature, the sixteen meshes with their vertex groups and the sockets as empties.
    Everything stands in Blender's frame, upright; the exporter turns it back to glTF's."""
    import bpy

    bpy.ops.wm.read_factory_settings(use_empty=True)
    scene = bpy.context.scene
    scene.name = "mannequin"
    arm = bpy.data.armatures.new("canonical-humanoid")
    rig = bpy.data.objects.new("canonical-humanoid", arm)
    scene.collection.objects.link(rig)
    bpy.context.view_layer.objects.active = rig
    rig.select_set(True)
    bpy.ops.object.mode_set(mode="EDIT")
    ebs = []
    for i, name in enumerate(names):
        eb = arm.edit_bones.new(bone_name(i, name))
        h = to_blender(*pos[i])
        eb.head = h
        eb.tail = (h[0], h[1], h[2] + BONE_LENGTH_M)
        eb.roll = 0.0
        ebs.append(eb)
    for i, p in enumerate(parents):
        if p >= 0:
            ebs[i].parent = ebs[p]
            ebs[i].use_connect = False
    bpy.ops.object.mode_set(mode="OBJECT")

    mat = bpy.data.materials.new("cloth")
    if mat.node_tree is None:
        mat.use_nodes = True  # before Blender 5 a new material has no nodes
    bsdf = mat.node_tree.nodes["Principled BSDF"]
    bsdf.inputs["Base Color"].default_value = tuple(CLOTH_RGBA)
    bsdf.inputs["Metallic"].default_value = 0.0
    bsdf.inputs["Roughness"].default_value = 0.75
    mat.use_backface_culling = True

    for part in parts:
        mesh = bpy.data.meshes.new(part.name)
        mesh.from_pydata([to_blender(*p) for p in part.v], [], [list(f) for f in part.f])
        mesh.update()
        for poly in mesh.polygons:
            poly.use_smooth = True
        mesh.materials.append(mat)
        obj = bpy.data.objects.new(part.name, mesh)
        scene.collection.objects.link(obj)
        obj.parent = rig
        groups = {}
        for i, w in enumerate(part.w):
            for j, x in w.items():
                if x <= 0.0:
                    continue
                g = groups.get(j)
                if g is None:
                    g = groups[j] = obj.vertex_groups.new(name=bone_name(j, names[j]))
                g.add([i], float(x), "REPLACE")
        mod = obj.modifiers.new("Armature", "ARMATURE")
        mod.object = rig

    for sname, (joint, at, rot) in sockets.items():
        e = bpy.data.objects.new(sname, None)
        e.empty_display_size = 0.02
        scene.collection.objects.link(e)
        e.location = to_blender(*at)
        e.rotation_mode = "QUATERNION"
        e.rotation_quaternion = q_to_blender([float(x) for x in rot])
    bpy.context.view_layer.update()
    return scene


def export(path):
    import bpy

    options = dict(
        filepath=path,
        export_format="GLB",
        export_yup=True,
        export_extras=False,
        export_copyright="CC0-1.0: made by tools/characters/mannequin.py (GameCraft) in Blender "
        + bpy.app.version_string,
        export_cameras=False,
        export_lights=False,
        export_texcoords=False,
        export_normals=True,
        export_tangents=False,
        export_materials="EXPORT",
        export_image_format="NONE",
        export_animations=False,
        export_skins=True,
        export_morph=False,
        export_rest_position_armature=True,
        export_armature_object_remove=True,
        export_def_bones=False,
        export_unused_images=False,
    )
    bpy.ops.export_scene.gltf(**options)


# ---------------------------------------------------------------------------------------
# The file: Blender's model with the skeleton's conventions and the clips written into it.

F32, U8, U16, U32 = gait.F32, gait.U8, gait.U16, gait.U32


def rounded(v, digits=5):
    return [round(float(x), digits) for x in v]


class Glb:
    """A glTF binary being edited: data is appended to its buffer, accessors to its document."""

    def __init__(self, path):
        raw = pathlib.Path(path).read_bytes()
        magic, version, total = struct.unpack_from("<III", raw, 0)
        if magic != 0x46546C67 or total != len(raw):
            sys.exit(f"{path}: not a glTF binary")
        self.doc = None
        self.bin = bytearray()
        off = 12
        while off < total:
            length, kind = struct.unpack_from("<II", raw, off)
            off += 8
            chunk = raw[off:off + length]
            off += length
            if kind == 0x4E4F534A:
                self.doc = json.loads(chunk.decode("utf-8").rstrip("\0 "))
            elif kind == 0x004E4942:
                self.bin = bytearray(chunk)
        if self.doc is None or not self.bin:
            sys.exit(f"{path}: no JSON chunk or no binary chunk")
        self.doc["buffers"] = [{"byteLength": len(self.bin)}]

    def add(self, array, kind, component, target=None, minmax=False):
        array = np.ascontiguousarray(array)
        while len(self.bin) % 4:
            self.bin.append(0)
        view = {"buffer": 0, "byteOffset": len(self.bin), "byteLength": int(array.nbytes)}
        if target:
            view["target"] = target
        self.bin.extend(array.tobytes())
        self.doc["bufferViews"].append(view)
        acc = {"bufferView": len(self.doc["bufferViews"]) - 1, "componentType": component,
               "count": int(array.shape[0]), "type": kind}
        if minmax:
            acc["min"] = [float(x) for x in np.atleast_1d(array.min(axis=0))]
            acc["max"] = [float(x) for x in np.atleast_1d(array.max(axis=0))]
        self.doc["accessors"].append(acc)
        return len(self.doc["accessors"]) - 1

    def read(self, accessor):
        """The values of an accessor of Blender's file: a list of tuples."""
        acc = self.doc["accessors"][accessor]
        view = self.doc["bufferViews"][acc["bufferView"]]
        fmt = {5126: "f", 5123: "H", 5125: "I", 5121: "B"}[acc["componentType"]]
        n = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4, "MAT4": 16}[acc["type"]]
        start = view.get("byteOffset", 0) + acc.get("byteOffset", 0)
        stride = view.get("byteStride", struct.calcsize(fmt) * n)
        return [struct.unpack_from("<" + fmt * n, self.bin, start + i * stride)
                for i in range(acc["count"])]

    def write(self, path):
        """Writes the file: the buffer as long as it is now that the clips are in it."""
        self.doc["buffers"] = [{"byteLength": len(self.bin)}]
        js = json.dumps(self.doc, separators=(",", ":"), ensure_ascii=False).encode("utf-8")
        js += b" " * ((4 - len(js) % 4) % 4)
        bn = bytes(self.bin) + b"\0" * ((4 - len(self.bin) % 4) % 4)
        with open(path, "wb") as f:
            f.write(struct.pack("<III", 0x46546C67, 2, 12 + 8 + len(js) + 8 + len(bn)))
            f.write(struct.pack("<II", len(js), 0x4E4F534A) + js)
            f.write(struct.pack("<II", len(bn), 0x004E4942) + bn)


def node_of(doc, name):
    for i, n in enumerate(doc["nodes"]):
        if n.get("name") == name:
            return i
    sys.exit(f"the file has no node `{name}`")


def finish(path, out_path, names, parents, pos, sockets, clips, locomotion, regions):
    """Writes the conventions of the canonical skeleton and the clips into Blender's file:
    the joints under their canonical names, checked where the table says; the sockets under
    their joints; the inverse bind matrices; the animations with what they declare. The nodes
    then run as the base body's did: the 74 joints in palette order, the 8 sockets, the 16
    meshes. Returns what was written, for the report."""
    glb = Glb(path)
    doc = glb.doc
    nodes = doc["nodes"]
    # 1. The joints: the bones' names without their palette prefix.
    for n in nodes:
        nm = n.get("name", "")
        if len(nm) > 2 and nm[:2].isdigit() and nm[2] == "_":
            n["name"] = nm[3:]
    by_name = {}
    for i, n in enumerate(nodes):
        if n.get("name") in names:
            by_name.setdefault(n["name"], i)
    if len(by_name) != len(names):
        sys.exit(f"the file has {len(by_name)} joints, the table {len(names)}")
    joints = [by_name[n] for n in names]
    skin = doc["skins"][0]
    if skin["joints"] != joints:
        sys.exit("Blender did not list the joints in palette order: the bones' names no longer sort")
    skin["name"] = "canonical-humanoid"
    skin["skeleton"] = joints[0]
    # 2. Every joint where the table says, at rest with the identity rotation.
    worst = 0.0
    for i, node in enumerate(joints):
        n = nodes[node]
        want = pos[i] - (pos[parents[i]] if parents[i] >= 0 else np.zeros(3))
        got = np.array(n.get("translation", [0.0, 0.0, 0.0]))
        rot = n.get("rotation", [0.0, 0.0, 0.0, 1.0])
        worst = max(worst, float(np.abs(got - want).max()))
        worst = max(worst, max(abs(rot[0]), abs(rot[1]), abs(rot[2]), abs(rot[3] - 1.0)))
        worst = max(worst, max(abs(s - 1.0) for s in n.get("scale", [1.0, 1.0, 1.0])))
        n.pop("rotation", None)
        n.pop("scale", None)
        if np.abs(want).max() > 0:
            n["translation"] = rounded(want, 6)
        else:
            n.pop("translation", None)
    if worst > 1e-5:
        sys.exit(f"Blender's joints are {worst:.6f} m or units from the table's rest pose")
    inverse_bind = np.zeros((len(names), 16), np.float32)
    for i in range(len(names)):
        m = np.eye(4, dtype=np.float32)
        m[:3, 3] = -pos[i].astype(np.float32)
        inverse_bind[i] = m.T.ravel()
    ibm = glb.read(skin["inverseBindMatrices"])
    worst = max(max(abs(a - b) for a, b in zip(ibm[k], inverse_bind[k])) for k in range(len(names)))
    if worst > 1e-5:
        sys.exit(f"Blender's inverse bind matrices are {worst:.6f} from the rest pose's")
    skin["inverseBindMatrices"] = glb.add(inverse_bind, "MAT4", F32)
    # 3. The sockets: each a child of its joint, where the rules put it; the empties' own
    #    numbers are checked against them.
    socket_nodes = []
    for sname in gait.SOCKETS:
        joint, at, rot = sockets[sname]
        node = node_of(doc, sname)
        got = np.array(nodes[node].get("translation", [0.0, 0.0, 0.0]))
        if np.abs(got - at).max() > 1e-4:
            sys.exit(f"{sname}: Blender put it at {got.tolist()}, the rules at {at.tolist()}")
        local = at - pos[names.index(joint)]
        out = {"name": sname}
        if np.abs(local).max() > 0:
            out["translation"] = rounded(local, 6)
        if np.abs(np.asarray(rot) - gait.IDENTITY_Q).max() > 1e-9:
            out["rotation"] = rounded(rot, 7)
        nodes[node] = out
        nodes[by_name[joint]].setdefault("children", []).append(node)
        socket_nodes.append(node)
    # 4. The nodes in the base body's order: joints, sockets, meshes; nothing but the root
    #    joint and the meshes at the scene's root.
    mesh_nodes = [i for i, n in enumerate(nodes) if "mesh" in n]
    order = joints + socket_nodes + mesh_nodes
    if sorted(order) != list(range(len(nodes))):
        sys.exit(f"{len(nodes)} nodes: joints, sockets and meshes do not make them all")
    nodes[:] = [nodes[i] for i in order]
    remap = {old: new for new, old in enumerate(order)}
    for n in nodes:
        if "children" in n:
            n["children"] = [remap[c] for c in n["children"]]
    skin["joints"] = [remap[j] for j in skin["joints"]]
    skin["skeleton"] = remap[skin["skeleton"]]
    doc["scenes"][0]["nodes"] = [remap[joints[0]]] + [remap[i] for i in mesh_nodes]
    doc["scenes"][0]["name"] = "mannequin"
    joints = list(range(len(names)))
    # 5. The clips, as the base body's writer writes them: every joint's rotation and the
    #    pelvis's place at each key, a gait's keys at whole frames' worth of nothing (the gait's
    #    own times), and what a locomotion clip declares.
    animations = []
    for cname in ("pose_stand", "pose_crouch", "pose_prone", "pose_prone_flat"):
        q, t = clips[cname]
        time = glb.add(np.array([0.0], np.float32), "SCALAR", F32, minmax=True)
        samplers, channels = [], []
        for i in joints:
            rot = glb.add(np.array([q[i]], np.float32), "VEC4", F32)
            samplers.append({"input": time, "output": rot, "interpolation": "LINEAR"})
            channels.append({"sampler": len(samplers) - 1, "target": {"node": i, "path": "rotation"}})
        tr = glb.add(np.array([t], np.float32), "VEC3", F32)
        samplers.append({"input": time, "output": tr, "interpolation": "LINEAR"})
        channels.append({"sampler": len(samplers) - 1, "target": {"node": 1, "path": "translation"}})
        animations.append({"name": cname, "samplers": samplers, "channels": channels})
    for cname, (keys, period, speed) in locomotion.items():
        time = glb.add(np.array([k[0] for k in keys], np.float32), "SCALAR", F32, minmax=True)
        samplers, channels = [], []
        still = np.array(keys[0][1])
        moved = [i for i in joints if any(np.abs(np.array(k[1][i]) - still[i]).max() > 1e-7 for k in keys)
                 or np.abs(still[i] - gait.IDENTITY_Q).max() > 1e-7]
        for i in moved:
            rot = glb.add(np.array([k[1][i] for k in keys], np.float32), "VEC4", F32)
            samplers.append({"input": time, "output": rot, "interpolation": "LINEAR"})
            channels.append({"sampler": len(samplers) - 1, "target": {"node": i, "path": "rotation"}})
        tr = glb.add(np.array([k[2] for k in keys], np.float32), "VEC3", F32)
        samplers.append({"input": time, "output": tr, "interpolation": "LINEAR"})
        channels.append({"sampler": len(samplers) - 1, "target": {"node": 1, "path": "translation"}})
        said = {"speed_mps": speed} if speed is not None else {}
        said["loop"] = True
        animations.append({"name": cname, "samplers": samplers, "channels": channels,
                           "extras": {"gamecraft": said}})
    doc["animations"] = animations
    doc["asset"]["version"] = "2.0"
    glb.write(out_path)
    return {"nodes": len(doc["nodes"]), "joints": joints, "region_nodes": [len(names) + len(gait.SOCKETS) + r
                                                                            for r in range(len(regions))]}


# ---------------------------------------------------------------------------------------

def main():
    argv = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else sys.argv[1:]
    cli = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    cli.add_argument("--out", help="the .glb to write")
    cli.add_argument("--report", help="a JSON file with the joints, sockets, regions and clips measured")
    cli.add_argument("--check", action="store_true", help="measure only: write no file")
    args = cli.parse_args(argv)
    if not args.check and not args.out:
        cli.error("--out is needed unless --check")

    def write_report():
        if args.report:
            pathlib.Path(args.report).write_text(json.dumps(report, indent=1) + "\n")

    names, parents, pos = skeleton()
    parts, _ = build_body(names, parents, pos)
    v, faces, region, joints4, weights4 = assemble(parts, names, pos)
    sockets, clips, locomotion, report, refused = measure(names, parents, pos, v, faces, region,
                                                          joints4, weights4)
    report["file"] = pathlib.Path(args.out).name if args.out else None
    report["vertices"] = int(len(v))
    report["triangles"] = int(len(faces))
    report["joints"] = {n: rounded(pos[i], 4) for i, n in enumerate(names)}
    report["sockets"] = {s: {"joint": sockets[s][0], "model": rounded(sockets[s][1], 4),
                             "local": rounded(sockets[s][1] - pos[names.index(sockets[s][0])], 4),
                             "rotation": rounded(sockets[s][2], 4)} for s in gait.SOCKETS}
    report["regions"] = {}
    for p in parts:
        pv = np.array(p.v)
        report["regions"][p.name] = {
            "triangles": int(len(p.f)), "vertices": int(len(p.v)),
            "min": rounded(pv.min(axis=0), 4), "max": rounded(pv.max(axis=0), 4),
            "joints": sorted({names[j] for w in p.w for j in w})}
    report["clips"] = {c: {"pelvis": rounded(clips[c][1], 4), **report["measured"]["stance"][c]}
                       for c in clips}
    report["locomotion"] = report["measured"]["locomotion"]
    del report["measured"]
    report["refused"] = refused
    print(f"mannequin: {len(v)} vertices, {len(faces)} triangles, stands "
          f"{report['stand_height_m']} m, head radius {report['head_radius_m']} m")
    for c, x in report["clips"].items():
        print(f"  {c}: head top {x['head_top_m']} m")
    for c, x in report["locomotion"].items():
        print(f"  {c}: {x['keys']} keys over {x['period_s']} s"
              + (f" at {x['speed_mps']} m/s" if x["speed_mps"] else "")
              + f", head top from {x['head_top_min_m']} m, lowest vertex {x['lowest_vertex_m']} m"
              + f", heels up to {x['heel_separation_max_m']} m apart")
    for s, x in report["sockets"].items():
        print(f"  {s}: under {x['joint']} at {x['model']} (local {x['local']}), "
              f"turned {x['rotation']}")
    if refused:
        write_report()
        sys.exit("refused, no file written:\n  " + "\n  ".join(refused))
    if args.check:
        write_report()
        return

    import bpy

    report["blender"] = bpy.app.version_string
    build_scene(names, parents, pos, parts, sockets)
    with tempfile.TemporaryDirectory(prefix="mannequin-") as tmp:
        raw = str(pathlib.Path(tmp) / "blender.glb")
        export(raw)
        written = finish(raw, args.out, names, parents, pos, sockets, clips, locomotion, gait.REGIONS)
    data = pathlib.Path(args.out).read_bytes()
    report["bytes"] = len(data)
    report["sha256"] = hashlib.sha256(data).hexdigest()
    report["nodes"] = written["nodes"]
    report["refused"] = []
    write_report()
    print(f"{args.out}: {len(data)} bytes, sha256 {report['sha256'][:16]}")


if __name__ == "__main__":
    main()
