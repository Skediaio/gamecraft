//! The pictures of the lying first person (`docs/design/held-weapon.md`, *Prone in the first
//! person*; the numbers without a picture are `tests/prone_forearm.rs`): a soldier of the
//! mannequin with the example weapon, lying, at the hip and through the sights; looking level,
//! 15 up, 10, 20 and 40 down; flat, half up and up on the elbows; leaning left and right;
//! crawling; on flat ground and up and down a slope of 20 degrees; with a long and a short
//! weapon; reloading. Every moment in id colours at 640x360, the support arm yellow beside the
//! body's magenta, the gear green and the weapon orange (`fp-prone-*-id.png`); the key moments
//! in their own colours at 1280x720 (`fp-prone-*.png`) and the same body from the side in the
//! third person (`side-prone-*.png`): all written to `out/proneforearm/` (or
//! `GAMECRAFT_OUT_DIR`). The id pictures say what share of the picture the support arm covers,
//! whether it is drawn over the sight or the muzzle, and the hands are checked against the
//! weapon. The tests skip without a GPU adapter and fail with `GAMECRAFT_REQUIRE_GPU=1`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods,
    clippy::type_complexity
)]
mod common;

use common::first_person::*;
use gamecraft_project::model::split_glb;
use gamecraft_project::textures::pack_glb;
use gamecraft_render::foot_ik::{ElbowGround, under_elbow};
use gamecraft_render::held::Held;
use gamecraft_render::rig::BodyMotion;
use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer};
use gamecraft_sim::stance::Posture;
use gamecraft_world::Component;
use gamecraft_world::{Character, EntityDraft, EntityId, Model, Terrain, TerrainSource, Weapons};
use glam::DVec3;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// The id colour of the support arm in the id pictures: yellow, beside the body's magenta,
/// the gear's green and the weapon's orange.
const ARM_ID: [f32; 3] = [1.0, 1.0, 0.0];
const BODY_ID: [f32; 3] = [1.0, 0.0, 1.0];
/// The hands and the gloves on them: pure blue, an id colour no sky has (the sky's blue is
/// light, with red in it: a third of its blue at least), so that they are neither the body's
/// magenta (the torso's skin) nor the gear's green (what the torso wears).
const HAND_ID: [f32; 3] = [0.0, 0.0, 1.0];
/// How to know the hands' blue in a picture: blue well over red and green (three times).
fn is_hand(r: i32, g: i32, b: i32) -> bool {
    b >= 60 && r * 3 <= b && g * 3 <= b
}
/// The slope of the slope moments, degrees.
const SLOPE_DEG: f64 = 20.0;
/// The upright share of prone's lowest notch (flat) and of its highest (up on the elbows).
const FLAT: f64 = 0.1;
const UP: f64 = 0.2;
/// The size of the id pictures: a quarter of the pixels of a still, the same measures.
const ID_SIZE: [u32; 2] = [640, 360];
/// The most of the picture the torso and what it wears may take, lying: a hundredth.
const TORSO_MOST: f32 = 0.01;
/// The most of the picture the support arm may take **above the wrist**: the forearm comes
/// from under the hand, never from over it (review 2: at 40 down it ended beside the
/// handguard as a bare point, 3.7–4.6 % of the picture over the wrist). A quarter of a
/// percent: the arm's breadth where it meets the hand.
const ARM_OVER_WRIST_MOST: f32 = 0.0025;
/// The moments that get a still in their own colours, and those that get one from the side.
const STILLS: [&str; 18] = [
    "aimed, level, 4 tenths down",
    "aimed, level, 5 tenths down",
    "aimed, level, 6 tenths down",
    "aimed, level",
    "aimed, 10 down",
    "aimed, 20 down",
    "aimed, 30 down",
    "aimed, 40 down",
    "aimed, 15 up",
    "hip, level",
    "hip, 10 down",
    "hip, 20 down",
    "hip, 30 down",
    "hip, 40 down",
    "aimed, level, flat",
    "aimed, level, slope down",
    "aimed, level, leaning left",
    "aimed, level, leaning right",
];
const SIDES: [&str; 4] = [
    "aimed, level",
    "aimed, 20 down",
    "hip, level",
    "aimed, level, flat",
];

fn out_dir() -> PathBuf {
    std::env::var_os("GAMECRAFT_OUT_DIR").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../out/proneforearm"),
        PathBuf::from,
    )
}

fn save(name: &str, p: &Picture) {
    let dir = out_dir();
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(
        &path,
        gamecraft_render::encode_png(&p.rgba, p.width, p.height).unwrap(),
    )
    .unwrap();
    println!("wrote {}", path.display());
}

/// The mannequin as an id picture has it, with the regions of the support arm (its upper arm,
/// forearm and hand) in [`ARM_ID`], beside the body's [`BODY_ID`].
fn body_with_arm_id() -> Vec<u8> {
    id_colours_of(
        &read("examples/characters/mannequin.glb"),
        BODY_ID,
        &[
            ("body_upperarm_l", ARM_ID),
            ("body_forearm_l", ARM_ID),
            ("body_hand_l", HAND_ID),
            ("body_upperarm_r", ARM_ID),
            ("body_forearm_r", ARM_ID),
            ("body_hand_r", HAND_ID),
        ],
    )
}

/// The example weapon stretched along its axis by `length`: every node under a parent scaled
/// in z, so the meshes and the sockets move with it.
fn weapon_of(length: f64) -> Vec<u8> {
    let bytes = weapon();
    if (length - 1.0).abs() < 1e-9 {
        return bytes;
    }
    let (text, bin) = split_glb(&bytes).unwrap();
    let mut doc: Value = serde_json::from_slice(text).unwrap();
    let roots = doc["scenes"][0]["nodes"].as_array().unwrap().clone();
    let node = doc["nodes"].as_array().unwrap().len();
    doc["nodes"].as_array_mut().unwrap().push(json!({
        "name": "length", "scale": [1.0, 1.0, length], "children": roots
    }));
    doc["scenes"][0]["nodes"] = json!([node]);
    pack_glb(&serde_json::to_vec(&doc).unwrap(), bin).unwrap()
}

/// One moment of the lying first person.
#[derive(Clone)]
struct Moment {
    name: String,
    aiming: bool,
    pitch_deg: f64,
    upright: f64,
    lean: f64,
    crawl: bool,
    slope_deg: f64,
    length: f64,
    reload: Option<f64>,
    /// The body holds no weapon: nothing is held, and the first person is still a lying
    /// body's, with its armour.
    unarmed: bool,
}

impl Moment {
    fn new(name: &str, aiming: bool, pitch_deg: f64) -> Moment {
        Moment {
            name: name.into(),
            aiming,
            pitch_deg,
            upright: UP,
            lean: 0.0,
            crawl: false,
            slope_deg: 0.0,
            length: 1.0,
            reload: None,
            unarmed: false,
        }
    }

    /// The moment's name as a file name has it.
    fn file(&self) -> String {
        self.name.replace(", ", "-").replace(' ', "-")
    }
}

/// The moments of the brief.
fn moments() -> Vec<Moment> {
    let mut out = Vec::new();
    for aiming in [false, true] {
        let how = if aiming { "aimed" } else { "hip" };
        for pitch in [15.0, 0.0, -10.0, -20.0, -25.0, -30.0, -35.0, -40.0] {
            let look = match pitch {
                p if p > 0.0 => format!("{p} up"),
                0.0 => "level".into(),
                p => format!("{} down", -p),
            };
            out.push(Moment::new(&format!("{how}, {look}"), aiming, pitch));
        }
    }
    // On the way down: the body a share of the way from the crouch to lying (0.4, 0.5 and
    // 0.6), round the share from which the first person leaves the upper body out
    // (`hold::LYING_HIDDEN_FROM`). The hidden set is one thing or another and changes
    // once, there: the pictures say whether a player sees it (the chest is then furthest
    // from the view and nothing of it is in the picture).
    let (crouch_low, prone_high) = (
        gamecraft_sim::stance::notch_upright(3),
        gamecraft_sim::stance::notch_upright(2),
    );
    for share in [0.4, 0.5, 0.6] {
        let mut m = Moment::new(
            &format!("aimed, level, {} tenths down", (share * 10.0) as u32),
            true,
            0.0,
        );
        m.upright = crouch_low - share * (crouch_low - prone_high);
        out.push(m);
    }
    let mut flat = Moment::new("aimed, level, flat", true, 0.0);
    flat.upright = FLAT;
    out.push(flat);
    let mut half = Moment::new("aimed, level, half up", true, 0.0);
    half.upright = 0.5 * (FLAT + UP);
    out.push(half);
    for (lean, side) in [(-1.0, "left"), (1.0, "right")] {
        let mut m = Moment::new(&format!("aimed, level, leaning {side}"), true, 0.0);
        m.lean = lean;
        out.push(m);
    }
    let mut crawl = Moment::new("aimed, level, crawling", true, 0.0);
    crawl.crawl = true;
    out.push(crawl);
    for (slope, way) in [(SLOPE_DEG, "up"), (-SLOPE_DEG, "down")] {
        let mut m = Moment::new(&format!("aimed, level, slope {way}"), true, 0.0);
        m.slope_deg = slope;
        out.push(m);
    }
    for (length, kind) in [(1.3, "long"), (0.7, "short")] {
        let mut m = Moment::new(&format!("aimed, level, {kind} weapon"), true, 0.0);
        m.length = length;
        out.push(m);
    }
    let mut reload = Moment::new("aimed, level, reloading", true, 0.0);
    reload.reload = Some(0.5);
    out.push(reload);
    out
}

/// The ground of the slope moments at world z: a plane through the origin that rises towards
/// -z by `slope_deg`.
fn ground(slope_deg: f64, z: f64) -> f64 {
    -z * slope_deg.to_radians().tan()
}

/// The normal of that plane, unit, pointing up.
fn normal(slope_deg: f64) -> [f64; 3] {
    let (s, c) = slope_deg.to_radians().sin_cos();
    [0.0, c, s]
}

/// A soldier lying at the origin facing -z, its feet where the simulation keeps them: a lying
/// body's head end is ahead, and its feet come off their own ground by the rise under the
/// head, less the eye's height and the eye's clearance (`gamecraft_sim::motion`).
struct Lying {
    world: gamecraft_world::World,
    hf: gamecraft_world::HeightField,
    id: EntityId,
    sockets: BTreeMap<String, BTreeMap<String, gamecraft_world::Socket>>,
    /// The entity's position.
    at: [f64; 3],
    /// What the body holds: `None` for a body without a weapon.
    holds: Option<Held>,
}

fn lying(m: &Moment, weapon: &[u8]) -> Lying {
    let character = Character::default();
    let slope = m.slope_deg;
    let source = if slope == 0.0 {
        TerrainSource::Flat { height_m: 0.0 }
    } else {
        let half = 32.0;
        let rise = half * slope.to_radians().tan();
        TerrainSource::Grid {
            cols: 2,
            rows: 2,
            heights: vec![rise, rise, -rise, -rise].into(),
        }
    };
    let terrain = Terrain {
        size_m: 64.0,
        cell_m: 1.0,
        source,
        ..Default::default()
    };
    let hf = terrain.build().unwrap();
    let mut world = gamecraft_world::World::new("prone", 1);
    world.terrain = Some(terrain);
    world.environment.time_of_day_h = 14.0;
    world.environment.wind_speed_mps = 0.0;
    world.environment.cloud_cover = 0.0;
    let (sockets, held) = measured(&[
        (BODY, &read("examples/characters/mannequin.glb")),
        (WEAPON, weapon),
    ]);
    world.set_model_sockets(sockets.clone());
    world.set_model_holds(held);
    // An unarmed body carries no weapon and holds nothing: there is no hold to report.
    let holds = (!m.unarmed).then(|| Held::settled(m.aiming).lying(1.0));
    let posture = Posture {
        upright: m.upright,
        ..Posture::default()
    };
    let reach = posture.reach(&character);
    let y = ground(slope, 0.0).max(ground(slope, -reach) - character.eye_height_m + 0.05);
    let at = [0.0, y, 0.0];
    let mut model = Model::of(BODY);
    model.wears = dressed();
    // An unarmed body carries no weapon: it has no `Weapons` at all, so nothing is held.
    let mut components = vec![
        Component::Character(Character {
            eye_height_m: 1.65,
            ..Character::default()
        }),
        Component::Model(model),
    ];
    if !m.unarmed {
        components.push(Component::Weapons(Weapons {
            slots: vec![slot()],
            active: 0,
        }));
    }
    let id = world
        .add_entity(EntityDraft {
            name: "Soldier".into(),
            position: at,
            components,
            ..EntityDraft::default()
        })
        .unwrap();
    Lying {
        world,
        hf,
        id,
        sockets,
        at,
        holds,
    }
}

impl Lying {
    /// The body as the host hands it over.
    fn motion(&self, m: &Moment) -> BodyMotion {
        BodyMotion {
            upright: m.upright as f32,
            lean: m.lean as f32,
            head_pitch_deg: m.pitch_deg as f32,
            reach_m: Posture {
                upright: m.upright,
                ..Posture::default()
            }
            .reach(&Character::default()) as f32,
            velocity: if m.crawl {
                [0.0, 0.0, -0.15 * Character::default().walk_speed_mps]
            } else {
                [0.0; 3]
            },
            aiming: m.aiming,
            ..BodyMotion::default()
        }
    }

    fn held(&self, m: &Moment) -> Option<Held> {
        self.holds.map(|held| held.reloading(m.reload))
    }

    /// The camera at the simulation's eye, looking `pitch_deg`.
    fn camera(&self, m: &Moment) -> Camera {
        let eye = Posture {
            upright: m.upright,
            lean: m.lean,
            ..Posture::default()
        }
        .eye(self.at, 0.0, &Character::default());
        let pitch = m.pitch_deg.to_radians();
        let ahead = DVec3::new(0.0, pitch.sin(), -pitch.cos());
        let eye = DVec3::from_array(eye);
        Camera {
            position: eye.to_array(),
            target: (eye + ahead * 10.0).to_array(),
            fov_y_deg: 70.0,
        }
    }

    /// From the soldier's left side, three and a half metres off, along its whole length.
    fn side(&self) -> Camera {
        let y = self.at[1];
        Camera {
            position: [-3.5, y + 0.5, -0.7],
            target: [0.0, y + 0.2, -0.7],
            fov_y_deg: 40.0,
        }
    }
}

fn request(camera: Camera, time_s: f64, size: [u32; 2]) -> PictureRequest {
    PictureRequest {
        width: size[0],
        height: size[1],
        camera,
        time_s,
        shadow_filter: None,
        exposure: None,
    }
}

/// The ground under the support elbow, as the window finds it ([`Game::elbow_ground`]): under
/// where the elbow stood in the pose before, one ray down, over the entity's place. Here the
/// ground is the terrain alone, as the world has nothing else in it.
fn elbow_ground(r: &WorldRenderer, s: &Lying, m: &Moment) -> BTreeMap<EntityId, ElbowGround> {
    let Some(at) = r.support_elbow(s.id) else {
        return BTreeMap::new();
    };
    under_elbow(at, gamecraft_sim::STEP_HEIGHT_M, s.at[1], |from, max_m| {
        // The terrain, a plane here: its height under the ray's foot, which the ray meets if
        // it is below where it starts and within its reach.
        let hit_y = ground(m.slope_deg, from[2]);
        if hit_y > from[1] || hit_y < from[1] - max_m {
            return None;
        }
        Some((from[1] - hit_y, normal(m.slope_deg)))
    })
    .map(|g| BTreeMap::from([(s.id, g)]))
    .unwrap_or_default()
}

/// The renderer as the window sets the first person up, the clock run until the clips have
/// faded in (1.2 s), then its picture. The ground under the support elbow is found under
/// where the pose before put it and handed over, as the window does each frame
/// ([`Game::elbow_ground`]): the picture poses the body with it.
fn through_the_eyes(r: &mut WorldRenderer, s: &Lying, m: &Moment, size: [u32; 2]) -> Picture {
    let camera = s.camera(m);
    r.set_followed_character(Some(s.id));
    r.set_hidden_character(Some(s.id));
    r.set_held(s.held(m));
    r.set_bodies(BTreeMap::from([(s.id, s.motion(m))]));
    sync(r, s);
    let mut t = 0.0;
    r.advance(camera, t).unwrap();
    for _ in 0..5 {
        t += 0.2;
        r.set_elbow_ground(elbow_ground(r, s, m));
        r.advance(camera, t).unwrap();
    }
    t += 0.2;
    r.set_elbow_ground(elbow_ground(r, s, m));
    r.render(&request(camera, t, size)).unwrap()
}

/// The same body from the side, in the third person.
fn from_the_side(r: &mut WorldRenderer, s: &Lying, m: &Moment) -> Picture {
    r.set_bodies(BTreeMap::from([(s.id, s.motion(m))]));
    sync(r, s);
    let camera = s.side();
    let mut t = 0.0;
    r.advance(camera, t).unwrap();
    for _ in 0..5 {
        t += 0.2;
        r.advance(camera, t).unwrap();
    }
    t += 0.2;
    r.render(&request(camera, t, [W, H])).unwrap()
}

/// The scene synchronised, and what the renderer said of it.
fn sync(r: &mut WorldRenderer, s: &Lying) {
    let problems = r.sync(&s.world, Some(&s.hf));
    let unsaid: Vec<String> = problems
        .iter()
        .filter(|p| !p.contains("no clip `prone_idle`") && !p.contains("no clip `crawl`"))
        .cloned()
        .collect();
    assert!(unsaid.is_empty(), "{unsaid:?}");
}

// ---------------------------------------------------------------------------------------------
// What the id pictures show.

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Arm,
    Hand,
    Body,
    Gear,
    Weapon,
    Other,
}

/// Which of the id colours a pixel shows, by its hue (`tests/common/first_person.rs`'s
/// `id_of`, with the arm's yellow first: red and green equal and well over blue). An id
/// colour is light of its own over black, so the pixel is the colour as the picture's tone
/// mapping has it: the arm's (70, 66, 0), the body's magenta and the weapon's orange with no
/// green worth a quarter, the gear's green with red and blue under it. The sky and the grass
/// have blue in them or red and green within a fifth of each other at a level over the arm's
/// dark yellow.
fn kind_of(px: [u8; 4]) -> Kind {
    let (r, g, b) = (i32::from(px[0]), i32::from(px[1]), i32::from(px[2]));
    let (hi, lo) = (r.max(g).max(b), r.min(g).min(b));
    if r >= 40 && g >= 40 && (r - g).abs() * 5 <= r.max(g) && b * 3 <= r.max(g) && hi < 110 {
        Kind::Arm
    } else if is_hand(r, g, b) {
        Kind::Hand
    } else if lo >= 25 && r * 5 >= g * 6 && b * 5 >= g * 6 && hi >= 60 {
        Kind::Body
    } else if g >= 55 && g * 5 >= r * 8 && g * 5 >= b * 6 {
        // The gear's green (38, 82, 25): green with red under five eighths of it, and
        // bright. Grass (64, 80, 32), (80, 96, 48) is green with red over seven tenths;
        // grass in the body's shadow (0, 16, 0) is dark.
        Kind::Gear
    } else if r >= 40 && r * 4 >= g * 5 && r >= 2 * b {
        Kind::Weapon
    } else {
        Kind::Other
    }
}

fn kind_index(k: Kind) -> Option<usize> {
    match k {
        Kind::Arm => Some(0),
        Kind::Hand => Some(1),
        Kind::Body => Some(2),
        Kind::Gear => Some(3),
        Kind::Weapon => Some(4),
        Kind::Other => None,
    }
}

/// How many kinds a pixel of an id picture can be ([`Kind::Other`] is none of them).
const KINDS: usize = 5;

/// How many pixels of the picture are of each kind ([`KINDS`]), and all (the last).
fn counted(p: &Picture) -> [usize; KINDS + 1] {
    let mut n = [0; KINDS + 1];
    for px in p.rgba.as_chunks::<4>().0 {
        if let Some(k) = kind_index(kind_of(*px)) {
            n[k] += 1;
        }
        n[KINDS] += 1;
    }
    n
}

/// How many pixels of each kind are in the square of half-width `half` round (`cx`, `cy`).
fn kinds_in(p: &Picture, cx: i64, cy: i64, half: i64) -> [usize; KINDS] {
    let (w, h) = (i64::from(p.width), i64::from(p.height));
    let mut n = [0; KINDS];
    for y in (cy - half).max(0)..=(cy + half).min(h - 1) {
        for x in (cx - half).max(0)..=(cx + half).min(w - 1) {
            let i = usize::try_from(y * w + x).unwrap() * 4;
            if let Some(k) = kind_index(kind_of(p.rgba[i..i + 4].try_into().unwrap())) {
                n[k] += 1;
            }
        }
    }
    n
}

/// Whether the arm fills most of the square of half-width 2 round a pixel of the picture.
fn arm_at(p: &Picture, x: i64, y: i64) -> bool {
    let k = kinds_in(p, x, y, 2);
    k[0] * 2 > k.iter().sum::<usize>()
}

/// Where a point of the world is drawn, in pixels.
fn pixel_of(camera: &Camera, at: [f64; 3], size: [u32; 2]) -> Option<(i64, i64)> {
    let ndc = camera.project(at, f64::from(size[0]) / f64::from(size[1]))?;
    Some((
        ((ndc[0] + 1.0) * 0.5 * f64::from(size[0])).round() as i64,
        ((1.0 - ndc[1]) * 0.5 * f64::from(size[1])).round() as i64,
    ))
}

/// What the id picture of a moment shows.
#[derive(Debug)]
struct Seen {
    name: String,
    /// The support arm's share of the picture, the body's with it, and the arm's pixels in
    /// the window round the sight (32 pixels of 1280, scaled).
    arm: f32,
    body: f32,
    /// The share of the picture of everything of the own body that is neither an arm nor a
    /// hand nor a glove: the torso's skin (the body's magenta) and what it wears (the gear's
    /// green, the carrier). Wanted: at most [`TORSO_MOST`] of it, nothing of it in front of
    /// the weapon while the view is level to 20 down.
    torso: f32,
    arm_window: usize,
    /// The arm is drawn over the sight / over the muzzle.
    arm_over: [bool; 2],
    /// How many rows of the picture above its middle the arm reaches away from the sides it
    /// comes in at ([`EDGE_PX`]): 0 none.
    rows_over: usize,
    /// The support arm's pixels above the wrist, as a share of the picture, and the wrist's
    /// and the elbow's row in the picture: the forearm comes from under the hand, or over it.
    arm_over_wrist: f32,
    wrist_elbow_rows: [i64; 2],
    /// The angle of the forearm over the horizon in the picture, degrees: the way from the
    /// elbow to the wrist. Positive, the forearm rises to the hand from under it.
    forearm_rise_deg: f64,
    hands: [f32; 2],
    reached: bool,
}

fn see(adapter: &Adapter, m: &Moment) -> Seen {
    let weapon = weapon_of(m.length);
    let s = lying(m, &weapon);
    let mut ids = adapter.renderer_ids();
    ids.provide_asset(BODY, body_with_arm_id());
    ids.provide_asset(GLOVES, id_colours(&gloves(), HAND_ID));
    let p = through_the_eyes(&mut ids, &s, m, ID_SIZE);
    save(&format!("fp-prone-{}-id.png", m.file()), &p);
    let held = ids
        .hold_of(s.id)
        .expect("the viewer's own pose is reported");
    let frame = ids
        .held_frame()
        .expect("the weapon was drawn on the held frame");
    let camera = s.camera(m);
    let (sx, sy) = sight_point(&ids, &s.world, &camera);
    let scale = f64::from(ID_SIZE[0]) / f64::from(W);
    let sight = (
        (sx as f64 * scale).round() as i64,
        (sy as f64 * scale).round() as i64,
    );
    let muzzle = frame.transform_point3(DVec3::from_array(s.sockets[WEAPON]["muzzle"].position));
    let muzzle = pixel_of(&camera, muzzle.to_array(), ID_SIZE);
    let n = counted(&p);
    let window = kinds_in(&p, sight.0, sight.1, (32.0 * scale).round() as i64);
    let rows_over = rows_over(&p);
    // The wrist and the elbow in the picture, and the arm above the wrist.
    let wrist_px = ids
        .support_wrist(s.id)
        .and_then(|at| pixel_of(&camera, at.to_array().map(f64::from), ID_SIZE));
    let elbow_px = ids
        .support_elbow(s.id)
        .and_then(|at| pixel_of(&camera, at.to_array().map(f64::from), ID_SIZE));
    let wrist_row = wrist_px.map_or(i64::MIN, |w| w.1);
    let elbow_row = elbow_px.map_or(i64::MIN, |w| w.1);
    // The forearm's rise in the picture: the angle of the way from the elbow to the wrist
    // over the horizon (the wrist's row is the smaller: it is drawn higher). From under the
    // hand is a rise; from beside it, none.
    let forearm_rise_deg = match (wrist_px, elbow_px) {
        (Some(w), Some(e)) => {
            let (across, up) = ((w.0 - e.0) as f64, (e.1 - w.1) as f64);
            up.atan2(across.abs()).to_degrees()
        }
        _ => f64::NAN,
    };
    let mut over_wrist = 0usize;
    if wrist_row > i64::MIN {
        let to = wrist_row.clamp(0, i64::from(p.height)) as usize;
        for y in 0..to {
            for x in 0..p.width as usize {
                let i = (y * p.width as usize + x) * 4;
                if kind_of(p.rgba[i..i + 4].try_into().unwrap()) == Kind::Arm {
                    over_wrist += 1;
                }
            }
        }
    }
    Seen {
        name: m.name.clone(),
        arm: n[0] as f32 / n[KINDS] as f32,
        body: (n[0] + n[1] + n[2] + n[3]) as f32 / n[KINDS] as f32,
        torso: (n[2] + n[3]) as f32 / n[KINDS] as f32,
        arm_window: window[0],
        arm_over: [
            arm_at(&p, sight.0, sight.1),
            muzzle.is_some_and(|(x, y)| arm_at(&p, x, y)),
        ],
        rows_over,
        arm_over_wrist: over_wrist as f32 / n[KINDS] as f32,
        wrist_elbow_rows: [wrist_row, elbow_row],
        forearm_rise_deg,
        hands: [held.report.right_miss_m, held.report.left_miss_m],
        reached: held.report.left_reached,
    }
}

/// A look this far down or steeper, degrees, is a look at the ground beside the shooter: the
/// middle of the picture is the ground there, and the arm at the eye's height is over it.
const STEEP_LOOK_DEG: f64 = 40.0;
/// The columns at each side of the picture where an arm coming in from a lower corner is
/// allowed to cross the middle line.
const EDGE_PX: usize = 8;

/// How many rows of `p` above its middle the arm reaches, away from [`EDGE_PX`] at each side:
/// an arm from the lower corner crosses the middle line where it enters the picture, and
/// nowhere else.
fn rows_over(p: &Picture) -> usize {
    let (w, h) = (p.width as usize, p.height as usize);
    let mut rows = 0;
    for y in 0..h / 2 {
        let mut any = false;
        for x in EDGE_PX..w - EDGE_PX {
            let px: [u8; 4] = p.rgba.as_chunks::<4>().0[y * w + x];
            if kind_of(px) == Kind::Arm {
                any = true;
            }
        }
        if any {
            rows = rows.max(h / 2 - y);
        }
    }
    rows
}

fn line(s: &Seen) -> String {
    format!(
        "{:<36} arm {:>5.2} % of the picture (the body {:>5.2} %, the torso and what it wears \
         {:>4.2} %), {:>3} of it in the sight's window, over the sight {}, over the muzzle {}, \
         {} rows over the middle, the arm over the wrist {:>4.2} % (wrist row {}, elbow row {}, \
         the forearm rises {:>5.1} deg) | hands {:.3} {:.3} {}",
        s.name,
        s.arm * 100.0,
        s.body * 100.0,
        s.torso * 100.0,
        s.arm_window,
        if s.arm_over[0] { "yes" } else { "no" },
        if s.arm_over[1] { "yes" } else { "no" },
        s.rows_over,
        s.arm_over_wrist * 100.0,
        s.wrist_elbow_rows[0],
        s.wrist_elbow_rows[1],
        s.forearm_rise_deg,
        s.hands[0],
        s.hands[1],
        if s.reached { "reached" } else { "short" },
    )
}

/// The most of the pixels of two stills round the change of the hidden set that may differ
/// strongly (a channel over 64): the set changes where nothing of the body is in the picture,
/// so the pictures are the same. A hundredth of a percent.
const POP_MOST: f32 = 0.0001;

/// The stills of the key moments in their own colours, and of a few from the side:
/// `fp-prone-*.png`, `side-prone-*.png`. The stills on the way down, round the share from
/// which the first person leaves the upper body out ([`gamecraft_render::hold::
/// LYING_HIDDEN_FROM`]), are compared: no pop a player sees.
#[test]
fn the_stills_of_lying_in_the_first_person() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    let mut way: Vec<(f64, Picture)> = Vec::new();
    for m in moments() {
        let weapon = weapon_of(m.length);
        let s = lying(&m, &weapon);
        if STILLS.contains(&m.name.as_str()) {
            let mut r = adapter.renderer();
            let p = through_the_eyes(&mut r, &s, &m, [W, H]);
            save(&format!("fp-prone-{}.png", m.file()), &p);
            if let Some(at) = m.name.find(" tenths down") {
                let tenths: f64 = m.name[..at]
                    .rsplit(' ')
                    .next()
                    .and_then(|t| t.parse().ok())
                    .unwrap_or(0.0);
                way.push((tenths, p));
            }
        }
        if SIDES.contains(&m.name.as_str()) {
            let mut r = adapter.renderer();
            let p = from_the_side(&mut r, &s, &m);
            save(&format!("side-prone-{}.png", m.file()), &p);
        }
    }
    // No pop: from one tenth to the next, round the share the set changes at, hardly a pixel
    // differs strongly.
    way.sort_by(|a, b| a.0.total_cmp(&b.0));
    for pair in way.windows(2) {
        let (a, b) = (&pair[0].1, &pair[1].1);
        let mut strong = 0usize;
        for (pa, pb) in a
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .zip(b.rgba.as_chunks::<4>().0)
        {
            let most = (0..3).map(|k| pa[k].abs_diff(pb[k])).max().unwrap_or(0);
            strong += usize::from(most > 64);
        }
        let share = strong as f32 / (a.width * a.height) as f32;
        println!(
            "from {} to {} tenths down: {:.3} % of the pixels differ strongly",
            pair[0].0,
            pair[1].0,
            share * 100.0
        );
        assert!(
            share <= POP_MOST,
            "from {} to {} tenths down: a pop, {:.3} % of the pixels differ strongly",
            pair[0].0,
            pair[1].0,
            share * 100.0
        );
    }
}

/// In the id pictures of every moment the support arm is out of the way of the sight and the
/// muzzle and of the window round the sight, and both hands are on the weapon.
#[test]
fn in_the_id_pictures_the_support_arm_is_out_of_the_way() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    let mut wrong = Vec::new();
    for m in moments() {
        let seen = see(&adapter, &m);
        println!("{}", line(&seen));
        // The moments on the way down are a share between two notches, a pose the simulation
        // passes through and never holds: the hands are checked in the notches alone; they are
        // there for the picture round the change of the hidden set.
        let on_the_way = m.name.contains("tenths down");
        if !on_the_way && (seen.hands[0] >= 0.02 || seen.hands[1] >= 0.02 || !seen.reached) {
            wrong.push(format!("{}: a hand is off the weapon", seen.name));
        }
        if seen.arm_over[0] {
            wrong.push(format!(
                "{}: the support arm is drawn over the sight",
                seen.name
            ));
        }
        if seen.arm_over[1] {
            wrong.push(format!(
                "{}: the support arm is drawn over the muzzle",
                seen.name
            ));
        }
        // The forearm from under the hand: the support arm's pixels above the wrist are the
        // arm's breadth where it meets the hand at most, whatever the look. One named
        // exception: lying flat (no look down there, so it is not this fault): the hand is on
        // the handguard and no bare end is seen in its picture, but the elbow rests on the
        // ground beside the body, level with the wrist, and the arm's breadth over the wrist
        // is 0.47 % of the picture (`fp-prone-aimed-level-flat-id.png`, review 2).
        if seen.arm_over_wrist > ARM_OVER_WRIST_MOST && m.upright != FLAT {
            wrong.push(format!(
                "{}: {:.2} % of the picture is the support arm above the wrist, the forearm from over the hand",
                seen.name,
                seen.arm_over_wrist * 100.0
            ));
        }
        // Nothing of the torso or what it wears in the picture: lying, the first person
        // leaves the upper body out with the head (`Skeleton::lying_hidden`), as the
        // renderer does, the arms from the shoulder on staying.
        if seen.torso > TORSO_MOST {
            wrong.push(format!(
                "{}: the torso or what it wears takes {:.2} % of the picture",
                seen.name,
                seen.torso * 100.0
            ));
        }
        // A slope that rises ahead of the body: the simulation lays a lying body level and
        // does not turn it with the ground, so the elbow rests on ground that stands higher
        // than the line from the shoulder to the hand, and the forearm rises with the slope
        // (`tests/prone_forearm.rs` says so too).
        if m.aiming && seen.arm_window > 0 {
            wrong.push(format!(
                "{}: the support arm is in the window round the sight",
                seen.name
            ));
        }
        // The arm stays under the middle of the picture while the view is level enough for
        // that middle to be the horizon (from `STEEP_LOOK_DEG` down the view is turned to the
        // ground at the shooter's own side, and a shoulder at the eye's height is over it, as
        // a person's is who looks at their feet: the sight and the window round it stay
        // free). Nor on a slope that rises ahead of the body: the simulation lays a lying
        // body level and does not turn it with the ground, so the elbow rests on ground that
        // stands higher than the line from the shoulder to the hand, and the forearm rises
        // with the slope (`tests/prone_forearm.rs` says so too).
        let steep = m.pitch_deg <= -STEEP_LOOK_DEG;
        if m.slope_deg <= 0.0 && !steep && seen.rows_over > 0 {
            wrong.push(format!(
                "{}: the support arm is drawn {} rows over the middle of the picture",
                seen.name, seen.rows_over
            ));
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

/// A body that lies **without a weapon** (or with it put away): nothing is held, so there is no
/// hold to say it lies, and the first person's own upper body must still be left out with the
/// head, by the body's lying and not by the hold. The armour's carrier stood before the eye
/// there (review 2). Id pictures, level and 20 down: the torso and what it wears at most
/// [`TORSO_MOST`] of the picture, as for a body with a weapon.
#[test]
fn a_body_lying_without_a_weapon_leaves_its_upper_body_out_too() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    let mut wrong = Vec::new();
    for (pitch, how) in [(0.0, "level"), (-20.0, "20 down")] {
        let mut m = Moment::new(&format!("unarmed, aimed, {how}"), true, pitch);
        m.unarmed = true;
        let s = lying(&m, &weapon_of(1.0));
        let mut ids = adapter.renderer_ids();
        ids.provide_asset(BODY, body_with_arm_id());
        ids.provide_asset(GLOVES, id_colours(&gloves(), HAND_ID));
        let p = through_the_eyes(&mut ids, &s, &m, ID_SIZE);
        save(&format!("fp-prone-{}-id.png", m.file()), &p);
        let mut r = adapter.renderer();
        let still = through_the_eyes(&mut r, &s, &m, [W, H]);
        save(&format!("fp-prone-{}.png", m.file()), &still);
        let n = counted(&p);
        let torso = (n[2] + n[3]) as f32 / n[KINDS] as f32;
        println!(
            "{:<36} the torso and what it wears {:>4.2} % of the picture",
            m.name,
            torso * 100.0
        );
        if torso > TORSO_MOST {
            wrong.push(format!(
                "{}: the torso or what it wears takes {:.2} % of the picture",
                m.name,
                torso * 100.0
            ));
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}
