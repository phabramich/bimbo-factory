use serde_json::{Map, Value};
use thiserror::Error;

use crate::model::BimboModel;
use crate::validate::{validate_model, ValidationError};
use crate::{BIMBO_FORMAT, BIMBO_VERSION};

#[derive(Debug, Error)]
pub enum MigrationError {
    #[error("invalid JSON document: {0}")]
    InvalidShape(String),
    #[error("unsupported format '{0}'")]
    UnsupportedFormat(String),
    #[error("unsupported source version '{0}'")]
    UnsupportedVersion(String),
    #[error("deserialization failed after migration: {0}")]
    Deserialize(#[from] serde_json::Error),
    #[error("migrated model failed validation with {0:?}")]
    Validation(Vec<ValidationError>),
}

/// Losslessly upgrades a `v0.1.0` or `v0.2.0` `bimbo` JSON document to the current version (`v0.3.0`).
pub fn migrate_to_current(mut doc: Value) -> Result<BimboModel, MigrationError> {
    let obj = doc
        .as_object_mut()
        .ok_or_else(|| MigrationError::InvalidShape("root must be a JSON object".into()))?;

    let format = obj
        .get("format")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    if format != BIMBO_FORMAT {
        return Err(MigrationError::UnsupportedFormat(format));
    }

    let version = obj
        .get("version")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();

    if version == BIMBO_VERSION {
        let model: BimboModel = serde_json::from_value(doc)?;
        validate_model(&model).map_err(MigrationError::Validation)?;
        return Ok(model);
    }

    if matches!(version.as_str(), "0.2.0" | "0.3.0" | "0.4.0") {
        obj.insert("version".into(), Value::String(BIMBO_VERSION.to_owned()));
        let model: BimboModel = serde_json::from_value(doc)?;
        validate_model(&model).map_err(MigrationError::Validation)?;
        return Ok(model);
    }

    if version != "0.1.0" {
        return Err(MigrationError::UnsupportedVersion(version));
    }

    obj.insert("version".into(), Value::String(BIMBO_VERSION.to_owned()));

    let entities = obj
        .get_mut("entities")
        .and_then(Value::as_object_mut)
        .ok_or_else(|| MigrationError::InvalidShape("entities must be a JSON object".into()))?;

    for entity_val in entities.values_mut() {
        let Some(eobj) = entity_val.as_object_mut() else {
            return Err(MigrationError::InvalidShape(
                "every entity entry must be a JSON object".into(),
            ));
        };
        let ty = eobj
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();

        match ty.as_str() {
            "WallType" => {
                eobj.insert("type".into(), Value::String("AssemblyType".into()));
                eobj.insert("usage".into(), Value::String("wall".into()));
            }
            "SlabType" => {
                eobj.insert("type".into(), Value::String("AssemblyType".into()));
                eobj.insert("usage".into(), Value::String("slab".into()));
            }
            "Site" => {
                if let Some(b) = eobj.get("boundary").cloned() {
                    if b.is_object() {
                        eobj.insert("boundary".into(), wrap_polygon_as_region(b));
                    }
                }
            }
            "GridAxis" => {
                let start = eobj
                    .remove("start")
                    .ok_or_else(|| MigrationError::InvalidShape("GridAxis missing start".into()))?;
                let end = eobj
                    .remove("end")
                    .ok_or_else(|| MigrationError::InvalidShape("GridAxis missing end".into()))?;
                eobj.insert("curve".into(), line_curve(start, end));
            }
            "Wall" => {
                let start = eobj
                    .remove("start")
                    .ok_or_else(|| MigrationError::InvalidShape("Wall missing start".into()))?;
                let end = eobj
                    .remove("end")
                    .ok_or_else(|| MigrationError::InvalidShape("Wall missing end".into()))?;
                let height = eobj
                    .remove("height")
                    .ok_or_else(|| MigrationError::InvalidShape("Wall missing height".into()))?;
                eobj.insert("curve".into(), line_curve(start, end));
                let mut span = Map::new();
                span.insert("mode".into(), Value::String("fixed".into()));
                span.insert("height".into(), height);
                eobj.insert("span".into(), Value::Object(span));
            }
            "Opening" => {
                let offset = eobj.remove("offsetAlongAxis").ok_or_else(|| {
                    MigrationError::InvalidShape("Opening missing offsetAlongAxis".into())
                })?;
                let sill = eobj.remove("sillHeight").ok_or_else(|| {
                    MigrationError::InvalidShape("Opening missing sillHeight".into())
                })?;
                let width = eobj
                    .remove("width")
                    .ok_or_else(|| MigrationError::InvalidShape("Opening missing width".into()))?;
                let height = eobj
                    .remove("height")
                    .ok_or_else(|| MigrationError::InvalidShape("Opening missing height".into()))?;
                let mut placement = Map::new();
                placement.insert("host".into(), Value::String("wall".into()));
                placement.insert("offsetAlongAxis".into(), offset);
                placement.insert("sillHeight".into(), sill);
                placement.insert("width".into(), width);
                placement.insert("height".into(), height);
                eobj.insert("placement".into(), Value::Object(placement));
            }
            "Slab" => {
                if let Some(geom) = eobj.remove("geometry") {
                    eobj.insert("geometry".into(), wrap_polygon_as_region(geom));
                }
                let kind = eobj.get("kind").and_then(Value::as_str).unwrap_or_default();
                let structural = matches!(kind, "floor" | "foundation");
                eobj.insert("structural".into(), Value::Bool(structural));
            }
            "Space" => {
                if let Some(geom) = eobj.remove("geometry") {
                    eobj.insert("geometry".into(), wrap_polygon_as_region(geom));
                }
            }
            _ => {}
        }
    }

    let model: BimboModel = serde_json::from_value(doc)?;
    validate_model(&model).map_err(MigrationError::Validation)?;
    Ok(model)
}

/// Alias kept for backwards compatibility; upgrades `v0.1.0` or `v0.2.0` to current `BIMBO_VERSION`.
pub fn migrate_v01_to_v02(doc: Value) -> Result<BimboModel, MigrationError> {
    migrate_to_current(doc)
}

fn line_curve(start: Value, end: Value) -> Value {
    let mut m = Map::new();
    m.insert("kind".into(), Value::String("line".into()));
    m.insert("start".into(), start);
    m.insert("end".into(), end);
    Value::Object(m)
}

fn wrap_polygon_as_region(poly: Value) -> Value {
    let mut m = match poly {
        Value::Object(map) => map,
        other => {
            let mut map = Map::new();
            map.insert("outer".into(), other);
            map
        }
    };
    m.insert("kind".into(), Value::String("polygon".into()));
    Value::Object(m)
}
