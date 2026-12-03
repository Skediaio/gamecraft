#!/usr/bin/env python3
"""Makes the engine's own example weapon: `examples/models/example-weapon.glb`.

A rifle-like model of boxes for the tests of node animation (`docs/design/clips.md`): the
parts a detailed weapon separates into, two levels of detail for the big ones, the sockets
the clips convention names and the clips a launcher's events play. No body, no hands, no
texture; about 300 triangles. Run headless with the Blender the repository pins (5.2 LTS):

    blender -b -P tools/models/example_weapon.py -- --out examples/models/example-weapon.glb

The script is deterministic: the same Blender version writes the same bytes (checked with
`cmp`). Everything is in glTF's frame, Y up, metres, the barrel along -Z, and converted to
Blender's frame here (Blender x, y, z is glTF x, -z, y). The origin of a part is its pivot.

Parts (a `_LOD<n>` suffix is a level of the same part; every level moves with one channel,
authored on the finest): `receiver`, `barrel`, `stock`, `grip`, `bolt_carrier`,
`charging_handle`, `trigger`, `selector`, `magazine` (with `round_top` on it), `case`,
`port_cover` (hinged along its top edge, over the port), the sights. Sockets, empty nodes as
`attachments.md` names them: `socket_muzzle`, `socket_eject_port` (its +X is the ejection
direction), `socket_magazine_well`, `socket_sight` (-Z the sight line), and for the hands of a soldier
holding it `socket_grip_r` (the centre of the right fist) and `socket_handguard` (the centre
of the left palm).

Clips, keyframes on the part nodes from frame 0 (100 frames a second, so a key is a whole
frame; a clip lasts until its last key): `fire` (0.12 s: the bolt carrier back 10 cm and home,
the trigger pulled, a case out of the port), `dry` (0.15 s), `reload` (0.9 s: the magazine out
25 cm and back), `reload_empty` (1.5 s: the magazine falls out, a fresh one in, the charging
handle pulled and held: the bolt ends back), `charge` (0.5 s), `selector_semi` and
`selector_auto` (0.25 s: the lever turned 30 and 60 degrees).

Clips that are one pose to hold (the last pose of the clip is the state of a part the
simulation keeps between clips, `docs/design/clips.md`): `cover_open` (0.08 s: the port cover
swung up and out) and `bolt_back` (0.2 s: the bolt carrier held back).
"""

import argparse
import sys

import bpy
import math

FPS = 100
"""Frames a second: every key of every clip falls on a whole frame."""

BACK_M = 0.10
"""How far the bolt carrier and the charging handle travel back, metres."""

PULL_DEG = 12.0
"""How far the trigger turns when pulled, degrees."""

CASE_OUT_M = 0.30
"""How far the case has left the port at the end of `fire`, metres along +X."""

MAGAZINE_OUT_M = 0.25
"""How far the magazine leaves the well in `reload`, metres down."""

MAGAZINE_FALL_M = 0.50
"""How far the empty magazine falls in `reload_empty`, metres down."""


SELECTOR_DEG = {"semi": 30.0, "auto": 60.0}
"""Where the selector lever points for each fire mode, degrees from its rest."""

COVER_OPEN_DEG = 110.0
"""How far the port cover swings up and out about its hinge, degrees."""


def to_blender(x, y, z):
    """glTF's frame to Blender's: x right, y up, z back becomes x right, y forward, z up."""
    return (x, -z, y)


def clean():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    scene = bpy.context.scene
    scene.render.fps = FPS
    scene.frame_start = 0
    bpy.context.preferences.edit.keyframe_new_interpolation_type = "LINEAR"


def material(name, color, metallic, roughness):
    mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    bsdf = mat.node_tree.nodes["Principled BSDF"]
    bsdf.inputs["Base Color"].default_value = (*color, 1.0)
    bsdf.inputs["Metallic"].default_value = metallic
    bsdf.inputs["Roughness"].default_value = roughness
    return mat


BOX_FACES = [
    (0, 2, 3, 1), (4, 5, 7, 6),  # -x, +x
    (0, 1, 5, 4), (2, 6, 7, 3),  # -y, +y
    (0, 4, 6, 2), (1, 3, 7, 5),  # -z, +z
]
"""The quads of a box whose corners follow `box_corners`."""


def box_corners(low, high):
    return [
        (x, y, z)
        for z in (low[2], high[2])
        for y in (low[1], high[1])
        for x in (low[0], high[0])
    ]


PARTS = []
CLIPS = []


def part(name, low, high, at, mat, parent=None):
    """A box part named `name`: its box from `low` to `high` around its origin, the origin
    (the pivot) at `at` in glTF's frame, in metres, under `parent`."""
    mesh = bpy.data.meshes.new(name)
    corners = [to_blender(*c) for c in box_corners(low, high)]
    mesh.from_pydata(corners, [], BOX_FACES)
    mesh.update()
    obj = bpy.data.objects.new(name, mesh)
    bpy.context.scene.collection.objects.link(obj)
    obj.location = to_blender(*at)
    obj.data.materials.append(mat)
    if parent is not None:
        obj.parent = parent
    PARTS.append(obj)
    return obj


def socket(name, at, parent=None, rotation=None):
    """An empty node: where something is, with the model's own axes (+X the ejection
    direction for `eject_port`, -Z the sight line for `sight`). `rotation` is a glTF
    quaternion `(x, y, z, w)` for a socket whose frame matters (`handguard`)."""
    obj = bpy.data.objects.new(name, None)
    obj.empty_display_size = 0.02
    bpy.context.scene.collection.objects.link(obj)
    obj.location = to_blender(*at)
    if rotation is not None:
        gx, gy, gz, gw = rotation
        obj.rotation_mode = "QUATERNION"
        obj.rotation_quaternion = (gw, gx, -gz, gy)
    if parent is not None:
        obj.parent = parent
    return obj


class Clip:
    """A clip of the model: one action, a slot per part it keys, and per part an NLA track
    named after the clip holding the strip of its slot, where the exporter finds every
    (part, clip) pair and merges the parts of one action into one glTF animation."""

    def __init__(self, name):
        self.name = name
        self.action = bpy.data.actions.new(name)
        self.action.use_fake_user = True
        self.slots = {}
        self.first = None
        self.last = None

    def curves(self, obj):
        """The f-curves of `obj`'s slot."""
        act = self.action
        out = []
        for layer in act.layers:
            for strip in layer.strips:
                for bag in strip.channelbags:
                    if bag.slot_handle == self.slots[obj.name].handle:
                        out.extend(bag.fcurves)
        return out

    def key(self, obj, t, xyz=None, rot_x_deg=None, rot_z_deg=None):
        """Keys `obj` at `t` seconds: where its origin is (glTF's frame) and how far it is
        turned about x or about z. Only what is given is keyed; keys fall on whole frames."""
        if obj.animation_data is None:
            obj.animation_data_create()
        slot = self.slots.get(obj.name)
        if slot is None:
            slot = self.action.slots.new(id_type="OBJECT", name=obj.name)
            self.slots[obj.name] = slot
        obj.animation_data.action = self.action
        obj.animation_data.action_slot = slot
        frame = round(t * FPS)
        if xyz is not None:
            obj.location = to_blender(*xyz)
            obj.keyframe_insert("location", frame=frame)
        if rot_x_deg is not None or rot_z_deg is not None:
            # A turn about glTF's z is a turn about Blender's -y.
            obj.rotation_euler = (
                math.radians(rot_x_deg or 0.0),
                -math.radians(rot_z_deg or 0.0),
                0.0,
            )
            obj.keyframe_insert("rotation_euler", frame=frame)
        self.first = frame if self.first is None else min(self.first, frame)
        self.last = frame if self.last is None else max(self.last, frame)

    def seconds(self):
        """How long the clip is: from its first key to its last."""
        return (self.last - self.first) / FPS if self.first is not None else 0.0

    def stash(self, rest):
        """Puts every part's slot of the clip in a track named after the clip on that part,
        running the clip's keys; the part itself is put back where it was built."""
        for name, slot in self.slots.items():
            obj = bpy.data.objects[name]
            track = obj.animation_data.nla_tracks.new()
            track.name = self.name
            strip = track.strips.new(self.name, self.first, self.action)
            strip.name = self.name
            strip.action_slot = slot
            strip.action_frame_start = self.first
            strip.action_frame_end = self.last + 1
            strip.frame_start = self.first
            strip.frame_end = self.last + 1
            strip.blend_type = "REPLACE"
            obj.animation_data.action = None
            obj.location = rest[name]
            obj.rotation_euler = (0.0, 0.0, 0.0)


def action(name):
    return Clip(name)


def shift(xyz, dz=0.0, dy=0.0, dx=0.0):
    return (xyz[0] + dx, xyz[1] + dy, xyz[2] + dz)


def build():
    clean()
    steel = material("steel", (0.16, 0.16, 0.17), 0.9, 0.45)
    polymer = material("polymer", (0.07, 0.07, 0.07), 0.0, 0.8)
    brass = material("brass", (0.80, 0.62, 0.30), 1.0, 0.3)
    round_mat = material("round", (0.55, 0.42, 0.22), 1.0, 0.4)
    chrome = material("chrome", (0.75, 0.75, 0.78), 1.0, 0.2)

    # The big parts, two levels each: the same box for both (a test model, no detail).
    for level in (0, 1):
        part(f"receiver_LOD{level}", (-0.02, -0.02, -0.15), (0.02, 0.02, 0.15), (0, 0.12, -0.05), steel)
        part(f"barrel_LOD{level}", (-0.01, -0.01, -0.275), (0.01, 0.01, 0.275), (0, 0.13, -0.475), steel)
        part(f"stock_LOD{level}", (-0.015, -0.02, -0.15), (0.015, 0.02, 0.15), (0, 0.12, 0.25), polymer)
        part(f"grip_LOD{level}", (-0.015, -0.05, -0.025), (0.015, 0.05, 0.025), (0, 0.05, 0.045), polymer)
    # The bolt carrier rides on the receiver: its pivot is its centre, it only moves back.
    # Bright, so that a picture shows it move over the dark receiver.
    bolt = part("bolt_carrier_LOD0", (-0.018, -0.015, -0.07), (0.018, 0.015, 0.07), (0, 0.155, -0.10), chrome)
    part("bolt_carrier_LOD1", (-0.018, -0.015, -0.07), (0.018, 0.015, 0.07), (0, 0.155, -0.10), chrome)
    # The charging handle: a knob on the left, moving with the bolt when pulled.
    handle = part("charging_handle", (-0.04, -0.01, -0.015), (0.0, 0.01, 0.015), (-0.02, 0.155, -0.045), chrome)
    # The trigger hangs from its pivot under the receiver and turns about x.
    trigger = part("trigger", (-0.006, -0.03, -0.01), (0.006, 0.0, 0.01), (0, 0.10, 0.0), steel)
    # The selector lever points back from its pivot on the left of the receiver.
    selector = part("selector", (-0.015, -0.004, 0.0), (0.0, 0.004, 0.03), (-0.02, 0.12, 0.03), steel)
    # The magazine hangs from the top of the well; the top round lies on it.
    magazine = part("magazine_LOD0", (-0.015, -0.20, -0.025), (0.015, 0.0, 0.025), (0, 0.10, -0.08), polymer)
    part("magazine_LOD1", (-0.015, -0.20, -0.025), (0.015, 0.0, 0.025), (0, 0.10, -0.08), polymer)
    part("round_top", (-0.006, -0.012, -0.015), (0.006, 0.0, 0.015), (0.0, -0.004, 0.0), round_mat, magazine)
    # A case sits in the port (inside the bolt carrier, out of sight) until `fire` throws it.
    case = part("case", (-0.005, -0.005, -0.02), (0.005, 0.005, 0.02), (0.0, 0.155, -0.10), brass)
    # The port cover is a flap over the top edge of the port, on the right, hinged along its
    # top edge: closed it hangs beside the carrier's upper edge (a picture from the right
    # still shows the carrier whole), open it has swung up and out about the hinge (glTF's z).
    cover = part("port_cover", (-0.002, -0.006, -0.025), (0.002, 0.0, 0.025), (0.022, 0.176, -0.10), steel)
    # The sights: a post on the barrel's end, a leaf on the receiver's rear.
    part("front_sight", (-0.004, 0.0, -0.004), (0.004, 0.04, 0.004), (0, 0.14, -0.72), steel)
    part("rear_sight", (-0.015, 0.0, -0.01), (0.015, 0.04, 0.01), (0, 0.14, 0.05), steel)
    # The sockets of the clips convention.
    socket("socket_muzzle", (0.0, 0.13, -0.75))
    socket("socket_eject_port", (0.02, 0.155, -0.10))
    socket("socket_magazine_well", (0.0, 0.10, -0.08))
    socket("socket_sight", (0.0, 0.18, 0.05))
    # Where the hands go (`docs/design/characters.md`, *The weapon pose*): the centre of the
    # right fist on the pistol grip, in the frame of the body's `socket_hand_r` (the identity
    # for this upright grip), and the centre of the left palm cupping the handguard from below
    # (fingers across to +X, knuckles along the bore, the palm facing up).
    socket("socket_grip_r", (0.0, 0.05, 0.045))
    socket("socket_handguard", (0.0, 0.10, -0.25), rotation=(-0.5, -0.5, 0.5, 0.5))

    # Every part's origin as built, in Blender's frame: where the keys start from.
    rest = {o.name: tuple(o.location) for o in PARTS}

    def origin(o):
        """A part's origin in glTF's frame, as built."""
        bx, by, bz = rest[o.name]
        return (bx, bz, -by)

    BOLT, HANDLE, MAG = origin(bolt), origin(handle), origin(magazine)

    # fire: the bolt back and home in 0.12 s, the trigger pulled for the first half, the case
    # out of the port and down.
    CLIPS.clear()
    fire = action("fire")
    for t, dz in ((0.0, 0.0), (0.025, BACK_M), (0.07, BACK_M), (0.12, 0.0)):
        fire.key(bolt, t, shift(BOLT, dz=dz))
    for t, deg in ((0.0, 0.0), (0.01, PULL_DEG), (0.06, PULL_DEG), (0.12, 0.0)):
        fire.key(trigger, t, rot_x_deg=deg)
    case_home = origin(case)
    for t, xyz in (
        (0.0, case_home),
        (0.03, case_home),
        (0.12, (case_home[0] + CASE_OUT_M, case_home[1] - 0.05, case_home[2])),
    ):
        fire.key(case, t, xyz)

    dry = action("dry")
    for t, deg in ((0.0, 0.0), (0.01, PULL_DEG), (0.08, PULL_DEG), (0.15, 0.0)):
        dry.key(trigger, t, rot_x_deg=deg)

    # reload: the magazine out 25 cm and back (the top round goes with it).
    reload = action("reload")
    for t, dy in ((0.0, 0.0), (0.2, -MAGAZINE_OUT_M), (0.6, -MAGAZINE_OUT_M), (0.9, 0.0)):
        reload.key(magazine, t, shift(MAG, dy=dy))

    # reload_empty: the magazine falls out, a full one comes up, then the charging handle is
    # pulled and held: the bolt ends back, where the simulation keeps it until `charge`.
    empty = action("reload_empty")
    for t, dy in ((0.0, 0.0), (0.15, -MAGAZINE_FALL_M), (0.9, -MAGAZINE_FALL_M), (1.1, 0.0)):
        empty.key(magazine, t, shift(MAG, dy=dy))
    for t, dz in ((0.0, 0.0), (1.1, 0.0), (1.3, BACK_M), (1.5, BACK_M)):
        empty.key(bolt, t, shift(BOLT, dz=dz))
        empty.key(handle, t, shift(HANDLE, dz=dz))

    # cover_open: the port cover swings up and out, and stays there.
    opened = action("cover_open")
    opened.key(cover, 0.0, rot_z_deg=0.0)
    opened.key(cover, 0.08, rot_z_deg=COVER_OPEN_DEG)

    # bolt_back: the bolt carrier held back, from the first key to the last.
    held = action("bolt_back")
    held.key(bolt, 0.0, shift(BOLT, dz=BACK_M))
    held.key(bolt, 0.2, shift(BOLT, dz=BACK_M))

    # charge: the charging handle back 10 cm and home, the bolt with it.
    charge = action("charge")
    for t, dz in ((0.0, 0.0), (0.2, BACK_M), (0.35, BACK_M), (0.5, 0.0)):
        charge.key(handle, t, shift(HANDLE, dz=dz))
        charge.key(bolt, t, shift(BOLT, dz=dz))

    # The selector lever turns to where the fire mode puts it.
    for mode, deg in SELECTOR_DEG.items():
        clip = action(f"selector_{mode}")
        clip.key(selector, 0.0, rot_x_deg=0.0)
        clip.key(selector, 0.25, rot_x_deg=deg)
        CLIPS.append(clip)

    # Every part back where it was built, its clips stashed in their tracks: the rest pose is
    # the first key of every clip, and the scene stands there for the export.
    clips = [fire, dry, reload, empty, opened, held, charge] + [
        clip for clip in CLIPS if clip.name.startswith("selector_")
    ]
    for clip in clips:
        clip.stash(rest)
    bpy.context.scene.frame_set(0)
    return bpy.context.scene, clips


def export(path):
    options = dict(
        filepath=path,
        export_format="GLB",
        export_apply=False,
        export_yup=True,
        export_extras=True,
        export_cameras=False,
        export_lights=False,
        export_texcoords=False,
        export_normals=True,
        export_tangents=False,
        export_materials="EXPORT",
        export_image_format="NONE",
        export_animations=True,
        export_animation_mode="ACTIONS",
        export_bake_animation=False,
        export_optimize_animation_size=True,
        export_anim_slide_to_zero=True,
        export_frame_range=False,
        export_current_frame=False,
        export_skins=False,
        export_morph=False,
        export_unused_images=False,
    )
    try:
        bpy.ops.export_scene.gltf(**options)
    except TypeError as e:
        print(f"export: an option this Blender does not know ({e}); the fewer options", file=sys.stderr)
        del options["export_animation_mode"]
        bpy.ops.export_scene.gltf(**options)


def report(path, clips):
    """What the file holds, for the run's log: the clips and their lengths."""
    print("example weapon written:", path)
    for clip in clips:
        print(f"  clip {clip.name}: {clip.seconds():.2f} s, on {', '.join(sorted(clip.slots))}")
    meshes = len([o for o in bpy.data.objects if o.type == "MESH"])
    sockets = len([o for o in bpy.data.objects if o.type == "EMPTY"])
    print(f"  parts: {meshes} meshes, {sockets} sockets")


def main():
    argv = sys.argv[sys.argv.index("--") + 1 :] if "--" in sys.argv else []
    cli = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    cli.add_argument("--out", required=True, help="the .glb to write")
    args = cli.parse_args(argv)
    _, clips = build()
    export(args.out)
    report(args.out, clips)


if __name__ == "__main__":
    main()
