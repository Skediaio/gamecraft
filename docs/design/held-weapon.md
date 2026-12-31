# The held weapon

What a character carries, seen from its own eyes: in the first person the weapon mounted on
the character's model is drawn relative to the eye, at the hip by default and aimed down its
sights while the aim is on (a click of the aim button toggles it), focused while the button is
held past the click, and kept out of the walls and off the ground. Status: built 2026-11-28
(roadmap M10, pulled forward by a play test: the rifle sat right in front of the eye, never
turned with the look, and could not be held at the hip nor aimed); kept out of what is in
front of the eye on 2026-11-29, from the owner's play test (*Out of the walls and off the
ground*); the focus on 2026-12-01, from a play test (*Focus*); an item looked through raises a
view of its own since 2026-12-01 (*Held view*). Decisions in `decisions.md` (*A first-person
view holds what the character carries relative to the eye*; *One button, a click and a hold*,
2026-12-01; *A held item's view is the item's data*, 2026-12-01).

## The recipe

In the first person the window and `view.render` draw everything mounted on the followed
character's `model` component (the rifle on its `rifle` socket, and what is mounted on the
rifle) relative to the eye. The character's own body is drawn without its head and neck and
takes the pose of that weapon (*The body in the first person*, 2026-12-04); until then it was
left out whole (`gamecraft_automation::hidden_body`). Other characters and the third person
are unchanged: there an attachment follows the body. A character whose model has nothing
mounted on it carries nothing in the picture (a rifle baked into the body's mesh is drawn with
the body, as ever).

**What a model declares** in the `extras.gamecraft` of a node of its glTF file:

```json
{"name": "receiver", "extras": {"gamecraft": {"hold": {
  "hip_m": [0.14, -0.2, -0.2], "hip_deg": [0, 2, 4], "eye_relief_m": 0.2, "sight": "rear_sight"}}}}
```

| Field | Means | Default |
|---|---|---|
| `hip_m` | where the model's origin sits at the hip, metres in the view's axes (+X right, +Y up, -Z forward: the glTF axes) | `[0.14, -0.2, -0.2]`: 14 cm right, 20 cm below, 20 cm ahead of the eye |
| `hip_deg` | its turn there, `[pitch, yaw, roll]` about the view's X, Y and Z, applied as yaw, then pitch, then roll; up, to the left and with the top to the left are positive | `[0, 2, 4]`: level, the muzzle converging 2 degrees, the top tilted 4 degrees towards the eye |
| `eye_relief_m` | aimed, how far the eye is behind the sight point: the weapon's own, per weapon (2026-12-04, *An aperture sight*) | `0.2`: at arm's length; the near plane of a view through the eyes is 1 cm since 2026-12-01, so the rear of a sight is in the picture at any real relief (5 cm and more). Through an optic whose reticle declares its own `eye_relief_m` (*Magnification*), that one is used |
| `sight` | the name of the node whose origin is the model's sight point | none: the default sight line |
| `focus_zoom` | while the aim button is held past a click (*Focus*), the share of the view's field of view that is left, 0.3 to 1.0 (1: no zoom): at the hip, and through the model's own sights when no optic is mounted | `FOCUS_ZOOM_DEFAULT` 0.67: an estimate, to be matched by a play test |
| `focus_steady` | then, the share of the weapon's sway that is left, 0 to 1 | `1.0`: no change |

The first node of the scene that declares a `hold` (in the file's order) is read. A field that
is broken is a warning of the model (`asset.list`'s `warnings`) naming it, and keeps its
default; a key that is not known is said too. A `focus_zoom` or `focus_steady` out of its range,
or not a number, is refused the same way: said, and the default is used. An optic declares the
same two in its reticle (`attachments.md`, *A reticle*: `extras.gamecraft.reticle`), and
through that optic they are the optic's.

**The sight line** a weapon is aimed on, in the weapon's own axes: through the sight point,
along the model's forward (-Z). The sight point is:

1. the centre of the lens of the first optic mounted on the weapon (anywhere below it, in the
   file's order) that has one: the centre of the first of its reticles that can be drawn, the
   origin of its node carrying `extras.gamecraft.reticle` (*Attachments*, *A reticle*). A
   reticle that cannot be drawn is no lens, and its warning is the only message;
2. else the weapon's declared `sight` node;
3. else its origin raised by **0.07 m** (`DEFAULT_SIGHT_M`): the bore with a stated height,
   where the iron sights of most rifles meet the eye.

The weapon is the first model mounted on the character's own model, in the order of the file;
all that is mounted on the character is drawn on the same frame. The host measures all of this
with the sockets (`gamecraft_project::inspect`, `World::set_model_holds`): derived data, in no
file of a world, in no state hash. `asset.list` says of a model its `held` (`hold` and
`lens_m`, or null for each); its `lens_m` is the `position` of the first of its `reticles`, so
there is one reader of the lens node (2026-11-29: until then the hold's reader took the lens
from any node with a `reticle` object, and the two disagreed on a model with several reticles
or one that cannot be drawn).

## Where it is drawn

The view's frame has the glTF axes at the eye: +X right, +Y up, -Z forward, the axes a weapon
model has when nothing turns it. The weapon's frame is
(`gamecraft_render::held::root_frame`):

1. the view's frame, turned by the lag of the look (below);
2. then the weapon's origin between its hip pose (a translation by `hip_m`) and its aimed pose
   (a translation that puts the sight point on the view's axis, the eye relief in front of the
   eye), by the aim's share. A body that lies rests the weapon higher: the hip pose's height
   gives way to the sight's, so that the sight line is level with the eye, by the share the
   body lies (below);
3. then the bob (below), a shift in the view's axes, and what keeps the weapon out of a solid
   in front of the eye, a draw-back towards the eye (below);
4. then the weapon's own turn between `hip_deg` and nothing (the sight line is the model's
   forward), by the aim's share, along the arc, and what is left of the way into a solid: a
   turn up about the weapon's origin (below). The whole of it is lifted off the ground under
   the muzzle when the body lies (below), straight up in the world.

What is mounted on the weapon is drawn on its own sockets as before, on that frame. A shot's
kick moves the whole weapon (2 degrees up, 5 cm back, the spring of *Animation*), and its
moving parts are not kicked again while it is held. Its muzzle flash shows at the weapon's
`muzzle` socket (the last one along what is mounted on the muzzles), else at the front of its
box, on the weapon's frame as drawn with the kick of the shot that lit it (hip or aimed, the
sway's lag, the bob); with neither known, the first person shows no quad at all and the light
alone. The window's own tracers start at that drawn muzzle too, and come onto the
simulation's path over `TRACER_CONVERGE_M` (15 m), as a view model's do in other engines
(`decisions.md`, 2026-12-02); everybody else's start where the simulation puts them. Seen from
behind, the eye a few tens of centimetres from the muzzle, that quad is small: it spans what
the engine's 0.45 m quad spans at `FLASH_HELD_DISTANCE_M` 4 m (6 degrees), as every other
flash looks from there, and it is depth-tested like anything else, so the weapon's own body
hides what of it lies behind the receiver (2026-11-29, from a play test: the engine's quad
62 cm from the eye filled the view behind the optic). The near plane of a view through the
eyes is 1 cm since 2026-12-01, with no far plane, and a real cheek weld is drawn to the rear
face of the receiver (`crates/gamecraft-render/tests/held.rs`,
`a_rifle_at_a_cheek_weld_is_drawn_to_its_rear_face`). It was 10 cm until then: the stock and
the rear of a receiver behind it were simply not in the picture. Measured 2026-11-30
(`decisions.md`): with VisionCraft's depth buffer as it was then (0 to 1) a near plane of 1 cm
would have cost the far world ten times its depth resolution (a room 7 m behind a facade showed
through from 2 km), so the 1 cm waited for a reversed-Z buffer in VisionCraft: there since
v0.2.4, which resolves `2^-24 x distance` at any near plane (0.03 mm at 400 m), and the far
world's depth tests hold with it (`tests/depth.rs`). The simulation keeps the eye 12 cm from
what is solid (`EYE_CLEARANCE_M`), so the nearer plane never looks into a wall. The lift of
the decals, sized for the standard buffer until then, shrank on 2026-12-07 to eight steps of
the reversed buffer at the distance (`decals.rs`; `decisions.md`, *The lift of a decal is eight
steps of the reversed-Z buffer*).

## The body in the first person

Built 2026-12-04 (asked for by the sandbox game: requests 47 and 53). The character the view
looks through draws its own body, everything but the head, posed by the weapon it holds. Until
then the body was left out and the weapon floated on its own.

- **What is drawn.** The body's skinned mesh, but the triangles of the head's subtree (the
  head, the eyes, a jaw) and of the neck between the chest and the head (`neck_01` to
  `neck_03` on the mannequin): those joints' palette rows shrink to a point
  (`Skeleton::palette_hiding`), so the body closes where the neck began instead of ending in an
  open ring; the chest's own joint stays. The body is drawn single-sided as its file says
  (the mannequin's material is), so from the eye its back faces are culled: looking down, the
  chest and what is worn on it are closed surfaces. The near plane of a view through a
  character's eyes is `camera::NEAR_EYE_M`, 1 cm, with no far plane (2026-12-01): the chest is
  at least 30 cm from the eye when the look is 60 degrees down, so nothing of it is cut, and a
  receiver 5 cm from the eye is still whole.
- **The pose** is the third person's (`characters.md`, *The weapon pose*), solved for the
  weapon where the held view drew it (`Skeleton::hold_given`): the right hand on
  `socket_grip_r`, the support hand on `socket_handguard`, at the hip and aimed (0.0000 m off
  on the mannequin, a CPU test for each; the GPU stills say the same from the renderer's own
  report). At the hip the chest turns towards the grip, at most `FACE_MAX_DEG` 45 degrees, so
  the support hand reaches; aimed, it turns as it does in the third person and takes the
  cheek weld (*The cheek weld*, 2026-12-04): the shoulders, the roll and the tuck of the head
  are the model's own, the weapon stays where the held view put it, in front of the eye.
- **The body's eye is the camera** (2026-12-04, request 60). Aimed, the pose puts the
  weapon's sight in front of the body's right eye at the relief; in the first person that eye
  has to be the one the view looks through. When `place_held` has placed the held view, the
  renderer hands the camera's place over to the pose (`Skeleton::hold_given`): if it is within
  `VIEW_EYE_MAX_M` (1 m) of where the pose put the body's right eye, the body is moved by the
  difference, by the aim's share, through the fit (so all that follows the pose moves with
  it), and the weapon is as far from the body again, exactly where the held view drew it. The
  held view's weapon frame and camera do not change (`render-held-*.png` stay byte-identical).
  `HoldReport::eye` is the right eye as drawn and `eye_shift_m` how far the body moved: 0.20 m
  standing and level, 0.38 m aimed with the look 60 degrees down, 0 at the hip. Before, the
  body was welded around an eye of its own, 0.20 m from the camera (inside the head), and
  looking down aimed showed its own shoulder from inside. The view has to be through the
  character's eyes: a camera further than 1 m away (a picture of somebody else) moves nothing.
- **On its way between two stances the body goes with the eye** (2026-12-24). The eye follows
  the simulation's posture tick by tick; a locomotion clip stands at the height of the stance it
  is made for and changes when the posture passes the middle between two, over a crossfade. So
  the eye went down through the chest of a body that still stood: on the mannequin the skin came
  to 4 mm from the eye and filled the middle of the picture for 18 ticks from standing to a
  crouch, 48 to prone. The viewer's own body, and only that one, is now moved by what the
  posture is off the one its clips were made for (`LocomotionPose::made_for`,
  `Skeleton::follow_eye`), up or down and along the reach, with its legs solved back to the
  feet the clip put down. A foot keeps its height over the ground: where the bent legs of a
  crouch do not reach as far down as the body has risen, the foot is drawn in over the ground,
  and a body no leg can hold up that high rises less. It keeps the eye where the stances themselves have it: at least 7 cm
  from the skin at every tick of every change (4 cm with the head turned aside or bowed), the
  middle of a level picture free (CPU tests, `weapon_hold.rs`). The move follows from the
  posture and the clips alone, so a window, a still and a change broken off are one case, and in
  the stance a clip is made for nothing moves. At the other notches of the ladder the body now
  stands as high as the eye too. Everybody else's view of a body is its clips', as before; the
  own body's shadow goes with the body.
- **Looking down, the body stands under its own eye** (2026-12-25). At the hip the view looks
  from the simulation's eye, straight over the character's own place, while the head of a clip
  may be ahead of it: 0.14 m standing, 0.41 m in the mannequin's crouch. A look down then went
  into the own chest. As the view looks down (the aim's pitch and the head's together), the
  viewer's own body is moved level until its own eye, the one its pose has in whatever clip, is
  over or under the view's (`Skeleton::under_eye`): not at all level or up, wholly from
  `eye_follow::UNDER_EYE_DEG` (40 degrees) down, smoothly between, at most 1.6 cm a
  degree (sooner, the support hand of a crouch comes off the weapon). What is then seen of the
  body is what a person sees: crouched, the ground and the weapon, further down the feet; standing, the chest from 60 degrees or so. Through a lean or a change of stance
  with the look down the eye stays there, so nothing jumps. The weapon stays where the view drew
  it and the hands on it; the feet are out of the picture for as long as they move; the own
  shadow goes with the body; the simulation and everybody else's picture do not change. Not
  seated, in the water or down. Down, the body is brought under the view another way: *Prone
  in the first person* below.
- **Prone in the first person** (2026-12-27). A lying body behind its weapon has its shoulders
  about under its head; the mannequin's prone clip has them 0.29 m behind its eye (its spine
  lies 5 degrees off the ground with the head cocked up), and the held view puts the handguard
  0.5 m ahead of the eye. The support hand was 0.09–0.24 m short of the handguard, its arm
  straight across the lower view: 11 % of an aimed picture, 15 % at the hip, 2 % over the
  middle when the body leaned. The cause was the shoulders' place. A body brought forward
  under the camera level does not mend it: the clip's eye sits a centimetre over the base of
  its neck, and the chest then stands round the lens (its skin 0 mm from the eye). What is
  moved, only for the viewer's own body and by the share it lies:
  - **The head lifts on its neck** (`hold::LYING_HEAD_LIFT_DEG`, 42 degrees) before the move
    for the eye (*The body's eye is the camera*): lifted, the eye rises over the chest, 13 cm
    over the neck's base, and the move for the eye sets the body that much lower, the chest
    under the head, as a shooter's is behind a rifle. Nothing of the head or the neck is drawn
    in the first person; in the third person the head is the clip's. The eye is the camera
    again, 0.0000 m off, in every look. (Tried and left: the body forward under the view,
    a chin tuck, a bound on the eye's move by the chest's clearance, a head held upright against
    a lean: each moved the eye off the camera or the chest under it.)
  - **A shoulder that comes near the eye drops** (`LYING_SHOULDER_OFF_EYE_M`: the skin's 7 cm
    that `weapon_hold.rs` keeps standing, and a forearm's radius), by its clavicle about the
    body's long axis (`LYING_SHOULDER_SAG_MAX_DEG`, 45 degrees at most): the stock's shoulder
    when a lean rolls it under the head, the support one when a stance has it over the view
    (3–16 degrees). Lying, the eye hangs over the shoulders' breadth, not before it.
  - **The weapon gives way** towards the eye along its bore by what the support hand is short
    of its handguard (`LYING_PULL_MAX_M`, 0.12 m at most), the sight keeping its least relief
    (`RELIEF_MIN_M`). With the head lifted it asks 0–1.5 cm.
  - **The upper body is left out with the head** ([`Skeleton::lying_hidden`], 2026-12-27,
    review 1): the first person already drew the head and the neck as nothing; lying, it
    leaves the whole spine from the hips up to the chest and the clavicles out too, with what
    is worn on them (the armour's carrier, a box over the chest bound to `spine_03`, stood
    5–12 % in the picture with its surface 4 cm from the eye; a skinned item shares the
    wearer's palette, so a hidden joint takes the item's skin on it into the point at the
    joint). The arms from the shoulder on stay (the mannequin's upper arm is bound to no
    clavicle), the legs stay (they lie behind the eye), the shadow keeps the whole body, the
    third person sees all. From [`LYING_HIDDEN_FROM`], half of lying, on: the set is one thing
    or another and changes once, where the chest is furthest from the view (the pictures of 4,
    5 and 6 tenths down differ in 0.000 % of their pixels strongly). A rigid item on a hidden
    joint follows it, as a helmet follows the head.
  - **The elbows rest on the ground** where there is ground. The host hands the ground under
    where the support elbow stood in the picture before over, a plane: a point and the ground's
    normal, in the entity's axes (`foot_ik::ElbowGround`, `under_elbow`;
    `WorldRenderer::set_elbow_ground`, `WorldRenderer::support_elbow`; the window's
    `Game::elbow_ground` casts one ray for a lying first person viewer a frame, the CLI's
    pictures one per picture, nobody else). The elbow lies on a circle about the line from the
    shoulder to the hand; it takes the point of that circle at the ground's height under it,
    its lowest point when the circle does not reach the ground, the highest ground under the
    circle's four places, and never through it. The two bones keep their length (`two_bone`).
    No ground (air, water): the lowest point.
  - **The support elbow rests inwards, under the weapon** (review 2, 2026-12-27; the steer's
    order of 23:10). Outwards, on the arm's own side, a look down from 25 degrees put the
    elbow over the wrist in the picture, and the forearm came from beside or over the hand
    and ended beside the handguard as a bare point with the hand behind the weapon (the two
    skins meet at 0.000 m: the arm and the hand were one; the picture did not show it). A
    shooter who lies puts the elbow under the weapon, and there the forearm rises to the hand
    from under it at every look: 76 to 84 degrees of rise in the picture from 20 to 40 down
    (3 to −1 outwards), the elbow on the ground all the while (+5.5 cm). In the first person
    only, at every pitch: nothing changes with the look, so nothing leaps (0.005 m a step of
    half a degree, 0 to 45 down, aimed and at the hip). The rest comes in with the share the
    body lies, as the rest itself does, and along that way (a crouch going prone, tick by
    tick) the elbow moves from the wrist as it did outwards (0.084 m a tick either way: the
    weapon's own way towards the eye, not the rest's). A host may say the other rest for a
    body (`ElbowGround::inwards`; `None` is the first person's inwards, every other body's
    outwards). The third person keeps the outward rest.
  - **What it comes to** (CPU table `tests/prone_forearm.rs`, 33 moments, ray grid 96 × 54,
    the worn items skinned with the body; id pictures `tests/prone_forearm_picture.rs`, 24
    moments, the hands blue; and the stills): both hands on the weapon in every notch (0.000 m
    off); the support arm 4 % of an aimed picture (from 11 %), 5 % at the hip (from 15 %),
    0.2–3 % looking up and level, no row of it over the middle of the picture from 15 degrees
    up to 20 degrees down, level, half up and on the elbows, leaning either way, crawling, a
    long and a short weapon, a reload; the elbow `ELBOW_CLEARANCE_M` 5.5 cm over the ground
    (before 12–25 cm in the air); the forearm rises to the hand from under it, 76–84 degrees
    in the picture from 20 to 40 down (one named exception: lying **flat**, no look down, the
    elbow beside the body level with the wrist, 10 degrees of rise and 0.47 % of the picture
    of arm over the wrist, the hand on its handguard and no bare end);
    torso and what it wears **0.02–0.16 %** of the picture (from 5–12 %), nothing of it before
    the weapon; the nearest drawn surface **7.7–14 cm** from the eye (from 3.5–4.1 cm); bones
    1.0000. Views the rule does not hold, and why: **a slope that rises ahead of the body** (the
    simulation lays a lying body level and does not turn it with the ground: `foot_ik` does
    nothing for a prone body), so the elbow rests on higher ground, 2–4 cm under the ground of
    its own place on a 20-degree slope (the plane stands a picture behind it), and the forearm
    rises with it over the middle; and **a look 40 degrees down**, where the view is turned to
    the ground at the shooter's own side and a shoulder at the eye's height is over the middle
    of the picture, as a person's is who looks at their feet. In both the sight and the window
    round it stay free. The third person sees the clip's body, as before: its shoulders stay
    where the clip puts them, since only a view through the eyes has an eye to set them under
    (`side-prone-*.png`). Standing, crouched, in the third person and for a camera that is not
    through the eyes nothing changes.
- **Wherever the character stands** (2026-12-06, the sandbox game's request 85: a
  `view.render` through a character beside a bridge drew the weapon back across the view or
  left of it, the eye inside the receiver). The weapon is handed to the pose in the body's own
  axes, the world undone by the entity's frame and by the fit, as the camera is; and the
  viewer's weapon is drawn by the held view only: the mounts' loop reports the pose
  (`WorldRenderer::hold_of`: the weapon as drawn, the eye over the fit of the group that
  posed the body) and leaves the weapon where `place_held` put it. Until then the weapon was
  undone by the fit alone, so the pose worked as if the character stood at the origin,
  unturned: away from it the arms reached for a weapon as far off again (160 m off the hands
  were 160 m short, and the weapon was drawn at the hand the arm ended on, across the view;
  2.5 m up on a box they were 1.9 m short). Now a first person is the same picture wherever
  its player stands, standing, after a look and after walking into a wall:
  `gamecraft-render`'s `first_person_place` has the weapon 0.0000 m from where the view drew
  it, both hands on it, the eye on the camera and the sight in the middle at five places; the
  CLI's `a_first_person_is_the_same_picture_wherever_the_player_stands` finds at most 890 of
  921 600 pixels of a player 160 m off differing, by 16 levels or more, from the same player
  at the origin (22.9 % before).
- **A reload, and a weapon down** (2026-12-04, as the weapon states and the sights were
  merged under this): the held view's poses are the body's. While the weapon reloads it is
  tilted where the view drew it (*A visible reload*: `tilt_first_person`, brought
  `PULL_FIRST_M`), and the support hand goes through the reload's places on that weapon (the
  magazine well, the pouch, the charging handle), as the third person's does: the pose takes
  the reload from the simulation (`WorldRenderer::set_reloads`) and the down from what the
  view drew (`Held::down`, `Held::running`). Aimed, the right eye stays at the camera within
  2 mm at every phase of the reload, for a weapon that ran empty and one that did not, and
  both hands are on the weapon: on the mannequin 0.0000 m off the camera, the fist 0.0000 m
  off the grip and the palm 0.0000 m from the reload's place, at the hip and aimed (a CPU
  test, `weapon_hold.rs`). Lowered on a toggle or in the run's pose, the weapon keeps the
  view's own pose (`DOWN_M`, `RUN_M`) and the body is off the sights by how far the weapon
  is down, as the third person is: no weld, nothing moved for its eye, both hands on it
  (0.0000 m off the grip and the handguard, standing and crouched; the handguard 0.48 m
  from the support shoulder standing, 0.35 m crouched). Half way down with the aim on, half
  a weld, and the body moved 0.09 m for its eye.
- **Gear.** Gear skinned on the skeleton is drawn with the body's palette, so a helmet bound
  to the head disappears with it. A rigid item worn on a socket under a hidden joint (a helmet
  on `socket_head`) is left out of the viewer's picture with the joint, and is drawn again
  from outside. Gear with `first_person: third` is not drawn in the first person, as before.
- **A body without a rig** (not skinned on the canonical skeleton) is left out as before: the
  weapon alone. Nothing is drawn of a box that was a stand-in for a body.
- **Nobody else changes.** The third person's pictures of the commit before are byte-identical:
  69 stills of `pose_gear`, `held`, `held_item`, `held_view`, `parts`, `clips`, `fp_loose` and
  `vault_picture`, low ready and aimed alike.
- **Evidence**, 1280x720, by `tests/first_person_stills.rs` and `tests/first_person_body.rs`
  into `out/arms-evidence/` (or `GAMECRAFT_OUT_DIR`): `fp-rifle-hip.png`,
  `fp-rifle-aimed.png`, `fp-rifle-lowered.png`, `fp-look-down.png` (the look 60 degrees down
  at the chest and the carrier) and `fp-rifle-aimed-look-down.png`, each beside an id picture
  of the same view (`fp-id-*.png`:
  the body magenta, the gear green, the weapon orange, the world as it is). The gear in them
  is built in code: a box for a carrier, for gloves (10 x 8 x 14 cm) and for helmets. The
  example weapon in them declares its sight (`hold.sight: socket_sight`), as a pack hands it
  over: without one the held view aims the default sight line, 7 cm over the origin, and for
  this weapon that line runs through the receiver, 11 cm under its rear sight. The weapon then
  rides that much high and the hand on its grip sits in the window round the aim point (502
  pixels of the body within 32 px of it, on the engine and the weapon of the commit before),
  with the body's eye on the camera or not: that line is what blocked the sight, not the body.
  With the sight declared, no pixel within `SIGHT_WINDOW_PX` (32 px of a 1280x720 picture,
  3.5 degrees: more than twice a 1 cm aperture at the 0.2 m relief) round the sight's point
  is the body's or the gear's, and the picture there is pixel for pixel the one of the same
  soldier with its body hidden by a garment (`fp-rifle-aimed-weapon-alone.png`). At the hip
  and lowered the body and the gear cover 12 % and 6 % of the frame, aimed 6 % (each under
  `COVER_MAX_SHARE`, 20 %).

## The motions

Except the two the simulation keeps (the weapon lowered on a toggle and the run's pose, both
below), all of it is for the picture only: the simulation never hears of it.

| Motion | Number |
|---|---|
| the move between the hip and the sights | `AIM_TIME_S` 0.25 s over the whole way, eased; interrupted, the rest takes that in proportion |
| the field of view while aimed | `AIM_FOV_SHARE` 0.88 of the view's (70 degrees become 61.6): a red dot magnifies nothing |
| the field of view while focused | `focus_zoom` of what is carried times the view's, eased over `FOCUS_EASE_S` 0.2 s and back (*Focus*): the default 0.67 makes 46.9 degrees of 70 from the hip and 41.27 of the 61.6 on iron sights; a sight with `focus_zoom` 1.0 leaves the aimed view as it is |
| the sway while focused | `focus_steady` of itself (the default 1: no change), met along the aim's way between the weapon's and its sight's (*Focus*) |
| the lag behind a fast turn | the weapon's look hangs `SWAY_LAG_S` 0.05 s behind the view's (100 degrees a second: 5 degrees), at most `SWAY_MAX_DEG` 5 degrees, back with a time constant of `SWAY_SETTLE_S` 0.1 s; a clock that jumps more than 0.25 s swings nothing |
| the eye aimed | `AIM_EYE_FOLLOW` 0.6 (an **estimate**): aimed, the camera turns by that share of the weapon's sway (times the aim's amount) and the weapon by the whole of it, so the sight's axis is `1 - AIM_EYE_FOLLOW` of the sway off the view's axis (*Aimed, the eye is steadier than the weapon*) |
| the bob of walking | `BOB_M` 12 mm at `WALK_SPEED_MPS` 1.6 m/s (a swing to each step and a lift on each footfall), the walk's steps following at its speed over `BOB_STRIDE_M` 0.75 m (2.13 a second); faster, at most `BOB_RUN_SHARE` 1.25 times the walk's bob, however fast, and the steps at the walk's cadence times the ratio of the speed to it, to the `BOB_CADENCE_POWER` 0.3 (a runner's cadence is 1.4 times a walker's: 3 steps a second at the default 5 m/s, where the stride grows to 1.67 m); and `BOB_AIM_SHARE` 0.3 of it while aimed. The camera itself does not bob or roll |
| lowered while the character vaults | while the player's body is on a vault ([`vault.md`](vault.md)) the weapon turns about the end of its stock (`LOWER_PIVOT_M`: up and behind its origin), its muzzle coming down `LOWER_DEG` 40 degrees, and drops `LOWER_M` 0.2 m, over `AIM_TIME_S`, off the sights whatever the aim button says, and comes back when it lands (2026-11-29; turned about the stock's end since 2026-12-04, so the stock stays by the shoulder instead of swinging into the eye) |
| lowered on a toggle | the simulation's (`sim.input {raise_held: true}`, a toggle; *Lowered on a toggle*): third person `LOWERED_PITCH_DEG` -65 and `LOWERED_YAW_DEG` 50 degrees, the grip brought towards the middle and down (`LOWERED_GRIP_M`) and stepped towards the support hand's shoulder until that hand reaches the handguard, over the launcher's `raise_s` (0.25 s by default); crouched `LOWERED_CROUCHED_DEG` -50 and 10 beside the knees, blended by how upright the body is; first person a pose of its own, `DOWN_M` `[0.14, -0.30, -0.30]` m from the eye and `DOWN_DEG` `[-35, 30, 0]` degrees: the weapon lies across the lower view from the right, its stock turned out past the right edge (all **estimates**) |
| the run's pose | the simulation's too (*The run pose*): third person `RUN_PITCH_DEG` -45 and `RUN_YAW_DEG` 65 degrees at `RUN_GRIP_M`, low and across the chest; first person `RUN_M` `[0.14, -0.32, -0.34]` m and `RUN_DEG` `[-35, 40, 10]` degrees: lower and further ahead, turned further across, the muzzle out of the view at the lower left (all **estimates**) |
| the move out of a solid | below: a time constant of `OBSTRUCT_IN_S` 0.05 s into it and `OBSTRUCT_OUT_S` 0.15 s out of it |
| the reload | below, *A visible reload*: the weapon tilted (`TILT_YAW_DEG` 20, `TILT_PITCH_DEG` 30, `TILT_ROLL_DEG` -25 degrees, an **estimate**) and brought in `PULL_M` 0.12 m towards the body's middle, over the reload's own time |

The bob's numbers come from a play test (2026-11-29): with the bob proportional to the speed,
up to twice, and its rate the speed over the stride, running swung the weapon twice as far and
three times as fast, which read as exaggerated; a runner moves a little more than a walker, on
a firmer stride.

The window owns the aim and the lag over its own clock (one that goes on while the simulation
is paused, so nothing jumps when it resumes); a picture (`view.render`) is settled: fully at
the hip or fully aimed, still.

## Aimed, the eye is steadier than the weapon

Built 2026-12-02 from a play test: aimed through a red dot, the dot was always on the middle of
the view, because the picture held the eye and the sight together. A real reflex sight's dot is
collimated along the sight's axis (`attachments.md`, *A reticle*): when the weapon sways against
the eye, the dot drifts across the view and shows where the weapon points.

**The rule.** The sway (the lag behind a turn, scaled by `steadied` and by the simulation's
share of the dispersion of a held or spent breath) turns the
weapon about the eye by its whole angle. Aimed, the camera follows `AIM_EYE_FOLLOW` of it, times
`Aim::amount` (`held::eye_follow`: the camera's turn and the weapon's remainder, which add up to
the sway). So the sight's axis is `1 - AIM_EYE_FOLLOW` of the sway off the view's middle: at the
default 0.6 a lag of 4 degrees drifts the dot 1.6 degrees (about 28 pixels of a 1080 line view
aimed), and at the hip the eye follows nothing, as it always did. The collimated reticle is
unchanged: it is drawn on the sight's axis at infinity, so its screen position is the projection
of that axis, which now differs from the middle by the sway the eye did not follow. The pivot is
the eye (the eye relief point is where the eye is, aimed).

**Hold breath** scales the sway before it is shared, so the drift is 0.4 of the plain drift while
the breath is held and 1.6 of it once it is spent, as the shots' dispersion is.

**The simulation's own: the wander and the kick.** Since 2026-12-06 the sight line wanders in
the simulation ([`ballistics.md`](ballistics.md), *The sway of the sight line*: by stance,
steadied by a held breath, greater after a run) and every shot of a launcher with `recoil`
kicks the aim (*Recoil*). The window turns the camera with both, always: hip or aimed, with or
without reduced motion, since they are where the next round goes (`Game::sight_offset_deg`,
sampled between two ticks with `Sim::sway_at`). So the dot and the crosshair stay on the line
the rounds leave along. The window's own sway of walking (2026-12-02), which put the dot
where no shot went, is gone with them; the bob stays.

The picture's sway above (the lag, the bob) remains the picture's: a shot leaves along the
simulation's aim whatever it shows, and nothing of it is hashed. `AIM_EYE_FOLLOW` is an
estimate to be tuned by play (`decisions.md`, 2026-12-02).

## Focus

Built 2026-12-01 from a play test: a click of the aim button toggles the aim, and holding the
button past the click's time (`controls.md`, *A click and a hold on one button*) focuses
instead: the eye settles on what it sees, and the hands with it. The simulation hears nothing
of it: the record's `aiming` is the toggled state, a hold never toggles it, `focus` has no
field of `sim.input`, and no state hash moves.

**What it does.** From the hip the plain view narrows; aimed on a sight, the sight picture
narrows further; while it lasts, the weapon's sway (the lag behind a fast turn, and an idle
sway when there is one) is steadied. The field of view eases into it over `FOCUS_EASE_S` 0.2 s
and back from the release, each from wherever it is, like the aim (*The motions*).

**The numbers** are declared where the hold and the reticle are (the recipe above), each with
its default:

- `focus_zoom`, the share of the field of view that is left: 0.3 to 1.0. **1.0 is no zoom**
  (a red dot the game decides should not zoom: the dot magnifies nothing, and the view through
  it stays as it is); absent, the engine's `FOCUS_ZOOM_DEFAULT` 0.67. That 0.67 is an
  **estimate**, to be matched by a play test (`decisions.md`, 2026-12-01).
- `focus_steady`, the share of the weapon's sway that is left: 0 to 1; absent, 1 (no change).
- **At the hip**, and through the weapon's own iron sights when no optic is mounted, the
  weapon's hold gives both. **Through an optic**, the optic's reticle that is the lens gives
  them (`Carried::focus_hip`, `Carried::focus_sight`). A character carrying nothing focuses on
  the defaults.
- A value out of its range or not a number is refused: the reader of the hold or of the
  reticle says so in the model's warnings, naming the field, and the default is used.

**Hold breath** (`design/ballistics.md`, *Hold breath*, 2026-12-02) is the simulation's: the
`hold_breath` action is a field of `sim.input`, the breath (held, spent, recovering) is state,
and the window's picture follows the simulation's own share of the dispersion
(`gamecraft_sim::weapon::Breath::spread`): the lag `steadied` gives is multiplied by that share,
under 1 while the breath is held and over 1 once it is spent, so what the player sees and where
the shots go agree. A long hold leaves the weapon sway again.
The `focus` itself has no stamina: a focus lasts as long as the button is held.

Headless pictures have no window-local focus state. `view.render` accepts a first-person
`follow.focus` amount explicitly; it applies the same carried hold or sight zoom as the
window. Defocusing nearby weapon parts through a lens remains open.

A collimated dot keeps its true angular radius for geometry and placement, but its drawn core
is at least 1.5 pixels in radius so that a subpixel sight remains perceptible. When brightness
is nonzero the core is opaque; a 0.625-pixel raster allowance accounts for its antialiased
edge. Brightness controls the alpha-blended two-pixel halo, while
zero switches both off. The halo is drawn at the lens depth, not at screen centre.

**The field of view** of a first-person frame is the base times the aim's share times the
focus's (`gamecraft_render::held::fov_focused_deg`):

- the base: the view's own (`rig::FOV_DEG`, 70 degrees);
- the aim's share: `1 - (1 - AIM_FOV_SHARE) * Aim::amount`, as before;
- the focus's share: `1 - (1 - zoom) * Focusing::amount`, with `zoom` the `focus_zoom` of the
  hip and of the sight met along the aim's way (`hip + (sight - hip) * Aim::amount`), and
  `Focusing::amount` eased over `FOCUS_EASE_S` from the moment the hold began and back from
  its release.

So 70 degrees are 61.6 on iron sights and 41.27 with the focus held there, 46.9 from the hip
with the focus held, and with a red dot of `focus_zoom` 1.0 the aimed 61.6 whether the button
is held or not. The sway's lag is scaled by `1 - (1 - steady) * Focusing::amount`, with
`steady` met the same way (`held::steadied`). Both are deterministic from the window's clock
(one that goes on while the simulation is paused), frame by frame, like `Aim`. The third person
never narrows; a picture (`view.render`) is settled and never focuses (nobody holds a button
there).

## Magnification

Built 2026-12-04 for a game's request (its ACOG drew as a window with a red dot at 1x):
a telescopic sight magnifies the view aimed through it, and is looked through.

**Where it is declared:** in the lens's reticle, `extras.gamecraft.reticle` on the reticle
node (`attachments.md`, *A reticle*), where `focus_zoom` and `focus_steady` of the optic
already are. Not in the hold: the hold is the weapon's, a lens is the optic's, and a weapon
carries whatever optic is mounted on it; the reader of the reticle already refuses a field out
of its range there, and `asset.list` lists it under the lens. Every field is optional; one out
of its range or not a number is refused like the focus: said in the model's warnings, and left
out.

| Field | Means | Range, default |
|---|---|---|
| `magnification` | how many times as many pixels an object spans aimed through the lens as in the same aimed view at 1x | 1 to 50; left out, 1 (a red dot magnifies nothing) |
| `field_of_view_deg` | the true vertical field of the lens: when it is declared, the view aimed through the lens has exactly that field | 1 to 120 degrees; left out, the field comes from the magnification |
| `reticle_image` | the image of the reticle, a PNG with alpha, its path inside the pack's `assets/`: drawn fixed in the sight, its centre on the sight line; then the dot is not drawn | left out: the dot |
| `eyepiece_diameter_m` | the clear diameter of the eyepiece: the view ends in a dark round edge of that diameter seen from the eye relief | 0.002 to 0.1 m; left out, no edge |
| `eye_relief_m` | the optic's own eye relief, in place of the hold's while it is aimed through | 0.01 to 1 m; left out, the hold's |

**The field of view** aimed through the lens is the aimed field narrowed through the tangent
(`gamecraft_render::held::fov_lens_deg`), so an object spans `magnification` times the pixels
of the same aimed view at 1x, whatever its distance:

- the aimed field as before, `fov_deg(base, aim)`, 61.6 degrees on the sights from the base 70;
- the tangent of half of it over the magnification met along the aim's way, `1 + (m - 1) x
  Aim::amount` (nothing at the hip, the whole of it on the sights): `2 atan(tan(half) / m)`. A
  4x lens gives 16.95 degrees, a 2.7x lens 24.9;
- then the focus's share of what is left, as it narrows the plain view: `x (1 - (1 - zoom) x
  Focusing::amount)`: 11.36 degrees with the default focus on the 4x lens;
- a lens that declares `field_of_view_deg` shows exactly that field on the sights, and its
  magnification is what that field comes to against the aimed one (`tan(30.8) / tan(half the
  true field)`): a 13 degree lens on the 70 degree base is 5.2x. A true field as wide as the
  aimed view or wider magnifies nothing.

A lens that magnifies nothing leaves the field exactly as `fov_focused_deg` gives it. The third
person never magnifies. The window and `view.render` report the field they drew
(`camera.fov_y_deg`), so a headless proof reads the magnification off the picture's answer.

**Looking through the eyepiece.** A lens with a `reticle_image` or an `eyepiece_diameter_m` is
a telescope, and while the eye is on its sight line (the sight point within `LOOK_THROUGH_OFFSET_M`
7.5 mm of the view's axis: on the sights, not at the hip nor with the weapon lagging beside a
fast turn) the first person does not draw the optic's own model: the eye would be inside its
eyepiece. Over the picture, as sprites like a held view's (`gamecraft-render/src/scope.rs`),
in a window and in a still alike, it draws what the eye sees:

1. the world at the lens's field of view (above);
2. the image of the reticle, in the first focal plane: its height is the lens's true field
   against the field of the picture, so it scales with the view (a focus held through a 4x
   lens grows it by 1 / 0.67); its centre is the sight line, so it follows the hold, the sway,
   the bob and the kick, like the dot did;
3. the **eyecup**: outside the disc of the eyepiece, `atan(diameter / 2 / eye relief)` around
   the sight line, the picture is black. Black, not blurred: a blur would cost a pass over
   the whole picture and show nothing the black does not, and the black is what an eye at the
   eyepiece sees. The HUD and a held view stay on top of it.

**The viewer's own weapon** (2026-12-08, a game's request; `decisions.md` of that date).
What makes a sight a magnified one is a field of its lens's data: `magnification` (with
`field_of_view_deg`, as above) over the view aimed through it,
`gamecraft_render::held::lens_magnifies`, true when `lens_magnification` is above 1. A 4x
prism sight is one; a red dot is not, nor a telescope that declares 1x. Through one that is,
the picture is the lens's alone: the first person leaves out the held model of the one looking
through it, all the first-person held pass draws for that character: the weapon with
everything mounted on it, the hands, the body and what it wears. A real eye focused at range
behind a magnified optic sees none of it; before that day the rifle's own front sight post
stood sharp and magnified in front of the objective, over the lower half of the lens. Each is
drawn as nothing, by the list it is in: the instance matrix of a rigid item, and every joint's
row of a skinned body's palette, become a model shrunk into a point at the eye
(`gamecraft_render::pose::LEFT_OUT_SCALE`, `scope::left_out`), nearer than the near plane of
every view through the eyes (1 cm) and too small for a shadow's texel. It stays in the
scene's lists, so the weapon's flash still shows at its muzzle and the loose parts still hand
over from its sockets; of what is left out no reticle dot is drawn but the optic's own. An
unmagnified sight draws all of it as ever: its picture is the eye's own view. Until that day
the optic's own model alone was left out, 10 km below the world, which grew the scene's
bounds, their bottom being the floor the shadow maps are cast down to. Open: a faint,
defocused silhouette of the weapon instead of nothing, as data on the optic (off by default);
not built. Measured with the mannequin, the gloves and the example weapon (`crates/gamecraft-render/tests/first_person_body.rs`,
`a_magnified_sight_leaves_the_viewer_s_body_hands_and_weapon_out_of_its_picture`, stills
`fp-scope-4x.png` and `fp-scope-dot.png`): in the id picture not one pixel inside the eyepiece
is the body's, the gear's or the weapon's; through the same optic as a red dot they are drawn.

**What a lens shows far away** (2026-12-06, `decisions.md`). The world through the lens is
the world the aimed eye shows as many times nearer, in what it draws too. A model's levels
end and it stops drawing where the rule puts them in its reference view (60 degrees,
`projects.md`), and a view of another field keeps the detail as far as it magnifies
(`gamecraft-render/src/culling.rs`, `field_scale`): a character 300 m away through a 4x lens
wears the helmet and the pack it wears 75 m away through the aimed eye, and the cap stays
beyond the lens's reach (the item drawn to 100 m in the reference view is gone at 450 m
through the lens). Before that day the distances were metres of every view, and the lens
showed the character without them. The eyepiece itself belongs to the view that looks through
it alone: a third-person picture after a look through a scope has none of its black.

A telescope that declares no `reticle_image` keeps the dot as its reticle: it is drawn on the
sight line from where the optic's model would stand, though that model is out of the picture.
The engine ships no reticle image; each telescopic sight of a pack brings its own (recorded
like any asset of the pack, CC0 or CC-BY). The tests draw one of their own making. Measured
(`crates/gamecraft-render/tests/held.rs`, `a_telescopic_sight_magnifies_the_aimed_view_and_shows_its_eyepiece`;
`apps/gamecraft-cli/tests/sights.rs`): a 1 m cube 10 m ahead is 30.2 pixels at 1x and 120.8
through a 4x lens over 360 lines; the eyepiece's edge is where the formula puts it, within
the polygon's 48 sides; the corners of the picture are black; the centre of the reticle is the
target through the gap of the cross. The same through a scope on a slot's rifle
(`crates/gamecraft-render/tests/slots.rs`, `a_scope_on_a_slot_s_rifle_is_looked_through_as_a_telescope`).

**A mount's zoom** (2026-12-08). An attachment may declare `aim_zoom`, 1 to 50, without a
lens's reticle: the magnification the mount gives the aim, the `aim_zoom` of every mount of
the weapon's tree combined by the simulation (`Sim::aim_zoom`;
[`attachments.md`](attachments.md), *What an attachment changes about its weapon*). Over the
field the aim, a lens and the focus left, `gamecraft_render::held::fov_zoomed_deg` divides the
tangent of half of it by the zoom, met along the aim's way as a lens's magnification is: a 4x
mount alone gives 16.95 degrees of the 61.6 an aim leaves (a 4x lens's number without the
focus), and with a 4x lens the two multiply, 8x. Never narrower than the 5 degrees a camera
has. The window and `view.render` do it from what the simulation says of the player and of the
character followed in the first person (`RenderRequest::aim_zoom`), read every frame: a mount
taken off while aiming widens the view at once. The eyepiece's picture (the black edge, the
reticle image, the viewer's own weapon left out) stays with the reticle's declaration: an
`aim_zoom` mount whose model declares no lens narrows the view and draws nothing over it
(`attachments.md`, *Open*). At the hip nothing is magnified, in the third person never, and a
held view raised sends no `aiming`, so it is not met then either. Measured
(`apps/gamecraft/tests/held.rs`, `a_mount_that_declares_an_aim_zoom_magnifies_the_aimed_view_through_the_tangent`;
`gamecraft-render/src/held.rs`): a click of aim through a 4x mount narrows the view to 16.95
degrees and a second click brings back 70; through a mount of 1 it stays at 61.6; 50x stops at
5.

## An aperture sight

Built 2026-12-04 for the same request (the M249's rear aperture and the RPG-7's leaf were a
solid face over the middle of the view): the eye relief is the weapon's, in its hold
(`eye_relief_m`, default `0.2` at arm's length as before, so nothing else moves; an optic may
declare its own in its reticle). A sight without a lens (an aperture or a leaf: no `reticle`
node) at a declared weld, an eye relief of `IRON_WELD_MAX_M` 0.10 m or less, is looked through:
the eye sits at the relief on the sight line, and the near plane of the view goes past the rear
sight, to the relief and `IRON_NEAR_MARGIN_M` 2 cm (a rear sight's block is a couple of
centimetres deep around its sight point), met along the aim's way
(`gamecraft_render::held::sight_near_m`, `Camera::planes_past`). So the rear sight, which
stands within that of the eye, is not drawn over the middle of the view, and what stands past
it (the front post, the receiver's top, the sight's ears) still is. The near plane of 1 cm
stays for everything else: the hip, a lens (the eyepiece is at the relief and must be drawn),
a relief over 0.10 m, the third person. Measured on the repository's example weapon with a
hold of 7 cm behind `socket_sight`: the sight point is 7 cm ahead of the eye on its line, and
the middle of the picture is the target but for the front post, 2 pixels wide; at arm's length
the rear sight's face covers the lower half of it (`crates/gamecraft-render/tests/held.rs`,
`an_aperture_sight_at_a_weld_is_drawn_around_the_view_not_over_it`).

## Out of the walls and off the ground

Built 2026-11-29 from the owner's play test: walking into a wall drew the optic and the
receiver through its face, and lying on the ground split the weapon, the lower part of it
under the terrain. `gamecraft_render::obstruct` is the maths; the window casts the ray.

**The obstruction.** Each frame the window casts a ray from the eye along the weapon's axis
(`gamecraft_sim::ray::cast_in`: the simulation's own cast, through its shape index, read from
the window and never written) as far as the muzzle and its clearance. The solids are the
simulation's: the terrain, a road's surface, a solid `shape` and a solid model's collider boxes;
the player's own entity and what is not solid (a trigger's box, a pane, a body) are passed
over. When the muzzle would go into one, the weapon is drawn back towards the eye by
`BACK_SHARE` 0.5 of the way in, never nearer the eye than `MIN_REACH_M` 0.3 m, and turned up
about its own origin by what is left, at most `MAX_RAISE_DEG` 80 degrees, until the muzzle is
`CLEARANCE_M` 0.05 m in front of the solid: the muzzle comes up, the hands stay. A weapon
whose muzzle is not known (no `muzzle` socket and no measured bounds) is not kept out of
anything. The muzzle is asked for, never the stock: the rear of a long weapon may still touch.

**The move.** The weapon goes there smoothly: the draw-back and the turn follow with a time
constant of `OBSTRUCT_IN_S` 0.05 s when more is in the way and `OBSTRUCT_OUT_S` 0.15 s when
the way clears (about twenty frames at sixty a second, into a wall); a clock that jumps (a
restart, a pause) puts it where it has to be at once. The solid still counts while it is less
than `HYSTERESIS_M` 0.05 m beyond the muzzle's clearance, so that neither the weapon nor the
aim flaps when the muzzle rests against an edge.

**The aim.** While a solid is there the window does not hold `aiming`: the view leaves the
sights (the weapon goes back to the hip over its stated time) and the simulation does not
narrow the dispersion. That is acceptable. The window is the player's hands for the input
record, it is an input the player could give anyway (nobody aims down the sights with a
weapon raised against a wall), and it is the only thing the simulation hears of any of this:
a script or an agent that sends `aiming` itself still aims. The shot leaves from the bore as
before, and the flash shows at the drawn muzzle.

**A picture** (since 2026-12-23, the sandbox game's request 106). While a simulation runs,
`view.render` through a character's eyes shows the weapon where the window's comes to rest:
`gamecraft_render::obstruct::settled`, the same ray (`obstruct::solid_cast`) and the same rule
as the window's frame (`ahead_of`, `kept_clear`), with no time constant, since a picture is
one frame. The camera looks up and down as the player does (since 2026-12-24, level before:
`gamecraft_automation::Eye::of`), and the weapon goes with it. It casts without the simulation's index and looks at every entity, for the same
answer. A character that aims against a solid is shown at the hip, the field of view not
narrowed, as the window lets the aim go; the simulation still hears `aiming` from a script
that sends it, and its shots are as narrow. The answer says what was done:

```json
"held": {"obstructed_m": 0.55, "drawn_back_m": 0.275, "raised_deg": 52.1}
```

`obstructed_m` is how far the muzzle would have gone past its clearance into the solid,
`drawn_back_m` and `raised_deg` what the weapon did about it, and `lifted_m` is there only
where the ground under the muzzle lifted it. There is no `held` when nothing is in the way, in
the third person, and while nothing plays: a document's picture holds the weapon as it is held.

**Lying.** A body lying on the ground (up to the crouch: 1 from prone's highest notch down, 0
from the crouch's lowest notch up, by share in between as the body goes down and comes up)
rests its weapon at the height of its sight: the hip pose's height gives way to the sight's,
so that the sight line is level with the eye, where a standing body carries the weapon 20 cm
under it and the lower part of a rifle would be under the ground. The share is the
simulation's own, `Posture::lying` (since 2026-12-08; `rig::lying` is that), and the
simulation lifts the weapon a body carries the same way, from the port it throws from to its
bore (`parts::carried`): a lying body's case leaves where this picture draws the port, and is
handed over as a standing body's (`clips.md`, *The first person*; `render-fp-loose-lying.png`,
2.4 as wide as high: beside the eye the weapon hides the case for the four first ticks of its
flight, and it comes clear where a picture 16 by 9 cuts it). The simulation has the port
level with the bore, the eye; for the example weapon, which declares no sight, the view rests
the default sight line there and draws its port 9 cm over the simulation's (16 cm apart; 14 cm
for a weapon that declares its sight). The muzzle stays
`GROUND_CLEARANCE_M` 0.02 m over the ground under it (the heightmap's height at the muzzle's
place): lacking that, the whole weapon is lifted straight up. The crouch carries the weapon as
standing does; its eye is high enough. The share is the simulation's own
(`gamecraft_sim::Posture::lying`, which `Posture::reach` grows by): the window's rig and
`view.render` both take it from there, a picture through `RenderRequest.lying`, so a still of
a lying character rests the weapon exactly where the window does (2026-12-08: until then only
the window worked the share out, and a picture drew the weapon 20 cm under the eye).

Nothing is cast while nothing plays (the index is the simulation's): in a stopped world the
weapon is held as the picture's pose says.

## A visible reload

Asked for by the owner on 2026-12-04 (the weapon reloaded without anything moving). A reload
plays a pose sequence over **the reload's own time**, in the third person and in the first,
driven by the simulation's reload: the simulation keeps it (a weapon held as an item: the
weapon slots' reload, `reload_s` or `reload_empty_s` plus the `access_s` of the slot the
magazine comes from; a plain launcher: the reload its last round starts), and
`gamecraft_sim::Sim::reload_of` reads how far it is (`done`, 0 to 1), its whole time and
whether the weapon was empty. `sim.state` lists it under the character as
`reload: {done, total_s, left_s, empty}`, only while one is. No state is kept twice, so no
hash moved. The window and `view.render` hand it to the renderer every frame
(`WorldRenderer::set_reloads`, and `RenderRequest.reload` for what the first person holds).

**The sequence** (`gamecraft_render::reload`, a pure function of the phase): the weapon tilts
about its grip, so the right hand keeps it, turned to the left and up and rolled so that the
well faces the support hand, and is brought in towards the body's middle, that the hand
reaches; the support hand leaves the handguard for the magazine well (0.16 of the reload),
draws the magazine (0.28), carries it to the pouch and is back at the well with the full one
at the half, seats it (0.64) and goes back to the handguard; a weapon that ran empty goes on
to the charging handle (0.76), pulls it (0.86) and lets it go (0.93). The magazine part moves
with the hand while it is drawn, carried and seated (its node, the one `drops` names or
`magazine`); the charging handle (the node `charging_handle`) moves back 0.10 m with the
pull. Until 2026-12-23 neither was drawn moved for a file without clips, though `reload_offsets`
said so; it now says what the picture shows. The numbers are **estimates**, to be matched by
looking at the picture (`tests/weapon_states.rs` writes five stills of a reload in each person).

**The sockets.** The support hand finds the well at `socket_magazine_well` and the handle at
`socket_charging_handle` of the weapon's file, as the handguard is `socket_handguard`; a
weapon without them keeps its support hand on the handguard while it reloads.

**A clip instead.** A weapon whose file has a clip named `reload` (or `reload_empty`, played
for a weapon that ran empty where the file has it) plays that clip instead, from where the
reload is, fitted to the reload's time as a shot's clip is to its cycle (*Its clips*): the
window no longer starts the clip from the shot that began the reload, it follows the
simulation's phase, so a picture at any tick shows the reload as it is. A file without a clip
plays the sequence by hand.

**What the weapon says instead** (2026-12-23): where its hands go and how they close (*Hands on a
weapon*), and a clip of the body for the whole of it (*A reload the body plays*). A weapon that
says neither is drawn as above.

## Hands on a weapon

A hand is on a weapon at a **socket of the weapon's file, which is the frame of the palm**: its
place and its turning. `socket_grip_r` is the right hand's, `socket_handguard` the left's, as they
were; two more, both optional, are the left palm's in a reload:

| Socket | The left palm on | Without it |
|---|---|---|
| `socket_magazine_grip` | the magazine, as it sits in its well | 0.10 m under `socket_magazine_well`, in the engine's own turning |
| `socket_handle_grip` | the charging handle, at its rest | on `socket_charging_handle`, in the engine's own turning |

The frame goes with the part: down the well, to the pouch, back with the pull. The turning is as
the handguard's: the hand's own `socket_hand_l` is laid on it.

**The fingers** close as the socket's node says, per finger its three joints from the knuckle to
the tip, in degrees from the hand's rest (-45 to 120):

```json
{"name": "socket_handguard", "extras": {"gamecraft": {"fingers": {
  "thumb": [10, 15, 10], "index": [40, 50, 30], "middle": [45, 55, 30]}}}}
```

A finger left out closes as the engine closes it (55, 70 and 45 degrees, the thumb 15, 25 and
20). Between two places of a reload the fingers go with the hand from the one's to the other's. A
grip that is mounted on a weapon is not read for the hand yet: its socket would be the mount's,
and the hold is the weapon's own.

A weapon that says none of it is held as before, to the byte. `asset.list` lists what a model
says under `held` (`fingers`, by socket), and a value that is broken is a sentence there and in
`model.check`.

## A reload the body plays

A weapon names, in its `extras.gamecraft.hold`, **clips of the character's own model** for the
reload:

```json
{"hold": {"reload_clip": "reload_rifle", "reload_empty_clip": "reload_rifle_empty"}}
```

`reload_empty_clip` is for a weapon that ran empty; without it `reload_clip` is for both. Both
the names and the clips are the pack's; the engine has none.

- **The phase is the simulation's** (`Sim::reload_of`): the clip is at the reload's own share of
  its length, whatever the length is, and while it plays the weapon's own `reload` clip is at the
  same share of its own. Two clips authored together, second for second, stay in step.
- **The upper body takes it**: the joints under the hips but the legs, and of those the ones the
  clip has channels for. The legs stand, walk and crouch under it, and a clip of the arms alone
  leaves the spine and the look alone. The weapon is in the right hand and goes where the clip
  takes that hand.
- **When the left hand holds a part, the clip says**, in its `extras.gamecraft` or in its recipe
  of a clip list (`mocap.md`), in seconds of the clip:

  ```json
  {"left_hand": [
    {"on": "handguard", "from_s": 0, "to_s": 0.15},
    {"on": "magazine", "from_s": 0.4, "to_s": 1.1},
    {"on": "charging_handle", "from_s": 1.35, "to_s": 1.6}]}
  ```

  In a span the palm is put on that part (the arm solved with two bones, the elbow on the side the
  clip has it), eased over 0.08 s of the clip on both sides; outside the spans the hand is where
  the clip has it. **The magazine is in the hand**: a weapon whose own clip moves its magazine
  leads, and the hand follows it; a weapon without a clip has its magazine and its charging handle
  go with the hand (the handle straight back, at most 0.10 m). One node stands for the old
  magazine and the new one: they change where nobody sees it, at the pouch.
- **In over 0.2 s, out over 0.2 s**, from wherever it was: a reload that is broken off (another
  slot drawn) blends out of the pose it had into the hold. The parts are back at once, as the
  simulation has them.
- **Both persons, and a still, have it at the same tick.** Through the eyes the weapon stays where
  its view has it, tilted by the view's own reload, and the left palm is on the same place of the
  weapon as from outside. While the clip fades the two may differ by the share that is faded.
  A still has no frames before it: the last reloads of a body are among the notes of its ticks
  (`GaitTrack::reloads`; `animation.md`, *The gait follows the tick*).
- **Without it, today's reload** (*A visible reload*): a body whose model has no clip of that name
  or whose clip moves nothing of the upper body, said once in the picture's problems, and a body
  that lies, whose arms are the ground's.

It is the picture's alone: nothing of it is in a document or a hash.

`model.check {"path": "models/rifle.glb", "body": "characters/soldier.glb"}` checks the two
together: a clip the body has not (with those it has), a joint of an arm or of a finger that the
weapon closes, a part the clip takes that the weapon has no socket for. The answer has it under
`reload`, and in `problems`.

**Checked** (`tests/reload_anim.rs`): the left palm, from the palette the body was drawn with, is
within a centimetre of its place on the weapon and turned as it at five phases, standing, walking
and crouched, in both persons, for a weapon whose magazine goes with the hand and for one whose
clip leads; the blend out, in frames and in a still; the body without the clip, to the bit. The
test clips are made by `tools/characters/reload_clip.py`.

## Lowered on a toggle

Asked for by the owner on 2026-12-04 (the play test's item 54: a key that lowers the weapon,
as military simulators have). With a weapon in its hands, **`raise_held` is a toggle the
simulation keeps**: a press lowers the weapon, the next raises it over the launcher's
`raise_s` (a field of the `launcher`, above 0 and at most 60 s, 0.25 s by default, rounded to
whole ticks as a switch's time is), and a press while it comes up puts it back down. A
character without a weapon in its hands spends the press without effect. **Nothing fires
until the weapon is up**, whatever the trigger does: a trigger clicked or held while it is
down is a shot asked for, made once in the tick the weapon is up (a click, or the first tick
of a hold). The first tick of a raise counts for itself, so a press at tick N has the weapon
up at N plus the raise's ticks, and the shot asked for goes in that tick. A run that starts
before the weapon is up puts it back down, and the shot asked for goes with the raise: it
fires when the weapon comes up, not at the end of a run nobody aimed. (The Skirmish's
scripted player fires for half a second a fight for this reason: it arrives running, and its
first shot goes 15 ticks after the run stops.) The simulation
keeps who is down, who is coming up and who asked for a shot (`gamecraft_sim::lower`),
hashed after its own mark and only while any of them is, so a world and a script that never
lower a weapon keep every hash. `sim.state` lists it under the character as
`weapon_down: {by, raising_s, raise_s}` (`by` is `"lowered"`, `"run"` (*The run pose*) or,
since 2026-12-09, `"seat"`: a seat whose `weapons` is false keeps the weapon of the one in it
down while it sits there, up the moment it stands and nothing kept in the simulation, and since
2026-12-25 draws none in the hands; a seat with a mount keeps it down in the toggle's pose
(`physics.md`, *Seats*); `raising_s` is 0 while it stays down), only while it
is; `Sim::weapon_down` is what the
window and `view.render` read each frame (`WorldRenderer::set_down`, and `RenderRequest.down`
for the first person), as the reload is read (*A visible reload*). The key is the held view's
too (*Held view*): with a view item in the hands it raises the view; with a weapon it lowers
the weapon.

**The pose** (`gamecraft_render::hold`): lowered, the weapon turns its muzzle 65 degrees down
and 50 degrees across the body, its grip coming down and towards the middle
(`LOWERED_GRIP_M`), and is stepped towards the support hand's shoulder until that hand
reaches the handguard (a weapon with a long handguard stays closer to the shoulder). Crouched,
the knees are in the way, so it is less steep and less across (`LOWERED_CROUCHED_DEG`,
blended by how upright the body is). The weapon is off the sights whatever the aim says: the
aim's amount is scaled by how far it is down. Through the eyes the weapon has a pose of its
own (`DOWN_M`, `DOWN_DEG`): it lies across the lower view from the right, its muzzle down
towards the left and its stock turned out past the right edge of the view (a stock rises
behind the origin as the muzzle drops, and beside the eye it would fill the view), from
wherever it was, the sights included. A lying body is never drawn lowered. All of it
**estimates**, for the play test.

## The run pose

Asked for by the owner on 2026-12-04 (item 55: a running character carries its weapon across
its chest, not at the aim). **The simulation says when**: a character that runs (its input's
`run`, with a way to go, standing: `stance.md`) has its weapon down by the run
(`by: "run"`), and the toggle's rule holds: nothing fires while it is down, and the weapon
comes up over `raise_s` once the run stops, so the first shot after a run waits for the
raise; a trigger held through a run fires on the first tick the weapon is up. A trigger
clicked while it runs is a shot asked for, as for the toggle. The run's pose is kept apart
from a toggle's (`by`), and with both on the run's is drawn. Prone never runs, so it is never
down by the run; a character without a weapon runs as it did.

**The pose**: low and across the chest, the muzzle to the left and down (`RUN_PITCH_DEG` -45
and `RUN_YAW_DEG` 65 degrees at `RUN_GRIP_M`), the weapon's frame and with it where the hands
are put; through the eyes the weapon lies lower and further ahead than lowered, turned
further across to the left with its muzzle out of the view at the lower left (`RUN_M`,
`RUN_DEG`), off the sights. All **estimates**, for the play test.

## The simulation

Besides the two the simulation keeps (*Lowered on a toggle* and *The run pose*), nothing of
the picture reaches the simulation except one input field: `sim.input {aiming: true}`
(*The control protocol*) makes the character's shots disperse over `AIM_DISPERSION_SHARE` 0.25
of its launcher's cone (the same draw in a narrower cone; hip fire is four times as wide). The
share is taken of what the posture's spread leaves (`stance.md`: a crouched character that aims
shoots over a quarter of the crouched cone), and both are exactly 1 for a character standing
still at the hip, so its shot is the one it was before either existed. It
is part of the state hash only while true, so a world and a script that never send it keep
every hash. While the weapon is kept out of a solid the window sends `aiming: false`, whatever
the button latched (*Out of the walls and off the ground*). The shot itself leaves along the look (the input's `yaw_deg` and `pitch_deg`) from
the simulation's bore, wherever the weapon is drawn: the eye, or `launcher.sight_height_m`
below it when the launcher declares a sight, raised over the look by the elevation of its
`zero_m` (`ballistics.md`, *The sight*). The simulation reads that height from the document,
never from the model: a pack that draws a weapon with an optic states the height of the optic's
lens or sight node over the bore (0.029 m for a carbine whose red dot sits 2.9 cm over it), or
the dot and the hit disagree by the difference.

## The input

The window's right mouse button and the gamepad's left trigger are the `aim` action
(`apps/gamecraft/README.md`; `controls.md`, *A click and a hold on one button*). A **click** of
the right mouse button toggles `aiming`, on the release of the press: the character aims from
the click until a second click. **Holding** the button past the click's time is the window's
`focus` action: the view focuses (*Focus*) while it is held, and the aim is not toggled. The
pad's left trigger aims while it is held, as before, and focuses nothing until a pack or a
player binds `focus` on the pad. The click and the hold are the default binding of the one
button, not a property of the action: a `press` binding of `aim` (a pack's or a user's)
follows its key as ever. The controls editor to come (roadmap M10) binds them like any other
action.

## Its clips

The held weapon's own clips are named and driven like any weapon's (`clips.md`): `fire` plays
from the shot, fitted to the launcher's `rate_s`; a reload (`reload`, or `reload_empty` for a
weapon that ran empty) follows the simulation's reload from its first tick to its last, fitted
to the reload's own time (*A visible reload*), and the moving parts (a bolt carrier, a
charging handle, a trigger, a selector) are nodes of the file by name. Its held parts (the cover the first shot
opens, the bolt held back on an empty magazine) and its loose ones (spent cases, the magazine
let fall) are drawn in the first person as in any picture (`clips.md`, *Held part states* and
*Loose parts*), from the same `PartsState`. The simulation throws a loose part from the
mounted weapon's socket, as the body carries the weapon in its posture (2026-12-08,
`parts::carried`): as far under the eyes as it stood when the body crouches, level with the
bore when it lies. In the first person the viewer's own part is drawn as if it left the held
weapon's port for its first `HANDOVER_S` (the simulated pose moved by the distance between the
two ports, a move that eases away) and is the simulated pose from there on (`clips.md`, *The
first person*), for a body that stands, crouches or lies.
They pose the weapon after it is placed in the hands and
kicked whole (`place_held`): the kick moves the root, the clip its parts.

## Pictures

`view.render` with `follow: {view: "first_person"}` draws what the followed character carries
as the window does: at the hip, or aimed when the character's stored input holds `aiming` (the
answer's camera then has the narrowed field of view), and tilted while its weapon reloads, as
the simulation says the reload is (*A visible reload*); the other characters' weapons reload
in the picture too. A picture has no solids index: nothing keeps the weapon out of a wall in
it (below).

## Held view: looking through what the character carries

Built 2026-12-01 (roadmap M10, a game's request): an item may be a thing one looks through.
Binoculars, an optic that magnifies, a compass held up: each narrows the view or lays something
over the picture, and the engine draws it in the first person of the window and in a picture.
What is drawn is the pack's (the overlay image, the compass card, a bitmap font); the engine
keeps the rule: how the view is raised, where the card and the text lie and what the readouts
say. Decisions in `decisions.md` (*A held item's view is the item's data*).

### The data

The item is the first model mounted on the character's own model, the one this document draws
relative to the eye (*The recipe*). Its attachment declares a `held_view`
(`attachment.add {held_view: {...}}`, `attachment.set`, `docs/design/attachments.md`; written
only when set, so a world without one keeps its text and its hash). Since 2026-12-31 the item
taken in the hand from a weapon slot declares one too, on its own component: `item.held_view`
(`docs/design/inventory.md`, *Components*), the same type with the same checks, refused as
`item.held_view.*`. `HeldItem::mount` carries it over onto the mount the pictures hold the item
by, so the window raises it and the map lays its compass as a mount's, through one resolution
(`held_item::view_of`: the item's own view, else the first mount's). When the item and a model
mounted on it both declare one, the item's own is raised; a view on what is mounted on the item
alone is not raised, as on a launcher character (*Which weapon*). Written only when set.

```json
{"socket": "hands", "asset": "models/binoculars.glb", "held_view": {
  "fov_deg": 8.0, "overlay": "ui/binocular_reticle.png", "raise_s": 0.35}}
{"socket": "hands", "asset": "models/compass.glb", "held_view": {
  "zoom": 1, "needle": {"image": "ui/compass_card.png", "centre": [0.5, 0.5], "radius": 0.4,
    "turns_with": "heading", "settle_s": 0.6},
  "readouts": [{"value": "heading_deg", "at": [0.5, 0.82], "format": "000"}],
  "font": {"image": "ui/digits.png", "chars": "0123456789-", "height": 0.04}}}
```

| Field | Means | Default |
|---|---|---|
| `fov_deg` or `zoom` | exactly one: the vertical field of view the view narrows to (1 to 120 degrees), or a factor on the view's own (1 to 50: 7 turns 70 into 10) | one of them must be given |
| `overlay` | an image of the pack drawn over the whole picture while raised: its aspect kept, as large as fits, centred; the rest of the picture stretches the image's edge pixels (a black-rimmed optic gives black bars, a transparent rim gives none) | none: the world alone |
| `raise_s` | the time the view takes to raise and to lower, eased (the field of view and the opacity of everything drawn follow it) | 0.35 s |
| `needle` | a compass card: `image` (a square image, its north mark up), `centre` `[x, y]` and `radius` (shares of the picture's width and height; the card is twice `radius` of the height across), `turns_with`: `heading`, and `settle_s` (*The card*) | none |
| `readouts` | up to 16 values drawn as text at `at` `[x, y]` (shares of the picture), in a `format` of zeros: `"000"` zero-pads to three digits, `"0000.0"` rounds to one decimal | none |
| `font` | the readouts' bitmap font: `image` (its `chars` in a row, each one cell), `chars` (1 to 64 distinct printable ASCII characters including space, or `°`), `height` (a share of the picture's height); needed when there is a readout | `height` 0.04 |

A readout's `value` is one of `heading_deg`, `heading_mils` (6400 to the turn), `position_x`,
`position_z`, all of the followed character. `grid` is refused: a grid reference is a map
sheet's to give (`map.md`), written by the map screen under its cursor, not a character's to
read off a compass. An unknown key, a value out of range or a
view without exactly one of `fov_deg` and `zoom` is refused naming the field, as every component
is (`model.attachments[0].held_view.needle.radius`). The images are assets of the pack like a
decal's (a licence record beside each): the host hands them to the renderer, the browser fetches
them beside the models; one that is missing is not drawn and is a problem line.

### The input

`raise_held` (B, the pad's north button: a key nothing was on, the first letter of what the view
is for; held by default, a `toggle` where a controls file binds it so, `controls.md`) raises the
view while it is on. With a weapon in the hands and nothing that has a view of its own, the
key is the simulation's toggle that lowers the weapon (*Lowered on a toggle*): the window
sends the press for its tick and the simulation keeps the state. The window raises it when the player looks through its own character's eyes
(the first person, not the game master's camera), the character's hands are free (not on a
vault) and it is not down; the stance does not matter, lying is how binoculars are used in the
field. It lowers with the key, with another item in the hands (a swap), with the third person,
with going down and with a restart. While raised the character walks at its pace and the window
sends no `fire`, no `aiming` and no `run`: the player's hands, as for a weapon kept out of a
wall (*Out of the walls and off the ground*), and the only thing the rule changes. The
simulation is not told: nothing of the raised view is in a state hash, and a script that sends
`fire` itself still fires. A press when nothing in the hands has a view is said once.

### The card

The needle follows **the character's heading**: the body's facing, degrees clockwise from the
world's north (the north the sun's azimuth and the wind's direction count from,
`environment.rs`), not the head's free look and not the camera's. The card turns the other way,
so its north mark points at the world's north: facing east, the mark is on the left of the
picture. It follows as a damped card does (`gamecraft_render::held_view::Needle`): a
second-order follow damped to `NEEDLE_DAMPING` 0.6 of critical (it swings past by about a
twelfth of the turn and comes back), each frame the exact step of that motion over the frame's
time, so the same seconds give the same card at any frame rate, and a turn is within half a
degree of a full circle after `settle_s` (`NEEDLE_SETTLE_RATE` 11.4 of its swings die down in
that time). A clock that jumps (a restart, a pause) puts it on the heading at once. The heading
and the place the readouts show are `sim.state`'s too (`heading_deg`, `position`), for a script
or an agent.

### Readouts

The window draws no text of its own (that is the versatile engine track), so a readout is drawn
from the pack's bitmap font: `chars` in a row, each one cell of the image; a glyph is `height` of
the picture tall and as wide as its cell; the text is centred on `at`, left to right; a
character the font lacks is a blank that still takes its place. `heading_deg` and `heading_mils`
are whole numbers, zero-padded to the format's zeros; a position is rounded to the zeros after
the point.

### The face, for another screen

The card and the readouts of an item are its *face*
(`gamecraft_render::held_view::face`): everything but the overlay. It is laid out for a frame of
a picture's size and put on the picture by a transform (its middle, a scale and a turn:
`Transform`), as a `Face` says: the picture's size, the card's turn, what the readouts say, the
opacity and the transform. So a raised view draws it over the whole window and the map screen
lays the held compass on the sheet at any place, size and rotation (`map.md`): the same frame
gives the same pixels, whichever screen asks.

### Pictures

`view.render` with `follow: {view: "first_person", held_view: "raised"}` looks through the item
as the window does, settled: the field of view narrowed, the overlay and the face over the
picture, the card on the character's heading. The stills of
`crates/gamecraft-render/tests/held_view.rs` (`out/render-held-view-*.png`) are made that way,
after the world and before anything else a screen draws.

## Which weapon

One step says which weapon a character holds and how it is drawn
(`gamecraft-render/src/held_item.rs`); the first person, the third person, the separable parts,
the top round, the muzzle and the window's clip fit and held view all go through it. Since
2026-12-03:

- A character with its own `launcher` or `weapons` draws as it always did: the first model
  mounted on its own model, or the model of the slot in its hands (*Carried in slots*).
- Else a character with weapon slots (`inventory.md`, *Weapons*) holds the item in the slot its
  container's `held` names: the item's own `model` component (its asset, its scale and what is
  mounted on it) with the item's `launcher` (its separable parts and top round). For the
  pictures alone it is mounted first on the holder's model at the socket `hand_r` (the base
  body's right hand), so it is held on the eye's frame in the first person and shown on the
  hand in the third exactly as the same weapon mounted on a `launcher` character's hand is.
  The item stays stowed in the world: nothing reaches the simulation, the document or the state
  hash, and every other stowed item stays undrawn. The holders are found through the items in
  slots and the containers that list them, by id: no walk of the world per sync.
- `held: null`, an empty slot, an item without a visible model, or a holder without a model
  (a capsule) hold nothing that is drawn.
- Over a switch the hands hold what `held` names: the simulation moves it when the switch
  ends, so the item put away stays in the hands, unlowered, until then.

## Carried in slots

A character carries either a `launcher` or a `weapons` component: 1 to 8 named slots, each
with its own launcher (the `launcher` component's fields), an optional `model` asset and the
sockets of the character's model it is held at (`held_socket`) and stowed on (`stowed_socket`),
plus `active`, the slot in the hands as the document stands (0). A slot's `switch_s` (above 0,
at most 60; **0.8 s by default, an estimate** to be matched by a play test) is how long drawing
it takes; the slot drawn gives the number, so a sidearm is drawn faster than a rifle.

**The slot in the hands acts.** Wherever the simulation reads a character's launcher (its
shots, its magazine and reload, its fire mode and zero, `query.aim` and the flight of a shot),
a character with `weapons` uses the launcher of the slot in its hands; a character with a plain
`launcher` behaves as it always did. **Each slot keeps its own state**: its rounds left, its
fire mode and its zero, so switching away and back keeps them, and a reload under way in a slot
put away is cancelled and starts again once that slot is drawn empty. The launcher's held parts
are the slot in the hands' too, and a switch draws the parts of the slot drawn, its selector
lever at that slot's fire mode (`clips.md`, *The parts of a carried weapon*).

**The switch** is an input: `sim.input`'s `weapon` (`"next"`, `"previous"`, a slot's name or its
index), a press spent on the tick that takes it, which puts the slot drawn in the hands at once
and starts the switch. For `switch_s` the character fires nothing (a command's `sim.fire` waits
too, saying how long); the tick the switch ends in is the first the weapon may fire. A `weapon`
event (`who`, `from`, `to`: the slots by name) says a switch, `{"event": "weapon", "to":
"sidearm"}` is a trigger's `when`, and the journal replays it. The actions `weapon_switch`
(`KeyQ`), `weapon_previous` and `weapon_slot_1` to `weapon_slot_8` (the number keys) deliver it
from the window (`controls.md`, *Carried weapons*).

**State, hashed only when used.** The slot in the hands is the simulation's word, kept and
hashed only for a character with `weapons` and only from the moment a switch moves it off the
document's `active`; a switch under way is state from its first tick, and what each slot keeps
(rounds, trigger, zero) is state from its first shot or press. Every world without a switch
keeps its hashes, and a character back on its document's slot with nothing fired hashes as one
that never switched. The document is not changed by a switch: a command that sets `active`
while the world plays is followed again (nothing is kept from then on).

**The picture.** The window and `view.render` draw the selected slot's model in the hands and
the other slots' models at their `stowed_socket`, if declared. A slot's `attachments` (the
`attachments` of a model component, since 2026-12-04) are drawn on its model, by the one code
path an entity's own mounts go through: an optic on the rifle's rail is the rifle's sight (the
red dot is looked through), what it hides of the rifle is hidden, and the hold, the sight, the
muzzle, the held frame and the picture are those of the same weapon mounted on a plain
`launcher` character, number for number and pixel for pixel; a telescopic optic is looked
through as *Magnification* says, its model the one left out of the first person (through one
that magnifies, the whole held model of the viewer), each drawn into a point at the eye. A
slot without a model holds what
the character's own model mounts at its `held_socket` (else `hand_r`), as a `launcher`
character's weapon is held, and draws nothing when nothing is mounted there. A slot held
without a `held_socket` is at `hand_r`. In first person the selected model uses its own hold,
sight and muzzle, including for the reticle, muzzle flash and own tracers; in third person it
follows its `held_socket`, and on a body with the canonical skeleton the weapon pose (the
right hand on its grip) is the selected slot's, following the switch.
During a switch the outgoing model lowers, then the incoming model rises, using authored
`holster` and `draw` clips when present. The outgoing parts stay visible for the first half,
then the incoming parts take over. Lowered over a switch the weapon in the hands drops
`LOWER_M` about its own origin, its muzzle coming down `LOWER_DEG`, in the first person as in
the third (`Held::switching`): out of the view at the half of the switch and in it until well
on, so the clips are seen. Only a vault's lowering turns it about the end of its stock
(`LOWER_PIVOT_M`), which is the first person's alone (`decisions.md`, 2026-12-04). Plain
launchers and mounted attachments keep their existing picture. The window's sound of a shot
takes the launcher and model of the slot in the hands.

## Open

- The held item of a character with weapon slots is not lowered over a switch, nor does it
  play `holster` and `draw` clips: the renderer is told no switch progress for it (the
  simulation's `KitSwitch` is not handed over yet). The item put away is held until `held`
  moves. ~~Its `held_view` cannot be declared (an item's `model` has no such field)~~: since
  2026-12-31 it is the item's own, `item.held_view` (*Held view*). The socket is the fixed
  `hand_r`.

- A held view's readouts are bitmap fonts of the pack; text of the engine's own waits for the
  versatile engine track's text drawing. `grid` as a raised view's readout waits for a way to
  name the sheet a card refers to (the map screen writes the reference itself, `map.md`).
- ~~A visible lean or pose of the arms: the weapon is placed by the eye, the look and (lying)
  the height of its sight, nothing else.~~ The body takes the pose of the weapon since
  2026-12-04 (*The body in the first person*). A lean of the torso with the look is not there.
- ~~`view.render` does not keep the weapon out of a wall: a picture has no solids index. The
  window does.~~ While a simulation runs it does, since 2026-12-23 (*Out of the walls and off
  the ground*, *A picture*).
- A pack's model whose muzzle is not known (no `muzzle` socket, no measured bounds) is not
  kept out of anything: the window casts to no reach.
  only.
- ~~**A cheek weld**: the eye relief a real hold declares (5 to 10 cm) is cut by the 10 cm near
  plane of a view through the eyes until VisionCraft's depth buffer is reversed-Z.~~ Done
  2026-12-01: the near plane is 1 cm and the picture of a rifle at a cheek weld shows its
  receiver whole (`decisions.md`, 2026-11-30 and 2026-12-01).
- **The held view's sight line** (found 2026-12-04, request 60): a weapon whose file declares
  no `hold.sight` is aimed by the held view on the default line, 7 cm over its origin; the
  view does not fall back to `socket_sight` as the third person's pose does. No weapon of
  the game that asked for it declares one, and for a rifle the default line runs through the
  receiver: the
  weapon rides high and the hand on the grip is between the eye and the aim point. Lying, the
  same weapon rests 11 cm higher than on its own sight (2026-12-08): its port is drawn 9 cm
  over the one the simulation has, level with the bore (`decisions.md`, *A carried weapon's
  frame follows the stance*). A pack declares `hold.sight` (the example weapon's tests do); a
  fallback to `socket_sight` in the held view would move every held view of such a weapon and
  change `render-held-*.png`, so it is a decision to take, not a fix to slip in.
- **The support hand beside the rear sight**: with the example weapon the hand on
  `socket_handguard` shows its knuckles 4 degrees right of and 2 to 5 degrees under the aim
  point (152 body and 925 gear pixels within 64 px of it, none within 32). The hand takes the
  socket's rotation, which is the weapon file's to place (the wrist straight along the
  forearm there, the fingers over the handguard).
- **Prone on a slope ahead of the body**: the simulation lays a lying body level and does
  not turn it with the ground under it (`foot_ik` does nothing for a prone body), so on ground
  that rises ahead the support elbow rests on ground higher than the line from the shoulder
  to the hand, 2–4 cm under the ground of its own place on a 20-degree slope (the plane the
  host hands over stands a picture behind the elbow), and the forearm rises with it over the
  middle of the picture (at the hip over the sight too; the window round the sight stays
  free). Not the arm's to mend (*Prone in the first person*, 2026-12-27): a lying body that
  turned with its ground would.
- **A look 40 degrees down, lying**: the view is turned to the ground at the shooter's own
  side, and a shoulder at the eye's height is over the middle of the picture, as a person's
  is who looks at their feet (the sight and the window round it stay free; the torso and what
  it wears 0.16 % of the picture since the upper body is left out; the forearm rises to the
  hand from under it since the elbow rests inwards). Said, not mended.
- **Lying flat, the forearm rises 10 degrees only** (`aimed, level, flat`): the body lies
  with no look down, the elbow rests on the ground beside it level with the wrist, and 0.47 %
  of the picture is arm over the wrist. The hand is on its handguard and no bare end is seen
  (`fp-prone-aimed-level-flat-id.png`). A named exception of the measure
  (`ARM_OVER_WRIST_MOST`), not mended.
- **A look down at the hip** (`fp-look-down.png`, 2026-12-04): the still after the merge of the
  weapon states differs from the one before by a few pixels of the body and the gear (63 % of
  the pixels, by their edges), while the hip and the aimed stills at level are byte-identical
  and the pose and the weapon's frame for that view are the same to five decimals. What moves
  in the picture was not found: it is in the picture, not in the pose.
- ~~The eye relief per optic: a stated constant until a pack needs an optic with its own. The
  field of view per optic is the focus's `focus_zoom` (2026-12-01, *Focus*); a true
  magnification (a picture seen through the optic at a narrower field than the eye's view
  around it, a tube with a view of its own) is not built: the focus narrows the whole view.~~
  Done 2026-12-04: the eye relief is the hold's per weapon, an optic's reticle may declare its
  own (*An aperture sight*), and a lens magnifies the aimed view (*Magnification*).
- A telescopic sight's eyepiece is a flat disc at one eye relief: the lens's distortion, a
  depth of field and the parallax of a reticle image are not drawn; the edge of the eyecup
  is black (*Magnification*).
- A magnified sight leaves the viewer's own weapon, hands and body out of its picture
  entirely (2026-12-08): a faint, defocused silhouette of the weapon in their place, as data
  on the optic (off by default), is not built.
- Several things mounted on one character's model are all drawn on the one held frame: a
  sidearm beside a rifle needs a second hold (a name in the declaration) when a pack has both.
