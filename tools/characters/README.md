# Characters

Scripts that make the engine's own character assets. Nothing here runs in the engine or its
tests; the outputs are committed under `examples/characters/`.

| File | What it is |
|---|---|
| `canonical-humanoid.json` | The canonical humanoid skeleton as data: the 74 joints in palette order with parent, stance role, VRM name, body region and the Anny bones each one takes. `docs/design/skeleton.md` explains it; this file is what scripts and tests read. |
| `base_body.py` | Generates `examples/characters/base-body.glb`: a neutral adult male on the canonical skeleton, with the skin, the body region meshes, the bone sockets, the stance clips and the procedural locomotion clips (`idle`, `walk`, `run`, `crouch_idle`, `crouch_walk`). |

## The base body

The body is [Anny](https://github.com/naver/anny) (code Apache-2.0, NAVER Corporation) over
the MakeHuman assets it ships in its wheel (`anny/data/mpfb2`, CC0-1.0). Only the free
install is used. Never install `anny[smpl]` and never ask for the `smplx` topology: those are
for non-commercial use only. The script asks for `rig="anny"` and `topology="anny"`, which
read only the files of the wheel and download nothing.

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
   `crouch_walk` (short steps from the crouch pose, 0.4 m apart, the feet flat). Each declares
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

What the procedural gait lacks, until retargeted mocap (CMU, 100STYLE) replaces it: no
directional variants (`walk_left`, `walk_back`, ...), no turns in place, jumps or landings, no
arm twist, no shoulder and hip detail, a run whose feet slide (the stance sweep is shorter than
the body's travel at 5 m/s), and nothing above a walk's personality.

The output is the same bytes on every run with the same versions (checked with `cmp`).

## Build it again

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

- Anny's code: Apache License 2.0, "Anny, Copyright (C) 2025 NAVER Corporation" (its
  `LICENSE`). The script imports it; nothing of it is copied here.
- Anny's MakeHuman data (`anny/data/mpfb2`, adapted from MPFB2): CC0 1.0 Universal (its
  `LICENSE.md`). The generated body is derived from that data only, so it is CC0-1.0 too
  (`examples/characters/base-body.glb.license.json`).
- Not used: the `smplx` topology and `anny[smpl]` (non-commercial), the `soma` topology
  (Apache-2.0, not needed).
