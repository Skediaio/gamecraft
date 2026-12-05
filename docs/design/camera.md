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

The three coordinates of each point or offset range from −1,000,000 to 1,000,000 m.
`follow` looks at the entity's origin from the displaced eye. `top_down` moves the centre
with the offset and looks straight down from above it. The eye must be at least
0.001 m above the target in `top_down` and at least 0.001 m from its aim in `follow`. With world-aligned headings, screen
up in a top-down view is toward −Z. The window follows interpolated poses where available.
A missing target produces a named picture error and a framing view in the window.

The window's player-mode selection applies to the two player rigs. The world can restrict
third person with `view.third_person`. The game master's free camera takes precedence over
the world camera while active.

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

## Projection

The renderer adapter supplies a finite orthographic projection and VisionCraft applies
reversed-Z. VisionCraft uses its orthographic shadow cascade and sky paths. Its perspective
volumetric clouds use the analytic fallback in orthographic views. Perspective haze and
mist are disabled in that view. Angular optic reticles require a perspective projection.
