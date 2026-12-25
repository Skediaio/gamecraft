# World cameras

Set `view.camera` on a world to give its window and its default `view.render` pictures an
authored camera. The block is optional. Worlds without it keep their previous window rules
and default framing pictures. A project's packs can layer the block in `world.json`. A patch
can clear it with `"camera": null`.

## Camera fields

| Field | Default and allowed values |
|---|---|
| `mode` | `third_person`. Also `first_person`, `fixed`, `follow`, `top_down`. The two player modes use the existing rigs. The window uses its selected character, and a picture uses the world's first character. |
| `projection` | `perspective` or `orthographic`. |
| `fov_deg` | Vertical perspective field of view, 5–150 degrees. Defaults to the world’s `view.fov_y_deg`, or 70 degrees when neither is set. A player’s `--fov` or `?fov=` takes precedence for first- and third-person perspective cameras. |
| `height_m` | Vertical orthographic span, 0.001–1,000,000 m, default 20 m. Width equals height times the viewport aspect ratio. |
| `near_m` | Near clip, 0.001–1,000 m, default 0.1 m. |
| `far_m` | Far clip, at least 0.001 m beyond near and at most 1,000,000 m, default 10,000 m. A perspective player rig with both clip fields omitted keeps its usual clip range. |
| `position` | Fixed eye position in world metres, default `[0, 5, 10]`. |
| `look_at` | Fixed point of interest in world metres, at least 0.001 m from `position`. Omit it to use the angle fields. |
| `yaw_deg`, `pitch_deg`, `roll_deg` | Fixed orientation in degrees, default 0 for each. Yaw and roll range from −180 to 180, pitch from −90 to 90. Yaw zero looks along −Z, positive pitch looks up and roll rotates the screen axes around the view direction. |
| `target` | An entity id or name, required for `follow` and `top_down`. The command resolves it to a numeric id. In files, a name is resolved when the camera is used. A project's `world.json` writes the target by name when the entity has one: a project numbers its entities by layer, so an id would point at another entity after the next open (until 2026-12-05 it wrote the id, and a world made a project lost its camera's target). |
| `offset` | Target-relative displacement in metres for `follow` and `top_down`. Defaults to `[0, 0, 6]` and `[0, 0, 0]` respectively. |
| `follow_height_m` | Height added to the follow offset, 0.001–1,000,000 m. Defaults to 4 m for `follow` and 20 m for `top_down`. |
| `turn_with_entity` | Boolean, default false. Rotates the offset and top-down screen heading with the entity's yaw. |
| `look` | `free`, `yaw` or `none`: how much look input (the mouse's motion, the pad's right stick) the camera takes (*Look*). Written only where supplied; the default is by mode: `free` for `first_person` and `third_person`, `none` for `fixed`, `follow` and `top_down`. |

The three coordinates of each point or offset range from −1,000,000 to 1,000,000 m.
`follow` looks at the entity's origin from the displaced eye. `top_down` moves the centre
with the offset and looks straight down from above it. The eye must be at least
0.001 m above the target in `top_down` and at least 0.001 m from its aim in `follow`. With world-aligned headings, screen
up in a top-down view is toward −Z. The window follows interpolated poses where available.
A missing target produces a named picture error and a framing view in the window.

The window's player-mode selection applies to the two player rigs. The world can restrict
third person with `view.third_person`. The game master's free camera takes precedence over
the world camera while active.

## Look

A camera the world places does not turn with the player's look unless its block says so
(`docs/decisions.md`, 2026-12-06). Until then each pack that wanted a still view unbound
`look_x`, `look_y` and `free_look` in its `controls.json`: a workaround every pack had to
know, and one a refused controls file undid. Now the camera decides, with `look`:

| `look` | What the look input turns |
|---|---|
| `none` | Nothing. The mouse's motion and the stick's look axes turn no view, no character, no head and no aim; while `free_look` is held the head does not turn either. The window leaves the pointer free: it is not locked on a click, and the keys and the mouse's buttons work as ever. The default for `fixed`, `follow` and `top_down`. |
| `yaw` | The heading only: it turns the character's facing (and so a `follow` or `top_down` camera with `turn_with_entity`), or the head's while `free_look` is held. The vertical look is dropped: the aim's tilt is not touched. |
| `free` | The heading and the tilt, as the player cameras always took them: the view where the camera is the player's rig, the character's facing and its aim's tilt. The default for `first_person` and `third_person`. |

A pack opts a placed camera in with `yaw` or `free`, and a player rig out with `none` or
`yaw`, with the same field. What a mode's default is stays the same for every world that
says nothing: such a world's file and hash do not move (a block that sets `look` is document
text, hashed as every camera field is).

A chase camera that turns with the character, steered by the mouse but never tilted:

```json
{
  "mode": "follow",
  "target": "Scout",
  "turn_with_entity": true,
  "look": "yaw"
}
```

Where the look is not taken, the window does not own what it cannot turn: with `none` the
facing in its input record follows the character's pose in the simulation, so nothing the
window sends turns the character back when a script or a seat turned it. The simulation's
input record is unchanged: `sim.input` takes `yaw_deg`, `pitch_deg`, `head_yaw_deg` and
`head_pitch_deg` as ever, they move the character, its head and its aim, and the answer
adds a `note` when the look fields it was given are ones the world's camera does not take
(never an error). A top-down game whose character faces the mouse changes nothing here: the
window gives no cursor position to the simulation today, and cursor aiming is not built; a
pack turns its character with `sim.input` as before.

A menu's controls list (`design/ui.md`, *Menus as data*) is what the game uses: with a camera
that takes no heading the rows `look_x` and `free_look` are left out, with one that takes no
tilt the row `look_y`, though the mouse stays bound to them (`input.actions` says so). The
engine's own menus and a pack's are both affected.

A seat's camera block says the same for the player seated there (*A camera per seat*): a
`fixed` mirror takes no look, and a seat without a block is the player's rig, which takes
every look.

## Commands

- `camera.set` replaces the whole block with the supplied fields and returns `{camera}`.
- `camera.get` returns the block, or `{camera: null}` when absent.
- `camera.clear` removes the block and returns `{camera: null}`.
- `view.render` uses the world's camera when neither `camera` nor `follow` is supplied.
  Its `camera` override accepts the same block for one picture. Legacy numeric look-at
  cameras and camera-component entity references remain available. Configured pictures include
  the block used in their `camera.settings` result.

For a fixed orthographic board, use these `camera.set` parameters:

```json
{
  "mode": "fixed",
  "projection": "orthographic",
  "height_m": 16,
  "position": [0, 20, 0],
  "look_at": [0, 0, 0]
}
```

All commands address the current world, including a running simulation. Rendering an
override does not edit the document or running world.

## A camera per seat

A seat of a vehicle may carry a camera block (`physics.md`, *Seats*; the format is *Camera
fields*): it is the camera of the player seated there, and of nobody else. Without a block the
seated player keeps its usual camera at the seat: the first-person eye or the third-person boom
of a character standing where the seat put it. Since 2026-12-08 a seat may name its eye instead
(`eye`, `[x, y, z]` from the vehicle's base): the first-person camera of the seated player
stands there, and in a seat with a `cushion` and no `eye` over the cushion by a sitting body's
rise. Since 2026-12-25 that holds in a seat without a camera block too: until then such a
seat's window looked from a standing body's eyes, over the roof of a low cabin. The
simulation has the seated player's eyes there too (`Sim::eye`, `seated.eye_m` of
`entity.get`), so a host that asks it for the eyes of the character it follows (`view.render`'s
first person) stands inside the cab where the window does. The third person orbits the vehicle's middle with a boom by the vehicle's
size (`rig::vehicle_boom`: 1.5 times its width or its length, at least 4 m), so the whole
vehicle is in view and the mouse swings the boom round it. With a block:

- `first_person` and `third_person` keep the player's rig where the seat is and take the
  block's field of view, projection and clipping (`camera.fov_deg`, `projection`, `near_m`,
  `far_m`), as the world's camera does for a character on foot;
- `fixed` is an eye on the vehicle (a mirror, a look back down the road): its `position`,
  `look_at` and angles are in the vehicle's own frame, as the seat's `eye` is, and go and turn
  with it (since 2026-12-25; until then the window read them as points of the world);
- `follow` and `top_down` follow the entity the block names (`target`), else the vehicle of the
  seat (the one case of the format where `target` may be left out), at its pose: a block with
  no `target` is checked as one that names an entity.

The block's `look` is the seated player's too (*Look*): a `fixed` block takes none, and a
`first_person` or `third_person` block every look unless it says otherwise.

The window reads the block of the seat the player sits in each frame (`game.rs`,
`seat_camera`), the seats come from the simulation, and nothing of it is simulation state: no
hash moves. `view.render` with `follow` names a character; in its first person a
seated one is seen from the same eyes (`Sim::eye`), and the seat's block is not read: give the
picture a `camera` for its field of view or for a `fixed` one.

## A gunner's camera

A seat with a ring mount (`physics.md`, *A ring mount*) is served with the player's own look,
whatever camera block the seat carries or lacks: the mouse gives the order, and the view rides
the cradle. The window draws the player's view (first person, or the third-person boom) looking
where the bore points in the world, not where the mouse points: while the ring is still on its
way the picture lags the mouse, and at the end of the sector or of the cradle's travel it stops,
which is how the player feels the limits. The eye stays where the seat puts it, and the head's
free look still turns the view apart from the bore, as it does for a driver.

When the player first sits at a mount the controls face where the bore points at that moment,
so the ring does not slew to wherever the view looked before (`game.rs`, `driving_sync`). From
then the record the window sends is the mouse's look, and the simulation turns ring and cradle
towards it at their rates; an agent's `vehicle.aim` gives the same order (`Sim::aim_mount`).

As for any seat, nothing of the camera is simulation state: the bore is, and is in the hash.

## Projection

The renderer adapter supplies a finite orthographic projection and VisionCraft applies
reversed-Z. VisionCraft uses its orthographic shadow cascade and sky paths. Its perspective
volumetric clouds use the analytic fallback in orthographic views. Perspective haze and
mist are disabled in that view. Angular optic reticles require a perspective projection.
