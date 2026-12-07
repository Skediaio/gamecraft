# Code attribution

Where code and methods in this repository come from. GameCraft is MIT; nothing here is copied
from closed software. Papers and articles are cited for the published method; the code is written
here unless the licence column says otherwise. A change that ports code adds its row in the same
change.

## From VisionCraft (MIT, <https://github.com/Skediaio/visioncraft>)

| Where | Origin | Licence |
|---|---|---|
| root `Cargo.toml` | `visioncraft-render` and `visioncraft-flora` as git dependencies, pinned to one release tag | MIT |
| `AGENTS.md`, `docs/` | The rules and the shape of the documents follow VisionCraft's `AGENTS.md` | MIT |
| `crates/gamecraft-engine/src/spec.rs` | Ported from `crates/visioncraft-core/src/spec.rs` (command specs, parameter checks, nearest name) and the params notation of `crates/visioncraft-automation/src/docs.rs` | MIT |
| `crates/gamecraft-automation/src/{lib,lines,fields,docs,rpc,mcp,host,commands}.rs`, `src/files.rs` | Ported from the files of the same names in `crates/visioncraft-automation/src/` (which come in part from 3DCraft's `craft3d-automation`, MIT); `files.rs` from `Access::resolve` in `host.rs`; the tests `protocol.rs`, `mcp.rs`, `docs.rs` likewise | MIT |
| `docs/control-protocol.md`, `docs/agent.md` | The shape of VisionCraft's documents of the same names | MIT |
| `crates/gamecraft-sim/src/perception.rs` | Mist and rain extinction (`mist_extinction`, `rain_extinction`) from `crates/visioncraft-render/src/atmosphere.rs`, so enemies see what the picture shows | MIT |
| `crates/gamecraft-render/src/light.rs` (`lamp_ev`) | The lamp term of `auto_ev` in `apps/visioncraft/src/studio.rs` | MIT |
| `crates/gamecraft-render/src/blit.rs`, `renderer.rs` (live path) | Follows `Renderer::render`, `resize`, `set_quality` of `crates/visioncraft-render/src/lib.rs`; the blit stands in for VisionCraft's hand-over of its output to egui | MIT |
| `apps/gamecraft/index.html` | The WebGPU check, the error card and its help texts and the lost-device hook of `apps/visioncraft/index.html` | MIT |
| `apps/gamecraft/browser-smoke/smoke.mjs` | Adapted from `apps/visioncraft/browser-smoke/smoke.mjs`, with its Chromium flags | MIT |
| `crates/gamecraft-render/src/light.rs` | `auto_ev`, `MIST_EV`, `NIGHT_SKY_LUX`, the natural look's grade and `haze_extinction` from `apps/visioncraft/src/studio.rs`; `daylight_lux` and `usno_atmos` (after USNO Circular 171) from `crates/visioncraft-core/src/sun.rs` | MIT |
| `crates/gamecraft-render/src/renderer.rs` | `plant_material_desc` from `apps/visioncraft/src/scene.rs`; plant parts as meshes following `apps/visioncraft/src/plants.rs` | MIT |
| `crates/gamecraft-render/src/model.rs` | Ported from `apps/visioncraft/src/gltf_load.rs` (the node walk, the merge per material, normals made when missing, the winding flipped under mirroring, the material fields), with the accessor checks, external files, occlusion and samplers added | MIT |
| `crates/gamecraft-render/src/renderer.rs` (`model_material`) | Ported from `model_material` of `apps/visioncraft/src/library.rs` (glass, cut-out and blended materials), with the normal scale, the occlusion map and the emissive unit added | MIT |
| `crates/gamecraft-project/src/assets.rs` | The licence record (licence, author, source, title, changes) follows the records of `tools/visioncraft-assets/` | MIT |
| `crates/gamecraft-render/src/culling.rs` | The count of what the models drew follows the renderer's own rule in `crates/visioncraft-render/src/{lod,lib}.rs` (one level per cell of 8 m by the distance to the cell's box; the box against the clip planes by its centre and extents), so that the numbers match what it draws | MIT |
| `crates/gamecraft-engine/src/session.rs` | Modelled on `crates/visioncraft-core/src/session.rs` (registry, checks before the handler, snapshot undo, transactions) | MIT |
| `crates/gamecraft-render/src/keyframes.rs` | Ported from `crates/visioncraft-core/src/keyframes.rs` (glTF node keyframes: channels, STEP/LINEAR/CUBICSPLINE sampling, the parent chain into model space); `playback.rs` follows its `playback.rs` (plays and flashes started at a time on the clock, their caps) | MIT |

## From 3DCraft (MIT, <https://github.com/johancoppens/3dcraft>)

| Where | Origin | Licence |
|---|---|---|
| `AGENTS.md` | The golden rules (never crash, everything is a command, determinism, tests as the gate, platform not applications) follow 3DCraft's `AGENTS.md` | MIT |
| root `Cargo.toml`, `clippy.toml` | The never-crash clippy lints and the list of disallowed platform maths functions follow 3DCraft's | MIT |

## Libraries used as they are

| Where | Origin | Licence |
|---|---|---|
| root `Cargo.toml`, `crates/gamecraft-sim/src/physics.rs` | `rapier3d-f64` 0.36.1 (with `parry3d-f64`), a dependency pinned exactly and kept behind the physics adapter; nothing of it is ported or copied (`docs/design/physics.md`) | Apache-2.0 |
| root `Cargo.toml`, `crates/gamecraft-engine/src/expr.rs` | `rhai` 1.27.0 (with `rhai_codegen`), the language of the expressions of triggers: a dependency pinned exactly, built without its default features and kept behind the facade, which registers GameCraft's own portable maths instead of Rhai's; nothing of it is ported or copied (`docs/design/scenarios.md`, *Expressions*); it brings `smartstring` 1.0.1, the one dependency under the MPL-2.0 (`deny.toml`'s single licence exception) | MIT OR Apache-2.0 |
| `tools/characters/base_body.py` | [Anny](https://github.com/naver/anny) 0.6.2, a Python package the script imports to build the base body's rest mesh and rig on the CPU; installed only as `anny[examples]` (never `anny[smpl]`, never the `smplx` topology, which are non-commercial); nothing of its code is copied | Apache-2.0 |
| `tools/ballistics/reference.py` | [py-ballisticcalc](https://github.com/o-murphy/py-ballisticcalc) 3.1.1, a Python package the script runs (pinned in the script's header and installed by uv in the script's own environment) to compute the reference flights below; nothing of its code is copied. It is not a dependency of the workspace: nothing in `Cargo.toml`, `Cargo.lock` or `deny.toml` names it, so its licence is outside what `cargo deny` checks (`tools/ballistics/README.md`) | LGPL-3.0 |
| `xtask/src/appimage.rs` (the AppImage of a release) | The type 2 runtime of AppImage/type2-runtime, release 20251108, starts `gamecraft-<tag>-x86_64.AppImage`: downloaded when the AppImage is packed, checked against the sha256 pinned there, and shipped with its licence in the AppImage's `usr/share/licenses/type2-runtime`. appimagetool 1.9.1 packs the file and is not part of it | MIT |

## Assets made from others' data

| Where | Origin | Licence |
|---|---|---|
| `examples/characters/base-body.glb` | Generated by `tools/characters/base_body.py` from the MakeHuman base mesh, rig and phenotype targets that Anny ships in `anny/data/mpfb2` (adapted from [MPFB2](https://github.com/makehumancommunity/mpfb2), the MakeHuman community); the joints renamed to the canonical humanoid skeleton (`docs/design/skeleton.md`), split into body regions, sockets and stance clips added | CC0-1.0 |
| `examples/skyllop/project/assets/fonts/aileron-{regular,bold}.ttf` | Aileron by Sora Sagano (dotcolon.net), the font of the Skyllop example's interface (`docs/design/ui.md`, *Fonts*): regular for the body, bold for the titles, the files as the author distributes them (fontain.org); unmodified, each with its licence record | CC0-1.0 |

## Published methods

| Where | Method | Source |
|---|---|---|
| `crates/gamecraft-math/src/rng.rs` | SplitMix64 | G. Steele, D. Lea, C. Flood, "Fast Splittable Pseudorandom Number Generators", OOPSLA 2014; constants as in S. Vigna's public-domain `splitmix64.c` |
| `crates/gamecraft-math/src/hash.rs` | FNV-1a, 64 bit | G. Fowler, L. C. Noll, K.-P. Vo, "The FNV Non-Cryptographic Hash Algorithm" (IETF draft), public domain |
| `crates/gamecraft-math/src/noise.rs` | Value noise with a quintic fade, fractal sum | K. Perlin, "Improving Noise", SIGGRAPH 2002 (the fade curve); written here |
| `crates/gamecraft-world/src/environment.rs` | Solar declination, hour angle, elevation and azimuth | P. I. Cooper, "The absorption of radiation in solar stills", Solar Energy 1969 (the declination formula); standard spherical astronomy |
| `crates/gamecraft-world/src/sky.rs` (`solar`) | The sun of a date: geometric mean longitude and anomaly, the equation of the centre, apparent longitude, declination with the corrected obliquity, the equation of time, the hour angle from true solar time | NOAA Global Monitoring Laboratory, *General Solar Position Calculations* (the `NOAA_Solar_Calculations` sheet, gml.noaa.gov); the formulae and constants as published, the code written here (`docs/design/clock.md`) |
| `crates/gamecraft-world/src/sky.rs` (`lunar`, `simple_sun`, `kepler`) | The moon: a lunar orbit from mean elements at 1980 January 0.0 with the evection, the annual equation, a correction term, the equation of the centre, the variation and the corrected node; the phase from the elongation; in the shape of `phase()` of John Walker's `moontool.c` 2.5, its constants included | P. Duffett-Smith, *Practical Astronomy with your Calculator*, 2nd ed., Cambridge University Press 1981; `moontool.c` is public domain (<https://www.fourmilab.ch/moontool/>); the code written here |
| `crates/gamecraft-world/src/sky.rs` (`gmst_deg`, `obliquity_deg`) | Mean sidereal time and the obliquity of the ecliptic | J. Meeus, *Astronomical Algorithms*, 2nd ed., Willmann-Bell 1998, 12.4 and 22.2 |
| `crates/gamecraft-world/src/sky.rs` (`days_from_civil`, `civil_from_days`) | Days from a proleptic Gregorian date and back | H. Hinnant, *Date algorithms* (`days_from_civil`, `civil_from_days`), public domain; `chrono` has them too |
| `crates/gamecraft-world/src/tests/clock.rs` | Reference azimuths and elevations of the sun and the moon over a desert site (33.35 N, 43.78 E) and Brussels, the moon's illuminated fraction and the sun-moon-earth angle, and the mean sidereal time of Meeus's example 12.a | JPL Horizons (<https://ssd.jpl.nasa.gov/api/horizons.api>), solar system model DE441, queried 2026-11-30, airless apparent places; the numbers and the query are in `docs/design/clock.md` | Published data |
| `crates/gamecraft-sim/src/ballistics.rs` | The G7 standard drag function (Mach number to drag coefficient, 84 points), a published reference table of the US Army Ballistic Research Laboratory; the values as tabulated in py-ballisticcalc's `drag_tables.py` (<https://github.com/o-murphy/py-ballisticcalc>). Only the standard's numbers are used; no code | Published standard data |
| `crates/gamecraft-sim/src/ballistics.rs` | International Standard Atmosphere: barometric formula, lapse rate 6.5 K/km, speed of sound | ISO 2533 |
| `crates/gamecraft-sim/tests/ballistics.rs` | Reference trajectory (.308, 168 gr, G7 BC 0.223, 2750 ft/s, standard atmosphere): numbers from py-ballisticcalc's `tests/test_trajectory.py` (`test_path_g7`), which its authors checked against JBM Ballistics; the test compares within stated tolerances | Published data |
| `tools/ballistics/reference.py`, `crates/gamecraft-sim/tests/fixtures/ballistics_rounds.json` | Reference flights of six service rounds (the drop below the bore line, the time of flight, the speed and the drift in a crosswind every 100 m to 1000 m, and the path of a sight zeroed at 100 m), computed by the script with py-ballisticcalc 3.1.1: its RK4 engine at an eighth of its default step, its `TableG7`, the ICAO standard atmosphere. `crates/gamecraft-sim/tests/ballistics_rounds.rs` compares the engine's flight within stated tolerances. Only the numbers the library computed are committed | Published data |
| `crates/gamecraft-sim/src/ballistics.rs` | Wind speed over height: the logarithmic wind profile with a roughness length | Textbook boundary-layer meteorology |
| `crates/gamecraft-project/src/palette.rs` | Colour-blindness simulation matrices for protanopia, deuteranopia and tritanopia, severity 1.0, linear RGB | G. M. Machado, M. M. Oliveira, L. A. F. Fernandes, "A Physiologically-based Model for Simulation of Color Vision Deficiency", IEEE TVCG 15(6), 2009; the matrices as published, no code | Published data |
| `crates/gamecraft-project/src/locale.rs` | Plural categories per language | Unicode CLDR plural rules (`cldr.unicode.org/index/plural-rules`), the rules restated here for the languages the engine meets; the message syntax is a subset of ICU MessageFormat | Published standard |
| `crates/gamecraft-project/src/palette.rs` | Relative luminance and the contrast ratio | W3C, *Web Content Accessibility Guidelines (WCAG) 2.x*, the relative luminance definition of sRGB | Published standard |
| `crates/gamecraft-nav` | Voxelise, erode by a distance field, regions, polygons per tile, A\* over polygons and string pulling: the pipeline of Recast and Detour (M. Mononen, zlib); the funnel (the visibility walk of D.-T. Lee and F. P. Preparata, 1984; D. Haines and J. Amanatides, 1988). Written here in integers from the published descriptions; no code ported | Published methods |
| `crates/gamecraft-math/src/utm.rs` | The transverse Mercator projection of WGS 84: Krueger's series in the third flattening to the sixth order (the conformal latitude through the isometric latitude, the Gauss-Schreiber coordinates, the alpha series, the radius A of equation 14), with UTM's zones, false easting and false northing | C. F. F. Karney, "Transverse Mercator with an accuracy of a few nanometers", arXiv:1002.1417 (2011), equations 7-11, 13, 14 and 35, written here from the paper; the test points are what GeographicLib's GeoConvert 2.5.2 gives for them (geographiclib.sourceforge.io), to a nanometre | Published method |
| `crates/gamecraft-world/src/surface.rs` | The friction multiplier and the rolling resistance of the surfaces every world has (asphalt, concrete, gravel, grass, mud, sand, snow, ice): orders of magnitude after T. D. Gillespie, *Fundamentals of Vehicle Dynamics*, 1992, chapter 4, and J. Y. Wong, *Theory of Ground Vehicles*, fourth edition, 2008, chapter 3, as collected in `docs/design/vehicle-dynamics-research.md`. Numbers read from the published tables; no code copied | Published figures |
| `crates/gamecraft-project/src/geodata` | Convex hull by Andrew's monotone chain, the smallest rectangle around a polygon by Toussaint's rotating calipers, outlines thinned by Douglas and Peucker's rule, multipolygon rings joined at shared ends, and the width of a road by its OpenStreetMap class | A. M. Andrew, "Another efficient algorithm for convex hulls in two dimensions", Information Processing Letters 9(5), 1979; G. T. Toussaint, "Solving geometric problems with the rotating calipers", IEEE MELECON 1983; D. H. Douglas and T. K. Peucker, "Algorithms for the reduction of the number of points required to represent a digitized line or its caricature", Cartographica 10(2), 1973; the OpenStreetMap wiki on `highway` and on multipolygons (wiki.openstreetmap.org). Written here from the published descriptions; no code ported | Published methods |
| `crates/gamecraft-sim/src/vehicle_dynamics.rs` | The tyre force from slip: the Magic Formula (the sine curve of `B C D` with a curvature term in its argument, a shape factor `C`, a peak factor `B` and a stiffness factor `D` solved from a slope and a peak at a load), the combined slip of the friction ellipse and the relaxation length of a first-order lag over distance rolled. E. Bakker, L. Nyborg and H. B. Pacejka, *Tyre modelling for use in vehicle dynamics studies*, SAE 870421, 1987; H. B. Pacejka, *Tire and Vehicle Dynamics*, third edition, 2012, chapter 4. Written here from the published equations; no code or coefficients copied | Published method |
