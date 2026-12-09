# The canonical humanoid skeleton

One skeleton that every human body, uniform, vest, glove, boot and clip of a game shares, so
that a piece of gear made for one body fits every body, and a clip made for one body moves
every body. Status: **specified 2026-11-29** (M6), with a body that uses it:
`examples/characters/mannequin.glb`, made in Blender by `tools/characters/mannequin.py` since
2026-12-03 on the joints of the generated base body that came first (`base-body.glb`,
`tools/characters/base_body.py`, kept for now). The reader
that fills the stance roles by name is built (2026-12-01, *The reader of roles by name*);
bone sockets that follow their joint and gear binding are not yet (*What is not here yet*).
Decisions in `decisions.md` (*One canonical
humanoid skeleton, with Unreal-style names, in an A-pose*).

The joint table as data, for scripts and tests: `tools/characters/canonical-humanoid.json`
(the name, parent, stance role, VRM name and body region of each joint, and the Anny bones
it takes). This page and that file say the same; when they differ, the file is wrong.

## The rig

**74 joints**, made from Anny's default 104-bone rig (the MakeHuman rig without its face):

| Kept or changed | Why |
|---|---|
| Spine of five, neck of three, head | A lean and a look spread over many joints bend smoothly; they cost a matrix each. |
| Fingers: three bones each, a metacarpal under each of the four fingers, three for the thumb | A rifle grip, a trigger finger and a support hand on a handguard need them (38 joints of the 74). |
| No face bones | Nothing needs a face that moves yet. MakeHuman's full rig (163 bones) adds 59 bones for the face, the tongue and the eyelids, and bones without weights; a later face is a set of extra joints under `head`, which the rule *Extra joints* allows. |
| The two eye bones folded into `head`, one `eyes` joint added | The stance pose needs one joint where the eyes are (its `eye` role), and the camera needs one point. The eyeballs follow the head. |
| The five toes of a foot folded into one `ball` joint | A boot bends at the ball of the foot and nowhere else (28 joints become 2). |
| `pelvis.L/R` folded into `pelvis`; MakeHuman's `shoulder01` into `clavicle` | Short bones between the pelvis and the hip, and between the collarbone and the shoulder, that no clip in a game library keys. |
| Twist bones moved out of the limb chains: `thigh_twist_01`, `calf_twist_01`, `upperarm_twist_01`, `lowerarm_twist_01` are leaves under their limb joint | The chains are straight, hip-knee-ankle and shoulder-elbow-wrist, as a two-bone solver needs: `pose.rs` checks that a leg's knee is the child of its hip and its ankle the child of its knee. The twist joints keep the weights of the half limb they deform, so a later procedural twist (or a clip) can take part of the roll without the candy-wrapper collapse of linear-blend skinning. |
| A `root` joint on the ground at the origin | Where the model stands. It carries no weight; a clip with root motion keys it and the engine throws that motion away (the simulation is authoritative). |

Against the alternatives: Anny's 104 bones as they are would fail the leg check (twist bones
sit between hip and knee) and cost 30 joints for toes and pelvis halves nobody animates;
MakeHuman's 163 bones add a face that nothing uses. 74 joints are well under the palette's
256: 4 736 palette bytes per character (`animation.md` measured 113 µs per stance pose and
palette for 104 joints in a debug build; the work is linear in the joints).

## Names

Lower snake case, `_l` and `_r` for the character's own left and right, numbered from the
root outwards (`spine_01` is the lowest). They are the names of Unreal Engine's mannequin,
the naming most game animation tools and humanoid asset libraries already map, so a name
map from those is short. Where the two differ: this skeleton has a third neck joint
(`neck_03`), an `eyes` joint, one twist joint per limb segment where the mannequin has two, and
no `ik_*` helpers.

## The rest pose

- **Axes**: the engine's (`architecture.md`): metres, Y up, the body facing -Z, its right
  hand at +X.
- **A-pose**: standing straight, the upper arms 49 degrees below the horizontal, the elbows a
  little bent and the hands 20 cm ahead of the shoulders, the palms towards the thighs, the
  legs a little apart (the ankles 0.42 m apart), the head level, the eyes on the horizon.
- **Feet on y = 0**: the lowest point of the soles is on the ground; the pelvis is straight
  over the origin.
- **Every joint's rest rotation is the identity.** A joint's axes are the model's axes in the
  rest pose, so a joint's rest transform is a translation and its inverse bind matrix the
  opposite translation. A clip's rotation of a joint is a turn about axes that were the
  model's at rest, whatever the tool that made it.
- **The bind pose is the rest pose** (`bind_is_rest` in `asset.list`).

Why an A-pose and not a T-pose: the MakeHuman mesh is made and weighted in it, and putting it
in a T-pose would bake the skinning's artefacts into the mesh every garment is made on; the
shoulders deform least between arms down and a rifle up; and many game rigs use it today. A
source in a T-pose (VRM's) retargets by its rest pose, not by its names.

Why identity rotations: a gear maker and a retargeting script read every joint's frame as the
model's frame, with no bone roll to get wrong between tools.

The body's measures (the base body's joints, which the mannequin keeps): 1.80 m to the top
of the head, eyes at 1.686 m, the hip joints at 0.956 m, thigh 0.426 m, shin 0.457 m, upper
arm 0.279 m, forearm 0.273 m. Another body of
the same skeleton (thinner, heavier, a woman) keeps the names, parents and identity rest
rotations and moves the joints.

## The joints

In palette order, parents first. The rest position is the base body's, in metres, model
space (the table's `rest`; the mannequin stands on it, joint for joint). The VRM name is VRM 1.0's humanoid bone, where there is one; `leftX` is the
character's left (`_l`). The region is the body region mesh the joint's vertices belong to
(*Body regions*).

| # | Joint | Parent | Stance role | VRM 1.0 | Region | Rest position (m) |
|---|---|---|---|---|---|---|
| 0 | `root` | - | - | - | `body_pelvis` | (0.000, 0.000, 0.000) |
| 1 | `pelvis` | `root` | hips | hips | `body_pelvis` | (0.000, 0.961, 0.000) |
| 2 | `spine_01` | `pelvis` | - | spine | `body_torso` | (0.000, 0.961, 0.000) |
| 3 | `spine_02` | `spine_01` | - | - | `body_torso` | (0.000, 1.052, 0.032) |
| 4 | `spine_03` | `spine_02` | - | chest | `body_torso` | (0.000, 1.128, 0.023) |
| 5 | `spine_04` | `spine_03` | - | - | `body_torso` | (0.000, 1.198, 0.032) |
| 6 | `spine_05` | `spine_04` | - | upperChest | `body_torso` | (0.000, 1.326, 0.057) |
| 7 | `neck_01` | `spine_05` | chest | neck | `body_neck` | (0.000, 1.543, -0.011) |
| 8 | `neck_02` | `neck_01` | - | - | `body_neck` | (0.000, 1.565, -0.015) |
| 9 | `neck_03` | `neck_02` | - | - | `body_neck` | (-0.003, 1.606, -0.030) |
| 10 | `head` | `neck_03` | head | head | `body_head` | (0.000, 1.644, -0.046) |
| 11 | `eyes` | `head` | eye | - | `body_head` | (0.000, 1.686, -0.130) |
| 12 | `clavicle_l` | `spine_05` | - | leftShoulder | `body_torso` | (-0.023, 1.466, -0.021) |
| 13 | `upperarm_l` | `clavicle_l` | - | leftUpperArm | `body_upperarm_l` | (-0.198, 1.437, -0.016) |
| 14 | `upperarm_twist_01_l` | `upperarm_l` | - | - | `body_upperarm_l` | (-0.244, 1.373, -0.019) |
| 15 | `lowerarm_l` | `upperarm_l` | - | leftLowerArm | `body_forearm_l` | (-0.381, 1.226, -0.019) |
| 16 | `lowerarm_twist_01_l` | `lowerarm_l` | - | - | `body_forearm_l` | (-0.450, 1.164, -0.117) |
| 17 | `hand_l` | `lowerarm_l` | - | leftHand | `body_hand_l` | (-0.519, 1.093, -0.213) |
| 18 | `thumb_01_l` | `hand_l` | - | leftThumbMetacarpal | `body_hand_l` | (-0.521, 1.086, -0.265) |
| 19 | `thumb_02_l` | `thumb_01_l` | - | leftThumbProximal | `body_hand_l` | (-0.497, 1.077, -0.289) |
| 20 | `thumb_03_l` | `thumb_02_l` | - | leftThumbDistal | `body_hand_l` | (-0.483, 1.063, -0.326) |
| 21 | `index_metacarpal_l` | `hand_l` | - | - | `body_hand_l` | (-0.532, 1.076, -0.245) |
| 22 | `index_01_l` | `index_metacarpal_l` | - | leftIndexProximal | `body_hand_l` | (-0.551, 1.051, -0.324) |
| 23 | `index_02_l` | `index_01_l` | - | leftIndexIntermediate | `body_hand_l` | (-0.554, 1.034, -0.348) |
| 24 | `index_03_l` | `index_02_l` | - | leftIndexDistal | `body_hand_l` | (-0.554, 1.017, -0.368) |
| 25 | `middle_metacarpal_l` | `hand_l` | - | - | `body_hand_l` | (-0.532, 1.076, -0.245) |
| 26 | `middle_01_l` | `middle_metacarpal_l` | - | leftMiddleProximal | `body_hand_l` | (-0.569, 1.037, -0.304) |
| 27 | `middle_02_l` | `middle_01_l` | - | leftMiddleIntermediate | `body_hand_l` | (-0.578, 1.009, -0.329) |
| 28 | `middle_03_l` | `middle_02_l` | - | leftMiddleDistal | `body_hand_l` | (-0.581, 0.985, -0.349) |
| 29 | `ring_metacarpal_l` | `hand_l` | - | - | `body_hand_l` | (-0.545, 1.058, -0.234) |
| 30 | `ring_01_l` | `ring_metacarpal_l` | - | leftRingProximal | `body_hand_l` | (-0.578, 1.028, -0.285) |
| 31 | `ring_02_l` | `ring_01_l` | - | leftRingIntermediate | `body_hand_l` | (-0.589, 1.001, -0.302) |
| 32 | `ring_03_l` | `ring_02_l` | - | leftRingDistal | `body_hand_l` | (-0.594, 0.977, -0.318) |
| 33 | `pinky_metacarpal_l` | `hand_l` | - | - | `body_hand_l` | (-0.545, 1.058, -0.234) |
| 34 | `pinky_01_l` | `pinky_metacarpal_l` | - | leftLittleProximal | `body_hand_l` | (-0.580, 1.017, -0.263) |
| 35 | `pinky_02_l` | `pinky_01_l` | - | leftLittleIntermediate | `body_hand_l` | (-0.587, 0.996, -0.273) |
| 36 | `pinky_03_l` | `pinky_02_l` | - | leftLittleDistal | `body_hand_l` | (-0.589, 0.980, -0.280) |
| 37 | `clavicle_r` | `spine_05` | - | rightShoulder | `body_torso` | (0.023, 1.466, -0.021) |
| 38 | `upperarm_r` | `clavicle_r` | - | rightUpperArm | `body_upperarm_r` | (0.198, 1.437, -0.016) |
| 39 | `upperarm_twist_01_r` | `upperarm_r` | - | - | `body_upperarm_r` | (0.244, 1.373, -0.019) |
| 40 | `lowerarm_r` | `upperarm_r` | - | rightLowerArm | `body_forearm_r` | (0.381, 1.226, -0.019) |
| 41 | `lowerarm_twist_01_r` | `lowerarm_r` | - | - | `body_forearm_r` | (0.450, 1.164, -0.117) |
| 42 | `hand_r` | `lowerarm_r` | - | rightHand | `body_hand_r` | (0.519, 1.093, -0.213) |
| 43 | `thumb_01_r` | `hand_r` | - | rightThumbMetacarpal | `body_hand_r` | (0.521, 1.086, -0.265) |
| 44 | `thumb_02_r` | `thumb_01_r` | - | rightThumbProximal | `body_hand_r` | (0.497, 1.077, -0.289) |
| 45 | `thumb_03_r` | `thumb_02_r` | - | rightThumbDistal | `body_hand_r` | (0.483, 1.063, -0.326) |
| 46 | `index_metacarpal_r` | `hand_r` | - | - | `body_hand_r` | (0.532, 1.076, -0.245) |
| 47 | `index_01_r` | `index_metacarpal_r` | - | rightIndexProximal | `body_hand_r` | (0.551, 1.051, -0.324) |
| 48 | `index_02_r` | `index_01_r` | - | rightIndexIntermediate | `body_hand_r` | (0.554, 1.034, -0.348) |
| 49 | `index_03_r` | `index_02_r` | - | rightIndexDistal | `body_hand_r` | (0.554, 1.017, -0.368) |
| 50 | `middle_metacarpal_r` | `hand_r` | - | - | `body_hand_r` | (0.532, 1.076, -0.245) |
| 51 | `middle_01_r` | `middle_metacarpal_r` | - | rightMiddleProximal | `body_hand_r` | (0.569, 1.037, -0.304) |
| 52 | `middle_02_r` | `middle_01_r` | - | rightMiddleIntermediate | `body_hand_r` | (0.578, 1.009, -0.329) |
| 53 | `middle_03_r` | `middle_02_r` | - | rightMiddleDistal | `body_hand_r` | (0.581, 0.985, -0.349) |
| 54 | `ring_metacarpal_r` | `hand_r` | - | - | `body_hand_r` | (0.545, 1.058, -0.234) |
| 55 | `ring_01_r` | `ring_metacarpal_r` | - | rightRingProximal | `body_hand_r` | (0.578, 1.028, -0.285) |
| 56 | `ring_02_r` | `ring_01_r` | - | rightRingIntermediate | `body_hand_r` | (0.589, 1.001, -0.302) |
| 57 | `ring_03_r` | `ring_02_r` | - | rightRingDistal | `body_hand_r` | (0.594, 0.977, -0.318) |
| 58 | `pinky_metacarpal_r` | `hand_r` | - | - | `body_hand_r` | (0.545, 1.058, -0.234) |
| 59 | `pinky_01_r` | `pinky_metacarpal_r` | - | rightLittleProximal | `body_hand_r` | (0.580, 1.017, -0.263) |
| 60 | `pinky_02_r` | `pinky_01_r` | - | rightLittleIntermediate | `body_hand_r` | (0.587, 0.996, -0.273) |
| 61 | `pinky_03_r` | `pinky_02_r` | - | rightLittleDistal | `body_hand_r` | (0.589, 0.980, -0.280) |
| 62 | `thigh_l` | `pelvis` | leg l hip | leftUpperLeg | `body_thigh_l` | (-0.120, 0.956, 0.011) |
| 63 | `thigh_twist_01_l` | `thigh_l` | - | - | `body_thigh_l` | (-0.127, 0.859, -0.015) |
| 64 | `calf_l` | `thigh_l` | leg l knee | leftLowerLeg | `body_shin_l` | (-0.155, 0.533, -0.024) |
| 65 | `calf_twist_01_l` | `calf_l` | - | - | `body_shin_l` | (-0.181, 0.304, -0.016) |
| 66 | `foot_l` | `calf_l` | leg l foot | leftFoot | `body_foot_l` | (-0.208, 0.079, -0.004) |
| 67 | `ball_l` | `foot_l` | - | leftToes | `body_foot_l` | (-0.221, 0.030, -0.156) |
| 68 | `thigh_r` | `pelvis` | leg r hip | rightUpperLeg | `body_thigh_r` | (0.120, 0.956, 0.011) |
| 69 | `thigh_twist_01_r` | `thigh_r` | - | - | `body_thigh_r` | (0.127, 0.859, -0.015) |
| 70 | `calf_r` | `thigh_r` | leg r knee | rightLowerLeg | `body_shin_r` | (0.155, 0.533, -0.024) |
| 71 | `calf_twist_01_r` | `calf_r` | - | - | `body_shin_r` | (0.181, 0.304, -0.016) |
| 72 | `foot_r` | `calf_r` | leg r foot | rightFoot | `body_foot_r` | (0.208, 0.079, -0.004) |
| 73 | `ball_r` | `foot_r` | - | rightToes | `body_foot_r` | (0.221, 0.030, -0.156) |

**Extra joints.** A file may have joints the table does not list, as children of canonical
joints (a face under `head`, a weapon bone under `hand_r`, IK targets under `root`), up to the
palette's 256 in all. Clips may key them. One that carries weight follows its nearest
canonical ancestor where a palette is handed from one skeleton to another (gear on its
wearer), and the check at import says so (*A rig checked at import*).

## The stance roles

The joints `pose.rs` needs by role (`animation.md`, *The pose of a skeleton*), filled by name
for a file that uses the canonical names, with no table:

| Role (`pose::Roles`) | Joint |
|---|---|
| `hips` | `pelvis` |
| `chest` (the shoulder line, what a lean moves 0.35 m sideways) | `neck_01`, the base of the neck, where the simulation's hit capsule ends |
| `head` | `head` |
| `eye` | `eyes` |
| `legs` | `[thigh_l, calf_l, foot_l]`, `[thigh_r, calf_r, foot_r]` |

And the two numbers a `pose::Skeleton` needs besides the joints, from the bind pose:

- `head_centre` = the x and z of `head` and the y of `eyes`: (0, 1.686, -0.046) for the
  base body and the mannequin;
- `head_radius` = the top of the model's bounding box minus the y of `eyes`: 0.113 m. The
  stand height is then the top of the head, 1.80 m.

The limits are `pose::Limits::default()`. The stance clips of a canonical body are its
file's `pose_stand`, `pose_crouch`, `pose_prone` and `pose_prone_flat` (the mannequin has all
four, authored for the head's top at 1.0, 0.55, 0.2 and 0.1 of its stand height).

## Bone sockets

A socket is a node named `socket_<name>` that is a child of its joint
(`attachments.md`, `characters.md`, *A socket under a joint*). Its translation and rotation
are its frame in the joint. A canonical body has these eight:

| Socket | Joint | Translation in the joint (m) | Place in the model at rest (m) | Frame |
|---|---|---|---|---|
| `socket_head` | `head` | (0, 0.156, 0) | (0, 1.800, -0.046) | the body's axes; the crown: on the head joint's vertical, at the top of the head |
| `socket_eyes` | `eyes` | (0, 0, 0) | (0, 1.686, -0.130) | the body's axes; between the centres of the eyeballs. The first-person camera, looking along -Z |
| `socket_chest` | `spine_05` | (0, 0, -0.253) | (0, 1.326, -0.196) | the body's axes; on the skin of the breastbone at the height of `spine_05` |
| `socket_back` | `spine_05` | (0, 0, 0.028) | (0, 1.326, 0.085) | the body's axes; on the skin of the spine at the same height |
| `socket_hip_l` | `pelvis` | (-0.168, 0.060, 0) | (-0.168, 1.021, 0) | the body's axes; on the skin of the left hip at the belt line |
| `socket_hip_r` | `pelvis` | (0.168, 0.060, 0) | (0.168, 1.021, 0) | the body's axes; on the skin of the right hip at the belt line |
| `socket_hand_r` | `hand_r` | (0.011, -0.050, -0.055) | (0.531, 1.043, -0.268) | the grip, rotation `[-0.3157, -0.1216, 0.3303, 0.8811]` |
| `socket_hand_l` | `hand_l` | (-0.011, -0.050, -0.055) | (-0.531, 1.043, -0.268) | the grip, rotation `[-0.3157, 0.1216, -0.3303, 0.8811]` |

The numbers are the mannequin's (2026-12-03; it is clothed, so its chest stands 6 cm and its
back 5 mm further out than the base body's, and its hips 4 mm wider). Another body puts its
sockets by the same rules, and its file is what counts.

**The body's axes.** The body sockets (all but the hands) have the identity rotation in their
joint, so at rest their axes are the model's: +Y up, -Z forward, +X the body's right. Their
origin is where the gear meets the body. This is not the rule of a weapon's rail
(`attachments.md`: +Y the outward normal): a piece of gear modelled around the mannequin then
needs a translation and never a turn to sit on its socket. `socket_head` fits both rules.

**The grip.** `socket_hand_r` is the frame of a weapon held in the closed right hand, so that
a weapon on it points along the hand:

- **-Z**, the bore, runs along the hand: from the wrist joint to the middle finger's knuckle
  (`middle_01`).
- **+Y**, the weapon's up, runs from the little finger's knuckle to the index finger's
  (`pinky_01` to `index_01`, the knuckle row, which runs up a pistol grip), made square to
  -Z.
- **+X** = Y x Z. The palm is on the weapon's -X side, the right side of the grip.
- **The origin** is in the middle of the fist: 60 % of the way from the wrist to the middle
  knuckle, 2.5 cm out from the palm.

In the rest pose the hand hangs, so a weapon on `socket_hand_r` points forward and down along
it; when a clip closes the hand round a grip, the weapon is where the hand holds it. A weapon
model made for it has its origin in its pistol grip at the height of the middle finger and
its bore along -Z, +Y up (the weapon convention of `animation.md`). `socket_hand_l` follows
the same rules with the left hand's joints, not mirrored (glTF frames are right-handed): the
palm is on the weapon's +X side. A support hand on a handguard reaches for a socket of the
weapon with the two-bone solver, not for `socket_hand_l` (later).

## Body regions

The body's mesh is split into meshes a piece of gear may hide, each a node of its own named
as below, with its own mesh, skinned to the one skin and in the scene at the top (not under
a joint). A garment lists the regions it covers fully, and those are not drawn while it is
worn: no skin pokes through, and less is drawn.

| Region | What it is | Joints | Triangles (mannequin) | Triangles (base body) |
|---|---|---|---|---|
| `body_head` | the head, face, ears and eyes (the mannequin's has no features) | `head`, `eyes` | 728 | 8 886 |
| `body_neck` | the neck, from the collar line to under the jaw | `neck_01` to `neck_03` | 240 | 430 |
| `body_torso` | the chest, belly, back and shoulder caps, above the belt line | `spine_01` to `spine_05`, `clavicle_l/r` | 1 040 | 2 610 |
| `body_pelvis` | below the belt line, down to the leg openings | `root`, `pelvis` | 560 | 468 |
| `body_upperarm_l`, `_r` | shoulder to elbow | `upperarm`, `upperarm_twist_01` | 360 each | 570 each |
| `body_forearm_l`, `_r` | elbow to wrist | `lowerarm`, `lowerarm_twist_01` | 440 each | 493 each |
| `body_hand_l`, `_r` | the hand from the wrist (the mannequin's is gloved) | `hand` and the fingers | 1 056 each | 3 192 each |
| `body_thigh_l`, `_r` | leg opening to knee | `thigh`, `thigh_twist_01` | 560 each | 662 each |
| `body_shin_l`, `_r` | knee to ankle | `calf`, `calf_twist_01` | 480 each | 469 each |
| `body_foot_l`, `_r` | the foot from the ankle (the mannequin's is a shoe) | `foot`, `ball` | 864 each | 2 127 each |

The mannequin is built as these sixteen parts to begin with (`tools/characters/mannequin.py`),
each a closed smooth shape, and a part that bends starts inside the part it comes out of, so no
pose opens a seam; the seat meets the trunk at 1.00 to 1.04 m and the legs come out of it at
0.83 m.

How the base body is split: each triangle goes to the region whose joints weigh most over
its three corners; then the trunk by a tailor's lines: above the **belt line** (6 cm over the
hip joints: y = 1.021) it is torso, below it pelvis down to the **leg openings** (a line from
the crotch up to the outside of the hip joints), and below those the thighs. Vertices on a
seam are in both meshes, with the normals of the whole body, so no seam shows.

The list is the research's with one region more, `body_neck`: a collar, a scarf or a
balaclava covers the neck while neither a shirt nor a helmet does, so the neck is not part of
the torso or the head. The face is not split from the head: no piece of gear hides the head
but not the face (a helmet hides neither; a hood with a mask hides both).

## Gear slots and layers

Built 2026-12-03 as the worn list of the character's `model` (`characters.md`, *Gear on the
wearer*; `gamecraft_world::gear`). A character wears at most one item per slot. Items are resolved from the lowest layer up; a higher layer may hide body
regions and nodes of lower layers, cover their sockets, and ask a lower item for a variant.
Since 2026-12-08 the layer column is also the default: an item whose `layer` is 0 takes the
usual layer of its slot (`gear::default_layer`), and a higher layer's `hides` leaves the
triangles of that region out of every lower layer, not only of the body
(`characters.md`, *Layers hide what they cover*).

| Slot | Layer | Kind | Mount | Usually hides | Usually covers or provides |
|---|---|---|---|---|---|
| `uniform_bottom` | 10 | skinned | the skeleton | `body_pelvis`, `body_thigh_l/r`, `body_shin_l/r` | |
| `uniform_top` | 20 | skinned | the skeleton | `body_torso`, `body_upperarm_l/r`, `body_forearm_l/r` | has a `deflated` variant for under armour |
| `gloves` | 30 | skinned | the skeleton | `body_hand_l/r` | |
| `boots` | 30 | skinned | the skeleton | `body_foot_l/r` | |
| `face` | 30 | skinned | the skeleton | `body_neck` (a balaclava), `body_head` (a full mask) | |
| `armour` | 40 | skinned | the skeleton | nodes of `uniform_top` it lies over | asks `uniform_top` for `deflated`; covers `socket_chest`; provides pouch sockets |
| `chest_rig` | 50 | skinned or rigid | the skeleton, or `socket_chest` | | covers `socket_chest`; provides pouch sockets |
| `backpack` | 60 | rigid (straps may be skinned) | `socket_back` | | covers `socket_back` |
| `eyewear` | 40 | rigid | `socket_eyes` | | |
| `headset` | 45 | rigid | `socket_head` | | |
| `helmet` | 50 | rigid | `socket_head` | | provides `socket_nvg` |
| `nvg` | 60 | rigid | the helmet's `socket_nvg` | | |

- **Skinned gear** (cloth, armour, boots) is a file with a skin whose joints carry canonical
  names; it may use any subset of them. At load its joints are bound by name to the
  character's skeleton, so one palette moves body and gear together. Its mesh is made on the
  mannequin in the rest pose and its inverse bind matrices are the mannequin's (copy the
  skeleton out of `mannequin.glb`; `base-body.glb` has the same joints), so that it sits where
  it was made. A joint name that the
  canonical skeleton does not have is refused when the asset is built, in a sentence.
- **Rigid gear** (helmet, NVG, eyewear, a backpack's frame, a weapon) is a file without a
  skin. Its origin and axes are those of the socket it is mounted on: for a body socket, the
  item as it was modelled around the mannequin, moved so that the socket's point is its
  origin; for the grip, the weapon convention above. It follows its joint as a child of the
  socket. Gear-provided sockets chain as attachments chain today (helmet, then NVG on the
  helmet's `socket_nvg`).
- **An item**, in the research's form (`id`, `slot`, `layer`, `kind`, `mesh`, `mount`,
  `hides`, `covers`, `provides_sockets`, `wants_variant`, `first_person: both | third_only`):
  `hides` is a union over everything worn (the body's nodes by name, and the triangles of the
  lower layers by the region of the triangle: every entry is one of the sixteen regions above,
  and another name is refused with the nearest one); a socket covered by a higher layer drops
  its mount; `wants_variant: {uniform_top: "deflated"}` swaps the lower item's mesh for its
  variant while the higher one is worn; `third_only` items (helmet, NVG, face) are not drawn
  in the first person. `entity.get` says how a list comes out (`control-protocol.md`).

## How a pack uses it

The rule the reader of skins follows (checked at import since 2026-12-03: *A rig checked at
import*).

- **A canonical humanoid** is a model whose skin has a joint for every name of the table,
  each the child of the joint the table names. It works with no table at all: the stance
  roles, the sockets' joints, skinned gear and clips are found by name. Extra joints are
  allowed (*Extra joints*), and a subset of the table is too (a glove skinned to the hand and
  finger joints only).
- **Another skeleton** (a file from a tool or a library with its own names) declares a
  **name map** in its skin's `extras`, from canonical names to its own:

  ```json
  {"skins": [{"name": "Armature", "joints": [...],
    "extras": {"gamecraft": {"humanoid": {"pelvis": "Hips", "spine_01": "Spine", "thigh_l": "LeftUpLeg"}}}}]}
  ```

  A canonical name left out of the map is looked for under its own name. A map that names a
  joint the skin does not have, or names one joint twice, is a warning. The map is part of
  the model file, as its `hold` is, so the file and its map travel together.
- **A joint map beside the file**, for a file a pack cannot edit (an export it receives):
  `<model file>.joints.json` next to the model, from the file's names to canonical ones,
  `{"their_name": "canonical_name"}`. It is applied before the check, over the skin's own
  map; an entry whose value is not a canonical name is left out and said. It needs no licence
  record of its own (it is part of the model's import, `asset.list`).
- The rest pose of another skeleton may differ (a T-pose, other bone rolls): its clips and
  gear are retargeted to the canonical rest pose by a script before they ship (the research's
  plan, step 17), never at run time.
- Clips made for the canonical skeleton key joints by their canonical names. A clip may key
  any subset; a joint it does not key keeps its rest rotation.

## A rig checked at import

Built 2026-12-03 (`gamecraft_project::rig_check`). Every skin of a model is checked against
the table when the model is read, by the renderer and by `model.check` with the same code, so
what `model.check` says is what a character wearing the model is drawn as:

1. **Joints are matched by name**: the skin's joint name, through the joint map beside the
   file if there is one, else through the skin's own name map, else as it is.
2. **Extra joints** (a name that is not canonical after the maps):
   - without weight (no vertex of the skin is bound to it: a helper, an IK target) it is
     ignored, with a note;
   - with weight it **follows its nearest canonical ancestor** in the file (a pouch joint
     under `spine_03` moves as `spine_03` does), and is a problem that names both;
   - with weight and no canonical joint above it, the rig is **refused**.
3. **The rig is refused** when it has no canonical root (neither `root` nor `pelvis` is
   matched), when fewer than half of the joints that carry weight are matched
   (`MATCHED_SHARE_MIN`, 0.5), or by rule 2. A refused rig worn by a character is the small
   magenta box with the reason in `problems`, never a body drawn twisted; a static entity
   showing it draws its mesh as before.
4. **Problems** (drawn, said in `problems`): a canonical joint under another parent than the
   table's (compared with its nearest canonical ancestor present in the file, so a file with
   a subset of the table is not wrong for it), an inverse bind matrix that is not the inverse
   of the joint's rest (the bind pose is not the rest pose), a weighted extra joint, and per
   mesh: vertices without any weight, weights that do not sum to 1 (by more than 0.01), and
   vertices with more than four influences (the four heaviest are kept).
5. **Notes**: canonical joints the file does not have (a subset is fine) and ignored extra
   joints.

The verdict is `ok` (nothing in `problems`), `drawn_with_problems` or `refused`.
`model.check {path}` (CLI: `gamecraft-cli model check FILE`) reports it with the nodes,
sockets, clips, levels, materials and extensions of the file (`control-protocol.md`).

## For gear makers

What a game's artist or script needs to make uniforms, armour, helmets and weapons that fit:

1. **Start from `examples/characters/mannequin.glb`.** It is the body every item is made on
   (since 2026-12-03; `base-body.glb` is the same skeleton under a generated body): 1.80 m,
   A-pose, facing -Z, Y up, metres, feet on y = 0. Import it, model around it, and do not move
   it. Its region meshes show where a garment's edges should fall (the waist where the seat
   meets the trunk, 1.00 to 1.04 m; the leg openings; the wrists; the ankles; the collar line
   at 1.525 m).
2. **Skinned items** (shirt, trousers, plate carrier, gloves, boots, balaclava): keep the
   mannequin's skeleton in the file and bind the item to it by the canonical joint names.
   Take the weights from the body (nearest surface), then fix them by hand where the item is
   stiff (a plate is weighted to the spine joints only, never to the arms). At most four
   weights per vertex count. Leave the joints where they are: do not rename, re-orient or
   move them, and keep their rest rotations the identity.
3. **Rigid items** (helmet, headset, NVG, eyewear, backpack frame, pouches on a vest): model
   in place on the body, then move the item so that its socket's point is its origin, without
   turning it. The points are in *Bone sockets*: a helmet's origin is the crown of the inside
   of its shell, (0, 1.800, -0.046) on the mannequin; a backpack's is where its back panel
   touches the spine at (0, 1.326, 0.085). A helmet provides `socket_nvg` as a node of its
   own file.
4. **Weapons** for the hand: origin in the pistol grip at the height of the middle finger,
   bore along -Z, +Y up. `socket_hand_r` holds it in the hand's grip frame.
5. **Say what an item hides**: the body regions it covers fully, by name
   (`body_torso`, `body_upperarm_l`, ...), and the sockets it covers. Covering partly is not
   hiding: a short sleeve does not hide `body_upperarm_l`. A region an item hides is not
   drawn in the body nor in anything worn under it, so a vest over a shirt says `body_torso`
   and the shirt's torso triangles go (2026-12-08; `characters.md`, *Layers hide what they
   cover*): the vest must then cover the whole region, front, back and sides.
6. **Leave room for what goes over it**: a shirt worn under a plate carrier needs a
   `deflated` variant (the same item, flattened where the carrier presses), or the carrier
   is made over the shirt's full volume.
7. **Name nodes plainly** (`helmet_shell`, `chin_strap`): a higher layer hides lower-layer
   nodes by name.
8. **Budget**: the mannequin is 10 088 triangles (the generated base body was 27 420); a
   full kit of a few items of
   5 000 to 15 000 triangles each keeps a soldier near 60 000. A skinned item may have levels
   of detail: name its meshes `<name>_LOD0`, `<name>_LOD1`, ... on the same skin
   (`characters.md`, *Levels of detail of skinned meshes*).
9. **Check it**: `gamecraft-cli model check item.glb` says whether the engine draws it as
   made (`ok`), with problems, or refuses it, and why (*A rig checked at import*).
10. **Licence**: the mannequin and the base body are CC0-1.0; what is made on them is the
   maker's own.

## The reader of roles by name

Built 2026-12-01 (`gamecraft-render/src/rig.rs`): a model whose skin has every joint of *The
stance roles* under its canonical name, or under the name the skin's `extras.gamecraft.humanoid`
gives for it (`gamecraft_project::skin::name_map`), and its stance clips, is a character's rig:
the `pose::Skeleton` with the roles, the head's centre (the x and z of `head`, the y of `eyes`)
and its radius (the top of the model's box over the eyes), the `StanceClips` and the
`LocomotionClips`. It is posed from what the simulation has of the body (`characters.md`,
*Drawing*). A name map that names a joint the skin does not have, or names one twice, is a
warning; a skin without a role's joint is said and drawn in its bind pose, as any other
skinned model is.

## What is not here yet

- **Slots, layers, variants and the first-person rule** (`roadmap.md`, M6). Built since
  2026-12-01: a gear item skinned on this skeleton is drawn on its wearer's palette, remapped
  by joint name (`characters.md`, *Drawing*); a rigid item on a bone socket follows the joint;
  what it hides of the body it declares in `asset.extras.gamecraft.gear.hides`. The slots,
  the layers, the variants and the first-person rule are the worn list's since 2026-12-03,
  and the hidden-under-layer rules since 2026-12-08 (`characters.md`, *Gear on the wearer* and
  *Layers hide what they cover*).
- **Clips**: the mannequin has its four stance clips and, since 2026-12-01, procedural
  locomotion clips (`idle`, `walk`, `run`, `crouch_idle`, `crouch_walk`); locomotion clips
  retargeted from CMU, 100STYLE or other free libraries to this skeleton come with the
  retargeting script.
- **Other bodies**: a woman, a heavier and a thinner man, made by the mannequin's script
  with other measures or by the base body's script with other Anny phenotypes, and fit
  variants of gear for them.
- **Textures**: the mannequin is one plain cloth colour with no UVs; the base body is one
  plain skin colour, with the MakeHuman UVs kept for a texture later.
