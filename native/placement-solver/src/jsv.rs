//! JS-style reading of the JSON data (serde_json::Value with preserve_order): own-property lookups, the JS key order of
//! `Object.keys` (array-index keys ascending first, then the rest in insertion order), and the small coercions the remake
//! uses everywhere (numOr, posIntOr, Number.isInteger, truthiness).
use serde_json::{Map, Value};

pub type Obj = Map<String, Value>;

/// A canonical array index ("0", "1", … < 2^32 − 1) — these come first in JS property order.
pub fn is_index_key(k: &str) -> bool {
    if k.is_empty() || k.len() > 10 { return false; }
    if k == "0" { return true; }
    if k.starts_with('0') { return false; }
    if !k.bytes().all(|c| c.is_ascii_digit()) { return false; }
    k.parse::<u64>().map(|n| n < 4294967295).unwrap_or(false)
}

/// Keys of an object in JS `Object.keys` order.
pub fn js_keys(o: &Obj) -> Vec<&str> {
    let mut idx: Vec<(u64, &str)> = Vec::new();
    let mut rest: Vec<&str> = Vec::new();
    for k in o.keys() {
        if is_index_key(k) { idx.push((k.parse().unwrap(), k.as_str())); } else { rest.push(k.as_str()); }
    }
    idx.sort_by_key(|x| x.0);
    let mut out: Vec<&str> = idx.into_iter().map(|x| x.1).collect();
    out.extend(rest);
    out
}
/// Entries of an object in JS order.
pub fn js_entries(o: &Obj) -> Vec<(&str, &Value)> { js_keys(o).into_iter().map(|k| (k, &o[k])).collect() }

/// `map && typeof map === 'object' && Object.hasOwn(map, id) && map[id] && typeof map[id] === 'object' ? map[id] : null`
pub fn own<'a>(map: Option<&'a Value>, id: &str) -> Option<&'a Value> {
    let m = map?.as_object()?;
    let v = m.get(id)?;
    if v.is_object() || v.is_array() { Some(v) } else { None }
}

pub fn get<'a>(v: &'a Value, k: &str) -> Option<&'a Value> { v.as_object().and_then(|o| o.get(k)) }
pub fn obj(v: Option<&Value>) -> Option<&Obj> { v.and_then(|x| x.as_object()) }
pub fn arr(v: Option<&Value>) -> Option<&Vec<Value>> { v.and_then(|x| x.as_array()) }
pub fn num(v: Option<&Value>) -> Option<f64> { v.and_then(|x| x.as_f64()) }
pub fn str_<'a>(v: Option<&'a Value>) -> Option<&'a str> { v.and_then(|x| x.as_str()) }
pub fn bool_(v: Option<&Value>) -> Option<bool> { v.and_then(|x| x.as_bool()) }

/// `typeof v === 'number' && Number.isFinite(v) ? v : d`
pub fn num_or(v: Option<&Value>, d: f64) -> f64 { match num(v) { Some(x) if x.is_finite() => x, _ => d } }
/// `Number.isInteger(v)`
pub fn is_int(v: Option<&Value>) -> bool { matches!(num(v), Some(x) if x.is_finite() && x.trunc() == x) }
pub fn int_of(v: Option<&Value>) -> Option<i64> { match num(v) { Some(x) if x.is_finite() && x.trunc() == x => Some(x as i64), _ => None } }
/// `Number.isInteger(v) && v > 0 ? v : d`
pub fn pos_int_or(v: Option<&Value>, d: i64) -> i64 { match int_of(v) { Some(x) if x > 0 => x, _ => d } }
/// JS truthiness of a JSON value
pub fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => { let x = n.as_f64().unwrap_or(0.0); x != 0.0 && !x.is_nan() }
        Some(Value::String(s)) => !s.is_empty(),
        Some(_) => true,
    }
}
/// `Number(v)` of a JSON value (null → 0, bool → 0/1, string parsed like JS, object/array → NaN except [] → 0)
pub fn to_number(v: Option<&Value>) -> f64 {
    match v {
        None => f64::NAN,
        Some(Value::Null) => 0.0,
        Some(Value::Bool(b)) => if *b { 1.0 } else { 0.0 },
        Some(Value::Number(n)) => n.as_f64().unwrap_or(f64::NAN),
        Some(Value::String(s)) => str_to_number(s),
        Some(Value::Array(a)) => if a.is_empty() { 0.0 } else if a.len() == 1 { to_number(Some(&a[0])) } else { f64::NAN },
        Some(Value::Object(_)) => f64::NAN,
    }
}
/// JS ToNumber of a string (trimmed; "" → 0; decimal / hex / Infinity)
pub fn str_to_number(s: &str) -> f64 {
    let t = s.trim();
    if t.is_empty() { return 0.0; }
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) { return i64::from_str_radix(h, 16).map(|x| x as f64).unwrap_or(f64::NAN); }
    match t { "Infinity" | "+Infinity" => return f64::INFINITY, "-Infinity" => return f64::NEG_INFINITY, _ => {} }
    if t.bytes().any(|c| c.is_ascii_alphabetic() && c != b'e' && c != b'E') { return f64::NAN; }
    t.parse::<f64>().unwrap_or(f64::NAN)
}
/// `Number.isFinite(+x) ? +x : d` style: finite number of a value or the default
pub fn finite_or(v: Option<&Value>, d: f64) -> f64 { let x = to_number(v); if x.is_finite() { x } else { d } }

/// strings of an array value (non-strings skipped)
pub fn strs(v: Option<&Value>) -> Vec<String> {
    arr(v).map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect()).unwrap_or_default()
}
