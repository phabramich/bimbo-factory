use schemars::schema_for;
use serde_json::Value;

use crate::entities::Entity;
use crate::model::BimboModel;
use crate::transaction::PatchTransaction;

pub fn model_json_schema() -> Value {
    serde_json::to_value(schema_for!(BimboModel)).unwrap_or(Value::Null)
}

pub fn entity_json_schema() -> Value {
    serde_json::to_value(schema_for!(Entity)).unwrap_or(Value::Null)
}

pub fn patch_transaction_json_schema() -> Value {
    serde_json::to_value(schema_for!(PatchTransaction)).unwrap_or(Value::Null)
}
