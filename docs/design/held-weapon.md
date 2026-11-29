# The held weapon

What a character carries, seen from its own eyes: in the first person the weapon mounted on
the character's model is drawn relative to the eye, at the hip by default and aimed down its
sights while the aim button is held. Status: built 2026-11-28 (roadmap M10, pulled forward by
a play test: the rifle sat right in front of the eye, never turned with the look, and could not
be held at the hip nor aimed). Decisions in `decisions.md` (*A first-person view holds what the
character carries relative to the eye*).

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

The first node of the scene that declares a `hold` (in the file's order) is read. A field that
is broken is a warning of the model (`asset.list`'s `warnings`) naming it, and keeps its
default; a key that is not known is said too.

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
2. then the bob (below), a shift in the view's axes;
3. then the weapon between its hip pose (a translation by `hip_m` and the turn `hip_deg`) and
   its aimed pose (a translation that puts the sight point on the view's axis, the eye relief
   in front of the eye: nothing turns, since the sight line is the model's forward), by the
   aim's share: the translation straight, the turn along the arc.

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
eyes stays at 10 cm: the stock and the rear of a receiver behind it are simply not in the
picture.

## The motions

All of it is for the picture only: the simulation never hears of it.

| Motion | Number |
|---|---|
| the move between the hip and the sights | `AIM_TIME_S` 0.25 s over the whole way, eased; interrupted, the rest takes that in proportion |
| the field of view while aimed | `AIM_FOV_SHARE` 0.88 of the view's (70 degrees become 61.6): a red dot magnifies nothing. Data per optic later |
| the lag behind a fast turn | the weapon's look hangs `SWAY_LAG_S` 0.05 s behind the view's (100 degrees a second: 5 degrees), at most `SWAY_MAX_DEG` 5 degrees, back with a time constant of `SWAY_SETTLE_S` 0.1 s; a clock that jumps more than 0.25 s swings nothing |
| the bob of walking | `BOB_M` 12 mm at `WALK_SPEED_MPS` 1.6 m/s (a swing to each step and a lift on each footfall), the walk's steps following at its speed over `BOB_STRIDE_M` 0.75 m (2.13 a second); faster, at most `BOB_RUN_SHARE` 1.25 times the walk's bob, however fast, and the steps at the walk's cadence times the ratio of the speed to it, to the `BOB_CADENCE_POWER` 0.3 (a runner's cadence is 1.4 times a walker's: 3 steps a second at the default 5 m/s, where the stride grows to 1.67 m); and `BOB_AIM_SHARE` 0.3 of it while aimed. The camera itself does not bob or roll |

The bob's numbers come from a play test (2026-11-29): with the bob proportional to the speed,
up to twice, and its rate the speed over the stride, running swung the weapon twice as far and
three times as fast, which read as exaggerated; a runner moves a little more than a walker, on
a firmer stride.

The window owns the aim and the lag over its own clock (one that goes on while the simulation
is paused, so nothing jumps when it resumes); a picture (`view.render`) is settled: fully at
the hip or fully aimed, still.

## The simulation

Nothing of the picture reaches the simulation except one input field: `sim.input {aiming: true}`
(*The control protocol*) makes the character's shots disperse over `AIM_DISPERSION_SHARE` 0.25
of its launcher's cone (the same draw in a narrower cone; hip fire is four times as wide). The
share is taken of what the posture's spread leaves (`stance.md`: a crouched character that aims
shoots over a quarter of the crouched cone), and both are exactly 1 for a character standing
still at the hip, so its shot is the one it was before either existed. It
is part of the state hash only while true, so a world and a script that never send it keep
every hash. The shot itself leaves along the look (the input's `yaw_deg` and `pitch_deg`) from
the simulation's bore, wherever the weapon is drawn: the eye, or `launcher.sight_height_m`
below it when the launcher declares a sight, raised over the look by the elevation of its
`zero_m` (`ballistics.md`, *The sight*). The simulation reads that height from the document,
never from the model: a pack that draws a weapon with an optic states the height of the optic's
lens or sight node over the bore (0.029 m for a carbine whose red dot sits 2.9 cm over it), or
the dot and the hit disagree by the difference.

## The input

The window's right mouse button and the gamepad's left trigger hold `aiming`
(`apps/gamecraft/README.md`); the controls editor to come (roadmap M10) binds them like any
other action.

## Pictures

`view.render` with `follow: {view: "first_person"}` draws what the followed character carries
as the window does: at the hip, or aimed when the character's stored input holds `aiming` (the
answer's camera then has the narrowed field of view).

## Open

- A visible crouch, lean or pose of the arms: the weapon is placed by the eye and the look
  only.
- The field of view and the eye relief per optic: both are stated constants until a pack needs
  an optic that magnifies.
- Several things mounted on one character's model are all drawn on the one held frame: a
  sidearm beside a rifle needs a second hold (a name in the declaration) when a pack has both.
- In the browser the sockets of a world's models are not measured, so nothing is mounted there
  yet, held or not.
