#!/usr/bin/env python3
"""Generate GameCraft's base body: a neutral adult male on the canonical humanoid skeleton.

The body comes from Anny (Apache-2.0 code, NAVER) over the MakeHuman assets it ships
(CC0-1.0). This script takes Anny's rest mesh and its default 104-bone rig and writes a
glTF binary in the engine's axes and on the canonical skeleton of
`docs/design/skeleton.md` (the joint table is `canonical-humanoid.json` beside this file):

- the joints renamed and merged to the 74 canonical joints, every rest rotation the identity;
- the skin: JOINTS_0 / WEIGHTS_0 (the four heaviest influences, renormalised) and the inverse
  bind matrices, the bind pose being the rest pose;
- the mesh split into the body region meshes (`body_head`, `body_torso`, ...) gear may hide;
- the bone sockets (`socket_head`, `socket_hand_r`, ...) as child nodes of their joints;
- the one-key stance clips `pose_stand`, `pose_crouch`, `pose_prone`, `pose_prone_flat`.

No Blender, no network: Anny runs on the CPU from the files of its wheel. Only the free
install is used (`pip install anny[examples]`), never `anny[smpl]` and never the `smplx`
topology. See `README.md` for the exact install lines.

    python base_body.py --out ../../examples/characters/base-body.glb [--report report.json]
"""

from __future__ import annotations

import argparse
import json
import math
import pathlib
import struct
import sys

import numpy as np

HERE = pathlib.Path(__file__).resolve().parent
TABLE = HERE / "canonical-humanoid.json"

# The phenotype: Anny's parameters, each 0..1. gender 0 is male; age 2/3 is MakeHuman's
# "young" anchor (an adult of about 25); height is chosen so that the body stands about
# 1.80 m, the engine's default character height. The engine scales the body to each
# character's height anyway.
PHENOTYPE = dict(gender=0.0, age=2.0 / 3.0, muscle=0.6, weight=0.5, height=0.40, proportions=0.5)

# Plain colours, no textures yet: skin and nothing else.
SKIN_RGBA = [0.62, 0.46, 0.37, 1.0]

# The upright shares of the stance clips (pose.rs: POSE_*_UPRIGHT).
CROUCH_UPRIGHT = 0.55
PRONE_UPRIGHT = 0.2
PRONE_FLAT_UPRIGHT = 0.1

SOCKETS = ["socket_head", "socket_eyes", "socket_chest", "socket_back",
           "socket_hand_r", "socket_hand_l", "socket_hip_l", "socket_hip_r"]

REGIONS = ["body_head", "body_neck", "body_torso", "body_pelvis",
           "body_upperarm_l", "body_upperarm_r", "body_forearm_l", "body_forearm_r",
           "body_hand_l", "body_hand_r", "body_thigh_l", "body_thigh_r",
           "body_shin_l", "body_shin_r", "body_foot_l", "body_foot_r"]


# ---------------------------------------------------------------------------------------
# Small rotation maths: quaternions as [x, y, z, w], as glTF stores them.

def q_mul(a, b):
    ax, ay, az, aw = a
    bx, by, bz, bw = b
    return np.array([
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ])


def q_conj(q):
    return np.array([-q[0], -q[1], -q[2], q[3]])


def q_axis(axis, angle):
    axis = np.asarray(axis, float)
    axis = axis / np.linalg.norm(axis)
    s = math.sin(angle / 2.0)
    return np.array([axis[0] * s, axis[1] * s, axis[2] * s, math.cos(angle / 2.0)])


def q_rot(q, v):
    p = np.array([v[0], v[1], v[2], 0.0])
    return q_mul(q_mul(q, p), q_conj(q))[:3]


def q_from_to(a, b):
    """The shortest rotation taking direction `a` to direction `b`."""
    a = np.asarray(a, float) / np.linalg.norm(a)
    b = np.asarray(b, float) / np.linalg.norm(b)
    c = np.cross(a, b)
    d = float(np.dot(a, b))
    if d < -0.999999:
        ortho = np.cross(a, [1.0, 0.0, 0.0])
        if np.linalg.norm(ortho) < 1e-6:
            ortho = np.cross(a, [0.0, 1.0, 0.0])
        return q_axis(ortho, math.pi)
    q = np.array([c[0], c[1], c[2], 1.0 + d])
    return q / np.linalg.norm(q)


def q_from_matrix(m):
    """A rotation matrix (columns are the frame's axes) as a quaternion."""
    t = m[0, 0] + m[1, 1] + m[2, 2]
    if t > 0:
        s = math.sqrt(t + 1.0) * 2
        q = [(m[2, 1] - m[1, 2]) / s, (m[0, 2] - m[2, 0]) / s, (m[1, 0] - m[0, 1]) / s, 0.25 * s]
    elif m[0, 0] > m[1, 1] and m[0, 0] > m[2, 2]:
        s = math.sqrt(1.0 + m[0, 0] - m[1, 1] - m[2, 2]) * 2
        q = [0.25 * s, (m[0, 1] + m[1, 0]) / s, (m[0, 2] + m[2, 0]) / s, (m[2, 1] - m[1, 2]) / s]
    elif m[1, 1] > m[2, 2]:
        s = math.sqrt(1.0 + m[1, 1] - m[0, 0] - m[2, 2]) * 2
        q = [(m[0, 1] + m[1, 0]) / s, 0.25 * s, (m[1, 2] + m[2, 1]) / s, (m[0, 2] - m[2, 0]) / s]
    else:
        s = math.sqrt(1.0 + m[2, 2] - m[0, 0] - m[1, 1]) * 2
        q = [(m[0, 2] + m[2, 0]) / s, (m[1, 2] + m[2, 1]) / s, 0.25 * s, (m[1, 0] - m[0, 1]) / s]
    q = np.array(q)
    return q / np.linalg.norm(q)


IDENTITY_Q = np.array([0.0, 0.0, 0.0, 1.0])


# ---------------------------------------------------------------------------------------
# The body from Anny, in the engine's axes.

def anny_to_engine(p):
    """Anny is Z up, facing -Y, its left at +X. The engine is Y up, facing -Z, its left at
    -X (right-handed both): (x, y, z) -> (-x, z, y), a proper rotation."""
    p = np.asarray(p, float)
    return np.stack([-p[..., 0], p[..., 2], p[..., 1]], axis=-1)


def load_anny():
    import torch  # noqa: F401  (Anny needs it; imported here so --help works without it)
    import anny

    model = anny.Anny(rig="anny", topology="anny")
    out = model(phenotype_kwargs=PHENOTYPE)
    rest = out["rest_vertices"][0].detach().cpu().numpy().astype(np.float64)
    heads = out["rest_bone_heads"][0].detach().cpu().numpy().astype(np.float64)
    return {
        "labels": list(model.bone_labels),
        "vertices": anny_to_engine(rest),
        "heads": anny_to_engine(heads),
        "faces": model.faces.detach().cpu().numpy().astype(np.int64),
        "uv": model.texture_coordinates.detach().cpu().numpy().astype(np.float64),
        "uv_faces": model.face_texture_coordinate_indices.detach().cpu().numpy().astype(np.int64),
        "weights": model.vertex_bone_weights.detach().cpu().numpy().astype(np.float64),
        "bones": model.vertex_bone_indices.detach().cpu().numpy().astype(np.int64),
    }


def canonical_joints(body, table):
    """Each canonical joint's rest position (model space) and parent index, and the map of
    each Anny bone to the canonical joint that takes its weights."""
    labels = body["labels"]
    heads = body["heads"]
    joints = table["joints"]
    names = [j["name"] for j in joints]
    anny_to = {}
    for i, j in enumerate(joints):
        for a in j["anny"]:
            if a not in labels:
                sys.exit(f"Anny's rig has no bone {a!r} (canonical joint {j['name']!r})")
            if a in anny_to:
                sys.exit(f"Anny bone {a!r} is claimed twice")
            anny_to[a] = i
    missing = [label for label in labels if label not in anny_to]
    if missing:
        sys.exit(f"Anny bones no canonical joint takes: {missing}")
    pos = np.zeros((len(joints), 3))
    for i, j in enumerate(joints):
        if j["at"] == "ground":
            pos[i] = 0.0
        elif j["at"] == "eyes":
            pos[i] = (heads[labels.index("eye.L")] + heads[labels.index("eye.R")]) / 2
        elif j["at"] == "toes":
            firsts = [a for a in j["anny"] if a.split(".")[0].endswith("-1")]
            pos[i] = np.mean([heads[labels.index(a)] for a in firsts], axis=0)
        else:
            pos[i] = heads[labels.index(j["anny"][0])]
    parents = [names.index(j["parent"]) if j["parent"] else -1 for j in joints]
    return names, parents, pos, np.array([anny_to[label] for label in labels])


def ground_and_centre(body, pos):
    """Moves the body so that its lowest vertex is on y = 0 and the pelvis is over the
    origin; the root joint is the origin."""
    pelvis = pos[1]
    shift = np.array([-pelvis[0], -body["vertices"][:, 1].min(), -pelvis[2]])
    body["vertices"] = body["vertices"] + shift
    out = pos + shift
    out[0] = 0.0
    return out


def fold_weights(body, anny_to, joints):
    """Each vertex's Anny influences summed per canonical joint, the four heaviest kept,
    heaviest first, renormalised."""
    n = body["weights"].shape[0]
    full = np.zeros((n, joints))
    canon = anny_to[body["bones"]]
    np.add.at(full, (np.repeat(np.arange(n), canon.shape[1]), canon.ravel()), body["weights"].ravel())
    order = np.argsort(-full, axis=1, kind="stable")[:, :4]
    w = np.take_along_axis(full, order, axis=1)
    w[w < 1e-4] = 0.0
    s = w.sum(axis=1, keepdims=True)
    w = np.where(s > 0, w / np.where(s > 0, s, 1), np.array([1.0, 0, 0, 0]))
    order = np.where(w > 0, order, 0)
    return order.astype(np.uint8), w.astype(np.float32), full


def vertex_normals(v, f):
    n = np.zeros_like(v)
    tri = np.cross(v[f[:, 1]] - v[f[:, 0]], v[f[:, 2]] - v[f[:, 0]])
    for k in range(3):
        np.add.at(n, f[:, k], tri)
    length = np.linalg.norm(n, axis=1, keepdims=True)
    return n / np.where(length > 0, length, 1)


# How far the belt line is over the hip joints, metres: where the torso ends and the pelvis
# begins, and where the hip sockets are.
BELT_OVER_HIPS_M = 0.06


def face_regions(full, faces, table, v, pos, names):
    """The region of each triangle: the region whose joints weigh most over its corners,
    then, for the trunk, by lines a tailor would use: above the belt line it is torso,
    below it pelvis, down to the leg openings (a line from the crotch up to the outside of
    the hip joint); below those the thighs."""
    region_of_joint = np.array([REGIONS.index(j["region"]) for j in table["joints"]])
    per_vertex = np.zeros((full.shape[0], len(REGIONS)))
    for r in range(len(REGIONS)):
        per_vertex[:, r] = full[:, region_of_joint == r].sum(axis=1)
    region = per_vertex[faces].sum(axis=1).argmax(axis=1)

    torso, pelvis = REGIONS.index("body_torso"), REGIONS.index("body_pelvis")
    thighs = {REGIONS.index("body_thigh_l"), REGIONS.index("body_thigh_r")}
    centre = v[faces].mean(axis=1)
    hips_y = pos[names.index("pelvis")][1]
    belt = hips_y + BELT_OVER_HIPS_M
    between = v[(np.abs(v[:, 0]) < 0.01) & (v[:, 1] > 0.3 * v[:, 1].max()) & (v[:, 1] < hips_y)]
    crotch = between[:, 1].min()
    hip_x = abs(pos[names.index("thigh_l")][0]) * 1.6
    opening = crotch + (hips_y - crotch) * np.clip(np.abs(centre[:, 0]) / hip_x, 0.0, 1.0)
    trunk = np.isin(region, [torso, pelvis] + sorted(thighs))
    region = np.where(trunk & (centre[:, 1] >= belt), torso, region)
    region = np.where(trunk & (centre[:, 1] < belt) & (centre[:, 1] >= opening), pelvis, region)
    low = trunk & (centre[:, 1] < opening) & np.isin(region, [torso, pelvis])
    side = np.where(centre[:, 0] < 0, REGIONS.index("body_thigh_l"), REGIONS.index("body_thigh_r"))
    return np.where(low, side, region)


# ---------------------------------------------------------------------------------------
# Sockets.

def near(v, centre, box):
    return np.all(np.abs(v - centre) <= box, axis=1)


def sockets(body, names, pos):
    """Each socket's joint, its place in the model (rest pose) and its rotation in the model."""
    v = body["vertices"]
    J = {n: pos[i] for i, n in enumerate(names)}
    out = {}

    top = v[v[:, 1].argmax()]
    out["socket_head"] = ("head", np.array([J["head"][0], top[1], J["head"][2]]), IDENTITY_Q)
    out["socket_eyes"] = ("eyes", J["eyes"].copy(), IDENTITY_Q)

    h = J["spine_05"][1]
    band = v[near(v, np.array([0.0, h, 0.0]), np.array([0.03, 0.015, 1.0]))]
    out["socket_chest"] = ("spine_05", np.array([0.0, h, band[:, 2].min()]), IDENTITY_Q)
    out["socket_back"] = ("spine_05", np.array([0.0, h, band[:, 2].max()]), IDENTITY_Q)

    # On the belt line, on the outside of the hips.
    hb = J["pelvis"][1] + BELT_OVER_HIPS_M
    for s, sign in (("l", -1.0), ("r", 1.0)):
        side = v[near(v, np.array([0.0, hb, J["pelvis"][2]]), np.array([1.0, 0.015, 0.04]))]
        side = side[side[:, 0] * sign > 0]
        x = side[np.argmax(side[:, 0] * sign), 0]
        out[f"socket_hip_{s}"] = ("pelvis", np.array([x, hb, J["pelvis"][2]]), IDENTITY_Q)

    # The grip: the frame of a weapon held in the closed hand. -Z (the bore) along the hand,
    # from the wrist to the middle knuckle; +Y from the little finger's knuckle to the index
    # finger's, made square to it; the origin in the middle of the fist, 60 % of the way to
    # the knuckles and 2.5 cm in front of the palm.
    for s in ("r", "l"):
        wrist, middle = J[f"hand_{s}"], J[f"middle_01_{s}"]
        index, little = J[f"index_01_{s}"], J[f"pinky_01_{s}"]
        fwd = middle - wrist
        fwd /= np.linalg.norm(fwd)
        up = index - little
        up -= fwd * np.dot(up, fwd)
        up /= np.linalg.norm(up)
        z = -fwd
        x = np.cross(up, z)
        frame = np.stack([x, up, z], axis=1)
        palm = -x if s == "r" else x  # the palm faces the grip: the weapon's -X for the right hand
        origin = wrist + 0.6 * (middle - wrist) + 0.025 * palm
        out[f"socket_hand_{s}"] = (f"hand_{s}", origin, q_from_matrix(frame))
    return out


# ---------------------------------------------------------------------------------------
# The stance clips, authored for the simulation's ladder (docs/design/animation.md).

class Rig:
    def __init__(self, names, parents, pos):
        self.names = names
        self.parents = parents
        self.rest = pos
        self.offset = np.array([pos[i] - (pos[p] if p >= 0 else 0) for i, p in enumerate(parents)])

    def idx(self, name):
        return self.names.index(name)

    def fk(self, local_q, root_t):
        """Model-space rotation and position of every joint for local rotations and the
        translation of the root's child chain (the pelvis' local translation)."""
        n = len(self.names)
        gq = [None] * n
        gp = np.zeros((n, 3))
        for i, p in enumerate(self.parents):
            t = self.offset[i] if i != 1 else root_t
            if p < 0:
                gq[i], gp[i] = local_q[i], t
            else:
                gq[i] = q_mul(gq[p], local_q[i])
                gp[i] = gp[p] + q_rot(gq[p], t)
        return gq, gp


def set_global(rig, q, gq, joint, want):
    """Sets the local rotation of `joint` so that its model-space rotation is `want`."""
    i = rig.idx(joint)
    p = rig.parents[i]
    q[i] = q_mul(q_conj(gq[p]), want)


def solve_leg(rig, q, root_t, s, ankle, foot_global):
    """Two bones: thigh and calf reach from the hip to `ankle`, the knee to the front."""
    hip, knee, foot = rig.idx(f"thigh_{s}"), rig.idx(f"calf_{s}"), rig.idx(f"foot_{s}")
    l1 = np.linalg.norm(rig.offset[knee])
    l2 = np.linalg.norm(rig.offset[foot])
    gq, gp = rig.fk(q, root_t)
    h = gp[hip]
    d = ankle - h
    dist = min(np.linalg.norm(d), (l1 + l2) * 0.9999)
    dirn = d / np.linalg.norm(d)
    # The knee goes towards the body's front, square to the hip-ankle line.
    front = q_rot(gq[rig.idx("pelvis")], [0.0, 0.0, -1.0])
    pole = front - dirn * np.dot(front, dirn)
    pole /= np.linalg.norm(pole)
    a = (dist * dist + l1 * l1 - l2 * l2) / (2 * dist * l1)
    a = math.acos(max(-1.0, min(1.0, a)))
    k = h + l1 * (dirn * math.cos(a) + pole * math.sin(a))
    thigh_g = q_mul(q_from_to(q_rot(gq[rig.parents[hip]], rig.offset[knee]), k - h), gq[rig.parents[hip]])
    set_global(rig, q, gq, f"thigh_{s}", thigh_g)
    gq, gp = rig.fk(q, root_t)
    calf_g = q_mul(q_from_to(q_rot(gq[hip], rig.offset[foot]), ankle - gp[knee]), gq[hip])
    set_global(rig, q, gq, f"calf_{s}", calf_g)
    gq, gp = rig.fk(q, root_t)
    set_global(rig, q, gq, f"foot_{s}", foot_global)


def head_top(rig, q, root_t, head_offset, radius):
    gq, gp = rig.fk(q, root_t)
    h = rig.idx("head")
    centre = gp[h] + q_rot(gq[h], head_offset)
    return centre[1] + radius


def point_arm(rig, q, root_t, s, elbow, wrist):
    gq, gp = rig.fk(q, root_t)
    ua, la, hand = rig.idx(f"upperarm_{s}"), rig.idx(f"lowerarm_{s}"), rig.idx(f"hand_{s}")
    parent = gq[rig.parents[ua]]
    g = q_mul(q_from_to(q_rot(parent, rig.offset[la]), elbow - gp[ua]), parent)
    set_global(rig, q, gq, f"upperarm_{s}", g)
    gq, gp = rig.fk(q, root_t)
    g2 = q_mul(q_from_to(q_rot(gq[ua], rig.offset[hand]), wrist - gp[la]), gq[ua])
    set_global(rig, q, gq, f"lowerarm_{s}", g2)


def bisect(f, lo, hi, target, steps=60):
    """`x` in [lo, hi] with f(x) = target, f monotonic."""
    flo = f(lo) - target
    for _ in range(steps):
        mid = (lo + hi) / 2
        fm = f(mid) - target
        if (fm < 0) == (flo < 0):
            lo, flo = mid, fm
        else:
            hi = mid
    return (lo + hi) / 2


def stance_clips(rig, stand_height, head_offset, radius):
    """Local rotations and the pelvis translation of each stance clip."""
    n = len(rig.names)
    clips = {}
    rest_q = [IDENTITY_Q.copy() for _ in range(n)]
    pelvis_rest = rig.offset[1].copy()
    clips["pose_stand"] = (rest_q, pelvis_rest)
    scale = stand_height / 1.8
    X = [1.0, 0.0, 0.0]

    # Crouch (0.55): the pelvis low and back, the feet ahead, the torso bent forward over
    # the knees, the head level; the pelvis height found for the head's top.
    def crouch(pelvis_y):
        q = [IDENTITY_Q.copy() for _ in range(n)]
        t = np.array([0.0, pelvis_y, 0.12 * scale])
        for name, deg in (("spine_01", -12), ("spine_02", -12), ("spine_03", -10),
                          ("spine_04", -8), ("spine_05", -8)):
            q[rig.idx(name)] = q_axis(X, math.radians(deg))
        gq, _ = rig.fk(q, t)
        set_global(rig, q, gq, "head", IDENTITY_Q)
        for s in ("l", "r"):
            a = rig.rest[rig.idx(f"foot_{s}")]
            solve_leg(rig, q, t, s, np.array([a[0], a[1], a[2] - 0.12 * scale]), IDENTITY_Q)
        return q, t

    y = bisect(lambda py: head_top(rig, crouch(py)[0], crouch(py)[1], head_offset, radius),
               0.25 * scale, pelvis_rest[1], CROUCH_UPRIGHT * stand_height)
    clips["pose_crouch"] = crouch(y)

    # Prone (0.2): face down along the facing, up on the elbows, the back arched until the
    # top of the head is at the notch's height, the head level and looking ahead; the feet
    # stretched back, their tops on the ground. Prone flat (0.1): the back straight, the
    # head turned to the right and lying on its cheek, the arms the same.
    body = q_axis(X, -math.pi / 2)
    lying = 0.11 * scale

    def prone(arch_deg, flat):
        q = [IDENTITY_Q.copy() for _ in range(n)]
        q[1] = body.copy()
        t = np.array([0.0, lying, 0.0])
        for name in ("spine_02", "spine_03", "spine_04", "spine_05"):
            q[rig.idx(name)] = q_axis(X, math.radians(arch_deg / 4))
        gq, _ = rig.fk(q, t)
        if flat:
            set_global(rig, q, gq, "head", q_mul(body, q_axis([0.0, 1.0, 0.0], -math.pi / 2)))
        else:
            set_global(rig, q, gq, "head", IDENTITY_Q)
        for s in ("l", "r"):
            a = rig.rest[rig.idx(f"foot_{s}")]
            gq, gp = rig.fk(q, t)
            hip = gp[rig.idx(f"thigh_{s}")]
            reach = np.linalg.norm(rig.offset[rig.idx(f"calf_{s}")]) + np.linalg.norm(
                rig.offset[rig.idx(f"foot_{s}")])
            ankle = np.array([a[0] * 1.3, 0.07 * scale, hip[2] + 0.995 * reach])
            solve_leg(rig, q, t, s, ankle, q_axis(X, math.pi))
            gq, gp = rig.fk(q, t)
            sh = gp[rig.idx(f"upperarm_{s}")]
            ua = np.linalg.norm(rig.offset[rig.idx(f"lowerarm_{s}")])
            la = np.linalg.norm(rig.offset[rig.idx(f"hand_{s}")])
            drop = max(sh[1] - 0.05 * scale, 0.05)
            ahead = math.sqrt(max(ua * ua - drop * drop, 0.0))
            elbow = np.array([sh[0] * 1.15, sh[1] - drop, sh[2] - ahead])
            wrist = np.array([sh[0] * 0.35, 0.06 * scale, elbow[2] - la])
            point_arm(rig, q, t, s, elbow, wrist)
        return q, t

    arch = bisect(lambda deg: head_top(rig, *prone(deg, False), head_offset, radius),
                  0.0, 80.0, PRONE_UPRIGHT * stand_height)
    clips["pose_prone"] = shift_feet_to_origin(rig, *prone(arch, False))
    clips["pose_prone_flat"] = shift_feet_to_origin(rig, *prone(0.0, True))
    return clips


def shift_feet_to_origin(rig, q, t):
    """A lying body puts its feet at the origin and its head end ahead."""
    _, gp = rig.fk(q, t)
    ankles = (gp[rig.idx("foot_l")] + gp[rig.idx("foot_r")]) / 2
    return q, t - np.array([0.0, 0.0, ankles[2]])


# ---------------------------------------------------------------------------------------
# The glTF binary.

class Glb:
    def __init__(self):
        self.bin = bytearray()
        self.views = []
        self.accessors = []

    def add(self, array, kind, component, target=None, minmax=False, normalized=False):
        array = np.ascontiguousarray(array)
        while len(self.bin) % 4:
            self.bin.append(0)
        view = {"buffer": 0, "byteOffset": len(self.bin), "byteLength": array.nbytes}
        if target:
            view["target"] = target
        self.bin.extend(array.tobytes())
        self.views.append(view)
        acc = {"bufferView": len(self.views) - 1, "componentType": component,
               "count": int(array.shape[0]), "type": kind}
        if normalized:
            acc["normalized"] = True
        if minmax:
            acc["min"] = [float(x) for x in np.atleast_1d(array.min(axis=0))]
            acc["max"] = [float(x) for x in np.atleast_1d(array.max(axis=0))]
        self.accessors.append(acc)
        return len(self.accessors) - 1

    def write(self, doc, path):
        doc["buffers"] = [{"byteLength": len(self.bin)}]
        doc["bufferViews"] = self.views
        doc["accessors"] = self.accessors
        js = json.dumps(doc, separators=(",", ":")).encode()
        js += b" " * ((4 - len(js) % 4) % 4)
        bn = bytes(self.bin) + b"\0" * ((4 - len(self.bin) % 4) % 4)
        total = 12 + 8 + len(js) + 8 + len(bn)
        with open(path, "wb") as f:
            f.write(struct.pack("<III", 0x46546C67, 2, total))
            f.write(struct.pack("<II", len(js), 0x4E4F534A) + js)
            f.write(struct.pack("<II", len(bn), 0x004E4942) + bn)


F32, U8, U16, U32 = 5126, 5121, 5123, 5125


def rounded(v, digits=5):
    return [round(float(x), digits) for x in v]


def build(out_path, report_path=None):
    table = json.loads(TABLE.read_text())
    body = load_anny()
    names, parents, pos = canonical_joints(body, table)[:3]
    anny_to = canonical_joints(body, table)[3]
    pos = ground_and_centre(body, pos)
    v = body["vertices"]
    faces = body["faces"]
    stand_height = float(v[:, 1].max())
    joints4, weights4, full = fold_weights(body, anny_to, len(names))
    normals = vertex_normals(v, faces)
    region = face_regions(full, faces, table, v, pos, names)
    sock = sockets(body, names, pos)
    rig = Rig(names, parents, pos)

    eyes = pos[names.index("eyes")]
    head = pos[names.index("head")]
    head_centre = np.array([head[0], eyes[1], head[2]])
    head_radius = stand_height - eyes[1]
    clips = stance_clips(rig, stand_height, head_centre - head, head_radius)

    glb = Glb()
    nodes = []
    for i, name in enumerate(names):
        node = {"name": name}
        t = rig.offset[i]
        if np.any(np.abs(t) > 0):
            node["translation"] = rounded(t, 6)
        nodes.append(node)
    for i, p in enumerate(parents):
        if p >= 0:
            nodes[p].setdefault("children", []).append(i)
    for sname in SOCKETS:
        joint, at, rot = sock[sname]
        ji = names.index(joint)
        node = {"name": sname, "translation": rounded(at - pos[ji], 6)}
        if np.abs(rot - IDENTITY_Q).max() > 1e-9:
            node["rotation"] = rounded(rot, 7)
        nodes.append(node)
        nodes[ji].setdefault("children", []).append(len(nodes) - 1)

    inverse_bind = np.zeros((len(names), 16), np.float32)
    for i in range(len(names)):
        m = np.eye(4)
        m[:3, 3] = -pos[i]
        inverse_bind[i] = m.T.ravel()  # column-major
    ibm = glb.add(inverse_bind, "MAT4", F32)

    uv_all, uv_faces = body["uv"], body["uv_faces"]
    meshes = []
    region_counts = {}
    for r, rname in enumerate(REGIONS):
        fi = np.nonzero(region == r)[0]
        if len(fi) == 0:
            sys.exit(f"region {rname} has no triangles")
        corners = np.stack([faces[fi], uv_faces[fi]], axis=-1).reshape(-1, 2)
        unique, inverse = np.unique(corners, axis=0, return_inverse=True)
        vi, ti = unique[:, 0], unique[:, 1]
        idx = inverse.reshape(-1).astype(np.uint16 if len(unique) < 65535 else np.uint32)
        uv = uv_all[ti].copy()
        uv[:, 1] = 1.0 - uv[:, 1]  # glTF's V runs down
        attrs = {
            "POSITION": glb.add(v[vi].astype(np.float32), "VEC3", F32, 34962, minmax=True),
            "NORMAL": glb.add(normals[vi].astype(np.float32), "VEC3", F32, 34962),
            "TEXCOORD_0": glb.add(uv.astype(np.float32), "VEC2", F32, 34962),
            "JOINTS_0": glb.add(joints4[vi], "VEC4", U8, 34962),
            "WEIGHTS_0": glb.add(weights4[vi], "VEC4", F32, 34962),
        }
        indices = glb.add(idx, "SCALAR", U16 if idx.dtype == np.uint16 else U32, 34963)
        meshes.append({"name": rname, "primitives": [{"attributes": attrs, "indices": indices, "material": 0}]})
        nodes.append({"name": rname, "mesh": r, "skin": 0})
        region_counts[rname] = {"triangles": int(len(fi)), "vertices": int(len(unique))}
    region_nodes = list(range(len(nodes) - len(REGIONS), len(nodes)))

    animations = []
    for cname in ("pose_stand", "pose_crouch", "pose_prone", "pose_prone_flat"):
        q, t = clips[cname]
        time = glb.add(np.array([0.0], np.float32), "SCALAR", F32, minmax=True)
        samplers, channels = [], []
        for i in range(len(names)):
            rot = glb.add(np.array([q[i]], np.float32), "VEC4", F32)
            samplers.append({"input": time, "output": rot, "interpolation": "LINEAR"})
            channels.append({"sampler": len(samplers) - 1, "target": {"node": i, "path": "rotation"}})
        tr = glb.add(np.array([t], np.float32), "VEC3", F32)
        samplers.append({"input": time, "output": tr, "interpolation": "LINEAR"})
        channels.append({"sampler": len(samplers) - 1, "target": {"node": 1, "path": "translation"}})
        animations.append({"name": cname, "samplers": samplers, "channels": channels})

    doc = {
        "asset": {"version": "2.0", "generator": "GameCraft tools/characters/base_body.py",
                  "copyright": "CC0-1.0: generated from the MakeHuman assets (CC0-1.0) with Anny"},
        "scene": 0,
        "scenes": [{"name": "base-body", "nodes": [0] + region_nodes}],
        "nodes": nodes,
        "meshes": meshes,
        "materials": [{"name": "skin", "pbrMetallicRoughness": {
            "baseColorFactor": SKIN_RGBA, "metallicFactor": 0.0, "roughnessFactor": 0.65}}],
        "skins": [{"name": "canonical-humanoid", "joints": list(range(len(names))),
                   "skeleton": 0, "inverseBindMatrices": ibm}],
        "animations": animations,
    }
    out_path = pathlib.Path(out_path)
    glb.write(doc, out_path)

    report = {
        "file": out_path.name,
        "bytes": out_path.stat().st_size,
        "stand_height_m": round(stand_height, 4),
        "head_centre": rounded(head_centre, 4),
        "head_radius_m": round(float(head_radius), 4),
        "vertices": int(len(v)),
        "triangles": int(len(faces)),
        "joints": {n: rounded(pos[i], 4) for i, n in enumerate(names)},
        "sockets": {s: {"joint": sock[s][0], "model": rounded(sock[s][1], 4),
                        "local": rounded(sock[s][1] - pos[names.index(sock[s][0])], 4),
                        "rotation": rounded(sock[s][2], 4)} for s in SOCKETS},
        "regions": region_counts,
        "clips": {c: {"pelvis": rounded(clips[c][1], 4),
                      "head_top_m": round(head_top(rig, clips[c][0], clips[c][1], head_centre - head, head_radius), 4)}
                  for c in clips},
        "phenotype": PHENOTYPE,
    }
    if report_path:
        pathlib.Path(report_path).write_text(json.dumps(report, indent=1) + "\n")
    return report


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--out", required=True, help="the .glb to write")
    ap.add_argument("--report", help="a JSON file with the joints, sockets and regions measured")
    args = ap.parse_args()
    r = build(args.out, args.report)
    print(f"{r['file']}: {r['bytes']} bytes, {len(r['joints'])} joints, {r['triangles']} triangles, "
          f"stands {r['stand_height_m']} m")
    for c, x in r["clips"].items():
        print(f"  {c}: head top {x['head_top_m']} m")


if __name__ == "__main__":
    main()
