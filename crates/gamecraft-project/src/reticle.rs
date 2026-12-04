//! The reticle of an optic: what a node of a model's glTF declares in
//! `extras.gamecraft.reticle` ([`Reticle`]).
//!
//! A red-dot sight's dot is a collimated image: it appears at infinity along the sight's
//! line, and only through the lens. The model says where both are, on one node:
//!
//! ```json
//! {"name": "reticle", "translation": [0, 0.034, -0.039], "extras": {"gamecraft": {"reticle": {
//!   "shape": "dot", "radius_moa": 2, "color_srgb": [255, 40, 30], "brightness": 0.8,
//!   "aperture_m": 0.013}}}}
//! ```
//!
//! The node's origin is the centre of the lens and its -Z the sight's line (glTF's forward).
//! `aperture_m` is the lens's clear radius, metres in the asset's own axes; left out, it is
//! the node's scale: the smaller of the two axes of the lens's plane. Every other field left
//! out takes its default ([`DEFAULT_RADIUS_MOA`], [`DEFAULT_COLOR_SRGB`],
//! [`DEFAULT_BRIGHTNESS`]). A field that is broken is a warning that names it, and the nearest
//! value is used. A reticle that cannot be drawn (a shape that is not known, a lens without a
//! usable aperture, a declaration that is not an object) is a warning and none.
//!
//! What the lens is as a telescope is declared here too (`docs/design/held-weapon.md`,
//! *Magnification*; built 2026-12-04): `magnification` (1 to 50; left out, 1: a red dot
//! magnifies nothing), `field_of_view_deg` (the true vertical field, 1 to 120 degrees; left
//! out, the field comes from the magnification), `reticle_image` (a PNG of the pack with
//! alpha, its path inside `assets/`: the reticle, drawn fixed in the sight; then no dot is
//! drawn), `eyepiece_diameter_m` (2 mm to 10 cm) and `eye_relief_m` (0.01 to 1 m: the optic's
//! own; left out, the hold of the weapon gives it). Each is read into [`Lens`]; one out of
//! range or not a number is refused like the focus: said, and left out.
//! The focus through the optic is declared here too (`docs/design/held-weapon.md`, *Focus*):
//! `focus_zoom`, the share of the view's field of view left while the aim button is held past
//! a click (0.3 to 1; left out, 0.67, an estimate to be matched by a play test), and
//! `focus_steady`, the share of the weapon's sway left then (0 to 1; left out, 1: no change).
//! Either that is not a number in its range is refused: a warning names the field and the
//! default is used.
//!
//! Derived data, like the sockets: the host reads it in the walk that measures them
//! ([`crate::lod::declared`]) and lists it in `asset.list`; it is in no file of the world and
//! in nothing of the state hash, and nothing in the simulation moves for it. The renderer
//! draws the dot.

use gamecraft_math::DMat4;
use gamecraft_world::held::{
    EYE_RELIEF_MAX_M, EYE_RELIEF_MIN_M, EYEPIECE_DIAMETER_MAX_M, EYEPIECE_DIAMETER_MIN_M,
    FOCUS_STEADY_MAX, FOCUS_STEADY_MIN, FOCUS_ZOOM_DEFAULT, FOCUS_ZOOM_MAX, FOCUS_ZOOM_MIN, Focus,
    LENS_FIELD_OF_VIEW_MAX_DEG, LENS_FIELD_OF_VIEW_MIN_DEG, LENS_MAGNIFICATION_MAX,
    LENS_MAGNIFICATION_MIN, Lens,
};
use gamecraft_world::{MAX_ASSET_PATH_CHARS, is_image_path};
use serde_json::Value;

/// Most reticles one model declares; the ones beyond are ignored and said.
pub const MAX_RETICLES: usize = 8;
/// The radius of a dot the file leaves out, minutes of arc.
pub const DEFAULT_RADIUS_MOA: f64 = 2.0;
/// Smallest radius of a dot, minutes of arc (a quarter: smaller than a pixel in any view).
pub const MIN_RADIUS_MOA: f64 = 0.25;
/// Largest radius of a dot, minutes of arc (two degrees: a blob, not an aiming point).
pub const MAX_RADIUS_MOA: f64 = 120.0;
/// The colour of a dot the file leaves out, sRGB.
pub const DEFAULT_COLOR_SRGB: [u8; 3] = [255, 40, 30];
/// The brightness of a dot the file leaves out, 0 to 1.
pub const DEFAULT_BRIGHTNESS: f64 = 0.8;
/// Smallest clear radius of a lens, metres (2 mm across).
pub const MIN_APERTURE_M: f64 = 0.001;
/// Largest clear radius of a lens, metres (20 cm across).
pub const MAX_APERTURE_M: f64 = 0.1;
/// The key, in a node's `extras.gamecraft`, of the reticle it declares.
pub const RETICLE_KEY: &str = "reticle";
/// The key of GameCraft's declarations in a node's `extras`.
const SETTINGS_KEY: &str = "gamecraft";
/// The fields of a reticle, as a sentence lists them.
const FIELDS: [&str; 12] = [
    "shape",
    "radius_moa",
    "color_srgb",
    "brightness",
    "aperture_m",
    "focus_zoom",
    "focus_steady",
    "magnification",
    "field_of_view_deg",
    "reticle_image",
    "eyepiece_diameter_m",
    "eye_relief_m",
];

/// The shape of a reticle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// A round dot.
    Dot,
}

impl Shape {
    /// Its name in the file and in `asset.list`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Dot => "dot",
        }
    }

    /// The shape `name` names; `None` for anything else.
    pub fn of(name: &str) -> Option<Shape> {
        (name == "dot").then_some(Self::Dot)
    }
}

/// The reticle a node of a model declares: the dot of an optic, where its lens is and how it
/// is turned. Derived data the host measures ([`crate::inspect`]); never written to a file.
#[derive(Clone, Debug, PartialEq)]
pub struct Reticle {
    /// The node that declares it: its index in the file.
    pub node: usize,
    /// The node's name, empty when it has none.
    pub name: String,
    /// What it draws.
    pub shape: Shape,
    /// The radius of the dot, minutes of arc: an angle, so it covers the same share of the
    /// view at every distance (2 minutes of arc is 5.8 cm at 100 m).
    pub radius_moa: f64,
    /// The dot's colour, sRGB.
    pub color_srgb: [u8; 3],
    /// The dot's brightness, 0 to 1.
    pub brightness: f64,
    /// The clear radius of the lens, metres in the asset's own axes: the dot is seen while
    /// the eye is within it.
    pub aperture_m: f64,
    /// The node's frame in the asset's own axes, column-major: its origin is the centre of
    /// the lens, its -Z the sight's line and its x and y the axes of the lens's plane.
    pub frame: [f64; 16],
    /// How the view focuses through the optic while the aim button is held past a click:
    /// its `focus_zoom` and `focus_steady`, the defaults for what it leaves out.
    pub focus: Focus,
    /// What the lens is as a telescope: its magnification, its true field, the image of its
    /// reticle, its eyepiece and its own eye relief ([`gamecraft_world::held::Lens`]); every
    /// field at its default (nothing declared) when the reticle says none of them.
    pub lens: Lens,
}

impl Reticle {
    /// The centre of the lens, metres in the asset's own axes.
    pub fn centre(&self) -> [f64; 3] {
        DMat4::from_cols_array(&self.frame)
            .w_axis
            .truncate()
            .to_array()
    }

    /// The sight's line: a unit vector in the asset's own axes (the node's -Z). `None` when
    /// the node's frame has no such axis (flat along it, or not made of finite numbers).
    pub fn axis(&self) -> Option<[f64; 3]> {
        let z = DMat4::from_cols_array(&self.frame).z_axis.truncate();
        // No negative zero in an answer.
        Some(
            (-z.try_normalize()?)
                .to_array()
                .map(|v| if v == 0.0 { 0.0 } else { v }),
        )
    }
}

/// What a node declares for its reticle, before the walk gives it its frame.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Setting {
    pub shape: Shape,
    pub radius_moa: f64,
    pub color_srgb: [u8; 3],
    pub brightness: f64,
    pub aperture_m: f64,
    pub focus: Focus,
    pub lens: Lens,
}

/// A JSON value in a few words.
fn short(value: &Value) -> String {
    value.to_string().chars().take(40).collect()
}

/// The fields of a reticle as a sentence lists them: `` `shape`, `radius_moa`, ... ``.
fn fields() -> String {
    FIELDS.join("`, `")
}

/// How a sentence names a node: `node 3 (\`lens\`)`, or its index alone when it has no name.
fn who(node: &str, index: usize) -> String {
    if node.is_empty() {
        format!("node {index}")
    } else {
        format!("node {index} (`{node}`)")
    }
}

/// The lens's clear radius as the node's scale gives it, metres in the asset's own axes: the
/// smaller of the two axes of the lens's plane (the node's x and y). `None` when either is not
/// a finite number above zero.
pub(crate) fn aperture_from_scale(frame: &[f64; 16]) -> Option<f64> {
    let m = DMat4::from_cols_array(frame);
    let (x, y) = (m.x_axis.truncate().length(), m.y_axis.truncate().length());
    (x.is_finite() && y.is_finite() && x > 0.0 && y > 0.0).then_some(x.min(y))
}

/// The reticle the node `index` (`node`: its name, empty when it has none) declares in the
/// `extras` of its node (`extras.gamecraft.reticle`): `None` when it declares none. A field
/// that is broken is a sentence in `warnings` and the nearest value is used; a reticle that
/// cannot be drawn is a sentence in `warnings` and `None`. `scale_m` is the lens's radius as
/// the node's scale gives it ([`aperture_from_scale`]), for a file that leaves `aperture_m`
/// out.
pub(crate) fn read(
    extras: Option<&Value>,
    node: &str,
    index: usize,
    scale_m: Option<f64>,
    warnings: &mut Vec<String>,
) -> Option<Setting> {
    let declared = extras
        .and_then(|e| e.get(SETTINGS_KEY))
        .and_then(|g| g.get(RETICLE_KEY))?;
    let who = who(node, index);
    let start = format!("{who}: extras.{SETTINGS_KEY}.{RETICLE_KEY}");
    let Value::Object(entries) = declared else {
        warnings.push(format!(
            "{start} is {}, not an object with `{}`; no reticle is drawn on this node",
            short(declared),
            fields()
        ));
        return None;
    };
    let mut setting = Setting {
        shape: Shape::Dot,
        radius_moa: DEFAULT_RADIUS_MOA,
        color_srgb: DEFAULT_COLOR_SRGB,
        brightness: DEFAULT_BRIGHTNESS,
        aperture_m: f64::NAN,
        focus: Focus::default(),
        lens: Lens::PLAIN,
    };
    // The sentence of a broken field `key`, as `number` and `colour` want it: they give what
    // is wrong and what is used.
    let said = |warnings: &mut Vec<String>, key: &str, text: String| {
        warnings.push(format!("{start}.{key}{text}"));
    };
    for (key, value) in entries {
        match key.as_str() {
            "shape" => {
                let Some(shape) = value.as_str().and_then(Shape::of) else {
                    said(
                        warnings,
                        key,
                        format!(
                            " is {}, not \"{}\"; no reticle is drawn on this node",
                            short(value),
                            Shape::Dot.name()
                        ),
                    );
                    return None;
                };
                setting.shape = shape;
            }
            "radius_moa" => {
                setting.radius_moa = number(
                    value,
                    MIN_RADIUS_MOA,
                    MAX_RADIUS_MOA,
                    DEFAULT_RADIUS_MOA,
                    &mut |text| said(warnings, key, text),
                );
            }
            "color_srgb" => {
                setting.color_srgb = colour(value, &mut |text| said(warnings, key, text));
            }
            "brightness" => {
                setting.brightness = number(value, 0.0, 1.0, DEFAULT_BRIGHTNESS, &mut |text| {
                    said(warnings, key, text)
                });
            }
            "aperture_m" => {
                let aperture = value
                    .as_f64()
                    .filter(|v| v.is_finite() && (MIN_APERTURE_M..=MAX_APERTURE_M).contains(v));
                let Some(aperture) = aperture else {
                    said(
                        warnings,
                        key,
                        format!(
                            " is {}, not between {MIN_APERTURE_M} and {MAX_APERTURE_M} (a lens 2 mm \
                             to 20 cm across); no reticle is drawn on this node",
                            short(value)
                        ),
                    );
                    return None;
                };
                setting.aperture_m = aperture;
            }
            "focus_zoom" => {
                setting.focus.zoom = focus_number(
                    value,
                    FOCUS_ZOOM_MIN,
                    FOCUS_ZOOM_MAX,
                    FOCUS_ZOOM_DEFAULT,
                    &mut |text| said(warnings, key, text),
                );
            }
            "focus_steady" => {
                setting.focus.steady = focus_number(
                    value,
                    FOCUS_STEADY_MIN,
                    FOCUS_STEADY_MAX,
                    FOCUS_STEADY_MAX,
                    &mut |text| said(warnings, key, text),
                );
            }
            // The telescope (`docs/design/held-weapon.md`, *Magnification*): each field is
            // refused when it is not a number in its range, said, and left out.
            "magnification" => {
                setting.lens.magnification = focus_number(
                    value,
                    LENS_MAGNIFICATION_MIN,
                    LENS_MAGNIFICATION_MAX,
                    LENS_MAGNIFICATION_MIN,
                    &mut |text| said(warnings, key, text),
                );
            }
            "field_of_view_deg" => {
                setting.lens.field_of_view_deg = Some(focus_number(
                    value,
                    LENS_FIELD_OF_VIEW_MIN_DEG,
                    LENS_FIELD_OF_VIEW_MAX_DEG,
                    f64::NAN,
                    &mut |text| said(warnings, key, text),
                ))
                .filter(|f| f.is_finite());
            }
            "eyepiece_diameter_m" => {
                setting.lens.eyepiece_diameter_m = Some(focus_number(
                    value,
                    EYEPIECE_DIAMETER_MIN_M,
                    EYEPIECE_DIAMETER_MAX_M,
                    f64::NAN,
                    &mut |text| said(warnings, key, text),
                ))
                .filter(|d| d.is_finite());
            }
            "eye_relief_m" => {
                setting.lens.eye_relief_m = Some(focus_number(
                    value,
                    EYE_RELIEF_MIN_M,
                    EYE_RELIEF_MAX_M,
                    f64::NAN,
                    &mut |text| said(warnings, key, text),
                ))
                .filter(|r| r.is_finite());
            }
            "reticle_image" => {
                let image = value.as_str().filter(|image| {
                    image.len() <= MAX_ASSET_PATH_CHARS
                        && is_image_path(image)
                        && image.ends_with(".png")
                });
                match image {
                    Some(image) => setting.lens.reticle_image = Some(image.to_string()),
                    None => said(
                        warnings,
                        key,
                        format!(
                            " is {}, not the path of a .png inside the pack's assets/ (for example \
                             \"ui/reticles/crosshair.png\"); no reticle image is drawn",
                            short(value)
                        ),
                    ),
                }
            }
            other => warnings.push(format!(
                "{who}: `extras.{SETTINGS_KEY}.{RETICLE_KEY}.{other}` is not known; read are `{}`",
                fields()
            )),
        }
    }
    if setting.aperture_m.is_nan() {
        let from_scale = scale_m.filter(|s| (MIN_APERTURE_M..=MAX_APERTURE_M).contains(s));
        // A telescope without `aperture_m` has the lens of its eyepiece: the eye looks
        // through that.
        let from_scale = from_scale.or(setting
            .lens
            .eyepiece_diameter_m
            .map(|d| d * 0.5)
            .filter(|s| (MIN_APERTURE_M..=MAX_APERTURE_M).contains(s)));
        let Some(aperture) = from_scale else {
            let given = scale_m.map_or("nothing".to_string(), |s| format!("{s} m"));
            said(
                warnings,
                "aperture_m",
                format!(
                    " is left out and the node's scale gives {given}, not between \
                     {MIN_APERTURE_M} and {MAX_APERTURE_M} (a lens 2 mm to 20 cm across); give the \
                     lens's clear radius in `aperture_m`; no reticle is drawn on this node"
                ),
            );
            return None;
        };
        setting.aperture_m = aperture;
    }
    Some(setting)
}

/// The number of a focus field (`focus_zoom`, `focus_steady`) or of the telescope's: one from
/// `low` to `high` as it is; anything else, not a number or out of range, is **refused** and
/// `default` is used, with a sentence through `said` (a zoom that is not a share of the view is
/// a slip, not a wish). `f64::NAN` as the default leaves the field out.
fn focus_number(
    value: &Value,
    low: f64,
    high: f64,
    default: f64,
    said: &mut impl FnMut(String),
) -> f64 {
    match value
        .as_f64()
        .filter(|v| v.is_finite() && (low..=high).contains(v))
    {
        Some(v) => v,
        None => {
            said(if default.is_nan() {
                format!(
                    " is {}, not a number from {low} to {high}; it is left out",
                    short(value)
                )
            } else {
                format!(
                    " is {}, not a number from {low} to {high}; {default} (the default) is used",
                    short(value)
                )
            });
            default
        }
    }
}

/// The number a field declares: one from `low` to `high` as it is; one beyond them the nearest
/// bound, with a sentence through `said`; anything else `default`, with a sentence.
fn number(value: &Value, low: f64, high: f64, default: f64, said: &mut impl FnMut(String)) -> f64 {
    let Some(v) = value.as_f64().filter(|v| v.is_finite()) else {
        said(format!(
            " is {}, not a number; {default} (the default) is used",
            short(value)
        ));
        return default;
    };
    if v < low {
        said(format!(" is {v}, less than {low}; {low} is used"));
        low
    } else if v > high {
        said(format!(" is {v}, more than {high}; {high} is used"));
        high
    } else {
        v
    }
}

/// The colour a field declares: `[r, g, b]`, three whole numbers 0 to 255; anything else the
/// default, with a sentence through `said`.
fn colour(value: &Value, said: &mut impl FnMut(String)) -> [u8; 3] {
    let read = value.as_array().filter(|l| l.len() == 3).and_then(|l| {
        let mut out = [0u8; 3];
        for (slot, v) in out.iter_mut().zip(l) {
            *slot = u8::try_from(v.as_u64()?).ok()?;
        }
        Some(out)
    });
    read.unwrap_or_else(|| {
        said(format!(
            " is {}, not [r, g, b] of three whole numbers 0 to 255; {} (the default) is used",
            short(value),
            DEFAULT_COLOR_SRGB
                .iter()
                .map(u8::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        ));
        DEFAULT_COLOR_SRGB
    })
}
