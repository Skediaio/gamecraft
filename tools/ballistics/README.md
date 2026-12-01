# Ballistics

Scripts that make the engine's own reference data. Nothing here runs in the engine, in its
tests or in CI; the output is committed under `crates/`.

| File | What it is |
|---|---|
| `reference.py` | Makes `crates/gamecraft-sim/tests/fixtures/ballistics_rounds.json`: the flight of six service rounds (5.56 mm M855, 7.62x51 M80 and M118LR, 7.62x39 57-N-231, 5.45 mm 7N6, .338 Lapua Magnum) as the open solver py-ballisticcalc computes it: the drop below the bore line, the time of flight and the speed every 100 m to 1000 m, the drift in a 5 m/s crosswind, and the zero of a sight 6.5 cm over the bore at 100 m. `crates/gamecraft-sim/tests/ballistics_rounds.rs` flies the same shots with the simulation's own substep and must land within stated tolerances of every row (`docs/design/ballistics.md`, *Projectiles*). |

The script is not run by anything in the repository: change the engine's flight and the test
tells you against the committed numbers; change the rounds or the conditions and run the
script again, then commit the fixture and the test's result together.

## Build it again

With [uv](https://docs.astral.sh/uv/), from anywhere in the repository:

```sh
uv run tools/ballistics/reference.py
```

The script pins `py-ballisticcalc==3.1.1` in its header (a PEP 723 script), so uv installs
that version in the script's own environment; the same version gives the same file on every
run. It prints the table it wrote. `--out PATH` writes elsewhere.

The rounds' data (mass, muzzle velocity, G7 ballistic coefficient, diameter) is in the script,
with the source of every ballistic coefficient; the .338 Lapua Magnum's is Lapua's published
value for the GB528 bullet. The engine's form of the coefficient, kg/m2, is the lb/in2 value
times 895.18, rounded to 0.1 as a launcher carries it.

## Licences

[py-ballisticcalc](https://github.com/o-murphy/py-ballisticcalc) is LGPL-3.0 (Dmytro
Yaroshenko, David Bookstaber). It is used here as a tool, when the fixture is made: it is not a
dependency of the workspace, nothing of `Cargo.toml`, `Cargo.lock` or `deny.toml` names it, no
code of it is in this repository, and only the numbers it computed are committed
(`ATTRIBUTION.md`).
