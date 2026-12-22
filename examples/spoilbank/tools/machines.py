"""The machines of the Spoilbank site, as components the generator hands to `entity.add`
(`docs/design/physics.md`, *Vehicles* and *Seats*; `docs/design/vehicle-dynamics.md`).

Every machine is a vehicle on the engine's dynamics as they are: one rigid body (its solid
box is the chassis the wheels carry), four wheels of data and a drivetrain with a diesel's
torque curve. The look is placeholder shapes: the chassis box is drawn in the machine's
colour, and boxes that do not collide ride on it as its children (a cab, a bed, lift arms, a
bucket, tracks). The wheels are drawn by the engine where the simulation has them.

The numbers follow the engine's per-kilogram rule (a vehicle sags `g / (wheels x
stiffness)`, 7 cm here) and the car of Ridgeback Run (`examples/ridgeback-run/tools/car.py`)
scaled to the mass. A spring hangs its wheel so that the wheel, compressed by that sag,
touches the ground while the base of the machine stands `BASE_M` over it
([`mount`]); the spawn puts the base exactly that height up, so the wheels carry the
machine's weight from the first tick and nothing drops ([`machine`]).

The tools are the engine's (`docs/design/soil.md`, *Tools* and *Bodies that carry*;
`docs/design/physics.md`, *Actuators*): bodies of their own hung from the machine by joints
that hydraulic actuators drive, each a [`part`]. The excavator's house turns on a slewing
ring and carries a boom, a stick and a bucket that digs; a dumper's body is hinged at its
tail and tips; the dozer's blade rides on a slider and cuts what it meets. The one in the
driver's seat drives the actuators with the pack's own actions (`ACTIONS`), and the parts
of a machine meet the ground but not each other (`MACHINE_LAYER`).
"""

import math

MACHINE_LAYER = "machine"        # the collision layer of every machine and its parts
COLLISION = {"type": "collision", "layer": MACHINE_LAYER, "collides_with": ["default"]}
# An excavator's arm meets nothing: where it goes into the ground, its bucket's edge cuts the
# way (the soil's resistance, read through the arm's actuators, is what stops it), and a
# collider of boxes on the site's 2 m cells would only wedge it or lift the machine.
GHOST = {"type": "collision", "layer": MACHINE_LAYER, "collides_with": []}

# The pack's own actions that drive the tools from the driver's seat, with their keys: the
# upper key of each pair raises, reaches out or opens, the lower one lowers, pulls in or
# curls (`controls.json`, written by tools/generate.py).
ACTIONS = [
    ("tool_lift", "Raise or lower the boom, the body or the blade", "KeyR", "KeyF"),
    ("arm_reach", "Reach out or pull in the stick", "KeyT", "KeyG"),
    ("bucket_curl", "Open or curl the bucket", "KeyY", "KeyH"),
    ("swing", "Swing the house left or right", "KeyZ", "KeyX"),
]

YELLOW = [0.93, 0.70, 0.12]      # the loader and the dozer: the site's yellow
GREEN = [0.14, 0.36, 0.24]       # the dumper: a dark green
ORANGE = [0.82, 0.27, 0.10]      # the better dumper and the excavator's boom: burnt orange
GREY = [0.55, 0.56, 0.58]        # the excavator: gunmetal
DARK = [0.12, 0.12, 0.13]        # tyres, tracks, buckets
GLASS = [0.55, 0.68, 0.78]       # a cab's windows
GRAVEL = [0.46, 0.40, 0.33]      # a load of gravel heaped in a bucket or a bed
STIFFNESS = 35.0                 # a spring's stiffness per kilogram of body per metre
DAMPING = 5.0                    # a damper, per kilogram of body per metre per second
SAG_M = 9.81 / (4.0 * STIFFNESS)  # how far the four springs give under the machine's weight
ANTI_ROLL = 0.3                 # an anti-roll bar's rate as a share of a spring's (per kilogram)


def r3(value):
    return round(value, 3)


OFF_HIGHWAY_GRIP = 1.4         # a working machine's tyres against a road tyre' 1


def box(size, at, color, pitch_deg=0.0, name=None, visible=True):
    """A box that rides on a machine and does not collide (a child of a body may hold no
    collider): `size` `[x, y, z]`, `at` its base in the machine's frame (-Z forward, +Y up).
    A box stands on its base and is centred on it; a pitched one turns about its base, a
    positive pitch raising its front."""
    out = {"name": name or "", "position": [r3(v) for v in at],
           "components": [{"type": "shape", "kind": "box", "size": [r3(v) for v in size],
                           "color": color, "solid": False, "visible": visible}]}
    if pitch_deg:
        out["pitch_deg"] = round(pitch_deg, 2)
    return out


CORNERING_PER_N = 13.0        # a tyre's cornering stiffness per radian, for each newton of its load at
                              # the reference load: the engine's own 5.5 t test car has 175 kN/rad at
                              # 13.5 kN a wheel; a wheel that leaves the load to the default (4 kN)
                              # corners on a tenth of that, and a 14 t loader with it drifted through
                              # every turn with 10 degrees of sideslip and never reached its point
TYRE_PRESSURE_KPA = 250.0     # a working machine's tyres run soft


def wheel(x, y, z, radius, rest, steer=False, grip=OFF_HIGHWAY_GRIP, mass_kg=None, carries=1.0):
    """A wheel: where it hangs, its tyre's size and spring, and `peak_friction` (1 is a road
    tyre on dry asphalt): a working machine's off-highway tyres bite more, so the loader's
    first gear does not spin its wheels on gravel (grip there 0.6: with a road tyre's 1 the
    engine's pull through the first gear was past the grip, the wheels spun, the gearbox
    took their spin for speed, shifted up, and hunted between first and second for ever).

    With `mass_kg` (the machine's) the wheel gets a tyre and the grip numbers of one that
    carries its quarter of the weight: the reference load, and a cornering stiffness to
    match (`CORNERING_PER_N`). `carries` is what the springs hold over the chassis's own
    mass, as a share of it (the parts a machine's joints hang on it): the engine's rates are
    per kilogram of the chassis, so they are raised by it and the machine sags as much as
    one without parts."""
    out = {"position": [r3(x), r3(y), r3(z)], "radius_m": radius, "suspension_m": rest,
           "stiffness": r3(STIFFNESS * carries), "damping": r3(DAMPING * carries), "drive": True,
           "steer": steer,
           "peak_friction": grip}
    if mass_kg is not None:
        load_n = mass_kg * 9.81 / 4.0
        out.update({
            "wheel_mass_kg": round(0.09 * load_n / 9.81, 1),
            "tyre_pressure_kpa": TYRE_PRESSURE_KPA,
            "tyre_width_m": r3(min(0.8 * radius, 2.0)),
            "tyre_sidewall_m": r3(0.45 * radius),
            "reference_load_n": round(load_n, 1),
            "cornering_stiffness_n_per_rad": round(CORNERING_PER_N * load_n, 1),
        })
    return out


REACH_MARGIN_M = 0.10          # how far the wheel's cast reaches below the ground at rest


def mount(radius, rest, base_m):
    """Where a spring hangs its wheel, in the machine's frame (its y, from the base): the
    wheel hangs from it by the spring's length, so its rim is `base_m` under the base when
    the spring gives the sag under the machine's weight, and the base rests `base_m` over
    the ground. The cast that finds the ground is as long as the spring at rest and the
    radius, so it reaches `REACH_MARGIN_M` past the rim: a spring that gives less than the sag
    still finds the ground."""
    return r3(radius + rest - SAG_M - base_m - REACH_MARGIN_M)

SHIFT_UP_RPM = 2000.0    # the automatic shifts up at: under the limiter, where a diesel pulls
SHIFT_DOWN_RPM = 1000.0  # ... and down at, well over the idle: at 700 the engine bogged down
                        # to the idle in a gear before it changed, on a haul road of a twelfth
#
# The gears are tall: the first pulls under a third of the machine's weight (the engine's
# own hill test car pulls 0.43, with a road tyre's grip of 1; these tyres have 1.4, and on
# the gravel of a haul road that is 0.84). With a shorter first a wheel that spun at a start
# took the gearbox, on the wheels' speed, to the top of its box while the machine stood;
# there, launched at the clutch's slip, it never changed down again and never moved.


def diesel(curve, inertia, ratios, final_drive, braking_nm=250.0):
    """The drivetrain of a working diesel: a torque curve that peaks in the middle of its
    range, a heavy flywheel, a gearbox that shifts by itself (four close gears, so a shift
    drops the engine by a third at most) and a final drive with the hub reduction a slow
    machine has. All four wheels are driven."""
    return {
        "engine": {"torque_curve": curve, "idle_rpm": curve[0][0], "limiter_rpm": curve[-1][0],
                   "inertia_kg_m2": inertia, "braking_nm": braking_nm},
        "clutch": {"torque_nm": 3000.0},
        "gearbox": {"ratios": ratios, "final_drive": final_drive, "mode": "automatic",
                    "shift_up_rpm": SHIFT_UP_RPM, "shift_down_rpm": SHIFT_DOWN_RPM},
        # Limited-slip differentials, two to one, on both axles and between them: what a
        # working machine drives with on firm ground. Locked, the front tyres (steered, on a
        # longer path) were held back by the rear axle in every turn and the loader crept at
        # a walking pace or stopped; open, the lighter axle spins on a climb (the engine's own
        # hill test locks the centre by hand, which the engine's driver never does).
        "axles": [{"wheels": [0, 1], "differential": {"kind": "limited_slip", "bias_ratio": 2.0}},
                  {"wheels": [2, 3], "differential": {"kind": "limited_slip", "bias_ratio": 2.0}}],
        "transfer": {"kind": "limited_slip", "bias_ratio": 2.0},
    }


def seat(position, eye, exit_at, camera_offset, camera_height):
    """The driver's seat: where the driver sits and looks from, where it gets out, and the
    camera behind the machine that turns with it and takes no look (`design/camera.md`,
    *A camera per seat*)."""
    return {"id": "driver", "role": "driver", "position": list(position), "exit": list(exit_at),
            "eye": list(eye),
            "camera": {"mode": "follow", "turn_with_entity": True,
                       "offset": list(camera_offset), "follow_height_m": camera_height}}


def machine(name, mass_kg, chassis, base_m, wheels, drivetrain, brakes, max_steer_deg, seat_of,
            children, colour, drag=1.5):
    """One machine, answered as `(entity, children)`: the entity's components and its
    children (the look). `wheels` hang from [`mount`] heights; `chassis` `[x, y, z]` is the
    solid box the wheels carry, its base at the entity's base, which rests `base_m` over the
    ground. The engine sounds from the middle of the box (`design/sound.md`, *Engines*), and
    starts while a driver sits in the seat."""
    components = [
        {"type": "shape", "kind": "box", "size": [r3(v) for v in chassis], "color": colour},
        COLLISION,
        {"type": "body", "mass_kg": mass_kg, "centre_of_mass_offset_m": [0.0, -0.3, 0.0]},
        # Anti-roll bars on both axles (a third of a spring's rate): on the edge of a road
        # cut into a slope a wheel lifted off the ground, the limited-slip differential fed
        # the one in the air, it spun, the gearbox took its spin for speed and the machine
        # stood in fourth gear.
        {"type": "vehicle", "wheels": wheels, "max_steer_deg": max_steer_deg, "drag": drag,
         "rolling_resistance": 0.03, "wheel_substeps": 16,
         "anti_roll": [{"wheels": [0, 1], "n_per_m": r3(ANTI_ROLL * STIFFNESS * mass_kg)},
                       {"wheels": [2, 3], "n_per_m": r3(ANTI_ROLL * STIFFNESS * mass_kg)}],
         "drivetrain": drivetrain,
         "brakes": brakes, "seats": [seat_of], "enter_reach_m": 4.5,
         "sound": {"engine": {
             "loops": [
                 {"rpm": 700, "off_load": "assets/audio/engine-700-off.wav",
                  "on_load": "assets/audio/engine-700-on.wav"},
                 {"rpm": 1300, "off_load": "assets/audio/engine-1300-off.wav",
                  "on_load": "assets/audio/engine-1300-on.wav"},
                 {"rpm": 1900, "off_load": "assets/audio/engine-1900-off.wav",
                  "on_load": "assets/audio/engine-1900-on.wav"}],
             "starter": "assets/audio/starter.wav", "shift": "assets/audio/shift.wav",
             "position": [0.0, r3(base_m + chassis[1] * 0.5), 0.0], "start": "driver"},
             "cabin": {"lowpass_hz": 1500.0, "volume_db": -3.0},
             "tyres": [{"file": "assets/audio/tyres-gravel.wav", "surface": "gravel",
                        "full_mps": 6.0},
                       {"file": "assets/audio/tyres.wav", "full_mps": 8.0}]}},
    ]
    children = [dict(child, parent=name) for child in children]
    # `base_m` is not a component: how far the entity's base rests over the ground, for
    # whoever places the machine (`entity.add {offset_m}`).
    entity = {"name": name, "base_m": base_m, "components": components}
    return entity, children


# ---------------------------------------------------------------- parts on joints


def part(name, size, local, colour, mass_kg, joint, tool=None, children=(), com=None,
         collision=COLLISION):
    """A body of its own that a joint hangs on the machine or on another part: a box of
    `size` whose base stands at `local` in the machine's frame (-Z forward, +Y up, from the
    machine's base) when every joint is at 0. `joint` is `joint.add`'s parameters but the
    entity (`other` by name); `tool` is `tool.add`'s. `children` are boxes that ride on it
    and do not collide (`box`), in its own frame. Its collider meets the ground and not the
    machine's other parts (`MACHINE_LAYER`), unless `collision` says otherwise."""
    body = {"type": "body", "mass_kg": mass_kg}
    if com:
        body["centre_of_mass_offset_m"] = list(com)
    return {"name": name, "local": [r3(v) for v in local],
            "components": [{"type": "shape", "kind": "box", "size": [r3(v) for v in size],
                            "color": colour}, body, collision],
            "joint": joint, "tool": tool, "children": list(children)}


def hinge(other, anchor, other_anchor, limits_deg, speed_dps, torque_nm, axis=(1.0, 0.0, 0.0)):
    """A hinge driven by a hydraulic actuator (`joint.add`'s parameters): about `axis` of
    the part's own frame, `anchor` in it meeting `other_anchor` in `other`'s."""
    return {"kind": "revolute", "other": other, "anchor": [r3(v) for v in anchor],
            "other_anchor": [r3(v) for v in other_anchor], "axis": list(axis),
            "limits_deg": list(limits_deg),
            "actuator": {"speed_dps": speed_dps, "max_torque_nm": torque_nm}}


# ---------------------------------------------------------------- the dumpers

DUMPER_MASS_KG = 12_000.0
DUMPER_CAPACITY_M3 = 12.0     # what its body holds: six buckets of the excavator
DUMPER_HD_MASS_KG = 19_000.0
DUMPER_HD_CAPACITY_M3 = 20.0  # the better dumper's body
DUMPER_HD_PRICE = 2000
BODY_TIP_DEG = 50.0           # how far a dumper's body tips: past 35 the load slides out
DUMPER_BODY_Z = 1.2           # the dumper's body's middle, behind the machine's middle


def dumper(name="Dumper", mass_kg=DUMPER_MASS_KG, colour=GREEN, big=False):
    """A rigid dumper: the cab at the front over the steering axle, the body over the rear
    axle between two walls, hinged at its tail and tipped by a hydraulic ram (`tool_lift`).
    The body is a `tool` of the kind `body`: what a bucket lets go over it is its load, and
    tipped past 35 degrees the load leaves through its tail. The better dumper is longer,
    heavier and holds more."""
    if big:
        base, (front_r, rear_r, rest), track = 0.55, (0.9, 1.05, 0.55), 1.5
        z_front, z_rear, chassis, cab, bed_len, bed_w, wall_h, bed_z = (
            -2.3, 2.1, [3.0, 1.6, 7.2], [2.6, 1.9, 1.9], 4.0, 3.3, 1.1, 1.4)
        curve, inertia, brake_nm = ([[600, 700], [1200, 1300], [1800, 1350], [2200, 950]],
                                    4.0, 18000.0)
        body_kg, capacity = 2500.0, DUMPER_HD_CAPACITY_M3
    else:
        base, (front_r, rear_r, rest), track = 0.45, (0.7, 0.85, 0.5), 1.3
        z_front, z_rear, chassis, cab, bed_len, bed_w, wall_h, bed_z = (
            -2.1, 1.9, [2.6, 1.3, 6.4], [2.3, 1.75, 1.9], 3.6, 2.9, 0.9, DUMPER_BODY_Z)
        curve, inertia, brake_nm = ([[600, 620], [1200, 1150], [1800, 1180], [2200, 820]],
                                    3.2, 11500.0)
        body_kg, capacity = 1500.0, DUMPER_CAPACITY_M3
    chassis_kg = mass_kg - body_kg
    carries = mass_kg / chassis_kg
    wheels = [wheel(-track, mount(front_r, rest, base), z_front, front_r, rest, steer=True,
                   mass_kg=mass_kg, carries=carries),
              wheel(track, mount(front_r, rest, base), z_front, front_r, rest, steer=True,
                    mass_kg=mass_kg, carries=carries),
              wheel(-track, mount(rear_r, rest, base), z_rear, rear_r, rest, mass_kg=mass_kg,
                    carries=carries),
              wheel(track, mount(rear_r, rest, base), z_rear, rear_r, rest, mass_kg=mass_kg,
                    carries=carries)]
    drivetrain = diesel(curve, inertia, [2.5, 1.8, 1.35, 1.15], 9.5)
    brakes = {"torque_nm": brake_nm, "bias": 0.6, "handbrake_wheels": [2, 3]}
    top = chassis[1]
    seat_of = seat([-0.65, top, z_front], [-0.65, round(top + 1.6, 2), round(z_front - 0.2, 2)],
                   [-3.6, 0.0, 0.4], [0.0, 3.6, 13.0], 3.0)
    children = [
        box(cab, [0.0, top, z_front], colour, name=f"{name} cab"),
        box([2.0, 0.9, 0.06], [0.0, round(top + 0.9, 2), round(z_front - cab[2] / 2 - 0.03, 2)],
            GLASS),
    ]
    # The body: a floor plate that carries, hinged a little inside its tail to the chassis's
    # rear end, with its walls and its front riding on it. Its edge is its tail: the line
    # the load leaves through.
    floor = 0.25
    half = bed_len / 2.0
    tail_z = bed_z + half
    body = part(f"{name} body", [bed_w, floor, bed_len], [0.0, top, bed_z], DARK, body_kg,
                hinge(name, [0.0, 0.1, half - 0.05], [0.0, top + 0.1, tail_z - 0.05], [0.0, 60.0],
                      15.0, 60_000.0 if big else 40_000.0),
                tool={"kind": "body", "edge": [[-bed_w / 2.0, 0.1, half], [bed_w / 2.0, 0.1, half]],
                      "capacity_m3": capacity},
                children=[
                    box([0.12, wall_h, bed_len], [round(-bed_w / 2 + 0.06, 2), floor, 0.0], colour),
                    box([0.12, wall_h, bed_len], [round(bed_w / 2 - 0.06, 2), floor, 0.0], colour),
                    box([bed_w, wall_h, 0.12], [0.0, floor, round(-half + 0.06, 2)], colour)])
    entity, children = machine(name, chassis_kg, chassis, base, wheels, drivetrain, brakes,
                               28.0 if big else 30.0, seat_of, children, colour)
    entity["parts"] = [body]
    entity["controls"] = [(f"{name} body", "tool_lift")]
    return entity, children


# ---------------------------------------------------------------- the tracked machines

def tracked(name, mass_kg, colour, curve, ratios, children, camera, carries=1.0, eye_z=0.0):
    """A machine on tracks: two long boxes over four small wheels (drawn inside the tracks;
    the engine has no tracks yet) under a chassis of 2.6 by 1.1 by 4.6 m, with the driver's
    seat high on it. `children` are the boxes of its look on the chassis."""
    base, radius, rest = 0.06, 0.5, 0.3
    y = mount(radius, rest, base)
    wheels = [wheel(-1.5, y, -1.4, radius, rest, steer=True, mass_kg=mass_kg, carries=carries),
              wheel(1.5, y, -1.4, radius, rest, steer=True, mass_kg=mass_kg, carries=carries),
              wheel(-1.5, y, 1.4, radius, rest, mass_kg=mass_kg, carries=carries),
              wheel(1.5, y, 1.4, radius, rest, mass_kg=mass_kg, carries=carries)]
    drivetrain = diesel(curve, 3.5, ratios, 15.0)
    brakes = {"torque_nm": 16000.0, "bias": 0.5, "handbrake_wheels": [2, 3]}
    floor = 1.4
    seat_of = seat([-0.6, floor, eye_z + 0.2], [-0.6, round(floor + 1.6, 2), eye_z - 0.2],
                   [-3.0, 0.0, 0.4], [0.0, camera[0], camera[1]], 2.8)
    children = [
        box([0.8, 1.4, 4.6], [-1.9, 0.0, 0.0], DARK, name=f"{name} track left"),
        box([0.8, 1.4, 4.6], [1.9, 0.0, 0.0], DARK, name=f"{name} track right"),
    ] + list(children)
    return machine(name, mass_kg, [2.6, 1.1, 4.6], base, wheels, drivetrain, brakes,
                   35.0, seat_of, children, colour)


EXCAVATOR_CAPACITY_M3 = 2.0   # a bucket of the excavator
EXCAVATOR_CHASSIS_KG = 12_000.0
EXCAVATOR_PARTS_KG = {"house": 8000.0, "boom": 1000.0, "stick": 500.0, "bucket": 500.0}
# Each joint's actuator: degrees a second, newton metres.
# The boom lifts the arm and a full bucket (about 300 kN·m at full reach) with room to
# spare, and not the machine itself over its front: a bucket caught in the ground holds the
# boom back rather than tipping the excavator.
EXCAVATOR_DRIVES = {"house": (40.0, 250_000.0), "boom": (30.0, 500_000.0),
                    "stick": (35.0, 300_000.0), "bucket": (60.0, 250_000.0)}
EXCAVATOR_BUCKET = [2.0, 1.0, 1.1]   # width, height, depth of the bucket, metres
# Which of the arm's parts meet the ground ("solid") and which meet nothing ("ghost").
# The arm meets nothing: its bucket makes its own way through the ground it digs, and a
# collider of the arm caught in the soil a dig turns over (a ridge, a heap settling) is
# thrown out of it.
EXCAVATOR_ARM_COLLISION = {"boom": "ghost", "stick": "ghost", "bucket": "ghost"}
TOP = 1.1                     # the undercarriage's top over its base: the ring


def excavator():
    """An excavator on tracks: the undercarriage drives, the house turns on a slewing ring
    (`swing`), the boom rises from the house's front (`tool_lift`), the stick hangs from the
    boom's end (`arm_reach`) and the bucket from the stick's (`bucket_curl`). Each pin sits
    a little inside the end of the part it hangs from, so the boxes meet in every pose; at 0
    the arm lies straight out ahead at the height of the house's roof. The bucket's edge is
    the front of its floor: curled through the ground it digs, and tipped past 100 degrees
    it lets its load go under itself. The house carries the counterweight at its back."""
    parts_kg = sum(EXCAVATOR_PARTS_KG.values())
    carries = (EXCAVATOR_CHASSIS_KG + parts_kg) / EXCAVATOR_CHASSIS_KG
    entity, children = tracked("Excavator", EXCAVATOR_CHASSIS_KG, GREY,
                               [[600, 700], [1200, 1150], [1800, 1050], [2200, 700]],
                               [4.0, 2.2], [], (3.4, 12.5), carries=carries)
    boom_len, stick_len, bucket = 4.2, 2.1, EXCAVATOR_BUCKET
    arm = {k: GHOST if v == "ghost" else COLLISION for k, v in EXCAVATOR_ARM_COLLISION.items()}
    drive = EXCAVATOR_DRIVES
    pin_up = 1.6                               # the boom's pin over the ring
    boom_z = -(0.4 + boom_len / 2.0)           # the boom's middle: its rear end 0.4 ahead
    stick_z = boom_z - boom_len / 2.0 + 0.2 - (stick_len / 2.0 - 0.2)  # its pin at the boom's end
    tip_z = stick_z - stick_len / 2.0 + 0.2    # the bucket's pin
    house = part("Excavator house", [2.6, 1.3, 3.4], [0.0, TOP, 0.0], GREY,
                 EXCAVATOR_PARTS_KG["house"],
                 hinge("Excavator", [0.0, 0.0, 0.0], [0.0, TOP, 0.0], [-180.0, 180.0],
                       *drive["house"], axis=(0.0, 1.0, 0.0)),
                 children=[box([1.0, 1.4, 1.3], [-0.75, 1.3, -1.0], GREY, name="Excavator cab"),
                           box([0.9, 0.9, 0.06], [-0.75, 1.6, -1.67], GLASS),
                           box([2.6, 0.9, 0.6], [0.0, 0.2, 1.75], DARK,
                               name="Excavator counterweight")],
                 com=(0.0, 0.5, 1.2))
    boom = part("Excavator boom", [0.42, 0.42, boom_len], [0.0, TOP + pin_up - 0.21, boom_z],
                ORANGE, EXCAVATOR_PARTS_KG["boom"],
                hinge("Excavator house", [0.0, 0.21, boom_len / 2.0 - 0.2], [0.0, pin_up, -0.6],
                      [-70.0, 60.0], *drive["boom"]), collision=arm["boom"])
    stick = part("Excavator stick", [0.38, 0.38, stick_len], [0.0, TOP + pin_up - 0.19, stick_z],
                 ORANGE, EXCAVATOR_PARTS_KG["stick"],
                 hinge("Excavator boom", [0.0, 0.19, stick_len / 2.0 - 0.2],
                       [0.0, 0.21, -boom_len / 2.0 + 0.2], [-150.0, 60.0], *drive["stick"]),
                 collision=arm["stick"])
    bucket_part = part("Excavator bucket", bucket,
                       [0.0, TOP + pin_up - bucket[1], tip_z - bucket[2] / 2.0], DARK,
                       EXCAVATOR_PARTS_KG["bucket"],
                       hinge("Excavator stick", [0.0, bucket[1], bucket[2] / 2.0],
                             [0.0, 0.19, -stick_len / 2.0 + 0.2], [-150.0, 90.0],
                             *drive["bucket"]),
                       tool={"kind": "bucket",
                             "edge": [[-bucket[0] / 2.0, 0.0, -bucket[2] / 2.0],
                                      [bucket[0] / 2.0, 0.0, -bucket[2] / 2.0]],
                             "capacity_m3": EXCAVATOR_CAPACITY_M3},
                       collision=arm["bucket"])
    entity["parts"] = [house, boom, stick, bucket_part]
    entity["controls"] = [("Excavator house", "swing"), ("Excavator boom", "tool_lift"),
                          ("Excavator stick", "arm_reach"), ("Excavator bucket", "bucket_curl")]
    return entity, children


DOZER_CHASSIS_KG = 16_000.0
DOZER_BLADE_KG = 1500.0
BLADE = [3.6, 1.1, 0.35]      # the blade: width, height, thickness
BLADE_UP_M = 0.35             # how high the blade's edge rides over the ground at 0


def dozer():
    """A dozer on tracks with a blade at the front on a slider (`tool_lift` raises and
    lowers it): driven with the blade down, its edge cuts what lies above it and pushes it
    on as a ridge, and the ridge falls into the hollows it crosses."""
    carries = (DOZER_CHASSIS_KG + DOZER_BLADE_KG) / DOZER_CHASSIS_KG
    entity, children = tracked("Dozer", DOZER_CHASSIS_KG, YELLOW,
                               [[600, 650], [1200, 1050], [1800, 950], [2200, 650]], [4.0, 2.2],
                               [box([2.4, 1.5, 2.6], [0.0, 1.1, 0.6], YELLOW, name="Dozer house"),
                                box([0.25, 0.3, 1.6], [-1.0, 0.4, -2.6], DARK),
                                box([0.25, 0.3, 1.6], [1.0, 0.4, -2.6], DARK)],
                               (3.2, 11.5), carries=carries)
    # The blade at the chassis's front, its base (and edge) BLADE_UP_M over the machine's
    # base; the slider is upright, from -0.6 (the edge under the ground) to 0.8 m.
    front = -2.3 - 0.6 - BLADE[2] / 2.0
    blade = part("Dozer blade", BLADE, [0.0, BLADE_UP_M - 0.06, front], DARK, DOZER_BLADE_KG,
                 {"kind": "prismatic", "other": "Dozer",
                  "anchor": [0.0, 0.5, BLADE[2] / 2.0], "other_anchor": [0.0, BLADE_UP_M - 0.06 + 0.5,
                                                                    front + BLADE[2] / 2.0],
                  "axis": [0.0, 1.0, 0.0], "limits_m": [-0.6, 0.8],
                  "actuator": {"speed_mps": 0.3, "max_force_n": 300_000.0}},
                 tool={"kind": "blade", "edge": [[-BLADE[0] / 2.0, 0.0, -BLADE[2] / 2.0],
                                                 [BLADE[0] / 2.0, 0.0, -BLADE[2] / 2.0]]})
    entity["parts"] = [blade]
    entity["controls"] = [("Dozer blade", "tool_lift")]
    return entity, children


def dumper_hd():
    return dumper("Dumper HD", DUMPER_HD_MASS_KG, ORANGE, big=True)


MACHINES = {"Excavator": excavator, "Dumper": dumper, "Dumper HD": dumper_hd, "Dozer": dozer}
TOOL_OF = {"Excavator": "Excavator bucket", "Dumper": "Dumper body",
           "Dumper HD": "Dumper HD body", "Dozer": "Dozer blade"}
CAPACITY_M3 = {"Excavator": EXCAVATOR_CAPACITY_M3, "Dumper": DUMPER_CAPACITY_M3,
               "Dumper HD": DUMPER_HD_CAPACITY_M3, "Dozer": 0.0}
