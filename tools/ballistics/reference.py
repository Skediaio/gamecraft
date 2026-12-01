# /// script
# requires-python = ">=3.12"
# dependencies = ["py-ballisticcalc==3.1.1"]
# ///
"""Reference trajectories of service rounds, computed with py-ballisticcalc.

Writes ``crates/gamecraft-sim/tests/fixtures/ballistics_rounds.json``: for six rounds the
flight of a point mass under the G7 drag function, in the ICAO standard atmosphere at sea
level, as [py-ballisticcalc](https://github.com/o-murphy/py-ballisticcalc) (LGPL-3.0)
computes it. ``crates/gamecraft-sim/tests/ballistics_rounds.rs`` flies the same shots with
the engine's own substep and must land within stated tolerances of every row.

py-ballisticcalc is a tool run here, when the fixture is made; it is not a dependency of
anything in the workspace, and nothing in the engine, the tests or CI runs this script or
imports the library (``ATTRIBUTION.md``). The version is pinned in the script header, so
the same script gives the same file on every run.

Run it with [uv](https://docs.astral.sh/uv/) from anywhere:

    uv run tools/ballistics/reference.py [--out PATH]

# What is computed

For each round, with the library's default RK4 engine at an eighth of its default step
(0.3125 ms instead of 2.5 ms: the library holds the drag coefficient for a whole step, so
its error falls with the step; ``library.step_check`` in the fixture says by how much the
default step, and half this step, move the rows):

- the bore is raised by the elevation that makes the shot cross the line of departure's
  starting height again at 100 m (a zero at 100 m for a sight 0 m over the bore); the
  library solves it and the angle is written into the fixture;
- still air, rows every 100 m from 100 to 1000 m: the drop below the extended bore line
  (positive down), the time of flight and the speed;
- a second run with a full-value crosswind of 5 m/s from the shooter's left: the drift to
  the right at the same ranges.

For the first round (the 5.56 mm M855) also the zero of a real sight: the bore 6.5 cm
under the sight line, zeroed at 100 m, with the path over the sight line from 25 to 300 m.

# The conditions

- Atmosphere: the ICAO standard at sea level, 15 C, 1013.25 hPa, 0 % humidity (dry air: the
  library has no switch for humidity, and 0 % is its standard; the density and the speed of
  sound it derives are written into the fixture).
- Drag: the library's ``TableG7`` (the same 84 points as the engine's ``G7``), interpolated
  by the library with a shape-preserving cubic spline where the engine interpolates
  linearly.
- Off: spin drift (no barrel twist and no bullet length are given), Coriolis (no latitude)
  and the powder temperature sensitivity of the muzzle velocity. The library adds nothing
  else.
- Gravity 32.17405 ft/s2 (9.80665 m/s2); the engine uses 9.81.
"""

from __future__ import annotations

import argparse
import json
import math
import sys
from pathlib import Path

from py_ballisticcalc import (
    Ammo,
    Atmo,
    Calculator,
    DragModel,
    Shot,
    TableG7,
    Unit,
    Weapon,
    Wind,
)
from py_ballisticcalc.conditions import Atmo as AtmoType
from py_ballisticcalc.shot import Shot as ShotType
from py_ballisticcalc.trajectory_data import HitResult

REPOSITORY = Path(__file__).resolve().parents[2]
DEFAULT_OUT = REPOSITORY / "crates" / "gamecraft-sim" / "tests" / "fixtures" / "ballistics_rounds.json"

LIBRARY_NAME = "py-ballisticcalc"
LIBRARY_URL = "https://github.com/o-murphy/py-ballisticcalc"
LIBRARY_LICENCE = "LGPL-3.0"
ENGINE = "RK4IntegrationEngine"
DEFAULT_STEP_S = 0.0025
STEP_MULTIPLIER = 0.125

ZERO_M = 100.0
FIRST_RANGE_M = 100.0
LAST_RANGE_M = 1000.0
RANGE_STEP_M = 100.0
CROSSWIND_MPS = 5.0
# 90 degrees: from the shooter's left towards the right (the library's convention).
CROSSWIND_FROM_DEG = 90.0

# The zero of a real sight, solved and listed for the first round of `ROUNDS`.
SIGHT_ROUND = "m855"
SIGHT_HEIGHT_M = 0.065
SIGHT_ZERO_M = 100.0
SIGHT_PATH_RANGES_M = [25.0, 50.0, 75.0, 100.0, 150.0, 200.0, 250.0, 300.0]

# G7 ballistic coefficient in lb/in2 to the engine's kg/m2 form, as a launcher carries it:
# 703.0696 kg/m2 per lb/in2 times 4 over pi (895.18), rounded to 0.1 as the ammo cards do.
KG_M2_PER_LB_IN2 = 703.0696 * 4.0 / math.pi

CARDS = "The verified ammo cards of the ballistics research (2026-11)"
LAPUA_GB528 = (
    "Lapua's product page for the GB528 bullet: BC G1 0.736, BC G7 0.368 "
    "(https://www.lapua.com/product/338-cal-scenar-bullet-gb528-194-g-300-gr-otm/, "
    "read 2026-12-01)"
)

# The rounds, in the order of the fixture. Muzzle velocity, mass, G7 ballistic coefficient
# in lb/in2 and diameter are the cards' values (a research document of the military pack, not
# of this repository); its notes say which weapon's barrel the velocity belongs to.
ROUNDS: list[dict] = [
    {
        "id": "m855",
        "name": "5.56x45mm M855 (SS109)",
        "fired_from": "M4A1 (368 mm barrel)",
        "muzzle_velocity_mps": 880.0,
        "mass_kg": 0.004,
        "diameter_mm": 5.7,
        "g7_bc_lb_in2": 0.151,
        "bc_source": CARDS + ": US Army BRL measurement, G7 form factor 1.172",
    },
    {
        "id": "m80",
        "name": "7.62x51mm M80",
        "fired_from": "M240L (630 mm barrel)",
        "muzzle_velocity_mps": 853.0,
        "mass_kg": 0.0095,
        "diameter_mm": 7.82,
        "g7_bc_lb_in2": 0.200,
        "bc_source": CARDS + ": BRL measurement, G7 form factor 1.105; a second source says 0.209",
    },
    {
        "id": "57n231",
        "name": "7.62x39mm 57-N-231 (M43 PS)",
        "fired_from": "AKM (415 mm barrel)",
        "muzzle_velocity_mps": 715.0,
        "mass_kg": 0.0079,
        "diameter_mm": 7.92,
        "g7_bc_lb_in2": 0.138,
        "bc_source": CARDS + ": M1943 pattern, G7 0.138; the sources range 0.138 to 0.152",
    },
    {
        "id": "7n6",
        "name": "5.45x39mm 7N6",
        "fired_from": "AK-74 (415 mm barrel)",
        "muzzle_velocity_mps": 880.0,
        "mass_kg": 0.00343,
        "diameter_mm": 5.6,
        "g7_bc_lb_in2": 0.168,
        "bc_source": CARDS + ": BRL measurement, G7 form factor 0.929",
    },
    {
        "id": "338lm_300",
        "name": ".338 Lapua Magnum 300 gr Scenar",
        "fired_from": "TRG-42 (690 mm test barrel)",
        "muzzle_velocity_mps": 847.0,
        "mass_kg": 0.01944,
        "diameter_mm": 8.6,
        # The cards derive 0.377 from Lapua's G1 0.736; Lapua publishes the G7 value itself.
        "g7_bc_lb_in2": 0.368,
        "bc_source": LAPUA_GB528,
    },
    {
        "id": "m118lr",
        "name": "7.62x51mm M118LR",
        "fired_from": "a 24 in test barrel (610 mm)",
        "muzzle_velocity_mps": 792.0,
        "mass_kg": 0.0113,
        "diameter_mm": 7.82,
        "g7_bc_lb_in2": 0.243,
        "bc_source": CARDS + ": published",
    },
]


def library_version() -> str:
    import importlib.metadata

    return importlib.metadata.version("py_ballisticcalc")


def atmosphere() -> AtmoType:
    """The ICAO standard atmosphere at sea level, dry."""
    return Atmo.icao(altitude=Unit.Meter(0.0), humidity=0.0)


def calculator(step_multiplier: float) -> Calculator:
    return Calculator(config={"cStepMultiplier": step_multiplier})


def make_shot(round_: dict, atmo: AtmoType, sight_height_m: float, wind_mps: float | None) -> ShotType:
    weapon = Weapon(sight_height=Unit.Meter(sight_height_m))
    ammo = Ammo(DragModel(round_["g7_bc_lb_in2"], TableG7), Unit.MPS(round_["muzzle_velocity_mps"]))
    winds = None
    if wind_mps is not None:
        winds = [Wind(velocity=Unit.MPS(wind_mps), direction_from=Unit.Degree(CROSSWIND_FROM_DEG))]
    return Shot(weapon=weapon, ammo=ammo, atmo=atmo, winds=winds)


def solve_zero(calc: Calculator, shot: ShotType, zero_m: float) -> float:
    """The bore elevation in degrees that crosses the sight line at `zero_m`."""
    elevation = calc.set_weapon_zero(shot, Unit.Meter(zero_m))
    degrees = elevation >> Unit.Degree
    # Checked against a bisection of the library's own trajectory: the root is unique.
    low, high = 0.0, degrees * 2.0 + 0.5
    for _ in range(200):
        mid = 0.5 * (low + high)
        shot.barrel_elevation = Unit.Degree(mid)
        height = calc.fire(shot, Unit.Meter(zero_m), Unit.Meter(zero_m))[-1].height >> Unit.Meter
        if height < 0.0:
            low = mid
        else:
            high = mid
    bisection = 0.5 * (low + high)
    # The bisection moved `relative_angle`; the shot fires at the solved zero again.
    shot.relative_angle = Unit.Degree(0.0)
    if abs(bisection - degrees) > 1e-6:
        raise SystemExit(f"zero: solver {degrees} deg, bisection {bisection} deg")
    return degrees


def rows_of(result: HitResult, elevation_deg: float) -> list[dict]:
    """The rows at the ranges of the fixture, from a trajectory fired at `elevation_deg`."""
    slope = math.tan(math.radians(elevation_deg))
    rows = []
    for point in result:
        flag = int(point.flag)
        range_m = point.distance >> Unit.Meter
        if not flag & 8 or range_m < FIRST_RANGE_M - 1e-6:  # 8 is TrajFlag.RANGE
            continue
        range_m = round(range_m, 6)
        rows.append(
            {
                "range_m": range_m,
                "height_m": point.height >> Unit.Meter,
                "drop_m": range_m * slope - (point.height >> Unit.Meter),
                "time_s": point.time,
                "speed_mps": point.velocity >> Unit.MPS,
                "drift_m": point.windage >> Unit.Meter,
            }
        )
    return rows


def rounded(rows: list[dict], keys: dict[str, int]) -> list[dict]:
    return [{key: round(row[key], digits) + 0.0 for key, digits in keys.items()} for row in rows]


ROW_DIGITS = {"range_m": 3, "drop_m": 6, "time_s": 7, "speed_mps": 4}
WIND_ROW_DIGITS = {"range_m": 3, "drift_m": 6}


def largest_change(fine: list[dict], coarse: list[dict], keys: list[str]) -> dict[str, float]:
    """The largest relative change per key between two sets of rows (0 for a zero reference)."""
    worst = dict.fromkeys(keys, 0.0)
    for a, b in zip(fine, coarse, strict=True):
        for key in keys:
            scale = abs(a[key])
            change = abs(a[key] - b[key]) / scale if scale > 1e-9 else abs(a[key] - b[key])
            worst[key] = max(worst[key], change)
    return {key: round(value, 8) for key, value in worst.items()}


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--out", type=Path, default=DEFAULT_OUT, help="the fixture to write")
    args = parser.parse_args()

    version = library_version()
    atmo = atmosphere()
    fine = calculator(STEP_MULTIPLIER)
    # The same shots at the library's default step and at half this step: how much the step matters.
    others = {
        "default_step_vs_this_step": calculator(1.0),
        "half_step_vs_this_step": calculator(STEP_MULTIPLIER / 2),
    }
    step_checks = {name: dict.fromkeys(["drop_m", "time_s", "speed_mps", "drift_m"], 0.0) for name in others}

    rounds_out = []
    for round_ in ROUNDS:
        shot = make_shot(round_, atmo, sight_height_m=0.0, wind_mps=None)
        elevation_deg = solve_zero(fine, shot, ZERO_M)
        windy_shot = make_shot(round_, atmo, sight_height_m=0.0, wind_mps=CROSSWIND_MPS)
        windy_shot.weapon.zero_elevation = Unit.Degree(elevation_deg)
        ranges = [FIRST_RANGE_M + i * RANGE_STEP_M for i in range(int(LAST_RANGE_M / RANGE_STEP_M))]
        still = rows_of(fine.fire(shot, Unit.Meter(LAST_RANGE_M), Unit.Meter(RANGE_STEP_M)), elevation_deg)
        windy = rows_of(
            fine.fire(windy_shot, Unit.Meter(LAST_RANGE_M), Unit.Meter(RANGE_STEP_M)), elevation_deg
        )
        for rows in (still, windy):
            if [row["range_m"] for row in rows] != ranges:
                raise SystemExit(f"{round_['id']}: rows at {[row['range_m'] for row in rows]}")
        for name, other in others.items():
            for shot_other, reference_rows in ((shot, still), (windy_shot, windy)):
                other_rows = rows_of(
                    other.fire(shot_other, Unit.Meter(LAST_RANGE_M), Unit.Meter(RANGE_STEP_M)), elevation_deg
                )
                for key, value in largest_change(reference_rows, other_rows, list(step_checks[name])).items():
                    step_checks[name][key] = max(step_checks[name][key], value)

        rounds_out.append(
            {
                "id": round_["id"],
                "name": round_["name"],
                "fired_from": round_["fired_from"],
                "muzzle_velocity_mps": round_["muzzle_velocity_mps"],
                "mass_kg": round_["mass_kg"],
                "diameter_mm": round_["diameter_mm"],
                "g7_bc_lb_in2": round_["g7_bc_lb_in2"],
                "ballistic_coefficient_kg_m2": round(round_["g7_bc_lb_in2"] * KG_M2_PER_LB_IN2, 1),
                "bc_source": round_["bc_source"],
                "bore_elevation_deg": round(elevation_deg, 9),
                "rows": rounded(still, ROW_DIGITS),
                "crosswind_rows": rounded(windy, WIND_ROW_DIGITS),
            }
        )

    # The zero of a real sight: the bore under the sight line, crossing it at 100 m.
    sight_round = next(round_ for round_ in ROUNDS if round_["id"] == SIGHT_ROUND)
    sight_shot = make_shot(sight_round, atmo, sight_height_m=SIGHT_HEIGHT_M, wind_mps=None)
    sight_elevation_deg = solve_zero(fine, sight_shot, SIGHT_ZERO_M)
    path = fine.fire(sight_shot, Unit.Meter(SIGHT_PATH_RANGES_M[-1]), Unit.Meter(25.0))
    path_rows = []
    for point in path:
        range_m = round(point.distance >> Unit.Meter, 6)
        if range_m in SIGHT_PATH_RANGES_M:
            path_rows.append({"range_m": range_m, "height_m": round(point.height >> Unit.Meter, 6) + 0.0})
    if [row["range_m"] for row in path_rows] != SIGHT_PATH_RANGES_M:
        raise SystemExit(f"sight path rows at {[row['range_m'] for row in path_rows]}")

    fixture = {
        "made_by": "tools/ballistics/reference.py",
        "library": {
            "name": LIBRARY_NAME,
            "version": version,
            "licence": LIBRARY_LICENCE,
            "url": LIBRARY_URL,
            "engine": ENGINE,
            "time_step_s": DEFAULT_STEP_S * STEP_MULTIPLIER,
            "default_time_step_s": DEFAULT_STEP_S,
            "step_check": {
                "note": (
                    "largest change of every row (relative; metres for a value that is zero) "
                    "between this step and the step named: the library holds the drag "
                    "coefficient for a whole step, so its rows move with the step"
                ),
                **step_checks,
            },
        },
        "conditions": {
            "atmosphere": "ICAO standard at sea level: 15 C, 1013.25 hPa, 0 % humidity (dry air)",
            "pressure_hpa": atmo.pressure >> Unit.hPa,
            "temperature_c": atmo.temperature >> Unit.Celsius,
            "air_density_kg_m3": round(atmo.density_metric, 6),
            "speed_of_sound_mps": round(atmo.mach >> Unit.MPS, 5),
            "gravity_mps2": 32.17405 * 0.3048,
            "drag_model": "G7: the library's TableG7 (84 points), interpolated with a cubic spline",
            "ballistic_coefficient": (
                "g7_bc_lb_in2 is the library's form; ballistic_coefficient_kg_m2 is the engine's "
                "launcher form, g7_bc_lb_in2 x 895.18 rounded to 0.1"
            ),
            "sight_height_m": 0.0,
            "zero_m": ZERO_M,
            "first_range_m": FIRST_RANGE_M,
            "last_range_m": LAST_RANGE_M,
            "range_step_m": RANGE_STEP_M,
            "drop": "metres below the extended bore line at the horizontal range, positive down",
            "crosswind": {
                "speed_mps": CROSSWIND_MPS,
                "direction_from_deg": CROSSWIND_FROM_DEG,
                "note": "full value, from the shooter's left, so the drift is to the right (positive)",
            },
            "off": [
                "spin drift: no barrel twist and no bullet length are given",
                "Coriolis: no latitude is given",
                "powder temperature sensitivity of the muzzle velocity",
            ],
        },
        "rounds": rounds_out,
        "sight_zero": {
            "round": SIGHT_ROUND,
            "sight_height_m": SIGHT_HEIGHT_M,
            "zero_m": SIGHT_ZERO_M,
            "elevation_deg": round(sight_elevation_deg, 9),
            "path": path_rows,
            "note": "the path over the sight line (metres, positive above it) by horizontal range",
        },
    }

    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(json.dumps(fixture, indent=1) + "\n", encoding="utf-8")
    print(f"wrote {args.out} with {LIBRARY_NAME} {version}")
    print(f"air: {fixture['conditions']['air_density_kg_m3']} kg/m3, "
          f"{fixture['conditions']['speed_of_sound_mps']} m/s; step check {step_checks}")
    for round_ in rounds_out:
        print(f"\n{round_['name']}: {round_['muzzle_velocity_mps']} m/s, G7 {round_['g7_bc_lb_in2']}, "
              f"bore {round_['bore_elevation_deg']:.6f} deg")
        print("  range   drop m    time s   speed m/s   drift m")
        for row, wind_row in zip(round_["rows"], round_["crosswind_rows"], strict=True):
            print(f"  {row['range_m']:5.0f}  {row['drop_m']:7.3f}  {row['time_s']:7.4f}  "
                  f"{row['speed_mps']:9.2f}  {wind_row['drift_m']:8.3f}")
    print(f"\nsight zero ({SIGHT_ROUND}, sight {SIGHT_HEIGHT_M} m, zero {SIGHT_ZERO_M} m): "
          f"{fixture['sight_zero']['elevation_deg']:.6f} deg")
    for row in path_rows:
        print(f"  {row['range_m']:5.0f} m: {row['height_m']:+.4f} m over the sight line")
    return 0


if __name__ == "__main__":
    sys.exit(main())
