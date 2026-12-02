# The held weapon

What a character carries, seen from its own eyes: in the first person the weapon mounted on
the character's model is drawn relative to the eye, at the hip by default and aimed down its
sights while the aim is on (a click of the aim button toggles it), focused while the button is
held past the click, and kept out of the walls and off the ground. Status: built 2026-11-28
(roadmap M10, pulled forward by a play test: the rifle sat right in front of the eye, never
turned with the look, and could not be held at the hip nor aimed); kept out of what is in
front of the eye on 2026-11-29, from the owner's play test (*Out of the walls and off the
ground*); the focus on 2026-12-01, from a play test (*Focus*). Decisions in `decisions.md`
(*A first-person view holds what the character carries relative to the eye*; *One button, a
click and a hold*, 2026-12-01).

## The recipe

In the first person the window and `view.render` leave the followed character's own body out
(as before, `gamecraft_automation::hidden_body`), and from now on draw everything mounted on
its `model` component (the rifle on its `rifle` socket, and what is mounted on the rifle)
relative to the eye. Other characters and the third person are unchanged: there an attachment
follows the body. A character whose model has nothing mounted on it carries nothing in the
picture (a rifle baked into the body's mesh leaves the picture with the body).

**What a model declares** in the `extras.gamecraft` of a node of its glTF file:

```json
{"name": "receiver", "extras": {"gamecraft": {"hold": {
  "hip_m": [0.14, -0.2, -0.2], "hip_deg": [0, 2, 4], "eye_relief_m": 0.2, "sight": "rear_sight"}}}}
```

| Field | Means | Default |
|---|---|---|
| `hip_m` | where the model's origin sits at the hip, metres in the view's axes (+X right, +Y up, -Z forward: the glTF axes) | `[0.14, -0.2, -0.2]`: 14 cm right, 20 cm below, 20 cm ahead of the eye |
| `hip_deg` | its turn there, `[pitch, yaw, roll]` about the view's X, Y and Z, applied as yaw, then pitch, then roll; up, to the left and with the top to the left are positive | `[0, 2, 4]`: level, the muzzle converging 2 degrees, the top tilted 4 degrees towards the eye |
| `eye_relief_m` | aimed, how far the eye is behind the sight point | `0.2`: twice the near plane of a view through the eyes (0.1 m), so the rear of a sight up to 10 cm deep stays in the picture |
| `sight` | the name of the node whose origin is the model's sight point | none: the default sight line |
| `focus_zoom` | while the aim button is held past a click (*Focus*), the share of the view's field of view that is left, 0.3 to 1.0 (1: no zoom): at the hip, and through the model's own sights when no optic is mounted | `FOCUS_ZOOM_DEFAULT` 0.67: an estimate, to be matched by a play test |
| `focus_steady` | then, the share of the weapon's sway that is left, 0 to 1 | `1.0`: no change |

The first node of the scene that declares a `hold` (in the file's order) is read. A field that
is broken is a warning of the model (`asset.list`'s `warnings`) naming it, and keeps its
default; a key that is not known is said too. A `focus_zoom` or `focus_steady` out of its range,
or not a number, is refused the same way: said, and the default is used. An optic declares the
same two in its reticle (`attachments.md`, *A reticle*: `extras.gamecraft.reticle`), and
through that optic they are the optic's.

**The sight line** a weapon is aimed on, in the weapon's own axes: through the sight point,
along the model's forward (-Z). The sight point is:

1. the centre of the lens of the first optic mounted on the weapon (anywhere below it, in the
   file's order) that has one: the centre of the first of its reticles that can be drawn, the
   origin of its node carrying `extras.gamecraft.reticle` (*Attachments*, *A reticle*). A
   reticle that cannot be drawn is no lens, and its warning is the only message;
2. else the weapon's declared `sight` node;
3. else its origin raised by **0.07 m** (`DEFAULT_SIGHT_M`): the bore with a stated height,
   where the iron sights of most rifles meet the eye.

The weapon is the first model mounted on the character's own model, in the order of the file;
all that is mounted on the character is drawn on the same frame. The host measures all of this
with the sockets (`gamecraft_project::inspect`, `World::set_model_holds`): derived data, in no
file of a world, in no state hash. `asset.list` says of a model its `held` (`hold` and
`lens_m`, or null for each); its `lens_m` is the `position` of the first of its `reticles`, so
there is one reader of the lens node (2026-11-29: until then the hold's reader took the lens
from any node with a `reticle` object, and the two disagreed on a model with several reticles
or one that cannot be drawn).

## Where it is drawn

The view's frame has the glTF axes at the eye: +X right, +Y up, -Z forward, the axes a weapon
model has when nothing turns it. The weapon's frame is
(`gamecraft_render::held::root_frame`):

1. the view's frame, turned by the lag of the look (below);
2. then the weapon's origin between its hip pose (a translation by `hip_m`) and its aimed pose
   (a translation that puts the sight point on the view's axis, the eye relief in front of the
   eye), by the aim's share. A body that lies rests the weapon higher: the hip pose's height
   gives way to the sight's, so that the sight line is level with the eye, by the share the
   body lies (below);
3. then the bob (below), a shift in the view's axes, and what keeps the weapon out of a solid
   in front of the eye, a draw-back towards the eye (below);
4. then the weapon's own turn between `hip_deg` and nothing (the sight line is the model's
   forward), by the aim's share, along the arc, and what is left of the way into a solid: a
   turn up about the weapon's origin (below). The whole of it is lifted off the ground under
   the muzzle when the body lies (below), straight up in the world.

What is mounted on the weapon is drawn on its own sockets as before, on that frame. A shot's
kick moves the whole weapon (2 degrees up, 5 cm back, the spring of *Animation*), and its
moving parts are not kicked again while it is held. Its muzzle flash shows at the weapon's
`muzzle` socket (the last one along what is mounted on the muzzles), else at the front of its
box; with neither known, the first person shows no quad at all and the light alone. Seen from
behind, the eye a few tens of centimetres from the muzzle, that quad is small: it spans what
the engine's 0.35 m quad spans at `FLASH_HELD_DISTANCE_M` 4 m (5 degrees), as every other
flash looks from there, and it is depth-tested like anything else, so the weapon's own body
hides what of it lies behind the receiver (2026-11-29, from a play test: the engine's quad
62 cm from the eye filled the view behind the optic). The near plane of a view through the
eyes is 10 cm: the stock and the rear of a receiver behind it are simply not in the picture.
So a hold's eye relief must leave what the model shows in the view beyond 10 cm: a real cheek
weld (5 to 10 cm) is cut today. Measured 2026-11-30 (`decisions.md`): with VisionCraft's depth
buffer as it was then (0 to 1) a near plane of 1 cm would cost the far world ten times its
depth resolution, so the 1 cm waits for a reversed-Z buffer in VisionCraft: there since v0.2.4
(2026-12-01), so the change is unblocked and open. `crates/gamecraft-render/tests/held.rs`
holds the picture of a rifle at a cheek weld that must change then (ignored until then).

## The motions

All of it is for the picture only: the simulation never hears of it.

| Motion | Number |
|---|---|
| the move between the hip and the sights | `AIM_TIME_S` 0.25 s over the whole way, eased; interrupted, the rest takes that in proportion |
| the field of view while aimed | `AIM_FOV_SHARE` 0.88 of the view's (70 degrees become 61.6): a red dot magnifies nothing |
| the field of view while focused | `focus_zoom` of what is carried times the view's, eased over `FOCUS_EASE_S` 0.2 s and back (*Focus*): the default 0.67 makes 46.9 degrees of 70 from the hip and 41.27 of the 61.6 on iron sights; a sight with `focus_zoom` 1.0 leaves the aimed view as it is |
| the sway while focused | `focus_steady` of itself (the default 1: no change), met along the aim's way between the weapon's and its sight's (*Focus*) |
| the lag behind a fast turn | the weapon's look hangs `SWAY_LAG_S` 0.05 s behind the view's (100 degrees a second: 5 degrees), at most `SWAY_MAX_DEG` 5 degrees, back with a time constant of `SWAY_SETTLE_S` 0.1 s; a clock that jumps more than 0.25 s swings nothing |
| the bob of walking | `BOB_M` 12 mm at `WALK_SPEED_MPS` 1.6 m/s (a swing to each step and a lift on each footfall), the walk's steps following at its speed over `BOB_STRIDE_M` 0.75 m (2.13 a second); faster, at most `BOB_RUN_SHARE` 1.25 times the walk's bob, however fast, and the steps at the walk's cadence times the ratio of the speed to it, to the `BOB_CADENCE_POWER` 0.3 (a runner's cadence is 1.4 times a walker's: 3 steps a second at the default 5 m/s, where the stride grows to 1.67 m); and `BOB_AIM_SHARE` 0.3 of it while aimed. The camera itself does not bob or roll |
| lowered while the character vaults | while the player's body is on a vault ([`vault.md`](vault.md)) the weapon drops `LOWER_M` 0.2 m and its muzzle comes down `LOWER_DEG` 40 degrees, over `AIM_TIME_S`, off the sights whatever the aim button says, and comes back when it lands (2026-11-29) |
| the move out of a solid | below: a time constant of `OBSTRUCT_IN_S` 0.05 s into it and `OBSTRUCT_OUT_S` 0.15 s out of it |

The bob's numbers come from a play test (2026-11-29): with the bob proportional to the speed,
up to twice, and its rate the speed over the stride, running swung the weapon twice as far and
three times as fast, which read as exaggerated; a runner moves a little more than a walker, on
a firmer stride.

The window owns the aim and the lag over its own clock (one that goes on while the simulation
is paused, so nothing jumps when it resumes); a picture (`view.render`) is settled: fully at
the hip or fully aimed, still.

## Focus

Built 2026-12-01 from a play test: a click of the aim button toggles the aim, and holding the
button past the click's time (`controls.md`, *A click and a hold on one button*) focuses
instead: the eye settles on what it sees, and the hands with it. The simulation hears nothing
of it: the record's `aiming` is the toggled state, a hold never toggles it, `focus` has no
field of `sim.input`, and no state hash moves.

**What it does.** From the hip the plain view narrows; aimed on a sight, the sight picture
narrows further; while it lasts, the weapon's sway (the lag behind a fast turn, and an idle
sway when there is one) is steadied. The field of view eases into it over `FOCUS_EASE_S` 0.2 s
and back from the release, each from wherever it is, like the aim (*The motions*).

**The numbers** are declared where the hold and the reticle are (the recipe above), each with
its default:

- `focus_zoom`, the share of the field of view that is left: 0.3 to 1.0. **1.0 is no zoom**
  (a red dot the game decides should not zoom: the dot magnifies nothing, and the view through
  it stays as it is); absent, the engine's `FOCUS_ZOOM_DEFAULT` 0.67. That 0.67 is an
  **estimate**, to be matched by a play test (`decisions.md`, 2026-12-01).
- `focus_steady`, the share of the weapon's sway that is left: 0 to 1; absent, 1 (no change).
- **At the hip**, and through the weapon's own iron sights when no optic is mounted, the
  weapon's hold gives both. **Through an optic**, the optic's reticle that is the lens gives
  them (`Carried::focus_hip`, `Carried::focus_sight`). A character carrying nothing focuses on
  the defaults.
- A value out of its range or not a number is refused: the reader of the hold or of the
  reticle says so in the model's warnings, naming the field, and the default is used.

**Hold breath** is what this is for: `focus_steady` is the hook a stamina limit will use later
(a long hold leaving the weapon sway again, or the focus ending). There is no stamina now: a
hold lasts as long as the button is held.

**The field of view** of a first-person frame is the base times the aim's share times the
focus's (`gamecraft_render::held::fov_focused_deg`):

- the base: the view's own (`rig::FOV_DEG`, 70 degrees);
- the aim's share: `1 - (1 - AIM_FOV_SHARE) * Aim::amount`, as before;
- the focus's share: `1 - (1 - zoom) * Focusing::amount`, with `zoom` the `focus_zoom` of the
  hip and of the sight met along the aim's way (`hip + (sight - hip) * Aim::amount`), and
  `Focusing::amount` eased over `FOCUS_EASE_S` from the moment the hold began and back from
  its release.

So 70 degrees are 61.6 on iron sights and 41.27 with the focus held there, 46.9 from the hip
with the focus held, and with a red dot of `focus_zoom` 1.0 the aimed 61.6 whether the button
is held or not. The sway's lag is scaled by `1 - (1 - steady) * Focusing::amount`, with
`steady` met the same way (`held::steadied`). Both are deterministic from the window's clock
(one that goes on while the simulation is paused), frame by frame, like `Aim`. The third person
never narrows; a picture (`view.render`) is settled and never focuses (nobody holds a button
there).

## Out of the walls and off the ground

Built 2026-11-29 from the owner's play test: walking into a wall drew the optic and the
receiver through its face, and lying on the ground split the weapon, the lower part of it
under the terrain. `gamecraft_render::obstruct` is the maths; the window casts the ray.

**The obstruction.** Each frame the window casts a ray from the eye along the weapon's axis
(`gamecraft_sim::ray::cast_in`: the simulation's own cast, through its shape index, read from
the window and never written) as far as the muzzle and its clearance. The solids are the
simulation's: the terrain, a road's surface, a solid `shape` and a solid model's collider boxes;
the player's own entity and what is not solid (a trigger's box, a pane, a body) are passed
over. When the muzzle would go into one, the weapon is drawn back towards the eye by
`BACK_SHARE` 0.5 of the way in, never nearer the eye than `MIN_REACH_M` 0.3 m, and turned up
about its own origin by what is left, at most `MAX_RAISE_DEG` 80 degrees, until the muzzle is
`CLEARANCE_M` 0.05 m in front of the solid: the muzzle comes up, the hands stay. A weapon
whose muzzle is not known (no `muzzle` socket and no measured bounds) is not kept out of
anything. The muzzle is asked for, never the stock: the rear of a long weapon may still touch.

**The move.** The weapon goes there smoothly: the draw-back and the turn follow with a time
constant of `OBSTRUCT_IN_S` 0.05 s when more is in the way and `OBSTRUCT_OUT_S` 0.15 s when
the way clears (about twenty frames at sixty a second, into a wall); a clock that jumps (a
restart, a pause) puts it where it has to be at once. The solid still counts while it is less
than `HYSTERESIS_M` 0.05 m beyond the muzzle's clearance, so that neither the weapon nor the
aim flaps when the muzzle rests against an edge.

**The aim.** While a solid is there the window does not hold `aiming`: the view leaves the
sights (the weapon goes back to the hip over its stated time) and the simulation does not
narrow the dispersion. That is acceptable. The window is the player's hands for the input
record, it is an input the player could give anyway (nobody aims down the sights with a
weapon raised against a wall), and it is the only thing the simulation hears of any of this:
a script or an agent that sends `aiming` itself still aims. The shot leaves from the bore as
before, and the flash shows at the drawn muzzle.

**Lying.** A body lying on the ground (up to the crouch: 1 from prone's highest notch down, 0
from the crouch's lowest notch up, by share in between as the body goes down and comes up)
rests its weapon at the height of its sight: the hip pose's height gives way to the sight's,
so that the sight line is level with the eye, where a standing body carries the weapon 20 cm
under it and the lower part of a rifle would be under the ground. The muzzle stays
`GROUND_CLEARANCE_M` 0.02 m over the ground under it (the heightmap's height at the muzzle's
place): lacking that, the whole weapon is lifted straight up. The crouch carries the weapon as
standing does; its eye is high enough.

Nothing is cast while nothing plays (the index is the simulation's): in a stopped world the
weapon is held as the picture's pose says.

## The simulation

Nothing of the picture reaches the simulation except one input field: `sim.input {aiming: true}`
(*The control protocol*) makes the character's shots disperse over `AIM_DISPERSION_SHARE` 0.25
of its launcher's cone (the same draw in a narrower cone; hip fire is four times as wide). The
share is taken of what the posture's spread leaves (`stance.md`: a crouched character that aims
shoots over a quarter of the crouched cone), and both are exactly 1 for a character standing
still at the hip, so its shot is the one it was before either existed. It
is part of the state hash only while true, so a world and a script that never send it keep
every hash. While the weapon is kept out of a solid the window sends `aiming: false`, whatever
the button latched (*Out of the walls and off the ground*). The shot itself leaves along the look (the input's `yaw_deg` and `pitch_deg`) from
the simulation's bore, wherever the weapon is drawn: the eye, or `launcher.sight_height_m`
below it when the launcher declares a sight, raised over the look by the elevation of its
`zero_m` (`ballistics.md`, *The sight*). The simulation reads that height from the document,
never from the model: a pack that draws a weapon with an optic states the height of the optic's
lens or sight node over the bore (0.029 m for a carbine whose red dot sits 2.9 cm over it), or
the dot and the hit disagree by the difference.

## The input

The window's right mouse button and the gamepad's left trigger are the `aim` action
(`apps/gamecraft/README.md`; `controls.md`, *A click and a hold on one button*). A **click** of
the right mouse button toggles `aiming`, on the release of the press: the character aims from
the click until a second click. **Holding** the button past the click's time is the window's
`focus` action: the view focuses (*Focus*) while it is held, and the aim is not toggled. The
pad's left trigger aims while it is held, as before, and focuses nothing until a pack or a
player binds `focus` on the pad. The click and the hold are the default binding of the one
button, not a property of the action: a `press` binding of `aim` (a pack's or a user's)
follows its key as ever. The controls editor to come (roadmap M10) binds them like any other
action.

## Its clips

The held weapon's own clips are named and driven like any weapon's (`clips.md`): `fire` plays
from the shot, fitted to the launcher's `rate_s`, a reload from the shot that emptied the
magazine, fitted to `reload_s`, and the moving parts (a bolt carrier, a charging handle, a
trigger, a selector) are nodes of the file by name. Its held parts (the cover the first shot
opens, the bolt held back on an empty magazine) and its loose ones (spent cases, the magazine
let fall) are drawn in the first person as in any picture (`clips.md`, *Held part states* and
*Loose parts*), from the same `PartsState`; a loose part still leaves the mounted weapon's
socket, not the held frame's. They pose the weapon after it is placed in
the hands and kicked whole (`place_held`): the kick moves the root, the clip its parts.

## Pictures

`view.render` with `follow: {view: "first_person"}` draws what the followed character carries
as the window does: at the hip, or aimed when the character's stored input holds `aiming` (the
answer's camera then has the narrowed field of view). A picture has no solids index: nothing
keeps the weapon out of a wall in it (below).

## Open

- A visible lean or pose of the arms: the weapon is placed by the eye, the look and (lying)
  the height of its sight, nothing else.
- `view.render` does not keep the weapon out of a wall: a picture has no solids index. The
  window does.
- A pack's model whose muzzle is not known (no `muzzle` socket, no measured bounds) is not
  kept out of anything: the window casts to no reach.
  only.
- **A cheek weld**: the eye relief a real hold declares (5 to 10 cm) is cut by the 10 cm near
  plane of a view through the eyes until VisionCraft's depth buffer is reversed-Z; it is since
  v0.2.4 (2026-12-01), and the near plane still has to become 1 cm (`decisions.md`,
  2026-11-30 and 2026-12-01): open.
- The eye relief per optic: a stated constant until a pack needs an optic with its own. The
  field of view per optic is the focus's `focus_zoom` (2026-12-01, *Focus*); a true
  magnification (a picture seen through the optic at a narrower field than the eye's view
  around it, a tube with a view of its own) is not built: the focus narrows the whole view.
- Several things mounted on one character's model are all drawn on the one held frame: a
  sidearm beside a rifle needs a second hold (a name in the declaration) when a pack has both.
- In the browser the sockets of a world's models are not measured, so nothing is mounted there
  yet, held or not.
