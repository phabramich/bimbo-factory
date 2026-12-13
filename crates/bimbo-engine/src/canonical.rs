use serde_json::{Map, Number, Value};
use sha2::{Digest, Sha256};

/// Recursively normalizes `-0.0` numbers to `0.0` so canonical JSON fingerprints
/// are identical across signed-zero float representations.
pub fn normalize_json(value: &Value) -> Value {
    match value {
        Value::Null | Value::Bool(_) | Value::String(_) => value.clone(),
        Value::Number(num) => {
            if let Some(f) = num.as_f64() {
                if f == 0.0 && f.is_sign_negative() {
                    if let Some(pos_zero) = Number::from_f64(0.0) {
                        return Value::Number(pos_zero);
                    }
                }
            }
            Value::Number(num.clone())
        }
        Value::Array(items) => Value::Array(items.iter().map(normalize_json).collect()),
        Value::Object(map) => {
            let mut out = Map::new();
            for (k, v) in map {
                out.insert(k.clone(), normalize_json(v));
            }
            Value::Object(out)
        }
    }
}

/// Serializes `value` to deterministic canonical JSON bytes (`BTreeMap`-sorted keys,
/// `-0.0` normalized to `0.0`).
pub fn canonical_json_bytes(value: &Value) -> Vec<u8> {
    let normalized = normalize_json(value);
    serde_json::to_vec(&normalized).unwrap_or_default()
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

pub fn fingerprint_value(value: &Value) -> String {
    sha256_hex(&canonical_json_bytes(value))
}
