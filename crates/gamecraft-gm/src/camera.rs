//! The game master's free camera: where the mode looks from. It flies over the map in the
//! plane of its heading (W and S, A and D, Shift to go faster), rises and descends (Q and E),
//! turns with the mouse, changes speed with the wheel, travels to a point on a double-click,
//! never collides and stays above the ground. Pure maths on the window's clock: nothing of it
//! reaches a simulation.

use gamecraft_math::{DVec3, Portable, deg_to_rad, rad_to_deg, wrap_deg, yaw_forward, yaw_of};
use gamecraft_render::Camera;

/// Vertical field of view of the free camera, degrees.
pub const FOV_DEG: f64 = 60.0;
/// How far ahead of the eye the camera's target lies, metres.
const LOOK_AHEAD_M: f64 = 10.0;
/// The flying speed a camera starts with, metres a second.
pub const DEFAULT_SPEED_MPS: f64 = 20.0;
/// The slowest and the fastest the wheel makes the camera, metres a second.
pub const MIN_SPEED_MPS: f64 = 1.0;
pub const MAX_SPEED_MPS: f64 = 1000.0;
/// What one notch of the wheel multiplies the speed by (up) or divides it by (down).
pub const SPEED_STEP: f64 = 1.25;
/// How much faster `run` held makes the camera.
pub const FAST_SHARE: f64 = 4.0;
/// How far above the ground the eye stays, metres.
pub const CLEARANCE_M: f64 = 2.0;
/// How far up or down the camera looks, degrees short of the vertical.
pub const PITCH_LIMIT_DEG: f64 = 89.0;
/// How long a zoom-to takes, seconds.
pub const ZOOM_TIME_S: f64 = 0.6;
/// Degrees turned per pixel of the mouse, as the player's view turns.
pub const LOOK_DEG_PER_PIXEL: f64 = gamecraft_engine::controls::LOOK_DEG_PER_PIXEL;
/// Most pixels one mouse event counts as, as the player's view counts them.
pub const MAX_LOOK_PIXELS: f64 = gamecraft_engine::controls::MAX_LOOK_PIXELS;
/// Farthest a zoom-to carries the camera at once, metres: beyond, it comes no closer than
/// this to the point.
pub const MAX_TRAVEL_M: f64 = 20_000.0;

/// A move under way to a point ([`FreeCamera::zoom_to`]): from where the eye was to where it
/// looks the point from, over [`ZOOM_TIME_S`], easing out.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Travel {
    from: DVec3,
    to: DVec3,
    /// Seconds since it began.
    t_s: f64,
}

/// The free camera: an eye, a yaw and a pitch (degrees, as the window's player view names
/// them: 0 north, 90 west, up positive), a speed and the travel it may be on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FreeCamera {
    position: DVec3,
    yaw_deg: f64,
    pitch_deg: f64,
    speed_mps: f64,
    travel: Option<Travel>,
}

/// A speed as the camera takes it: a finite number within the limits, else the default.
fn clean_speed(speed_mps: f64) -> f64 {
    if speed_mps.is_finite() {
        speed_mps.clamp(MIN_SPEED_MPS, MAX_SPEED_MPS)
    } else {
        DEFAULT_SPEED_MPS
    }
}

/// An axis input as the camera takes it: -1 to 1, and not a number is 0.
fn clean_axis(value: f64) -> f64 {
    if value.is_finite() {
        value.clamp(-1.0, 1.0)
    } else {
        0.0
    }
}

/// The unit direction of a view turned `yaw_deg` and tilted `pitch_deg` up.
fn direction(yaw_deg: f64, pitch_deg: f64) -> DVec3 {
    let pitch = deg_to_rad(pitch_deg);
    yaw_forward(yaw_deg) * pitch.pcos() + DVec3::Y * pitch.psin()
}

impl FreeCamera {
    /// A camera at `position` looking along `yaw_deg` and `pitch_deg`, at the default speed.
    pub fn at(position: DVec3, yaw_deg: f64, pitch_deg: f64) -> FreeCamera {
        FreeCamera {
            position,
            yaw_deg: if yaw_deg.is_finite() {
                wrap_deg(yaw_deg)
            } else {
                0.0
            },
            pitch_deg: if pitch_deg.is_finite() {
                pitch_deg.clamp(-PITCH_LIMIT_DEG, PITCH_LIMIT_DEG)
            } else {
                0.0
            },
            speed_mps: DEFAULT_SPEED_MPS,
            travel: None,
        }
    }

    /// A camera at `position` looking at `target`: where the window's view was when the mode
    /// took the camera, so nothing jumps. A target that gives no direction (the same point,
    /// or not a number) is looked at along the default heading, level.
    pub fn looking_from(position: DVec3, target: DVec3) -> FreeCamera {
        let looked = target - position;
        let (yaw, pitch) = match looked.try_normalize() {
            Some(dir) if dir.is_finite() => (
                yaw_of(dir.x, dir.z).unwrap_or(0.0),
                rad_to_deg(dir.y.pasin()),
            ),
            _ => (0.0, 0.0),
        };
        FreeCamera::at(position, yaw, pitch)
    }

    /// The eye.
    pub fn position(&self) -> DVec3 {
        self.position
    }

    /// Where it looks, degrees counter-clockwise from north.
    pub fn yaw_deg(&self) -> f64 {
        self.yaw_deg
    }

    /// How far up it looks, degrees.
    pub fn pitch_deg(&self) -> f64 {
        self.pitch_deg
    }

    /// Its flying speed, metres a second.
    pub fn speed_mps(&self) -> f64 {
        self.speed_mps
    }

    /// The unit direction the camera looks along.
    pub fn direction(&self) -> DVec3 {
        direction(self.yaw_deg, self.pitch_deg)
    }

    /// Whether a zoom-to is under way.
    pub fn is_travelling(&self) -> bool {
        self.travel.is_some()
    }

    /// The camera as the renderer takes it.
    pub fn camera(&self) -> Camera {
        let target = self.position + self.direction() * LOOK_AHEAD_M;
        Camera {
            position: self.position.to_array(),
            target: target.to_array(),
            fov_y_deg: FOV_DEG,
        }
    }

    /// Flies for `dt_s` seconds: `forward` along the heading and `right` across it, in the
    /// plane of the ground (the heading brought level), and `up` along +Y; each -1 to 1, at
    /// the speed (times [`FAST_SHARE`] while `fast`). Ends a travel. An eye that would not be
    /// a number moves nowhere.
    pub fn fly(&mut self, forward: f64, right: f64, up: f64, fast: bool, dt_s: f64) {
        let (forward, right, up) = (clean_axis(forward), clean_axis(right), clean_axis(up));
        if !dt_s.is_finite() || dt_s <= 0.0 || (forward == 0.0 && right == 0.0 && up == 0.0) {
            return;
        }
        self.travel = None;
        let heading = yaw_forward(self.yaw_deg);
        let across = heading.cross(DVec3::Y);
        let speed = if fast {
            self.speed_mps * FAST_SHARE
        } else {
            self.speed_mps
        };
        let step = (heading * forward + across * right + DVec3::Y * up) * (speed * dt_s);
        let moved = self.position + step;
        if moved.is_finite() {
            self.position = moved;
        }
    }

    /// The mouse moved by `dx`, `dy` pixels (right and down positive): right turns right, up
    /// looks up, as the player's view turns, within [`PITCH_LIMIT_DEG`] of the vertical. One
    /// event counts at most [`MAX_LOOK_PIXELS`]'s worth; not a number is nothing.
    pub fn look(&mut self, dx: f64, dy: f64) {
        let clean = |v: f64| {
            if v.is_finite() {
                v.clamp(-MAX_LOOK_PIXELS, MAX_LOOK_PIXELS)
            } else {
                0.0
            }
        };
        let (dx, dy) = (clean(dx), clean(dy));
        if dx == 0.0 && dy == 0.0 {
            return;
        }
        self.yaw_deg = wrap_deg(self.yaw_deg - dx * LOOK_DEG_PER_PIXEL);
        self.pitch_deg =
            (self.pitch_deg - dy * LOOK_DEG_PER_PIXEL).clamp(-PITCH_LIMIT_DEG, PITCH_LIMIT_DEG);
    }

    /// One notch of the wheel: the speed times [`SPEED_STEP`] (up) or divided by it (down),
    /// within its limits. Returns the speed now.
    pub fn wheel(&mut self, up: bool) -> f64 {
        let speed = if up {
            self.speed_mps * SPEED_STEP
        } else {
            self.speed_mps / SPEED_STEP
        };
        self.speed_mps = clean_speed(speed);
        self.speed_mps
    }

    /// Travels to look at `point` from `distance_m` away along the direction the camera looks
    /// now (a double-click on something), easing out over [`ZOOM_TIME_S`]. The eye ends
    /// [`CLEARANCE_M`] over the ground at most where `ground` is known; a point that is not
    /// a number does nothing.
    pub fn zoom_to(
        &mut self,
        point: DVec3,
        distance_m: f64,
        ground: &dyn Fn(f64, f64) -> Option<f64>,
    ) {
        if !point.is_finite() {
            return;
        }
        let distance = if distance_m.is_finite() && distance_m > 0.0 {
            distance_m.min(MAX_TRAVEL_M)
        } else {
            DEFAULT_SPEED_MPS
        };
        let mut to = point - self.direction() * distance;
        if let Some(g) = ground(to.x, to.z)
            && to.y < g + CLEARANCE_M
        {
            to.y = g + CLEARANCE_M;
        }
        if to.is_finite() {
            self.travel = Some(Travel {
                from: self.position,
                to,
                t_s: 0.0,
            });
        }
    }

    /// Brings a travel to this frame: `dt_s` seconds further, easing out; over when it
    /// arrived.
    pub fn advance(&mut self, dt_s: f64) {
        let Some(travel) = &mut self.travel else {
            return;
        };
        if !dt_s.is_finite() || dt_s <= 0.0 {
            return;
        }
        travel.t_s += dt_s;
        let share = (travel.t_s / ZOOM_TIME_S).min(1.0);
        let eased = share * share * (3.0 - 2.0 * share);
        self.position = travel.from + (travel.to - travel.from) * eased;
        if share >= 1.0 {
            self.position = travel.to;
            self.travel = None;
        }
    }

    /// Keeps the eye [`CLEARANCE_M`] above the ground where `ground(x, z)` is known; nowhere
    /// else nothing moves.
    pub fn stay_above(&mut self, ground: &dyn Fn(f64, f64) -> Option<f64>) {
        if !self.position.is_finite() {
            self.position = DVec3::ZERO;
            self.travel = None;
        }
        if let Some(g) = ground(self.position.x, self.position.z)
            && g.is_finite()
            && self.position.y < g + CLEARANCE_M
        {
            self.position.y = g + CLEARANCE_M;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: DVec3, b: DVec3) -> bool {
        (a - b).length() < 1e-9
    }

    fn none(_: f64, _: f64) -> Option<f64> {
        None
    }

    #[test]
    fn the_camera_flies_along_its_heading_and_across_it_and_up() {
        let mut cam = FreeCamera::at(DVec3::new(0.0, 10.0, 0.0), 0.0, -30.0);
        // Forward along the heading brought level: north is -Z, whatever the pitch.
        cam.fly(1.0, 0.0, 0.0, false, 1.0);
        assert!(
            close(cam.position(), DVec3::new(0.0, 10.0, -20.0)),
            "{}",
            cam.position()
        );
        // Right is east (+X) when facing north; west (yaw 90) flies towards -X, its right is north.
        cam.fly(0.0, 1.0, 0.0, false, 0.5);
        assert!(close(cam.position(), DVec3::new(10.0, 10.0, -20.0)));
        let mut west = FreeCamera::at(DVec3::ZERO, 90.0, 0.0);
        west.fly(1.0, 0.0, 0.0, false, 1.0);
        assert!(
            close(west.position(), DVec3::new(-20.0, 0.0, 0.0)),
            "{}",
            west.position()
        );
        west.fly(0.0, 1.0, 0.0, false, 1.0);
        assert!(
            close(west.position(), DVec3::new(-20.0, 0.0, -20.0)),
            "{}",
            west.position()
        );
        // Up and down, the fast share, and a wheel that changed the speed.
        cam.wheel(true);
        assert!((cam.speed_mps() - 25.0).abs() < 1e-9);
        cam.fly(0.0, 0.0, 1.0, true, 1.0);
        assert!(
            close(cam.position(), DVec3::new(10.0, 110.0, -20.0)),
            "{}",
            cam.position()
        );
        cam.fly(0.0, 0.0, -0.5, false, 2.0);
        assert!(close(cam.position(), DVec3::new(10.0, 85.0, -20.0)));
        // Diagonals are no faster: the inputs are what they are, as the player's walking axes.
        let mut diag = FreeCamera::at(DVec3::ZERO, 0.0, 0.0);
        diag.fly(1.0, 1.0, 0.0, false, 1.0);
        assert!(close(diag.position(), DVec3::new(20.0, 0.0, -20.0)));
    }

    #[test]
    fn hostile_inputs_move_nothing_and_the_speed_stays_within_its_limits() {
        let mut cam = FreeCamera::at(DVec3::new(1.0, 2.0, 3.0), 0.0, 0.0);
        cam.fly(f64::NAN, 0.0, 0.0, false, 1.0);
        cam.fly(1.0, 0.0, 0.0, false, f64::NAN);
        cam.fly(1.0, 0.0, 0.0, false, -1.0);
        cam.fly(0.0, 0.0, 0.0, false, 1.0);
        cam.fly(50.0, 50.0, 50.0, false, 0.0);
        assert!(
            close(cam.position(), DVec3::new(1.0, 2.0, 3.0)),
            "{}",
            cam.position()
        );
        // Beyond 1 is clamped to 1: not faster for a pad that overshoots.
        cam.fly(7.0, 0.0, 0.0, false, 1.0);
        assert!(close(cam.position(), DVec3::new(1.0, 2.0, -17.0)));
        let mut cam = FreeCamera::at(DVec3::ZERO, 0.0, 0.0);
        for _ in 0..40 {
            cam.wheel(true);
        }
        assert!((cam.speed_mps() - MAX_SPEED_MPS).abs() < 1e-9);
        for _ in 0..80 {
            cam.wheel(false);
        }
        assert!((cam.speed_mps() - MIN_SPEED_MPS).abs() < 1e-9);
        assert_eq!(clean_speed(f64::NAN), DEFAULT_SPEED_MPS);
        assert_eq!(
            clean_speed(f64::INFINITY),
            DEFAULT_SPEED_MPS,
            "a speed that is not a number is the default, not the most"
        );
        assert_eq!(clean_speed(1e9), MAX_SPEED_MPS);
        // Not a number as an eye: the camera comes back to the origin.
        let mut bad = FreeCamera::at(DVec3::new(f64::NAN, 0.0, 0.0), 0.0, 0.0);
        bad.stay_above(&none);
        assert!(close(bad.position(), DVec3::ZERO));
    }

    #[test]
    fn the_mouse_turns_right_and_up_as_the_player_s_view_does_within_limits() {
        let mut cam = FreeCamera::at(DVec3::ZERO, 10.0, 0.0);
        cam.look(100.0, 0.0);
        assert!(
            (cam.yaw_deg() - wrap_deg(10.0 - 100.0 * LOOK_DEG_PER_PIXEL)).abs() < 1e-9,
            "{}",
            cam.yaw_deg()
        );
        // Moving the mouse up (dy negative) looks up.
        cam.look(0.0, -100.0);
        assert!((cam.pitch_deg() - 100.0 * LOOK_DEG_PER_PIXEL).abs() < 1e-9);
        // One event counts at most MAX_LOOK_PIXELS' worth, so it takes a few to reach the
        // limit; there the camera stays.
        cam.look(0.0, -100_000.0);
        assert!((cam.pitch_deg() - (12.0 + MAX_LOOK_PIXELS * LOOK_DEG_PER_PIXEL)).abs() < 1e-9);
        for _ in 0..10 {
            cam.look(0.0, -100_000.0);
        }
        assert!(
            (cam.pitch_deg() - PITCH_LIMIT_DEG).abs() < 1e-9,
            "{}",
            cam.pitch_deg()
        );
        for _ in 0..10 {
            cam.look(0.0, 1e9);
        }
        assert!(
            (cam.pitch_deg() + PITCH_LIMIT_DEG).abs() < 1e-9,
            "{}",
            cam.pitch_deg()
        );
        // An axis that is not a number is 0 and the other still counts.
        let before = cam;
        cam.look(f64::NAN, 0.0);
        cam.look(0.0, f64::INFINITY);
        cam.look(0.0, 0.0);
        assert_eq!(cam, before);
        cam.look(f64::NAN, -1.0);
        assert!(
            (cam.pitch_deg() - (before.pitch_deg() + LOOK_DEG_PER_PIXEL)).abs() < 1e-9,
            "{}",
            cam.pitch_deg()
        );
        cam.look(1.0, f64::NAN);
        assert!(
            (cam.yaw_deg() - wrap_deg(before.yaw_deg() - LOOK_DEG_PER_PIXEL)).abs() < 1e-9,
            "{}",
            cam.yaw_deg()
        );
        // The yaw wraps: a degree short of north, 5 pixels to the right is past it.
        let mut cam = FreeCamera::at(DVec3::ZERO, 0.5, 0.0);
        cam.look(5.0, 0.0);
        assert!(
            cam.yaw_deg() < 360.0 && cam.yaw_deg() > 359.0,
            "{}",
            cam.yaw_deg()
        );
    }

    #[test]
    fn the_camera_starts_where_the_window_looked_and_looks_along_its_target() {
        let cam = FreeCamera::looking_from(DVec3::new(0.0, 10.0, 20.0), DVec3::ZERO);
        assert!((cam.yaw_deg() - 0.0).abs() < 1e-9, "{}", cam.yaw_deg());
        assert!(
            (cam.pitch_deg() + 26.565).abs() < 1e-3,
            "{}",
            cam.pitch_deg()
        );
        let camera = cam.camera();
        camera.validate().unwrap();
        let dir =
            (DVec3::from_array(camera.target) - DVec3::from_array(camera.position)).normalize();
        assert!(close(dir, cam.direction()));
        assert!(dir.z < 0.0 && dir.y < 0.0, "north and down");
        // Looking east is yaw 270; straight down at the pitch limit; no direction: north, level.
        let east = FreeCamera::looking_from(DVec3::ZERO, DVec3::new(5.0, 0.0, 0.0));
        assert!((east.yaw_deg() - 270.0).abs() < 1e-9, "{}", east.yaw_deg());
        // Straight down is the pitch limit short of the vertical (a view of it stays valid).
        let down = FreeCamera::looking_from(DVec3::new(0.0, 5.0, 0.0), DVec3::ZERO);
        assert!((down.pitch_deg() + PITCH_LIMIT_DEG).abs() < 1e-9);
        down.camera().validate().unwrap();
        assert!(down.direction().length() > 0.999);
        let nowhere =
            FreeCamera::looking_from(DVec3::new(1.0, 1.0, 1.0), DVec3::new(1.0, 1.0, 1.0));
        assert_eq!(nowhere.yaw_deg(), 0.0);
        assert_eq!(nowhere.pitch_deg(), 0.0);
        let nan = FreeCamera::looking_from(DVec3::ZERO, DVec3::new(f64::NAN, 0.0, 0.0));
        assert_eq!((nan.yaw_deg(), nan.pitch_deg()), (0.0, 0.0));
        // A yaw that is not a number is north; a pitch beyond the limit is within it.
        assert_eq!(
            FreeCamera::at(DVec3::ZERO, f64::NAN, 500.0).pitch_deg,
            PITCH_LIMIT_DEG
        );
    }

    #[test]
    fn a_zoom_to_travels_eased_to_the_point_and_flying_ends_it() {
        let ground = |_: f64, _: f64| Some(0.0);
        let mut cam = FreeCamera::looking_from(DVec3::new(0.0, 40.0, 400.0), DVec3::ZERO);
        let from = cam.position();
        // It ends 30 m from the point, back along the line it looks along.
        let to = DVec3::ZERO - cam.direction() * 30.0;
        cam.zoom_to(DVec3::ZERO, 30.0, &ground);
        assert!(cam.is_travelling());
        cam.advance(ZOOM_TIME_S / 2.0);
        let mid = cam.position();
        // Half way in time is half way in space for a symmetric ease, and above the ground.
        assert!(close(mid, from + (to - from) * 0.5), "{mid}");
        cam.advance(ZOOM_TIME_S);
        assert!(!cam.is_travelling());
        let end = cam.position();
        assert!(close(end, to), "{end}");
        // It looks along the direction it looked: the point is 30 m ahead on that line.
        let to_point = DVec3::ZERO - end;
        assert!((to_point.length() - 30.0).abs() < 1e-9, "{end}");
        assert!(close(to_point.normalize(), cam.direction()));
        // Flying during a travel ends it at once.
        cam.zoom_to(DVec3::new(100.0, 0.0, 0.0), 10.0, &ground);
        cam.fly(1.0, 0.0, 0.0, false, 0.1);
        assert!(!cam.is_travelling());
        // A zoom that would put the eye under the ground lifts it to the clearance.
        let mut low = FreeCamera::at(DVec3::new(0.0, 5.0, 100.0), 0.0, 0.0);
        low.zoom_to(DVec3::new(0.0, 0.0, 50.0), 60.0, &ground);
        low.advance(1.0);
        assert!(
            (low.position().y - CLEARANCE_M).abs() < 1e-9,
            "{}",
            low.position()
        );
        // Nothing given: nothing moves.
        let before = low;
        low.zoom_to(DVec3::new(f64::NAN, 0.0, 0.0), 10.0, &ground);
        low.advance(f64::NAN);
        assert_eq!(low, before);
        low.advance(1.0);
        assert_eq!(low, before, "no travel under way");
    }

    #[test]
    fn the_eye_stays_above_the_ground_where_the_ground_is_known() {
        let ground = |x: f64, _: f64| (x < 10.0).then_some(100.0);
        let mut cam = FreeCamera::at(DVec3::new(0.0, 50.0, 0.0), 0.0, 0.0);
        cam.stay_above(&ground);
        assert!((cam.position().y - (100.0 + CLEARANCE_M)).abs() < 1e-9);
        cam.stay_above(&|_, _| Some(0.0));
        assert!(
            (cam.position().y - (100.0 + CLEARANCE_M)).abs() < 1e-9,
            "never lower"
        );
        cam.stay_above(&none);
        assert!(
            (cam.position().y - (100.0 + CLEARANCE_M)).abs() < 1e-9,
            "unknown: as it was"
        );
        cam.stay_above(&|_, _| Some(f64::NAN));
        assert!((cam.position().y - (100.0 + CLEARANCE_M)).abs() < 1e-9);
    }
}
