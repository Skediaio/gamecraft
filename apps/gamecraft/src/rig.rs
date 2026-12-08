//! The cameras that follow the player: from its eyes, or behind and above it on a boom that is
//! pulled in when the terrain is in the way. Which of the two is [`ViewMode`], the world's own
//! name for it ([`gamecraft_world::View`] says which one a window starts in).

use crate::pose::Pose;
use gamecraft_math::{DVec3, deg_to_rad, yaw_forward};
use gamecraft_render::Camera;
use gamecraft_sim::Posture;
use gamecraft_sim::stance::Stance;
pub use gamecraft_world::ViewMode;
use gamecraft_world::{Character, HeightField};

/// Vertical field of view of both views when a world sets none and the player overrides
/// nothing, degrees: the view rule's default ([`gamecraft_world::VIEW_FOV_DEFAULT_DEG`]). A
/// world's `view.fov_y_deg` and a player's own `--fov` take its place where the window makes
/// its camera (`Game::rig_for`); these functions give the default.
pub const FOV_DEG: f64 = gamecraft_world::VIEW_FOV_DEFAULT_DEG;
/// How far ahead of the eyes the first-person camera looks, metres.
const LOOK_AHEAD_M: f64 = 10.0;
/// The third-person boom's full length from the point looked at, metres.
pub const BOOM_M: f64 = 4.0;
/// The shortest the boom is pulled in to, metres.
pub const BOOM_MIN_M: f64 = 0.4;
/// The boom's angle above the horizontal when the mouse looks level, degrees.
const BOOM_ELEVATION_DEG: f64 = 15.0;
/// The lowest and highest the boom swings, degrees above the horizontal.
const BOOM_ELEVATION_MIN_DEG: f64 = -40.0;
const BOOM_ELEVATION_MAX_DEG: f64 = 80.0;
/// How far above the ground every point of the boom stays, metres.
const CLEARANCE_M: f64 = 0.3;
/// The steps the boom is tested in, metres.
const BOOM_STEP_M: f64 = 0.1;

/// The unit direction of a view turned `yaw_deg` and tilted `pitch_deg` up.
fn direction(yaw_deg: f64, pitch_deg: f64) -> DVec3 {
    let pitch = deg_to_rad(pitch_deg);
    yaw_forward(yaw_deg) * pitch.cos() + DVec3::Y * pitch.sin()
}

/// Where the eyes of a character at `pose` are, by its posture: over its base by its stance,
/// ahead of it when it lies, and [`gamecraft_sim::stance::LEAN_SHIFT_M`] to the side it leans.
/// The side is taken from `yaw_deg` (where the player looks: the body follows within a tick).
pub fn eye(pose: &Pose, character: &Character, yaw_deg: f64) -> DVec3 {
    DVec3::from_array(pose.posture.eye(pose.position, yaw_deg, character))
}

/// How far the body in `posture` lies, for what it carries: 1 from prone's highest notch down
/// (up on the elbows, and flat), where in the first person the weapon rests at the height of
/// its sight instead of 20 cm under the eye, where it would sink into the ground; 0 from the
/// crouch's lowest notch up, where the hip carries it as standing does; by share in between,
/// as the body goes down and comes up.
pub fn lying(posture: &Posture) -> f64 {
    let (prone, crouch) = (
        Stance::Prone.upright_of_notch(1),
        Stance::Crouch.upright_of_notch(0),
    );
    match (prone, crouch) {
        (Some(low), Some(high)) if high > low && posture.upright.is_finite() => {
            ((high - posture.upright) / (high - low)).clamp(0.0, 1.0)
        }
        _ => 0.0,
    }
}

/// From the eyes of a character at `pose`, `eye_height_m` over its base (a standing body:
/// [`eye`] puts them by the posture), looking along `yaw_deg` and `pitch_deg` (the mouse's,
/// not the pose's: the view does not lag a tick).
pub fn first_person(pose: &Pose, eye_height_m: f64, yaw_deg: f64, pitch_deg: f64) -> Camera {
    first_person_at(
        DVec3::from_array(pose.position) + DVec3::Y * eye_height_m,
        yaw_deg,
        pitch_deg,
    )
}

/// [`first_person`] from `eye`, where [`eye`] put it for a character in its posture.
pub fn first_person_at(eye: DVec3, yaw_deg: f64, pitch_deg: f64) -> Camera {
    Camera {
        position: eye.to_array(),
        target: (eye + direction(yaw_deg, pitch_deg) * LOOK_AHEAD_M).to_array(),
        fov_y_deg: FOV_DEG,
    }
}

/// Behind and above a character at `pose`, looking at its eyes: a boom of [`BOOM_M`] at 15
/// degrees over the horizontal, swung down as the mouse looks up and up as the mouse looks
/// down, pulled in where the terrain (`heights`) would come between the eyes and the camera.
pub fn third_person(
    pose: &Pose,
    eye_height_m: f64,
    yaw_deg: f64,
    pitch_deg: f64,
    heights: Option<&HeightField>,
) -> Camera {
    third_person_at(
        DVec3::from_array(pose.position) + DVec3::Y * eye_height_m,
        yaw_deg,
        pitch_deg,
        heights,
    )
}

/// [`third_person`] from `eye`, where [`eye`] put it for a character in its posture.
pub fn third_person_at(
    eye: DVec3,
    yaw_deg: f64,
    pitch_deg: f64,
    heights: Option<&HeightField>,
) -> Camera {
    let ground = |x: f64, z: f64| heights.and_then(|h| h.height_at(x, z));
    third_person_over_at(eye, yaw_deg, pitch_deg, &ground)
}

/// [`third_person`] over any ground: `ground(x, z)` is the height there, `None` where there
/// is none (the eyes of a standing body, `eye_height_m` over the base).
pub fn third_person_over(
    pose: &Pose,
    eye_height_m: f64,
    yaw_deg: f64,
    pitch_deg: f64,
    ground: &dyn Fn(f64, f64) -> Option<f64>,
) -> Camera {
    third_person_over_at(
        DVec3::from_array(pose.position) + DVec3::Y * eye_height_m,
        yaw_deg,
        pitch_deg,
        ground,
    )
}

/// [`third_person_over`] from `eye`, where [`eye`] put it for a character in its posture.
pub fn third_person_over_at(
    eye: DVec3,
    yaw_deg: f64,
    pitch_deg: f64,
    ground: &dyn Fn(f64, f64) -> Option<f64>,
) -> Camera {
    third_person_boom_at(eye, yaw_deg, pitch_deg, BOOM_M, ground)
}

/// [`third_person_over_at`] with a boom of `boom_m` at most, where a character's is
/// [`BOOM_M`]: a vehicle's is by its size, so that the whole of it stays in view.
pub fn third_person_boom_at(
    focus: DVec3,
    yaw_deg: f64,
    pitch_deg: f64,
    boom_m: f64,
    ground: &dyn Fn(f64, f64) -> Option<f64>,
) -> Camera {
    let elevation =
        (BOOM_ELEVATION_DEG - pitch_deg).clamp(BOOM_ELEVATION_MIN_DEG, BOOM_ELEVATION_MAX_DEG);
    // Back along the facing, raised by the elevation.
    let back = -direction(yaw_deg, -elevation);
    let length = boom_length(focus, back, boom_m.max(BOOM_M), ground);
    Camera {
        position: (focus + back * length).to_array(),
        target: focus.to_array(),
        fov_y_deg: FOV_DEG,
    }
}

/// The boom a vehicle's third person keeps: the longer of its two horizontal extents and a
/// half, and never less than a character's ([`BOOM_M`]).
pub fn vehicle_boom(extent: [f64; 3]) -> f64 {
    (1.5 * extent[0].max(extent[2])).max(BOOM_M)
}

/// How long the boom from `focus` along unit `back` can be, [`BOOM_MIN_M`] to [`BOOM_M`]:
/// up to the last step whose point stays [`CLEARANCE_M`] over the ground.
fn boom_length(
    focus: DVec3,
    back: DVec3,
    boom_m: f64,
    ground: &dyn Fn(f64, f64) -> Option<f64>,
) -> f64 {
    let steps = (boom_m / BOOM_STEP_M).ceil() as u32;
    let mut clear = 0.0;
    for k in 1..=steps {
        let distance = (f64::from(k) * BOOM_STEP_M).min(boom_m);
        let p = focus + back * distance;
        if ground(p.x, p.z).is_some_and(|g| p.y < g + CLEARANCE_M) {
            break;
        }
        clear = distance;
    }
    clear.max(BOOM_MIN_M)
}

/// Where the view looks, in yaw and pitch: the `look` the mouse gives (the body's facing and
/// the aim's tilt) or, while the player serves a ring mount, the `bore`'s yaw and pitch in
/// the world (`docs/design/camera.md`, *A gunner's camera*): the view rides the cradle, so it
/// lags the mouse and stops at the mount's limits. The head's free look and the offsets of
/// the sight (`apart`: yaw and pitch) come on top of either.
pub fn looks_along(bore: Option<[f64; 2]>, look: [f64; 2], apart: [f64; 2]) -> [f64; 2] {
    let [yaw, pitch] = bore.unwrap_or(look);
    [yaw + apart[0], pitch + apart[1]]
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_sim::Posture;

    #[test]
    fn the_view_rides_the_bore_while_the_player_serves_a_mount() {
        // Without a mount: the mouse's look, with the head's turn and the sight's offsets on
        // top.
        assert_eq!(looks_along(None, [10.0, 2.0], [5.0, -1.0]), [15.0, 1.0]);
        // Serving a mount: the bore's, lagging the mouse, with the same on top.
        assert_eq!(
            looks_along(Some([12.5, 1.0]), [90.0, 30.0], [5.0, -1.0]),
            [17.5, 0.0]
        );
        // No free look and nothing kicked: the bore itself, as it stands in the world.
        assert_eq!(
            looks_along(Some([359.0, -0.5]), [3.0, 4.0], [0.0, 0.0]),
            [359.0, -0.5]
        );
    }

    #[test]
    fn the_eye_follows_the_stance_and_the_lean() {
        let standing = Pose {
            position: [1.0, 2.0, 3.0],
            yaw_deg: 0.0,
            posture: Posture::default(),
        };
        let character = Character::default();
        let close = |a: DVec3, b: DVec3| (a - b).length() < 1e-9;
        assert!(close(
            eye(&standing, &character, 0.0),
            DVec3::new(1.0, 3.65, 3.0)
        ));
        let lying = Pose {
            posture: Posture {
                upright: 0.2,
                lean: 1.0,
                ..Posture::default()
            },
            ..standing
        };
        // Prone up on the elbows, leaning right: 0.33 m up, 1.2 m ahead and 0.35 m east.
        let e = eye(&lying, &character, 0.0);
        assert!(close(e, DVec3::new(1.35, 2.33, 1.8)), "{e}");
        // Facing east (yaw 270), the lean goes south and the body lies east.
        let e = eye(&lying, &character, 270.0);
        assert!(close(e, DVec3::new(2.2, 2.33, 3.35)), "{e}");
        let camera = first_person_at(eye(&lying, &character, 0.0), 0.0, 0.0);
        assert!((camera.position[2] - 1.8).abs() < 1e-9);
    }

    #[test]
    fn the_body_lies_from_prone_down_and_stands_from_the_crouch_up() {
        assert_eq!(lying(&Posture::default()), 0.0);
        for (upright, wanted) in [
            (1.0, 0.0),
            (0.80, 0.0),
            (0.65, 0.0),
            (0.45, 0.0),
            (0.325, 0.5),
            (0.20, 1.0),
            (0.10, 1.0),
        ] {
            let posture = Posture {
                upright,
                ..Posture::default()
            };
            assert!(
                (lying(&posture) - wanted).abs() < 1e-9,
                "{upright}: {}",
                lying(&posture)
            );
        }
        // On the way down, by share: 0.3 upright is 0.6 of the way from the crouch's lowest
        // notch to prone's highest.
        let posture = Posture {
            upright: 0.3,
            ..Posture::default()
        };
        assert!(lying(&posture) > 0.5 && lying(&posture) < 1.0);
        assert_eq!(
            lying(&Posture {
                upright: f64::NAN,
                ..Posture::default()
            }),
            0.0
        );
    }
}
