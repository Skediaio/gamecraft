# Cables

What a cable is, where its ends are, how it hangs and how it is drawn. Status: built 2026-11-27
(wish list 5, "Wires and splines"). Decisions in `decisions.md` (*A cable is two ends and a
sag, drawn as a parabola tube that follows its ends*).

## The recipe

An entity with a `cable` component is a thin tube between two points. Each end is an entity's
position plus an offset in that entity's frame.

```json
{"type": "cable", "from_entity": 3, "from": [0, 7, 0], "to_entity": 5, "to": [0, 7, 0], "sag_m": 1.5}
```

- `from_entity`, `to_entity`: the entities the cable starts from and ends at, by id. Left out:
  the cable's own entity.
- `from`, `to`: offsets `[x, y, z]` in metres from that entity's position, in its frame (turned
  by its `rotation_y_deg`, times its scale along its own axes, as a road's points are).
  Default `[0, 0, 0]`.
- `sag_m`: how far the cable hangs below the middle of the line between its ends, 0 to 1000.
  Default 0 (taut).
- `radius_m`: the radius of its tube, 0.001 to 10. Default 0.02.
- `color`: linear RGB. Default `[0.05, 0.05, 0.05]`.

The two ends must not be one entity and one offset: a cable that would be a single point is
refused (`cable.to`).

So a line between two poles 30 m apart is one entity with the component above; the cable's own
position takes no part in the ends. A service drop from a pole's top to a point 4 m above a
house's wall is `"from_entity": 3, "from": [0, 7, 0], "to_entity": 8, "to": [0, 4, 0]`. A wire
from an entity's own top to 10 m east of it is `{"type": "cable", "from": [0, 7, 0], "to": [10,
4, 0]}`.

`entity.add` and `entity.set_component` take the component as given, `entity.get` gives it
back and `entity.remove_component {type: "cable"}` takes it off. There is no `cable.add`: a
cable is two references, not a line in world metres, so it is written where its entities are.

## Where the ends are

`Cable::placed` (`gamecraft_world::cable`) gives both ends in world axes: for each, the offset
times the end entity's scale along its own axes, turned by its yaw, moved to its position. It
is `f64` with `+`, `-`, `*`, `/` and one portable sine and cosine: the same on every platform.

The cable entity's own `scale` stretches its `sag_m` and `radius_m` by the middle of the three
axes, as a plant's size: a pole-with-line prefab grown twice hangs twice as deep and is twice
as thick.

Nothing is stored beyond the recipe. The ends follow their entities: a pole that moves takes
the cable with it.

**An end's entity that is not in the world** is not an error. The document keeps the cable (a
pole removed while its line stays; a cable in one layer naming a pole in a cell that a partial
open did not read). The cable is then not drawn, and the renderer says so in its problems,
naming the entity:

```text
Cable 3 ("Line") is not drawn: entity 2, where it ends, is not in the world; aim it at an
entity that exists with entity.set_component {type: "cable"}, or remove it with
entity.remove_component {type: "cable"}.
```

Many cables that miss the same entity share one sentence.

## How it hangs

The curve is a **parabola**: for `t` from 0 to 1, the point `lerp(from, to, t)`, less
`sag_m × 4t(1 − t)` along y. The middle hangs exactly `sag_m` below the middle of the chord; the
quarter points hang three quarters of the sag. Chosen over a catenary (`decisions.md`).

The renderer draws it as 24 straight pieces of tube (`gamecraft_render::cables::SEGMENTS`),
each one instance of an 8-sided unit tube (`mesh::unit_tube`, 32 triangles): 768 triangles per
cable. The polyline's largest gap from the curve is `sag_m / 24²`: 3.5 mm for 2 m of sag, under
a tenth of the default tube's width. Each piece reaches a tenth of a radius into its
neighbours (`JOINT_OVERLAP`), so that a bend shows no notch on its outside.

## How it is drawn

`gamecraft_render::cables::plan` is GPU-free: every cable of the world, grouped by colour, with
the instance matrix of each of its pieces (`translate(start) × turn(+Y → the piece's
direction) × scale(2r, length, 2r)`), and the sentences about the cables that are not drawn.
The renderer makes one item per colour with those instances (`renderer.rs`, `Scene::cables`).
The item has no end distance, so the far levels of the cells never take over from it: a cable
is never swallowed by a merged mesh it is not part of.

Between rebuilds, `WorldRenderer::move_cables` looks at the cables of the last build alone on
every sync (`cables::now`): each cable and the entities its ends belong to are looked up, and
the instances that changed are handed to the renderer, as a character's body follows the
character. A world without cables costs a sync nothing. A cable entity is in the sync's key by
its component (its ends, sag, radius and colour): changing those, or adding or removing a
cable, rebuilds the scene. The positions are not in the key: an entity that is only a cable
keeps its pose out of it, and the end entities are not part of it at all, so a bare pole that
moves, turns or scales takes the cable with it without a rebuild (a pole with a shape rebuilds
the scene when it moves, as any shape does). A cable that cannot be placed keeps its place in
its item, collapsed to a tube a tenth of a millimetre across: the groups never change between
rebuilds, only their instances.

## What it does not do

- It collides with nothing: a character walks through a wire, and `query.raycast`,
  `query.line_of_sight` and projectiles ignore it. A rope bridge with a deck is a road.
- The simulation never reads it. A cable is in the state hash only as document text (a world
  with another sag is another world); a world without cables keeps its text and its hash.
- It has no level of detail: a cable a few hundred metres away is thinner than a pixel and may
  shimmer. A screen-space minimum width is a renderer feature (VisionCraft), not an
  adapter's.
- Its ends are points, not sockets: a cable cannot hang from a model's named socket
  (`attachments.md`). Give the end entity's offset by hand until that is needed.

## Tests

`gamecraft-world`: `tests/cable.rs` (the file with and without cables, the checks naming the
field, the ends in turned and scaled frames, an end that moves or is gone).
`gamecraft-render`: `src/cables.rs` (the sag point, the pieces end to end, a cable that follows
its end, the groups and the sentences, all without a GPU) and `tests/cables.rs` (a GPU: a red
cable is drawn, follows a moved end without a rebuild, and is not drawn when the end is gone;
the pictures are in `out/render-cables*.png`). `gamecraft-engine`: `tests/cables.rs` (the
commands, the file, `component.list`, a ray and a walker through a wire, the game master while
playing, the hash of a world without cables).
