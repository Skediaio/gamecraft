//! The room behind a pane with an `interior` ([`gamecraft_world::Interior`]): the atlas that
//! VisionCraft's interior surface ([`visioncraft_render::Surface::Interior`]) reads, made by
//! the engine as data from the room's seed. There is no image file: the same seed is the same
//! atlas on every platform, and a world needs nothing but the number.
//!
//! **The atlas** is 3 by 2 cells, where [`visioncraft_render::interior`] puts them: the
//! ceiling, the back wall and the floor in the top row, the left and the right wall under them,
//! and a spare cell no ray meets (black). Each cell is one face of the room's box, drawn as the
//! pane's own frame shows it ([`visioncraft_render::interior::Face::cell`]).
//!
//! **The room** is what a lit one looks like: walls of a paint chosen by the seed, a wooden or
//! a tiled floor, a white ceiling with a lamp in its middle, a skirting board and one thing
//! against the back wall (a painting, a doorway, shelves or nothing), each face lit by the lamp
//! with the square of its distance. A dark room (about a third of the seeds) has its lamp off:
//! a faint cool light, a room at dusk without its own. A texel is a share of the glow's own
//! light: white (1) is the plain pane, a cream wall about 0.4, a dark room 0.05.
//!
//! **Rooms are [`ROOMS`] in number**: the seed names one of them ([`slot`]), so seeds that
//! differ by a multiple of [`ROOMS`] show the same room and what a world can ask a renderer to
//! upload is bounded. The atlas is GPU-free data; uploading it is `renderer.rs`'s job.

use gamecraft_math::Rng;
use visioncraft_render::interior::{COLS, Face, ROWS};

/// How many rooms there are: a seed names one of them ([`slot`]).
pub const ROOMS: u64 = 64;

/// Texels along a side of one cell of the atlas.
pub const CELL: u32 = 64;

/// The room in nominal metres, for its light: as wide and high as a 1.2 by 1.5 m pane and the
/// default depth deep. The atlas is the seed's alone, whatever the pane's true size.
const W: f64 = 1.0;
const H: f64 = 1.25;
const D: f64 = 4.0;

/// Where the lamp hangs: the middle of the ceiling.
const LAMP: [f64; 3] = [W / 2.0, H, D / 2.0];
/// The lamp's reach in metres: a point that far from it gets half the lamp's light.
const LAMP_REACH_M: f64 = 1.5;
/// The lamp's disc on the ceiling: its light, white-hot (over 1 clamps to white).
const LAMP_DISC_M: f64 = 0.09;
const LAMP_WHITE: [f64; 3] = [1.3, 1.2, 1.1];
/// The lamp's own colour, warm white.
const LAMP_COLOR: [f64; 3] = [1.0, 0.93, 0.8];
/// The light of a room with its lamp off: a faint cool ambient, a share of the glow's light.
const DARK_AMBIENT: [f64; 3] = [0.02, 0.025, 0.04];
/// The two trims a room has: white, or dark wood against a pale wall.
const TRIM_WHITE: [f64; 3] = [0.9, 0.9, 0.88];
const TRIM_WOOD: [f64; 3] = [0.25, 0.16, 0.09];

/// Which room a seed names: `seed` modulo [`ROOMS`].
pub fn slot(seed: u64) -> usize {
    (seed % ROOMS) as usize
}

/// An RGBA8 image, rows top to bottom, as [`visioncraft_render::TextureDesc`] takes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Atlas {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[cfg(test)]
impl Atlas {
    /// The linear share of the glow's light at the texel (`col`, `row`) of the cell of `face`,
    /// as the shader reads it (sRGB decoded); `None` outside the atlas.
    pub fn light_at(&self, face: Face, col: u32, row: u32) -> Option<[f64; 3]> {
        let [c, r] = face.cell();
        let (x, y) = (c * CELL + col, r * CELL + row);
        if x >= self.width || y >= self.height {
            return None;
        }
        let i = (y * self.width + x) as usize * 4;
        let [r, g, b]: [u8; 3] = self.rgba.get(i..i + 3)?.try_into().ok()?;
        Some([decode(r), decode(g), decode(b)])
    }
}

/// The atlas of the room `seed` names ([`slot`]): made from the room's number, not the seed's,
/// so seeds a multiple of [`ROOMS`] apart are the same room whatever order a host first draws
/// them in.
pub fn atlas(seed: u64) -> Atlas {
    Atlas::of(&Room::of(slot(seed) as u64))
}

impl Atlas {
    fn of(room: &Room) -> Atlas {
        let width = COLS * CELL;
        let height = ROWS * CELL;
        let mut rgba = Vec::with_capacity((width * height * 4) as usize);
        for row in 0..height {
            for col in 0..width {
                let cell = [col / CELL, row / CELL];
                let u = (f64::from(col % CELL) + 0.5) / f64::from(CELL);
                let v = (f64::from(row % CELL) + 0.5) / f64::from(CELL);
                // The spare cell is met by no ray: black.
                let light = Face::ALL
                    .into_iter()
                    .find(|f| f.cell() == cell)
                    .map_or([0.0; 3], |face| room.texel(face, u, v));
                rgba.extend(light.map(encode));
                rgba.push(255);
            }
        }
        Atlas {
            width,
            height,
            rgba,
        }
    }
}

/// The paints a wall can have (linear reflectance).
const PAINTS: [[f64; 3]; 10] = [
    [0.86, 0.8, 0.66],  // cream
    [0.9, 0.88, 0.82],  // warm white
    [0.78, 0.62, 0.36], // ochre
    [0.62, 0.74, 0.58], // pale green
    [0.58, 0.68, 0.78], // pale blue
    [0.8, 0.62, 0.6],   // rose
    [0.7, 0.45, 0.32],  // terracotta
    [0.62, 0.62, 0.62], // grey
    [0.66, 0.62, 0.76], // lavender
    [0.7, 0.82, 0.74],  // mint
];

/// The woods a floor can have.
const WOODS: [[f64; 3]; 3] = [[0.45, 0.3, 0.17], [0.36, 0.24, 0.13], [0.55, 0.42, 0.28]];

#[derive(Clone, Copy)]
enum Floor {
    Wood([f64; 3]),
    Tile([f64; 3]),
}

#[derive(Clone, Copy)]
enum Back {
    Bare,
    Painting {
        sky: [f64; 3],
        ground: [f64; 3],
    },
    Doorway {
        lit: bool,
    },
    /// A bookcase: its wood, and the seed of the colours of its books.
    Shelves {
        wood: [f64; 3],
        books_seed: u64,
    },
}

/// One room: what its faces are made of, and its light.
#[derive(Clone, Copy)]
struct Room {
    lit: bool,
    /// The lamp's share, 0.7 to 1.
    lamp: f64,
    /// The ambient share, 0.12 to 0.25.
    ambient: f64,
    wall: [f64; 3],
    floor: Floor,
    ceiling: [f64; 3],
    trim: [f64; 3],
    back: Back,
    /// A painting on one of the side walls: the wall, and the picture's two colours.
    side: Option<(Face, [f64; 3], [f64; 3])>,
}

impl Room {
    /// The room of a seed: every choice its own stream ([`Rng::fork`]), so that adding a draw
    /// to one never moves another's.
    fn of(seed: u64) -> Room {
        let base = Rng::new(seed);
        let mut light = base.fork(1);
        let lit = light.unit() < 0.68;
        let lamp = light.range(0.7, 1.0);
        let ambient = light.range(0.12, 0.25);
        let mut paint = base.fork(2);
        let wall = PAINTS
            .get(paint.below(PAINTS.len() as u64) as usize)
            .copied()
            .unwrap_or([0.8, 0.8, 0.8])
            .map(|c| (c + paint.range(-0.06, 0.06)).clamp(0.05, 0.95));
        // The ceiling is white, a tenth of the wall's paint in it.
        let ceiling = [
            (0.9 + wall[0] * 0.1).clamp(0.0, 0.95),
            (0.9 + wall[1] * 0.1).clamp(0.0, 0.95),
            (0.88 + wall[2] * 0.1).clamp(0.0, 0.95),
        ];
        let mut ground = base.fork(3);
        let floor = if ground.unit() < 0.75 {
            Floor::Wood(
                WOODS
                    .get(ground.below(WOODS.len() as u64) as usize)
                    .copied()
                    .unwrap_or([0.4, 0.28, 0.16]),
            )
        } else {
            Floor::Tile([
                ground.range(0.6, 0.78),
                ground.range(0.58, 0.74),
                ground.range(0.52, 0.68),
            ])
        };
        let mut back = base.fork(4);
        let back = match back.below(4) {
            0 => Back::Bare,
            1 => Back::Painting {
                sky: muted(&mut back, 0.45, 0.85),
                ground: muted(&mut back, 0.12, 0.4),
            },
            2 => Back::Doorway {
                lit: back.unit() < 0.6,
            },
            _ => Back::Shelves {
                wood: [0.3, 0.19, 0.1],
                books_seed: back.next_u64(),
            },
        };
        let mut side = base.fork(5);
        let side = if side.unit() < 0.45 {
            let on = if side.unit() < 0.5 {
                Face::Left
            } else {
                Face::Right
            };
            Some((on, muted(&mut side, 0.4, 0.8), muted(&mut side, 0.1, 0.35)))
        } else {
            None
        };
        // A pale wall gets dark wood round it, a coloured one white.
        let pale = wall.iter().sum::<f64>() / 3.0 > 0.72;
        Room {
            lit,
            lamp,
            ambient,
            wall,
            floor,
            ceiling,
            trim: if pale { TRIM_WOOD } else { TRIM_WHITE },
            back,
            side,
        }
    }

    /// The share of the glow's light at (`u`, `v`) of the cell of `face` (each 0..1, `v` down
    /// the image as the atlas shows it).
    fn texel(&self, face: Face, u: f64, v: f64) -> [f64; 3] {
        let p = position(face, u, v);
        let [x, y, z] = p;
        // The lamp itself: a disc on the ceiling, the brightest thing in a lit room.
        if self.lit && face == Face::Ceiling {
            let (dx, dz) = (x - LAMP[0], z - LAMP[2]);
            if (dx * dx + dz * dz).sqrt() < LAMP_DISC_M {
                return LAMP_WHITE;
            }
        }
        let albedo = match face {
            Face::Ceiling => self.ceiling,
            Face::Floor => self.floor_albedo(x, z),
            Face::Back => self.back_albedo(x, y),
            Face::Left | Face::Right => self.side_albedo(face, y, z),
        };
        let light = self.light(p);
        [
            albedo[0] * light[0],
            albedo[1] * light[1],
            albedo[2] * light[2],
        ]
    }

    /// The light falling on the room point `p`: the lamp's, with the square of its distance,
    /// and an ambient share; with the lamp off, the faint cool light of a dark room.
    fn light(&self, p: [f64; 3]) -> [f64; 3] {
        if !self.lit {
            return DARK_AMBIENT;
        }
        let d2 = (p[0] - LAMP[0]).powi(2) + (p[1] - LAMP[1]).powi(2) + (p[2] - LAMP[2]).powi(2);
        let lamp = self.lamp * LAMP_REACH_M * LAMP_REACH_M / (LAMP_REACH_M * LAMP_REACH_M + d2);
        let a = self.ambient;
        [
            a + lamp * LAMP_COLOR[0],
            a + lamp * LAMP_COLOR[1],
            a + lamp * LAMP_COLOR[2],
        ]
    }

    fn floor_albedo(&self, x: f64, z: f64) -> [f64; 3] {
        match self.floor {
            Floor::Wood(wood) => {
                const BOARD_M: f64 = 0.08;
                const GAP_M: f64 = 0.004;
                // Boards run from the pane to the back wall (along z), each a little lighter
                // or darker, with a dark gap between two.
                let board = (x / BOARD_M).floor();
                if x - board * BOARD_M < GAP_M {
                    return wood.map(|c| c * 0.55);
                }
                let shade = 1.0 + 0.08 * ((board as i64 * 7 % 3) - 1) as f64;
                wood.map(|c| c * shade)
            }
            Floor::Tile(tile) => {
                const TILE_M: f64 = 0.25;
                const GROUT_M: f64 = 0.012;
                if x % TILE_M < GROUT_M || z % TILE_M < GROUT_M {
                    tile.map(|c| c * 0.7)
                } else {
                    tile
                }
            }
        }
    }

    /// The back wall at (`x`, `y`): its paint, its skirting board and what stands against it.
    fn back_albedo(&self, x: f64, y: f64) -> [f64; 3] {
        let (fx, fy) = (x / W, y / H);
        if fy < 0.08 {
            return self.trim;
        }
        match self.back {
            Back::Bare => self.wall,
            Back::Painting { sky, ground } => {
                if (0.3..=0.7).contains(&fx) && (0.42..=0.8).contains(&fy) {
                    // The frame is a band of trim round the picture.
                    if fx < 0.325 || fx > 0.675 || fy < 0.445 || fy > 0.775 {
                        self.trim
                    } else if fy > 0.6 {
                        sky
                    } else {
                        ground
                    }
                } else {
                    self.wall
                }
            }
            Back::Doorway { lit } => {
                if (0.08..=0.36).contains(&fx) && fy <= 0.8 {
                    if fx < 0.1 || fx > 0.34 || fy > 0.78 {
                        self.trim
                    } else if lit {
                        [0.92, 0.86, 0.7]
                    } else {
                        [0.03, 0.03, 0.035]
                    }
                } else {
                    self.wall
                }
            }
            Back::Shelves { wood, books_seed } => {
                if (0.56..=0.94).contains(&fx) && fy <= 0.78 {
                    if fx < 0.575 || fx > 0.925 || fy > 0.765 {
                        self.trim
                    } else {
                        // Four shelves; between them the books, in stripes of one width.
                        const SHELF: f64 = 0.19;
                        let band = (fy / SHELF).floor();
                        if fy - band * SHELF > SHELF - 0.025 || band >= 4.0 {
                            return wood;
                        }
                        let stripe = ((fx - 0.575) / 0.035).floor();
                        let mut rng = Rng::new(books_seed).fork((band * 64.0 + stripe) as u64);
                        if rng.unit() < 0.12 {
                            wood
                        } else {
                            muted(&mut rng, 0.15, 0.7).map(|c| c * 0.85)
                        }
                    }
                } else {
                    self.wall
                }
            }
        }
    }

    /// A side wall at (`y`, `z`): its paint, its skirting board and, where it has one, its
    /// painting, between 0.3 and 0.9 m from the pane: the stretch of a side wall a viewer
    /// beside the window sees.
    fn side_albedo(&self, face: Face, y: f64, z: f64) -> [f64; 3] {
        let fy = y / H;
        if fy < 0.08 {
            return self.trim;
        }
        match self.side {
            Some((on, sky, ground))
                if on == face && (0.3..=0.9).contains(&z) && (0.35..=0.72).contains(&fy) =>
            {
                if z < 0.33 || z > 0.87 || fy < 0.375 || fy > 0.695 {
                    self.trim
                } else if fy > 0.53 {
                    sky
                } else {
                    ground
                }
            }
            _ => self.wall,
        }
    }
}

/// A room point of the face's cell at (`u`, `v`): `x` from the west wall, `y` from the floor,
/// `z` from the pane to the back wall, in nominal metres, as [`visioncraft_render::interior`]
/// lays the faces out.
fn position(face: Face, u: f64, v: f64) -> [f64; 3] {
    match face {
        Face::Back => [u * W, (1.0 - v) * H, D],
        Face::Floor => [u * W, 0.0, (1.0 - v) * D],
        Face::Ceiling => [u * W, H, (1.0 - v) * D],
        Face::Left => [0.0, (1.0 - v) * H, u * D],
        Face::Right => [W, (1.0 - v) * H, (1.0 - u) * D],
    }
}

/// A muted colour of a picture or a book: each channel between `lo` and `hi`.
fn muted(rng: &mut Rng, lo: f64, hi: f64) -> [f64; 3] {
    [rng.range(lo, hi), rng.range(lo, hi), rng.range(lo, hi)]
}

/// Encodes a linear share of light as an sRGB byte: 0 to 1, above white, and a number that is
/// not one black.
fn encode(l: f64) -> u8 {
    let l = if l.is_finite() {
        l.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let s = if l <= 0.003_130_8 {
        12.92 * l
    } else {
        1.055 * l.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0).round().clamp(0.0, 255.0) as u8
}

/// Decodes an sRGB byte to its linear share, as the renderer reads the atlas.
#[cfg(test)]
fn decode(b: u8) -> f64 {
    let s = f64::from(b) / 255.0;
    if s <= 0.040_45 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use visioncraft_render::interior::SPARE_CELL;

    /// A lit room of known makes: cream walls, a light oak floor, dark trim (as a pale wall
    /// gets), nothing against the back wall; and the same room with its lamp off.
    fn known(lit: bool) -> Room {
        Room {
            lit,
            lamp: 0.9,
            ambient: 0.15,
            wall: [0.86, 0.8, 0.66],
            floor: Floor::Wood([0.55, 0.42, 0.28]),
            ceiling: [0.9, 0.88, 0.86],
            trim: TRIM_WOOD,
            back: Back::Bare,
            side: None,
        }
    }

    /// The mean sRGB byte of a face's cell.
    fn cell_mean(a: &Atlas, face: Face) -> f64 {
        let mut sum = 0.0;
        for row in 0..CELL {
            for col in 0..CELL {
                for l in a.light_at(face, col, row).unwrap() {
                    sum += f64::from(encode(l));
                }
            }
        }
        sum / f64::from(CELL * CELL * 3)
    }

    /// The mean sRGB byte of a room: its five faces.
    fn room_mean(a: &Atlas) -> f64 {
        Face::ALL.iter().map(|f| cell_mean(a, *f)).sum::<f64>() / 5.0
    }

    /// The mean sRGB byte of the atlas at (`u`, `v`) of a face's cell.
    fn byte_at(a: &Atlas, face: Face, u: f64, v: f64) -> u8 {
        let col = ((u * f64::from(CELL)).floor() as u32).min(CELL - 1);
        let row = ((v * f64::from(CELL)).floor() as u32).min(CELL - 1);
        let [r, g, b] = a.light_at(face, col, row).unwrap();
        encode((r + g + b) / 3.0)
    }

    fn is_lit(seed: u64) -> bool {
        cell_mean(&atlas(seed), Face::Back) > 60.0
    }

    #[test]
    fn the_atlas_is_visioncraft_s_layout() {
        let a = atlas(7);
        assert_eq!(a.width, COLS * CELL);
        assert_eq!(a.height, ROWS * CELL);
        assert_eq!(a.rgba.len(), (a.width * a.height * 4) as usize);
        let px = a.rgba.as_chunks::<4>().0;
        assert!(px.iter().all(|p| p[3] == 255));
        // The spare cell is met by no ray: black. Every face has its own cell.
        let [c, r] = SPARE_CELL;
        for y in r * CELL..(r + 1) * CELL {
            for x in c * CELL..(c + 1) * CELL {
                let p = px.get((y * a.width + x) as usize).unwrap();
                assert_eq!(&p[..3], &[0, 0, 0], "the spare cell at ({x}, {y})");
            }
        }
        for face in Face::ALL {
            assert!(a.light_at(face, 0, 0).is_some(), "{face:?}");
        }
        // Beyond the atlas: the last column and the last row.
        assert!(a.light_at(Face::Floor, CELL, 0).is_none());
        assert!(a.light_at(Face::Right, 0, CELL).is_none());
    }

    #[test]
    fn the_same_seed_is_the_same_atlas_and_no_two_rooms_are_alike() {
        assert_eq!(atlas(5), atlas(5));
        assert_ne!(atlas(2), atlas(9));
        let all: Vec<Atlas> = (0..ROOMS).map(atlas).collect();
        for (i, a) in all.iter().enumerate() {
            for (j, b) in all.iter().enumerate().skip(i + 1) {
                assert_ne!(a.rgba, b.rgba, "rooms {i} and {j} are alike");
            }
        }
        // The seed names one of the rooms: seeds a multiple of ROOMS apart are the same room.
        assert_eq!(slot(2), 2);
        assert_eq!(slot(2 + ROOMS), slot(2));
        assert_eq!(slot(u64::MAX) as u64, u64::MAX % ROOMS);
        assert_eq!(atlas(2 + ROOMS).rgba, atlas(2).rgba);
    }

    #[test]
    fn among_the_rooms_are_lit_ones_and_dark_ones() {
        let lit = (0..ROOMS).filter(|s| is_lit(*s)).count();
        assert!(lit >= 32, "{lit} lit rooms");
        assert!(lit as u64 + 6 <= ROOMS, "{lit} lit rooms: no dark ones");
        // The darkest back wall of a lit room is far over the lightest of a dark one.
        let lit_back = (0..ROOMS)
            .filter(|s| is_lit(*s))
            .map(|s| cell_mean(&atlas(s), Face::Back))
            .fold(f64::INFINITY, f64::min);
        let dark_back = (0..ROOMS)
            .filter(|s| !is_lit(*s))
            .map(|s| cell_mean(&atlas(s), Face::Back))
            .fold(0.0, f64::max);
        // (Measured: the lightest dark wall 38.7 of 255, the darkest lit one 114.5.)
        assert!(
            lit_back > 60.0 && dark_back < 45.0,
            "{lit_back} {dark_back}"
        );
    }

    #[test]
    fn a_lit_room_shows_its_walls_floor_and_lamp_and_a_dark_one_is_faint() {
        let a = Atlas::of(&known(true));
        // The lamp's disc is the brightest thing in the room: its centre is the lamp, white,
        // and the ceiling's corner is far from it.
        assert_eq!(byte_at(&a, Face::Ceiling, 0.5, 0.5), 255, "the lamp");
        let corner = byte_at(&a, Face::Ceiling, 0.03, 0.97);
        assert!(corner < 215, "the ceiling's corner {corner}");
        // The skirting board is not the wall: dark wood under a cream wall.
        let board = byte_at(&a, Face::Back, 0.8, 0.97);
        let wall = byte_at(&a, Face::Back, 0.8, 0.5);
        assert!(
            (i16::from(board) - i16::from(wall)).abs() > 12,
            "{board} {wall}"
        );
        // The floor is darker than the back wall: oak under a lamp that hangs high.
        assert!(
            cell_mean(&a, Face::Floor) < cell_mean(&a, Face::Back),
            "floor {} back {}",
            cell_mean(&a, Face::Floor),
            cell_mean(&a, Face::Back)
        );
        // The room is lit from its lamp: the back wall is brighter at the top than lower down.
        let top = byte_at(&a, Face::Back, 0.5, 0.12);
        let low = byte_at(&a, Face::Back, 0.5, 0.8);
        assert!(top > low, "{top} {low}");
        // Every side wall is the wall's paint, lit.
        for face in [Face::Left, Face::Right] {
            let [r, g, b] = a.light_at(face, CELL / 2, CELL / 2).unwrap();
            assert!(
                r > g && g > b,
                "{face:?} {r} {g} {b}: cream, and more red than blue"
            );
        }
        // The same room with its lamp off is faint and cool: blue over red, and dark (its
        // faces under 50 of 255: measured, the ceiling at 42 and the back wall at 39).
        let d = Atlas::of(&known(false));
        let [r, g, b] = d.light_at(Face::Back, CELL / 2, CELL / 2).unwrap();
        assert!(b > r && encode(b) < 50, "{r} {g} {b}");
        assert!(room_mean(&d) < 45.0, "{}", room_mean(&d));
        // Nothing of it is the lamp's disc.
        assert!(
            cell_mean(&d, Face::Ceiling) < 50.0,
            "{}",
            cell_mean(&d, Face::Ceiling)
        );
    }

    #[test]
    fn what_a_ray_meets_is_what_the_atlas_shows() {
        // VisionCraft's own cast and atlas coordinate, read back from the atlas: straight on
        // a ray meets the back wall at the fragment's own place; from the side, a side wall.
        let a = atlas(3);
        let size = [a.width, a.height];
        let straight = visioncraft_render::interior::cast([0.25, 0.75], [0.0, 0.0, 1.0]);
        assert_eq!(straight.face, Face::Back);
        let uv = visioncraft_render::interior::atlas_uv(&straight, size);
        let col = (uv[0] * a.width as f32).floor() as u32;
        let row = (uv[1] * a.height as f32).floor() as u32;
        let at = a.light_at(Face::Back, col % CELL, row % CELL).unwrap();
        let here = a.light_at(Face::Back, CELL / 4, 3 * CELL / 4).unwrap();
        let near = |p: [f64; 3], q: [f64; 3]| {
            (p[0] - q[0]).abs() < 0.05 && (p[1] - q[1]).abs() < 0.05 && (p[2] - q[2]).abs() < 0.05
        };
        assert!(near(at, here), "{at:?} {here:?}");
        let side = visioncraft_render::interior::cast([0.5, 0.5], [1.0, 0.0, 1.0]);
        assert_eq!(side.face, Face::Right);
        let uv = visioncraft_render::interior::atlas_uv(&side, size);
        // The right wall is the second column of the second row.
        assert!(
            uv[1] > 0.5 && uv[0] > 1.0 / 3.0 && uv[0] < 2.0 / 3.0,
            "the right wall's cell {uv:?}"
        );
    }

    #[test]
    fn encode_and_decode_are_s_rgb() {
        assert_eq!(encode(0.0), 0);
        assert_eq!(encode(1.0), 255);
        assert_eq!(encode(f64::NAN), 0, "not a number is black, never a panic");
        assert_eq!(encode(2.0), 255);
        for b in [0u8, 1, 16, 128, 254, 255] {
            assert_eq!(encode(decode(b)), b, "{b}");
        }
        // 0.2 linear is 0.48 sRGB: the byte 124.
        assert!((decode(124) - 0.2).abs() < 0.003);
    }
}
