# Weapon animation without a skeleton

A model's parts move on keyframes, as glTF stores node animations (translation, rotation and
scale of a node): a slide that goes back, a bolt that turns, a magazine that drops out. Nothing
is skinned: every triangle under an animated node is a rigid part (rule: *Weapon animation
without a skeleton*, roadmap item 13; skinned characters are M6, `characters.md`). Status:
built 2026-11-27.
Decisions in `decisions.md` (*Weapon animation without a skeleton*).

## The file

- An animation of the glTF file is a clip, named as the file names it (else `animation N`). A
  weapon plays the clip `fire` when its launcher fires, `reload_empty` (else `reload`) while
  its magazine reloads and `dry` when the trigger is pulled on an empty magazine, each fitted
  to the simulation's duration; the reload follows the simulation's reload from tick to tick
  (`held-weapon.md`, *A visible reload*, 2026-12-04: the phase comes from
  `Sim::reload_of`, so any host at any tick shows it as it is, and a weapon without the clip
  has the sequence played by hand); any other clip is played by name by a host. The names, the fit rule and the parts' naming are
  `clips.md` (2026-12-02). A model without the clip does nothing; a model with several of these
  clips plays each on its own event. A node a launcher names in its `parts`, `ejects` or
  `drops` is **separable** (`Animation::separable`): its prims are a list of their own whether
  a clip moves them or not, so the renderer holds the node on the last pose of a state's clip
  between clips and draws a loose part (the node's mesh, as its own body) on its own; the
  coarser levels of a named part stand in for the finest (`clips.md`).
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
  kicks what fired it and lights a muzzle flash (*The flash*, below). A host that
  has no window to do so with every frame (`view.render`, the MCP server) gets the last
  second's shots from the session (`Session::shots`, `RenderRequest::shots`) and hands them
  over with every picture (`clips.md`, *A host without a window*, 2026-12-08). The window
  takes its shots from that same list, each once (`Session::take_shots`), and a shot `sim.fire`
  fired in the tick the world stands on is in a picture taken before the step that reports it.
- **The kick**: what fired turns up 2 degrees and slides back 5 cm, at the top of the kick, on
  a spring of 8 Hz damped by half: back through rest in 60 ms, a small dip the other way, at
  rest from half a second on. It moves what the entity holds (its attachments) and, when the
  entity is not a character, its own model: a mounted weapon; never a shape, which has no
  model to pose, so a box with a launcher is counted among a picture's kicks (`stats.shots`)
  and draws nothing of it, as in the window. A weapon held in the first
  person is kicked whole, at its root, and its moving parts not again (`held-weapon.md`); its
  flash shows at the weapon's own muzzle. A first-person camera adds the
  same angle to its pitch ([`WorldRenderer::recoil_deg`]). In the model's own frame the
  barrel points along -Z, as an entity faces.
- **The flash**: a point light of 6 000 lm, warm, reaching 12 m, and a quad of 0.45 m that glows
  and faces the camera, at the muzzle. The weapon a character holds flashes at its muzzle as it
  is drawn (its `muzzle` socket, on the posed body, with the kick), standing, crouched or prone,
  near and far, and since 2026-12-24 also when somebody else looks: the simulation's own muzzle
  is at the character's eye. A weapon without a known muzzle, and a launcher that is no
  character, flash where the simulation says. The streak of a round leaves the drawn muzzle too
  and comes onto its true path over 15 m (`effects::converge`). Since 2026-12-22 the quad shows the flash's image
  (`playback::flash_image`): a white-hot body that cools to orange at its rim, four long tongues
  of flame and four short ones, blended over what is behind it, its corners clear; before, a
  plain glowing square of 0.35 m (Salvo's request 113, seen at a vehicle's mount). It shows for
  two frames at 60 a second (one at a slower frame rate), casts no shadow, and 16 show at once;
  256 are kept. The weapon held in the first person is the one exception for the quad: seen from
  a few tens of centimetres behind its muzzle, it spans what 0.45 m spans at 4 m (6 degrees), so
  it is a small flash at the muzzle and not a square in the eye; with no muzzle known, the light
  alone (`held-weapon.md`, 2026-11-29). The flash of a mount fired by the character the view is
  in is as small and shows at the mount's muzzle, never at that of the lowered weapon in its
  hands (`WorldRenderer::mount_shot`, 2026-12-23); that weapon plays no clip and is not kicked
  (2026-12-24), only the gunner's view springs. Each shot's quad is turned about the line to
  the eye and is 0.85 to 1.1 of its width, both drawn from the shot's tick and who fired it
  (`playback::Flash::of_shot`): the shots of a burst show other stars, one shot the same star in
  every picture of it.
- At most 256 clips play at once; a later shot of the same clip on the same entity replaces
  the play. A world that is closed leaves nothing playing.

## The pose of a skeleton

The maths behind a skinned character's pose, built 2026-11-29 (`gamecraft-render/src/pose.rs`,
M6): on the CPU, proven against the simulation's posture, and drawn since 2026-12-01
(`characters.md`, *Drawing*). Decisions in `decisions.md` (*The stance pose is fitted to the simulation, and a lean rolls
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
   the ground bends the other way. The knee keeps its own rotation through the solve (the
   shin swings in the plane of the leg, with no roll about itself), so the shin, drawn from
   the knee by the knee joint's rotation, ends on that ankle however far the clip bent the
   knee.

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

## Clips by name and the locomotion graph

A character's locomotion is a set of clips found **by name**, played by a small state
machine that follows what the simulation says the character does. Built 2026-11-29
(`gamecraft-render/src/locomotion.rs`, M6, stage 5): pure maths on the CPU, drawn since
2026-12-01. Decisions in `decisions.md` (*A character's locomotion clips are found by
name, with eight directions and a declared speed*). Since 2026-12-04 the graph itself is
**data**, a state machine document of `state-machines.md`: the engine's own
`locomotion.graph.json` is the graph this page describes, a pack may replace it or add
others, and the renderer runs it through the evaluator of `gamecraft-world`. This page
keeps the clips and the blending; the format, the evaluator and the pack's side are there.

### The file

- The clips a file holds for its locomotion, and what each is for:

  | Clip | Plays when the character | Band |
  |---|---|---|
  | `idle` | stands still | stand |
  | `walk`, `run` | walks, runs | stand (running is standing only) |
  | `sprint` (optional, since 2026-12-23) | runs at 4 m/s or faster | stand |
  | `crouch_idle`, `crouch_walk` | is crouched, still or walking | crouch |
  | `prone_idle`, `crawl` | is prone, still or crawling | prone |
  | `turn_l`, `turn_r` (optional) | turns in place to its left, its right | stand |
  | `jump`, `land` (optional) | leaves the ground, is back on it | stand |

- **Eight directions.** A moving clip may have variants for where the character moves towards,
  by the suffix of the clip's name: `walk` ahead, `walk_forward_left` (45 degrees), `walk_left`
  (90), `walk_back_left` (135), `walk_back` (180), `walk_back_right`, `walk_right`,
  `walk_forward_right`. Angles are counter-clockwise from the facing; the body itself faces
  where the simulation faces it, so these are strafes and back-steps.
- **What the file says of a clip** is in `extras.gamecraft`: `speed_mps`, the speed the clip
  was captured at (a moving clip plays at the simulation's speed over it), and `loop`; the
  renderer reads it from the file's JSON (`gamecraft_project::skin::clip_extras`), and a host
  may hand it over by clip name instead (`ClipInfo`). A clip without either plays at its own
  rate and loops, unless it is `jump` or `land`, which play once and hold their last key.
- **Clips are in place.** The simulation moves the character; the instance matrix is its, and
  a clip's root is never followed. A standing or crouched clip keeps its feet on the ground
  around the model's origin; a prone one has the feet end at the origin and the body along the
  facing, as the stance pose has (`StanceClips`). A looping clip whose root travels more than
  3 % of the model's stand height over its cycle is said: it must be made in place.
- **Fallback chains.** A clip the file lacks is replaced by the next of its chain. The idles
  end in the stance pose (`last_resort: "stance"`); a moving state whose chain the file has
  none of is never entered, so the body takes its band's idle (`last_resort: "none"`):

  | State | Chain |
  |---|---|
  | stand idle | `idle`, the stance pose |
  | stand walk | `walk`, `idle`, the stance pose |
  | stand run | `run`, `walk`, `idle`, the stance pose |
  | crouch idle | `crouch_idle`, the stance pose |
  | crouch walk | `crouch_walk`, `walk`, `idle`, the stance pose |
  | prone idle | `prone_idle`, the stance pose |
  | prone crawl | `crawl`, `prone_idle`, the stance pose |

  A clip of another band stands or crouches where the simulation has the body lower; the
  sentence says so. The optional clips (`optional: true`: the turns, `jump`, `land`,
  `sprint`) have no fallback and no sentence: without them a turning character plays its idle,
  one in the air what it played on the ground, and one that runs fast its `run`.
- **Said once per asset** (`LocomotionClips::sentences`, for `asset.list`): a clip that is not
  well-formed (it is not played), a `speed_mps` that is not a positive number (ignored), the
  nodes a clip moves that carry no joint of the skin (their channels are left out; the root
  and any node joints hang under stay), a looping clip whose root travels, each state that
  falls back along its chain, and a clip that puts the top of the head more than 0.2 m from
  where the simulation has it at the band's notch, measured at four phases of the clip. A
  file with none of the clips is no character's locomotion (`is_empty`) and says nothing.
- A one-key or channel-less clip is a still pose.

### The graph

The host keeps a `LocomotionState` per character and calls `step(set, skeleton, motion, dt_s)`
every frame. The graph is the machine the set was built for (`LocomotionClips::machine`: the
engine's own, or a pack's the model names), stepped by the evaluator
(`gamecraft_world::statemachine::Instance::step`) with what the file plays; what follows is
what it comes to. Each step:

1. **The state the motion asks for**, as the machine's transitions say on the parameters of
   the motion (`locomotion_params`: `speed_mps`, `move_dir_deg`, `turn_rate_deg`, `upright`,
   `grounded`, `run`, `aiming`). In the air, `jump`, when the file has it. Landing, for
   as long as the `land` clip lasts (`min_time_s: "clip"`), when the character is back on the
   ground after a step off it (the edge `grounded` was false). Otherwise in the **band** of the
   posture (`upright`: prone below 0.325, crouch below 0.725, standing above, the simulation's
   own bands): **idle** below 0.05 m/s (the simulation's `MOVING_SPEED_MPS`), **turning in
   place** when still and the facing turns faster than 60 degrees a second, going on until it
   turns slower than 30 (standing, with the clips: hysteresis, two transitions), **running**
   when the simulation lets it run and its input asks to (**sprinting** from 4 m/s, down to 3.5
   once it does, with the clip: below), else **moving**. A gait, a turn, a
   jump or a landing without a clip of its chain is never entered (`last_resort: "none"`); an
   idle without one plays the stance pose.
2. **The crossfade.** A new state fades in over `FADE_S`, 0.2 s, over all that still played;
   each state under it keeps what the fades above leave, so the shares sum to one at every
   time. When a state's share is exactly the whole picture the rest is dropped: from then on
   the picture is that state's own, to the bit. At most four states play at once; beyond, the
   oldest goes and the rest are scaled to one again. The first step enters a state without a
   fade.
3. **What a state plays.** Its clip family: over the **direction** of travel (`move_dir_deg`)
   the two neighbouring variants on the circle, by the angle between them; exactly on a
   direction, that clip alone; the forward clip alone when the file has no variants. One clock
   per family, in seconds of the forward clip; a variant is sampled at the same share of its
   own duration, so the directions keep step (the left foot does not swap with the right when
   the character strafes). A gait that follows a gait starts at the same share of its cycle.
4. **The rate.** A moving state's clock runs at the simulation's speed over the clips'
   declared `speed_mps` (weighed by their shares), clamped to 0.5 and 2. A clip that does not
   say, an idle, a turn, a jump and a landing play at 1. Walking and running are two states,
   so the crossfade between them is the speed axis of the blend. A clip far from the speed it
   was captured at keeps its feet on the ground but not its stride: a jog of 2.8 m/s played for
   5 m/s is 1.79 times as fast and as long as it was, short quick steps. Give such a file a
   `sprint` with its own `speed_mps`: it plays from 4 m/s, at the speed over its own, and the
   foot on the ground goes back as fast as the body goes on (tested on a clip whose foot is
   planted). A pack that wants another threshold changes it in its own graph.
5. **The posture.** The blended clips go through `Skeleton::in_posture`: the lean and the look
   as the stance pose takes them, a lying body's eyes at the simulation's `reach`, the model
   scaled to the character's height. Nothing is shifted up or down and no foot is planted: the
   clip's own feet and height stand. How far the clip's head and eyes then are from where the
   simulation has them is in the report, and said at load beyond 0.2 m.

`Motion` carries what the graph needs: `speed_mps`, `move_dir_deg`, `turn_rate_deg`,
`grounded`, `run` and `aiming`. The host fills them from the simulation; `Motion::direction_of` gives
the speed and the direction of a velocity for a facing, `Motion::turn_rate` the turn rate of
two facings a step apart. The simulation turns a character in one tick, so a turn rate taken
over one tick is a spike: the window should average it over a few ticks, or turns in place
show only while the facing keeps moving. `Body::velocity` is the velocity the input asked for,
also on a tick a wall held the character back: a host that wants a character pushing a wall to
stand still takes the speed from the positions instead.

The clock is `f64` and accumulates the steps; the maths is `f32` with `libm`, as the pose is.
The same motions and steps give the same bits. Nothing is hashed: the locomotion takes plain
numbers and gives a pose, and a run that steps it every tick hashes as one that never does.

### Checked

`tests/locomotion.rs`, on the mannequin with its locomotion clips built in code:

- The bands are the simulation's at every notch and between them; 0.05 m/s is its own still
  threshold.
- Each state plays the clip it should; a file with only `walk` and `idle` says in six
  sentences what falls back and how far the standing walk misses the crouch; a file with none
  of them says nothing; a broken clip, a bad speed, a travelling root and a channel that
  carries no joint are each said once.
- The rate is the quotient, clamped, for walking, running, crouching and crawling; a clip
  without a declared speed plays at 1.
- Over 6 000 steps of a script of changing postures, speeds, directions, turns, jumps and
  landings, the weights sum to one at every step and nothing is not finite.
- A crossfade into a state grows strictly from exactly nothing to exactly the whole picture
  in 0.2 s, and from then on the picture is what that state draws alone, to the bit; a run
  after a walk starts where the walk was in its cycle.
- The feet cross at the cadence the speed implies: every half cycle of the walk, divided by
  the rate, at five speeds including both clamps (asserted within 1.5 %, measured within a
  microsecond).
- The eight directions blend along the circle, across the seam too, exactly on a direction,
  and keep step; without the variants the forward clip is every direction.
- Turns in place enter above 60 degrees a second and hold to 30, standing only; a jump plays
  once and holds its last key; a landing plays for its clip's 0.3 s, then the idle fades back.
- A walker leans 0.35 m at the shoulders and looks where the simulation looks; each clip puts
  the head within 6 cm of its band's notch; a crawling body has its eyes within 0.3 m of the
  simulation's all through the cycle.
- From the simulation itself: a character walked, stopped, crouched, walked to its right and
  run settles in the idle, the crouch idle, the walk to its right and the run; the hashes are
  those of a run that never poses. The same inputs give the same bits, step for step.
- Counts (build server, a debug build, 104 joints): 37 µs a step with one state playing, 64 µs
  while states crossfade.
- Since the graph is data (2026-12-04), `tests/locomotion_equiv.rs` replays 718 recorded steps
  of every state and threshold against a fixture the code graph wrote before it was removed:
  the same states, shares, clocks, rates, palettes and heads to the bit
  (`state-machines.md`, *Tests*).

### Drawn since 2026-12-01

The host wiring is built (`characters.md`, *Drawing*): the window and `view.render` hand the
simulation's body of each character over as plain numbers (`rig::BodyMotion`), the renderer
makes the `Motion` of it with the character's measures and facing, keeps the `LocomotionState`
per character, steps it by the time since the picture before (at most 0.25 s) and draws the
pose it plays through the palette; `extras.gamecraft` is read for `speed_mps` and `loop`
(`gamecraft_project::skin::clip_extras`). The body (the mannequin since 2026-12-03) has
procedural locomotion clips since the same day (`idle`, `walk`, `run`, `crouch_idle`, `crouch_walk`;
`tools/characters/README.md`), so a character in it walks, runs, crouches and stands at ease;
since 2026-12-04 also `prone_idle` and `crawl`, so it lies at ease, breathing, and crawls
(a forearm reaching ahead as the knee across from it is pulled up, in place, at 0.32 m/s).

### The weapon pose (2026-12-03)

An upper-body layer over the stance pose of a character that holds a weapon in its right hand:
the spine blades and bends, the right arm reaches the weapon's `socket_grip_r` and the left the
`socket_handguard` by `two_bone`, the fingers curl, the head turns back to the aim. Low ready
and aimed are blended by an eased amount (0.25 s); prone is always aimed. The maths are in
`hold.rs` (`Skeleton::hold`), the description and the numbers in `characters.md`, *Drawing*.
It is picture only and a function of the simulation's state; it is part of no hash.

### Feet on uneven ground (2026-12-04)

Clips are authored on a flat plane, and the world is not one: across a 20 degree slope the
downhill shoe of the mannequin floats 7 cm and the uphill one sinks 9 cm; on a 0.3 m step a
foot stands inside the step. After the stance pose or the locomotion clip under the posture,
each foot is moved onto the ground under it, for the picture only (`foot_ik.rs`,
`Skeleton::feet_on`; the decisions in `decisions.md`, *The ground under the feet is data the
host hands over*). It is `f32` with `libm` on plain numbers, like the pose: the same inputs
give the same bits, nothing is hashed and nothing reaches the simulation.

**The ground is data.** The renderer never queries the simulation. A host hands over, per
character, a `FootGround`: for each leg of the skeleton's roles the height of the ground over
the entity's position and its normal in world axes, or nothing where it found none. The host
finds it under where the renderer drew the ankles in the picture before
(`WorldRenderer::character_feet`): the window casts a ray down from a step's height
(`STEP_HEIGHT_M`) over each ankle every frame (`Game::feet_ground`), and the CLI's stills pose
the bodies once without drawing (`WorldRenderer::pose_picture`), cast the same rays and draw
the picture at the same instant, so it poses them the same way. The rays are `query.raycast`'s
(`gamecraft_sim::ray::cast_in`): through the terrain, the roads, the solids' shapes and the
solid models' collider boxes; what the character's collisions pass over is passed over, by the
walk's own rule (`gamecraft_sim::collisions_pass_over`, `design/physics.md`, *Collision
layers*): its own entity, what is no collider, a body the collision layers let it walk
through. A metre under the ankle is the reach (`foot_ik::under_feet`). A ray that started
inside a solid it meets, or a surface that faces down, is no ground.

**The solve**, for each foot with ground:

1. **Height.** The ankle goes to the ground's height under it, keeping the clip's own lift:
   the least of the ankle and of the joints under it over their bind heights, so the ball of
   a foot at a toe-off still counts as planted while its heel rises. A sole turned by the
   angle of the slope meets it only when the ankle is its planted height over it divided by
   the cosine; that rise is added.
2. **Turn.** The foot turns from the up to the ground's normal, about the axis between them,
   by at most `FOOT_TILT_MAX_DEG` (30 degrees): on a steeper slope the sole keeps pointing up
   the hill as far as the foot bends, and a clip's own roll (a heel strike) keeps it.
3. **Pelvis.** The body comes down by the larger drop the feet ask for, at most
   `PELVIS_DROP_MAX_M` (0.35 m): the foot on the lowest ground keeps the length its clip gave
   its leg and every other knee bends. It never rises: on a step up, the leg folds.
4. **Leg.** The leg is solved by `two_bone` (the law of cosines) from the hip to the ankle's
   new place, the knee towards the clip's knee in the plane of the clip's leg; a clip whose
   leg is nearly straight (`POLE_MIN_SHARE`) says no side, and the hips' forward serves. A
   knee that would go through the ground bends the other way. Thigh and shin keep their
   lengths: a leg is never stretched, and how far the ankle fell short of its ground is in the
   report (`FootCorrection::miss_m`). The knee keeps its own rotation through the solve: the
   shin is turned onto the target with no roll about itself, so the shin, drawn from the knee
   by the knee joint's rotation, ends on the ankle however far the clip bent the knee. (Fixed 2026-12-17, reported by the sandbox game: until then the knee
   took the hip's rotation, which is right only for a straight leg; a crouch that bent a knee
   127 degrees drew both shins along the thighs, their ends 0.47 m forward and 0.55 m up from
   the ankles, and the boots stretched from the ground to the knees. The same solve plants the
   legs of the stance pose, of a seat, and the arms of the weapon pose and of a seat.)

**When.** Each foot takes the correction times a share: nothing in the air (`grounded`),
scaled by how upright the body is (nothing prone, from the crouch up in full), and fading out
with the lift the clip gives the foot: in full up to 3 cm, smoothly to nothing at 12 cm
(`SWING_LIFT_FROM_M`, `SWING_LIFT_TO_M`). The mannequin's walk lifts the ball 3 cm at a
toe-off and 5 to 8 cm in mid-swing, so a walking foot follows the ground under it over most
of its swing and keeps a clearance over it; a foot lifted clear is left alone, moved only by
the pelvis. A foot with no ground handed keeps its clip. On level ground at the entity's
height nothing moves, to the bit. What was done is in the pose's report (`StanceReport::feet`,
`pelvis_drop_m`), and the head's and the eye's misses are taken again on the pose as it ends.

**Checked.** `tests/foot_ik.rs`, on the CPU: level ground changes nothing to the bit; a drop
or a rise under one foot moves that ankle there and the other not; the leg keeps the length of
its bones over a ledge; a 20 degree slope across and along the facing turns each foot to it by
20 degrees and the pelvis comes down by the larger drop; the same inputs give the same bits and
no simulation state changes; a prone or an airborne body keeps its clip; the box mannequin's
walk and the mannequin's walk on the slope keep every planted foot within 1.5 cm of it, on
its normal, with no sole below it. A crouched leg keeps its shin on its ankle through every
solve: the shin, drawn from the knee by the knee joint's rotation, ends within 1 cm of the
ankle for the box mannequin at the crouch key and between it and standing, on the slope, on a
step and over a drop (`a_crouched_leg_keeps_its_shin_on_its_ankle`; the unit test of
`pose::two_bone` does the same for a chain bent 120 degrees under a turned hip). On the GPU
(`the_mannequin_stands_on_a_slope_and_on_a_step`) the renderer draws the palette the maths
gives to 2e-4, each shoe's sole is on the ground of the scene within 1.5 cm where before one
floated and one sank; the mannequin crouched on the slope, its knees bent 53 degrees, keeps
both shins on their ankles after the ground is handed over
(`the_crouched_mannequin_keeps_its_shins_on_its_ankles`); and the stills are the evidence
(`out/foot-ik-evidence/`, the crouch in `crouch-slope-*.png`). `gamecraft-cli`'s `view.render` draws the body lower on the slope
than on flat ground by the pelvis drop (`out/foot-ik-picture/`).

### Sitting (2026-12-08)

A character in a seat is drawn sitting, a pose the engine makes from its skeleton: no asset of
its own (`seated.rs`; `physics.md`, *Seats*). The host says who sits and how with the body it
hands over each frame (`BodyMotion::seat`, from the simulation's `seated_as_driver`): in no
seat, in a seat that is not a driver's (`lap`) or in the driver's (`wheel`). A seated body takes
the stance pose (it plays no locomotion clip, as its feet do not move it, and no foot is put on
ground) and then sits:

- the pelvis comes down until the hips stand at 0.98 of the shin over each ankle, at most
  0.6 m, and no further than the legs fold;
- each ankle stands ahead of its hip by its thigh and by 12 degrees of its shin, on the base
  where the stance planted it, and each leg is solved by the two-bone solver from the hip to
  that ankle: the thigh lies forward, the knee is bent, the shin leans forward and the sole
  stays on the base;
- the rest of the body comes down with the pelvis (the fit carries the drop, as the feet on
  uneven ground do it): the head ends a sitting body's height over the base (the mannequin:
  about 1.4 m);
- the driver's hands reach towards a wheel 0.45 m ahead of the hips and 0.4 m over them, a hand
  on each side of a rim of 0.18 m, an arm never stretched (it reaches 0.96 of its bones at
  most); anyone else seated rests its hands on the thighs just behind the knees. A hand that
  cannot reach stops as far as the bones go, and the miss is in the report
  (`StanceReport::seat`: the pelvis' drop, how far each knee is ahead of its hip, the top of
  the head over the base, each hand's miss).

**A seat fitted to its body (2026-12-09).** A seat that says where the hips and the feet rest
(`cushion` and `feet`, `physics.md`, *Seats*) is handed over as `Seat::Fitted`, the two points
in the occupant's own frame (metres from the base, the model's axes), and the pose is solved
from them instead of the fixed drop: the pelvis moves until the point between the hips' joints
is on the cushion (forward or aside as well as down); each ankle goes over the floor at the
height its stance gave it over the base and on its own side of the hips, at the seat's foot
point, or ahead of its hip by what its thigh spans from the hip to the top of a shin leaning
12 degrees (`sqrt(thigh^2 - rise^2) + shin sin 12`, `rise` the hip's height over that knee:
negative on a low seat, so the knees come up over the hips); the same two-bone solver folds
each leg to it, and the hands go to the wheel or the thighs as before. A cushion the legs do
not reach down from leaves the feet short of the floor, the miss in the report
(`SeatReport::feet_miss_m`); a fit whose numbers are not finite, or are more than 4 m from the
base, is sat on as a seat without one. A seat whose occupant stands (`posture: "stand"`) is
handed over as `Seat::Stand`: the stance pose as it is, with no locomotion clip and no foot
put on ground, as for any seat. The eye follows the pose: the simulation has the eyes of a
fitted seat's occupant over the cushion by its eye height less 0.52 of its height, and the
first person stands there.

A character that holds a weapon keeps the weapon pose for its arms (`held-weapon.md`), as after
the feet on uneven ground. The same inputs give the same bits; nothing is hashed and nothing
reaches the simulation. A seat's `eye` belongs where a sitting body's eyes are over the seat's
base (the mannequin's: about 1.2 m): the simulation has a seated player's eyes there
(`physics.md`, *Seats*), and a player seen through a weapon's held view has the body moved so
that its eye is the camera, so the two belong together.

**One that goes down in a seat slumps in it (2026-12-28).** A body down in a seat, dead or down
and alive, is drawn where the seat has it, not lying on its side from the seat's base: the
seated pose is made for it as for one that is up, and over it the slump
(`Skeleton::slumps`, `seated.rs`): the torso folds at the waist, a driver's forward over its
wheel (35 degrees) and anybody else's to the side against the door (25 degrees), the head hangs
(30 degrees) and the hands fall 0.25 m into the lap; the legs are the seated pose's, and the
pelvis stays on the cushion. The fold is made to bring the eye down by about what the
simulation says of it (`SLUMPED_HEAD_DROP_M`, 0.35 m: `physics.md`, *A body in a seat*), so a
round, an enemy's aim and the picture agree on where the head is. Down and alive it breathes
over the slump as over a lying body (`downpose`), dead it lies still; coming up in the seat, the
slump unfolds to the seated pose over `GET_UP_S`. The instance is the upright one at the seat,
so nothing of the body is outside the cab, and a fall never begins there (`physics.md`). The
own view of a player down in a seat is from the lowered eye (`Sim::eye`). Checked: the
`seated` test of the slump on the engine's mannequin (the eye's drop, the chest down and
forward or aside, every bone's length kept, the head hanging, the legs to the bit, the hands
fallen, nothing at a share of 0), and the GPU stills `slump-picture/slump-{up,dead,down-alive}
-{door,above,three-quarter}.png` of the dumper's cab with every joint inside it.

**One that drags a body that is down squats over it, and the body lies on its back
(2026-12-29).** A character the simulation says drags a character that is down by its
shoulders (`dragging` in `sim.state`; `physics.md`, *Dragging a body*) faces the body and
walks backwards; over the stance pose the drag pose is made (`Skeleton::drags`, `drag.rs`):
the knees bend and the pelvis sinks towards the body (0.35 m on flat ground, less for a grip
higher than that, never under 0.15 m), each ankle onto the ground under it with its sole
flat and behind the body's head, the trunk folding forward at the waist (65 degrees), the
head coming back up (60 % of the fold) to look at the body, and each wrist onto the
shoulder of its own side where the simulation keeps them (`BodyMotion::drag`: the left
shoulder first), the palms down on them, the fingers forward; an arm that cannot reach
stays stretched towards its grip. The body itself is drawn limp on its back (`Skeleton::
dragged_body`, the instance `lying_back`): the rest pose under an instance that lays it
there, turned onto the plane of the ground under it (`BodyMotion::dragged_normal`), its
chest lifted 35 degrees so its shoulders are where the hands go, its hands beside its hips,
its feet pointed. Not for a body that sits, is down, swims or is drawn unposed; blended in
and out over `carry::FADE_S`. A host that takes pictures without frames between them eases
it by the ticks (`GaitTick::dragging`). Checked: the `drag_picture` test on the engine's
mannequin, by these oracles (each palm under 0.1 m from its grip with its elbow over
100 degrees, both arms; the body's pelvis and heels within 0.1 m of the ground under them
and its shoulders 0.2 to 0.45 m over it, no limb above its chest, flat and on a slope of 20
degrees; the holder's soles flat and its feet behind the body's head), and the stills
`drag/drag-{side,above,three-quarter,empty-arms,slope-side}.png`.

**Checked.** The render crate's `seated` tests, on the CPU: on the box mannequin in closed form
(the hips at the ankle's 0.08 m and 0.98 of the 0.39 m shin, the thigh level and its length
forward, the foot on the base ahead of the hips by the thigh and the lean of the shin, the head
down by the pelvis' drop, to 1.39 m); on the engine's mannequin a drop between 0.3 and 0.5 m,
the head's top under a cab's roof with room to spare, the hands over the knees and on the rim,
no leg or arm longer than its bones, and nothing moved for a body that does not sit. Since
2026-12-09, a low seat on the box mannequin in closed form (the hips' joints within 1 cm of
the cushion 0.35 m over the floor, each ankle within 1 cm of where the closed form puts it, the
knees over the hips, the head under a roof of 1.35 m that the seat of today puts it through),
a foot point, a cushion out of the legs' reach (the miss reported, no leg stretched), a fit
that cannot be sat on sat on as today to the bit, a standing seat left standing to the bit,
the engine's mannequin on the low seat under that roof; and on the GPU the
stills `seat-poses-evidence/low-seat-today.png`, `low-seat-fitted.png` and
`standing-gunner.png`.

### Hands on the vehicle, and a seat's own clip (2026-12-23)

A seat says two more things of the picture (`physics.md`, *Seats*), read from
`BodyMotion::place` (`Sim::seat_place`) and solved after the seated pose (`Skeleton::sits_as`):

- **`clip`**: the occupant is posed by that clip of its own model, looped on the picture's
  time, instead of the stance. The engine then folds nothing by itself: with a `cushion` the
  whole body moves until its hips are there, and with a `feet` point too the legs are folded to
  it, each ankle as high over the floor as the clip has it over the base. A model without the clip is said once and takes the engine's pose.
- **`hands`**: each palm goes to its point, sitting, standing or posed by a clip. The arm is
  solved by the two-bone solver from the shoulder, never stretched, the wrist 0.08 m short of
  the point along the arm and the hand in line with it; the miss is in the report. A hand
  without a point is where the pose has it. The point is given with every part at rest and the
  simulation says where it is now: carried by the mount's ring or cradle as they stand, or by
  the seat's `steering_wheel`, whose rim takes the hand at most 75 degrees round either way and
  slides through it beyond. One with a hand on the vehicle holds no weapon: what it carries is
  drawn where it is stowed.

The `steering_wheel`'s `node` is drawn turned about its axis by `turn_deg` times the share of
the full lock its vehicle's wheels are steered to, so the wheel and the hands go round together.

**Checked.** `seated`: a body with its hips 0.25 m over the floor is under a roof of 1.153 m by
its own skin, its soles on the floor; a clip's pose kept and only moved to the cushion; the
palms on their points standing, sitting and fitted, at several turns, nothing but the arms
moved. The sim's `seat_poses`: the points follow the muzzle, the ring and the wheel. Stills in
`out/seat-poses-evidence/`: `low-cabin.png` and `ring-gunner.png`.

### In the water (2026-12-09)

A body in deep water is drawn as a body in the water: a swimmer lies forward about the level it
floats at, a diver going down is head down and one rising is head up, by named turns of the
whole body (`swim.rs`), or by clips of the model's where it holds them (`swim`, `dive_down`,
`dive_up`); a body that is down lies as it always did, where the simulation rests it. The host
says of a body that it swims and whether its eye is under water with the rest of it
(`BodyMotion::swimming`, `under_water`). `water.md`, *The pose in the water*.

### Down and alive, and getting up (2026-12-09)

A character at health 0 lies on its side, as one that fell (its head to the left of where it
faced, its side on the ground; since 2026-12-26 a character with `collapse` lies as its fall's
record lays it, *A body that fell, as its record lays it* below). Until this day
it looked the same whether it was dead or down and alive on its clock (`ballistics.md`, *Down,
revive and die*), and a revived one was upright again in one tick. Built 2026-12-09 (roadmap
M6, the open item of `ballistics.md`; `downpose.rs`): what a body down and alive does is made
by the engine from its skeleton, as the pose of a seat is; no asset of its own is needed.

- **The host says which it is**, with the body it hands over each frame
  (`BodyMotion::life`, `downpose::Life`): `up` (on its feet), `down_alive` (the simulation's
  record says so: `Sim::downed`, not dead in it), `dead`, or `getting_up {since_s}` (up again
  since the simulation's time `Sim::up_since_tick` names). Both hosts fill it in: the window
  from the simulation and the display's world, the automation's `BodyState` with `down_alive`
  and `up_since_tick` for the CLI's and a host's pictures. The world's word stands over a
  record that disagrees with it: a character the world shows up does not breathe, and one it
  shows down does not get up (a revive in the tick it went down lies that frame).
- **Down and alive: it breathes.** Over the pose it lies in (its stance's prone pose, or the
  `prone_idle` its locomotion plays) the ribcage turns about the body's forward axis through
  the joint at the middle of the spine, from the shoulder line down to the pelvis (`spine_03`
  on the canonical body; the middle of what there is on any other), by the angle that lifts
  the base of the shoulder line `BREATH_RISE_M` (0.02 m at the character's size) at the top of
  a breath: `BREATH_HZ` (0.25) breaths a second, fifteen a minute, each body at a point of its
  cycle of its own (a hash of its id), so bodies down together do not breathe as one. The
  lift is towards the body's right, the side that faces the sky where it lies on its left.
- **And now and then it moves a hand or its head.** In every period of `FIDGET_PERIOD_S`
  (7 s) one small movement of `FIDGET_S` (1.4 s), smooth up and down: a forearm swings
  `FIDGET_HAND_DEG` (10) from its elbow (a hand is the joint named `hand_l` or `hand_r`; a
  model without the name has no movement of the hand), or the head turns `FIDGET_HEAD_DEG`
  (7) and nods a third of it, as often as both hands together. Which, which way and when is
  a hash of the entity's id and the number of the period (`gamecraft_math::noise` at a
  lattice node), never a random source: the same body at the same time always moves the same.
- **A file may say it with a clip instead:** a clip named `down` in the character's set plays
  looped over the whole body while it is down and alive, on the picture's clock from the
  entity's own point of it. The engine's mannequin has none, and no example does.
- **Dead, it lies still.** None of the above, and its locomotion is stepped with no time from
  the frame the world shows it down without a record that says alive: the pose it had is
  held, so an animated `prone_idle` (the mannequin's sways its spine and head over four
  seconds) no longer moves a corpse. A world without the block, where 0 is dead at once, says
  nothing of it: the host's `up` is read as dead while the world shows the character down.
- **Getting up takes `GET_UP_S` (1.5 s)**, eased in and out, from the tick the simulation says
  the character came back up in (a revive, or a command that gave a character down and alive
  its health again; `sim.state` lists `up_since_tick` while it is up again and for half a
  minute), unless the character's file names a get-up clip: then that clip plays (*Getting
  up from a clip*, 2026-12-11, below). The renderer keeps the pose each body down and alive was last drawn lying in, and
  blends: every joint's local transform from the lying pose to the stance the character is in
  now (its weapon pose and its feet on the ground included), so no bone is stretched, and
  the pelvis carried from where it lay to where it stands by the one screw motion that takes
  it there: for a body on its side a swing up about a line by its feet (the turn that rolls
  it off its side and the turn that stands it up are one, about a diagonal), so its feet stay
  by where they were and its head travels about two metres. At 0 it is the picture it lay in;
  at 1 the stance. A picture that never drew the body
  lying (a still asked of a host that drew no frame between the down and the revive) has
  nothing to get up from and shows the stance. **The first frame of getting up restarts the
  character's locomotion in that stance** (`LocomotionState::restart`): the blend goes to what
  the locomotion draws, and its crossfade out of prone would else lag it (nothing of a state
  plays on the step it is entered, 0.2 s to fade in, and a picture's step is cut at a quarter
  of a second). Found on the full gate of 2026-12-09, on the first run of the still: a host
  that drew no frame between the down and a picture three quarters of a second after the
  revive showed the body still lying, its pelvis over its feet.
- **The simulation keeps one thing more** for it: `Sim::up_since_tick`, the tick a character
  came back up in, kept half a minute (`incapacity.rs`, `UP_SINCE_KEPT_TICKS`). Not in the
  state hash: the `revived` event and the journal say the tick, and nothing in the simulation
  acts on it; a unit test of `incapacity.rs` clears the record and finds the same hash. No
  state hash moved. One pin of a state's *text* did, on purpose: the wasmcheck scenario
  `revive-downed` hashes the `sim.state` of the revived and the dead, which lists
  `up_since_tick` (re-pinned natively and as wasm on 2026-12-09). Down again, the tick goes.

The same inputs give the same bits; nothing of this module is hashed and nothing reaches the
simulation (rule 9: `gamecraft-render` reads the simulation's record through what the host
hands over, it never asks it). A body without a pelvis does not breathe; one without hands by
the name only turns its head; a time that is not a number, a share that is not a number and a
pose that is not finite change nothing.

**Checked** (`crates/gamecraft-render/tests/down_pose.rs`), red before green. On the CPU:
the chooser (down and alive breathes, dead does not, up again gets up, the world's word over
the record, a revive in the tick of the down); the get-up goes from 0 to 1 over its time,
eased (0.15625 at a quarter, 0.5 halfway, 0.84375 at three quarters), never back, and a time
that is not a number is up; fifteen breaths a minute from the bottom to the top, bodies do not
breathe as one; one small movement every period and no more, the same for the same body at the
same time, different for two bodies, smooth, never a panic at any time; on the box mannequin
and on the engine's mannequin the breath lifts the base of the shoulder line 0.02 m towards
the body's right, the head further, and leaves the pelvis, the lower spine and the legs to the
bit; a head's turn moves its eyes centimetres and leaves a hand, a forearm's swing moves its
hand and leaves the head, the pelvis and the legs (both over the breath alone at the same
time, to the bit); getting up starts where it lay (its locals to the bit), ends standing,
comes up and ahead and never back, never above where it stands, keeps the body's length, and
its feet travel less far than the head does; nothing changes for a pose that is not finite, a
share that is not a number, a body without a pelvis, a body without hands by the name. In the
simulation: `gamecraft-sim/tests/it/revive.rs` (the tick kept half a minute to the tick, gone
for one that goes down again, never for the dead a command raises) and
`gamecraft-engine/tests/it/revive.rs` (`sim.step` and `sim.state` list `up_since_tick`), and
`crates/gamecraft-render/tests/locomotion.rs` (a state restarted plays the stance of the
motion alone from its first step, to the bit as one that stood all along; not restarted, the
prone pose to the bit on the step the stance is entered). In the wasmcheck scenario
`revive-downed` the state hashes and the events are those of 2026-12-05 and its pin of the
state's text moved for `up_since_tick`.
Drawn, on the full gate's GPU shard: a dead body lies still though its model's `prone_idle` is
animated (two pictures three seconds apart, pixel for pixel, one palette to the bit), a body
down and alive at the bottom of a breath with nothing else to move is the dead body's pose to
the bit, at the top of the breath its shoulder line has risen 0.02 m towards the sky and slid
nowhere, and a revived body is between lying and standing three quarters of a second after it
came up. The stills: `down-dead.png`, `down-alive-breath-bottom.png`,
`down-alive-breath-top.png`, `down-get-up-halfway.png`.

### Getting up from a clip (2026-12-11)

Roadmap M6, *getting up as it really goes, from a pack's clip*. A character's file names its
get-up **by name**, as it names `down` and `idle`: `get_up`, for a body that lies face down or
on its side (as one that fell), and `get_up_supine`, for a body on its back. The clip is the
pack's: it has its length (its keys) and two moments in its `extras.gamecraft`, seconds from
its start:

- `interruptible_s`: from when what the character *does* may cut the get-up short. Before it
  the clip holds the body, whatever the input (the simulation has it up from the tick of its
  revive; the picture lags behind it on purpose). Absent: never (the clip's length).
- `weight_bearing_s`: from when the body is on its own feet again: the corrections of a
  stance (the feet on the ground, the weapon held) are made over the clip's pose. Before it
  the clip is shown as it was made: a hand on the ground is not corrected. Absent: the clip's
  length.

A value of another kind than a number from 0 is as good as one that is absent; one beyond the
clip is its length. A clip of a clip list beside a model (`mocap.md`) declares the same two
numbers in its recipe, and plays under the recipe's `name`. `asset.list` says of a get-up clip
what the model's file says of its own (`get_up: {from, interruptible_s, weight_bearing_s}`, a
key only a clip named a get-up has; `control-protocol.md`); the rig reads its get-up clips by
name from the model's clips, clip-list ones included.

**The picture** (`getup.rs`; nothing of it is in the world document or in a hash):

- **The rig reads the clips once** (`CharacterRig::get_up`): the prone one and the supine one,
  each with its length and its moments. A clip of one key is a still pose, not a get-up.
- **When it plays:** a body that comes back up gets up with the clip when it comes up *to its
  feet*: standing after the revive (the locomotion's band is standing), not in a seat, not in
  the water, and from a picture it lay in (as the blend above needs). Which clip: by where the
  belly turns in that picture, read from the shoulder line. To the ground, or level (a body on
  its side, lifted a little off the ground: as the engine's own fall lays it): `get_up`; more
  than 30 degrees towards the sky (`SUPINE_ABOVE`): `get_up_supine`.
- **Its phases** (`getup::phase`), on the picture's clock, from the tick the simulation says
  it came up (`since_s`):
  - *In*, the first `GET_UP_BLEND_S` (0.2 s, at most half the clip): from the lying picture to
    the clip's pose at its time, by the blend of the engine's own get-up (`Skeleton::rises`:
    the joints on the line, the pelvis on the screw). At 0 it is the picture it lay in, to
    the bit.
  - *The clip:* its pose at its time, sampled once as the locomotion samples, in the model's
    frame at the standing instance, the model scaled to the character's height and nothing
    shifted (as a locomotion clip stands: a get-up is in place). The head takes the look.
  - *Out*, the last `GET_UP_BLEND_S` of the clip: a crossfade from the clip's pose to the
    stance as the corrections left it. Over, nothing of the clip is drawn and the picture it
    lay in is let go.
  - *A cut:* from `interruptible_s`, when the character acts (its locomotion is not the
    standing idle, it aims or reloads, or it plays a clip by name), the clip stops where the
    picture has it and the same crossfade takes the body to the stance. The renderer keeps the
    moment per body; a host that first sees the body rise with the action already under way
    cannot know when it began and takes the earliest, `interruptible_s` itself. A cut is the
    one thing here that depends on the frames a host drew, not on the clock alone.
- While the clip holds the body (in it, and in the clip's own phases) **a clip played by name
  is hidden**; it shows again with the crossfade of the way out.
- **Without a clip** the engine's own get-up plays as above, unchanged to the bit: the file
  names none, the body comes up crouched or prone, is seated, or is in the water.

**Checked** (`crates/gamecraft-render/tests/get_up.rs`), red before green. On the CPU, on the
engine's mannequin with a test clip (`tests/fixtures/get-up.clip.json`, made by
`tools/characters/get_up_clip.py`: all fours, up on both knees, rising over the feet, standing
tall over 2.4 s): the rig holds its clips by name, with the moments resolved (said in the
file's extras and in a recipe; a moment beyond the clip is its length, one of another kind is
absent, a clip of one key is no get-up); the posture of a lying picture by where the belly
turns (on its side either way and lifted: prone; on its back: supine; not finite: nothing);
the phases on the clock (in, the clip, out, over; a short clip's blends at most half of it; a
clock or a clip that is not a number is over); a cut from its moment at the first picture of
the action and never before, the earliest one on the first picture of the rise, standing once
made; the pose at 0 is the picture it lay in to the bit, in the clip's phases the clip's
sampled pose to the bit, counted where the clip's own key poses put the body (the pelvis at
0.30 m and back at all fours, both hands on the ground, the toes on the ground; at 0.42 m on
both knees with the head at 1.07 m; at 0.76 m rising over the feet), the head turning by the
look's angle about the model's up; the way out blending as the engine's own does, from where
the clip stands; nothing drawn for a picture or a stance that is not finite. Drawn (llvmpipe):
three bodies side by side, one with the clip, one without, one with the clip and walking:
with the clip the pelvis is where the key poses put it at 0.45, 1.0 and 1.6 s; before its
moment the clip holds the body, to the bit the same pose as the still one's while it walks;
at its moment it is cut where the clip stands and 0.1 s later is well on its way to standing;
at the end the body with the clip and the body without one stand in the same idle pose, to
the bit. The stills: `get-up-0-lying.png` to `get-up-7-stand.png`.

### Not yet

- Captures under a licence the engine may ship, with directional variants, turns in place,
  jumps and landings, a crawl: the retargeting itself is built (`mocap.md`, 2026-12-06), and
  so is the crawl (procedural, 2026-12-04); a planted foot is pinned by the leg on a capture
  of other proportions since 2026-12-07 (`mocap.md`).
- A richer upper-body layer for a reload than the sequence of
  `held-weapon.md` (*A visible reload*, 2026-12-04; the weapon pose above is the layer for
  holding), a clip's root *turn* (a turn
  clip that rotates its root turns twice: the simulation turns the character too), phase
  matching beyond gait to gait. (Playing a clip by name is built: below.)
- More of a played clip: more than one at a time on a character, and a blend from the clip a
  new play cut; a clip's root travel is not taken out and it does not steer the character (a
  clip that turns or travels shows in place); and a play on a character that the far level of
  a cell merges is not seen.
- A get-up clip under a licence the engine may ship, for the default character: the mechanism
  is built (*Getting up from a clip*, 2026-12-11), the engine's mannequin names none and its
  tests use a clip made for them, so the mannequin itself still gets up by the swing of
  2026-12-09. A sequence of poses, for a pack that has no clip, and a get-up that ends in a
  crouch are not built. A `down` clip is read by name only.

### The gait follows the tick (2026-12-23)

The pose of a body follows from the state and the tick, never from which pictures were asked
for. A still was drawn with a gait advanced by the time since the still before it, and one
that followed another character (a first-person picture) rebuilt the scene and began every gait
again. Now the session notes what a gait needs of every tick (`gamecraft-engine`'s `gait.rs`:
runs of ticks with the same speed, posture, turning, aim, water and load, at most 2048 a body,
the oldest dropped), and a still replays that track from its first run (`gamecraft-render`'s
`gait.rs`), so what eases, blends and steps is where the tick has it. `sim.undo` takes the
track back with the tick. A window still advances its gait frame by frame, and keeps it over a
rebuild of its scene. The notes cost time on every tick and memory for every body, so a session
takes them only for a host whose pictures draw a world on request (`Session::keep_gaits`, which
`Host::set_pictures` calls); a window and a server keep none. A track also has the body's last
reloads (at most 4), so that a still blends one out that is over or was broken off
(`held-weapon.md`, *A reload the body plays*). **Checked** by the CLI's
`a_gait_is_where_its_tick_has_it_whatever_pictures_were_taken_before`. The pose a body gets up
from is the one the last picture had it lying in: since 2026-12-26 that is the pose of its fall,
in the box of its record (below).

### A body that fell, as its record lays it (2026-12-26)

`death.md`, *The picture*, built (`gamecraft-render`, `collapse_pose.rs`). A character with
`collapse` that went down is no longer drawn on its left side at its position: the simulation's
record is handed over with the body (`BodyMotion::fall`) and the picture poses the body by it.
With a clip of the pack, the clip plays from the tick it went down on the simulation's clock,
held on its last key, the file's own swing taken out and the record's frame put in; the pose is
the clip's, to the bit. Without one, the engine's own fall from the stance the body stood in,
ending inside the box the record lays; on its back the feet fall outwards, face down the toes
come in, and every bone keeps its length. Down and alive it breathes over that last key as over
any lying pose (`downpose::Life`), dead it lies still, and the `down` clip does nothing while
the record is there. Getting up starts from that pose.

What changes for a host: nothing in the commands. The window and the automation hand the record
over with the posture; a picture taken through the eyes of a body that lies rolls with the body
(`CameraView::rolled`, 30° at the most, level at rest). The picture at rest is a function of the
record alone, so a viewer that comes late sees what one that watched the fall sees, to the pixel.
Between two ticks the box moves with the picture, as every other body does: the window takes it
from the posture as the display interpolates it (`Fall::at` over `pose::laid_between`), the rest
from the record. A body that lies still keeps its pose from picture to picture.

Checked by `collapse_pose`'s unit tests and, through a real simulation, by
`tests/collapse_picture.rs` and `tests/collapse_fall.rs`. The eye of a body that lies by a wall
is on the free side of it in the window (the engine's ray says the room on either side of the
box). **Open**: the engine's own fall is a stiff body, more a mannequin at rest than a person;
`view.render` has no wall to ask.

## Playing a clip by name

A character plays a clip of its model **by name** while the world is played: `anim.play`,
`anim.stop` and `anim.playing`. Built 2026-12-07 (M6, stage 10; `feat/anim-play`):
`gamecraft-sim/src/clips.rs` keeps what plays, `gamecraft-engine/src/anim_cmds.rs` are the
commands and `gamecraft-render/src/plays.rs` lays a clip over the pose. Decisions in
`decisions.md` of that date; the rows are in `control-protocol.md`.

### The simulation owns the clock

- A play is a record on the character, not a pose: the clip, its `layer`, whether it `loop`s,
  how long it fades in and out, the tick it began and the tick it ends. Its time is the
  simulation's (ticks times the step), so the same commands give the same clip time, the same
  `clip_ended` events and the same state hash on every machine, natively and as wasm, and a
  replay ends where its run did. The records count in the hash from the moment a clip plays: a
  world where none plays hashes as before.
- A clip of a known length ends on a whole tick: a `clip_ended` event, reason `ended`. A new
  play cuts the one it replaced (`replaced`); `anim.stop` fades it out over the play's
  `blend_out_s` (`stopped`). A character that goes down loses its play; one that is removed is
  forgotten without an event. One clip plays on a character at a time.
- **The host hands the model's clips over** (`Session::set_model_clips`; the world keeps them
  as derived data, outside the document and the hash): each clip's name, its length and whether
  it was made to loop. The project's readers give the animations of the model's file (their
  length from the file, a loop from the clip's extras) and, in front of them, the clips the
  list beside the model rebuilds (`mocap.md`; a recipe has no length before it is built, so
  its plays hold until stopped). With the list a name is checked and the nearest clip is named;
  `loop` left out takes the clip's own make, and `duration_s` left out its length. Without the
  list (a host that read no model) every play takes `duration_s` or holds and no name is
  checked: the picture then says which clips the model holds.
- `sim.state` lists the plays in `clips`, as `anim.playing` does.

### The layer

`layer` says which joints the clip takes, and the picture **blends it over the pose of the
locomotion by the play's weight**: 0 to 1 over `blend_in_s`, 1 while it holds, down to 0 over
its last `blend_out_s` or from `anim.stop`.

- `upper_body` (the default): the subtree of the hips without the legs and without the hips
  themselves. A wave or a reload over a walk: the steps go on.
- `arms`: the chains below `upperarm_l` and `upperarm_r` (the shoulder node of a rig that names
  it so); a clip that names no joint of an arm takes the channels it moves within the upper
  body instead.
- `channels`: only the joints the clip has a channel for.
- `body`: every joint; what the clip has no channel for takes its rest pose. The whole body is
  the clip's and shows as it was made.

The clip is sampled from the model's clips as the locomotion reads them: the file's own, or a
capture the list beside the model puts in the place of a name. A clip the model does not hold
draws nothing and is said once in the picture's problems, with the model's clips. The
procedural corrections on a covered joint (*Feet on uneven ground*, the weapon pose's hands)
count for what is left of the weight: at full weight a `body` clip shows as made, and at half
a foot is halfway to where the ground would put it.

The locomotion's graph is not touched: it runs underneath as the simulation says (speed,
stance), so when the play is over the character is in step without a transition. A played
clip's root travel is not taken out and it does not steer the character: it moves the body in
place.

### Scenarios

`clip_ended` is an event pattern of triggers and scripts (`scenarios.md`): `{event:
"clip_ended", who?, clip?, reason?}`, with `reason` one of `ended`, `stopped` or `replaced`. A
trigger's `do` and a script's `emit` may send `anim.play` and `anim.stop`; both are recorded in
the journal, so a replay derives them again.

### Checked

- `gamecraft-sim`: a play's weight over its fades, its length in whole ticks, a looping play
  that only a stop ends, a clip of no length, and the hash that changes while a clip plays.
- `gamecraft-engine` (`tests/it/anim_cmds.rs`): play, fade and end with the event; loop until
  stopped, then fade; a play that replaces another; a trigger and a script on `clip_ended` with
  the reason and `$who`; a character that is down or removed; a journal that replays to the
  same hash; the host's clips (the nearest name, the defaults, a model without clips); every
  bad parameter, and `panic_hunt`.
- Drawn (`tests/anim_play.rs`, a GPU test): the mannequin plays `pose_crouch` as the body (the
  picture is the crouch) and `run` as the upper body (the torso and the arms differ in about
  44 % of the body's pixels and the legs in about 5 %, the ground's soft shadow under them),
  and a clip the model does not hold changes nothing and is said.

## Open

- The first-person camera of a picture does not take the picture's spring kick of the player's
  own shot: the window raises its camera's pitch by it ([`WorldRenderer::recoil_deg`], not
  under reduced motion), `view.render`'s first-person camera looks along the character's look
  without it, and without the simulation's own kick and sway. The weapon's kick, the
  flash and the clips reach a picture since 2026-12-08 (*The shot*). (A character's clip by
  name is `anim.play`, above, and every host hands its plays over.)
- A weapon's play is still one clip, once. Looping a part's clip, blending two of them, a
  clip that follows a projectile's flight, and a sound with the clip. (A character's
  locomotion loops and blends; see above.)
- A model in the far level of a cell is merged at rest: a play is not seen beyond the cell's
  take-over distance.
- The keyframe maths is a port of VisionCraft's `visioncraft-core` (`keyframes.rs`, MIT,
  `ATTRIBUTION.md`): that crate depends on 3DCraft's, so GameCraft does not depend on it. If
  VisionCraft moves `keyframes` and `playback` into a crate of their own, this becomes a
  dependency and the port goes.
