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
- the one-key stance clips `pose_stand`, `pose_crouch`, `pose_prone`, `pose_prone_flat`;
- the locomotion clips of the locomotion graph, a plain procedural gait in place: `idle`,
  `walk`, `run`, `crouch_idle`, `crouch_walk`, `prone_idle` and `crawl`, each with the speed it was made for in
  `extras.gamecraft` (the walk and the run at the simulation's own speeds for the default
  character). Every clip is measured as the engine skins it, at each key and between the
  keys, and the generator exits non-zero, writing no file, when one fails a gate: a vertex
  under the ground, a leg asked past its length, a moving clip without a stride, a hand over
  its shoulder or a wrist over its elbow.

No Blender, no network: Anny runs on the CPU from the files of its wheel. Only the free
install is used (`pip install anny[examples]`), never `anny[smpl]` and never the `smplx`
topology. See `README.md` for the exact install lines.

    python base_body.py --out ../../examples/characters/base-body.glb [--report report.json]
"""

from __future__ import annotations

import argparse
import itertools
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

# How a crouched body holds its arms (`hang_arms`): the torso bent over the knees and the
# shoulders low, so the elbows are down and the forearms forward, the hands ahead by the
# knees and never near the ground (the arm is longer than a crouched shoulder is high).
CROUCH_ARMS = (0.14, 0.03, 0.07, 0.08, 0.14)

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
        # The body's scale against the 1.8 m model the stance maths was written for (set by
        # `stance_clips`, 1 until then): what the prone clips place their hands and knees by.
        self.stand_scale = 1.0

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


def solve_leg(rig, q, root_t, s, ankle, foot_global, pole_dir=None):
    """Two bones: thigh and calf reach from the hip to `ankle`, the knee to the front (the
    pelvis's front, or towards `pole_dir` in the model's axes: a crawling body's knees go up
    and out, as its front is the ground)."""
    hip, knee, foot = rig.idx(f"thigh_{s}"), rig.idx(f"calf_{s}"), rig.idx(f"foot_{s}")
    l1 = np.linalg.norm(rig.offset[knee])
    l2 = np.linalg.norm(rig.offset[foot])
    gq, gp = rig.fk(q, root_t)
    h = gp[hip]
    d = ankle - h
    REACH.append(max(np.linalg.norm(d) - (l1 + l2) * 0.9999, 0.0))
    dist = min(np.linalg.norm(d), (l1 + l2) * 0.9999)
    dirn = d / np.linalg.norm(d)
    # The knee goes towards the body's front, square to the hip-ankle line.
    front = q_rot(gq[rig.idx("pelvis")], [0.0, 0.0, -1.0]) if pole_dir is None else np.asarray(pole_dir, float)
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


def prone_arms(rig, q, t, scale, reach=(0.0, 0.0)):
    """The arms of a prone pose from where its shoulders are: the elbows below and a little
    out from the shoulders, the forearms ahead on the ground, the wrists 6 cm up (the hand's
    thickness); `reach` moves a wrist ahead (left, then right), or back under the shoulder."""
    gq, gp = rig.fk(q, t)
    for s, r in zip(("l", "r"), reach):
        sh = gp[rig.idx(f"upperarm_{s}")]
        ua = np.linalg.norm(rig.offset[rig.idx(f"lowerarm_{s}")])
        la = np.linalg.norm(rig.offset[rig.idx(f"hand_{s}")])
        drop = max(sh[1] - 0.05 * scale, 0.05)
        ahead = math.sqrt(max(ua * ua - drop * drop, 0.0))
        elbow = np.array([sh[0] * 1.15, sh[1] - drop, sh[2] - ahead])
        wrist = np.array([sh[0] * 0.35, 0.06 * scale, elbow[2] - la + r])
        point_arm(rig, q, t, s, elbow, wrist)
        gq, gp = rig.fk(q, t)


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


def stance_clips(rig, stand_height, head_offset, radius, lowest=None):
    """Local rotations and the pelvis translation of each stance clip. `lowest(q, t)`, when
    given, is the lowest vertex of the body's mesh under a pose, as the engine skins it: the
    prone pose then lies as high as its chest is thick, on the ground instead of in it."""
    n = len(rig.names)
    clips = {}
    rest_q = [IDENTITY_Q.copy() for _ in range(n)]
    pelvis_rest = rig.offset[1].copy()
    clips["pose_stand"] = (rest_q, pelvis_rest)
    scale = stand_height / 1.8
    rig.stand_scale = scale
    X = [1.0, 0.0, 0.0]

    # Crouch (0.55): the pelvis low and back, the feet ahead, the torso bent forward over
    # the knees, the head level, the arms as `CROUCH_ARMS` hangs them; the pelvis height
    # found for the head's top.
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
        hang_arms(rig, q, t, 0.0, CROUCH_ARMS)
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

    def prone(arch_deg, flat, height=None):
        q = [IDENTITY_Q.copy() for _ in range(n)]
        q[1] = body.copy()
        t = np.array([0.0, lying if height is None else height, 0.0])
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
        prone_arms(rig, q, t, scale)
        return q, t

    # The body lies on its chest: with a back as straight as it is with no arch, the lowest
    # vertex is on the ground (2 mm over it, for rounding between the keys).
    height = None
    if lowest is not None:
        height = bisect(lambda h: lowest(*prone(0.0, False, h)), 0.05 * scale, 0.4 * scale, 0.002)
    arch = bisect(lambda deg: head_top(rig, *prone(deg, False, height), head_offset, radius),
                  0.0, 80.0, PRONE_UPRIGHT * stand_height)
    clips["pose_prone"] = shift_feet_to_origin(rig, *prone(arch, False, height))
    clips["pose_prone_flat"] = shift_feet_to_origin(rig, *prone(0.0, True))
    return clips


def shift_feet_to_origin(rig, q, t):
    """A lying body puts its feet at the origin and its head end ahead."""
    _, gp = rig.fk(q, t)
    ankles = (gp[rig.idx("foot_l")] + gp[rig.idx("foot_r")]) / 2
    return q, t - np.array([0.0, 0.0, ankles[2]])


# ---------------------------------------------------------------------------------------
# The locomotion clips (docs/design/animation.md, *Clips by name and the locomotion graph*):
# a plain procedural gait on the canonical joints, in place, so that a character in the base
# body stands at ease, walks, runs and crouch-walks from the first cut that draws locomotion.
# Retargeted mocap (CMU, 100STYLE) replaces them later; `README.md` says what this lacks.

WALK_SPEED = 1.6          # the simulation's walking speed for the default character, m/s
RUN_SPEED = 5.0           # its running speed
CROUCH_WALK_SPEED = 0.96  # a crouched body walks at 0.60 of the walking speed
GAIT_KEYS = 32            # keys a gait cycle is sampled at (every 29 ms of a walk cycle)
IDLE_PERIOD = 4.0         # seconds of a breath
IDLE_KEYS = 8
SAMPLES_BETWEEN_KEYS = 4  # poses between two keys that the checks measure, as the engine plays them
# How far apart the heels are along the facing at a moving clip's widest stance: what makes
# a stride visible. A walk's heels are one step apart when one strikes and the other toes
# off (0.75 m at 1.6 m/s), a run's legs scissor wider, a crouch walk's narrow.
STRIDE_M = {"walk": (0.55, 0.85), "run": (0.9, 1.4), "crouch_walk": (0.35, 0.65)}
# How far a hand's lowest vertex may be over its own shoulder's height (rounding, no more),
# and how far a wrist may be over its own elbow: an arm hangs or rests forward, its forearm
# never folds up towards the head (a running arm's forearm is level, within this).
HAND_OVER_SHOULDER_M = 0.005
WRIST_OVER_ELBOW_M = 0.03
# How far a leg may be asked past its length before the clip is refused: the two-bone solver
# straightens such a leg and the foot ends short of where it was asked.
REACH_TOLERANCE_M = 0.001
# How far a leg was asked to reach past its length in the last pose solved (the two-bone
# solver then straightens the leg towards the target and the foot ends short of it).
REACH = []
# The most any leg of a locomotion clip was asked past its length, by clip, and at which key.
OVERSHOOT = {}
OVERSHOOT_AT = {}

X, Y, Z = [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]


def ease(u):
    return 0.5 - 0.5 * math.cos(math.pi * u)


# The sole of a foot as points (y, z) from the ankle joint, the band near the ground: what
# `ankle_height` keeps on the ground under a pitch. `build` sets it from the mesh; a few
# points of a flat sole stand in before (for the tests of the maths without Anny).
SOLE = np.array([[-0.079, 0.09], [-0.079, 0.0], [-0.079, -0.1], [-0.079, -0.2], [-0.075, -0.25]])


def ankle_height(pitch, ankle_y):
    """How high the ankle is when the foot is pitched `pitch` degrees about it (positive: toes
    up) and the lowest point of its sole is on the ground."""
    p = math.radians(pitch)
    low = float((SOLE[:, 0] * math.cos(p) - SOLE[:, 1] * math.sin(p)).min())
    return max(ankle_y, -low)


def foot_path(phase, behind, ahead, stance, lift, ankle_y, toe_off=22.0):
    """Where the ankle of a leg at `phase` of the gait cycle is (0: the heel strikes), and
    the foot's pitch in degrees about the ankle (positive: toes up). Stance (0 to `stance`):
    the ankle travels from `ahead` in front of the hip to `behind` behind it, the foot flat,
    its toes up at the strike, its heel rising to `toe_off` degrees at the toe-off with the
    ball of the foot on the ground. Swing: the ankle comes forward through the air, `lift` at
    most, its sole never under the ground whatever its pitch."""
    phase %= 1.0
    if phase < stance:
        u = phase / stance
        z = -ahead + (ahead + behind) * u
        if u < 0.15:
            pitch = 12.0 * (1.0 - u / 0.15)
        elif u > 0.8:
            pitch = -toe_off * (u - 0.8) / 0.2
        else:
            pitch = 0.0
        return np.array([0.0, ankle_height(pitch, ankle_y), z]), pitch
    u = (phase - stance) / (1.0 - stance)
    z = behind - (ahead + behind) * ease(u)
    pitch = -toe_off * (1.0 - u) ** 2 + 12.0 * u
    y = max(ankle_height(pitch, ankle_y), ankle_y + lift * math.sin(math.pi * u))
    return np.array([0.0, y, z]), pitch


def unit(v):
    n = np.linalg.norm(v)
    return v / n if n > 1e-9 else np.array([0.0, -1.0, 0.0])


def hang_arms(rig, q, t, swing, arm):
    """The arms hang by the sides (not in the rest pose's A), each swung `swing` fore or aft
    (1 back, -1 forward), whatever way the torso bends. `arm` is (elbow drop, elbow swing,
    forearm drop, forearm swing[, forearm ahead]): the elbow is one upper arm from the
    shoulder, towards (down the first, fore or aft the second as `swing`); the wrist one
    forearm from that elbow, towards (down the third, fore or aft the fourth as `swing`, and
    the fifth ahead, 0.04 unless said). Each target is asked where its bone ends, so the bone
    points as asked. A target asked nearer than its bone is only a direction to `point_arm`,
    whose elbow then lands a whole upper arm below the shoulder, under the wrist asked of it:
    so the forearm turned up and the crouch held its hands beside its head (fixed
    2026-12-01)."""
    elbow_drop, elbow_swing, forearm_drop, forearm_swing = arm[:4]
    forearm_ahead = arm[4] if len(arm) > 4 else 0.04
    for s, sign in (("l", 1.0), ("r", -1.0)):
        sw = swing * sign
        gq, gp = rig.fk(q, t)
        sh = gp[rig.idx(f"upperarm_{s}")]
        elbow = sh + np.linalg.norm(rig.offset[rig.idx(f"lowerarm_{s}")]) * unit(
            [0.0, -elbow_drop, elbow_swing * sw])
        # The model faces -Z: ahead is -z.
        wrist = elbow + np.linalg.norm(rig.offset[rig.idx(f"hand_{s}")]) * unit(
            [0.0, -forearm_drop, forearm_swing * sw - forearm_ahead])
        point_arm(rig, q, t, s, elbow, wrist)


def gait_pose(rig, phase, base, pelvis_low, bob, bob_at, yaw_deg, roll_deg, lean_deg,
              steps, arm, sway=0.0, toe_off_deg=22.0):
    """The pose of a gait at `phase` of its cycle (0: the left heel strikes, the right foot
    toes off). `base` is the stance pose the gait starts from (its spine and pelvis
    translation), `pelvis_low` the pelvis' height at the lowest point of the cycle and `bob`
    how far it rises above it, twice a cycle, most at `bob_at` (a phase); the pelvis yaws
    `yaw_deg` and rolls `roll_deg` with the stride and sways `sway` sideways; the spine takes
    `lean_deg` forward in all (the base's bend on top); `steps` is (behind, ahead, stance
    share, lift) for `foot_path`, whose heel rises to `toe_off_deg` at the toe-off; `arm` the
    swing of the arms (elbow and forearm drops and swings). The head keeps looking forward."""
    q0, t0 = base
    n = len(rig.names)
    q = [x.copy() for x in q0]
    for name in ("spine_01", "spine_02", "spine_03", "spine_04", "spine_05"):
        i = rig.idx(name)
        q[i] = q_mul(q[i], q_axis(X, math.radians(-lean_deg / 5.0)))
    stride = math.cos(2.0 * math.pi * (phase - 0.8))
    q[1] = q_mul(q_mul(q_axis(Y, math.radians(-yaw_deg * stride)),
                       q_axis(Z, math.radians(-roll_deg * stride))), q[1])
    rise = bob * (1.0 + math.cos(4.0 * math.pi * (phase - bob_at))) / 2.0
    ankle_y = float(rig.rest[rig.idx("foot_l")][1])
    t = np.array([t0[0] - sway * stride, pelvis_low + rise, t0[2]])
    gq, _ = rig.fk(q, t)
    set_global(rig, q, gq, "head", IDENTITY_Q)
    behind, ahead, stance, lift = steps
    for s, offset in (("l", 0.0), ("r", 0.5)):
        ankle, pitch = foot_path(phase + offset, behind, ahead, stance, lift, ankle_y, toe_off_deg)
        gq, gp = rig.fk(q, t)
        ankle = ankle + np.array([float(rig.rest[rig.idx(f"foot_{s}")][0]), 0.0, 0.0]) + np.array([0.0, 0.0, t0[2]])
        solve_leg(rig, q, t, s, ankle, q_axis(X, math.radians(pitch)))
    # The arms swing against the legs: the left arm is back when the left heel strikes
    # (phase 0) and forward when the left foot toes off (phase 0.55). Until 2026-12-01 it
    # swung with them.
    swing = -math.cos(2.0 * math.pi * (phase - 0.5))
    hang_arms(rig, q, t, swing, arm)
    return q, t


def idle_pose(rig, phase, base, arm, sway=0.0):
    """At ease: a breath (the chest and the head rise a little), the arms as `arm` hangs
    them, the weight swaying `sway` sideways once a cycle."""
    q0, t0 = base
    q = [x.copy() for x in q0]
    breath = (1.0 - math.cos(2.0 * math.pi * phase)) / 2.0
    for name, deg in (("spine_03", -0.6), ("spine_04", -0.6), ("spine_05", -0.6)):
        i = rig.idx(name)
        q[i] = q_mul(q[i], q_axis(X, math.radians(deg * breath)))
    t = np.array([t0[0] + sway * math.sin(2.0 * math.pi * phase), t0[1], t0[2]])
    gq, _ = rig.fk(q, t)
    set_global(rig, q, gq, "head", q_axis(X, math.radians(0.5 * breath)))
    hang_arms(rig, q, t, 0.0, arm)
    return q, t


def q_matrix(q):
    """A quaternion [x, y, z, w] as a 3x3 rotation matrix."""
    x, y, z, w = q
    return np.array([
        [1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w)],
        [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w)],
        [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y)]])


def palette_of(rig, q, t, rest):
    """The joint palette of a pose, as the engine draws with it: `G · IBM` per joint, with
    `IBM` the inverse of the rest transform (a translation, as every rest rotation is the
    identity) and `G` the joint's model-space transform under the pose."""
    gq, gp = rig.fk(q, t)
    out = np.zeros((len(rig.names), 4, 4))
    for i in range(len(rig.names)):
        out[i, :3, :3] = q_matrix(gq[i])
        out[i, :3, 3] = gp[i] - q_rot(gq[i], rest[i])
        out[i, 3, 3] = 1.0
    return out


def skin_under(palette, joints4, weights4, v, vi):
    """The posed positions of the vertices `vi` under a palette, as the engine skins them:
    sum_k w_k * P[j_k] * v."""
    vh = np.concatenate([np.asarray(v[vi], float), np.ones((len(vi), 1))], axis=1)
    posed = np.zeros((len(vi), 3))
    for k in range(4):
        m = palette[joints4[vi, k]]
        posed += np.asarray(weights4[vi, k], float)[:, None] * np.einsum("nij,nj->ni", m, vh)[:, :3]
    return posed


def slerp(a, b, u):
    """glTF's interpolation of unit quaternions between two keys (its appendix C): the
    short arc, as the engine samples a clip (`keyframes.rs`)."""
    d = float(np.dot(a, b))
    if d < 0.0:
        b, d = -b, -d
    if d > 0.9995:
        q = a + u * (b - a)
        return q / np.linalg.norm(q)
    th = math.acos(min(1.0, d))
    return (math.sin((1.0 - u) * th) * a + math.sin(u * th) * b) / math.sin(th)


def sampled(keys, between=SAMPLES_BETWEEN_KEYS):
    """The poses a looping clip shows: each of its keys and `between` poses between two
    neighbouring keys, as the engine interpolates them: (key, q, t), the key a fraction of
    the way to the next one."""
    out = []
    n = len(keys) - 1
    for k in range(n):
        _, qa, ta = keys[k]
        _, qb, tb = keys[k + 1]
        for s in range(between):
            u = s / between
            out.append((k + u, [slerp(x, y, u) for x, y in zip(qa, qb)], ta + u * (tb - ta)))
    out.append((float(n), keys[-1][1], keys[-1][2]))
    return out


def heel_and_hand_vertices(v, faces, region):
    """The vertices that stand for each heel (the back 2 cm of a foot: the model faces -Z)
    and for each hand (its region), to measure a clip on the mesh as the engine skins it."""
    heels, hands = {}, {}
    for s in ("l", "r"):
        foot = np.unique(faces[region == REGIONS.index(f"body_foot_{s}")].ravel())
        back = float(v[foot][:, 2].max())
        heels[s] = foot[v[foot][:, 2] >= back - 0.02]
        hands[s] = np.unique(faces[region == REGIONS.index(f"body_hand_{s}")].ravel())
    return heels, hands


def pose_measures(rig, q, t, rest, joints4, weights4, v, heels, hands, head_offset, radius):
    """What one pose shows on the mesh, as the engine skins it: how far apart the two heels
    are along the facing, each hand's lowest vertex over its own shoulder's height and over
    the top of the head (negative: below), and each wrist over its own elbow."""
    pal = palette_of(rig, q, t, rest)
    _, gp = rig.fk(q, t)
    heel_z = {s: float(skin_under(pal, joints4, weights4, v, heels[s])[:, 2].mean()) for s in ("l", "r")}
    low = {s: float(skin_under(pal, joints4, weights4, v, hands[s])[:, 1].min()) for s in ("l", "r")}
    top = head_top(rig, q, t, head_offset, radius)
    over_shoulder = {s: low[s] - float(gp[rig.idx(f"upperarm_{s}")][1]) for s in ("l", "r")}
    wrist_over_elbow = {s: float(gp[rig.idx(f"hand_{s}")][1] - gp[rig.idx(f"lowerarm_{s}")][1])
                        for s in ("l", "r")}
    return {"heel_separation_m": abs(heel_z["l"] - heel_z["r"]),
            "hand_over_shoulder_m": over_shoulder,
            "hand_over_head_top_m": {s: low[s] - top for s in ("l", "r")},
            "wrist_over_elbow_m": wrist_over_elbow,
            "head_top_m": top}


HAND_RULES = (("hand_over_shoulder_m", HAND_OVER_SHOULDER_M, "hand's lowest vertex is", "over its shoulder"),
              ("wrist_over_elbow_m", WRIST_OVER_ELBOW_M, "wrist is", "over its elbow, the forearm folded up"))


def worst_hands(worst, where, m):
    """Keeps, per hand and rule of `HAND_RULES`, the most a pose shows and where."""
    for (rule, _, _, _), s in itertools.product(HAND_RULES, ("l", "r")):
        if m[rule][s] > worst[(rule, s)][0]:
            worst[(rule, s)] = (m[rule][s], where)


def say_hands(cname, worst, refused):
    """A sentence in `refused` for each hand and rule of `HAND_RULES` a clip goes over, at
    its worst."""
    for (rule, limit, what, how), s in itertools.product(HAND_RULES, ("l", "r")):
        value, where = worst[(rule, s)]
        if value > limit:
            refused.append(f"clip {cname} ({where}): the {s} {what} {value:+.3f} m {how}: fix the arms")


def check_clips(rig, clips, gait, rest, joints4, weights4, v, faces, region, head_offset, radius):
    """Measures every clip as the engine draws it (the palette `G · IBM` over the mesh, at
    each key and between the keys): a locomotion clip keeps its lowest vertex on or above
    the ground and asks no leg past its length; a moving one takes a stride whose heels are
    `STRIDE_M` apart at the widest; and in every clip and stance pose no hand is over its own
    shoulder (`HAND_OVER_SHOULDER_M` at most) and no wrist over its elbow (`WRIST_OVER_ELBOW_M`
    at most). The rules are one for all: the prone clips' forward reach keeps to them, their
    hands rest on the ground ahead of elbows below the shoulders. The top of the head is
    reported against where the simulation has it (the engine says a clip more than 0.2 m
    off). Returns the report and a sentence per failed gate: the caller writes the report
    and exits non-zero."""
    heels, hands = heel_and_hand_vertices(v, faces, region)
    def measure(q, t):
        return pose_measures(rig, q, t, rest, joints4, weights4, v, heels, hands, head_offset, radius)

    report, refused = {}, []
    all_vertices = np.arange(len(v))

    def no_worst():
        return {(rule, s): (-math.inf, "") for (rule, _, _, _), s in itertools.product(HAND_RULES, ("l", "r"))}

    for cname, (q, t) in clips.items():
        m = measure(q, t)
        worst = no_worst()
        worst_hands(worst, "its one key", m)
        say_hands(cname, worst, refused)
        report[cname] = {"head_top_m": round(m["head_top_m"], 4),
                         "hand_over_shoulder_m": {s: round(m["hand_over_shoulder_m"][s], 4) for s in ("l", "r")},
                         "hand_over_head_top_m": {s: round(m["hand_over_head_top_m"][s], 4) for s in ("l", "r")},
                         "wrist_over_elbow_m": {s: round(m["wrist_over_elbow_m"][s], 4) for s in ("l", "r")}}
        print(f"  {cname}: head top {m['head_top_m']:.3f} m, hands over the shoulder "
              + ", ".join(f"{s} {m['hand_over_shoulder_m'][s]:+.3f}" for s in ("l", "r"))
              + ", wrists over the elbow "
              + ", ".join(f"{s} {m['wrist_over_elbow_m'][s]:+.3f}" for s in ("l", "r")))

    for cname, (keys, period, speed) in gait.items():
        at_keys, lowest, where_lowest = [], math.inf, ""
        for k, (_, q, t) in enumerate(keys):
            REACH.clear()
            at_keys.append(measure(q, t))
            posed = skin_under(palette_of(rig, q, t, rest), joints4, weights4, v, all_vertices)
            low = float(posed[:, 1].min())
            if low < lowest:
                lowest, where_lowest, low_vertex = low, f"key {k}", int(posed[:, 1].argmin())
        # Between the keys too, as the engine interpolates the clip.
        sep_max, at_sep, hand_max, below_top_min, wrist_max = -math.inf, 0.0, -math.inf, math.inf, -math.inf
        worst = no_worst()
        for k, q, t in sampled(keys):
            m = measure(q, t)
            if m["heel_separation_m"] > sep_max:
                sep_max, at_sep = m["heel_separation_m"], (k % (len(keys) - 1)) / (len(keys) - 1)
            hand_max = max(hand_max, max(m["hand_over_shoulder_m"].values()))
            wrist_max = max(wrist_max, max(m["wrist_over_elbow_m"].values()))
            below_top_min = min(below_top_min, min(m["hand_over_head_top_m"].values()))
            where = f"key {int(k)}" if k == int(k) else f"between keys {int(k)} and {int(k) + 1}"
            if k != int(k):
                posed = skin_under(palette_of(rig, q, t, rest), joints4, weights4, v, all_vertices)
                low = float(posed[:, 1].min())
                if low < lowest:
                    lowest, where_lowest, low_vertex = low, where, int(posed[:, 1].argmin())
            worst_hands(worst, where, m)
        say_hands(cname, worst, refused)
        if lowest < -0.01:
            refused.append(
                f"clip {cname} {where_lowest} puts vertex {low_vertex} (joints {joints4[low_vertex].tolist()}, "
                f"weights {weights4[low_vertex].round(2).tolist()}, rest {v[low_vertex].round(3).tolist()}) "
                f"{lowest:+.3f} m under the ground: fix the gait")
        band = STRIDE_M.get(cname)
        if band and not band[0] <= sep_max <= band[1]:
            refused.append(f"clip {cname}: the heels are {sep_max:.3f} m apart at the widest stance, outside "
                           f"the {band[0]} to {band[1]} m a stride shows: fix the steps")
        over = OVERSHOOT.get(cname, 0.0)
        if over > REACH_TOLERANCE_M:
            refused.append(f"clip {cname}: a leg is asked {over * 100.0:.1f} cm past its reach: fix the steps")
        tops = [m["head_top_m"] for m in at_keys]
        report[cname] = {
            "period_s": round(period, 4), "speed_mps": speed, "keys": len(keys),
            "head_top_min_m": round(float(min(tops)), 4), "head_top_max_m": round(float(max(tops)), 4),
            "lowest_vertex_m": round(float(lowest), 4), "lowest_vertex_at": where_lowest,
            "leg_past_reach_max_m": round(float(over), 4), "leg_past_reach_key": OVERSHOOT_AT.get(cname),
            "heel_separation_keys_m": [round(float(m["heel_separation_m"]), 4) for m in at_keys],
            "heel_separation_max_m": round(float(sep_max), 4),
            "heel_separation_widest_phase": round(float(at_sep), 4),
            "hand_over_shoulder_keys_m": [[round(float(m["hand_over_shoulder_m"][s]), 4) for s in ("l", "r")]
                                          for m in at_keys],
            "hand_over_head_top_keys_m": [[round(float(m["hand_over_head_top_m"][s]), 4) for s in ("l", "r")]
                                          for m in at_keys],
            "hand_over_shoulder_max_m": round(float(hand_max), 4),
            "hand_over_head_top_min_m": round(float(below_top_min), 4),
            "wrist_over_elbow_keys_m": [[round(float(m["wrist_over_elbow_m"][s]), 4) for s in ("l", "r")]
                                        for m in at_keys],
            "wrist_over_elbow_max_m": round(float(wrist_max), 4),
        }
        print(f"  {cname}: {len(keys)} keys over {period:.3f} s"
              + (f" at {speed} m/s" if speed is not None else "")
              + f": head top {min(tops):.3f} to {max(tops):.3f} m, lowest vertex {lowest:+.3f} m,"
              + f" a leg asked {over * 100.0:.1f} cm past its reach, heels {sep_max:.3f} m apart at the widest"
              + (f" (stride {band[0]} to {band[1]} m)" if band else "")
              + f", a hand at most {hand_max:+.3f} m over its shoulder and {below_top_min:+.3f} m over the head top,"
              + f" a wrist at most {wrist_max:+.3f} m over its elbow")
    return {"stance": {c: report[c] for c in clips},
            "locomotion": {c: report[c] for c in gait}}, refused


# The gaits (`gait_pose`), made in place for the simulation's speeds with the stance foot on
# the ground for what the body travels (the sweep is the speed times the stance's duration),
# so that at the widest stance the heels are one step apart and no foot slides.
# The walk: 0.36 m ahead at the heel strike and 0.465 m behind at the toe-off is what the
# body travels in a stance of 0.55 of the cycle (0.825 m at 1.6 m/s in a 0.9375 s cycle), the
# heel rising to 45 degrees at the toe-off; the pelvis is lowest (0.885 m) when both feet are
# down and rises 5 cm as the stance leg straightens under it.
WALK_GAIT = dict(pelvis_low=0.885, bob=0.05, bob_at=0.25, yaw_deg=4.0, roll_deg=2.0, lean_deg=5.0,
                 steps=(0.465, 0.36, 0.55, 0.09), toe_off_deg=45.0, arm=(0.20, 0.07, 0.225, 0.12),
                 sway=0.015)
# The run: the heels about 1 m apart as one foot lands and the other leaves the ground, the
# heel high (65 degrees) at the toe-off; the pelvis lowest at mid-stance and highest in the
# flight.
RUN_GAIT = dict(pelvis_low=0.825, bob=0.045, bob_at=0.44, yaw_deg=6.0, roll_deg=2.0, lean_deg=12.0,
                steps=(0.62, 0.40, 0.38, 0.25), toe_off_deg=65.0, arm=(0.16, 0.10, 0.10, 0.20),
                sway=0.0)
# The crouch walk: short steps from the crouch pose, the feet flat, its pelvis 1 cm lower
# than the pose's; 0.30 m ahead and 0.20 m behind is what the body travels in a stance of
# 0.62 of the cycle (0.5 m at 0.96 m/s), and a foot further back would sink the knee, folded
# as deep as a crouch folds it, under the ground.
CROUCH_WALK_GAIT = dict(bob=0.012, bob_at=0.25, yaw_deg=4.0, roll_deg=1.0, lean_deg=0.0,
                        steps=(0.20, 0.30, 0.62, 0.06), toe_off_deg=25.0, arm=CROUCH_ARMS, sway=0.0)
CROUCH_WALK_PELVIS_DROP = 0.01
# The crawl (a prone body moving): at 0.20 of the walking speed (the simulation's prone band,
# `design/stance.md`), one pull of each forearm and push of each knee a second, the two
# seconds a cycle; a forearm reaches 16 cm ahead of the prone pose and comes back as far
# under the shoulder, a knee is pulled 10 cm up and 5 cm ahead as its leg is freed, and the
# body rolls two degrees and rises a centimetre with each pull. The diagonal pairs move
# together, as a crawl goes.
CRAWL_SPEED = 0.32
CRAWL_PERIOD = 2.0
CRAWL_KEYS = 32
CRAWL_PULL_M = 0.16
CRAWL_KNEE_M = 0.10
# The cycles: the walk's step is the engine's own stride (0.75 m: the footstep and the held
# weapon's bob count by it; `design/sound.md`, `design/held-weapon.md`), 2.13 steps a second
# at 1.6 m/s; the run 170 steps a minute; the crouch walk two steps a second at its speed.
WALK_STEP_M = 0.75
RUN_STEPS_PER_MIN = 170.0
CROUCH_STEP_M = 0.4


def prone_idle_pose(rig, phase, base):
    """Prone at ease: a breath (the chest and the head rise a little, as the standing idle's),
    the forearms staying where the pose has them on the ground."""
    q0, t0 = base
    q = [x.copy() for x in q0]
    _, gp0 = rig.fk(q0, t0)
    breath = (1.0 - math.cos(2.0 * math.pi * phase)) / 2.0
    # As the prone pose arches its back: positive, the chest rises off the ground.
    for name, deg in (("spine_03", 0.6), ("spine_04", 0.6), ("spine_05", 0.6)):
        i = rig.idx(name)
        q[i] = q_mul(q[i], q_axis(X, math.radians(deg * breath)))
    gq, _ = rig.fk(q, t0)
    set_global(rig, q, gq, "head", IDENTITY_Q)
    # The elbows go where the chest takes them; the wrists stay on the ground.
    gq, gp = rig.fk(q, t0)
    for s in ("l", "r"):
        point_arm(rig, q, t0, s, gp[rig.idx(f"lowerarm_{s}")], gp0[rig.idx(f"hand_{s}")])
        gq, gp = rig.fk(q, t0)
    return q, t0


def crawl_pose(rig, phase, base, pull, knee):
    """One cycle of a crawl at `phase` (0 to 1), in place: from the prone pose, the left
    forearm reaches ahead as the right one is pulled back under the shoulder, and the right
    knee is pulled up and ahead as the left leg stays stretched (the diagonal pairs, as a
    crawl goes); then the other way. The body
    rolls a little with each pull and rises a centimetre, the head stays level, the ankles
    keep the soles up. The knees go up and out: a crawling body's front is the ground."""
    q0, t0 = base
    q = [x.copy() for x in q0]
    s = math.sin(2.0 * math.pi * phase)
    scale = rig.stand_scale
    # The roll about the lying body's long axis (the pelvis's local Y under the body's turn).
    q[1] = q_mul(q0[1], q_axis(Y, math.radians(2.0 * s)))
    t = t0 + np.array([0.0, 0.01 * scale * (1.0 - math.cos(4.0 * math.pi * phase)) / 2.0, 0.0])
    _, gp0 = rig.fk(q0, t0)
    _, gp = rig.fk(q, t)
    for side, sign in (("l", -1.0), ("r", 1.0)):
        # The knee pulled up is the one across from the forearm that reaches. The leg keeps
        # 96 % of the prone pose's hip-ankle reach (the body rolls and rises over the cycle,
        # and a leg asked past its reach is refused): bent, its knee up and out.
        up = knee * scale * max(sign * s, 0.0)
        hip = gp[rig.idx(f"thigh_{side}")]
        ankle = hip + 0.96 * (gp0[rig.idx(f"foot_{side}")] - gp0[rig.idx(f"thigh_{side}")])
        ankle += np.array([0.0, up, -0.5 * up])
        solve_leg(rig, q, t, side, ankle, q_axis(X, math.pi),
                  pole_dir=np.array([0.6 * (1.0 if side == "r" else -1.0), 1.0, 0.0]))
        _, gp = rig.fk(q, t)
    gq, _ = rig.fk(q, t)
    set_global(rig, q, gq, "head", IDENTITY_Q)
    prone_arms(rig, q, t, scale, reach=(pull * s, -pull * s))
    return q, t


def locomotion_clips(rig, clips):
    """The locomotion clips: name -> (keys, period, speed or None), each key (t, q, t): the
    walk, the run, the crouch walk and the crawl of the gaits above, in place; the idles stand,
    crouch or lie still."""
    out = {}
    crouch = clips["pose_crouch"]
    periods = {"walk": 2 * WALK_STEP_M / WALK_SPEED, "run": 2 * 60.0 / RUN_STEPS_PER_MIN,
               "crouch_walk": 2 * CROUCH_STEP_M / CROUCH_WALK_SPEED}
    speeds = {"walk": WALK_SPEED, "run": RUN_SPEED, "crouch_walk": CROUCH_WALK_SPEED}
    crouch_walk = dict(CROUCH_WALK_GAIT, pelvis_low=float(crouch[1][1]) - CROUCH_WALK_PELVIS_DROP)
    for name, gait, base in (("walk", WALK_GAIT, clips["pose_stand"]),
                             ("run", RUN_GAIT, clips["pose_stand"]),
                             ("crouch_walk", crouch_walk, crouch)):
        period = periods[name]
        keys = []
        over = 0.0
        for k in range(GAIT_KEYS + 1):
            phase = k / GAIT_KEYS
            REACH.clear()
            q, t = gait_pose(rig, phase, base, **gait)
            if max(REACH, default=0.0) > over:
                over, OVERSHOOT_AT[name] = max(REACH), k
            keys.append((period * phase, q, t))
        OVERSHOOT[name] = over
        out[name] = (keys, period, speeds[name])
    for name, base, arm, sway in (("idle", clips["pose_stand"], (0.21, 0.0, 0.235, 0.0), 0.01),
                                  ("crouch_idle", crouch, CROUCH_ARMS, 0.0)):
        keys = []
        for k in range(IDLE_KEYS + 1):
            phase = k / IDLE_KEYS
            q, t = idle_pose(rig, phase, base, arm, sway=sway)
            keys.append((IDLE_PERIOD * phase, q, t))
        out[name] = (keys, IDLE_PERIOD, None)
    prone = clips["pose_prone"]
    keys = []
    for k in range(IDLE_KEYS + 1):
        phase = k / IDLE_KEYS
        keys.append((IDLE_PERIOD * phase, *prone_idle_pose(rig, phase, prone)))
    out["prone_idle"] = (keys, IDLE_PERIOD, None)
    keys, over = [], 0.0
    for k in range(CRAWL_KEYS + 1):
        phase = k / CRAWL_KEYS
        REACH.clear()
        q, t = crawl_pose(rig, phase, prone, CRAWL_PULL_M, CRAWL_KNEE_M)
        if max(REACH, default=0.0) > over:
            over, OVERSHOOT_AT["crawl"] = max(REACH), k
        keys.append((CRAWL_PERIOD * phase, q, t))
    OVERSHOOT["crawl"] = over
    out["crawl"] = (keys, CRAWL_PERIOD, CRAWL_SPEED)
    return out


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
    global SOLE
    soles = []
    for side in ("l", "r"):
        ankle = pos[names.index(f"foot_{side}")]
        vi = np.unique(faces[region == REGIONS.index(f"body_foot_{side}")].ravel())
        rel = v[vi] - ankle
        soles.append(rel[rel[:, 1] <= 0.015][:, [1, 2]])
    SOLE = np.concatenate(soles)

    eyes = pos[names.index("eyes")]
    head = pos[names.index("head")]
    head_centre = np.array([head[0], eyes[1], head[2]])
    head_radius = stand_height - eyes[1]
    every = np.arange(len(v))

    def lowest(q, t):
        """The body's lowest vertex under a pose, as the engine skins it."""
        return float(skin_under(palette_of(rig, q, t, pos), joints4, weights4, v, every)[:, 1].min())

    clips = stance_clips(rig, stand_height, head_centre - head, head_radius, lowest)
    gait = locomotion_clips(rig, clips)
    measured, refused = check_clips(rig, clips, gait, pos, joints4, weights4, v, faces, region,
                                    head_centre - head, head_radius)
    out_path = pathlib.Path(out_path)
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

    # The locomotion clips: every joint a clip moves, keyed at each of its keys, the pelvis'
    # translation with them; what the clip is for and the speed it was made for is in
    # `extras.gamecraft` (docs/design/animation.md).
    for cname, (keys, period, speed) in gait.items():
        time = glb.add(np.array([k[0] for k in keys], np.float32), "SCALAR", F32, minmax=True)
        samplers, channels = [], []
        moved = [i for i in range(len(names)) if any(
            np.abs(np.array(k[1][i]) - np.array(keys[0][1][i])).max() > 1e-7 for k in keys)
            or np.abs(np.array(keys[0][1][i]) - IDENTITY_Q).max() > 1e-7]
        for i in moved:
            rot = glb.add(np.array([k[1][i] for k in keys], np.float32), "VEC4", F32)
            samplers.append({"input": time, "output": rot, "interpolation": "LINEAR"})
            channels.append({"sampler": len(samplers) - 1, "target": {"node": i, "path": "rotation"}})
        tr = glb.add(np.array([k[2] for k in keys], np.float32), "VEC3", F32)
        samplers.append({"input": time, "output": tr, "interpolation": "LINEAR"})
        channels.append({"sampler": len(samplers) - 1, "target": {"node": 1, "path": "translation"}})
        said = {"speed_mps": speed} if speed is not None else {"loop": True}
        if speed is not None:
            said["loop"] = True
        animations.append({"name": cname, "samplers": samplers, "channels": channels,
                           "extras": {"gamecraft": said}})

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
    report = {
        "file": out_path.name,
        "bytes": None,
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
        "clips": {c: {"pelvis": rounded(clips[c][1], 4), **measured["stance"][c]} for c in clips},
        "locomotion": measured["locomotion"],
        "phenotype": PHENOTYPE,
        "refused": refused,
    }
    out_path = pathlib.Path(out_path)
    if refused:
        # The report says why; no file is written over a good one.
        if report_path:
            pathlib.Path(report_path).write_text(json.dumps(report, indent=1) + "\n")
        sys.exit("refused, no file written:\n  " + "\n  ".join(refused))
    glb.write(doc, out_path)
    report["bytes"] = out_path.stat().st_size
    if report_path:
        pathlib.Path(report_path).write_text(json.dumps(report, indent=1) + "\n")
    return report


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--out", required=True, help="the .glb to write")
    ap.add_argument("--report", help="a JSON file with the joints, sockets, regions and clips measured")
    args = ap.parse_args()
    r = build(args.out, args.report)
    print(f"{r['file']}: {r['bytes']} bytes, {len(r['joints'])} joints, {r['triangles']} triangles, "
          f"stands {r['stand_height_m']} m")
    for c, x in r["clips"].items():
        print(f"  {c}: head top {x['head_top_m']} m")
    for c, x in r["locomotion"].items():
        print(f"  {c}: {x['keys']} keys over {x['period_s']} s"
              + (f" at {x['speed_mps']} m/s" if x["speed_mps"] else "")
              + f", head top from {x['head_top_min_m']} m, lowest vertex {x['lowest_vertex_m']} m"
              + f", heels up to {x['heel_separation_max_m']} m apart")


if __name__ == "__main__":
    main()
