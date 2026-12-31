# Stance, adjustable stance height, leaning and free look

Posture as military simulators have it: a character stands, crouches or lies, with the height
adjusted in steps between those, leans left and right, and looks around with its head apart
from its body. Status: built 2026-11-28 in the simulation (M10, pulled forward by the owner).
The window's bindings are data (`input.*`, the controls work); the model's visible crouch and
prone pose follows since 2026-12-01 (below, *The picture*).

Everything here is state of the simulation, not of the document ([`decisions.md`](../decisions.md),
*Stance is a ladder of nine notches*): a character starts standing tall, and an input says where
its posture should go. `gamecraft-sim/src/stance.rs` holds the numbers; this page says what they
mean. The **pace** ([below](#the-pace), built 2026-11-30) is how fast a character walks at any
stance: a share of its walking speed, set by the input in steps.

## The ladder

Nine notches from flat on the ground to standing tall, each an upright share of the character's
standing `height_m` and `eye_height_m`. Prone has two notches, crouch three, stand four: as many
as Arma 3's stance indicator. For the default character (1.8 m tall, eyes at 1.65 m, radius
0.3 m, walking 1.6 m/s):

| Notch | Stance and height | Upright | Eye | Collider | Speed (share of the walk) | Dispersion of a still shot |
|---|---|---|---|---|---|---|
| 9 | stand, tall (**the default**) | 1.000 | 1.65 m | 1.80 m | 1.60 m/s (1.00) | x1 |
| 8 | stand | 0.933 | 1.54 m | 1.68 m | 1.55 m/s (0.967) | x1 |
| 7 | stand | 0.867 | 1.43 m | 1.56 m | 1.49 m/s (0.933) | x1 |
| 6 | stand, low | 0.800 | 1.32 m | 1.44 m | 1.44 m/s (0.90) | x1 |
| 5 | crouch, high | 0.650 | 1.07 m | 1.17 m | 1.04 m/s (0.65) | x0.82 |
| 4 | crouch (by name) | 0.550 | 0.91 m | 0.99 m | 0.96 m/s (0.60) | x0.70 |
| 3 | crouch, low | 0.450 | 0.74 m | 0.81 m | 0.88 m/s (0.55) | x0.64 |
| 2 | prone, up (by name) | 0.200 | 0.33 m | 0.36 m | 0.40 m/s (0.25) | x0.50 |
| 1 | prone, flat | 0.100 | 0.17 m | 0.18 m | 0.24 m/s (0.15) | x0.50 |

- **`stance`** names a band of the ladder and goes to its notch: `stand` to standing tall,
  `crouch` to the middle crouch (knees bent: the usual crouch), `prone` to prone up on the
  elbows. **`stance_adjust: 1 | -1`** moves the notch asked for one step along the ladder every
  tick it is set, as far as the ends: a window binds it to the wheel with a modifier (the
  controls are data), an agent gives 1 or -1 for a tick per notch.
- **`stance_height`** (0 to 1) says where the body is between its stance's lowest and highest
  notch. Between two bands the stance is the one the body is nearer to (prone below 0.325, stand
  from 0.725) and the height is clamped to that band's edge notch.
- Everything between two notches is interpolated: a character half way down is half way lower
  and half way slower.

## Time

The posture moves towards what is asked at a limited rate, so it can be seen and countered:

| Change | Rate | Takes |
|---|---|---|
| between the highest crouch and standing tall (bending to a crouch, straightening up) | 2.0 upright shares per second | one standing notch 0.03 s |
| from the highest crouch down and back up (kneeling to the ground, getting up) | 0.45 shares per second | one crouched or prone notch 0.22 s |
| standing tall to the middle crouch | both | 0.38 s (23 ticks) |
| standing tall to prone, up | both | 1.15 s (69 ticks) |
| prone, up, to standing tall | both | 1.18 s (71 ticks) |
| a lean, from one side to the other | 8 per second (-1 to 1) | 0.25 s |
| the head, 100 degrees | 400 degrees per second | 0.25 s |

A change of mind half way is followed from where the body is: the posture turns around at the
same pace, never jumps.

## What the posture changes

| | Value |
|---|---|
| **Eye and muzzle** | over the feet by the upright share of `eye_height_m`; a character aims from its eyes, and its bore is `launcher.sight_height_m` below them with a sight (`ballistics.md`, *The sight*) |
| **Collider** the solids push and the ground catches | a circle of `radius_m` under a body the upright share of `height_m` tall: a low box is a step for every stance, a table 1.4 m up lets a prone body through and stops a standing one |
| **Hit volume** | a capsule from the feet to the head: standing, the capsule every world had (feet to `height_m`, `radius_m` wide); crouched, as tall as the collider; prone, lying along the facing from the feet to a head end `height_m - 2 * radius_m` (1.2 m) ahead, as thin as half its own height (radius 0.18 m) |
| **Hit zones** | a character with hit zones (`design/ballistics.md`, *Bodies*) carries them in this capsule's frame: bands of the body's length from the sole to the crown, with the capsule's radius as their unit, standing, crouched or lying; so a prone body presents its head to a round from the front at ankle height, where a standing one presents a leg. The capsule alone remains the first test of a shot; where the body is too short or too thin for a zone, the zone shrinks |
| **Speed** | the share in the ladder table, of the walking speed, times the [pace](#the-pace) (the whole walk by default); `run` counts standing only and overrides both (so prone crawls at 0.40 m/s, crouched a character moves at 0.96 m/s, run or not); a wounded leg multiplies it (`design/ballistics.md`, *Bodies*) |
| **Jump** | standing only. Pressed while the stance asked for is crouched or prone, it asks for standing tall instead, by the path `stance: "stand"` takes: the character straightens up at its own pace and that press does not jump (below) |
| **Dispersion** | the still shot's multiple in the table, times `1 + 0.5 * min(speed / walk_speed, 2)`: walking x1.5, running x2 (a prone or crouched character that moves is worse than one that holds still); a wounded arm multiplies it further and takes the aim (`design/ballistics.md`, *Bodies*) |
| **The weapon it carries** | keeps its place relative to a standing body's eyes: crouched, on a lower notch or leaning, the sockets are as low, or as far sideways, as the eyes; lying, the socket a part leaves from is brought level with the bore by the share the body lies (`Posture::lying`), so cases and magazines leave from where a picture draws the weapon (`held-weapon.md`, *Lying*; `decisions.md`, 2026-12-08). The turn is not changed |
| **Free look** | the head turns +-100 degrees from the facing standing or crouched, +-60 prone, and +-89 degrees up and down; the eye, the camera and what the character *sees* follow the head; the body, the feet and the muzzle do not |
| **Lean** | the eye, the shoulders (the top of the hit capsule) and the muzzle move 0.35 m sideways at a full lean; the feet and the collider stay where they are. A lean stops where the eye would come within 12 cm of a solid or the ground (below) |
| **Prone on a slope** | the body lies level: the ground under its head end counts too, less the eye's height over the feet and a clearance of 0.05 m, so the head is never buried and the feet come off their own ground by no more than that |
| **A low ceiling** | a body rises only as far as the lowest solid above it lets: the head stops under it (within a centimetre, so it keeps counting) and rises on when there is room; a ceiling never pushes a body down |
| **In cover** | a behaviour fighting from cover stands in the stance its place was weighed in: behind a fallen trunk it lies down or crouches to hide, keeps the stance on its way to the peek and rises there to fire (`ai.md`, *A fallen trunk*); a lower ordered stance is kept |

## The pace

How fast a character walks, at any stance, is its **pace**: a share of its walking speed
(`walk_speed_mps`; 1.6 m/s for the default character). The owner asked for it: the wheel sets
how fast the character walks, in steps, as military simulators do; it is generic, so any game
binds it. Built 2026-11-30. Like the posture it is state of the input, not of the
document, and its default is the whole walk: a world that never sets it moves and hashes as it
did. `gamecraft-sim/src/pace.rs` holds the ladder.

| Step | Share of the walk | Standing tall (1.00) | Crouched (0.60) | Prone, up (0.25) | Prone, flat (0.15) |
|---|---|---|---|---|---|
| 4 | 1.00 (**the default**) | 1.60 m/s | 0.96 m/s | 0.40 m/s | 0.24 m/s |
| 3 | 0.75 | 1.20 m/s | 0.72 m/s | 0.30 m/s | 0.18 m/s |
| 2 | 0.50 | 0.80 m/s | 0.48 m/s | 0.20 m/s | 0.12 m/s |
| 1 | 0.25 | 0.40 m/s | 0.24 m/s | 0.10 m/s | 0.06 m/s |

- **`pace`** (0.25 to 1) says the pace outright: `sim.input` refuses anything beyond the
  ladder (the simulation's own API clamps it to the nearer end), and between two steps it is
  kept as given (a script may ask for 0.9). It stays until replaced.
- **`pace_adjust: 1 | -1`** moves the pace one step of the ladder every tick it is set, from the
  step nearest to it (half way between two steps counts as the higher one), as far as the ends:
  the window binds it to the wheel by default (the controls are data, `controls.md`), an agent
  gives 1 or -1 for a tick per step.
- **It multiplies the stance's share.** The speed is the walking speed times the stance's share
  times the pace, so a prone character crawls slower at a lower pace too: a quarter of the
  crawl at the slowest step.
- **`run` overrides it while held** (standing only, as ever): a running character goes at its
  `run_speed_mps`, whatever the pace; let go and the pace is back. The pace itself is kept.
- **What follows the real speed follows the pace**, with no rule of its own: a shot is steadier
  at a lower pace (the dispersion grows with the speed over the walking speed: x1.25 at half the
  pace against x1.5 at the whole walk, above), a step comes every `stride_m` of the way, so less
  often, at the walk's own level (`sound.md`: there is no slope below the walking speed, and
  none was added), and a slower mover is seen less far (`ballistics.md`, *Cover in
  vegetation, movement and the flash of a shot*).
- **The hash.** The pace and the step asked for go into `state_hash` under their own mark, only
  for a character not at the default pace: every world that never changes pace keeps its hash
  (the pinned ones did). A journal replays it to the same hash.
- A behaviour walks at the whole walk (its input is its own). An agent that takes a character
  over sets the pace itself; on `sim.release` the behaviour's input is back, and with it the
  whole walk.

## The eye keeps clear of what is solid

A wall beside a character does not touch its circle until the character walks into it, and
the eye of a leaning character moves up to 0.35 m sideways, 5 cm beyond that circle. So a
lean could put the eye inside a wall, and a first-person picture looked through it (the
owner's play test: leaning at a wall's end on a roof). Built 2026-11-29: every tick a
character's posture moves, the eye it would put is tried, and the posture takes the largest
eighth of its step that keeps the eye at least [`EYE_CLEARANCE_M`] (0.12 m) from every solid
around the head and from the ground under it. So:

- a lean stops short of a wall 0.3 m to the side at about half its range (the eye 12.5 cm
  from the wall), and stays there; away from the wall the same lean is the whole of it;
- a body rises or lies down only as far as its head has room: crouched and leaning under a
  shelf it stops with the eye 12 cm under the shelf, and stands tall once the lean is let
  go;
- a posture that does not move is not looked at, nor the default one (the eye of a character
  standing tall over the centre of its circle is its radius from anything its body spans): a
  world that never leans keeps its work and its hash. A head already in a solid (the game
  master moved it there, or the solid appeared) is not pushed out: it may still move, and
  the next move that frees it is allowed.

The margin is at least the near plane of a picture through a character's eyes (the renderer's
0.1 m; a test of the window compares the two), so the near plane never cuts into a wall.
Nothing is hashed beyond the posture itself, which the state hash already writes when it is
not the default. The shoulders (the hit volume) still lean into a wall: only the eye stops.

## Jump while crouched or prone stands up

`jump` held while the stance asked for is not standing (`stance` is `crouch` or `prone`) asks
for standing tall instead, as `stance: "stand"` does: the stored `stance` becomes `stand` at
its full height, and the body straightens up at its own pace. That press does not jump: the
jump waits for a body that stands, as it always did. Space held on jumps once the body stands,
like any held jump; the window mutes the key until it is let go, so for a player a press
stands up and never jumps (below, and `controls.md`).

## A broken leg holds the body prone

A round that breaks the bone of a leg (`design/ballistics.md`, *Bodies*: a limb's zone with
`bone_radius`) puts the character on the ground at once: its `upright` goes to the prone
notch up on the elbows (notch 1, where `stance: "prone"` goes: it can still crawl and shoot)
in the tick the round arrives, not at the ladder's own pace, as a fall would drop it; lower
stays lower. Built 2026-12-01. While the bone is broken:

- the body **rises no further than that notch**, whatever the input asks: `stance: "stand"`
  or `"crouch"`, `stance_adjust` up, `stance_height`, a press of `jump` that asks for standing
  tall, a behaviour's `gm.order {stance}`. The rise is held there, not refused: the stored
  input keeps what was asked (the window's record always says `stand`), `sim.state` shows the
  body as `prone`, and an input that keeps asking to stand loses nothing else. A ceiling above
  the character still holds it lower.
- it **cannot run or jump**, and it crawls at the leg-wound rule: the prone notch's share of
  the walking speed (0.25) times the share of a leg with no function left (0.25): 0.10 m/s
  for the default character.
- `sim.state` lists `limbs` with `broken: ["leg_right"]`, and the state hash writes the broken
  bones under their own mark.

A leg spent to no function by flesh wounds alone (a round that stops in it) is not a broken
one: the character stands on it and shuffles at 0.4 m/s, as before. A broken arm changes
nothing of the posture: it takes the aim and widens the shots as a disabled arm does.

A splint on the broken leg (`design/ballistics.md`, *A splint*) changes the rise and the walk
(2026-12-05), not the bone: the limb's function is raised to the splint's share, `limbs.splinted`
names it, and from then on the body rises when asked to stand and walks at the leg-wound rule
(one leg at one half: 0.625 of the walk, 1.0 m/s for the default character). It does not run or
jump while the bone is broken, splinted or not (since 2026-12-31: until then a splinted leg ran
and jumped as any standing body did, and a run asked for lowered its weapon), and nothing mends
a bone yet: `broken` keeps naming it, and a later round through the leg costs it its function
again.

## The inputs

All optional; a world and a script without them keep their file text and their hash.

| Field | Meaning |
|---|---|
| `stance` | `"stand"`, `"crouch"` or `"prone"`: the notch it is asked for by name (it sets `stance_height` to that notch) |
| `stance_adjust` | `-1`, `0` or `1`: while it is set, one notch lower or higher every tick |
| `pace` | a share of the walking speed, 0.25 to 1: how fast the character walks at any stance (1, the whole walk, by default; [*The pace*](#the-pace)) |
| `pace_adjust` | `-1`, `0` or `1`: while it is set, one step of the pace ladder slower or faster every tick |
| `lean` | the lean the character keeps, -1 (left) to 1 (right) |
| `lean_adjust` | `-1`, `0` or `1`: held, the character leans on from `lean` towards -1 or 1, progressively (a little each tick); let go and it returns to `lean`, not to 0 |
| `head_yaw_deg` | where the head looks apart from the facing, counter-clockwise from it (negative to the right), clamped to what the stance allows |
| `head_pitch_deg` | where the head looks, up from level, -89 to 89 |

They are refused as anything else (`sim.input` names the field and the nearest valid value), a
non-finite number is refused by the simulation too, and a character that is down takes none (a
`pace` beyond 0.25 to 1 is refused by `sim.input` and clamped by the simulation). A character
with a broken leg takes them all; only its rise is held (above).

## The state

`sim.step`, `sim.state` and `gm.overview` show every character's `stance` (`"stand"`,
`"crouch"`, `"prone"`), `stance_height` (0 to 1), `lean`, `head_yaw_deg`, `head_pitch_deg` and
`eye` (where its eyes are, world metres), and `sim.step` and `sim.state` its `pace` (0.25 to
1); `sim.state` lists the stored inputs with the fields as asked for, `pace` and `pace_adjust`
too. `gm.sight` looks from `eye`, around `looking_deg` (the facing turned by the head). Its
`limbs`, while any is below 1, say `broken` for the limbs whose bone a round broke (above).
A first-person picture (`view.render` with `follow`) is taken from the eye of a running
character and looks where its head looks; the window's first-person camera follows the eye too.

**The hash.** The posture, and what the input asks for, go into `state_hash` under their own
mark, only for a character that is not at the default (standing tall, no lean, the head
straight): every world that never bends keeps the hash it had. A journal replays the fields to
the same hash. The pace is hashed the same way, under its own mark.

## Behaviours

A behaviour keeps standing unless it is told otherwise: `gm.order {stance: "crouch" | "prone"}`
puts a tag `stance:<name>` on each character, and the behaviour asks for that stance in every
input it writes, walking, standing and in cover alike (`stand` takes the tag off; the tag can
be set with the entity commands as well). On the way to a cover in contact it stands up and
runs, unless the order says `stay_low: true` (`ai.md`, *The cycle*; since 2026-12-23). An agent that takes a character over decides itself
(`sim.input`), and the order waits until `sim.release`.

## The picture

Built 2026-12-01: a character whose model is skinned on the canonical skeleton
(`design/skeleton.md`) with its stance clips is drawn in the posture the simulation has its
body in: crouched, prone, leaning and looking where its head looks, the top of its head where
the hit volume ends. The window hands the display's interpolated posture over every frame and
`view.render` the simulation's; the renderer takes the stance pose (`animation.md`, *The pose
of a skeleton*) and draws it through the model's joint palette (`design/characters.md`,
*Drawing*). A character without a model, or with one not on the canonical skeleton, is drawn
as before: its capsule, or its model standing.

## Not yet

- The shoulders of a leaning body (its hit volume) are not stopped by a wall beside it, and
  the head end of a lying body is not a collider for movement: only the circle under its
  feet is pushed out of solids. The eye keeps its margin (above).
- A character that is down keeps the posture it had, and lies with it on its left side at once
  (`ballistics.md`, *A body that is down is hit where it lies*); it does not fall.
