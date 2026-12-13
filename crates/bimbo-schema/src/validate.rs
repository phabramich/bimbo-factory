use std::collections::BTreeSet;
use std::f64::consts::FRAC_PI_2;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::entities::{
    ConnectorDef, ConnectorSpecs, CoveringSurface, CurtainPanelReplacement, Entity, EntityMeta,
    FootingGeometry, GridLayoutRule, HostPlacement, MassForm, MaterialLayer, MepSystemSpecs,
    OpeningPlacement, RailingSource, RampPart, RebarSpec, RoofForm, ShapeAsset, SiteGeometry,
    SolidPrim, StairPart,
};
use crate::enums::{
    AssemblyUsage, ComponentCategory, EntityType, FootingKind, HostingMode, MepSegmentKind,
    ProfileUsage,
};
use crate::geometry::{
    dist2, dist3, is_valid_sha256_hex, point_in_ring, point_on_segment, point_strictly_in_ring,
    quat_norm, ring_signed_area, segments_touch_or_intersect, Curve2, Curve3, Point2, Point3,
    Polygon2, Profile2, Region2, VerticalSpan,
};
use crate::index::ModelIndex;
use crate::model::BimboModel;
use crate::{BIMBO_FORMAT, BIMBO_VERSION, EPS, MAX_ARC_BULGE, MIN_POLYGON_AREA, MIN_SEGMENT_LEN};

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ValidationErrorCode {
    UnsupportedFormat,
    UnsupportedVersion,
    InvalidRoots,
    MissingRootSite,
    KeyIdMismatch,
    InvalidId,
    InvalidName,
    InvalidMark,
    NonFiniteNumber,
    OutOfRange,
    InvalidColor,
    EmptyLayers,
    EmptyCollection,
    DegenerateSegment,
    InvalidArcBulge,
    DiscontinuousCurveLoop,
    InvalidPolygon,
    InvalidParent,
    DanglingParent,
    ParentCycle,
    OrphanEntity,
    DanglingRef,
    WrongRefType,
    InvalidAssemblyUsage,
    InvalidProfileUsage,
    SpanCrossBuilding,
    SpanSelfStorey,
    NonPositiveResolvedHeight,
    OpeningOutOfBounds,
    OpeningOverlap,
    OpeningPlacementMismatch,
    OpeningKindMismatch,
    InvalidSetback,
    InvalidRoofEdgeIndex,
    ShaftInvertedRange,
    DuplicateRefInList,
    ZoneCrossBuilding,
    InvalidStairPartRange,
    InvalidQuaternion,
    InvalidSha256,
    InvalidBbox,
    DuplicateConnectorId,
    NonUnitVector,
    InvalidHostMode,
    HostOutOfBounds,
    ScaleOverrideForbidden,
    MepCrossSystemNode,
    MepSelfLoopSegment,
    MepConnectorNotFound,
    MepDomainMismatch,
    MepCarrierCycle,
    GroupCycle,
    DuplicatePhaseOrder,
    PhaseDemolishedBeforeCreated,
    LoftVertexCountMismatch,
    InvalidArrayDistribution,
    InvalidLinkUri,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ValidationError {
    pub code: ValidationErrorCode,
    pub entity_id: Option<String>,
    pub field: Option<String>,
    pub message: String,
}

impl ValidationError {
    fn new(
        code: ValidationErrorCode,
        entity_id: Option<&str>,
        field: Option<&str>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            code,
            entity_id: entity_id.map(str::to_owned),
            field: field.map(str::to_owned),
            message: message.into(),
        }
    }
}

pub fn validate_entity_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    if bytes.is_empty() || bytes.len() > 128 || bytes[0] == b'$' {
        return false;
    }
    bytes
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b':' | b'_' | b'-'))
}

pub fn is_valid_hex_color(color: &str) -> bool {
    let bytes = color.as_bytes();
    bytes.len() == 7 && bytes[0] == b'#' && bytes[1..].iter().all(u8::is_ascii_hexdigit)
}

fn validate_name(name: &str) -> bool {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return false;
    }
    let count = name.chars().count();
    if count == 0 || count > 256 {
        return false;
    }
    !name.chars().any(char::is_control)
}

fn validate_short_text(s: &str, max_len: usize) -> bool {
    let trimmed = s.trim();
    !trimmed.is_empty() && s.chars().count() <= max_len && !s.chars().any(char::is_control)
}

fn allowed_parent_types(ty: EntityType) -> &'static [EntityType] {
    match ty {
        EntityType::Site => &[],
        EntityType::Material
        | EntityType::AssemblyType
        | EntityType::ProfileType
        | EntityType::OpeningType
        | EntityType::CurtainWallType
        | EntityType::StairType
        | EntityType::FamilyType
        | EntityType::Phase
        | EntityType::Terrain
        | EntityType::SiteElement
        | EntityType::Building => &[EntityType::Site],
        EntityType::Section => &[EntityType::Building],
        EntityType::ModelLink => &[EntityType::Site, EntityType::Building],
        EntityType::Storey | EntityType::GridAxis | EntityType::Zone | EntityType::Shaft => {
            &[EntityType::Building, EntityType::Section]
        }
        EntityType::Space
        | EntityType::Wall
        | EntityType::Slab
        | EntityType::Roof
        | EntityType::CurtainWall
        | EntityType::Stair
        | EntityType::Ramp
        | EntityType::Railing
        | EntityType::Covering
        | EntityType::Column
        | EntityType::Member
        | EntityType::Footing => &[EntityType::Storey],
        EntityType::Opening => &[EntityType::Wall, EntityType::Slab, EntityType::Roof],
        EntityType::Reinforcement => &[
            EntityType::Wall,
            EntityType::Slab,
            EntityType::Column,
            EntityType::Member,
            EntityType::Footing,
        ],
        EntityType::MepSystem => &[EntityType::Site, EntityType::Building, EntityType::Section],
        EntityType::MepNode | EntityType::MepSegment => &[EntityType::MepSystem],
        EntityType::FamilyInstance => &[EntityType::Storey, EntityType::Site],
        EntityType::Group | EntityType::Mass => &[
            EntityType::Site,
            EntityType::Building,
            EntityType::Section,
            EntityType::Storey,
        ],
    }
}

pub fn validate_model(model: &BimboModel) -> Result<(), Vec<ValidationError>> {
    let mut errors = Vec::new();

    if model.format != BIMBO_FORMAT {
        errors.push(ValidationError::new(
            ValidationErrorCode::UnsupportedFormat,
            None,
            Some("format"),
            format!(
                "unsupported format '{}', expected '{BIMBO_FORMAT}'",
                model.format
            ),
        ));
    }

    if model.version != BIMBO_VERSION {
        errors.push(ValidationError::new(
            ValidationErrorCode::UnsupportedVersion,
            None,
            Some("version"),
            format!(
                "unsupported version '{}', expected '{BIMBO_VERSION}'",
                model.version
            ),
        ));
    }

    let root_id: Option<&str> = if model.roots.len() != 1 {
        errors.push(ValidationError::new(
            ValidationErrorCode::InvalidRoots,
            None,
            Some("roots"),
            format!(
                "document must have exactly 1 root, found {}",
                model.roots.len()
            ),
        ));
        model.roots.first().map(String::as_str)
    } else {
        model.roots.first().map(String::as_str)
    };

    if let Some(rid) = root_id {
        match model.entities.get(rid).map(|arc| arc.as_ref()) {
            Some(Entity::Site(site)) => {
                if site.parent.is_some() {
                    errors.push(ValidationError::new(
                        ValidationErrorCode::InvalidParent,
                        Some(rid),
                        Some("parent"),
                        "root Site must have parent = null",
                    ));
                }
            }
            _ => {
                errors.push(ValidationError::new(
                    ValidationErrorCode::MissingRootSite,
                    Some(rid),
                    Some("roots"),
                    format!("root '{rid}' must exist and be of type Site"),
                ));
            }
        }
    }

    let index = ModelIndex::build(model);

    for (key, entity_arc) in &model.entities {
        let entity = entity_arc.as_ref();
        let eid = entity.id();

        if key != eid {
            errors.push(ValidationError::new(
                ValidationErrorCode::KeyIdMismatch,
                Some(key),
                Some("id"),
                format!("entity map key '{key}' does not match entity.id '{eid}'"),
            ));
        }

        if !validate_entity_id(eid) {
            errors.push(ValidationError::new(
                ValidationErrorCode::InvalidId,
                Some(eid),
                Some("id"),
                format!("invalid entity id '{eid}'"),
            ));
        }

        if !validate_name(entity.name()) {
            errors.push(ValidationError::new(
                ValidationErrorCode::InvalidName,
                Some(eid),
                Some("name"),
                "name must be non-empty, 1..=256 chars, without control characters",
            ));
        }

        validate_meta(model, eid, entity.meta(), &mut errors);
        validate_entity_fields(model, &index, entity, &mut errors);
        validate_entity_hierarchy(model, root_id, entity, &mut errors);
    }

    validate_openings_on_walls(&index, &mut errors);
    validate_openings_on_planar_hosts(&index, &mut errors);
    validate_unique_phase_orders(&index, &mut errors);

    errors.sort_by(|a, b| {
        a.entity_id
            .cmp(&b.entity_id)
            .then_with(|| a.field.cmp(&b.field))
            .then_with(|| a.code.cmp(&b.code))
            .then_with(|| a.message.cmp(&b.message))
    });

    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

fn validate_meta(
    model: &BimboModel,
    eid: &str,
    meta: &EntityMeta,
    errors: &mut Vec<ValidationError>,
) {
    if let Some(ref mark) = meta.mark {
        if !validate_short_text(mark, 64) {
            errors.push(ValidationError::new(
                ValidationErrorCode::InvalidMark,
                Some(eid),
                Some("mark"),
                "mark must be 1..=64 non-control characters",
            ));
        }
    }
    if let Some(ref phase) = meta.phase {
        let created_order = match model
            .entities
            .get(&phase.created_phase_id)
            .map(|a| a.as_ref())
        {
            None => {
                errors.push(ValidationError::new(
                    ValidationErrorCode::DanglingRef,
                    Some(eid),
                    Some("phase.createdPhaseId"),
                    format!("referenced Phase '{}' not found", phase.created_phase_id),
                ));
                None
            }
            Some(Entity::Phase(p)) => Some(p.order),
            Some(other) => {
                errors.push(ValidationError::new(
                    ValidationErrorCode::WrongRefType,
                    Some(eid),
                    Some("phase.createdPhaseId"),
                    format!(
                        "expected Phase for '{}', got {:?}",
                        phase.created_phase_id,
                        other.entity_type()
                    ),
                ));
                None
            }
        };
        if let Some(ref dem_id) = phase.demolished_phase_id {
            match model.entities.get(dem_id).map(|a| a.as_ref()) {
                None => errors.push(ValidationError::new(
                    ValidationErrorCode::DanglingRef,
                    Some(eid),
                    Some("phase.demolishedPhaseId"),
                    format!("referenced Phase '{dem_id}' not found"),
                )),
                Some(Entity::Phase(dp)) => {
                    if let Some(co) = created_order {
                        if dp.order <= co {
                            errors.push(ValidationError::new(
                                ValidationErrorCode::PhaseDemolishedBeforeCreated,
                                Some(eid),
                                Some("phase.demolishedPhaseId"),
                                format!(
                                    "demolished phase order ({}) must be > created phase order ({co})",
                                    dp.order
                                ),
                            ));
                        }
                    }
                }
                Some(other) => errors.push(ValidationError::new(
                    ValidationErrorCode::WrongRefType,
                    Some(eid),
                    Some("phase.demolishedPhaseId"),
                    format!(
                        "expected Phase for '{dem_id}', got {:?}",
                        other.entity_type()
                    ),
                )),
            }
        }
    }
    for (i, c) in meta.classification.iter().enumerate() {
        if !validate_short_text(&c.code, 128) {
            errors.push(ValidationError::new(
                ValidationErrorCode::InvalidName,
                Some(eid),
                Some(&format!("classification[{i}].code")),
                "classification code must be non-empty without control characters",
            ));
        }
    }
}

fn check_finite(
    value: f64,
    entity_id: &str,
    field: &str,
    errors: &mut Vec<ValidationError>,
) -> bool {
    if value.is_finite() {
        true
    } else {
        errors.push(ValidationError::new(
            ValidationErrorCode::NonFiniteNumber,
            Some(entity_id),
            Some(field),
            format!("{field} must be finite"),
        ));
        false
    }
}

fn check_positive(
    value: f64,
    entity_id: &str,
    field: &str,
    errors: &mut Vec<ValidationError>,
) -> bool {
    if check_finite(value, entity_id, field, errors) {
        if value <= 0.0 {
            errors.push(ValidationError::new(
                ValidationErrorCode::OutOfRange,
                Some(entity_id),
                Some(field),
                format!("{field} must be > 0"),
            ));
            return false;
        }
        true
    } else {
        false
    }
}

fn check_point2_finite(
    p: Point2,
    entity_id: &str,
    field: &str,
    errors: &mut Vec<ValidationError>,
) -> bool {
    if p[0].is_finite() && p[1].is_finite() {
        true
    } else {
        errors.push(ValidationError::new(
            ValidationErrorCode::NonFiniteNumber,
            Some(entity_id),
            Some(field),
            format!("{field} coordinates must be finite"),
        ));
        false
    }
}

fn check_point3_finite(
    p: Point3,
    entity_id: &str,
    field: &str,
    errors: &mut Vec<ValidationError>,
) -> bool {
    if p[0].is_finite() && p[1].is_finite() && p[2].is_finite() {
        true
    } else {
        errors.push(ValidationError::new(
            ValidationErrorCode::NonFiniteNumber,
            Some(entity_id),
            Some(field),
            format!("{field} coordinates must be finite"),
        ));
        false
    }
}

fn check_material_ref(
    model: &BimboModel,
    entity_id: &str,
    field: &str,
    mat_id: &str,
    errors: &mut Vec<ValidationError>,
) {
    match model.entities.get(mat_id).map(|a| a.as_ref()) {
        None => errors.push(ValidationError::new(
            ValidationErrorCode::DanglingRef,
            Some(entity_id),
            Some(field),
            format!("referenced Material '{mat_id}' not found"),
        )),
        Some(Entity::Material(_)) => {}
        Some(other) => errors.push(ValidationError::new(
            ValidationErrorCode::WrongRefType,
            Some(entity_id),
            Some(field),
            format!(
                "expected Material for '{mat_id}', got {:?}",
                other.entity_type()
            ),
        )),
    }
}

fn check_assembly_ref(
    model: &BimboModel,
    entity_id: &str,
    field: &str,
    type_id: &str,
    allowed_usages: &[AssemblyUsage],
    errors: &mut Vec<ValidationError>,
) {
    match model.entities.get(type_id).map(|a| a.as_ref()) {
        None => errors.push(ValidationError::new(
            ValidationErrorCode::DanglingRef,
            Some(entity_id),
            Some(field),
            format!("referenced AssemblyType '{type_id}' not found"),
        )),
        Some(Entity::AssemblyType(at)) => {
            if !allowed_usages.contains(&at.usage) {
                errors.push(ValidationError::new(
                    ValidationErrorCode::InvalidAssemblyUsage,
                    Some(entity_id),
                    Some(field),
                    format!(
                        "AssemblyType '{type_id}' has usage {:?}, expected one of {allowed_usages:?}",
                        at.usage
                    ),
                ));
            }
        }
        Some(other) => errors.push(ValidationError::new(
            ValidationErrorCode::WrongRefType,
            Some(entity_id),
            Some(field),
            format!(
                "expected AssemblyType for '{type_id}', got {:?}",
                other.entity_type()
            ),
        )),
    }
}

fn check_profile_ref(
    model: &BimboModel,
    entity_id: &str,
    field: &str,
    type_id: &str,
    allowed_usages: &[ProfileUsage],
    errors: &mut Vec<ValidationError>,
) {
    match model.entities.get(type_id).map(|a| a.as_ref()) {
        None => errors.push(ValidationError::new(
            ValidationErrorCode::DanglingRef,
            Some(entity_id),
            Some(field),
            format!("referenced ProfileType '{type_id}' not found"),
        )),
        Some(Entity::ProfileType(pt)) => {
            if !allowed_usages.contains(&pt.usage) {
                errors.push(ValidationError::new(
                    ValidationErrorCode::InvalidProfileUsage,
                    Some(entity_id),
                    Some(field),
                    format!(
                        "ProfileType '{type_id}' has usage {:?}, expected one of {allowed_usages:?}",
                        pt.usage
                    ),
                ));
            }
        }
        Some(other) => errors.push(ValidationError::new(
            ValidationErrorCode::WrongRefType,
            Some(entity_id),
            Some(field),
            format!(
                "expected ProfileType for '{type_id}', got {:?}",
                other.entity_type()
            ),
        )),
    }
}

fn validate_layers(
    model: &BimboModel,
    entity_id: &str,
    layers: &[MaterialLayer],
    errors: &mut Vec<ValidationError>,
) {
    if layers.is_empty() {
        errors.push(ValidationError::new(
            ValidationErrorCode::EmptyLayers,
            Some(entity_id),
            Some("layers"),
            "layers must be non-empty",
        ));
        return;
    }

    for (idx, layer) in layers.iter().enumerate() {
        let thickness_field = format!("layers[{idx}].thickness");
        check_positive(layer.thickness, entity_id, &thickness_field, errors);
        let mat_field = format!("layers[{idx}].materialId");
        check_material_ref(model, entity_id, &mat_field, &layer.material_id, errors);
    }
}

fn validate_curve2(
    eid: &str,
    field: &str,
    curve: &Curve2,
    errors: &mut Vec<ValidationError>,
) -> bool {
    match *curve {
        Curve2::Line { start, end } => {
            let s_ok = check_point2_finite(start, eid, &format!("{field}.start"), errors);
            let e_ok = check_point2_finite(end, eid, &format!("{field}.end"), errors);
            if s_ok && e_ok && dist2(start, end) <= MIN_SEGMENT_LEN {
                errors.push(ValidationError::new(
                    ValidationErrorCode::DegenerateSegment,
                    Some(eid),
                    Some(field),
                    format!("curve length must be > {MIN_SEGMENT_LEN}"),
                ));
                return false;
            }
            s_ok && e_ok
        }
        Curve2::Arc { start, end, bulge } => {
            let s_ok = check_point2_finite(start, eid, &format!("{field}.start"), errors);
            let e_ok = check_point2_finite(end, eid, &format!("{field}.end"), errors);
            let b_ok = check_finite(bulge, eid, &format!("{field}.bulge"), errors);
            let mut ok = s_ok && e_ok && b_ok;
            if s_ok && e_ok && dist2(start, end) <= MIN_SEGMENT_LEN {
                errors.push(ValidationError::new(
                    ValidationErrorCode::DegenerateSegment,
                    Some(eid),
                    Some(field),
                    format!("arc chord length must be > {MIN_SEGMENT_LEN}"),
                ));
                ok = false;
            }
            if b_ok && (bulge.abs() <= EPS || bulge.abs() > MAX_ARC_BULGE) {
                errors.push(ValidationError::new(
                    ValidationErrorCode::InvalidArcBulge,
                    Some(eid),
                    Some(&format!("{field}.bulge")),
                    format!("arc bulge |{bulge}| must be in ({EPS}, {MAX_ARC_BULGE}]"),
                ));
                ok = false;
            }
            ok
        }
    }
}

fn validate_curve3(
    eid: &str,
    field: &str,
    curve: &Curve3,
    errors: &mut Vec<ValidationError>,
) -> bool {
    match *curve {
        Curve3::Line { start, end } => {
            let s_ok = check_point3_finite(start, eid, &format!("{field}.start"), errors);
            let e_ok = check_point3_finite(end, eid, &format!("{field}.end"), errors);
            if s_ok && e_ok && dist3(start, end) <= MIN_SEGMENT_LEN {
                errors.push(ValidationError::new(
                    ValidationErrorCode::DegenerateSegment,
                    Some(eid),
                    Some(field),
                    format!("3D curve length must be > {MIN_SEGMENT_LEN}"),
                ));
                return false;
            }
            s_ok && e_ok
        }
        Curve3::Arc { start, mid, end } => {
            let s_ok = check_point3_finite(start, eid, &format!("{field}.start"), errors);
            let m_ok = check_point3_finite(mid, eid, &format!("{field}.mid"), errors);
            let e_ok = check_point3_finite(end, eid, &format!("{field}.end"), errors);
            if !(s_ok && m_ok && e_ok) {
                return false;
            }
            if curve.arc3_frame().is_none() {
                errors.push(ValidationError::new(
                    ValidationErrorCode::DegenerateSegment,
                    Some(eid),
                    Some(field),
                    "3D arc points must be distinct and non-collinear",
                ));
                return false;
            }
            true
        }
    }
}

fn validate_curve_loop_ring(
    eid: &str,
    field: &str,
    curves: &[Curve2],
    errors: &mut Vec<ValidationError>,
) -> bool {
    let all_lines = curves.iter().all(|c| matches!(c, Curve2::Line { .. }));
    let min_curves = if all_lines { 3 } else { 2 };
    if curves.len() < min_curves {
        errors.push(ValidationError::new(
            ValidationErrorCode::InvalidPolygon,
            Some(eid),
            Some(field),
            format!(
                "curve loop requires at least {min_curves} segments, found {}",
                curves.len()
            ),
        ));
        return false;
    }

    let mut all_valid = true;
    for (i, c) in curves.iter().enumerate() {
        if !validate_curve2(eid, &format!("{field}[{i}]"), c, errors) {
            all_valid = false;
        }
    }
    if !all_valid {
        return false;
    }

    for i in 0..curves.len() {
        let next = (i + 1) % curves.len();
        if dist2(curves[i].end(), curves[next].start()) > EPS {
            errors.push(ValidationError::new(
                ValidationErrorCode::DiscontinuousCurveLoop,
                Some(eid),
                Some(&format!("{field}[{i}]")),
                "curve loop segment end does not match next segment start within EPS",
            ));
            return false;
        }
    }
    true
}

fn validate_region(eid: &str, field: &str, region: &Region2, errors: &mut Vec<ValidationError>) {
    match region {
        Region2::Polygon(poly) => validate_polygon(eid, field, poly, errors),
        Region2::Curved(loop2) => {
            let outer_ok =
                validate_curve_loop_ring(eid, &format!("{field}.outer"), &loop2.outer, errors);
            let mut holes_ok = true;
            for (i, h) in loop2.holes.iter().enumerate() {
                if !validate_curve_loop_ring(eid, &format!("{field}.holes[{i}]"), h, errors) {
                    holes_ok = false;
                }
            }
            if outer_ok && holes_ok {
                let sampled = loop2.to_polygon(0.01);
                validate_polygon(eid, field, &sampled, errors);
            }
        }
    }
}

fn validate_profile(eid: &str, field: &str, profile: &Profile2, errors: &mut Vec<ValidationError>) {
    match profile {
        Profile2::Rect { width, height } => {
            check_positive(*width, eid, &format!("{field}.width"), errors);
            check_positive(*height, eid, &format!("{field}.height"), errors);
        }
        Profile2::Circle { radius } => {
            check_positive(*radius, eid, &format!("{field}.radius"), errors);
        }
        Profile2::HollowRect {
            width,
            height,
            wall_thickness,
        } => {
            let w_ok = check_positive(*width, eid, &format!("{field}.width"), errors);
            let h_ok = check_positive(*height, eid, &format!("{field}.height"), errors);
            let t_ok = check_positive(
                *wall_thickness,
                eid,
                &format!("{field}.wallThickness"),
                errors,
            );
            if w_ok && h_ok && t_ok && 2.0 * wall_thickness >= width.min(*height) {
                errors.push(ValidationError::new(
                    ValidationErrorCode::OutOfRange,
                    Some(eid),
                    Some(&format!("{field}.wallThickness")),
                    "2 * wallThickness must be < min(width, height)",
                ));
            }
        }
        Profile2::Pipe {
            outer_diameter,
            wall_thickness,
        } => {
            let d_ok = check_positive(
                *outer_diameter,
                eid,
                &format!("{field}.outerDiameter"),
                errors,
            );
            let t_ok = check_positive(
                *wall_thickness,
                eid,
                &format!("{field}.wallThickness"),
                errors,
            );
            if d_ok && t_ok && 2.0 * wall_thickness >= *outer_diameter {
                errors.push(ValidationError::new(
                    ValidationErrorCode::OutOfRange,
                    Some(eid),
                    Some(&format!("{field}.wallThickness")),
                    "2 * wallThickness must be < outerDiameter",
                ));
            }
        }
        Profile2::IShape {
            width,
            height,
            web_thickness,
            flange_thickness,
            fillet_radius,
        } => {
            let w_ok = check_positive(*width, eid, &format!("{field}.width"), errors);
            let h_ok = check_positive(*height, eid, &format!("{field}.height"), errors);
            let wt_ok = check_positive(
                *web_thickness,
                eid,
                &format!("{field}.webThickness"),
                errors,
            );
            let ft_ok = check_positive(
                *flange_thickness,
                eid,
                &format!("{field}.flangeThickness"),
                errors,
            );
            if w_ok && wt_ok && web_thickness >= width {
                errors.push(ValidationError::new(
                    ValidationErrorCode::OutOfRange,
                    Some(eid),
                    Some(&format!("{field}.webThickness")),
                    "webThickness must be < width",
                ));
            }
            if h_ok && ft_ok && 2.0 * flange_thickness >= *height {
                errors.push(ValidationError::new(
                    ValidationErrorCode::OutOfRange,
                    Some(eid),
                    Some(&format!("{field}.flangeThickness")),
                    "2 * flangeThickness must be < height",
                ));
            }
            if let Some(fr) = fillet_radius {
                if check_finite(*fr, eid, &format!("{field}.filletRadius"), errors) && *fr < 0.0 {
                    errors.push(ValidationError::new(
                        ValidationErrorCode::OutOfRange,
                        Some(eid),
                        Some(&format!("{field}.filletRadius")),
                        "filletRadius must be >= 0",
                    ));
                }
            }
        }
        Profile2::CShape {
            width,
            height,
            web_thickness,
            flange_thickness,
        } => {
            let w_ok = check_positive(*width, eid, &format!("{field}.width"), errors);
            let h_ok = check_positive(*height, eid, &format!("{field}.height"), errors);
            let wt_ok = check_positive(
                *web_thickness,
                eid,
                &format!("{field}.webThickness"),
                errors,
            );
            let ft_ok = check_positive(
                *flange_thickness,
                eid,
                &format!("{field}.flangeThickness"),
                errors,
            );
            if w_ok && wt_ok && web_thickness >= width {
                errors.push(ValidationError::new(
                    ValidationErrorCode::OutOfRange,
                    Some(eid),
                    Some(&format!("{field}.webThickness")),
                    "webThickness must be < width",
                ));
            }
            if h_ok && ft_ok && 2.0 * flange_thickness >= *height {
                errors.push(ValidationError::new(
                    ValidationErrorCode::OutOfRange,
                    Some(eid),
                    Some(&format!("{field}.flangeThickness")),
                    "2 * flangeThickness must be < height",
                ));
            }
        }
        Profile2::LShape {
            width,
            height,
            thickness,
        } => {
            let w_ok = check_positive(*width, eid, &format!("{field}.width"), errors);
            let h_ok = check_positive(*height, eid, &format!("{field}.height"), errors);
            let t_ok = check_positive(*thickness, eid, &format!("{field}.thickness"), errors);
            if w_ok && h_ok && t_ok && *thickness >= width.min(*height) {
                errors.push(ValidationError::new(
                    ValidationErrorCode::OutOfRange,
                    Some(eid),
                    Some(&format!("{field}.thickness")),
                    "thickness must be < min(width, height)",
                ));
            }
        }
        Profile2::TShape {
            width,
            height,
            web_thickness,
            flange_thickness,
        } => {
            let w_ok = check_positive(*width, eid, &format!("{field}.width"), errors);
            let h_ok = check_positive(*height, eid, &format!("{field}.height"), errors);
            let wt_ok = check_positive(
                *web_thickness,
                eid,
                &format!("{field}.webThickness"),
                errors,
            );
            let ft_ok = check_positive(
                *flange_thickness,
                eid,
                &format!("{field}.flangeThickness"),
                errors,
            );
            if w_ok && wt_ok && web_thickness >= width {
                errors.push(ValidationError::new(
                    ValidationErrorCode::OutOfRange,
                    Some(eid),
                    Some(&format!("{field}.webThickness")),
                    "webThickness must be < width",
                ));
            }
            if h_ok && ft_ok && flange_thickness >= height {
                errors.push(ValidationError::new(
                    ValidationErrorCode::OutOfRange,
                    Some(eid),
                    Some(&format!("{field}.flangeThickness")),
                    "flangeThickness must be < height",
                ));
            }
        }
        Profile2::Custom { region } => {
            validate_region(eid, &format!("{field}.region"), region, errors);
        }
    }
}

fn validate_grid_rule(
    eid: &str,
    field: &str,
    rule: &GridLayoutRule,
    errors: &mut Vec<ValidationError>,
) {
    match *rule {
        GridLayoutRule::FixedDistance { spacing } => {
            check_positive(spacing, eid, &format!("{field}.spacing"), errors);
        }
        GridLayoutRule::FixedCount { count } => {
            if count == 0 {
                errors.push(ValidationError::new(
                    ValidationErrorCode::OutOfRange,
                    Some(eid),
                    Some(&format!("{field}.count")),
                    "count must be >= 1",
                ));
            }
        }
        GridLayoutRule::MaxSpacing { max } => {
            check_positive(max, eid, &format!("{field}.max"), errors);
        }
    }
}

fn validate_vertical_span(
    model: &BimboModel,
    index: &ModelIndex<'_>,
    eid: &str,
    base_offset: f64,
    span: &VerticalSpan,
    errors: &mut Vec<ValidationError>,
) {
    let base_ok = check_finite(base_offset, eid, "baseOffset", errors);
    match span {
        VerticalSpan::Fixed { height } => {
            check_positive(*height, eid, "span.height", errors);
        }
        VerticalSpan::ToStorey {
            top_storey_id,
            top_offset,
        } => {
            let off_ok = check_finite(*top_offset, eid, "span.topOffset", errors);
            match model.entities.get(top_storey_id).map(|a| a.as_ref()) {
                None => {
                    errors.push(ValidationError::new(
                        ValidationErrorCode::DanglingRef,
                        Some(eid),
                        Some("span.topStoreyId"),
                        format!("referenced top Storey '{top_storey_id}' not found"),
                    ));
                    return;
                }
                Some(Entity::Storey(_)) => {}
                Some(other) => {
                    errors.push(ValidationError::new(
                        ValidationErrorCode::WrongRefType,
                        Some(eid),
                        Some("span.topStoreyId"),
                        format!(
                            "expected Storey for '{top_storey_id}', got {:?}",
                            other.entity_type()
                        ),
                    ));
                    return;
                }
            }

            let Some(base_storey_id) = index.storey_of(eid) else {
                return;
            };
            if base_storey_id == top_storey_id.as_str() {
                errors.push(ValidationError::new(
                    ValidationErrorCode::SpanSelfStorey,
                    Some(eid),
                    Some("span.topStoreyId"),
                    "ToStorey span cannot reference the entity's own base Storey",
                ));
                return;
            }
            if index.building_of(base_storey_id) != index.building_of(top_storey_id) {
                errors.push(ValidationError::new(
                    ValidationErrorCode::SpanCrossBuilding,
                    Some(eid),
                    Some("span.topStoreyId"),
                    "ToStorey span must target a Storey within the same Building",
                ));
                return;
            }
            if base_ok && off_ok {
                if let Some(h) = index.resolve_vertical_span(base_storey_id, base_offset, span) {
                    if h <= EPS {
                        errors.push(ValidationError::new(
                            ValidationErrorCode::NonPositiveResolvedHeight,
                            Some(eid),
                            Some("span"),
                            format!("resolved span height must be > {EPS} (got {h:.6})"),
                        ));
                    }
                }
            }
        }
    }
}

fn validate_entity_fields(
    model: &BimboModel,
    index: &ModelIndex<'_>,
    entity: &Entity,
    errors: &mut Vec<ValidationError>,
) {
    let eid = entity.id();
    match entity {
        Entity::Site(site) => {
            if let Some(world) = &site.world {
                if check_finite(world.latitude, eid, "world.latitude", errors)
                    && !(-90.0..=90.0).contains(&world.latitude)
                {
                    errors.push(ValidationError::new(
                        ValidationErrorCode::OutOfRange,
                        Some(eid),
                        Some("world.latitude"),
                        "latitude must be in [-90, 90]",
                    ));
                }
                if check_finite(world.longitude, eid, "world.longitude", errors)
                    && !(-180.0..=180.0).contains(&world.longitude)
                {
                    errors.push(ValidationError::new(
                        ValidationErrorCode::OutOfRange,
                        Some(eid),
                        Some("world.longitude"),
                        "longitude must be in [-180, 180]",
                    ));
                }
                check_finite(world.elevation, eid, "world.elevation", errors);
                check_finite(world.true_north_rad, eid, "world.trueNorthRad", errors);
            }
            if let Some(boundary) = &site.boundary {
                validate_region(eid, "boundary", boundary, errors);
            }
        }
        Entity::Building(bldg) => {
            check_point3_finite(bldg.placement.position, eid, "placement.position", errors);
            check_finite(
                bldg.placement.rotation_z,
                eid,
                "placement.rotationZ",
                errors,
            );
        }
        Entity::Section(sec) => {
            check_point3_finite(sec.placement.position, eid, "placement.position", errors);
            check_finite(sec.placement.rotation_z, eid, "placement.rotationZ", errors);
            if let Some(ref code) = sec.section_code {
                if !validate_short_text(code, 64) {
                    errors.push(ValidationError::new(
                        ValidationErrorCode::InvalidName,
                        Some(eid),
                        Some("sectionCode"),
                        "sectionCode must be 1..=64 non-control characters",
                    ));
                }
            }
        }
        Entity::Storey(storey) => {
            check_finite(storey.elevation, eid, "elevation", errors);
            check_positive(storey.height, eid, "height", errors);
        }
        Entity::GridAxis(axis) => {
            validate_curve2(eid, "curve", &axis.curve, errors);
        }
        Entity::Space(space) => {
            check_finite(space.base_offset, eid, "baseOffset", errors);
            check_positive(space.height, eid, "height", errors);
            if let Some(ref num) = space.number {
                if !validate_short_text(num, 64) {
                    errors.push(ValidationError::new(
                        ValidationErrorCode::InvalidName,
                        Some(eid),
                        Some("number"),
                        "space number must be 1..=64 non-control characters",
                    ));
                }
            }
            validate_region(eid, "geometry", &space.geometry, errors);
            if !space.boundary_walls.is_empty() {
                if let Err(message) = crate::boundary::check(index.model(), space) {
                    errors.push(ValidationError::new(
                        ValidationErrorCode::InvalidPolygon,
                        Some(eid),
                        Some("boundaryWalls"),
                        message,
                    ));
                }
            }
        }
        Entity::Zone(zone) => {
            if zone.space_ids.is_empty() {
                errors.push(ValidationError::new(
                    ValidationErrorCode::EmptyCollection,
                    Some(eid),
                    Some("spaceIds"),
                    "zone.spaceIds must be non-empty",
                ));
            }
            if let Some(ref c) = zone.color {
                if !is_valid_hex_color(c) {
                    errors.push(ValidationError::new(
                        ValidationErrorCode::InvalidColor,
                        Some(eid),
                        Some("color"),
                        format!("invalid hex color '{c}', expected #RRGGBB"),
                    ));
                }
            }
            let zone_bldg = index.building_of(eid);
            let mut seen = BTreeSet::new();
            for (i, sid) in zone.space_ids.iter().enumerate() {
                let field = format!("spaceIds[{i}]");
                if !seen.insert(sid.as_str()) {
                    errors.push(ValidationError::new(
                        ValidationErrorCode::DuplicateRefInList,
                        Some(eid),
                        Some(&field),
                        format!("duplicate spaceId '{sid}' in zone"),
                    ));
                    continue;
                }
                match model.entities.get(sid).map(|a| a.as_ref()) {
                    None => errors.push(ValidationError::new(
                        ValidationErrorCode::DanglingRef,
                        Some(eid),
                        Some(&field),
                        format!("referenced Space '{sid}' not found"),
                    )),
                    Some(Entity::Space(_)) => {
                        if zone_bldg.is_some() && index.building_of(sid) != zone_bldg {
                            errors.push(ValidationError::new(
                                ValidationErrorCode::ZoneCrossBuilding,
                                Some(eid),
                                Some(&field),
                                format!(
                                    "Space '{sid}' does not belong to the same Building as Zone"
                                ),
                            ));
                        }
                    }
                    Some(other) => errors.push(ValidationError::new(
                        ValidationErrorCode::WrongRefType,
                        Some(eid),
                        Some(&field),
                        format!("expected Space for '{sid}', got {:?}", other.entity_type()),
                    )),
                }
            }
        }
        Entity::Material(mat) => {
            if !is_valid_hex_color(&mat.color) {
                errors.push(ValidationError::new(
                    ValidationErrorCode::InvalidColor,
                    Some(eid),
                    Some("color"),
                    format!("invalid hex color '{}', expected #RRGGBB", mat.color),
                ));
            }
            if check_finite(mat.opacity, eid, "opacity", errors)
                && !(0.0..=1.0).contains(&mat.opacity)
            {
                errors.push(ValidationError::new(
                    ValidationErrorCode::OutOfRange,
                    Some(eid),
                    Some("opacity"),
                    "opacity must be in [0, 1]",
                ));
            }
            if let Some(density) = mat.density_kg_m3 {
                check_positive(density, eid, "densityKgM3", errors);
            }
            if let Some(lambda) = mat.thermal_conductivity_wmk {
                check_positive(lambda, eid, "thermalConductivityWmk", errors);
            }
        }
        Entity::AssemblyType(at) => {
            validate_layers(model, eid, &at.layers, errors);
            if let Some(rw) = at.acoustic_rw_db {
                check_positive(rw, eid, "acousticRwDb", errors);
            }
        }
        Entity::ProfileType(pt) => {
            validate_profile(eid, "profile", &pt.profile, errors);
            check_material_ref(model, eid, "materialId", &pt.material_id, errors);
            if let Some(r) = pt.roughness_m {
                if check_finite(r, eid, "roughnessM", errors) && r < 0.0 {
                    errors.push(ValidationError::new(
                        ValidationErrorCode::OutOfRange,
                        Some(eid),
                        Some("roughnessM"),
                        "roughnessM must be >= 0",
                    ));
                }
            }
            if let Some(ref ins) = pt.insulation_material_id {
                check_material_ref(model, eid, "insulationMaterialId", ins, errors);
            }
        }
        Entity::OpeningType(ot) => {
            check_positive(ot.default_width, eid, "defaultWidth", errors);
            check_positive(ot.default_height, eid, "defaultHeight", errors);
            if check_finite(ot.default_sill, eid, "defaultSill", errors) && ot.default_sill < 0.0 {
                errors.push(ValidationError::new(
                    ValidationErrorCode::OutOfRange,
                    Some(eid),
                    Some("defaultSill"),
                    "defaultSill must be >= 0",
                ));
            }
            if let Some(ref m) = ot.frame_material_id {
                check_material_ref(model, eid, "frameMaterialId", m, errors);
            }
            if let Some(ref m) = ot.panel_material_id {
                check_material_ref(model, eid, "panelMaterialId", m, errors);
            }
            if let Some(ref fid) = ot.family_type_id {
                match model.entities.get(fid).map(|a| a.as_ref()) {
                    None => errors.push(ValidationError::new(
                        ValidationErrorCode::DanglingRef,
                        Some(eid),
                        Some("familyTypeId"),
                        format!("referenced FamilyType '{fid}' not found"),
                    )),
                    Some(Entity::FamilyType(ft)) => {
                        if !matches!(
                            ft.category,
                            ComponentCategory::DoorAssembly
                                | ComponentCategory::WindowAssembly
                                | ComponentCategory::Generic
                        ) {
                            errors.push(ValidationError::new(
                                ValidationErrorCode::WrongRefType,
                                Some(eid),
                                Some("familyTypeId"),
                                format!(
                                    "OpeningType familyTypeId must have DoorAssembly, WindowAssembly, or Generic category, got {:?}",
                                    ft.category
                                ),
                            ));
                        }
                    }
                    Some(other) => errors.push(ValidationError::new(
                        ValidationErrorCode::WrongRefType,
                        Some(eid),
                        Some("familyTypeId"),
                        format!(
                            "expected FamilyType for '{fid}', got {:?}",
                            other.entity_type()
                        ),
                    )),
                }
            }
            if let Some(u) = ot.u_value_wm2k {
                check_positive(u, eid, "uValueWm2k", errors);
            }
            if let Some(rw) = ot.acoustic_rw_db {
                check_positive(rw, eid, "acousticRwDb", errors);
            }
        }
        Entity::CurtainWallType(cwt) => {
            validate_grid_rule(eid, "uGrid", &cwt.u_grid, errors);
            validate_grid_rule(eid, "vGrid", &cwt.v_grid, errors);
            check_profile_ref(
                model,
                eid,
                "mullionProfileId",
                &cwt.mullion_profile_id,
                &[ProfileUsage::Mullion],
                errors,
            );
            check_profile_ref(
                model,
                eid,
                "transomProfileId",
                &cwt.transom_profile_id,
                &[ProfileUsage::Mullion],
                errors,
            );
            check_assembly_ref(
                model,
                eid,
                "panelAssemblyId",
                &cwt.panel_assembly_id,
                &[AssemblyUsage::Wall, AssemblyUsage::Covering],
                errors,
            );
        }
        Entity::StairType(st) => {
            check_positive(st.min_tread, eid, "minTread", errors);
            check_positive(st.max_riser, eid, "maxRiser", errors);
            check_positive(st.waist_thickness, eid, "waistThickness", errors);
            check_material_ref(model, eid, "materialId", &st.material_id, errors);
            if let Some(ref rp) = st.default_railing_profile_id {
                check_profile_ref(
                    model,
                    eid,
                    "defaultRailingProfileId",
                    rp,
                    &[ProfileUsage::Railing],
                    errors,
                );
            }
        }
        Entity::FamilyType(ft) => {
            validate_shape_asset(model, eid, "shape", &ft.shape, errors);
            let mut seen_conn = BTreeSet::new();
            for (i, conn) in ft.connectors.iter().enumerate() {
                validate_connector_def(eid, i, conn, &mut seen_conn, errors);
            }
        }
        Entity::Wall(wall) => {
            check_assembly_ref(
                model,
                eid,
                "typeId",
                &wall.type_id,
                &[AssemblyUsage::Wall],
                errors,
            );
            validate_curve2(eid, "curve", &wall.curve, errors);
            validate_vertical_span(model, index, eid, wall.base_offset, &wall.span, errors);
            if check_finite(wall.slant_rad, eid, "slantRad", errors)
                && wall.slant_rad.abs() >= std::f64::consts::FRAC_PI_4
            {
                errors.push(ValidationError::new(
                    ValidationErrorCode::OutOfRange,
                    Some(eid),
                    Some("slantRad"),
                    "|slantRad| must be < pi/4",
                ));
            }
        }
        Entity::Opening(opening) => {
            if let Some(ref tid) = opening.type_id {
                match model.entities.get(tid).map(|a| a.as_ref()) {
                    None => errors.push(ValidationError::new(
                        ValidationErrorCode::DanglingRef,
                        Some(eid),
                        Some("typeId"),
                        format!("referenced OpeningType '{tid}' not found"),
                    )),
                    Some(Entity::OpeningType(ot)) => {
                        if ot.kind != opening.kind {
                            errors.push(ValidationError::new(
                                ValidationErrorCode::OpeningKindMismatch,
                                Some(eid),
                                Some("kind"),
                                format!(
                                    "Opening kind {:?} does not match OpeningType '{tid}' kind {:?}",
                                    opening.kind, ot.kind
                                ),
                            ));
                        }
                    }
                    Some(other) => errors.push(ValidationError::new(
                        ValidationErrorCode::WrongRefType,
                        Some(eid),
                        Some("typeId"),
                        format!(
                            "expected OpeningType for '{tid}', got {:?}",
                            other.entity_type()
                        ),
                    )),
                }
            }
            let parent_ty = opening
                .parent
                .as_deref()
                .and_then(|pid| model.entities.get(pid))
                .map(|a| a.entity_type());
            match &opening.placement {
                OpeningPlacement::Wall {
                    offset_along_axis,
                    sill_height,
                    width,
                    height,
                } => {
                    if let Some(pty) = parent_ty {
                        if pty != EntityType::Wall {
                            errors.push(ValidationError::new(
                                ValidationErrorCode::OpeningPlacementMismatch,
                                Some(eid),
                                Some("placement"),
                                format!("Wall opening placement requires Wall parent, got {pty:?}"),
                            ));
                        }
                    }
                    if check_finite(*offset_along_axis, eid, "placement.offsetAlongAxis", errors)
                        && *offset_along_axis < 0.0
                    {
                        errors.push(ValidationError::new(
                            ValidationErrorCode::OutOfRange,
                            Some(eid),
                            Some("placement.offsetAlongAxis"),
                            "offsetAlongAxis must be >= 0",
                        ));
                    }
                    if check_finite(*sill_height, eid, "placement.sillHeight", errors)
                        && *sill_height < 0.0
                    {
                        errors.push(ValidationError::new(
                            ValidationErrorCode::OutOfRange,
                            Some(eid),
                            Some("placement.sillHeight"),
                            "sillHeight must be >= 0",
                        ));
                    }
                    check_positive(*width, eid, "placement.width", errors);
                    check_positive(*height, eid, "placement.height", errors);
                }
                OpeningPlacement::Planar { geometry } => {
                    if let Some(pty) = parent_ty {
                        if !matches!(pty, EntityType::Slab | EntityType::Roof) {
                            errors.push(ValidationError::new(
                                ValidationErrorCode::OpeningPlacementMismatch,
                                Some(eid),
                                Some("placement"),
                                format!(
                                    "Planar opening placement requires Slab or Roof parent, got {pty:?}"
                                ),
                            ));
                        }
                    }
                    validate_region(eid, "placement.geometry", geometry, errors);
                }
            }
        }
        Entity::Slab(slab) => {
            check_assembly_ref(
                model,
                eid,
                "typeId",
                &slab.type_id,
                &[
                    AssemblyUsage::Slab,
                    AssemblyUsage::Ceiling,
                    AssemblyUsage::Roof,
                ],
                errors,
            );
            check_finite(slab.elevation_offset, eid, "elevationOffset", errors);
            if let Some(slope) = slab.slope {
                check_point2_finite(slope.origin, eid, "slope.origin", errors);
                if check_point2_finite(slope.direction, eid, "slope.direction", errors) {
                    let len = slope.direction[0].hypot(slope.direction[1]);
                    if (len - 1.0).abs() > 1e-3 {
                        errors.push(ValidationError::new(
                            ValidationErrorCode::OutOfRange,
                            Some(eid),
                            Some("slope.direction"),
                            "slope.direction must be a unit vector",
                        ));
                    }
                }
                if check_finite(slope.grade, eid, "slope.grade", errors) && slope.grade.abs() > 2.0
                {
                    errors.push(ValidationError::new(
                        ValidationErrorCode::OutOfRange,
                        Some(eid),
                        Some("slope.grade"),
                        "|slope.grade| must be <= 2.0",
                    ));
                }
            }
            validate_region(eid, "geometry", &slab.geometry, errors);
        }
        Entity::Roof(roof) => {
            check_assembly_ref(
                model,
                eid,
                "typeId",
                &roof.type_id,
                &[AssemblyUsage::Roof],
                errors,
            );
            check_finite(roof.elevation_offset, eid, "elevationOffset", errors);
            match &roof.form {
                RoofForm::Footprint {
                    geometry,
                    default_slope_rad,
                    default_overhang,
                    edge_overrides,
                } => {
                    validate_region(eid, "form.geometry", geometry, errors);
                    let max_slope = FRAC_PI_2 * 0.95;
                    if check_finite(*default_slope_rad, eid, "form.defaultSlopeRad", errors)
                        && !(*default_slope_rad >= 0.0 && *default_slope_rad < max_slope)
                    {
                        errors.push(ValidationError::new(
                            ValidationErrorCode::OutOfRange,
                            Some(eid),
                            Some("form.defaultSlopeRad"),
                            "defaultSlopeRad must be in [0, 0.95 * pi/2)",
                        ));
                    }
                    if check_finite(*default_overhang, eid, "form.defaultOverhang", errors)
                        && *default_overhang < 0.0
                    {
                        errors.push(ValidationError::new(
                            ValidationErrorCode::OutOfRange,
                            Some(eid),
                            Some("form.defaultOverhang"),
                            "defaultOverhang must be >= 0",
                        ));
                    }
                    let edge_count = match geometry {
                        Region2::Polygon(p) => p.outer.len(),
                        Region2::Curved(c) => c.outer.len(),
                    };
                    for (i, ov) in edge_overrides.iter().enumerate() {
                        if ov.edge_index >= edge_count {
                            errors.push(ValidationError::new(
                                ValidationErrorCode::InvalidRoofEdgeIndex,
                                Some(eid),
                                Some(&format!("form.edgeOverrides[{i}].edgeIndex")),
                                format!(
                                    "edgeIndex {} out of range (outer edge count = {edge_count})",
                                    ov.edge_index
                                ),
                            ));
                        }
                        if let Some(sr) = ov.slope_rad {
                            if check_finite(
                                sr,
                                eid,
                                &format!("form.edgeOverrides[{i}].slopeRad"),
                                errors,
                            ) && !(sr >= 0.0 && sr < max_slope)
                            {
                                errors.push(ValidationError::new(
                                    ValidationErrorCode::OutOfRange,
                                    Some(eid),
                                    Some(&format!("form.edgeOverrides[{i}].slopeRad")),
                                    "slopeRad must be in [0, 0.95 * pi/2)",
                                ));
                            }
                        }
                        if let Some(oh) = ov.overhang {
                            if check_finite(
                                oh,
                                eid,
                                &format!("form.edgeOverrides[{i}].overhang"),
                                errors,
                            ) && oh < 0.0
                            {
                                errors.push(ValidationError::new(
                                    ValidationErrorCode::OutOfRange,
                                    Some(eid),
                                    Some(&format!("form.edgeOverrides[{i}].overhang")),
                                    "overhang must be >= 0",
                                ));
                            }
                        }
                    }
                }
                RoofForm::Facets { planes } => {
                    if planes.is_empty() {
                        errors.push(ValidationError::new(
                            ValidationErrorCode::EmptyCollection,
                            Some(eid),
                            Some("form.planes"),
                            "roof facets must be non-empty",
                        ));
                    }
                    for (i, facet) in planes.iter().enumerate() {
                        if facet.vertices.len() < 3 {
                            errors.push(ValidationError::new(
                                ValidationErrorCode::InvalidPolygon,
                                Some(eid),
                                Some(&format!("form.planes[{i}].vertices")),
                                "roof facet must have at least 3 vertices",
                            ));
                        }
                        for (vi, &v) in facet.vertices.iter().enumerate() {
                            check_point3_finite(
                                v,
                                eid,
                                &format!("form.planes[{i}].vertices[{vi}]"),
                                errors,
                            );
                        }
                    }
                }
                RoofForm::Freeform { shape } => {
                    validate_shape_asset(model, eid, "form.shape", shape, errors);
                }
            }
        }
        Entity::CurtainWall(cw) => {
            match model.entities.get(&cw.type_id).map(|a| a.as_ref()) {
                None => errors.push(ValidationError::new(
                    ValidationErrorCode::DanglingRef,
                    Some(eid),
                    Some("typeId"),
                    format!("referenced CurtainWallType '{}' not found", cw.type_id),
                )),
                Some(Entity::CurtainWallType(_)) => {}
                Some(other) => errors.push(ValidationError::new(
                    ValidationErrorCode::WrongRefType,
                    Some(eid),
                    Some("typeId"),
                    format!(
                        "expected CurtainWallType for '{}', got {:?}",
                        cw.type_id,
                        other.entity_type()
                    ),
                )),
            }
            validate_curve2(eid, "curve", &cw.curve, errors);
            validate_vertical_span(model, index, eid, cw.base_offset, &cw.span, errors);
            for (i, &u) in cw.overrides.added_u.iter().enumerate() {
                check_finite(u, eid, &format!("overrides.addedU[{i}]"), errors);
            }
            for (i, &v) in cw.overrides.added_v.iter().enumerate() {
                check_finite(v, eid, &format!("overrides.addedV[{i}]"), errors);
            }
            for (i, ov) in cw.overrides.panel_overrides.iter().enumerate() {
                match &ov.replacement {
                    CurtainPanelReplacement::Assembly { assembly_id } => {
                        check_assembly_ref(
                            model,
                            eid,
                            &format!("overrides.panelOverrides[{i}].assemblyId"),
                            assembly_id,
                            &[AssemblyUsage::Wall, AssemblyUsage::Covering],
                            errors,
                        );
                    }
                    CurtainPanelReplacement::Opening { opening_type_id } => {
                        match model.entities.get(opening_type_id).map(|a| a.as_ref()) {
                            None => errors.push(ValidationError::new(
                                ValidationErrorCode::DanglingRef,
                                Some(eid),
                                Some(&format!("overrides.panelOverrides[{i}].openingTypeId")),
                                format!("referenced OpeningType '{opening_type_id}' not found"),
                            )),
                            Some(Entity::OpeningType(_)) => {}
                            Some(other) => errors.push(ValidationError::new(
                                ValidationErrorCode::WrongRefType,
                                Some(eid),
                                Some(&format!("overrides.panelOverrides[{i}].openingTypeId")),
                                format!(
                                    "expected OpeningType for '{opening_type_id}', got {:?}",
                                    other.entity_type()
                                ),
                            )),
                        }
                    }
                    CurtainPanelReplacement::Empty => {}
                }
            }
        }
        Entity::Stair(stair) => {
            match model.entities.get(&stair.type_id).map(|a| a.as_ref()) {
                None => errors.push(ValidationError::new(
                    ValidationErrorCode::DanglingRef,
                    Some(eid),
                    Some("typeId"),
                    format!("referenced StairType '{}' not found", stair.type_id),
                )),
                Some(Entity::StairType(_)) => {}
                Some(other) => errors.push(ValidationError::new(
                    ValidationErrorCode::WrongRefType,
                    Some(eid),
                    Some("typeId"),
                    format!(
                        "expected StairType for '{}', got {:?}",
                        stair.type_id,
                        other.entity_type()
                    ),
                )),
            }
            validate_vertical_span(model, index, eid, stair.base_offset, &stair.span, errors);
            if stair.parts.is_empty() {
                errors.push(ValidationError::new(
                    ValidationErrorCode::EmptyCollection,
                    Some(eid),
                    Some("parts"),
                    "stair.parts must be non-empty",
                ));
            }
            let resolved_h = index.resolve_entity_height(entity);
            let z_lo = stair.base_offset - EPS;
            let z_hi = resolved_h.map(|h| stair.base_offset + h + EPS);
            for (i, part) in stair.parts.iter().enumerate() {
                match part {
                    StairPart::Flight {
                        path,
                        width,
                        riser_count,
                        start_z,
                        end_z,
                    } => {
                        validate_curve2(eid, &format!("parts[{i}].path"), path, errors);
                        check_positive(*width, eid, &format!("parts[{i}].width"), errors);
                        if *riser_count == 0 {
                            errors.push(ValidationError::new(
                                ValidationErrorCode::OutOfRange,
                                Some(eid),
                                Some(&format!("parts[{i}].riserCount")),
                                "riserCount must be >= 1",
                            ));
                        }
                        let sz_ok =
                            check_finite(*start_z, eid, &format!("parts[{i}].startZ"), errors);
                        let ez_ok = check_finite(*end_z, eid, &format!("parts[{i}].endZ"), errors);
                        if sz_ok && ez_ok && *end_z <= *start_z + EPS {
                            errors.push(ValidationError::new(
                                ValidationErrorCode::OutOfRange,
                                Some(eid),
                                Some(&format!("parts[{i}].endZ")),
                                "flight endZ must be > startZ",
                            ));
                        }
                        if sz_ok && ez_ok {
                            if let Some(hi) = z_hi {
                                if *start_z < z_lo || *end_z > hi {
                                    errors.push(ValidationError::new(
                                        ValidationErrorCode::InvalidStairPartRange,
                                        Some(eid),
                                        Some(&format!("parts[{i}]")),
                                        "stair flight Z range exceeds stair vertical span",
                                    ));
                                }
                            }
                        }
                    }
                    StairPart::Landing {
                        geometry,
                        elevation_z,
                        thickness,
                    } => {
                        validate_region(eid, &format!("parts[{i}].geometry"), geometry, errors);
                        if check_finite(
                            *elevation_z,
                            eid,
                            &format!("parts[{i}].elevationZ"),
                            errors,
                        ) {
                            if let Some(hi) = z_hi {
                                if *elevation_z < z_lo || *elevation_z > hi {
                                    errors.push(ValidationError::new(
                                        ValidationErrorCode::InvalidStairPartRange,
                                        Some(eid),
                                        Some(&format!("parts[{i}].elevationZ")),
                                        "stair landing elevationZ exceeds stair vertical span",
                                    ));
                                }
                            }
                        }
                        if let Some(t) = thickness {
                            check_positive(*t, eid, &format!("parts[{i}].thickness"), errors);
                        }
                    }
                }
            }
        }
        Entity::Ramp(ramp) => {
            check_assembly_ref(
                model,
                eid,
                "typeId",
                &ramp.type_id,
                &[AssemblyUsage::Slab],
                errors,
            );
            check_finite(ramp.base_offset, eid, "baseOffset", errors);
            if let Some(ms) = ramp.max_allowed_slope {
                check_positive(ms, eid, "maxAllowedSlope", errors);
            }
            if ramp.parts.is_empty() {
                errors.push(ValidationError::new(
                    ValidationErrorCode::EmptyCollection,
                    Some(eid),
                    Some("parts"),
                    "ramp.parts must be non-empty",
                ));
            }
            for (i, part) in ramp.parts.iter().enumerate() {
                match part {
                    RampPart::Run {
                        path,
                        width,
                        start_z,
                        end_z,
                    } => {
                        validate_curve2(eid, &format!("parts[{i}].path"), path, errors);
                        check_positive(*width, eid, &format!("parts[{i}].width"), errors);
                        let sz_ok =
                            check_finite(*start_z, eid, &format!("parts[{i}].startZ"), errors);
                        let ez_ok = check_finite(*end_z, eid, &format!("parts[{i}].endZ"), errors);
                        if sz_ok && ez_ok && *end_z < *start_z - EPS {
                            errors.push(ValidationError::new(
                                ValidationErrorCode::OutOfRange,
                                Some(eid),
                                Some(&format!("parts[{i}].endZ")),
                                "ramp run endZ must be >= startZ",
                            ));
                        }
                    }
                    RampPart::Landing {
                        geometry,
                        elevation_z,
                    } => {
                        validate_region(eid, &format!("parts[{i}].geometry"), geometry, errors);
                        check_finite(*elevation_z, eid, &format!("parts[{i}].elevationZ"), errors);
                    }
                }
            }
        }
        Entity::Railing(rail) => {
            check_profile_ref(
                model,
                eid,
                "typeId",
                &rail.type_id,
                &[ProfileUsage::Railing],
                errors,
            );
            check_positive(rail.height, eid, "height", errors);
            match &rail.source {
                RailingSource::Path { curves } => {
                    if curves.is_empty() {
                        errors.push(ValidationError::new(
                            ValidationErrorCode::EmptyCollection,
                            Some(eid),
                            Some("source.curves"),
                            "railing path curves must be non-empty",
                        ));
                    }
                    for (i, c) in curves.iter().enumerate() {
                        validate_curve3(eid, &format!("source.curves[{i}]"), c, errors);
                    }
                    for i in 0..curves.len().saturating_sub(1) {
                        if dist3(curves[i].end(), curves[i + 1].start()) > EPS {
                            errors.push(ValidationError::new(
                                ValidationErrorCode::DiscontinuousCurveLoop,
                                Some(eid),
                                Some(&format!("source.curves[{i}]")),
                                "railing path curves must be continuous within EPS",
                            ));
                        }
                    }
                }
                RailingSource::Hosted {
                    host_id, offset, ..
                } => {
                    check_finite(*offset, eid, "source.offset", errors);
                    match model.entities.get(host_id).map(|a| a.as_ref()) {
                        None => errors.push(ValidationError::new(
                            ValidationErrorCode::DanglingRef,
                            Some(eid),
                            Some("source.hostId"),
                            format!("referenced railing host '{host_id}' not found"),
                        )),
                        Some(Entity::Stair(_) | Entity::Ramp(_) | Entity::Slab(_)) => {}
                        Some(other) => errors.push(ValidationError::new(
                            ValidationErrorCode::WrongRefType,
                            Some(eid),
                            Some("source.hostId"),
                            format!(
                                "railing host must be Stair, Ramp, or Slab, got {:?}",
                                other.entity_type()
                            ),
                        )),
                    }
                }
            }
        }
        Entity::Shaft(shaft) => {
            validate_region(eid, "geometry", &shaft.geometry, errors);
            let bo_ok = check_finite(shaft.base_offset, eid, "baseOffset", errors);
            let to_ok = check_finite(shaft.top_offset, eid, "topOffset", errors);
            let shaft_bldg = index.building_of(eid);

            let mut base_ok = false;
            match model
                .entities
                .get(&shaft.base_storey_id)
                .map(|a| a.as_ref())
            {
                None => errors.push(ValidationError::new(
                    ValidationErrorCode::DanglingRef,
                    Some(eid),
                    Some("baseStoreyId"),
                    format!(
                        "referenced base Storey '{}' not found",
                        shaft.base_storey_id
                    ),
                )),
                Some(Entity::Storey(_)) => {
                    if shaft_bldg.is_some()
                        && index.building_of(&shaft.base_storey_id) != shaft_bldg
                    {
                        errors.push(ValidationError::new(
                            ValidationErrorCode::SpanCrossBuilding,
                            Some(eid),
                            Some("baseStoreyId"),
                            "shaft baseStoreyId must belong to the same Building",
                        ));
                    } else {
                        base_ok = true;
                    }
                }
                Some(other) => errors.push(ValidationError::new(
                    ValidationErrorCode::WrongRefType,
                    Some(eid),
                    Some("baseStoreyId"),
                    format!(
                        "expected Storey for '{}', got {:?}",
                        shaft.base_storey_id,
                        other.entity_type()
                    ),
                )),
            }

            let mut top_ok = false;
            match model.entities.get(&shaft.top_storey_id).map(|a| a.as_ref()) {
                None => errors.push(ValidationError::new(
                    ValidationErrorCode::DanglingRef,
                    Some(eid),
                    Some("topStoreyId"),
                    format!("referenced top Storey '{}' not found", shaft.top_storey_id),
                )),
                Some(Entity::Storey(_)) => {
                    if shaft_bldg.is_some() && index.building_of(&shaft.top_storey_id) != shaft_bldg
                    {
                        errors.push(ValidationError::new(
                            ValidationErrorCode::SpanCrossBuilding,
                            Some(eid),
                            Some("topStoreyId"),
                            "shaft topStoreyId must belong to the same Building",
                        ));
                    } else {
                        top_ok = true;
                    }
                }
                Some(other) => errors.push(ValidationError::new(
                    ValidationErrorCode::WrongRefType,
                    Some(eid),
                    Some("topStoreyId"),
                    format!(
                        "expected Storey for '{}', got {:?}",
                        shaft.top_storey_id,
                        other.entity_type()
                    ),
                )),
            }

            if base_ok && top_ok && bo_ok && to_ok {
                if let (Some(bz), Some(tz)) = (
                    index.world_z_of_storey(&shaft.base_storey_id),
                    index.world_z_of_storey(&shaft.top_storey_id),
                ) {
                    if tz + shaft.top_offset <= bz + shaft.base_offset + EPS {
                        errors.push(ValidationError::new(
                            ValidationErrorCode::ShaftInvertedRange,
                            Some(eid),
                            Some("topOffset"),
                            "shaft top world Z must be strictly greater than base world Z",
                        ));
                    }
                }
            }
        }
        Entity::Column(col) => {
            check_profile_ref(
                model,
                eid,
                "typeId",
                &col.type_id,
                &[ProfileUsage::Structural],
                errors,
            );
            check_point2_finite(col.base, eid, "base", errors);
            if let Some(d) = col.top_delta {
                check_point2_finite(d, eid, "topDelta", errors);
            }
            check_finite(col.rotation_z, eid, "rotationZ", errors);
            validate_vertical_span(model, index, eid, col.base_offset, &col.span, errors);
        }
        Entity::Member(mem) => {
            check_profile_ref(
                model,
                eid,
                "typeId",
                &mem.type_id,
                &[ProfileUsage::Structural],
                errors,
            );
            let curve_ok = validate_curve3(eid, "curve", &mem.curve, errors);
            check_finite(mem.roll_rad, eid, "rollRad", errors);
            let ss_ok = check_finite(mem.start_setback, eid, "startSetback", errors);
            let es_ok = check_finite(mem.end_setback, eid, "endSetback", errors);
            if ss_ok && mem.start_setback < 0.0 {
                errors.push(ValidationError::new(
                    ValidationErrorCode::InvalidSetback,
                    Some(eid),
                    Some("startSetback"),
                    "startSetback must be >= 0",
                ));
            }
            if es_ok && mem.end_setback < 0.0 {
                errors.push(ValidationError::new(
                    ValidationErrorCode::InvalidSetback,
                    Some(eid),
                    Some("endSetback"),
                    "endSetback must be >= 0",
                ));
            }
            if curve_ok
                && ss_ok
                && es_ok
                && mem.start_setback >= 0.0
                && mem.end_setback >= 0.0
                && mem.start_setback + mem.end_setback >= mem.curve.length() - MIN_SEGMENT_LEN
            {
                errors.push(ValidationError::new(
                    ValidationErrorCode::InvalidSetback,
                    Some(eid),
                    Some("endSetback"),
                    "startSetback + endSetback must leave positive member length",
                ));
            }
        }
        Entity::Footing(foot) => {
            check_finite(foot.elevation_offset, eid, "elevationOffset", errors);
            match (&foot.kind, &foot.geometry) {
                (
                    FootingKind::Pad | FootingKind::Pile,
                    FootingGeometry::Point {
                        at,
                        rotation_z,
                        depth,
                    },
                ) => {
                    check_profile_ref(
                        model,
                        eid,
                        "typeId",
                        &foot.type_id,
                        &[ProfileUsage::Structural],
                        errors,
                    );
                    check_point2_finite(*at, eid, "geometry.at", errors);
                    check_finite(*rotation_z, eid, "geometry.rotationZ", errors);
                    check_positive(*depth, eid, "geometry.depth", errors);
                }
                (FootingKind::Strip, FootingGeometry::Strip { curve, depth }) => {
                    check_profile_ref(
                        model,
                        eid,
                        "typeId",
                        &foot.type_id,
                        &[ProfileUsage::Structural],
                        errors,
                    );
                    validate_curve2(eid, "geometry.curve", curve, errors);
                    check_positive(*depth, eid, "geometry.depth", errors);
                }
                (FootingKind::PileCap, FootingGeometry::Polygon { region }) => {
                    check_assembly_ref(
                        model,
                        eid,
                        "typeId",
                        &foot.type_id,
                        &[AssemblyUsage::Slab],
                        errors,
                    );
                    validate_region(eid, "geometry.region", region, errors);
                }
                _ => {
                    errors.push(ValidationError::new(
                        ValidationErrorCode::OutOfRange,
                        Some(eid),
                        Some("geometry"),
                        format!(
                            "footing kind {:?} does not match geometry shape variant",
                            foot.kind
                        ),
                    ));
                }
            }
        }
        Entity::FamilyInstance(fi) => {
            let fam_type = match model.entities.get(&fi.type_id).map(|a| a.as_ref()) {
                None => {
                    errors.push(ValidationError::new(
                        ValidationErrorCode::DanglingRef,
                        Some(eid),
                        Some("typeId"),
                        format!("referenced FamilyType '{}' not found", fi.type_id),
                    ));
                    None
                }
                Some(Entity::FamilyType(ft)) => Some(ft),
                Some(other) => {
                    errors.push(ValidationError::new(
                        ValidationErrorCode::WrongRefType,
                        Some(eid),
                        Some("typeId"),
                        format!(
                            "expected FamilyType for '{}', got {:?}",
                            fi.type_id,
                            other.entity_type()
                        ),
                    ));
                    None
                }
            };

            if let Some(ref mid) = fi.material_override_id {
                check_material_ref(model, eid, "materialOverrideId", mid, errors);
            }

            if let Some(scale) = fi.scale {
                if let Some(ft) = fam_type {
                    if !ft.allow_scale_override {
                        errors.push(ValidationError::new(
                            ValidationErrorCode::ScaleOverrideForbidden,
                            Some(eid),
                            Some("scale"),
                            format!("FamilyType '{}' forbids scale overrides", ft.id),
                        ));
                    }
                }
                for (axis, val) in ["x", "y", "z"].iter().zip(scale.iter()) {
                    check_positive(*val, eid, &format!("scale.{axis}"), errors);
                }
            }

            validate_host_placement(
                model,
                index,
                eid,
                fam_type.map(|ft| ft.hosting),
                &fi.placement,
                errors,
            );
        }
        Entity::MepSystem(sys) => {
            if !is_valid_hex_color(&sys.color) {
                errors.push(ValidationError::new(
                    ValidationErrorCode::InvalidColor,
                    Some(eid),
                    Some("color"),
                    format!("invalid hex color '{}', expected #RRGGBB", sys.color),
                ));
            }
            if let Some(ref src) = sys.source_instance_id {
                match model.entities.get(src).map(|a| a.as_ref()) {
                    None => errors.push(ValidationError::new(
                        ValidationErrorCode::DanglingRef,
                        Some(eid),
                        Some("sourceInstanceId"),
                        format!("referenced source FamilyInstance '{src}' not found"),
                    )),
                    Some(Entity::FamilyInstance(_)) => {}
                    Some(other) => errors.push(ValidationError::new(
                        ValidationErrorCode::WrongRefType,
                        Some(eid),
                        Some("sourceInstanceId"),
                        format!(
                            "expected FamilyInstance for '{src}', got {:?}",
                            other.entity_type()
                        ),
                    )),
                }
            }
            if let Some(ref specs) = sys.specs {
                match specs {
                    MepSystemSpecs::Fluid {
                        medium,
                        design_temp_c,
                        design_pressure_pa,
                        min_slope,
                    } => {
                        if !validate_short_text(medium, 64) {
                            errors.push(ValidationError::new(
                                ValidationErrorCode::InvalidName,
                                Some(eid),
                                Some("specs.medium"),
                                "fluid medium must be non-empty",
                            ));
                        }
                        if let Some(t) = design_temp_c {
                            check_finite(*t, eid, "specs.designTempC", errors);
                        }
                        if let Some(p) = design_pressure_pa {
                            check_finite(*p, eid, "specs.designPressurePa", errors);
                        }
                        if let Some(s) = min_slope {
                            if check_finite(*s, eid, "specs.minSlope", errors) && *s < 0.0 {
                                errors.push(ValidationError::new(
                                    ValidationErrorCode::OutOfRange,
                                    Some(eid),
                                    Some("specs.minSlope"),
                                    "minSlope must be >= 0",
                                ));
                            }
                        }
                    }
                    MepSystemSpecs::Electrical {
                        voltage_v,
                        phases,
                        breaker_amps,
                        poles,
                        ..
                    } => {
                        check_positive(*voltage_v, eid, "specs.voltageV", errors);
                        if !matches!(*phases, 1 | 3) {
                            errors.push(ValidationError::new(
                                ValidationErrorCode::OutOfRange,
                                Some(eid),
                                Some("specs.phases"),
                                "phases must be 1 or 3",
                            ));
                        }
                        if let Some(a) = breaker_amps {
                            check_positive(*a, eid, "specs.breakerAmps", errors);
                        }
                        if let Some(p) = poles {
                            if !(1..=4).contains(p) {
                                errors.push(ValidationError::new(
                                    ValidationErrorCode::OutOfRange,
                                    Some(eid),
                                    Some("specs.poles"),
                                    "poles must be in 1..=4",
                                ));
                            }
                        }
                    }
                    MepSystemSpecs::Data { .. } => {}
                }
            }
        }
        Entity::MepNode(node) => {
            check_point3_finite(node.position, eid, "position", errors);
            if let Some(ref sid) = node.storey_id {
                match model.entities.get(sid).map(|a| a.as_ref()) {
                    None => errors.push(ValidationError::new(
                        ValidationErrorCode::DanglingRef,
                        Some(eid),
                        Some("storeyId"),
                        format!("referenced Storey '{sid}' not found"),
                    )),
                    Some(Entity::Storey(_)) => {}
                    Some(other) => errors.push(ValidationError::new(
                        ValidationErrorCode::WrongRefType,
                        Some(eid),
                        Some("storeyId"),
                        format!("expected Storey for '{sid}', got {:?}", other.entity_type()),
                    )),
                }
            }
            if let Some(ref fid) = node.fitting_instance_id {
                match model.entities.get(fid).map(|a| a.as_ref()) {
                    None => errors.push(ValidationError::new(
                        ValidationErrorCode::DanglingRef,
                        Some(eid),
                        Some("fittingInstanceId"),
                        format!("referenced fitting FamilyInstance '{fid}' not found"),
                    )),
                    Some(Entity::FamilyInstance(_)) => {}
                    Some(other) => errors.push(ValidationError::new(
                        ValidationErrorCode::WrongRefType,
                        Some(eid),
                        Some("fittingInstanceId"),
                        format!(
                            "expected FamilyInstance for '{fid}', got {:?}",
                            other.entity_type()
                        ),
                    )),
                }
            }
            if let Some(ref pr) = node.port_ref {
                match model.entities.get(&pr.instance_id).map(|a| a.as_ref()) {
                    None => errors.push(ValidationError::new(
                        ValidationErrorCode::DanglingRef,
                        Some(eid),
                        Some("portRef.instanceId"),
                        format!("referenced FamilyInstance '{}' not found", pr.instance_id),
                    )),
                    Some(Entity::FamilyInstance(fi)) => {
                        if let Some(Entity::FamilyType(ft)) =
                            model.entities.get(&fi.type_id).map(|a| a.as_ref())
                        {
                            match ft.connectors.iter().find(|c| c.id == pr.connector_id) {
                                None => errors.push(ValidationError::new(
                                    ValidationErrorCode::MepConnectorNotFound,
                                    Some(eid),
                                    Some("portRef.connectorId"),
                                    format!(
                                        "connector '{}' not found on FamilyType '{}'",
                                        pr.connector_id, ft.id
                                    ),
                                )),
                                Some(conn) => {
                                    if let Some(Entity::MepSystem(sys)) =
                                        node.parent.as_deref().and_then(|pid| index.get(pid))
                                    {
                                        if conn.domain != sys.domain {
                                            errors.push(ValidationError::new(
                                                ValidationErrorCode::MepDomainMismatch,
                                                Some(eid),
                                                Some("portRef.connectorId"),
                                                format!(
                                                    "connector domain {:?} does not match MepSystem domain {:?}",
                                                    conn.domain, sys.domain
                                                ),
                                            ));
                                        }
                                    }
                                }
                            }
                        }
                    }
                    Some(other) => errors.push(ValidationError::new(
                        ValidationErrorCode::WrongRefType,
                        Some(eid),
                        Some("portRef.instanceId"),
                        format!(
                            "expected FamilyInstance for '{}', got {:?}",
                            pr.instance_id,
                            other.entity_type()
                        ),
                    )),
                }
            }
        }
        Entity::MepSegment(seg) => {
            let allowed_usages: &[ProfileUsage] = match seg.kind {
                MepSegmentKind::Pipe => &[ProfileUsage::Pipe],
                MepSegmentKind::Duct => &[ProfileUsage::Duct],
                MepSegmentKind::CableTray => &[ProfileUsage::CableTray],
                MepSegmentKind::Conduit => &[ProfileUsage::Conduit],
                MepSegmentKind::Cable | MepSegmentKind::Wire | MepSegmentKind::Busbar => {
                    &[ProfileUsage::Conduit, ProfileUsage::Other]
                }
            };
            check_profile_ref(model, eid, "typeId", &seg.type_id, allowed_usages, errors);
            check_finite(seg.roll_rad, eid, "rollRad", errors);
            if let Some(ins) = seg.insulation_thickness {
                check_positive(ins, eid, "insulationThickness", errors);
            }
            if seg.start_node_id == seg.end_node_id {
                errors.push(ValidationError::new(
                    ValidationErrorCode::MepSelfLoopSegment,
                    Some(eid),
                    Some("endNodeId"),
                    "MepSegment startNodeId and endNodeId must be distinct",
                ));
            }
            let start_pos = match model.entities.get(&seg.start_node_id).map(|a| a.as_ref()) {
                None => {
                    errors.push(ValidationError::new(
                        ValidationErrorCode::DanglingRef,
                        Some(eid),
                        Some("startNodeId"),
                        format!("referenced start MepNode '{}' not found", seg.start_node_id),
                    ));
                    None
                }
                Some(Entity::MepNode(n)) => {
                    if n.parent.as_deref() != seg.parent.as_deref() {
                        errors.push(ValidationError::new(
                            ValidationErrorCode::MepCrossSystemNode,
                            Some(eid),
                            Some("startNodeId"),
                            "startNodeId must belong to the same MepSystem",
                        ));
                    }
                    Some(n.position)
                }
                Some(other) => {
                    errors.push(ValidationError::new(
                        ValidationErrorCode::WrongRefType,
                        Some(eid),
                        Some("startNodeId"),
                        format!(
                            "expected MepNode for '{}', got {:?}",
                            seg.start_node_id,
                            other.entity_type()
                        ),
                    ));
                    None
                }
            };
            let end_pos = match model.entities.get(&seg.end_node_id).map(|a| a.as_ref()) {
                None => {
                    errors.push(ValidationError::new(
                        ValidationErrorCode::DanglingRef,
                        Some(eid),
                        Some("endNodeId"),
                        format!("referenced end MepNode '{}' not found", seg.end_node_id),
                    ));
                    None
                }
                Some(Entity::MepNode(n)) => {
                    if n.parent.as_deref() != seg.parent.as_deref() {
                        errors.push(ValidationError::new(
                            ValidationErrorCode::MepCrossSystemNode,
                            Some(eid),
                            Some("endNodeId"),
                            "endNodeId must belong to the same MepSystem",
                        ));
                    }
                    Some(n.position)
                }
                Some(other) => {
                    errors.push(ValidationError::new(
                        ValidationErrorCode::WrongRefType,
                        Some(eid),
                        Some("endNodeId"),
                        format!(
                            "expected MepNode for '{}', got {:?}",
                            seg.end_node_id,
                            other.entity_type()
                        ),
                    ));
                    None
                }
            };
            if let (Some(sp), Some(ep)) = (start_pos, end_pos) {
                if let Some(mid) = seg.mid_point {
                    validate_curve3(
                        eid,
                        "midPoint",
                        &Curve3::Arc {
                            start: sp,
                            mid,
                            end: ep,
                        },
                        errors,
                    );
                } else if sp.iter().all(|v| v.is_finite())
                    && ep.iter().all(|v| v.is_finite())
                    && dist3(sp, ep) <= MIN_SEGMENT_LEN
                {
                    errors.push(ValidationError::new(
                        ValidationErrorCode::DegenerateSegment,
                        Some(eid),
                        Some("endNodeId"),
                        format!("MepSegment length must be > {MIN_SEGMENT_LEN}"),
                    ));
                }
            }
            if let Some(ref cid) = seg.hosted_in_carrier_id {
                match model.entities.get(cid).map(|a| a.as_ref()) {
                    None => errors.push(ValidationError::new(
                        ValidationErrorCode::DanglingRef,
                        Some(eid),
                        Some("hostedInCarrierId"),
                        format!("referenced carrier MepSegment '{cid}' not found"),
                    )),
                    Some(Entity::MepSegment(carrier)) => {
                        if !matches!(
                            carrier.kind,
                            MepSegmentKind::CableTray | MepSegmentKind::Conduit
                        ) {
                            errors.push(ValidationError::new(
                                ValidationErrorCode::WrongRefType,
                                Some(eid),
                                Some("hostedInCarrierId"),
                                format!(
                                    "carrier must be CableTray or Conduit, got {:?}",
                                    carrier.kind
                                ),
                            ));
                        }
                        // Cycle detection along hostedInCarrierId
                        let mut seen = BTreeSet::new();
                        seen.insert(eid);
                        let mut cur = Some(cid.as_str());
                        while let Some(c) = cur {
                            if !seen.insert(c) {
                                errors.push(ValidationError::new(
                                    ValidationErrorCode::MepCarrierCycle,
                                    Some(eid),
                                    Some("hostedInCarrierId"),
                                    "hostedInCarrierId chain contains a cycle",
                                ));
                                break;
                            }
                            cur = match model.entities.get(c).map(|a| a.as_ref()) {
                                Some(Entity::MepSegment(next_seg)) => {
                                    next_seg.hosted_in_carrier_id.as_deref()
                                }
                                _ => None,
                            };
                        }
                    }
                    Some(other) => errors.push(ValidationError::new(
                        ValidationErrorCode::WrongRefType,
                        Some(eid),
                        Some("hostedInCarrierId"),
                        format!(
                            "expected MepSegment for '{cid}', got {:?}",
                            other.entity_type()
                        ),
                    )),
                }
            }
        }
        Entity::Covering(cov) => {
            check_assembly_ref(
                model,
                eid,
                "typeId",
                &cov.type_id,
                &[AssemblyUsage::Covering, AssemblyUsage::Ceiling],
                errors,
            );
            if let Some(ref hid) = cov.host_id {
                match model.entities.get(hid).map(|a| a.as_ref()) {
                    None => errors.push(ValidationError::new(
                        ValidationErrorCode::DanglingRef,
                        Some(eid),
                        Some("hostId"),
                        format!("referenced covering host '{hid}' not found"),
                    )),
                    Some(
                        Entity::Wall(_)
                        | Entity::Slab(_)
                        | Entity::Roof(_)
                        | Entity::Space(_)
                        | Entity::Column(_)
                        | Entity::Member(_),
                    ) => {}
                    Some(other) => errors.push(ValidationError::new(
                        ValidationErrorCode::WrongRefType,
                        Some(eid),
                        Some("hostId"),
                        format!("invalid covering host type {:?}", other.entity_type()),
                    )),
                }
            }
            match &cov.surface {
                CoveringSurface::Horizontal {
                    geometry,
                    elevation_offset,
                    ..
                } => {
                    validate_region(eid, "surface.geometry", geometry, errors);
                    check_finite(*elevation_offset, eid, "surface.elevationOffset", errors);
                }
                CoveringSurface::WallFace {
                    wall_id,
                    u_start,
                    u_end,
                    z_start,
                    z_end,
                    ..
                } => {
                    let us = check_finite(*u_start, eid, "surface.uStart", errors);
                    let ue = check_finite(*u_end, eid, "surface.uEnd", errors);
                    let zs = check_finite(*z_start, eid, "surface.zStart", errors);
                    let ze = check_finite(*z_end, eid, "surface.zEnd", errors);
                    if us && ue && (*u_start < -EPS || *u_end <= *u_start + EPS) {
                        errors.push(ValidationError::new(
                            ValidationErrorCode::OutOfRange,
                            Some(eid),
                            Some("surface.uEnd"),
                            "covering uStart >= 0 and uEnd > uStart required",
                        ));
                    }
                    if zs && ze && (*z_start < -EPS || *z_end <= *z_start + EPS) {
                        errors.push(ValidationError::new(
                            ValidationErrorCode::OutOfRange,
                            Some(eid),
                            Some("surface.zEnd"),
                            "covering zStart >= 0 and zEnd > zStart required",
                        ));
                    }
                    match model.entities.get(wall_id).map(|a| a.as_ref()) {
                        None => errors.push(ValidationError::new(
                            ValidationErrorCode::DanglingRef,
                            Some(eid),
                            Some("surface.wallId"),
                            format!("referenced Wall '{wall_id}' not found"),
                        )),
                        Some(wall_ent @ Entity::Wall(wall)) => {
                            if ue && *u_end > wall.length() + EPS {
                                errors.push(ValidationError::new(
                                    ValidationErrorCode::OutOfRange,
                                    Some(eid),
                                    Some("surface.uEnd"),
                                    "covering uEnd exceeds wall length",
                                ));
                            }
                            if ze {
                                if let Some(h) = index.resolve_entity_height(wall_ent) {
                                    if *z_end > h + EPS {
                                        errors.push(ValidationError::new(
                                            ValidationErrorCode::OutOfRange,
                                            Some(eid),
                                            Some("surface.zEnd"),
                                            "covering zEnd exceeds wall height",
                                        ));
                                    }
                                }
                            }
                        }
                        Some(other) => errors.push(ValidationError::new(
                            ValidationErrorCode::WrongRefType,
                            Some(eid),
                            Some("surface.wallId"),
                            format!(
                                "expected Wall for '{wall_id}', got {:?}",
                                other.entity_type()
                            ),
                        )),
                    }
                }
            }
        }
        Entity::Reinforcement(rebar) => {
            check_material_ref(model, eid, "materialId", &rebar.material_id, errors);
            check_positive(rebar.diameter, eid, "diameter", errors);
            if !validate_short_text(&rebar.grade, 64) {
                errors.push(ValidationError::new(
                    ValidationErrorCode::InvalidName,
                    Some(eid),
                    Some("grade"),
                    "rebar grade must be 1..=64 non-control characters",
                ));
            }
            match &rebar.spec {
                RebarSpec::BarSet {
                    path,
                    bend_radius,
                    distribution,
                } => {
                    if path.is_empty() {
                        errors.push(ValidationError::new(
                            ValidationErrorCode::EmptyCollection,
                            Some(eid),
                            Some("spec.path"),
                            "rebar path must be non-empty",
                        ));
                    }
                    for (i, c) in path.iter().enumerate() {
                        validate_curve3(eid, &format!("spec.path[{i}]"), c, errors);
                    }
                    if check_finite(*bend_radius, eid, "spec.bendRadius", errors)
                        && *bend_radius < 0.0
                    {
                        errors.push(ValidationError::new(
                            ValidationErrorCode::OutOfRange,
                            Some(eid),
                            Some("spec.bendRadius"),
                            "bendRadius must be >= 0",
                        ));
                    }
                    if let Some(arr) = distribution {
                        let d_ok = check_point3_finite(
                            arr.direction,
                            eid,
                            "spec.distribution.direction",
                            errors,
                        );
                        let dir_len = (arr.direction[0] * arr.direction[0]
                            + arr.direction[1] * arr.direction[1]
                            + arr.direction[2] * arr.direction[2])
                            .sqrt();
                        if arr.count == 0
                            || !arr.spacing.is_finite()
                            || arr.spacing <= 0.0
                            || (d_ok && (dir_len - 1.0).abs() > 1e-3)
                        {
                            errors.push(ValidationError::new(
                                ValidationErrorCode::InvalidArrayDistribution,
                                Some(eid),
                                Some("spec.distribution"),
                                "distribution requires count >= 1, spacing > 0, and unit direction",
                            ));
                        }
                    }
                }
                RebarSpec::MeshSheet {
                    geometry,
                    elevation_z,
                    step_x,
                    step_y,
                    diameter_y,
                } => {
                    validate_region(eid, "spec.geometry", geometry, errors);
                    check_finite(*elevation_z, eid, "spec.elevationZ", errors);
                    check_positive(*step_x, eid, "spec.stepX", errors);
                    check_positive(*step_y, eid, "spec.stepY", errors);
                    if let Some(dy) = diameter_y {
                        check_positive(*dy, eid, "spec.diameterY", errors);
                    }
                }
            }
        }
        Entity::Group(grp) => {
            if grp.member_ids.is_empty() {
                errors.push(ValidationError::new(
                    ValidationErrorCode::EmptyCollection,
                    Some(eid),
                    Some("memberIds"),
                    "group.memberIds must be non-empty",
                ));
            }
            let mut seen = BTreeSet::new();
            for (i, mid) in grp.member_ids.iter().enumerate() {
                let field = format!("memberIds[{i}]");
                if !seen.insert(mid.as_str()) {
                    errors.push(ValidationError::new(
                        ValidationErrorCode::DuplicateRefInList,
                        Some(eid),
                        Some(&field),
                        format!("duplicate memberId '{mid}' in group"),
                    ));
                    continue;
                }
                if !model.entities.contains_key(mid) {
                    errors.push(ValidationError::new(
                        ValidationErrorCode::DanglingRef,
                        Some(eid),
                        Some(&field),
                        format!("referenced group member '{mid}' not found"),
                    ));
                }
            }
            // DFS cycle check across nested Groups
            let mut stack: Vec<&str> = grp.member_ids.iter().map(String::as_str).collect();
            let mut visited = BTreeSet::new();
            while let Some(cur) = stack.pop() {
                if cur == eid {
                    errors.push(ValidationError::new(
                        ValidationErrorCode::GroupCycle,
                        Some(eid),
                        Some("memberIds"),
                        "group membership contains a cycle",
                    ));
                    break;
                }
                if !visited.insert(cur) {
                    continue;
                }
                if let Some(Entity::Group(sub)) = model.entities.get(cur).map(|a| a.as_ref()) {
                    for sm in &sub.member_ids {
                        stack.push(sm.as_str());
                    }
                }
            }
        }
        Entity::Terrain(terr) => {
            if let Some(ref tid) = terr.type_id {
                check_assembly_ref(model, eid, "typeId", tid, &[AssemblyUsage::Terrain], errors);
            }
            check_positive(terr.base_thickness, eid, "baseThickness", errors);
            validate_region(eid, "surface.boundary", &terr.surface.boundary, errors);
            for (i, &p) in terr.surface.points.iter().enumerate() {
                check_point3_finite(p, eid, &format!("surface.points[{i}]"), errors);
            }
            for (i, &[a, b]) in terr.surface.breaklines.iter().enumerate() {
                let a_ok =
                    check_point3_finite(a, eid, &format!("surface.breaklines[{i}][0]"), errors);
                let b_ok =
                    check_point3_finite(b, eid, &format!("surface.breaklines[{i}][1]"), errors);
                if a_ok && b_ok && dist3(a, b) <= MIN_SEGMENT_LEN {
                    errors.push(ValidationError::new(
                        ValidationErrorCode::DegenerateSegment,
                        Some(eid),
                        Some(&format!("surface.breaklines[{i}]")),
                        format!("breakline length must be > {MIN_SEGMENT_LEN}"),
                    ));
                }
            }
            for (i, exc) in terr.excavations.iter().enumerate() {
                validate_region(
                    eid,
                    &format!("excavations[{i}].geometry"),
                    &exc.geometry,
                    errors,
                );
                check_finite(
                    exc.bottom_elevation,
                    eid,
                    &format!("excavations[{i}].bottomElevation"),
                    errors,
                );
            }
        }
        Entity::SiteElement(se) => {
            if let Some(ref tid) = se.type_id {
                check_assembly_ref(
                    model,
                    eid,
                    "typeId",
                    tid,
                    &[
                        AssemblyUsage::Slab,
                        AssemblyUsage::Terrain,
                        AssemblyUsage::Covering,
                    ],
                    errors,
                );
            }
            check_finite(se.elevation_offset, eid, "elevationOffset", errors);
            match &se.geometry {
                SiteGeometry::Area { region } => {
                    validate_region(eid, "geometry.region", region, errors);
                }
                SiteGeometry::Corridor { path, width } => {
                    if path.is_empty() {
                        errors.push(ValidationError::new(
                            ValidationErrorCode::EmptyCollection,
                            Some(eid),
                            Some("geometry.path"),
                            "corridor path must be non-empty",
                        ));
                    }
                    for (i, c) in path.iter().enumerate() {
                        validate_curve2(eid, &format!("geometry.path[{i}]"), c, errors);
                    }
                    check_positive(*width, eid, "geometry.width", errors);
                }
            }
        }
        Entity::Mass(mass) => {
            if let Some(nd) = mass.nominal_depth {
                check_finite(nd, eid, "nominalDepth", errors);
            }
            match &mass.form {
                MassForm::Extruded {
                    base,
                    base_offset,
                    height,
                } => {
                    validate_region(eid, "form.base", base, errors);
                    check_finite(*base_offset, eid, "form.baseOffset", errors);
                    check_positive(*height, eid, "form.height", errors);
                }
                MassForm::Lofted {
                    base,
                    top,
                    base_offset,
                    height,
                } => {
                    validate_polygon(eid, "form.base", base, errors);
                    validate_polygon(eid, "form.top", top, errors);
                    if base.outer.len() != top.outer.len() {
                        errors.push(ValidationError::new(
                            ValidationErrorCode::LoftVertexCountMismatch,
                            Some(eid),
                            Some("form.top"),
                            format!(
                                "lofted mass top outer vertices ({}) must equal base outer vertices ({})",
                                top.outer.len(),
                                base.outer.len()
                            ),
                        ));
                    }
                    check_finite(*base_offset, eid, "form.baseOffset", errors);
                    check_positive(*height, eid, "form.height", errors);
                }
                MassForm::Freeform { shape, placement } => {
                    validate_shape_asset(model, eid, "form.shape", shape, errors);
                    check_point3_finite(placement.position, eid, "form.placement.position", errors);
                    if placement.rotation.iter().all(|v| v.is_finite()) {
                        if (quat_norm(placement.rotation) - 1.0).abs() > 1e-4 {
                            errors.push(ValidationError::new(
                                ValidationErrorCode::InvalidQuaternion,
                                Some(eid),
                                Some("form.placement.rotation"),
                                "form.placement.rotation must be a unit quaternion",
                            ));
                        }
                    } else {
                        errors.push(ValidationError::new(
                            ValidationErrorCode::NonFiniteNumber,
                            Some(eid),
                            Some("form.placement.rotation"),
                            "form.placement.rotation must be finite",
                        ));
                    }
                }
            }
        }
        Entity::Phase(_) => {}
        Entity::ModelLink(link) => {
            if !validate_short_text(&link.uri, 512) {
                errors.push(ValidationError::new(
                    ValidationErrorCode::InvalidLinkUri,
                    Some(eid),
                    Some("uri"),
                    "ModelLink uri must be 1..=512 non-control characters",
                ));
            }
            check_point3_finite(link.placement.position, eid, "placement.position", errors);
            if link.placement.rotation.iter().all(|v| v.is_finite()) {
                if (quat_norm(link.placement.rotation) - 1.0).abs() > 1e-4 {
                    errors.push(ValidationError::new(
                        ValidationErrorCode::InvalidQuaternion,
                        Some(eid),
                        Some("placement.rotation"),
                        "placement.rotation must be a unit quaternion",
                    ));
                }
            } else {
                errors.push(ValidationError::new(
                    ValidationErrorCode::NonFiniteNumber,
                    Some(eid),
                    Some("placement.rotation"),
                    "placement.rotation must be finite",
                ));
            }
        }
    }
}

fn validate_shape_asset(
    model: &BimboModel,
    eid: &str,
    field: &str,
    shape: &ShapeAsset,
    errors: &mut Vec<ValidationError>,
) {
    match shape {
        ShapeAsset::Primitives { items } => {
            if items.is_empty() {
                errors.push(ValidationError::new(
                    ValidationErrorCode::EmptyCollection,
                    Some(eid),
                    Some(&format!("{field}.items")),
                    "shape primitives must be non-empty",
                ));
                return;
            }
            for (i, prim) in items.iter().enumerate() {
                let pf = format!("{field}.items[{i}]");
                if let Some(mid) = prim.material_id() {
                    check_material_ref(model, eid, &format!("{pf}.materialId"), mid, errors);
                }
                match prim {
                    SolidPrim::Box { min, max, .. } => {
                        let a_ok = check_point3_finite(*min, eid, &format!("{pf}.min"), errors);
                        let b_ok = check_point3_finite(*max, eid, &format!("{pf}.max"), errors);
                        if a_ok
                            && b_ok
                            && (max[0] <= min[0] || max[1] <= min[1] || max[2] <= min[2])
                        {
                            errors.push(ValidationError::new(
                                ValidationErrorCode::InvalidBbox,
                                Some(eid),
                                Some(&pf),
                                "box max must be strictly > min on all axes",
                            ));
                        }
                    }
                    SolidPrim::Cylinder {
                        base,
                        radius,
                        height,
                        axis,
                        ..
                    } => {
                        check_point3_finite(*base, eid, &format!("{pf}.base"), errors);
                        check_positive(*radius, eid, &format!("{pf}.radius"), errors);
                        check_positive(*height, eid, &format!("{pf}.height"), errors);
                        if check_point3_finite(*axis, eid, &format!("{pf}.axis"), errors) {
                            let len =
                                (axis[0] * axis[0] + axis[1] * axis[1] + axis[2] * axis[2]).sqrt();
                            if (len - 1.0).abs() > 1e-3 {
                                errors.push(ValidationError::new(
                                    ValidationErrorCode::NonUnitVector,
                                    Some(eid),
                                    Some(&format!("{pf}.axis")),
                                    "cylinder axis must be a unit vector",
                                ));
                            }
                        }
                    }
                    SolidPrim::Sphere { center, radius, .. } => {
                        check_point3_finite(*center, eid, &format!("{pf}.center"), errors);
                        check_positive(*radius, eid, &format!("{pf}.radius"), errors);
                    }
                    SolidPrim::Extrude {
                        region,
                        z_min,
                        z_max,
                        ..
                    } => {
                        validate_region(eid, &format!("{pf}.region"), region, errors);
                        let a = check_finite(*z_min, eid, &format!("{pf}.zMin"), errors);
                        let b = check_finite(*z_max, eid, &format!("{pf}.zMax"), errors);
                        if a && b && *z_max <= *z_min + EPS {
                            errors.push(ValidationError::new(
                                ValidationErrorCode::OutOfRange,
                                Some(eid),
                                Some(&format!("{pf}.zMax")),
                                "extrude zMax must be > zMin",
                            ));
                        }
                    }
                }
            }
        }
        ShapeAsset::MeshRef {
            sha256,
            bbox_min,
            bbox_max,
            ..
        }
        | ShapeAsset::BrepRef {
            sha256,
            bbox_min,
            bbox_max,
            ..
        } => {
            if !is_valid_sha256_hex(sha256) {
                errors.push(ValidationError::new(
                    ValidationErrorCode::InvalidSha256,
                    Some(eid),
                    Some(&format!("{field}.sha256")),
                    format!("invalid sha256 digest '{sha256}', expected 64 lowercase hex chars"),
                ));
            }
            let a_ok = check_point3_finite(*bbox_min, eid, &format!("{field}.bboxMin"), errors);
            let b_ok = check_point3_finite(*bbox_max, eid, &format!("{field}.bboxMax"), errors);
            if a_ok
                && b_ok
                && (bbox_max[0] < bbox_min[0]
                    || bbox_max[1] < bbox_min[1]
                    || bbox_max[2] < bbox_min[2])
            {
                errors.push(ValidationError::new(
                    ValidationErrorCode::InvalidBbox,
                    Some(eid),
                    Some(field),
                    "bboxMax must be >= bboxMin on all axes",
                ));
            }
        }
    }
}

fn validate_connector_def<'a>(
    eid: &str,
    idx: usize,
    conn: &'a ConnectorDef,
    seen: &mut BTreeSet<&'a str>,
    errors: &mut Vec<ValidationError>,
) {
    let cf = format!("connectors[{idx}]");
    let valid_cid = !conn.id.is_empty()
        && conn.id.len() <= 64
        && conn
            .id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'));
    if !valid_cid {
        errors.push(ValidationError::new(
            ValidationErrorCode::InvalidId,
            Some(eid),
            Some(&format!("{cf}.id")),
            format!("invalid connector id '{}'", conn.id),
        ));
    } else if !seen.insert(conn.id.as_str()) {
        errors.push(ValidationError::new(
            ValidationErrorCode::DuplicateConnectorId,
            Some(eid),
            Some(&format!("{cf}.id")),
            format!("duplicate connector id '{}'", conn.id),
        ));
    }
    check_point3_finite(conn.position, eid, &format!("{cf}.position"), errors);
    if check_point3_finite(conn.direction, eid, &format!("{cf}.direction"), errors) {
        let len = (conn.direction[0] * conn.direction[0]
            + conn.direction[1] * conn.direction[1]
            + conn.direction[2] * conn.direction[2])
            .sqrt();
        if (len - 1.0).abs() > 1e-4 {
            errors.push(ValidationError::new(
                ValidationErrorCode::NonUnitVector,
                Some(eid),
                Some(&format!("{cf}.direction")),
                "connector direction must be a unit vector",
            ));
        }
    }
    validate_profile(eid, &format!("{cf}.profile"), &conn.profile, errors);
    if let Some(ref specs) = conn.rated_specs {
        match specs {
            ConnectorSpecs::Fluid {
                design_flow_m3s,
                nominal_pressure_pa,
            } => {
                if let Some(f) = design_flow_m3s {
                    check_finite(*f, eid, &format!("{cf}.ratedSpecs.designFlowM3s"), errors);
                }
                if let Some(p) = nominal_pressure_pa {
                    check_finite(
                        *p,
                        eid,
                        &format!("{cf}.ratedSpecs.nominalPressurePa"),
                        errors,
                    );
                }
            }
            ConnectorSpecs::Electrical {
                voltage_v,
                phases,
                poles,
                load_va,
                power_factor,
            } => {
                check_positive(
                    *voltage_v,
                    eid,
                    &format!("{cf}.ratedSpecs.voltageV"),
                    errors,
                );
                if !matches!(*phases, 1 | 3) {
                    errors.push(ValidationError::new(
                        ValidationErrorCode::OutOfRange,
                        Some(eid),
                        Some(&format!("{cf}.ratedSpecs.phases")),
                        "phases must be 1 or 3",
                    ));
                }
                if !(1..=4).contains(poles) {
                    errors.push(ValidationError::new(
                        ValidationErrorCode::OutOfRange,
                        Some(eid),
                        Some(&format!("{cf}.ratedSpecs.poles")),
                        "poles must be in 1..=4",
                    ));
                }
                if check_finite(*load_va, eid, &format!("{cf}.ratedSpecs.loadVa"), errors)
                    && *load_va < 0.0
                {
                    errors.push(ValidationError::new(
                        ValidationErrorCode::OutOfRange,
                        Some(eid),
                        Some(&format!("{cf}.ratedSpecs.loadVa")),
                        "loadVa must be >= 0",
                    ));
                }
                if check_finite(
                    *power_factor,
                    eid,
                    &format!("{cf}.ratedSpecs.powerFactor"),
                    errors,
                ) && !(*power_factor > 0.0 && *power_factor <= 1.0)
                {
                    errors.push(ValidationError::new(
                        ValidationErrorCode::OutOfRange,
                        Some(eid),
                        Some(&format!("{cf}.ratedSpecs.powerFactor")),
                        "powerFactor must be in (0, 1]",
                    ));
                }
            }
            ConnectorSpecs::Signal { .. } => {}
        }
    }
}

fn validate_host_placement(
    model: &BimboModel,
    index: &ModelIndex<'_>,
    eid: &str,
    hosting: Option<HostingMode>,
    placement: &HostPlacement,
    errors: &mut Vec<ValidationError>,
) {
    match placement {
        HostPlacement::Free { placement } => {
            if let Some(h) = hosting {
                if !matches!(
                    h,
                    HostingMode::Free | HostingMode::Floor | HostingMode::Opening
                ) {
                    errors.push(ValidationError::new(
                        ValidationErrorCode::InvalidHostMode,
                        Some(eid),
                        Some("placement"),
                        format!("FamilyType hosting {h:?} does not allow Free placement"),
                    ));
                }
            }
            check_point3_finite(placement.position, eid, "placement.position", errors);
            if placement.rotation.iter().all(|v| v.is_finite()) {
                if (quat_norm(placement.rotation) - 1.0).abs() > 1e-4 {
                    errors.push(ValidationError::new(
                        ValidationErrorCode::InvalidQuaternion,
                        Some(eid),
                        Some("placement.rotation"),
                        "placement.rotation must be a unit quaternion",
                    ));
                }
            } else {
                errors.push(ValidationError::new(
                    ValidationErrorCode::NonFiniteNumber,
                    Some(eid),
                    Some("placement.rotation"),
                    "placement.rotation components must be finite",
                ));
            }
        }
        HostPlacement::WallFace {
            wall_id,
            offset_along_curve,
            elevation_from_base,
            rotation_in_plane,
            ..
        } => {
            if let Some(h) = hosting {
                if !matches!(h, HostingMode::WallFace | HostingMode::Free) {
                    errors.push(ValidationError::new(
                        ValidationErrorCode::InvalidHostMode,
                        Some(eid),
                        Some("placement"),
                        format!("FamilyType hosting {h:?} does not allow WallFace placement"),
                    ));
                }
            }
            let u_ok = check_finite(
                *offset_along_curve,
                eid,
                "placement.offsetAlongCurve",
                errors,
            );
            let z_ok = check_finite(
                *elevation_from_base,
                eid,
                "placement.elevationFromBase",
                errors,
            );
            check_finite(*rotation_in_plane, eid, "placement.rotationInPlane", errors);
            match model.entities.get(wall_id).map(|a| a.as_ref()) {
                None => errors.push(ValidationError::new(
                    ValidationErrorCode::DanglingRef,
                    Some(eid),
                    Some("placement.wallId"),
                    format!("referenced host Wall '{wall_id}' not found"),
                )),
                Some(wall_ent @ Entity::Wall(wall)) => {
                    if index.storey_of(eid) != index.storey_of(wall.id.as_str()) {
                        errors.push(ValidationError::new(
                            ValidationErrorCode::HostOutOfBounds,
                            Some(eid),
                            Some("placement.wallId"),
                            "WallFace host wall must belong to the same Storey",
                        ));
                    }
                    if u_ok
                        && (*offset_along_curve < -EPS || *offset_along_curve > wall.length() + EPS)
                    {
                        errors.push(ValidationError::new(
                            ValidationErrorCode::HostOutOfBounds,
                            Some(eid),
                            Some("placement.offsetAlongCurve"),
                            "offsetAlongCurve is outside wall length",
                        ));
                    }
                    if z_ok {
                        if let Some(h) = index.resolve_entity_height(wall_ent) {
                            if *elevation_from_base < -EPS || *elevation_from_base > h + EPS {
                                errors.push(ValidationError::new(
                                    ValidationErrorCode::HostOutOfBounds,
                                    Some(eid),
                                    Some("placement.elevationFromBase"),
                                    "elevationFromBase is outside wall height",
                                ));
                            }
                        }
                    }
                }
                Some(other) => errors.push(ValidationError::new(
                    ValidationErrorCode::WrongRefType,
                    Some(eid),
                    Some("placement.wallId"),
                    format!(
                        "expected Wall for '{wall_id}', got {:?}",
                        other.entity_type()
                    ),
                )),
            }
        }
        HostPlacement::Surface {
            host_id,
            xy,
            z_offset,
            rotation_z,
        } => {
            if let Some(h) = hosting {
                if !matches!(
                    h,
                    HostingMode::Surface
                        | HostingMode::Floor
                        | HostingMode::Ceiling
                        | HostingMode::Free
                ) {
                    errors.push(ValidationError::new(
                        ValidationErrorCode::InvalidHostMode,
                        Some(eid),
                        Some("placement"),
                        format!("FamilyType hosting {h:?} does not allow Surface placement"),
                    ));
                }
            }
            check_point2_finite(*xy, eid, "placement.xy", errors);
            check_finite(*z_offset, eid, "placement.zOffset", errors);
            check_finite(*rotation_z, eid, "placement.rotationZ", errors);
            match model.entities.get(host_id).map(|a| a.as_ref()) {
                None => errors.push(ValidationError::new(
                    ValidationErrorCode::DanglingRef,
                    Some(eid),
                    Some("placement.hostId"),
                    format!("referenced Surface host '{host_id}' not found"),
                )),
                Some(
                    Entity::Slab(_) | Entity::Roof(_) | Entity::Terrain(_) | Entity::Covering(_),
                ) => {}
                Some(other) => errors.push(ValidationError::new(
                    ValidationErrorCode::WrongRefType,
                    Some(eid),
                    Some("placement.hostId"),
                    format!(
                        "Surface host must be Slab, Roof, Terrain, or Covering, got {:?}",
                        other.entity_type()
                    ),
                )),
            }
        }
        HostPlacement::Inline {
            segment_id,
            param_t,
            roll_rad,
        } => {
            if let Some(h) = hosting {
                if !matches!(h, HostingMode::Inline | HostingMode::Free) {
                    errors.push(ValidationError::new(
                        ValidationErrorCode::InvalidHostMode,
                        Some(eid),
                        Some("placement"),
                        format!("FamilyType hosting {h:?} does not allow Inline placement"),
                    ));
                }
            }
            if check_finite(*param_t, eid, "placement.paramT", errors)
                && !(*param_t > 0.0 && *param_t < 1.0)
            {
                errors.push(ValidationError::new(
                    ValidationErrorCode::HostOutOfBounds,
                    Some(eid),
                    Some("placement.paramT"),
                    "Inline paramT must be strictly in (0, 1)",
                ));
            }
            check_finite(*roll_rad, eid, "placement.rollRad", errors);
            match model.entities.get(segment_id).map(|a| a.as_ref()) {
                None => errors.push(ValidationError::new(
                    ValidationErrorCode::DanglingRef,
                    Some(eid),
                    Some("placement.segmentId"),
                    format!("referenced Inline host MepSegment '{segment_id}' not found"),
                )),
                Some(Entity::MepSegment(_)) => {}
                Some(other) => errors.push(ValidationError::new(
                    ValidationErrorCode::WrongRefType,
                    Some(eid),
                    Some("placement.segmentId"),
                    format!(
                        "expected MepSegment for '{segment_id}', got {:?}",
                        other.entity_type()
                    ),
                )),
            }
        }
    }
}

fn validate_entity_hierarchy(
    model: &BimboModel,
    root_id: Option<&str>,
    entity: &Entity,
    errors: &mut Vec<ValidationError>,
) {
    let eid = entity.id();
    let ty = entity.entity_type();
    let is_root = root_id == Some(eid);

    if ty == EntityType::Site {
        if !is_root {
            errors.push(ValidationError::new(
                ValidationErrorCode::InvalidParent,
                Some(eid),
                Some("parent"),
                "only the sole document root may be of type Site",
            ));
        }
        return;
    }

    let allowed = allowed_parent_types(ty);
    match entity.parent() {
        None => {
            errors.push(ValidationError::new(
                ValidationErrorCode::InvalidParent,
                Some(eid),
                Some("parent"),
                format!("{ty:?} must have a parent"),
            ));
            return;
        }
        Some(pid) => match model.entities.get(pid).map(|a| a.as_ref()) {
            None => {
                errors.push(ValidationError::new(
                    ValidationErrorCode::DanglingParent,
                    Some(eid),
                    Some("parent"),
                    format!("parent '{pid}' not found"),
                ));
                return;
            }
            Some(parent_entity) => {
                if !allowed.contains(&parent_entity.entity_type()) {
                    errors.push(ValidationError::new(
                        ValidationErrorCode::InvalidParent,
                        Some(eid),
                        Some("parent"),
                        format!(
                            "{ty:?} cannot have parent of type {:?} (allowed: {allowed:?})",
                            parent_entity.entity_type()
                        ),
                    ));
                }
            }
        },
    }

    // Cycle detection and root reachability
    let mut visited = BTreeSet::new();
    visited.insert(eid);
    let mut current_id = entity.parent();
    while let Some(pid) = current_id {
        if !visited.insert(pid) {
            errors.push(ValidationError::new(
                ValidationErrorCode::ParentCycle,
                Some(eid),
                Some("parent"),
                "parent chain contains a cycle",
            ));
            return;
        }
        if root_id == Some(pid) {
            return;
        }
        match model.entities.get(pid).map(|a| a.as_ref()) {
            Some(parent_entity) => {
                if parent_entity.parent().is_none() {
                    errors.push(ValidationError::new(
                        ValidationErrorCode::OrphanEntity,
                        Some(eid),
                        Some("parent"),
                        "entity parent chain does not reach document root Site",
                    ));
                    return;
                }
                current_id = parent_entity.parent();
            }
            None => {
                errors.push(ValidationError::new(
                    ValidationErrorCode::OrphanEntity,
                    Some(eid),
                    Some("parent"),
                    "entity parent chain breaks before reaching document root Site",
                ));
                return;
            }
        }
    }
}

fn validate_ring_basic(
    entity_id: &str,
    field: &str,
    ring: &[Point2],
    expect_ccw: bool,
    errors: &mut Vec<ValidationError>,
) -> bool {
    if !ring.iter().all(|p| p[0].is_finite() && p[1].is_finite()) {
        errors.push(ValidationError::new(
            ValidationErrorCode::NonFiniteNumber,
            Some(entity_id),
            Some(field),
            "polygon contains non-finite coordinate",
        ));
        return false;
    }

    if ring.len() < 3 {
        errors.push(ValidationError::new(
            ValidationErrorCode::InvalidPolygon,
            Some(entity_id),
            Some(field),
            format!("ring must have at least 3 vertices, found {}", ring.len()),
        ));
        return false;
    }

    let n = ring.len();
    for i in 0..n {
        let a = ring[i];
        let b = ring[(i + 1) % n];
        if dist2(a, b) <= EPS {
            errors.push(ValidationError::new(
                ValidationErrorCode::InvalidPolygon,
                Some(entity_id),
                Some(field),
                "ring contains duplicate consecutive vertices or duplicated closing vertex",
            ));
            return false;
        }
    }

    for i in 0..n {
        let prev = ring[(i + n - 1) % n];
        let curr = ring[i];
        let next = ring[(i + 1) % n];
        if point_on_segment(prev, curr, next, EPS) || point_on_segment(next, prev, curr, EPS) {
            errors.push(ValidationError::new(
                ValidationErrorCode::InvalidPolygon,
                Some(entity_id),
                Some(field),
                "ring has overlapping adjacent edges (180-degree fold-back)",
            ));
            return false;
        }
    }

    for i in 0..n {
        let a1 = ring[i];
        let a2 = ring[(i + 1) % n];
        for j in (i + 2)..n {
            if i == 0 && j == n - 1 {
                continue;
            }
            let b1 = ring[j];
            let b2 = ring[(j + 1) % n];
            if segments_touch_or_intersect(a1, a2, b1, b2, EPS) {
                errors.push(ValidationError::new(
                    ValidationErrorCode::InvalidPolygon,
                    Some(entity_id),
                    Some(field),
                    "ring is self-intersecting",
                ));
                return false;
            }
        }
    }

    let signed_area = ring_signed_area(ring);
    if expect_ccw {
        if signed_area <= MIN_POLYGON_AREA {
            errors.push(ValidationError::new(
                ValidationErrorCode::InvalidPolygon,
                Some(entity_id),
                Some(field),
                format!(
                    "outer ring must be CCW with area > {MIN_POLYGON_AREA} (got {signed_area:.6})"
                ),
            ));
            return false;
        }
    } else if signed_area >= -MIN_POLYGON_AREA {
        errors.push(ValidationError::new(
            ValidationErrorCode::InvalidPolygon,
            Some(entity_id),
            Some(field),
            format!("hole ring must be CW with |area| > {MIN_POLYGON_AREA} (got {signed_area:.6})"),
        ));
        return false;
    }

    true
}

fn rings_edges_touch_or_intersect(a: &[Point2], b: &[Point2]) -> bool {
    let na = a.len();
    let nb = b.len();
    for i in 0..na {
        let a1 = a[i];
        let a2 = a[(i + 1) % na];
        for j in 0..nb {
            let b1 = b[j];
            let b2 = b[(j + 1) % nb];
            if segments_touch_or_intersect(a1, a2, b1, b2, EPS) {
                return true;
            }
        }
    }
    false
}

fn validate_polygon(
    entity_id: &str,
    field: &str,
    poly: &Polygon2,
    errors: &mut Vec<ValidationError>,
) {
    let outer_field = format!("{field}.outer");
    let outer_ok = validate_ring_basic(entity_id, &outer_field, &poly.outer, true, errors);

    let mut valid_holes: Vec<(usize, &[Point2])> = Vec::new();
    for (idx, hole) in poly.holes.iter().enumerate() {
        let hole_field = format!("{field}.holes[{idx}]");
        if !validate_ring_basic(entity_id, &hole_field, hole, false, errors) {
            continue;
        }
        if outer_ok {
            let all_strictly_inside = hole
                .iter()
                .all(|&pt| point_strictly_in_ring(pt, &poly.outer, EPS));
            if !all_strictly_inside || rings_edges_touch_or_intersect(hole, &poly.outer) {
                errors.push(ValidationError::new(
                    ValidationErrorCode::InvalidPolygon,
                    Some(entity_id),
                    Some(&hole_field),
                    "hole must lie strictly inside outer ring without touching its boundary",
                ));
                continue;
            }
        }
        valid_holes.push((idx, hole.as_slice()));
    }

    for i in 0..valid_holes.len() {
        let (idx_a, ha) = valid_holes[i];
        for &(idx_b, hb) in &valid_holes[(i + 1)..] {
            let edges_cross = rings_edges_touch_or_intersect(ha, hb);
            let a_in_b = ha.first().is_some_and(|&p| point_in_ring(p, hb));
            let b_in_a = hb.first().is_some_and(|&p| point_in_ring(p, ha));
            if edges_cross || a_in_b || b_in_a {
                errors.push(ValidationError::new(
                    ValidationErrorCode::InvalidPolygon,
                    Some(entity_id),
                    Some(&format!("{field}.holes[{idx_b}]")),
                    format!("hole {idx_b} overlaps or nests with hole {idx_a}"),
                ));
            }
        }
    }
}

fn validate_openings_on_walls(index: &ModelIndex<'_>, errors: &mut Vec<ValidationError>) {
    for &wall_entity in index.entities_of_type(EntityType::Wall) {
        let Entity::Wall(wall) = wall_entity else {
            continue;
        };
        if !wall.curve.is_finite() {
            continue;
        }
        let wall_len = wall.length();
        let Some(wall_h) = index.resolve_entity_height(wall_entity) else {
            continue;
        };
        if wall_len <= MIN_SEGMENT_LEN || !wall_h.is_finite() || wall_h <= 0.0 {
            continue;
        }

        let mut rects: Vec<(&str, f64, f64, f64, f64)> = Vec::new();
        for &child in index.children_of(wall.id.as_str()) {
            let Entity::Opening(op) = child else {
                continue;
            };
            let OpeningPlacement::Wall {
                offset_along_axis,
                sill_height,
                width,
                height,
            } = op.placement
            else {
                continue;
            };
            if !offset_along_axis.is_finite()
                || !sill_height.is_finite()
                || !width.is_finite()
                || !height.is_finite()
                || offset_along_axis < 0.0
                || sill_height < 0.0
                || width <= 0.0
                || height <= 0.0
            {
                continue;
            }

            let x0 = offset_along_axis;
            let x1 = offset_along_axis + width;
            let z0 = sill_height;
            let z1 = sill_height + height;

            if x1 > wall_len + EPS {
                errors.push(ValidationError::new(
                    ValidationErrorCode::OpeningOutOfBounds,
                    Some(op.id.as_str()),
                    Some("placement.offsetAlongAxis"),
                    format!("opening extends past wall end ({x1:.4} > {wall_len:.4})"),
                ));
            }
            if z1 > wall_h + EPS {
                errors.push(ValidationError::new(
                    ValidationErrorCode::OpeningOutOfBounds,
                    Some(op.id.as_str()),
                    Some("placement.sillHeight"),
                    format!("opening extends past wall top ({z1:.4} > {wall_h:.4})"),
                ));
            }
            rects.push((op.id.as_str(), x0, x1, z0, z1));
        }

        for i in 0..rects.len() {
            let (id_a, ax0, ax1, az0, az1) = rects[i];
            for &(id_b, bx0, bx1, bz0, bz1) in &rects[(i + 1)..] {
                let overlap_x = ax0.max(bx0) + EPS < ax1.min(bx1);
                let overlap_z = az0.max(bz0) + EPS < az1.min(bz1);
                if overlap_x && overlap_z {
                    errors.push(ValidationError::new(
                        ValidationErrorCode::OpeningOverlap,
                        Some(id_b),
                        Some("placement"),
                        format!(
                            "opening '{id_b}' overlaps sibling opening '{id_a}' on wall '{}'",
                            wall.id
                        ),
                    ));
                }
            }
        }
    }
}

fn validate_openings_on_planar_hosts(index: &ModelIndex<'_>, errors: &mut Vec<ValidationError>) {
    let hosts = index
        .entities_of_type(EntityType::Slab)
        .iter()
        .chain(index.entities_of_type(EntityType::Roof).iter());

    for &host in hosts {
        let host_poly = match host {
            Entity::Slab(slab) => slab.geometry.to_polygon(0.02),
            Entity::Roof(roof) => match &roof.form {
                RoofForm::Footprint { geometry, .. } => geometry.to_polygon(0.02),
                RoofForm::Facets { .. } | RoofForm::Freeform { .. } => continue,
            },
            _ => continue,
        };
        if host_poly.outer.len() < 3 {
            continue;
        }

        let mut polys: Vec<(&str, Polygon2)> = Vec::new();
        for &child in index.children_of(host.id()) {
            let Entity::Opening(op) = child else {
                continue;
            };
            let OpeningPlacement::Planar { ref geometry } = op.placement else {
                continue;
            };
            let op_poly = geometry.to_polygon(0.02);
            if op_poly.outer.len() < 3 {
                continue;
            }
            let inside_host = op_poly
                .outer
                .iter()
                .all(|&pt| point_strictly_in_ring(pt, &host_poly.outer, EPS))
                && !rings_edges_touch_or_intersect(&op_poly.outer, &host_poly.outer);
            if !inside_host {
                errors.push(ValidationError::new(
                    ValidationErrorCode::OpeningOutOfBounds,
                    Some(op.id.as_str()),
                    Some("placement.geometry"),
                    format!(
                        "planar opening '{}' must lie inside host '{}'",
                        op.id,
                        host.id()
                    ),
                ));
            }
            polys.push((op.id.as_str(), op_poly));
        }

        for i in 0..polys.len() {
            let (id_a, ref pa) = polys[i];
            for (id_b, ref pb) in &polys[(i + 1)..] {
                let edges_cross = rings_edges_touch_or_intersect(&pa.outer, &pb.outer);
                let a_in_b = pa
                    .outer
                    .first()
                    .is_some_and(|&p| point_in_ring(p, &pb.outer));
                let b_in_a = pb
                    .outer
                    .first()
                    .is_some_and(|&p| point_in_ring(p, &pa.outer));
                if edges_cross || a_in_b || b_in_a {
                    errors.push(ValidationError::new(
                        ValidationErrorCode::OpeningOverlap,
                        Some(*id_b),
                        Some("placement.geometry"),
                        format!(
                            "planar opening '{id_b}' overlaps sibling opening '{id_a}' on '{}'",
                            host.id()
                        ),
                    ));
                }
            }
        }
    }
}

fn validate_unique_phase_orders(index: &ModelIndex<'_>, errors: &mut Vec<ValidationError>) {
    let mut seen_orders = BTreeSet::new();
    for &entity in index.entities_of_type(EntityType::Phase) {
        let Entity::Phase(phase) = entity else {
            continue;
        };
        if !seen_orders.insert(phase.order) {
            errors.push(ValidationError::new(
                ValidationErrorCode::DuplicatePhaseOrder,
                Some(phase.id.as_str()),
                Some("order"),
                format!("duplicate Phase order {}", phase.order),
            ));
        }
    }
}
