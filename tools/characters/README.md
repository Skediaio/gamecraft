# Characters

Scripts that make the engine's own character assets. The outputs are committed under
`examples/characters/`; the engine and its tests read only those files. One test runs the
mannequin's script, and only where `GAMECRAFT_BLENDER` names a Blender (the build server's,
never CI's).

| File | What it is |
|---|---|
| `canonical-humanoid.json` | The canonical humanoid skeleton as data: the 74 joints in palette order with parent, stance role, VRM name, body region, the Anny bones each one takes, and `rest`, where each one stands in the rest pose (metres, model space: the base body's places, which the mannequin keeps). `docs/design/skeleton.md` explains it; this file is what scripts and tests read. |
| `mannequin.py` | Makes `examples/characters/mannequin.glb` in headless Blender 5.2 LTS: a neutral, clothed-looking mannequin on the canonical skeleton, with the skin, the 16 body region meshes, the bone sockets, the stance clips and the locomotion clips (`idle`, `walk`, `run`, `crouch_idle`, `crouch_walk`, `prone_idle`, `crawl`). **The body the engine's tests draw** (since 2026-12-03). |
| `get_up_clip.py` | Makes `crates/gamecraft-render/tests/fixtures/get-up.clip.json`, a get-up of 2.4 s for the tests of a get-up from a clip (`docs/design/animation.md`, *Getting up from a clip*): from the mannequin's own `pose_prone`, over all fours and both knees, to its `pose_stand`, the key poses between them aimed by hand with two-bone solves. Pure Python, nothing captured (CC0, `ATTRIBUTION.md`). |
| `base_body.py` | Generates `examples/characters/base-body.glb`: a neutral adult male on the canonical skeleton, from Anny's MakeHuman assets. Kept for now: the mannequin stands on its joints, its gait maths makes the mannequin's clips, and a test compares the two bodies joint by joint. |

## The mannequin

`mannequin.py` is the engine's mannequin, the body every item of gear is made on
(`docs/design/skeleton.md`): neutral, smooth, without anatomical detail, as if in a shirt,
trousers, gloves and shoes. It replaces the generated base body as the body the tests read
(`crates/gamecraft-render/tests/base_body.rs`, the `skinned_*` tests there,
`apps/gamecraft/tests/frame_bench.rs`),
and it keeps everything a test or the engine relied on in that body: the 74 joints in palette
order under the table's parents, each where the base body had it (the table's `rest`) and at
rest with the identity rotation; the 16 body regions by name; the 8 bone sockets under their
joints, by the same rules, on this body's skin; and the eleven clips under the same names, made
by the same maths and measured by the same gates as before.

What the script does, with Blender and nothing else (numpy is Blender's own; no Anny):

1. Reads the joints, their parents and their rest places from `canonical-humanoid.json`.
2. Builds each region as a closed smooth shape in glTF's frame, from sections and tubes of
   its own numbers: a head lofted from the chin to the crown, its top the stand height; a
   neck from inside the collar into the head; a trunk and a seat as horizontal superellipse
   sections (the collar sits round the neck's joints, which lean forward); sleeves, legs and
   fingers as tubes lofted along the joints, with a ball over the shoulder, the elbow and the
   knee so a bend never opens the surface; shoes with a flat sole, from a rounded heel to a
   rounded toe; palms as rounded slabs. A part that bends starts inside the part it comes out
   of. Every vertex is weighted to its joints by where it is along the limb (a twist joint
   takes the middle of a limb, the knee's rings turn half with the thigh and half with the
   shin, the front of a palm towards the fingers' metacarpals), four influences at most.
3. Measures the sockets on the skin of the head and the trunk, and makes the clips with
   `base_body.py`'s `Rig`, `stance_clips` and `locomotion_clips` (pure numpy), on this body's
   own soles. It then runs the base body's gates on this body's mesh, at each key and between
   the keys, and exits, writing no file, when one fails (the lowest vertex under the ground, a
   leg past its reach, the heels not a stride apart, a hand over a shoulder, a wrist over an
   elbow). The knee's ball is 5.2 cm wide for that reason: the crouch walk folds the trailing
   knee to 4 cm over the ground.
4. Makes the Blender scene: the armature (every bone 1 cm long, straight up with no roll, so
   its frame is the armature's and its rest rotation the identity), the sixteen meshes with
   their vertex groups, one cloth-grey material, and the sockets as empties; exports a glTF
   binary.
5. Writes the conventions into the file itself, because Blender's exporter samples armature
   animation at whole frames (a gait's 33 keys would be resampled), orders joints by bone name
   and writes each joint under Blender's axes: the joints under their canonical names, checked
   against the table to a hundredth of a millimetre, their inverse bind matrices the opposite
   translations; the sockets as children of their joints; the nodes in the base body's order
   (joints, sockets, meshes); and the animations as the base body's writer writes them, with
   `extras.gamecraft` (`speed_mps`, `loop`).

The output is the same bytes on every run, whatever the folder it runs from (checked with
`cmp`). The committed file was made with Blender 5.2.3 LTS (glTF exporter v5.2.41):
415 868 bytes, 5 096 vertices, 10 088 triangles, 74 joints, sha256 `b3c9ab75…`.

The base body's mesh, UVs and Anny phenotype are not in the mannequin. What is lost with it,
until textures and other bodies come: a face, hands with skin (the mannequin wears gloves),
and the UVs to paint with.

## Make the mannequin again

With Blender 5.2 LTS (`blender --version`; the build server has it), from the repository's
root:

```sh
blender -b --factory-startup --python-exit-code 1 --python tools/characters/mannequin.py -- \
    --out examples/characters/mannequin.glb --report /tmp/mannequin.json
```

`--check` runs the gates and writes nothing. `--report` writes the measured numbers: every
joint's rest position, every socket's joint, place in the model, place in its joint and
rotation, the triangles, vertices, bounds and joints of every region, the stand height and
the head's centre and radius; per stance clip the pelvis's place, the head's top and each
hand's lowest vertex over its shoulder and the head's top, and its wrist over its elbow; per
locomotion clip its keys, period, speed, the head's top, the lowest vertex, how far a leg was
asked past its length and the heels apart at the widest stance.

`crates/gamecraft-render/tests/base_body.rs` checks the committed file against the table (the
skin accepted, the joints in order under the table's parents, the sockets, the regions, the
stance ladder), prints how far the mannequin's joints stand from the base body's (0 m), and,
where `GAMECRAFT_BLENDER` names a Blender binary, makes the file again into a temporary path
and compares the bytes:

```sh
GAMECRAFT_BLENDER=$(command -v blender) cargo test -p gamecraft-render --test base_body -- --nocapture
```

Elsewhere that test says it skips. A change to the script is a change to the committed file:
run both.

## The base body

The base body is [Anny](https://github.com/naver/anny) (code Apache-2.0, NAVER Corporation)
over the MakeHuman assets it ships in its wheel (`anny/data/mpfb2`, CC0-1.0). Only the free
install is used. Never install `anny[smpl]` and never ask for the `smplx` topology: those are
for non-commercial use only. The script asks for `rig="anny"` and `topology="anny"`, which
read only the files of the wheel and download nothing. Its file is no longer what the tests
draw; it stays for the joint comparison above and as the record of where the canonical joints
came from.

What the script does, with no Blender:

1. Builds Anny's rest mesh for the phenotype at the top of the script (male, age about 25,
   about 1.80 m) on its default 104-bone rig, on the CPU.
2. Turns it into the engine's axes (Y up, facing -Z, metres), with the lowest vertex on
   y = 0 and the pelvis over the origin.
3. Folds the 104 bones into the 74 canonical joints (`canonical-humanoid.json`, `anny`
   column): weights summed per joint, the four heaviest kept and renormalised. Every joint's
   rest rotation is the identity, so the inverse bind matrices are translations.
4. Splits the mesh into the 16 body region meshes, by skin weight and by the belt line and
   leg openings for the trunk.
5. Adds the 8 bone sockets as child nodes of their joints.
6. Authors the one-key stance clips `pose_stand`, `pose_crouch`, `pose_prone` and
   `pose_prone_flat` for the simulation's ladder (head top at 1.0, 0.55, 0.2 and 0.1 of the
   stand height).
7. Authors the locomotion clips of `docs/design/animation.md` (*Clips by name and the
   locomotion graph*) as a plain procedural gait, in place, 33 keys a cycle: `idle` and
   `crouch_idle` (a breath, the arms hanging; crouched, the forearms forward and the hands by
   the knees), `walk` (a 0.9375 s cycle for 1.6 m/s: 2.13 steps a second of 0.75 m, the
   engine's own stride; the stance foot on the ground for what the body travels, so the heels
   are one step apart when one strikes and the other toes off; the heel rises to 45 degrees at
   the toe-off; the pelvis lowest at the double support and 5 cm higher as the stance leg
   straightens), `run` (170 steps a minute for 5 m/s, a short stance and a flight, the body
   lower and leaning, the elbows bent, the heels about 1 m apart at the touchdown) and
   `crouch_walk` (short steps from the crouch pose, 0.4 m apart, the feet flat), `prone_idle`
   (the prone pose breathing, the forearms on the ground) and `crawl` (a 2 s cycle for
   0.32 m/s, the simulation's crawl at 0.20 of the walk: a forearm reaches 16 cm ahead as the
   other comes back under the shoulder, the knee across from it is pulled 10 cm up, the body
   rolls two degrees and rises a centimetre, the head level). Each declares
   the speed it was made for in `extras.gamecraft.speed_mps` and loops. The script measures
   every clip as the engine skins it, at each key and between the keys (the palette `G · IBM`
   over the mesh), and exits, writing no file, when a gate fails: the lowest vertex of the
   body under the ground (the sole's real profile is used to raise the ankle under a pitch),
   a leg asked past its length, a moving clip whose heels are not `STRIDE_M` apart at its
   widest stance (walk 0.55 to 0.85 m, run 0.9 to 1.4 m, crouch walk 0.35 to 0.65 m), a hand
   whose lowest vertex is over its own shoulder or a wrist over its own elbow (an arm hangs or
   rests forward, whatever way the torso bends).
8. Writes a glTF binary: one skin, 16 skinned mesh nodes sharing it, one plain skin-coloured
   material, the UVs of the MakeHuman mesh, no texture.

What the procedural gait lacks, until a capture the engine may ship (rule 15: CC0 or CC-BY)
replaces it through the retargeting of `docs/design/mocap.md` (the CMU database may not be
shipped, so the scheme that reads it serves a game's own copies, not the default clips): no
directional variants (`walk_left`, `walk_back`, ...), no turns in place, jumps or landings, no
arm twist, no shoulder and hip detail, a run whose feet slide (the stance sweep is shorter than
the body's travel at 5 m/s), and nothing above a walk's personality.

The output is the same bytes on every run with the same versions (checked with `cmp`).

### Build it again

On Linux, with [uv](https://docs.astral.sh/uv/) and Python 3.12 (the version the committed
file was made with), from this folder:

```sh
uv venv --python 3.12 .venv
uv pip install --python .venv/bin/python --index-url https://download.pytorch.org/whl/cpu torch==2.15.0+cpu
uv pip install --python .venv/bin/python 'anny[examples]==0.6.2'
.venv/bin/python base_body.py --out ../../examples/characters/base-body.glb --report /tmp/base-body.json
```

The versions the committed file was made with: `anny==0.6.2`, `torch==2.15.0+cpu`,
`numpy==2.5.5`, `roma==1.8.0`, `warp-lang==1.19.0`. Anny caches what it derives from its
assets under `~/.cache/anny` (`ANNY_CACHE_DIR` moves it). The `.venv` folder is not
committed.

`--report` writes the measured numbers: every joint's rest position, every socket's joint,
place and rotation, the triangles per region, the stand height and the head's centre and
radius; per stance clip the head's top and each hand's lowest vertex over its shoulder and
the head's top, and its wrist over its elbow; per locomotion clip the head's top, the lowest
vertex, how far a leg was asked past its length, the heels apart along the facing at each key
and at the widest stance of the cycle, and the same hand and wrist numbers at each key.

## Licences

- The mannequin: every shape in `examples/characters/mannequin.glb` is the script's own,
  made in Blender; no mesh, texture, asset or code of a third party is in it. CC0-1.0
  (`examples/characters/mannequin.glb.license.json`).
- Anny's code: Apache License 2.0, "Anny, Copyright (C) 2025 NAVER Corporation" (its
  `LICENSE`). The base body's script imports it; nothing of it is copied here.
- Anny's MakeHuman data (`anny/data/mpfb2`, adapted from MPFB2): CC0 1.0 Universal (its
  `LICENSE.md`). The generated body is derived from that data only, so it is CC0-1.0 too
  (`examples/characters/base-body.glb.license.json`).
- Not used: the `smplx` topology and `anny[smpl]` (non-commercial), the `soma` topology
  (Apache-2.0, not needed).
