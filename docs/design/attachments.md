# Attachments

A model mounted on a named socket of another model: a sight on a rail, a suppressor on a
muzzle, an optic on a riser mount that is itself mounted. Status: built 2026-11-26 (roadmap item
14). Decisions in `decisions.md` (*Attachments are a tree on the model component*).

## The recipe

A model's mount points are glTF nodes named `socket_<name>` (`socket_rail_top`,
`socket_muzzle`). The node's position and full rotation are the mount's frame: an attachment's
origin is where it meets the socket, its local +Y is the outward normal and its +Z runs along
the parent's length. What each asset's sockets are is derived data, measured by the host as the
bounding boxes are ([`Socket`], `World::set_model_sockets`); a node not in the scene has no
place and is no socket.

**What a mount hides.** A socket declares the nodes of its model that are not drawn while
something is mounted on it, in its node's `extras`:

```json
{"name": "socket_muzzle_thread", "translation": [0.9, 0.03, 0], "extras": {"gamecraft": {"hides": ["muzzle_compensator"]}}}
```

A name hides the node so named, the levels of detail of its object (`muzzle_compensator_LOD0`,
`_LOD1`, `_LOD2`: the name with a `_LOD<n>` suffix, as the levels are grouped) and everything
below them, so the part stays hidden when the level switches; a node without a name goes by its
mesh's name. Taken off, the mount hides nothing. The declaration is derived data like the
socket's frame: the host measures it with it ([`gamecraft_project::inspect`]), it is in no file
of the world and nothing changes in the state hash. A socket hides at most 32 names of 128
bytes; what is broken in a declaration is a warning of the model (`asset.list`, with the ones
about a broken set of levels) and hides nothing. `asset.list` names a model's nodes (`nodes`)
and what each of its sockets declares (`hides`).

**A key nobody reads is a note.** A socket node's `extras.gamecraft` may carry other keys
than `hides` and `covers` (and what any node may declare: `hold`, `reticle`, `material`): a
pack keeps its own notes beside its data there, the hand a socket is for, where its numbers
came from. The engine does not read them and says so **once**, by `model check`, under the
node (`nodes[].notes`: "`extras.gamecraft.hand` is not read by the engine"); no picture, no
window and no `asset.list` warning mentions them (2026-12-04, a game's request: four lines a
picture for a weapon with two sockets). A key that looks like a misspelling of one that is
read, `hides` or `covers` within one letter whatever its case (`hide`, `Cover`, `civers`),
still warns, with the nearest name: ``did you mean `covers`?``.

**What a mount covers.** A socket also declares the other sockets of its model that a mount on
it covers while it is there, in the same form:

```json
{"name": "socket_rail_top_rear", "translation": [0, 0.083, 0.038], "extras": {"gamecraft": {"hides": ["rear_sight"], "covers": ["rail_top"]}}}
```

A carry handle mounted on the rear stretch of a top rail lies over the whole rail: while it is
there, nothing mounts on `rail_top`. Covering is mutual: while something sits on `rail_top`,
nothing mounts on `rail_top_rear` either, whichever was mounted first. `attachment.add` refuses
in both cases, naming the mount that is in the way and its path (it comes off with
`attachment.remove`). A socket that declares nothing covers nothing and is covered by none, so a
model without declarations mounts as before. A name must be another socket of the model: one
that is not there, whose node lies outside the scene, or the socket itself is a warning of the
model (`asset.list`) and is left out. A socket covers at most 32 sockets
(`MAX_COVERED_SOCKETS`). `asset.list` says what each socket covers (`covers`), and every answer
about a mount says what it covers (`covers`), as it says what it hides.

An attachment is a model of its own, on the `model` component of an entity:

```json
{"type": "model", "asset": "models/launcher.glb", "attachments": [
  {"socket": "rail_top", "asset": "models/riser.glb", "attachments": [
    {"socket": "top", "asset": "models/optic.glb"}]}]}
```

- `socket`: the mount's name on the parent's model (the part after `socket_`), 1 to 64 ASCII
  letters, digits, `-` and `_`. A socket holds one attachment.
- `asset`: the attachment's model.
- `scale`: on top of the entity's and of every attachment of the chain; written only when not 1.
- `draw_distance`: how far it is drawn from the camera: `"root"` as far as the entity's own model
  (a vehicle's weapon mount stays drawn while the vehicle does, whatever its size), written only
  then. Left out, its own draw distance: its file's, else the rule from its size, never beyond
  its root's.
- `attachments`: what is mounted on this attachment's own sockets, written only when there is
  one: the tree reads as it mounts.

A mount is at most **8 levels deep** (`MAX_ATTACHMENT_DEPTH`) and an entity carries at most
**64 attachments** (`MAX_ATTACHMENTS`). A world without attachments keeps its text and its
hash: the field is written only when there is one. Prefab overrides replace the whole component,
attachments included, as for any component.

**A mount looked through.** An attachment may be a thing the character looks through:
binoculars, an optic that magnifies, a compass held up. Its `held_view` (a field of the
attachment in the document, `attachment.add {held_view}`) says how the first-person view
narrows, what it lays over the picture and which compass card and readouts it shows; the
window's `raise_held` action raises it. The images it names are assets of the pack like a
decal's. `design/held-weapon.md`, *Held view*.

## Gear on a character

Built 2026-12-01 (`design/characters.md`, *Drawing*): a character's attachment whose model is
**skinned on the canonical skeleton** (a uniform, a vest, boots) is gear worn on the skeleton.
Its `socket` only says who wears it: the item is drawn in the **wearer's frame**, not on the
socket's, and its joints take the **wearer's palette**, remapped by joint name; the body
regions it covers fully are declared in the gear file (`asset.extras.gamecraft.gear.hides`)
and not drawn while it is worn. A **rigid** attachment on a socket under a joint
(`socket_head`, `socket_hand_r`) follows the joint when the body is posed: the socket's frame
moved by how far the joint moved from its rest. On a body that is not posed (no rig, no
posture handed over) a mount stands as it always did. Nothing of this is in a document or a
hash: it is how the picture draws the same attachments.

## Where it lands

The attachment's frame is composed in `f64` through `glam`'s `libm` maths, the same bits on
every platform (`gamecraft_world::attachments::place`): the entity's frame (its position, yaw
and scale, the model's scale), then for each attachment of the chain the socket's frame in the
parent's asset and the attachment's scale. The answer gives the position, the rotation as the
turns alone (the entity's yaw and every socket's turn, multiplied: read back from the frame it
would be wrong wherever a scale per axis meets a turn that is not a right angle), and the
scale along the attachment's own axes as the lengths of the frame's axes when they are at
right angles to each other. When they are not (the entity scaled per axis, a socket turned by
another angle than a right one), there is no such scale: `world_scale` is `null` and the frame
itself is right all the same. The same in the glTF: a socket's turn is the turns of its node
chain, whatever scales stand above it.

The simulation treats an attachment as part of its root entity: what it declares of a collider
and a mass is the root's (*A mount's collider and mass*), and what it declares of the factors of
a weapon changes the shots fired with it and the view that aims them (*What an attachment
changes about its weapon*). The state hash covers the document, so a world with attachments
hashes as it reads.

## Asking and changing

- `attachment.list {entity?}`: the mount trees, of one entity (answered even when nothing is
  mounted on it, with an empty tree) or of every entity that has attachments; each attachment
  with its `path` (the chain of socket names from the entity's model), where it landed, how far
  it is drawn (`draw_distance`), the sockets its own model has and what is mounted on those;
  `hides` of each attachment is what it hides on the model it is mounted on (its socket's
  declaration), `covers` the other sockets of that model it covers while it is mounted (its
  socket's declaration too), `hidden` of the entity's model and of each attachment's own model
  the nodes hidden on it now.
- `attachment.add {entity, path?, socket, asset, scale?, draw_distance?, collider?, mass_kg?,
  silences_db?, held_view?, recoil_scale?, sway_scale?, aim_zoom?}`:
  mounts a model on
  `socket` of the attachment at `path` (the entity's own model when empty). The socket must be
  one the parent's model has (the error lists them) and free. A socket is named by the part
  after `socket_` (`rail_top`) or by its node's own name (`socket_rail_top`), in `socket` and in
  every name of a `path` of this command and the next two; the document keeps the short name.
  Nor may the socket be covered (*What a mount covers*): refused, naming the mount that is in
  the way and its path, when a mount sits on a socket that declares it covers this one, or on a
  socket this one covers. The answer says what it hides (`hides`) and what it covers (`covers`),
  as `attachment.set` does for the mount it swaps.
  An asset whose sockets were not measured (a world opened alone, without its pack, or a model
  no open pack provides) is an error saying so: the sentence attachment.set gives when it
  refuses such a model, which it does whether or not the swapped attachment holds anything.
  The answer says where the attachment landed and what it hides (`hides`), as
  `attachment.set` does for the mount it swaps.
  `draw_distance` is `own` (the default) or `root`; anything else is refused, naming the
  parameter. `collider` and `mass_kg` give the mount a box and a weight of its own
  (*A mount's collider and mass*); `silences_db` a suppressor's silencing; `held_view` a view
  of its own; `recoil_scale`, `sway_scale` and `aim_zoom` say what it changes about its weapon
  (*What an attachment changes about its weapon*).
- `attachment.set {entity, path, asset, scale?, draw_distance?, collider?, mass_kg?,
  silences_db?, held_view?, recoil_scale?, sway_scale?, aim_zoom?}`: swaps the
  model, and sets the scale, the draw distance, the collider, the mass, the silencing, the view
  and the factors when one is given (`collider: null`, `mass_kg: null`, `recoil_scale: null`,
  `sway_scale: null` and `aim_zoom: null` take them off); what it holds stays on its sockets, so
  the new model must have them. A model without them is refused by name (with the sockets it has); a
  model whose sockets were not measured is refused too. A path has at most 8 names and
  addresses the deepest attachment; nothing mounts on it.
- `attachment.remove {entity, path, cascade?}`: refused while the attachment holds attachments
  of its own, or takes them along with `cascade: true`.

## A mount's collider and mass (2026-12-06)

An attachment may declare a **collider** and a **mass**: `collider: {size: [x, y, z], offset?}`
and `mass_kg`, on its `Attachment` in the `model` component, written only when set (so a world
without them keeps its text and its hash). `attachment.add` and `attachment.set` take both; the
answers of `attachment.add`, `.set` and `.list` say them when they are there.

- **The box** stands in the attachment's frame, where the socket puts it (*Where it lands*):
  `size` metres along the attachment's own axes, each scaled by the chain (the entity's scale,
  the model's, every attachment's of the path), `offset` metres from the socket in the same
  axes. Each size is 0.001 to 10000 m (`SHAPE_SIZE_MIN_M`, `SHAPE_SIZE_MAX_M`), an offset
  within 1000000 m of the socket, a mass 0.001 to 1e9 kg (`BODY_MASS_MIN_KG`,
  `BODY_MASS_MAX_KG`): the world's validation refuses the rest by field name
  (`collider.size[0]`, `mass_kg`), and so do the commands, naming the parameter.
  `gamecraft_world::visit_colliders` and `visit_colliders_below` walk them without allocating:
  the first in the world's frame (a ray, a fixed solid), the second in the entity's own (a
  rigid body is built from them, as from the entity's `shape`).
- **The root's collision is the union** of its own collider and its attachments' boxes, own
  boxes first: `World::model_boxes_described` gives each box with the material it is made of
  and, for an attachment's, its path. Everything that meets a model's boxes meets them, without
  a rule of its own: a character stops at a bayonet's tip and not at the rifle's box, a round,
  `query.raycast` and `query.shape_cast` hit a long suppressor ahead of the muzzle, and the
  navigation mesh, the sound and the spatial index take them as the model's. What hit an
  attachment's box names it by its path, the socket names from the entity's model down
  (`["rail_top", "top"]`): `attachment` in a `query.raycast` and `query.shape_cast` answer and
  in `blocked_by` of `query.line_of_sight`, and in the `hit` event of a round (a trigger can
  tell a hit on a can from one on the rifle). A box is a box: a mount that needs another shape
  declares the box around it.
- **The mass is the root's.** A rigid body of a model gets one more collider on its rigid body
  per attachment box, carrying that attachment's `mass_kg`, so the physics sums both: `sim.state`
  lists the body's `mass_kg` and `centre_of_mass`, and a vehicle tips and grips by where that
  lies (the oracle below). A mount with a box and no mass only collides. A mount with a mass
  and no box is weighed only by a character that carries it (next point): a body hangs a mass
  on a collider. A fixed solid's mounts weigh nothing, as the solid does. A body holds at most
  64 mounted colliders, as an entity holds at most 64 attachments. What a **character** carries
  counts the same masses: `Model::carried_mass_kg` sums the mount tree of what it holds, so a
  loaded rifle sways and tires through the existing load curve (`design/characters.md`).
- **It moves with its socket, deterministically.** The colliders are part of the root's rigid
  body, or of the fixed solid rebuilt when a command moves the root; nothing is stepped
  separately, so there is no second state to keep equal across platforms. The body with its
  mounted colliders is in the state hash as every body is (`gamecraft-wasmcheck`,
  `attachment-body`: the same bits natively and as wasm).
- **While a simulation runs** the commands act on the running world and the root's body is
  built again at once: `attachment.add`, `attachment.set` and `attachment.remove` on a body
  change what it weighs and where its centre of mass is in the same step. A body that comes to
  weigh more than a character can shove (100 kg, `CHARACTER_PUSH_MASS_KG`) with its mounts is
  one a character leans on rather than pushes.
- **Oracles** (`gamecraft-sim` `models` and `bodies`, `gamecraft-engine` `attachments`,
  `gamecraft-wasmcheck` `attachment-body`): a character walking into a rifle with a bayonet
  stops 0.4 m sooner, at the tip, with the rifle's own collider there or not; a ray and a round
  at a suppressor hit it 4.8 m away and name `["muzzle"]`, a ray through the rifle's own box
  names nothing; a 100 kg car with a 200 kg rack weighs 300 kg with its centre of mass at 0.9 m
  instead of 0.5 m, and tipped 35 degrees it falls onto its back while the bare one lands on
  its base (a box tips past the angle from its bottom edge to its centre of mass: 45 degrees
  against 29); the mount taken off, the body is 100 kg about its middle again. `panic_hunt`
  runs the new parameters with adversarial values.

## What an attachment changes about its weapon (2026-12-08)

An attachment may declare three **factors** of the weapon it is mounted on: `recoil_scale`,
`sway_scale` and `aim_zoom`, on its `Attachment` in the `model` component, written only when
set (so a world without them keeps its text and its hash). Each says what the mount *leaves*,
so factors multiply:

| Field | What it multiplies | Range | An example |
|---|---|---|---|
| `recoil_scale` | the kick of each shot of the launcher of the entity it is mounted on | 0.1 to 10 (`MOUNT_FACTOR_MIN`, `MOUNT_FACTOR_MAX`) | a muzzle brake or a foregrip: 0.8 |
| `sway_scale` | the wander of the sight line of the character that shoots that launcher | 0.1 to 10 | a bipod: 0.6 |
| `aim_zoom` | the field of view of the aim while the shooter aims, through the tangent | 1 to 50 (`LENS_MAGNIFICATION_MIN`, `LENS_MAGNIFICATION_MAX`) | a telescopic sight: 4 |

`attachment.add` and `attachment.set` take the three; the answers of `attachment.add`, `.set`
and `.list` say what a mount declares. Out of range, or not a number, the world's validation
refuses it by field name (`model.attachments[0].recoil_scale`) and the commands refuse it,
naming the parameter.

- **Why these three.** They are what real equipment changes and what the simulation already
  computes in one place each: the kick a shot gives (`weapon::kick_of`), the amplitude of the
  sight line's wander (`Sim::sway_amplitude_mrad`, which the shots and the window's camera
  both follow) and the aimed view's field (a lens's formula). Anything else a mount changes
  (its accuracy, its zero, a bipod's stance rule) has no such single place yet and waits for
  the pack that needs it (`decisions.md`, 2026-12-08).
- **How they combine.** The factors of every mount of the weapon's tree multiply, each mount
  and then what is mounted on it, in the order of the file, starting from 1
  (`gamecraft_world::Factors::of`): the bits of a product depend on its order, and this one is
  fixed (0.17 x 0.7 x 0.91 is not 0.17 x (0.7 x 0.91)). A declared number that is not finite
  or not above 0 is skipped, so a world built in code cannot poison a shot. A mount that
  declares nothing, or a factor of exactly 1, leaves every number it touches as it was, to the
  bit: no pinned hash of a world without such a mount moves.
- **With a rest.** A launcher's own `rest` ([`ballistics.md`](ballistics.md), *A rested
  weapon*) multiplies the kick and the sway once more while it is rested, the product no less
  than a tenth; the factors said here stay the mounts' own.
- **Whose weapon.** The tree is that of the launcher that acts for the shooter
  (`Sim::launcher_of`): the mounts on the shooter's own `model` when it shoots its own
  launcher, those on the `weapons` slot in its hands, or those on the `model` of the kit item
  it holds. A gunner serving a ring mount shoots the mount's launcher and has none.
  `Sim::weapon_factors` gives the three of an entity, read from the document every time it is
  asked: while the world plays, a mount added, swapped or taken off counts from the next shot,
  the next tick's sway and the next frame.
- **The kick is scaled after it is drawn.** The draw (`weapon::kick_of`, the same for the same
  world, shooter and shot number) is multiplied by the factor where the kick is stacked, so the
  recovery (`recovery_s`) is the launcher's as before and a kick is hashed as every kick is: a
  0.8 mount gives four fifths of every shot, to the bit, and a burst climbs by the same closed
  form with the smaller kick.
- **The sway is scaled in its amplitude**, so a shot and the window's camera stay on one line:
  a 0.5 mount halves the wander of the sight line exactly.
- **The zoom goes through the tangent**, as a lens's magnification does
  (`held-weapon.md`, *Magnification*): the tangent of half the aimed field is divided by the
  zoom, met along the aim's way (`1 + (zoom - 1) x aim`: nothing at the hip, the whole of it on
  the sights), over what the aim, a lens and the focus left of the field
  (`gamecraft_render::held::fov_zoomed_deg`). So a 4x sight leaves 16.95 degrees of the 61.6
  an aim leaves of a 70 degree view and shows an object four times as many pixels (a quarter of
  the *tangent*, not of the degrees), a lens and a mount multiply, and the field is never
  narrower than the 5 degrees a camera has. The window does it for the player, `view.render` for
  the character it follows in the first person (`RenderRequest::aim_zoom`), from what the
  simulation says of the weapon: there is no second state to keep in step.
- **Answers.** `sim.state` and `entity.get` carry `attachment_factors {recoil_scale,
  sway_scale, aim_zoom}` for a character while the world plays, only while a mount of its
  weapon declares a factor; `entity.get` says the same of a weapon asked by its own id (the
  model's mounts, combined), playing or not.
- **Oracles** (`gamecraft-sim` `attachment_effects`, `gamecraft-engine`
  `attachment_effects`, `gamecraft-render` `held`, the window's `held` tests, the automation's
  `render`): twelve shots through a 0.7 mount read 70 % of the bare kick, up and sideways, and
  two mounts of 0.8 and 0.5 give 0.4; the burst climbs by the closed form with 1.4; the sway of
  a 3 mrad rifle is 1.5 mrad through a 0.5 mount, the offsets halved to the bit, and the rounds
  leave along the narrowed line; the zoom of a tree multiplies and is 1 without one; a mount
  that declares 1 for everything shoots as the bare weapon, kick, sway and rounds tick by tick;
  a mount taken off between two ticks is let go from the next; through the commands a command
  shot reads 1.4 where the bare one reads 2, `sim.state` says `{0.7, 0.5, 8}` of a rifle with a
  2x sight and a 4x optic and 2 once the optic is off; in the window a click of aim narrows the
  view to 16.95 degrees through a 4x mount and leaves it at 61.6 through one of 1. `panic_hunt`
  runs the new parameters with adversarial values.
- **Not in it:** a suppressor's `silences_db` is a sum of decibels as it was, and still only
  silences a launcher on the shooter's own `model` (see *Open*).

## The picture

An attachment is drawn as its own item at the socket's full rotation (the entity itself only
turns about +Y until full orientation, M3), with the levels of detail of its root entity's
model: it changes level where that model does, at the root's switch distances (what the root's
component says, else its file, else the rule from the root's size), never at those of its own
extent (a gun mounted on a vehicle used to go to its coarse level at 6 m while the vehicle kept
its finest). It has no distances of its own in the data: its draw distance is its file's, else
the rule's for its size, and never beyond its root's, unless the attachment says
`draw_distance: "root"`: then it is its root's, whatever the attachment's size (2026-11-27, a
game's builder: a vehicle's weapon mount is drawn while the vehicle is). A level the root has no
distance for (an attachment with more levels than its root) keeps its own. On a character it
follows the character between ticks as the character's own model does, on the frame that model
is drawn in, and lies with it when it is down. A model that cannot be drawn (missing or
broken) is a small magenta stand-in: at the entity for its own model, on the attachment's
socket for an attachment, as the engine places it. A model is drawn where its
entity stands. A script that shows an attachment alone, as a model of its own put up in the air,
sees a small, flat, dark copy of it on the ground below: that is its shadow from the sun, where
the sun sends it, not a second item (`attachment.list` and the picture's `stats` say what is
mounted and drawn). The host hands a renderer the files of the attachments' models as it does the
entities' own models (`view.render`, the window): with the first picture, and again for every
entity that changed since the last one, so a mount added, swapped or nested after a picture has its
file at the next; it names the ones no pack provides in the same sentence, and `asset.list` counts
an entity as using what is mounted on it.

**A mount in a far level (2026-12-06).** The far levels of a cell (HLOD) merge the entity's
model and the mounts of it that are still drawn where the merged mesh takes over: one drawn as
far as its root (`draw_distance: "root"`, or its own distance reaching its root's) is in the
merged mesh, at its socket, from its coarsest level, with the nodes the mounts on it hide left
out, merged like the model's own parts. The cell's content says the mounts it merged, so a mount
added, swapped or taken off makes the level again (`attachment.add`, `.set`, `.remove`). A mount
with a draw distance of its own that ends before the take-over is not put back far away: the
merged mesh shows what the picture showed just before, and it is not drawn on towards that
take-over either, it ends where its own distances say (a root's item whose distances are the
rule's is drawn on until there). Since 2026-12-26 the same holds for the root itself: a model
whose draw distance is given in metres and ends before the take-over is in no merged mesh, and no
mount on it is either. What a character carries is in no far level: a character moves,
and its items follow it (`gamecraft-render`'s `attachment_far` test, with the still
`attachment-far.png`).

**Its maps are its asset's.** An attachment draws with its asset's own materials, uploaded once
per asset: its base colour, normal, metallic-roughness and occlusion maps, from the pack's texture
store or embedded in the file, shared by every entity and attachment that shows the asset. A
mounted model that seems to draw in its base colour only is its data, as a rule: a base colour map
that is one colour where the model's UVs lie shows no detail, mounted or not (a material that lost
its map would draw white, since such a file gives no base colour factor).
`apps/gamecraft-cli/tests/attachment_textures.rs` holds that the maps arrive, from the store and
embedded, for a mount made after a first picture.

A node a mount hides is not drawn at any level of detail, nor in the merged far level of its
cell. The same asset with other nodes hidden is another item: its file is read again without
them and the parts that are left are uploaded with the model's own materials and textures, once
per set of names; two launchers of one asset, one with a suppressor and one without, each draw
their own parts. A model of which the mounts hide everything draws nothing.

## A socket under a joint

A model with skins (a character: `characters.md`) has joints among its nodes. A socket node
that lies under a joint, or is one (`socket_hand_r` under `hand_r`), is measured with the joint
it lies under: `Socket.joint` is the joint's name and `Socket.local` the socket's frame in the
joint (its position and rotation, so that the joint's model-space transform followed by the
frame is the socket's). `attachment.list` lists them per model under `under_joint`
(`{socket: joint}`). A mount is placed by the socket's place in the model as before; a rigid
item on a bone socket of a posed body follows the joint since M6 (`characters.md`, *Gear on
the wearer*), and `attachment.posed` (2026-12-04, a host command beside `view.render`, since
only a renderer poses a body) says where the pose puts each socket now, beside its rest
frame: the joint's transform under the animation and the weapon pose, then the socket's frame.

## A reticle

An optic's dot is not a crosshair on the screen. A red dot is a collimated image: it appears at
infinity along the sight's line, and only through the lens. The optic's model says where both
are, on one node whose `extras.gamecraft` declares the reticle (2026-11-28; `decisions.md`, *A red
dot is a collimated reticle drawn on the sight's axis*):

```json
{"name": "reticle", "translation": [0, 0.034, -0.039], "extras": {"gamecraft": {"reticle": {
  "shape": "dot", "radius_moa": 2, "color_srgb": [255, 40, 30], "brightness": 0.8,
  "aperture_m": 0.013}}}}
```

- The node's origin is the **centre of the lens** and its **-Z is the sight's line**, from the
  eye towards the target (glTF's forward); its x and y are the axes of the lens's plane. The node
  may be an empty one or the lens's own mesh.
- `shape`: `dot`, the only shape. One that is not known is a warning, and no reticle.
- `radius_moa`: the dot's radius in minutes of arc (2 is 5.8 cm at 100 m), 0.25 to 120. An
  angle, so the dot covers the same share of the view at every distance. Default 2.
- `color_srgb`: `[r, g, b]`, three whole numbers 0 to 255. Default `[255, 40, 30]`.
- `brightness`: 0 to 1. Default 0.8.
- `aperture_m`: the clear radius of the lens, metres in the asset's own axes, 1 mm to 10 cm: the
  dot is seen while the eye is within it. Left out, the node's scale is taken: the smaller of the
  two axes of the lens's plane (a node scaled to 13 mm is a lens of 13 mm). A node that is
  neither is a warning and no reticle: give the radius.
- `focus_zoom` and `focus_steady`: how the view focuses through the optic while the aim button
  is held past a click (`held-weapon.md`, *Focus*): the share of the view's field of view that
  is left, 0.3 to 1 (1: no zoom, a red dot the game decides should not zoom; default 0.67, an
  estimate), and the share of the weapon's sway that is left then, 0 to 1 (default 1: no
  change). Either that is out of its range or not a number is refused: a warning names the
  field and the default is used.
- What the lens is as a **telescope** (2026-12-04, `held-weapon.md`, *Magnification*):
  `magnification` (1 to 50; left out, 1), `field_of_view_deg` (the true vertical field, 1 to
  120; left out, the field comes from the magnification), `reticle_image` (a PNG with alpha,
  its path inside the pack's `assets/`: the reticle, drawn fixed in the sight in place of the
  dot), `eyepiece_diameter_m` (0.002 to 0.1 m: the view ends in a dark round edge of that
  diameter seen from the eye relief) and `eye_relief_m` (0.01 to 1 m: the optic's own, in
  place of the hold's). Each left out is not declared; one out of its range, not a number or
  not the path of a `.png` inside `assets/` is refused: a warning names the field and it is
  left out. A lens that declares nothing of these is no telescope: `asset.list`'s `held.lens`
  is null for it, and its `reticles` entry carries only the fields it declares. A telescope
  with no `aperture_m` and no scale has the lens of its eyepiece (half its diameter); with a
  `reticle_image` it draws no dot.

Every field left out takes its default. A field that is broken is a warning that names it, and
the nearest value is used; a reticle that cannot be drawn is a warning and none. The declaration
is derived data, as the sockets are: read with them in one walk
(`gamecraft_project::lod::declared`), in no file of the world and in nothing of the state hash,
and nothing in the simulation moves for it. `asset.list` reports each reticle with its node, what
it says of the dot, and where the lens is (`position`) and which way the sight looks (`axis`), in
the asset's own axes, and its focus (`focus_zoom`, `focus_steady`). A model declares at most 8. The first of them is the optic's lens, the
`lens_m` of its `held`: a held weapon is aimed on it (*Held weapon*), and an optic none of
whose reticles can be drawn has no lens.

**The picture.** The renderer draws the dot of every optic it draws, an entity's own model or an
attachment, a character's included, when the camera's eye is within the lens: the line from the
eye along the sight's line must cross the plane of the lens inside the aperture. One round point
is then drawn where that line meets the far distance, so it stays on the same far point however
the eye moves behind the lens (there is no parallax) and leaves at the lens's edge; an eye in
front of the lens, or out of it, sees none. For the depth test the point is on the lens's plane,
so whatever stands between the eye and the lens hides it (a rear cap) and whatever is behind the
lens does not (the target); a lens nearer than the near plane has its point just beyond it, on
the same sight's line. Its radius is the angular one in pixels, its colour the declared one. A
frame and a picture both draw it. The screen crosshair (`view.crosshair`) is another thing: a
realism-first world switches it off.

Two simplifications, for as long as VisionCraft's overlay is what it is at the pinned rev: the
dot is alpha-blended onto the tone-mapped picture with its brightness as alpha, not added to the
light of the scene; and nothing cuts it to the lens's silhouette: a dot is drawn whole while its
centre is within the lens, which for a dot of a few minutes of arc (a tenth of a millimetre at
the lens) is exact to far under a pixel. A reticle on a node that a clip moves stays at its rest
frame; the kick of a shot moves it with its model.

## Open

- Full orientation of entities (M3), so the simulation can reason about attachments too.
- What else an attachment changes about its weapon, besides its silencing (`silences_db`,
  2026-11-29), its collider and mass (built 2026-12-06, *A mount's collider and mass*) and its
  factors (built 2026-12-08, *What an attachment changes about its weapon*): its accuracy, its
  zero, a bipod's stance rule. Each goes where the simulation already computes it, when the
  first pack needs it.
- A `silences_db` mount on a kit weapon's model or on a `weapons` slot does not silence today:
  `sound::shot_level_db` reads the shooter's own `model` only. `Sim::weapon_factors` shows where
  the rule fits.
- The picture through an `aim_zoom` mount whose model declares no lens (`held-weapon.md`,
  *Magnification*): the view narrows, but the eyepiece vignette and the leaving-out of the
  shooter's own weapon stay with the lens's declaration (`extras.gamecraft.reticle`).
- Attachments in the merged far levels (built 2026-12-06 for a mount drawn as far as its root,
  *The picture*): a mount with a draw distance of its own ends there and is not put back far
  away. What a character carries in the first person is held
  relative to the eye since 2026-11-28 (`held-weapon.md`), so aiming brings the eye within the
  lens and the dot shows; a character's model with several things mounted draws them all on the
  one held frame.
- Animation of a model's nodes (roadmap item 13).
