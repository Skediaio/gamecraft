"""The Ridgeback, the car of the Ridgeback Run example: its components as the generator and the
tools hand them to `entity.add` (design/physics.md, *Vehicles* and *Seats*; the numbers are
tools/make_car.py's for what the picture shows)."""

import make_car

MASS_KG = 1350.0
# The tyres at 150 kPa, a gravel pressure: the tyre is a second spring of air, and a softer
# one takes the bumps of the hollow's descent and keeps its patch on the ground (190 kPa
# until 2026-12-10).
TYRE_PRESSURE_KPA = 150.0
# The body the physics gives the car: a box on the floor of the cabin, as wide as the track
# inside the wheels and as long as the wheelbase and its overhangs. Its centre (0.43 m up) is
# the centre of mass: 0.75 m over the ground when the car rests.
BODY = [1.7, 0.86, 3.6]


def wheel(x, z, steer=False):
    return {"position": [x, make_car.MOUNT_Y, z], "radius_m": make_car.WHEEL_RADIUS,
            "suspension_m": make_car.SPRING, "drive": True, "steer": steer,
            "tyre_pressure_kpa": TYRE_PRESSURE_KPA, "tyre_width_m": make_car.WHEEL_WIDTH,
            "tyre_sidewall_m": 0.17, "wheel_mass_kg": 38.0, "travel_m": 0.34, "bump_stop_m": 0.1,
            "spring_n_per_m": 52000.0, "bump_n_s_per_m": 6500.0, "rebound_n_s_per_m": 8000.0}


def wheels():
    return [wheel(-0.85, -1.35, steer=True), wheel(0.85, -1.35, steer=True),
            wheel(-0.85, 1.35), wheel(0.85, 1.35)]


DRIVETRAIN = {
    "engine": {"torque_curve": [[900, 150], [2000, 250], [3500, 265], [5000, 215], [6200, 150]],
               "braking_nm": 60.0, "inertia_kg_m2": 0.25},
    "clutch": {"torque_nm": 450.0},
    "gearbox": {"ratios": [3.9, 2.4, 1.7, 1.25, 1.0], "final_drive": 4.1, "mode": "automatic"},
    "axles": [{"wheels": [0, 1], "differential": {"kind": "limited_slip", "bias_ratio": 2.0}},
              {"wheels": [2, 3], "differential": {"kind": "limited_slip", "bias_ratio": 2.0,
                                                  "lockable": True}}],
    "transfer": {"kind": "locked"},
}
# The brakes: 2400 N·m on the wheels, 0.86 of it in front. The differentials are locked, so
# in a corner the rear tyres give what they have left to the turn; braked as well (a bias of
# 0.6 until 2026-12-10), they let go under a stop that dives as it should, and the car spun
# in the braking turn into the hollow. With the front doing the stopping the front locks
# first and the car runs wide, which a driver catches.
BRAKES = {"torque_nm": 2400.0, "bias": 0.86, "handbrake_wheels": [2, 3]}
# The seat's camera is the one the document gives for the car (tools/course.py): behind the
# car, turning with it, and it takes no look, so the mouse does not steer the view.
SEAT_CAMERA = {"mode": "follow", "turn_with_entity": True, "offset": [0.0, 2.0, 8.0],
               "follow_height_m": 0.8}


def seat():
    """The driver's seat, where the model's `socket_seat_driver` is."""
    return {"id": "driver", "role": "driver", "position": [-0.35, 0.25, 0.10],
            "exit": [-2.4, 0.0, 0.10], "camera": dict(SEAT_CAMERA)}


def vehicle():
    return {"type": "vehicle", "wheels": wheels(), "max_steer_deg": 36.0, "drag": 1.3,
            "rolling_resistance": 0.02, "drivetrain": DRIVETRAIN, "brakes": BRAKES,
            "seats": [seat()]}


def components():
    """The components of the car's entity: its body (the shape is what the physics collides
    with, and the only thing a world without the pack has), its model and its vehicle."""
    return [{"type": "shape", "kind": "box", "size": list(BODY), "color": [0.78, 0.30, 0.12],
             "visible": False},
            {"type": "body", "mass_kg": MASS_KG},
            {"type": "model", "asset": "models/ridgeback.glb", "collider": "none"},
            vehicle()]
