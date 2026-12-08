"""The ground of the Ridgeback Run course: the parameters of its `terrain.set`."""

SEED = 12


def terrain():
    """Rolling country: 12 m hills about 170 m across over a basin 12 m deep in the middle
    (the ford and its mud), slopes of 5 degrees on average and 16 at the steepest (measured
    with tools/ground.py): a climb a car takes in third, meadows between, and hollows that
    hold water and mud. Seed 12 of the engine's noise puts the basin at the centre of the
    world, a broad ridge east of it and a wood's hill south-west."""
    return {"kind": "noise", "size_m": 480, "cell_m": 2.0, "seed": SEED, "relief_m": 34.0,
            "feature_m": 170.0, "octaves": 3, "roughness": 0.4, "material": "grass"}
