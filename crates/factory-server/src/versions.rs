//! A library publication never rewrites an existing branch. Designers review
//! the affected instances of a single type before replacing that binding.
use std::collections::BTreeMap;

use axum::{
    extract::{Path, State},
    http::StatusCode,
    Json,
};
use bimbo_intents::{compile_intent, BatchItem, Intent, UuidIdGenerator};
use bimbo_schema::{BimboModel, Entity, MeshFormat, ShapeAsset};
use factory_vcs::{evaluate_family, EvaluatedFamily, FamilyKind, FamilyRecord, VcsError};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::{
    error::FactoryApiError,
    routes::{commit_compiled_to_workspace, library_definitions},
    state::{build_family_preview_glb, FactoryState},
};

pub async fn history(
    State(state): State<FactoryState>,
    Path(id): Path<String>,
) -> Result<Json<Vec<FamilyRecord>>, FactoryApiError> {
    state.ensure_default_library_seeded()?;
    Ok(Json(state.lock_vcs()?.family_versions(&id)?))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Publish {
    expected_version: String,
    version: String,
    name: String,
    description: String,
    #[serde(default)]
    params: BTreeMap<String, Value>,
    asset_sha256: Option<String>,
    bbox_min: Option<[f64; 3]>,
    bbox_max: Option<[f64; 3]>,
}

fn invalid(message: &str) -> FactoryApiError {
    VcsError::InvalidArgument(message.into()).into()
}
fn stale() -> FactoryApiError {
    FactoryApiError::new(
        StatusCode::CONFLICT,
        "STALE_REVIEW",
        "The model has changed. Preview the changes again.",
    )
}

pub async fn publish(
    State(state): State<FactoryState>,
    Path(id): Path<String>,
    Json(req): Json<Publish>,
) -> Result<(StatusCode, Json<FamilyRecord>), FactoryApiError> {
    let mut next = state.lock_vcs()?.get_family(&id)?;
    if next.version != req.expected_version {
        return Err(stale());
    }
    if req.version.is_empty()
        || req.version.len() > 48
        || !req
            .version
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-_+".contains(&b))
    {
        return Err(invalid("Invalid version"));
    }
    if next.version == req.version {
        return Err(VcsError::AlreadyExists(req.version).into());
    }
    next.name = req.name;
    next.description = req.description;
    next.version = req.version;
    next.created_at_ms = 0;
    next.created_by = "library-ui".into();
    if let Some(sha) = req.asset_sha256 {
        if !matches!(
            evaluate_family(&next, &BTreeMap::new())?.shape,
            ShapeAsset::MeshRef { .. }
        ) {
            return Err(invalid("Only GLB families support GLB replacement."));
        }
        let (Some(min), Some(max)) = (req.bbox_min, req.bbox_max) else {
            return Err(invalid("GLB bounds are required."));
        };
        if !(0..3).all(|i| min[i].is_finite() && max[i].is_finite() && min[i] < max[i]) {
            return Err(invalid("Invalid GLB bounds"));
        }
        let asset = state
            .lock_vcs()?
            .get_factory_asset(&sha)?
            .filter(|a| a.meta.format == "glb")
            .ok_or_else(|| invalid("GLB not found"))?;
        state.engine.put_asset("glb", &asset.data)?;
        next.definition["shape"] = json!(ShapeAsset::MeshRef {
            sha256: sha.clone(),
            format: MeshFormat::Glb,
            bbox_min: min,
            bbox_max: max
        });
        next.asset_sha256 = Some(sha);
    }
    let eval = evaluate_family(&next, &req.params)?;
    if next.kind == FamilyKind::Parametric {
        for def in &mut next.params_schema {
            if let Some(value) = eval.resolved_params.get(&def.key) {
                def.default_value = value.clone()
            }
        }
        let bytes = build_family_preview_glb(&eval)?;
        let asset = state.lock_vcs()?.put_factory_asset(
            &format!("{}-{}.glb", next.slug, next.version),
            &next.description,
            "glb",
            "model/gltf-binary",
            &next.tags,
            &bytes,
            "library-ui",
        )?;
        state.engine.put_asset("glb", &bytes)?;
        next.asset_sha256 = Some(asset.sha256);
    }
    let record = state
        .lock_vcs()?
        .publish_family(&next, &req.expected_version)?;
    Ok((StatusCode::CREATED, Json(record)))
}

pub fn check_target(
    model: &BimboModel,
    family: &FamilyRecord,
    eval: &EvaluatedFamily,
) -> Result<(), FactoryApiError> {
    let Some(existing) = model.entities.get(&eval.type_id) else {
        return Ok(());
    };
    let expected = format!("{}@{}", family.id, family.version);
    if let Entity::FamilyType(t) = existing.as_ref() {
        if t.meta.external_ref.as_ref().is_some_and(|r| {
            r.source_system.as_deref() == Some("bimbo-factory-library")
                && r.source_id.as_deref() == Some(&expected)
        }) && t.shape == eval.shape
            && t.category == eval.category
            && t.hosting == eval.hosting
            && t.connectors == eval.connectors
        {
            return Ok(());
        }
    }
    Err(FactoryApiError::new(
        StatusCode::CONFLICT,
        "MODIFIED_LIBRARY_TYPE",
        "This type has changed in the model. Review it before inserting.",
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Update {
    branch: String,
    family_id: String,
    version: String,
    from_type: Option<String>,
    #[serde(default)]
    params: BTreeMap<String, Value>,
    /// Omitted for preview. Bound to the exact snapshot and chosen replacement.
    apply_token: Option<String>,
}

pub async fn update(
    State(state): State<FactoryState>,
    Path(slug): Path<String>,
    Json(req): Json<Update>,
) -> Result<Json<Value>, FactoryApiError> {
    let (repo, branch, family) = {
        let vcs = state.lock_vcs()?;
        let repo = vcs.get_repo_by_slug(&slug)?;
        let branch = vcs.get_branch(&repo.id, &req.branch)?;
        (
            repo,
            branch,
            vcs.family_version(&req.family_id, Some(&req.version))?,
        )
    };
    let live =
        state.ensure_branch_workspace(&repo.id, &branch.head_commit, &branch.workspace_doc_id)?;
    let eval = evaluate_family(&family, &req.params)?;
    check_target(&live, &family, &eval)?;
    let mut groups = BTreeMap::<String, Vec<&bimbo_schema::FamilyInstanceEntity>>::new();
    for entity in live.entities.values() {
        if let Entity::FamilyInstance(inst) = entity.as_ref() {
            groups.entry(inst.type_id.clone()).or_default().push(inst);
        }
    }
    let prefix = format!("{}@", family.id);
    let mut types = Vec::new();
    let mut selected = None;
    for (id, instances) in &groups {
        let Some(Entity::FamilyType(t)) = live.entities.get(id).map(AsRef::as_ref) else {
            continue;
        };
        let Some(r) = &t.meta.external_ref else {
            continue;
        };
        if r.source_system.as_deref() != Some("bimbo-factory-library") || id == &eval.type_id {
            continue;
        }
        let Some(version) = r.source_id.as_deref().and_then(|v| v.strip_prefix(&prefix)) else {
            continue;
        };
        types.push(json!({"typeId":id,"name":t.name,"version":version,"count":instances.len()}));
        if req.from_type.as_ref() == Some(id) {
            selected = Some((t, instances))
        }
    }
    if req.from_type.is_none() && req.apply_token.is_none() {
        return Ok(Json(json!({"types":types})));
    }
    let Some((old, instances)) = selected else {
        return Err(stale());
    };
    if let Some(sha) = eval.shape.asset_sha256() {
        if state.engine.get_asset(sha)?.is_none() {
            return Err(invalid("The model store is missing the GLB file."));
        }
    }
    let (mut items, meta) = library_definitions(Some(&live), &family, &eval);
    for inst in instances {
        let mut next = inst.meta.clone();
        let mut source = meta.external_ref.clone();
        if let Some(r) = &mut source {
            r.ifc_guid = next.external_ref.as_ref().and_then(|r| r.ifc_guid.clone());
        }
        next.external_ref = source;
        items.push(BatchItem {
            as_ref: None,
            intent: Box::new(Intent::UpdateFamilyInstance {
                id: inst.id.clone(),
                type_id: Some(eval.type_id.clone()),
                name: None,
                placement: None,
                mirrored: None,
                material_override_id: None,
                scale: None,
                meta: Some(next),
            }),
        });
    }
    let intent = Intent::Batch { items };
    let compiled = compile_intent(
        &live,
        &intent,
        format!("tx:{}", uuid::Uuid::new_v4()),
        &mut UuidIdGenerator::new(),
    )?;
    let token = bimbo_engine::fingerprint_value(&json!([
        repo.id,
        branch.workspace_doc_id,
        branch.head_commit,
        live.revision,
        live.entities,
        old.id,
        eval.type_id,
        intent
    ]));
    let mut response = json!({"types":types,"token":token,"revision":live.revision,
        "instances":instances.iter().map(|i|json!({"id":i.id,"name":i.name,"storey":i.parent})).collect::<Vec<_>>(),
        "before":{"name":old.name,"bbox":old.shape.local_aabb(),"ports":old.connectors.len()},
        "after":{"name":eval.type_name,"bbox":eval.bbox,"ports":eval.connectors.len(),"typeId":eval.type_id},
        "diagnostics":compiled.diagnostics});
    if let Some(expected) = req.apply_token {
        let vcs = state.lock_vcs()?;
        let current = vcs.get_branch(&repo.id, &req.branch)?;
        if expected != token
            || current.head_commit != branch.head_commit
            || current.workspace_doc_id != branch.workspace_doc_id
        {
            return Err(stale());
        }
        let rev = commit_compiled_to_workspace(
            &state,
            &branch.workspace_doc_id,
            &compiled,
            "family-update",
            Some(json!(intent)),
        )?;
        response["appliedRevision"] = json!(rev);
    }
    Ok(Json(response))
}
