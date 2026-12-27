# Retargeted motion capture: a clip list beside a model

A motion capture is a file of joints and frames: a BVH motion, or an animation of a glTF
file. GameCraft reads one and puts it on the canonical skeleton as a clip a character plays
(`skeleton.md`, `animation.md`), by the joints' names, whatever the file's rig, rest pose,
unit and facing. The mechanism is the engine's (rule 16: a capability, not a thing in a game):
a game brings its own captures under a licence it may use (rule 15), and the engine retargets
them. Nothing baked is kept: a **recipe** (the source file, the bone map and a few numbers)
rebuilds the clip wherever the model is read (rule 2). Built 2026-12-06 (M6, *retargeted mocap
for the clips and `anim.*`*); the decisions of that date are in `decisions.md`.

**The default character keeps its procedural clips.** No capture under a licence the engine
may ship was found that fits them (*Sources and licences*), so `examples/characters/mannequin.glb`
is unchanged, and the retargeting is proved on a synthetic walk of known numbers.

## The five steps

[`gamecraft_project::retarget`] is pure and deterministic: `f64`, transcendental functions
through `gamecraft_math::Portable`, no files (a host hands their bytes over), no clock, no
threads. It is the picture's, as every clip is: the state hash does not move.

1. **The bone map** (`retarget::map`). Which joint of the file is which of the skeleton, by
   name. A *scheme* is one naming: `canonical` (GameCraft's own), `cmu` (the BVH conversions
   of the CMU Graphics Lab database), `mixamo`, `vrm` and `biped` (3ds Max Biped). A name is
   matched without its case and without its separators, and a scheme adds a rule of its own
   (Mixamo's `mixamorig:` prefix, Biped's `Bip01`, VRM's `J_Bip_C_`). Without a given scheme
   the one that maps the most joints is taken. A map as data, `{"their name": "canonical
   name"}` in the form of a `<model>.joints.json`, adds to the scheme and overrides it. A
   capture that maps none of its joints onto a joint a locomotion clip must move (the root,
   the head, a thigh, a calf and a foot on each side) is refused, naming the joints it lacks
   and the nearest name it has; what no rule knows stays unmapped and is said in the report.
2. **The file's world poses** (`retarget::Source`). Every joint's position and rotation at
   every frame, in metres: a BVH file through `gamecraft_project::bvh` (its unit given,
   `unit_m`, 0.01 for the centimetre conversions; an end site is not a joint), a glTF
   animation sampled on a grid (`fps`, 30) from a GLB or a `.gltf` with its buffers embedded.
   A joint the file has above the mapped ones is followed as it is (a wrapper node that turns
   or scales the rig is read like any parent).
3. **Facing, scale and root motion.** The capture is turned about Y to face -Z: `facing_deg`
   when given, else the heading of its root's travel when it travels (0.3 m or more, and ends
   at least half its path from where it started), else the convention of its format (a BVH
   faces +Z, a glTF -Z). It is scaled by the skeleton's leg over the file's (thigh and shin in
   the rest pose: 0.426 m and 0.457 m on the canonical skeleton), so a body keeps its
   proportions, unless `scale` is given. The root's travel along a straight line from its
   first to its last position is taken out, which leaves a clip in place whose `speed_mps` is
   the travel's (1.2 m of root motion in a second of frames is 1.2 m/s); a capture in place
   has no travel and takes `speed_mps`. `loop` is found from the first and last pose unless
   given.
4. **Joint by joint.** How far each mapped joint of the file is turned from *its* rest pose
   (`Q(frame) · Q(rest)⁻¹`, in the world) turns the skeleton's joint on top of an aligned rest
   pose (the turn that takes the skeleton's bone to the file's); the local rotation is that
   world rotation under the parent's. A joint of the skeleton the file has no joint for keeps
   its rest rotation and follows its parent (a twist joint, a finger). The root's track is
   its position, scaled, in the model's own units (a model drawn at 0.01 gets keys in
   centimetres, like the clips of its file).
5. **A planted foot pinned by the leg.** Directions copied joint for joint land a planted
   foot somewhere else every frame on a skeleton of other proportions (the rig's hip joints
   sit about 10 cm from where the skeleton's do: the synthetic walk slid 7 cm/s). So the
   **capture itself** says when a foot is a **contact**: its foot (the joint the skeleton's
   foot was) and what is under it low over the capture's floor (under `contact_height_m`,
   0.08 m) and still in the capture's world (slower than `contact_speed_mps`, 0.25 m/s; a
   capture in place, in the world it walks through at its speed), for 0.1 s or more. However
   far the copying then moved that foot on the skeleton, each frame of the contact after its
   first, the leg is solved with the two-bone
   solve of the foot IK (`retarget::leg::two_bone`, the law of cosines, in `f64`; the knee
   bends as the clip has it, a straight leg takes the hips' forward) from the hip as the clip
   has it to the ankle's place of the first frame, moved back through the clip at its speed
   along the way the body goes (the clip is in place, and a point of the world travels the
   other way through it at the speed the body walks at). The foot
   keeps its turn. The report's `pinned` says how far each ankle stayed from where it landed
   (`drift_m`, within `PIN_TOLERANCE_M` 5 mm where the leg reaches; a capture given a speed
   it did not walk at cannot reach further than its bones, and a note says so). The frame a
   swing starts from is not touched: the swing keeps the pose the directions gave. The clip's
   own contacts, as `check` finds them, are the report's `contacts`, with their slide.
6. **On the ground.** The lowest foot of the clip as pinned is put on the skeleton's ground.
   The report gives each contact with how fast the foot slides (0 once pinned).

## The check

[`retarget::check`] is what a clip must pass before it is trusted, and `anim.check` answers
it. Every track names a joint of the skeleton (else an error with the nearest name); the keys
are whole and unit, a key a frame; `times` start at 0 and go up; the lowest foot is on the
ground within 3 cm (`GROUND_TOLERANCE_M`), neither floating nor sunk; while the body moves at
the clip's `speed_mps` a planted foot is still, sliding at most 0.25 m/s (`SLIDE_TOLERANCE_MPS`);
a foot that is low through three frames or more but never still is a problem in a sentence
(the clip's speed and its step disagree, or a capture in place was imported without a speed);
and a looping clip closes (its last pose within 20 degrees of its first).

## The clip list beside a model

A model takes its retargeted clips from a file beside it, `<model>.clips.json`, as it takes
its joint map from `<model>.joints.json`:

```json
{
  "gamecraft_clips": 1,
  "clips": [
    {"name": "walk", "source": "motions/walk.bvh", "scheme": "cmu"},
    {"name": "idle", "source": "motions/idle.glb", "animation": "idle", "speed_mps": 0,
     "loop": true},
    {"name": "nod", "clip": "clips/nod.clip.json"},
    {"name": "get_up", "clip": "clips/get-up.clip.json", "interruptible_s": 0.9,
     "weight_bearing_s": 1.4}
  ]
}
```

| Key | Meaning |
|---|---|
| `name` | the clip's name, as the locomotion graph and a host name it; for a clip file too, so a recipe renames the clip its file holds (the name the file has is said in the report's `notes`) |
| `source` | a motion file to retarget: BVH, GLB, or `.gltf` with embedded buffers |
| `clip` | a clip file as it is (`gamecraft_clip` 1: `times` and `tracks` of a joint's rotation or translation), what `anim.get` gives as `file` under `full: true`, edited or not, saved as `.clip.json`; it plays under the recipe's `name`, whatever name its own clip has |
| `animation` | which animation of a glTF `source`: its name, or its number from 0 (the first when left out) |
| `unit_m` | the length of a BVH file's unit in metres (0.01) |
| `fps` | the frame rate a glTF animation is sampled at, 1 to 240 (30) |
| `scheme`, `map` | the bone map, as above; `anim.import` writes the scheme it read with |
| `facing_deg`, `scale`, `speed_mps`, `loop` | the numbers of step 3, when they are given and not found |
| `contact_speed_mps`, `contact_height_m` | what a contact is, written only when not the default |
| `interruptible_s`, `weight_bearing_s` | the moments of a get-up clip, seconds from its start, 0 to 3600 (`animation.md`, *Getting up from a clip*): from when what the character does may cut it short, and from when the body bears its weight again. For a clip the recipe names `get_up` or `get_up_supine`; written only when given. A moment the list does not give is the clip's length, one beyond it is its length too |
| `left_hand` | for a clip that reloads a weapon: when the left hand holds which part of it, as `[{"on": "magazine", "from_s": 0.5, "to_s": 1.2}]` (`held-weapon.md`, *A reload the body plays*); written only when given |
| `fall` | the clip as the fall of a body that goes down (`death.md`, *Choosing the fall*): `{stance?, hit_from?, moving?, head?, lies?, down_s?}`, as `extras.gamecraft.fall` in a model's file; a clip named `fall_back`, `fall_front`, `fall_left` or `fall_right` is one without it. The box its body lies in is the engine's own, since a clip is built onto the skeleton after the clips are handed over; written only when given |

- A path is relative to the model's folder, with `..` where the file lies in a folder beside
  the model's, as a stored `.gltf` refers to `../textures/`: in a pack the models lie in
  `assets/models/` and the captures in `assets/motions/`, and a recipe names
  `../motions/walk.bvh`. It never climbs out of the pack's `assets/` (the licence gate
  refuses it) or of a host's read root. `anim.import` with `to: true` writes the list into the
  pack of the open project when the model lies there, and from then on the renderer is handed
  the list and the motion file with the model.
- **In front of the file's own clips.** When the renderer reads the model it builds every
  recipe of the list onto the model's own skeleton (`Target::of_gltf` with the names the rig
  was read by, so a joint map beside the model counts), and the clips come before the file's
  own, for the rig and for a play by name (the first of a name wins): a clip named like one
  of them is played in its place, another supplements them. The name is the recipe's, for a
  clip file as for a motion file (2026-12-11): the clip a file holds plays under the name its
  recipe gives, as an engine's import settings name a clip, so one clip file listed twice
  gives two clips under two names. A recipe that does not build is a
  sentence when the model is loaded and the file's own clip of that name plays; the model is
  never refused for its list. A list beside a model without an animation of its own is not
  applied and says so.
- The list is an asset of the model's pack like the model: covered by the model's licence
  record (it needs none of its own), handed to the renderer with the model, and the motion and
  clip files its recipes name are handed over too, as `source` parts of the model. A motion
  file is an asset with a record of its own: `asset.import` takes a `.bvh` (parsed first) or a
  `.clip.json` as it takes an image, copied as it is under its record.
- `model.check` builds the list as the renderer does and answers `clip_list`: each clip built
  with its source, its animation and the retargeting's report, and a `problems` sentence for
  each recipe that did not build.
- The clip is never baked into the model. Editing the source, the map or a number changes the
  clip wherever the model is read; the list is text with a stable order, so it diffs.

## The commands

Host commands (`control-protocol.md`, *The host's commands*; `gamecraft-automation::anim`),
native only, over the read root:

| Command | Does |
|---|---|
| `anim.import` | reads a motion file onto the canonical skeleton, or onto the skeleton of `model`, and answers the report, the clip and its check; with `to: true` writes the recipe into the clip list beside `model` (a new list, or the one there with a clip of the same name replaced) |
| `anim.list` | says what a file holds: a BVH file, a glTF file (its animations and the list beside it), a clip list or a clip file |
| `anim.get` | gives one clip: a motion file read as `anim.import` reads it, a clip of a list (`name` picks it; its numbers and its name come from the list), or a clip file; each track summarised, or every key, the `times` and the clip as a file under `full: true` |
| `anim.check` | checks one clip against a skeleton, as `anim.get` reads it, and answers the verdict |

Every error names the command's parameter and the nearest valid value: `scheme` `unreal` is
not a naming scheme, the schemes are `canonical`, `cmu`, ...; `name` `wlak` is not a clip of
the list, the nearest is `walk`; a `map` value that is not a string names its key. The
commands never panic on a parameter or a file (`anim_commands_take_hostile_parameters_without_panicking`,
`tests/it/anim.rs`), and the world does not change: they read files and answer.

## Where things live

| Layer | What |
|---|---|
| L2 | `gamecraft-project::bvh` | the BVH reader: the hierarchy, the channels, the frames; a broken file is an error |
| L2 | `gamecraft-project::canonical` | the canonical rest pose as data (`REST`, `tip_of`): the leg lengths the scale is by |
| L2 | `gamecraft-project::retarget` | the map, the source, the target, [`retarget`], [`check`], the clip (`Clip`) and the recipe (`Recipe`, `read_list`, `build_all`) |
| L2 | `gamecraft-project::assets`, `::model_check` | the list and its sources as parts of a model asset; `model.check`'s `clip_list` |
| L4 | `gamecraft-render::model` | builds the list's clips when a model is read and keys them by the file's nodes, in front of the file's own |
| L4 | `gamecraft-automation::anim` | the four commands; `::model_check` and `::projects` hand the list and its sources over and read it for the licence gate |

## The evidence

- The retargeting is proved on a synthetic walk of known numbers
  (`gamecraft-project/tests/common/walk.rs`, shared by the tests of three crates): one cycle
  in 31 frames at 30 Hz, two steps of 60 cm, the root travelling 1.2 m/s, each foot planted
  for half the cycle and still to a micrometre, the legs solved with two bones. It is written
  as a BVH file in the conventions of the CMU conversions, and as the same walk in a GLB on a
  rig with other rest rotations under a wrapper node that turns it 180 degrees and scales it
  from centimetres: both give the same clip (scale within 1e-6, speed within 1e-5). The clip
  scales onto the mannequin by 1 and keeps its 1.2 m/s; the feet are contacts from 0 to 0.47 s
  and from 0.53 s to the end. Directions copied joint for joint slid them 7 cm/s (the rig's
  hip joints sit elsewhere than the skeleton's and the pelvis twists 4 degrees: a planted
  ankle wandered 10 mm over a contact); with the leg pinning it
  (`a_planted_foot_stays_where_it_landed`, red before green) every planted ankle stays within
  5 mm of where it landed, on both readers, and the slide is under 0.01 m/s. The contact is
  the capture's own: the walk with its pelvis twisting 25 degrees and its legs sagittal has
  still feet, and copied onto the skeleton they slide at 0.36 m/s, a contact only in the
  middle of each stance
  (`a_contact_is_found_in_the_capture_however_the_copying_moved_the_foot`); from the
  capture's contacts the whole stance is pinned.
- Read with a clip list beside it, the mannequin plays the retargeted walk in place of its own
  (`tests/skinned_parse.rs`): declared at 1.2 m/s where its own says 1.6, its pose another
  than the file's at the same moment, a cycle of 1 s that closes. A recipe that does not build
  is a sentence and the file's own clip plays.
- A recipe of a clip file renames its clip (2026-12-11): one clip file listed under `bow`
  and under the name its file has gives `bow` and that clip, keys and all, and the report
  says both names (`a_recipe_of_a_clip_file_renames_its_clip`, `gamecraft-project`);
  `anim.get`, `anim.check` and `model.check` say the recipe's name, the clip as a file carries
  it, and the file read by itself keeps its own (`tests/it/anim.rs`); the mannequin plays the
  file's clip in place of its own `walk` when the recipe is named `walk`, and the name the file
  has is no clip of the model (`tests/skinned_parse.rs`).
- Drawn (`tests/mocap.rs`, a GPU test): the body swings between the quarters of the cycle, is
  back a cycle later, its lowest vertex never goes under the ground and its feet part in a
  stride. The stills `mocap-walk-0.png` to `mocap-walk-3.png` under `out/mocap-evidence/`
  are the evidence.
- A model drawn at 0.01 takes its clip in its own units (the root's keys in centimetres).

## Sources and licences

Rule 15 allows only CC0 or CC-BY captures in this repository, each with its licence, author
and source recorded. Checked on 2026-12-06:

- The **CMU Graphics Lab database** and its BVH conversions, which the `cmu` scheme reads,
  are free to use for research, education and personal use and require permission otherwise:
  not CC0 or CC-BY, so the engine ships none of it.
- **Cesium Man** (Khronos glTF sample assets, © 2017 Cesium, CC-BY-4.0) is the only walk
  under such a licence that was found: a 19-joint rig with non-identity rest rotations, a
  48-key walk in place of 2 s whose speed the file does not say. It does not fit the default
  character: its rig is coarser than the canonical skeleton (no twist joints, simple fingers),
  and replacing the `walk` the tests pin is a decision, not a worker's.
- 100STYLE, Mixamo's store and most game studios' releases are not CC0 or CC-BY either (each
  has its own terms).

So the default character keeps the clips its Blender script makes, and a game that may use a
capture imports it with `anim.import` and records its licence. An own recording released as
CC0, cut to the canonical skeleton's joints, would replace the procedural `walk` and `run`
without breaking what the licence allows.

## Not yet

- **A soft toe-off after a pin.** The pin ends with the contact: the frame a swing starts from
  has the copied pose, so a foot jumps by what the pin moved it (a centimetre on the synthetic
  walk; it is also the clip's seam when a contact runs to the last frame). Blending the
  correction out over the first frames of the swing would take it away.
- **Directional variants, turns in place, jumps and landings** need captures, not code: the
  locomotion graph plays them by name as soon as a list gives them.
- **Upper-body layers** on a retargeted clip (a reload while walking): the pose maths of
  `animation.md` takes a clip per bone group; no clip of a list is layered yet.
- **A glTF source with external buffers** (a `.gltf` beside its `.bin`) is refused for a
  motion source: export a GLB.
