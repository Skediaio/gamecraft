//! The names a vehicle's model has for what the simulation moves and what the seats need
//! (`docs/design/physics.md`, *Vehicles*, *The model of a vehicle*): the glTF convention a
//! pack follows so that a vehicle's wheels are drawn from its own model, its seats and their
//! cameras are sockets and its collision shapes are nodes of their own. The names are data
//! for `model.check` (`gamecraft_project::model_check`), which checks a file against the
//! component's wheels and seats, and for the picture, which draws `wheel_<i>` where the
//! simulation puts wheel `i`.

/// The start of the name of a wheel's node in a vehicle's model: `wheel_0`, `wheel_1`, ... in
/// the order of the component's `wheels`. The node is the wheel proper: its origin is the
/// wheel's centre, its axle the vehicle's own x, and the picture turns it by the wheel's
/// steer and spins it by its rolling.
pub const WHEEL_NODE_PREFIX: &str = "wheel_";

/// The start of the name of a wheel's hub: `hub_0`, ... A hub is what its wheel hangs in (a
/// steering knuckle, the lower end of a spring): the parent of `wheel_<i>`, at the same
/// origin, turned by the steer and never spun. A wheel without a hub steers and spins as one.
pub const HUB_NODE_PREFIX: &str = "hub_";

/// The start of the name of a seat's socket: `socket_seat_<id>` for the seat `id` of the
/// component's `seats`. Where a seated character's base sits; the socket's turn is its
/// facing.
pub const SEAT_SOCKET_PREFIX: &str = "socket_seat_";

/// The start of the name of a seat's camera point: `socket_camera_<id>`. The eye of the seat's
/// camera, when the model has one of its own.
pub const CAMERA_SOCKET_PREFIX: &str = "socket_camera_";

/// The name of the node of wheel `index` of a vehicle's model.
pub fn wheel_node(index: usize) -> String {
    format!("{WHEEL_NODE_PREFIX}{index}")
}

/// The name of the hub of wheel `index`.
pub fn hub_node(index: usize) -> String {
    format!("{HUB_NODE_PREFIX}{index}")
}

/// The name of the socket of the seat `id`.
pub fn seat_socket(id: &str) -> String {
    format!("{SEAT_SOCKET_PREFIX}{id}")
}

/// The name of the camera socket of the seat `id`.
pub fn camera_socket(id: &str) -> String {
    format!("{CAMERA_SOCKET_PREFIX}{id}")
}

/// Whether a node's name looks like a wheel's or a hub's (`wheel_`, `hub_`, the letters in
/// any case) and is not exactly `wheel_<i>` or `hub_<i>` for an `i` under `wheels`: a typo, a
/// name of another convention, or a number the vehicle has no wheel for.
pub fn is_stray_wheel_name(name: &str, wheels: usize) -> bool {
    let lower = name.to_ascii_lowercase();
    if !(lower.starts_with(WHEEL_NODE_PREFIX) || lower.starts_with(HUB_NODE_PREFIX)) {
        return false;
    }
    !is_wheel_name(name, wheels)
}

/// Whether `name` (in the file's case) is the node of a wheel or of a hub of a vehicle of
/// `wheels` wheels: exactly `wheel_<i>` or `hub_<i>`, `i` from 0 to `wheels - 1`.
pub fn is_wheel_name(name: &str, wheels: usize) -> bool {
    for prefix in [WHEEL_NODE_PREFIX, HUB_NODE_PREFIX] {
        if let Some(rest) = name.strip_prefix(prefix)
            && let Ok(index) = rest.parse::<usize>()
            && index < wheels
        {
            return true;
        }
    }
    false
}

/// What a node named like a seat's socket or a camera's says: the socket's kind and the id it
/// names; `None` for any other name.
pub fn seat_socket_of(name: &str) -> Option<(SeatSocket, &str)> {
    if let Some(rest) = name.strip_prefix(SEAT_SOCKET_PREFIX) {
        return Some((SeatSocket::Seat, rest));
    }
    name.strip_prefix(CAMERA_SOCKET_PREFIX)
        .map(|rest| (SeatSocket::Camera, rest))
}

/// The two sockets a seat has in a vehicle's model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeatSocket {
    /// `socket_seat_<id>`: where a seated character's base sits.
    Seat,
    /// `socket_camera_<id>`: the eye of the seat's camera.
    Camera,
}

impl SeatSocket {
    /// The name as in sentences.
    pub fn said(self) -> &'static str {
        match self {
            SeatSocket::Seat => "seat socket",
            SeatSocket::Camera => "camera socket",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_names_are_as_the_design_says() {
        assert_eq!(wheel_node(0), "wheel_0");
        assert_eq!(hub_node(3), "hub_3");
        assert_eq!(seat_socket("driver"), "socket_seat_driver");
        assert_eq!(camera_socket("driver"), "socket_camera_driver");
    }

    #[test]
    fn a_wheel_s_name_is_exact_and_a_stray_one_is_seen() {
        assert!(is_wheel_name("wheel_0", 4) && is_wheel_name("hub_3", 4));
        assert!(!is_wheel_name("wheel_4", 4) && !is_wheel_name("Wheel_0", 4));
        assert!(is_stray_wheel_name("Wheel_0", 4));
        assert!(is_stray_wheel_name("wheel_fl", 4));
        assert!(is_stray_wheel_name("wheel_4", 4));
        assert!(!is_stray_wheel_name("wheel_2", 4));
        assert!(!is_stray_wheel_name("wheel", 4));
        assert!(!is_stray_wheel_name("tyre_0", 4));
    }

    #[test]
    fn a_seat_socket_is_told_from_a_camera_socket() {
        assert_eq!(
            seat_socket_of("socket_seat_driver"),
            Some((SeatSocket::Seat, "driver"))
        );
        assert_eq!(
            seat_socket_of("socket_camera_gunner"),
            Some((SeatSocket::Camera, "gunner"))
        );
        assert_eq!(seat_socket_of("socket_head"), None);
    }
}
