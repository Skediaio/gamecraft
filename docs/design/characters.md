# Characters

A character is a model whose mesh follows a skeleton: crouched, prone, walking, aiming, with a
rifle in its hand and a vest over its torso. GameCraft owns the skeleton, the clips, the
blending, the pose and the protocol; VisionCraft's renderer is asked for linear-blend skinning
and nothing else. Status: **stage 1 built 2026-11-29** (glTF skins are read, a skinned mesh is
measured in its bind pose and `asset.list` says what a character's file holds) **and stage 3
built 2026-12-01**: skinned meshes are drawn skinned, and a character's model is posed by its
stance clips and its locomotion clips from what the simulation has of its body, in the window
and in `view.render`, and gear skinned on the skeleton takes its wearer's palette (*Drawing*).
Gear slots and layers, the first-person body, levels of detail of skinned meshes and
retargeted mocap with its `anim.import`, `anim.list`, `anim.get` and `anim.check`
(`mocap.md`, 2026-12-06) are built, and so is playing a clip by name (`anim.play`,
`anim.stop` and `anim.playing`, 2026-12-07; `animation.md`, *Playing a clip by name*). The split between the engine and
the renderer is a proposal the owner has not decided (`decisions.md`, *A game's own assets*
names the content question; *Skinned meshes are drawn by skinned items, posed per instance*
says how they are drawn). Since 2026-12-08 a layer hides what it covers of the layers under
it (*Layers hide what they cover*), which closes the roadmap's open item of the
hidden-under-layer rules.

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

## Drawing

Built 2026-12-01 (M6 stage 3, on VisionCraft v0.2.2's linear-blend skinning). Decisions in
`decisions.md` (*Skinned meshes are drawn by skinned items, posed per instance*).

A character without a model is drawn as a capsule with a visor (one body per size); one whose
model is hidden (`visible: false`) draws nothing, and no capsule takes the model's place. Since
2026-12-07 a character can be hidden itself (`visible: false`, or `entity.set {visible}` while
the world plays): it draws nothing and still walks, collides, sits in a vehicle and is followed
by the camera: the unseen driver of a car (`examples/ridgeback-run`), whose car is what the
player sees.

- **The upload.** The renderer's parse (`gamecraft-render/src/model.rs`) reads the skins with
  the host's reader: a primitive of a node with a skin that was read keeps the positions and the
  normals of the file (the transform of its node is not applied, the glTF rule), carries its
  four joints and weights per vertex, is a list of its own per skin, material and set of
  levels, and moves with no animated node. It is uploaded to VisionCraft with its skin
  (`MeshSkin`: a palette of the skin's joint count, 1 to 256 joints; a skin with more was
  refused by the reader and its primitives are rigid ones, said). `ModelData::skins` keeps the
  joints, their names and their inverse bind matrices.
- **A character's model draws its skinned prims through skinned items**, one per skinned prim
  and level of detail (`add_skinned_item`); the rigid prims of the same model stay in its
  level-of-detail item. A skinned item has one level and no cull distance in VisionCraft
  v0.2.5, so the engine chooses the level per character itself (*Levels of detail of skinned
  meshes*): a character's body is drawn at every distance, with no impostor and no dissolve,
  and casts no shadow into the cached far cascade (it does in the near ones, and its shadow
  follows its palette). A character with a `draw_distance_m` has its rigid parts culled there
  and its skinned ones not.
- **A static skinned model** (a statue with a skin) draws its skinned prims in their bind pose
  as parts of its plain item, with their levels, their draw distance and the far levels, as a
  rigid twin's would; only a character's model is posed.
- **The rig** (`gamecraft-render/src/rig.rs`): a model is posed when its first skin is the
  canonical humanoid's, every stance role found by its canonical name (`skeleton.md`, *The
  stance roles*) or through the name map its skin declares in `extras.gamecraft.humanoid`
  (`gamecraft_project::skin::name_map`), and the file has its stance clips. Its `Skeleton`
  (the joints over the file's nodes, the roles, the head's centre and radius from the rest pose
  and the model's box), its `StanceClips` and its `LocomotionClips` (the clips by name, with
  `speed_mps` and `loop` of `extras.gamecraft`,
  `gamecraft_project::skin::clip_extras`) are built once at load. Any other skinned model has
  no rig and is drawn in its bind pose, said once with what it lacks; a name map that
  misnames a joint is said too.
- **What the host hands over.** `WorldRenderer::set_bodies` takes, per entity, a
  `rig::BodyMotion`: the posture (upright, lean, the head's yaw and pitch), the simulation's
  `reach`, the velocity, how fast the facing turns, whether the body is on the ground and its
  input asks to run. Plain numbers, never hashed. The window builds it from the display's
  interpolated poses and the running simulation, with the turn rate over the last five ticks
  (`apps/gamecraft/src/pose.rs`); `view.render` passes the simulation's bodies in its
  `RenderRequest` and the host that draws turns them into motions (the turn rate over the
  pictures before). A character left out stands tall and still.
- **The ground under the feet.** `WorldRenderer::set_feet_ground` takes, per entity, a
  `foot_ik::FootGround`: the height and the normal of the ground under where each foot stood
  in the picture before (`WorldRenderer::character_feet`), found by the host with the engine's
  rays (`foot_ik::under_feet`: the window every frame, `view.render` after
  `WorldRenderer::pose_picture`). After the pose, each foot is moved onto it
  (`animation.md`, *Feet on uneven ground*).
- **The pose, each frame or picture** (`WorldRenderer::skin`): the motion under the character's
  measures and facing becomes the `Motion` of `animation.md`; a model with locomotion clips
  steps its `LocomotionState` (kept per character in the renderer) by the time since the
  picture before, at most 0.25 s, and draws what it plays; one without takes its stance pose.
  The palette is `fit · G[j] · IBM[j]` for every joint, as `pose.rs` computes it.
- **The body's clips** (`tools/characters/mannequin.py` over the gait maths of
  `base_body.py`, `tools/characters/README.md`):
  `idle`, `walk`, `run`, `crouch_idle`, `crouch_walk`, `prone_idle` and `crawl`, a plain
  procedural gait in place, found by name as `animation.md` says, each with its speed in `extras.gamecraft` (the walk and
  the run at the simulation's own speeds for the default character; the walk's step is the
  engine's own 0.75 m, so its footfalls match the footstep and the held weapon's bob). The
  generator measures every clip as the engine skins it, at each key and between the keys, and
  refuses the file when a gate fails: the lowest vertex on the ground, no leg past its reach,
  the heels a stride apart at a moving clip's widest stance, no hand over a shoulder and no
  wrist over an elbow (`tools/characters/README.md`).
- **Palettes per instance.** Every skinned item of the character's model then gets its
  instances' palettes: with their matrices when the instance list changed since the frame
  before (`set_skinned_instances`: VisionCraft re-sorts instances by ground cell, and a palette
  given apart would stay with whoever stands there), each in its place otherwise
  (`set_instance_palette`, nothing when the palette is the same). A palette is remapped joint by
  joint *by name* from the skeleton's order into the item's skin order, so a gear model's item
  can take its wearer's palette (gear is not built yet). One crowd update per item per frame:
  it drops every shadow cache, as a moved instance list does. A palette VisionCraft refuses, or
  a palette pool that is full, is a problem line and the item stays as it was.
- **Gear on the wearer's palette.** A character's *attachment* (`design/attachments.md`) whose
  model is skinned on the canonical skeleton (every stance role's joint by name:
  `CharacterRig::wearable`) is gear: it is drawn in the **wearer's frame**, whatever socket of
  the body names it (the socket only says who wears it), and its skinned item takes the
  **wearer's palette, remapped joint by joint by name** into the gear file's own joint order
  (a joint the body lacks is the identity). A gear file declares the body regions it covers
  fully in `asset.extras.gamecraft.gear.hides` (`["body_torso", ...]`): those nodes of the
  wearer are not drawn while it is worn, through the existing hiding of a model's nodes. A
  **rigid** attachment on a socket under a joint of a posed body (`socket_head` under `head`)
  follows the joint: its frame is the socket's frame in the body, moved by how far the joint
  moved from its rest and by the body's fit. A chain past the first socket (an NVG on a
  helmet's own socket) composes as before on top of the posed first frame. The hidden
  character's own body is drawn without its head and neck since 2026-12-04, posed by the
  weapon it holds (`held-weapon.md`, *The body in the first person*; before, it was left out
  of its skinned item), and its gear is drawn with its palette. The worn list (*Gear on the wearer*) adds the slots, layers, `covers`, variants and
  the first-person rule of `skeleton.md`'s table on top of it.
- **The weapon pose** (built 2026-12-03, M6 (e); the cheek weld 2026-12-04;
  `gamecraft-render/src/hold.rs`). A character
  whose weapon is in its right hand (the slot whose `held_socket` lies under the `hand_r` joint,
  or an attachment on such a socket) is posed over its stance by `Skeleton::hold`, a function of
  the stance pose, the simulation's aim pitch and `aiming` (from `BodyMotion`) and the weapon's
  sockets: nothing of it is written to the world or the simulation, so no hash changes.
  - *The grip.* The weapon is placed so that its node `socket_grip_r` (its origin when it has
    none) is exactly on the right hand's `socket_hand_r`: the weapon's frame is
    `hand * rest_hand^-1 * mount * grip^-1` (the same as every other mount of that socket,
    with the grip's inverse). The right arm reaches it by the two-bone solver, the forearm roll
    shared with the upper arm.
  - *Low ready* (`aiming` false): the weapon at the chest with the muzzle down and across,
    clear of the torso (a test checks that no vertex of the example weapon is inside the torso mesh,
    standing and crouched).
  - *Aimed*: the weapon is raised to the shoulder along the bore, which
    follows the simulation's aim pitch (to within a degree in every stance) and yaw within the
    body's turn: the spine blades 30 degrees to the weapon side and bends with the pitch (40 %
    of it up to 25 degrees, the head turned back to the aim). The raise eases over 0.25 s
    (`hold::raise`; the first frame of a character jumps to its state). Prone, the weapon is
    always aimed (a prone character cannot lower it).
  - *The cheek weld* (since 2026-12-04, asked for by the sandbox game, request 60; one pass,
    every step scaled by how far the weapon is raised, so the low ready is untouched):
    1. the left clavicle swings 30 degrees forward (`PROTRACT_DEG`); in the first person the
       right one shrugs 30 degrees (`WELD_SHRUG_DEG`), so the right shoulder rises to the stock.
       In the third person (since 2026-12-09, a pack's report of a shoulder hunched to the ear)
       the right shoulder stays down, low behind the stock, as a modern infantry stance has it,
       and the head comes to the stock instead: the butt sits high in the pocket, its centre
       at the collarbone's height and its toe in the pocket below (`POCKET_HIGH_M`, 0.07 m
       inboard, 0.08 m up and 0.02 m forward of the shoulder joint; the first person's
       `POCKET_M` goes with its shrug);
    2. the neck and the head roll 40 degrees towards the stock about the bore through the base
       of the neck (`WELD_HEAD_ROLL_DEG`; the sandbox game estimated 30);
    3. the sight goes over the **right eye**: `eyes` 0.032 m along the head's own right
       (`WELD_EYE_ASIDE_M`);
    4. the chin tucks, the head keeping its look (the neck nods, the head nods back), by the
       angle that brings the right eye onto the line from the **shoulder pocket** to the stock's
       butt, at most 45 degrees (`WELD_TUCK_MAX_DEG`): solved in closed form, once more from
       where the nod put the eye. The pocket is the right shoulder joint 0.06 m inboard, 0.02 m
       down and 0.02 m forward, in the posed chest's axes (`POCKET_M`; the sandbox game's
       estimate); the butt is the centre of the model's rear face (its box), at half the sight's
       height (`HoldKit::butt`); without a box there is no weld but the roll;
    5. the relief is the one that puts the butt in the pocket along the bore, from 7 cm up to
       35 cm, or the weapon's own `eye_relief_m` when that is larger (`RELIEF_MIN_M`,
       `RELIEF_STOCK_MAX_M`, `stock_relief_max`; it was 18 cm, `RELIEF_MAX_M`, until 2026-12-09,
       which pulled a stock whose sight is far down it into the body, and 10 cm before that;
       `RELIEF_MAX_M` is still the cap of a weapon without a stock); the support shoulder then
       swings further forward as far as the handguard is out of reach (at most 30 degrees more,
       `PROTRACT_MORE_DEG`), and only then the relief shrinks as before.
    6. the trigger elbow (third person, since 2026-12-09) hangs 45 degrees below the
       horizontal through the shoulder (`AIM_ELBOW_BELOW_DEG`), the upper arm down along the
       body rather than winged out and up: the two-bone solver's pole is chosen on the circle
       the elbow can lie on about the line from the shoulder to the grip, at that height and on
       the arm's outer side (`hanging_pole`), blended in by the raise; an elbow that cannot
       hang that low or high takes the nearest height (measured, standing: 42 degrees level
       and aside, 30 degrees looking 15 up, the grip then too high for lower). The
       first person's arm is as before. The butt then ends 1.4 to 1.8 cm from the pocket for
       the example weapon, 2.4 to 3.9 cm for the other stocks, the chin tucked 1 to 33 degrees;
       crouched up to 7.1 cm (5.6 before).
    **Held to** (`WELD_TOLERANCE_M`, standing, measured on the mannequin for the example weapon
    and for stocks with the sandbox game's M16A4 and M249 sockets, level and 15 degrees up and
    30 degrees left): the butt within 5 cm of the pocket (measured 1.9 to 4.4 cm), both hands on
    the weapon, the sight over the right eye, the head's lean the roll. **Stated**: crouched, up
    to 7.5 cm (the stance leans the chest so far forward that the head is 24 cm ahead of the
    pocket, and the relief bottoms out); prone, up to 15 cm (the support arm was short of the
    handguard there before the weld, and still is; 14.0 cm measured 15 degrees up since the
    prone stance lies on the ground as high as its chest is thick, 11.5 cm where it lay in
    the ground);
    looked hard aside or down, the relief's limits leave more. The third person's aimed pictures changed with this; every low-ready
    picture is byte-identical to the commit before.
  - *The support hand* reaches the node `socket_handguard` (the centre of the left palm,
    rotation `[-0.5, -0.5, 0.5, 0.5]`: fingers along -Z across to the weapon's +X, the palm
    facing up) by the two-bone solver, to within a millimetre when the arm is long enough. When
    it is not, the support shoulder swings further forward, then the eye relief shrinks from
    where the stock put it towards 7 cm (the weapon comes back to the shoulder), then the hand
    reaches as far as the arm goes (prone it falls about 3 cm short) and the report
    (`HoldReport::left_reached`) says false. A weapon without the node is held in the right hand
    only (the left arm stays down) and the picture's `problems` says, once,
    `Model `x` has no `socket_handguard`: a character holds it in the right hand only`.
  - *Fingers*: a fixed curl of the three joints of each finger and the thumb round the grip and
    the handguard (`FINGER_CURL_DEG`, `THUMB_CURL_DEG`).
  - *A reload* (2026-12-04, `held-weapon.md`, *A visible reload*): while the simulation has a
    reload under way for the character (`WorldRenderer::set_reloads`, from `Sim::reload_of`),
    the weapon is tilted about its grip and brought in towards the body's middle, and the
    support hand goes through the sequence: to the magazine well (`socket_magazine_well`),
    drawing the magazine, away to the pouch, back, seating it, and for a weapon that ran
    empty on to the charging handle (`socket_charging_handle`), pulling it and letting it go.
    The weapon's own clip `reload` or `reload_empty` plays instead where the file has one,
    fitted to the reload's time; the magazine and the handle are moved by hand where it has
    none. Still a function of what the host hands over: the reload is read, never kept.
  - *Lowered, and the run's pose* (2026-12-04, `held-weapon.md`, *Lowered on a toggle* and
    *The run pose*): while the simulation has a character's weapon down
    (`WorldRenderer::set_down`, from `Sim::weapon_down`: lowered on a toggle, or down by a
    run) the weapon is drawn low against the chest with its muzzle down, or low and across
    while it runs, coming up over the raise's time; off the sights whatever the aim says, and
    a lying body never. The hands follow the weapon. A function of what the host hands over,
    as the reload is.
  - *First person*: the viewer's own weapon is placed from its hold data to the eye
    (`held-weapon.md`), tilted as the third person's is while it reloads, and in the lowered
    and run poses of its own there; its body takes the pose of that weapon
    (`Skeleton::hold_given`, since 2026-12-04; `held-weapon.md`, *The body in the first
    person*): the same weld, the relief reported as it comes out, the support hand at the
    reload's places on the weapon as it is, and off the sights while the weapon is down, as
    the third person's is. A character that is down is not held.
  - *Cost* of one more holding character, counted: one `rest_space` of the rig recomputed per
    frame (a matrix per node), about six partial rig solves (spine, head, two arms), no extra palette
    (the body's own is changed in place), no extra draw (the weapon is the draw it already was).
- **Carrying a body** (the carry pose; built 2026-12-19, M6, the grip of 2026-12-20;
  `gamecraft-render/src/carry.rs`). A character the simulation says holds a dynamic body
  (`held` in `sim.state`: a crate, a lantern, a ball) is posed over its stance by
  `Skeleton::carries`: a function of the stance pose, the simulation's report of the carry
  (`gamecraft_sim::Carry`, handed over in `BodyMotion::carry`: the style, the body's centre
  in the character's own frame and how far it reaches along the character's right, up and
  back, metres) and a weight. The legs, the hips and the head are never touched: a walking
  character keeps its walk and a crouched one its crouch, and only the arms carry. The pose
  comes after the seat and before the weapon pose, and not at all for a body that sits, is
  down, swims or is drawn unposed (a far level). Before 2026-12-19 the arms swung as if the
  hands were empty and the body hung at a fixed point, whatever the character carried.
  - *The style is the body's to say* (`carry` of a `body` component, `body.add`: `"one_hand"`
    or `"two_hands"`; `design/physics.md`, *Pick up and throw*). A body that says nothing is
    carried in one hand when it is at most 5 kg and 0.2 m in its bounding radius
    (`CarryStyle::by_default`), a lantern or a ball; anything else in both hands.
  - *Both hands* (gripping the sides since 2026-12-20): a hand on each of the body's side
    faces, its left and its right in the character's frame (by the body's reach along the
    character's right), where a person takes a crate: a third of the way up from its bottom
    (`GRIP_HEIGHT_SHARE`), a little ahead of its near face (`GRIP_FORWARD_M`, 4 cm, and never
    beyond its far face), the palm flat against the face (`GRIP_OFF_M`, 2 cm) and facing the
    body, the fingers forward, the thumb up, the elbows bent and near the trunk. A body
    narrower than `GRIP_MIN_ASIDE_M` (8 cm) on each side of its centre is held from under
    its near lower edge instead: both palms up under its bottom, a fist apart, the thumbs
    out, the fingers forward. Until 2026-12-20 the wrists rested flat on the near face, a
    palm's length (`PALM_M`, 5 cm) under the centre, the forearms straight ahead, which from
    the side read as pushing a box. On the engine's mannequin a crate of 0.6 m and 16 kg is
    held with both wrists on its sides to within a centimetre, the elbow bent 35 degrees and
    the wrist 19 (the crate hangs a hand's length from the chest, where the simulation holds
    it), and so over a whole walk (`tests/carry_pose.rs`).
  - *The hand's turn*: with both hands the hand ends with its palm on the body and its
    fingers forward, and the forearm takes `FOREARM_ROLL_SHARE` (60 %) of the twist about
    itself, as the weapon hold does (*The weapon pose*, above), so the wrist bends by what is
    left: 19 degrees on the crate. Where a palm faces is read from the rig once per frame
    (`carry::hand_at_rest`): a rig with the mannequin's finger joints says it by its thumb,
    its little finger and the tip of its middle finger (hands are mirrored: the left palm's
    normal is the one cross product, the right palm's the other); a rig without them is taken
    as the weapon hold takes one, the palm towards the body's inside at rest and the fingers
    along the forearm. In one hand the hand keeps its clip's turn.
  - *One hand*: the left hand over the near shoulder of the body (halfway up its near side,
    the wrist pushed out over it by a palm's length); the right arm is the clip's.
  - *Out of reach*: a wrist stops where the bones end (a straight arm, 96 % of their length,
    `seated::REACH_SHARE`) and `CarryReport::hands_miss_m` says how far it is short, per arm
    in `rig::ARMS`' order (`hands_at`: where each wrist went). From under, the hands reach a
    narrow body only while its bottom is low enough at the hand point's height: on the
    mannequin one at most 16 cm tall; the bottom of one 60 cm tall is 14 cm beyond a straight
    arm, which is the hold point's doing (`design/physics.md`), not the pose's.
  - *Blended in*: the weight goes from 0 to 1 over `FADE_S` (0.2 s) from the take and back
    over the same time after the throw or the put-down, kept per character in the renderer
    (`carry::fade`), by the time between the pictures.
  - *Where the body is* is the simulation's (`design/physics.md`, *A held body stays a dynamic
    body*). Until 2026-12-19 its centre was kept ahead by its bounding radius, which hung a
    0.6 m crate 27 cm beyond what the mannequin's arms reach; since then it is kept ahead by
    the body's reach towards the character as it is turned, so the arms hold it where the
    hands are (`tests/carry_picture.rs`: the mannequin walking with a crate and with a
    narrow case, the stills `carry-walk-side.png`, `carry-walk-front.png`,
    `carry-walk-three-quarter.png`, `carry-narrow-side.png` and
    `carry-narrow-three-quarter.png`).
  - *Cost* of one more carrying character: two partial rig solves (the arms), one
    `rest_space` of the rig (where the hands' palms face at rest), no extra palette, no extra
    draw (the body is the item it already was).
- **Dragging a body that is down** (the drag pose; built 2026-12-29 and mended the same
  day; `gamecraft-render/src/drag.rs`). A character the
  simulation says drags a character that is down by its shoulders (`dragging` in
  `sim.state`; `physics.md`, *Dragging a body*) is posed over its stance by
  `Skeleton::drags`: a function of the stance pose, the simulation's report
  (`gamecraft_sim::Dragging`, handed over in `BodyMotion::drag`: the body's left shoulder,
  its right one and the middle between them in the character's own frame, metres, where the
  simulation keeps them), a weight, and the ground under its feet (`foot_ik::FootGround`,
  as `feet_on` had it). The knees bend and the pelvis drops towards the body: it sinks
  `DRAG_CROUCH_M` (0.35) for a body whose chest is `DRAG_CROUCH_FOR_M` (0.34) over its feet
  and less, never under `DRAG_CROUCH_MIN_M` (0.15), for one higher (a slope the holder
  stands below), and comes `DRAG_LEAN_M` (0.15) towards the body over its toes; each ankle
  goes onto the ground under it with its sole flat as at rest, not on its toes as the step
  had it, and no ankle further forward than the body's head (`DRAGGED_HEAD_NEAR_M` before
  its chest, the toes' reach besides). So the holder squats over the body, its feet behind
  the body's head. The trunk folds forward about the waist by `DRAG_BEND_DEG` (65) towards
  the body; the head comes back up by `DRAG_HEAD_LIFT_SHARE` (60 %) of the fold, to look at
  the body and not at the ground. Each wrist goes onto the shoulder of its own side, a
  palm's thickness above it, the palm down on it and the fingers forward over the body, the
  elbows bent and turned out; a hand that cannot reach stops as far as its bones go and
  `DragReport::hands_miss_m` says how far it is short. The pose comes after the carry and
  before the weapon pose, and not at all for a body that sits, is down, swims or is drawn
  unposed; blended in and out over `carry::FADE_S` as the drag begins and ends. On the
  engine's mannequin, whose arms reach 0.56 m, each wrist is under 0.1 m from its shoulder
  with its elbow over 100 degrees, on flat ground and on a slope of 20 degrees
  (`tests/drag_picture.rs`). The simulation names the body's left shoulder first, seen from
  the body itself, for the holder's left hand: right first, the hands crossed over the
  chest and on a slope the near arm folded back up.
- **A body that is dragged lies on its back** (`Skeleton::dragged_body` and the instance
  `lying_back` in `renderer.rs`; 2026-12-29). A body the simulation says is dragged
  (`dragged_by` in `sim.state`; `BodyMotion::dragged`) is drawn limp, by no clip of its
  own: the rest pose under an instance that lays it on its back, its feet at the entity's
  position and its head towards the holder, its axis `DRAGGED_AXIS_M` (0.095) over the
  ground, turned about its feet onto the plane of the ground under it
  (`BodyMotion::dragged_normal`, `Sim::lying_normal`: the plane through the ground under
  its feet, its middle, its head and either side), so it lies on a slope. Its trunk is
  lifted `DRAGGED_LIFT_DEG` (35) about the waist, so its shoulders are 0.34 m over the
  ground where the holder's hands go, while its pelvis, thighs and heels stay on it; each
  hand rests beside its hip as far as its arm reaches, the palm up; the feet point with
  their toes `DRAGGED_TOES_OUT_DEG` (20) out; the head turns `DRAGGED_HEAD_TURN_DEG` (20)
  to one side. The oracle (`tests/drag_picture.rs`): its pelvis and both heels within 0.1 m
  of the ground under them, flat and on the slope; its shoulders 0.2 to 0.45 m over it; no
  limb of it above its own chest; both shoulders at one height. A body drawn on its side by
  its lying clip and rolled onto its back whole by the instance gets a leg in the air and a
  shoulder through the ground, so it is drawn in the rest pose; the fit's shift for a clip
  that lies is let go, as the feet are at the entity's position.
- **Gear on the wearer** (built 2026-12-03, M6 (a)). See *Gear on the wearer* below.
- **A rig checked at import** (since 2026-12-03, `skeleton.md`, *A rig checked at import*):
  a character wearing a model whose rig is refused is the small magenta box with the reason in
  `problems`, as an unreadable model is; one drawn with problems has them said at every sync.
  `model.check` says the same of the file before it is worn. A joint map beside the file
  (`<file>.joints.json`) is read with it.
- **A picture and the live quality.** A still or a photo with a skinned item draws with skinned
  pipelines of the picture's own quality (VisionCraft v0.2.4). Until v0.2.4 the renderer made
  them for the live quality only, and `view.render` set the picture's quality for the picture
  and the live one back after it, two pipeline sets a picture; that workaround is gone.
- **Checked** (`tests/skinned_poses.rs`; the reader's numbers are `tests/skinned_parse.rs`): a
  skinned plank and the mannequin draw as their rigid twins
  in the bind pose (0 of 4 785 covered pixels differ; the base body differed in 78 of 4 453:
  edge pixels of single-precision vertices); a character walks without a rebuild; the hidden
  character's body is drawn without its head
  and neck since 2026-12-04 (`tests/first_person_body.rs`; before, it was left out of its
  skinned item); the palette the renderer hands over is what the maths gives, to the bit; the
  top of the head is drawn within 4 pixels of where the maths puts it; crouched, the body is
  lower; prone, it is long and flat from the side.

## Gear on the wearer

Built 2026-12-03 (M6 (a)). The worn items are a plain list on the character's `model`
component, `wears`, in the order they were put on (at most 32; written only when there is one,
so a world without gear keeps its text and its hash). An entry is the item of the pack's
`items.json` in the form of `skeleton.md`'s table, read as it is (the other keys of an item are
ignored): `mesh` (required: a path inside `assets/`), `id`, `slot`, `layer`, `mount`
(`skeleton`, the default, or a socket), `hides`, `covers`, `provides_sockets`, `wants_variant`,
`variants` (name to mesh) and `first_person` (`both` or `third_only`). `gamecraft_world::gear`
holds the type and `resolve`, the rules of the table as a pure function of the list (nothing
derived is stored): a slot holds one item, the first of the list (a later one is not worn and
the picture's `problems` says so); items go from the lowest layer up; an item of a lower layer
mounted on a socket that a higher one `covers` is dropped; a higher item's `wants_variant`
swaps the mesh of the item in that slot of a lower layer for the named variant (said when it
has none); `hides` is the union over what is worn. An item whose `layer` is 0 takes the usual
layer of its slot (`gamecraft_world::gear::default_layer`: the *Layer* column of
`skeleton.md`'s table, `uniform_top` 20, `armour` 40, ...), so a list that names slots and no
layers still orders itself; an item of a slot the table does not name, or no slot, is at 0.
The inventory's container slot with `worn: true` will fill the same list later: nothing links
them now.

- **Skinned gear** (`mount: skeleton`) is drawn by the renderer's existing wearable path: the
  item's skin is bound to the wearer's skeleton by joint name, it takes the wearer's palette, so it
  follows every pose and the weapon pose too. A model whose skin is not on the canonical
  skeleton is drawn at the wearer's origin as it was, and `problems` names it
  (`Model `x`: worn on the skeleton but not posed by it (why); it is drawn rigid at the
  character's origin`).
- **Rigid gear** (`mount: socket_head` or `head`) sits on the socket of the wearer's model and
  follows the socket's joint: its origin is the socket's point on the posed body
  (`WorldRenderer::worn_frame_of`).
- **Hiding**: the nodes of the wearer's own model named in the union of `hides`, and in
  the `extras.gamecraft.gear.hides` of every skinned item's file, are not drawn; and since
  2026-12-08 the triangles of the wearer and of every lower layer that lie in those regions
  (*Layers hide what they cover*).
- **First person**: an item with `third_only` is not drawn for the character the view is
  through (`set_hidden_character`); the viewer's own body is left out as before.
- **Assets**: the meshes and variants of the worn list are handed over with the other models
  (`attachments::visit_assets`).
- **Command surface**: `entity.set_component` / `entity.add` take `wears` in the model
  component's JSON (`control-protocol.md`); `entity.get` says how the list comes out (`gear`:
  per item its layer, the regions it hides and those a higher layer hides of it). A `hides`
  entry that is no body region is refused, naming the nearest one.
- **Checked** (`tests/gear_worn.rs`, `tests/helmet_look.rs`, `tests/gear_poses.rs`, one file
  `gear_worn` split by subject on 2026-12-07; `gamecraft-world` `gear::tests`): the table's rules; the
  vest's torso hidden (the body's triangles fall); a rigid helmet's origin on `socket_head`,
  standing and crouched; `third_only` not drawn for the viewer; a model that does not fit named.

## Layers hide what they cover

Built 2026-12-08 (the roadmap's open item *the hidden-under-layer rules*; `decisions.md` of
that date). Where a layer covers another, the one under it poked through when the skin moved:
a shirt's chest through a vest at a shoulder, at a hip, in a crouch, because the two are
weighted to different joints and no garment is modelled over another's every pose. The rule
is a body-part mask: each worn item says which body regions it covers, and a region covered by
an outer layer is not drawn for anything under it. Render-only: nothing of it is in a document,
and no hash moves.

- **The regions** are the sixteen of `skeleton.md` (*Body regions*: `body_head`, `body_neck`,
  `body_torso`, `body_pelvis`, `body_upperarm_l/r`, `body_forearm_l/r`, `body_hand_l/r`,
  `body_thigh_l/r`, `body_shin_l/r`, `body_foot_l/r`), as one table in
  `gamecraft_world::gear` with the canonical joints of each: every joint of the canonical
  skeleton lies in exactly one, and a joint the table does not name in none. The list is the
  one the mannequin's region nodes are named by, so a garment names in `hides` what it covered
  there before.
- **The region of a triangle** (`gear::triangle_regions`): over its three corners the weights
  are summed per region, and the region with the most wins, the lowest on a tie, as
  `tools/characters/base_body.py` splits a body. A palette row counts for the region of the
  canonical joint it *follows* (the rig check's name for the row: a joint map applied, an
  extra weighted joint following its nearest canonical ancestor), so a pouch joint under
  `spine_03` lies in the torso. A rigid primitive has no region, nor has a triangle whose
  corners the lists do not both hold, with a weight that is not a number, or bound to joints
  the table does not name: those are drawn.
- **What covers what** ([`gear::resolve`]): an item's regions are its `hides` (and what its
  file declares in `asset.extras.gamecraft.gear.hides`). For each worn item, the regions of
  the items at a **higher** layer are `Item::hidden`: its triangles there are not drawn.
  Items of the same layer both draw whole (equal layers hide nothing of each other); an item
  hides nothing of itself. The body is under everything: it is not drawn in the union of all
  that is worn, by the names of its nodes as before *and* by the region of its triangles, so
  a body that is not split into region nodes (another rig under a name map) is hidden too. A
  gear **attachment** on the skeleton (the older path, not in the worn list) hides the body's
  nodes and regions by its file's declaration, and no layer: it has none.
- **One function decides** ([`Regions::hides`]): a triangle of region `r` is drawn unless the
  set of regions covered over its item holds `r`; a triangle of no region is always drawn.
  Tested without a GPU (`gamecraft-world`'s `gear::tests`): the region of a triangle from its
  weights; a vest over a shirt hides the shirt's torso triangles and keeps its sleeves; equal
  layers both draw; hostile lists resolve.
- **The layer of an item** is its own, else the usual layer of its slot
  ([`gear::default_layer`]: the table of `skeleton.md`), so a pack that names slots and no
  layers gets clothing under a vest under plates under pouches: `uniform_bottom` 10,
  `uniform_top` 20, `gloves`, `boots` and `face` 30, `eyewear` and `armour` 40, `headset` 45,
  `chest_rig` and `helmet` 50, `backpack` and `nvg` 60.
- **In the renderer** (`gamecraft-render/src/renderer.rs`, `build_variant`): the body of a
  character and each worn item are drawn through a variant of their model with the triangles
  of the covered regions left out of every skinned prim (the vertices stay, the indices go),
  built once per set of nodes and regions at the sync that needs it, kept with the model, as
  the variants that leave nodes out are; a rigid part stays whole, a set that could not be
  built is said and drawn. The level of detail, the palette per instance and the culling are
  as for the model as it is. What is hidden and what is cut is a function of the body's and
  the gear's files (`gamecraft_render::dressed_of`), and since 2026-12-28 the native
  window's reader reads the variants and cuts their triangles on its threads ahead of the
  build, which only uploads them (`design/streaming.md`, *Reading off the frame*); in the
  browser the build reads them itself, once per set of nodes.
- **Nothing hidden** (rule 4): `entity.get` of a character answers `gear` with, per worn item,
  its layer, the regions it hides, the regions of it a higher layer hides and by which items,
  the union and the problems of the list; `view.render`'s `stats.models` rows carry
  `covered_triangles`, the triangles the instances drawn leave out
  (`control-protocol.md`).
- **Never a panic** (rule 12): a `hides` entry that is no region is refused by the world's
  validation with the field, the name and the nearest region (`body_torsoo` →
  `body_torso`); a list that was never validated resolves without one (a name that is no
  region hides nothing); a body without a skeleton has no skinned prims, so nothing is
  filtered; an item that covers nothing is drawn whole.
- **Checked** (`tests/gear_worn.rs`, `a_vest_hides_the_shirt_under_it`, GPU): a shirt in three
  primitives, its chest bound to `spine_05` under a vest bound to `spine_03` and sleeves on
  the upper arms; crouched, the vest's `hides` leaves the chest's twelve triangles out
  (`covered_triangles` 12, the two sleeves' 24 stay), and with the two at one layer both draw
  whole. The stills `gear-layers-before.png` and `gear-layers-after.png` are the evidence.

Not done: a partial cover (a short sleeve, a low-cut vest) still needs the lower item's own
`variants` (`deflated`) or a finer split of the regions; the regions are the canonical body's,
not a pack's own.

## Levels of detail of skinned meshes

Built 2026-12-03 (`gamecraft-render/src/skinned_lod.rs`, `tests/skinned_lod.rs`).

- **The convention** is a rigid model's (`gamecraft_project::lod`): meshes named
  `<name>_LOD0`, `<name>_LOD1`, ... (or `MSFT_lod`), every level skinned to the same skin.
  Each level of each skinned prim is a skinned item of its own; all share the skeleton, so a
  character has **one palette**, posed once per frame whatever its level.
- **The distances** are a rigid model's too: the `model` component, then the file, then the
  screen-size rule from the model's size (`lod::rule`). The level is chosen per character
  from the distance between the camera and its bounding sphere, scaled by the quality's
  distance share and by the view's field (`culling::field_scale`: a lens keeps a body's detail
  as far as it magnifies, `decisions.md`, 2026-12-06), with VisionCraft's own choice and
  hysteresis (`vc::lod::select`, 1 m either way); a rigid item chooses per 8 m cell, a
  character for itself. Past the last end a character keeps the coarsest level (a skinned item
  is never culled by distance).
- **A level change is no rebuild.** The items of every level exist from the sync; each
  frame a character's palette goes to the item of its level only. When a character changes
  level, both items get their instance lists again with the palettes
  (`set_skinned_instances`); otherwise each palette goes in its place. A model with one level
  draws exactly as before. Gear on the skeleton chooses its level by its own model's levels
  and distances, from its wearer's place.
- **Not done**: a lower palette rate far away (it would save the upload, not the pose, which
  is the larger cost), and a rigid far level or impostor for a skinned body.
- **Measured** (`a_squad_far_away_submits_a_share_of_its_triangles`, a picture of 1280 x 720,
  the triangles of the view pass less the empty world's): the mannequin as committed against
  the mannequin with a second level built in the test (each region clustered on a 5 cm grid:
  10 088 and 2 092 triangles; the committed mannequin has one level, as Blender is not where
  the test runs; software Vulkan, 2026-12-03):

  | characters | distance | before: triangles, draws | after: triangles, draws | after: at LOD0 / LOD1 |
  |---|---|---|---|---|
  | 1 | near (4 m) | 10 088, 45 | 10 088, 45 | 1 / 0 |
  | 1 | mid (20 m) | 10 088, 39 | 2 092, 39 | 0 / 1 |
  | 1 | far (60 m) | 10 088, 36 | 2 092, 36 | 0 / 1 |
  | 10 | near | 100 880, 45 | 100 880, 45 | 10 / 0 |
  | 10 | mid | 100 880, 39 | 20 920, 39 | 0 / 10 |
  | 10 | far | 100 880, 36 | 20 920, 36 | 0 / 10 |
  | 50 | near | 504 400, 45 | 392 456, 50 | 36 / 14 |
  | 50 | mid | 504 400, 39 | 104 600, 39 | 0 / 50 |
  | 50 | far | 504 400, 36 | 104 600, 36 | 0 / 50 |

  Asserted: up close with one row the counts are equal; mid and far, at most a third of the
  triangles and no more draws; mixed levels, at most one more draw per region. A skinned item
  is not culled to the view, so every body's triangles count whether it is in the picture or
  not. The body changes level at the rigid rule's 7.685 m, held 0.5 m past it and 0.5 m inside
  it, with no rebuild.

## What is not here yet

- **Gear from the inventory**: the container slot with `worn: true` will fill the worn list
  (*Gear on the wearer*); nothing links them yet. A gear file's rig is checked at import and by
  `model.check` (*A rig checked at import* in `skeleton.md`).
- A rigid far level or impostor of a skinned body (its levels of detail are built: *Levels
  of detail of skinned meshes*). It is a stage of M6 (`roadmap.md`). Built since this list was
  begun: the foot IK (*Feet on uneven ground* in `animation.md`, 2026-12-04), the first-person
  body (`held-weapon.md`, *The body in the first person*, 2026-12-04), the mocap commands that
  import, list, get and check a clip (`mocap.md`, 2026-12-06) and playing a clip by name
  (`anim.play`, `anim.stop`, `anim.playing`; `animation.md`, *Playing a clip by name*,
  2026-12-07).
- **Prone locomotion** of the body (`prone_idle`, `crawl`) is authored since 2026-12-04
  (*Animation*, `decisions.md` of that date). Directional variants (`walk_left`, ...), turns
  in place, jumps and landings are not authored, and the procedural gait is a placeholder
  for retargeted mocap (`tools/characters/README.md` says what it lacks; the retargeting is
  built, `mocap.md`, and waits for a capture the engine may ship).
- **Content.** The engine's own character is a mannequin a script makes in Blender (rule 15,
  rule 16; `decisions.md`, 2026-12-03): `examples/characters/mannequin.glb`, made by
  `tools/characters/mannequin.py` on the canonical skeleton (`design/skeleton.md`) on the
  joints of the generated base body, with its stance clips and its procedural locomotion clips
  (`idle`, `walk`, `run`, `crouch_idle`, `crouch_walk`, `prone_idle`, `crawl`, each with the speed it was made for in
  `extras.gamecraft`); a game's characters, clips and gear are its pack's.
