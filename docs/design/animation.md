# Weapon animation without a skeleton

A model's parts move on keyframes, as glTF stores node animations (translation, rotation and
scale of a node): a slide that goes back, a bolt that turns, a magazine that drops out. Nothing
is skinned: every triangle under an animated node is a rigid part (rule: *Weapon animation
without a skeleton*, roadmap item 13; skinned characters are M6, `characters.md`). Status:
built 2026-11-27.
Decisions in `decisions.md` (*Weapon animation without a skeleton*).

## The file

- An animation of the glTF file is a clip, named as the file names it (else `animation N`). A
  weapon plays the clip `fire` when its launcher fires, `reload` when its magazine runs empty
  (it starts in the tick of the shot that empties it) and `dry` when the trigger is pulled on
  an empty magazine. A model without the clip does nothing; a model with several of these
  clips plays each on its own event.
- The triangles under an animated node (or under anything below one) are drawn by an item of
  their own, in the model's own axes as the rest pose has them. While a clip plays, the item's
  instances are turned by how far the play moved the node and every animated node above it;
  the rest of the model draws as before. A coarser level of detail that stands in for a finer
  node moves with what stands there.
- A channel that is not well-formed (a key without values, a time out of order, a buffer that
  cannot be read, morph targets) is dropped with a sentence in the sync's `problems`; a clip
  without channels is dropped the same way; nothing panics. A channel has at most 100 000 keys
  and a file at most 10 000 nodes for its animation to be read.
- Only the entity that fired plays: other copies of the same model elsewhere stay at rest, and
  every model of that entity plays (its own model and its attachments). A character group's
  copies are found through the place its instance list gives each entry, not through the
  entry's place among the ids: the list leaves a hidden body out (a first-person view's own),
  so the two differ from there on (fixed 2026-11-29, `fix/rows-of`). The hidden body's clip
  poses nobody, and the characters after it in its group play their own, each at its own time.
- The pose is a function of the clock the picture is drawn with: the frame's `time_s` for a
  live frame, the picture's for `view.render`. A picture at a time shows what a live frame
  shows then. A play starts at the time of its event, never "now".

## The shot

- The simulation tells what the launchers did: `sim.step` answers `shots`, for each launcher
  its latest shot of the steps (with the reload it starts when it empties the magazine) or
  else its pull on an empty magazine, with the tick, the time and the muzzle. It is never part
  of the state hash, and whether anybody asks changes nothing.
- The window hands each shot to the renderer ([`WorldRenderer::shot`]): the clips play, a shot
  kicks what fired it and lights a muzzle flash at the point the simulation names.
- **The kick**: what fired turns up 2 degrees and slides back 5 cm, at the top of the kick, on
  a spring of 8 Hz damped by half: back through rest in 60 ms, a small dip the other way, at
  rest from half a second on. It moves what the entity holds (its attachments) and, when the
  entity is not a character, its own model: a mounted weapon. A weapon held in the first
  person is kicked whole, at its root, and its moving parts not again (`held-weapon.md`); its
  flash shows at the weapon's own muzzle. A first-person camera adds the
  same angle to its pitch ([`WorldRenderer::recoil_deg`]). In the model's own frame the
  barrel points along -Z, as an entity faces.
- **The flash**: a point light of 6 000 lm, warm, reaching 12 m, and a quad of 0.35 m that
  glows and faces the camera, at the muzzle. It shows for two frames at 60 a second (one at a
  slower frame rate), casts no shadow, and 16 show at once; 256 are kept. The weapon held in
  the first person is the one exception for the quad: seen from a few tens of centimetres
  behind its muzzle, it spans what 0.35 m spans at 4 m (5 degrees), so it is a small flash at
  the muzzle and not a square in the eye; with no muzzle known, the light alone
  (`held-weapon.md`, 2026-11-29).
- At most 256 clips play at once; a later shot of the same clip on the same entity replaces
  the play. A world that is closed leaves nothing playing.

## The pose of a skeleton

The maths behind a skinned character's pose, built 2026-11-29 (`gamecraft-render/src/pose.rs`,
M6): on the CPU, proven against the simulation's posture, not drawn until VisionCraft skins.
Decisions in `decisions.md` (*The stance pose is fitted to the simulation, and a lean rolls
about the ground under the pelvis*). This section moves to `design/characters.md` when that page
starts.

A skinned model is drawn through a **palette**: one matrix per joint, where the joint stands in
the posed model times its inverse bind matrix, so that a vertex follows the joints it is bound
to and turns about them. GameCraft computes the pose and VisionCraft will only apply it. All of
it is for the picture: nothing reaches a document, a hash or the simulation.

### The file

- A character's file holds one-key clips for its stance: `pose_stand`, `pose_crouch` and
  `pose_prone`, each authored for the notch a stance asked for by name (upright 1, 0.55 and
  0.2: standing tall, the middle crouch, prone up on the elbows) and optionally
  `pose_prone_flat` for the lowest notch (0.1). Any other stance clip comes with its upright
  share, read by the host. A clip puts the feet on the ground at the model's origin, the body
  facing -Z and the eyes on the horizon.
- Without `pose_stand` the rest pose stands in for it. Without the three the file has no
  stance clips and the model is drawn as it always was, by position and facing. What a file
  lacks is said once at load, and so is a notch at whose upright share the head ends more than
  0.2 m from where the simulation puts it (`Skeleton::stance_report`, for the reader of skins
  to put in `asset.list`).
- The joints a stance needs are known by role: the pelvis, the shoulder line, the head, the
  eyes and the legs (hip, knee, ankle), with the centre and the radius of the head in the bind
  pose (the model's stand height) and the limits of the head's turn and of the body's roll (by
  default the simulation's own numbers). The reader that reads skins fills them by name: the
  canonical humanoid skeleton's names (`design/skeleton.md`, *The stance roles*), or a file's
  own through the name map it declares.

### The maths

Each frame, from the posture the host hands over as plain numbers (`Motion`: the upright share,
the lean, the head's yaw and pitch, the simulation's `reach`, the character's height and eye
height), in this order:

1. **Blend.** The key poses left and right of the upright share are blended: translations and
   scales on the line, rotations along the arc. The feet are planted where the two keys had
   their ankles, on the line between them: legs blended joint by joint swing through the
   ground between lying and crouching.
2. **How far the body lies**, read off the pelvis of the blended pose (0 upright, 1 flat): it
   fades the rules for a lying body in and out with the pose, so that nothing jumps where the
   simulation's `reach` begins.
3. **Lean.** The body rolls about the forward axis through the ground under the pelvis by the
   angle that moves the shoulder line 0.35 m sideways (at most 60 % of the shoulders' height,
   so a lying body hardly leans), and the head rolls back to level. The pelvis shifts and the
   legs angle, as a person leaning does. Standing tall at a full lean the head ends 8 cm lower,
   where straight legs cannot make it up, and the body 3 cm lower, to plant the foot of the
   raised hip; at every other notch the height of the head is kept. The simulation's eye does
   not drop.
4. **Look.** The head turns about the model's up for the yaw and about its right for the
   pitch, within its limits.
5. **Shift.** The top of the head (a sphere: its centre carried by the head's joint, plus its
   radius) is brought to `upright × height_m` over the feet: up as far as the legs reach from
   their planted feet, down as far as they fold, and no further down as the body lies (a lying
   body rests as it was authored). A body whose legs are over-extended, as a lean leaves the
   raised hip, comes down until both feet are planted. Along the facing the eyes go to `reach`
   ahead, where the simulation's eye and the head end of its hit capsule are, in proportion to
   how far the body lies.
6. **Plant.** Each leg is solved, by the law of cosines and with the knee towards the body's
   front, back to the ankle its clip planted, the sole as it was; a knee that would go through
   the ground bends the other way.

The model is scaled so that its stand height is the character's `height_m`. The scale and the
shift are one matrix that multiplies the palette; the instance matrix stays what it is. The
palette is `f32` with `libm`: the same inputs give the same bits, and it is never hashed.

### Checked

`tests/stance_pose.rs`, on a mannequin built in code: at each of the nine notches the top of
the head is `upright × height_m` over the feet within 3 cm, for the default character and for
a smaller one the model is scaled to, with the feet planted and nothing under the ground; prone,
the eyes are within 0.3 m of the simulation's; a lean moves the shoulders 0.35 m and the feet
stay; the head looks within 2 degrees of what was asked and stops at its limits; the same
inputs give the same bits; a run that poses every tick hashes as one that never does. Counts
(build server, a debug build): 113 µs per stance pose and palette of 104 joints, 6 656 palette
bytes per character; a hundred characters near the camera are 0.7 MiB a frame.

### Not yet

- Drawing it: palettes per instance in VisionCraft's vertex stage, and the renderer evaluating
  the stance pose per character per frame (the plan's stages 2 and 3, and the rest of 4).
- A model component's own `scale` would multiply the character's height in the picture: the
  renderer part decides which of the two wins.
- The simulation puts a prone body's head end 1.2 m ahead of its feet for the default
  character, shorter than a lying body: the visible feet end about 0.2 m behind the hit
  capsule's foot end. The eyes of a crouch are 0.27 m ahead of the feet the simulation counts
  them over.

## Open

- Only the window hands the shots over. `view.render` and the MCP server have no way to start
  a clip or to show a play: the automation host should feed them the `shots` of the steps it
  runs, or a command should start a clip by name.
- Looping clips (an idle sway), a blend between two clips, a clip that follows a projectile's
  flight, and a sound with the clip.
- A model in the far level of a cell is merged at rest: a play is not seen beyond the cell's
  take-over distance.
- The keyframe maths is a port of VisionCraft's `visioncraft-core` (`keyframes.rs`, MIT,
  `ATTRIBUTION.md`): that crate depends on 3DCraft's, so GameCraft does not depend on it. If
  VisionCraft moves `keyframes` and `playback` into a crate of their own, this becomes a
  dependency and the port goes.
