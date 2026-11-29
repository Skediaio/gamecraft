# Characters

A character is a model whose mesh follows a skeleton: crouched, prone, walking, aiming, with a
rifle in its hand and a vest over its torso. GameCraft owns the skeleton, the clips, the
blending, the pose and the protocol; VisionCraft's renderer is asked for linear-blend skinning
and nothing else. Status: **stage 1 built 2026-11-29** (M6, begun out of turn): glTF skins are
read, a skinned mesh is measured in its bind pose and `asset.list` says what a character's file
holds. Nothing skinned is posed or drawn yet (*What is not here yet*). The split between the
engine and the renderer is a proposal the owner has not decided (`decisions.md`, *A game's own
assets* names the content question).

## The rule the picture follows

- **The simulation is authoritative; animation follows.** Position, facing, posture, eye and
  hit volumes are the simulation's (`design/stance.md`). A pose is a pure function of the
  asset, the posture, the motion the host hands over and the clock the picture is drawn with:
  computed for the picture, never hashed, never fed back into the simulation.
- **One skeleton, many meshes, one palette.** A body, a uniform and a vest bound to the same
  joint names share one skeleton. Joints and sockets are referred to by name (rule 7): the
  names, the rest pose, the bone sockets, the body regions and the gear slots are the
  canonical humanoid skeleton's (`design/skeleton.md`, 2026-11-29).
- **The world document holds recipes, not poses.** A skin, a clip and a socket are data of the
  model's file. What follows from them (the bind pose, the bounds) is derived, rebuilt from
  the file and thrown away at will.

## The file

A glTF file with skins, read by `gamecraft_project::skin` (`crates/gamecraft-project/src/skin.rs`)
for both readers of a model: the host, which measures it (`inspect`), and the renderer, from
the stage that draws skins. Nothing of it is in a file of the world.

- **A skin** is a list of joints (nodes of the file, at most 256: the size of a joint matrix
  palette) and, per joint, an inverse bind matrix (`inverseBindMatrices`: a `MAT4` accessor of
  `F32`, one per joint; the identity where the file gives none). Its root is the skin's
  `skeleton` node when that lies above every joint, else the joints' nearest common ancestor.
- **A skinned primitive** belongs to a node with a `skin` and has `JOINTS_0` and `WEIGHTS_0`
  (each a `VEC4`; the joints unsigned bytes or shorts, the weights also floats as the file
  has them): up to four joints and a weight for each vertex. Further sets (`JOINTS_1`, ...) are
  folded into the four heaviest influences, heaviest first, and the weights are renormalised; a
  negative weight is clamped to 0, and a vertex whose weights sum to 0 goes to joint 0. A
  primitive of a skinned node without joints and weights is a rigid one.
- **The transform of a skinned node is not applied** (the glTF skinning rule): the vertices are
  where the joints put them, in the model's own axes.
- **The bind pose** of a vertex is `Σ wᵢ · (IBM[i] · G[i]) · v`, with `G[i]` the joint's rest
  transform in the model's axes, computed in `f64` plain arithmetic in a fixed order of
  operations. It is the pose nothing moves in, so it is where the **bounding box** and the box
  of a **`mesh` collider** of a skinned primitive are measured, as for any model
  (`design/projects.md`). The bounds are derived data the simulation collides with, so the
  state hash of a world that shows a skinned model depends on its bind pose. A file whose
  inverse bind matrices are the inverses of the joints' rest transforms (every usual export)
  binds in the rest pose: its vertices are then, in the bind pose, where the file has them
  (`bind_is_rest`).
- **Everything hostile is a sentence, never a panic**: the skin is refused and its primitives
  are measured and drawn as rigid ones, as before any skin was read. Refused: more than 256
  joints; an inverse bind matrix accessor of another count than the joints, or not `MAT4` of
  `F32`; a matrix or a weight that is not a finite number; `JOINTS_n` without `WEIGHTS_n` or
  the other way round; a set of another length than the positions; a joint index the skin does
  not have; more than 8 sets, or a gap between them; a skin without joints; a chain of joints
  that loops. Said as a warning (`asset.list`'s `warnings`), with the skin's `refused`
  sentence.
- **A socket under a joint** (`design/attachments.md`): a node `socket_<name>` that lies under,
  or is, a joint of one of the file's skins says so: `Socket.joint` is the joint's name and
  `Socket.local` the socket's frame in that joint (its position and rotation, so that the
  joint's transform followed by the frame is the socket's). A joint without a name, or one
  scaled per axis, leaves the socket without a joint and is a warning. `attachment.list` lists
  them per model under `under_joint`. Nothing follows the joint yet: a mount is placed by the
  socket's place in the model, as before.
- **Node animations** (`design/animation.md`) are listed too: `asset.list`'s `animations` gives
  the name, the duration (the last key of the samplers that could be read), the channels and
  how many joints of the model's skins each moves.

## Asking

`asset.list` shows, per model, `skeleton` (`null` for a file without skins):

```
{skins: [{name, joints, root, depth, refused}], joints, root, depth, names, influences,
 bind_is_rest, warnings}
```

`skins` are the file's skins in its order, each with how many joints it declares, its root by
name (`node <index>` for a node without a name), how many levels of joints it has below that
root, and `refused`: why it was refused, or `null`. Over the skins that were read: `joints` how
many there are, `root` their nearest common ancestor, `depth` the most levels, `names` the
first 64 joint names in the order of the file, `influences` the most a vertex has in its file
(four are kept), `bind_is_rest` whether the bind pose is the rest pose, and `warnings` the
sentences (a refused skin, a `skeleton` that is not above every joint, joints without a name).

`attachment.list` gives per model `under_joint`: `{socket: joint}` for the sockets under one.

## What is not here yet

- **Drawing.** The renderer still draws a skinned mesh as a rigid one, with its node's
  transform, as it did before: a character crouched or prone is drawn standing
  (`design/stance.md`, *Not yet*). For a usual export (bind pose is rest pose, the skinned node
  at the origin) that picture agrees with the measured bounds; a file whose skinned node has a
  transform of its own, or whose bind pose is not its rest pose, is measured as this document
  says and drawn otherwise until the renderer reads skins. That stage waits for linear-blend
  skinning in VisionCraft's renderer.
- **The pose** (skeleton maths, the stance pose, blending), **clips by name and the locomotion
  graph**, **foot IK**, **gear on bone sockets** (`Socket.joint`) and skinned gear on one
  palette, **the first-person body**, **levels of detail of skinned meshes**, and the commands
  (`anim.clips`, `anim.state`, `anim.play`, `anim.stop`, `anim.pose`). Each is a stage of M6
  (`roadmap.md`).
- **Content.** The engine's own character is a body a script generates (rule 15, rule 16):
  `examples/characters/base-body.glb`, made by `tools/characters/base_body.py` on the canonical
  skeleton (`design/skeleton.md`); a game's characters, clips and gear are its pack's.
