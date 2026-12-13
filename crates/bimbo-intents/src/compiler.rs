use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::PI;
use std::sync::Arc;

use bimbo_schema::{
    diff_models_as_patch, dist2, point_in_polygon, point_on_segment, quat_norm, ring_signed_area,
    segments_properly_intersect, validate_entity_id, validate_model, AssemblyTypeEntity,
    BimboModel, BuildingEntity, ColumnEntity, ConnectorDef, CoveringEntity, CoveringSurface,
    CurtainOverrides, CurtainPanelOverride, CurtainPanelReplacement, CurtainWallEntity,
    CurtainWallTypeEntity, Curve2, Curve3, Entity, EntityId, EntityMeta, EntityType, Excavation,
    FamilyInstanceEntity, FamilyTypeEntity, FootingEntity, FootingGeometry, GridAxisEntity,
    GroupEntity, HeightField, HostPlacement, JoinPolicy, MassEntity, MassForm, MaterialEntity,
    MaterialLayer, MemberEntity, MepNodeEntity, MepNodeKind, MepSegmentEntity, MepSystemEntity,
    ModelIndex, ModelLinkEntity, OpeningEntity, OpeningPlacement, OpeningTypeEntity,
    PatchTransaction, PhaseEntity, Placement2, Placement3, Point2, Point3, Polygon2, PortRef,
    Profile2, ProfileTypeEntity, Quat, RailingEntity, RailingSource, RampEntity, RampPart,
    RebarSpec, Region2, ReinforcementEntity, RoofEntity, RoofForm, SectionEntity, ShaftEntity,
    ShapeAsset, SiteElementEntity, SiteGeometry, SlabEntity, SolidPrim, SpaceEntity, StairEntity,
    StairPart, StairTypeEntity, StoreyEntity, TerrainEntity, ValidationError, VerticalSpan,
    WallEntity, ZoneEntity, EPS, MIN_POLYGON_AREA, MIN_SEGMENT_LEN,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::diagnostics::{check_model, Diagnostic};
use crate::id_gen::IdGenerator;
use crate::intent::{Intent, ResizeStoreyMode};
use crate::normalize::{normalize_color, normalize_polygon, normalize_region2};

const MAX_BATCH_DEPTH: usize = 8;
const MAX_BATCH_ITEMS: usize = 10_000;
const MAX_ID_GEN_ATTEMPTS: usize = 1024;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SpaceChange {
    pub id: EntityId,
    pub name: String,
    pub before_m2: f64,
    pub after_m2: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CompiledIntent {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub space_changes: Vec<SpaceChange>,
    pub patch: PatchTransaction,
    pub created_ids: Vec<EntityId>,
    pub updated_ids: Vec<EntityId>,
    pub deleted_ids: Vec<EntityId>,
    pub ref_map: BTreeMap<String, EntityId>,
    pub diagnostics: Vec<Diagnostic>,
    pub summary: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Error, Serialize, Deserialize)]
#[serde(tag = "code", content = "details", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum IntentError {
    #[error("entity '{id}' not found")]
    EntityNotFound { id: EntityId },
    #[error("entity '{id}' has type {actual:?}, expected {expected:?}")]
    WrongEntityType {
        id: EntityId,
        expected: EntityType,
        actual: EntityType,
    },
    #[error("entity id '{id}' already exists")]
    DuplicateEntityId { id: EntityId },
    #[error("invalid ref alias '{alias}': must match ^\\$[A-Za-z0-9_-]{{1,64}}$")]
    InvalidRefAlias { alias: String },
    #[error("duplicate ref alias '{alias}' in batch")]
    DuplicateRef { alias: String },
    #[error("unknown ref alias '{alias}'")]
    UnknownRef { alias: String },
    #[error("intent '{intent_type}' cannot bind ref alias '{alias}'")]
    CannotBindRef { alias: String, intent_type: String },
    #[error("cannot delete root Site entity '{id}'")]
    CannotDeleteRoot { id: EntityId },
    #[error("cannot delete entity '{id}' without cascade: it has {child_count} child(ren)")]
    HasChildren { id: EntityId, child_count: usize },
    #[error("cannot delete entity '{id}': still referenced by {referenced_by:?}")]
    EntityInUse {
        id: EntityId,
        referenced_by: Vec<EntityId>,
    },
    #[error("invalid intent input: {message}")]
    InvalidInput { message: String },
    #[error("intent produced no changes")]
    NoChanges,
    #[error("batch exceeds maximum allowed size of {max_items} items")]
    MaxBatchSizeExceeded { max_items: usize },
    #[error("compiled model failed validation with {} error(s)", .0.len())]
    ValidationFailed(Vec<ValidationError>),
}

struct CompileCtx<'a> {
    working: BimboModel,
    ref_map: BTreeMap<String, EntityId>,
    id_gen: &'a mut dyn IdGenerator,
    total_items: usize,
}

pub fn compile_intent(
    model: &BimboModel,
    intent: &Intent,
    tx_id: impl Into<String>,
    id_gen: &mut dyn IdGenerator,
) -> Result<CompiledIntent, IntentError> {
    let mut ctx = CompileCtx {
        working: model.clone(),
        ref_map: BTreeMap::new(),
        id_gen,
        total_items: 0,
    };

    execute_intent(&mut ctx, intent, 0)?;
    // Solve once after all edits in a batch, before deriving the reversible patch.
    let mut rooms = Vec::new();
    let mut space_changes = Vec::new();
    for entity in ctx.working.entities.values() {
        let Entity::Space(sp) = entity.as_ref() else {
            continue;
        };
        if sp.boundary_walls.is_empty() {
            continue;
        }
        let Some(Entity::Space(before)) = model.entities.get(&sp.id).map(AsRef::as_ref) else {
            continue;
        };
        if sp.boundary_walls != before.boundary_walls || sp.geometry != before.geometry {
            continue;
        }
        let geometry = bimbo_schema::boundary::resolve(&ctx.working, sp)
            .map_err(|message| IntentError::InvalidInput { message })?;
        if geometry != sp.geometry {
            let mut updated = sp.clone();
            space_changes.push(SpaceChange {
                id: sp.id.clone(),
                name: sp.name.clone(),
                before_m2: sp.geometry.area(),
                after_m2: geometry.area(),
            });
            updated.geometry = geometry;
            rooms.push(updated);
        }
    }
    for sp in rooms {
        ctx.working
            .entities
            .insert(sp.id.clone(), Arc::new(Entity::Space(sp)));
    }

    let Some(patch) = diff_models_as_patch(model, &ctx.working, tx_id.into()) else {
        return Err(IntentError::NoChanges);
    };

    validate_model(&ctx.working).map_err(IntentError::ValidationFailed)?;

    let mut created_ids = Vec::new();
    let mut updated_ids = Vec::new();
    let mut deleted_ids = Vec::new();

    for (id, entity) in &ctx.working.entities {
        match model.entities.get(id) {
            None => created_ids.push(id.clone()),
            Some(prev) => {
                if !Arc::ptr_eq(prev, entity) && prev.as_ref() != entity.as_ref() {
                    updated_ids.push(id.clone());
                }
            }
        }
    }
    for id in model.entities.keys() {
        if !ctx.working.entities.contains_key(id) {
            deleted_ids.push(id.clone());
        }
    }

    let diagnostics = check_model(&ctx.working);
    let summary = format_summary(created_ids.len(), updated_ids.len(), deleted_ids.len());

    Ok(CompiledIntent {
        space_changes,
        patch,
        created_ids,
        updated_ids,
        deleted_ids,
        ref_map: ctx.ref_map,
        diagnostics,
        summary,
    })
}

fn format_summary(created: usize, updated: usize, deleted: usize) -> String {
    let mut parts = Vec::new();
    if created > 0 {
        let noun = if created == 1 { "entity" } else { "entities" };
        parts.push(format!("created {created} {noun}"));
    }
    if updated > 0 {
        let noun = if updated == 1 { "entity" } else { "entities" };
        parts.push(format!("updated {updated} {noun}"));
    }
    if deleted > 0 {
        let noun = if deleted == 1 { "entity" } else { "entities" };
        parts.push(format!("deleted {deleted} {noun}"));
    }
    if parts.is_empty() {
        "no changes".to_owned()
    } else {
        parts.join(", ")
    }
}

fn validate_ref_alias(alias: &str) -> bool {
    let bytes = alias.as_bytes();
    if bytes.len() < 2 || bytes.len() > 65 || bytes[0] != b'$' {
        return false;
    }
    bytes[1..]
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

fn resolve_ref(id: &str, ref_map: &BTreeMap<String, EntityId>) -> Result<EntityId, IntentError> {
    if id.starts_with('$') {
        ref_map
            .get(id)
            .cloned()
            .ok_or_else(|| IntentError::UnknownRef {
                alias: id.to_owned(),
            })
    } else {
        Ok(id.to_owned())
    }
}

fn allocate_id(
    explicit: &Option<EntityId>,
    prefix: &str,
    working: &BimboModel,
    id_gen: &mut dyn IdGenerator,
) -> Result<EntityId, IntentError> {
    if let Some(id) = explicit {
        if !validate_entity_id(id) {
            return Err(IntentError::InvalidInput {
                message: format!("invalid entity id '{id}'"),
            });
        }
        if working.entities.contains_key(id) {
            return Err(IntentError::DuplicateEntityId { id: id.clone() });
        }
        return Ok(id.clone());
    }

    for _ in 0..MAX_ID_GEN_ATTEMPTS {
        let candidate = id_gen.next_id(prefix);
        if !working.entities.contains_key(&candidate) {
            return Ok(candidate);
        }
    }

    Err(IntentError::DuplicateEntityId {
        id: format!("{prefix}:<exhausted>"),
    })
}

fn root_site_id(working: &BimboModel) -> Result<EntityId, IntentError> {
    working
        .root_site()
        .map(|s| s.id.clone())
        .ok_or_else(|| IntentError::EntityNotFound {
            id: working
                .roots
                .first()
                .cloned()
                .unwrap_or_else(|| "site:main".to_owned()),
        })
}

fn get_entity_typed<'a>(
    working: &'a BimboModel,
    id: &str,
    expected: EntityType,
) -> Result<&'a Entity, IntentError> {
    let entity = working
        .entities
        .get(id)
        .map(Arc::as_ref)
        .ok_or_else(|| IntentError::EntityNotFound { id: id.to_owned() })?;
    let actual = entity.entity_type();
    if actual != expected {
        return Err(IntentError::WrongEntityType {
            id: id.to_owned(),
            expected,
            actual,
        });
    }
    Ok(entity)
}

fn resolve_parent_frame(
    working: &BimboModel,
    ref_map: &BTreeMap<String, EntityId>,
    parent_id: &Option<EntityId>,
    building_id: &Option<EntityId>,
    section_id: &Option<EntityId>,
) -> Result<EntityId, IntentError> {
    let mut chosen: Option<(EntityId, Option<EntityType>)> = None;
    let candidates = [
        (parent_id, None),
        (section_id, Some(EntityType::Section)),
        (building_id, Some(EntityType::Building)),
    ];
    for (cand, expected_ty) in candidates {
        if let Some(raw) = cand {
            if chosen.is_some() {
                return Err(IntentError::InvalidInput {
                    message: "specify only one of parentId, sectionId, or buildingId".into(),
                });
            }
            let resolved = resolve_ref(raw, ref_map)?;
            chosen = Some((resolved, expected_ty));
        }
    }
    let Some((pid, expected_ty)) = chosen else {
        return Err(IntentError::InvalidInput {
            message: "one of parentId, sectionId, or buildingId is required".into(),
        });
    };

    let entity = working
        .entities
        .get(&pid)
        .map(Arc::as_ref)
        .ok_or_else(|| IntentError::EntityNotFound { id: pid.clone() })?;
    let actual = entity.entity_type();
    if let Some(exp) = expected_ty {
        if actual != exp {
            return Err(IntentError::WrongEntityType {
                id: pid,
                expected: exp,
                actual,
            });
        }
    } else if !matches!(actual, EntityType::Building | EntityType::Section) {
        return Err(IntentError::WrongEntityType {
            id: pid,
            expected: EntityType::Building,
            actual,
        });
    }
    Ok(pid)
}

fn resolve_layers(
    working: &BimboModel,
    ref_map: &BTreeMap<String, EntityId>,
    layers: &[MaterialLayer],
) -> Result<Vec<MaterialLayer>, IntentError> {
    let mut resolved = Vec::with_capacity(layers.len());
    for layer in layers {
        let mat_id = resolve_ref(&layer.material_id, ref_map)?;
        get_entity_typed(working, &mat_id, EntityType::Material)?;
        resolved.push(MaterialLayer {
            material_id: mat_id,
            thickness: layer.thickness,
            role: layer.role,
        });
    }
    Ok(resolved)
}

fn resolve_curve2_input(
    curve: &Option<Curve2>,
    start: Option<Point2>,
    end: Option<Point2>,
) -> Result<Curve2, IntentError> {
    match (curve, start, end) {
        (Some(c), None, None) => Ok(c.clone()),
        (None, Some(s), Some(e)) => Ok(Curve2::Line { start: s, end: e }),
        (Some(_), _, _) => Err(IntentError::InvalidInput {
            message: "specify either curve or start/end, not both".into(),
        }),
        (None, _, _) => Err(IntentError::InvalidInput {
            message: "specify either curve or both start and end".into(),
        }),
    }
}

fn resolve_span_refs(
    working: &BimboModel,
    ref_map: &BTreeMap<String, EntityId>,
    span: &VerticalSpan,
) -> Result<VerticalSpan, IntentError> {
    match span {
        VerticalSpan::Fixed { height } => Ok(VerticalSpan::Fixed { height: *height }),
        VerticalSpan::ToStorey {
            top_storey_id,
            top_offset,
        } => {
            let resolved_top = resolve_ref(top_storey_id, ref_map)?;
            get_entity_typed(working, &resolved_top, EntityType::Storey)?;
            Ok(VerticalSpan::ToStorey {
                top_storey_id: resolved_top,
                top_offset: *top_offset,
            })
        }
    }
}

fn resolve_span_input(
    working: &BimboModel,
    ref_map: &BTreeMap<String, EntityId>,
    span: &Option<VerticalSpan>,
    height: Option<f64>,
    default_height: f64,
) -> Result<VerticalSpan, IntentError> {
    match (span, height) {
        (Some(_), Some(_)) => Err(IntentError::InvalidInput {
            message: "specify either span or height, not both".into(),
        }),
        (Some(s), None) => resolve_span_refs(working, ref_map, s),
        (None, Some(h)) => Ok(VerticalSpan::Fixed { height: h }),
        (None, None) => Ok(VerticalSpan::Fixed {
            height: default_height,
        }),
    }
}

fn normalize_profile(profile: &Profile2) -> Profile2 {
    match profile {
        Profile2::Custom { region } => Profile2::Custom {
            region: normalize_region2(region.clone()),
        },
        other => other.clone(),
    }
}

fn resolve_curtain_overrides(
    working: &BimboModel,
    ref_map: &BTreeMap<String, EntityId>,
    ov: &CurtainOverrides,
) -> Result<CurtainOverrides, IntentError> {
    let mut panel_overrides = Vec::with_capacity(ov.panel_overrides.len());
    for po in &ov.panel_overrides {
        let replacement = match &po.replacement {
            CurtainPanelReplacement::Assembly { assembly_id } => {
                let rid = resolve_ref(assembly_id, ref_map)?;
                get_entity_typed(working, &rid, EntityType::AssemblyType)?;
                CurtainPanelReplacement::Assembly { assembly_id: rid }
            }
            CurtainPanelReplacement::Opening { opening_type_id } => {
                let rid = resolve_ref(opening_type_id, ref_map)?;
                get_entity_typed(working, &rid, EntityType::OpeningType)?;
                CurtainPanelReplacement::Opening {
                    opening_type_id: rid,
                }
            }
            CurtainPanelReplacement::Empty => CurtainPanelReplacement::Empty,
        };
        panel_overrides.push(CurtainPanelOverride {
            u_index: po.u_index,
            v_index: po.v_index,
            replacement,
        });
    }
    Ok(CurtainOverrides {
        added_u: ov.added_u.clone(),
        added_v: ov.added_v.clone(),
        removed_mullions: ov.removed_mullions.clone(),
        panel_overrides,
    })
}

fn normalize_stair_parts(parts: &[StairPart]) -> Vec<StairPart> {
    parts
        .iter()
        .map(|p| match p {
            StairPart::Flight { .. } => p.clone(),
            StairPart::Landing {
                geometry,
                elevation_z,
                thickness,
            } => StairPart::Landing {
                geometry: normalize_region2(geometry.clone()),
                elevation_z: *elevation_z,
                thickness: *thickness,
            },
        })
        .collect()
}

fn normalize_ramp_parts(parts: &[RampPart]) -> Vec<RampPart> {
    parts
        .iter()
        .map(|p| match p {
            RampPart::Run { .. } => p.clone(),
            RampPart::Landing {
                geometry,
                elevation_z,
            } => RampPart::Landing {
                geometry: normalize_region2(geometry.clone()),
                elevation_z: *elevation_z,
            },
        })
        .collect()
}

fn resolve_and_normalize_roof_form(
    working: &BimboModel,
    ref_map: &BTreeMap<String, EntityId>,
    form: &RoofForm,
) -> Result<RoofForm, IntentError> {
    match form {
        RoofForm::Footprint {
            geometry,
            default_slope_rad,
            default_overhang,
            edge_overrides,
        } => Ok(RoofForm::Footprint {
            geometry: normalize_region2(geometry.clone()),
            default_slope_rad: *default_slope_rad,
            default_overhang: *default_overhang,
            edge_overrides: edge_overrides.clone(),
        }),
        RoofForm::Facets { .. } => Ok(form.clone()),
        RoofForm::Freeform { shape } => Ok(RoofForm::Freeform {
            shape: resolve_and_normalize_shape(working, ref_map, shape)?,
        }),
    }
}

fn normalize_quat(q: Quat) -> Result<Quat, IntentError> {
    if !q.iter().all(|v| v.is_finite()) {
        return Err(IntentError::InvalidInput {
            message: "quaternion components must be finite".into(),
        });
    }
    let norm = quat_norm(q);
    if norm <= EPS {
        return Err(IntentError::InvalidInput {
            message: "quaternion has zero norm".into(),
        });
    }
    Ok([q[0] / norm, q[1] / norm, q[2] / norm, q[3] / norm])
}

fn normalize_unit_vec3(v: Point3, label: &str) -> Result<Point3, IntentError> {
    if !v.iter().all(|c| c.is_finite()) {
        return Err(IntentError::InvalidInput {
            message: format!("{label} must have finite components"),
        });
    }
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len <= EPS {
        return Err(IntentError::InvalidInput {
            message: format!("{label} must have non-zero length"),
        });
    }
    Ok([v[0] / len, v[1] / len, v[2] / len])
}

fn resolve_and_normalize_shape(
    working: &BimboModel,
    ref_map: &BTreeMap<String, EntityId>,
    shape: &ShapeAsset,
) -> Result<ShapeAsset, IntentError> {
    match shape {
        ShapeAsset::Primitives { items } => {
            let mut resolved = Vec::with_capacity(items.len());
            for item in items {
                let norm_item = match item {
                    SolidPrim::Box {
                        min,
                        max,
                        material_id,
                    } => SolidPrim::Box {
                        min: *min,
                        max: *max,
                        material_id: resolve_optional_material(working, ref_map, material_id)?,
                    },
                    SolidPrim::Cylinder {
                        base,
                        radius,
                        height,
                        axis,
                        material_id,
                    } => SolidPrim::Cylinder {
                        base: *base,
                        radius: *radius,
                        height: *height,
                        axis: normalize_unit_vec3(*axis, "cylinder axis")?,
                        material_id: resolve_optional_material(working, ref_map, material_id)?,
                    },
                    SolidPrim::Sphere {
                        center,
                        radius,
                        material_id,
                    } => SolidPrim::Sphere {
                        center: *center,
                        radius: *radius,
                        material_id: resolve_optional_material(working, ref_map, material_id)?,
                    },
                    SolidPrim::Extrude {
                        region,
                        z_min,
                        z_max,
                        material_id,
                    } => SolidPrim::Extrude {
                        region: normalize_region2(region.clone()),
                        z_min: *z_min,
                        z_max: *z_max,
                        material_id: resolve_optional_material(working, ref_map, material_id)?,
                    },
                };
                resolved.push(norm_item);
            }
            Ok(ShapeAsset::Primitives { items: resolved })
        }
        other => Ok(other.clone()),
    }
}

fn normalize_connectors(conns: &[ConnectorDef]) -> Result<Vec<ConnectorDef>, IntentError> {
    let mut out = Vec::with_capacity(conns.len());
    for c in conns {
        out.push(ConnectorDef {
            id: c.id.clone(),
            position: c.position,
            direction: normalize_unit_vec3(c.direction, "connector direction")?,
            domain: c.domain,
            flow: c.flow,
            profile: normalize_profile(&c.profile),
            rated_specs: c.rated_specs.clone(),
        });
    }
    Ok(out)
}

fn resolve_optional_family_type(
    working: &BimboModel,
    ref_map: &BTreeMap<String, EntityId>,
    family_type_id: &Option<EntityId>,
) -> Result<Option<EntityId>, IntentError> {
    match family_type_id {
        Some(raw) => {
            let resolved = resolve_ref(raw, ref_map)?;
            get_entity_typed(working, &resolved, EntityType::FamilyType)?;
            Ok(Some(resolved))
        }
        None => Ok(None),
    }
}

fn resolve_and_normalize_host_placement(
    working: &BimboModel,
    ref_map: &BTreeMap<String, EntityId>,
    placement: &HostPlacement,
) -> Result<HostPlacement, IntentError> {
    match placement {
        HostPlacement::Free { placement } => Ok(HostPlacement::Free {
            placement: Placement3 {
                position: placement.position,
                rotation: normalize_quat(placement.rotation)?,
            },
        }),
        HostPlacement::WallFace {
            wall_id,
            offset_along_curve,
            elevation_from_base,
            side,
            rotation_in_plane,
        } => {
            let wid = resolve_ref(wall_id, ref_map)?;
            get_entity_typed(working, &wid, EntityType::Wall)?;
            Ok(HostPlacement::WallFace {
                wall_id: wid,
                offset_along_curve: *offset_along_curve,
                elevation_from_base: *elevation_from_base,
                side: *side,
                rotation_in_plane: *rotation_in_plane,
            })
        }
        HostPlacement::Surface {
            host_id,
            xy,
            z_offset,
            rotation_z,
        } => {
            let hid = resolve_ref(host_id, ref_map)?;
            let host = working
                .entities
                .get(&hid)
                .map(Arc::as_ref)
                .ok_or_else(|| IntentError::EntityNotFound { id: hid.clone() })?;
            if !matches!(
                host,
                Entity::Slab(_) | Entity::Roof(_) | Entity::Terrain(_) | Entity::Covering(_)
            ) {
                return Err(IntentError::WrongEntityType {
                    id: hid,
                    expected: EntityType::Slab,
                    actual: host.entity_type(),
                });
            }
            Ok(HostPlacement::Surface {
                host_id: hid,
                xy: *xy,
                z_offset: *z_offset,
                rotation_z: *rotation_z,
            })
        }
        HostPlacement::Inline {
            segment_id,
            param_t,
            roll_rad,
        } => {
            let sid = resolve_ref(segment_id, ref_map)?;
            get_entity_typed(working, &sid, EntityType::MepSegment)?;
            Ok(HostPlacement::Inline {
                segment_id: sid,
                param_t: *param_t,
                roll_rad: *roll_rad,
            })
        }
    }
}

fn normalize_footing_geometry(geom: &FootingGeometry) -> FootingGeometry {
    match geom {
        FootingGeometry::Polygon { region } => FootingGeometry::Polygon {
            region: normalize_region2(region.clone()),
        },
        other => other.clone(),
    }
}

fn resolve_railing_source(
    working: &BimboModel,
    ref_map: &BTreeMap<String, EntityId>,
    source: &RailingSource,
) -> Result<RailingSource, IntentError> {
    match source {
        RailingSource::Path { .. } => Ok(source.clone()),
        RailingSource::Hosted {
            host_id,
            side,
            offset,
        } => {
            let rid = resolve_ref(host_id, ref_map)?;
            let host = working
                .entities
                .get(&rid)
                .map(Arc::as_ref)
                .ok_or_else(|| IntentError::EntityNotFound { id: rid.clone() })?;
            if !matches!(host, Entity::Stair(_) | Entity::Ramp(_) | Entity::Slab(_)) {
                return Err(IntentError::WrongEntityType {
                    id: rid,
                    expected: EntityType::Stair,
                    actual: host.entity_type(),
                });
            }
            Ok(RailingSource::Hosted {
                host_id: rid,
                side: *side,
                offset: *offset,
            })
        }
    }
}

fn resolve_optional_material(
    working: &BimboModel,
    ref_map: &BTreeMap<String, EntityId>,
    mat_id: &Option<EntityId>,
) -> Result<Option<EntityId>, IntentError> {
    match mat_id {
        Some(raw) => {
            let resolved = resolve_ref(raw, ref_map)?;
            get_entity_typed(working, &resolved, EntityType::Material)?;
            Ok(Some(resolved))
        }
        None => Ok(None),
    }
}

fn execute_intent(
    ctx: &mut CompileCtx<'_>,
    intent: &Intent,
    depth: usize,
) -> Result<Option<EntityId>, IntentError> {
    match intent {
        Intent::UpdateSite {
            name,
            world,
            boundary,
            meta,
        } => {
            let site_id = root_site_id(&ctx.working)?;
            let Entity::Site(existing) =
                get_entity_typed(&ctx.working, &site_id, EntityType::Site)?
            else {
                return Err(IntentError::EntityNotFound { id: site_id });
            };
            let mut updated = existing.clone();
            if let Some(n) = name {
                updated.name = n.clone();
            }
            if let Some(w) = world {
                updated.world = *w;
            }
            if let Some(b) = boundary {
                updated.boundary = b.clone().map(normalize_region2);
            }
            if let Some(m) = meta {
                updated.meta = resolve_meta(&ctx.ref_map, m)?;
            }
            ctx.working
                .entities
                .insert(site_id, Arc::new(Entity::Site(updated)));
            Ok(None)
        }

        Intent::CreateBuilding {
            id,
            name,
            placement,
            kind,
            meta,
        } => {
            let site_id = root_site_id(&ctx.working)?;
            let new_id = allocate_id(id, "bldg", &ctx.working, ctx.id_gen)?;
            let entity = Entity::Building(BuildingEntity {
                id: new_id.clone(),
                name: name.clone(),
                parent: Some(site_id),
                meta: resolve_meta_opt(&ctx.ref_map, meta)?,
                placement: *placement,
                kind: *kind,
            });
            ctx.working
                .entities
                .insert(new_id.clone(), Arc::new(entity));
            Ok(Some(new_id))
        }

        Intent::UpdateBuilding {
            id,
            name,
            placement,
            kind,
            meta,
        } => {
            let resolved_id = resolve_ref(id, &ctx.ref_map)?;
            let Entity::Building(existing) =
                get_entity_typed(&ctx.working, &resolved_id, EntityType::Building)?
            else {
                return Err(IntentError::EntityNotFound { id: resolved_id });
            };
            let mut updated = existing.clone();
            if let Some(n) = name {
                updated.name = n.clone();
            }
            if let Some(p) = placement {
                updated.placement = *p;
            }
            if let Some(k) = kind {
                updated.kind = *k;
            }
            if let Some(m) = meta {
                updated.meta = resolve_meta(&ctx.ref_map, m)?;
            }
            ctx.working
                .entities
                .insert(resolved_id, Arc::new(Entity::Building(updated)));
            Ok(None)
        }

        Intent::CreateSection {
            id,
            building_id,
            name,
            placement,
            section_code,
            meta,
        } => {
            let bldg_id = resolve_ref(building_id, &ctx.ref_map)?;
            get_entity_typed(&ctx.working, &bldg_id, EntityType::Building)?;
            let new_id = allocate_id(id, "sect", &ctx.working, ctx.id_gen)?;
            let entity = Entity::Section(SectionEntity {
                id: new_id.clone(),
                name: name.clone(),
                parent: Some(bldg_id),
                meta: resolve_meta_opt(&ctx.ref_map, meta)?,
                placement: *placement,
                section_code: section_code.clone(),
            });
            ctx.working
                .entities
                .insert(new_id.clone(), Arc::new(entity));
            Ok(Some(new_id))
        }

        Intent::UpdateSection {
            id,
            name,
            placement,
            section_code,
            meta,
        } => {
            let resolved_id = resolve_ref(id, &ctx.ref_map)?;
            let Entity::Section(existing) =
                get_entity_typed(&ctx.working, &resolved_id, EntityType::Section)?
            else {
                return Err(IntentError::EntityNotFound { id: resolved_id });
            };
            let mut updated = existing.clone();
            if let Some(n) = name {
                updated.name = n.clone();
            }
            if let Some(p) = placement {
                updated.placement = *p;
            }
            if let Some(sc) = section_code {
                updated.section_code = sc.clone();
            }
            if let Some(m) = meta {
                updated.meta = resolve_meta(&ctx.ref_map, m)?;
            }
            ctx.working
                .entities
                .insert(resolved_id, Arc::new(Entity::Section(updated)));
            Ok(None)
        }

        Intent::CreateStorey {
            id,
            parent_id,
            building_id,
            section_id,
            name,
            elevation,
            height,
            kind,
            meta,
        } => {
            let pid = resolve_parent_frame(
                &ctx.working,
                &ctx.ref_map,
                parent_id,
                building_id,
                section_id,
            )?;
            let new_id = allocate_id(id, "storey", &ctx.working, ctx.id_gen)?;
            let entity = Entity::Storey(StoreyEntity {
                id: new_id.clone(),
                name: name.clone(),
                parent: Some(pid),
                meta: resolve_meta_opt(&ctx.ref_map, meta)?,
                elevation: *elevation,
                height: *height,
                kind: *kind,
            });
            ctx.working
                .entities
                .insert(new_id.clone(), Arc::new(entity));
            Ok(Some(new_id))
        }

        Intent::UpdateStorey {
            id,
            name,
            elevation,
            height,
            kind,
            meta,
        } => {
            let resolved_id = resolve_ref(id, &ctx.ref_map)?;
            let Entity::Storey(existing) =
                get_entity_typed(&ctx.working, &resolved_id, EntityType::Storey)?
            else {
                return Err(IntentError::EntityNotFound { id: resolved_id });
            };
            let mut updated = existing.clone();
            if let Some(n) = name {
                updated.name = n.clone();
            }
            if let Some(e) = elevation {
                updated.elevation = *e;
            }
            if let Some(h) = height {
                updated.height = *h;
            }
            if let Some(k) = kind {
                updated.kind = *k;
            }
            if let Some(m) = meta {
                updated.meta = resolve_meta(&ctx.ref_map, m)?;
            }
            ctx.working
                .entities
                .insert(resolved_id, Arc::new(Entity::Storey(updated)));
            Ok(None)
        }

        Intent::CreateGridAxis {
            id,
            parent_id,
            building_id,
            section_id,
            name,
            curve,
            start,
            end,
            meta,
        } => {
            let pid = resolve_parent_frame(
                &ctx.working,
                &ctx.ref_map,
                parent_id,
                building_id,
                section_id,
            )?;
            let resolved_curve = resolve_curve2_input(curve, *start, *end)?;
            let new_id = allocate_id(id, "grid", &ctx.working, ctx.id_gen)?;
            let entity = Entity::GridAxis(GridAxisEntity {
                id: new_id.clone(),
                name: name.clone(),
                parent: Some(pid),
                meta: resolve_meta_opt(&ctx.ref_map, meta)?,
                curve: resolved_curve,
            });
            ctx.working
                .entities
                .insert(new_id.clone(), Arc::new(entity));
            Ok(Some(new_id))
        }

        Intent::UpdateGridAxis {
            id,
            name,
            curve,
            start,
            end,
            meta,
        } => {
            let resolved_id = resolve_ref(id, &ctx.ref_map)?;
            let Entity::GridAxis(existing) =
                get_entity_typed(&ctx.working, &resolved_id, EntityType::GridAxis)?
            else {
                return Err(IntentError::EntityNotFound { id: resolved_id });
            };
            let mut updated = existing.clone();
            if let Some(n) = name {
                updated.name = n.clone();
            }
            if curve.is_some() && (start.is_some() || end.is_some()) {
                return Err(IntentError::InvalidInput {
                    message: "specify either curve or start/end, not both".into(),
                });
            }
            if let Some(c) = curve {
                updated.curve = c.clone();
            } else if start.is_some() || end.is_some() {
                let s = start.unwrap_or_else(|| updated.curve.start());
                let e = end.unwrap_or_else(|| updated.curve.end());
                updated.curve = Curve2::Line { start: s, end: e };
            }
            if let Some(m) = meta {
                updated.meta = resolve_meta(&ctx.ref_map, m)?;
            }
            ctx.working
                .entities
                .insert(resolved_id, Arc::new(Entity::GridAxis(updated)));
            Ok(None)
        }

        Intent::CreateSpace {
            id,
            storey_id,
            name,
            function,
            number,
            geometry,
            base_offset,
            height,
            unheated,
            meta,
        } => {
            let resolved_storey_id = resolve_ref(storey_id, &ctx.ref_map)?;
            let Entity::Storey(storey) =
                get_entity_typed(&ctx.working, &resolved_storey_id, EntityType::Storey)?
            else {
                return Err(IntentError::EntityNotFound {
                    id: resolved_storey_id,
                });
            };
            let resolved_height = height.unwrap_or(storey.height);
            let new_id = allocate_id(id, "space", &ctx.working, ctx.id_gen)?;
            let entity = Entity::Space(SpaceEntity {
                boundary_walls: Vec::new(),
                id: new_id.clone(),
                name: name.clone(),
                parent: Some(resolved_storey_id),
                meta: resolve_meta_opt(&ctx.ref_map, meta)?,
                function: *function,
                number: number.clone(),
                geometry: normalize_region2(geometry.clone()),
                base_offset: *base_offset,
                height: resolved_height,
                unheated: *unheated,
            });
            ctx.working
                .entities
                .insert(new_id.clone(), Arc::new(entity));
            Ok(Some(new_id))
        }

        Intent::BindSpaceWalls { id, enabled } => {
            let id = resolve_ref(id, &ctx.ref_map)?;
            let Entity::Space(space) = get_entity_typed(&ctx.working, &id, EntityType::Space)?
            else {
                return Err(IntentError::EntityNotFound { id });
            };
            let mut sp = space.clone();
            sp.boundary_walls = if *enabled {
                bimbo_schema::boundary::bind(&ctx.working, &sp)
                    .map_err(|message| IntentError::InvalidInput { message })?
            } else {
                Vec::new()
            };
            ctx.working.entities.insert(id, Arc::new(Entity::Space(sp)));
            Ok(None)
        }
        Intent::UpdateSpace {
            id,
            name,
            function,
            number,
            geometry,
            base_offset,
            height,
            unheated,
            meta,
        } => {
            let resolved_id = resolve_ref(id, &ctx.ref_map)?;
            let Entity::Space(existing) =
                get_entity_typed(&ctx.working, &resolved_id, EntityType::Space)?
            else {
                return Err(IntentError::EntityNotFound { id: resolved_id });
            };
            let mut updated = existing.clone();
            if let Some(n) = name {
                updated.name = n.clone();
            }
            if let Some(f) = function {
                updated.function = *f;
            }
            if let Some(num) = number {
                updated.number = num.clone();
            }
            if let Some(g) = geometry {
                updated.geometry = normalize_region2(g.clone());
            }
            if let Some(b) = base_offset {
                updated.base_offset = *b;
            }
            if let Some(h) = height {
                updated.height = *h;
            }
            if let Some(u) = unheated {
                updated.unheated = *u;
            }
            if let Some(m) = meta {
                updated.meta = resolve_meta(&ctx.ref_map, m)?;
            }
            ctx.working
                .entities
                .insert(resolved_id, Arc::new(Entity::Space(updated)));
            Ok(None)
        }

        Intent::CreateZone {
            id,
            parent_id,
            building_id,
            section_id,
            name,
            kind,
            space_ids,
            unit_code,
            color,
            meta,
        } => {
            let pid = resolve_parent_frame(
                &ctx.working,
                &ctx.ref_map,
                parent_id,
                building_id,
                section_id,
            )?;
            let mut resolved_spaces = Vec::with_capacity(space_ids.len());
            for sid in space_ids {
                let rsid = resolve_ref(sid, &ctx.ref_map)?;
                get_entity_typed(&ctx.working, &rsid, EntityType::Space)?;
                resolved_spaces.push(rsid);
            }
            let new_id = allocate_id(id, "zone", &ctx.working, ctx.id_gen)?;
            let entity = Entity::Zone(ZoneEntity {
                id: new_id.clone(),
                name: name.clone(),
                parent: Some(pid),
                meta: resolve_meta_opt(&ctx.ref_map, meta)?,
                kind: *kind,
                space_ids: resolved_spaces,
                unit_code: unit_code.clone(),
                color: color.as_deref().map(normalize_color),
            });
            ctx.working
                .entities
                .insert(new_id.clone(), Arc::new(entity));
            Ok(Some(new_id))
        }

        Intent::UpdateZone {
            id,
            name,
            kind,
            space_ids,
            unit_code,
            color,
            meta,
        } => {
            let resolved_id = resolve_ref(id, &ctx.ref_map)?;
            let Entity::Zone(existing) =
                get_entity_typed(&ctx.working, &resolved_id, EntityType::Zone)?
            else {
                return Err(IntentError::EntityNotFound { id: resolved_id });
            };
            let mut updated = existing.clone();
            if let Some(n) = name {
                updated.name = n.clone();
            }
            if let Some(k) = kind {
                updated.kind = *k;
            }
            if let Some(sids) = space_ids {
                let mut resolved_spaces = Vec::with_capacity(sids.len());
                for sid in sids {
                    let rsid = resolve_ref(sid, &ctx.ref_map)?;
                    get_entity_typed(&ctx.working, &rsid, EntityType::Space)?;
                    resolved_spaces.push(rsid);
                }
                updated.space_ids = resolved_spaces;
            }
            if let Some(uc) = unit_code {
                updated.unit_code = uc.clone();
            }
            if let Some(col) = color {
                updated.color = col.as_deref().map(normalize_color);
            }
            if let Some(m) = meta {
                updated.meta = resolve_meta(&ctx.ref_map, m)?;
            }
            ctx.working
                .entities
                .insert(resolved_id, Arc::new(Entity::Zone(updated)));
            Ok(None)
        }

        Intent::CreateMaterial {
            id,
            name,
            category,
            color,
            opacity,
            density_kg_m3,
            thermal_conductivity_wmk,
            fire_class,
            strength_grade,
            meta,
        } => {
            let site_id = root_site_id(&ctx.working)?;
            let new_id = allocate_id(id, "mat", &ctx.working, ctx.id_gen)?;
            let entity = Entity::Material(MaterialEntity {
                id: new_id.clone(),
                name: name.clone(),
                parent: Some(site_id),
                meta: resolve_meta_opt(&ctx.ref_map, meta)?,
                category: *category,
                color: normalize_color(color),
                opacity: *opacity,
                density_kg_m3: *density_kg_m3,
                thermal_conductivity_wmk: *thermal_conductivity_wmk,
                fire_class: fire_class.clone(),
                strength_grade: strength_grade.clone(),
            });
            ctx.working
                .entities
                .insert(new_id.clone(), Arc::new(entity));
            Ok(Some(new_id))
        }

        Intent::UpdateMaterial {
            id,
            name,
            category,
            color,
            opacity,
            density_kg_m3,
            thermal_conductivity_wmk,
            fire_class,
            strength_grade,
            meta,
        } => {
            let resolved_id = resolve_ref(id, &ctx.ref_map)?;
            let Entity::Material(existing) =
                get_entity_typed(&ctx.working, &resolved_id, EntityType::Material)?
            else {
                return Err(IntentError::EntityNotFound { id: resolved_id });
            };
            let mut updated = existing.clone();
            if let Some(n) = name {
                updated.name = n.clone();
            }
            if let Some(c) = category {
                updated.category = *c;
            }
            if let Some(col) = color {
                updated.color = normalize_color(col);
            }
            if let Some(op) = opacity {
                updated.opacity = *op;
            }
            if let Some(d) = density_kg_m3 {
                updated.density_kg_m3 = *d;
            }
            if let Some(tc) = thermal_conductivity_wmk {
                updated.thermal_conductivity_wmk = *tc;
            }
            if let Some(fc) = fire_class {
                updated.fire_class = fc.clone();
            }
            if let Some(sg) = strength_grade {
                updated.strength_grade = sg.clone();
            }
            if let Some(m) = meta {
                updated.meta = resolve_meta(&ctx.ref_map, m)?;
            }
            ctx.working
                .entities
                .insert(resolved_id, Arc::new(Entity::Material(updated)));
            Ok(None)
        }

        Intent::CreateAssemblyType {
            id,
            name,
            usage,
            layers,
            fire_rating,
            acoustic_rw_db,
            meta,
        } => {
            let site_id = root_site_id(&ctx.working)?;
            let resolved_layers = resolve_layers(&ctx.working, &ctx.ref_map, layers)?;
            let new_id = allocate_id(id, "asm", &ctx.working, ctx.id_gen)?;
            let entity = Entity::AssemblyType(AssemblyTypeEntity {
                id: new_id.clone(),
                name: name.clone(),
                parent: Some(site_id),
                meta: resolve_meta_opt(&ctx.ref_map, meta)?,
                usage: *usage,
                layers: resolved_layers,
                fire_rating: fire_rating.clone(),
                acoustic_rw_db: *acoustic_rw_db,
            });
            ctx.working
                .entities
                .insert(new_id.clone(), Arc::new(entity));
            Ok(Some(new_id))
        }

        Intent::UpdateAssemblyType {
            id,
            name,
            usage,
            layers,
            fire_rating,
            acoustic_rw_db,
            meta,
        } => {
            let resolved_id = resolve_ref(id, &ctx.ref_map)?;
            let Entity::AssemblyType(existing) =
                get_entity_typed(&ctx.working, &resolved_id, EntityType::AssemblyType)?
            else {
                return Err(IntentError::EntityNotFound { id: resolved_id });
            };
            let mut updated = existing.clone();
            if let Some(n) = name {
                updated.name = n.clone();
            }
            if let Some(u) = usage {
                updated.usage = *u;
            }
            if let Some(l) = layers {
                updated.layers = resolve_layers(&ctx.working, &ctx.ref_map, l)?;
            }
            if let Some(fr) = fire_rating {
                updated.fire_rating = fr.clone();
            }
            if let Some(rw) = acoustic_rw_db {
                updated.acoustic_rw_db = *rw;
            }
            if let Some(m) = meta {
                updated.meta = resolve_meta(&ctx.ref_map, m)?;
            }
            ctx.working
                .entities
                .insert(resolved_id, Arc::new(Entity::AssemblyType(updated)));
            Ok(None)
        }

        Intent::CreateProfileType {
            id,
            name,
            usage,
            profile,
            material_id,
            roughness_m,
            insulation_material_id,
            meta,
        } => {
            let site_id = root_site_id(&ctx.working)?;
            let mat_id = resolve_ref(material_id, &ctx.ref_map)?;
            get_entity_typed(&ctx.working, &mat_id, EntityType::Material)?;
            let ins_id =
                resolve_optional_material(&ctx.working, &ctx.ref_map, insulation_material_id)?;
            let new_id = allocate_id(id, "prof", &ctx.working, ctx.id_gen)?;
            let entity = Entity::ProfileType(ProfileTypeEntity {
                id: new_id.clone(),
                name: name.clone(),
                parent: Some(site_id),
                meta: resolve_meta_opt(&ctx.ref_map, meta)?,
                usage: *usage,
                profile: normalize_profile(profile),
                material_id: mat_id,
                roughness_m: *roughness_m,
                insulation_material_id: ins_id,
            });
            ctx.working
                .entities
                .insert(new_id.clone(), Arc::new(entity));
            Ok(Some(new_id))
        }

        Intent::UpdateProfileType {
            id,
            name,
            usage,
            profile,
            material_id,
            roughness_m,
            insulation_material_id,
            meta,
        } => {
            let resolved_id = resolve_ref(id, &ctx.ref_map)?;
            let Entity::ProfileType(existing) =
                get_entity_typed(&ctx.working, &resolved_id, EntityType::ProfileType)?
            else {
                return Err(IntentError::EntityNotFound { id: resolved_id });
            };
            let mut updated = existing.clone();
            if let Some(n) = name {
                updated.name = n.clone();
            }
            if let Some(u) = usage {
                updated.usage = *u;
            }
            if let Some(p) = profile {
                updated.profile = normalize_profile(p);
            }
            if let Some(mid) = material_id {
                let resolved_mid = resolve_ref(mid, &ctx.ref_map)?;
                get_entity_typed(&ctx.working, &resolved_mid, EntityType::Material)?;
                updated.material_id = resolved_mid;
            }
            if let Some(r) = roughness_m {
                updated.roughness_m = *r;
            }
            if let Some(ins) = insulation_material_id {
                updated.insulation_material_id =
                    resolve_optional_material(&ctx.working, &ctx.ref_map, ins)?;
            }
            if let Some(m) = meta {
                updated.meta = resolve_meta(&ctx.ref_map, m)?;
            }
            ctx.working
                .entities
                .insert(resolved_id, Arc::new(Entity::ProfileType(updated)));
            Ok(None)
        }

        Intent::CreateOpeningType {
            id,
            name,
            kind,
            default_width,
            default_height,
            default_sill,
            operation,
            frame_material_id,
            panel_material_id,
            family_type_id,
            fire_rating,
            u_value_wm2k,
            acoustic_rw_db,
            meta,
        } => {
            let site_id = root_site_id(&ctx.working)?;
            let frame_mat =
                resolve_optional_material(&ctx.working, &ctx.ref_map, frame_material_id)?;
            let panel_mat =
                resolve_optional_material(&ctx.working, &ctx.ref_map, panel_material_id)?;
            let resolved_family =
                resolve_optional_family_type(&ctx.working, &ctx.ref_map, family_type_id)?;
            let new_id = allocate_id(id, "otype", &ctx.working, ctx.id_gen)?;
            let entity = Entity::OpeningType(OpeningTypeEntity {
                id: new_id.clone(),
                name: name.clone(),
                parent: Some(site_id),
                meta: resolve_meta_opt(&ctx.ref_map, meta)?,
                kind: *kind,
                default_width: *default_width,
                default_height: *default_height,
                default_sill: *default_sill,
                operation: *operation,
                frame_material_id: frame_mat,
                panel_material_id: panel_mat,
                family_type_id: resolved_family,
                fire_rating: fire_rating.clone(),
                u_value_wm2k: *u_value_wm2k,
                acoustic_rw_db: *acoustic_rw_db,
            });
            ctx.working
                .entities
                .insert(new_id.clone(), Arc::new(entity));
            Ok(Some(new_id))
        }

        Intent::UpdateOpeningType {
            id,
            name,
            kind,
            default_width,
            default_height,
            default_sill,
            operation,
            frame_material_id,
            panel_material_id,
            family_type_id,
            fire_rating,
            u_value_wm2k,
            acoustic_rw_db,
            meta,
        } => {
            let resolved_id = resolve_ref(id, &ctx.ref_map)?;
            let Entity::OpeningType(existing) =
                get_entity_typed(&ctx.working, &resolved_id, EntityType::OpeningType)?
            else {
                return Err(IntentError::EntityNotFound { id: resolved_id });
            };
            let mut updated = existing.clone();
            if let Some(n) = name {
                updated.name = n.clone();
            }
            if let Some(k) = kind {
                updated.kind = *k;
            }
            if let Some(w) = default_width {
                updated.default_width = *w;
            }
            if let Some(h) = default_height {
                updated.default_height = *h;
            }
            if let Some(s) = default_sill {
                updated.default_sill = *s;
            }
            if let Some(op) = operation {
                updated.operation = *op;
            }
            if let Some(fm) = frame_material_id {
                updated.frame_material_id =
                    resolve_optional_material(&ctx.working, &ctx.ref_map, fm)?;
            }
            if let Some(pm) = panel_material_id {
                updated.panel_material_id =
                    resolve_optional_material(&ctx.working, &ctx.ref_map, pm)?;
            }
            if let Some(ft) = family_type_id {
                updated.family_type_id =
                    resolve_optional_family_type(&ctx.working, &ctx.ref_map, ft)?;
            }
            if let Some(fr) = fire_rating {
                updated.fire_rating = fr.clone();
            }
            if let Some(uv) = u_value_wm2k {
                updated.u_value_wm2k = *uv;
            }
            if let Some(rw) = acoustic_rw_db {
                updated.acoustic_rw_db = *rw;
            }
            if let Some(m) = meta {
                updated.meta = resolve_meta(&ctx.ref_map, m)?;
            }
            ctx.working
                .entities
                .insert(resolved_id, Arc::new(Entity::OpeningType(updated)));
            Ok(None)
        }

        Intent::CreateCurtainWallType {
            id,
            name,
            u_grid,
            v_grid,
            mullion_profile_id,
            transom_profile_id,
            panel_assembly_id,
            meta,
        } => {
            let site_id = root_site_id(&ctx.working)?;
            let mull = resolve_ref(mullion_profile_id, &ctx.ref_map)?;
            get_entity_typed(&ctx.working, &mull, EntityType::ProfileType)?;
            let trans = resolve_ref(transom_profile_id, &ctx.ref_map)?;
            get_entity_typed(&ctx.working, &trans, EntityType::ProfileType)?;
            let panel = resolve_ref(panel_assembly_id, &ctx.ref_map)?;
            get_entity_typed(&ctx.working, &panel, EntityType::AssemblyType)?;
            let new_id = allocate_id(id, "cwtype", &ctx.working, ctx.id_gen)?;
            let entity = Entity::CurtainWallType(CurtainWallTypeEntity {
                id: new_id.clone(),
                name: name.clone(),
                parent: Some(site_id),
                meta: resolve_meta_opt(&ctx.ref_map, meta)?,
                u_grid: u_grid.clone(),
                v_grid: v_grid.clone(),
                mullion_profile_id: mull,
                transom_profile_id: trans,
                panel_assembly_id: panel,
            });
            ctx.working
                .entities
                .insert(new_id.clone(), Arc::new(entity));
            Ok(Some(new_id))
        }

        Intent::UpdateCurtainWallType {
            id,
            name,
            u_grid,
            v_grid,
            mullion_profile_id,
            transom_profile_id,
            panel_assembly_id,
            meta,
        } => {
            let resolved_id = resolve_ref(id, &ctx.ref_map)?;
            let Entity::CurtainWallType(existing) =
                get_entity_typed(&ctx.working, &resolved_id, EntityType::CurtainWallType)?
            else {
                return Err(IntentError::EntityNotFound { id: resolved_id });
            };
            let mut updated = existing.clone();
            if let Some(n) = name {
                updated.name = n.clone();
            }
            if let Some(ug) = u_grid {
                updated.u_grid = ug.clone();
            }
            if let Some(vg) = v_grid {
                updated.v_grid = vg.clone();
            }
            if let Some(mp) = mullion_profile_id {
                let r = resolve_ref(mp, &ctx.ref_map)?;
                get_entity_typed(&ctx.working, &r, EntityType::ProfileType)?;
                updated.mullion_profile_id = r;
            }
            if let Some(tp) = transom_profile_id {
                let r = resolve_ref(tp, &ctx.ref_map)?;
                get_entity_typed(&ctx.working, &r, EntityType::ProfileType)?;
                updated.transom_profile_id = r;
            }
            if let Some(pa) = panel_assembly_id {
                let r = resolve_ref(pa, &ctx.ref_map)?;
                get_entity_typed(&ctx.working, &r, EntityType::AssemblyType)?;
                updated.panel_assembly_id = r;
            }
            if let Some(m) = meta {
                updated.meta = resolve_meta(&ctx.ref_map, m)?;
            }
            ctx.working
                .entities
                .insert(resolved_id, Arc::new(Entity::CurtainWallType(updated)));
            Ok(None)
        }

        Intent::CreateStairType {
            id,
            name,
            construction,
            min_tread,
            max_riser,
            waist_thickness,
            material_id,
            default_railing_profile_id,
            meta,
        } => {
            let site_id = root_site_id(&ctx.working)?;
            let mat = resolve_ref(material_id, &ctx.ref_map)?;
            get_entity_typed(&ctx.working, &mat, EntityType::Material)?;
            let rail_prof = match default_railing_profile_id {
                Some(raw) => {
                    let r = resolve_ref(raw, &ctx.ref_map)?;
                    get_entity_typed(&ctx.working, &r, EntityType::ProfileType)?;
                    Some(r)
                }
                None => None,
            };
            let new_id = allocate_id(id, "sttype", &ctx.working, ctx.id_gen)?;
            let entity = Entity::StairType(StairTypeEntity {
                id: new_id.clone(),
                name: name.clone(),
                parent: Some(site_id),
                meta: resolve_meta_opt(&ctx.ref_map, meta)?,
                construction: *construction,
                min_tread: *min_tread,
                max_riser: *max_riser,
                waist_thickness: *waist_thickness,
                material_id: mat,
                default_railing_profile_id: rail_prof,
            });
            ctx.working
                .entities
                .insert(new_id.clone(), Arc::new(entity));
            Ok(Some(new_id))
        }

        Intent::UpdateStairType {
            id,
            name,
            construction,
            min_tread,
            max_riser,
            waist_thickness,
            material_id,
            default_railing_profile_id,
            meta,
        } => {
            let resolved_id = resolve_ref(id, &ctx.ref_map)?;
            let Entity::StairType(existing) =
                get_entity_typed(&ctx.working, &resolved_id, EntityType::StairType)?
            else {
                return Err(IntentError::EntityNotFound { id: resolved_id });
            };
            let mut updated = existing.clone();
            if let Some(n) = name {
                updated.name = n.clone();
            }
            if let Some(c) = construction {
                updated.construction = *c;
            }
            if let Some(t) = min_tread {
                updated.min_tread = *t;
            }
            if let Some(r) = max_riser {
                updated.max_riser = *r;
            }
            if let Some(w) = waist_thickness {
                updated.waist_thickness = *w;
            }
            if let Some(mid) = material_id {
                let r = resolve_ref(mid, &ctx.ref_map)?;
                get_entity_typed(&ctx.working, &r, EntityType::Material)?;
                updated.material_id = r;
            }
            if let Some(drp) = default_railing_profile_id {
                updated.default_railing_profile_id = match drp {
                    Some(raw) => {
                        let r = resolve_ref(raw, &ctx.ref_map)?;
                        get_entity_typed(&ctx.working, &r, EntityType::ProfileType)?;
                        Some(r)
                    }
                    None => None,
                };
            }
            if let Some(m) = meta {
                updated.meta = resolve_meta(&ctx.ref_map, m)?;
            }
            ctx.working
                .entities
                .insert(resolved_id, Arc::new(Entity::StairType(updated)));
            Ok(None)
        }

        Intent::CreateWall {
            id,
            storey_id,
            type_id,
            name,
            curve,
            start,
            end,
            base_offset,
            span,
            height,
            alignment,
            structural,
            room_bounding,
            join_policy,
            slant_rad,
            meta,
        } => {
            let resolved_storey_id = resolve_ref(storey_id, &ctx.ref_map)?;
            let Entity::Storey(storey) =
                get_entity_typed(&ctx.working, &resolved_storey_id, EntityType::Storey)?
            else {
                return Err(IntentError::EntityNotFound {
                    id: resolved_storey_id,
                });
            };
            let storey_h = storey.height;
            let resolved_type_id = resolve_ref(type_id, &ctx.ref_map)?;
            get_entity_typed(&ctx.working, &resolved_type_id, EntityType::AssemblyType)?;
            let resolved_curve = resolve_curve2_input(curve, *start, *end)?;
            let resolved_span =
                resolve_span_input(&ctx.working, &ctx.ref_map, span, *height, storey_h)?;

            let new_id = allocate_id(id, "wall", &ctx.working, ctx.id_gen)?;
            let entity = Entity::Wall(WallEntity {
                id: new_id.clone(),
                name: name.clone(),
                parent: Some(resolved_storey_id),
                meta: resolve_meta_opt(&ctx.ref_map, meta)?,
                type_id: resolved_type_id,
                curve: resolved_curve,
                base_offset: *base_offset,
                span: resolved_span,
                alignment: *alignment,
                structural: *structural,
                room_bounding: *room_bounding,
                join_policy: *join_policy,
                slant_rad: *slant_rad,
            });
            ctx.working
                .entities
                .insert(new_id.clone(), Arc::new(entity));
            Ok(Some(new_id))
        }

        Intent::UpdateWall {
            id,
            type_id,
            name,
            curve,
            start,
            end,
            base_offset,
            span,
            height,
            alignment,
            structural,
            room_bounding,
            join_policy,
            slant_rad,
            meta,
        } => {
            let resolved_id = resolve_ref(id, &ctx.ref_map)?;
            let Entity::Wall(existing) =
                get_entity_typed(&ctx.working, &resolved_id, EntityType::Wall)?
            else {
                return Err(IntentError::EntityNotFound { id: resolved_id });
            };
            let mut updated = existing.clone();
            if let Some(tid) = type_id {
                let resolved_tid = resolve_ref(tid, &ctx.ref_map)?;
                get_entity_typed(&ctx.working, &resolved_tid, EntityType::AssemblyType)?;
                updated.type_id = resolved_tid;
            }
            if let Some(n) = name {
                updated.name = n.clone();
            }
            if curve.is_some() && (start.is_some() || end.is_some()) {
                return Err(IntentError::InvalidInput {
                    message: "specify either curve or start/end, not both".into(),
                });
            }
            if let Some(c) = curve {
                updated.curve = c.clone();
            } else if start.is_some() || end.is_some() {
                let s = start.unwrap_or_else(|| updated.curve.start());
                let e = end.unwrap_or_else(|| updated.curve.end());
                updated.curve = Curve2::Line { start: s, end: e };
            }
            if let Some(b) = base_offset {
                updated.base_offset = *b;
            }
            if span.is_some() && height.is_some() {
                return Err(IntentError::InvalidInput {
                    message: "specify either span or height, not both".into(),
                });
            }
            if let Some(s) = span {
                updated.span = resolve_span_refs(&ctx.working, &ctx.ref_map, s)?;
            } else if let Some(h) = height {
                updated.span = VerticalSpan::Fixed { height: *h };
            }
            if let Some(a) = alignment {
                updated.alignment = *a;
            }
            if let Some(st) = structural {
                updated.structural = *st;
            }
            if let Some(rb) = room_bounding {
                updated.room_bounding = *rb;
            }
            if let Some(jp) = join_policy {
                updated.join_policy = *jp;
            }
            if let Some(sr) = slant_rad {
                updated.slant_rad = *sr;
            }
            if let Some(m) = meta {
                updated.meta = resolve_meta(&ctx.ref_map, m)?;
            }
            ctx.working
                .entities
                .insert(resolved_id, Arc::new(Entity::Wall(updated)));
            Ok(None)
        }

        Intent::CreateWallChain {
            storey_id,
            type_id,
            name_prefix,
            points,
            closed,
            base_offset,
            span,
            height,
            alignment,
            structural,
            room_bounding,
            join_policy,
        } => {
            let min_points = if *closed { 3 } else { 2 };
            if points.len() < min_points {
                return Err(IntentError::InvalidInput {
                    message: format!(
                        "wall chain requires at least {min_points} points (closed={closed}), got {}",
                        points.len()
                    ),
                });
            }

            let resolved_storey_id = resolve_ref(storey_id, &ctx.ref_map)?;
            let Entity::Storey(storey) =
                get_entity_typed(&ctx.working, &resolved_storey_id, EntityType::Storey)?
            else {
                return Err(IntentError::EntityNotFound {
                    id: resolved_storey_id,
                });
            };
            let storey_h = storey.height;
            let resolved_type_id = resolve_ref(type_id, &ctx.ref_map)?;
            get_entity_typed(&ctx.working, &resolved_type_id, EntityType::AssemblyType)?;
            let resolved_span =
                resolve_span_input(&ctx.working, &ctx.ref_map, span, *height, storey_h)?;

            let seg_count = if *closed {
                points.len()
            } else {
                points.len() - 1
            };

            for i in 0..seg_count {
                let start = points[i];
                let end = points[(i + 1) % points.len()];
                let new_id = allocate_id(&None, "wall", &ctx.working, ctx.id_gen)?;
                let entity = Entity::Wall(WallEntity {
                    id: new_id.clone(),
                    name: format!("{name_prefix} {}", i + 1),
                    parent: Some(resolved_storey_id.clone()),
                    meta: EntityMeta::default(),
                    type_id: resolved_type_id.clone(),
                    curve: Curve2::Line { start, end },
                    base_offset: *base_offset,
                    span: resolved_span.clone(),
                    alignment: *alignment,
                    structural: *structural,
                    room_bounding: *room_bounding,
                    join_policy: *join_policy,
                    slant_rad: 0.0,
                });
                ctx.working.entities.insert(new_id, Arc::new(entity));
            }
            Ok(None)
        }

        Intent::CreateOpening {
            id,
            host_id,
            wall_id,
            name,
            kind,
            type_id,
            placement,
            offset_along_axis,
            sill_height,
            width,
            height,
            flip_facing,
            flip_hand,
            meta,
        } => {
            let raw_host = match (host_id, wall_id) {
                (Some(h), None) => h,
                (None, Some(w)) => w,
                (Some(_), Some(_)) => {
                    return Err(IntentError::InvalidInput {
                        message: "specify either hostId or wallId, not both".into(),
                    });
                }
                (None, None) => {
                    return Err(IntentError::InvalidInput {
                        message: "hostId (or wallId) is required".into(),
                    });
                }
            };
            let resolved_host_id = resolve_ref(raw_host, &ctx.ref_map)?;
            let host_entity = ctx
                .working
                .entities
                .get(&resolved_host_id)
                .map(Arc::as_ref)
                .ok_or_else(|| IntentError::EntityNotFound {
                    id: resolved_host_id.clone(),
                })?;
            if !matches!(
                host_entity,
                Entity::Wall(_) | Entity::Slab(_) | Entity::Roof(_)
            ) {
                return Err(IntentError::WrongEntityType {
                    id: resolved_host_id,
                    expected: EntityType::Wall,
                    actual: host_entity.entity_type(),
                });
            }

            let resolved_type_id = match type_id {
                Some(raw_tid) => {
                    let rtid = resolve_ref(raw_tid, &ctx.ref_map)?;
                    get_entity_typed(&ctx.working, &rtid, EntityType::OpeningType)?;
                    Some(rtid)
                }
                None => None,
            };

            let resolved_placement = match placement {
                Some(p) => match p {
                    OpeningPlacement::Wall { .. } => p.clone(),
                    OpeningPlacement::Planar { geometry } => OpeningPlacement::Planar {
                        geometry: normalize_region2(geometry.clone()),
                    },
                },
                None => {
                    let Some(offset) = *offset_along_axis else {
                        return Err(IntentError::InvalidInput {
                            message:
                                "specify placement or wall-opening offsetAlongAxis/width/height"
                                    .into(),
                        });
                    };
                    let (def_w, def_h, def_sill) = match resolved_type_id
                        .as_deref()
                        .and_then(|tid| ctx.working.entities.get(tid))
                        .map(Arc::as_ref)
                    {
                        Some(Entity::OpeningType(ot)) => (
                            Some(ot.default_width),
                            Some(ot.default_height),
                            Some(ot.default_sill),
                        ),
                        _ => (None, None, Some(0.0)),
                    };
                    let w = width.or(def_w).ok_or_else(|| IntentError::InvalidInput {
                        message: "width is required when typeId is omitted".into(),
                    })?;
                    let h = height.or(def_h).ok_or_else(|| IntentError::InvalidInput {
                        message: "height is required when typeId is omitted".into(),
                    })?;
                    let sill = sill_height.or(def_sill).unwrap_or(0.0);
                    OpeningPlacement::Wall {
                        offset_along_axis: offset,
                        sill_height: sill,
                        width: w,
                        height: h,
                    }
                }
            };

            let new_id = allocate_id(id, "open", &ctx.working, ctx.id_gen)?;
            let entity = Entity::Opening(OpeningEntity {
                id: new_id.clone(),
                name: name.clone(),
                parent: Some(resolved_host_id),
                meta: resolve_meta_opt(&ctx.ref_map, meta)?,
                kind: *kind,
                type_id: resolved_type_id,
                placement: resolved_placement,
                flip_facing: *flip_facing,
                flip_hand: *flip_hand,
            });
            ctx.working
                .entities
                .insert(new_id.clone(), Arc::new(entity));
            Ok(Some(new_id))
        }

        Intent::UpdateOpening {
            id,
            name,
            kind,
            type_id,
            placement,
            offset_along_axis,
            sill_height,
            width,
            height,
            flip_facing,
            flip_hand,
            meta,
        } => {
            let resolved_id = resolve_ref(id, &ctx.ref_map)?;
            let Entity::Opening(existing) =
                get_entity_typed(&ctx.working, &resolved_id, EntityType::Opening)?
            else {
                return Err(IntentError::EntityNotFound { id: resolved_id });
            };
            let mut updated = existing.clone();
            if let Some(n) = name {
                updated.name = n.clone();
            }
            if let Some(k) = kind {
                updated.kind = *k;
            }
            if let Some(tid_opt) = type_id {
                updated.type_id = match tid_opt {
                    Some(raw) => {
                        let r = resolve_ref(raw, &ctx.ref_map)?;
                        get_entity_typed(&ctx.working, &r, EntityType::OpeningType)?;
                        Some(r)
                    }
                    None => None,
                };
            }
            if let Some(p) = placement {
                updated.placement = match p {
                    OpeningPlacement::Wall { .. } => p.clone(),
                    OpeningPlacement::Planar { geometry } => OpeningPlacement::Planar {
                        geometry: normalize_region2(geometry.clone()),
                    },
                };
            } else if offset_along_axis.is_some()
                || sill_height.is_some()
                || width.is_some()
                || height.is_some()
            {
                let OpeningPlacement::Wall {
                    offset_along_axis: cur_off,
                    sill_height: cur_sill,
                    width: cur_w,
                    height: cur_h,
                } = updated.placement
                else {
                    return Err(IntentError::InvalidInput {
                        message: "cannot apply wall opening dimensions to a planar opening".into(),
                    });
                };
                updated.placement = OpeningPlacement::Wall {
                    offset_along_axis: offset_along_axis.unwrap_or(cur_off),
                    sill_height: sill_height.unwrap_or(cur_sill),
                    width: width.unwrap_or(cur_w),
                    height: height.unwrap_or(cur_h),
                };
            }
            if let Some(ff) = flip_facing {
                updated.flip_facing = *ff;
            }
            if let Some(fh) = flip_hand {
                updated.flip_hand = *fh;
            }
            if let Some(m) = meta {
                updated.meta = resolve_meta(&ctx.ref_map, m)?;
            }
            ctx.working
                .entities
                .insert(resolved_id, Arc::new(Entity::Opening(updated)));
            Ok(None)
        }

        Intent::CreateSlab {
            id,
            storey_id,
            type_id,
            name,
            kind,
            geometry,
            elevation_offset,
            slope,
            structural,
            meta,
        } => {
            let resolved_storey_id = resolve_ref(storey_id, &ctx.ref_map)?;
            get_entity_typed(&ctx.working, &resolved_storey_id, EntityType::Storey)?;
            let resolved_type_id = resolve_ref(type_id, &ctx.ref_map)?;
            get_entity_typed(&ctx.working, &resolved_type_id, EntityType::AssemblyType)?;

            let new_id = allocate_id(id, "slab", &ctx.working, ctx.id_gen)?;
            let entity = Entity::Slab(SlabEntity {
                id: new_id.clone(),
                name: name.clone(),
                parent: Some(resolved_storey_id),
                meta: resolve_meta_opt(&ctx.ref_map, meta)?,
                type_id: resolved_type_id,
                kind: *kind,
                geometry: normalize_region2(geometry.clone()),
                elevation_offset: *elevation_offset,
                slope: *slope,
                structural: *structural,
            });
            ctx.working
                .entities
                .insert(new_id.clone(), Arc::new(entity));
            Ok(Some(new_id))
        }

        Intent::UpdateSlab {
            id,
            type_id,
            name,
            kind,
            geometry,
            elevation_offset,
            slope,
            structural,
            meta,
        } => {
            let resolved_id = resolve_ref(id, &ctx.ref_map)?;
            let Entity::Slab(existing) =
                get_entity_typed(&ctx.working, &resolved_id, EntityType::Slab)?
            else {
                return Err(IntentError::EntityNotFound { id: resolved_id });
            };
            let mut updated = existing.clone();
            if let Some(tid) = type_id {
                let resolved_tid = resolve_ref(tid, &ctx.ref_map)?;
                get_entity_typed(&ctx.working, &resolved_tid, EntityType::AssemblyType)?;
                updated.type_id = resolved_tid;
            }
            if let Some(n) = name {
                updated.name = n.clone();
            }
            if let Some(k) = kind {
                updated.kind = *k;
            }
            if let Some(g) = geometry {
                updated.geometry = normalize_region2(g.clone());
            }
            if let Some(e) = elevation_offset {
                updated.elevation_offset = *e;
            }
            if let Some(sl) = slope {
                updated.slope = *sl;
            }
            if let Some(st) = structural {
                updated.structural = *st;
            }
            if let Some(m) = meta {
                updated.meta = resolve_meta(&ctx.ref_map, m)?;
            }
            ctx.working
                .entities
                .insert(resolved_id, Arc::new(Entity::Slab(updated)));
            Ok(None)
        }

        Intent::CreateRoof {
            id,
            storey_id,
            type_id,
            name,
            elevation_offset,
            form,
            meta,
        } => {
            let resolved_storey_id = resolve_ref(storey_id, &ctx.ref_map)?;
            get_entity_typed(&ctx.working, &resolved_storey_id, EntityType::Storey)?;
            let resolved_type_id = resolve_ref(type_id, &ctx.ref_map)?;
            get_entity_typed(&ctx.working, &resolved_type_id, EntityType::AssemblyType)?;
            let resolved_form = resolve_and_normalize_roof_form(&ctx.working, &ctx.ref_map, form)?;

            let new_id = allocate_id(id, "roof", &ctx.working, ctx.id_gen)?;
            let entity = Entity::Roof(RoofEntity {
                id: new_id.clone(),
                name: name.clone(),
                parent: Some(resolved_storey_id),
                meta: resolve_meta_opt(&ctx.ref_map, meta)?,
                type_id: resolved_type_id,
                elevation_offset: *elevation_offset,
                form: resolved_form,
            });
            ctx.working
                .entities
                .insert(new_id.clone(), Arc::new(entity));
            Ok(Some(new_id))
        }

        Intent::UpdateRoof {
            id,
            type_id,
            name,
            elevation_offset,
            form,
            meta,
        } => {
            let resolved_id = resolve_ref(id, &ctx.ref_map)?;
            let Entity::Roof(existing) =
                get_entity_typed(&ctx.working, &resolved_id, EntityType::Roof)?
            else {
                return Err(IntentError::EntityNotFound { id: resolved_id });
            };
            let mut updated = existing.clone();
            if let Some(tid) = type_id {
                let r = resolve_ref(tid, &ctx.ref_map)?;
                get_entity_typed(&ctx.working, &r, EntityType::AssemblyType)?;
                updated.type_id = r;
            }
            if let Some(n) = name {
                updated.name = n.clone();
            }
            if let Some(e) = elevation_offset {
                updated.elevation_offset = *e;
            }
            if let Some(f) = form {
                updated.form = resolve_and_normalize_roof_form(&ctx.working, &ctx.ref_map, f)?;
            }
            if let Some(m) = meta {
                updated.meta = resolve_meta(&ctx.ref_map, m)?;
            }
            ctx.working
                .entities
                .insert(resolved_id, Arc::new(Entity::Roof(updated)));
            Ok(None)
        }

        Intent::CreateCurtainWall {
            id,
            storey_id,
            type_id,
            name,
            curve,
            base_offset,
            span,
            height,
            overrides,
            meta,
        } => {
            let resolved_storey_id = resolve_ref(storey_id, &ctx.ref_map)?;
            let Entity::Storey(storey) =
                get_entity_typed(&ctx.working, &resolved_storey_id, EntityType::Storey)?
            else {
                return Err(IntentError::EntityNotFound {
                    id: resolved_storey_id,
                });
            };
            let storey_h = storey.height;
            let resolved_type_id = resolve_ref(type_id, &ctx.ref_map)?;
            get_entity_typed(&ctx.working, &resolved_type_id, EntityType::CurtainWallType)?;
            let resolved_span =
                resolve_span_input(&ctx.working, &ctx.ref_map, span, *height, storey_h)?;
            let resolved_overrides =
                resolve_curtain_overrides(&ctx.working, &ctx.ref_map, overrides)?;

            let new_id = allocate_id(id, "cw", &ctx.working, ctx.id_gen)?;
            let entity = Entity::CurtainWall(CurtainWallEntity {
                id: new_id.clone(),
                name: name.clone(),
                parent: Some(resolved_storey_id),
                meta: resolve_meta_opt(&ctx.ref_map, meta)?,
                type_id: resolved_type_id,
                curve: curve.clone(),
                base_offset: *base_offset,
                span: resolved_span,
                overrides: resolved_overrides,
            });
            ctx.working
                .entities
                .insert(new_id.clone(), Arc::new(entity));
            Ok(Some(new_id))
        }

        Intent::UpdateCurtainWall {
            id,
            type_id,
            name,
            curve,
            base_offset,
            span,
            height,
            overrides,
            meta,
        } => {
            let resolved_id = resolve_ref(id, &ctx.ref_map)?;
            let Entity::CurtainWall(existing) =
                get_entity_typed(&ctx.working, &resolved_id, EntityType::CurtainWall)?
            else {
                return Err(IntentError::EntityNotFound { id: resolved_id });
            };
            let mut updated = existing.clone();
            if let Some(tid) = type_id {
                let r = resolve_ref(tid, &ctx.ref_map)?;
                get_entity_typed(&ctx.working, &r, EntityType::CurtainWallType)?;
                updated.type_id = r;
            }
            if let Some(n) = name {
                updated.name = n.clone();
            }
            if let Some(c) = curve {
                updated.curve = c.clone();
            }
            if let Some(b) = base_offset {
                updated.base_offset = *b;
            }
            if span.is_some() && height.is_some() {
                return Err(IntentError::InvalidInput {
                    message: "specify either span or height, not both".into(),
                });
            }
            if let Some(s) = span {
                updated.span = resolve_span_refs(&ctx.working, &ctx.ref_map, s)?;
            } else if let Some(h) = height {
                updated.span = VerticalSpan::Fixed { height: *h };
            }
            if let Some(ov) = overrides {
                updated.overrides = resolve_curtain_overrides(&ctx.working, &ctx.ref_map, ov)?;
            }
            if let Some(m) = meta {
                updated.meta = resolve_meta(&ctx.ref_map, m)?;
            }
            ctx.working
                .entities
                .insert(resolved_id, Arc::new(Entity::CurtainWall(updated)));
            Ok(None)
        }

        Intent::CreateStair {
            id,
            storey_id,
            type_id,
            name,
            base_offset,
            span,
            height,
            parts,
            meta,
        } => {
            let resolved_storey_id = resolve_ref(storey_id, &ctx.ref_map)?;
            let Entity::Storey(storey) =
                get_entity_typed(&ctx.working, &resolved_storey_id, EntityType::Storey)?
            else {
                return Err(IntentError::EntityNotFound {
                    id: resolved_storey_id,
                });
            };
            let storey_h = storey.height;
            let resolved_type_id = resolve_ref(type_id, &ctx.ref_map)?;
            get_entity_typed(&ctx.working, &resolved_type_id, EntityType::StairType)?;
            let resolved_span =
                resolve_span_input(&ctx.working, &ctx.ref_map, span, *height, storey_h)?;

            let new_id = allocate_id(id, "stair", &ctx.working, ctx.id_gen)?;
            let entity = Entity::Stair(StairEntity {
                id: new_id.clone(),
                name: name.clone(),
                parent: Some(resolved_storey_id),
                meta: resolve_meta_opt(&ctx.ref_map, meta)?,
                type_id: resolved_type_id,
                base_offset: *base_offset,
                span: resolved_span,
                parts: normalize_stair_parts(parts),
            });
            ctx.working
                .entities
                .insert(new_id.clone(), Arc::new(entity));
            Ok(Some(new_id))
        }

        Intent::UpdateStair {
            id,
            type_id,
            name,
            base_offset,
            span,
            height,
            parts,
            meta,
        } => {
            let resolved_id = resolve_ref(id, &ctx.ref_map)?;
            let Entity::Stair(existing) =
                get_entity_typed(&ctx.working, &resolved_id, EntityType::Stair)?
            else {
                return Err(IntentError::EntityNotFound { id: resolved_id });
            };
            let mut updated = existing.clone();
            if let Some(tid) = type_id {
                let r = resolve_ref(tid, &ctx.ref_map)?;
                get_entity_typed(&ctx.working, &r, EntityType::StairType)?;
                updated.type_id = r;
            }
            if let Some(n) = name {
                updated.name = n.clone();
            }
            if let Some(b) = base_offset {
                updated.base_offset = *b;
            }
            if span.is_some() && height.is_some() {
                return Err(IntentError::InvalidInput {
                    message: "specify either span or height, not both".into(),
                });
            }
            if let Some(s) = span {
                updated.span = resolve_span_refs(&ctx.working, &ctx.ref_map, s)?;
            } else if let Some(h) = height {
                updated.span = VerticalSpan::Fixed { height: *h };
            }
            if let Some(p) = parts {
                updated.parts = normalize_stair_parts(p);
            }
            if let Some(m) = meta {
                updated.meta = resolve_meta(&ctx.ref_map, m)?;
            }
            ctx.working
                .entities
                .insert(resolved_id, Arc::new(Entity::Stair(updated)));
            Ok(None)
        }

        Intent::CreateRamp {
            id,
            storey_id,
            type_id,
            name,
            base_offset,
            parts,
            max_allowed_slope,
            meta,
        } => {
            let resolved_storey_id = resolve_ref(storey_id, &ctx.ref_map)?;
            get_entity_typed(&ctx.working, &resolved_storey_id, EntityType::Storey)?;
            let resolved_type_id = resolve_ref(type_id, &ctx.ref_map)?;
            get_entity_typed(&ctx.working, &resolved_type_id, EntityType::AssemblyType)?;

            let new_id = allocate_id(id, "ramp", &ctx.working, ctx.id_gen)?;
            let entity = Entity::Ramp(RampEntity {
                id: new_id.clone(),
                name: name.clone(),
                parent: Some(resolved_storey_id),
                meta: resolve_meta_opt(&ctx.ref_map, meta)?,
                type_id: resolved_type_id,
                base_offset: *base_offset,
                parts: normalize_ramp_parts(parts),
                max_allowed_slope: *max_allowed_slope,
            });
            ctx.working
                .entities
                .insert(new_id.clone(), Arc::new(entity));
            Ok(Some(new_id))
        }

        Intent::UpdateRamp {
            id,
            type_id,
            name,
            base_offset,
            parts,
            max_allowed_slope,
            meta,
        } => {
            let resolved_id = resolve_ref(id, &ctx.ref_map)?;
            let Entity::Ramp(existing) =
                get_entity_typed(&ctx.working, &resolved_id, EntityType::Ramp)?
            else {
                return Err(IntentError::EntityNotFound { id: resolved_id });
            };
            let mut updated = existing.clone();
            if let Some(tid) = type_id {
                let r = resolve_ref(tid, &ctx.ref_map)?;
                get_entity_typed(&ctx.working, &r, EntityType::AssemblyType)?;
                updated.type_id = r;
            }
            if let Some(n) = name {
                updated.name = n.clone();
            }
            if let Some(b) = base_offset {
                updated.base_offset = *b;
            }
            if let Some(p) = parts {
                updated.parts = normalize_ramp_parts(p);
            }
            if let Some(ms) = max_allowed_slope {
                updated.max_allowed_slope = *ms;
            }
            if let Some(m) = meta {
                updated.meta = resolve_meta(&ctx.ref_map, m)?;
            }
            ctx.working
                .entities
                .insert(resolved_id, Arc::new(Entity::Ramp(updated)));
            Ok(None)
        }

        Intent::CreateRailing {
            id,
            storey_id,
            type_id,
            name,
            height,
            source,
            meta,
        } => {
            let resolved_storey_id = resolve_ref(storey_id, &ctx.ref_map)?;
            get_entity_typed(&ctx.working, &resolved_storey_id, EntityType::Storey)?;
            let resolved_type_id = resolve_ref(type_id, &ctx.ref_map)?;
            get_entity_typed(&ctx.working, &resolved_type_id, EntityType::ProfileType)?;
            let resolved_source = resolve_railing_source(&ctx.working, &ctx.ref_map, source)?;

            let new_id = allocate_id(id, "rail", &ctx.working, ctx.id_gen)?;
            let entity = Entity::Railing(RailingEntity {
                id: new_id.clone(),
                name: name.clone(),
                parent: Some(resolved_storey_id),
                meta: resolve_meta_opt(&ctx.ref_map, meta)?,
                type_id: resolved_type_id,
                height: *height,
                source: resolved_source,
            });
            ctx.working
                .entities
                .insert(new_id.clone(), Arc::new(entity));
            Ok(Some(new_id))
        }

        Intent::UpdateRailing {
            id,
            type_id,
            name,
            height,
            source,
            meta,
        } => {
            let resolved_id = resolve_ref(id, &ctx.ref_map)?;
            let Entity::Railing(existing) =
                get_entity_typed(&ctx.working, &resolved_id, EntityType::Railing)?
            else {
                return Err(IntentError::EntityNotFound { id: resolved_id });
            };
            let mut updated = existing.clone();
            if let Some(tid) = type_id {
                let r = resolve_ref(tid, &ctx.ref_map)?;
                get_entity_typed(&ctx.working, &r, EntityType::ProfileType)?;
                updated.type_id = r;
            }
            if let Some(n) = name {
                updated.name = n.clone();
            }
            if let Some(h) = height {
                updated.height = *h;
            }
            if let Some(s) = source {
                updated.source = resolve_railing_source(&ctx.working, &ctx.ref_map, s)?;
            }
            if let Some(m) = meta {
                updated.meta = resolve_meta(&ctx.ref_map, m)?;
            }
            ctx.working
                .entities
                .insert(resolved_id, Arc::new(Entity::Railing(updated)));
            Ok(None)
        }

        Intent::CreateShaft {
            id,
            parent_id,
            building_id,
            section_id,
            name,
            geometry,
            base_storey_id,
            base_offset,
            top_storey_id,
            top_offset,
            meta,
        } => {
            let pid = resolve_parent_frame(
                &ctx.working,
                &ctx.ref_map,
                parent_id,
                building_id,
                section_id,
            )?;
            let base_sid = resolve_ref(base_storey_id, &ctx.ref_map)?;
            get_entity_typed(&ctx.working, &base_sid, EntityType::Storey)?;
            let top_sid = resolve_ref(top_storey_id, &ctx.ref_map)?;
            get_entity_typed(&ctx.working, &top_sid, EntityType::Storey)?;

            let new_id = allocate_id(id, "shaft", &ctx.working, ctx.id_gen)?;
            let entity = Entity::Shaft(ShaftEntity {
                id: new_id.clone(),
                name: name.clone(),
                parent: Some(pid),
                meta: resolve_meta_opt(&ctx.ref_map, meta)?,
                geometry: normalize_region2(geometry.clone()),
                base_storey_id: base_sid,
                base_offset: *base_offset,
                top_storey_id: top_sid,
                top_offset: *top_offset,
            });
            ctx.working
                .entities
                .insert(new_id.clone(), Arc::new(entity));
            Ok(Some(new_id))
        }

        Intent::UpdateShaft {
            id,
            name,
            geometry,
            base_storey_id,
            base_offset,
            top_storey_id,
            top_offset,
            meta,
        } => {
            let resolved_id = resolve_ref(id, &ctx.ref_map)?;
            let Entity::Shaft(existing) =
                get_entity_typed(&ctx.working, &resolved_id, EntityType::Shaft)?
            else {
                return Err(IntentError::EntityNotFound { id: resolved_id });
            };
            let mut updated = existing.clone();
            if let Some(n) = name {
                updated.name = n.clone();
            }
            if let Some(g) = geometry {
                updated.geometry = normalize_region2(g.clone());
            }
            if let Some(bs) = base_storey_id {
                let r = resolve_ref(bs, &ctx.ref_map)?;
                get_entity_typed(&ctx.working, &r, EntityType::Storey)?;
                updated.base_storey_id = r;
            }
            if let Some(bo) = base_offset {
                updated.base_offset = *bo;
            }
            if let Some(ts) = top_storey_id {
                let r = resolve_ref(ts, &ctx.ref_map)?;
                get_entity_typed(&ctx.working, &r, EntityType::Storey)?;
                updated.top_storey_id = r;
            }
            if let Some(to) = top_offset {
                updated.top_offset = *to;
            }
            if let Some(m) = meta {
                updated.meta = resolve_meta(&ctx.ref_map, m)?;
            }
            ctx.working
                .entities
                .insert(resolved_id, Arc::new(Entity::Shaft(updated)));
            Ok(None)
        }

        Intent::CreateColumn {
            id,
            storey_id,
            type_id,
            name,
            base,
            top_delta,
            rotation_z,
            base_offset,
            span,
            height,
            structural,
            room_bounding,
            meta,
        } => {
            let resolved_storey_id = resolve_ref(storey_id, &ctx.ref_map)?;
            let Entity::Storey(storey) =
                get_entity_typed(&ctx.working, &resolved_storey_id, EntityType::Storey)?
            else {
                return Err(IntentError::EntityNotFound {
                    id: resolved_storey_id,
                });
            };
            let storey_h = storey.height;
            let resolved_type_id = resolve_ref(type_id, &ctx.ref_map)?;
            get_entity_typed(&ctx.working, &resolved_type_id, EntityType::ProfileType)?;
            let resolved_span =
                resolve_span_input(&ctx.working, &ctx.ref_map, span, *height, storey_h)?;

            let new_id = allocate_id(id, "col", &ctx.working, ctx.id_gen)?;
            let entity = Entity::Column(ColumnEntity {
                id: new_id.clone(),
                name: name.clone(),
                parent: Some(resolved_storey_id),
                meta: resolve_meta_opt(&ctx.ref_map, meta)?,
                type_id: resolved_type_id,
                base: *base,
                top_delta: *top_delta,
                rotation_z: *rotation_z,
                base_offset: *base_offset,
                span: resolved_span,
                structural: *structural,
                room_bounding: *room_bounding,
            });
            ctx.working
                .entities
                .insert(new_id.clone(), Arc::new(entity));
            Ok(Some(new_id))
        }

        Intent::UpdateColumn {
            id,
            type_id,
            name,
            base,
            top_delta,
            rotation_z,
            base_offset,
            span,
            height,
            structural,
            room_bounding,
            meta,
        } => {
            let resolved_id = resolve_ref(id, &ctx.ref_map)?;
            let Entity::Column(existing) =
                get_entity_typed(&ctx.working, &resolved_id, EntityType::Column)?
            else {
                return Err(IntentError::EntityNotFound { id: resolved_id });
            };
            let mut updated = existing.clone();
            if let Some(tid) = type_id {
                let r = resolve_ref(tid, &ctx.ref_map)?;
                get_entity_typed(&ctx.working, &r, EntityType::ProfileType)?;
                updated.type_id = r;
            }
            if let Some(n) = name {
                updated.name = n.clone();
            }
            if let Some(b) = base {
                updated.base = *b;
            }
            if let Some(td) = top_delta {
                updated.top_delta = *td;
            }
            if let Some(rz) = rotation_z {
                updated.rotation_z = *rz;
            }
            if let Some(bo) = base_offset {
                updated.base_offset = *bo;
            }
            if span.is_some() && height.is_some() {
                return Err(IntentError::InvalidInput {
                    message: "specify either span or height, not both".into(),
                });
            }
            if let Some(s) = span {
                updated.span = resolve_span_refs(&ctx.working, &ctx.ref_map, s)?;
            } else if let Some(h) = height {
                updated.span = VerticalSpan::Fixed { height: *h };
            }
            if let Some(st) = structural {
                updated.structural = *st;
            }
            if let Some(rb) = room_bounding {
                updated.room_bounding = *rb;
            }
            if let Some(m) = meta {
                updated.meta = resolve_meta(&ctx.ref_map, m)?;
            }
            ctx.working
                .entities
                .insert(resolved_id, Arc::new(Entity::Column(updated)));
            Ok(None)
        }

        Intent::CreateMember {
            id,
            storey_id,
            type_id,
            name,
            role,
            curve,
            roll_rad,
            justify,
            start_setback,
            end_setback,
            join_policy,
            meta,
        } => {
            let resolved_storey_id = resolve_ref(storey_id, &ctx.ref_map)?;
            get_entity_typed(&ctx.working, &resolved_storey_id, EntityType::Storey)?;
            let resolved_type_id = resolve_ref(type_id, &ctx.ref_map)?;
            get_entity_typed(&ctx.working, &resolved_type_id, EntityType::ProfileType)?;

            let new_id = allocate_id(id, "mem", &ctx.working, ctx.id_gen)?;
            let entity = Entity::Member(MemberEntity {
                id: new_id.clone(),
                name: name.clone(),
                parent: Some(resolved_storey_id),
                meta: resolve_meta_opt(&ctx.ref_map, meta)?,
                type_id: resolved_type_id,
                role: *role,
                curve: curve.clone(),
                roll_rad: *roll_rad,
                justify: *justify,
                start_setback: *start_setback,
                end_setback: *end_setback,
                join_policy: *join_policy,
            });
            ctx.working
                .entities
                .insert(new_id.clone(), Arc::new(entity));
            Ok(Some(new_id))
        }

        Intent::UpdateMember {
            id,
            type_id,
            name,
            role,
            curve,
            roll_rad,
            justify,
            start_setback,
            end_setback,
            join_policy,
            meta,
        } => {
            let resolved_id = resolve_ref(id, &ctx.ref_map)?;
            let Entity::Member(existing) =
                get_entity_typed(&ctx.working, &resolved_id, EntityType::Member)?
            else {
                return Err(IntentError::EntityNotFound { id: resolved_id });
            };
            let mut updated = existing.clone();
            if let Some(tid) = type_id {
                let r = resolve_ref(tid, &ctx.ref_map)?;
                get_entity_typed(&ctx.working, &r, EntityType::ProfileType)?;
                updated.type_id = r;
            }
            if let Some(n) = name {
                updated.name = n.clone();
            }
            if let Some(r) = role {
                updated.role = *r;
            }
            if let Some(c) = curve {
                updated.curve = c.clone();
            }
            if let Some(rr) = roll_rad {
                updated.roll_rad = *rr;
            }
            if let Some(j) = justify {
                updated.justify = *j;
            }
            if let Some(ss) = start_setback {
                updated.start_setback = *ss;
            }
            if let Some(es) = end_setback {
                updated.end_setback = *es;
            }
            if let Some(jp) = join_policy {
                updated.join_policy = *jp;
            }
            if let Some(m) = meta {
                updated.meta = resolve_meta(&ctx.ref_map, m)?;
            }
            ctx.working
                .entities
                .insert(resolved_id, Arc::new(Entity::Member(updated)));
            Ok(None)
        }

        Intent::CreateFooting {
            id,
            storey_id,
            type_id,
            name,
            kind,
            elevation_offset,
            geometry,
            meta,
        } => {
            let resolved_storey_id = resolve_ref(storey_id, &ctx.ref_map)?;
            get_entity_typed(&ctx.working, &resolved_storey_id, EntityType::Storey)?;
            let resolved_type_id = resolve_ref(type_id, &ctx.ref_map)?;
            let type_ent = ctx
                .working
                .entities
                .get(&resolved_type_id)
                .map(Arc::as_ref)
                .ok_or_else(|| IntentError::EntityNotFound {
                    id: resolved_type_id.clone(),
                })?;
            if !matches!(type_ent, Entity::ProfileType(_) | Entity::AssemblyType(_)) {
                return Err(IntentError::WrongEntityType {
                    id: resolved_type_id,
                    expected: EntityType::ProfileType,
                    actual: type_ent.entity_type(),
                });
            }

            let new_id = allocate_id(id, "foot", &ctx.working, ctx.id_gen)?;
            let entity = Entity::Footing(FootingEntity {
                id: new_id.clone(),
                name: name.clone(),
                parent: Some(resolved_storey_id),
                meta: resolve_meta_opt(&ctx.ref_map, meta)?,
                kind: *kind,
                type_id: resolved_type_id,
                elevation_offset: *elevation_offset,
                geometry: normalize_footing_geometry(geometry),
            });
            ctx.working
                .entities
                .insert(new_id.clone(), Arc::new(entity));
            Ok(Some(new_id))
        }

        Intent::UpdateFooting {
            id,
            type_id,
            name,
            kind,
            elevation_offset,
            geometry,
            meta,
        } => {
            let resolved_id = resolve_ref(id, &ctx.ref_map)?;
            let Entity::Footing(existing) =
                get_entity_typed(&ctx.working, &resolved_id, EntityType::Footing)?
            else {
                return Err(IntentError::EntityNotFound { id: resolved_id });
            };
            let mut updated = existing.clone();
            if let Some(tid) = type_id {
                let r = resolve_ref(tid, &ctx.ref_map)?;
                let type_ent = ctx
                    .working
                    .entities
                    .get(&r)
                    .map(Arc::as_ref)
                    .ok_or_else(|| IntentError::EntityNotFound { id: r.clone() })?;
                if !matches!(type_ent, Entity::ProfileType(_) | Entity::AssemblyType(_)) {
                    return Err(IntentError::WrongEntityType {
                        id: r,
                        expected: EntityType::ProfileType,
                        actual: type_ent.entity_type(),
                    });
                }
                updated.type_id = r;
            }
            if let Some(n) = name {
                updated.name = n.clone();
            }
            if let Some(k) = kind {
                updated.kind = *k;
            }
            if let Some(eo) = elevation_offset {
                updated.elevation_offset = *eo;
            }
            if let Some(g) = geometry {
                updated.geometry = normalize_footing_geometry(g);
            }
            if let Some(m) = meta {
                updated.meta = resolve_meta(&ctx.ref_map, m)?;
            }
            ctx.working
                .entities
                .insert(resolved_id, Arc::new(Entity::Footing(updated)));
            Ok(None)
        }

        // ---------- Smart Authoring Intents (T1) ----------
        Intent::ResizeStorey {
            storey_id,
            new_elevation,
            new_height,
            mode,
        } => {
            let resolved_id = resolve_ref(storey_id, &ctx.ref_map)?;
            let Entity::Storey(existing) =
                get_entity_typed(&ctx.working, &resolved_id, EntityType::Storey)?
            else {
                return Err(IntentError::EntityNotFound { id: resolved_id });
            };
            if new_elevation.is_none() && new_height.is_none() {
                return Err(IntentError::NoChanges);
            }
            if let Some(e) = new_elevation {
                if !e.is_finite() {
                    return Err(IntentError::InvalidInput {
                        message: "newElevation must be finite".into(),
                    });
                }
            }
            if let Some(h) = new_height {
                if !h.is_finite() || *h <= 0.0 {
                    return Err(IntentError::InvalidInput {
                        message: "newHeight must be finite and > 0".into(),
                    });
                }
            }

            let old_elev = existing.elevation;
            let old_height = existing.height;
            let old_parent = existing.parent.clone();

            let mut updated = existing.clone();
            if let Some(e) = new_elevation {
                updated.elevation = *e;
            }
            if let Some(h) = new_height {
                updated.height = *h;
            }
            let delta_top = (updated.elevation + updated.height) - (old_elev + old_height);

            ctx.working
                .entities
                .insert(resolved_id.clone(), Arc::new(Entity::Storey(updated)));

            if *mode == ResizeStoreyMode::CascadeAbove && delta_top.abs() > EPS {
                let sibling_ids: Vec<EntityId> = ctx
                    .working
                    .entities
                    .values()
                    .filter_map(|e| match e.as_ref() {
                        Entity::Storey(s)
                            if s.id != resolved_id
                                && s.parent == old_parent
                                && s.elevation > old_elev + EPS =>
                        {
                            Some(s.id.clone())
                        }
                        _ => None,
                    })
                    .collect();
                for sid in sibling_ids {
                    if let Some(Entity::Storey(s)) = ctx.working.entities.get(&sid).map(Arc::as_ref)
                    {
                        let mut shifted = s.clone();
                        shifted.elevation += delta_top;
                        ctx.working
                            .entities
                            .insert(sid, Arc::new(Entity::Storey(shifted)));
                    }
                }
            }
            Ok(None)
        }

        Intent::CreateWallAlongGrid {
            id,
            storey_id,
            grid_id,
            type_id,
            name,
            start_t,
            end_t,
            base_offset,
            span,
            height,
            alignment,
            structural,
            room_bounding,
            join_policy,
            slant_rad,
            meta,
        } => {
            if !start_t.is_finite()
                || !end_t.is_finite()
                || *start_t < -EPS
                || *start_t > 1.0 + EPS
                || *end_t < -EPS
                || *end_t > 1.0 + EPS
                || (*end_t - *start_t).abs() <= EPS
            {
                return Err(IntentError::InvalidInput {
                    message: "startT and endT must be finite in [0, 1] and distinct".into(),
                });
            }
            let resolved_storey_id = resolve_ref(storey_id, &ctx.ref_map)?;
            let Entity::Storey(storey) =
                get_entity_typed(&ctx.working, &resolved_storey_id, EntityType::Storey)?
            else {
                return Err(IntentError::EntityNotFound {
                    id: resolved_storey_id,
                });
            };
            let storey_h = storey.height;
            let resolved_grid_id = resolve_ref(grid_id, &ctx.ref_map)?;
            let Entity::GridAxis(grid) =
                get_entity_typed(&ctx.working, &resolved_grid_id, EntityType::GridAxis)?
            else {
                return Err(IntentError::EntityNotFound {
                    id: resolved_grid_id,
                });
            };
            let wall_curve =
                sub_curve2(&grid.curve, start_t.clamp(0.0, 1.0), end_t.clamp(0.0, 1.0))?;
            let wall_name = name
                .clone()
                .unwrap_or_else(|| format!("Wall along {}", grid.name));

            let resolved_type_id = resolve_ref(type_id, &ctx.ref_map)?;
            get_entity_typed(&ctx.working, &resolved_type_id, EntityType::AssemblyType)?;
            let resolved_span =
                resolve_span_input(&ctx.working, &ctx.ref_map, span, *height, storey_h)?;

            let new_id = allocate_id(id, "wall", &ctx.working, ctx.id_gen)?;
            let entity = Entity::Wall(WallEntity {
                id: new_id.clone(),
                name: wall_name,
                parent: Some(resolved_storey_id),
                meta: resolve_meta_opt(&ctx.ref_map, meta)?,
                type_id: resolved_type_id,
                curve: wall_curve,
                base_offset: *base_offset,
                span: resolved_span,
                alignment: *alignment,
                structural: *structural,
                room_bounding: *room_bounding,
                join_policy: *join_policy,
                slant_rad: *slant_rad,
            });
            ctx.working
                .entities
                .insert(new_id.clone(), Arc::new(entity));
            Ok(Some(new_id))
        }

        Intent::CreateColumnAtGrid {
            id,
            storey_id,
            grid_a_id,
            grid_b_id,
            type_id,
            name,
            base_offset,
            span,
            height,
            rotation_z,
            structural,
            room_bounding,
            meta,
        } => {
            let resolved_storey_id = resolve_ref(storey_id, &ctx.ref_map)?;
            let Entity::Storey(storey) =
                get_entity_typed(&ctx.working, &resolved_storey_id, EntityType::Storey)?
            else {
                return Err(IntentError::EntityNotFound {
                    id: resolved_storey_id,
                });
            };
            let storey_h = storey.height;

            let rga = resolve_ref(grid_a_id, &ctx.ref_map)?;
            let rgb = resolve_ref(grid_b_id, &ctx.ref_map)?;
            if rga == rgb {
                return Err(IntentError::InvalidInput {
                    message: "gridAId and gridBId must refer to distinct GridAxes".into(),
                });
            }
            let Entity::GridAxis(ga) = get_entity_typed(&ctx.working, &rga, EntityType::GridAxis)?
            else {
                return Err(IntentError::EntityNotFound { id: rga });
            };
            let Entity::GridAxis(gb) = get_entity_typed(&ctx.working, &rgb, EntityType::GridAxis)?
            else {
                return Err(IntentError::EntityNotFound { id: rgb });
            };
            let base_pt = intersect_curves2(&ga.curve, &gb.curve)?;
            let col_name = name
                .clone()
                .unwrap_or_else(|| format!("Column {}-{}", ga.name, gb.name));

            let resolved_type_id = resolve_ref(type_id, &ctx.ref_map)?;
            get_entity_typed(&ctx.working, &resolved_type_id, EntityType::ProfileType)?;
            let resolved_span =
                resolve_span_input(&ctx.working, &ctx.ref_map, span, *height, storey_h)?;

            let new_id = allocate_id(id, "col", &ctx.working, ctx.id_gen)?;
            let entity = Entity::Column(ColumnEntity {
                id: new_id.clone(),
                name: col_name,
                parent: Some(resolved_storey_id),
                meta: resolve_meta_opt(&ctx.ref_map, meta)?,
                type_id: resolved_type_id,
                base: base_pt,
                top_delta: None,
                rotation_z: *rotation_z,
                base_offset: *base_offset,
                span: resolved_span,
                structural: *structural,
                room_bounding: *room_bounding,
            });
            ctx.working
                .entities
                .insert(new_id.clone(), Arc::new(entity));
            Ok(Some(new_id))
        }

        Intent::CreateRoomWithWalls {
            storey_id,
            polygon,
            wall_type_id,
            base_offset,
            span,
            height,
            alignment,
            space_name,
            space_function,
            space_number,
            unheated,
            wall_name_prefix,
        } => {
            let norm_poly = normalize_polygon(polygon.clone());
            if norm_poly.outer.len() < 3 {
                return Err(IntentError::InvalidInput {
                    message: "room polygon outer ring must have at least 3 vertices".into(),
                });
            }
            let resolved_storey_id = resolve_ref(storey_id, &ctx.ref_map)?;
            let Entity::Storey(storey) =
                get_entity_typed(&ctx.working, &resolved_storey_id, EntityType::Storey)?
            else {
                return Err(IntentError::EntityNotFound {
                    id: resolved_storey_id,
                });
            };
            let storey_h = storey.height;
            let resolved_wt = resolve_ref(wall_type_id, &ctx.ref_map)?;
            get_entity_typed(&ctx.working, &resolved_wt, EntityType::AssemblyType)?;
            let resolved_span =
                resolve_span_input(&ctx.working, &ctx.ref_map, span, *height, storey_h)?;
            let space_h = match &resolved_span {
                VerticalSpan::Fixed { height } => *height,
                VerticalSpan::ToStorey { .. } => {
                    let index = ModelIndex::build(&ctx.working);
                    index
                        .resolve_vertical_span(&resolved_storey_id, *base_offset, &resolved_span)
                        .unwrap_or(storey_h)
                }
            };

            let prefix = wall_name_prefix.as_deref().unwrap_or(space_name.as_str());
            let n = norm_poly.outer.len();
            for i in 0..n {
                let start = norm_poly.outer[i];
                let end = norm_poly.outer[(i + 1) % n];
                let wid = allocate_id(&None, "wall", &ctx.working, ctx.id_gen)?;
                let wall = Entity::Wall(WallEntity {
                    id: wid.clone(),
                    name: format!("{prefix} Wall {}", i + 1),
                    parent: Some(resolved_storey_id.clone()),
                    meta: EntityMeta::default(),
                    type_id: resolved_wt.clone(),
                    curve: Curve2::Line { start, end },
                    base_offset: *base_offset,
                    span: resolved_span.clone(),
                    alignment: *alignment,
                    structural: false,
                    room_bounding: true,
                    join_policy: JoinPolicy::Auto,
                    slant_rad: 0.0,
                });
                ctx.working.entities.insert(wid, Arc::new(wall));
            }

            let sid = allocate_id(&None, "space", &ctx.working, ctx.id_gen)?;
            let space = Entity::Space(SpaceEntity {
                boundary_walls: Vec::new(),
                id: sid.clone(),
                name: space_name.clone(),
                parent: Some(resolved_storey_id),
                meta: EntityMeta::default(),
                function: *space_function,
                number: space_number.clone(),
                geometry: Region2::Polygon(norm_poly),
                base_offset: *base_offset,
                height: space_h,
                unheated: *unheated,
            });
            ctx.working.entities.insert(sid, Arc::new(space));
            Ok(None)
        }

        Intent::CutOpeningInSlab {
            id,
            slab_id,
            name,
            geometry,
            kind,
            type_id,
            meta,
        } => {
            let resolved_slab_id = resolve_ref(slab_id, &ctx.ref_map)?;
            let Entity::Slab(slab) =
                get_entity_typed(&ctx.working, &resolved_slab_id, EntityType::Slab)?
            else {
                return Err(IntentError::EntityNotFound {
                    id: resolved_slab_id,
                });
            };
            let slab_name = slab.name.clone();
            let resolved_type_id = match type_id {
                Some(raw) => {
                    let r = resolve_ref(raw, &ctx.ref_map)?;
                    get_entity_typed(&ctx.working, &r, EntityType::OpeningType)?;
                    Some(r)
                }
                None => None,
            };
            let open_name = name
                .clone()
                .unwrap_or_else(|| format!("{slab_name} Opening"));
            let new_id = allocate_id(id, "open", &ctx.working, ctx.id_gen)?;
            let entity = Entity::Opening(OpeningEntity {
                id: new_id.clone(),
                name: open_name,
                parent: Some(resolved_slab_id),
                meta: resolve_meta_opt(&ctx.ref_map, meta)?,
                kind: *kind,
                type_id: resolved_type_id,
                placement: OpeningPlacement::Planar {
                    geometry: normalize_region2(geometry.clone()),
                },
                flip_facing: false,
                flip_hand: false,
            });
            ctx.working
                .entities
                .insert(new_id.clone(), Arc::new(entity));
            Ok(Some(new_id))
        }

        Intent::DetectSpacesFromWalls {
            storey_id,
            default_function,
            height,
        } => {
            let resolved_storey_id = resolve_ref(storey_id, &ctx.ref_map)?;
            let Entity::Storey(storey) =
                get_entity_typed(&ctx.working, &resolved_storey_id, EntityType::Storey)?
            else {
                return Err(IntentError::EntityNotFound {
                    id: resolved_storey_id,
                });
            };
            let space_h = height.unwrap_or(storey.height);
            let detected = detect_rooms_on_storey(&ctx.working, &resolved_storey_id);
            for (idx, poly) in detected.into_iter().enumerate() {
                let sid = allocate_id(&None, "space", &ctx.working, ctx.id_gen)?;
                let space = Entity::Space(SpaceEntity {
                    boundary_walls: Vec::new(),
                    id: sid.clone(),
                    name: format!("Room {}", idx + 1),
                    parent: Some(resolved_storey_id.clone()),
                    meta: EntityMeta::default(),
                    function: *default_function,
                    number: None,
                    geometry: Region2::Polygon(poly),
                    base_offset: 0.0,
                    height: space_h,
                    unheated: false,
                });
                ctx.working.entities.insert(sid, Arc::new(space));
            }
            Ok(None)
        }

        Intent::CreateFamilyType {
            id,
            name,
            category,
            hosting,
            shape,
            connectors,
            allow_scale_override,
            ifc_class_hint,
            meta,
        } => {
            let site_id = root_site_id(&ctx.working)?;
            let resolved_shape = resolve_and_normalize_shape(&ctx.working, &ctx.ref_map, shape)?;
            let norm_conns = normalize_connectors(connectors)?;
            let new_id = allocate_id(id, "ftype", &ctx.working, ctx.id_gen)?;
            let entity = Entity::FamilyType(FamilyTypeEntity {
                id: new_id.clone(),
                name: name.clone(),
                parent: Some(site_id),
                meta: resolve_meta_opt(&ctx.ref_map, meta)?,
                category: *category,
                hosting: *hosting,
                shape: resolved_shape,
                connectors: norm_conns,
                allow_scale_override: *allow_scale_override,
                ifc_class_hint: ifc_class_hint.clone(),
            });
            ctx.working
                .entities
                .insert(new_id.clone(), Arc::new(entity));
            Ok(Some(new_id))
        }

        Intent::UpdateFamilyType {
            id,
            name,
            category,
            hosting,
            shape,
            connectors,
            allow_scale_override,
            ifc_class_hint,
            meta,
        } => {
            let resolved_id = resolve_ref(id, &ctx.ref_map)?;
            let Entity::FamilyType(existing) =
                get_entity_typed(&ctx.working, &resolved_id, EntityType::FamilyType)?
            else {
                return Err(IntentError::EntityNotFound { id: resolved_id });
            };
            let mut updated = existing.clone();
            if let Some(n) = name {
                updated.name = n.clone();
            }
            if let Some(c) = category {
                updated.category = *c;
            }
            if let Some(h) = hosting {
                updated.hosting = *h;
            }
            if let Some(s) = shape {
                updated.shape = resolve_and_normalize_shape(&ctx.working, &ctx.ref_map, s)?;
            }
            if let Some(conns) = connectors {
                updated.connectors = normalize_connectors(conns)?;
            }
            if let Some(allow) = allow_scale_override {
                updated.allow_scale_override = *allow;
            }
            if let Some(hint) = ifc_class_hint {
                updated.ifc_class_hint = hint.clone();
            }
            if let Some(m) = meta {
                updated.meta = resolve_meta(&ctx.ref_map, m)?;
            }
            ctx.working
                .entities
                .insert(resolved_id, Arc::new(Entity::FamilyType(updated)));
            Ok(None)
        }

        Intent::PlaceFamilyInstance {
            id,
            storey_id,
            type_id,
            name,
            placement,
            mirrored,
            material_override_id,
            scale,
            meta,
        } => {
            let sid = resolve_ref(storey_id, &ctx.ref_map)?;
            get_entity_typed(&ctx.working, &sid, EntityType::Storey)?;
            let tid = resolve_ref(type_id, &ctx.ref_map)?;
            get_entity_typed(&ctx.working, &tid, EntityType::FamilyType)?;
            let resolved_placement =
                resolve_and_normalize_host_placement(&ctx.working, &ctx.ref_map, placement)?;
            let mat_override =
                resolve_optional_material(&ctx.working, &ctx.ref_map, material_override_id)?;
            let new_id = allocate_id(id, "inst", &ctx.working, ctx.id_gen)?;
            let entity = Entity::FamilyInstance(FamilyInstanceEntity {
                id: new_id.clone(),
                name: name.clone(),
                parent: Some(sid),
                meta: resolve_meta_opt(&ctx.ref_map, meta)?,
                type_id: tid,
                placement: resolved_placement,
                mirrored: *mirrored,
                material_override_id: mat_override,
                scale: *scale,
            });
            ctx.working
                .entities
                .insert(new_id.clone(), Arc::new(entity));
            Ok(Some(new_id))
        }

        Intent::UpdateFamilyInstance {
            id,
            type_id,
            name,
            placement,
            mirrored,
            material_override_id,
            scale,
            meta,
        } => {
            let resolved_id = resolve_ref(id, &ctx.ref_map)?;
            let Entity::FamilyInstance(existing) =
                get_entity_typed(&ctx.working, &resolved_id, EntityType::FamilyInstance)?
            else {
                return Err(IntentError::EntityNotFound { id: resolved_id });
            };
            let mut updated = existing.clone();
            if let Some(tid) = type_id {
                let r = resolve_ref(tid, &ctx.ref_map)?;
                get_entity_typed(&ctx.working, &r, EntityType::FamilyType)?;
                updated.type_id = r;
            }
            if let Some(n) = name {
                updated.name = n.clone();
            }
            if let Some(p) = placement {
                updated.placement =
                    resolve_and_normalize_host_placement(&ctx.working, &ctx.ref_map, p)?;
            }
            if let Some(mir) = mirrored {
                updated.mirrored = *mir;
            }
            if let Some(mat) = material_override_id {
                updated.material_override_id =
                    resolve_optional_material(&ctx.working, &ctx.ref_map, mat)?;
            }
            if let Some(sc) = scale {
                updated.scale = *sc;
            }
            if let Some(m) = meta {
                updated.meta = resolve_meta(&ctx.ref_map, m)?;
            }
            ctx.working
                .entities
                .insert(resolved_id, Arc::new(Entity::FamilyInstance(updated)));
            Ok(None)
        }

        Intent::PlaceOnWallFace {
            id,
            storey_id,
            type_id,
            wall_id,
            name,
            offset_along_curve,
            elevation_from_base,
            side,
            rotation_in_plane,
            mirrored,
            material_override_id,
            scale,
            meta,
        } => {
            let sid = resolve_ref(storey_id, &ctx.ref_map)?;
            get_entity_typed(&ctx.working, &sid, EntityType::Storey)?;
            let tid = resolve_ref(type_id, &ctx.ref_map)?;
            get_entity_typed(&ctx.working, &tid, EntityType::FamilyType)?;
            let wid = resolve_ref(wall_id, &ctx.ref_map)?;
            get_entity_typed(&ctx.working, &wid, EntityType::Wall)?;
            let mat_override =
                resolve_optional_material(&ctx.working, &ctx.ref_map, material_override_id)?;
            let new_id = allocate_id(id, "inst", &ctx.working, ctx.id_gen)?;
            let entity = Entity::FamilyInstance(FamilyInstanceEntity {
                id: new_id.clone(),
                name: name.clone(),
                parent: Some(sid),
                meta: resolve_meta_opt(&ctx.ref_map, meta)?,
                type_id: tid,
                placement: HostPlacement::WallFace {
                    wall_id: wid,
                    offset_along_curve: *offset_along_curve,
                    elevation_from_base: *elevation_from_base,
                    side: *side,
                    rotation_in_plane: *rotation_in_plane,
                },
                mirrored: *mirrored,
                material_override_id: mat_override,
                scale: *scale,
            });
            ctx.working
                .entities
                .insert(new_id.clone(), Arc::new(entity));
            Ok(Some(new_id))
        }

        Intent::PlaceOnSurface {
            id,
            storey_id,
            type_id,
            host_id,
            name,
            xy,
            z_offset,
            rotation_z,
            mirrored,
            material_override_id,
            scale,
            meta,
        } => {
            let sid = resolve_ref(storey_id, &ctx.ref_map)?;
            get_entity_typed(&ctx.working, &sid, EntityType::Storey)?;
            let tid = resolve_ref(type_id, &ctx.ref_map)?;
            get_entity_typed(&ctx.working, &tid, EntityType::FamilyType)?;
            let resolved_placement = resolve_and_normalize_host_placement(
                &ctx.working,
                &ctx.ref_map,
                &HostPlacement::Surface {
                    host_id: host_id.clone(),
                    xy: *xy,
                    z_offset: *z_offset,
                    rotation_z: *rotation_z,
                },
            )?;
            let mat_override =
                resolve_optional_material(&ctx.working, &ctx.ref_map, material_override_id)?;
            let new_id = allocate_id(id, "inst", &ctx.working, ctx.id_gen)?;
            let entity = Entity::FamilyInstance(FamilyInstanceEntity {
                id: new_id.clone(),
                name: name.clone(),
                parent: Some(sid),
                meta: resolve_meta_opt(&ctx.ref_map, meta)?,
                type_id: tid,
                placement: resolved_placement,
                mirrored: *mirrored,
                material_override_id: mat_override,
                scale: *scale,
            });
            ctx.working
                .entities
                .insert(new_id.clone(), Arc::new(entity));
            Ok(Some(new_id))
        }

        Intent::CreateMepSystem {
            id,
            parent_id,
            name,
            domain,
            color,
            source_instance_id,
            specs,
            meta,
        } => {
            let resolved_parent = match parent_id {
                Some(raw) => {
                    let pid = resolve_ref(raw, &ctx.ref_map)?;
                    let ent = ctx
                        .working
                        .entities
                        .get(&pid)
                        .map(Arc::as_ref)
                        .ok_or_else(|| IntentError::EntityNotFound { id: pid.clone() })?;
                    if !matches!(
                        ent,
                        Entity::Site(_) | Entity::Building(_) | Entity::Section(_)
                    ) {
                        return Err(IntentError::WrongEntityType {
                            id: pid,
                            expected: EntityType::Building,
                            actual: ent.entity_type(),
                        });
                    }
                    pid
                }
                None => root_site_id(&ctx.working)?,
            };
            let resolved_src = match source_instance_id {
                Some(raw) => {
                    let sid = resolve_ref(raw, &ctx.ref_map)?;
                    get_entity_typed(&ctx.working, &sid, EntityType::FamilyInstance)?;
                    Some(sid)
                }
                None => None,
            };
            let new_id = allocate_id(id, "sys", &ctx.working, ctx.id_gen)?;
            let entity = Entity::MepSystem(MepSystemEntity {
                id: new_id.clone(),
                name: name.clone(),
                parent: Some(resolved_parent),
                meta: resolve_meta_opt(&ctx.ref_map, meta)?,
                domain: *domain,
                color: normalize_color(color),
                source_instance_id: resolved_src,
                specs: specs.clone(),
            });
            ctx.working
                .entities
                .insert(new_id.clone(), Arc::new(entity));
            Ok(Some(new_id))
        }

        Intent::UpdateMepSystem {
            id,
            name,
            domain,
            color,
            source_instance_id,
            specs,
            meta,
        } => {
            let resolved_id = resolve_ref(id, &ctx.ref_map)?;
            let Entity::MepSystem(existing) =
                get_entity_typed(&ctx.working, &resolved_id, EntityType::MepSystem)?
            else {
                return Err(IntentError::EntityNotFound { id: resolved_id });
            };
            let mut updated = existing.clone();
            if let Some(n) = name {
                updated.name = n.clone();
            }
            if let Some(d) = domain {
                updated.domain = *d;
            }
            if let Some(c) = color {
                updated.color = normalize_color(c);
            }
            if let Some(src_opt) = source_instance_id {
                updated.source_instance_id = match src_opt {
                    Some(raw) => {
                        let sid = resolve_ref(raw, &ctx.ref_map)?;
                        get_entity_typed(&ctx.working, &sid, EntityType::FamilyInstance)?;
                        Some(sid)
                    }
                    None => None,
                };
            }
            if let Some(sp_opt) = specs {
                updated.specs = sp_opt.clone();
            }
            if let Some(m) = meta {
                updated.meta = resolve_meta(&ctx.ref_map, m)?;
            }
            ctx.working
                .entities
                .insert(resolved_id, Arc::new(Entity::MepSystem(updated)));
            Ok(None)
        }

        Intent::CreateMepNode {
            id,
            system_id,
            name,
            position,
            kind,
            storey_id,
            port_ref,
            fitting_instance_id,
            meta,
        } => {
            let sys_id = resolve_ref(system_id, &ctx.ref_map)?;
            get_entity_typed(&ctx.working, &sys_id, EntityType::MepSystem)?;
            let resolved_storey = match storey_id {
                Some(raw) => {
                    let sid = resolve_ref(raw, &ctx.ref_map)?;
                    get_entity_typed(&ctx.working, &sid, EntityType::Storey)?;
                    Some(sid)
                }
                None => None,
            };
            let resolved_port = resolve_port_ref(&ctx.working, &ctx.ref_map, port_ref)?;
            let resolved_fit = match fitting_instance_id {
                Some(raw) => {
                    let fid = resolve_ref(raw, &ctx.ref_map)?;
                    get_entity_typed(&ctx.working, &fid, EntityType::FamilyInstance)?;
                    Some(fid)
                }
                None => None,
            };
            let new_id = allocate_id(id, "mnode", &ctx.working, ctx.id_gen)?;
            let entity = Entity::MepNode(MepNodeEntity {
                id: new_id.clone(),
                name: name.clone(),
                parent: Some(sys_id),
                meta: resolve_meta_opt(&ctx.ref_map, meta)?,
                position: *position,
                kind: *kind,
                storey_id: resolved_storey,
                port_ref: resolved_port,
                fitting_instance_id: resolved_fit,
            });
            ctx.working
                .entities
                .insert(new_id.clone(), Arc::new(entity));
            Ok(Some(new_id))
        }

        Intent::UpdateMepNode {
            id,
            name,
            position,
            kind,
            storey_id,
            port_ref,
            fitting_instance_id,
            meta,
        } => {
            let resolved_id = resolve_ref(id, &ctx.ref_map)?;
            let Entity::MepNode(existing) =
                get_entity_typed(&ctx.working, &resolved_id, EntityType::MepNode)?
            else {
                return Err(IntentError::EntityNotFound { id: resolved_id });
            };
            let mut updated = existing.clone();
            if let Some(n) = name {
                updated.name = n.clone();
            }
            if let Some(p) = position {
                updated.position = *p;
            }
            if let Some(k) = kind {
                updated.kind = *k;
            }
            if let Some(st_opt) = storey_id {
                updated.storey_id = match st_opt {
                    Some(raw) => {
                        let sid = resolve_ref(raw, &ctx.ref_map)?;
                        get_entity_typed(&ctx.working, &sid, EntityType::Storey)?;
                        Some(sid)
                    }
                    None => None,
                };
            }
            if let Some(pr_opt) = port_ref {
                updated.port_ref = resolve_port_ref(&ctx.working, &ctx.ref_map, pr_opt)?;
            }
            if let Some(fit_opt) = fitting_instance_id {
                updated.fitting_instance_id = match fit_opt {
                    Some(raw) => {
                        let fid = resolve_ref(raw, &ctx.ref_map)?;
                        get_entity_typed(&ctx.working, &fid, EntityType::FamilyInstance)?;
                        Some(fid)
                    }
                    None => None,
                };
            }
            if let Some(m) = meta {
                updated.meta = resolve_meta(&ctx.ref_map, m)?;
            }
            ctx.working
                .entities
                .insert(resolved_id, Arc::new(Entity::MepNode(updated)));
            Ok(None)
        }

        Intent::CreateMepSegment {
            id,
            system_id,
            name,
            kind,
            type_id,
            start_node_id,
            end_node_id,
            mid_point,
            roll_rad,
            insulation_thickness,
            hosted_in_carrier_id,
            meta,
        } => {
            let sys_id = resolve_ref(system_id, &ctx.ref_map)?;
            get_entity_typed(&ctx.working, &sys_id, EntityType::MepSystem)?;
            let tid = resolve_ref(type_id, &ctx.ref_map)?;
            get_entity_typed(&ctx.working, &tid, EntityType::ProfileType)?;
            let sn_id = resolve_ref(start_node_id, &ctx.ref_map)?;
            get_entity_typed(&ctx.working, &sn_id, EntityType::MepNode)?;
            let en_id = resolve_ref(end_node_id, &ctx.ref_map)?;
            get_entity_typed(&ctx.working, &en_id, EntityType::MepNode)?;
            let carrier_id = match hosted_in_carrier_id {
                Some(raw) => {
                    let cid = resolve_ref(raw, &ctx.ref_map)?;
                    get_entity_typed(&ctx.working, &cid, EntityType::MepSegment)?;
                    Some(cid)
                }
                None => None,
            };
            let new_id = allocate_id(id, "mseg", &ctx.working, ctx.id_gen)?;
            let entity = Entity::MepSegment(MepSegmentEntity {
                id: new_id.clone(),
                name: name.clone().unwrap_or_else(|| "Segment".to_owned()),
                parent: Some(sys_id),
                meta: resolve_meta_opt(&ctx.ref_map, meta)?,
                kind: *kind,
                type_id: tid,
                start_node_id: sn_id,
                end_node_id: en_id,
                mid_point: *mid_point,
                roll_rad: *roll_rad,
                insulation_thickness: *insulation_thickness,
                hosted_in_carrier_id: carrier_id,
            });
            ctx.working
                .entities
                .insert(new_id.clone(), Arc::new(entity));
            Ok(Some(new_id))
        }

        Intent::UpdateMepSegment {
            id,
            name,
            kind,
            type_id,
            start_node_id,
            end_node_id,
            mid_point,
            roll_rad,
            insulation_thickness,
            hosted_in_carrier_id,
            meta,
        } => {
            let resolved_id = resolve_ref(id, &ctx.ref_map)?;
            let Entity::MepSegment(existing) =
                get_entity_typed(&ctx.working, &resolved_id, EntityType::MepSegment)?
            else {
                return Err(IntentError::EntityNotFound { id: resolved_id });
            };
            let mut updated = existing.clone();
            if let Some(n) = name {
                updated.name = n.clone();
            }
            if let Some(k) = kind {
                updated.kind = *k;
            }
            if let Some(tid) = type_id {
                let r = resolve_ref(tid, &ctx.ref_map)?;
                get_entity_typed(&ctx.working, &r, EntityType::ProfileType)?;
                updated.type_id = r;
            }
            if let Some(sn) = start_node_id {
                let r = resolve_ref(sn, &ctx.ref_map)?;
                get_entity_typed(&ctx.working, &r, EntityType::MepNode)?;
                updated.start_node_id = r;
            }
            if let Some(en) = end_node_id {
                let r = resolve_ref(en, &ctx.ref_map)?;
                get_entity_typed(&ctx.working, &r, EntityType::MepNode)?;
                updated.end_node_id = r;
            }
            if let Some(mp) = mid_point {
                updated.mid_point = *mp;
            }
            if let Some(r) = roll_rad {
                updated.roll_rad = *r;
            }
            if let Some(ins) = insulation_thickness {
                updated.insulation_thickness = *ins;
            }
            if let Some(car_opt) = hosted_in_carrier_id {
                updated.hosted_in_carrier_id = match car_opt {
                    Some(raw) => {
                        let cid = resolve_ref(raw, &ctx.ref_map)?;
                        get_entity_typed(&ctx.working, &cid, EntityType::MepSegment)?;
                        Some(cid)
                    }
                    None => None,
                };
            }
            if let Some(m) = meta {
                updated.meta = resolve_meta(&ctx.ref_map, m)?;
            }
            ctx.working
                .entities
                .insert(resolved_id, Arc::new(Entity::MepSegment(updated)));
            Ok(None)
        }

        Intent::RouteMepPolyline {
            system_id,
            kind,
            type_id,
            points,
            start_node_id,
            end_node_id,
            storey_id,
            insulation_thickness,
            roll_rad,
            hosted_in_carrier_id,
            name,
        } => {
            let sys_id = resolve_ref(system_id, &ctx.ref_map)?;
            get_entity_typed(&ctx.working, &sys_id, EntityType::MepSystem)?;
            let tid = resolve_ref(type_id, &ctx.ref_map)?;
            get_entity_typed(&ctx.working, &tid, EntityType::ProfileType)?;
            let resolved_storey = match storey_id {
                Some(raw) => {
                    let sid = resolve_ref(raw, &ctx.ref_map)?;
                    get_entity_typed(&ctx.working, &sid, EntityType::Storey)?;
                    Some(sid)
                }
                None => None,
            };
            let carrier_id = match hosted_in_carrier_id {
                Some(raw) => {
                    let cid = resolve_ref(raw, &ctx.ref_map)?;
                    get_entity_typed(&ctx.working, &cid, EntityType::MepSegment)?;
                    Some(cid)
                }
                None => None,
            };
            let resolved_start = match start_node_id {
                Some(raw) => {
                    let nid = resolve_ref(raw, &ctx.ref_map)?;
                    get_entity_typed(&ctx.working, &nid, EntityType::MepNode)?;
                    Some(nid)
                }
                None => None,
            };
            let resolved_end = match end_node_id {
                Some(raw) => {
                    let nid = resolve_ref(raw, &ctx.ref_map)?;
                    get_entity_typed(&ctx.working, &nid, EntityType::MepNode)?;
                    Some(nid)
                }
                None => None,
            };

            let skip_start = match (&resolved_start, points.first()) {
                (Some(sn_id), Some(p0)) => {
                    if let Some(Entity::MepNode(sn)) =
                        ctx.working.entities.get(sn_id).map(Arc::as_ref)
                    {
                        dist3(*p0, sn.position) <= 1e-4
                    } else {
                        false
                    }
                }
                _ => false,
            };
            let rem_start = usize::from(skip_start);
            let skip_end = match (&resolved_end, points.last()) {
                (Some(en_id), Some(pn)) if points.len() > rem_start => {
                    if let Some(Entity::MepNode(en)) =
                        ctx.working.entities.get(en_id).map(Arc::as_ref)
                    {
                        dist3(*pn, en.position) <= 1e-4
                    } else {
                        false
                    }
                }
                _ => false,
            };
            let rem_end = points.len().saturating_sub(usize::from(skip_end));
            let new_pts = if rem_start <= rem_end {
                &points[rem_start..rem_end]
            } else {
                &[]
            };

            let mut node_chain: Vec<EntityId> = Vec::new();
            if let Some(sn_id) = resolved_start {
                node_chain.push(sn_id);
            }
            for (idx, pt) in new_pts.iter().enumerate() {
                let is_first_new = idx == 0 && node_chain.is_empty();
                let is_last_new = idx + 1 == new_pts.len() && resolved_end.is_none();
                let nkind = if is_first_new || is_last_new {
                    MepNodeKind::FreeEnd
                } else {
                    MepNodeKind::Elbow
                };
                let nid = allocate_id(&None, "mnode", &ctx.working, ctx.id_gen)?;
                ctx.working.entities.insert(
                    nid.clone(),
                    Arc::new(Entity::MepNode(MepNodeEntity {
                        id: nid.clone(),
                        name: format!("Node {}", idx + 1),
                        parent: Some(sys_id.clone()),
                        meta: EntityMeta::default(),
                        position: *pt,
                        kind: nkind,
                        storey_id: resolved_storey.clone(),
                        port_ref: None,
                        fitting_instance_id: None,
                    })),
                );
                node_chain.push(nid);
            }
            if let Some(en_id) = resolved_end {
                node_chain.push(en_id);
            }
            if node_chain.len() < 2 {
                return Err(IntentError::InvalidInput {
                    message: "routeMepPolyline requires at least 2 distinct points/nodes".into(),
                });
            }

            let base_name = name.clone().unwrap_or_else(|| "Run".to_owned());
            let mut last_seg_id = None;
            for (idx, pair) in node_chain.windows(2).enumerate() {
                let sid = allocate_id(&None, "mseg", &ctx.working, ctx.id_gen)?;
                ctx.working.entities.insert(
                    sid.clone(),
                    Arc::new(Entity::MepSegment(MepSegmentEntity {
                        id: sid.clone(),
                        name: if node_chain.len() == 2 {
                            base_name.clone()
                        } else {
                            format!("{base_name} #{}", idx + 1)
                        },
                        parent: Some(sys_id.clone()),
                        meta: EntityMeta::default(),
                        kind: *kind,
                        type_id: tid.clone(),
                        start_node_id: pair[0].clone(),
                        end_node_id: pair[1].clone(),
                        mid_point: None,
                        roll_rad: *roll_rad,
                        insulation_thickness: *insulation_thickness,
                        hosted_in_carrier_id: carrier_id.clone(),
                    })),
                );
                last_seg_id = Some(sid);
            }
            Ok(last_seg_id)
        }

        Intent::BranchFromSegment {
            segment_id,
            split_at_t,
            split_point,
            new_node_kind,
            branch_kind,
            branch_type_id,
            branch_points,
            end_node_id,
            insulation_thickness,
        } => {
            let resolved_seg_id = resolve_ref(segment_id, &ctx.ref_map)?;
            let Entity::MepSegment(orig) =
                get_entity_typed(&ctx.working, &resolved_seg_id, EntityType::MepSegment)?.clone()
            else {
                return Err(IntentError::EntityNotFound {
                    id: resolved_seg_id,
                });
            };
            let sys_id = orig
                .parent
                .clone()
                .ok_or_else(|| IntentError::InvalidInput {
                    message: "segment has no parent MepSystem".into(),
                })?;
            let b_tid = resolve_ref(branch_type_id, &ctx.ref_map)?;
            get_entity_typed(&ctx.working, &b_tid, EntityType::ProfileType)?;
            let resolved_end = match end_node_id {
                Some(raw) => {
                    let nid = resolve_ref(raw, &ctx.ref_map)?;
                    get_entity_typed(&ctx.working, &nid, EntityType::MepNode)?;
                    Some(nid)
                }
                None => None,
            };

            let (start_pos, start_storey) = match ctx
                .working
                .entities
                .get(&orig.start_node_id)
                .map(Arc::as_ref)
            {
                Some(Entity::MepNode(n)) => (n.position, n.storey_id.clone()),
                _ => {
                    return Err(IntentError::EntityNotFound {
                        id: orig.start_node_id,
                    });
                }
            };
            let end_pos = match ctx.working.entities.get(&orig.end_node_id).map(Arc::as_ref) {
                Some(Entity::MepNode(n)) => n.position,
                _ => {
                    return Err(IntentError::EntityNotFound {
                        id: orig.end_node_id,
                    });
                }
            };

            let curve = match orig.mid_point {
                Some(mid) => Curve3::Arc {
                    start: start_pos,
                    mid,
                    end: end_pos,
                },
                None => Curve3::Line {
                    start: start_pos,
                    end: end_pos,
                },
            };

            let t = if let Some(tv) = split_at_t {
                *tv
            } else if let Some(sp) = split_point {
                closest_t_on_curve3(&curve, *sp)
            } else {
                0.5
            };
            if !(t > 0.01 && t < 0.99) {
                return Err(IntentError::InvalidInput {
                    message: format!("branch split parameter t={t:.4} must lie in (0.01, 0.99)"),
                });
            }

            let tee_pos = point_on_curve3(&curve, t);
            let (mid_1, mid_2) = if orig.mid_point.is_some() {
                (
                    Some(point_on_curve3(&curve, 0.5 * t)),
                    Some(point_on_curve3(&curve, t + 0.5 * (1.0 - t))),
                )
            } else {
                (None, None)
            };

            let tee_id = allocate_id(&None, "mnode", &ctx.working, ctx.id_gen)?;
            ctx.working.entities.insert(
                tee_id.clone(),
                Arc::new(Entity::MepNode(MepNodeEntity {
                    id: tee_id.clone(),
                    name: "Tee".to_owned(),
                    parent: Some(sys_id.clone()),
                    meta: EntityMeta::default(),
                    position: tee_pos,
                    kind: new_node_kind.unwrap_or(MepNodeKind::Tee),
                    storey_id: start_storey.clone(),
                    port_ref: None,
                    fitting_instance_id: None,
                })),
            );

            // Replace original segment with first half (same ID) + second half (new ID)
            let orig_end_node_id = orig.end_node_id.clone();
            let mut seg1 = orig.clone();
            seg1.end_node_id = tee_id.clone();
            seg1.mid_point = mid_1;
            ctx.working
                .entities
                .insert(resolved_seg_id.clone(), Arc::new(Entity::MepSegment(seg1)));

            let seg2_id = allocate_id(&None, "mseg", &ctx.working, ctx.id_gen)?;
            let seg2 = MepSegmentEntity {
                id: seg2_id.clone(),
                name: format!("{} (split)", orig.name),
                parent: Some(sys_id.clone()),
                meta: orig.meta.clone(),
                kind: orig.kind,
                type_id: orig.type_id.clone(),
                start_node_id: tee_id.clone(),
                end_node_id: orig_end_node_id,
                mid_point: mid_2,
                roll_rad: orig.roll_rad,
                insulation_thickness: orig.insulation_thickness,
                hosted_in_carrier_id: orig.hosted_in_carrier_id.clone(),
            };
            ctx.working
                .entities
                .insert(seg2_id.clone(), Arc::new(Entity::MepSegment(seg2)));

            // Update any HostPlacement::Inline hosted on resolved_seg_id proportionally
            let inline_ids: Vec<EntityId> = ctx
                .working
                .entities
                .iter()
                .filter_map(|(eid, ent)| {
                    if let Entity::FamilyInstance(fi) = ent.as_ref() {
                        if matches!(
                            &fi.placement,
                            HostPlacement::Inline { segment_id, .. } if segment_id == &resolved_seg_id
                        ) {
                            return Some(eid.clone());
                        }
                    }
                    None
                })
                .collect();
            for iid in inline_ids {
                if let Some(Entity::FamilyInstance(fi)) =
                    ctx.working.entities.get(&iid).map(Arc::as_ref).cloned()
                {
                    if let HostPlacement::Inline {
                        param_t, roll_rad, ..
                    } = fi.placement
                    {
                        let mut updated = fi;
                        updated.placement = if param_t <= t {
                            HostPlacement::Inline {
                                segment_id: resolved_seg_id.clone(),
                                param_t: (param_t / t).clamp(1e-4, 1.0 - 1e-4),
                                roll_rad,
                            }
                        } else {
                            HostPlacement::Inline {
                                segment_id: seg2_id.clone(),
                                param_t: ((param_t - t) / (1.0 - t)).clamp(1e-4, 1.0 - 1e-4),
                                roll_rad,
                            }
                        };
                        ctx.working
                            .entities
                            .insert(iid, Arc::new(Entity::FamilyInstance(updated)));
                    }
                }
            }

            // Route branch from tee_id through branch_points (and optional end_node_id)
            let skip0 = branch_points
                .first()
                .is_some_and(|p| dist3(*p, tee_pos) <= 1e-4);
            let pts_rem = if skip0 {
                &branch_points[1..]
            } else {
                &branch_points[..]
            };
            let mut branch_nodes = vec![tee_id.clone()];
            for (idx, pt) in pts_rem.iter().enumerate() {
                let is_last = idx + 1 == pts_rem.len() && resolved_end.is_none();
                let nid = allocate_id(&None, "mnode", &ctx.working, ctx.id_gen)?;
                ctx.working.entities.insert(
                    nid.clone(),
                    Arc::new(Entity::MepNode(MepNodeEntity {
                        id: nid.clone(),
                        name: format!("Branch Node {}", idx + 1),
                        parent: Some(sys_id.clone()),
                        meta: EntityMeta::default(),
                        position: *pt,
                        kind: if is_last {
                            MepNodeKind::FreeEnd
                        } else {
                            MepNodeKind::Elbow
                        },
                        storey_id: start_storey.clone(),
                        port_ref: None,
                        fitting_instance_id: None,
                    })),
                );
                branch_nodes.push(nid);
            }
            if let Some(en_id) = resolved_end {
                branch_nodes.push(en_id);
            }
            if branch_nodes.len() < 2 {
                return Err(IntentError::InvalidInput {
                    message:
                        "branchFromSegment requires at least 1 branch target point or endNodeId"
                            .into(),
                });
            }
            let b_kind = branch_kind.unwrap_or(orig.kind);
            for (idx, pair) in branch_nodes.windows(2).enumerate() {
                let sid = allocate_id(&None, "mseg", &ctx.working, ctx.id_gen)?;
                ctx.working.entities.insert(
                    sid.clone(),
                    Arc::new(Entity::MepSegment(MepSegmentEntity {
                        id: sid,
                        name: format!("Branch #{}", idx + 1),
                        parent: Some(sys_id.clone()),
                        meta: EntityMeta::default(),
                        kind: b_kind,
                        type_id: b_tid.clone(),
                        start_node_id: pair[0].clone(),
                        end_node_id: pair[1].clone(),
                        mid_point: None,
                        roll_rad: 0.0,
                        insulation_thickness: *insulation_thickness,
                        hosted_in_carrier_id: None,
                    })),
                );
            }
            Ok(Some(tee_id))
        }

        Intent::AttachMepPort { node_id, port_ref } => {
            let id = resolve_ref(node_id, &ctx.ref_map)?;
            let Entity::MepNode(node) = get_entity_typed(&ctx.working, &id, EntityType::MepNode)?
            else {
                return Err(IntentError::EntityNotFound { id });
            };
            let index = ModelIndex::build(&ctx.working);
            let incident = match index.incident_segments(&id) {
                [segment] if node.port_ref.is_none() && node.kind != MepNodeKind::Cap => segment,
                _ => {
                    return Err(IntentError::InvalidInput {
                        message: format!(
                        "node '{id}' must be an uncapped, unbound end with one incident segment"
                    ),
                    })
                }
            };
            let system_id = node
                .parent
                .as_deref()
                .ok_or_else(|| IntentError::InvalidInput {
                    message: format!("node '{id}' has no parent system"),
                })?;
            let frame = index.mep_system_frame(system_id);
            let target = EquipmentPort::resolve(ctx, &index, system_id, &frame, port_ref)?;
            let instance_id = &target.port.instance_id;
            // Attaching a loose end never takes over a connector, even in a different system.
            if let Some(bound) = index.nodes_connected_to_instance(instance_id).iter().find(|e| {
                matches!(e, Entity::MepNode(other) if other.port_ref.as_ref() == Some(&target.port))
            }) {
                return Err(IntentError::InvalidInput {
                    message: format!(
                        "connector '{instance_id}:{}' is occupied by node '{}'",
                        target.port.connector_id, bound.id()
                    ),
                });
            }
            if let Some(Entity::FamilyInstance(instance)) = index.get(instance_id) {
                if matches!(&instance.placement, HostPlacement::Inline { segment_id, .. } if segment_id == incident.id())
                {
                    return Err(IntentError::InvalidInput {
                        message: format!(
                            "cannot attach '{id}' to equipment hosted inline on its own segment"
                        ),
                    });
                }
            }
            // validate_model checks the resulting segment geometry and port domain.
            let mut updated = node.clone();
            updated.position = target.position;
            updated.storey_id = target.storey_id;
            updated.kind = MepNodeKind::Port;
            updated.port_ref = Some(target.port);
            ctx.working
                .entities
                .insert(id, Arc::new(Entity::MepNode(updated)));
            Ok(None)
        }

        Intent::ConnectEquipment {
            system_id,
            from,
            to,
            waypoints,
            kind,
            type_id,
            insulation_thickness,
            roll_rad,
        } => {
            let sys_id = resolve_ref(system_id, &ctx.ref_map)?;
            get_entity_typed(&ctx.working, &sys_id, EntityType::MepSystem)?;
            let tid = resolve_ref(type_id, &ctx.ref_map)?;
            get_entity_typed(&ctx.working, &tid, EntityType::ProfileType)?;
            let (start, end) = {
                let index = ModelIndex::build(&ctx.working);
                let frame = index.mep_system_frame(&sys_id);
                (
                    EquipmentPort::resolve(ctx, &index, &sys_id, &frame, from)?,
                    EquipmentPort::resolve(ctx, &index, &sys_id, &frame, to)?,
                )
            };
            let same_port = start.port == end.port;
            let from_storey = start.storey_id.clone();
            let from_node_id = start.ensure_node(ctx, &sys_id)?;

            let mut chain = vec![from_node_id.clone()];
            for (idx, wp) in waypoints.iter().enumerate() {
                let nid = allocate_id(&None, "mnode", &ctx.working, ctx.id_gen)?;
                ctx.working.entities.insert(
                    nid.clone(),
                    Arc::new(Entity::MepNode(MepNodeEntity {
                        id: nid.clone(),
                        name: format!("Waypoint {}", idx + 1),
                        parent: Some(sys_id.clone()),
                        meta: EntityMeta::default(),
                        position: *wp,
                        kind: MepNodeKind::Elbow,
                        storey_id: from_storey.clone(),
                        port_ref: None,
                        fitting_instance_id: None,
                    })),
                );
                chain.push(nid);
            }

            // A route returning to its origin through waypoints closes the same graph.
            let to_node_id = if same_port {
                from_node_id
            } else {
                end.ensure_node(ctx, &sys_id)?
            };
            chain.push(to_node_id);

            let mut last_seg_id = None;
            for (idx, pair) in chain.windows(2).enumerate() {
                let sid = allocate_id(&None, "mseg", &ctx.working, ctx.id_gen)?;
                ctx.working.entities.insert(
                    sid.clone(),
                    Arc::new(Entity::MepSegment(MepSegmentEntity {
                        id: sid.clone(),
                        name: format!("Conn #{}", idx + 1),
                        parent: Some(sys_id.clone()),
                        meta: EntityMeta::default(),
                        kind: *kind,
                        type_id: tid.clone(),
                        start_node_id: pair[0].clone(),
                        end_node_id: pair[1].clone(),
                        mid_point: None,
                        roll_rad: *roll_rad,
                        insulation_thickness: *insulation_thickness,
                        hosted_in_carrier_id: None,
                    })),
                );
                last_seg_id = Some(sid);
            }
            Ok(last_seg_id)
        }

        Intent::CreateRiserAcrossStoreys {
            system_id,
            xy,
            from_storey_id,
            to_storey_id,
            kind,
            type_id,
            tap_offset_z,
            insulation_thickness,
        } => {
            let sys_id = resolve_ref(system_id, &ctx.ref_map)?;
            get_entity_typed(&ctx.working, &sys_id, EntityType::MepSystem)?;
            let s_from_id = resolve_ref(from_storey_id, &ctx.ref_map)?;
            let Entity::Storey(s_from) =
                get_entity_typed(&ctx.working, &s_from_id, EntityType::Storey)?.clone()
            else {
                return Err(IntentError::EntityNotFound { id: s_from_id });
            };
            let s_to_id = resolve_ref(to_storey_id, &ctx.ref_map)?;
            let Entity::Storey(s_to) =
                get_entity_typed(&ctx.working, &s_to_id, EntityType::Storey)?.clone()
            else {
                return Err(IntentError::EntityNotFound { id: s_to_id });
            };
            let tid = resolve_ref(type_id, &ctx.ref_map)?;
            get_entity_typed(&ctx.working, &tid, EntityType::ProfileType)?;

            let storey_nodes_info: Vec<(EntityId, f64)> = {
                let index = ModelIndex::build(&ctx.working);
                let sys_frame = index.mep_system_frame(&sys_id);
                let z_a = index
                    .world_z_of_storey(&s_from_id)
                    .unwrap_or(s_from.elevation);
                let z_b = index.world_z_of_storey(&s_to_id).unwrap_or(s_to.elevation);
                let z_lo = z_a.min(z_b) - EPS;
                let z_hi = z_a.max(z_b) + EPS;
                let common_parent = s_from.parent.as_deref();
                let mut candidates: Vec<(EntityId, f64)> = index
                    .entities_of_type(EntityType::Storey)
                    .iter()
                    .filter_map(|ent| {
                        let Entity::Storey(st) = ent else {
                            return None;
                        };
                        let same_scope = st.parent.as_deref() == common_parent
                            || st.id == s_from_id
                            || st.id == s_to_id;
                        if !same_scope {
                            return None;
                        }
                        let wz = index.world_z_of_storey(&st.id).unwrap_or(st.elevation);
                        if wz >= z_lo && wz <= z_hi {
                            Some((st.id.clone(), wz - sys_frame.position[2]))
                        } else {
                            None
                        }
                    })
                    .collect();
                candidates.sort_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
                candidates
            };

            if storey_nodes_info.len() < 2 {
                return Err(IntentError::InvalidInput {
                    message: "createRiserAcrossStoreys requires at least 2 distinct storeys".into(),
                });
            }

            let z_off = tap_offset_z.unwrap_or(0.0);
            let mut node_ids = Vec::with_capacity(storey_nodes_info.len());
            for (idx, (st_id, rel_z)) in storey_nodes_info.iter().enumerate() {
                let is_end = idx == 0 || idx + 1 == storey_nodes_info.len();
                let nid = allocate_id(&None, "mnode", &ctx.working, ctx.id_gen)?;
                ctx.working.entities.insert(
                    nid.clone(),
                    Arc::new(Entity::MepNode(MepNodeEntity {
                        id: nid.clone(),
                        name: format!("Riser @ {st_id}"),
                        parent: Some(sys_id.clone()),
                        meta: EntityMeta::default(),
                        position: [xy[0], xy[1], rel_z + z_off],
                        kind: if is_end {
                            MepNodeKind::RiserAnchor
                        } else {
                            MepNodeKind::Tee
                        },
                        storey_id: Some(st_id.clone()),
                        port_ref: None,
                        fitting_instance_id: None,
                    })),
                );
                node_ids.push(nid);
            }

            let mut first_seg_id = None;
            for (idx, pair) in node_ids.windows(2).enumerate() {
                let sid = allocate_id(&None, "mseg", &ctx.working, ctx.id_gen)?;
                ctx.working.entities.insert(
                    sid.clone(),
                    Arc::new(Entity::MepSegment(MepSegmentEntity {
                        id: sid.clone(),
                        name: format!("Riser #{}", idx + 1),
                        parent: Some(sys_id.clone()),
                        meta: EntityMeta::default(),
                        kind: *kind,
                        type_id: tid.clone(),
                        start_node_id: pair[0].clone(),
                        end_node_id: pair[1].clone(),
                        mid_point: None,
                        roll_rad: 0.0,
                        insulation_thickness: *insulation_thickness,
                        hosted_in_carrier_id: None,
                    })),
                );
                if first_seg_id.is_none() {
                    first_seg_id = Some(sid);
                }
            }
            Ok(first_seg_id)
        }

        Intent::PlaceInlineOnSegment {
            id,
            storey_id,
            segment_id,
            param_t,
            type_id,
            name,
            roll_rad,
            mirrored,
            material_override_id,
            scale,
            meta,
        } => {
            let resolved_seg_id = resolve_ref(segment_id, &ctx.ref_map)?;
            let Entity::MepSegment(seg) =
                get_entity_typed(&ctx.working, &resolved_seg_id, EntityType::MepSegment)?.clone()
            else {
                return Err(IntentError::EntityNotFound {
                    id: resolved_seg_id,
                });
            };
            let tid = resolve_ref(type_id, &ctx.ref_map)?;
            let fam_type_name = match get_entity_typed(&ctx.working, &tid, EntityType::FamilyType)?
            {
                Entity::FamilyType(ft) => ft.name.clone(),
                _ => "Inline".to_owned(),
            };
            let parent_id = match storey_id {
                Some(raw) => {
                    let sid = resolve_ref(raw, &ctx.ref_map)?;
                    get_entity_typed(&ctx.working, &sid, EntityType::Storey)?;
                    sid
                }
                None => {
                    let from_node = ctx.working.entities.get(&seg.start_node_id).and_then(|e| {
                        match e.as_ref() {
                            Entity::MepNode(n) => n.storey_id.clone(),
                            _ => None,
                        }
                    });
                    match from_node {
                        Some(sid) => sid,
                        None => root_site_id(&ctx.working)?,
                    }
                }
            };
            let mat_override =
                resolve_optional_material(&ctx.working, &ctx.ref_map, material_override_id)?;
            let new_id = allocate_id(id, "inst", &ctx.working, ctx.id_gen)?;
            let entity = Entity::FamilyInstance(FamilyInstanceEntity {
                id: new_id.clone(),
                name: name.clone().unwrap_or(fam_type_name),
                parent: Some(parent_id),
                meta: resolve_meta_opt(&ctx.ref_map, meta)?,
                type_id: tid,
                placement: HostPlacement::Inline {
                    segment_id: resolved_seg_id,
                    param_t: *param_t,
                    roll_rad: *roll_rad,
                },
                mirrored: *mirrored,
                material_override_id: mat_override,
                scale: *scale,
            });
            ctx.working
                .entities
                .insert(new_id.clone(), Arc::new(entity));
            Ok(Some(new_id))
        }

        Intent::CreateCovering {
            id,
            storey_id,
            type_id,
            name,
            kind,
            host_id,
            surface,
            meta,
        } => {
            let sid = resolve_ref(storey_id, &ctx.ref_map)?;
            get_entity_typed(&ctx.working, &sid, EntityType::Storey)?;
            let tid = resolve_ref(type_id, &ctx.ref_map)?;
            get_entity_typed(&ctx.working, &tid, EntityType::AssemblyType)?;
            let resolved_host = match host_id {
                Some(raw) => Some(resolve_ref(raw, &ctx.ref_map)?),
                None => None,
            };
            let resolved_surface = resolve_covering_surface(&ctx.working, &ctx.ref_map, surface)?;
            let new_id = allocate_id(id, "cov", &ctx.working, ctx.id_gen)?;
            let entity = Entity::Covering(CoveringEntity {
                id: new_id.clone(),
                name: name.clone(),
                parent: Some(sid),
                meta: resolve_meta_opt(&ctx.ref_map, meta)?,
                type_id: tid,
                kind: *kind,
                host_id: resolved_host,
                surface: resolved_surface,
            });
            ctx.working
                .entities
                .insert(new_id.clone(), Arc::new(entity));
            Ok(Some(new_id))
        }

        Intent::UpdateCovering {
            id,
            type_id,
            name,
            kind,
            host_id,
            surface,
            meta,
        } => {
            let resolved_id = resolve_ref(id, &ctx.ref_map)?;
            let Entity::Covering(existing) =
                get_entity_typed(&ctx.working, &resolved_id, EntityType::Covering)?
            else {
                return Err(IntentError::EntityNotFound { id: resolved_id });
            };
            let mut updated = existing.clone();
            if let Some(tid) = type_id {
                let r = resolve_ref(tid, &ctx.ref_map)?;
                get_entity_typed(&ctx.working, &r, EntityType::AssemblyType)?;
                updated.type_id = r;
            }
            if let Some(n) = name {
                updated.name = n.clone();
            }
            if let Some(k) = kind {
                updated.kind = *k;
            }
            if let Some(h_opt) = host_id {
                updated.host_id = match h_opt {
                    Some(raw) => Some(resolve_ref(raw, &ctx.ref_map)?),
                    None => None,
                };
            }
            if let Some(s) = surface {
                updated.surface = resolve_covering_surface(&ctx.working, &ctx.ref_map, s)?;
            }
            if let Some(m) = meta {
                updated.meta = resolve_meta(&ctx.ref_map, m)?;
            }
            ctx.working
                .entities
                .insert(resolved_id, Arc::new(Entity::Covering(updated)));
            Ok(None)
        }

        Intent::CreateReinforcement {
            id,
            host_id,
            name,
            material_id,
            diameter,
            grade,
            spec,
            meta,
        } => {
            let hid = resolve_ref(host_id, &ctx.ref_map)?;
            let host = ctx
                .working
                .entities
                .get(&hid)
                .map(Arc::as_ref)
                .ok_or_else(|| IntentError::EntityNotFound { id: hid.clone() })?;
            if !matches!(
                host,
                Entity::Wall(_)
                    | Entity::Slab(_)
                    | Entity::Column(_)
                    | Entity::Member(_)
                    | Entity::Footing(_)
            ) {
                return Err(IntentError::WrongEntityType {
                    id: hid,
                    expected: EntityType::Column,
                    actual: host.entity_type(),
                });
            }
            let mid = resolve_ref(material_id, &ctx.ref_map)?;
            get_entity_typed(&ctx.working, &mid, EntityType::Material)?;
            let norm_spec = normalize_rebar_spec(spec);
            let new_id = allocate_id(id, "rebar", &ctx.working, ctx.id_gen)?;
            let entity = Entity::Reinforcement(ReinforcementEntity {
                id: new_id.clone(),
                name: name.clone().unwrap_or_else(|| format!("Rebar {grade}")),
                parent: Some(hid),
                meta: resolve_meta_opt(&ctx.ref_map, meta)?,
                material_id: mid,
                diameter: *diameter,
                grade: grade.clone(),
                spec: norm_spec,
            });
            ctx.working
                .entities
                .insert(new_id.clone(), Arc::new(entity));
            Ok(Some(new_id))
        }

        Intent::UpdateReinforcement {
            id,
            name,
            material_id,
            diameter,
            grade,
            spec,
            meta,
        } => {
            let resolved_id = resolve_ref(id, &ctx.ref_map)?;
            let Entity::Reinforcement(existing) =
                get_entity_typed(&ctx.working, &resolved_id, EntityType::Reinforcement)?
            else {
                return Err(IntentError::EntityNotFound { id: resolved_id });
            };
            let mut updated = existing.clone();
            if let Some(n) = name {
                updated.name = n.clone();
            }
            if let Some(mid) = material_id {
                let r = resolve_ref(mid, &ctx.ref_map)?;
                get_entity_typed(&ctx.working, &r, EntityType::Material)?;
                updated.material_id = r;
            }
            if let Some(d) = diameter {
                updated.diameter = *d;
            }
            if let Some(g) = grade {
                updated.grade = g.clone();
            }
            if let Some(s) = spec {
                updated.spec = normalize_rebar_spec(s);
            }
            if let Some(m) = meta {
                updated.meta = resolve_meta(&ctx.ref_map, m)?;
            }
            ctx.working
                .entities
                .insert(resolved_id, Arc::new(Entity::Reinforcement(updated)));
            Ok(None)
        }

        Intent::CreateGroup {
            id,
            parent_id,
            name,
            kind,
            member_ids,
            template_key,
            meta,
        } => {
            let pid = resolve_group_or_mass_parent(&ctx.working, &ctx.ref_map, parent_id)?;
            let mut resolved_members = Vec::with_capacity(member_ids.len());
            for raw in member_ids {
                let mid = resolve_ref(raw, &ctx.ref_map)?;
                if !ctx.working.entities.contains_key(&mid) {
                    return Err(IntentError::EntityNotFound { id: mid });
                }
                resolved_members.push(mid);
            }
            let new_id = allocate_id(id, "grp", &ctx.working, ctx.id_gen)?;
            let entity = Entity::Group(GroupEntity {
                id: new_id.clone(),
                name: name.clone(),
                parent: Some(pid),
                meta: resolve_meta_opt(&ctx.ref_map, meta)?,
                kind: *kind,
                member_ids: resolved_members,
                template_key: template_key.clone(),
            });
            ctx.working
                .entities
                .insert(new_id.clone(), Arc::new(entity));
            Ok(Some(new_id))
        }

        Intent::UpdateGroup {
            id,
            name,
            kind,
            member_ids,
            template_key,
            meta,
        } => {
            let resolved_id = resolve_ref(id, &ctx.ref_map)?;
            let Entity::Group(existing) =
                get_entity_typed(&ctx.working, &resolved_id, EntityType::Group)?
            else {
                return Err(IntentError::EntityNotFound { id: resolved_id });
            };
            let mut updated = existing.clone();
            if let Some(n) = name {
                updated.name = n.clone();
            }
            if let Some(k) = kind {
                updated.kind = *k;
            }
            if let Some(mids) = member_ids {
                let mut resolved_members = Vec::with_capacity(mids.len());
                for raw in mids {
                    let mid = resolve_ref(raw, &ctx.ref_map)?;
                    if !ctx.working.entities.contains_key(&mid) {
                        return Err(IntentError::EntityNotFound { id: mid });
                    }
                    resolved_members.push(mid);
                }
                updated.member_ids = resolved_members;
            }
            if let Some(tk) = template_key {
                updated.template_key = tk.clone();
            }
            if let Some(m) = meta {
                updated.meta = resolve_meta(&ctx.ref_map, m)?;
            }
            ctx.working
                .entities
                .insert(resolved_id, Arc::new(Entity::Group(updated)));
            Ok(None)
        }

        Intent::CreateTerrain {
            id,
            parent_id,
            name,
            type_id,
            surface,
            base_thickness,
            excavations,
            meta,
        } => {
            let pid = match parent_id {
                Some(raw) => {
                    let r = resolve_ref(raw, &ctx.ref_map)?;
                    get_entity_typed(&ctx.working, &r, EntityType::Site)?;
                    r
                }
                None => root_site_id(&ctx.working)?,
            };
            let resolved_tid = match type_id {
                Some(raw) => {
                    let r = resolve_ref(raw, &ctx.ref_map)?;
                    get_entity_typed(&ctx.working, &r, EntityType::AssemblyType)?;
                    Some(r)
                }
                None => None,
            };
            let norm_surface = HeightField {
                boundary: normalize_region2(surface.boundary.clone()),
                points: surface.points.clone(),
                breaklines: surface.breaklines.clone(),
            };
            let norm_exc: Vec<Excavation> = excavations
                .iter()
                .map(|e| Excavation {
                    geometry: normalize_region2(e.geometry.clone()),
                    bottom_elevation: e.bottom_elevation,
                })
                .collect();
            let new_id = allocate_id(id, "terr", &ctx.working, ctx.id_gen)?;
            let entity = Entity::Terrain(TerrainEntity {
                id: new_id.clone(),
                name: name.clone(),
                parent: Some(pid),
                meta: resolve_meta_opt(&ctx.ref_map, meta)?,
                type_id: resolved_tid,
                surface: norm_surface,
                base_thickness: *base_thickness,
                excavations: norm_exc,
            });
            ctx.working
                .entities
                .insert(new_id.clone(), Arc::new(entity));
            Ok(Some(new_id))
        }

        Intent::UpdateTerrain {
            id,
            name,
            type_id,
            surface,
            base_thickness,
            excavations,
            meta,
        } => {
            let resolved_id = resolve_ref(id, &ctx.ref_map)?;
            let Entity::Terrain(existing) =
                get_entity_typed(&ctx.working, &resolved_id, EntityType::Terrain)?
            else {
                return Err(IntentError::EntityNotFound { id: resolved_id });
            };
            let mut updated = existing.clone();
            if let Some(n) = name {
                updated.name = n.clone();
            }
            if let Some(tid_opt) = type_id {
                updated.type_id = match tid_opt {
                    Some(raw) => {
                        let r = resolve_ref(raw, &ctx.ref_map)?;
                        get_entity_typed(&ctx.working, &r, EntityType::AssemblyType)?;
                        Some(r)
                    }
                    None => None,
                };
            }
            if let Some(s) = surface {
                updated.surface = HeightField {
                    boundary: normalize_region2(s.boundary.clone()),
                    points: s.points.clone(),
                    breaklines: s.breaklines.clone(),
                };
            }
            if let Some(bt) = base_thickness {
                updated.base_thickness = *bt;
            }
            if let Some(excs) = excavations {
                updated.excavations = excs
                    .iter()
                    .map(|e| Excavation {
                        geometry: normalize_region2(e.geometry.clone()),
                        bottom_elevation: e.bottom_elevation,
                    })
                    .collect();
            }
            if let Some(m) = meta {
                updated.meta = resolve_meta(&ctx.ref_map, m)?;
            }
            ctx.working
                .entities
                .insert(resolved_id, Arc::new(Entity::Terrain(updated)));
            Ok(None)
        }

        Intent::CreateSiteElement {
            id,
            parent_id,
            name,
            kind,
            type_id,
            geometry,
            elevation_offset,
            drape_on_terrain,
            meta,
        } => {
            let pid = match parent_id {
                Some(raw) => {
                    let r = resolve_ref(raw, &ctx.ref_map)?;
                    get_entity_typed(&ctx.working, &r, EntityType::Site)?;
                    r
                }
                None => root_site_id(&ctx.working)?,
            };
            let resolved_tid = match type_id {
                Some(raw) => {
                    let r = resolve_ref(raw, &ctx.ref_map)?;
                    get_entity_typed(&ctx.working, &r, EntityType::AssemblyType)?;
                    Some(r)
                }
                None => None,
            };
            let new_id = allocate_id(id, "sitelem", &ctx.working, ctx.id_gen)?;
            let entity = Entity::SiteElement(SiteElementEntity {
                id: new_id.clone(),
                name: name.clone(),
                parent: Some(pid),
                meta: resolve_meta_opt(&ctx.ref_map, meta)?,
                kind: *kind,
                type_id: resolved_tid,
                geometry: normalize_site_geometry(geometry),
                elevation_offset: *elevation_offset,
                drape_on_terrain: *drape_on_terrain,
            });
            ctx.working
                .entities
                .insert(new_id.clone(), Arc::new(entity));
            Ok(Some(new_id))
        }

        Intent::UpdateSiteElement {
            id,
            name,
            kind,
            type_id,
            geometry,
            elevation_offset,
            drape_on_terrain,
            meta,
        } => {
            let resolved_id = resolve_ref(id, &ctx.ref_map)?;
            let Entity::SiteElement(existing) =
                get_entity_typed(&ctx.working, &resolved_id, EntityType::SiteElement)?
            else {
                return Err(IntentError::EntityNotFound { id: resolved_id });
            };
            let mut updated = existing.clone();
            if let Some(n) = name {
                updated.name = n.clone();
            }
            if let Some(k) = kind {
                updated.kind = *k;
            }
            if let Some(tid_opt) = type_id {
                updated.type_id = match tid_opt {
                    Some(raw) => {
                        let r = resolve_ref(raw, &ctx.ref_map)?;
                        get_entity_typed(&ctx.working, &r, EntityType::AssemblyType)?;
                        Some(r)
                    }
                    None => None,
                };
            }
            if let Some(g) = geometry {
                updated.geometry = normalize_site_geometry(g);
            }
            if let Some(eo) = elevation_offset {
                updated.elevation_offset = *eo;
            }
            if let Some(dr) = drape_on_terrain {
                updated.drape_on_terrain = *dr;
            }
            if let Some(m) = meta {
                updated.meta = resolve_meta(&ctx.ref_map, m)?;
            }
            ctx.working
                .entities
                .insert(resolved_id, Arc::new(Entity::SiteElement(updated)));
            Ok(None)
        }

        Intent::CreateMass {
            id,
            parent_id,
            name,
            operation,
            usage,
            form,
            nominal_depth,
            meta,
        } => {
            let pid = resolve_group_or_mass_parent(&ctx.working, &ctx.ref_map, parent_id)?;
            let norm_form = normalize_mass_form(&ctx.working, &ctx.ref_map, form)?;
            let new_id = allocate_id(id, "mass", &ctx.working, ctx.id_gen)?;
            let entity = Entity::Mass(MassEntity {
                id: new_id.clone(),
                name: name.clone(),
                parent: Some(pid),
                meta: resolve_meta_opt(&ctx.ref_map, meta)?,
                operation: *operation,
                usage: *usage,
                form: norm_form,
                nominal_depth: *nominal_depth,
            });
            ctx.working
                .entities
                .insert(new_id.clone(), Arc::new(entity));
            Ok(Some(new_id))
        }

        Intent::UpdateMass {
            id,
            name,
            operation,
            usage,
            form,
            nominal_depth,
            meta,
        } => {
            let resolved_id = resolve_ref(id, &ctx.ref_map)?;
            let Entity::Mass(existing) =
                get_entity_typed(&ctx.working, &resolved_id, EntityType::Mass)?
            else {
                return Err(IntentError::EntityNotFound { id: resolved_id });
            };
            let mut updated = existing.clone();
            if let Some(n) = name {
                updated.name = n.clone();
            }
            if let Some(op) = operation {
                updated.operation = *op;
            }
            if let Some(u) = usage {
                updated.usage = *u;
            }
            if let Some(f) = form {
                updated.form = normalize_mass_form(&ctx.working, &ctx.ref_map, f)?;
            }
            if let Some(nd) = nominal_depth {
                updated.nominal_depth = *nd;
            }
            if let Some(m) = meta {
                updated.meta = resolve_meta(&ctx.ref_map, m)?;
            }
            ctx.working
                .entities
                .insert(resolved_id, Arc::new(Entity::Mass(updated)));
            Ok(None)
        }

        Intent::CreatePhase {
            id,
            parent_id,
            name,
            order,
            kind,
            meta,
        } => {
            let pid = match parent_id {
                Some(raw) => {
                    let r = resolve_ref(raw, &ctx.ref_map)?;
                    get_entity_typed(&ctx.working, &r, EntityType::Site)?;
                    r
                }
                None => root_site_id(&ctx.working)?,
            };
            let new_id = allocate_id(id, "phase", &ctx.working, ctx.id_gen)?;
            let entity = Entity::Phase(PhaseEntity {
                id: new_id.clone(),
                name: name.clone(),
                parent: Some(pid),
                meta: resolve_meta_opt(&ctx.ref_map, meta)?,
                order: *order,
                kind: *kind,
            });
            ctx.working
                .entities
                .insert(new_id.clone(), Arc::new(entity));
            Ok(Some(new_id))
        }

        Intent::UpdatePhase {
            id,
            name,
            order,
            kind,
            meta,
        } => {
            let resolved_id = resolve_ref(id, &ctx.ref_map)?;
            let Entity::Phase(existing) =
                get_entity_typed(&ctx.working, &resolved_id, EntityType::Phase)?
            else {
                return Err(IntentError::EntityNotFound { id: resolved_id });
            };
            let mut updated = existing.clone();
            if let Some(n) = name {
                updated.name = n.clone();
            }
            if let Some(o) = order {
                updated.order = *o;
            }
            if let Some(k) = kind {
                updated.kind = *k;
            }
            if let Some(m) = meta {
                updated.meta = resolve_meta(&ctx.ref_map, m)?;
            }
            ctx.working
                .entities
                .insert(resolved_id, Arc::new(Entity::Phase(updated)));
            Ok(None)
        }

        Intent::CreateModelLink {
            id,
            parent_id,
            name,
            uri,
            discipline,
            placement,
            read_only,
            pinned_revision,
            meta,
        } => {
            let pid = match parent_id {
                Some(raw) => {
                    let r = resolve_ref(raw, &ctx.ref_map)?;
                    let p = ctx
                        .working
                        .entities
                        .get(&r)
                        .map(Arc::as_ref)
                        .ok_or_else(|| IntentError::EntityNotFound { id: r.clone() })?;
                    if !matches!(p, Entity::Site(_) | Entity::Building(_)) {
                        return Err(IntentError::WrongEntityType {
                            id: r,
                            expected: EntityType::Site,
                            actual: p.entity_type(),
                        });
                    }
                    r
                }
                None => root_site_id(&ctx.working)?,
            };
            let new_id = allocate_id(id, "link", &ctx.working, ctx.id_gen)?;
            let entity = Entity::ModelLink(ModelLinkEntity {
                id: new_id.clone(),
                name: name.clone(),
                parent: Some(pid),
                meta: resolve_meta_opt(&ctx.ref_map, meta)?,
                uri: uri.clone(),
                discipline: *discipline,
                placement: Placement3 {
                    position: placement.position,
                    rotation: normalize_quat(placement.rotation)?,
                },
                read_only: *read_only,
                pinned_revision: *pinned_revision,
            });
            ctx.working
                .entities
                .insert(new_id.clone(), Arc::new(entity));
            Ok(Some(new_id))
        }

        Intent::UpdateModelLink {
            id,
            name,
            uri,
            discipline,
            placement,
            read_only,
            pinned_revision,
            meta,
        } => {
            let resolved_id = resolve_ref(id, &ctx.ref_map)?;
            let Entity::ModelLink(existing) =
                get_entity_typed(&ctx.working, &resolved_id, EntityType::ModelLink)?
            else {
                return Err(IntentError::EntityNotFound { id: resolved_id });
            };
            let mut updated = existing.clone();
            if let Some(n) = name {
                updated.name = n.clone();
            }
            if let Some(u) = uri {
                updated.uri = u.clone();
            }
            if let Some(d) = discipline {
                updated.discipline = *d;
            }
            if let Some(p) = placement {
                updated.placement = Placement3 {
                    position: p.position,
                    rotation: normalize_quat(p.rotation)?,
                };
            }
            if let Some(ro) = read_only {
                updated.read_only = *ro;
            }
            if let Some(pr) = pinned_revision {
                updated.pinned_revision = *pr;
            }
            if let Some(m) = meta {
                updated.meta = resolve_meta(&ctx.ref_map, m)?;
            }
            ctx.working
                .entities
                .insert(resolved_id, Arc::new(Entity::ModelLink(updated)));
            Ok(None)
        }

        Intent::SyncGroupFromTemplate {
            source_group_id,
            target_parent_id,
            offset,
            rotation_z,
            target_name,
            template_key,
        } => {
            let src_grp_id = resolve_ref(source_group_id, &ctx.ref_map)?;
            let Entity::Group(src_grp) =
                get_entity_typed(&ctx.working, &src_grp_id, EntityType::Group)?.clone()
            else {
                return Err(IntentError::EntityNotFound { id: src_grp_id });
            };
            let tgt_parent_id = resolve_group_or_mass_parent(
                &ctx.working,
                &ctx.ref_map,
                &Some(target_parent_id.clone()),
            )?;

            let mut to_clone = BTreeSet::new();
            {
                let index = ModelIndex::build(&ctx.working);
                for mid in &src_grp.member_ids {
                    for sub_id in index.subtree_ids(mid) {
                        to_clone.insert(sub_id);
                    }
                }
            }

            let mut old_to_new: BTreeMap<EntityId, EntityId> = BTreeMap::new();
            for old_id in &to_clone {
                let prefix = entity_id_prefix(
                    ctx.working
                        .entities
                        .get(old_id)
                        .map(Arc::as_ref)
                        .ok_or_else(|| IntentError::EntityNotFound { id: old_id.clone() })?,
                );
                let new_mid = allocate_id(&None, prefix, &ctx.working, ctx.id_gen)?;
                old_to_new.insert(old_id.clone(), new_mid);
            }

            for old_id in &to_clone {
                let orig = ctx
                    .working
                    .entities
                    .get(old_id)
                    .map(Arc::as_ref)
                    .ok_or_else(|| IntentError::EntityNotFound { id: old_id.clone() })?
                    .clone();
                let new_id = old_to_new[old_id].clone();
                let cloned = clone_entity_for_group(
                    orig,
                    new_id.clone(),
                    &tgt_parent_id,
                    &old_to_new,
                    *offset,
                    *rotation_z,
                );
                ctx.working.entities.insert(new_id, Arc::new(cloned));
            }

            let new_members: Vec<EntityId> = src_grp
                .member_ids
                .iter()
                .filter_map(|m| old_to_new.get(m).cloned())
                .collect();
            let new_grp_id = allocate_id(&None, "grp", &ctx.working, ctx.id_gen)?;
            let new_grp = Entity::Group(GroupEntity {
                id: new_grp_id.clone(),
                name: target_name
                    .clone()
                    .unwrap_or_else(|| format!("{} (Copy)", src_grp.name)),
                parent: Some(tgt_parent_id),
                meta: src_grp.meta.clone(),
                kind: src_grp.kind,
                member_ids: new_members,
                template_key: template_key.clone().or(src_grp.template_key),
            });
            ctx.working
                .entities
                .insert(new_grp_id.clone(), Arc::new(new_grp));
            Ok(Some(new_grp_id))
        }

        Intent::AddTerrainPoints {
            terrain_id,
            points,
            breaklines,
        } => {
            let tid = resolve_ref(terrain_id, &ctx.ref_map)?;
            let Entity::Terrain(existing) =
                get_entity_typed(&ctx.working, &tid, EntityType::Terrain)?
            else {
                return Err(IntentError::EntityNotFound { id: tid });
            };
            let mut updated = existing.clone();
            updated.surface.points.extend(points.iter().copied());
            updated
                .surface
                .breaklines
                .extend(breaklines.iter().copied());
            ctx.working
                .entities
                .insert(tid, Arc::new(Entity::Terrain(updated)));
            Ok(None)
        }

        Intent::ExcavateTerrain {
            terrain_id,
            geometry,
            bottom_elevation,
        } => {
            let tid = resolve_ref(terrain_id, &ctx.ref_map)?;
            let Entity::Terrain(existing) =
                get_entity_typed(&ctx.working, &tid, EntityType::Terrain)?
            else {
                return Err(IntentError::EntityNotFound { id: tid });
            };
            let mut updated = existing.clone();
            updated.excavations.push(Excavation {
                geometry: normalize_region2(geometry.clone()),
                bottom_elevation: *bottom_elevation,
            });
            ctx.working
                .entities
                .insert(tid, Arc::new(Entity::Terrain(updated)));
            Ok(None)
        }

        Intent::MoveEntity {
            entity_id,
            delta,
            stretch_connected,
        } => {
            if !delta.iter().all(|v| v.is_finite()) {
                return Err(IntentError::InvalidInput {
                    message: "moveEntity delta must have finite coordinates".into(),
                });
            }
            let resolved_id = resolve_ref(entity_id, &ctx.ref_map)?;
            let existing = ctx
                .working
                .entities
                .get(&resolved_id)
                .map(|a| a.as_ref().clone())
                .ok_or_else(|| IntentError::EntityNotFound {
                    id: resolved_id.clone(),
                })?;

            let delta = *delta;
            let mut connected_walls: Vec<WallEntity> = Vec::new();
            let updated = match existing {
                Entity::Wall(mut w) => {
                    let orig_start = w.curve.start();
                    let orig_end = w.curve.end();
                    let parent_id = w.parent.clone();
                    w.curve = xform_curve2(&w.curve, delta, 0.0);
                    w.base_offset += delta[2];

                    if *stretch_connected && parent_id.is_some() {
                        const CONNECT_TOL_M: f64 = 1e-3;
                        for (sid, sent) in &ctx.working.entities {
                            if sid == &resolved_id {
                                continue;
                            }
                            if let Entity::Wall(sib) = sent.as_ref() {
                                if sib.parent != parent_id {
                                    continue;
                                }
                                let s0 = sib.curve.start();
                                let e0 = sib.curve.end();
                                let move_start = dist2(s0, orig_start) <= CONNECT_TOL_M
                                    || dist2(s0, orig_end) <= CONNECT_TOL_M;
                                let move_end = dist2(e0, orig_start) <= CONNECT_TOL_M
                                    || dist2(e0, orig_end) <= CONNECT_TOL_M;
                                if move_start || move_end {
                                    let new_start = if move_start {
                                        [s0[0] + delta[0], s0[1] + delta[1]]
                                    } else {
                                        s0
                                    };
                                    let new_end = if move_end {
                                        [e0[0] + delta[0], e0[1] + delta[1]]
                                    } else {
                                        e0
                                    };
                                    let mut updated_sib = sib.clone();
                                    updated_sib.curve = match sib.curve {
                                        Curve2::Line { .. } => Curve2::Line {
                                            start: new_start,
                                            end: new_end,
                                        },
                                        Curve2::Arc { bulge, .. } => Curve2::Arc {
                                            start: new_start,
                                            end: new_end,
                                            bulge,
                                        },
                                    };
                                    connected_walls.push(updated_sib);
                                }
                            }
                        }
                    }
                    Entity::Wall(w)
                }
                Entity::CurtainWall(mut cw) => {
                    cw.curve = xform_curve2(&cw.curve, delta, 0.0);
                    cw.base_offset += delta[2];
                    Entity::CurtainWall(cw)
                }
                Entity::Column(mut c) => {
                    c.base = xform_pt2(c.base, delta, 0.0);
                    c.base_offset += delta[2];
                    Entity::Column(c)
                }
                Entity::Member(mut m) => {
                    m.curve = xform_curve3(&m.curve, delta, 0.0);
                    Entity::Member(m)
                }
                Entity::Slab(mut s) => {
                    s.geometry = xform_region2(&s.geometry, delta, 0.0);
                    s.elevation_offset += delta[2];
                    if let Some(slope) = &mut s.slope {
                        slope.origin = xform_pt2(slope.origin, delta, 0.0);
                    }
                    Entity::Slab(s)
                }
                Entity::Space(mut sp) => {
                    sp.geometry = xform_region2(&sp.geometry, delta, 0.0);
                    sp.base_offset += delta[2];
                    Entity::Space(sp)
                }
                Entity::Roof(mut r) => {
                    r.elevation_offset += delta[2];
                    r.form = match r.form {
                        RoofForm::Footprint {
                            geometry,
                            default_slope_rad,
                            default_overhang,
                            edge_overrides,
                        } => RoofForm::Footprint {
                            geometry: xform_region2(&geometry, delta, 0.0),
                            default_slope_rad,
                            default_overhang,
                            edge_overrides,
                        },
                        RoofForm::Facets { mut planes } => {
                            for facet in &mut planes {
                                for v in &mut facet.vertices {
                                    *v = xform_pt3(*v, delta, 0.0);
                                }
                            }
                            RoofForm::Facets { planes }
                        }
                        RoofForm::Freeform { shape } => RoofForm::Freeform {
                            shape: shift_shape_asset_xy(shape, delta),
                        },
                    };
                    Entity::Roof(r)
                }
                Entity::Stair(mut st) => {
                    st.base_offset += delta[2];
                    for part in &mut st.parts {
                        match part {
                            StairPart::Flight {
                                path,
                                start_z,
                                end_z,
                                ..
                            } => {
                                *path = xform_curve2(path, delta, 0.0);
                                *start_z += delta[2];
                                *end_z += delta[2];
                            }
                            StairPart::Landing {
                                geometry,
                                elevation_z,
                                ..
                            } => {
                                *geometry = xform_region2(geometry, delta, 0.0);
                                *elevation_z += delta[2];
                            }
                        }
                    }
                    Entity::Stair(st)
                }
                Entity::Ramp(mut rp) => {
                    rp.base_offset += delta[2];
                    for part in &mut rp.parts {
                        match part {
                            RampPart::Run {
                                path,
                                start_z,
                                end_z,
                                ..
                            } => {
                                *path = xform_curve2(path, delta, 0.0);
                                *start_z += delta[2];
                                *end_z += delta[2];
                            }
                            RampPart::Landing {
                                geometry,
                                elevation_z,
                            } => {
                                *geometry = xform_region2(geometry, delta, 0.0);
                                *elevation_z += delta[2];
                            }
                        }
                    }
                    Entity::Ramp(rp)
                }
                Entity::Railing(mut rl) => match rl.source {
                    RailingSource::Path { mut curves } => {
                        for c in &mut curves {
                            *c = xform_curve3(c, delta, 0.0);
                        }
                        rl.source = RailingSource::Path { curves };
                        Entity::Railing(rl)
                    }
                    RailingSource::Hosted { .. } => {
                        return Err(IntentError::InvalidInput {
                            message: "cannot move hosted Railing directly; move its host instead"
                                .into(),
                        });
                    }
                },
                Entity::Shaft(mut sh) => {
                    sh.geometry = xform_region2(&sh.geometry, delta, 0.0);
                    sh.base_offset += delta[2];
                    sh.top_offset += delta[2];
                    Entity::Shaft(sh)
                }
                Entity::Footing(mut ft) => {
                    ft.elevation_offset += delta[2];
                    ft.geometry = match ft.geometry {
                        FootingGeometry::Point {
                            at,
                            rotation_z,
                            depth,
                        } => FootingGeometry::Point {
                            at: xform_pt2(at, delta, 0.0),
                            rotation_z,
                            depth,
                        },
                        FootingGeometry::Strip { curve, depth } => FootingGeometry::Strip {
                            curve: xform_curve2(&curve, delta, 0.0),
                            depth,
                        },
                        FootingGeometry::Polygon { region } => FootingGeometry::Polygon {
                            region: xform_region2(&region, delta, 0.0),
                        },
                    };
                    Entity::Footing(ft)
                }
                Entity::Mass(mut ms) => {
                    ms.form = match ms.form {
                        MassForm::Extruded {
                            base,
                            base_offset,
                            height,
                        } => MassForm::Extruded {
                            base: xform_region2(&base, delta, 0.0),
                            base_offset: base_offset + delta[2],
                            height,
                        },
                        MassForm::Lofted {
                            base,
                            top,
                            base_offset,
                            height,
                        } => MassForm::Lofted {
                            base: xform_poly2(&base, delta, 0.0),
                            top: xform_poly2(&top, delta, 0.0),
                            base_offset: base_offset + delta[2],
                            height,
                        },
                        MassForm::Freeform {
                            shape,
                            mut placement,
                        } => {
                            placement.position = xform_pt3(placement.position, delta, 0.0);
                            MassForm::Freeform { shape, placement }
                        }
                    };
                    Entity::Mass(ms)
                }
                Entity::FamilyInstance(mut fi) => match fi.placement {
                    HostPlacement::Free { mut placement } => {
                        placement.position = xform_pt3(placement.position, delta, 0.0);
                        fi.placement = HostPlacement::Free { placement };
                        Entity::FamilyInstance(fi)
                    }
                    _ => {
                        return Err(IntentError::InvalidInput {
                            message: "moveEntity only supports FamilyInstance with Free placement"
                                .into(),
                        });
                    }
                },
                Entity::MepNode(mut node) => {
                    node.position = xform_pt3(node.position, delta, 0.0);
                    Entity::MepNode(node)
                }
                Entity::Section(mut sec) => {
                    sec.placement.position = xform_pt3(sec.placement.position, delta, 0.0);
                    Entity::Section(sec)
                }
                Entity::Building(mut bldg) => {
                    bldg.placement.position = xform_pt3(bldg.placement.position, delta, 0.0);
                    Entity::Building(bldg)
                }
                other => {
                    return Err(IntentError::InvalidInput {
                        message: format!(
                            "moveEntity does not support entity type {:?}",
                            other.entity_type()
                        ),
                    });
                }
            };

            let follow_ports = *stretch_connected && matches!(updated, Entity::FamilyInstance(_));
            ctx.working
                .entities
                .insert(resolved_id.clone(), Arc::new(updated));
            if follow_ports {
                move_bound_nodes(&mut ctx.working, &resolved_id)?;
            }
            for sib in connected_walls {
                ctx.working
                    .entities
                    .insert(sib.id.clone(), Arc::new(Entity::Wall(sib)));
            }
            Ok(None)
        }

        Intent::PushPullEntity {
            entity_id,
            delta_height,
        } => {
            if !delta_height.is_finite() {
                return Err(IntentError::InvalidInput {
                    message: "pushPullEntity deltaHeight must be finite".into(),
                });
            }
            let resolved_id = resolve_ref(entity_id, &ctx.ref_map)?;
            let existing = ctx
                .working
                .entities
                .get(&resolved_id)
                .map(|a| a.as_ref().clone())
                .ok_or_else(|| IntentError::EntityNotFound {
                    id: resolved_id.clone(),
                })?;

            let delta_h = *delta_height;
            let updated = match existing {
                Entity::Wall(mut w) => {
                    adjust_vertical_span(&mut w.span, delta_h);
                    Entity::Wall(w)
                }
                Entity::CurtainWall(mut cw) => {
                    adjust_vertical_span(&mut cw.span, delta_h);
                    Entity::CurtainWall(cw)
                }
                Entity::Column(mut c) => {
                    adjust_vertical_span(&mut c.span, delta_h);
                    Entity::Column(c)
                }
                Entity::Stair(mut st) => {
                    adjust_vertical_span(&mut st.span, delta_h);
                    Entity::Stair(st)
                }
                Entity::Space(mut sp) => {
                    sp.height += delta_h;
                    Entity::Space(sp)
                }
                Entity::Mass(mut ms) => {
                    match &mut ms.form {
                        MassForm::Extruded { height, .. } | MassForm::Lofted { height, .. } => {
                            *height += delta_h;
                        }
                        MassForm::Freeform { .. } => {
                            return Err(IntentError::InvalidInput {
                                message: "pushPullEntity does not support Freeform Mass".into(),
                            });
                        }
                    }
                    Entity::Mass(ms)
                }
                Entity::Slab(mut sl) => {
                    sl.elevation_offset += delta_h;
                    Entity::Slab(sl)
                }
                Entity::Roof(mut rf) => {
                    rf.elevation_offset += delta_h;
                    Entity::Roof(rf)
                }
                other => {
                    return Err(IntentError::InvalidInput {
                        message: format!(
                            "pushPullEntity does not support entity type {:?}",
                            other.entity_type()
                        ),
                    });
                }
            };

            ctx.working.entities.insert(resolved_id, Arc::new(updated));
            Ok(None)
        }

        Intent::DeleteEntity { id, cascade } => {
            let resolved_id = resolve_ref(id, &ctx.ref_map)?;
            let target = ctx
                .working
                .entities
                .get(&resolved_id)
                .map(Arc::as_ref)
                .ok_or_else(|| IntentError::EntityNotFound {
                    id: resolved_id.clone(),
                })?;

            if ctx.working.roots.iter().any(|r| r == &resolved_id)
                || target.entity_type() == EntityType::Site
            {
                return Err(IntentError::CannotDeleteRoot { id: resolved_id });
            }

            let to_delete = {
                let index = ModelIndex::build(&ctx.working);
                let to_delete = if *cascade {
                    index.subtree_ids(&resolved_id)
                } else {
                    let children = index.children_of(&resolved_id);
                    if !children.is_empty() {
                        return Err(IntentError::HasChildren {
                            id: resolved_id,
                            child_count: children.len(),
                        });
                    }
                    vec![resolved_id.clone()]
                };

                let delete_set: BTreeSet<&str> = to_delete.iter().map(String::as_str).collect();
                for del_id in &to_delete {
                    if let Some(ent) = index.get(del_id) {
                        let mut refs: Vec<EntityId> = match ent.entity_type() {
                            EntityType::Material => index
                                .types_using_material(del_id)
                                .iter()
                                .filter(|e| !delete_set.contains(e.id()))
                                .map(|e| e.id().to_owned())
                                .collect(),
                            EntityType::AssemblyType
                            | EntityType::ProfileType
                            | EntityType::OpeningType
                            | EntityType::CurtainWallType
                            | EntityType::StairType
                            | EntityType::FamilyType => {
                                let mut out: Vec<EntityId> = index
                                    .instances_of_type_id(del_id)
                                    .iter()
                                    .filter(|e| !delete_set.contains(e.id()))
                                    .map(|e| e.id().to_owned())
                                    .collect();
                                for cw_ent in index.entities_of_type(EntityType::CurtainWall) {
                                    if delete_set.contains(cw_ent.id()) {
                                        continue;
                                    }
                                    if let Entity::CurtainWall(cw) = cw_ent {
                                        let used_in_ov =
                                            cw.overrides.panel_overrides.iter().any(|po| match &po
                                                .replacement
                                            {
                                                CurtainPanelReplacement::Assembly {
                                                    assembly_id,
                                                } => assembly_id == del_id,
                                                CurtainPanelReplacement::Opening {
                                                    opening_type_id,
                                                } => opening_type_id == del_id,
                                                CurtainPanelReplacement::Empty => false,
                                            });
                                        if used_in_ov && !out.contains(&cw.id) {
                                            out.push(cw.id.clone());
                                        }
                                    }
                                }
                                out
                            }
                            EntityType::Storey => {
                                let mut out: Vec<EntityId> = index
                                    .spans_bound_to(del_id)
                                    .iter()
                                    .filter(|e| !delete_set.contains(e.id()))
                                    .map(|e| e.id().to_owned())
                                    .collect();
                                for shaft_ent in index.entities_of_type(EntityType::Shaft) {
                                    if delete_set.contains(shaft_ent.id()) {
                                        continue;
                                    }
                                    if let Entity::Shaft(sh) = shaft_ent {
                                        if (sh.base_storey_id == *del_id
                                            || sh.top_storey_id == *del_id)
                                            && !out.contains(&sh.id)
                                        {
                                            out.push(sh.id.clone());
                                        }
                                    }
                                }
                                out
                            }
                            EntityType::Space => index
                                .zones_of_space(del_id)
                                .iter()
                                .filter(|e| !delete_set.contains(e.id()))
                                .map(|e| e.id().to_owned())
                                .collect(),
                            EntityType::Wall => index
                                .instances_hosted_on(del_id)
                                .iter()
                                .filter(|e| !delete_set.contains(e.id()))
                                .map(|e| e.id().to_owned())
                                .collect(),
                            EntityType::Roof => index
                                .instances_hosted_on(del_id)
                                .iter()
                                .filter(|e| !delete_set.contains(e.id()))
                                .map(|e| e.id().to_owned())
                                .collect(),
                            EntityType::Stair | EntityType::Ramp | EntityType::Slab => {
                                let mut out: Vec<EntityId> = index
                                    .railings_hosted_on(del_id)
                                    .iter()
                                    .filter(|e| !delete_set.contains(e.id()))
                                    .map(|e| e.id().to_owned())
                                    .collect();
                                for hosted in index.instances_hosted_on(del_id) {
                                    if !delete_set.contains(hosted.id()) {
                                        out.push(hosted.id().to_owned());
                                    }
                                }
                                out
                            }
                            EntityType::MepNode => index
                                .incident_segments(del_id)
                                .iter()
                                .filter(|e| !delete_set.contains(e.id()))
                                .map(|e| e.id().to_owned())
                                .collect(),
                            EntityType::MepSegment => {
                                let mut out: Vec<EntityId> = index
                                    .cables_in_carrier(del_id)
                                    .iter()
                                    .filter(|e| !delete_set.contains(e.id()))
                                    .map(|e| e.id().to_owned())
                                    .collect();
                                for hosted in index.instances_hosted_on(del_id) {
                                    if !delete_set.contains(hosted.id()) {
                                        out.push(hosted.id().to_owned());
                                    }
                                }
                                out
                            }
                            EntityType::FamilyInstance => {
                                let mut out: Vec<EntityId> = index
                                    .nodes_connected_to_instance(del_id)
                                    .iter()
                                    .filter(|e| !delete_set.contains(e.id()))
                                    .map(|e| e.id().to_owned())
                                    .collect();
                                for node_ent in index.entities_of_type(EntityType::MepNode) {
                                    if delete_set.contains(node_ent.id()) {
                                        continue;
                                    }
                                    if let Entity::MepNode(node) = node_ent {
                                        if node.fitting_instance_id.as_deref() == Some(del_id) {
                                            out.push(node.id.clone());
                                        }
                                    }
                                }
                                for sys_ent in index.entities_of_type(EntityType::MepSystem) {
                                    if delete_set.contains(sys_ent.id()) {
                                        continue;
                                    }
                                    if let Entity::MepSystem(sys) = sys_ent {
                                        if sys.source_instance_id.as_deref() == Some(del_id) {
                                            out.push(sys.id.clone());
                                        }
                                    }
                                }
                                out
                            }
                            EntityType::Terrain | EntityType::Covering => index
                                .instances_hosted_on(del_id)
                                .iter()
                                .filter(|e| !delete_set.contains(e.id()))
                                .map(|e| e.id().to_owned())
                                .collect(),
                            EntityType::Phase => ctx
                                .working
                                .entities
                                .values()
                                .filter(|e| !delete_set.contains(e.id()))
                                .filter(|e| {
                                    e.meta().phase.as_ref().is_some_and(|p| {
                                        p.created_phase_id == *del_id
                                            || p.demolished_phase_id.as_deref() == Some(del_id)
                                    })
                                })
                                .map(|e| e.id().to_owned())
                                .collect(),
                            _ => Vec::new(),
                        };
                        for grp in index.groups_containing(del_id) {
                            if !delete_set.contains(grp.id()) {
                                refs.push(grp.id().to_owned());
                            }
                        }
                        for cov in index.coverings_hosted_on(del_id) {
                            if !delete_set.contains(cov.id()) {
                                refs.push(cov.id().to_owned());
                            }
                        }
                        refs.sort();
                        refs.dedup();
                        if !refs.is_empty() {
                            return Err(IntentError::EntityInUse {
                                id: del_id.clone(),
                                referenced_by: refs,
                            });
                        }
                    }
                }
                to_delete
            };

            for del_id in to_delete {
                ctx.working.entities.remove(&del_id);
            }
            Ok(None)
        }

        Intent::Batch { items } => {
            if depth >= MAX_BATCH_DEPTH {
                return Err(IntentError::InvalidInput {
                    message: format!("batch nesting depth exceeds maximum of {MAX_BATCH_DEPTH}"),
                });
            }

            for item in items {
                ctx.total_items = ctx.total_items.saturating_add(1);
                if ctx.total_items > MAX_BATCH_ITEMS {
                    return Err(IntentError::MaxBatchSizeExceeded {
                        max_items: MAX_BATCH_ITEMS,
                    });
                }

                if let Some(alias) = &item.as_ref {
                    if !validate_ref_alias(alias) {
                        return Err(IntentError::InvalidRefAlias {
                            alias: alias.clone(),
                        });
                    }
                    if ctx.ref_map.contains_key(alias) {
                        return Err(IntentError::DuplicateRef {
                            alias: alias.clone(),
                        });
                    }
                    if !item.intent.can_bind_ref() {
                        return Err(IntentError::CannotBindRef {
                            alias: alias.clone(),
                            intent_type: item.intent.kind_name().to_owned(),
                        });
                    }
                }

                let created = execute_intent(ctx, &item.intent, depth + 1)?;
                if let Some(alias) = &item.as_ref {
                    if let Some(created_id) = created {
                        ctx.ref_map.insert(alias.clone(), created_id);
                    } else {
                        return Err(IntentError::CannotBindRef {
                            alias: alias.clone(),
                            intent_type: item.intent.kind_name().to_owned(),
                        });
                    }
                }
            }

            Ok(None)
        }
    }
}

// ---------- Smart Intent Geometry Helpers ----------

fn sub_curve2(curve: &Curve2, t0: f64, t1: f64) -> Result<Curve2, IntentError> {
    let len = curve.length();
    if len <= MIN_SEGMENT_LEN {
        return Err(IntentError::InvalidInput {
            message: "grid axis curve has zero length".into(),
        });
    }
    let p0 = curve.point_at_distance(len * t0);
    let p1 = curve.point_at_distance(len * t1);
    match curve {
        Curve2::Line { .. } => Ok(Curve2::Line { start: p0, end: p1 }),
        Curve2::Arc { .. } => {
            let (_, _, _, sweep) =
                curve
                    .arc_center_radius()
                    .ok_or_else(|| IntentError::InvalidInput {
                        message: "grid arc is degenerate".into(),
                    })?;
            let sub_sweep = sweep * (t1 - t0);
            let sub_bulge = (0.25 * sub_sweep).tan();
            if sub_bulge.abs() <= EPS {
                Ok(Curve2::Line { start: p0, end: p1 })
            } else {
                Ok(Curve2::Arc {
                    start: p0,
                    end: p1,
                    bulge: sub_bulge,
                })
            }
        }
    }
}

fn point_on_arc_sweep(p: Point2, center: Point2, start_ang: f64, sweep: f64) -> bool {
    let ang = (p[1] - center[1]).atan2(p[0] - center[0]);
    let tol = 1e-4;
    if sweep >= 0.0 {
        let delta = (ang - start_ang).rem_euclid(2.0 * PI);
        delta <= sweep + tol || (2.0 * PI - delta) <= tol
    } else {
        let delta = (start_ang - ang).rem_euclid(2.0 * PI);
        delta <= -sweep + tol || (2.0 * PI - delta) <= tol
    }
}

fn intersect_line_line(a0: Point2, a1: Point2, b0: Point2, b1: Point2) -> Option<Point2> {
    let rx = a1[0] - a0[0];
    let ry = a1[1] - a0[1];
    let sx = b1[0] - b0[0];
    let sy = b1[1] - b0[1];
    let denom = rx * sy - ry * sx;
    if denom.abs() <= EPS {
        return None;
    }
    let qpx = b0[0] - a0[0];
    let qpy = b0[1] - a0[1];
    let t = (qpx * sy - qpy * sx) / denom;
    let u = (qpx * ry - qpy * rx) / denom;
    let tol = 1e-4;
    if (-tol..=1.0 + tol).contains(&t) && (-tol..=1.0 + tol).contains(&u) {
        let tc = t.clamp(0.0, 1.0);
        Some([a0[0] + tc * rx, a0[1] + tc * ry])
    } else {
        None
    }
}

fn intersect_line_arc(p0: Point2, p1: Point2, arc: &Curve2) -> Option<Point2> {
    let (center, r, start_ang, sweep) = arc.arc_center_radius()?;
    let dx = p1[0] - p0[0];
    let dy = p1[1] - p0[1];
    let fx = p0[0] - center[0];
    let fy = p0[1] - center[1];
    let a = dx * dx + dy * dy;
    if a <= EPS {
        return None;
    }
    let b = 2.0 * (fx * dx + fy * dy);
    let c = fx * fx + fy * fy - r * r;
    let disc = b * b - 4.0 * a * c;
    if disc < -1e-6 {
        return None;
    }
    let sd = disc.max(0.0).sqrt();
    let mut ts = [(-b - sd) / (2.0 * a), (-b + sd) / (2.0 * a)];
    ts.sort_by(f64::total_cmp);
    let tol = 1e-4;
    for t in ts {
        if (-tol..=1.0 + tol).contains(&t) {
            let tc = t.clamp(0.0, 1.0);
            let pt = [p0[0] + tc * dx, p0[1] + tc * dy];
            if point_on_arc_sweep(pt, center, start_ang, sweep) {
                return Some(pt);
            }
        }
    }
    None
}

fn intersect_arc_arc(a: &Curve2, b: &Curve2) -> Option<Point2> {
    let (c1, r1, s1, sw1) = a.arc_center_radius()?;
    let (c2, r2, s2, sw2) = b.arc_center_radius()?;
    let dx = c2[0] - c1[0];
    let dy = c2[1] - c1[1];
    let d = dx.hypot(dy);
    if d <= EPS || d > r1 + r2 + 1e-4 || d < (r1 - r2).abs() - 1e-4 {
        return None;
    }
    let aa = (r1 * r1 - r2 * r2 + d * d) / (2.0 * d);
    let h = (r1 * r1 - aa * aa).max(0.0).sqrt();
    let ux = dx / d;
    let uy = dy / d;
    let mx = c1[0] + aa * ux;
    let my = c1[1] + aa * uy;
    let candidates = [[mx + h * (-uy), my + h * ux], [mx - h * (-uy), my - h * ux]];
    candidates
        .into_iter()
        .find(|&pt| point_on_arc_sweep(pt, c1, s1, sw1) && point_on_arc_sweep(pt, c2, s2, sw2))
}

fn intersect_curves2(a: &Curve2, b: &Curve2) -> Result<Point2, IntentError> {
    let hit = match (a, b) {
        (Curve2::Line { start: a0, end: a1 }, Curve2::Line { start: b0, end: b1 }) => {
            intersect_line_line(*a0, *a1, *b0, *b1)
        }
        (Curve2::Line { start, end }, Curve2::Arc { .. }) => intersect_line_arc(*start, *end, b),
        (Curve2::Arc { .. }, Curve2::Line { start, end }) => intersect_line_arc(*start, *end, a),
        (Curve2::Arc { .. }, Curve2::Arc { .. }) => intersect_arc_arc(a, b),
    };
    hit.ok_or_else(|| IntentError::InvalidInput {
        message: "specified grid axes do not intersect".into(),
    })
}

fn detect_rooms_on_storey(model: &BimboModel, storey_id: &str) -> Vec<Polygon2> {
    let index = ModelIndex::build(model);
    let mut raw_segs: Vec<(Point2, Point2)> = Vec::new();
    let mut existing_spaces: Vec<Polygon2> = Vec::new();

    for child in index.children_of(storey_id) {
        match child {
            Entity::Wall(w) if w.room_bounding => {
                let pts = w.curve.sample_polyline(0.05);
                for pair in pts.windows(2) {
                    if dist2(pair[0], pair[1]) > MIN_SEGMENT_LEN {
                        raw_segs.push((pair[0], pair[1]));
                    }
                }
            }
            Entity::Space(sp) => {
                existing_spaces.push(sp.geometry.to_polygon(0.05));
            }
            _ => {}
        }
    }

    if raw_segs.len() < 3 {
        return Vec::new();
    }

    // Split segments at intersections & endpoints lying on segments
    let mut nodes: Vec<Point2> = Vec::new();
    let snap_tol = 1e-3;
    let intern_node = |p: Point2, nodes: &mut Vec<Point2>| -> usize {
        for (idx, &existing) in nodes.iter().enumerate() {
            if dist2(existing, p) <= snap_tol {
                return idx;
            }
        }
        nodes.push(p);
        nodes.len() - 1
    };

    let mut edges: BTreeSet<(usize, usize)> = BTreeSet::new();
    for i in 0..raw_segs.len() {
        let (a0, a1) = raw_segs[i];
        let dx = a1[0] - a0[0];
        let dy = a1[1] - a0[1];
        let len_sq = dx * dx + dy * dy;
        if len_sq <= EPS {
            continue;
        }
        let mut ts = vec![0.0_f64, 1.0_f64];
        for (j, &(b0, b1)) in raw_segs.iter().enumerate() {
            if i == j {
                continue;
            }
            if segments_properly_intersect(a0, a1, b0, b1, EPS) {
                if let Some(p) = intersect_line_line(a0, a1, b0, b1) {
                    let t = ((p[0] - a0[0]) * dx + (p[1] - a0[1]) * dy) / len_sq;
                    ts.push(t.clamp(0.0, 1.0));
                }
            } else {
                for pt in [b0, b1] {
                    if point_on_segment(pt, a0, a1, snap_tol) {
                        let t = ((pt[0] - a0[0]) * dx + (pt[1] - a0[1]) * dy) / len_sq;
                        ts.push(t.clamp(0.0, 1.0));
                    }
                }
            }
        }
        ts.sort_by(f64::total_cmp);
        for pair in ts.windows(2) {
            if (pair[1] - pair[0]) * len_sq.sqrt() <= MIN_SEGMENT_LEN {
                continue;
            }
            let p_start = [a0[0] + pair[0] * dx, a0[1] + pair[0] * dy];
            let p_end = [a0[0] + pair[1] * dx, a0[1] + pair[1] * dy];
            let u = intern_node(p_start, &mut nodes);
            let v = intern_node(p_end, &mut nodes);
            if u != v {
                edges.insert((u.min(v), u.max(v)));
            }
        }
    }

    // Build sorted outgoing half-edges at each node
    let mut adj: Vec<Vec<(usize, f64)>> = vec![Vec::new(); nodes.len()];
    for &(u, v) in &edges {
        let ang_uv = (nodes[v][1] - nodes[u][1]).atan2(nodes[v][0] - nodes[u][0]);
        let ang_vu = (nodes[u][1] - nodes[v][1]).atan2(nodes[u][0] - nodes[v][0]);
        adj[u].push((v, ang_uv));
        adj[v].push((u, ang_vu));
    }
    for list in &mut adj {
        list.sort_by(|a, b| a.1.total_cmp(&b.1));
    }

    let mut visited_half: BTreeSet<(usize, usize)> = BTreeSet::new();
    let mut rooms: Vec<Polygon2> = Vec::new();

    for &(u, v) in &edges {
        for (start_u, start_v) in [(u, v), (v, u)] {
            if visited_half.contains(&(start_u, start_v)) {
                continue;
            }
            let mut ring_idx = Vec::new();
            let mut cur_u = start_u;
            let mut cur_v = start_v;
            let mut closed_ok = false;

            for _ in 0..(edges.len() * 2 + 2) {
                if !visited_half.insert((cur_u, cur_v)) {
                    break;
                }
                ring_idx.push(cur_u);
                let list = &adj[cur_v];
                let Some(pos) = list.iter().position(|&(nbr, _)| nbr == cur_u) else {
                    break;
                };
                let next_pos = if pos == 0 { list.len() - 1 } else { pos - 1 };
                let next_v = list[next_pos].0;
                cur_u = cur_v;
                cur_v = next_v;
                if cur_u == start_u && cur_v == start_v {
                    closed_ok = true;
                    break;
                }
            }

            if !closed_ok || ring_idx.len() < 3 {
                continue;
            }

            let ring: Vec<Point2> = ring_idx.iter().map(|&idx| nodes[idx]).collect();
            let area = ring_signed_area(&ring);
            if area <= MIN_POLYGON_AREA {
                continue;
            }

            let poly = normalize_polygon(Polygon2 {
                outer: ring,
                holes: Vec::new(),
            });
            let n = poly.outer.len();
            let sum = poly
                .outer
                .iter()
                .fold([0.0, 0.0], |acc, p| [acc[0] + p[0], acc[1] + p[1]]);
            let centroid = [sum[0] / n as f64, sum[1] / n as f64];
            if existing_spaces
                .iter()
                .any(|sp| point_in_polygon(centroid, sp))
            {
                continue;
            }
            rooms.push(poly);
        }
    }

    rooms
}

// ---------- MEP Graph Helpers ----------

/// A connector in the target system frame. Resolve both ends before allocating
/// IDs, so uncertainty in an existing binding never rewires the graph.
struct EquipmentPort {
    port: PortRef,
    position: Point3,
    storey_id: Option<EntityId>,
    node_id: Option<EntityId>,
}

impl EquipmentPort {
    fn resolve(
        ctx: &CompileCtx<'_>,
        index: &ModelIndex<'_>,
        system_id: &str,
        frame: &Placement2,
        input: &PortRef,
    ) -> Result<Self, IntentError> {
        let port = PortRef {
            instance_id: resolve_ref(&input.instance_id, &ctx.ref_map)?,
            connector_id: input.connector_id.clone(),
        };
        let PortRef {
            instance_id,
            connector_id,
        } = &port;
        get_entity_typed(&ctx.working, instance_id, EntityType::FamilyInstance)?;
        let (world, _) = index
            .world_connector_of_instance(instance_id, connector_id)
            .ok_or_else(|| IntentError::InvalidInput {
                message: format!(
                    "connector '{connector_id}' on instance '{instance_id}' not found"
                ),
            })?;
        let position = world_to_frame3(world, frame);
        let mut matches = index
            .nodes_connected_to_instance(instance_id)
            .iter()
            .filter_map(|entity| match entity {
                Entity::MepNode(node)
                    if node.parent.as_deref() == Some(system_id)
                        && node.port_ref.as_ref() == Some(&port) =>
                {
                    Some(node)
                }
                _ => None,
            });
        let bound = matches.next();
        if let Some(node) = bound {
            if let Some(other) = matches.next() {
                return Err(IntentError::InvalidInput {
                    message: format!(
                        "ambiguous connector '{instance_id}:{connector_id}' in '{system_id}'. \
                         Resolve duplicate bindings on '{}' and '{}' first",
                        node.id, other.id
                    ),
                });
            }
            let drift = dist3(position, node.position);
            if !drift.is_finite() || drift > EPS {
                return Err(IntentError::InvalidInput {
                    message: format!(
                        "node '{}' and connector '{instance_id}:{connector_id}' are {drift:.6} m apart. \
                         Align the node or unlink the port first",
                        node.id
                    ),
                });
            }
        }
        Ok(Self {
            storey_id: index.storey_of(instance_id).map(str::to_owned),
            port,
            position,
            node_id: bound.map(|node| node.id.clone()),
        })
    }

    fn ensure_node(
        self,
        ctx: &mut CompileCtx<'_>,
        system_id: &str,
    ) -> Result<EntityId, IntentError> {
        if let Some(id) = self.node_id {
            return Ok(id);
        }
        let id = allocate_id(&None, "mnode", &ctx.working, ctx.id_gen)?;
        let node = MepNodeEntity {
            id: id.clone(),
            name: format!("{}:{}", self.port.instance_id, self.port.connector_id),
            parent: Some(system_id.to_owned()),
            meta: EntityMeta::default(),
            position: self.position,
            kind: MepNodeKind::Port,
            storey_id: self.storey_id,
            port_ref: Some(self.port),
            fitting_instance_id: None,
        };
        ctx.working
            .entities
            .insert(id.clone(), Arc::new(Entity::MepNode(node)));
        Ok(id)
    }
}

// An instance and its systems can be in independently rotated frames.
// Use the actual connector after the move. Keep all existing topology and IDs.
fn move_bound_nodes(model: &mut BimboModel, id: &str) -> Result<(), IntentError> {
    let index = ModelIndex::build(model);
    let mut updates = Vec::new();
    for entity in index.nodes_connected_to_instance(id) {
        let Entity::MepNode(node) = entity else {
            continue;
        };
        let (Some(port), Some(parent)) = (&node.port_ref, &node.parent) else {
            continue;
        };
        let (world, _) = index
            .world_connector_of_instance(id, &port.connector_id)
            .ok_or_else(|| IntentError::InvalidInput {
                message: format!("Cannot locate connector '{}' on '{id}'", port.connector_id),
            })?;
        let mut moved = node.clone();
        moved.position = world_to_frame3(world, &index.mep_system_frame(parent));
        updates.push((moved.id.clone(), Arc::new(Entity::MepNode(moved))));
    }
    model.entities.extend(updates);
    Ok(())
}

fn resolve_port_ref(
    working: &BimboModel,
    ref_map: &BTreeMap<String, EntityId>,
    port_ref: &Option<PortRef>,
) -> Result<Option<PortRef>, IntentError> {
    match port_ref {
        Some(pr) => {
            let iid = resolve_ref(&pr.instance_id, ref_map)?;
            get_entity_typed(working, &iid, EntityType::FamilyInstance)?;
            Ok(Some(PortRef {
                instance_id: iid,
                connector_id: pr.connector_id.clone(),
            }))
        }
        None => Ok(None),
    }
}

fn dist3(a: Point3, b: Point3) -> f64 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    let dz = a[2] - b[2];
    (dx * dx + dy * dy + dz * dz).sqrt()
}

fn world_to_frame3(p: Point3, frame: &Placement2) -> Point3 {
    let dx = p[0] - frame.position[0];
    let dy = p[1] - frame.position[1];
    let dz = p[2] - frame.position[2];
    let (s, c) = frame.rotation_z.sin_cos();
    [dx * c + dy * s, -dx * s + dy * c, dz]
}

fn point_on_curve3(curve: &Curve3, t: f64) -> Point3 {
    let pts = curve.sample_polyline(0.02);
    if pts.len() < 2 {
        return curve.start();
    }
    let tc = t.clamp(0.0, 1.0);
    let idx_f = tc * ((pts.len() - 1) as f64);
    let i0 = (idx_f.floor() as usize).min(pts.len() - 2);
    let frac = idx_f - (i0 as f64);
    let a = pts[i0];
    let b = pts[i0 + 1];
    [
        a[0] + (b[0] - a[0]) * frac,
        a[1] + (b[1] - a[1]) * frac,
        a[2] + (b[2] - a[2]) * frac,
    ]
}

fn closest_t_on_curve3(curve: &Curve3, target: Point3) -> f64 {
    let pts = curve.sample_polyline(0.02);
    if pts.len() < 2 {
        return 0.5;
    }
    let mut best_t = 0.5;
    let mut best_d2 = f64::INFINITY;
    let denom = (pts.len() - 1) as f64;
    for (i, p) in pts.iter().enumerate() {
        let dx = p[0] - target[0];
        let dy = p[1] - target[1];
        let dz = p[2] - target[2];
        let d2 = dx * dx + dy * dy + dz * dz;
        if d2 < best_d2 {
            best_d2 = d2;
            best_t = (i as f64) / denom;
        }
    }
    best_t
}

// ---------- Tier 4 Meta, Terrain, Massing, Rebar & Group Helpers ----------

fn resolve_meta(
    ref_map: &BTreeMap<String, EntityId>,
    meta: &EntityMeta,
) -> Result<EntityMeta, IntentError> {
    let mut out = meta.clone();
    if let Some(ref mut span) = out.phase {
        span.created_phase_id = resolve_ref(&span.created_phase_id, ref_map)?;
        if let Some(ref demo) = span.demolished_phase_id {
            span.demolished_phase_id = Some(resolve_ref(demo, ref_map)?);
        }
    }
    Ok(out)
}

fn resolve_meta_opt(
    ref_map: &BTreeMap<String, EntityId>,
    meta: &Option<EntityMeta>,
) -> Result<EntityMeta, IntentError> {
    match meta {
        Some(m) => resolve_meta(ref_map, m),
        None => Ok(EntityMeta::default()),
    }
}

fn resolve_group_or_mass_parent(
    working: &BimboModel,
    ref_map: &BTreeMap<String, EntityId>,
    parent_id: &Option<EntityId>,
) -> Result<EntityId, IntentError> {
    match parent_id {
        Some(raw) => {
            let pid = resolve_ref(raw, ref_map)?;
            let ent = working
                .entities
                .get(&pid)
                .map(Arc::as_ref)
                .ok_or_else(|| IntentError::EntityNotFound { id: pid.clone() })?;
            if !matches!(
                ent,
                Entity::Site(_) | Entity::Building(_) | Entity::Section(_) | Entity::Storey(_)
            ) {
                return Err(IntentError::WrongEntityType {
                    id: pid,
                    expected: EntityType::Storey,
                    actual: ent.entity_type(),
                });
            }
            Ok(pid)
        }
        None => root_site_id(working),
    }
}

fn resolve_covering_surface(
    working: &BimboModel,
    ref_map: &BTreeMap<String, EntityId>,
    surface: &CoveringSurface,
) -> Result<CoveringSurface, IntentError> {
    match surface {
        CoveringSurface::Horizontal {
            geometry,
            elevation_offset,
            extrude_up,
        } => Ok(CoveringSurface::Horizontal {
            geometry: normalize_region2(geometry.clone()),
            elevation_offset: *elevation_offset,
            extrude_up: *extrude_up,
        }),
        CoveringSurface::WallFace {
            wall_id,
            side,
            u_start,
            u_end,
            z_start,
            z_end,
        } => {
            let wid = resolve_ref(wall_id, ref_map)?;
            get_entity_typed(working, &wid, EntityType::Wall)?;
            Ok(CoveringSurface::WallFace {
                wall_id: wid,
                side: *side,
                u_start: *u_start,
                u_end: *u_end,
                z_start: *z_start,
                z_end: *z_end,
            })
        }
    }
}

fn normalize_rebar_spec(spec: &RebarSpec) -> RebarSpec {
    match spec {
        RebarSpec::BarSet {
            path,
            bend_radius,
            distribution,
        } => RebarSpec::BarSet {
            path: path.clone(),
            bend_radius: *bend_radius,
            distribution: distribution.clone(),
        },
        RebarSpec::MeshSheet {
            geometry,
            elevation_z,
            step_x,
            step_y,
            diameter_y,
        } => RebarSpec::MeshSheet {
            geometry: normalize_region2(geometry.clone()),
            elevation_z: *elevation_z,
            step_x: *step_x,
            step_y: *step_y,
            diameter_y: *diameter_y,
        },
    }
}

fn normalize_site_geometry(geom: &SiteGeometry) -> SiteGeometry {
    match geom {
        SiteGeometry::Area { region } => SiteGeometry::Area {
            region: normalize_region2(region.clone()),
        },
        SiteGeometry::Corridor { path, width } => SiteGeometry::Corridor {
            path: path.clone(),
            width: *width,
        },
    }
}

fn normalize_mass_form(
    working: &BimboModel,
    ref_map: &BTreeMap<String, EntityId>,
    form: &MassForm,
) -> Result<MassForm, IntentError> {
    match form {
        MassForm::Extruded {
            base,
            base_offset,
            height,
        } => Ok(MassForm::Extruded {
            base: normalize_region2(base.clone()),
            base_offset: *base_offset,
            height: *height,
        }),
        MassForm::Lofted {
            base,
            top,
            base_offset,
            height,
        } => Ok(MassForm::Lofted {
            base: normalize_polygon(base.clone()),
            top: normalize_polygon(top.clone()),
            base_offset: *base_offset,
            height: *height,
        }),
        MassForm::Freeform { shape, placement } => Ok(MassForm::Freeform {
            shape: resolve_and_normalize_shape(working, ref_map, shape)?,
            placement: Placement3 {
                position: placement.position,
                rotation: normalize_quat(placement.rotation)?,
            },
        }),
    }
}

fn entity_id_prefix(ent: &Entity) -> &'static str {
    match ent {
        Entity::Wall(_) => "wall",
        Entity::Opening(_) => "open",
        Entity::Slab(_) => "slab",
        Entity::Roof(_) => "roof",
        Entity::CurtainWall(_) => "cw",
        Entity::Stair(_) => "stair",
        Entity::Ramp(_) => "ramp",
        Entity::Railing(_) => "rail",
        Entity::Shaft(_) => "shaft",
        Entity::Covering(_) => "cov",
        Entity::Column(_) => "col",
        Entity::Member(_) => "mem",
        Entity::Footing(_) => "foot",
        Entity::Reinforcement(_) => "rebar",
        Entity::Space(_) => "space",
        Entity::Zone(_) => "zone",
        Entity::MepSystem(_) => "sys",
        Entity::MepNode(_) => "mnode",
        Entity::MepSegment(_) => "mseg",
        Entity::FamilyInstance(_) => "inst",
        Entity::Group(_) => "grp",
        Entity::Mass(_) => "mass",
        _ => "ent",
    }
}

fn xform_pt2(p: Point2, offset: Point3, rot_z: f64) -> Point2 {
    let (s, c) = rot_z.sin_cos();
    [
        offset[0] + p[0] * c - p[1] * s,
        offset[1] + p[0] * s + p[1] * c,
    ]
}

fn xform_pt3(p: Point3, offset: Point3, rot_z: f64) -> Point3 {
    let xy = xform_pt2([p[0], p[1]], offset, rot_z);
    [xy[0], xy[1], offset[2] + p[2]]
}

fn xform_curve2(c: &Curve2, offset: Point3, rot_z: f64) -> Curve2 {
    match c {
        Curve2::Line { start, end } => Curve2::Line {
            start: xform_pt2(*start, offset, rot_z),
            end: xform_pt2(*end, offset, rot_z),
        },
        Curve2::Arc { start, end, bulge } => Curve2::Arc {
            start: xform_pt2(*start, offset, rot_z),
            end: xform_pt2(*end, offset, rot_z),
            bulge: *bulge,
        },
    }
}

fn xform_curve3(c: &Curve3, offset: Point3, rot_z: f64) -> Curve3 {
    match c {
        Curve3::Line { start, end } => Curve3::Line {
            start: xform_pt3(*start, offset, rot_z),
            end: xform_pt3(*end, offset, rot_z),
        },
        Curve3::Arc { start, mid, end } => Curve3::Arc {
            start: xform_pt3(*start, offset, rot_z),
            mid: xform_pt3(*mid, offset, rot_z),
            end: xform_pt3(*end, offset, rot_z),
        },
    }
}

fn xform_poly2(poly: &Polygon2, offset: Point3, rot_z: f64) -> Polygon2 {
    Polygon2 {
        outer: poly
            .outer
            .iter()
            .map(|p| xform_pt2(*p, offset, rot_z))
            .collect(),
        holes: poly
            .holes
            .iter()
            .map(|h| h.iter().map(|p| xform_pt2(*p, offset, rot_z)).collect())
            .collect(),
    }
}

fn xform_region2(r: &Region2, offset: Point3, rot_z: f64) -> Region2 {
    match r {
        Region2::Polygon(poly) => Region2::Polygon(xform_poly2(poly, offset, rot_z)),
        Region2::Curved(cl) => Region2::Curved(bimbo_schema::CurveLoop2 {
            outer: cl
                .outer
                .iter()
                .map(|c| xform_curve2(c, offset, rot_z))
                .collect(),
            holes: cl
                .holes
                .iter()
                .map(|h| h.iter().map(|c| xform_curve2(c, offset, rot_z)).collect())
                .collect(),
        }),
    }
}

fn adjust_vertical_span(span: &mut VerticalSpan, delta_height: f64) {
    match span {
        VerticalSpan::Fixed { height } => *height += delta_height,
        VerticalSpan::ToStorey { top_offset, .. } => *top_offset += delta_height,
    }
}

fn shift_shape_asset_xy(shape: ShapeAsset, delta: Point3) -> ShapeAsset {
    let xy_only = [delta[0], delta[1], 0.0];
    match shape {
        ShapeAsset::Primitives { items } => ShapeAsset::Primitives {
            items: items
                .into_iter()
                .map(|item| match item {
                    SolidPrim::Box {
                        min,
                        max,
                        material_id,
                    } => SolidPrim::Box {
                        min: xform_pt3(min, xy_only, 0.0),
                        max: xform_pt3(max, xy_only, 0.0),
                        material_id,
                    },
                    SolidPrim::Cylinder {
                        base,
                        radius,
                        height,
                        axis,
                        material_id,
                    } => SolidPrim::Cylinder {
                        base: xform_pt3(base, xy_only, 0.0),
                        radius,
                        height,
                        axis,
                        material_id,
                    },
                    SolidPrim::Sphere {
                        center,
                        radius,
                        material_id,
                    } => SolidPrim::Sphere {
                        center: xform_pt3(center, xy_only, 0.0),
                        radius,
                        material_id,
                    },
                    SolidPrim::Extrude {
                        region,
                        z_min,
                        z_max,
                        material_id,
                    } => SolidPrim::Extrude {
                        region: xform_region2(&region, xy_only, 0.0),
                        z_min,
                        z_max,
                        material_id,
                    },
                })
                .collect(),
        },
        other => other,
    }
}

fn clone_entity_for_group(
    orig: Entity,
    new_id: EntityId,
    tgt_parent_id: &str,
    old_to_new: &BTreeMap<EntityId, EntityId>,
    offset: Point3,
    rot_z: f64,
) -> Entity {
    let parent_cloned = orig.parent().is_some_and(|p| old_to_new.contains_key(p));
    let new_parent = orig
        .parent()
        .and_then(|p| old_to_new.get(p).cloned())
        .or_else(|| Some(tgt_parent_id.to_owned()));
    let remap = |id: &EntityId| old_to_new.get(id).cloned().unwrap_or_else(|| id.clone());

    match orig {
        Entity::Wall(mut w) => {
            w.id = new_id;
            w.parent = new_parent;
            if !parent_cloned {
                w.curve = xform_curve2(&w.curve, offset, rot_z);
                w.base_offset += offset[2];
            }
            Entity::Wall(w)
        }
        Entity::Opening(mut o) => {
            o.id = new_id;
            o.parent = new_parent;
            if !parent_cloned {
                if let OpeningPlacement::Planar { geometry } = o.placement {
                    o.placement = OpeningPlacement::Planar {
                        geometry: xform_region2(&geometry, offset, rot_z),
                    };
                }
            }
            Entity::Opening(o)
        }
        Entity::Slab(mut s) => {
            s.id = new_id;
            s.parent = new_parent;
            if !parent_cloned {
                s.geometry = xform_region2(&s.geometry, offset, rot_z);
                s.elevation_offset += offset[2];
            }
            Entity::Slab(s)
        }
        Entity::Column(mut c) => {
            c.id = new_id;
            c.parent = new_parent;
            if !parent_cloned {
                c.base = xform_pt2(c.base, offset, rot_z);
                c.rotation_z += rot_z;
                c.base_offset += offset[2];
            }
            Entity::Column(c)
        }
        Entity::Member(mut m) => {
            m.id = new_id;
            m.parent = new_parent;
            if !parent_cloned {
                m.curve = xform_curve3(&m.curve, offset, rot_z);
            }
            Entity::Member(m)
        }
        Entity::Footing(mut f) => {
            f.id = new_id;
            f.parent = new_parent;
            if !parent_cloned {
                f.elevation_offset += offset[2];
                f.geometry = match f.geometry {
                    FootingGeometry::Point {
                        at,
                        rotation_z,
                        depth,
                    } => FootingGeometry::Point {
                        at: xform_pt2(at, offset, rot_z),
                        rotation_z: rotation_z + rot_z,
                        depth,
                    },
                    FootingGeometry::Strip { curve, depth } => FootingGeometry::Strip {
                        curve: xform_curve2(&curve, offset, rot_z),
                        depth,
                    },
                    FootingGeometry::Polygon { region } => FootingGeometry::Polygon {
                        region: xform_region2(&region, offset, rot_z),
                    },
                };
            }
            Entity::Footing(f)
        }
        Entity::Space(mut sp) => {
            sp.id = new_id;
            sp.parent = new_parent;
            for edge in &mut sp.boundary_walls {
                edge.wall_id = remap(&edge.wall_id);
            }
            if !parent_cloned {
                sp.geometry = xform_region2(&sp.geometry, offset, rot_z);
                sp.base_offset += offset[2];
            }
            Entity::Space(sp)
        }
        Entity::Zone(mut z) => {
            z.id = new_id;
            z.parent = new_parent;
            z.space_ids = z.space_ids.iter().map(remap).collect();
            Entity::Zone(z)
        }
        Entity::Covering(mut cov) => {
            cov.id = new_id;
            cov.parent = new_parent;
            cov.host_id = cov.host_id.as_ref().map(remap);
            cov.surface = match cov.surface {
                CoveringSurface::Horizontal {
                    geometry,
                    elevation_offset,
                    extrude_up,
                } => CoveringSurface::Horizontal {
                    geometry: if !parent_cloned {
                        xform_region2(&geometry, offset, rot_z)
                    } else {
                        geometry
                    },
                    elevation_offset: if !parent_cloned {
                        elevation_offset + offset[2]
                    } else {
                        elevation_offset
                    },
                    extrude_up,
                },
                CoveringSurface::WallFace {
                    wall_id,
                    side,
                    u_start,
                    u_end,
                    z_start,
                    z_end,
                } => CoveringSurface::WallFace {
                    wall_id: remap(&wall_id),
                    side,
                    u_start,
                    u_end,
                    z_start,
                    z_end,
                },
            };
            Entity::Covering(cov)
        }
        Entity::Reinforcement(mut rb) => {
            rb.id = new_id;
            rb.parent = new_parent;
            Entity::Reinforcement(rb)
        }
        Entity::FamilyInstance(mut fi) => {
            fi.id = new_id;
            fi.parent = new_parent;
            fi.placement = match fi.placement {
                HostPlacement::Free { mut placement } => {
                    if !parent_cloned {
                        placement.position = xform_pt3(placement.position, offset, rot_z);
                    }
                    HostPlacement::Free { placement }
                }
                HostPlacement::WallFace {
                    wall_id,
                    offset_along_curve,
                    elevation_from_base,
                    side,
                    rotation_in_plane,
                } => HostPlacement::WallFace {
                    wall_id: remap(&wall_id),
                    offset_along_curve,
                    elevation_from_base,
                    side,
                    rotation_in_plane,
                },
                HostPlacement::Surface {
                    host_id,
                    xy,
                    z_offset,
                    rotation_z,
                } => HostPlacement::Surface {
                    host_id: remap(&host_id),
                    xy,
                    z_offset,
                    rotation_z,
                },
                HostPlacement::Inline {
                    segment_id,
                    param_t,
                    roll_rad,
                } => HostPlacement::Inline {
                    segment_id: remap(&segment_id),
                    param_t,
                    roll_rad,
                },
            };
            Entity::FamilyInstance(fi)
        }
        Entity::MepSystem(mut sys) => {
            sys.id = new_id;
            sys.parent = new_parent;
            sys.source_instance_id = sys.source_instance_id.as_ref().map(remap);
            Entity::MepSystem(sys)
        }
        Entity::MepNode(mut node) => {
            node.id = new_id;
            if parent_cloned {
                node.parent = new_parent;
            }
            node.position = xform_pt3(node.position, offset, rot_z);
            node.port_ref = node.port_ref.map(|pr| PortRef {
                instance_id: remap(&pr.instance_id),
                connector_id: pr.connector_id,
            });
            node.fitting_instance_id = node.fitting_instance_id.as_ref().map(remap);
            Entity::MepNode(node)
        }
        Entity::MepSegment(mut seg) => {
            seg.id = new_id;
            if parent_cloned {
                seg.parent = new_parent;
            }
            seg.start_node_id = remap(&seg.start_node_id);
            seg.end_node_id = remap(&seg.end_node_id);
            seg.mid_point = seg.mid_point.map(|p| xform_pt3(p, offset, rot_z));
            seg.hosted_in_carrier_id = seg.hosted_in_carrier_id.as_ref().map(remap);
            Entity::MepSegment(seg)
        }
        Entity::Mass(mut ms) => {
            ms.id = new_id;
            ms.parent = new_parent;
            if !parent_cloned {
                ms.form = match ms.form {
                    MassForm::Extruded {
                        base,
                        base_offset,
                        height,
                    } => MassForm::Extruded {
                        base: xform_region2(&base, offset, rot_z),
                        base_offset: base_offset + offset[2],
                        height,
                    },
                    MassForm::Lofted {
                        base,
                        top,
                        base_offset,
                        height,
                    } => MassForm::Lofted {
                        base: xform_poly2(&base, offset, rot_z),
                        top: xform_poly2(&top, offset, rot_z),
                        base_offset: base_offset + offset[2],
                        height,
                    },
                    MassForm::Freeform {
                        shape,
                        mut placement,
                    } => {
                        placement.position = xform_pt3(placement.position, offset, rot_z);
                        MassForm::Freeform { shape, placement }
                    }
                };
            }
            Entity::Mass(ms)
        }
        other => other,
    }
}
