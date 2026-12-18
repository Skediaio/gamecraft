//! The orders the game master gives with the mouse and the keys, as the parameters of the
//! engine's `gm.order`: the mode adds no rule, it only sends the command a script or an agent
//! sends, so the journal records and replays it. Numbers are rounded to centimetres, as the
//! command's own answers are, so a journal reads clean.

use gamecraft_world::EntityId;
use serde_json::{Value, json};

/// The formation of the next move or patrol: none (each goes to the point), or one of the
/// engine's three, around the point.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Formation {
    /// No formation: everyone to the point.
    #[default]
    None,
    /// Abreast across the heading, centred on the point.
    Line,
    /// An arrowhead behind the point.
    Wedge,
    /// One behind another towards the point.
    Column,
}

impl Formation {
    /// The formations in the order the key cycles them.
    pub const CYCLE: [Formation; 4] = [
        Formation::None,
        Formation::Line,
        Formation::Wedge,
        Formation::Column,
    ];

    /// The next formation of the cycle.
    pub fn next(self) -> Formation {
        let at = Self::CYCLE.iter().position(|f| *f == self).unwrap_or(0);
        let following = (at + 1) % Self::CYCLE.len();
        Self::CYCLE.get(following).copied().unwrap_or_default()
    }

    /// Its name as the command spells it; `None` for no formation.
    pub fn name(self) -> Option<&'static str> {
        match self {
            Formation::None => None,
            Formation::Line => Some("line"),
            Formation::Wedge => Some("wedge"),
            Formation::Column => Some("column"),
        }
    }

    /// Its name as a sentence says it.
    pub fn said(self) -> &'static str {
        self.name().unwrap_or("none")
    }
}

/// A number rounded to centimetres; not a number is 0.
pub fn round_cm(value: f64) -> f64 {
    if value.is_finite() {
        (value * 100.0).round() / 100.0
    } else {
        0.0
    }
}

/// The `entity` of an order over `ids`: the list of ids, as the command takes a list.
pub fn references(ids: &[EntityId]) -> Value {
    json!(ids.iter().map(|id| id.0).collect::<Vec<_>>())
}

/// The parameters of `gm.order` moving `ids` to the ground point `point`: `order: move`, the
/// point as `[x, z]`, the `formation` when there is one, and `path: nav` when the world has
/// ground to plan over (`nav`). Ids are characters: the command refuses anything else, so the
/// caller selects those ([`gamecraft_world::Entity::character`]).
pub fn move_order(ids: &[EntityId], point: [f64; 3], formation: Formation, nav: bool) -> Value {
    let [x, _, z] = point;
    let mut params = json!({
        "entity": references(ids),
        "order": "move",
        "point": [round_cm(x), round_cm(z)],
    });
    finish(&mut params, formation, nav);
    params
}

/// The parameters of `gm.order` sending `ids` on patrol along `route` (`[[x, z], ...]`).
pub fn patrol_order(
    ids: &[EntityId],
    route: &[[f64; 2]],
    formation: Formation,
    nav: bool,
) -> Value {
    let points: Vec<Value> = route
        .iter()
        .map(|&[x, z]| json!([round_cm(x), round_cm(z)]))
        .collect();
    let mut params = json!({
        "entity": references(ids),
        "order": "patrol",
        "route": points,
    });
    finish(&mut params, formation, nav);
    params
}

/// The parameters of `gm.order` holding `ids` where they stand.
pub fn hold_order(ids: &[EntityId], nav: bool) -> Value {
    let mut params = json!({
        "entity": references(ids),
        "order": "hold",
    });
    finish(&mut params, Formation::None, nav);
    params
}

/// The parameters of `gm.order` sending `ids` back to their posts, where they stand.
pub fn guard_order(ids: &[EntityId], nav: bool) -> Value {
    let mut params = json!({
        "entity": references(ids),
        "order": "guard",
    });
    finish(&mut params, Formation::None, nav);
    params
}

/// Puts the formation and the path into an order's parameters.
fn finish(params: &mut Value, formation: Formation, nav: bool) {
    let Some(object) = params.as_object_mut() else {
        return;
    };
    if let Some(name) = formation.name() {
        object.insert("formation".into(), json!(name));
    }
    if nav {
        object.insert("path".into(), json!("nav"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_formation_cycles_through_none_and_the_engine_s_three() {
        let mut f = Formation::default();
        assert_eq!(f, Formation::None);
        assert_eq!(f.name(), None);
        assert_eq!(f.said(), "none");
        let seen: Vec<Formation> = (0..5)
            .map(|_| {
                f = f.next();
                f
            })
            .collect();
        assert_eq!(
            seen,
            [
                Formation::Line,
                Formation::Wedge,
                Formation::Column,
                Formation::None,
                Formation::Line
            ]
        );
        assert_eq!(Formation::Wedge.name(), Some("wedge"));
        assert_eq!(Formation::Column.name(), Some("column"));
        assert_eq!(Formation::Line.said(), "line");
    }

    #[test]
    fn a_right_click_gives_a_move_order_with_the_formation_and_the_path() {
        let ids = [EntityId(3), EntityId(7)];
        let params = move_order(&ids, [10.0 / 3.0, 2.4567, -40.004], Formation::None, false);
        assert_eq!(
            params,
            json!({"entity": [3, 7], "order": "move", "point": [3.33, -40.0]})
        );
        let params = move_order(&ids, [0.0, 0.0, 0.0], Formation::Wedge, true);
        assert_eq!(
            params,
            json!({"entity": [3, 7], "order": "move", "point": [0.0, 0.0], "formation": "wedge", "path": "nav"})
        );
        // A patrol over the route, the same formation on every point, and a hold.
        let route = [[1.0, 2.0], [-3.5, 40.249]];
        assert_eq!(
            patrol_order(&ids, &route, Formation::Column, true),
            json!({"entity": [3, 7], "order": "patrol", "route": [[1.0, 2.0], [-3.5, 40.25]], "formation": "column", "path": "nav"})
        );
        assert_eq!(
            hold_order(&ids, false),
            json!({"entity": [3, 7], "order": "hold"})
        );
        assert_eq!(hold_order(&ids, true)["path"], json!("nav"));
        assert_eq!(
            guard_order(&ids, false),
            json!({"entity": [3, 7], "order": "guard"})
        );
        assert_eq!(guard_order(&ids, true)["path"], json!("nav"));
        // Not a number rounds to 0, as a click on nothing would never give.
        assert_eq!(round_cm(f64::NAN), 0.0);
        assert_eq!(round_cm(1.005), 1.0);
        assert_eq!(round_cm(-0.014), -0.01);
    }
}
