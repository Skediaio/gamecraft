//! Expressions of triggers (`docs/design/scenarios.md`, *Expressions*): the `if` of a trigger
//! and the parameters of its commands may be the text of an expression, evaluated while
//! playing against the running world.
//!
//! One Rhai engine behind this facade (M5 step 1; `docs/decisions.md`, 2026-11-29,
//! *Scripting*):
//!
//! - No package of Rhai's maths, whose sines, powers and logarithms call the platform's
//!   library: every transcendental function here is one call of [`gamecraft_math::Portable`],
//!   the rest are exact operations, and `**` (the platform's `powf`) is refused: write `pow`.
//!   The same expression gives the same bits natively and in the browser (`cargo xtask
//!   wasm-hash`, the scenario `expressions`).
//! - An expression only: no statement, no loop, no function, no `eval`, nothing printed.
//! - Bounded by named constants: [`MAX_EXPR_OPERATIONS`] (Rhai's operations counter), the
//!   depth, the size of a string, the items of an array or a map an expression may build, and
//!   the length of its text ([`MAX_EXPR_CHARS`]). Over a limit is an error, never a hang.
//! - `$who` and `$target` are the entities of the event; `variable("name")` reads a variable;
//!   `health`, `position`, `distance`, `ground`, `wind` and `count` read the running world, read-only,
//!   and resolve an entity as the commands do (its id, or its name as `entity.get` takes it).
//! - The result is a number, `true` or `false`, or a text. A number that is not finite is
//!   refused, and so is a result of another kind where a number, a boolean or a text is
//!   expected.
//!
//! An [`Evaluator`] holds the engine and the snapshot of the world its functions read (a
//! [`Host`]): a copy of the running world (whose entities are shared with the session's, so a
//! copy costs nothing in proportion to the world), swapped in before each evaluation. The
//! engine is built the first time a pass of triggers needs one; its pure half, the arithmetic
//! and logic of Rhai and the functions below, is one module per thread, built once.
//!
//! Errors are sentences with the place: `(line 1, column 8)`, counted in characters as Rhai
//! does. [`check`] is the query `expr.check`: it parses, lists the functions and names an
//! expression uses, and refuses what it does not have before a tick runs it.

use crate::session::Session;
use crate::spec::{CommandSpec, ParamType, excerpt, nearest};
use gamecraft_math::Portable;
use gamecraft_sim::Treating;
use gamecraft_world::limits::MAX_EXPR_CHARS;
use gamecraft_world::{Condition, EntityId, VarValue, When, World};
use rhai::packages::{ArithmeticPackage, LogicPackage, Package};
use rhai::{
    Array, Dynamic, Engine, EvalAltResult, INT, ImmutableString, Module, OptimizationLevel,
    Position, Scope, Shared,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard};

#[path = "expr_script.rs"]
mod script;

pub(crate) use script::{ScriptError, check_script, evaluate_script};

/// Most operations one expression may cost (Rhai's counter: about one per expression node,
/// operator and call; a sum of ten terms costs twenty). A text of [`MAX_EXPR_CHARS`]
/// characters within the depth limit cannot reach it: it is the backstop for when statements
/// and loops come (M5 step 2).
pub(crate) const MAX_EXPR_OPERATIONS: u64 = 10_000;
/// How deep an expression may nest (Rhai's expression depth): 31 calls or parentheses in a
/// row, or about 60 terms in a sum.
pub(crate) const MAX_EXPR_DEPTH: usize = 64;
/// Most bytes of one string an expression may build.
pub(crate) const MAX_EXPR_STRING_BYTES: usize = 8192;
/// Most items of one array or map an expression may build.
pub(crate) const MAX_EXPR_ITEMS: usize = 64;

/// `$who` inside an expression: the entity that caused the event.
pub(crate) const WHO: &str = "$who";
/// `$target` inside an expression: the entity the event was about.
pub(crate) const TARGET: &str = "$target";
/// The names `$who` and `$target` are bound to: the same length, so every place in the
/// text is where it was.
const WHO_NAME: &str = "who_";
const TARGET_NAME: &str = "target_";

/// The functions an expression may call. The arithmetic and logic of Rhai come besides (`+`,
/// `-`, `*`, `/`, `%`, the comparisons, `&&`, `||`, `!`, `abs`, `sign`, `is_zero`, `is_odd`,
/// `is_even`), all exact.
pub(crate) const FUNCTIONS: &[(&str, &str)] = &[
    (
        "pow",
        "pow(x, y): x to the y; whole numbers give a whole number",
    ),
    ("sqrt", "sqrt(x)"),
    ("sin", "sin(x): sine of x radians"),
    ("cos", "cos(x)"),
    ("tan", "tan(x)"),
    ("asin", "asin(x): NaN outside -1 to 1 (refused as a result)"),
    ("acos", "acos(x)"),
    ("atan", "atan(x)"),
    (
        "atan2",
        "atan2(y, x): the angle of the point (x, y), in radians",
    ),
    ("hypot", "hypot(x, y): sqrt(x^2 + y^2)"),
    ("ln", "ln(x)"),
    ("exp", "exp(x): e to the x"),
    ("to_degrees", "to_degrees(x): radians to degrees"),
    ("to_radians", "to_radians(x): degrees to radians"),
    ("min", "min(a, b)"),
    ("max", "max(a, b)"),
    (
        "clamp",
        "clamp(x, lo, hi): x, not below lo and not above hi",
    ),
    ("floor", "floor(x)"),
    ("ceil", "ceil(x)"),
    (
        "round",
        "round(x): the nearest whole number, away from zero at .5",
    ),
    (
        "whole",
        "whole(x): x as a whole number, for an index or a loop's end; an error when x is not \
         one (a variable's number comes back a real)",
    ),
    (
        "text",
        "text(x): a number, a boolean or a text as a text, to join with `+`: \"r\" + text(3) \
         is \"r3\", a variable's name by index",
    ),
    (
        "variable",
        "variable(\"name\"): the value of a variable (a number, a boolean or a text)",
    ),
    (
        "health",
        "health(entity): the health of an entity with `health`",
    ),
    (
        "position",
        "position(entity): its position as [x, y, z]; position(e)[1] is its height",
    ),
    (
        "distance",
        "distance(a, b): metres between two entities, two [x, y, z] points, or one of each",
    ),
    ("ground", "ground(x, z): the height of the ground at [x, z]"),
    (
        "wind",
        "wind(): the world's wind as [x, y, z] in m/s, the way the air moves (wind()[0] \
         along +x, wind()[2] along +z; nothing vertical)",
    ),
    ("count", "count(\"tag\"): how many characters have the tag"),
    (
        "action",
        "action(entity, \"name\"): the value of an action a pack declares for a character: 1 \
         for a button that is on, an axis's value, 0 when it is off",
    ),
    (
        "action_went_on",
        "action_went_on(entity, \"name\"): whether the action turned on in this tick",
    ),
    (
        "held",
        "held(entity): the id of the rigid body a character holds in its hands, 0 when it \
        holds none",
    ),
    (
        "id",
        "id(entity): the entity's id, to compare with held(entity)",
    ),
    (
        "record",
        "record(\"name\"): the value of a record of the player's runs beside the world \
        (record.set: a best time, a score); an error when there is none, so has_record says \
        first",
    ),
    (
        "has_record",
        "has_record(\"name\"): 1 when the record is there, 0 when it is not",
    ),
    (
        "speed",
        "speed(entity): how fast the entity's rigid body moves, in m/s; 0 for an entity \
        without a body and while nobody plays",
    ),
    (
        "tilt",
        "tilt(entity): how far it leans from upright, in degrees: 0 upright, 90 on its side, \
        180 upside down",
    ),
    (
        "load",
        "load(entity): the cubic metres of soil its `load` holds (a bucket's, a truck's body, \
         a barrow's); 0 when it holds none",
    ),
    (
        "loose_soil",
        "loose_soil(x, z, radius_m): the cubic metres of loose soil lying on the ground within \
         radius_m of [x, z], as the soil layer has it (a heap tipped there)",
    ),
    (
        "facing",
        "facing(entity): the way its front points as [x, y, z], a vector of length 1 (its \
         [0, 0, -1] turned to the world: [0, 0, -1] points north, [1, 0, 0] east)",
    ),
    (
        "worst_zone",
        "worst_zone(entity): the zone of the character that bleeds most now, as its body \
         names it; \"\" while no zone bleeds",
    ),
    (
        "worst_bleeding",
        "worst_bleeding(entity): how fast that zone bleeds, in mL/min; 0 while no zone bleeds",
    ),
    (
        "blood_lost",
        "blood_lost(entity): how much blood the character has lost to its wounds, in mL, as \
         sim.state says it (blood_lost_ml); 0 while it does not bleed",
    ),
    (
        "wounds",
        "wounds(entity): how many zones of the character bleed now",
    ),
    (
        "zone_treated",
        "zone_treated(entity, \"zone\"): 1 when a tourniquet or a dressing is on the zone, 0 \
         when none is or the zone is not recorded",
    ),
    (
        "treating",
        "treating(entity): the id of the character applying a treatment to this one, 0 while \
         none is",
    ),
    (
        "treating_kind",
        "treating_kind(entity): what is applied to the character (tourniquet, dressing, \
         splint, heal, revive); \"\" while nothing is",
    ),
    (
        "treating_zone",
        "treating_zone(entity): the zone of the character a treatment is applied to; \"\" \
         while nothing is, and for a heal",
    ),
    (
        "treating_progress",
        "treating_progress(entity): how far the treatment applied to the character is, 0 to 1; \
         0 while none is",
    ),
    (
        "applying",
        "applying(entity): the id of the character this one applies a treatment to, 0 while it \
         applies none",
    ),
    (
        "applying_kind",
        "applying_kind(entity): what the character applies (tourniquet, dressing, splint, heal, \
         revive); \"\" while it applies nothing",
    ),
    (
        "applying_zone",
        "applying_zone(entity): the zone the character applies its treatment to; \"\" while it \
         applies none, and for a heal",
    ),
    (
        "applying_progress",
        "applying_progress(entity): how far the treatment the character applies is, 0 to 1; 0 \
         while it applies none",
    ),
];

/// What Rhai's arithmetic and logic packages register, besides the operators: exact
/// operations, available to every expression.
const PACKAGE_FUNCTIONS: &[&str] = &["abs", "sign", "is_zero", "is_odd", "is_even"];

/// The symbols an expression does not have: `**` is the platform's `powf` under Rhai's
/// fast operators (write `pow`), and the rest are statements, or ways to run text as code
/// or to print.
const DISABLED_SYMBOLS: &[&str] = &[
    "**",
    "**=",
    "eval",
    "Fn",
    "call",
    "curry",
    "is_def_fn",
    "is_def_var",
    "if",
    "switch",
    "try",
    "throw",
    "import",
    "export",
    "this",
    "print",
    "debug",
];

/// The event's `$who` when it has none, and its `$target` then: values of types nothing
/// else has, so a function can name the one it was handed.
#[derive(Clone, Copy, Debug)]
struct NoWho;
#[derive(Clone, Copy, Debug)]
struct NoTarget;

// ---------------------------------------------------------------------------------------------
// The result of an expression

/// What an expression gave, or why that is not a value a parameter takes.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Outcome {
    /// A whole number.
    Int(i64),
    /// A number, finite or not ([`Outcome::to_number`] refuses the others).
    Float(f64),
    /// `true` or `false`.
    Bool(bool),
    /// A text.
    Text(String),
    /// Something else: "an array", "a map", "a character", "a function", "the unit `()`".
    Other(&'static str),
}

impl Outcome {
    /// The result as a sentence names it: `2`, `2.5`, `` `true` ``, `"two"`.
    pub(crate) fn describe(&self) -> String {
        match self {
            Outcome::Int(n) => n.to_string(),
            Outcome::Float(x) => format!("{x}"),
            Outcome::Bool(b) => format!("`{b}`"),
            Outcome::Text(s) => format!("{s:?}"),
            Outcome::Other(what) => what.to_string(),
        }
    }

    /// A number: the same whole number for a whole one, else the float. Not finite, or not a
    /// number at all, is an error.
    pub(crate) fn to_number(&self, whole: bool) -> Result<Value, String> {
        match self {
            Outcome::Int(n) => Ok(json!(n)),
            Outcome::Float(x) => {
                if !x.is_finite() {
                    return Err(non_finite(*x));
                }
                if whole {
                    if x.fract() != 0.0 || x.abs() > 9_007_199_254_740_992.0 {
                        return Err(format!(
                            "the result is {}, not a whole number",
                            self.describe()
                        ));
                    }
                    return Ok(json!(*x as i64));
                }
                match serde_json::Number::from_f64(*x) {
                    Some(n) => Ok(Value::Number(n)),
                    None => Err(non_finite(*x)),
                }
            }
            other => Err(format!("the result is {}, not a number", other.describe())),
        }
    }

    /// `true` or `false`.
    pub(crate) fn to_bool(&self) -> Result<bool, String> {
        match self {
            Outcome::Bool(b) => Ok(*b),
            other => Err(format!(
                "the result is {}, not `true` or `false`",
                other.describe()
            )),
        }
    }

    /// A number, a boolean or a text: what a parameter of any value takes.
    pub(crate) fn to_json(&self) -> Result<Value, String> {
        match self {
            Outcome::Bool(b) => Ok(json!(b)),
            Outcome::Text(s) => Ok(json!(s)),
            number => number.to_number(false),
        }
    }
}

/// `the result is not a finite number (inf)`.
fn non_finite(x: f64) -> String {
    format!("the result is not a finite number ({x})")
}

fn read_outcome(value: &Dynamic) -> Outcome {
    if value.is_int()
        && let Ok(n) = value.as_int()
    {
        return Outcome::Int(n);
    }
    if value.is_float()
        && let Ok(x) = value.as_float()
    {
        return Outcome::Float(x);
    }
    if value.is_bool()
        && let Ok(b) = value.as_bool()
    {
        return Outcome::Bool(b);
    }
    if value.is_string()
        && let Ok(text) = value.clone().into_string()
    {
        return Outcome::Text(text);
    }
    Outcome::Other(if value.is_unit() {
        "the unit `()`"
    } else if value.is_char() {
        "a character"
    } else if value.is_array() {
        "an array"
    } else if value.is_map() {
        "a map"
    } else if value.is::<NoWho>() || value.is::<NoTarget>() {
        "nothing: the event has no such entity"
    } else {
        "a function"
    })
}

// ---------------------------------------------------------------------------------------------
// The pure half: one module per thread

thread_local! {
    static PURE: Shared<Module> = pure_module();
}

/// Registers a fallible native function that cannot fail.
macro_rules! pure {
    ($m:ident, $name:literal, $ret:ty, |$($arg:ident : $ty:ty),*| $body:expr) => {
        $m.set_native_fn($name, |$($arg: $ty),*| -> Result<$ret, Box<EvalAltResult>> {
            Ok($body)
        });
    };
}

/// A transcendental function of one argument, through `Portable`: a float, or a whole number
/// taken as one.
macro_rules! portable {
    ($m:ident, $name:literal, $method:ident) => {
        pure!($m, $name, f64, |x: f64| x.$method());
        pure!($m, $name, f64, |x: INT| (x as f64).$method());
    };
}

/// A function of two numbers through `Portable`, in each mix of whole and real.
macro_rules! portable2 {
    ($m:ident, $name:literal, |$a:ident, $b:ident| $body:expr) => {
        pure!($m, $name, f64, |$a: f64, $b: f64| $body);
        pure!($m, $name, f64, |$a: f64, $b: INT| {
            let $b = $b as f64;
            $body
        });
        pure!($m, $name, f64, |$a: INT, $b: f64| {
            let $a = $a as f64;
            $body
        });
        pure!($m, $name, f64, |$a: INT, $b: INT| {
            let ($a, $b) = ($a as f64, $b as f64);
            $body
        });
    };
}

/// `x` to the power `n`, both whole: exact, and an error on overflow instead of a wrap.
fn whole_pow(x: INT, n: INT) -> Result<INT, Box<EvalAltResult>> {
    let overflow = || arithmetic("integer overflow in pow");
    if n < 0 {
        return Err(arithmetic(
            "pow(x, y) of two whole numbers needs y from 0; write the exponent as a real \
             (pow(2.0, -1.0)) for a negative one",
        ));
    }
    let mut result: INT = 1;
    let mut base = x;
    let mut n = n;
    while n > 0 {
        if n & 1 == 1 {
            result = result.checked_mul(base).ok_or_else(overflow)?;
        }
        n >>= 1;
        if n > 0 {
            base = base.checked_mul(base).ok_or_else(overflow)?;
        }
    }
    Ok(result)
}

/// `whole(x)` of a real: the whole number it is, for an array's index or a loop's end, which
/// take whole numbers only (a variable's number comes back a real). A real that is not a
/// whole number, or one a whole number cannot hold, is an error, never a truncation: write
/// `whole(floor(x))` to round down.
fn whole_real(x: f64) -> Result<INT, Box<EvalAltResult>> {
    const WHOLE_LIMIT: f64 = 9_223_372_036_854_775_808.0;
    if !x.is_finite() || x.fract() != 0.0 || !(-WHOLE_LIMIT..WHOLE_LIMIT).contains(&x) {
        return Err(arithmetic(&format!(
            "{x} is not a whole number a whole can hold; whole(x) takes one (write \
             whole(floor(x)) to round down)"
        )));
    }
    Ok(x as INT)
}

/// `text(x)` of a real: a whole number without decimals, else as Rust writes it shortest
/// (the same on every platform: no library of the platform's).
fn text_real(x: f64) -> Result<ImmutableString, Box<EvalAltResult>> {
    if !x.is_finite() {
        return Err(runtime(format!(
            "{x} is not a finite number: text(x) takes one"
        )));
    }
    Ok(ImmutableString::from(
        if x.fract() == 0.0 && x.abs() < 1e15 {
            format!("{x:.0}")
        } else {
            format!("{x}")
        },
    ))
}

/// Rhai's arithmetic and logic, and the functions of [`FUNCTIONS`] that need no world.
fn pure_module() -> Shared<Module> {
    let mut m = Module::new();
    ArithmeticPackage::init(&mut m);
    LogicPackage::init(&mut m);

    portable!(m, "sin", psin);
    portable!(m, "cos", pcos);
    portable!(m, "tan", ptan);
    portable!(m, "asin", pasin);
    portable!(m, "acos", pacos);
    portable!(m, "atan", patan);
    portable!(m, "ln", pln);
    portable!(m, "exp", pexp);
    portable2!(m, "atan2", |y, x| y.patan2(x));
    portable2!(m, "hypot", |x, y| x.phypot(y));
    // Three of the four mixes of `pow`: the whole one stays whole.
    pure!(m, "pow", f64, |x: f64, y: f64| x.ppowf(y));
    pure!(m, "pow", f64, |x: f64, y: INT| x.ppowf(y as f64));
    pure!(m, "pow", f64, |x: INT, y: f64| (x as f64).ppowf(y));
    m.set_native_fn("pow", whole_pow);
    m.set_native_fn("whole", whole_real);
    pure!(m, "whole", INT, |x: INT| x);
    // A number, a boolean or a text becomes a text with `text`, to join with the `+` texts
    // have (Rhai's own, kept within [`MAX_EXPR_STRING_BYTES`] by the engine's string limit);
    // the rest of its string package is not loaded, so nothing of the platform's formatting
    // or parsing comes with it.
    m.set_native_fn("text", text_real);
    pure!(m, "text", ImmutableString, |x: INT| ImmutableString::from(
        x.to_string()
    ));
    pure!(m, "text", ImmutableString, |x: bool| ImmutableString::from(
        if x { "true" } else { "false" }
    ));
    pure!(m, "text", ImmutableString, |x: ImmutableString| x);

    // `sqrt`, `floor`, `ceil` and `round` are exact (IEEE 754), so the standard's are the
    // same bits on every platform.
    pure!(m, "sqrt", f64, |x: f64| x.sqrt());
    pure!(m, "sqrt", f64, |x: INT| (x as f64).sqrt());
    pure!(m, "floor", f64, |x: f64| x.floor());
    pure!(m, "floor", INT, |x: INT| x);
    pure!(m, "ceil", f64, |x: f64| x.ceil());
    pure!(m, "ceil", INT, |x: INT| x);
    pure!(m, "round", f64, |x: f64| x.round());
    pure!(m, "round", INT, |x: INT| x);
    // Radians and degrees: one multiplication by a constant each, as the standard does.
    pure!(m, "to_degrees", f64, |x: f64| x
        * (180.0 / std::f64::consts::PI));
    pure!(m, "to_degrees", f64, |x: INT| (x as f64)
        * (180.0 / std::f64::consts::PI));
    pure!(m, "to_radians", f64, |x: f64| x
        * (std::f64::consts::PI / 180.0));
    pure!(m, "to_radians", f64, |x: INT| (x as f64)
        * (std::f64::consts::PI / 180.0));

    pure!(m, "min", INT, |a: INT, b: INT| INT::min(a, b));
    pure!(m, "max", INT, |a: INT, b: INT| INT::max(a, b));
    pure!(m, "min", f64, |a: f64, b: f64| a.min(b));
    pure!(m, "min", f64, |a: f64, b: INT| a.min(b as f64));
    pure!(m, "min", f64, |a: INT, b: f64| (a as f64).min(b));
    pure!(m, "max", f64, |a: f64, b: f64| a.max(b));
    pure!(m, "max", f64, |a: f64, b: INT| a.max(b as f64));
    pure!(m, "max", f64, |a: INT, b: f64| (a as f64).max(b));

    pure!(m, "clamp", INT, |x: INT, lo: INT, hi: INT| {
        if x > hi {
            hi
        } else if x < lo {
            lo
        } else {
            x
        }
    });
    pure!(m, "clamp", f64, |x: f64, lo: f64, hi: f64| clamp(x, lo, hi));
    pure!(m, "clamp", f64, |x: f64, lo: f64, hi: INT| clamp(
        x, lo, hi as f64
    ));
    pure!(m, "clamp", f64, |x: f64, lo: INT, hi: f64| clamp(
        x, lo as f64, hi
    ));
    pure!(m, "clamp", f64, |x: f64, lo: INT, hi: INT| clamp(
        x, lo as f64, hi as f64
    ));
    pure!(m, "clamp", f64, |x: INT, lo: f64, hi: f64| clamp(
        x as f64, lo, hi
    ));
    pure!(m, "clamp", f64, |x: INT, lo: f64, hi: INT| clamp(
        x as f64, lo, hi as f64
    ));
    pure!(m, "clamp", f64, |x: INT, lo: INT, hi: f64| clamp(
        x as f64, lo as f64, hi
    ));

    Shared::new(m)
}

/// `clamp` without the standard's panic when `lo > hi`: then `hi`.
fn clamp(x: f64, lo: f64, hi: f64) -> f64 {
    if x > hi {
        hi
    } else if x < lo {
        lo
    } else {
        x
    }
}

fn arithmetic(message: &str) -> Box<EvalAltResult> {
    EvalAltResult::ErrorArithmetic(message.to_string(), Position::NONE).into()
}

fn runtime(message: String) -> Box<EvalAltResult> {
    EvalAltResult::ErrorRuntime(message.into(), Position::NONE).into()
}

/// A new engine over the pure module, with the limits and without the symbols: `with_host`
/// adds the functions that read the world.
fn plain_engine() -> Engine {
    pure_engine(false)
}

fn pure_engine(statements: bool) -> Engine {
    let mut engine = Engine::new_raw();
    PURE.with(|pure| engine.register_global_module(pure.clone()));
    engine.set_optimization_level(OptimizationLevel::None);
    engine.set_max_operations(MAX_EXPR_OPERATIONS);
    engine.set_max_expr_depths(MAX_EXPR_DEPTH);
    engine.set_max_string_size(MAX_EXPR_STRING_BYTES);
    engine.set_max_array_size(MAX_EXPR_ITEMS);
    engine.set_max_map_size(MAX_EXPR_ITEMS);
    for symbol in DISABLED_SYMBOLS {
        if !statements || *symbol != "if" {
            engine.disable_symbol(*symbol);
        }
    }
    engine
}

// ---------------------------------------------------------------------------------------------
// The host: what the functions read

/// A snapshot of the running world for the functions of an expression: read-only.
#[derive(Clone, Debug)]
pub(crate) struct Host {
    /// The running world (a copy: its entities are shared with the session's).
    world: World,
    /// The ground of the running world, for `ground`.
    ground: Option<Arc<gamecraft_world::HeightField>>,
    /// The characters of the running world, in id order, for `count`.
    characters: Vec<EntityId>,
    /// The actions a pack declares that are on for a character (`action`), by character.
    on: BTreeMap<EntityId, BTreeMap<String, f64>>,
    /// The actions that turned on in the tick that just ran (`action_went_on`).
    went_on: BTreeSet<(EntityId, String)>,
    /// The rigid body in the hands of each character that holds one (`held`), by character.
    held: BTreeMap<EntityId, EntityId>,
    /// How fast each rigid body moves, metres per second (`speed`), by entity; while playing.
    speed: BTreeMap<EntityId, f64>,
    /// The tick of the simulation (`treating_progress` and `applying_progress` read how far
    /// an application is by it).
    tick: u64,
    /// The wounds of each character, as `sim.state` lists them (`wounds`, `zone_treated`), by
    /// character, in the order they were opened.
    wounds: BTreeMap<EntityId, Vec<WoundRead>>,
    /// The worst bleeding wound of each character (`worst_zone`, `worst_bleeding`): its zone
    /// and what it bleeds now, mL/min.
    worst: BTreeMap<EntityId, (String, f64)>,
    /// What each bleeding character has lost (`blood_lost`), mL, from the record the down tick
    /// counts (`sim.state`'s `blood_lost_ml`); absent while it does not bleed.
    lost: BTreeMap<EntityId, f64>,
    /// The treatment applied to each character (`treating` and its kin), by the one treated.
    treating: BTreeMap<EntityId, Treating>,
    /// The treatment each character applies itself (`applying` and its kin), by the treater.
    applying: BTreeMap<EntityId, Treating>,
    /// The records of the player's runs beside the world (`record`), as an expression reads
    /// them.
    records: RecordsView,
}

/// A wound as the functions of an expression read it: the zone, what it bleeds now in mL/min,
/// and whether a tourniquet or a dressing is on it.
#[derive(Clone, Debug, PartialEq)]
struct WoundRead {
    zone: String,
    ml_per_min: f64,
    tourniquet: bool,
    dressed: bool,
}

/// The records as an expression reads them: the store of the session as it stands, through
/// the session's gate ([`crate::journal::RecordGate`]). A run keeps what its scripts read
/// for its journal; a replay answers from what the run read; from outside a command a read
/// is the host's and goes no further.
#[derive(Clone, Debug, Default)]
pub(crate) struct RecordsView {
    store: BTreeMap<String, f64>,
    gate: Arc<Mutex<crate::journal::RecordGate>>,
}

impl RecordsView {
    /// The records of `session`'s store, read through its gate: inside a command of a run
    /// whose journal records, the reads are kept ([`crate::journal::How::Kept`]); a replay's
    /// gate is left as it is, answering from the run's reads.
    fn of(session: &Session) -> RecordsView {
        use crate::journal::How;
        let shared = session.record_gate();
        {
            let mut gate = crate::journal::lock(&shared);
            if !matches!(gate.how, How::Again { .. }) {
                gate.how = if session.reads_are_kept() {
                    How::Kept
                } else {
                    How::Open
                };
            }
        }
        RecordsView {
            store: session.records().clone(),
            gate: shared,
        }
    }

    /// The record `name` as the script reads it now; `None` when there is none.
    fn read(&self, name: &str) -> Option<f64> {
        crate::journal::lock(&self.gate).read(name, &self.store)
    }
}

impl Host {
    /// A host without a world: what an evaluator starts with.
    fn empty() -> Host {
        Host {
            world: World::new("", 0),
            ground: None,
            characters: Vec::new(),
            on: BTreeMap::new(),
            went_on: BTreeSet::new(),
            held: BTreeMap::new(),
            speed: BTreeMap::new(),
            tick: 0,
            wounds: BTreeMap::new(),
            worst: BTreeMap::new(),
            lost: BTreeMap::new(),
            treating: BTreeMap::new(),
            applying: BTreeMap::new(),
            records: RecordsView::default(),
        }
    }

    /// The world as the session shows it now: the running world while playing.
    pub(crate) fn of(session: &Session) -> Host {
        let records = RecordsView::of(session);
        let Some(sim) = session.live() else {
            return Host {
                world: session.current_world().clone(),
                ground: session.current_ground().map(|g| g.field),
                characters: Vec::new(),
                on: BTreeMap::new(),
                went_on: BTreeSet::new(),
                held: BTreeMap::new(),
                speed: BTreeMap::new(),
                tick: 0,
                wounds: BTreeMap::new(),
                worst: BTreeMap::new(),
                lost: BTreeMap::new(),
                treating: BTreeMap::new(),
                applying: BTreeMap::new(),
                records,
            };
        };
        let characters: Vec<EntityId> = sim.bodies().map(|(id, _)| id).collect();
        let on = characters
            .iter()
            .filter_map(|id| Some((*id, sim.actions_on(*id)?.clone())))
            .collect();
        let speed = sim
            .rigid_bodies()
            .map(|rigid| {
                let [x, y, z] = rigid.velocity_mps;
                (rigid.id, (x * x + y * y + z * z).sqrt())
            })
            .collect();
        let tick = sim.tick();
        let mut wounds = BTreeMap::new();
        let mut worst = BTreeMap::new();
        let mut lost = BTreeMap::new();
        let mut treating = BTreeMap::new();
        let mut applying = BTreeMap::new();
        for id in &characters {
            wounds.insert(
                *id,
                sim.wounds(*id)
                    .map(|w| WoundRead {
                        zone: w.zone.to_owned(),
                        ml_per_min: w.ml_per_min,
                        tourniquet: w.tourniquet,
                        dressed: w.dressed,
                    })
                    .collect(),
            );
            if let Some(w) = sim.worst_wound(*id) {
                worst.insert(*id, (w.zone.to_owned(), w.ml_per_min));
            }
            if let Some(blood) = sim.bleeding(*id) {
                lost.insert(*id, blood.lost_ml);
            }
            if let Some(treating_one) = sim.treating(*id) {
                treating.insert(*id, treating_one);
            }
            if let Some(applying_one) = sim.applying(*id) {
                applying.insert(*id, applying_one);
            }
        }
        Host {
            world: sim.world().clone(),
            ground: sim.ground().map(|g| g.field),
            characters,
            on,
            went_on: sim.actions_went_on().clone(),
            held: sim.holdings().map(|(who, held)| (who, held.body)).collect(),
            speed,
            tick,
            wounds,
            worst,
            lost,
            treating,
            applying,
            records,
        }
    }
}

fn lock(host: &Arc<Mutex<Host>>) -> Result<MutexGuard<'_, Host>, Box<EvalAltResult>> {
    // A poisoned lock still guards a whole host: nothing in a function panics, and the
    // value is a snapshot, never half-written.
    host.lock()
        .map_err(|_| runtime("the world of this expression is unavailable".to_string()))
}

/// `id` as the whole number an expression sees.
fn id_of(id: EntityId) -> INT {
    i64::try_from(id.0).unwrap_or(i64::MAX)
}

/// The entity an argument names: an id (a whole number) or a name, as the commands resolve
/// it. An error names what was given.
fn entity_of(host: &Host, value: &Dynamic) -> Result<EntityId, String> {
    if value.is::<NoWho>() {
        return Err(format!("`{WHO}` has no value for this event"));
    }
    if value.is::<NoTarget>() {
        return Err(format!("`{TARGET}` has no value for this event"));
    }
    if value.is_int() {
        let n = value.as_int().unwrap_or(0);
        return u64::try_from(n)
            .ok()
            .and_then(|n| host.world.entity(EntityId(n)).map(|e| e.id))
            .ok_or_else(|| format!("no entity has the id {n}"));
    }
    if value.is_string() {
        let name = value
            .clone()
            .into_string()
            .map_err(|_| "a text".to_string())?;
        return host.world.find(&name).map_err(in_the_running_world);
    }
    Err(format!(
        "an entity is given by its id or its name, got {}",
        describe(&value.clone())
    ))
}

/// The world's sentence for an entity it cannot find, as the commands give it, saying that
/// it looked in the running world.
fn in_the_running_world(error: gamecraft_world::WorldError) -> String {
    let text = error.to_string();
    match text.find("\";") {
        Some(at) => format!("{}\" in the running world{}", &text[..at], &text[at + 1..]),
        None => format!("{text} in the running world"),
    }
}

/// A point `[x, y, z]`, or the position of an entity.
fn point_of(host: &Host, value: &Dynamic) -> Result<[f64; 3], String> {
    if value.is_array() {
        let items = value
            .clone()
            .into_array()
            .map_err(|_| "an array".to_string())?;
        if items.len() != 3 {
            return Err(format!(
                "a point is [x, y, z], got an array of {} elements",
                items.len()
            ));
        }
        let mut out = [0.0; 3];
        for (slot, item) in out.iter_mut().zip(items.iter()) {
            *slot = number_of(item)
                .ok_or_else(|| format!("a point is three numbers, got {}", describe(item)))?;
        }
        return Ok(out);
    }
    let id = entity_of(host, value)?;
    host.world
        .entity(id)
        .map(|e| e.position)
        .ok_or_else(|| format!("no entity has the id {}", id.0))
}

/// The number an argument gives, whole or real.
fn number_of(value: &Dynamic) -> Option<f64> {
    value
        .as_int()
        .map(|n| n as f64)
        .or_else(|_| value.as_float())
        .ok()
}

/// A Rhai value as the end of "got ...".
fn describe(value: &Dynamic) -> String {
    if let Ok(s) = value.clone().into_string() {
        return format!("{s:?}");
    }
    value.to_string()
}

// ---------------------------------------------------------------------------------------------
// The evaluator

/// Evaluates the expressions of triggers against a [`Host`].
pub(crate) struct Evaluator {
    engine: Engine,
    host: Arc<Mutex<Host>>,
    max_operations: u64,
}

impl Evaluator {
    /// A new evaluator with the limits; its host is empty until the first [`Self::set_host`].
    pub(crate) fn new() -> Evaluator {
        Evaluator::with_max_operations(MAX_EXPR_OPERATIONS)
    }

    /// An evaluator whose operation limit is `max_operations` (the backstop is a named
    /// constant; the tests lower it to reach it).
    fn with_max_operations(max_operations: u64) -> Evaluator {
        let mut engine = plain_engine();
        engine.set_max_operations(max_operations);
        let host = Arc::new(Mutex::new(Host::empty()));
        Evaluator {
            engine: with_host(engine, &host),
            host,
            max_operations,
        }
    }

    /// Makes `host` what the functions read from now on.
    pub(crate) fn set_host(&self, host: Host) {
        // A poisoned lock still holds a whole host: it is replaced, never read half-way.
        *self.host.lock().unwrap_or_else(|e| e.into_inner()) = host;
    }

    /// Evaluates `source` for an event whose entities are `who` and `target`: what it gave,
    /// or the sentence that says why not, with the place.
    pub(crate) fn evaluate(
        &self,
        source: &str,
        who: Option<EntityId>,
        target: Option<EntityId>,
    ) -> Result<Outcome, String> {
        let scanned = scan(source)?;
        let mut scope = event_scope(who, target);
        let value = self
            .engine
            .eval_expression_with_scope::<Dynamic>(&mut scope, &scanned.text)
            .map_err(|e| self.sentence(&e))?;
        Ok(read_outcome(&value))
    }

    /// Rhai's error as a sentence: our own messages as they are, Rhai's without the line
    /// break, and the place in the engine's words.
    fn sentence(&self, error: &EvalAltResult) -> String {
        match error {
            EvalAltResult::ErrorTooManyOperations(_) => format!(
                "the expression needs more than {} operations, the limit of one expression",
                self.max_operations
            ),
            // A fault of ours, as it is; the place is where the call was.
            EvalAltResult::ErrorRuntime(message, place) => at_position(message.to_string(), *place),
            EvalAltResult::ErrorParsing(parsed, place) => {
                at_position(format!("syntax error: {parsed}"), *place)
            }
            other => at_position(other.to_string().replace('\n', " "), other.position()),
        }
    }
}

fn event_scope(who: Option<EntityId>, target: Option<EntityId>) -> Scope<'static> {
    let mut scope = Scope::new();
    match who {
        Some(id) => {
            scope.push_constant(WHO_NAME, id_of(id));
        }
        None => {
            scope.push_constant(WHO_NAME, NoWho);
        }
    }
    match target {
        Some(id) => {
            scope.push_constant(TARGET_NAME, id_of(id));
        }
        None => {
            scope.push_constant(TARGET_NAME, NoTarget);
        }
    }
    scope.push_constant("PI", std::f64::consts::PI);
    scope.push_constant("E", std::f64::consts::E);
    scope
}

/// `text` without Rhai's place, with ours at the end: `(line 2, column 3)`.
fn at_position(text: String, position: Position) -> String {
    let (line, column) = (position.line(), position.position());
    let text = match (line, column) {
        (Some(_), Some(_)) => {
            let theirs = format!(" ({position})");
            text.strip_suffix(&theirs).unwrap_or(&text).to_string()
        }
        _ => text,
    };
    match (line, column) {
        (Some(l), Some(c)) => format!("{text} (line {l}, column {c})"),
        (Some(l), None) => format!("{text} (line {l})"),
        _ => text,
    }
}

/// An expression as an error quotes it: at most [`crate::spec::excerpt`]'s length, on one
/// line.
pub(crate) fn quoted(source: &str) -> String {
    let one_line: String = source
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    excerpt(one_line.trim())
}

/// A parse error as a sentence.
fn syntax(error: &rhai::ParseError) -> String {
    let text = format!("syntax error: {}", error.0);
    at_position(text, error.1)
}

/// Registers the functions that read the host.
fn with_host(mut engine: Engine, host: &Arc<Mutex<Host>>) -> Engine {
    {
        let host = Arc::clone(host);
        engine.register_fn(
            "health",
            move |value: Dynamic| -> Result<f64, Box<EvalAltResult>> {
                let host = lock(&host)?;
                let id = entity_of(&host, &value).map_err(runtime)?;
                let Some(entity) = host.world.entity(id) else {
                    return Err(runtime(format!("no entity has the id {}", id.0)));
                };
                entity.health().map(|h| h.current).ok_or_else(|| {
                    runtime(format!(
                        "entity {} has no `health` component",
                        named(&host, id)
                    ))
                })
            },
        );
    }
    {
        let host = Arc::clone(host);
        engine.register_fn(
            "position",
            move |value: Dynamic| -> Result<Array, Box<EvalAltResult>> {
                let host = lock(&host)?;
                let point = point_of(&host, &value).map_err(runtime)?;
                Ok(vec![
                    Dynamic::from(point[0]),
                    Dynamic::from(point[1]),
                    Dynamic::from(point[2]),
                ])
            },
        );
    }
    {
        let host = Arc::clone(host);
        engine.register_fn(
            "distance",
            move |a: Dynamic, b: Dynamic| -> Result<f64, Box<EvalAltResult>> {
                let host = lock(&host)?;
                let (a, b) = (
                    point_of(&host, &a).map_err(runtime)?,
                    point_of(&host, &b).map_err(runtime)?,
                );
                let (dx, dy, dz) = (a[0] - b[0], a[1] - b[1], a[2] - b[2]);
                Ok((dx * dx + dy * dy + dz * dz).sqrt())
            },
        );
    }
    macro_rules! ground {
        ($x:ty, $z:ty) => {{
            let host = Arc::clone(host);
            engine.register_fn(
                "ground",
                move |x: $x, z: $z| -> Result<f64, Box<EvalAltResult>> {
                    let (x, z) = (x as f64, z as f64);
                    let host = lock(&host)?;
                    host.ground
                        .as_ref()
                        .and_then(|field| field.height_at(x, z))
                        .ok_or_else(|| runtime(no_ground(&host, x, z)))
                },
            );
        }};
    }
    ground!(f64, f64);
    ground!(f64, INT);
    ground!(INT, f64);
    ground!(INT, INT);
    {
        // The world's wind, as the effects and the ballistics take it: a rule reads the same
        // air the picture shows (a plume of smoke, a drifting glider).
        let host = Arc::clone(host);
        engine.register_fn("wind", move || -> Result<Array, Box<EvalAltResult>> {
            let host = lock(&host)?;
            let w = host.world.environment.wind_vector();
            Ok(vec![
                Dynamic::from(w[0]),
                Dynamic::from(w[1]),
                Dynamic::from(w[2]),
            ])
        });
    }
    {
        let host = Arc::clone(host);
        engine.register_fn(
            "count",
            move |tag: rhai::ImmutableString| -> Result<INT, Box<EvalAltResult>> {
                let host = lock(&host)?;
                Ok(host
                    .characters
                    .iter()
                    .filter(|id| host.world.entity(**id).is_some_and(|e| e.has_tag(&tag)))
                    .count() as INT)
            },
        );
    }
    {
        let host = Arc::clone(host);
        engine.register_fn(
            "action",
            move |value: Dynamic, name: rhai::ImmutableString| -> Result<f64, Box<EvalAltResult>> {
                let host = lock(&host)?;
                let id = entity_of(&host, &value).map_err(runtime)?;
                if !gamecraft_world::is_action_name(name.as_str()) {
                    return Err(runtime(format!(
                        "`{}` is not an action's name: 1 to {} characters, a lowercase letter, \
                         then lowercase letters, digits and `_`",
                        name,
                        gamecraft_world::limits::MAX_ACTION_NAME_CHARS
                    )));
                }
                Ok(host
                    .on
                    .get(&id)
                    .and_then(|on| on.get(name.as_str()))
                    .copied()
                    .unwrap_or(0.0))
            },
        );
    }
    {
        let host = Arc::clone(host);
        engine.register_fn(
            "action_went_on",
            move |value: Dynamic, name: rhai::ImmutableString| -> Result<INT, Box<EvalAltResult>> {
                let host = lock(&host)?;
                let id = entity_of(&host, &value).map_err(runtime)?;
                if !gamecraft_world::is_action_name(name.as_str()) {
                    return Err(runtime(format!(
                        "`{}` is not an action's name: 1 to {} characters, a lowercase letter, \
                         then lowercase letters, digits and `_`",
                        name,
                        gamecraft_world::limits::MAX_ACTION_NAME_CHARS
                    )));
                }
                Ok(i64::from(host.went_on.contains(&(id, name.to_string()))))
            },
        );
    }
    {
        let host = Arc::clone(host);
        engine.register_fn(
            "held",
            move |value: Dynamic| -> Result<INT, Box<EvalAltResult>> {
                let host = lock(&host)?;
                let id = entity_of(&host, &value).map_err(runtime)?;
                Ok(host
                    .held
                    .get(&id)
                    .map_or(0, |body| i64::try_from(body.0).unwrap_or(i64::MAX)))
            },
        );
    }
    {
        let host = Arc::clone(host);
        engine.register_fn(
            "id",
            move |value: Dynamic| -> Result<INT, Box<EvalAltResult>> {
                let host = lock(&host)?;
                let id = entity_of(&host, &value).map_err(runtime)?;
                Ok(i64::try_from(id.0).unwrap_or(i64::MAX))
            },
        );
    }
    {
        let host = Arc::clone(host);
        engine.register_fn(
            "record",
            move |name: rhai::ImmutableString| -> Result<f64, Box<EvalAltResult>> {
                let host = lock(&host)?;
                host.records
                    .read(name.as_str())
                    .ok_or_else(|| runtime(format!("no record `{name}`")))
            },
        );
    }
    {
        let host = Arc::clone(host);
        engine.register_fn(
            "has_record",
            move |name: rhai::ImmutableString| -> Result<INT, Box<EvalAltResult>> {
                let host = lock(&host)?;
                Ok(i64::from(host.records.read(name.as_str()).is_some()))
            },
        );
    }
    {
        let host = Arc::clone(host);
        engine.register_fn(
            "speed",
            move |value: Dynamic| -> Result<f64, Box<EvalAltResult>> {
                let host = lock(&host)?;
                let id = entity_of(&host, &value).map_err(runtime)?;
                Ok(host.speed.get(&id).copied().unwrap_or(0.0))
            },
        );
    }
    {
        let host = Arc::clone(host);
        engine.register_fn(
            "tilt",
            move |value: Dynamic| -> Result<f64, Box<EvalAltResult>> {
                let host = lock(&host)?;
                let id = entity_of(&host, &value).map_err(runtime)?;
                let Some(entity) = host.world.entity(id) else {
                    return Err(runtime(format!("no entity has the id {}", id.0)));
                };
                let up = entity.orientation().turn([0.0, 1.0, 0.0]);
                if !up.iter().all(|c| c.is_finite()) {
                    return Err(runtime(format!(
                        "entity {} is not turned by finite angles",
                        named(&host, id)
                    )));
                }
                Ok(gamecraft_math::rad_to_deg(up[1].clamp(-1.0, 1.0).pacos()))
            },
        );
    }
    {
        // What a bucket, a truck's body or a barrow holds (`design/soil.md`, *The load*), so
        // a rule reads a machine's load as the HUD and the jobs of a game need it.
        let host = Arc::clone(host);
        engine.register_fn(
            "load",
            move |value: Dynamic| -> Result<f64, Box<EvalAltResult>> {
                let host = lock(&host)?;
                let id = entity_of(&host, &value).map_err(runtime)?;
                let Some(entity) = host.world.entity(id) else {
                    return Err(runtime(format!("no entity has the id {}", id.0)));
                };
                Ok(entity.load().map_or(0.0, |load| load.volume_m3))
            },
        );
    }
    {
        // The loose soil of the ground's soil layer in a disc (`design/soil.md`, *Tools*): a
        // heap tipped at a place, read as the ground holds it.
        let host = Arc::clone(host);
        engine.register_fn(
            "loose_soil",
            move |x: Dynamic, z: Dynamic, radius: Dynamic| -> Result<f64, Box<EvalAltResult>> {
                let host = lock(&host)?;
                let number = |what: &str, value: &Dynamic| {
                    number_of(value).ok_or_else(|| {
                        runtime(format!(
                            "loose_soil(x, z, radius_m): `{what}` is a number, got {}",
                            describe(value)
                        ))
                    })
                };
                let (x, z, radius) = (
                    number("x", &x)?,
                    number("z", &z)?,
                    number("radius_m", &radius)?,
                );
                host.world
                    .loose_soil_within(x, z, radius)
                    .map_err(|e| runtime(format!("loose_soil(x, z, radius_m): {e}")))
            },
        );
    }
    {
        let host = Arc::clone(host);
        engine.register_fn(
            "facing",
            move |value: Dynamic| -> Result<Array, Box<EvalAltResult>> {
                let host = lock(&host)?;
                let id = entity_of(&host, &value).map_err(runtime)?;
                let Some(entity) = host.world.entity(id) else {
                    return Err(runtime(format!("no entity has the id {}", id.0)));
                };
                let front = entity.orientation().turn([0.0, 0.0, -1.0]);
                if !front.iter().all(|c| c.is_finite()) {
                    return Err(runtime(format!(
                        "entity {} is not turned by finite angles",
                        named(&host, id)
                    )));
                }
                Ok(vec![
                    Dynamic::from(front[0]),
                    Dynamic::from(front[1]),
                    Dynamic::from(front[2]),
                ])
            },
        );
    }
    {
        let host = Arc::clone(host);
        engine.register_fn(
            "variable",
            move |name: rhai::ImmutableString| -> Result<Dynamic, Box<EvalAltResult>> {
                let host = lock(&host)?;
                match host.world.vars.get(name.as_str()) {
                    Some(VarValue::Number(x)) => Ok(Dynamic::from(*x)),
                    Some(VarValue::Bool(b)) => Ok(Dynamic::from(*b)),
                    Some(VarValue::Text(s)) => Ok(Dynamic::from(s.clone())),
                    None => Err(runtime(format!("no variable `{name}`"))),
                }
            },
        );
    }
    // The wounds and the treatments (`design/ballistics.md`, *Treatment by one key*): what
    // `sim.state` lists, read from the snapshot; an entity that is not errors as the others.
    {
        let host = Arc::clone(host);
        engine.register_fn(
            "worst_zone",
            move |value: Dynamic| -> Result<String, Box<EvalAltResult>> {
                let host = lock(&host)?;
                let id = entity_of(&host, &value).map_err(runtime)?;
                Ok(host
                    .worst
                    .get(&id)
                    .map_or_else(String::new, |(zone, _)| zone.clone()))
            },
        );
    }
    {
        let host = Arc::clone(host);
        engine.register_fn(
            "worst_bleeding",
            move |value: Dynamic| -> Result<f64, Box<EvalAltResult>> {
                let host = lock(&host)?;
                let id = entity_of(&host, &value).map_err(runtime)?;
                Ok(host.worst.get(&id).map_or(0.0, |(_, rate)| *rate))
            },
        );
    }
    {
        let host = Arc::clone(host);
        engine.register_fn(
            "blood_lost",
            move |value: Dynamic| -> Result<f64, Box<EvalAltResult>> {
                let host = lock(&host)?;
                let id = entity_of(&host, &value).map_err(runtime)?;
                Ok(host.lost.get(&id).copied().unwrap_or(0.0))
            },
        );
    }
    {
        let host = Arc::clone(host);
        engine.register_fn(
            "wounds",
            move |value: Dynamic| -> Result<INT, Box<EvalAltResult>> {
                let host = lock(&host)?;
                let id = entity_of(&host, &value).map_err(runtime)?;
                Ok(host.wounds.get(&id).map_or(0, |wounds| {
                    wounds.iter().filter(|w| w.ml_per_min > 0.0).count() as INT
                }))
            },
        );
    }
    {
        let host = Arc::clone(host);
        engine.register_fn(
            "zone_treated",
            move |value: Dynamic, zone: rhai::ImmutableString| -> Result<INT, Box<EvalAltResult>> {
                let host = lock(&host)?;
                let id = entity_of(&host, &value).map_err(runtime)?;
                Ok(i64::from(host.wounds.get(&id).is_some_and(|wounds| {
                    wounds
                        .iter()
                        .any(|w| w.zone == zone.as_str() && (w.tourniquet || w.dressed))
                })))
            },
        );
    }
    {
        let host = Arc::clone(host);
        engine.register_fn(
            "treating",
            move |value: Dynamic| -> Result<INT, Box<EvalAltResult>> {
                let host = lock(&host)?;
                let id = entity_of(&host, &value).map_err(runtime)?;
                Ok(host.treating.get(&id).map_or(0, |t| id_of(t.treater)))
            },
        );
    }
    {
        let host = Arc::clone(host);
        engine.register_fn(
            "treating_kind",
            move |value: Dynamic| -> Result<String, Box<EvalAltResult>> {
                let host = lock(&host)?;
                let id = entity_of(&host, &value).map_err(runtime)?;
                Ok(host
                    .treating
                    .get(&id)
                    .map_or_else(String::new, |t| t.kind.name().to_owned()))
            },
        );
    }
    {
        let host = Arc::clone(host);
        engine.register_fn(
            "treating_zone",
            move |value: Dynamic| -> Result<String, Box<EvalAltResult>> {
                let host = lock(&host)?;
                let id = entity_of(&host, &value).map_err(runtime)?;
                Ok(host
                    .treating
                    .get(&id)
                    .map_or_else(String::new, |t| t.zone.clone()))
            },
        );
    }
    {
        let host = Arc::clone(host);
        engine.register_fn(
            "treating_progress",
            move |value: Dynamic| -> Result<f64, Box<EvalAltResult>> {
                let host = lock(&host)?;
                let id = entity_of(&host, &value).map_err(runtime)?;
                Ok(host
                    .treating
                    .get(&id)
                    .map_or(0.0, |t| t.progress(host.tick)))
            },
        );
    }
    {
        let host = Arc::clone(host);
        engine.register_fn(
            "applying",
            move |value: Dynamic| -> Result<INT, Box<EvalAltResult>> {
                let host = lock(&host)?;
                let id = entity_of(&host, &value).map_err(runtime)?;
                Ok(host.applying.get(&id).map_or(0, |t| id_of(t.target)))
            },
        );
    }
    {
        let host = Arc::clone(host);
        engine.register_fn(
            "applying_kind",
            move |value: Dynamic| -> Result<String, Box<EvalAltResult>> {
                let host = lock(&host)?;
                let id = entity_of(&host, &value).map_err(runtime)?;
                Ok(host
                    .applying
                    .get(&id)
                    .map_or_else(String::new, |t| t.kind.name().to_owned()))
            },
        );
    }
    {
        let host = Arc::clone(host);
        engine.register_fn(
            "applying_zone",
            move |value: Dynamic| -> Result<String, Box<EvalAltResult>> {
                let host = lock(&host)?;
                let id = entity_of(&host, &value).map_err(runtime)?;
                Ok(host
                    .applying
                    .get(&id)
                    .map_or_else(String::new, |t| t.zone.clone()))
            },
        );
    }
    {
        let host = Arc::clone(host);
        engine.register_fn(
            "applying_progress",
            move |value: Dynamic| -> Result<f64, Box<EvalAltResult>> {
                let host = lock(&host)?;
                let id = entity_of(&host, &value).map_err(runtime)?;
                Ok(host
                    .applying
                    .get(&id)
                    .map_or(0.0, |t| t.progress(host.tick)))
            },
        );
    }
    engine
}

/// An entity as a sentence names it: its name, or its id.
fn named(host: &Host, id: EntityId) -> String {
    match host.world.entity(id) {
        Some(e) if !e.name.is_empty() => format!("`{}` ({})", e.name, id.0),
        _ => format!("`{}`", id.0),
    }
}

/// Why there is no ground at a point.
fn no_ground(host: &Host, x: f64, z: f64) -> String {
    match host.ground.as_ref() {
        None => format!("there is no ground at [{x}, {z}]: the world has no terrain"),
        Some(field) => {
            let [x0, z0] = field.min();
            let [x1, z1] = field.max();
            format!(
                "there is no ground at [{x}, {z}]: it is outside the terrain, which spans x \
                 from {x0} to {x1} and z from {z0} to {z1}"
            )
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The text: what an expression uses, and what it may not have

/// What a scan of an expression's text found.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Scanned {
    /// The text with `$who` and `$target` bound to the engine's names: the same length, so
    /// every place is where it was.
    pub(crate) text: String,
    /// The functions it calls, each once, in order.
    pub(crate) functions: Vec<String>,
    /// The names it reads: `$who`, `$target`, and the variables it reads with
    /// `variable("...")`, each once, in order.
    pub(crate) names: Vec<String>,
}

/// A problem of the text, with its place.
struct Fault {
    message: String,
    line: usize,
    column: usize,
}

impl Fault {
    fn at(message: impl Into<String>, line: usize, column: usize) -> Fault {
        Fault {
            message: message.into(),
            line,
            column,
        }
    }

    fn sentence(&self) -> String {
        format!(
            "{} (line {}, column {})",
            self.message, self.line, self.column
        )
    }
}

/// `source` with `$who` and `$target` bound to the engine's names, and what it uses; or the
/// first thing it may not have: an unknown function, an unknown name, `**`, or a `$` that is
/// not `$who` or `$target`.
fn scan(source: &str) -> Result<Scanned, String> {
    scan_inner(source, false).map_err(|fault| fault.sentence())
}

fn is_ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// A reader of the text that knows its place: the line and the column (from 1), counted in
/// characters as Rhai counts them.
struct Cursor<'a> {
    chars: &'a [char],
    i: usize,
    line: usize,
    column: usize,
}

impl<'a> Cursor<'a> {
    fn new(chars: &'a [char]) -> Cursor<'a> {
        Cursor {
            chars,
            i: 0,
            line: 1,
            column: 1,
        }
    }

    /// The character `k` places ahead of the cursor.
    fn peek(&self, k: usize) -> Option<char> {
        self.chars.get(self.i + k).copied()
    }

    /// Takes one character.
    fn bump(&mut self) -> Option<char> {
        let c = self.peek(0)?;
        self.i += 1;
        if c == '\n' {
            self.line += 1;
            self.column = 1;
        } else {
            self.column += 1;
        }
        Some(c)
    }

    /// Takes while `f` holds; what it took.
    fn take_while(&mut self, mut f: impl FnMut(char) -> bool) -> String {
        let mut out = String::new();
        while let Some(c) = self.peek(0)
            && f(c)
        {
            out.push(c);
            self.bump();
        }
        out
    }
}

fn scan_inner(source: &str, statements: bool) -> Result<Scanned, Fault> {
    let chars: Vec<char> = source.chars().collect();
    // The text with the parties bound: rewritten in place, so it keeps its length.
    let mut bound = chars.clone();
    let mut functions: BTreeSet<String> = BTreeSet::new();
    let mut names: BTreeSet<String> = BTreeSet::new();
    let mut c = Cursor::new(&chars);
    // The last character before the word being read, spaces and comments aside.
    let mut previous = '\0';
    // A declaration has one binder after let/const, or one or two before a for's in.
    let mut declaration: Option<&str> = None;
    while let Some(first) = c.bump() {
        match first {
            '/' if c.peek(0) == Some('/') => {
                c.take_while(|ch| ch != '\n');
            }
            '/' if c.peek(0) == Some('*') => {
                c.bump();
                while let Some(ch) = c.bump() {
                    if ch == '*' && c.peek(0) == Some('/') {
                        c.bump();
                        break;
                    }
                }
            }
            '"' | '`' | '\'' => skip_literal(&mut c, first),
            '$' => {
                let (line, column) = (c.line, c.column - 1);
                let name = c.take_while(is_ident_char);
                if declaration.is_some() {
                    return Err(Fault::at(
                        format!("the event name `${name}` cannot be declared as a local"),
                        line,
                        column,
                    ));
                }
                let bound_name = match name.as_str() {
                    "who" => Some(WHO_NAME),
                    "target" => Some(TARGET_NAME),
                    _ => None,
                };
                let Some(bound_name) = bound_name else {
                    return Err(Fault::at(
                        format!(
                            "`${name}` is not a name; the event's entities are `{WHO}` and \
                             `{TARGET}`"
                        ),
                        line,
                        column,
                    ));
                };
                // `$` and the name become the engine's name of the same length.
                let start = c.i - 1 - name.chars().count();
                for (k, ch) in bound_name.chars().enumerate() {
                    if let Some(slot) = bound.get_mut(start + k) {
                        *slot = ch;
                    }
                }
                names.insert(format!("${name}"));
                previous = '_';
            }
            '*' if c.peek(0) == Some('*') => {
                return Err(Fault::at(
                    "`**` is not available here; write `pow(x, y)`",
                    c.line,
                    c.column - 1,
                ));
            }
            ch if ch.is_ascii_digit() => {
                // A number: `1`, `2.5`, `1e-3`, `0x1F`, `1_000`; its letters are not a name.
                let mut last = ch;
                while let Some(next) = c.peek(0) {
                    let exponent = matches!(last, 'e' | 'E')
                        && matches!(next, '+' | '-')
                        && c.peek(1).is_some_and(|n| n.is_ascii_digit());
                    if next.is_ascii_alphanumeric() || next == '_' || next == '.' || exponent {
                        last = next;
                        c.bump();
                    } else {
                        break;
                    }
                }
                previous = '0';
            }
            ch if is_ident_start(ch) => {
                let (line, column) = (c.line, c.column - 1);
                let word = format!("{ch}{}", c.take_while(is_ident_char));
                if statements {
                    if declaration.is_some()
                        && matches!(word.as_str(), WHO_NAME | TARGET_NAME | "event" | "PI" | "E")
                    {
                        return Err(Fault::at(
                            format!("the script constant `{word}` cannot be declared as a local"),
                            line,
                            column,
                        ));
                    }
                    declaration = match (declaration, word.as_str()) {
                        (_, "let" | "const") => Some("local"),
                        (_, "for") => Some("for"),
                        (Some("for"), "in") => None,
                        (Some("for"), _) => Some("for"),
                        _ => None,
                    };
                }
                let mut ahead = Cursor {
                    chars: c.chars,
                    i: c.i,
                    line: c.line,
                    column: c.column,
                };
                ahead.take_while(char::is_whitespace);
                let is_call = ahead.peek(0) == Some('(');
                let method = previous == '.';
                match (word.as_str(), is_call, method) {
                    (
                        "if" | "while" | "for" | "until" | "in" | "else" | "return" | "break",
                        true,
                        _,
                    ) if statements => {}
                    ("emit" | "request_turn", true, _) if statements => {}
                    (_, true, _) => {
                        if !known_function(&word) {
                            return Err(Fault::at(unknown_function(&word), line, column));
                        }
                        functions.insert(word.clone());
                        if word == "variable"
                            && let Some(name) = literal_argument(ahead.chars, ahead.i + 1)
                        {
                            names.insert(name);
                        }
                    }
                    ("true" | "false" | "PI" | "E", false, _) => {}
                    (_, false, true) => {}
                    (_, false, false) if statements => {}
                    (_, false, false) => {
                        return Err(Fault::at(
                            format!(
                                "unknown name `{word}`; a variable is read with \
                                 `variable(\"{word}\")`, and the event's entities are `{WHO}` \
                                 and `{TARGET}`"
                            ),
                            line,
                            column,
                        ));
                    }
                }
                previous = '_';
            }
            other => previous = other,
        }
    }
    Ok(Scanned {
        text: bound.into_iter().collect(),
        functions: functions.into_iter().collect(),
        names: names.into_iter().collect(),
    })
}

/// A string literal (`"..."` with escapes, `` `...` `` over lines, `'c'`): the cursor stops
/// after its closing quote, or at the end of a text that never closes (Rhai reports that).
fn skip_literal(c: &mut Cursor<'_>, quote: char) {
    while let Some(ch) = c.bump() {
        if ch == '\\' {
            c.bump();
            continue;
        }
        if ch == quote {
            return;
        }
        if ch == '\n' && quote != '`' {
            return;
        }
    }
}

/// Whether an expression may call `name`.
fn known_function(name: &str) -> bool {
    FUNCTIONS.iter().any(|(f, _)| *f == name) || PACKAGE_FUNCTIONS.contains(&name)
}

fn unknown_function(name: &str) -> String {
    let hint = nearest(name, FUNCTIONS.iter().map(|(f, _)| *f))
        .map(|near| format!("; did you mean `{near}`?"))
        .unwrap_or_default();
    format!("unknown function `{name}`{hint}")
}

/// The first argument of a call as a text, when it is a string literal: `variable("x")`.
fn literal_argument(chars: &[char], from: usize) -> Option<String> {
    let mut c = Cursor {
        chars,
        i: from,
        line: 1,
        column: 1,
    };
    c.take_while(char::is_whitespace);
    let quote = c.peek(0)?;
    if quote != '"' && quote != '`' {
        return None;
    }
    c.bump();
    let mut out = String::new();
    while let Some(ch) = c.bump() {
        if ch == '\\' {
            let escaped = c.bump()?;
            out.push(match escaped {
                'n' => '\n',
                't' => '\t',
                'r' => '\r',
                '0' => '\0',
                other => other,
            });
            continue;
        }
        if ch == quote {
            return Some(out);
        }
        out.push(ch);
    }
    None
}

// ---------------------------------------------------------------------------------------------
// expr.check, and what a trigger is refused for when it is added

/// What `expr.check` answers for an expression that is well formed.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Checked {
    /// The functions it calls, in order.
    pub(crate) functions: Vec<String>,
    /// The names it reads, in order.
    pub(crate) names: Vec<String>,
}

impl Checked {
    /// The answer of `expr.check`.
    pub(crate) fn to_json(&self) -> Value {
        json!({
            "ok": true,
            "functions": self.functions,
            "names": self.names,
        })
    }
}

/// Whether `source` is an expression the engine can run, and what it uses; or the sentence
/// that says why not, with the place. It is not evaluated: what it reads is there when the
/// event happens.
pub(crate) fn check(source: &str) -> Result<Checked, String> {
    if source.trim().is_empty() {
        return Err("the expression is empty".to_string());
    }
    let chars = source.chars().count();
    if chars > MAX_EXPR_CHARS {
        return Err(format!(
            "the expression is {chars} characters long; at most {MAX_EXPR_CHARS} characters"
        ));
    }
    let scanned = scan(source)?;
    plain_engine()
        .compile_expression(&scanned.text)
        .map_err(|e| syntax(&e))?;
    Ok(Checked {
        functions: scanned.functions,
        names: scanned.names,
    })
}

/// Whether a parameter takes an expression: a number, a whole number, a scale, a boolean, or
/// any value (a number, a boolean or a text).
pub(crate) fn takes_expressions(ty: ParamType) -> bool {
    matches!(
        ty,
        ParamType::Number
            | ParamType::Integer
            | ParamType::Scale
            | ParamType::Boolean
            | ParamType::Any
    )
}

/// Whether `value` has the shape of an expression: an object whose only key is `expr`.
pub(crate) fn is_expression(value: &Value) -> bool {
    expression(value).is_some()
}

/// The expression `value` is, if it is one: an object whose only key is `expr`.
pub(crate) fn expression(value: &Value) -> Option<&str> {
    let object = value.as_object()?;
    if object.len() != 1 {
        return None;
    }
    object.get("expr")?.as_str()
}

/// The expression of the parameter `key` of a command, when the command takes one there.
pub(crate) fn expression_param<'a>(
    spec: &CommandSpec,
    key: &str,
    value: &'a Value,
) -> Option<&'a str> {
    takes_expressions(spec.param(key)?.ty)
        .then(|| expression(value))
        .flatten()
}

/// A value of the type `ty` takes, standing in for an expression while the parameters of a
/// trigger are checked.
pub(crate) fn placeholder(ty: ParamType) -> Value {
    match ty {
        ParamType::Integer => json!(1),
        ParamType::Boolean => json!(true),
        ParamType::Number | ParamType::Scale | ParamType::Any => json!(1),
        _ => Value::Null,
    }
}

/// Every expression of a trigger parses and uses only what an expression has, and `$who`
/// and `$target` belong to its event; the error says where in the trigger.
pub(crate) fn check_trigger(trigger: &gamecraft_world::Trigger) -> Result<(), String> {
    let id = excerpt(&trigger.id);
    if let Some(condition) = &trigger.condition {
        check_condition(condition, &trigger.when, &format!("trigger \"{id}\""), "if")?;
    }
    for (i, step) in trigger.actions.iter().enumerate() {
        let Some((spec, _)) = crate::session::registered(&step.command) else {
            continue;
        };
        let Some(params) = step.params.as_object() else {
            continue;
        };
        for (key, value) in params {
            if let Some(source) = expression_param(&spec, key, value) {
                let at = format!(
                    "trigger \"{id}\", step {} (`{}`), `{}`",
                    i + 1,
                    excerpt(&step.command),
                    excerpt(key)
                );
                check_parties(source, &trigger.when, &at)?;
            }
        }
    }
    Ok(())
}

fn check_condition(
    condition: &Condition,
    when: &When,
    at: &str,
    field: &str,
) -> Result<(), String> {
    match condition {
        Condition::Expr(source) => check_parties(source, when, &format!("{at} `{field}.expr`")),
        Condition::All(items) | Condition::Any(items) => {
            let key = if matches!(condition, Condition::All(_)) {
                "all"
            } else {
                "any"
            };
            for (i, item) in items.iter().enumerate() {
                check_condition(item, when, at, &format!("{field}.{key}[{i}]"))?;
            }
            Ok(())
        }
        Condition::Compare { .. } | Condition::Objective { .. } => Ok(()),
    }
}

/// `source` is an expression, and the entities it names exist for an event of this kind.
pub(crate) fn check_parties(source: &str, when: &When, at: &str) -> Result<(), String> {
    let checked = check(source).map_err(|why| format!("{at}: {why}"))?;
    for (name, has) in [(WHO, when.has_who()), (TARGET, when.has_target())] {
        if checked.names.iter().any(|n| n == name) && !has {
            return Err(format!(
                "{at}: `{name}` has no value: a `{}` event has no entity for it; `{WHO}` and \
                 `{TARGET}` belong to enter, leave, interact, hit, down and heard",
                when.event()
            ));
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// While playing: the condition and the parameters of a trigger

/// Whether `condition` holds for the event whose entities are `who` and `target`. A
/// comparison or an objective is read from `world`; an expression is evaluated against the
/// session's running world through `evaluator`, which is made here the first time it is
/// needed. An error is the sentence of the trigger.
pub(crate) fn holds(
    session: &Session,
    world: &World,
    evaluator: &mut Option<Evaluator>,
    trigger: &str,
    condition: &Condition,
    who: Option<EntityId>,
    target: Option<EntityId>,
) -> Result<bool, String> {
    match condition {
        Condition::Expr(source) => {
            let evaluator = evaluator.get_or_insert_with(Evaluator::new);
            evaluator.set_host(Host::of(session));
            let why = |why: String| {
                format!(
                    "trigger `{trigger}`, expression `{}`: {why}",
                    quoted(source)
                )
            };
            let outcome = evaluator.evaluate(source, who, target).map_err(why)?;
            outcome.to_bool().map_err(why)
        }
        Condition::All(items) => {
            for item in items {
                if !holds(session, world, evaluator, trigger, item, who, target)? {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        Condition::Any(items) => {
            for item in items {
                if holds(session, world, evaluator, trigger, item, who, target)? {
                    return Ok(true);
                }
            }
            Ok(false)
        }
        leaf => Ok(leaf.holds(&world.vars, &world.objectives)),
    }
}

/// `params` of one step of a trigger with every expression of its top-level parameters
/// evaluated against the session's running world (through `evaluator`, made here the first
/// time one is needed): the value the parameter's type takes. A value that is not an
/// expression stays as it is. An error is the sentence of the step: `at` names the trigger
/// and the step (``trigger `t`, step 2 (`var.set`)``).
pub(crate) fn fill_params(
    session: &Session,
    evaluator: &mut Option<Evaluator>,
    at: &str,
    spec: &CommandSpec,
    params: Value,
    who: Option<EntityId>,
    target: Option<EntityId>,
) -> Result<Value, String> {
    let Some(map) = params.as_object() else {
        return Ok(params);
    };
    if !map
        .iter()
        .any(|(key, value)| expression_param(spec, key, value).is_some())
    {
        return Ok(params);
    }
    let evaluator = evaluator.get_or_insert_with(Evaluator::new);
    evaluator.set_host(Host::of(session));
    let Value::Object(mut map) = params else {
        return Ok(Value::Null);
    };
    for (key, value) in map.iter_mut() {
        let Some(source) = expression_param(spec, key, value) else {
            continue;
        };
        let source = source.to_string();
        let ty = spec.param(key).map_or(ParamType::Any, |p| p.ty);
        let why = |why: String| {
            format!(
                "{at}, `{}`: expression `{}`: {why}",
                excerpt(key),
                quoted(&source)
            )
        };
        let outcome = evaluator.evaluate(&source, who, target).map_err(why)?;
        *value = match ty {
            ParamType::Integer => outcome.to_number(true).map_err(why)?,
            ParamType::Number | ParamType::Scale => outcome.to_number(false).map_err(why)?,
            ParamType::Boolean => json!(outcome.to_bool().map_err(why)?),
            _ => outcome.to_json().map_err(why)?,
        };
    }
    Ok(Value::Object(map))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A host with a world to read: the example world, playing.
    fn evaluator() -> (Evaluator, Session) {
        let mut session = Session::new(crate::example_world());
        session.run("sim.start", &Value::Null).unwrap();
        let evaluator = Evaluator::new();
        evaluator.set_host(Host::of(&session));
        (evaluator, session)
    }

    fn number(evaluator: &Evaluator, source: &str) -> f64 {
        match evaluator.evaluate(source, None, None).unwrap() {
            Outcome::Int(n) => n as f64,
            Outcome::Float(x) => x,
            other => panic!("{source} gave {other:?}"),
        }
    }

    #[test]
    fn the_functions_are_libm_and_the_exact_operations() {
        let (e, _session) = evaluator();
        let close = |got: f64, want: f64, what: &str| {
            assert_eq!(
                got.to_bits(),
                want.to_bits(),
                "{what}: {got} against {want}"
            );
        };
        for x in [
            0.0, 0.5, 1.1, 2.2, -0.75, 3.0, 100.0, 1e6, -1e-9, 12.3456789,
        ] {
            close(number(&e, &format!("sin({x})")), x.psin(), "sin");
            close(number(&e, &format!("cos({x})")), x.pcos(), "cos");
            close(number(&e, &format!("tan({x})")), x.ptan(), "tan");
            close(number(&e, &format!("exp({x})")), x.pexp(), "exp");
            close(number(&e, &format!("sqrt({x})")), x.sqrt(), "sqrt");
            close(number(&e, &format!("floor({x})")), x.floor(), "floor");
            close(number(&e, &format!("ceil({x})")), x.ceil(), "ceil");
            close(number(&e, &format!("round({x})")), x.round(), "round");
            close(
                number(&e, &format!("to_degrees({x})")),
                x * (180.0 / std::f64::consts::PI),
                "to_degrees",
            );
            close(
                number(&e, &format!("to_radians({x})")),
                x * (std::f64::consts::PI / 180.0),
                "to_radians",
            );
            close(number(&e, &format!("abs({x})")), x.abs(), "abs");
        }
        for x in [-0.99, -0.5, 0.0, 0.31, 1.0] {
            close(number(&e, &format!("asin({x})")), x.pasin(), "asin");
            close(number(&e, &format!("acos({x})")), x.pacos(), "acos");
        }
        for (x, y) in [
            (1.1, 2.2),
            (3.0, 7.0),
            (-1.5, 0.25),
            (0.0, 0.0),
            (1e200, 1e200),
        ] {
            close(
                number(&e, &format!("atan2({x}, {y})")),
                x.patan2(y),
                "atan2",
            );
            close(
                number(&e, &format!("hypot({x}, {y})")),
                x.phypot(y),
                "hypot",
            );
            close(number(&e, &format!("pow({x}, {y})")), x.ppowf(y), "pow");
            close(
                number(&e, &format!("pow({x}, {})", y as i64)),
                x.ppowf(y as i64 as f64),
                "pow, whole exponent",
            );
            close(
                number(&e, &format!("pow({}, {y})", x as i64)),
                (x as i64 as f64).ppowf(y),
                "pow, whole base",
            );
        }
        for x in [1e-9, 0.5, 1.0, 2.5, 1e300] {
            close(number(&e, &format!("ln({x})")), x.pln(), "ln");
        }
        // Directly against the crate, too, for the scenario's hard arguments.
        assert_eq!(
            number(&e, "sin(1.1)").to_bits(),
            libm::sin(1.1f64).to_bits()
        );
        assert_eq!(
            number(&e, "pow(1.01, 0.37)").to_bits(),
            libm::pow(1.01f64, 0.37).to_bits()
        );
        assert_eq!(
            number(&e, "atan2(3.0, 7.0)").to_bits(),
            libm::atan2(3.0f64, 7.0).to_bits()
        );
        assert_eq!(
            number(&e, "hypot(3.0, 4.0)").to_bits(),
            libm::hypot(3.0f64, 4.0).to_bits()
        );
        // The exact ones of the table, and the whole power.
        assert_eq!(number(&e, "pow(2, 10)"), 1024.0);
        assert_eq!(number(&e, "pow(2, 62)"), 4611686018427387904.0);
        assert!(e.evaluate("pow(2, 63)", None, None).is_err());
        assert!(e.evaluate("pow(2, -1)", None, None).is_err());
        assert_eq!(number(&e, "min(3, 2.5)"), 2.5);
        assert_eq!(number(&e, "max(3, 2.5)"), 3.0);
        assert_eq!(number(&e, "max(3, 2)"), 3.0);
        assert!(matches!(
            e.evaluate("max(3, 2)", None, None).unwrap(),
            Outcome::Int(3)
        ));
        assert_eq!(number(&e, "clamp(5, 1.0, 3)"), 3.0);
        assert_eq!(
            number(&e, "clamp(5, 7, 3)"),
            3.0,
            "lo above hi gives hi, never a panic"
        );
        assert_eq!(number(&e, "clamp(5, 1, 3)"), 3.0);
        let clamped = e.evaluate("clamp(5, 1, 3)", None, None).unwrap();
        assert!(matches!(clamped, Outcome::Int(3)), "{clamped:?}");
        assert_eq!(number(&e, "min(0, 100 - health(\"Scout\"))"), 0.0);
    }

    #[test]
    fn a_whole_number_is_a_whole_and_nothing_else_is() {
        let (e, _session) = evaluator();
        for (text, want) in [("whole(3.0)", 3), ("whole(-12.0)", -12), ("whole(7)", 7)] {
            let got = e.evaluate(text, None, None).unwrap();
            assert_eq!(got, Outcome::Int(want), "{text}: {got:?}");
        }
        let (e, mut session) = evaluator();
        session
            .run("var.set", &json!({"name": "count", "value": 41}))
            .unwrap();
        // The evaluator reads the host it was made with: one made after the change.
        e.set_host(Host::of(&session));
        // A variable's number comes back a real: an index or a loop's end needs a whole.
        assert!(matches!(
            e.evaluate("variable(\"count\")", None, None).unwrap(),
            Outcome::Float(_)
        ));
        let got = e
            .evaluate("whole(variable(\"count\")) + 1", None, None)
            .unwrap();
        assert_eq!(got, Outcome::Int(42));
        for bad in ["whole(3.5)", "whole(0.1 + 0.2 - 0.3)", "whole(1.0 / 0.0)"] {
            let error = e.evaluate(bad, None, None).unwrap_err();
            assert!(error.contains("is not a whole number"), "{bad}: {error}");
        }
        // Whole numbers divide and take the rest as whole numbers, and a power of ten of
        // them is exact: what a rule that packs digits into a number needs.
        assert_eq!(
            e.evaluate("whole(7) / whole(2)", None, None).unwrap(),
            Outcome::Int(3),
            "whole numbers divide as whole numbers, cut off"
        );
        assert_eq!(number(&e, "whole(7) % whole(2)"), 1.0);
        assert_eq!(
            number(&e, "whole(27 - 27 % whole(pow(10, 1))) / pow(10, 1)"),
            2.0
        );
    }

    #[test]
    fn texts_join_with_plus_and_anything_becomes_a_text() {
        let (e, _session) = evaluator();
        for (text, want) in [
            ("\"r\" + text(3)", "r3"),
            ("\"b\" + text(1) + \"_\" + text(12)", "b1_12"),
            ("text(3.0)", "3"),
            ("text(2.5)", "2.5"),
            ("text(true) + text(false)", "truefalse"),
            ("text(\"as is\")", "as is"),
            ("\"\" + \"\"", ""),
        ] {
            let got = e.evaluate(text, None, None).unwrap();
            assert_eq!(got, Outcome::Text(want.into()), "{text}: {got:?}");
        }
        let error = e.evaluate("\"a\" + 3", None, None).unwrap_err();
        assert!(error.contains("Function not found: +"), "{error}");
        let error = e.evaluate("text(1.0 / 0.0)", None, None).unwrap_err();
        assert!(error.contains("not a finite number"), "{error}");
        // Long, but within the limit of a text.
        let long = format!("\"{}\"", "x".repeat(4000));
        let source = format!("{long} + {long}");
        assert_eq!(
            e.evaluate(&source, None, None).unwrap(),
            Outcome::Text("x".repeat(8000))
        );
        // Over the limit of a text: an error, never a panic or a text without its end.
        let source = format!("{long} + {long} + {long}");
        let error = e.evaluate(&source, None, None).unwrap_err();
        assert!(error.contains("too large"), "{error}");
    }

    #[test]
    fn the_parties_the_variables_and_the_world_are_read() {
        let (e, session) = evaluator();
        let who = session
            .live()
            .and_then(|sim| sim.bodies().next())
            .map(|(id, _)| id);
        let target = None;
        let number_for = |source: &str| match e.evaluate(source, who, target).unwrap() {
            Outcome::Int(n) => n as f64,
            Outcome::Float(x) => x,
            other => panic!("{source} gave {other:?}"),
        };
        assert_eq!(number_for("health($who)"), 100.0);
        assert_eq!(number_for("distance($who, $who)"), 0.0);
        assert_eq!(number_for("distance($who, position($who))"), 0.0);
        let error = e.evaluate("health($target)", who, target).unwrap_err();
        assert!(
            error.contains("`$target` has no value for this event"),
            "{error}"
        );
        let error = e.evaluate("health(\"Nobody\")", who, target).unwrap_err();
        assert!(
            error.contains("no entity has the id or name \"Nobody\" in the running world"),
            "{error}"
        );
        let error = e.evaluate("health(900)", who, target).unwrap_err();
        assert!(error.contains("no entity has the id 900"), "{error}");
        let error = e.evaluate("health(\"Crate\")", who, target).unwrap_err();
        assert!(error.contains("has no `health` component"), "{error}");
        let error = e
            .evaluate("variable(\"nothing\")", who, target)
            .unwrap_err();
        assert!(error.contains("no variable `nothing`"), "{error}");
        let error = e.evaluate("ground(1e9, 0)", who, target).unwrap_err();
        assert!(error.contains("outside the terrain"), "{error}");
        let height = session
            .current_ground()
            .and_then(|g| g.field.height_at(3.0, -4.0));
        if let Some(height) = height {
            assert_eq!(number(&e, "ground(3, -4)").to_bits(), height.to_bits());
        }
        assert_eq!(number(&e, "count(\"nobody\")"), 0.0);
        // The world's wind as the effects and the ballistics take it: the same vector, bit
        // for bit, from a world with a date and one without.
        let w = session.current_world().environment.wind_vector();
        assert_eq!(number(&e, "wind()[0]").to_bits(), w[0].to_bits());
        assert_eq!(number(&e, "wind()[1]"), 0.0);
        assert_eq!(number(&e, "wind()[2]").to_bits(), w[2].to_bits());
        assert_eq!(scan("wind()[0] + 1").unwrap().functions, ["wind"]);
    }

    #[test]
    fn the_text_is_scanned_for_what_it_uses_and_may_not_have() {
        let ok =
            scan("health($target) > 0 // a rule\n && max(0, -health(\"Oak\")) < variable(\"a\")")
                .unwrap();
        assert_eq!(ok.functions, ["health", "max", "variable"]);
        assert_eq!(ok.names, ["$target", "a"]);
        assert_eq!(
            check("`a$b` == \"c$d\"").unwrap().functions,
            Vec::<String>::new()
        );
        let error = check("$x").unwrap_err();
        assert!(
            error.contains("`$x` is not a name") && error.ends_with("(line 1, column 1)"),
            "{error}"
        );
        let error = check("1\n + 2 ** 3").unwrap_err();
        assert!(
            error.contains("`**`") && error.ends_with("(line 2, column 6)"),
            "{error}"
        );
        let error = check("\nfoo(1) + bar").unwrap_err();
        assert!(
            error.contains("unknown function `foo`") && error.contains("(line 2, column 1)"),
            "{error}"
        );
        let error = check("\n1 + bar").unwrap_err();
        assert!(
            error.contains("unknown name `bar`") && error.contains("(line 2, column 5)"),
            "{error}"
        );
        for source in [
            "let x = 1; x",
            "if true { 1 } else { 2 }",
            "eval(\"1\")",
            "x = 1",
        ] {
            assert!(check(source).is_err(), "{source}");
        }
        // The engine's place is Rhai's, in characters.
        let error = check("health(\"No\") >\n  && 1").unwrap_err();
        assert!(error.ends_with("(line 2, column 3)"), "{error}");
    }

    #[test]
    fn an_expression_over_the_operation_limit_is_an_error_at_once() {
        let mut session = Session::new(crate::example_world());
        session.run("sim.start", &Value::Null).unwrap();
        let e = Evaluator::with_max_operations(16);
        e.set_host(Host::of(&session));
        assert_eq!(number(&e, "1 + 2 + 3 + 4 + 5"), 15.0);
        let error = e
            .evaluate(
                "1 + 2 + 3 + 4 + 5 + 6 + 7 + 8 + 9 + 10 + 11 + 12",
                None,
                None,
            )
            .unwrap_err();
        assert_eq!(
            error,
            "the expression needs more than 16 operations, the limit of one expression"
        );
        // What the engine refuses by its depth and its size.
        let (e, _session) = evaluator();
        let deep = format!("{}1{}", "(".repeat(40), ")".repeat(40));
        let error = e.evaluate(&deep, None, None).unwrap_err();
        assert!(
            error.contains("syntax error") && error.contains("complexity"),
            "{error}"
        );
        let text = format!("\"{}\" + \"{}\"", "a".repeat(6000), "b".repeat(6000));
        let error = e.evaluate(&text, None, None).unwrap_err();
        assert!(error.contains("too large"), "{error}");
    }

    #[test]
    fn the_result_is_a_number_a_boolean_or_a_text_and_never_another_number() {
        let (e, _session) = evaluator();
        assert_eq!(e.evaluate("2", None, None).unwrap(), Outcome::Int(2));
        assert_eq!(e.evaluate("2.5", None, None).unwrap(), Outcome::Float(2.5));
        assert_eq!(e.evaluate("true", None, None).unwrap(), Outcome::Bool(true));
        assert_eq!(
            e.evaluate("\"a\" + \"b\"", None, None).unwrap(),
            Outcome::Text("ab".into())
        );
        assert_eq!(
            e.evaluate("[1, 2]", None, None).unwrap().describe(),
            "an array"
        );
        assert_eq!(
            e.evaluate("'c'", None, None).unwrap().describe(),
            "a character"
        );
        assert_eq!(
            e.evaluate("()", None, None).unwrap().describe(),
            "the unit `()`"
        );
        let inf = e.evaluate("1.0 / 0.0", None, None).unwrap();
        assert_eq!(
            inf.to_number(false).unwrap_err(),
            "the result is not a finite number (inf)"
        );
        let nan = e.evaluate("0.0 / 0.0", None, None).unwrap();
        assert_eq!(
            nan.to_json().unwrap_err(),
            "the result is not a finite number (NaN)"
        );
        let half = e.evaluate("5.0 / 2", None, None).unwrap();
        assert_eq!(
            half.to_number(true).unwrap_err(),
            "the result is 2.5, not a whole number"
        );
        assert_eq!(
            e.evaluate("4.0", None, None)
                .unwrap()
                .to_number(true)
                .unwrap(),
            json!(4)
        );
        assert_eq!(
            e.evaluate("2", None, None).unwrap().to_bool().unwrap_err(),
            "the result is 2, not `true` or `false`"
        );
        assert_eq!(
            e.evaluate("true", None, None)
                .unwrap()
                .to_number(false)
                .unwrap_err(),
            "the result is `true`, not a number"
        );
        assert_eq!(
            e.evaluate("\"x\"", None, None).unwrap().to_json().unwrap(),
            json!("x")
        );
        // Floats compare as Rhai does: within a relative epsilon, so a computed 0.3 is 0.3.
        assert!(
            e.evaluate("0.1 + 0.2 == 0.3", None, None)
                .unwrap()
                .to_bool()
                .unwrap()
        );
    }

    #[test]
    fn a_parameter_of_a_kind_that_takes_no_expression_is_left_alone() {
        assert!(takes_expressions(ParamType::Number) && takes_expressions(ParamType::Any));
        assert!(!takes_expressions(ParamType::String) && !takes_expressions(ParamType::Entity));
        assert_eq!(expression(&json!({"expr": "1"})), Some("1"));
        assert_eq!(expression(&json!({"expr": 1})), None);
        assert_eq!(expression(&json!({"expr": "1", "x": 2})), None);
        assert_eq!(expression(&json!("1")), None);
        assert_eq!(placeholder(ParamType::Integer), json!(1));
    }
}
