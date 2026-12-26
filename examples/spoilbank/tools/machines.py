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


def tyre(mass_kg, radius, width=None, sidewall=None, pressure_kpa=TYRE_PRESSURE_KPA):
    """The tyre of a machine of `mass_kg`: its size, its pressure and the load it is made for,
    a quarter of the weight."""
    return {"load_n": mass_kg * 9.81 / 4.0, "pressure_kpa": pressure_kpa, "radius": radius,
            "width": width or r3(min(0.8 * radius, 2.0)), "sidewall": sidewall or r3(0.45 * radius)}


def squash(of):
    """How far a `tyre` gives under its load, metres: the engine's own law
    (`docs/design/vehicle-dynamics.md`, `TyreModel::stiffness_n_per_m`)."""
    tread = (1.03 - 0.4 * of["sidewall"] / of["width"]) * of["width"]
    rate = 2.75 * of["pressure_kpa"] * 1000.0 * math.sqrt(tread * 2.0 * of["radius"]) + 33_800.0
    return of["load_n"] / rate


def wheel(x, z, of, rest, base_m, steer=False, grip=OFF_HIGHWAY_GRIP, carries=1.0, stiff=1.0):
    """A wheel under a machine that rests `base_m` over the ground: where it hangs (`mount`),
    its `tyre` and its spring of the length `rest`, and `peak_friction` (1 is a road tyre on
    dry asphalt): a working machine's off-highway tyres bite more, so its first gear does not
    spin its wheels on gravel (grip there 0.6: with a road tyre's 1 the engine's pull through
    the first gear was past the grip, the wheels spun, the gearbox took their spin for speed,
    shifted up, and hunted between first and second for ever).

    The grip numbers are those of a tyre that carries its quarter of the weight: the reference
    load, and a cornering stiffness to match (`CORNERING_PER_N`). `carries` is what the springs
    hold over the chassis's own mass, as a share of it (the parts a machine's joints hang on
    it): the engine's rates are per kilogram of the chassis, so they are raised by it and the
    machine sags as much as one without parts. `stiff` raises the spring's rate by that factor
    (its damper by the factor's root, so it is damped alike): a machine on tracks hardly
    gives."""
    load_n = of["load_n"]
    return {"position": [r3(x), mount(of, rest, base_m, stiff), r3(z)], "radius_m": of["radius"],
            "suspension_m": rest, "stiffness": r3(STIFFNESS * carries * stiff),
            "damping": r3(DAMPING * carries * math.sqrt(stiff)), "drive": True, "steer": steer,
            "peak_friction": grip, "wheel_mass_kg": round(0.09 * load_n / 9.81, 1),
            "tyre_pressure_kpa": of["pressure_kpa"], "tyre_width_m": of["width"],
            "tyre_sidewall_m": of["sidewall"], "reference_load_n": round(load_n, 1),
            "cornering_stiffness_n_per_rad": round(CORNERING_PER_N * load_n, 1)}


def mount(of, rest, base_m, stiff=1.0):
    """Where a spring hangs its wheel, in the machine's frame (its y, from the base): under
    the machine's weight the spring is shorter by its sag and the `tyre` by its squash, and
    the base then rests `base_m` over the ground."""
    return r3(of["radius"] - squash(of) + rest - SAG_M / stiff - base_m)


SHIFT_UP_RPM = 2000.0    # the automatic shifts up at: under the limiter, where a diesel pulls
SHIFT_DOWN_RPM = 1000.0  # ... and down at, well over the idle: at 700 the engine bogged down
                        # to the idle in a gear before it changed, on a haul road of a twelfth
#
# The gears are tall: the first pulls under a third of the machine's weight (the engine's
# own hill test car pulls 0.43, with a road tyre's grip of 1; these tyres have 1.4, and on
# the gravel of a haul road that is 0.84). With a shorter first a wheel that spun at a start
# took the gearbox, on the wheels' speed, to the top of its box while the machine stood;
# there, launched at the clutch's slip, it never changed down again and never moved.


def diesel(curve, inertia, ratios, final_drive, braking_nm=250.0, tracks=False):
    """The drivetrain of a working diesel: a torque curve that peaks in the middle of its
    range, a heavy flywheel, a gearbox that shifts by itself (four close gears, so a shift
    drops the engine by a third at most) and a final drive with the hub reduction a slow
    machine has. All four wheels are driven."""
    if tracks:
        # The rear axle locked and the front one limited-slip. With both limited-slip, a wheel
        # an arm out to the side took the weight off spun, and on 20 degrees the machine ran
        # away from its brakes; with both locked, or the two of a side as one, it scrubs its
        # tyres through every turn and climbs its own inner wheels: with its arm out to the side
        # it went over on the haul road's bend (2026-12-25).
        axles = [{"wheels": [0, 1], "differential": {"kind": "limited_slip", "bias_ratio": 2.0}},
                 {"wheels": [2, 3], "differential": {"kind": "locked"}}]
    else:
        # Limited-slip differentials, two to one, on both axles and between them: what a
        # working machine drives with on firm ground. Locked, the front tyres (steered, on a
        # longer path) were held back by the rear axle in every turn and the loader crept at
        # a walking pace or stopped; open, the lighter axle spins on a climb (the engine's own
        # hill test locks the centre by hand, which the engine's driver never does).
        axles = [{"wheels": [left, left + 1],
                  "differential": {"kind": "limited_slip", "bias_ratio": 2.0}}
                 for left in (0, 2)]
    return {
        "engine": {"torque_curve": curve, "idle_rpm": curve[0][0], "limiter_rpm": curve[-1][0],
                   "inertia_kg_m2": inertia, "braking_nm": braking_nm},
        "clutch": {"torque_nm": 3000.0},
        "gearbox": {"ratios": ratios, "final_drive": final_drive, "mode": "automatic",
                    "shift_up_rpm": SHIFT_UP_RPM, "shift_down_rpm": SHIFT_DOWN_RPM},
        "axles": axles,
        "transfer": {"kind": "limited_slip", "bias_ratio": 2.0},
    }


# How far before the glass of its cab a driver's eyes are, metres: the cabs are solid boxes, and
# from inside one a first-person picture showed its walls (2026-12-25).
EYE_OUT_M = 0.12


def seat(position, eye, exit_at, camera_offset, camera_height):
    """The driver's seat: where the driver sits and looks from, where it gets out, and the
    camera behind the machine that turns with it and takes no look (`design/camera.md`,
    *A camera per seat*)."""
    return {"id": "driver", "role": "driver", "position": list(position), "exit": list(exit_at),
            "eye": list(eye),
            "camera": {"mode": "follow", "turn_with_entity": True,
                       "offset": list(camera_offset), "follow_height_m": camera_height}}


def machine(name, mass_kg, chassis, base_m, wheels, drivetrain, brakes, max_steer_deg, seat_of,
            children, colour, drag=1.5, stiff=1.0):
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
         "anti_roll": [{"wheels": [0, 1], "n_per_m": r3(ANTI_ROLL * STIFFNESS * stiff * mass_kg)},
                       {"wheels": [2, 3], "n_per_m": r3(ANTI_ROLL * STIFFNESS * stiff * mass_kg)}],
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


def hinge(other, anchor, other_anchor, limits_deg, speed_dps, torque_nm, accel_dps2=None,
          axis=(1.0, 0.0, 0.0)):
    """A hinge driven by a hydraulic actuator (`joint.add`'s parameters): about `axis` of
    the part's own frame, `anchor` in it meeting `other_anchor` in `other`'s. It comes up to
    its speed and stops in half a second unless `accel_dps2` says otherwise."""
    actuator = {"speed_dps": speed_dps, "max_torque_nm": torque_nm}
    if accel_dps2:
        actuator["accel_dps2"] = accel_dps2
    return {"kind": "revolute", "other": other, "anchor": [r3(v) for v in anchor],
            "other_anchor": [r3(v) for v in other_anchor], "axis": list(axis),
            "limits_deg": list(limits_deg),
            "actuator": actuator}


# ---------------------------------------------------------------- the dumpers

DUMPER_MASS_KG = 12_000.0
DUMPER_CAPACITY_M3 = 12.0     # what its body holds: eight buckets of the excavator
DUMPER_HD_MASS_KG = 19_000.0
DUMPER_HD_CAPACITY_M3 = 20.0  # the better dumper's body
DUMPER_HD_PRICE = 2000
BODY_TIP_DEG = 50.0           # how far a dumper's body tips: past 35 the load slides out
DUMPER_BODY_Z = 0.7           # the dumper's body's middle, behind the machine's middle: the
                              # load between the axles (at 1.2, over the rear one, 7.5 m3 of
                              # gravel lifted the steered front and it spun, 2026-12-21)
DUMPER_STIFF = 1.5            # a dumper's springs, for a load as heavy as itself


def dumper(name="Dumper", mass_kg=DUMPER_MASS_KG, colour=GREEN, big=False):
    """A rigid dumper: the cab at the front over the steering axle, the body over the rear
    axle between two walls, hinged at its tail and tipped by a hydraulic ram (`tool_lift`).
    The ram lifts a full body (12 m3 of gravel is 20 t about a metre and three quarters
    behind the hinge: at 40 kN m it never stirred). The body is a `tool` of the kind `body`:
    what a bucket lets go over it is its load, and tipped past 35 degrees the load leaves
    through its tail. The better dumper is longer, heavier and holds more. Its engine pulls it
    up the haul road laden (with a third less torque, 25 t of dumper and load stood still on
    the ramp out of the pit), and its brakes stop it laden (with a car's it rolled past the
    points it was driven to).
    """
    if big:
        base, (front_r, rear_r, rest), track = 0.59, (0.9, 1.05, 0.55), 1.5
        z_front, z_rear, chassis, cab, bed_len, bed_w, wall_h, bed_z = (
            -2.3, 2.1, [3.0, 1.6, 7.2], [2.6, 1.9, 1.9], 4.0, 3.3, 1.1, 0.9)
        curve, inertia, brake_nm = ([[600, 1050], [1200, 1950], [1800, 2000], [2200, 1400]],
                                    4.0, 45000.0)
        body_kg, capacity = 2500.0, DUMPER_HD_CAPACITY_M3
    else:
        base, (front_r, rear_r, rest), track = 0.5, (0.7, 0.85, 0.5), 1.3
        z_front, z_rear, chassis, cab, bed_len, bed_w, wall_h, bed_z = (
            -2.1, 1.9, [2.6, 1.3, 6.4], [2.3, 1.75, 1.9], 3.6, 2.9, 0.9, DUMPER_BODY_Z)
        curve, inertia, brake_nm = ([[600, 930], [1200, 1720], [1800, 1770], [2200, 1230]],
                                    3.2, 30000.0)
        body_kg, capacity = 1500.0, DUMPER_CAPACITY_M3
    chassis_kg = mass_kg - body_kg
    carries = mass_kg / chassis_kg
    st = DUMPER_STIFF
    front, rear = tyre(mass_kg, front_r), tyre(mass_kg, rear_r)
    of = dict(rest=rest, base_m=base, carries=carries, stiff=st)
    wheels = [wheel(-track, z_front, front, steer=True, **of),
              wheel(track, z_front, front, steer=True, **of),
              wheel(-track, z_rear, rear, **of), wheel(track, z_rear, rear, **of)]
    drivetrain = diesel(curve, inertia, [2.5, 1.8, 1.35, 1.15], 9.5)
    brakes = {"torque_nm": brake_nm, "bias": 0.6, "handbrake_wheels": [2, 3]}
    top = chassis[1]
    # The driver gets out behind the right rear wheel: out on the left, the dumper stood
    # between the driver and the excavator it walked to; out on the right, the excavator's
    # tracks stood where it would have stood.
    seat_of = seat([-0.65, top, z_front], [-0.65, round(top + 1.4, 2), round(z_front - cab[2] / 2 - EYE_OUT_M, 2)],
                   [1.6, 0.0, round(z_rear + rear_r + 2.0, 2)], [0.0, 3.6, 13.0], 3.0)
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
                      15.0, 900_000.0 if big else 500_000.0),
                tool={"kind": "body", "edge": [[-bed_w / 2.0, 0.1, half], [bed_w / 2.0, 0.1, half]],
                      "capacity_m3": capacity},
                children=[
                    box([0.12, wall_h, bed_len], [round(-bed_w / 2 + 0.06, 2), floor, 0.0], colour),
                    box([0.12, wall_h, bed_len], [round(bed_w / 2 - 0.06, 2), floor, 0.0], colour),
                    box([bed_w, wall_h, 0.12], [0.0, floor, round(-half + 0.06, 2)], colour)])
    entity, children = machine(name, chassis_kg, chassis, base, wheels, drivetrain, brakes,
                               28.0 if big else 30.0, seat_of, children, colour, stiff=st)
    entity["parts"] = [body]
    entity["controls"] = [(f"{name} body", "tool_lift")]
    return entity, children


# ---------------------------------------------------------------- the tracked machines

# A machine on tracks stands on four stiff tyres under the ends of its tracks: the engine's
# bands take no arm's swing and cannot turn on the spot with a drivetrain yet
# (`docs/design/vehicle-dynamics.md`, *Tracks*).
TRACK_GRIP = 1.4              # a track pulls 0.84 of its machine's weight on gravel (where a
                              # tyre keeps 0.6 of its grip): the 203 kN of the 24.6 t excavator
TRACK_BRAKE_NM = 25_000.0     # a track wheel's brake: the four hold what the tracks pull
TRACK_PARKING_NM = 60_000.0   # ... and its parking brake, which locks it
TRACK_HOLD_NM = 600.0         # what its engine brakes with: the travel motors of a tracked
                              # machine hold it back downhill (6.5 times 15 to the tracks:
                              # its own weight down 20 degrees); with a truck's 250 it ran
                              # away on 15 (2026-12-24)
TRACK_STIFF = 4.0             # its springs, four times a wheeled machine's (2 cm of sag)
TRACK_WHEEL_M = 0.5           # the radius of a track's wheel
TRACK_SIDEWALL_M = 0.25
TRACK_LOOK_SHOE_M = 0.8        # a track is drawn at least this wide, and as high and as long as
                              # its wheels ask: at a shoe of 0.6 and 0.4 m past the wheels'
                              # middles they stuck out of its ends, and out of its sides in a turn
TRACK_PRESSURE_KPA = 750.0    # ... and its tyre's pressure: it gives 4 cm, a track nothing.
                              # On a working tyre's 250 it gave 15, and the hull lay on the
                              # ground (2026-12-24)
SEAT_UP_M = 1.46              # the driver's eyes are a standing man's from here, over the ground
DRIVER_M = 1.85               # ... and his body stands this far under his cab's roof at most


def tracked(name, mass_kg, gross_kg, colour, base, gauge, on_ground, shoe, chassis, curve, ratios,
            children, camera, glass_z, roof):
    """A machine on tracks: `mass_kg` is its chassis's, `gross_kg` the whole machine's, `base`
    how high the hull rides over the ground, `gauge` between the middles of its tracks,
    `on_ground` how long they lie on the ground, `shoe` how wide they are and `chassis` the
    solid box they carry, metres; `glass_z` is where the front of its cab is and `roof` how
    high the box its driver sits in reaches, which hides him. Four small wheels, hidden in the
    tracks, stand under the tracks' middles at the ends of what lies on the ground, and hardly
    give: on the soft springs of a wheeled machine the excavator rolled up 40 cm on its far
    side as it swung a full bucket over the dumper (2026-12-21). `children` are the boxes of
    its look."""
    rest, side, reach = 0.3, gauge / 2.0, on_ground / 2.0
    of = dict(of=tyre(gross_kg, TRACK_WHEEL_M, shoe, TRACK_SIDEWALL_M, TRACK_PRESSURE_KPA),
              rest=rest, base_m=base, carries=gross_kg / mass_kg, stiff=TRACK_STIFF,
              grip=TRACK_GRIP)
    wheels = [wheel(-side, -reach, steer=True, **of), wheel(side, -reach, steer=True, **of),
              wheel(-side, reach, **of), wheel(side, reach, **of)]
    drivetrain = diesel(curve, 3.5, ratios, 15.0, TRACK_HOLD_NM, tracks=True)
    # Parked, the tracks hold all round: with the handbrake on the rear pair alone and brakes
    # that could not lock a wheel under 13 t, the excavator turned on the ground under the
    # swings of its house, four degrees a bucket, until its arm met the dumper it loaded.
    brakes = {"torque_nm": TRACK_BRAKE_NM, "bias": 0.5, "handbrake_wheels": [0, 1, 2, 3],
              "handbrake_torque_nm": TRACK_PARKING_NM}
    floor = r3(SEAT_UP_M - base)
    under = r3(min(floor, roof - DRIVER_M))
    seat_of = seat([-0.6, under, 0.2], [-0.6, r3(floor + 1.6), r3(glass_z - EYE_OUT_M)],
                   [-3.0, 0.0, 0.4], [0.0, camera[0], camera[1]], 2.8)
    track = [max(shoe, TRACK_LOOK_SHOE_M), 2.0 * TRACK_WHEEL_M,
             r3(on_ground + 2.0 * TRACK_WHEEL_M + 0.1)]
    children = [box(track, [-side, r3(-base), 0.0], DARK, name=f"{name} track left"),
                box(track, [side, r3(-base), 0.0], DARK, name=f"{name} track right"),
                ] + list(children)
    return machine(name, mass_kg, chassis, base, wheels, drivetrain, brakes,
                   35.0, seat_of, children, colour, stiff=TRACK_STIFF)


EXCAVATOR_CAPACITY_M3 = 1.3   # a bucket of the excavator: 2.2 t of gravel at its reach
# The excavator is a machine of 24.6 t with a boom of 5.7 m and a stick of 2.9: its measures
# and its parts' weights are a maker's (README.md, *Where the machines' numbers come from*).
# The house is what the whole weighs without the undercarriage and the arm, and carries a
# counterweight of 5.4 t: its centre lies as far back as the loads the maker lifts over the
# side ask for (5.8 t at 7.5 m tips it).
EXCAVATOR_CHASSIS_KG = 7550.0
EXCAVATOR_PARTS_KG = {"house": 12_540.0, "boom": 2350.0, "stick": 1200.0, "bucket": 960.0}
EXCAVATOR_HOUSE_BACK_M = 1.8
EXCAVATOR_CLEARANCE_M = 0.47
EXCAVATOR_GAUGE_M = 2.38
EXCAVATOR_ON_GROUND_M = 3.65
EXCAVATOR_SHOE_M = 0.6
# Each joint's actuator: degrees a second, newton metres and, where it is not up to its speed
# in half a second, degrees a second squared.
# The boom lifts the arm and a full bucket (about 500 kN·m at full reach) with room to
# spare, and not the machine itself over its front: a bucket caught in the ground holds the
# boom back rather than tipping the excavator. It starts and stops softly, as a cushioned
# ram does: stopped within half a second, a full bucket on its way down over the side asked
# 200 kN·m more of a machine that has 130 to spare there, and threw it over (2026-12-24).
# The house turns with the torque a maker gives, less than its tracks' grip resists: at 250
# kN·m every swing of a full bucket turned the whole machine a few degrees on the ground.
EXCAVATOR_DRIVES = {"house": (40.0, 82_000.0), "boom": (20.0, 650_000.0, 15.0),
                    "stick": (35.0, 450_000.0), "bucket": (60.0, 250_000.0)}
EXCAVATOR_BUCKET = [2.0, 1.0, 1.1]   # width, height, depth of the bucket, metres
# The boom and the stick, metres: a 20 t machine's. At 4.2 and 2.1 the arm reached 6.5 m at
# most, and a dumper that came back to be loaded a metre further off than it first stood had
# its body out of reach: the buckets fell beside it (2026-12-22).
EXCAVATOR_BOOM_M = 5.7
EXCAVATOR_STICK_M = 2.9
# The boom's pin over the ring and ahead of it, metres; each pin sits this far inside the
# end of the part it hangs from.
EXCAVATOR_PIN_UP_M = 1.6
# How far the boom rises, degrees: a real one's 70 and more. At 60 the aim sent a full
# bucket's boom to 57, and the arm driven at its stop threw the machine (2026-12-22).
EXCAVATOR_BOOM_UP_DEG = 75.0
EXCAVATOR_PIN_AHEAD_M = 0.6
EXCAVATOR_PIN_INSET_M = 0.2
# Which of the arm's parts meet the ground ("solid") and which meet nothing ("ghost").
# The arm meets nothing: its bucket makes its own way through the ground it digs, and a
# collider of the arm caught in the soil a dig turns over (a ridge, a heap settling) is
# thrown out of it.
EXCAVATOR_ARM_COLLISION = {"boom": "ghost", "stick": "ghost", "bucket": "ghost"}
TOP = 0.63                    # the undercarriage's top over its base: the ring


def excavator():
    """An excavator on tracks: the undercarriage drives, the house turns on a slewing ring
    (`swing`), the boom rises from the house's front (`tool_lift`), the stick hangs from the
    boom's end (`arm_reach`) and the bucket from the stick's (`bucket_curl`). Each pin sits
    a little inside the end of the part it hangs from, so the boxes meet in every pose; at 0
    the arm lies straight out ahead at the height of the house's roof. The bucket's edge is
    the front of its floor: curled through the ground it digs, and tipped past 100 degrees
    it lets its load go under itself. The house carries the counterweight at its back."""
    parts_kg = sum(EXCAVATOR_PARTS_KG.values())
    # Two speeds of travel, 4.4 and 5.7 km/h at the engine's limit.
    entity, children = tracked(
        "Excavator", EXCAVATOR_CHASSIS_KG, EXCAVATOR_CHASSIS_KG + parts_kg, GREY,
        EXCAVATOR_CLEARANCE_M, EXCAVATOR_GAUGE_M, EXCAVATOR_ON_GROUND_M, EXCAVATOR_SHOE_M,
        [2.88, TOP, 4.45],
        [[600, 700], [1200, 1150], [1800, 1050], [2200, 700]], [6.3, 4.84], [], (3.4, 12.5), glass_z=-1.7, roof=TOP + 1.3)
    boom_len, stick_len, bucket = EXCAVATOR_BOOM_M, EXCAVATOR_STICK_M, EXCAVATOR_BUCKET
    arm = {k: GHOST if v == "ghost" else COLLISION for k, v in EXCAVATOR_ARM_COLLISION.items()}
    drive = EXCAVATOR_DRIVES
    pin_up = EXCAVATOR_PIN_UP_M                # the boom's pin over the ring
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
                 com=(0.0, 0.0, EXCAVATOR_HOUSE_BACK_M))
    boom = part("Excavator boom", [0.42, 0.42, boom_len], [0.0, TOP + pin_up - 0.21, boom_z],
                ORANGE, EXCAVATOR_PARTS_KG["boom"],
                hinge("Excavator house", [0.0, 0.21, boom_len / 2.0 - 0.2], [0.0, pin_up, -EXCAVATOR_PIN_AHEAD_M],
                      [-70.0, EXCAVATOR_BOOM_UP_DEG], *drive["boom"]), collision=arm["boom"])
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


# The dozer is a machine of 22.7 t with a straight blade: a maker's too (README.md).
DOZER_CHASSIS_KG = 19_900.0
DOZER_BLADE_KG = 2800.0       # with its push arms
DOZER_CLEARANCE_M = 0.36
DOZER_GAUGE_M = 2.08
DOZER_ON_GROUND_M = 2.96
DOZER_SHOE_M = 0.76
BLADE = [3.6, 1.1, 0.35]      # the blade: width, height, thickness
BLADE_UP_M = 0.35             # how high the blade's edge rides over the ground at 0
BLADE_AHEAD_M = 3.075         # the blade's middle ahead of the machine's


def dozer():
    """A dozer on tracks with a blade at the front on a slider (`tool_lift` raises and
    lowers it): driven with the blade down, its edge cuts what lies above it and pushes it
    on as a ridge, and the ridge falls into the hollows it crosses."""
    # Three speeds, 3.6, 6.5 and 11.7 km/h at the engine's limit.
    top = 0.8
    entity, children = tracked(
        "Dozer", DOZER_CHASSIS_KG, DOZER_CHASSIS_KG + DOZER_BLADE_KG, YELLOW, DOZER_CLEARANCE_M,
        DOZER_GAUGE_M, DOZER_ON_GROUND_M, DOZER_SHOE_M,
        [2.74, top, 3.8],
        [[600, 650], [1200, 1050], [1800, 950], [2200, 650]], [7.67, 4.26, 2.36],
        [box([2.4, 1.9, 2.6], [0.0, top, 0.6], YELLOW, name="Dozer house"),
         box([0.25, 0.3, 1.6], [-1.0, 0.1, -2.6], DARK),
         box([0.25, 0.3, 1.6], [1.0, 0.1, -2.6], DARK)], (3.2, 11.5), glass_z=-0.7, roof=top + 1.9)
    # The blade at the chassis's front; the slider is upright, from -0.6 (the edge under the
    # ground) to 0.8 m.
    up, back = r3(BLADE_UP_M - DOZER_CLEARANCE_M), BLADE[2] / 2.0
    blade = part("Dozer blade", BLADE, [0.0, up, -BLADE_AHEAD_M], DARK, DOZER_BLADE_KG,
                 {"kind": "prismatic", "other": "Dozer",
                  "anchor": [0.0, 0.5, back], "other_anchor": [0.0, r3(up + 0.5),
                                                               r3(back - BLADE_AHEAD_M)],
                  "axis": [0.0, 1.0, 0.0], "limits_m": [-0.6, 0.8],
                  "actuator": {"speed_mps": 0.3, "max_force_n": 300_000.0}},
                 tool={"kind": "blade", "edge": [[-BLADE[0] / 2.0, 0.0, -back],
                                                 [BLADE[0] / 2.0, 0.0, -back]]})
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
