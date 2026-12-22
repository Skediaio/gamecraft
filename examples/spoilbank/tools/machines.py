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

The excavator and the dozer are drivable placeholders: a seat, a camera and an engine, but
no working tool until the hydraulics step lands (Spoilbank step 2); their tools are boxes
that do not move.
"""

import math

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


def wheel(x, y, z, radius, rest, steer=False, grip=OFF_HIGHWAY_GRIP, mass_kg=None):
    """A wheel: where it hangs, its tyre's size and spring, and `peak_friction` (1 is a road
    tyre on dry asphalt): a working machine's off-highway tyres bite more, so the loader's
    first gear does not spin its wheels on gravel (grip there 0.6: with a road tyre's 1 the
    engine's pull through the first gear was past the grip, the wheels spun, the gearbox
    took their spin for speed, shifted up, and hunted between first and second for ever).

    With `mass_kg` (the machine's) the wheel gets a tyre and the grip numbers of one that
    carries its quarter of the weight: the reference load, and a cornering stiffness to
    match (`CORNERING_PER_N`)."""
    out = {"position": [r3(x), r3(y), r3(z)], "radius_m": radius, "suspension_m": rest,
           "stiffness": STIFFNESS, "damping": DAMPING, "drive": True, "steer": steer,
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


LOADER_MASS_KG = 14_000.0     # a wheel loader with its bucket
LOADER_BASE_M = 0.42          # the loader's base rests this far over the ground
LOADER_CAPACITY_M3 = 3.0      # a bucket of the loader


def loader():
    """A wheel loader: four big wheels, the cab at the back over the engine, lift arms
    reaching forward to a bucket at the front. 3 m3 a bucket."""
    base, radius, rest, track = LOADER_BASE_M, 0.75, 0.5, 1.45
    y = mount(radius, rest, base)
    wheels = [wheel(-track, y, -1.55, radius, rest, steer=True, mass_kg=LOADER_MASS_KG),
              wheel(track, y, -1.55, radius, rest, steer=True, mass_kg=LOADER_MASS_KG),
              wheel(-track, y, 1.55, radius, rest, mass_kg=LOADER_MASS_KG),
              wheel(track, y, 1.55, radius, rest, mass_kg=LOADER_MASS_KG)]
    drivetrain = diesel([[600, 520], [1000, 980], [1400, 1060], [1800, 1000], [2200, 740]],
                        3.0, [2.7, 1.95, 1.45, 1.1], 9.0)
    brakes = {"torque_nm": 13000.0, "bias": 0.55, "handbrake_wheels": [2, 3]}
    floor = 1.5
    seat_of = seat([-0.45, floor, 1.25], [-0.45, 3.1, 1.05], [-3.3, 0.0, 0.6],
                   [0.0, 3.2, 11.5], 2.6)
    # The lift arms, from the cab's front (high) down and forward to the bucket: 3.7 m
    # forward, 1.4 m down. Their base is the cab's front, the top of the chassis.
    arm_pitch = -math.degrees(math.atan2(1.4, 3.7))
    arm_len = math.hypot(3.7, 1.4)
    children = [
        box([2.2, 0.5, 1.2], [0.0, floor, 2.2], YELLOW, name="Loader hood"),
        box([2.0, 0.12, 2.0], [0.0, floor + 1.85, 1.25], YELLOW, name="Loader roof"),
        box([0.1, 1.85, 0.1], [-0.95, floor, 0.3], DARK),
        box([0.1, 1.85, 0.1], [0.95, floor, 0.3], DARK),
        box([0.1, 1.85, 0.1], [-0.95, floor, 2.2], DARK),
        box([0.1, 1.85, 0.1], [0.95, floor, 2.2], DARK),
        box([1.9, 1.1, 0.06], [0.0, floor + 0.6, 0.32], GLASS, name="Loader window"),
        box([0.26, 0.32, arm_len], [-0.95, floor + 0.9, 0.3], YELLOW, pitch_deg=arm_pitch,
            name="Loader arm left"),
        box([0.26, 0.32, arm_len], [0.95, floor + 0.9, 0.3], YELLOW, pitch_deg=arm_pitch,
            name="Loader arm right"),
        box([2.7, 1.25, 1.25], [0.0, 0.55, -3.75], DARK, name="Loader bucket"),
        # the load: a heap of gravel in the bucket, hidden while the bucket is empty
        box([2.4, 0.6, 1.0], [0.0, 1.5, -3.7], GRAVEL, name="Loader load", visible=False),
    ]
    # The steering lock is 28 degrees, less than a loader's wheels give: the engine's driver
    # steers at full lock from a standstill, and at 40 the front tyres scrubbed against each
    # other so much that the machine would not start on a slope.
    return machine("Loader", LOADER_MASS_KG, [2.4, 1.5, 5.6], base, wheels, drivetrain, brakes,
                   28.0, seat_of, children, YELLOW)


# ---------------------------------------------------------------- the dumpers

DUMPER_MASS_KG = 12_000.0
DUMPER_CAPACITY_M3 = 10.0     # a bed of gravel
DUMPER_HD_MASS_KG = 19_000.0
DUMPER_HD_CAPACITY_M3 = 16.0  # the better dumper's bed
DUMPER_HD_PRICE = 2000


def dumper(name="Dumper", mass_kg=DUMPER_MASS_KG, colour=GREEN, big=False):
    """A rigid dumper: the cab at the front over the steering axle, a wide bed over the
    rear axle between two walls. The better dumper is longer, heavier and faster."""
    if big:
        base, (front_r, rear_r, rest), track = 0.55, (0.9, 1.05, 0.55), 1.5
        z_front, z_rear, chassis, cab, bed_len, bed_w, wall_h, bed_z = (
            -2.3, 2.1, [3.0, 1.6, 7.2], [2.6, 1.9, 1.9], 4.0, 3.3, 1.1, 1.4)
        curve, inertia, brake_nm = ([[600, 700], [1200, 1300], [1800, 1350], [2200, 950]],
                                    4.0, 18000.0)
    else:
        base, (front_r, rear_r, rest), track = 0.45, (0.7, 0.85, 0.5), 1.3
        z_front, z_rear, chassis, cab, bed_len, bed_w, wall_h, bed_z = (
            -2.1, 1.9, [2.6, 1.3, 6.4], [2.3, 1.75, 1.9], 3.6, 2.9, 0.9, 1.2)
        curve, inertia, brake_nm = ([[600, 620], [1200, 1150], [1800, 1180], [2200, 820]],
                                    3.2, 11500.0)
    wheels = [wheel(-track, mount(front_r, rest, base), z_front, front_r, rest, steer=True,
                   mass_kg=mass_kg),
              wheel(track, mount(front_r, rest, base), z_front, front_r, rest, steer=True,
                    mass_kg=mass_kg),
              wheel(-track, mount(rear_r, rest, base), z_rear, rear_r, rest, mass_kg=mass_kg),
              wheel(track, mount(rear_r, rest, base), z_rear, rear_r, rest, mass_kg=mass_kg)]
    drivetrain = diesel(curve, inertia, [2.5, 1.8, 1.35, 1.15], 9.5)
    brakes = {"torque_nm": brake_nm, "bias": 0.6, "handbrake_wheels": [2, 3]}
    top = chassis[1]
    seat_of = seat([-0.65, top, z_front], [-0.65, round(top + 1.6, 2), round(z_front - 0.2, 2)],
                   [-3.6, 0.0, 0.4], [0.0, 3.6, 13.0], 3.0)
    children = [
        box(cab, [0.0, top, z_front], colour, name=f"{name} cab"),
        box([2.0, 0.9, 0.06], [0.0, round(top + 0.9, 2), round(z_front - cab[2] / 2 - 0.03, 2)],
            GLASS),
        box([bed_w, 0.25, bed_len], [0.0, top, bed_z], DARK, name=f"{name} bed"),
        box([0.12, wall_h, bed_len], [round(-bed_w / 2 + 0.06, 2), round(top + 0.25, 2), bed_z],
            colour),
        box([0.12, wall_h, bed_len], [round(bed_w / 2 - 0.06, 2), round(top + 0.25, 2), bed_z],
            colour),
        box([bed_w, wall_h, 0.12], [0.0, round(top + 0.25, 2), round(bed_z - bed_len / 2, 2)],
            colour),
        # the load: a heap of gravel in the bed, hidden while the bed is empty
        box([round(bed_w - 0.3, 2), 0.8, round(bed_len - 0.3, 2)], [0.0, round(top + 0.25, 2), bed_z],
            GRAVEL, name=f"{name} load", visible=False),
    ]
    return machine(name, mass_kg, chassis, base, wheels, drivetrain, brakes,
                   28.0 if big else 30.0, seat_of, children, colour)


# ---------------------------------------------------------------- the placeholders

def tracked(name, mass_kg, colour, house, curve, ratios, extra, camera):
    """A machine on tracks: two long boxes over four small wheels (drawn inside the
    tracks), a house on top with the driver's seat. `house` is `[width, height, length, z]`
    of the house in the machine's frame; `extra` the boxes of its tool."""
    base, radius, rest = 0.06, 0.5, 0.3
    y = mount(radius, rest, base)
    wheels = [wheel(-1.5, y, -1.4, radius, rest, steer=True, mass_kg=mass_kg),
              wheel(1.5, y, -1.4, radius, rest, steer=True, mass_kg=mass_kg),
              wheel(-1.5, y, 1.4, radius, rest, mass_kg=mass_kg),
              wheel(1.5, y, 1.4, radius, rest, mass_kg=mass_kg)]
    drivetrain = diesel(curve, 3.5, ratios, 15.0)
    brakes = {"torque_nm": 16000.0, "bias": 0.5, "handbrake_wheels": [2, 3]}
    house_w, house_h, house_len, house_z = house
    floor = 1.4
    seat_of = seat([-0.6, floor, round(house_z + 0.2, 2)],
                   [-0.6, round(floor + 1.6, 2), round(house_z - 0.2, 2)],
                   [-3.0, 0.0, 0.4], [0.0, camera[0], camera[1]], 2.8)
    children = [
        box([0.8, 1.4, 4.6], [-1.9, 0.0, 0.0], DARK, name=f"{name} track left"),
        box([0.8, 1.4, 4.6], [1.9, 0.0, 0.0], DARK, name=f"{name} track right"),
        box([house_w, house_h, house_len], [0.0, floor, house_z], colour, name=f"{name} house"),
    ] + list(extra)
    return machine(name, mass_kg, [2.6, 1.1, 4.6], base, wheels, drivetrain, brakes,
                   35.0, seat_of, children, colour)


def excavator():
    """A tracked excavator: the house, a boom rising forward and a stick hanging from it
    with a bucket. The boom is a placeholder: it does not move (hydraulics, step 2)."""
    boom_len, stick_len = math.hypot(3.0, 2.1), math.hypot(1.2, 2.2)
    top = 1.4 + 1.8
    extra = [
        box([0.5, 0.5, boom_len], [0.5, top, -1.3], ORANGE,
            pitch_deg=round(math.degrees(math.atan2(2.1, 3.0)), 2), name="Excavator boom"),
        box([0.4, 0.4, stick_len], [0.5, round(top + 2.1, 2), -4.3], ORANGE,
            pitch_deg=round(-math.degrees(math.atan2(2.2, 1.2)), 2), name="Excavator stick"),
        box([1.0, 0.9, 1.0], [0.5, 2.2, -6.0], DARK, name="Excavator bucket"),
    ]
    return tracked("Excavator", 20_000.0, GREY, (2.6, 1.8, 3.2, 0.3),
                   [[600, 700], [1200, 1150], [1800, 1050], [2200, 700]], [4.0, 2.2], extra,
                   (3.4, 12.5))


def dozer():
    """A tracked dozer with a blade at the front. The blade is a placeholder: it does not
    move (hydraulics, step 2); the bucket key levels the pad in its place."""
    extra = [box([3.6, 1.1, 0.35], [0.0, 0.15, -2.95], DARK, name="Dozer blade")]
    return tracked("Dozer", 16_000.0, YELLOW, (2.4, 1.5, 2.6, 0.6),
                   [[600, 650], [1200, 1050], [1800, 950], [2200, 650]], [4.0, 2.2], extra,
                   (3.2, 11.5))


def dumper_hd():
    return dumper("Dumper HD", DUMPER_HD_MASS_KG, ORANGE, big=True)


MACHINES = {"Loader": loader, "Dumper": dumper, "Dumper HD": dumper_hd,
            "Excavator": excavator, "Dozer": dozer}
CAPACITY_M3 = {"Loader": LOADER_CAPACITY_M3, "Dumper": DUMPER_CAPACITY_M3,
               "Dumper HD": DUMPER_HD_CAPACITY_M3, "Excavator": 0.0, "Dozer": 0.0}
