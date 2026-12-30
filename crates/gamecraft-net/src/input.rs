//! The input record: what a client asks of its character for one tick, as bytes.
//!
//! An input is the parameters of the engine's `sim.input` without the `entity` (the server
//! knows whose character it is): a JSON object, such as `{"forward": 1, "yaw_deg": 90}`. It
//! travels as a list of fields, each a key and a value. A key the engine's `sim.input` knows
//! is one byte, its index in [`KEYS`]; another is written out, so a field added to the engine
//! later still travels. A number keeps its exact bits (an `f64` as its eight bytes, an integer
//! as a variable-length integer), so the server applies bit for bit what the client predicted
//! with (`docs/design/networking.md`, *Prediction*). Nested values (`face`, `actions`) are
//! written as JSON text.
//!
//! [`encode`] and [`decode`] are inverse: `decode(encode(x)) == x` for every object they
//! accept, and [`decode`] takes any bytes whatever and gives an object or an error.

use serde_json::{Map, Number, Value};

use crate::wire::{Reader, Writer, unzigzag, zigzag};
use crate::{MAX_INPUT_BYTES, NetError};

/// The keys of `sim.input`, by their byte. Append only: a key's byte never changes.
pub const KEYS: [&str; 43] = [
    "forward",
    "right",
    "yaw_deg",
    "pitch_deg",
    "run",
    "jump",
    "interact",
    "fire",
    "aiming",
    "stance",
    "stance_adjust",
    "pace",
    "pace_adjust",
    "lean",
    "lean_adjust",
    "head_yaw_deg",
    "head_pitch_deg",
    "vault",
    "fire_mode",
    "zero_adjust",
    "hold_breath",
    "flashlight",
    "weapon",
    "weapon_slot",
    "weapon_switch",
    "weapon_previous",
    "reload",
    "raise_held",
    "actions",
    "throttle",
    "steer",
    "brake",
    "handbrake",
    "clutch",
    "gear_up",
    "gear_down",
    "diff_lock",
    "seat_next",
    "seat_previous",
    "face",
    "face_entity",
    "treat",
    "grab",
];

/// The byte of a key written out.
const KEY_TEXT: u8 = 255;
/// The most fields of one input.
pub const MAX_FIELDS: usize = 64;
/// The most bytes of a key written out.
const MAX_KEY_BYTES: usize = 64;

const NULL: u8 = 0;
const FALSE: u8 = 1;
const TRUE: u8 = 2;
const FLOAT: u8 = 3;
const NEGATIVE: u8 = 4;
const UNSIGNED: u8 = 5;
const TEXT: u8 = 6;
const JSON: u8 = 7;

/// Writes `bytes` with their length.
fn blob(w: &mut Writer, bytes: &[u8]) {
    w.var_u64(bytes.len() as u64);
    w.raw(bytes);
}

/// The input as bytes. The `entity` field is not part of an input and is an error, and so is
/// a record above [`MAX_INPUT_BYTES`] or with more than [`MAX_FIELDS`] fields.
pub fn encode(input: &Map<String, Value>) -> Result<Vec<u8>, NetError> {
    if input.len() > MAX_FIELDS {
        return Err(NetError::TooLarge {
            what: "the fields of an input",
            size: input.len(),
            max: MAX_FIELDS,
        });
    }
    let mut keys: Vec<&String> = input.keys().collect();
    keys.sort();
    let mut w = Writer::new();
    w.var_u64(keys.len() as u64);
    for key in keys {
        if key.as_str() == "entity" {
            return Err(NetError::Malformed {
                what: "input",
                detail: "it names an `entity`; the server applies a seat's input to the \
                         character the seat plays, so leave it out"
                    .to_string(),
            });
        }
        match KEYS.iter().position(|known| *known == key.as_str()) {
            Some(index) => w.u8(u8::try_from(index).unwrap_or(KEY_TEXT)),
            None => {
                if key.len() > MAX_KEY_BYTES {
                    return Err(NetError::TooLarge {
                        what: "the name of an input's field, in bytes,",
                        size: key.len(),
                        max: MAX_KEY_BYTES,
                    });
                }
                w.u8(KEY_TEXT);
                blob(&mut w, key.as_bytes());
            }
        }
        match input.get(key.as_str()).unwrap_or(&Value::Null) {
            Value::Null => w.u8(NULL),
            Value::Bool(false) => w.u8(FALSE),
            Value::Bool(true) => w.u8(TRUE),
            Value::Number(n) => {
                if let Some(u) = n.as_u64() {
                    w.u8(UNSIGNED);
                    w.var_u64(u);
                } else if let Some(i) = n.as_i64() {
                    w.u8(NEGATIVE);
                    w.var_u64(zigzag(i));
                } else {
                    let f = n.as_f64().unwrap_or(0.0);
                    w.u8(FLOAT);
                    w.raw(&f.to_bits().to_le_bytes());
                }
            }
            Value::String(s) => {
                w.u8(TEXT);
                blob(&mut w, s.as_bytes());
            }
            nested => {
                let text = serde_json::to_string(nested).map_err(|e| NetError::Malformed {
                    what: "input",
                    detail: format!("its field `{key}` cannot be written: {e}"),
                })?;
                w.u8(JSON);
                blob(&mut w, text.as_bytes());
            }
        }
        if w.len() > MAX_INPUT_BYTES {
            break;
        }
    }
    if w.len() > MAX_INPUT_BYTES {
        return Err(NetError::TooLarge {
            what: "an input, in bytes,",
            size: w.len(),
            max: MAX_INPUT_BYTES,
        });
    }
    Ok(w.into_bytes())
}

/// Reads an input record. Any bytes whatever give an object or an error.
pub fn decode(bytes: &[u8]) -> Result<Map<String, Value>, NetError> {
    if bytes.len() > MAX_INPUT_BYTES {
        return Err(NetError::TooLarge {
            what: "an input, in bytes,",
            size: bytes.len(),
            max: MAX_INPUT_BYTES,
        });
    }
    let mut r = Reader::new(bytes);
    let count = r.count("input fields", MAX_FIELDS)?;
    let mut out = Map::new();
    for _ in 0..count {
        let code = r.u8("input key")?;
        let key = if code == KEY_TEXT {
            let len = r.count("input key", MAX_KEY_BYTES)?;
            let text = r.take(len, "input key")?;
            String::from_utf8(text.to_vec()).map_err(|_| NetError::Malformed {
                what: "input key",
                detail: "it is not UTF-8 text".to_string(),
            })?
        } else {
            KEYS.get(usize::from(code))
                .ok_or_else(|| NetError::Malformed {
                    what: "input key",
                    detail: format!(
                        "{code} names no field; 0 to {} are the fields of sim.input and 255 \
                         a name written out",
                        KEYS.len().saturating_sub(1)
                    ),
                })?
                .to_string()
        };
        if key == "entity" {
            return Err(NetError::Malformed {
                what: "input key",
                detail: "an input names no `entity`".to_string(),
            });
        }
        let value = match r.u8("input value")? {
            NULL => Value::Null,
            FALSE => Value::Bool(false),
            TRUE => Value::Bool(true),
            UNSIGNED => Value::Number(Number::from(r.var_u64("input number")?)),
            NEGATIVE => Value::Number(Number::from(unzigzag(r.var_u64("input number")?))),
            FLOAT => {
                let raw = r.take(8, "input number")?;
                let eight: [u8; 8] = raw.try_into().map_err(|_| NetError::Truncated {
                    what: "input number",
                    at: 0,
                    len: raw.len(),
                })?;
                let f = f64::from_bits(u64::from_le_bytes(eight));
                Value::Number(Number::from_f64(f).ok_or_else(|| NetError::Malformed {
                    what: "input number",
                    detail: format!("{f} is not a finite number"),
                })?)
            }
            TEXT => {
                let len = r.count("input text", MAX_INPUT_BYTES)?;
                let text = r.take(len, "input text")?;
                Value::String(String::from_utf8(text.to_vec()).map_err(|_| {
                    NetError::Malformed {
                        what: "input text",
                        detail: "it is not UTF-8 text".to_string(),
                    }
                })?)
            }
            JSON => {
                let len = r.count("input value", MAX_INPUT_BYTES)?;
                let text = r.take(len, "input value")?;
                serde_json::from_slice(text).map_err(|e| NetError::Malformed {
                    what: "input value",
                    detail: format!("it is not JSON: {e}"),
                })?
            }
            other => {
                return Err(NetError::Malformed {
                    what: "input value",
                    detail: format!("{other} is no kind of value; 0 to 7 are"),
                });
            }
        };
        if out.insert(key.clone(), value).is_some() {
            return Err(NetError::Malformed {
                what: "input key",
                detail: format!("`{key}` is given twice"),
            });
        }
    }
    r.finish("input")?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_math::Rng;
    use serde_json::json;

    fn object(value: Value) -> Map<String, Value> {
        match value {
            Value::Object(map) => map,
            _ => panic!("not an object"),
        }
    }

    #[test]
    fn an_input_comes_back_exactly() {
        let input = object(json!({
            "forward": 1,
            "right": -0.25,
            "yaw_deg": 93.123_456_789_012_34,
            "pitch_deg": -1.0e-300,
            "run": true,
            "jump": false,
            "stance": "crouch",
            "stance_adjust": -1,
            "face": [1.5, 0.0, -2.0],
            "face_entity": null,
            "a_field_of_tomorrow": 7,
        }));
        let bytes = encode(&input).unwrap();
        assert_eq!(decode(&bytes).unwrap(), input);
        // Bits, not decimals: the same f64 after the trip.
        let back = decode(&bytes).unwrap();
        assert_eq!(
            back["yaw_deg"].as_f64().unwrap().to_bits(),
            93.123_456_789_012_34f64.to_bits()
        );
    }

    #[test]
    fn a_walk_is_a_few_bytes() {
        let input = object(json!({"forward": 1, "yaw_deg": 90.5, "run": true}));
        assert!(encode(&input).unwrap().len() <= 16);
    }

    #[test]
    fn an_entity_and_a_long_record_are_refused() {
        assert!(encode(&object(json!({"entity": 3}))).is_err());
        let long = object(json!({"stance": "x".repeat(MAX_INPUT_BYTES)}));
        assert!(matches!(encode(&long), Err(NetError::TooLarge { .. })));
    }

    #[test]
    fn hostile_bytes_are_errors_never_panics() {
        let good = encode(&object(json!({"forward": 1, "face": [1, 2, 3]}))).unwrap();
        for cut in 0..good.len() {
            assert!(decode(&good[..cut]).is_err(), "cut at {cut}");
        }
        assert!(decode(&[1, 200, 0]).is_err());
        assert!(decode(&[2, 0, 0, 0, 0]).is_err(), "a key twice");
        let mut nan = vec![1, 0, FLOAT];
        nan.extend_from_slice(&f64::NAN.to_bits().to_le_bytes());
        assert!(decode(&nan).is_err());
        let mut rng = Rng::new(3);
        for _ in 0..50_000 {
            let len = rng.below(40) as usize;
            let bytes: Vec<u8> = (0..len).map(|_| rng.below(256) as u8).collect();
            if let Ok(map) = decode(&bytes) {
                // What reads is what writes: the same object again.
                assert_eq!(decode(&encode(&map).unwrap()).unwrap(), map);
            }
        }
    }
}
