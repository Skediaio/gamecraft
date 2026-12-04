# Debug drawing

An agent can mark points, volumes and routes in the window and in `view.render`. Each
annotation belongs to the current session, outside the world document, undo history, journal
and simulation state hash. A new session starts with an empty list.

## Commands

- `debug.draw {shape}` adds one annotation. `debug.draw {shapes}` adds an array atomically.
  Both return `{ids: [...]}` in input order. IDs increase within the session.
- `debug.list {}` returns `{shapes: [...]}` in ID order, with the geometry, colour and settings.
- `debug.clear {}` removes every annotation. Supply `{group: "name"}` or `{ids: [...]}` to
  limit removal. The result is `{removed}`, the number of active shapes removed.

| `kind` | Geometry (world metres, Y up) |
| --- | --- |
| `line` | `from`, `to` |
| `polyline` | `points` (2 to 1,024 points connected in order) |
| `box` | `center`, positive `half_sizes`, optional `yaw_deg`, `pitch_deg`, `roll_deg` (0 by default, using world entity conventions) |
| `sphere` | `center`, positive `radius` |
| `arrow` | `from`, `to` (the tip) |
| `text` | `position`, `text` (1 to 256 UTF-8 bytes, no control characters) |

A position is `[x, y, z]`. Coordinates and dimensions are finite and bounded to 10,000,000
metres per axis. The session accepts at most 10,000 live shapes and enforces a separate
geometry budget for long polylines, sphere segments and text. A rejected batch leaves the
previous annotations and ID sequence intact.

All shapes accept `color` as `[r, g, b, a]` with each number in 0–1, `"#RRGGBB"` or
`"#RRGGBBAA"` (opaque white by default). `debug.list` returns the numerical RGBA form.
`group` defaults to the empty string and accepts up to 128 UTF-8 bytes without control
characters. By default `depth_test: true` hides the parts behind scene geometry. Set
`depth_test: false` for an overlay on top of the scene. The renderer uses VisionCraft's two
overlay line queues. Text uses egui's font rasterization and is centred above its anchor,
facing the camera at a fixed 16-pixel font size. It uses the same scene-depth pass as lines.

## Lifetime and query annotations

**Clock decision (2026-12-04).** Omit `duration_s` or use zero to keep a shape until it is
cleared. Positive durations use elapsed session time. While playing, time advances by
simulation ticks, and pauses with the simulation. While editing in the window, elapsed frame
time advances it. Headless editor sessions have no wall-time expiry. Rendering a picture and
the `view.render` animation parameter `time_s` leave the annotation clock where it is. This
keeps headless pictures independent of how fast commands or rendering take.

`query.raycast {debug: true, ...}` adds a cyan segment to its first hit, or to the ray's
limit, and a small sphere at the hit. It uses the group `query.raycast`.
`nav.path {debug: true, ...}` draws the found route in green in the `nav.path` group. A
failed path search adds no shape. Both use the same session limits as `debug.draw`. Clear
the matching group before repeating a query to replace its previous drawing.
