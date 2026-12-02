# Named clips driven by the simulation

A model's clips are found by name and started by what the simulation says happened, at the
simulation's speed: a game's detailed weapon, made in Blender and exported as glTF, brings its
own shot cycle, reloads and selector, and the engine plays each when its launcher does the
thing, stretched to the launcher's own numbers. Nothing of it is simulation: the clip is the
picture's, and the state hash does not move. Built 2026-12-02 (M6, *Named clips driven by the
simulation*; `decisions.md`, *Clips are the picture's, fitted to the simulation's numbers*).
The keyframe maths is `animation.md` (*Weapon animation without a skeleton*).

## The names

A game and the engine agree on these names (`playback::Clip`); a model is free to have any
other clip too, which a host plays by name.

| Clip | Started when | Fitted to |
|---|---|---|
| `fire` | a shot left the launcher (`sim.step` `shots`: `fire`) | `rate_s` |
| `reload_empty` | the magazine ran empty and the reload began (`shots`: `reload`), when the model has this clip | `reload_s` |
| `reload` | the same, when the model has no `reload_empty` | `reload_s` |
| `dry` | the trigger was pulled on an empty magazine (`shots`: `dry`) | nothing |
| `selector_<mode>` (`selector_semi`, `selector_auto`, ...) | a change of fire mode | nothing |
| `charge`, anything else | a host plays it by name ([`WorldRenderer::play`]) | what the host gives |

- Every model of the entity that has the clip plays it (its own and its attachments): a
  launcher on a mount whose model has `reload_empty` plays that while the weapon under it
  plays `reload`. A model without the clip plays nothing and nothing is said (the rule of
  `animation.md`). On this base the simulation reports a reload only when the magazine ran
  empty, so a reload is always the empty one; a tactical reload (rounds left) would be a
  second event, and the mapping is ready for it (`playback::Shot` gains a variant).
- **A launcher has no fire modes on this base.** The `selector_<mode>` name is agreed and
  [`Clip::selector`] makes it; a host that knows a fire mode change plays it. When the
  simulation gains fire modes, their change is an event like `dry` and maps to the name.
- `asset.list` lists a model's clips (`animations`: name, duration, channels), its nodes and
  its levels, which is the model check of today.

## The fit rule

A play of what a launcher did carries the launcher's numbers (`playback::Cycle`: `rate_s`,
`reload_s`), and the clip runs under [`playback::fit`]:

- a clip **longer** than the simulation's duration is **sped up** to end with it: a 0.12 s
  `fire` on a launcher of `rate_s` 0.075 runs 1.6 times as fast and is over at 0.075 s; a
  3.0 s `reload` on `reload_s` 2.4 ends at 2.4 s, and the pose at 1.2 s is the authored pose
  at 1.5 s (half the one is half the other);
- a clip **shorter** than the duration plays **as authored** and holds its last key until the
  duration is over (a cycle's last key is its rest pose): a clip is never played slower than
  it was made, which would look wrong and is a data decision if a game wants it;
- without numbers (no launcher on the entity any more, a clip by name) as authored.

So the pose at a time is a function of the clip, the event's tick, the launcher's data and the
clock, and of nothing else: the same events twice, or a replayed journal (whose `shots` are
the same, tick for tick), give the same pose frame by frame to 1e-9 (`playback.rs`,
`tests/clips.rs`). Nothing enters the state hash: the `shots` of `sim.step` never did, and the
clip is read from the model at the time it plays.

## Parts, levels and sockets

- **Keyframes on the part nodes only**, from frame 0: `bolt_carrier`, `charging_handle`,
  `trigger`, `selector`, `port_cover`, `magazine`, `mag_follower`, `round_top`,
  `round_chambered`, `case`, and whatever else the weapon separates into.
- **A `_LOD<n>` suffix is allowed and matched by the base name**: `bolt_carrier_LOD0`,
  `_LOD1`, `_LOD2` are one part. The reader moves a channel on any level of a part to the
  group's finest node, which every coarser level stands in for (`animation.md`), so **one
  channel drives every level**: a clip authored on `bolt_carrier_LOD0` moves `_LOD1` alike,
  with the same translation at the same time, and a clip that targets a node absent from a
  level (a `charging_handle` that only the finest level draws) is fine: nothing moves there.
  A clip with a channel on two levels of one part keeps the first and says so in `problems`.
- **Sockets** are empty nodes, never drawn, in the model's own axes: `muzzle`, `eject_port`
  (its +X is the ejection direction), `magazine_well`, `sight` (-Z the sight line, as the
  hold's). They are the convention's places, for a pack and its scripts; the engine reads
  `sight` for the hold (`held-weapon.md`) and the others are listed with the nodes. Mount
  points for attachments are the `socket_<name>` nodes of `attachments.md`, another thing.
- The frame is glTF's: Y up, metres, the barrel along -Z as an entity faces, the origin of a
  part at its pivot.

## The example weapon

`examples/models/example-weapon.glb` is made by `tools/models/example_weapon.py` (headless
Blender 5.2 LTS, the version the build server keeps; the same bytes on every run, checked
with `cmp`): nineteen boxes, two levels for the receiver, the barrel, the stock, the grip,
the bolt carrier and the magazine, the four sockets, and the clips `fire` (0.12 s), `dry`
(0.15 s), `reload` (0.9 s), `reload_empty` (1.5 s), `charge` (0.5 s), `selector_semi` and
`selector_auto` (0.25 s), keyed on `bolt_carrier_LOD0`, `charging_handle`, `trigger`,
`selector`, `magazine_LOD0` and `case`. No body, no hands. `crates/gamecraft-render/tests/clips.rs`
reads it, lists what `asset.list` says of it, checks that both levels of the bolt carrier
move with one channel and that the top round rides its magazine, and draws it at the start
and the middle of `fire` (33 px of travel for 10 cm at 1 m, `out/render-example-weapon-{rest,middle}.png`).

## The API

- `gamecraft_render::playback::{Clip, Cycle, Fit, Play, Shot, fit}`; `WorldRenderer::shot(entity,
  shot, at_s, muzzle, cycle)` starts a play of what a launcher did, fitted to `cycle`; `WorldRenderer::play(Play)`
  plays any clip by name. The window reads the launcher's numbers when it keeps a step's
  `shots` (`Game::note_shots`) and hands them over with each.
- A play starts at the event's time (the tick times the step), never "now", and the picture
  at that time shows what a live frame shows then (`animation.md`).

## Open

- A part moved by the simulation's *state* rather than an event (a selector that stays where
  the fire mode put it, a bolt held open on an empty magazine between clips): *Separable
  parts*, `roadmap.md`.
- A spent case or a magazine let fall as its own physics entity: the same item.
- A slower-than-authored clip on request of the data (a `rate` in `extras.gamecraft`), when a
  game asks for it.
