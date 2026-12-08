#!/usr/bin/env python3
"""Makes the model of the Ridgeback, the car of the Ridgeback Run example.

A self-contained GLB (glTF 2.0, metres, Y up, the front towards -z, the origin at the centre
of the floor) with the nodes the engine asks of a vehicle's model (`design/physics.md`, *The
model of a vehicle*): `wheel_<i>` where the centre of wheel `i` is when the car rests, `hub_<i>`
for the wheels that have something hanging in them, and the sockets `socket_seat_driver` and
`socket_camera_driver`. The body is boxes and the wheels cylinders, all written here from
plain arithmetic; the licence record beside the file is CC0-1.0. Standard library only; the
output is the same bytes on every run.

    python3 examples/ridgeback-run/tools/make_car.py [pack folder]

The pack folder defaults to the example's `project`. The body the physics gives the car is the
entity's `shape` (the generator's business), so the file holds no collider nodes: the car is
the same body in a world without a pack as in the project.
"""

import json
import math
import os
import struct
import sys

# ---------------------------------------------------------------- the car, in metres
# The frame of the entity: +x is the left, +y is up, the front is -z (the engine's vehicle).
WHEEL_RADIUS = 0.42        # the component's `radius_m`
WHEEL_WIDTH = 0.26         # the component's `tyre_width_m`
MOUNT_Y = 0.45             # where the springs hang the wheels (a wheel's `position` y)
SPRING = 0.42              # the springs' rest length (`suspension_m`)
AXLE_X = 0.85              # half the track: where the wheels hang left and right
FRONT_Z, REAR_Z = -1.35, 1.35     # where the axles are
WHEELS = [(-AXLE_X, FRONT_Z), (AXLE_X, FRONT_Z), (-AXLE_X, REAR_Z), (AXLE_X, REAR_Z)]
REST_Y = MOUNT_Y - SPRING  # a wheel's centre when the car rests, its springs uncompressed

PAINT = [0.78, 0.30, 0.12]          # burnt orange, the colour of an iron ridge
DARK = [0.11, 0.11, 0.12]           # the bumpers, the bull bar, the skid plate, the mud flaps
GLASS = [0.10, 0.14, 0.19]
LIGHT = [1.0, 0.93, 0.72]
TAIL = [0.75, 0.06, 0.04]
TYRE = [0.07, 0.07, 0.075]
RIM = [0.72, 0.72, 0.70]
SPOKE = [0.24, 0.24, 0.26]

# A material: its colour, how metallic it is, how rough it is.
MATERIALS = {
    "paint": (PAINT, 0.1, 0.45),
    "window": (GLASS, 0.0, 0.15),
    "dark": (DARK, 0.0, 0.8),
    "light": (LIGHT, 0.0, 0.3),
    "tail": (TAIL, 0.0, 0.3),
    "tyre": (TYRE, 0.0, 0.9),
    "rim": (RIM, 0.4, 0.35),
    "spoke": (SPOKE, 0.3, 0.5),
}

# The six faces of a box: the normal, then the two of its axes the face's u and v run along,
# so that u x v is the normal (the triangles wind counter-clockwise seen from outside).
FACES = [
    ((1, 0, 0), (0, 0, -1), (0, 1, 0)),
    ((-1, 0, 0), (0, 0, 1), (0, 1, 0)),
    ((0, 1, 0), (1, 0, 0), (0, 0, -1)),
    ((0, -1, 0), (1, 0, 0), (0, 0, 1)),
    ((0, 0, 1), (1, 0, 0), (0, 1, 0)),
    ((0, 0, -1), (-1, 0, 0), (0, 1, 0)),
]


# ---------------------------------------------------------------- geometry


def mesh():
    return {"positions": [], "normals": [], "indices": []}


def vertex(m, p, n):
    m["positions"].append([float(c) for c in p])
    m["normals"].append([float(c) for c in n])
    return len(m["positions"]) - 1


def face(m, corners, normal):
    """Two triangles for four corners in order round the face (counter-clockwise from
    outside), every corner with the face's normal."""
    base = len(m["positions"])
    for c in corners:
        vertex(m, c, normal)
    m["indices"] += [base, base + 1, base + 2, base, base + 2, base + 3]


def box(m, lo, hi):
    """A box from corner `lo` to corner `hi`, its faces outward."""
    centre = [(a + b) / 2 for a, b in zip(lo, hi)]
    half = [(b - a) / 2 for a, b in zip(lo, hi)]
    for normal, u, v in FACES:
        corners = []
        for su, sv in ((-1, -1), (1, -1), (1, 1), (-1, 1)):
            corners.append([centre[i] + half[i] * (normal[i] + su * u[i] + sv * v[i])
                            for i in range(3)])
        face(m, corners, normal)


def turned_box(m, centre, half, a, b, c):
    """A box of half sizes `half` along its own axes `a`, `b`, `c` (unit vectors in the
    entity's frame, with a x b = c), at `centre`."""
    for normal, u, v in FACES:
        n = [sum(normal[k] * axis[i] for k, axis in enumerate((a, b, c))) for i in range(3)]
        uu = [sum(u[k] * axis[i] for k, axis in enumerate((a, b, c))) for i in range(3)]
        vv = [sum(v[k] * axis[i] for k, axis in enumerate((a, b, c))) for i in range(3)]
        corners = []
        for su, sv in ((-1, -1), (1, -1), (1, 1), (-1, 1)):
            p = []
            for i in range(3):
                d = (normal[0] * a[i] * half[0] + normal[1] * b[i] * half[1]
                     + normal[2] * c[i] * half[2] + su * (u[0] * a[i] * half[0]
                                                         + u[1] * b[i] * half[1]
                                                         + u[2] * c[i] * half[2])
                     + sv * (v[0] * a[i] * half[0] + v[1] * b[i] * half[1]
                             + v[2] * c[i] * half[2]))
                p.append(centre[i] + d)
            corners.append(p)
        face(m, corners, n)


def cross(a, b):
    return [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]


def cylinder(m, centre, axis, radius, half, segments=24):
    """A closed cylinder along `axis` (a unit vector), `2 half` long, centred at `centre`: its
    side smooth, its two caps flat."""
    a = list(axis)
    helper = [1.0, 0.0, 0.0] if abs(a[0]) < 0.9 else [0.0, 1.0, 0.0]
    u = cross(a, helper)
    n = math.sqrt(sum(c * c for c in u))
    u = [c / n for c in u]
    v = cross(a, u)

    def point(angle, along):
        return [centre[k] + radius * (math.cos(angle) * u[k] + math.sin(angle) * v[k])
                + along * a[k] for k in range(3)]

    def direction(angle):
        return [math.cos(angle) * u[k] + math.sin(angle) * v[k] for k in range(3)]

    for i in range(segments):
        t0, t1 = 2 * math.pi * i / segments, 2 * math.pi * (i + 1) / segments
        face(m, [point(t0, -half), point(t1, -half), point(t1, half), point(t0, half)],
             direction((t0 + t1) / 2))
    for along in (half, -half):
        c = [centre[k] + along * a[k] for k in range(3)]
        normal = [k * (1 if along > 0 else -1) for k in a]
        for i in range(segments):
            t0, t1 = 2 * math.pi * i / segments, 2 * math.pi * (i + 1) / segments
            p0, p1 = point(t0, along), point(t1, along)
            # Seen from outside, the rim runs the other way round on the far cap.
            if along > 0:
                triangle(m, c, p0, p1, normal)
            else:
                triangle(m, c, p1, p0, normal)


def triangle(m, a, b, c, normal):
    base = len(m["positions"])
    vertex(m, a, normal)
    vertex(m, b, normal)
    vertex(m, c, normal)
    m["indices"] += [base, base + 1, base + 2]


def body_parts():
    """The painted body, the glass, the dark parts, the lights and the tail lights: meshes in
    the entity's frame. The origin is the floor of the cabin; the roof stays under the top of
    the shape the physics gives the body (0.86 m), so a car on its roof rests on what the
    picture shows."""
    paint = mesh()
    box(paint, [-0.70, -0.08, -1.55], [0.70, 0.30, 1.55])       # the tub
    box(paint, [-0.50, -0.04, -1.90], [0.50, 0.16, -1.50])      # the nose
    box(paint, [-0.60, 0.30, -1.50], [0.60, 0.36, -0.50])       # the bonnet
    box(paint, [-0.60, 0.30, 0.75], [0.60, 0.44, 1.50])         # the engine cover
    box(paint, [-0.62, 0.80, -0.54], [0.62, 0.85, 0.79])        # the roof
    for x in (-0.58, 0.58):                                      # the pillars
        for z in (-0.50, 0.75):
            box(paint, [x - 0.04, 0.30, z - 0.04], [x + 0.04, 0.80, z + 0.04])
    for sx in (-1, 1):                                           # the shoulders and the flares
        x0, x1 = sorted((0.62 * sx, 0.72 * sx))
        box(paint, [x0, 0.30, -1.50], [x1, 0.66, 1.50])          # over the wheels' inner faces
        for z in (FRONT_Z, REAR_Z):
            f0, f1 = sorted((0.72 * sx, 0.98 * sx))
            box(paint, [f0, 0.66, z - 0.55], [f1, 0.72, z + 0.55])
    glass = mesh()
    box(glass, [-0.56, 0.32, -0.48], [0.56, 0.80, 0.73])        # the cabin's windows
    dark = mesh()
    box(dark, [-0.50, -0.16, -1.20], [0.50, -0.08, 1.20])        # the skid plate
    box(dark, [-0.64, 0.00, -1.98], [0.64, 0.14, -1.88])        # the bumpers
    box(dark, [-0.64, 0.00, 1.88], [0.64, 0.14, 1.98])
    for x in (-0.40, 0.40):                                     # the bull bar
        box(dark, [x - 0.035, 0.10, -1.96], [x + 0.035, 0.50, -1.89])
    box(dark, [-0.46, 0.43, -1.96], [0.46, 0.50, -1.89])
    for sx in (-1, 1):                                          # the rock sliders
        x0, x1 = sorted((0.62 * sx, 0.72 * sx))
        box(dark, [x0, -0.10, -1.00], [x1, -0.02, 1.00])
    light = mesh()
    for x in (-0.36, 0.36):                                     # the headlights
        box(light, [x - 0.10, 0.14, -1.94], [x + 0.10, 0.26, -1.88])
    tail = mesh()
    for x in (-0.45, 0.45):
        box(tail, [x - 0.08, 0.16, 1.55], [x + 0.08, 0.28, 1.60])
    # The windows are drawn as tinted panels: a material named like glass is drawn as glass.
    return [("paint", paint), ("window", glass), ("dark", dark), ("light", light),
            ("tail", tail)]


def wheel_parts():
    """One wheel, its centre at the origin and its axle along x: the tyre, the rim with its
    hub cap, and five spokes standing a little proud of the rim's faces."""
    half = WHEEL_WIDTH / 2
    tyre = mesh()
    cylinder(tyre, [0.0, 0.0, 0.0], [1.0, 0.0, 0.0], WHEEL_RADIUS, half, 24)
    rim = mesh()
    cylinder(rim, [0.0, 0.0, 0.0], [1.0, 0.0, 0.0], 0.26, half + 0.005, 24)
    cylinder(rim, [0.0, 0.0, 0.0], [1.0, 0.0, 0.0], 0.07, half + 0.02, 12)
    spokes = mesh()
    for k in range(5):
        phi = 2 * math.pi * k / 5
        radial = [0.0, math.cos(phi), math.sin(phi)]
        across = [0.0, -math.sin(phi), math.cos(phi)]
        turned_box(spokes, [0.0, 0.155 * radial[1], 0.155 * radial[2]],
                   [half + 0.012, 0.105, 0.045], [1.0, 0.0, 0.0], radial, across)
    return [("tyre", tyre), ("rim", rim), ("spoke", spokes)]


def hub_parts():
    """A mud flap hanging behind a rear wheel, in the frame of the wheel's hub."""
    m = mesh()
    box(m, [-0.14, -0.36, 0.44], [0.14, -0.05, 0.48])
    return [("dark", m)]


def car_nodes():
    """The nodes of the model: a list of (name, translation or None, [(material, mesh)])."""
    nodes = [(f"body_{material}", None, [(material, m)]) for material, m in body_parts()]
    for i, (x, z) in enumerate(WHEELS):
        nodes.append((f"wheel_{i}", [x, REST_Y, z], wheel_parts()))
    for i in (2, 3):
        x, z = WHEELS[i]
        nodes.append((f"hub_{i}", [x, REST_Y, z], hub_parts()))
    # The driver's seat: where a seated character's base goes, and the eye of its camera.
    nodes.append(("socket_seat_driver", [-0.35, 0.25, 0.10], []))
    nodes.append(("socket_camera_driver", [-0.35, 0.76, 0.10], []))
    return nodes


def triangles(nodes):
    return sum(len(m["indices"]) // 3 for _, _, parts in nodes for _, m in parts)


# ---------------------------------------------------------------- GLB


def pad4(data, fill):
    return data + fill * ((4 - len(data) % 4) % 4)


def glb(generator, nodes):
    """A GLB of `nodes` under one root: every node's parts are the primitives of one mesh, one
    material each."""
    blob = bytearray()
    views = []
    accessors = []
    materials = []

    def buffer(data, target):
        view = {"buffer": 0, "byteOffset": len(blob), "byteLength": len(data), "target": target}
        blob.extend(pad4(data, b"\0"))
        views.append(view)
        return len(views) - 1

    def vectors(rows, with_bounds):
        data = b"".join(struct.pack("<3f", *p) for p in rows)
        acc = {"bufferView": buffer(data, 34962), "componentType": 5126, "count": len(rows),
               "type": "VEC3"}
        if with_bounds:
            acc["min"] = [min(p[i] for p in rows) for i in range(3)]
            acc["max"] = [max(p[i] for p in rows) for i in range(3)]
        accessors.append(acc)
        return len(accessors) - 1

    def indices(rows):
        data = struct.pack("<%dH" % len(rows), *rows)
        accessors.append({"bufferView": buffer(data, 34963), "componentType": 5123,
                          "count": len(rows), "type": "SCALAR"})
        return len(accessors) - 1

    def material(name):
        for i, m in enumerate(materials):
            if m["name"] == name:
                return i
        colour, metallic, roughness = MATERIALS[name]
        materials.append({"name": name,
                          "pbrMetallicRoughness": {"baseColorFactor": colour + [1.0],
                                                   "metallicFactor": metallic,
                                                   "roughnessFactor": roughness}})
        return len(materials) - 1

    gl_nodes = [{"name": "Ridgeback", "children": []}]
    meshes = []
    for name, translation, parts in nodes:
        primitives = []
        for mat, m in parts:
            primitives.append({
                "attributes": {"POSITION": vectors(m["positions"], True),
                               "NORMAL": vectors(m["normals"], False)},
                "indices": indices(m["indices"]),
                "material": material(mat),
            })
        node = {"name": name}
        if primitives:
            meshes.append({"name": name, "primitives": primitives})
            node["mesh"] = len(meshes) - 1
        if translation is not None:
            node["translation"] = [float(c) for c in translation]
        gl_nodes[0]["children"].append(len(gl_nodes))
        gl_nodes.append(node)
    doc = {
        "asset": {"version": "2.0", "generator": generator},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": gl_nodes,
        "meshes": meshes,
        "materials": materials,
        "accessors": accessors,
        "bufferViews": views,
        "buffers": [{"byteLength": len(blob)}],
    }
    text = pad4(json.dumps(doc, separators=(",", ":"), sort_keys=True).encode(), b" ")
    total = 12 + 8 + len(text) + 8 + len(blob)
    return (b"glTF" + struct.pack("<II", 2, total) + struct.pack("<I", len(text)) + b"JSON"
            + text + struct.pack("<I", len(blob)) + b"BIN\0" + bytes(blob))


GENERATOR = "GameCraft examples/ridgeback-run/tools/make_car.py"


def record():
    return json.dumps({
        "license": "CC0-1.0",
        "author": "The GameCraft project",
        "source_url": "https://github.com/Skediaio/gamecraft/tree/main/examples/ridgeback-run/tools/make_car.py",
        "title": "Ridgeback, a rally buggy",
        "changes": "Generated by tools/make_car.py: every shape is the script's own (boxes and "
                   "cylinders from plain arithmetic, no imported mesh, texture or asset); the "
                   "wheel, hub and socket nodes follow design/physics.md, *The model of a "
                   "vehicle*.",
    }, indent=2) + "\n"


def main():
    pack = sys.argv[1] if len(sys.argv) > 1 else os.path.join(
        os.path.dirname(os.path.abspath(__file__)), "..", "project")
    models = os.path.join(pack, "assets", "models")
    os.makedirs(models, exist_ok=True)
    nodes = car_nodes()
    data = glb(GENERATOR, nodes)
    with open(os.path.join(models, "ridgeback.glb"), "wb") as f:
        f.write(data)
    with open(os.path.join(models, "ridgeback.glb.license.json"), "w", encoding="utf-8") as f:
        f.write(record())
    print(f"ridgeback.glb: {len(data)} bytes, {triangles(nodes)} triangles")


if __name__ == "__main__":
    main()
